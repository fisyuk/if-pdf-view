//! The widget of a canvas: it gives the pointer and the keys to the part in the event handler
//! itself, and sets the layers in the same turn. What was begun in it is ended as it goes.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use ifpdf_page::over::OverPage;
use ifpdf_page::surface::{Piece, pieces_of};
use ifpdf_ui::ring;
use ifpdf_view_commands::{
    CanvasKey, CanvasPart, CanvasParts, Invocation, Mods, PanelCanvas, PointerShape, wheel_pixels,
};
use ifpdf_view_drawing::Region;
use ifpdf_view_extension as wire;
use ifpdf_view_extension::canvas::{
    Act, Answer, Area, Canvas, Hover, Layer, Named, Over, PageAt, Pinch, Place, Press, Thing, Wheel,
};
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ActionCtx, ChildrenIds, ComposeCtx, CursorIcon, ErasedAction, EventCtx, LayoutCtx,
    MeasureCtx, PaintCtx, PointerButton, PointerEvent, PointerGesture, PropertiesMut,
    PropertiesRef, QueryCtx, RegisterCtx, ScrollDelta, TextEvent, Update, UpdateCtx, Widget,
    WidgetId, WidgetMut, WidgetPod, WidgetRef, find_widget_under_pointer,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, Point, Size};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::peniko::{Blob, ImageAlphaType, ImageBrush, ImageData, ImageFormat};
use tracing::{Span, trace_span};

use super::layer::{Content, Handed, LayerView, NamedPress, Placed, rect_of};
use super::look::{Colors, Fonts, Looks};
use super::{CanvasPressed, CanvasRun, Pressing};
use crate::menu::Platform;
use crate::pointer;
use crate::surface::{Surface, mods};

/// The side of a canvas where nothing bounds it, as a picture's.
const SIDE: f64 = 280.0;
/// A press let go within this many logical pixels of its place is a click, as a picture's.
const SLOP: f64 = 3.0;

/// A button held: its places in the canvas's pixels.
struct Held {
    from: Point,
    last: Point,
    dragged: bool,
    button: wire::PointerButton,
    /// The same as the toolkit has it.
    down: PointerButton,
    on: Option<u32>,
    seen: u64,
    /// The area it began in, by its number, and the pointer's shape of it.
    area: Option<(usize, wire::PointerShape)>,
}

/// A layer on the screen.
struct Lying {
    id: u32,
    /// What it lies on, and its own transform there.
    over: Over,
    own: Affine,
    /// On the canvas; the last one while it lies on a page that is not there.
    at: Affine,
    pod: WidgetPod<LayerView>,
}

pub(crate) struct CanvasView {
    key: CanvasKey,
    /// None until the shell gives it, and where its extension is stopped.
    part: Option<CanvasPart>,
    /// The height over the width, where its place leaves the height to it.
    ratio: f64,
    name: String,
    layers: Vec<Lying>,
    named: Arc<[Named]>,
    /// The named part with the focus of the arrows.
    active: Option<WidgetId>,
    /// The images of the layers as the toolkit has them: one is handed over once.
    images: Vec<(Arc<wire::Image>, Handed)>,
    pointer: wire::PointerShape,
    areas: Arc<[Area]>,
    platform: Platform,
    /// The surface it stands on, of one over the page, and where the page is.
    surface: Option<WidgetId>,
    page: Option<PageAt>,
    /// The mouse is the page's over the areas too.
    past: bool,
    /// The button of a press that Escape ended: what comes until its release is told to nobody.
    spent: Option<PointerButton>,
    /// Which canvas over a page has a press, for the frame, which has Escape first.
    pressing: Pressing,
    /// Where the toolkit last asked for the pointer's shape.
    asked: Cell<Point>,
    /// The mark of the canvas as last shown, and of the one on the screen.
    mark: Option<u64>,
    seen: u64,
    /// The part is to be asked what stands now, once this turn.
    stale: bool,
    size: Size,
    scale: f64,
    /// It has the focus, as the part was told, and whether a press brought it: that shows no ring.
    focused: bool,
    pressed: bool,
    held: Option<Held>,
    /// Where the pointer is with no button held, and the modifiers last told.
    over: Option<Point>,
    mods: Mods,
}

/// Does what a part answered, in any of the toolkit's contexts; whether it took the act.
macro_rules! answered {
    ($view:expr, $ctx:expr, $answer:expr) => {{
        let Answer { taken, show, run } = $answer;
        if show && !std::mem::replace(&mut $view.stale, true) {
            $ctx.mutate_self_later(|mut canvas| CanvasView::show(&mut canvas.downcast()));
        }
        if let Some(wire::Invocation { id, settings }) = run {
            $ctx.submit_action::<CanvasRun>(CanvasRun(Invocation { id, settings }));
        }
        taken
    }};
}

/// Tells the part an act and does what it answered; whether it took it.
macro_rules! told {
    ($view:expr, $ctx:expr, $act:expr) => {{
        let act = $act;
        let answer = $view.with(Fonts::Toolkit($ctx.text_contexts()), |part, place| {
            part.event(place, &act)
        });
        let answer = answer.unwrap_or_default();
        answered!($view, $ctx, answer)
    }};
}

fn wire_mods(mods: Mods) -> wire::Mods {
    wire::Mods {
        primary: mods.primary,
        shift: mods.shift,
        alt: mods.alt,
        control: mods.control,
    }
}

fn wire_button(button: Option<PointerButton>) -> Option<wire::PointerButton> {
    match button? {
        PointerButton::Primary => Some(wire::PointerButton::Primary),
        PointerButton::Secondary => Some(wire::PointerButton::Secondary),
        PointerButton::Auxiliary => Some(wire::PointerButton::Middle),
        _ => None,
    }
}

fn pair(point: Point) -> [f64; 2] {
    [point.x, point.y]
}

/// The image for the toolkit, its bytes shared. Its alpha is told as it is, straight: the toolkit
/// multiplies before it filters, so a turned image has no rim round its clear ground.
fn brush_of(image: &wire::Image) -> ImageBrush {
    ImageBrush::new(ImageData {
        data: Blob::new(image.bytes()),
        format: ImageFormat::Rgba8,
        alpha_type: ImageAlphaType::Alpha,
        width: image.width(),
        height: image.height(),
    })
}

/// The same image in the slots the page's pictures are cut into.
fn slots_of(image: &wire::Image) -> Arc<[Piece]> {
    let sides = (image.width(), image.height());
    let whole = Region {
        x: 0,
        y: 0,
        width: sides.0,
        height: sides.1,
    };
    pieces_of(whole, sides, image.rgba()).into()
}

fn shape_of(shape: wire::PointerShape) -> PointerShape {
    use PointerShape as Shape;
    use wire::PointerShape as Wire;
    match shape {
        Wire::Arrow => Shape::Arrow,
        Wire::Hand => Shape::Hand,
        Wire::HandClosed => Shape::HandClosed,
        Wire::Lens => Shape::Lens,
        Wire::Eyedropper => Shape::Eyedropper,
        Wire::EyedropperArea => Shape::EyedropperArea,
        Wire::Cross => Shape::Cross,
        Wire::Move => Shape::Move,
        Wire::EdgeLevel => Shape::EdgeLevel,
        Wire::EdgeUpright => Shape::EdgeUpright,
        Wire::EdgeRising => Shape::EdgeRising,
        Wire::EdgeFalling => Shape::EdgeFalling,
    }
}

impl CanvasView {
    /// The canvas of this place, which shows nothing until it has its part.
    pub(crate) fn new(shown: &PanelCanvas, name: String) -> CanvasView {
        let mut canvas = CanvasView::at(shown.key, name);
        canvas.ratio = shown.ratio;
        canvas
    }

    /// The canvas over the page of this surface.
    pub(super) fn over_page(shown: &OverPage, surface: WidgetId) -> CanvasView {
        let mut canvas = CanvasView::at(shown.key, shown.name.clone());
        canvas.surface = Some(surface);
        canvas.past = shown.past;
        canvas
    }

    fn at(key: CanvasKey, name: String) -> CanvasView {
        CanvasView {
            key,
            part: None,
            ratio: 1.0,
            name,
            layers: Vec::new(),
            named: Arc::default(),
            active: None,
            images: Vec::new(),
            pointer: wire::PointerShape::Arrow,
            areas: Arc::default(),
            platform: Platform::Linux,
            surface: None,
            page: None,
            past: false,
            spent: None,
            pressing: Pressing::default(),
            asked: Cell::default(),
            mark: None,
            seen: 0,
            stale: false,
            size: Size::ZERO,
            scale: 1.0,
            focused: false,
            pressed: false,
            held: None,
            over: None,
            mods: Mods::NONE,
        }
    }

    /// Its part, once the shell has it.
    pub(super) fn give(
        this: &mut WidgetMut<'_, Self>,
        parts: &CanvasParts,
        platform: Platform,
        pressing: &Pressing,
    ) {
        this.widget.platform = platform;
        if !Rc::ptr_eq(&this.widget.pressing, pressing) {
            this.widget.pressing = Rc::clone(pressing);
        }
        if this.widget.part.is_none() {
            this.widget.part = parts.part(this.widget.key);
            this.ctx.request_compose();
        }
    }

    /// The height over the width and the name, set in place: the press goes on.
    pub(crate) fn set(this: &mut WidgetMut<'_, Self>, ratio: f64, name: String) {
        if std::mem::replace(&mut this.widget.ratio, ratio) != ratio {
            this.ctx.request_layout();
        }
        CanvasView::rename(this, name);
    }

    /// One over the page as it is now.
    pub(super) fn set_over(this: &mut WidgetMut<'_, Self>, shown: &OverPage) {
        CanvasView::rename(this, shown.name.clone());
        if std::mem::replace(&mut this.widget.past, shown.past) != shown.past {
            // The toolkit asks anew what is under the pointer.
            this.ctx.request_cursor_icon_change();
        }
    }

    fn rename(this: &mut WidgetMut<'_, Self>, name: String) {
        if this.widget.name != name {
            this.widget.name = name;
            this.ctx.request_accessibility_update();
        }
    }

    /// The page is there now: the layers on it go along at once, then the part is told.
    pub(super) fn place(this: &mut WidgetMut<'_, Self>, page: Option<PageAt>) {
        if std::mem::replace(&mut this.widget.page, page) == page {
            return;
        }
        let scale = this.ctx.scale_factor();
        let corner = this.widget.corner(scale);
        let mut layers = std::mem::take(&mut this.widget.layers);
        for layer in &mut layers {
            let at = this.widget.laid(layer.over, layer.own, scale);
            this.ctx.set_stashed(&mut layer.pod, at.is_none());
            layer.at = at.unwrap_or(layer.at);
            let mut view = this.ctx.get_mut(&mut layer.pod);
            LayerView::place(&mut view, Placed::of(layer.at));
            LayerView::cut_anew(&mut view);
            if let Some(corner) = corner {
                LayerView::slots_anew(&mut view, corner, scale);
            }
        }
        this.widget.layers = layers;
        // Before it is asked for the first time it has nothing to hear.
        if this.widget.mark.is_some() && !this.ctx.is_stashed() {
            told!(this.widget, this.ctx, Act::Placed);
        }
    }

    /// A layer's transform to the canvas at the display's `scale`; none on a page that is not there.
    fn laid(&self, over: Over, own: Affine, scale: f64) -> Option<Affine> {
        if over == Over::Canvas {
            return Some(own);
        }
        let page = self.page?;
        let [left, top, ..] = page.seen;
        let to_canvas = Affine::scale(1.0 / scale) * Affine::translate((-left, -top));
        Some(to_canvas * Affine::new(page.map) * own)
    }

    /// The canvas's corner in the window, of one over a page that is there.
    fn corner(&self, scale: f64) -> Option<Point> {
        let [left, top, ..] = self.page?.seen;
        Some(Point::new(left / scale, top / scale))
    }

    /// The pointer's look where the toolkit last asked for it; none where the mouse is not its there.
    pub(super) fn look(&self) -> Option<pointer::Look> {
        let at = self.asked.get();
        self.has(at).then(|| self.look_at(at))
    }

    fn look_at(&self, at: Point) -> pointer::Look {
        let area = match &self.held {
            Some(held) => held.area.map(|(_, shape)| shape),
            None => self.area_at(at).map(|(_, shape)| shape),
        };
        pointer::look(shape_of(area.unwrap_or(self.pointer)), self.platform)
    }

    /// The topmost area at a point, and its shape of the pointer.
    fn area_at(&self, at: Point) -> Option<(usize, wire::PointerShape)> {
        let areas = self.areas.iter().enumerate();
        let mut here = areas.filter(|(_, area)| rect_of(area.rect).contains(at));
        here.next_back().map(|(index, area)| (index, area.pointer))
    }

    /// Whether the mouse is the canvas's at `at`: in a panel everywhere. Over the page in an area, where
    /// nothing of View's has the say, and during its press everywhere, for the toolkit lets the capture
    /// go at the release of any button.
    fn has(&self, at: Point) -> bool {
        let pressed = self.held.is_some() || self.spent.is_some();
        self.surface.is_none() || pressed || !self.past && self.area_at(at).is_some()
    }

    fn colors(&self) -> Colors {
        match &self.part {
            _ if self.surface.is_some() => Colors::Page,
            Some(part) if part.at().own_window => Colors::OwnWindow,
            _ => Colors::Panel,
        }
    }

    /// Calls the part with the place as it is now; none where there is no part.
    fn with<R>(
        &self,
        fonts: Fonts<'_>,
        call: impl FnOnce(&CanvasPart, &Place<'_>) -> R,
    ) -> Option<R> {
        let part = self.part.as_ref()?;
        let looks = Looks {
            colors: self.colors(),
            fonts: RefCell::new(fonts),
        };
        let size = [self.size.width, self.size.height];
        let mut place = Place::new(size, self.scale, &looks, part.waker());
        place.focused = self.focused;
        place.page = self.page;
        Some(call(part, &place))
    }

    /// Tells the part that what was begun is over, for the widget goes or is put away: the press is
    /// taken back, or the pointer is off it, then the focus is gone. Whatever it answers, there is
    /// nobody to do it.
    fn end(&mut self) {
        let over = self.over.take();
        self.spent = None;
        self.let_go();
        let begun = match self.held.take() {
            Some(held) => Some(Act::Cancel(self.press_of(&held))),
            None => over.map(|_| Act::Leave),
        };
        let tell = |view: &Self, act: &Act| {
            view.with(Fonts::Own(None), |part, place| part.event(place, act));
        };
        if let Some(act) = begun {
            tell(self, &act);
        }
        if std::mem::take(&mut self.focused) {
            tell(self, &Act::Focus(false));
        }
    }

    /// The topmost named part at a point.
    fn named_at(&self, at: Point) -> Option<u32> {
        let seen = |layer: &&Lying| layer.over == Over::Canvas || self.page.is_some();
        self.layers.iter().rev().filter(seen).find_map(|layer| {
            let at = layer.at.inverse() * at;
            let own = (self.named.iter().rev()).filter(|named| named.layer == layer.id);
            let mut under = own.filter(|named| rect_of(named.rect).contains(at));
            under.next().map(|named| named.id)
        })
    }

    fn press_of(&self, held: &Held) -> Press {
        let mut press = Press::new(pair(held.last));
        press.from = pair(held.from);
        press.dragged = held.dragged;
        press.button = held.button;
        press.mods = wire_mods(self.mods);
        press.on = held.on;
        press.seen = held.seen;
        press
    }

    /// The held pointer goes to `at`.
    fn step(&mut self, at: Point) -> Option<Press> {
        let held = self.held.as_mut()?;
        held.last = at;
        held.dragged |= (at - held.from).hypot() > SLOP;
        self.held.as_ref().map(|held| self.press_of(held))
    }

    /// The press is over, at `at`.
    fn release(&mut self, at: Point) -> Option<Press> {
        let press = self.step(at);
        self.let_go();
        self.held = None;
        press
    }

    /// The frame has no press of a canvas over its page to end any more.
    fn let_go(&self) {
        if self.surface.is_some() && self.held.is_some() {
            self.pressing.take();
        }
    }

    /// Escape in its press over the page: taken back, and what comes until the release is told to nobody.
    pub(super) fn escape(this: &mut WidgetMut<'_, Self>) {
        let held = this.widget.held.as_ref().map(|held| (held.last, held.down));
        let Some((last, down)) = held else {
            return;
        };
        let press = this.widget.release(last);
        this.widget.spent = Some(down);
        if let Some(press) = press {
            told!(this.widget, this.ctx, Act::Cancel(press));
        }
    }

    /// The pointer went off the surface from here, where the surface does not see it.
    fn tell_surface(ctx: &mut EventCtx<'_>, surface: WidgetId) {
        ctx.mutate_later(surface, |mut surface| {
            Surface::left(&mut surface.downcast())
        });
    }

    /// An event over the page: what is not handled
    /// here goes on to the surface.
    fn over_the_page(&mut self, ctx: &mut EventCtx<'_>, event: &PointerEvent, surface: WidgetId) {
        match event {
            PointerEvent::Down(e) => {
                if self.held.is_some() || self.spent.is_some() {
                    ctx.set_handled();
                    return;
                }
                let at = ctx.local_position(e.state.position);
                let now = mods(e.state.modifiers);
                // On macOS a press with Control is a secondary one.
                let secondary = self.platform == Platform::MacOs && now.control;
                let area = self.area_at(at).filter(|_| !self.past && !secondary);
                let Some((down, area)) =
                    e.button.filter(|b| *b == PointerButton::Primary).zip(area)
                else {
                    return;
                };
                ctx.set_handled();
                ctx.capture_pointer();
                self.mods = now;
                self.over = None;
                let held = Held {
                    from: at,
                    last: at,
                    dragged: false,
                    button: wire::PointerButton::Primary,
                    down,
                    on: self.named_at(at),
                    seen: self.seen,
                    area: Some(area),
                };
                let press = self.press_of(&held);
                self.held = Some(held);
                self.pressing.set(Some(ctx.widget_id()));
                ctx.submit_untyped_action(Box::new(CanvasPressed));
                ctx.mutate_later(surface, |mut surface| {
                    Surface::unhover(&mut surface.downcast())
                });
                told!(self, ctx, Act::Down(press));
            }
            PointerEvent::Move(e) => {
                let at = ctx.local_position(e.current.position);
                self.mods = mods(e.current.modifiers);
                if let Some(press) = self.step(at) {
                    ctx.set_handled();
                    told!(self, ctx, Act::Step(press));
                } else if self.spent.is_some() {
                    ctx.set_handled();
                } else if e.current.buttons.is_empty() && self.has(at) {
                    let act = self.over_at(at);
                    told!(self, ctx, act);
                }
            }
            PointerEvent::Up(e) => {
                let at = ctx.local_position(e.state.position);
                let held = self.held.as_ref().map(|held| held.down);
                let Some(button) = held.or(self.spent) else {
                    return;
                };
                ctx.set_handled();
                if Some(button) != e.button {
                    return;
                }
                self.mods = mods(e.state.modifiers);
                let told = self.spent.take().is_none();
                if let Some(press) = self.release(at) {
                    told!(self, ctx, Act::End(press));
                }
                // The pointer went off in the press, which the part was told by its steps.
                if self.has(at) {
                    self.over = Some(at);
                } else {
                    if told {
                        told!(self, ctx, Act::Leave);
                    }
                    if !ctx.content_box().contains(at) {
                        CanvasView::tell_surface(ctx, surface);
                    }
                }
            }
            // The surface ends its own by it too.
            PointerEvent::Cancel(_) => {
                self.spent = None;
                let over = self.over.take();
                let last = self.held.as_ref().map(|held| held.last);
                if let Some(press) = last.and_then(|last| self.release(last)) {
                    told!(self, ctx, Act::Cancel(press));
                } else if over.is_some() {
                    told!(self, ctx, Act::Leave);
                }
            }
            _ => {}
        }
    }

    fn over_at(&mut self, at: Point) -> Act {
        self.over = Some(at);
        let mut hover = Hover::new(pair(at));
        hover.on = self.named_at(at);
        hover.mods = wire_mods(self.mods);
        Act::Over(hover)
    }

    /// Asks the part what stands now and sets the layers by it: a new `Arc` is recorded, a new
    /// transform is not. A call of its waker that nobody has told yet comes first.
    fn show(this: &mut WidgetMut<'_, Self>) {
        let called = |view: &Self| view.part.as_ref().is_some_and(CanvasPart::take_call);
        // One put away asks as it comes back, and keeps the call until then.
        if !this.ctx.is_stashed() && called(this.widget) {
            told!(this.widget, this.ctx, Act::Woke);
        }
        this.widget.stale = false;
        if this.ctx.is_stashed() {
            return;
        }
        let fonts = Fonts::Toolkit(this.ctx.text_contexts());
        let canvas = (this.widget).with(fonts, |part, place| part.show(place));
        // One whose extension is stopped shows nothing.
        let Canvas {
            mark,
            layers,
            named,
            pointer,
            areas,
        } = canvas.flatten().unwrap_or_default();
        if this.widget.mark.replace(mark).is_none() {
            this.widget.seen = mark;
        }
        // The next redraw brings it to the screen.
        this.ctx.request_anim_frame();
        let was = (this.widget.pointer, Arc::clone(&this.widget.areas));
        if was != (pointer, Arc::clone(&areas)) {
            (this.widget.pointer, this.widget.areas) = (pointer, areas);
            let areas = Arc::clone(&this.widget.areas);
            if let Some(held) = &mut this.widget.held
                && let Some((index, shape)) = &mut held.area
                && let Some(area) = areas.get(*index)
            {
                *shape = area.pointer;
            }
            this.ctx.request_cursor_icon_change();
        }
        let before = std::mem::replace(&mut this.widget.named, named);
        let named_as_before = Arc::ptr_eq(&before, &this.widget.named);
        let before = std::mem::take(&mut this.widget.images);
        let mut old = std::mem::take(&mut this.widget.layers);
        let order = |layers: &[Lying]| Vec::from_iter(layers.iter().map(|layer| layer.id));
        let stood = order(&old);
        let mut active = None;
        let scale = this.ctx.scale_factor();
        let corner = this.widget.corner(scale);
        for layer in layers {
            let Layer {
                id, over, cut, at, ..
            } = layer;
            let own_at = Affine::new(at);
            let laid = this.widget.laid(over, own_at, scale);
            let at = laid.unwrap_or_default();
            let content = this.widget.content_of(&layer.things, over, &before);
            let named = Arc::clone(&this.widget.named);
            let own = || Vec::from_iter(named.iter().filter(|of| of.layer == id).cloned());
            let lying = match old.iter().position(|old| old.id == id) {
                Some(index) => {
                    let mut lying = old.swap_remove(index);
                    let mut view = this.ctx.get_mut(&mut lying.pod);
                    LayerView::set(&mut view, content);
                    LayerView::cut_to(&mut view, cut.map(rect_of));
                    LayerView::place(&mut view, Placed::of(at));
                    if let Some(corner) = corner {
                        LayerView::slots_anew(&mut view, corner, scale);
                    }
                    if !named_as_before {
                        LayerView::name(&mut view, own());
                    }
                    active = active.or(view.widget.active());
                    drop(view);
                    this.ctx.set_stashed(&mut lying.pod, laid.is_none());
                    Lying {
                        over,
                        own: own_at,
                        at,
                        ..lying
                    }
                }
                None => {
                    let view = LayerView::new(id, content, Placed::of(at), cut.map(rect_of), own());
                    active = active.or(view.widget.active());
                    Lying {
                        id,
                        over,
                        own: own_at,
                        at,
                        pod: view.to_pod(),
                    }
                }
            };
            this.widget.layers.push(lying);
        }
        for gone in old {
            this.ctx.remove_child(gone.pod);
        }
        if order(&this.widget.layers) != stood {
            this.ctx.children_changed();
        }
        if std::mem::replace(&mut this.widget.active, active) != active {
            this.ctx.request_accessibility_update();
        }
    }

    /// The things with the images handed over before, in `before` or already now.
    fn content_of(
        &mut self,
        things: &Arc<[Thing]>,
        over: Over,
        before: &[(Arc<wire::Image>, Handed)],
    ) -> Content {
        let by_slots = over == Over::Page;
        let mut images = Vec::new();
        for thing in &**things {
            let Thing::Picture(picture) = thing else {
                continue;
            };
            let image = &picture.image;
            let is = |(own, _): &(Arc<wire::Image>, Handed)| Arc::ptr_eq(own, image);
            let index = self.images.iter().position(is).unwrap_or_else(|| {
                let handed = before.iter().find(|own| is(own));
                let handed = handed.map(|(_, handed)| handed.clone());
                let handed = handed.unwrap_or_else(|| {
                    #[cfg(test)]
                    super::COUNTED.with_borrow_mut(|counted| counted.images += 1);
                    Handed {
                        whole: brush_of(image),
                        slots: None,
                    }
                });
                self.images.push((Arc::clone(image), handed));
                self.images.len() - 1
            });
            if let Some((_, handed)) = self.images.get_mut(index) {
                if by_slots && handed.slots.is_none() {
                    handed.slots = Some(slots_of(image));
                }
                images.push(handed.clone());
            }
        }
        Content {
            things: Arc::clone(things),
            images,
            colors: self.colors(),
            by_slots,
        }
    }

    /// Other modifiers with the pointer at rest reach the part at once.
    pub(super) fn modifiers(this: &mut WidgetMut<'_, Self>, now: Mods) {
        if std::mem::replace(&mut this.widget.mods, now) == now {
            return;
        }
        let act = match (&this.widget.held, this.widget.over) {
            (Some(held), _) => Act::Step(this.widget.press_of(held)),
            (None, Some(at)) => this.widget.over_at(at),
            (None, None) => return,
        };
        told!(this.widget, this.ctx, act);
    }

    /// Its waker was called.
    pub(super) fn woke(this: &mut WidgetMut<'_, Self>) {
        // One put away, or not shown yet, is told before it is asked.
        if this.ctx.is_stashed() || this.widget.mark.is_none() {
            return;
        }
        if (this.widget.part.as_ref()).is_some_and(CanvasPart::take_call) {
            told!(this.widget, this.ctx, Act::Woke);
        }
    }
}

// The toolkit tells a widget nothing of its going.
impl Drop for CanvasView {
    fn drop(&mut self) {
        self.end();
    }
}

impl Widget for CanvasView {
    type Action = CanvasRun;

    fn on_action(
        &mut self,
        ctx: &mut ActionCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        action: &ErasedAction,
        _source: WidgetId,
    ) {
        if let Some(NamedPress(id)) = action.downcast_ref() {
            ctx.set_handled();
            told!(self, ctx, Act::Named(*id));
        }
    }

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        let scale = ctx.scale_factor();
        let (state, released) = match event {
            PointerEvent::Down(e) => (Some(&e.state), None),
            PointerEvent::Up(e) => (Some(&e.state), e.button),
            PointerEvent::Move(e) => (Some(&e.current), None),
            PointerEvent::Scroll(e) => (Some(&e.state), None),
            PointerEvent::Gesture(e) => (Some(&e.state), None),
            _ => (None, None),
        };
        // A release may never come here, off the window or after another button's, at which the
        // toolkit lets the capture go: the event without the button ends the press first, where it
        // was last told.
        if let Some(state) = state {
            let gone =
                |held: &&Held| !state.buttons.contains(held.down) && released != Some(held.down);
            let last = self.held.as_ref().filter(gone).map(|held| held.last);
            let missed = last.and_then(|last| self.release(last));
            let spent = |button: &PointerButton| {
                !state.buttons.contains(*button) && released != Some(*button)
            };
            let quiet = self.spent.take_if(|button| spent(button)).is_some();
            let ended = missed.is_some() || quiet;
            if let Some(press) = missed {
                told!(self, ctx, Act::End(press));
            }
            let free = ctx.is_pointer_capture_target()
                && state.buttons.is_empty()
                && !matches!(event, PointerEvent::Up(_));
            if free {
                ctx.release_pointer();
            }
            let at = ctx.local_position(state.position);
            // It came by the capture alone.
            if (ended || free) && !ctx.content_box().contains(at) {
                self.over = None;
                if !quiet {
                    told!(self, ctx, Act::Leave);
                }
                ctx.set_handled();
                if let Some(surface) = self.surface {
                    CanvasView::tell_surface(ctx, surface);
                }
                return;
            }
            if ended && !quiet && !self.has(at) {
                told!(self, ctx, Act::Leave);
            }
        }
        if let Some(surface) = self.surface {
            self.over_the_page(ctx, event, surface);
            return;
        }
        match event {
            PointerEvent::Down(e) => {
                let (Some(button), Some(down)) = (wire_button(e.button), e.button) else {
                    return;
                };
                ctx.set_handled();
                // A second button in a press is no press of its own.
                if self.held.is_some() {
                    return;
                }
                let at = ctx.local_position(e.state.position);
                self.mods = mods(e.state.modifiers);
                self.over = None;
                if !std::mem::replace(&mut self.pressed, true) {
                    ctx.request_post_paint();
                }
                ctx.request_focus();
                let held = Held {
                    from: at,
                    last: at,
                    dragged: false,
                    button,
                    down,
                    on: self.named_at(at),
                    seen: self.seen,
                    area: self.area_at(at),
                };
                let press = self.press_of(&held);
                // Until the button is let go the moves are its, past the edge too.
                ctx.capture_pointer();
                if e.state.count >= 2 {
                    self.over = Some(at);
                    told!(self, ctx, Act::Double(press));
                } else {
                    self.held = Some(held);
                    told!(self, ctx, Act::Down(press));
                }
            }
            PointerEvent::Move(e) => {
                let at = ctx.local_position(e.current.position);
                self.mods = mods(e.current.modifiers);
                let act = match self.step(at) {
                    Some(press) => Act::Step(press),
                    None => self.over_at(at),
                };
                told!(self, ctx, act);
                ctx.set_handled();
            }
            PointerEvent::Up(e) => {
                ctx.set_handled();
                let at = ctx.local_position(e.state.position);
                let own = |held: &Held| Some(held.down) == e.button;
                if !self.held.as_ref().is_some_and(own) {
                    // After a double click's press; the toolkit said "not hovered" during it.
                    if !ctx.content_box().contains(at) && self.over.take().is_some() {
                        told!(self, ctx, Act::Leave);
                    }
                    return;
                }
                self.mods = mods(e.state.modifiers);
                if let Some(press) = self.release(at) {
                    told!(self, ctx, Act::End(press));
                }
                // The pointer went off in the press, which the part was told by its steps.
                if ctx.content_box().contains(at) {
                    self.over = Some(at);
                } else {
                    told!(self, ctx, Act::Leave);
                }
            }
            PointerEvent::Cancel(_) => {
                let over = self.over.take();
                let last = self.held.as_ref().map(|held| held.last);
                if let Some(press) = last.and_then(|last| self.release(last)) {
                    told!(self, ctx, Act::Cancel(press));
                } else if over.is_some() {
                    told!(self, ctx, Act::Leave);
                }
            }
            PointerEvent::Scroll(e) => {
                let size = self.size;
                let mac = cfg!(target_os = "macos");
                let [across, down] = match e.delta {
                    ScrollDelta::LineDelta(x, y) => {
                        [x, y].map(|lines| wheel_pixels(f64::from(lines), mac))
                    }
                    ScrollDelta::PixelDelta(by) => [by.x / scale, by.y / scale],
                    ScrollDelta::PageDelta(x, y) => {
                        [f64::from(x) * size.width, f64::from(y) * size.height]
                    }
                };
                self.mods = mods(e.state.modifiers);
                let at = pair(ctx.local_position(e.state.position));
                let mut wheel = Wheel::new(at, [across, down]);
                wheel.mods = wire_mods(self.mods);
                if told!(self, ctx, Act::Wheel(wheel)) {
                    ctx.set_handled();
                }
            }
            PointerEvent::Gesture(e) => {
                if let PointerGesture::Pinch(by) = e.gesture {
                    self.mods = mods(e.state.modifiers);
                    let at = pair(ctx.local_position(e.state.position));
                    let mut pinch = Pinch::new(at, f64::from(by));
                    pinch.mods = wire_mods(self.mods);
                    if told!(self, ctx, Act::Pinch(pinch)) {
                        ctx.set_handled();
                    }
                }
            }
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
        let Some((_, key)) = crate::keys::of(key) else {
            return;
        };
        if key.key == ifpdf_view_commands::Key::Tab {
            // Alone in its window it is where Tab goes again, with the ring now. Ctrl+Tab and the like
            // are not a way to it.
            if [Mods::NONE, Mods::SHIFT].contains(&key.mods) {
                self.pressed = false;
                ctx.request_post_paint();
            }
            return;
        }
        let key = wire::KeyEvent {
            key: format!("{:?}", key.key),
            mods: wire_mods(key.mods),
            text: key.text,
        };
        if told!(self, ctx, Act::Key(key)) {
            ctx.set_handled();
        }
    }

    // Over the page the keys stay with the document.
    fn accepts_focus(&self) -> bool {
        self.surface.is_none()
    }

    fn find_widget_under_pointer<'c>(
        &'c self,
        ctx: QueryCtx<'c>,
        pos: Point,
    ) -> Option<WidgetRef<'c, dyn Widget>> {
        let has = self.has(ctx.to_local(pos));
        has.then(|| find_widget_under_pointer(self, ctx, pos))
            .flatten()
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        match event {
            Update::FocusChanged(on) => {
                // One put away comes back with the ring or without it, as it went.
                self.pressed &= *on || ctx.is_stashed();
                ctx.request_post_paint();
                // One put away was told as it went.
                if std::mem::replace(&mut self.focused, *on) != *on {
                    told!(self, ctx, Act::Focus(*on));
                }
            }
            Update::StashedChanged(true) => self.end(),
            // What it shows is from before the end.
            Update::StashedChanged(false) if self.mark.is_some() => {
                answered!(self, ctx, Answer::shown());
            }
            // In a double click's press the moves go on coming: its release tells it.
            Update::HoveredChanged(false) if !ctx.is_pointer_capture_target() => {
                if self.over.take().is_some() {
                    told!(self, ctx, Act::Leave);
                }
                // Where to is known once this pass is over.
                if let Some(surface) = self.surface.filter(|_| self.held.is_none()) {
                    ctx.mutate_later(surface, |mut surface| {
                        Surface::left(&mut surface.downcast())
                    });
                }
            }
            _ => {}
        }
    }

    // A frame begins: what was shown last comes to the screen with it.
    fn on_anim_frame(&mut self, _: &mut UpdateCtx<'_>, _: &mut PropertiesMut<'_>, _: u64) {
        self.seen = self.mark.unwrap_or_default();
    }

    /// Its layers and named parts have no pointer of their own.
    fn propagates_pointer_interaction(&self) -> bool {
        false
    }

    fn get_cursor(&self, ctx: &QueryCtx<'_>, pos: Point) -> CursorIcon {
        let at = ctx.to_local(pos);
        self.asked.set(at);
        ifpdf_page::look::icon(self.look_at(at))
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for layer in &mut self.layers {
            ctx.register_child(&mut layer.pod);
        }
    }

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        match (axis, len_req) {
            (_, LenReq::FitContent(space)) => space,
            (Axis::Horizontal, LenReq::MinContent) => Length::ZERO,
            (Axis::Horizontal, LenReq::MaxContent) => SIDE.px(),
            (Axis::Vertical, _) => {
                let width = cross_length.map_or(SIDE, |width| width.get());
                (width * self.ratio).round().px()
            }
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        for layer in &mut self.layers {
            // A new one is put away here, for it is the toolkit's only now.
            let away = layer.over == Over::Page && self.page.is_none();
            ctx.set_stashed(&mut layer.pod, away);
            if away {
                continue;
            }
            ctx.run_layout(&mut layer.pod, size);
            ctx.place_child(&mut layer.pod, Point::ORIGIN);
        }
        ctx.set_clip_path(size.to_rect());
    }

    // The layout knows no display scale.
    fn compose(&mut self, ctx: &mut ComposeCtx<'_>) {
        let (size, scale) = (ctx.content_box().size(), ctx.scale_factor());
        if self.part.is_none() || size.is_zero_area() {
            return;
        }
        if (self.size, self.scale) == (size, scale) && self.mark.is_some() {
            return;
        }
        (self.size, self.scale) = (size, scale);
        if self.mark.is_some() {
            told!(self, ctx, Act::Sized);
        } else {
            answered!(self, ctx, Answer::shown());
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn post_paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        if self.focused && !self.pressed {
            ring::draw(painter, ctx.content_box());
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Canvas
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.name.clone());
        if let Some(active) = self.active {
            node.set_active_descendant(active.into());
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        self.layers.iter().map(|layer| layer.pod.id()).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("CanvasView", id = id.trace())
    }
}
