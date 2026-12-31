//! Who draws a window's frame. On a graphics card the
//! toolkit's Vello draws it by compute shaders, and a frame it leaves empty goes to the processor
//! (`checked.rs`). Where the system has no card, its software
//! adapter would run those shaders on the processor, many times slower than a rasterizer written
//! for one: there `imaging_vello_cpu`, the rasterizer of the stored pictures, draws the same
//! scene, and its pixels are written into the window's texture. The toolkit copies that texture
//! to the screen on either way. On Windows the software adapter would also run that write and
//! that copy, for most of the frame's time: there the pixels go to the window by the system's
//! own call, past the toolkit.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use ifpdf_view_commands::timing::Graphics;
use imaging_vello_cpu::VelloCpuRenderer;
use imaging_wgpu::{
    TextureRenderer, TextureRendererError, TextureTargetError, TextureViewTarget, wgpu,
};
use masonry::app::{VisualLayerKind, VisualLayerPlan};
use masonry::imaging::Painter;
use masonry::imaging::record::{Scene, replay_transformed};
use masonry::imaging::render::{
    ImageBufferFormat, ImageBufferTarget, ImageRenderer, ImageRendererError, ImageTargetError,
    RenderSource,
};
use masonry::kurbo::{Affine, Rect};
use masonry::peniko::Color;
use masonry_winit::winit::event_loop::OwnedDisplayHandle;

use crate::RunError;

mod checked;
mod screened;

use checked::Checked;
pub(crate) use screened::{Area, WHOLE, for_window, forget, screened, share, take_conversion};

/// The variable that names the renderer for a test, or for an adapter that calls itself
/// something else than it is: `card`, `processor` or, on Windows, `window`.
const ASKED: &str = "IFPDF_VIEW_RENDERER";

/// What draws the windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DrawnBy {
    /// Vello's shaders on the adapter.
    Card,
    /// `imaging_vello_cpu` in the window's thread, its pixels through the window's texture.
    Processor,
    /// The same rasterizer, its pixels to the window by the system's own call (Windows).
    Window,
}

/// The renderer for an adapter of `kind` reached by `backend`: the processor's on a software
/// adapter, straight to the window where that is Windows' own (DX12), the card's on every other.
/// `asked`, the value of `IFPDF_VIEW_RENDERER`, wins over them; `window` is a word on Windows
/// alone, and another word is no answer.
pub(crate) fn drawn_by(
    kind: wgpu::DeviceType,
    backend: wgpu::Backend,
    windows: bool,
    asked: Option<&str>,
) -> DrawnBy {
    match asked {
        Some("card") => DrawnBy::Card,
        Some("processor") => DrawnBy::Processor,
        Some("window") if windows => DrawnBy::Window,
        _ if kind != wgpu::DeviceType::Cpu => DrawnBy::Card,
        _ if windows && backend == wgpu::Backend::Dx12 => DrawnBy::Window,
        _ => DrawnBy::Processor,
    }
}

/// [`drawn_by`] for this system with the environment's word, read once in the application's
/// life.
pub(crate) fn chosen(info: &wgpu::AdapterInfo) -> DrawnBy {
    const WINDOWS: bool = cfg!(target_os = "windows");
    static WORD: OnceLock<Option<String>> = OnceLock::new();
    let word = WORD.get_or_init(|| {
        let word = std::env::var(ASKED).ok().filter(|word| !word.is_empty())?;
        let known = matches!(word.as_str(), "card" | "processor") || WINDOWS && word == "window";
        if !known {
            tracing::warn!(%word, "{ASKED} takes `card`, `processor` or, on Windows, `window`; ignored");
        }
        Some(word)
    });
    let by = match drawn_by(info.device_type, info.backend, WINDOWS, word.as_deref()) {
        DrawnBy::Card if BY_PROCESSOR.load(Ordering::Relaxed) => DrawnBy::Processor,
        by => by,
    };
    // `watch` has counted the device this is asked for.
    match NEWEST.load(Ordering::Acquire) > 1 {
        true => after_a_loss(by, past_the_toolkit()),
        false => by,
    }
}

/// What draws the windows on a device that follows another, where [`drawn_by`] chose `by`; `past`:
/// whether they are drawn past the toolkit until now. If not, a swap chain was on them, which ends the
/// system's call for good ([`past_the_toolkit`]), so the pixels go through the windows' textures.
fn after_a_loss(by: DrawnBy, past: bool) -> DrawnBy {
    match by {
        DrawnBy::Window if !past => DrawnBy::Processor,
        by => by,
    }
}

/// Whether the processor draws whatever the adapter is.
static BY_PROCESSOR: AtomicBool = AtomicBool::new(false);

/// From the next device on the processor draws: the card is lost again and again, perhaps by our
/// shaders.
pub(crate) fn draw_by_processor() {
    BY_PROCESSOR.store(true, Ordering::Relaxed);
}

/// Whether the windows are drawn past the toolkit ([`DrawnBy::Window`]).
static PAST: AtomicBool = AtomicBool::new(false);

/// Whether the windows are drawn past the toolkit: no frame may reach it then, since one
/// presented frame ends the system's call on that window for good.
///
pub(crate) fn past_the_toolkit() -> bool {
    PAST.load(Ordering::Relaxed)
}

/// Sets [`past_the_toolkit`]: by the choice for each device, and to `false` by the fallback.
pub(crate) fn set_past_the_toolkit(past: bool) {
    PAST.store(past, Ordering::Relaxed);
}

thread_local! {
    /// When the renderer began and ended its last picture, in the windows' thread.
    static DRAWN: Cell<Option<(Instant, Instant)>> = const { Cell::new(None) };
}

/// Runs the renderer for one picture and keeps its two instants for [`take_drawn`].
pub(crate) fn timed<T>(draw: impl FnOnce() -> T) -> T {
    let began = Instant::now();
    let drawn = draw();
    DRAWN.set(Some((began, Instant::now())));
    drawn
}

/// When the renderer began and ended the last picture; `None` until it draws another.
pub(crate) fn take_drawn() -> Option<(Instant, Instant)> {
    DRAWN.take()
}

thread_local! {
    /// The error of the renderer's last picture, where it refused one, for the timing log.
    static REFUSED: Cell<Option<String>> = const { Cell::new(None) };
    /// The text last said to the program's log; empty after a good picture.
    static SAID: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Why the renderer refused the last picture; `None` where it drew it, and once taken.
pub(crate) fn take_refused() -> Option<String> {
    REFUSED.take()
}

/// A refusal of the renderer, kept for the logs and not passed on: the toolkit has taken
/// the swap chain's picture by then and, given an error, never presents it; on Vulkan that picture
/// is lost, and after two the window stands still. Presented instead, the target shows the last
/// good picture. A run of one text is said once.
fn kept(drawn: Result<(), TextureRendererError>) -> Result<(), TextureRendererError> {
    match drawn {
        Ok(()) => {
            REFUSED.set(None);
            SAID.with_borrow_mut(String::clear);
        }
        Err(error) => {
            let text = error.to_string();
            if SAID.with_borrow(|said| *said != text) {
                tracing::error!("the frame is not drawn: {text}");
                SAID.with_borrow_mut(|said| said.clone_from(&text));
            }
            REFUSED.set(Some(text));
        }
    }
    Ok(())
}

/// A frame this long in which the renderer was not called waited for a picture of the swap chain
/// and got none: the toolkit's wait is a second.
const NO_PICTURE: Duration = Duration::from_millis(900);

/// What the end of a toolkit's frame says of its window's swap chain, from the frame's
/// time, whether the renderer was called, whether the windows are drawn past the toolkit and
/// whether a new frame was asked for since the last good one. `None`: nothing to do (a window of
/// no size skips the renderer too, but at once). Else the surface is to be set up again, and the
/// value says whether to ask for a new frame.
pub(crate) fn no_picture(took: Duration, drawn: bool, past: bool, asked: bool) -> Option<bool> {
    (!past && !drawn && took >= NO_PICTURE).then_some(!asked)
}

/// The window's scene as the toolkit composes it (masonry_winit 0.5, `redraw_window`): the base
/// color over `width` × `height` pixels, the root layer at `scale`, then every layer over it by
/// `scale` after its own transform.
pub(crate) fn composed(
    plan: &VisualLayerPlan,
    base: Color,
    scale: f64,
    width: u32,
    height: u32,
) -> Scene {
    let mut scene = Scene::new();
    Painter::new(&mut scene).fill_rect(
        Rect::new(0.0, 0.0, f64::from(width), f64::from(height)),
        base,
    );
    let scale = Affine::scale(scale);
    if let Some(root) = plan.root_layer()
        && let VisualLayerKind::Scene(drawn) = &root.kind
    {
        replay_transformed(drawn, &mut scene, scale);
    }
    for layer in plan.overlay_layers() {
        if let VisualLayerKind::Scene(drawn) = &layer.kind {
            replay_transformed(drawn, &mut scene, scale * layer.transform);
        }
    }
    scene
}

/// The adapter and what draws on it, in the timing log's words.
pub(crate) fn graphics(info: &wgpu::AdapterInfo) -> Graphics {
    Graphics {
        adapter: info.name.clone(),
        kind: match info.device_type {
            wgpu::DeviceType::Cpu => "cpu",
            wgpu::DeviceType::IntegratedGpu => "integrated",
            wgpu::DeviceType::DiscreteGpu => "discrete",
            wgpu::DeviceType::VirtualGpu => "virtual",
            wgpu::DeviceType::Other => "other",
        },
        backend: info.backend.to_str(),
        renderer: match chosen(info) {
            DrawnBy::Card => "card",
            DrawnBy::Processor => "processor",
            DrawnBy::Window => "window",
        },
    }
}

/// How many texts of the graphics' errors a run takes: an error that comes with every frame and
/// names another number each time asks for no frame after them.
const TOLD: usize = 16;

/// The number of the newest device [`watch`] took, from 1 on.
static NEWEST: AtomicU64 = AtomicU64::new(0);
/// The highest number of a device marked as lost ([`mark_lost`]).
static LOST: AtomicU64 = AtomicU64::new(0);

/// The newest device, for [`probe`].
struct Watched {
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// Turns the event loop.
    wake: Arc<dyn Fn() + Send + Sync>,
}

/// Never held over a call into wgpu, which may call back from inside.
static WATCHED: Mutex<Option<Watched>> = Mutex::new(None);

fn watched() -> MutexGuard<'static, Option<Watched>> {
    WATCHED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the newest device is lost: nothing is drawn until there is another. A late word
/// of an older one says nothing of it.
pub(crate) fn lost() -> bool {
    let newest = NEWEST.load(Ordering::Acquire);
    newest > 0 && LOST.load(Ordering::Acquire) == newest
}

/// What a frame that met the loss of its device unwinds with, to the call into the toolkit
/// ([`WindowRenderer`]'s drawing).
pub(crate) struct LostFrame;

/// Marks the device of this number as lost, and tells the program's log once.
pub(crate) fn mark_lost(number: u64, reason: &str, words: &str) {
    if LOST.fetch_max(number, Ordering::AcqRel) < number {
        tracing::error!(reason, words, "the graphics device is lost");
    }
}

/// Whether the newest device is lost, asked of the driver by an empty submission: a program at rest
/// draws no frame that would tell.
pub(crate) fn probe() -> bool {
    // Out of the lock before the call: the word of a loss comes inside it.
    let queue = watched().as_ref().map(|watched| watched.queue.clone());
    if let Some(queue) = queue {
        queue.submit(std::iter::empty());
    }
    lost()
}

/// Whether the event loop is to [`probe`] at its next turn.
static ASKED_PROBE: AtomicBool = AtomicBool::new(false);

/// Asks for a [`probe`] at the event loop's next turn, which it brings: the displays changed, and the
/// system's word of it may come in the middle of a call into wgpu.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn ask_for_probe() {
    ASKED_PROBE.store(true, Ordering::Relaxed);
    let wake = watched().as_ref().map(|watched| watched.wake.clone());
    if let Some(wake) = wake {
        wake();
    }
}

/// Whether a probe was asked for, once.
pub(crate) fn take_asked_probe() -> bool {
    ASKED_PROBE.swap(false, Ordering::Relaxed)
}

/// Whether the next frame loses its device ([`lose`]).
static LOSE_IN_FRAME: AtomicBool = AtomicBool::new(false);

/// Loses the newest device on purpose (`app::again::Losing`): at once, between two frames, or once the
/// next frame is drawn, with the swap chain's picture held.
pub(crate) fn lose(in_frame: bool) {
    if in_frame {
        LOSE_IN_FRAME.store(true, Ordering::Relaxed);
        return;
    }
    if let Some(device) = destroyed() {
        // Its answer is of the device's end, no more than was asked.
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
    }
}

/// Destroys the newest device and marks it as lost: of a destroyed one no word of a loss comes.
fn destroyed() -> Option<wgpu::Device> {
    let device = watched().as_ref().map(|watched| watched.device.clone())?;
    device.destroy();
    mark_lost(NEWEST.load(Ordering::Acquire), "on purpose", "");
    Some(device)
}

/// The words of `WGPU_BACKEND` for an instance made after a loss on Windows: the backends `asked` for,
/// without OpenGL. A driver of OpenGL loaded at the start ends the process when it is asked again once
/// the system started it anew. Where OpenGL alone was asked
/// for, the others draw: windows drawn another way are better than none.
pub(crate) fn without_opengl(asked: Option<wgpu::Backends>) -> &'static str {
    let asked = asked.unwrap_or(wgpu::Backends::all());
    let of = |backend| asked.contains(backend);
    match (of(wgpu::Backends::VULKAN), of(wgpu::Backends::DX12)) {
        (true, false) => "vulkan",
        (false, true) => "dx12",
        _ => "vulkan,dx12",
    }
}

/// Whether the system has a graphics card now that can draw, by the backends the toolkit asks: with an
/// instance of its own, for one made before the card came does not know it.
pub(crate) fn card_there() -> bool {
    const DRAWING: wgpu::Backends = (wgpu::Backends::VULKAN)
        .union(wgpu::Backends::METAL)
        .union(wgpu::Backends::DX12);
    let asked = wgpu::Backends::from_env();
    let backends = if cfg!(target_os = "windows") {
        wgpu::Backends::from_comma_list(without_opengl(asked))
    } else {
        asked.unwrap_or(DRAWING)
    };
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapters = pollster::block_on(instance.enumerate_adapters(backends));
    (adapters.iter()).any(|adapter| adapter.get_info().device_type != wgpu::DeviceType::Cpu)
}

/// Lets go of the newest device: it is lost, and another is to be made.
pub(crate) fn forget_device() {
    let watched = watched().take();
    drop(watched);
}

/// Watches the newest `device` and gives it its number. Its errors would end the program: each text
/// is logged once and asks for one more frame by `again`, perhaps from another thread. Its loss is
/// marked, and `wake` turns the event loop, where the windows get another device: the word
/// comes inside the call that failed, on that call's thread.
pub(crate) fn watch(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    again: impl Fn() + Send + Sync + 'static,
    wake: impl Fn() + Send + Sync + 'static,
) -> u64 {
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
    let number = NEWEST.fetch_add(1, Ordering::AcqRel) + 1;
    let before = watched().replace(Watched {
        device: device.clone(),
        queue: queue.clone(),
        wake: wake.clone(),
    });
    drop(before);
    let told = Mutex::new(HashSet::new());
    device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
        let error = error.to_string();
        let new = (told.lock()).is_ok_and(|mut told: MutexGuard<'_, HashSet<String>>| {
            told.len() < TOLD && told.insert(error.clone())
        });
        if new {
            tracing::error!(error, "the graphics refused what was drawn");
            again();
        }
    }));
    device.set_device_lost_callback(move |reason, words| {
        // The program's own end of it is no loss.
        if reason != wgpu::DeviceLostReason::Destroyed {
            mark_lost(number, &format!("{reason:?}"), &words);
            wake();
        }
    });
    number
}

/// Why the toolkit got no graphics device, whose panic said `cause`: it tells a system without a
/// driver and a refused device by one word. So every driver there is is asked again, on the `display`
/// of the windows; what they are and what they refuse goes into the program's log.
pub(crate) fn no_device(display: OwnedDisplayHandle, cause: &str) -> RunError {
    let tell = |text: &str| {
        if let Some(log) = crate::program_log::current() {
            log.tell(tracing::Level::WARN, text);
        }
    };
    let asked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let display = wgpu::InstanceDescriptor::new_with_display_handle(Box::new(display));
        let instance = wgpu::Instance::new(display);
        let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
        for adapter in &adapters {
            let of = graphics(&adapter.get_info());
            tell(&format!(
                "found: {}, {}, by {}",
                of.adapter, of.kind, of.backend
            ));
        }
        let mut refused = None;
        for adapter in &adapters {
            // The limits the toolkit asks for.
            let asked = wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::default(),
                ..wgpu::DeviceDescriptor::default()
            };
            let Err(error) = pollster::block_on(adapter.request_device(&asked)) else {
                break;
            };
            tell(&format!("{} refused: {error}", adapter.get_info().name));
            refused.get_or_insert(error.to_string());
        }
        (!adapters.is_empty(), refused)
    }));
    // A driver that brings the question down is one.
    let (driver, refused) = asked.unwrap_or((true, None));
    let cause = (cause.split_once("on an `Err` value: ")).map_or(cause, |(_, error)| error);
    RunError::Graphics {
        driver,
        detail: refused.unwrap_or_else(|| cause.to_string()),
    }
}

/// The rasterizer and the last picture it drew.
pub(crate) struct Processor {
    renderer: VelloCpuRenderer,
    /// RGBA rows of the drawn width, with no padding.
    pixels: Vec<u8>,
    drawn: (u32, u32),
}

impl Default for Processor {
    fn default() -> Processor {
        Processor {
            renderer: VelloCpuRenderer::new(1, 1),
            pixels: Vec::new(),
            drawn: (0, 0),
        }
    }
}

impl Processor {
    /// The scene's pixels, RGBA rows of `width` with no padding.
    pub(crate) fn draw(
        &mut self,
        source: &mut dyn RenderSource,
        width: u32,
        height: u32,
    ) -> Result<&mut [u8], ImageRendererError> {
        // The rasterizer's own limit, checked before the memory is taken.
        if width.max(height) > u32::from(u16::MAX) {
            return Err(ImageRendererError::Target(
                ImageTargetError::DimensionsTooLarge,
            ));
        }
        let row = 4 * width as usize;
        self.drawn = (0, 0);
        self.pixels.resize(row * height as usize, 0);
        let target = ImageBufferTarget {
            data: &mut self.pixels,
            width,
            height,
            bytes_per_row: row,
            format: ImageBufferFormat::Rgba8Unorm,
        };
        self.renderer.render_source_into(source, target)?;
        self.drawn = (width, height);
        Ok(&mut self.pixels)
    }

    /// Writes the last picture into the texture; wgpu runs the write before the next submit,
    /// the toolkit's copy to the screen. Where the sides differ, the part common to both: the
    /// toolkit makes the texture again at the window's newest size and still asks for the older
    /// one when the swap chain is out of date (masonry_winit 0.5, `acquire_surface_texture`).
    pub(crate) fn put(
        &self,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
    ) -> Result<(), TextureRendererError> {
        // Checked here, since wgpu's own complaint would be a panic.
        if texture.format() != wgpu::TextureFormat::Rgba8Unorm {
            return Err(TextureRendererError::Target(
                TextureTargetError::UnsupportedTextureFormat,
            ));
        }
        if !texture.usage().contains(wgpu::TextureUsages::COPY_DST) {
            return Err(TextureRendererError::Target(
                TextureTargetError::InvalidTarget("the window's texture takes no written pixels"),
            ));
        }
        let (width, height) = self.drawn;
        queue.write_texture(
            texture.as_image_copy(),
            &self.pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * width),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: width.min(texture.width()),
                height: height.min(texture.height()),
                depth_or_array_layers: 1,
            },
        );
        Ok(())
    }
}

/// The renderer the toolkit draws every window with; with the processor no Vello is ever made,
/// since the building of its shaders is most of a start without a card.
pub(crate) enum WindowRenderer {
    Card(Card),
    Processor(Box<Processor>, wgpu::Queue),
}

/// Vello, the largest thing a device holds, and what checks its frames: apart from the toolkit, whose
/// first state is never dropped and gives no way to its renderer. `None` once it was let go.
type Card = Rc<RefCell<Option<Box<Checked>>>>;

thread_local! {
    /// The newest one, in the windows' thread.
    static CARD: RefCell<Weak<RefCell<Option<Box<Checked>>>>> =
        const { RefCell::new(Weak::new()) };
}

/// Lets go of the newest Vello and of all that checks its frames: the device is lost, and the toolkit's
/// state that has them draws no more.
pub(crate) fn let_go_of_card() {
    let card = CARD.with_borrow(Weak::upgrade);
    let checked = card.and_then(|card| card.borrow_mut().take());
    drop(checked);
}

/// The error of a drawing by a Vello that was let go.
fn no_card() -> TextureTargetError {
    TextureTargetError::InvalidTarget("the renderer's device is lost")
}

impl WindowRenderer {
    pub(crate) fn of(
        by: DrawnBy,
        adapter: wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
    ) -> Result<WindowRenderer, TextureRendererError> {
        Ok(match by {
            DrawnBy::Card => {
                let checked = Box::new(Checked::new(adapter, device, queue)?);
                let card = Rc::new(RefCell::new(Some(checked)));
                CARD.set(Rc::downgrade(&card));
                WindowRenderer::Card(card)
            }
            // Past the toolkit this one draws nothing until the fallback.
            DrawnBy::Processor | DrawnBy::Window => {
                WindowRenderer::Processor(Box::default(), queue)
            }
        })
    }
}

impl ImageRenderer for WindowRenderer {
    fn supported_image_formats(&self) -> Vec<ImageBufferFormat> {
        match self {
            WindowRenderer::Card(card) => (card.borrow().as_ref())
                .map_or_else(Vec::new, |card| card.vello.supported_image_formats()),
            WindowRenderer::Processor(processor, _) => processor.renderer.supported_image_formats(),
        }
    }

    fn render_source_into(
        &mut self,
        source: &mut dyn RenderSource,
        target: ImageBufferTarget<'_>,
    ) -> Result<(), ImageRendererError> {
        match self {
            WindowRenderer::Card(card) => match card.borrow_mut().as_mut() {
                Some(card) => card.vello.render_source_into(source, target),
                None => Err(ImageRendererError::backend(no_card())),
            },
            WindowRenderer::Processor(processor, _) => {
                processor.renderer.render_source_into(source, target)
            }
        }
    }
}

impl TextureRenderer for WindowRenderer {
    type TextureTarget = TextureViewTarget;

    fn create(
        adapter: wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
    ) -> Result<Self, TextureRendererError> {
        let by = chosen(&adapter.get_info());
        WindowRenderer::of(by, adapter, device, queue)
    }

    fn supported_texture_formats(&self) -> Vec<wgpu::TextureFormat> {
        match self {
            WindowRenderer::Card(card) => (card.borrow().as_ref())
                .map_or_else(Vec::new, |card| card.vello.supported_texture_formats()),
            WindowRenderer::Processor(..) => vec![wgpu::TextureFormat::Rgba8Unorm],
        }
    }

    /// Where the device is lost by the end of the drawing, this leaves by unwinding: the toolkit holds
    /// the swap chain's picture, which wgpu gives back only so, and the drop of a swap chain that keeps
    /// one panics on Vulkan. No panic hook is called; `app::again` catches it.
    fn render_source_into_texture(
        &mut self,
        source: &mut dyn RenderSource,
        target: TextureViewTarget,
    ) -> Result<(), TextureRendererError> {
        let drawn = match self {
            WindowRenderer::Card(card) => match card.borrow_mut().as_mut() {
                Some(card) => Ok(screened(source, |source| card.draw(source, target))),
                None => Err(no_card()),
            },
            // Only the accessibility step gets here; an error keeps the toolkit from presenting.
            WindowRenderer::Processor(..) if past_the_toolkit() => {
                Err(TextureTargetError::InvalidTarget(
                    "the window is drawn past the toolkit: no fault, nothing to show here",
                ))
            }
            WindowRenderer::Processor(processor, queue) => Ok(screened(source, |source| {
                timed(|| {
                    processor
                        .draw(source, target.width, target.height)
                        .map_err(texture_error)?;
                    processor.put(queue, target.view.texture())
                })
            })),
        };
        if LOSE_IN_FRAME.swap(false, Ordering::Relaxed) {
            // No poll: it would give the picture back before the thread unwinds.
            destroyed();
        }
        if lost() {
            std::panic::resume_unwind(Box::new(LostFrame));
        }
        kept(drawn.map_err(TextureRendererError::Target)?)
    }

    /// The toolkit never asks for a texture of the renderer's own; the processor makes none.
    fn render_source_texture(
        &mut self,
        source: &mut dyn RenderSource,
        width: u32,
        height: u32,
    ) -> Result<wgpu::Texture, TextureRendererError> {
        match self {
            WindowRenderer::Card(card) => match card.borrow_mut().as_mut() {
                Some(card) => card.vello.render_source_texture(source, width, height),
                None => Err(TextureRendererError::Target(no_card())),
            },
            WindowRenderer::Processor(..) => Err(TextureRendererError::Target(
                TextureTargetError::InvalidTarget("the processor draws into a texture given to it"),
            )),
        }
    }
}

fn texture_error(error: ImageRendererError) -> TextureRendererError {
    match error {
        ImageRendererError::Content(error) => TextureRendererError::Content(error),
        ImageRendererError::Unsupported(error) => TextureRendererError::Unsupported(error),
        ImageRendererError::Target(ImageTargetError::DimensionsTooLarge) => {
            TextureRendererError::Target(TextureTargetError::DimensionsTooLarge)
        }
        other => TextureRendererError::backend(other),
    }
}

/// The most bytes of a report's snapshot as RGBA: deflate's worst growth
/// is 12.5 %, so its PNG stays under the report service's 10,000,000 bytes.
pub(crate) const SHOT_BYTES: u64 = 8_000_000;

/// The snapshot's width and height for a window of `width × height` physical pixels: the same,
/// or both sides by one factor so the RGBA holds at most [`SHOT_BYTES`], each rounded down.
pub(crate) fn shot_size(width: u32, height: u32) -> (u32, u32) {
    let bytes = 4 * u64::from(width) * u64::from(height);
    if bytes <= SHOT_BYTES {
        return (width, height);
    }
    let factor = (SHOT_BYTES as f64 / bytes as f64).sqrt();
    let side = |n: u32| ((f64::from(n) * factor).floor() as u32).max(1);
    (side(width), side(height))
}

/// A window's snapshot: its own scene drawn again by the processor, as
/// the toolkit composes a frame ([`composed`]): its width, height and RGBA rows with no padding,
/// straight alpha (`ImageBufferFormat::Rgba8Unorm`, imaging 0.0.2: "Unpremultiplied RGBA8").
/// Always at the window's own scale and size, however large: the sides of a page's pieces are whole
/// pixels there alone (`surface::piece_rect`), and at another scale the ground shows between
/// neighbors; [`within_bound`] then shrinks the pixels. The tree update `redraw` returns is
/// dropped: the Window takes a snapshot only when no pass is pending, so the update holds nothing
/// the window's own frame has not given.
pub(crate) fn snapshot(
    root: &mut masonry::app::RenderRoot,
    base: masonry::peniko::Color,
    processor: &mut Processor,
) -> Result<(u32, u32, Vec<u8>), ImageRendererError> {
    let (layers, _) = root.redraw();
    let size = root.size();
    let (width, height) = (size.width, size.height);
    let mut scene = composed(&layers, base, root.scale_factor(), width, height);
    let pixels = processor.draw(&mut scene, width, height)?;
    Ok((width, height, pixels.to_vec()))
}

/// A snapshot within [`SHOT_BYTES`]: as it is, or shrunk to [`shot_size`].
pub(crate) fn within_bound(width: u32, height: u32, rgba: Vec<u8>) -> (u32, u32, Vec<u8>) {
    let (w, h) = shot_size(width, height);
    if (w, h) == (width, height) {
        return (width, height, rgba);
    }
    (w, h, shrunk(width, height, &rgba, w, h))
}

/// The source pixels that the target pixel `at` covers, on an axis of `from` source and `to`
/// target pixels (`to <= from`), each with the length covered in `1 / to` of a source pixel.
fn covered(at: u32, from: u32, to: u32) -> impl Iterator<Item = (usize, u64)> {
    let (from, to) = (u64::from(from), u64::from(to));
    let low = u64::from(at) * from;
    let high = low + from;
    (low / to..high.div_ceil(to))
        .map(move |n| (n as usize, high.min((n + 1) * to) - low.max(n * to)))
}

/// Straight-alpha RGBA rows of `width × height` shrunk to `w × h`: each pixel the mean of the
/// source pixels it covers, weighted by the covered area, and the colors by alpha too, so that a
/// transparent pixel adds none. Exact integer sums; the rows are shared among the cores.
pub(crate) fn shrunk(width: u32, height: u32, rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    let row = 4 * w as usize;
    let mut out = vec![0; row * h as usize];
    if out.is_empty() {
        return out;
    }
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let band = (h as usize).div_ceil(threads);
    let whole = u64::from(width) * u64::from(height);
    let mean = |sum: u64, by: u64| (sum + by / 2).checked_div(by).unwrap_or(0) as u8;
    let pixel = |tx: u32, ty: u32| {
        let mut sums = [0u64; 4];
        for (y, high) in covered(ty, height, h) {
            for (x, wide) in covered(tx, width, w) {
                let at = 4 * (y * width as usize + x);
                if let Some(&[r, g, b, a]) = rgba.get(at..at + 4) {
                    let weight = wide * high * u64::from(a);
                    for (sum, c) in sums.iter_mut().zip([r, g, b]) {
                        *sum += weight * u64::from(c);
                    }
                    sums[3] += weight;
                }
            }
        }
        let [r, g, b, a] = sums;
        [mean(r, a), mean(g, a), mean(b, a), mean(a, whole)]
    };
    std::thread::scope(|scope| {
        for (n, rows) in out.chunks_mut(band * row).enumerate() {
            scope.spawn(move || {
                for (ty, line) in ((n * band) as u32..).zip(rows.chunks_exact_mut(row)) {
                    for (tx, target) in (0..).zip(line.as_chunks_mut::<4>().0) {
                        *target = pixel(tx, ty);
                    }
                }
            });
        }
    });
    out
}

/// The snapshot's PNG: 8-bit RGBA (ISO/IEC 15948, color type 6), no interlace.
pub(crate) fn shot_png(
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<Vec<u8>, png::EncodingError> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(rgba))?;
    Ok(bytes)
}

/// The snapshot's thumbnail, `side` pixels wide (aspect kept, at least 1 high): each pixel the
/// mean of the source pixels whose top left corner falls in it.
pub(crate) fn thumbnail(width: u32, height: u32, rgba: &[u8], side: u32) -> (u32, u32, Vec<u8>) {
    let (w, h) = (side.clamp(1, width.max(1)), height.max(1));
    let h = ((u64::from(h) * u64::from(w)).div_ceil(u64::from(width.max(1))) as u32).max(1);
    let mut sums = vec![[0u64; 5]; (w * h) as usize];
    for y in 0..height {
        let ty = (u64::from(y) * u64::from(h) / u64::from(height)) as u32;
        for x in 0..width {
            let tx = (u64::from(x) * u64::from(w) / u64::from(width)) as u32;
            let at = 4 * (y as usize * width as usize + x as usize);
            let (Some(sum), Some(pixel)) =
                (sums.get_mut((ty * w + tx) as usize), rgba.get(at..at + 4))
            else {
                continue;
            };
            for (s, p) in sum.iter_mut().zip(pixel.iter().chain([&1])) {
                *s += u64::from(*p);
            }
        }
    }
    let pixels = sums
        .iter()
        .flat_map(|&[r, g, b, a, n]| [r, g, b, a].map(|c| (c / n.max(1)) as u8))
        .collect();
    (w, h, pixels)
}

/// The picture of a scene by the card, as [`Checked`] draws a window's frame, without a window; RGBA. An
/// error where there is no card, or where the processor drew the frame in its place.
#[cfg(feature = "testing")]
pub(crate) fn by_card(scene: &mut Scene, width: u32, height: u32) -> Result<Vec<u8>, String> {
    let headless = pollster::block_on(imaging_wgpu::request_headless_device())
        .map_err(|error| format!("there is no card: {error}"))?;
    let (device, queue) = (headless.device.clone(), headless.queue.clone());
    if headless.adapter.get_info().device_type == wgpu::DeviceType::Cpu {
        return Err("there is no card, only the system's software adapter".to_string());
    }
    let texture = checked::window_texture(&device, width, height);
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let mut checked = Checked::new(headless.adapter, headless.device, headless.queue)
        .map_err(|error| error.to_string())?;
    checked
        .draw(scene, TextureViewTarget::new(&view, width, height))
        .map_err(|error| error.to_string())?;
    if checked.by_processor() {
        return Err("the card left the frame empty, the processor drew it".to_string());
    }
    checked::pixels(&device, &queue, &texture)
}

/// A test's own graphics device, one at a time in the program: the software driver of Linux (Mesa
/// 26.2.4, lavapipe) crashes now and then when two threads make and drop their devices together (20
/// of 2845 runs of the two tests below; none of 3073 one after the other). Bind both parts: the
/// guard goes after the device and all that is made of it. It comes with no loss marked: the mark is
/// the program's, and one left by a test before would unwind this one's frame.
#[cfg(test)]
pub(crate) fn one_device() -> (
    std::sync::MutexGuard<'static, ()>,
    imaging_wgpu::HeadlessDevice,
) {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    forget_device();
    LOST.store(0, Ordering::Release);
    let headless = pollster::block_on(imaging_wgpu::request_headless_device())
        .expect("an adapter and its device");
    (one, headless)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use imaging_wgpu::wgpu::{self, Backend, DeviceType};
    use imaging_wgpu::{TextureRenderer, TextureViewTarget};
    use masonry::imaging::Painter;
    use masonry::imaging::record::Scene;
    use masonry::kurbo::Rect;
    use masonry::peniko::Color;

    use super::{
        DrawnBy, LostFrame, WindowRenderer, after_a_loss, drawn_by, forget_device, lost, mark_lost,
        no_picture, one_device, set_past_the_toolkit, take_refused, watch, without_opengl,
    };

    /// The renderer of the processor on a device, and a texture's view it draws into.
    fn on_a_texture(headless: imaging_wgpu::HeadlessDevice) -> (WindowRenderer, wgpu::TextureView) {
        let texture = headless.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 16,
                height: 16,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let renderer = WindowRenderer::of(
            DrawnBy::Processor,
            headless.adapter,
            headless.device,
            headless.queue,
        );
        (renderer.expect("the renderer"), view)
    }

    /// a frame whose device is lost leaves by unwinding, by which alone the swap chain gets
    /// its picture back; one on a living device returns, a refused one too.
    #[test]
    fn a_frame_on_a_lost_device_unwinds() {
        /// What the toolkit holds over the drawing, as wgpu's picture of the swap chain.
        struct Picture<'a>(&'a std::cell::Cell<Option<bool>>);
        impl Drop for Picture<'_> {
            fn drop(&mut self) {
                self.0.set(Some(std::thread::panicking()));
            }
        }
        let (_one, headless) = one_device();
        let number = watch(&headless.device, &headless.queue, || {}, || {});
        let (mut renderer, view) = on_a_texture(headless);
        let mut frame = |rect: Rect| {
            let mut scene = Scene::new();
            Painter::new(&mut scene).fill_rect(rect, Color::BLACK);
            let unwound = std::cell::Cell::new(None);
            let left = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _picture = Picture(&unwound);
                let target = TextureViewTarget::new(&view, 16, 16);
                renderer.render_source_into_texture(&mut scene, target)
            }));
            let of_the_loss = left.as_ref().is_err_and(|cause| cause.is::<LostFrame>());
            (
                left.is_ok_and(|drawn| drawn.is_ok()),
                of_the_loss,
                unwound.get(),
            )
        };
        let good = Rect::new(4.0, 4.0, 8.0, 8.0);
        let refused = Rect::new(8.0, 8.0, 4.0, 4.0);
        assert_eq!(frame(good), (true, false, Some(false)));
        assert_eq!(frame(refused), (true, false, Some(false)));
        assert!(take_refused().is_some(), "kept for the logs");
        mark_lost(number, "Unknown", "");
        assert_eq!(frame(good), (false, true, Some(true)));
        assert_eq!(frame(refused), (false, true, Some(true)));
        assert_eq!(take_refused(), None, "a loss is no refusal");
        forget_device();
    }

    /// a scene the library refuses is no error to the toolkit, its reason kept for the
    /// log and taken once; past the toolkit the error stays, to keep it from presenting.
    #[test]
    fn a_refused_frame_is_kept() {
        let (_one, headless) = one_device();
        let (mut renderer, view) = on_a_texture(headless);
        let mut scene = Scene::new();
        Painter::new(&mut scene).fill_rect(Rect::new(8.0, 8.0, 4.0, 4.0), Color::BLACK);
        let mut frame = || {
            renderer.render_source_into_texture(&mut scene, TextureViewTarget::new(&view, 16, 16))
        };

        frame().expect("the toolkit is to present");
        let why = take_refused().expect("the reason");
        assert!(why.contains("inverted rectangle"), "{why}");
        assert_eq!(take_refused(), None);

        // The flag is the program's, and no other test draws by the processor into a texture.
        set_past_the_toolkit(true);
        let past = frame();
        set_past_the_toolkit(false);
        assert!(past.is_err(), "{past:?}");
        assert_eq!(take_refused(), None);
    }

    /// an error of the graphics ends nothing: each text asks for one frame, and no more
    /// than 16 of them a run.
    #[test]
    fn an_error_of_the_graphics_asks_for_one_frame() {
        let (_one, headless) = one_device();
        let most = headless.device.limits().max_texture_dimension_2d;
        let asked = |over: std::ops::RangeInclusive<u32>| {
            let frames = Arc::new(AtomicUsize::new(0));
            let count = frames.clone();
            let again = move || {
                count.fetch_add(1, Ordering::Relaxed);
            };
            watch(&headless.device, &headless.queue, again, || {});
            for by in over {
                for _ in 0..2 {
                    let _ = headless.device.create_texture(&wgpu::TextureDescriptor {
                        label: None,
                        size: wgpu::Extent3d {
                            width: most + by,
                            height: 1,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        usage: wgpu::TextureUsages::COPY_DST,
                        view_formats: &[],
                    });
                }
            }
            frames.load(Ordering::Relaxed)
        };
        assert_eq!(asked(1..=1), 1, "the same error twice");
        assert_eq!(asked(1..=17), 16);
    }

    /// the loss is the newest device's alone, and one dropped in peace is no loss.
    #[test]
    fn a_loss_is_the_newest_devices() {
        let (_one, older) = one_device();
        let another = || {
            pollster::block_on(imaging_wgpu::request_headless_device())
                .expect("an adapter and its device")
        };
        let watched =
            |of: &imaging_wgpu::HeadlessDevice| watch(&of.device, &of.queue, || {}, || {});
        let first = watched(&older);
        assert!(!lost(), "no word came");
        let newer = another();
        let second = watched(&newer);
        mark_lost(first, "Unknown", "a late word");
        assert!(!lost(), "the older one's word");
        mark_lost(second, "Unknown", "");
        assert!(lost(), "the newer one's");

        let peaceful = another();
        watched(&peaceful);
        assert!(!lost(), "another device is there");
        peaceful.device.destroy();
        let _ = peaceful.device.poll(wgpu::PollType::wait_indefinitely());
        assert!(!lost(), "dropped in peace");
        forget_device();
    }

    /// the surface is set up again after a long frame with no picture, never past the
    /// toolkit, and a new frame is asked for where none was since the last good one.
    #[test]
    fn when_the_surface_is_set_up_again() {
        let long = Duration::from_millis(1000);
        let at_once = Duration::from_millis(5);
        // (the time, drawn, past the toolkit, asked already), what follows
        let cases = [
            ((long, false, false, false), Some(true)),
            ((long, false, false, true), Some(false)),
            (
                (Duration::from_millis(900), false, false, false),
                Some(true),
            ),
            ((Duration::from_millis(899), false, false, false), None),
            ((at_once, false, false, false), None),
            ((long, true, false, false), None),
            ((long, false, true, false), None),
        ];
        for ((took, drawn, past, asked), then) in cases {
            let got = no_picture(took, drawn, past, asked);
            assert_eq!(got, then, "{took:?} {drawn} {past} {asked}");
        }
    }

    /// the software adapter alone goes to the processor, straight
    /// to the window only where it is Windows' own by DX12; a card built in or virtual stays the
    /// card's; the environment's word wins, an unknown one counts as none, as `window` does off
    /// Windows. after a loss, straight to the window only where it was so before.
    #[test]
    fn who_draws() {
        let (card, processor, window) = (DrawnBy::Card, DrawnBy::Processor, DrawnBy::Window);
        for (by, past, then) in [
            (window, true, window),
            (window, false, processor),
            (processor, true, processor),
            (processor, false, processor),
            (card, true, card),
            (card, false, card),
        ] {
            assert_eq!(after_a_loss(by, past), then, "{by:?}, past before: {past}");
        }
        let systems = [
            (Backend::Dx12, true),
            (Backend::Vulkan, true),
            (Backend::Vulkan, false),
            (Backend::Metal, false),
            (Backend::Gl, false),
        ];
        for (backend, windows) in systems {
            let by = |kind, asked| drawn_by(kind, backend, windows, asked);
            let alone = if (backend, windows) == (Backend::Dx12, true) {
                DrawnBy::Window
            } else {
                DrawnBy::Processor
            };
            for (kind, unasked) in [
                (DeviceType::Cpu, alone),
                (DeviceType::DiscreteGpu, DrawnBy::Card),
                (DeviceType::IntegratedGpu, DrawnBy::Card),
                (DeviceType::VirtualGpu, DrawnBy::Card),
                (DeviceType::Other, DrawnBy::Card),
            ] {
                let at = format!("{kind:?} by {backend:?}, Windows: {windows}");
                assert_eq!(by(kind, None), unasked, "{at}");
                assert_eq!(by(kind, Some("gpu")), unasked, "{at}, an unknown word");
                assert_eq!(by(kind, Some("card")), DrawnBy::Card, "{at}");
                assert_eq!(by(kind, Some("processor")), DrawnBy::Processor, "{at}");
                let window = if windows { DrawnBy::Window } else { unasked };
                assert_eq!(by(kind, Some("window")), window, "{at}, `window`");
            }
        }
    }

    /// Rectangles filled one after another on the base, each `(x0, y0, x1, y1)`, logical, and
    /// its RGBA.
    pub(super) struct Blocks(Vec<([f64; 4], [u8; 4])>);

    /// two opaque squares and a half-transparent one over both.
    const BLOCKS: [([f64; 4], [u8; 4]); 3] = [
        ([10.0, 10.0, 40.0, 40.0], [200, 0, 0, 255]),
        ([50.0, 10.0, 80.0, 40.0], [0, 0, 220, 255]),
        ([25.0, 25.0, 65.0, 55.0], [0, 160, 0, 128]),
    ];

    impl masonry::core::Widget for Blocks {
        type Action = masonry::core::NoAction;

        fn register_children(&mut self, _: &mut masonry::core::RegisterCtx<'_>) {}

        fn measure(
            &mut self,
            _: &mut masonry::core::MeasureCtx<'_>,
            _: &masonry::core::PropertiesRef<'_>,
            _: masonry::kurbo::Axis,
            _: masonry::layout::LenReq,
            _: Option<masonry::layout::Length>,
        ) -> masonry::layout::Length {
            use masonry::layout::AsUnit;
            100.0.px()
        }

        fn layout(
            &mut self,
            _: &mut masonry::core::LayoutCtx<'_>,
            _: &masonry::core::PropertiesRef<'_>,
            _: masonry::kurbo::Size,
        ) {
        }

        fn paint(
            &mut self,
            _: &mut masonry::core::PaintCtx<'_>,
            _: &masonry::core::PropertiesRef<'_>,
            painter: &mut masonry::imaging::Painter<'_>,
        ) {
            for &([x0, y0, x1, y1], [r, g, b, a]) in &self.0 {
                let color = masonry::peniko::Color::from_rgba8(r, g, b, a);
                painter.fill_rect(masonry::kurbo::Rect::new(x0, y0, x1, y1), color);
            }
        }

        fn accessibility_role(&self) -> masonry::accesskit::Role {
            masonry::accesskit::Role::Group
        }

        fn accessibility(
            &mut self,
            _: &mut masonry::core::AccessCtx<'_>,
            _: &masonry::core::PropertiesRef<'_>,
            _: &mut masonry::accesskit::Node,
        ) {
        }

        fn children_ids(&self) -> masonry::core::ChildrenIds {
            masonry::core::ChildrenIds::new()
        }
    }

    /// A harness of `blocks` in a window of `width × height` logical at `scale`, white.
    fn harness(
        blocks: Vec<([f64; 4], [u8; 4])>,
        width: u32,
        height: u32,
        scale: f64,
    ) -> masonry_testing::TestHarness<Blocks> {
        let mut params = masonry_testing::TestHarnessParams::default();
        params.window_size = (width, height).into();
        params.scale_factor = scale;
        params.background_color = masonry::peniko::Color::WHITE;
        let root = masonry::core::NewWidget::new(Blocks(blocks));
        let properties = crate::testing::default_property_set();
        masonry_testing::TestHarness::create_with(properties, root, params)
    }

    pub(super) fn harness_of_t14(
        width: u32,
        height: u32,
        scale: f64,
    ) -> masonry_testing::TestHarness<Blocks> {
        harness(BLOCKS.to_vec(), width, height, scale)
    }




    #[test]
    fn a_shrunk_snapshot_has_no_lines_between_pieces() {
        use masonry::peniko::Color;
        const TINT: [u8; 4] = [90, 130, 170, 255];
        // 256 physical pixels a side, 8 × 6 of them over 2000 × 1500.
        let pieces = (0..48).map(|n| {
            let (x, y) = (f64::from(n % 8) * 128.0, f64::from(n / 8) * 128.0);
            ([x, y, x + 128.0, y + 128.0], TINT)
        });
        let mut harness = harness(pieces.collect(), 1_000, 750, 2.0);
        let mut processor = super::Processor::default();
        let (width, height, rgba) =
            super::snapshot(harness.render_root(), Color::WHITE, &mut processor).expect("drawn");
        let (width, height, rgba) = super::within_bound(width, height, rgba);
        assert_eq!((width, height), super::shot_size(2_000, 1_500));
        assert!(width < 2_000);
        let off = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|got| got.iter().zip(TINT).map(|(g, t)| g.abs_diff(t)))
            .max()
            .expect("pixels");
        assert!(off <= 1, "{off} levels off the tint");
    }

    /// the shrinking alone, 5 × 3 to 2 × 2, so a target pixel covers 2.5 × 1.5 source
    /// pixels: the mean by covered area across an edge of two colors, colors weighted by alpha.
    #[test]
    fn the_shrinking_weighs_by_area_and_alpha() {
        let (a, b) = ([200, 0, 0, 255], [0, 0, 220, 255]);
        let (half, none) = ([0, 160, 0, 128], [255, 255, 0, 0]);
        let source = [[a, a, b, b, b], [a, a, b, b, b], [half, none, b, b, b]];
        let got = super::shrunk(5, 3, source.as_flattened().as_flattened(), 2, 2);
        // The parts of the source columns and rows that each target one covers, in halves.
        let columns: [[u32; 5]; 2] = [[2, 2, 1, 0, 0], [0, 0, 1, 2, 2]];
        let rows: [[u32; 3]; 2] = [[2, 1, 0], [0, 1, 2]];
        let mut want = Vec::new();
        for high in rows {
            for wide in columns {
                let (mut color, mut alpha, mut area) = ([0.0; 3], 0.0, 0.0);
                for (line, high) in source.iter().zip(high) {
                    for (&[r, g, b, a], wide) in line.iter().zip(wide) {
                        let part = f64::from(wide * high);
                        for (sum, c) in color.iter_mut().zip([r, g, b]) {
                            *sum += part * f64::from(a) * f64::from(c);
                        }
                        alpha += part * f64::from(a);
                        area += part;
                    }
                }
                want.extend(color.map(|sum| (sum / alpha).round() as u8));
                want.push((alpha / area).round() as u8);
            }
        }
        assert_eq!(got, want);
        // A half-transparent pixel beside a transparent one keeps its color at half its alpha;
        // two transparent ones give a transparent one.
        let two = |x: [u8; 4], y: [u8; 4]| super::shrunk(2, 1, [x, y].as_flattened(), 1, 1);
        assert_eq!(two(half, none), [0, 160, 0, 64]);
        assert_eq!(two(none, none), [0, 0, 0, 0]);
    }

    /// the snapshot at scale 2 has the window's physical size; a pixel of
    /// each square, of the base and of the half-transparent square over a square and over the
    /// base equal values the test computes (straight alpha, `src·α + dst·(1 − α)`); the PNG
    /// decodes to the same pixels; a window whose RGBA would pass 8,000,000 bytes gives one
    /// within it, its aspect kept.
    #[test]
    fn t14_the_snapshot() {
        use masonry::peniko::Color;
        let mut harness = harness_of_t14(100, 70, 2.0);
        let mut processor = super::Processor::default();
        let (width, height, rgba) =
            super::snapshot(harness.render_root(), Color::WHITE, &mut processor).expect("drawn");
        assert_eq!((width, height), (200, 140));
        assert_eq!(rgba.len(), 4 * 200 * 140);
        let at = |x: f64, y: f64| {
            let (x, y) = ((x * 2.0) as usize, (y * 2.0) as usize);
            let i = 4 * (y * width as usize + x);
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        };
        let over = |src: [u8; 4], dst: [u8; 3]| {
            let a = f64::from(src[3]) / 255.0;
            let mix = |s: u8, d: u8| (f64::from(s) * a + f64::from(d) * (1.0 - a)).round() as u8;
            [
                mix(src[0], dst[0]),
                mix(src[1], dst[1]),
                mix(src[2], dst[2]),
                255,
            ]
        };
        let [(_, red), (_, blue), (_, green)] = BLOCKS;
        let expected = [
            ((5.0, 5.0), [255, 255, 255, 255]),
            ((15.0, 15.0), red),
            ((75.0, 15.0), blue),
            ((35.0, 35.0), over(green, [200, 0, 0])),
            ((60.0, 35.0), over(green, [0, 0, 220])),
            ((35.0, 50.0), over(green, [255, 255, 255])),
        ];
        for ((x, y), want) in expected {
            let got = at(x, y);
            let near = got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 2);
            assert!(near, "({x}, {y}): {got:?}, computed {want:?}");
        }

        // Over a transparent base the half-transparent square stays as painted: straight alpha,
        // not premultiplied (that would read 80 for 160).
        let (_, _, clear) =
            super::snapshot(harness.render_root(), Color::TRANSPARENT, &mut processor)
                .expect("drawn");
        let i = 4 * (100 * width as usize + 70);
        let got = [clear[i], clear[i + 1], clear[i + 2], clear[i + 3]];
        let near = got.iter().zip(green).all(|(g, w)| g.abs_diff(w) <= 2);
        assert!(near, "over nothing: {got:?}, painted {green:?}");

        let png = super::shot_png(width, height, &rgba).expect("the PNG");
        let mut reader = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .expect("it decodes");
        let mut decoded = vec![0; reader.output_buffer_size().expect("its size")];
        let info = reader.next_frame(&mut decoded).expect("its frame");
        assert_eq!((info.width, info.height), (width, height));
        assert!(decoded == rgba, "the PNG holds the same pixels");

        let mut harness = harness_of_t14(2_000, 1_500, 2.0);
        let (width, height, rgba) =
            super::snapshot(harness.render_root(), Color::WHITE, &mut processor).expect("drawn");
        let (width, height, rgba) = super::within_bound(width, height, rgba);
        assert!(rgba.len() as u64 <= super::SHOT_BYTES && rgba.len() > 7_900_000);
        assert_eq!(rgba.len(), 4 * width as usize * height as usize);
        let aspect = f64::from(width) / f64::from(height);
        assert!(
            (aspect - 4_000.0 / 3_000.0).abs() < 2.0 / f64::from(height),
            "{width} × {height}"
        );
    }

    /// A person's own backends are kept after a loss on Windows, but never OpenGL.
    #[test]
    fn no_opengl_after_a_loss_on_windows() {
        let table = [
            (None, "vulkan,dx12"),
            (Some("gl,vulkan,dx12"), "vulkan,dx12"),
            (Some("vulkan,gl"), "vulkan"),
            (Some("dx12"), "dx12"),
            (Some("gl"), "vulkan,dx12"),
        ];
        for (asked, left) in table {
            let backends = asked.map(wgpu::Backends::from_comma_list);
            assert_eq!(without_opengl(backends), left, "{asked:?}");
        }
    }
}
