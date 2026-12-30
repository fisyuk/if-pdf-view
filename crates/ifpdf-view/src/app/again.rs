//! The windows drawn again after the graphics device is lost.
//! The toolkit makes its device once and lets nobody renew it (masonry_winit 0.5), so its first
//! state lives on without drawing: it owns the windows, their widgets and the channel of their
//! signals. A second state, [`Second`], has the new device, and windows of its own that nobody sees,
//! the stand-ins. For a redraw a real window is lent to it in the place of its stand-in, so the
//! toolkit's own drawing puts the frame into the real window and tells its assistive programs. At the
//! next loss the second state goes whole and another is made.

use std::any::Any;
use std::collections::HashMap;
#[cfg(target_os = "windows")]
use std::ffi::OsString;
use std::mem::{replace, swap, take};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[cfg(target_os = "windows")]
use imaging_wgpu::wgpu;
use imaging_wgpu::wgpu::{DeviceType, PresentMode};
use masonry::app::{RenderRoot, RenderRootOptions, WindowSizePolicy};
use masonry::core::{ErasedAction, NewWidget, TextEvent, WidgetId, WindowEvent as RootEvent};
use masonry::theme::default_property_set;
use masonry::widgets::SizedBox;
use masonry_winit::app::{
    AppDriver, DriverCtx, MasonryState, MasonryUserEvent, NewWindow, WgpuContext, Window, WindowId,
};
use masonry_winit::winit::dpi::PhysicalSize;
use masonry_winit::winit::event::WindowEvent;
use masonry_winit::winit::event_loop::ActiveEventLoop;
use masonry_winit::winit::window::{Window as SystemWindow, WindowId as HandleId};
use tracing::Level;

use super::{Application, Driver, Signal, in_colors, send};
use crate::RunError;
use crate::renderer::{self, LostFrame, WindowRenderer};

/// The span in which losses add up: Windows itself stops the computer after 5 resets in 60 s
/// (<https://learn.microsoft.com/en-us/windows-hardware/drivers/display/tdr-registry-keys>).
const SPAN: Duration = Duration::from_secs(60);

/// The loss within [`SPAN`] from which on the processor draws, for a card may die by our shaders, and
/// the one that ends the program.
const BY_PROCESSOR: usize = 3;
const LAST: usize = 5;

/// When a device is asked for, after the loss.
const TRIES: [Duration; 4] = [
    Duration::ZERO,
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(7),
];

/// What follows a loss.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Next {
    /// A device is asked for now; `processor`: whatever the adapter is, the processor draws.
    Make { processor: bool },
    /// Nothing before this.
    Wait(Instant),
    /// The program ends: the devices die one after another, or there is none.
    End,
}

/// The losses of the program's life and the tries after the last one.
#[derive(Debug, Default)]
pub(super) struct Losses {
    /// Those within [`SPAN`] of the last one, it too.
    recent: Vec<Instant>,
    /// From when the tries for a device are counted.
    since: Option<Instant>,
    /// How many of them gave none.
    failed: usize,
    /// The processor draws from now on.
    processor: bool,
    /// No try gives a device any more: for a check ([`Lose::Last`]).
    barred: bool,
}

impl Losses {
    /// A device was lost `at` this moment.
    pub(super) fn lost(&mut self, at: Instant) {
        self.recent
            .retain(|before| at.saturating_duration_since(*before) < SPAN);
        self.recent.push(at);
        self.processor |= self.recent.len() >= BY_PROCESSOR;
        self.anew(at);
    }

    /// Another device is asked for from `at` on; by itself this is no loss.
    fn anew(&mut self, at: Instant) {
        self.since = Some(at);
        self.failed = 0;
    }

    /// A try gave no device.
    pub(super) fn failed(&mut self) {
        self.failed += 1;
    }

    /// What to do `now`, with no device there.
    pub(super) fn next(&self, now: Instant) -> Next {
        let (Some(since), Some(after)) = (self.since, TRIES.get(self.failed)) else {
            return Next::End;
        };
        if self.recent.len() >= LAST {
            return Next::End;
        }
        let at = since + *after;
        if now < at {
            return Next::Wait(at);
        }
        Next::Make {
            processor: self.processor,
        }
    }
}

/// Whether a graphics card draws the windows, by the adapters of the devices.
#[derive(Debug, Default)]
pub(super) struct Cards {
    at_start: bool,
    now: Option<bool>,
}

impl Cards {
    /// The windows have a new device on an adapter of this kind.
    pub(super) fn met(&mut self, kind: DeviceType) {
        let card = kind != DeviceType::Cpu;
        if self.now.replace(card).is_none() {
            self.at_start = card;
        }
    }

    /// Whether software draws in the place of the card of the start.
    fn away(&self) -> bool {
        self.at_start && self.now == Some(false)
    }
}

/// When a card is looked for, after the loss: during the change of its driver it is gone for a while.
const LOOKS: [Duration; 6] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(20),
    Duration::from_secs(40),
    Duration::from_secs(80),
];

/// The look for a card, while software draws in the place of the one the run began with.
#[derive(Debug, Default)]
pub(super) struct Search {
    /// The loss it is to follow, until there is a device again.
    after: Option<Instant>,
    /// Set by its thread, which ends once this is dropped.
    found: Option<Arc<AtomicBool>>,
}

impl Search {
    /// A device was lost `at` this moment: what was looked for until now is over.
    fn lost(&mut self, at: Instant) {
        *self = Search {
            after: Some(at),
            found: None,
        };
    }

    /// There is a device after the loss. Where the card is `away`, a thread asks for it by [`LOOKS`]
    /// and turns the event loop by `wake`; nobody waits for it, not even the program's end.
    fn begin(&mut self, away: bool, wake: impl Fn() + Send + 'static) {
        let Some(after) = self.after.take().filter(|_| away) else {
            return;
        };
        let found = Arc::new(AtomicBool::new(false));
        let tells = Arc::downgrade(&found);
        let looks = move || {
            for look in LOOKS {
                let wait = (after + look).checked_duration_since(Instant::now());
                let Some(wait) = wait else {
                    continue;
                };
                std::thread::sleep(wait);
                let Some(found) = tells.upgrade() else {
                    return;
                };
                if catch_unwind(renderer::card_there).unwrap_or(false) {
                    found.store(true, Ordering::Release);
                    wake();
                    return;
                }
            }
        };
        let thread = std::thread::Builder::new().name("card".to_string());
        match thread.spawn(looks) {
            Ok(_) => self.found = Some(found),
            Err(error) => tracing::warn!(%error, "no look for the graphics card"),
        }
    }

    /// Whether the card is there again, once.
    fn take_found(&mut self) -> bool {
        (self.found.take_if(|found| found.load(Ordering::Acquire))).is_some()
    }
}

/// The variable that loses the graphics device on purpose, for a check of what follows: a list of
/// `<how>@<seconds after the start>`, for example `idle@20,frame@60`.
const LOSE: &str = "IFPDF_VIEW_LOSE_GRAPHICS";

/// How the device is lost on purpose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lose {
    /// Between two frames.
    Idle,
    /// Once a frame is drawn, before it is shown.
    Frame,
    /// Between two frames, and no try gives a device after it.
    Last,
}

/// The losses on purpose still to come, the soonest first.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Losing(Vec<(Duration, Lose)>);

impl Losing {
    /// What [`LOSE`] asks for; each word it does not know is a line in the log and nothing else.
    pub(super) fn asked() -> Losing {
        let Ok(words) = std::env::var(LOSE) else {
            return Losing::default();
        };
        let (losing, unknown) = Losing::of(&words);
        for word in unknown {
            tracing::warn!(
                word,
                "{LOSE} takes `idle@<seconds>`, `frame@<seconds>` and `none@<seconds>`; ignored"
            );
        }
        losing
    }

    fn of(words: &str) -> (Losing, Vec<&str>) {
        let (mut losses, mut unknown) = (Vec::new(), Vec::new());
        for word in words
            .split(',')
            .map(str::trim)
            .filter(|word| !word.is_empty())
        {
            let (how, at) = word.split_once('@').unwrap_or((word, ""));
            let how = match how {
                "idle" => Some(Lose::Idle),
                "frame" => Some(Lose::Frame),
                "none" => Some(Lose::Last),
                _ => None,
            };
            match how.zip(at.parse().ok()) {
                Some((how, at)) => losses.push((Duration::from_secs(at), how)),
                None => unknown.push(word),
            }
        }
        losses.sort_by_key(|(at, _)| *at);
        (Losing(losses), unknown)
    }

    /// When the next one comes, after the start.
    fn next(&self) -> Option<Duration> {
        self.0.first().map(|(at, _)| *at)
    }

    /// The next one, if its time has come `now`, after the start.
    fn take(&mut self, now: Duration) -> Option<Lose> {
        self.next()
            .is_some_and(|at| at <= now)
            .then(|| self.0.remove(0).1)
    }
}

/// What a panic carried.
type Cause = Box<dyn Any + Send>;

/// What a call that could meet the card gave; `None` where the lost device ended it. A panic of
/// anything else goes on.
fn settled<T>(called: Result<T, Cause>) -> Option<T> {
    let cause = match called {
        Ok(gave) => return Some(gave),
        Err(cause) => cause,
    };
    if cause.is::<LostFrame>() {
        return None;
    }
    if !renderer::probe() {
        resume_unwind(cause);
    }
    // The panic's own line is in the log by now, and the log goes with a person's report.
    tell("the panic above came from the lost graphics device and did not end the program");
    None
}

fn tell(text: &str) {
    if let Some(log) = crate::program_log::current() {
        log.tell(Level::WARN, text);
    }
}

/// A driver for one call into a toolkit's state: the call's action runs `work`, the only way to the
/// state's windows, and all else goes on to View's own driver, where one is given.
struct With<'a, F> {
    work: Option<F>,
    driver: Option<&'a mut Driver>,
}

impl<F: FnOnce(&mut DriverCtx<'_>)> AppDriver for With<'_, F> {
    fn on_action(
        &mut self,
        id: WindowId,
        ctx: &mut DriverCtx<'_>,
        widget: WidgetId,
        action: ErasedAction,
    ) {
        if let Some(driver) = &mut self.driver {
            driver.on_action(id, ctx, widget, action);
        }
    }

    fn on_async_action(&mut self, id: WindowId, ctx: &mut DriverCtx<'_>, action: ErasedAction) {
        if let Some(work) = self.work.take() {
            work(ctx);
        } else if let Some(driver) = &mut self.driver {
            driver.on_async_action(id, ctx, action);
        }
    }

    fn on_root_text_event(&mut self, id: WindowId, ctx: &mut DriverCtx<'_>, event: TextEvent) {
        if let Some(driver) = &mut self.driver {
            driver.on_root_text_event(id, ctx, event);
        }
    }

    fn on_start(&mut self, state: &mut MasonryState) {
        if let Some(driver) = &mut self.driver {
            driver.on_start(state);
        }
    }

    fn on_close_requested(&mut self, id: WindowId, ctx: &mut DriverCtx<'_>) {
        if let Some(driver) = &mut self.driver {
            driver.on_close_requested(id, ctx);
        }
    }

    fn on_wgpu_ready(&mut self, wgpu: &WgpuContext<'_>) {
        if let Some(driver) = &mut self.driver {
            driver.on_wgpu_ready(wgpu);
        }
    }
}

/// Runs `work` among the windows of `state`, by an action of its window `id`. The call ends by
/// emptying the channel of that state's signals.
fn within(
    state: &mut MasonryState,
    event_loop: &ActiveEventLoop,
    id: WindowId,
    driver: Option<&mut Driver>,
    work: impl FnOnce(&mut DriverCtx<'_>),
) {
    let event = MasonryUserEvent::AsyncAction(id, Box::new(()));
    let work = Some(work);
    state.handle_user_event(event_loop, event, &mut With { work, driver });
}

/// A widgets' tree of no size whose signals nobody hears.
fn empty_root() -> RenderRoot {
    let options = RenderRootOptions {
        default_properties: Arc::new(default_property_set()),
        use_system_fonts: false,
        size_policy: WindowSizePolicy::User,
        size: PhysicalSize::new(0, 0),
        scale_factor: 1.0,
        test_font: None,
    };
    RenderRoot::new(NewWidget::new(SizedBox::empty()), |_| {}, options)
}

/// A window of the second state, which nobody sees.
fn stand_in(id: WindowId) -> NewWindow {
    let attributes = SystemWindow::default_attributes()
        .with_visible(false)
        .with_decorations(false);
    NewWindow::new_with_id(id, attributes, NewWidget::new(SizedBox::empty()).erased())
}

/// Takes the size from the stand-in `id` just made, so that a redraw of it only lets go of its swap
/// chain. Straight to its root: winit's own event would leave macOS's stand-in as one being resized.
fn flat(ctx: &mut DriverCtx<'_>, id: WindowId) -> HandleId {
    let none = RootEvent::Resize(PhysicalSize::new(0, 0));
    ctx.render_root(id).handle_window_event(none);
    ctx.window(id).handle().id()
}

/// What stands for a real window in the second state.
struct StandIn {
    id: WindowId,
    handle: HandleId,
    /// It has a swap chain: the real window was drawn, and had a size.
    drawn: bool,
}

/// `WGPU_BACKEND` with a value of ours; dropped, also by a panic, it is as it was before, so that no
/// program View starts later gets ours: an update starts View itself, perhaps where OpenGL alone draws.
/// The toolkit takes the backends of its instance from this variable and from nothing else
/// (masonry_winit 0.5, `RenderContext::new`).
#[cfg(target_os = "windows")]
struct Backends(Option<OsString>);

#[cfg(target_os = "windows")]
impl Backends {
    const NAME: &str = "WGPU_BACKEND";

    fn only(names: &str) -> Backends {
        let before = std::env::var_os(Self::NAME);
        // SAFETY: `set_var` is "always sound to call on Windows, in single-threaded and multi-threaded
        // programs" (<https://doc.rust-lang.org/std/env/fn.set_var.html>), and this is built
        // for Windows alone.
        #[allow(unsafe_code)]
        unsafe {
            std::env::set_var(Self::NAME, names);
        }
        Backends(before)
    }
}

#[cfg(target_os = "windows")]
impl Drop for Backends {
    fn drop(&mut self) {
        // SAFETY: as in `only`; the documentation of `remove_var` says the same of it
        // (<https://doc.rust-lang.org/std/env/fn.remove_var.html>).
        #[allow(unsafe_code)]
        unsafe {
            match self.0.take() {
                Some(before) => std::env::set_var(Self::NAME, before),
                None => std::env::remove_var(Self::NAME),
            }
        }
    }
}

/// The toolkit's second state, which draws the windows of the first.
pub(super) struct Second {
    state: MasonryState,
    /// The stand-in it was made with, for no window.
    first: WindowId,
    /// By the real window.
    lent: HashMap<WindowId, StandIn>,
}

impl Second {
    /// A second state on a device of its own, with a stand-in for each of the `windows`; `None` where
    /// there is no device. No swap chain of the lost one is left by now: the old one goes first
    /// (<https://learn.microsoft.com/en-us/windows/uwp/gaming/handling-device-lost-scenarios>).
    fn make(
        event_loop: &ActiveEventLoop,
        driver: &mut Driver,
        windows: &[WindowId],
    ) -> Option<Second> {
        let first = WindowId::next();
        let mut half = None;
        let made = catch_unwind(AssertUnwindSafe(|| {
            let state = {
                // For this one call: the toolkit makes its instance in it.
                #[cfg(target_os = "windows")]
                let _backends =
                    Backends::only(renderer::without_opengl(wgpu::Backends::from_env()));
                MasonryState::new::<WindowRenderer>(
                    driver.proxy.clone(),
                    event_loop.owned_display_handle(),
                    vec![stand_in(first)],
                    default_property_set(),
                )
            };
            let state = half.insert(state);
            state.handle_resumed(event_loop, driver);
            within(state, event_loop, first, None, |ctx| {
                flat(ctx, first);
            });
        }));
        let state = match (half, made) {
            (Some(state), Ok(())) => state,
            (half, _) => {
                tell("no graphics device after the loss yet; a panic above is of this try");
                let _ = catch_unwind(AssertUnwindSafe(|| drop(half)));
                renderer::forget_device();
                return None;
            }
        };
        let mut second = Second {
            state,
            first,
            lent: HashMap::new(),
        };
        let stand = catch_unwind(AssertUnwindSafe(|| {
            for id in windows {
                second.stand(event_loop, *id);
            }
        }));
        if stand.is_err() {
            tell("no windows for the graphics after the loss yet; the panic above is of this try");
            second.end(event_loop).for_each(drop);
            renderer::forget_device();
            return None;
        }
        Some(second)
    }

    /// Makes the stand-in of the real window `id`.
    fn stand(&mut self, event_loop: &ActiveEventLoop, id: WindowId) {
        let own = WindowId::next();
        let mut handle = None;
        within(&mut self.state, event_loop, self.first, None, |ctx| {
            ctx.create_window(stand_in(own));
            handle = Some(flat(ctx, own));
        });
        if let Some(handle) = handle {
            let stand = StandIn {
                id: own,
                handle,
                drawn: false,
            };
            self.lent.insert(id, stand);
        }
    }

    /// Draws the window `id` of the state `real`, lent for the time of the call. Swap, redraw and swap
    /// back lie inside one call on `real`, so nothing of it runs while a stand-in is in the window's
    /// place, and the signals of the window's widgets wait in its channel.
    fn redraw(
        &mut self,
        event_loop: &ActiveEventLoop,
        real: &mut MasonryState,
        driver: &mut Driver,
        id: WindowId,
    ) -> Result<(), Cause> {
        if !self.lent.contains_key(&id) {
            catch_unwind(AssertUnwindSafe(|| self.stand(event_loop, id)))?;
        }
        let Some(stand) = self.lent.get_mut(&id) else {
            return Ok(());
        };
        let state = &mut self.state;
        let mut drawn = Ok(());
        within(real, event_loop, id, Some(driver), |ctx| {
            // The stand-in's own id: the window lent keeps the one it has among the real ones.
            let mut exchange = |state: &mut MasonryState| {
                let window: &mut Window = ctx.window(id);
                within(state, event_loop, stand.id, None, |of| {
                    swap(of.window(stand.id), window);
                });
            };
            exchange(state);
            drawn = catch_unwind(AssertUnwindSafe(|| {
                let redraw = WindowEvent::RedrawRequested;
                let nobody = &mut With {
                    work: None::<fn(&mut DriverCtx<'_>)>,
                    driver: None,
                };
                state.handle_window_event(event_loop, stand.handle, redraw, nobody);
            }));
            exchange(state);
            let size = ctx.render_root(id).size();
            stand.drawn = drawn.is_ok() && size.width > 0 && size.height > 0;
        });
        drawn
    }

    /// Tells the assistive programs of the window `id`, which is drawn past the toolkit, what is new:
    /// by a redraw whose renderer refuses to draw. The swap chain it made goes at once.
    #[cfg(target_os = "windows")]
    fn tell(
        &mut self,
        event_loop: &ActiveEventLoop,
        real: &mut MasonryState,
        driver: &mut Driver,
        id: WindowId,
    ) -> Result<(), Cause> {
        let told = self.redraw(event_loop, real, driver, id);
        let Some(stand) = self.lent.get_mut(&id) else {
            return told;
        };
        stand.drawn = false;
        let handle = stand.handle;
        told.and(self.free(event_loop, handle))
    }

    /// Sets the swap chain of the window `id` up again, if it has one.
    fn new_surface(&mut self, id: WindowId) -> Result<(), Cause> {
        let Some(stand) = self.lent.get(&id).filter(|stand| stand.drawn) else {
            return Ok(());
        };
        catch_unwind(AssertUnwindSafe(|| {
            self.state
                .set_present_mode(stand.id, PresentMode::AutoVsync);
        }))
    }

    /// Lets go of the swap chain a stand-in has: a redraw of a window of no size does that.
    fn free(&mut self, event_loop: &ActiveEventLoop, handle: HandleId) -> Result<(), Cause> {
        catch_unwind(AssertUnwindSafe(|| {
            let nobody = &mut With {
                work: None::<fn(&mut DriverCtx<'_>)>,
                driver: None,
            };
            let redraw = WindowEvent::RedrawRequested;
            self.state
                .handle_window_event(event_loop, handle, redraw, nobody);
        }))
    }

    /// The real window `id` is closed: its stand-in goes, whose swap chain holds the system's window.
    fn closed(&mut self, event_loop: &ActiveEventLoop, id: WindowId) -> Result<(), Cause> {
        let Some(stand) = self.lent.remove(&id) else {
            return Ok(());
        };
        let freed = self.free(event_loop, stand.handle);
        let first = self.first;
        within(&mut self.state, event_loop, first, None, |ctx| {
            ctx.close_window(stand.id);
        });
        freed
    }

    /// The end of the state: each swap chain by itself, for a panic in one leaves the others, then
    /// the rest. What each gave.
    fn end(mut self, event_loop: &ActiveEventLoop) -> impl Iterator<Item = Result<(), Cause>> {
        let handles: Vec<HandleId> = self.lent.values().map(|stand| stand.handle).collect();
        let mut ends: Vec<_> = (handles.into_iter())
            .map(|handle| self.free(event_loop, handle))
            .collect();
        ends.push(catch_unwind(AssertUnwindSafe(|| drop(self))));
        ends.into_iter()
    }
}

/// Which of the toolkit's states draws.
pub(super) enum Phase {
    /// The first: no device was lost.
    First,
    /// None: the device is lost, another is not there yet.
    Between,
    Second(Box<Second>),
}

/// How often a window's events ask whether the device is lost.
const PROBE: Duration = Duration::from_secs(1);

impl Application {
    /// Whether the events of the system's window are nobody's: once a device was lost, that of a
    /// stand-in, also of one gone since, whose last events are still to come. Every window of View is
    /// known from the call that makes it (`Driver::learn`).
    pub(super) fn is_nobodys(&self, handle: HandleId) -> bool {
        !matches!(self.phase, Phase::First) && !self.driver.handles.contains_key(&handle)
    }

    /// Whether nothing is drawn now: the device is lost, and another is not there yet.
    pub(super) fn still(&self) -> bool {
        renderer::lost() || matches!(self.phase, Phase::Between)
    }

    /// A call into the toolkit's first state; `false` where the lost device ended it. The driver's
    /// work is done then, for the toolkit draws last. Once the state has no swap chain of its own, it
    /// cannot meet the card, and every panic is a fault of the program.
    pub(super) fn toolkit(&mut self, call: impl FnOnce(&mut MasonryState, &mut Driver)) -> bool {
        let called = catch_unwind(AssertUnwindSafe(|| {
            call(&mut self.state, &mut self.driver);
        }));
        let met = match called {
            Err(cause) if !matches!(self.phase, Phase::First) => resume_unwind(cause),
            called => settled(called).is_none(),
        };
        // The toolkit forgets the windows it was to draw first and show.
        let made = take(&mut self.driver.made);
        if met {
            self.driver.unshown.extend(made);
        }
        !met
    }

    /// The toolkit's redraw of a window, in the colors of the displays under it; `false`: nothing was
    /// drawn, for the device is lost.
    pub(super) fn redraw(&mut self, event_loop: &ActiveEventLoop, handle: HandleId) -> bool {
        if self.still() {
            return false;
        }
        let id = self.driver.handles.get(&handle).copied();
        let areas = id.and_then(|id| Some((id, self.driver.areas.get(&id)?.clone())));
        in_colors(areas, || match &mut self.phase {
            Phase::Second(second) => {
                let Some(id) = id else {
                    return false;
                };
                let drawn = second.redraw(event_loop, &mut self.state, &mut self.driver, id);
                settled(drawn).is_some()
            }
            _ => self.toolkit(|state, driver| {
                state.handle_window_event(event_loop, handle, WindowEvent::RedrawRequested, driver);
            }),
        })
    }

    /// `Application::tell` by the second state; `false`: the first one draws.
    #[cfg(target_os = "windows")]
    pub(super) fn tell_by_second(&mut self, event_loop: &ActiveEventLoop, id: WindowId) -> bool {
        let Phase::Second(second) = &mut self.phase else {
            return false;
        };
        settled(second.tell(event_loop, &mut self.state, &mut self.driver, id));
        true
    }

    /// Sets the swap chain of a window that has one up again, with the mode the toolkit makes its
    /// surfaces with.
    pub(super) fn configure(&mut self, id: WindowId) {
        if self.still() {
            return;
        }
        if let Phase::Second(second) = &mut self.phase {
            settled(second.new_surface(id));
            return;
        }
        self.toolkit(|state, _| state.set_present_mode(id, PresentMode::AutoVsync));
    }

    /// At a window's event: asks now and then whether the device is lost, for a window at rest draws
    /// no frame that would tell.
    pub(super) fn look_for_loss(&mut self) {
        let now = Instant::now();
        let asked = self
            .probed
            .is_some_and(|at| now.saturating_duration_since(at) < PROBE);
        if !asked && !self.still() {
            self.probed = Some(now);
            renderer::probe();
        }
    }

    /// The stand-ins of the windows closed since go.
    pub(super) fn close_stand_ins(&mut self, event_loop: &ActiveEventLoop) {
        for id in take(&mut self.driver.gone) {
            if let Phase::Second(second) = &mut self.phase {
                settled(second.closed(event_loop, id));
            }
        }
    }

    /// The device is lost: what is left of it goes, and the state that drew by it. Then nothing
    /// draws until there is another.
    fn part(&mut self, event_loop: &ActiveEventLoop) {
        renderer::forget_device();
        match replace(&mut self.phase, Phase::First) {
            Phase::First => {
                self.driver.hides = true;
                self.let_go(event_loop);
            }
            Phase::Between => {}
            Phase::Second(second) => {
                for end in second.end(event_loop) {
                    settled(end);
                }
            }
        }
        self.phase = Phase::Between;
    }

    /// The first state's swap chains go, and its renderer: once, at the first loss. The toolkit drops
    /// the swap chain of a window whose widgets have no size, so each window's tree is changed for an
    /// empty one for the time of a redraw. Not by `handle_suspended`: a panic in the middle of its
    /// clearing leaves the others.
    fn let_go(&mut self, event_loop: &ActiveEventLoop) {
        // The signals still in the channel are of the real trees: a frame that panicked left them.
        let any = self.driver.handles.values().next().copied();
        if let Some(id) = any {
            self.signal(event_loop, id, Signal::Settle);
        }
        let windows: Vec<_> = (self.driver.handles.iter())
            .map(|(&handle, &id)| (handle, id))
            .collect();
        for (handle, id) in windows {
            let mut other = empty_root();
            let mut exchange = |of: &mut Application| {
                let driver = Some(&mut of.driver);
                within(&mut of.state, event_loop, id, driver, |ctx| {
                    swap(ctx.render_root(id), &mut other);
                });
            };
            exchange(self);
            self.toolkit(|state, driver| {
                state.handle_window_event(event_loop, handle, WindowEvent::RedrawRequested, driver);
            });
            exchange(self);
        }
        settled(catch_unwind(renderer::let_go_of_card));
    }

    /// Every window drawn again after the device is lost, at one place of the loop's turn and never
    /// inside a call of the toolkit's; when to come again, where there is no device yet.
    pub(super) fn cure(&mut self, event_loop: &ActiveEventLoop) -> Option<Instant> {
        if renderer::take_asked_probe() && !self.still() {
            renderer::probe();
        }
        let started = self.driver.started;
        if !self.still()
            && let Some(how) = self.losing.take(started.elapsed())
        {
            self.lose(event_loop, how);
        }
        loop {
            if renderer::lost() && !matches!(self.phase, Phase::Between) {
                let now = Instant::now();
                self.losses.lost(now);
                self.search.lost(now);
                self.part(event_loop);
            }
            if matches!(self.phase, Phase::Second(_)) && self.search.take_found() {
                tell("a graphics card is there again");
                self.losses.anew(Instant::now());
                self.part(event_loop);
            }
            if !matches!(self.phase, Phase::Between) {
                return self.losing.next().map(|at| started + at);
            }
            let processor = match self.losses.next(Instant::now()) {
                Next::Wait(at) => return Some(at),
                Next::End => {
                    let kept = self.keep_windows(event_loop);
                    self.failed = Some(RunError::GraphicsLost { kept });
                    event_loop.exit();
                    return None;
                }
                Next::Make { processor } => processor,
            };
            if self.losses.barred {
                self.losses.failed();
                continue;
            }
            if processor {
                renderer::draw_by_processor();
            }
            let windows: Vec<_> = self.driver.handles.values().copied().collect();
            match Second::make(event_loop, &mut self.driver, &windows) {
                Some(second) => {
                    self.phase = Phase::Second(Box::new(second));
                    let (proxy, any) = (self.driver.proxy.clone(), WindowId::next());
                    let wake = move || send(&proxy, any, Signal::Settle);
                    self.search.begin(self.driver.cards.away(), wake);
                    self.ask_for_all(event_loop);
                }
                None => self.losses.failed(),
            }
        }
    }

    /// Writes the windows down for the next start, which opens their files; whether there is a file and
    /// it went well. The windows still stand.
    fn keep_windows(&mut self, event_loop: &ActiveEventLoop) -> bool {
        let any = self.driver.handles.values().next().copied();
        let (Some(id), Some(folder)) = (any, &self.state_folder) else {
            return false;
        };
        let driver = &mut self.driver;
        within(&mut self.state, event_loop, id, None, |ctx| {
            driver.tell_places(ctx);
        });
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let now = now.map_or(0, |now| now.as_secs());
        let windows = self.driver.shell.session().windows_to_reopen(now);
        if windows.windows.iter().all(|kept| kept.file.is_none()) {
            return false;
        }
        let written = windows.write(folder);
        if let Err(error) = &written {
            tracing::warn!(%error, "the windows are not written down");
        }
        written.is_ok()
    }

    /// Loses the device on purpose. The time of a probe goes to the log before it, for it is asked in
    /// the windows' thread.
    fn lose(&mut self, event_loop: &ActiveEventLoop, how: Lose) {
        let probes = (0..10).map(|_| {
            let began = Instant::now();
            renderer::probe();
            began.elapsed()
        });
        let slowest = probes.max().unwrap_or_default().as_micros();
        tell(&format!(
            "{LOSE}: {how:?}; the slowest of 10 probes took {slowest} us"
        ));
        self.losses.barred = how == Lose::Last;
        renderer::lose(how == Lose::Frame);
        // A window at rest draws no frame by itself.
        if how == Lose::Frame
            && let Some(id) = self.driver.handles.values().next().copied()
        {
            self.signal(event_loop, id, Signal::RedrawAll);
        }
    }

    /// Asks for a frame of every window from the second state.
    fn ask_for_all(&mut self, event_loop: &ActiveEventLoop) {
        // Whoever listens to a window gets its whole tree: the update of a frame that failed is lost.
        for id in self.driver.listened.clone() {
            self.signal(event_loop, id, Signal::Describe);
            #[cfg(target_os = "windows")]
            if renderer::past_the_toolkit() {
                self.driver.own.asked(id);
            }
        }
        // Wayland gives a window no redraw while an answer to its last frame is due, and a frame the
        // loss cut off after it had asked for one gets none: that window is drawn unasked.
        #[cfg(target_os = "linux")]
        for (handle, id) in self.driver.handles.clone() {
            if !self.driver.unshown.contains(&id) {
                self.redraw(event_loop, handle);
            }
        }
        let any = self.driver.handles.values().next().copied();
        if let Some(id) = any {
            self.signal(event_loop, id, Signal::RedrawAll);
        }
    }

    /// The program ends: the second state goes before the windows it draws into, and the first
    /// state's swap chains where the device was lost just now.
    pub(super) fn end_graphics(&mut self, event_loop: &ActiveEventLoop) {
        if renderer::lost() || matches!(self.phase, Phase::Second(_)) {
            self.part(event_loop);
        }
    }

    /// Drops what the loop's end left, in the order of the fields: the first state too may hold a swap
    /// chain of a device lost just before.
    pub(super) fn finish(self) {
        let Application {
            driver,
            phase,
            state,
            ..
        } = self;
        drop(driver);
        drop(phase);
        settled(catch_unwind(AssertUnwindSafe(|| drop(state))));
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{Lose, Losing, Losses, Next};

    /// The words, the losses in them by seconds, the words unknown.
    type Row<'a> = (&'a str, &'a [(u64, Lose)], &'a [&'a str]);

    /// the words of the losses on purpose, by their time; a word unknown or without its time loses
    /// nothing, and the others stand.
    #[test]
    fn the_words_that_lose_a_device() {
        let (idle, frame) = (Lose::Idle, Lose::Frame);
        let table: [Row<'_>; 8] = [
            ("", &[], &[]),
            ("idle@20,frame@60", &[(20, idle), (60, frame)], &[]),
            (" frame@60 , idle@20,", &[(20, idle), (60, frame)], &[]),
            ("none@20", &[(20, Lose::Last)], &[]),
            ("ilde@20,frame@60", &[(60, frame)], &["ilde@20"]),
            ("idle", &[], &["idle"]),
            ("idle@,frame@soon", &[], &["idle@", "frame@soon"]),
            ("idle@-1", &[], &["idle@-1"]),
        ];
        for (words, losses, unknown) in table {
            let losses = losses.iter();
            let losses = losses.map(|(at, how)| (Duration::from_secs(*at), *how));
            let got = Losing::of(words);
            assert_eq!(
                got,
                (Losing(losses.collect()), unknown.to_vec()),
                "{words:?}"
            );
        }
    }

    /// what follows losses at these seconds, the last one's tries failed so many times,
    /// so many seconds after it.
    #[test]
    fn what_follows_a_loss() {
        let start = Instant::now();
        let at = |seconds: f64| start + Duration::from_secs_f64(seconds);
        let card = Next::Make { processor: false };
        let processor = Next::Make { processor: true };
        let table: [(&[f64], usize, f64, Next); 15] = [
            // The tries: at once, then 1, 3 and 7 s after the loss, whatever each took.
            (&[0.0], 0, 0.0, card),
            (&[0.0], 1, 0.2, Next::Wait(at(1.0))),
            (&[0.0], 1, 1.0, card),
            (&[0.0], 2, 1.1, Next::Wait(at(3.0))),
            (&[0.0], 3, 3.1, Next::Wait(at(7.0))),
            (&[0.0], 3, 9.0, card),
            (&[0.0], 4, 7.1, Next::End),
            // A loss after a device was there starts the tries anew.
            (&[0.0, 20.0], 1, 0.0, Next::Wait(at(21.0))),
            // The third within 60 s, not the third of the day.
            (&[0.0, 30.0], 0, 0.0, card),
            (&[0.0, 30.0, 59.0], 0, 0.0, processor),
            (&[0.0, 30.0, 60.0], 0, 0.0, card),
            (&[0.0, 3600.0, 7200.0, 10800.0, 14400.0], 0, 0.0, card),
            // For good, the losses long past.
            (&[0.0, 1.0, 2.0, 3600.0], 0, 0.0, processor),
            // The fifth within 60 s.
            (&[0.0, 10.0, 20.0, 30.0], 0, 0.0, processor),
            (&[0.0, 10.0, 20.0, 30.0, 40.0], 0, 0.0, Next::End),
        ];
        for (losses, failed, after, then) in table {
            let mut of = Losses::default();
            for loss in losses {
                of.failed();
                of.lost(at(*loss));
            }
            for _ in 0..failed {
                of.failed();
            }
            let now = at(losses.last().expect("a loss") + after);
            assert_eq!(of.next(now), then, "{losses:?}, {failed} failed, {after} s");
        }
    }

    /// The second state's backends are for its own instance alone: afterwards the variable is as it was,
    /// set or not, also where the toolkit panicked.
    #[cfg(target_os = "windows")]
    #[test]
    fn the_backends_asked_for_are_put_back() {
        use super::Backends;

        let now = || std::env::var_os(Backends::NAME);
        let start = now();
        // Both name the same backends, for a test beside this one may ask for a device meanwhile.
        let asked = Backends::only("DX12, Vulkan");
        let tried: std::thread::Result<()> = std::panic::catch_unwind(|| {
            let _ours = Backends::only("vulkan,dx12");
            std::panic::resume_unwind(Box::new(now()));
        });
        let seen = tried.expect_err("the panic");
        let seen = seen.downcast::<Option<std::ffi::OsString>>();
        assert_eq!(
            *seen.expect("the value"),
            Some("vulkan,dx12".into()),
            "during the try"
        );
        assert_eq!(now(), Some("DX12, Vulkan".into()), "after the try");
        drop(asked);
        assert_eq!(now(), start, "at the end");
    }
}
