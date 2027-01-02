//! View's own event loop handler around the toolkit's state, built
//! as masonry_winit's `run_with` builds it, so View receives the dropped files (masonry_winit
//! drops them), keeps the event loop's proxy for the jobs' wake-ups and opens the paths of the
//! command line, of drops and of "open with". Every type of Masonry and winit stays here (G3).
//! On Wayland, where winit gives no drops, `platform::wayland` takes them. On macOS and
//! Windows the native menus follow the windows' models; their events come back as
//! `Signal::Menu`, addressed to the focused window. While a field of a window has the focus, a
//! Primary chord it would type goes to the registry first, as
//! `Signal::Key`, and never reaches Masonry; nor does any other chord with a character
//! (`keys::types_nothing`), whose letter the field would type. On Wayland the clipboard is
//! `platform::wayland`'s too: Copy, Cut and Paste of a text field are taken before Masonry
//! (`Application::field_key`), and View's own Copy goes by `Driver::copy` on every system.
//! Where Windows has no graphics card, a window's
//! redraw does not reach Masonry's event handler either: `own` draws and shows it.

use std::collections::{HashMap, HashSet};
use std::mem::take;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ifpdf_ui::look;
use ifpdf_view_commands::display::DisplayColor;
use ifpdf_view_commands::jobs::Wake;
use ifpdf_view_commands::problem::{NoPicture, REPORT_PASTE};
use ifpdf_view_commands::reopen::{Again, FailedSave, Reopen, WindowPlace};
use ifpdf_view_commands::timing::{Graphics, Parts};
use ifpdf_view_commands::updates::UpdateState;
use ifpdf_view_commands::{
    APP_SETTINGS, AppWindow, Chord, Hands, Invocation, Key, Layout, Mods, PointerKind,
    PointerShape, Source, TabRowId, TextKey, Values, WindowRequest,
};
use ifpdf_view_drawing::EngineRender;
use masonry::app::RenderRootSignal;
use masonry::core::{CursorIcon, ErasedAction, TextEvent, WidgetId};
use masonry::peniko::Color;
use masonry_winit::app::{
    AppDriver, DriverCtx, EventLoop, EventLoopProxy, MasonryState, MasonryUserEvent, NewWindow,
    WgpuContext, WindowId,
};
use masonry_winit::winit::application::ApplicationHandler;
#[cfg(target_os = "linux")]
use masonry_winit::winit::dpi::PhysicalSize;
use masonry_winit::winit::dpi::{LogicalSize, Position};
use masonry_winit::winit::error::EventLoopError;
use masonry_winit::winit::event::{
    DeviceEvent, DeviceId, KeyEvent, MouseButton, StartCause, TouchPhase, WindowEvent,
};
use masonry_winit::winit::event_loop::{ActiveEventLoop, ControlFlow};
use masonry_winit::winit::keyboard::{Key as WinitKey, ModifiersState, PhysicalKey};
#[cfg(target_os = "macos")]
use masonry_winit::winit::platform::run_on_demand::EventLoopExtRunOnDemand as _;
use masonry_winit::winit::window::{
    CustomCursor, Fullscreen, Window, WindowAttributes, WindowId as HandleId,
};
use tracing::Level;

use crate::ending::{self, Act, Ask, By, Ending, Leave};
use crate::frame::{self, Fate, Focus};
use crate::half_typed;
use crate::inner::fields::gives_text;
use crate::keys::{AtPress, Edit, TextMenu};
use crate::menu::Platform;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use crate::menu::layer::Called;
use crate::platform::screen_color::{self, ScreenColor};
use crate::question::{Held, Left, Question};
use crate::renderer::{Area, DrawnBy, LostFrame, WindowRenderer, no_picture, past_the_toolkit};
use crate::shell::groups::{Came, Group, Then};
use crate::shell::{Input, OpenFrom, Shell, Turn, Whole};
use crate::store::Store;
use crate::view;
use crate::widgets::tab_row::TabAct;
use crate::widgets::text_edit::Borrower;
use crate::windows::{Fields, KeyRoute, Kind, Route, Show, Windows};
use crate::{Identity, Launch, RunError};
use masonry::kurbo::Point;

mod again;
#[cfg(any(target_os = "windows", test))]
pub(crate) mod own;
mod place;

/// What View sends itself through the event loop.
#[derive(Debug)]
pub(crate) enum Signal {
    /// A job's result was sent.
    Wake,
    /// The modifiers held changed, which the toolkit tells none of its widgets; a canvas is told.
    Modifiers(ifpdf_view_commands::Mods),
    /// The first window is there ([`Driver::bind`]).
    Bind,
    /// The windows to make for those of the run that ended for an update.
    Reopen(Again),
    /// Files that came together.
    Paths(Came),
    /// The files of this very start, or none, and its values for the program's own parameters.
    Started(Came, Values),
    /// The files of a copy of the program started beside this one, and where to say whether they
    /// are taken (`copies`). Dropped unanswered, it says they are not.
    Given(crate::copies::Request, std::sync::mpsc::Sender<bool>),
    /// A native menu's item was called: its id in the menus' core, and by what.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    Menu(String, Called),
    /// A click in the Edit menu of macOS, for the text field with the focus.
    #[cfg(target_os = "macos")]
    Edit(crate::keys::Edit),
    /// The system ends the program, and there is something to ask about first.
    #[cfg(target_os = "macos")]
    Terminate,
    /// A chord taken from the field in use before Masonry saw its key (`Driver::takes_key`), and
    /// whether the key is held.
    Key(
        ifpdf_view_commands::Chord,
        ifpdf_view_commands::KeyEvent,
        bool,
    ),
    /// A side button of the mouse was let go in a document window: Previous View, `back`, or Next
    /// View.
    SideButton { back: bool },
    /// The file picked for `document`, which `asked` showed ([`WindowRequest::AddFile`]).
    AddFile {
        asked: ifpdf_view_commands::WindowId,
        document: Source,
        path: std::path::PathBuf,
    },
    /// A key the Settings window's page of the keys took the same way.
    Heard(crate::settings_window::Heard),
    /// Whether the keys of the window go to a text field (`Application::in_text`), and who has them where
    /// it has lent them.
    InText,
    /// The key that opens the menu of what has the focus was pressed ([`crate::keys::menu_key`]).
    MenuKey,
    /// The press, the key or the tap before may have moved the focus: a round where the Edit menu stands
    /// for another text field than the last one did.
    #[cfg(not(target_os = "macos"))]
    Lights,
    /// Which widget of the window has the focus (`Driver::focused`).
    Focused,
    /// A Tab or an arrow went through the toolkit, the focus on this widget till then
    /// (`frame::follow`).
    Followed(Option<WidgetId>),
    /// A pointer's button went down and through the toolkit (`frame::note`).
    Noted,
    /// The keyboard's layout may be another: this one, or the one the system answers with when
    /// asked. It is the whole application's, told to any window.
    Layout(Option<Box<Layout>>),
    /// The system forgets the dead key pressed as a chord.
    NoDeadKey,
    /// What the hands do in the window is told to the shell: after a press, a
    /// release, a key and a change of the focus. The version of a file that waited for them comes then.
    Hands,
    /// The window got this size: whether it is short of its least (`Application::whole`).
    #[cfg(target_os = "linux")]
    Sized(PhysicalSize<u32>),
    /// Set our pointer picture if Masonry shows the marker: sent after every other
    /// event of the window, so it runs after masonry_winit has set its own pointer.
    Pointer,
    /// Draw the window again as it stands: it was covered and shows again.
    Redraw,
    /// Draw every window again: the graphics refused something of a frame (`renderer::watch`).
    RedrawAll,
    /// Nothing of its own: the event loop turns, and the toolkit empties the channel of its windows'
    /// signals.
    Settle,
    /// What the reader of the displays' colors found, every display (`platform::screen_color`); given to
    /// every document window, whichever it comes to.
    Colors(Vec<ScreenColor>),
    /// Whether the window has a surface to set up again (`Application::new_surface`), and `ask`
    /// for a new frame.
    Surface { ask: bool },
    /// Learn the window's handle alone, before its first frame.
    #[cfg(target_os = "windows")]
    Learn,
    /// Draw the window past the toolkit, the first time showing it too (`own`).
    #[cfg(target_os = "windows")]
    Draw { first: bool },
    /// Bring the window to the front, if it is shown by now ([`Driver::bring_forward`]).
    #[cfg(target_os = "windows")]
    Raise,
    /// Show the window: the toolkit has drawn its first frame.
    Show,
    /// Have every widget describe itself again to the assistive programs (`Application::tell`, and
    /// after a lost graphics device).
    Describe,
    /// A command to run in the window that `asked`: a file dialog's answer,
    /// the chosen path, or the array of them, its setting `key`; `document`, where the command is of one, the document it
    /// was asked over. With that window closed it comes to the front one ([`Windows::live`],
    /// [`answered`]).
    Run {
        invocation: ifpdf_view_commands::Invocation,
        key: &'static str,
        asked: ifpdf_view_commands::WindowId,
        document: Option<Source>,
    },
    /// The dialog for a file asked for by a command in this window was closed without one.
    Unnamed(ifpdf_view_commands::WindowId),
    /// The system's memory pressure changed.
    Pressure(ifpdf_view_commands::Pressure),
    /// The application ends: every window left goes from the screen and is closed ([`Driver::leave`]).
    #[cfg(not(target_os = "macos"))]
    Leave,
    /// Close the window: sent by an event of its own, so that the event's round ends
    /// first: masonry_winit 0.5.0 asks a redraw of every window its round noted, and panics for
    /// one closed in it.
    Close,
    /// Close a window made for a file that did not open, as [`Signal::Close`], if its last opening
    /// still has this number and it is not the last one.
    CloseFailed(ifpdf_view_commands::WindowId, u64),
    /// Close this document alone, as [`Signal::Close`]: a tab of the window, which goes with the last
    /// one of its row. That one and the window itself close by [`Signal::Close`].
    CloseTab(ifpdf_view_commands::WindowId),
    /// Close every other document of the window of this one, as [`Signal::Close`], with one question
    /// about all of them.
    CloseOthers(ifpdf_view_commands::WindowId),
    /// Take down the window: its row is gone, its documents stand in others (`Driver::follow_tabs`).
    Gone,
    /// Close the question's window after its last answer, as [`Signal::Close`], but never as a No:
    /// it stays for a group that came while the windows of those answered Yes opened.
    CloseAnswered,
    /// Close the own window of a panel that is no longer to have one, by a round of its own as
    /// [`Signal::Close`]; not where a later command of the round before asked it open again.
    ///
    ClosePanel,
    /// The window of a question about a file had an event: once it shows, it is kept over its
    /// document window.
    #[cfg(target_os = "macos")]
    Over,
    /// The system opened no browser (`platform::browse`), or not the list of licenses
    /// ([`crate::licenses`]): the error is told in the window as it came, if the window is still open.
    /// Of an address a document gave, in that one.
    NotOpened(
        Option<ifpdf_view_commands::WindowId>,
        ifpdf_view_commands::Error,
    ),
    /// The system's file manager did not show the file (`platform::reveal`): told in the window,
    /// if it is still open.
    NotRevealed(Option<ifpdf_view_commands::WindowId>, String),
    /// The system did not take a copied text (`platform::wayland`): told in the front document
    /// window.
    #[cfg(target_os = "linux")]
    NotCopied,
    /// The clipboard's text did not come for a paste (`platform::wayland`): told as `NotCopied`.
    #[cfg(target_os = "linux")]
    NotPasted,
    /// The files of a drop could not be read (`platform::wayland`): told as `NotCopied`.
    #[cfg(target_os = "linux")]
    NotDropped,
    /// The clipboard's text for the field that asked for it.
    #[cfg(target_os = "linux")]
    Pasted(WidgetId, String),
    /// What a key asks of the clipboard, and whether the key is held (`clipboard::asked`), for the
    /// text field with the focus.
    #[cfg(target_os = "linux")]
    Field(crate::clipboard::Asked, bool),
    /// Look again at the snapshots waiting for their window's frame.
    Shoot,
    /// A snapshot made: the document window it is of, its PNG, and its thumbnail's
    /// width, height and RGBA.
    Shot(ifpdf_view_commands::WindowId, Vec<u8>, (u32, u32, Vec<u8>)),
    /// What came of a picture asked of the clipboard for the report, with the count of Sends it was
    /// asked at.
    Picture(u64, Result<Vec<u8>, NoPicture>),
    /// The paste key in the Report window, and whether it is held ([`Driver::paste_in_report`]).
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    PasteKey(bool),
    /// The paste key in the Report window found a picture (`platform::wayland`): the command that
    /// takes it.
    #[cfg(target_os = "linux")]
    PastePicture,
    /// Look at the display of the window after an event of its own.
    ///
    Display(Look),
}

/// The event after which a window's display is looked at.
///
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    /// `ScaleFactorChanged` or `Resized`: an area follows, and the display goes with it.
    Area,
    /// `Moved`: the display is described anew only where winit's display or the window's scale
    /// changed, so a drag costs no description.
    Moved,
    /// `Focused(true)`: on a system that tells moves, the display is described anew.
    Focused,
    /// A frame drawn: a display waiting for an area that did not come goes alone; on Wayland,
    /// which tells no move, winit's display is looked at too.
    Redraw,
}

/// What the Window last read of a window's display; `M` is winit's display.
struct Seen<M> {
    monitor: Option<M>,
    /// Its size in pixels: another resolution leaves the display and may leave the scale.
    pixels: Option<[u32; 2]>,
    /// The window's scale `display` was described at.
    scale: f64,
    display: Option<ifpdf_view_commands::Display>,
}

/// A look at a window's display: `monitor`, its
/// `pixels` and `scale` as they are now, `seen` what was last read. The display is described anew
/// where any changed, or `again`; the description is given where it is not the one last passed on. A window
/// on no display after a known one keeps the last description until it is seen on a display again:
/// a window between two displays is not a window without one.
fn look<M: PartialEq>(
    seen: &mut Option<Seen<M>>,
    monitor: Option<M>,
    pixels: Option<[u32; 2]>,
    scale: f64,
    again: bool,
    describe: impl FnOnce(&M) -> ifpdf_view_commands::Display,
) -> Option<Option<ifpdf_view_commands::Display>> {
    let last = seen.as_ref();
    if monitor.is_none() && last.is_some_and(|seen| seen.display.is_some()) {
        return None;
    }
    let same = last.is_some_and(|seen| {
        seen.monitor == monitor && seen.pixels == pixels && seen.scale == scale
    });
    if same && !again {
        return None;
    }
    let display = monitor.as_ref().map(describe);
    let changed = last.is_none_or(|seen| seen.display != display);
    *seen = Some(Seen {
        monitor,
        pixels,
        scale,
        display: display.clone(),
    });
    changed.then_some(display)
}

/// The error of an address no browser opened for, which names it.
pub(crate) fn not_browsed(address: &str) -> ifpdf_view_commands::Error {
    ifpdf_view_commands::Error::new("browser.open").arg("address", address)
}

/// The same of an address an extension gave: its site alone, for the rest may be a payment page or
/// hold a key, and the message is read by others and goes out in a report's snapshot.
fn not_browsed_site(address: &str) -> ifpdf_view_commands::Error {
    ifpdf_view_commands::Error::new("browser.site").arg("site", site(address))
}

/// The scheme and the host of `address`, with its port, and nothing else of it: no user's name, path,
/// query or fragment. Of an address with no host, a letter's, the scheme: it ends at the first colon,
/// and a `://` further on is of what the address says. A browser takes `\` for `/`
/// (<https://url.spec.whatwg.org/#authority-state>).
fn site(address: &str) -> String {
    let (scheme, rest) = address.split_once(':').unwrap_or(("", ""));
    let Some(rest) = rest.strip_prefix("//") else {
        return format!("{scheme}:");
    };
    let end = rest.find(['/', '\\', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let host = authority.rsplit('@').next().unwrap_or(authority);
    format!("{scheme}://{host}")
}

/// The document the answer to a file dialog of `invocation` in `window` has to find there; none for a
/// command of the application, and for one asked over no document.
fn asked_over(
    shell: &Shell,
    window: ifpdf_view_commands::WindowId,
    invocation: &ifpdf_view_commands::Invocation,
) -> Option<Source> {
    let of_application = (shell.registrar().registry()).of_application(&invocation.id);
    let asked = || shell.session().asked_over(window, &invocation.id);
    (!of_application).then(asked).flatten()
}

/// The answer of a file dialog, the one place it comes back to on every system: `invocation`, the
/// path or paths its setting `key`, runs in the window that `asked`. Not where `document`, the one it was asked
/// over, is no longer there: the window says so. With that window closed, as
/// [`Shell::run_left`] has it in the `front` one.
fn answered(
    shell: &mut Shell,
    (asked, front): (
        Option<ifpdf_view_commands::WindowId>,
        Option<ifpdf_view_commands::WindowId>,
    ),
    (invocation, key): (ifpdf_view_commands::Invocation, &str),
    document: Option<&Source>,
) {
    let Some(window) = asked else {
        if let Some(front) = front {
            shell.run_left(front, invocation, key);
        }
        return;
    };
    if document.is_none_or(|document| shell.session().still_over(window, document)) {
        return shell.run(window, invocation);
    }
    tracing::info!(command = %invocation.id, "another document by the file dialog's answer: not run");
    let several = "window.another.several";
    let error = crate::dialog::not_run("window.another", several, &invocation, key);
    shell.refuse(window, error);
}

/// Sends a signal to a window through the event loop.
pub(crate) fn send(proxy: &EventLoopProxy, window: WindowId, signal: Signal) {
    let action: ErasedAction = Box::new(signal);
    if proxy
        .send_event(MasonryUserEvent::AsyncAction(window, action))
        .is_err()
    {
        tracing::debug!("the event loop has ended");
    }
}

/// A document window's inner size where no other window gives it ([`place::beside`]).
const SIZE: LogicalSize<f64> = LogicalSize::new(1200.0, 750.0);

/// The least size of a document window: the toolbar in Russian lies whole in its width, the strip of
/// drawers over the status line in its height.
pub(crate) const LEAST: LogicalSize<f64> = LogicalSize::new(643.0, 464.0);

/// What a document window shows before its first frame.
const BASE: Color = look::color::GROUND;

/// How long no move makes a view's rest, after which its work at rest starts: the sharp pass
/// after a quick one, the ring around the view. The
/// session keeps 0, so that tests and benches see the turns without a rest.
///
///
///
const REST: Duration = Duration::from_millis(350);

/// The code of a copy the system did not take.
#[cfg(target_os = "linux")]
const NOT_COPIED: &str = "clipboard.refused";
/// The code of a paste whose text did not come.
#[cfg(target_os = "linux")]
const NOT_PASTED: &str = "clipboard.unread";
/// The code of a drop whose files could not be read.
#[cfg(target_os = "linux")]
const NOT_DROPPED: &str = "drop.unread";

/// How long a round a move owes waits at most: once the
/// rounds before a redraw are made it waits for that redraw, and a window that is not on the screen may
/// get none.
const OWED: Duration = Duration::from_millis(100);

/// The most quitting waits for what ends on other threads, one bound for the timing logs and for the
/// deletion of the closed documents' tiles. It repeats `END_WAIT` of the commands crate's
/// `timing.rs`, by which the logs still wait, and must follow it: a change of one is a change of both.
const EXIT_WAIT: Duration = Duration::from_secs(2);
/// The most quitting waits for the tiles in the system's folder: the next start removes what
/// is left. With the end of their thread (`shell.rs`) a tenth of a second.
const EXIT_TILES: Duration = Duration::from_millis(80);

/// The attributes of a document window of the last run, its size as `place` has it; where it stands
/// is set apart, by [`place::back`].
fn kept_attributes(identity: &Identity, place: Option<WindowPlace>) -> WindowAttributes {
    let attributes = document_attributes(identity, SIZE);
    let Some(place) = place else {
        return attributes;
    };
    let [width, height] = place.size;
    let full = place.full_screen.then_some(Fullscreen::Borderless(None));
    attributes
        .with_inner_size(LogicalSize::new(width, height))
        .with_maximized(place.maximized)
        .with_fullscreen(full)
}

/// The attributes of a document window of an inner `size`: the first one's and every new one's.
fn document_attributes(identity: &Identity, size: LogicalSize<f64>) -> WindowAttributes {
    let attributes = Window::default_attributes()
        .with_title(identity.name.as_str())
        .with_inner_size(size)
        .with_min_inner_size(LEAST);
    with_identity(attributes, identity)
}

/// Runs the application: one window with the main view, or the windows of the run that ended for an
/// update; the paths of the command line open in the front one once it exists.
pub(crate) fn run(mut launch: Launch) -> Result<(), RunError> {
    let identity = &launch.identity.clone();
    let (arguments, values) = (take(&mut launch.files), take(&mut launch.values));
    let (help, reclaim) = (launch.help, launch.reclaim.clone());
    let updates = launch.updates.clone();
    let windowing = |error: &dyn std::fmt::Display| RunError::Windowing(error.to_string());
    let started = Instant::now();
    // The image atlas's reports, before anything else may set a `log` logger.
    atlas::install();
    let platform = Platform::current();
    // The timing logs of files beside the arrangement's folder;
    // none named: the log stays in memory.
    let logs = crate::store::log_folder(&identity.id, platform, |name| std::env::var_os(name));
    // As `run_with` does: our subscriber unless one is set, the program's log over it.
    crate::program_log::install(logs.as_deref());
    let state_folder = (logs.as_deref())
        .and_then(std::path::Path::parent)
        .map(PathBuf::from);
    #[cfg(target_os = "linux")]
    let mut token = activation_token();
    #[cfg(not(target_os = "linux"))]
    let token: Option<String> = None;
    #[cfg(target_os = "macos")]
    let (launched, arguments) = match values.is_empty() {
        true => (None, arguments),
        false => {
            let (event_loop, came) = launched().map_err(|error| windowing(&error))?;
            (Some(event_loop), crate::copies::joined(arguments, came))
        }
    };
    let updating = crate::copies::Updating::of(identity, state_folder.clone());
    // On macOS the system gives a running program its files itself: only values need another way.
    let claim = if cfg!(target_os = "macos") && launch.named.is_empty() {
        None
    } else {
        match crate::copies::start(identity, &updating, &arguments, &values, token.as_deref()) {
            crate::copies::Start::Given => return Ok(()),
            crate::copies::Start::Stay(claim) => claim,
        }
    };
    let about = crate::about_window::About::of_the_run(identity, None);
    let (version, system) = crate::report_window::facts(&about);
    // This copy stays: one that only gave its files away leaves no line of a start.
    if let Some(log) = crate::program_log::current() {
        log.tell(
            Level::INFO,
            &format!("{} {version} starts on {system}", identity.id),
        );
    }
    // On Windows the thread that runs the event loop is raised above the work.
    #[cfg(target_os = "windows")]
    crate::platform::priority::raise_interface_thread();
    #[cfg(target_os = "macos")]
    let again = launched.is_some();
    #[cfg(target_os = "macos")]
    let built = launched.map_or_else(event_loop, Ok);
    #[cfg(not(target_os = "macos"))]
    let built = event_loop();
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut event_loop = built.map_err(|error| windowing(&error))?;
    let proxy = event_loop.create_proxy();
    let main = WindowId::next();
    let wake: Wake = {
        let proxy = Mutex::new(proxy.clone());
        Arc::new(move || {
            if let Ok(proxy) = proxy.lock() {
                send(&proxy, main, Signal::Wake);
            }
        })
    };
    if let Some(claim) = claim {
        let proxy = Mutex::new(proxy.clone());
        claim.serve(take(&mut launch.named), move |request| {
            let (reply, taken) = std::sync::mpsc::channel();
            if let Ok(proxy) = proxy.lock() {
                send(&proxy, main, Signal::Given(request, reply));
            }
            taken.recv().unwrap_or(false)
        });
    }
    // The focused window, which a native menu's event is sent to.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    let cell = Arc::new(Mutex::new(main));
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        let proxy = Mutex::new(proxy.clone());
        let cell = cell.clone();
        crate::menu::layer::install_events(move |item, called| {
            if let (Ok(proxy), Ok(window)) = (proxy.lock(), cell.lock()) {
                send(&proxy, *window, Signal::Menu(item, called));
            }
        });
    }
    let render = Arc::new(EngineRender);
    let store = Store::of_application(&identity.id, platform, |name| std::env::var_os(name));
    let folder =
        crate::store::extensions_folder(&identity.id, platform, |name| std::env::var_os(name));
    let registrar = launch.into_registrar(folder.as_deref());
    // What's New's count reads the build the previous opening kept.
    let this_build = identity.build.as_ref().map(|build| build.number);
    let since = store.as_ref().and_then(|store| store.opened(this_build));
    let mut shell = Shell::new_with_reclaim(
        &identity.name,
        registrar,
        render,
        Some(wake),
        store,
        reclaim,
    )
    .map_err(RunError::Start)?;
    shell.set_rest(REST);
    shell.watch_files();
    // The tiles' disk store beside the arrangement's.
    let tiles = crate::store::cache_folder(&identity.id, platform, |name| std::env::var_os(name));
    if tiles.is_none() {
        tracing::info!("no cache folder: the tiles are kept in memory only");
    }
    shell.set_tile_folder(tiles.as_deref());
    // The help's pictures under the tiles' root.
    let help_root = tiles
        .as_deref()
        .and_then(std::path::Path::parent)
        .map(PathBuf::from);
    if logs.is_none() {
        tracing::info!("no log folder: the timing log is kept in memory only");
    }
    let program_logs = logs.as_deref().map(crate::program_log::files);
    shell.set_log_folder(logs);
    shell.set_program(crate::platform::system::name(), identity.source.clone());
    // The recent files beside the logs' folder.
    shell.set_recent_file(crate::store::recent_file(&identity.id, platform, |name| {
        std::env::var_os(name)
    }));
    shell.set_reports(identity.reports.clone(), &identity.name, identity.site);
    shell.set_site(identity.site.is_some());
    let licenses = crate::platform::replace::program().and_then(|program| {
        crate::licenses::List::of(&program, identity.app_id, help_root.clone())
    });
    shell.set_licenses(licenses.is_some());
    shell.set_report_facts(version, system);
    shell.set_report_logs(program_logs.unwrap_or_default());
    shell.set_reduced_motion(crate::platform::motion::asked());
    if let Some(updates) = updates {
        let system = crate::platform::system::name();
        shell.set_updates(ifpdf_view_commands::updates::Setup {
            source: updates.source,
            channel: updates.channel,
            keys: updates.keys,
            name: identity.name.clone(),
            product: identity.id.to_string(),
            version: identity.version.clone(),
            number: identity.build.as_ref().map_or(0, |build| build.number),
            system: crate::update_window::system(identity),
            system_version: crate::platform::system::numbers(&system),
            clock: crate::platform::system::clock,
            state: state_folder.clone(),
            cache: help_root.clone(),
            opener: Arc::new(crate::platform::package::open),
            file: crate::platform::replace::program(),
            replaces: Arc::new(ifpdf_view_commands::updates::Itself(Arc::new(
                crate::platform::replace::Here,
            ))),
            #[cfg(target_os = "linux")]
            portal: crate::platform::flatpak::desktop(identity.app_id),
            #[cfg(not(target_os = "linux"))]
            portal: None,
        });
    }
    // The windows of a run that ended for an update, whatever this program is; after
    // the look of `set_updates`, which may put them back, and never taken by a copy that started
    // while another was ending for its update.
    let claimed = state_folder
        .as_deref()
        .filter(|_| !shell.session().started_late())
        .and_then(|folder| {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
            Reopen::claim(folder, now.map_or(0, |now| now.as_secs()))
        });
    let reopen = (claimed.clone()).map(|reopen| reopen.again(std::path::Path::is_file));
    crate::content::set_language(shell.session().language());
    let (root, frame_state) = frame::frame(shell.texts(), platform, shell.session().middle());
    // The window of the start is the back one of those to make again ([`Driver::reopen`]).
    let place = (reopen.as_ref()).and_then(|again| again.windows.first()?.place);
    let attributes = kept_attributes(identity, place);
    // Unspent, it leaves a busy pointer.
    #[cfg(target_os = "linux")]
    let attributes = with_token(attributes, token.take());
    // Hidden, so that the toolkit draws no first frame of its own before the renderer is
    // chosen: `Application::first_frames` draws it and shows the window.
    #[cfg(target_os = "windows")]
    let attributes = attributes.with_visible(false);
    let window = NewWindow::new_with_id(main, attributes, root.erased()).with_base_color(BASE);
    let session_window = shell.open_window();
    #[cfg(target_os = "macos")]
    {
        let signals = Mutex::new(proxy.clone());
        let cell = cell.clone();
        crate::platform::macos::install(proxy.clone(), main, move |signal| {
            if let (Ok(proxy), Ok(window)) = (signals.lock(), cell.lock()) {
                send(&proxy, *window, signal);
            }
        });
    }
    {
        let proxy = Mutex::new(proxy.clone());
        crate::platform::pressure::start(Box::new(move |level| {
            if let Ok(proxy) = proxy.lock() {
                send(&proxy, main, Signal::Pressure(level));
            }
        }));
    }
    #[cfg(target_os = "linux")]
    let drops = start_drops(&event_loop, &proxy);
    let state = MasonryState::new::<WindowRenderer>(
        event_loop.create_proxy(),
        event_loop.owned_display_handle(),
        vec![window],
        look::properties(),
    );
    let profiles = shell.session().start_arrangement().display_profile;
    let session_row = shell.session().row(session_window);
    let mut application = Application {
        state,
        driver: Driver {
            identity: identity.clone(),
            updating,
            #[cfg(target_os = "windows")]
            raised: Vec::new(),
            shell,
            kinds: {
                let mut kinds = Windows::new();
                kinds.add(main, Kind::Document(session_window));
                kinds
            },
            windows: HashMap::from([(main, session_window)]),
            dialogs: Vec::new(),
            rows: session_row.map(|row| (main, row)).into_iter().collect(),
            frames: HashMap::from([(main, frame_state)]),
            settings: HashMap::new(),
            seen: HashMap::new(),
            on: HashMap::new(),
            areas: HashMap::new(),
            profiles,
            colors: Vec::new(),
            reader: None,
            held: HashMap::new(),
            stood: HashMap::new(),
            front_held: None,
            let_go: None,
            restored: Vec::new(),
            pending: HashMap::new(),
            abouts: HashMap::new(),
            reports: HashMap::new(),
            updates: HashMap::new(),
            questions: HashMap::new(),
            question: Question::default(),
            ending: Ending::default(),
            #[cfg(target_os = "macos")]
            terminate: false,
            panels: HashMap::new(),
            file_questions: HashMap::new(),
            file_question_waits: None,
            #[cfg(target_os = "macos")]
            not_over: Vec::new(),
            panel_places: HashMap::new(),
            helps: HashMap::new(),
            help,
            help_root,
            licenses,
            since,
            titles: HashMap::new(),
            platform,
            handles: HashMap::new(),
            proxy,
            started,
            first_frame: false,
            exit: false,
            wake_at: None,
            has_surface: false,
            surface_asked: HashSet::new(),
            stirred: HashMap::new(),
            moving: false,
            in_text: false,
            at_press: AtPress::None,
            lent: None,
            focused: None,
            layout: None,
            #[cfg(target_os = "linux")]
            asked: HashMap::new(),
            #[cfg(target_os = "linux")]
            grown: None,
            cursors: HashMap::new(),
            no_cursors: None,
            cursor_shown: HashMap::new(),
            report_shots: crate::report_shot::Shots::default(),
            // As `attributes` of the first window have it.
            unshown: if cfg!(target_os = "windows") {
                vec![main]
            } else {
                Vec::new()
            },
            made: Vec::new(),
            gone: Vec::new(),
            hides: false,
            cards: again::Cards::default(),
            listened: HashSet::new(),
            #[cfg(target_os = "windows")]
            own: own::Own::default(),
            #[cfg(target_os = "linux")]
            drops,
            field_took: false,
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            menus: crate::menu::layer::NativeMenus::new(),
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            cell,
        },
        main,
        reopen,
        state_folder: state_folder.clone(),
        ready: false,
        failed: None,
        #[cfg(not(target_os = "macos"))]
        left: None,
        early: Vec::new(),
        drops: Vec::new(),
        arguments,
        values,
        modifiers: HashMap::new(),
        presses: HashMap::new(),
        pressed: None,
        #[cfg(target_os = "windows")]
        flat: HashSet::new(),
        phase: again::Phase::First,
        losses: again::Losses::default(),
        search: again::Search::default(),
        losing: again::Losing::asked(),
        probed: None,
    };
    let layout = crate::platform::layout::read();
    // On Wayland the first keymap tells it; nobody does under X11.
    #[cfg(target_os = "linux")]
    let layout = layout.or_else(|| (application.driver.drops.is_none()).then(Layout::default));
    if let Some(layout) = layout {
        application.driver.set_layout(layout);
    }
    #[cfg(target_os = "macos")]
    {
        let proxy = application.driver.proxy.clone();
        crate::platform::layout::watch(move || send(&proxy, main, Signal::Layout(None)));
    }
    #[cfg(target_os = "macos")]
    let ran = if again {
        // The one that runs a loop once more: `run_app` keeps the end the first run was given.
        event_loop.run_app_on_demand(&mut application)
    } else {
        event_loop.run_app(&mut application)
    };
    #[cfg(not(target_os = "macos"))]
    let ran = event_loop.run_app(&mut application);
    let ran = ran.map_err(|error| windowing(&error));
    // The windows were not made: the next start is to make them.
    if application.reopen.is_some()
        && let (Some(claimed), Some(folder)) = (&claimed, &state_folder)
        && let Err(error) = claimed.write(folder)
    {
        tracing::warn!(%error, "the files of the last run are not kept for the next start");
    }
    let failed = application.failed.take();
    application.finish();
    failed.map_or(ran, Err)
}

fn event_loop() -> Result<EventLoop, EventLoopError> {
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut builder = EventLoop::with_user_event();
    #[cfg(target_os = "macos")]
    {
        use masonry_winit::winit::platform::macos::EventLoopBuilderExtMacOS;
        builder.with_default_menu(false);
    }
    builder.build()
}

/// The event loop after the launch, and the files the system gave in it: those named before
/// `--args` of `open`, or by `NSWorkspace`, are not on the command line, and come before the launch
/// ends. A start that gave its values to the running copy and
/// ended sooner would lose them.
#[cfg(target_os = "macos")]
fn launched() -> Result<(EventLoop, Vec<PathBuf>), EventLoopError> {
    struct Launch;
    impl ApplicationHandler<MasonryUserEvent> for Launch {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            event_loop.exit();
        }

        fn window_event(&mut self, _: &ActiveEventLoop, _: HandleId, _: WindowEvent) {}
    }
    let mut event_loop = event_loop()?;
    crate::platform::macos::listen();
    event_loop.run_app_on_demand(&mut Launch)?;
    Ok((event_loop, crate::platform::macos::came()))
}

/// The size a window was made with (`Driver::asked`).
#[cfg(target_os = "linux")]
#[derive(Clone, Copy)]
struct Asked {
    /// The least size, if it is to be held: under it any shortfall is given back. For a new document
    /// window, which has none here, a title bar's height alone, since where nothing was taken the
    /// other size is the person's own.
    least: Option<LogicalSize<f64>>,
    size: LogicalSize<f64>,
    /// A window made again behind another is told the short size once more as it loses the focus,
    /// before the compositor has seen the size given back: until then each such answer is made good.
    until: Option<Instant>,
}

/// The least size of a window just made, asked once more: where the program draws the title bar
/// itself, as on GNOME, winit adds the bar's height only to a size asked once the window has its
/// frame, so the size of the attributes is short of it.
#[cfg(target_os = "linux")]
fn hold_least(window: &Window, least: LogicalSize<f64>) {
    window.set_min_inner_size(Some(least));
}

/// What every window carries of the application: on
/// Windows the program's icon; on Linux the Wayland app ID, by which the compositor matches the
/// window to its desktop entry, its name and icon (winit sets the app ID only from `with_name`).
fn with_identity(
    attributes: masonry_winit::winit::window::WindowAttributes,
    identity: &Identity,
) -> masonry_winit::winit::window::WindowAttributes {
    #[cfg(target_os = "windows")]
    let attributes = with_program_icon(attributes);
    #[cfg(target_os = "linux")]
    let attributes = match identity.app_id {
        Some(app_id) => {
            use masonry_winit::winit::platform::wayland::WindowAttributesExtWayland;
            attributes.with_name(app_id, app_id)
        }
        None => attributes,
    };
    #[cfg(not(target_os = "linux"))]
    let _ = identity;
    attributes
}

/// The right to come to the front that the desktop gave with the start, taken out of the
/// environment: a program started from here would inherit it.
#[cfg(target_os = "linux")]
fn activation_token() -> Option<String> {
    use masonry_winit::winit::platform::startup_notify::reset_activation_token_env;
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|name| !name.is_empty());
    let name = match wayland {
        true => "XDG_ACTIVATION_TOKEN",
        false => "DESKTOP_STARTUP_ID",
    };
    let token = std::env::var(name).ok().filter(|token| !token.is_empty());
    reset_activation_token_env();
    token
}

/// The window made comes to the front by the `token`.
#[cfg(target_os = "linux")]
fn with_token(attributes: WindowAttributes, token: Option<String>) -> WindowAttributes {
    use masonry_winit::winit::platform::startup_notify::WindowAttributesExtStartupNotify as _;
    use masonry_winit::winit::window::ActivationToken;
    match token {
        Some(token) => attributes.with_activation_token(ActivationToken::from_raw(token)),
        None => attributes,
    }
}

/// Brings a window shown before to the front, if the system lets this process: else it flashes the
/// window's taskbar button. Not winit's `focus_window`, which types an Alt press first: the menu
/// bar and `platform::alt_hold` would hear it.
#[cfg(target_os = "windows")]
fn foreground(window: &Window) {
    use masonry_winit::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow;
    if window.is_minimized() == Some(true) {
        window.set_minimized(false);
    }
    if let Ok(RawWindowHandle::Win32(handle)) = window.window_handle().map(|h| h.as_raw()) {
        // SAFETY: a window of this thread; a wrong one the call only refuses.
        #[allow(unsafe_code)]
        let front = unsafe { SetForegroundWindow(handle.hwnd.get() as _) };
        if front == 0 {
            tracing::info!("the system did not bring the window to the front");
        }
    }
}

/// The program's icon on the window's title bar and taskbar button: the icon resource of
/// ordinal 1. Without it the window
/// opens with the system's default icon.
#[cfg(target_os = "windows")]
fn with_program_icon(
    attributes: masonry_winit::winit::window::WindowAttributes,
) -> masonry_winit::winit::window::WindowAttributes {
    use masonry_winit::winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
    use masonry_winit::winit::window::Icon;
    match Icon::from_resource(1, None) {
        Ok(icon) => attributes
            .with_window_icon(Some(icon.clone()))
            .with_taskbar_icon(Some(icon)),
        Err(error) => {
            tracing::warn!("no icon resource for the window: {error}");
            attributes
        }
    }
}

/// The worker of the drops and the clipboard on winit's Wayland connection; under X11 winit keeps
/// its `DroppedFile` and the toolkit its clipboard.
#[cfg(target_os = "linux")]
fn start_drops(
    event_loop: &EventLoop,
    proxy: &EventLoopProxy,
) -> Option<crate::platform::wayland::Drops> {
    use masonry_winit::winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
    let display = event_loop.owned_display_handle();
    match display.display_handle().map(|handle| handle.as_raw()) {
        Ok(RawDisplayHandle::Wayland(display)) => Some(crate::platform::wayland::Drops::start(
            display.display,
            proxy.clone(),
        )),
        _ => None,
    }
}

/// Runs `draw`, which draws the window of `areas` first, with them; without any, as a window whose
/// display is not read yet has none, by what all displays share.
fn in_colors<T>(areas: Option<(WindowId, Vec<Area>)>, draw: impl FnOnce() -> T) -> T {
    match areas {
        Some((id, areas)) => crate::renderer::for_window(id, areas, draw),
        None => draw(),
    }
}

struct Application {
    /// Before `state`: dropped first, so the drop worker ends while winit's display lives and,
    /// on quit, the native menus come off windows that still exist.
    driver: Driver,
    /// Which of the toolkit's states draws. Before `state`: the second one draws into the windows of
    /// the first.
    phase: again::Phase,
    /// The toolkit's first state, which owns the windows. It draws them until a device is lost, and
    /// every call into it goes by `Application::toolkit`.
    state: MasonryState,
    main: WindowId,
    /// Whether the windows exist; signals before it wait in `early`.
    ready: bool,
    /// Why the windows could not be made, the toolkit's state being half made, or why they
    /// can be drawn no more: nothing goes to it any more, and the loop ends.
    failed: Option<RunError>,
    /// The turns the loop made since the windows went at the end (`about_to_wait`).
    #[cfg(not(target_os = "macos"))]
    left: Option<u8>,
    /// The windows to make for those of the run that ended for an update or for want of a graphics
    /// device, until the first signals.
    reopen: Option<Again>,
    /// Where the next start finds the windows of this one.
    state_folder: Option<PathBuf>,
    early: Vec<MasonryUserEvent>,
    /// Files dropped since the last `about_to_wait`: one group per window.
    drops: Vec<(HandleId, PathBuf)>,
    arguments: Vec<PathBuf>,
    /// The values the command line gives for the program's own parameters, told with those files.
    values: Values,
    /// The modifiers held, per window, from `WindowEvent::ModifiersChanged`.
    modifiers: HashMap<HandleId, ModifiersState>,
    /// Enter and Space pressed, per window, since its last change of focus.
    presses: HashMap<HandleId, crate::keys::Presses>,
    /// The window a button of the pointer is down in.
    pressed: Option<HandleId>,
    /// The minimized windows, which Windows gives no size.
    #[cfg(target_os = "windows")]
    flat: HashSet<HandleId>,
    /// The graphics devices lost in this run.
    losses: again::Losses,
    /// The look for a card, once one was lost and software draws.
    search: again::Search,
    /// Those to be lost on purpose.
    losing: again::Losing,
    /// When a window's event last asked whether the device is lost.
    probed: Option<Instant>,
}

impl Application {
    /// Whether no event goes to the toolkit any more: its windows were not made, or the application
    /// ends and they go. On macOS winit closes them itself.
    fn over(&self) -> bool {
        self.failed.is_some() || cfg!(not(target_os = "macos")) && self.driver.exit
    }

    /// A signal for a window, handled at once, after the event that came before it.
    fn signal(&mut self, event_loop: &ActiveEventLoop, id: WindowId, signal: Signal) {
        let event = MasonryUserEvent::AsyncAction(id, Box::new(signal));
        self.toolkit(|state, driver| state.handle_user_event(event_loop, event, driver));
    }

    /// Whether a key press asks for the menu of what has the focus, by the system it runs on.
    #[cfg(not(target_os = "macos"))]
    fn asks_menu(&self, pressed: &masonry::core::KeyboardEvent) -> bool {
        crate::keys::asks_menu(pressed, self.driver.platform)
    }

    #[cfg(target_os = "macos")]
    #[allow(clippy::unused_self)]
    fn asks_menu(&self, pressed: &masonry::core::KeyboardEvent) -> bool {
        // Asked as on a system without the hotkey, so that the log tells of a press the system's
        // hotkey let through.
        if crate::keys::asks_menu_by_return(pressed, false) {
            tracing::debug!("Control+Return came as a key press");
        }
        crate::keys::asks_menu_by_return(pressed, crate::platform::macos::menu_hotkey())
    }

    /// A Tab or an arrow that found the focus on `before` has done its work, by whichever road
    /// ([`frame::follow`]); nothing for any other key, or where it closed the window.
    fn followed(
        &mut self,
        event_loop: &ActiveEventLoop,
        handle: HandleId,
        before: Option<Option<WidgetId>>,
    ) {
        if let Some(before) = before
            && let Some(&id) = self.driver.handles.get(&handle)
        {
            self.signal(event_loop, id, Signal::Followed(before));
        }
    }

    /// Sets the window's surface up again, after a frame that got no picture to draw into,
    /// with the mode the toolkit makes its surfaces with; `ask`: a new frame too.
    fn new_surface(&mut self, event_loop: &ActiveEventLoop, id: WindowId, ask: bool) {
        self.driver.has_surface = false;
        self.signal(event_loop, id, Signal::Surface { ask });
        if self.driver.has_surface {
            self.configure(id);
        }
    }

    /// The window's pointer (`Driver::set_pointer`). Our pictures are made here, where the event
    /// loop is, once for each scale a window comes to; the window is then told again.
    fn point(&mut self, event_loop: &ActiveEventLoop, id: WindowId) {
        self.signal(event_loop, id, Signal::Pointer);
        let Some(scale) = self.driver.no_cursors.take() else {
            return;
        };
        for shape in crate::pointer::OURS {
            let Some(picture) = crate::pointer::picture(shape, scale) else {
                continue;
            };
            let (side, (x, y)) = (picture.side, picture.hot);
            if let Ok(source) = CustomCursor::from_rgba(picture.rgba, side, side, x, y) {
                let cursor = event_loop.create_custom_cursor(source);
                self.driver.cursors.insert((shape, side), cursor);
            }
        }
        self.signal(event_loop, id, Signal::Pointer);
    }

    /// Whether the keys of the window go to a text field, in any window: asked of the window's
    /// widgets, which only the driver reaches.
    fn in_text(&mut self, event_loop: &ActiveEventLoop, handle: HandleId) -> bool {
        let Some(&id) = self.driver.handles.get(&handle) else {
            return false;
        };
        self.driver.in_text = false;
        self.driver.at_press = AtPress::None;
        self.driver.lent = None;
        self.signal(event_loop, id, Signal::InText);
        self.driver.in_text
    }

    /// A window's new size, or the one it was made with where the compositor took from it
    /// (`Driver::asked`): GNOME answers a new window with a size short by the title bar the program
    /// draws. Winit takes a size asked on Wayland
    /// at once and sends no `Resized` for it, so this one carries it.
    #[cfg(target_os = "linux")]
    fn whole(
        &mut self,
        event_loop: &ActiveEventLoop,
        handle: HandleId,
        size: PhysicalSize<u32>,
    ) -> PhysicalSize<u32> {
        let Some(&id) = self.driver.handles.get(&handle) else {
            return size;
        };
        if !self.driver.asked.contains_key(&id) {
            return size;
        }
        self.driver.grown = None;
        self.signal(event_loop, id, Signal::Sized(size));
        self.driver.grown.unwrap_or(size)
    }

    /// Makes the round the moves before owe, if one waits and `turn` is its time ([`Shell::due`]).
    fn owed_round(&mut self, event_loop: &ActiveEventLoop, turn: Turn) {
        if !self.driver.shell.due(turn) {
            return;
        }
        // Every window is refreshed, so any living one will do; the toolkit drops a closed one's.
        if let Some(id) = self.driver.kinds.live(self.main, &Signal::Wake) {
            self.signal(event_loop, id, Signal::Wake);
        }
    }

    /// Copy, Cut or Paste of a text field, where our worker does the clipboard; `true`: the
    /// key is used up, so the toolkit's own clipboard never sees it.
    #[cfg(target_os = "linux")]
    fn field_key(
        &mut self,
        event_loop: &ActiveEventLoop,
        handle: HandleId,
        key: &KeyEvent,
        modifiers: ModifiersState,
    ) -> bool {
        let Some(&id) = self.driver.handles.get(&handle) else {
            return false;
        };
        if self.driver.drops.is_none() {
            return false;
        }
        let event = ui_events_winit::keyboard::from_winit_keyboard_event(key.clone(), modifiers);
        let Some(asked) = crate::clipboard::asked(&event) else {
            return false;
        };
        self.signal(event_loop, id, Signal::Field(asked, key.repeat));
        take(&mut self.driver.field_took)
    }

    /// The paste key in the Report window; `true`: a picture or a file is on the clipboard
    /// and the key is used up, else the toolkit pastes the text as in any window.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    fn report_key(
        &mut self,
        event_loop: &ActiveEventLoop,
        handle: HandleId,
        pressed: &masonry::core::KeyboardEvent,
    ) -> bool {
        let Some(&id) = self.driver.handles.get(&handle) else {
            return false;
        };
        if crate::clipboard::asked(pressed) != Some(crate::clipboard::Asked::Paste) {
            return false;
        }
        self.signal(event_loop, id, Signal::PasteKey(pressed.repeat));
        take(&mut self.driver.field_took)
    }

    /// The first frames of the windows made hidden: past the toolkit by `own`, else in the
    /// toolkit's own order, the frame and then the window shown. While the graphics device is lost
    /// they wait.
    fn first_frames(&mut self, event_loop: &ActiveEventLoop) {
        for id in take(&mut self.driver.unshown) {
            if self.still() {
                self.driver.unshown.push(id);
                continue;
            }
            #[cfg(target_os = "windows")]
            if past_the_toolkit() {
                self.signal(event_loop, id, Signal::Draw { first: true });
                self.driver.first_frame_line();
                continue;
            }
            let handle = (self.driver.handles.iter()).find(|(_, other)| **other == id);
            if let Some((&handle, _)) = handle
                && !self.redraw(event_loop, handle)
            {
                self.driver.unshown.push(id);
                continue;
            }
            self.signal(event_loop, id, Signal::Show);
        }
        #[cfg(target_os = "windows")]
        {
            // Where the toolkit draws, it has shown a later window itself.
            let windows = &self.driver.windows;
            let question = self.driver.kinds.app(AppWindow::Question);
            (self.driver.raised).retain(|id| windows.contains_key(id) || question == Some(*id));
            for id in self.driver.raised.clone() {
                self.signal(event_loop, id, Signal::Raise);
            }
        }
    }

    /// A redraw of a window drawn past the toolkit; `false` where the toolkit draws.
    #[cfg(target_os = "windows")]
    fn drawn_past(&mut self, event_loop: &ActiveEventLoop, handle: HandleId) -> bool {
        if !past_the_toolkit() {
            return false;
        }
        if let Some(&id) = self.driver.handles.get(&handle) {
            self.signal(event_loop, id, Signal::Draw { first: false });
        }
        true
    }

    /// Tells the assistive programs of a window drawn past the toolkit what is new. Only the
    /// toolkit's own redraw reaches its accessibility adapter: it makes a swap chain, the
    /// renderer refuses, so nothing is presented, and the whole tree goes to the adapter. Then
    /// the swap chain goes, and the redraw the description asked for draws the window again.
    #[cfg(target_os = "windows")]
    fn tell(&mut self, event_loop: &ActiveEventLoop, id: WindowId) {
        let began = Instant::now();
        // A frame first, so that the kept nodes are what is told.
        self.signal(event_loop, id, Signal::Draw { first: false });
        // The next device tells the whole tree (`ask_for_all`).
        if self.still() {
            self.driver.own.take_news(id);
            return;
        }
        if !past_the_toolkit() || !self.driver.own.take_news(id) {
            return;
        }
        let handle = (self.driver.handles.iter()).find(|(_, other)| **other == id);
        let Some((&handle, _)) = handle else {
            return;
        };
        self.signal(event_loop, id, Signal::Describe);
        if !self.tell_by_second(event_loop, id) {
            self.toolkit(|state, driver| {
                state.handle_window_event(event_loop, handle, WindowEvent::RedrawRequested, driver);
                state.handle_suspended(event_loop);
                state.handle_resumed(event_loop, driver);
            });
        }
        self.driver.own.told(id, began);
    }

    #[cfg(not(target_os = "windows"))]
    #[allow(clippy::unused_self)]
    fn drawn_past(&mut self, _: &ActiveEventLoop, _: HandleId) -> bool {
        false
    }
}

/// Every window of View is a window of its own, never a tab of another, whatever the system
/// prefers: the documents' windows as much as About, Settings and the
/// timing log. With "Prefer tabs when opening documents" set to Always, macOS joins an
/// application's windows into tabs of one window unless the application says it organizes no
/// windows into tabs, `NSWindow.allowsAutomaticWindowTabbing`
/// (<https://developer.apple.com/documentation/appkit/nswindow/allowsautomaticwindowtabbing>),
/// a property of the class that winit sets. It is said before the first window is made:
/// masonry_winit makes the windows given at the start in `handle_resumed`, after this.
///
///
#[cfg(target_os = "macos")]
fn never_tabs(event_loop: &ActiveEventLoop) {
    use masonry_winit::winit::platform::macos::ActiveEventLoopExtMacOS;
    event_loop.set_allows_automatic_window_tabbing(false);
}

impl ApplicationHandler<MasonryUserEvent> for Application {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(target_os = "macos")]
        never_tabs(event_loop);
        if self.failed.is_some() {
            return;
        }
        if self.ready {
            self.toolkit(|state, driver| state.handle_resumed(event_loop, driver));
            return;
        }
        // The toolkit unwraps the graphics device, so without one it panics here.
        let made = catch_unwind(AssertUnwindSafe(|| {
            self.state.handle_resumed(event_loop, &mut self.driver);
        }));
        if let Err(cause) = made {
            let lost = cause
                .is::<LostFrame>()
                .then_some("the graphics device is lost");
            let cause = (cause.downcast_ref::<String>().map(String::as_str))
                .or_else(|| cause.downcast_ref::<&str>().copied())
                .or(lost)
                .unwrap_or("no message");
            let display = event_loop.owned_display_handle();
            self.failed = Some(crate::renderer::no_device(display, cause));
            event_loop.exit();
            return;
        }
        self.ready = true;
        // Before any signal, so that a window on a graphics card is drawn as the toolkit would
        // have drawn it; past the toolkit the first frame waits for `about_to_wait`, when the
        // menu bar is in, the size has arrived and the widgets are filled.
        #[cfg(target_os = "windows")]
        {
            self.signal(event_loop, self.main, Signal::Learn);
            if !past_the_toolkit() {
                self.first_frames(event_loop);
            }
        }
        self.signal(event_loop, self.main, Signal::Bind);
        if let Some(again) = self.reopen.take() {
            self.signal(event_loop, self.main, Signal::Reopen(again));
        }
        // After the windows of the last run, in the front one.
        let (arguments, values) = (take(&mut self.arguments), take(&mut self.values));
        if !(arguments.is_empty() && values.is_empty())
            && let Some(front) = self.driver.kinds.front()
        {
            let came = Came::new(arguments, OpenFrom::CommandLine);
            self.signal(event_loop, front, Signal::Started(came, values));
        }
        // The files to open again are asked for by now.
        self.driver.shell.reopened_asked();
        for event in take(&mut self.early) {
            self.user_event(event_loop, event);
        }
    }

    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        if self.failed.is_some() {
            return;
        }
        self.toolkit(|state, _| state.handle_suspended(event_loop));
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        handle: HandleId,
        mut event: WindowEvent,
    ) {
        if self.over() || self.is_nobodys(handle) {
            return;
        }
        // The same without a graphics device: the marks of an undrawn window stand, and the rest of
        // this would count frames nobody drew. The new device asks for a frame of every window.
        if !matches!(event, WindowEvent::RedrawRequested) {
            self.look_for_loss();
        } else if self.still() {
            return;
        }
        if !matches!(event, WindowEvent::RedrawRequested)
            && let Some(&id) = self.driver.handles.get(&handle)
        {
            self.driver.stirs(id);
        }
        // The toolkit draws nothing into a window of no size and leaves its marks standing, so every
        // later pass asks for a frame again, thousands in some seconds. The size that comes back with
        // the window asks for its frame; a round left owed is made by `new_events`.
        #[cfg(target_os = "windows")]
        match &event {
            WindowEvent::Resized(size) if size.width == 0 || size.height == 0 => {
                self.flat.insert(handle);
            }
            WindowEvent::Resized(_) | WindowEvent::Destroyed => {
                self.flat.remove(&handle);
            }
            WindowEvent::RedrawRequested if self.flat.contains(&handle) => return,
            _ => {}
        }
        // Before anything sees the key: it becomes the key of the sign it types.
        // And the toolkit goes by the character, so under a layout of another alphabet the chords
        // of a field get their Latin letter (`keys::latin`).
        let mut dead = false;
        if let WindowEvent::KeyboardInput { event: key, .. } = &mut event {
            let modifiers = self.modifiers.get(&handle).copied().unwrap_or_default();
            let seen = |key: &KeyEvent| {
                ui_events_winit::keyboard::from_winit_keyboard_event(key.clone(), modifiers)
            };
            let layout = self.driver.shell.session().shortcuts().layout();
            let presses = self.presses.entry(handle).or_default();
            let own = presses.own(&seen(key), layout);
            let place = crate::keys::PLACES
                .iter()
                .find(|(_, _, code)| *code == own.code);
            if let Some((_, code, _)) = place {
                key.physical_key = PhysicalKey::Code(*code);
            }
            if let Some(sign) = own.sign {
                key.logical_key = WinitKey::Character(sign.to_string().into());
                dead = true;
            }
            let pressed = seen(key);
            if let Some(letter) =
                crate::keys::latin(&pressed, ifpdf_view_commands::Platform::current())
            {
                key.logical_key = WinitKey::Character(letter.into());
            }
        }
        // The key ran a command: it is not to compose with the next character too.
        if dead && let Some(&id) = self.driver.handles.get(&handle) {
            self.signal(event_loop, id, Signal::NoDeadKey);
        }
        match event {
            // A Mac's pressure trackpad sends the pressure among the moves; nothing here reads it.
            WindowEvent::CursorMoved { .. }
            | WindowEvent::MouseWheel { .. }
            | WindowEvent::TouchpadPressure { .. } => {}
            WindowEvent::RedrawRequested => {
                self.owed_round(event_loop, Turn::Redraw(handle.into()));
            }
            _ => self.owed_round(event_loop, Turn::Event),
        }
        self.driver.moving = matches!(
            event,
            WindowEvent::CursorMoved { .. } | WindowEvent::MouseWheel { .. }
        );
        let redraw = matches!(event, WindowEvent::RedrawRequested);
        let focused = matches!(event, WindowEvent::Focused(true));
        let look = match &event {
            WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Resized(_) => Some(Look::Area),
            WindowEvent::Moved(_) => Some(Look::Moved),
            WindowEvent::Focused(true) => Some(Look::Focused),
            WindowEvent::RedrawRequested => Some(Look::Redraw),
            _ => None,
        };
        let uncovered = matches!(event, WindowEvent::Occluded(false));
        // Whether anybody sees the window: a minimized one and, where the system
        // tells it, one covered whole asks for no look at its file.
        let seen = match &event {
            WindowEvent::Occluded(hidden) => Some(!hidden),
            #[cfg(target_os = "windows")]
            WindowEvent::Resized(size) => Some(size.width > 0 && size.height > 0),
            _ => None,
        };
        if let Some(seen) = seen
            && let Some((_, window)) = self.driver.session_window(handle)
        {
            self.driver.shell.seen(window, seen);
        }
        // The side buttons are no press on what is under the pointer: the toolkit never gets them.
        // They act at the release, as Windows' own.
        if let WindowEvent::MouseInput {
            button: button @ (MouseButton::Back | MouseButton::Forward),
            state,
            ..
        } = &event
        {
            if !state.is_pressed()
                && let Some((id, _)) = self.driver.session_window(handle)
            {
                let back = *button == MouseButton::Back;
                self.signal(event_loop, id, Signal::SideButton { back });
            }
            return;
        }
        // The hands on the window: a press before its widgets see it, for what it runs
        // polls; what else there is after they have.
        let handled = match &event {
            WindowEvent::MouseInput { state, .. } => {
                if state.is_pressed()
                    && let Some((_, window, panel)) = self.driver.hands_window(handle)
                {
                    self.driver.shell.hands(window, panel, Hands::Pressing);
                }
                true
            }
            WindowEvent::KeyboardInput { .. }
            | WindowEvent::Ime(_)
            | WindowEvent::Touch(_)
            | WindowEvent::Focused(_) => true,
            _ => false,
        };
        if let WindowEvent::DroppedFile(path) = &event {
            self.drops.push((handle, path.clone()));
        }
        if let WindowEvent::ModifiersChanged(modifiers) = &event {
            let state = modifiers.state();
            self.modifiers.insert(handle, state);
            if let Some(&id) = self.driver.handles.get(&handle)
                && !self.driver.canvases(id).is_empty()
            {
                let held = ui_events_winit::keyboard::from_winit_modifier_state(state);
                let mods = crate::surface::mods(held);
                send(&self.driver.proxy, id, Signal::Modifiers(mods));
            }
            // The deeper zoom opens and closes with Alt, the pointer at rest too: no event of the
            // pointer comes, so the round is made here.
            if let Some((id, window)) = self.driver.session_window(handle)
                && self.driver.shell.modifiers(
                    window,
                    crate::surface::mods(ui_events_winit::keyboard::from_winit_modifier_state(
                        state,
                    )),
                )
            {
                send(&self.driver.proxy, id, Signal::Wake);
            }
        }
        if let WindowEvent::Focused(on) = &event {
            self.presses.remove(&handle);
            if !on && self.pressed == Some(handle) {
                self.pressed = None;
                self.driver.shell.pressing(false);
            }
        }
        // A key held when the window gains the focus comes again as synthetic: masonry_winit
        // skips it, and so does this but for `Presses`, else the Ctrl+W that closed a window closes
        // the next.
        if let WindowEvent::KeyboardInput {
            event: key,
            is_synthetic: true,
            ..
        } = &event
        {
            let held = ui_events_winit::keyboard::from_winit_keyboard_event(
                key.clone(),
                ModifiersState::empty(),
            );
            self.presses.entry(handle).or_default().held(&held);
        }
        // The widget a Tab or an arrow finds the focus on.
        let mut before = None;
        if let WindowEvent::KeyboardInput {
            event: key,
            is_synthetic: false,
            ..
        } = &event
        {
            if key.state.is_pressed()
                && let Some((_, window)) = self.driver.session_window(handle)
            {
                let hold = self.driver.shell.alt_hold(window);
                let shift = (self.modifiers.get(&handle)).is_some_and(|held| held.shift_key());
                hold.pressed(&key.logical_key, shift, key.repeat);
            }
            let modifiers = self.modifiers.get(&handle).copied().unwrap_or_default();
            let pressed =
                ui_events_winit::keyboard::from_winit_keyboard_event(key.clone(), modifiers);
            if let Some(up) = crate::keys::released(&pressed)
                && let Some((id, _)) = self.driver.session_window(handle)
                && self.driver.shell.key_up(up, Instant::now())
            {
                send(&self.driver.proxy, id, Signal::Wake);
            }
            if !self.presses.entry(handle).or_default().passes(&pressed) {
                return;
            }
            let in_text = self.in_text(event_loop, handle);
            if self.driver.at_press.takes(&pressed) {
                self.presses.entry(handle).or_default().over(&pressed);
            }
            // The Report window takes a picture whatever has the focus, but for a menu open on a text
            // field, which has every key.
            let in_report = self.driver.lent.is_none()
                && (self.driver.handles.get(&handle))
                    .is_some_and(|id| self.driver.reports.contains_key(id));
            #[cfg(target_os = "linux")]
            if (in_text || in_report) && self.field_key(event_loop, handle, key, modifiers) {
                return;
            }
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            if in_report && self.report_key(event_loop, handle, &pressed) {
                return;
            }
            if frame::moves_focus(&pressed)
                && let Some(&id) = self.driver.handles.get(&handle)
            {
                self.driver.focused = None;
                self.signal(event_loop, id, Signal::Focused);
                before = Some(self.driver.focused);
            }
            if let Some((id, signal)) = self.driver.takes_key(handle, key, modifiers) {
                self.signal(event_loop, id, signal);
                self.followed(event_loop, handle, before);
                return;
            }
            // The menu of what has the focus; the key does nothing else: the release
            // of the Mac's Return would press the button or the row that has the focus.
            if self.asks_menu(&pressed)
                && let Some(&id) = self.driver.handles.get(&handle)
            {
                self.presses.entry(handle).or_default().over(&pressed);
                self.signal(event_loop, id, Signal::MenuKey);
                return;
            }
            // A chord nobody took runs from any text field or types nothing there:
            // the text area would type its letter.
            // Quit runs from behind an open menu or list too.
            let command = frame::command_of(&self.driver.shell, &pressed);
            let platform = ifpdf_view_commands::Platform::current();
            match frame::fate(&pressed, command.as_deref(), platform, || in_text) {
                Fate::Runs(chord, key) => {
                    if let Some(&id) = self.driver.handles.get(&handle) {
                        self.signal(event_loop, id, Signal::Key(chord, key, pressed.repeat));
                        self.followed(event_loop, handle, before);
                    }
                    return;
                }
                Fate::Dropped => return,
                Fate::Widgets => {}
            }
        }

        let mut event = event;
        if let WindowEvent::KeyboardInput { event: key, .. } = &mut event
            && frame::debugs(&ui_events_winit::keyboard::from_winit_keyboard_event(
                key.clone(),
                ModifiersState::empty(),
            ))
        {
            let unnamed = masonry_winit::winit::keyboard::NativeKey::Unidentified;
            key.logical_key = WinitKey::Unidentified(unnamed);
        }
        // Whose hands count, before those of this very event are told.
        if let WindowEvent::Focused(on) = &event
            && let Some((_, window, panel)) = self.driver.hands_window(handle)
        {
            match on {
                true => self.driver.shell.focus_on(window, panel),
                false => self.driver.shell.focus_off(window, panel),
            }
        }
        // The focus lost ends the lent Hand's hold and a press in progress, before
        // Masonry sees the event: a focused widget may take its own focus change.
        if let WindowEvent::Focused(false) = &event
            && let Some((id, window)) = self.driver.session_window(handle)
        {
            let panes = self.driver.shell.session().panes(window).to_vec();
            let closed = (panes.into_iter()).fold(false, |closed, pane| {
                self.driver.shell.focus_lost(pane) | closed
            });
            if self.driver.shell.end_swap(Instant::now()) || closed {
                send(&self.driver.proxy, id, Signal::Wake);
            }
        }
        #[cfg(target_os = "linux")]
        let event = match event {
            WindowEvent::Resized(size) => {
                WindowEvent::Resized(self.whole(event_loop, handle, size))
            }
            event => event,
        };
        #[cfg(target_os = "windows")]
        let resized = match event {
            WindowEvent::Resized(size) => Some(size),
            _ => None,
        };
        // A press or a release, of the mouse or a finger.
        let pointer = match &event {
            WindowEvent::MouseInput { state, .. } => Some(state.is_pressed()),
            WindowEvent::Touch(touch) => match touch.phase {
                TouchPhase::Started => Some(true),
                TouchPhase::Moved => None,
                _ => Some(false),
            },
            _ => None,
        };
        if pointer == Some(true) {
            self.pressed = Some(handle);
            self.driver.shell.pressing(true);
        }
        let button = matches!(&event, WindowEvent::MouseInput { state, .. } if state.is_pressed());
        let began = Instant::now();
        if !(redraw && self.drawn_past(event_loop, handle)) {
            if redraw {
                if !self.redraw(event_loop, handle) {
                    self.driver.moving = false;
                    return;
                }
            } else {
                self.toolkit(|state, driver| {
                    state.handle_window_event(event_loop, handle, event, driver);
                });
            }
            if redraw && let Some(&id) = self.driver.handles.get(&handle) {
                let times = (began, Instant::now());
                if let Some(ask) = self.driver.frame_drawn(id, times, Parts::default()) {
                    self.new_surface(event_loop, id, ask);
                }
            }
        }
        if pointer == Some(false) {
            self.pressed = None;
            self.driver.shell.pressing(false);
        }
        self.followed(event_loop, handle, before);
        if button && let Some(&id) = self.driver.handles.get(&handle) {
            self.signal(event_loop, id, Signal::Noted);
        }
        if handled && let Some((id, ..)) = self.driver.hands_window(handle) {
            self.signal(event_loop, id, Signal::Hands);
        }
        #[cfg(target_os = "windows")]
        if !redraw && let Some(&id) = self.driver.handles.get(&handle) {
            if let Some(size) = resized {
                self.driver.own.resized(id, size);
            }
            if self.driver.own.stirred(id) {
                self.signal(event_loop, id, Signal::Redraw);
            }
        }
        if let Some(&id) = self.driver.handles.get(&handle) {
            // A covered window has no texture on macOS: masonry_winit drops the frame after its
            // widgets have painted, and ignores this event. What was painted is asked for here,
            // or the old picture stays.
            if uncovered {
                self.signal(event_loop, id, Signal::Redraw);
            }
            if let Some(look) = look {
                self.signal(event_loop, id, Signal::Display(look));
            }
            self.point(event_loop, id);
            #[cfg(target_os = "macos")]
            if self.driver.not_over.contains(&id) {
                self.signal(event_loop, id, Signal::Over);
            }
        }
        if focused {
            // The front document window, on every system.
            if let Some(&id) = self.driver.handles.get(&handle) {
                self.driver.set_front(id);
                self.driver.fronted(id);
                if !self.driver.questions.contains_key(&id) {
                    self.driver.ending.left();
                }
            }
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            self.driver.focus(handle);
            // Another layout chosen while other programs were in front.
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            if let Some(&id) = self.driver.handles.get(&handle) {
                self.signal(event_loop, id, Signal::Layout(None));
            }
            // A look after a curve's file, for a document window.
            if let Some((id, window)) = self.driver.session_window(handle)
                && self.driver.shell.focused(window)
            {
                send(&self.driver.proxy, id, Signal::Wake);
            }
        }
        // A press or a click may have moved the focus within the window: the Edit menu is told.
        #[cfg(target_os = "macos")]
        if handled {
            self.in_text(event_loop, handle);
        }
        #[cfg(not(target_os = "macos"))]
        if handled && let Some((id, _)) = self.driver.session_window(handle) {
            self.signal(event_loop, id, Signal::Lights);
        }
        if redraw {
            self.driver.shell.drawn(handle.into());
            self.driver.first_frame_line();
        }
        self.driver.moving = false;
    }

    fn device_event(&mut self, event_loop: &ActiveEventLoop, device: DeviceId, event: DeviceEvent) {
        if self.failed.is_some() {
            return;
        }
        self.toolkit(|state, driver| {
            state.handle_device_event(event_loop, device, event, driver);
        });
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: MasonryUserEvent) {
        if self.over() {
            return;
        }
        if let MasonryUserEvent::AccessKit(handle, _) = &event {
            if self.is_nobodys(*handle) {
                return;
            }
            // Any of its events tells of a listener; the toolkit names their type to nobody.
            if let Some(&id) = self.driver.handles.get(handle) {
                self.driver.listened.insert(id);
            }
        }
        if !self.ready && matches!(event, MasonryUserEvent::AsyncAction(..)) {
            self.early.push(event);
            return;
        }
        let wake = match &event {
            MasonryUserEvent::AsyncAction(_, action) => {
                matches!(action.downcast_ref::<Signal>(), Some(Signal::Wake))
            }
            _ => false,
        };
        if self.ready && !wake {
            self.owed_round(event_loop, Turn::Event);
        }
        let event = match event {
            MasonryUserEvent::AsyncAction(id, action) => {
                let kinds = &self.driver.kinds;
                let live = match action.downcast_ref::<Signal>() {
                    // Told in the front document window: the one that asked may be closed.
                    #[cfg(target_os = "linux")]
                    Some(Signal::NotCopied | Signal::NotPasted | Signal::NotDropped) => {
                        kinds.front()
                    }
                    // The draft is the session's: the Report window may be closed.
                    Some(Signal::RedrawAll | Signal::Picture(..)) => kinds.front(),
                    // Of every window of the program, and told once.
                    Some(Signal::Colors(_)) => {
                        (kinds.front()).or_else(|| self.driver.handles.values().next().copied())
                    }
                    Some(Signal::Layout(_)) => self.driver.handles.values().next().copied(),
                    // The loop has turned by it, which is all it is for.
                    Some(Signal::Settle) => None,
                    Some(signal) => kinds.live(id, signal),
                    None => Some(id),
                };
                let Some(live) = live else {
                    return;
                };
                MasonryUserEvent::AsyncAction(live, action)
            }
            other => other,
        };
        let window = match &event {
            MasonryUserEvent::AsyncAction(id, _) => Some(*id),
            _ => None,
        };
        if let Some(id) = window
            && self.driver.handles.values().any(|of| *of == id)
        {
            self.driver.stirs(id);
        }
        #[cfg(target_os = "windows")]
        if past_the_toolkit()
            && let MasonryUserEvent::AccessKit(handle, _) = &event
            && let Some(&id) = self.driver.handles.get(handle)
        {
            self.driver.own.asked(id);
        }
        self.toolkit(|state, driver| state.handle_user_event(event_loop, event, driver));
        if let Some(id) = window {
            self.point(event_loop, id);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.failed.is_some() {
            return;
        }
        self.close_stand_ins(event_loop);
        // The windows are closed. On Wayland one turn destroys their surfaces and the start of the
        // next sends that; on Windows a turn takes the posted message that destroys a window.
        #[cfg(not(target_os = "macos"))]
        if let Some(turns) = &mut self.left {
            *turns += 1;
            if *turns == 2 {
                event_loop.exit();
            }
            return;
        }
        let mut groups: Vec<(HandleId, Vec<PathBuf>)> = Vec::new();
        for (handle, path) in take(&mut self.drops) {
            match groups.iter_mut().find(|(other, _)| *other == handle) {
                Some((_, paths)) => paths.push(path),
                None => groups.push((handle, vec![path])),
            }
        }
        for (handle, paths) in groups {
            match self.driver.handles.get(&handle) {
                Some(&window) => {
                    let signal = Signal::Paths(Came::new(paths, OpenFrom::Drop));
                    self.signal(event_loop, window, signal);
                }
                None => tracing::warn!(count = paths.len(), "a drop onto an unknown window"),
            }
        }
        self.state.handle_about_to_wait(event_loop);
        self.driver.shell.save_arrangement();
        // Before the frame's time comes, not at it.
        self.owed_round(event_loop, Turn::Idle);
        if self.driver.shell.beat_freed() {
            send(&self.driver.proxy, self.main, Signal::Wake);
        }
        // masonry_winit 0.5.0 ends the loop on `DriverCtx::exit` only after a window event; a
        // Quit or a Close Window from a native menu comes as a user event.
        #[cfg(target_os = "macos")]
        if self.driver.exit {
            event_loop.exit();
            return;
        }
        // The windows go before `exiting` waits for the disk, then the loop turns twice more.
        #[cfg(not(target_os = "macos"))]
        if self.driver.exit {
            self.end_graphics(event_loop);
            let any = self.driver.handles.values().next().copied();
            if let Some(id) = any {
                self.signal(event_loop, id, Signal::Leave);
            }
            self.left = Some(0);
            event_loop.set_control_flow(ControlFlow::Poll);
            return;
        }
        let cure = match self.ready {
            true => self.cure(event_loop),
            false => None,
        };
        if self.failed.is_some() {
            return;
        }
        self.first_frames(event_loop);
        let wakes = [
            cure,
            self.state.next_timer_wakeup(),
            self.driver.wake_at,
            self.driver.shell.owes().map(|since| since + OWED),
            self.driver.shell.hover_due(),
        ];
        let wakeup = wakes.into_iter().flatten().min();
        #[cfg(target_os = "windows")]
        let wakeup = {
            for id in self.driver.own.take_due(Instant::now()) {
                self.signal(event_loop, id, Signal::Redraw);
            }
            for id in self.driver.own.untold(Instant::now()) {
                self.tell(event_loop, id);
            }
            wakeup.into_iter().chain(self.driver.own.wake_at()).min()
        };
        event_loop.set_control_flow(wakeup.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        if self.failed.is_some() {
            return;
        }
        let now = Instant::now();
        self.driver.shell.woke(now);
        // The drawer's wake-up: a round as a job's result gives one.
        if self.driver.wake_at.is_some_and(|at| at <= now) {
            self.driver.wake_at = None;
            send(&self.driver.proxy, self.main, Signal::Wake);
        }
        // A round owed that no redraw made, or the last hover, whose time has come.
        let owed = self.driver.shell.owes().map(|since| since + OWED);
        let due = owed.into_iter().chain(self.driver.shell.hover_due()).min();
        if due.is_some_and(|due| due <= now) {
            send(&self.driver.proxy, self.main, Signal::Wake);
        }
        // Before it has its windows the toolkit knows of no action, and warns of each.
        if self.ready {
            self.toolkit(|state, driver| state.handle_new_events(event_loop, cause, driver));
        }
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        // Nobody answers the system's question of the end any more: a log-out is not to be called off
        // while the message of a lost graphics device stands.
        #[cfg(target_os = "macos")]
        crate::platform::macos::set_asks_at_end(false);
        self.end_graphics(event_loop);
        if self.failed.is_none()
            && let Some(log) = crate::program_log::current()
        {
            log.tell(Level::INFO, "the program ends");
        }
        self.driver.shell.save_arrangement();
        self.driver.shell.save_kept_recent();
        self.driver.shell.quit();
        // One for the waits below: the deletion of the closed documents' tiles runs
        // while the logs end, and quitting takes no longer than by them alone. The settings first:
        // a choice is worth more than a log line or a deletion. The windows are gone by now.
        let deadline = Instant::now() + EXIT_WAIT;
        self.driver.shell.finish_arrangement(deadline);
        // At that end the list of the windows that stood is in the same file.
        if !matches!(self.failed, Some(RunError::GraphicsLost { .. })) {
            self.driver.shell.write_closed();
        }
        // Before the timing logs' writer ends: a timing report asks it for its file.
        self.driver.shell.finish_saves(deadline);
        // The timing logs' writer ends here, after the windows' last lines: on macOS
        // AppKit's terminate calls `exiting`, then never returns from `run_app`, so nothing
        // the application holds is dropped. Its wait is bounded: a hung disk does not hang quit.
        self.driver.shell.set_log_folder(None);
        let system = Instant::now() + EXIT_TILES;
        self.driver.shell.finish_tiles(deadline, system);
        // Before winit drops its connection: `run_app` consumes the event loop.
        #[cfg(target_os = "linux")]
        if let Some(drops) = self.driver.drops.take() {
            drops.stop();
        }
        self.state.handle_exiting(event_loop);
        // Last, for nothing bounds it, and all above has been written by now.
        self.driver.shell.finish_appends();
    }

    fn memory_warning(&mut self, event_loop: &ActiveEventLoop) {
        if self.failed.is_some() {
            return;
        }
        self.state.handle_memory_warning(event_loop);
    }
}

/// A help picture drawn from its scene in a session of its own, by the engine.
pub(crate) fn help_picture(
    help: &ifpdf_view_help::Help,
    asked: &crate::help_pictures::Asked,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<crate::scene::Picture, String> {
    if let Some(diagram) = help.diagram(&asked.scene) {
        let webp = &diagram.drawing(&asked.language).webp;
        return crate::help_pictures::decoded(webp, asked.scale);
    }
    let text = help.scene(&asked.scene).ok_or("no such scene")?;
    let scene = ifpdf_view_help::parse_scene(text)
        .map_err(|error| format!("line {}: {}", error.line, error.text))?;
    let look = crate::scene::Look {
        language: ifpdf_view_commands::Language::new(&asked.language),
        scale: f64::from(asked.scale) / 100.0,
    };
    let render = Arc::new(EngineRender);
    crate::scene::draw_scene(&scene, &[], render, &look, cancel).map_err(|error| error.to_string())
}

/// The driver of the toolkit's events: everything goes to the shell, then the requests are
/// taken and every window's view is refreshed.
struct Driver {
    /// Who the application is, for the About window.
    identity: Identity,
    /// Whether an update is under way, when another copy gives its files.
    updating: crate::copies::Updating,
    /// The windows made for files from outside, to come to the front once they are shown.
    #[cfg(target_os = "windows")]
    raised: Vec<WindowId>,
    shell: Shell,
    /// Every window by kind, the front document window and the routing.
    kinds: Windows<WindowId>,
    /// Masonry document windows to the session's.
    windows: HashMap<WindowId, ifpdf_view_commands::WindowId>,
    /// The row of tabs each of them stands for.
    rows: HashMap<WindowId, TabRowId>,
    /// The documents a dialog for the place of a file is open over, each with the one it was told by
    /// ([`Driver::dialog`]).
    dialogs: Vec<(ifpdf_view_commands::WindowId, ifpdf_view_commands::WindowId)>,
    /// What each window's frame keeps beside its widgets.
    frames: HashMap<WindowId, frame::FrameState>,
    /// What the Settings window keeps beside its widgets.
    settings: HashMap<WindowId, crate::settings_window::State>,
    /// What was last read of each window's display.
    seen: HashMap<WindowId, Seen<masonry_winit::winit::monitor::MonitorHandle>>,
    /// The displays under each window, as `platform::display::key` names them, the one with the larger
    /// part of it first; elsewhere than on Windows the one display the system names.
    on: HashMap<WindowId, Vec<String>>,
    /// The parts of each window with the colors of one display ([`place::parts`]); empty where they are
    /// today's, and no entry before the window's display is read.
    areas: HashMap<WindowId, Vec<Area>>,
    /// The person's choice as the areas have it: whether they go by the displays' profiles.
    profiles: bool,
    /// The displays' colors as the reader last told them; empty before its first answer.
    colors: Vec<ScreenColor>,
    /// The reader, from the first frame on.
    reader: Option<screen_color::Reader>,
    /// The places of the windows made again, held while the system may move them by itself.
    held: HashMap<WindowId, place::Held>,
    /// Where each document window last stood while not minimized, on Windows: a minimized one tells
    /// neither place nor size there ([`Driver::place_now`]).
    stood: HashMap<WindowId, WindowPlace>,
    /// The front one of the windows made again or arranged, since when, held in front of those in full
    /// screen and of the restored ones ([`Driver::hold_front`]).
    front_held: Option<(WindowId, Instant)>,
    /// The tab let go outside every window of the program, and where, in the space the system places
    /// windows in: its window is made there ([`Driver::follow_tabs`]).
    let_go: Option<(ifpdf_view_commands::WindowId, [f64; 2])>,
    /// The minimized windows Window › Arrange brought back, each until it has taken the focus.
    restored: Vec<WindowId>,
    /// A document window's display read at an event an area follows: it goes with the area.
    pending: HashMap<WindowId, Option<ifpdf_view_commands::Display>>,
    /// What the About window keeps beside its widgets.
    abouts: HashMap<WindowId, crate::about_window::State>,
    /// The Report window's state.
    reports: HashMap<WindowId, crate::report_window::State>,
    /// What the window of the updates keeps beside its widgets.
    updates: HashMap<WindowId, crate::update_window::State>,
    /// The same of the window that asks or tells, and what it has to (`question.rs`).
    questions: HashMap<WindowId, crate::update_window::State>,
    question: Question,
    /// Whether the program is to end, and what holds it (`ending.rs`).
    ending: Ending,
    /// The system has asked for the end since the last round.
    #[cfg(target_os = "macos")]
    terminate: bool,
    /// What the Help window keeps beside its widgets; one at most.
    helps: HashMap<WindowId, crate::help_window::State>,
    /// What each panel's own window keeps beside its widgets.
    panels: HashMap<WindowId, crate::panel_window::State>,
    /// What the window of each question about a file keeps beside its widgets.
    file_questions: HashMap<WindowId, crate::file_question::State>,
    /// The question that could open, and when it does ([`crate::windows::settled`]).
    file_question_waits: Option<(ifpdf_view_commands::WindowId, Instant)>,
    /// Those of them not yet kept over their document windows: once they show.
    #[cfg(target_os = "macos")]
    not_over: Vec<WindowId>,
    /// Where each panel's own window last was in this run.
    panel_places: HashMap<(ifpdf_view_commands::WindowId, &'static str), Position>,
    /// The tile cache's root, under which the help's pictures are kept.
    help_root: Option<PathBuf>,
    /// The list `help.licenses` opens; `None`: this copy of the program has none.
    licenses: Option<crate::licenses::List>,
    /// View's help with what modules add.
    help: &'static ifpdf_view_help::Help,
    /// The build the previous opening kept: What's New's count.
    since: Option<u32>,
    /// The title each window shows.
    titles: HashMap<WindowId, String>,
    platform: Platform,
    /// winit's windows to Masonry's, learned as each is made, the first one's by `Signal::Bind`.
    handles: HashMap<HandleId, WindowId>,
    proxy: EventLoopProxy,
    started: Instant,
    first_frame: bool,
    /// The application ends: the handler ends winit's loop at the next `about_to_wait`.
    exit: bool,
    /// When the loop wakes for the Timing Log drawer's stale content and the log
    /// window's next read.
    wake_at: Option<Instant>,
    /// The window's event handled now is a move of the pointer or a turn of the wheel: its round may
    /// wait.
    moving: bool,
    /// The answer to the last [`Signal::Focused`].
    focused: Option<WidgetId>,
    /// The answer to the last [`Signal::InText`].
    in_text: bool,
    /// Whether who has the keys acts at the press, told with `in_text` ([`crate::keys::at_press`]).
    at_press: AtPress,
    /// Who has the keys of the text field with the focus, told with `in_text`.
    lent: Option<Borrower>,
    /// The keyboard's layout, as last told; none before the first.
    layout: Option<Layout>,
    /// The answer to the last [`Signal::Surface`].
    has_surface: bool,
    /// The windows that got no picture and have asked for a new frame since their last good one.
    surface_asked: HashSet<WindowId>,
    /// When the first event of a window came after its last frame, for the log's line of the next one.
    stirred: HashMap<WindowId, Instant>,
    /// What each window was made with, until its first other size, which gives back what the
    /// compositor took from it (`Signal::Sized`); for a window made again, each short one within
    /// `place::HOLD` does.
    #[cfg(target_os = "linux")]
    asked: HashMap<WindowId, Asked>,
    /// The answer to the last [`Signal::Sized`]: the size the window has instead.
    #[cfg(target_os = "linux")]
    grown: Option<PhysicalSize<u32>>,
    /// Our pointer pictures by shape and side, made once; the scale a window has no
    /// pictures for (`Application::point`); per window the icon Masonry last showed and our picture
    /// set over it.
    cursors: HashMap<(PointerShape, u16), CustomCursor>,
    no_cursors: Option<f64>,
    cursor_shown: HashMap<WindowId, (CursorIcon, Option<(PointerShape, u16)>)>,
    /// The report's snapshots on their way to the draft, and the thumbnail of the one it holds.
    report_shots: crate::report_shot::Shots,
    /// Windows made hidden, to be shown with their first frame (`Application::first_frames`).
    unshown: Vec<WindowId>,
    /// Windows the toolkit is to draw first and show at the end of the call that makes them: a lost
    /// device ends that call before.
    made: Vec<WindowId>,
    /// The windows closed since their stand-ins were (`again`).
    gone: Vec<WindowId>,
    /// A graphics device was lost: the toolkit's first state draws no new window either.
    hides: bool,
    /// Whether a graphics card draws, and drew at the start.
    cards: again::Cards,
    /// The windows an assistive program listens to.
    listened: HashSet<WindowId>,
    /// The windows drawn past the toolkit.
    #[cfg(target_os = "windows")]
    own: own::Own,
    /// The worker of the drops and the clipboard on Wayland.
    #[cfg(target_os = "linux")]
    drops: Option<crate::platform::wayland::Drops>,
    /// The key of the last `Signal::Field` or `Signal::PasteKey` is used up.
    field_took: bool,
    /// The native menus: the core's trees and the menus made from them.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    menus: crate::menu::layer::NativeMenus,
    /// The focused window: `main` at the start, set when a window gains focus, moved when it
    /// closes, so a menu event always reaches a living window.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    cell: Arc<Mutex<WindowId>>,
}

impl Driver {
    fn after(&mut self, ctx: &mut DriverCtx<'_>) {
        self.follow_tabs(ctx);
        // Open Recent's files that need a window of their own.
        for (window, group) in self.shell.take_beside() {
            if let Some(id) = self.masonry_window(window) {
                self.open_group(id, &group, None, ctx);
            }
        }
        // Told as the first window stands, before what the start asks by itself.
        if matches!(
            self.question.shown(),
            Some(crate::question::Shown::Settings(_))
        ) && self.questions.is_empty()
        {
            self.show(AppWindow::Question, ctx);
        }
        let now = Instant::now();
        #[cfg(target_os = "macos")]
        let by = take(&mut self.terminate).then_some(By::System);
        #[cfg(not(target_os = "macos"))]
        let by = None;
        let going = &mut DriverGoing { driver: self, ctx };
        let (act, requests) = take_then_round(going, by, now);
        if self.comes_of(act, ctx) {
            return;
        }
        for request in requests {
            self.ask(request, ctx);
        }
        for (window, number) in self.shell.take_closings() {
            if let Some(id) = self.masonry_window(window) {
                send(&self.proxy, id, Signal::CloseFailed(window, number));
            }
        }
        let profiles = self.shell.session().start_arrangement().display_profile;
        if std::mem::replace(&mut self.profiles, profiles) != profiles {
            self.give_all_areas(ctx);
        }
        self.refresh(ctx);
        self.shoot(ctx);
        #[cfg(target_os = "macos")]
        self.tell_text(ctx);
        #[cfg(target_os = "macos")]
        self.tell_end(ctx);
    }

    /// Tells the system's own question of the end whether there is something to ask about, and wakes
    /// the driver when a file being saved comes to be that.
    #[cfg(target_os = "macos")]
    fn tell_end(&mut self, ctx: &mut DriverCtx<'_>) {
        let typing = self.typing(ctx);
        let (now, session) = (Instant::now(), self.shell.session());
        let seen = ending::Seen {
            risk: session.at_risk(),
            unsaved: session.unsaved(None).len(),
            holds: session.closing_held(None),
            ..ending::Seen::default()
        };
        let asked = self.ending.asked_about(&seen, now);
        // A text half typed is asked about too: it runs first, and may make work unsaved.
        crate::platform::macos::set_asks_at_end(typing || asked);
        if let Some(at) = self.ending.asked_at(now) {
            self.wake_at = Some(self.wake_at.map_or(at, |asked| asked.min(at)));
        }
    }

    /// Whether a field of any window is typed into.
    #[cfg(target_os = "macos")]
    fn typing(&self, ctx: &mut DriverCtx<'_>) -> bool {
        (self.frames.iter()).any(|(id, state)| frame::typing(ctx.render_root(*id), state))
            || (self.panels.iter())
                .any(|(id, state)| crate::panel_window::typing(ctx.render_root(*id), state))
            || (self.settings.iter())
                .any(|(id, state)| crate::settings_window::typing(ctx.render_root(*id), state))
    }

    /// The question before something is left is over: its window goes, or shows what else waits.
    fn end_question(&mut self) {
        if self.question.leave(None) {
            for id in self.questions.keys() {
                // Passed by where it has something else to show.
                send(&self.proxy, *id, Signal::CloseAnswered);
            }
        }
    }

    /// The question of a round, of what is being left.
    fn left(&self, ask: Ask) -> Left {
        let session = self.shell.session();
        let of = self.ending.leave(None).window();
        match (ask, of) {
            (Ask::Unsaved, None) => Left::Unsaved(session.unsaved(None)),
            (Ask::Unsaved, Some(window)) => {
                let going = self.shell.going(window).into_iter();
                Left::Unsaved(going.flat_map(|tab| session.unsaved(Some(tab))).collect())
            }
            (Ask::Risk(risk), None) => Left::Program(risk),
            (Ask::Risk(risk), Some(window)) => {
                let name = session.view(window).and_then(|view| view.document_name());
                Left::Document(name.unwrap_or_default().to_string(), risk)
            }
        }
    }

    /// What a round does about a leaving; whether the program ends. No window closes here: each goes
    /// by a signal.
    fn comes_of(&mut self, act: Act, ctx: &mut DriverCtx<'_>) -> bool {
        match act {
            Act::Nothing => {}
            Act::Go(leave) => {
                self.end_question();
                match leave {
                    // It looks once more there, in an event of its own.
                    Leave::Window(window) => {
                        if let Some(id) = self.masonry_window(window) {
                            let all = self.shell.going(window) == self.shell.session().tabs(window);
                            let signal = match self.shell.whole() {
                                Some(Whole::Others { stays, by }) if by == window => {
                                    Signal::CloseOthers(stays)
                                }
                                _ if all => Signal::Close,
                                _ => Signal::CloseTab(window),
                            };
                            send(&self.proxy, id, signal);
                        }
                        self.shell.set_whole(None);
                    }
                    Leave::File(window) => {
                        self.shell.go_on(window);
                        self.wake_after(true);
                    }
                    Leave::Program => {}
                }
            }
            Act::Wait(at) => {
                self.end_question();
                self.wake_at = Some(self.wake_at.map_or(at, |asked| asked.min(at)));
            }
            // What it has put away it says by its next turn.
            Act::Hold { tell } => {
                self.end_question();
                self.wake_after(tell);
            }
            Act::Ask { ask, forward } => {
                let left = self.left(ask);
                self.question.leave(Some(left));
                if forward {
                    self.show(AppWindow::Question, ctx);
                }
            }
            Act::Stay(to) => {
                self.shell.set_whole(None);
                self.end_question();
                match to {
                    None => {}
                    Some(FailedSave::Report) => self.show(AppWindow::Report, ctx),
                    Some(FailedSave::Keys) => {
                        if let Some(window) = self.kinds.front_session() {
                            let id = APP_SETTINGS.as_str().to_string();
                            let settings = serde_json::json!({ "tab": "shortcuts" });
                            self.shell.run(window, Invocation { id, settings });
                            self.wake_after(true);
                        }
                    }
                    Some(FailedSave::Window(window)) => {
                        if let Some(id) = self.masonry_window(window) {
                            self.front(id, ctx);
                        }
                    }
                }
            }
            Act::End => {
                let going = &mut DriverGoing { driver: self, ctx };
                if let Some(act) = take_before_end(going, Instant::now()) {
                    self.wake_after(true);
                    return self.comes_of(act, ctx);
                }
                self.end(ctx);
                return true;
            }
        }
        false
    }

    /// Tells the Edit menu whether a text field has the keys in the focused window, and what of an
    /// undo and a redo it has; and what Copy and Select All do to the help page there.
    #[cfg(target_os = "macos")]
    fn tell_text(&mut self, ctx: &mut DriverCtx<'_>) {
        let focused = self.cell.lock().ok().map(|cell| *cell);
        let focused = focused.filter(|id| self.handles.values().any(|other| other == id));
        let root = focused.map(|id| ctx.render_root(id));
        let (on, undoes, page) = root.map_or((false, [false; 2], [false; 2]), |root| {
            let page = crate::help_window::edits(root);
            let on = crate::keys::focused_text(root).is_some();
            (on, crate::keys::undoes(root), page)
        });
        // Where no text has them, they are the program's own two.
        let window = focused.filter(|_| !on).and_then(|id| self.windows.get(&id));
        let undoes = window.map_or(undoes, |window| self.shell.undoes(*window));
        crate::platform::macos::set_in_text(on, undoes, page);
    }

    /// The report's snapshots: each of a document that stands
    /// in its window of the system, where that has no pass pending, is drawn now, its PNG and
    /// thumbnail made on a thread of their own and sent back. A window with one pending waits
    /// for its frame: the round after it looks again, at most 100 times, then draws all the
    /// same.
    fn shoot(&mut self, ctx: &mut DriverCtx<'_>) {
        let (windows, rows, proxy) = (&self.windows, &self.rows, &self.proxy);
        let mut next = None;
        let draw = |shell: &mut Shell, asked: ifpdf_view_commands::WindowId, rounds: &mut u32| {
            let row = shell.session().row(asked);
            let Some((&id, _)) = rows.iter().find(|(_, of)| Some(**of) == row) else {
                // Its window of the system is made in the next round.
                return false;
            };
            // That window takes the tab turned to over in the next round.
            if windows.get(&id) != Some(&asked) {
                next = Some(id);
                return false;
            }
            let window = ctx.window(id);
            let base = *window.base_color();
            let root = window.render_root();
            if (root.needs_rewrite_passes() || root.needs_accessibility()) && *rounds < 100 {
                *rounds += 1;
                next = Some(id);
                return false;
            }
            let scale = root.scale_factor();
            let mut processor = crate::renderer::Processor::default();
            let drawing = Instant::now();
            let Ok((width, height, rgba)) = crate::renderer::snapshot(root, base, &mut processor)
            else {
                tracing::warn!("the report's snapshot was not drawn");
                shell.refuse_report_snapshot();
                next = Some(id);
                return true;
            };
            let drawn = drawing.elapsed();
            let proxy = proxy.clone();
            std::thread::spawn(move || {
                let making = Instant::now();
                let (width, height, rgba) = crate::renderer::within_bound(width, height, rgba);
                let Ok(png) = crate::renderer::shot_png(width, height, &rgba) else {
                    return;
                };
                let side = (160.0 * scale).round() as u32;
                let thumbnail = crate::renderer::thumbnail(width, height, &rgba, side);

                tracing::info!(
                    width,
                    height,
                    drawn_ms = drawn.as_secs_f64() * 1000.0,
                    made_ms = making.elapsed().as_secs_f64() * 1000.0,
                    png = png.len(),
                    "the report's snapshot"
                );
                send(&proxy, id, Signal::Shot(asked, png, thumbnail));
            });
            true
        };
        let again = self
            .report_shots
            .round(&mut self.shell, Instant::now(), draw);
        if let Some(at) = again {
            self.wake_at = Some(self.wake_at.map_or(at, |asked| asked.min(at)));
        }
        if let Some(id) = next {
            ctx.window(id).handle().request_redraw();
            send(&self.proxy, id, Signal::Shoot);
        }
    }

    /// A request of a command, or of an application window's own act, done.
    fn ask(&mut self, request: WindowRequest, ctx: &mut DriverCtx<'_>) {
        match request {
            WindowRequest::NewWindow => {
                self.new_window(None, ctx);
            }
            WindowRequest::Close(window) => {
                if let Some(id) = self.masonry_window(window) {
                    send(&self.proxy, id, Signal::CloseTab(window));
                }
            }
            WindowRequest::CloseAll(window) => {
                if let Some(id) = self.masonry_window(window) {
                    send(&self.proxy, id, Signal::Close);
                }
            }
            WindowRequest::CloseOthers(window) => {
                if let Some(id) = self.masonry_window(window) {
                    send(&self.proxy, id, Signal::CloseOthers(window));
                }
            }
            WindowRequest::ChooseFile(window) => {
                if let Some(id) = self.masonry_window(window) {
                    let formats: Vec<_> = self.shell.session().formats().collect();
                    let over = self.kinds.over(window).unwrap_or(id);
                    let over = ctx.window(over).handle();
                    crate::dialog::choose(self.proxy.clone(), id, over, &formats);
                }
            }
            WindowRequest::SaveFile {
                window,
                invocation,
                key,
                name,
            } => self.ask_save(window, invocation, key, (name, None), ctx),
            WindowRequest::SaveFileIn {
                window,
                invocation,
                key,
                name,
                folder,
            } => self.ask_save(window, invocation, key, (name, Some(folder)), ctx),
            WindowRequest::OpenFile {
                window,
                invocation,
                key,
                extensions,
                several,
            } => {
                if let Some(id) = self.masonry_window(window) {
                    let over = self.kinds.over(window).unwrap_or(id);
                    let over = ctx.window(over).handle();
                    let proxy = self.proxy.clone();
                    let document = asked_over(&self.shell, window, &invocation);
                    let run = (invocation, document);
                    self.dialog(window, true, false);
                    let files = (extensions, several);
                    crate::dialog::open(proxy, (id, window), over, run, key, files);
                }
            }
            WindowRequest::AddFile {
                window,
                document,
                format,
                extensions,
            } => {
                if let Some(id) = self.masonry_window(window) {
                    let over = self.kinds.over(window).unwrap_or(id);
                    let over = ctx.window(over).handle();
                    self.dialog(window, true, false);
                    let (to, files) = ((id, window), (&format[..], &extensions[..]));
                    crate::dialog::add(self.proxy.clone(), to, over, document, files);
                }
            }
            WindowRequest::Minimize(window) => {
                if let Some(id) = self.masonry_window(window) {
                    ctx.window(id).handle().set_minimized(true);
                }
            }
            WindowRequest::Front(window) => {
                if let Some(id) = self.masonry_window(window) {
                    self.front(id, ctx);
                }
            }
            WindowRequest::Arrange { window, stacked } => {
                if let Some(id) = self.masonry_window(window) {
                    self.arrange(id, stacked, ctx);
                }
            }
            WindowRequest::Show(app) => self.show(app, ctx),
            // An extension's: View's own links go by `Driver::browse`.
            WindowRequest::Browse { window, address } => {
                if let Some(id) = self.masonry_window(window) {
                    let proxy = self.proxy.clone();
                    let error = not_browsed_site(&address);
                    let failed = move || send(&proxy, id, Signal::NotOpened(Some(window), error));
                    crate::platform::browse::browse(address, failed);
                }
            }
            WindowRequest::Reveal { window, path } => {
                if let Some(id) = self.masonry_window(window) {
                    let proxy = self.proxy.clone();
                    let told = path.display().to_string();
                    let failed = move || send(&proxy, id, Signal::NotRevealed(Some(window), told));
                    crate::platform::reveal::reveal(path, failed);
                }
            }
            WindowRequest::Snapshot(window) => self.report_shots.ask(window, Instant::now()),
            WindowRequest::PastePicture(sends) => self.paste_picture(sends),
            WindowRequest::Help { window, page } => {
                let page = page.unwrap_or_else(|| self.help_context(window, ctx));
                self.show(AppWindow::Help, ctx);
                let id = self.helps.keys().next().copied();
                if let Some(id) = id {
                    let scale = ctx.window(id).handle().scale_factor();
                    if let Some(state) = self.helps.get_mut(&id) {
                        let session = self.shell.session();
                        let (registrar, texts) = (self.shell.registrar(), self.shell.texts());
                        let root = ctx.render_root(id);
                        crate::help_window::go(
                            root, state, session, registrar, texts, &page, scale,
                        );
                        // The next keys are the page's.
                        let _ = ctx.render_root(id).focus_on(None);
                    }
                }
            }
            WindowRequest::HelpSite { page } => {
                if let Some(site) = self.identity.site {
                    let session = self.shell.session();
                    let (offer, language) = (session.offer(), session.language());
                    let address = crate::help_window::site_address(
                        self.help,
                        &offer,
                        site,
                        page.as_deref(),
                        &language,
                    );
                    let error = not_browsed(&address);
                    self.browse(address, error);
                }
            }
            WindowRequest::Licenses { window } => {
                if let Some(list) = &self.licenses {
                    let window = window.or_else(|| self.kinds.front_session());
                    let id = window.and_then(|window| self.masonry_window(window));
                    let proxy = self.proxy.clone();
                    list.open(move |path| {
                        let error = ifpdf_view_commands::Error::new("licenses.open");
                        if let Some(id) = id {
                            send(
                                &proxy,
                                id,
                                Signal::NotOpened(window, error.arg("path", path.display())),
                            );
                        }
                    });
                }
            }
            WindowRequest::PanelWindow { window, panel, on } => {
                if on {
                    self.open_panel(window, panel, ctx);
                } else if let Some(id) = self.kinds.panel(window, panel) {
                    send(&self.proxy, id, Signal::ClosePanel);
                }
            }
            other => tracing::info!(request = ?other, "a window request of a later task"),
        }
    }

    /// What F1 in `window` asks the help for: what the window in front is ([`Windows::help`]), else
    /// the focused panel, the check that
    /// is on, the tool; Start with no document window.
    fn help_context(
        &mut self,
        window: Option<ifpdf_view_commands::WindowId>,
        ctx: &mut DriverCtx<'_>,
    ) -> String {
        let session = self.shell.session();
        if let Some(reference) = self.kinds.help(session.settings_shown()) {
            return reference;
        }
        let check = window
            .and_then(|window| session.view(window))
            .and_then(ifpdf_view_commands::View::check);
        let id = window.and_then(|window| self.masonry_window(window));
        match id.and_then(|id| Some((id, self.frames.get(&id)?))) {
            Some((id, state)) => frame::help_context(Some((ctx.render_root(id), state)), check),
            None => frame::help_context(None::<(&mut masonry::app::RenderRoot, _)>, None),
        }
    }

    /// Puts a text on the clipboard, the one way of View's own Copy: on Wayland by our worker, a
    /// refusal told; elsewhere by the signal the toolkit's own copy sends.
    fn copy(&mut self, window: WindowId, text: String, ctx: &mut DriverCtx<'_>) {
        #[cfg(target_os = "linux")]
        if let Some(drops) = &self.drops {
            if !drops.copy(window, text) {
                self.refuse(NOT_COPIED);
            }
            return;
        }
        ctx.render_root(window)
            .emit_signal(RenderRootSignal::ClipboardStore(text));
    }

    /// Whether View can take a picture from the clipboard: not under X11.
    fn pastes(&self) -> bool {
        #[cfg(target_os = "linux")]
        let pastes = self.drops.is_some();
        #[cfg(not(target_os = "linux"))]
        let pastes = true;
        pastes
    }

    /// Asks the clipboard for the picture of the report, at the sending `sends`: it comes back as
    /// [`Signal::Picture`]. Where there is no worker of the clipboard, as under X11, it cannot be read.
    fn paste_picture(&self, sends: u64) {
        let proxy = self.proxy.clone();
        // Told in the front document window: this one is nobody's.
        let came = move |came| send(&proxy, WindowId::next(), Signal::Picture(sends, came));
        #[cfg(target_os = "macos")]
        crate::platform::macos::picture(came);
        #[cfg(target_os = "windows")]
        crate::platform::windows::picture(came);
        #[cfg(target_os = "linux")]
        if !(self.drops.as_ref()).is_some_and(|drops| drops.picture(sends)) {
            came(Err(NoPicture::Unread));
        }
    }

    /// The command that takes the picture on the clipboard into the report, from the window `id`.
    fn run_paste(&mut self, id: WindowId, ctx: &mut DriverCtx<'_>) {
        let command = REPORT_PASTE.as_str();
        let run = ifpdf_view_commands::Invocation::bare(command);
        self.run_from(id, command, |shell, window| shell.run(window, run), ctx);
    }

    /// Asked first on every road a paste comes by: `true` where the window is the Report
    /// window and the paste is used up there, for a picture or a file on the clipboard ran
    /// `report.paste`; a `held` key runs it once. `false`: the paste goes on as in any window.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    fn paste_in_report(&mut self, id: WindowId, held: bool, ctx: &mut DriverCtx<'_>) -> bool {
        use crate::clipboard::Takes;
        let used = matches!(self.report_takes(id), Some(Takes::Picture | Takes::File));
        if used && !held {
            self.run_paste(id, ctx);
        }
        used
    }

    /// What the paste key takes now in the Report window; none in any other.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    fn report_takes(&self, id: WindowId) -> Option<crate::clipboard::Takes> {
        use crate::clipboard::{Asker, takes};
        if !self.reports.contains_key(&id) {
            return None;
        }
        #[cfg(target_os = "macos")]
        let holds = crate::platform::macos::holds();
        #[cfg(target_os = "windows")]
        let holds = crate::platform::windows::holds();
        Some(takes(holds, Asker::Key))
    }

    /// Whether Paste of a text field's menu is lit: a text is on the clipboard, in the Report window
    /// anything a paste does something with there. On Linux always ([`crate::clipboard::holds_text`]).
    fn lights_paste(&self, id: WindowId) -> bool {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        if let Some(takes) = self.report_takes(id) {
            return takes != crate::clipboard::Takes::Nothing;
        }
        #[cfg(target_os = "linux")]
        let _ = id;
        crate::clipboard::holds_text()
    }

    /// The same under Wayland, where the worker alone sees what the clipboard holds: it gives the
    /// text to the field with the focus, or says that a picture is there ([`Signal::PastePicture`]).
    #[cfg(target_os = "linux")]
    fn paste_in_report(&mut self, id: WindowId, held: bool, ctx: &mut DriverCtx<'_>) -> bool {
        let Some(drops) = &self.drops else {
            return false;
        };
        if !self.reports.contains_key(&id) {
            return false;
        }
        let field = crate::keys::focused_text(ctx.render_root(id));
        if !drops.paste(id, field, !held) {
            self.refuse(NOT_PASTED);
        }
        true
    }

    /// Copy, Cut or Paste in the window's text field with the focus; `false`: no such field. Cut
    /// deletes once the worker has the text, by an empty paste: the toolkit's own way to delete a
    /// selection. A held key copies once, for winit repeats it with no act the system knows of.
    #[cfg(target_os = "linux")]
    fn field(
        &mut self,
        id: WindowId,
        (asked, held): (crate::clipboard::Asked, bool),
        ctx: &mut DriverCtx<'_>,
    ) -> bool {
        use crate::clipboard::Asked;
        use crate::widgets::text_edit::TextEdit;
        if asked == Asked::Paste && self.paste_in_report(id, held, ctx) {
            return true;
        }
        let Some(drops) = &self.drops else {
            return false;
        };
        let root = ctx.render_root(id);
        let Some(field) = crate::keys::focused_text(root) else {
            return false;
        };
        if asked == Asked::Paste {
            if !drops.paste(id, Some(field), false) {
                self.refuse(NOT_PASTED);
            }
            return true;
        }
        if held {
            return true;
        }
        let widget = root.get_widget(field);
        let field = widget.and_then(|widget| widget.downcast::<TextEdit>());
        let selected = field.and_then(|field| field.selected().map(str::to_string));
        let Some(text) = selected else {
            return true;
        };
        if !drops.copy(id, text) {
            self.refuse(NOT_COPIED);
        } else if asked == Asked::Cut {
            root.handle_text_event(TextEvent::ClipboardPaste(String::new()));
        }
        true
    }

    /// What a menu asks of the text field of the window that has the focus: the field's own menu, the bar of
    /// Linux, the Edit menu of Windows and macOS. `false`: nothing there to do it to. The menu that
    /// has the text's keys is closed first.
    fn edit(&mut self, id: WindowId, edit: Edit, ctx: &mut DriverCtx<'_>) -> bool {
        crate::keys::take_back(ctx.render_root(id));
        // The help page's words go the way of its key: under Wayland the toolkit has no clipboard.
        if edit == Edit::Copy
            && let Some(text) = crate::help_window::copied(ctx.render_root(id))
        {
            self.copy(id, text, ctx);
            return true;
        }
        #[cfg(target_os = "linux")]
        if self.drops.is_some()
            && let Some(asked) = crate::clipboard::Asked::by(edit)
        {
            return self.field(id, (asked, false), ctx);
        }
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        if edit == Edit::Paste && self.paste_in_report(id, false, ctx) {
            return true;
        }
        if crate::keys::edit(ctx.render_root(id), edit, crate::clipboard::text) {
            return true;
        }
        let window = self.windows.get(&id).copied();
        window.is_some_and(|window| self.shell.undo(window, edit))
    }

    /// An action of a text field's menu, in any kind of window: the menu asked for, or a pick of what
    /// [`Edit`] knows, of the bar too. Any other comes back.
    fn of_text(
        &mut self,
        id: WindowId,
        ctx: &mut DriverCtx<'_>,
        widget: WidgetId,
        action: ErasedAction,
    ) -> Option<ErasedAction> {
        match TextMenu::of(&action) {
            None => return Some(action),
            Some(TextMenu::Asked(at)) => {
                let pastes = self.lights_paste(id);
                let root = ctx.render_root(id);
                crate::menu::open_on_text(root, (widget, at), pastes, &self.shell, self.platform);
            }
            Some(TextMenu::Shown) => {
                ctx.render_root(id).focus(widget);
            }
            Some(TextMenu::Picked(edit)) => {
                self.edit(id, edit, ctx);
            }
        }
        None
    }

    /// A failure of the clipboard or of a drop told in the front document window.
    #[cfg(target_os = "linux")]
    fn refuse(&mut self, code: &'static str) {
        if let Some(window) = self.kinds.front_session() {
            let error = ifpdf_view_commands::Error::new(code);
            self.shell.refuse(window, error);
        }
    }

    /// Every window refreshed after a round.
    fn refresh(&mut self, ctx: &mut DriverCtx<'_>) {
        self.shell.refreshing(Instant::now());
        // every text a widget shows this round resolves in the stored language.
        let language = self.shell.session().language();
        if let Some(reader) = &self.reader {
            reader.speak(language.tag());
        }
        crate::content::set_language(language);
        // A scroll or a zoom moves the page under a resting pointer: the aim is asked each round.
        for window in self.windows.values() {
            for pane in self.shell.session().panes(*window).to_vec() {
                self.shell.aimed(pane);
            }
        }
        if let Some(text) = self.shell.take_copy()
            && let Some(front) = self.kinds.front()
        {
            self.copy(front, text, ctx);
        }
        let mut left = Vec::new();
        let mut typed = false;
        for (&id, &window) in &self.windows {
            let root = ctx.render_root(id);
            if let Some(state) = self.frames.get_mut(&id) {
                if !frame::refresh_middle(root, &mut self.shell, window, state) {
                    continue;
                }
                let (mut data, ran) =
                    frame::to_show(root, &mut self.shell, window, state, self.platform);
                typed |= ran;
                frame::light(root, &mut data, state);
                // A row under the pointer that went away runs its `leave`.
                if let Some(leave) = frame::refresh(root, self.shell.texts(), &data, state) {
                    left.push((window, leave));
                }
                frame::tend_canvases(root, state, &self.shell);
                // What a command opened, a menu or the picker, is hands too.
                if self.shell.hands(window, None, frame::hands(root, state)) {
                    send(&self.proxy, id, Signal::Wake);
                }
                if let Some(at) = frame::wake(state, Instant::now()) {
                    self.wake_at = Some(self.wake_at.map_or(at, |asked| asked.min(at)));
                }
                // macOS: the focused window's model, the front document window's while an
                // application window is focused; Windows: each window's bar.
                #[cfg(any(target_os = "macos", target_os = "windows"))]
                {
                    let focused = self.cell.lock().map(|cell| *cell).ok();
                    let shown = focused.and_then(|focused| self.kinds.menu_window(focused));
                    let shows = self.platform != Platform::MacOs || shown == Some(window);
                    if shows && self.menus.is_installed(window) {
                        let menus = match focused.filter(|_| self.platform == Platform::MacOs) {
                            Some(front) => self.of_front(front, data.menus),
                            None => data.menus,
                        };
                        let keys = self.shell.session().shortcuts();
                        self.menus.update(window, &menus, keys);
                    }
                }
                if self.titles.get(&id) != Some(&data.title) {
                    ctx.window(id).handle().set_title(&data.title);
                    self.titles.insert(id, data.title);
                }
            }
        }
        // A tab turned to shows the picture it had; the next round asks for it.
        if self.shell.refreshed() {
            self.wake_at = Some(Instant::now());
        }
        self.refresh_apps(ctx);
        self.refresh_panels(ctx);
        self.refresh_file_questions(ctx);
        // A drawer that kept stale content asks one wake-up when it may be built again.
        if let Some(at) = self.shell.take_wake() {
            self.wake_at = Some(self.wake_at.map_or(at, |asked| asked.min(at)));
        }
        // Its row is forgotten: the round after it ends. So does the one after a text half typed ran.
        if typed || !left.is_empty() {
            for (window, leave) in left {
                self.shell.input(window, Input::Hover(leave));
            }
            self.after(ctx);
        }
    }

    /// The application windows refreshed: the log window reads the log at most every 250 ms
    /// and follows the front document window; its title names that window. The
    /// Settings window shows the stored settings; its title follows the language; on
    /// its Memory tab it asks a wake-up every 250 ms while the disk store's thread works.
    /// The About window and its title follow the language.
    fn refresh_apps(&mut self, ctx: &mut DriverCtx<'_>) {
        if self.kinds.apps().is_empty() {
            return;
        }
        for (id, state) in &mut self.settings {
            let root = ctx.render_root(*id);
            crate::settings_window::round(root, state, &mut self.shell);
            let texts = self.shell.texts();
            let now = Instant::now();
            crate::settings_window::repaint(root, state, now);
            // The in-use line follows the disk store's thread with no event; a repaint
            // asked after the window's making or focus.
            let wake = crate::settings_window::wake(state, self.shell.session(), now);
            if let Some(at) = wake {
                self.wake_at = Some(self.wake_at.map_or(at, |asked| asked.min(at)));
            }
            let title = crate::settings_window::title(texts, &self.shell.session().language());
            if self.titles.get(id) != Some(&title) {
                ctx.window(*id).handle().set_title(&title);
                self.titles.insert(*id, title);
            }
        }
        self.refresh_reports(ctx);
        // The last check of the package runs, or Restart may be pressed: the windows' places go
        // with it.
        let opening = matches!(
            self.shell.session().update_state(),
            UpdateState::Opening | UpdateState::NoOpener | UpdateState::Installed
        );
        if opening {
            self.tell_places(ctx);
        }
        // The question answered in Settings: its window has nothing more to show.
        if *self.shell.session().update_state() == UpdateState::Idle {
            for id in self.updates.keys() {
                send(&self.proxy, *id, Signal::Close);
            }
        }
        for (id, state) in &mut self.updates {
            let root = ctx.render_root(*id);
            let (session, now) = (self.shell.session(), Instant::now());
            let running = self.identity.build.as_ref().map_or(0, |build| build.number);
            let of = (session, self.shell.registrar());
            crate::update_window::refresh(root, state, of, running, now);
            crate::update_window::repaint(root, state, now);
            if let Some(at) = crate::update_window::wake(state) {
                self.wake_at = Some(self.wake_at.map_or(at, |asked| asked.min(at)));
            }
            let title = crate::update_window::title(self.shell.texts(), &session.language());
            if self.titles.get(id) != Some(&title) {
                ctx.window(*id).handle().set_title(&title);
                self.titles.insert(*id, title);
            }
        }
        for (id, state) in &mut self.questions {
            let root = ctx.render_root(*id);
            if let Some(shown) = self.question.shown() {
                let language = self.shell.session().language();
                let platform = self.shell.session().shortcuts().platform();
                let of = (
                    self.shell.texts(),
                    &language,
                    platform,
                    &*self.identity.name,
                );
                crate::question::refresh(root, state, of, shown);
            }
            crate::update_window::repaint(root, state, Instant::now());
            if let Some(at) = crate::update_window::wake(state) {
                self.wake_at = Some(self.wake_at.map_or(at, |asked| asked.min(at)));
            }
        }
        for (id, state) in &mut self.abouts {
            let root = ctx.render_root(*id);
            let texts = self.shell.texts();
            crate::about_window::refresh(root, state, self.shell.session(), texts);
            crate::about_window::repaint(root, state, Instant::now());
            if let Some(at) = crate::about_window::wake(state) {
                self.wake_at = Some(self.wake_at.map_or(at, |asked| asked.min(at)));
            }
            let language = self.shell.session().language();
            let title = crate::about_window::title(state, texts, &language);
            if self.titles.get(id) != Some(&title) {
                ctx.window(*id).handle().set_title(&title);
                self.titles.insert(*id, title);
            }
        }
        for (id, state) in &mut self.helps {
            let root = ctx.render_root(*id);
            let session = self.shell.session();
            let (registrar, texts) = (self.shell.registrar(), self.shell.texts());
            let now = Instant::now();
            crate::help_window::refresh(root, state, session, registrar, texts, now);
            if let Some(at) = crate::help_window::wake(state, now) {
                self.wake_at = Some(self.wake_at.map_or(at, |asked| asked.min(at)));
            }
            let title = crate::help_window::title(state, texts);
            if self.titles.get(id) != Some(&title) {
                ctx.window(*id).handle().set_title(&title);
                self.titles.insert(*id, title);
            }
        }
        let front = self.kinds.front();
        let session = self.kinds.front_session();
        let language = self.shell.session().language();
        let status = session
            .and_then(|window| self.shell.session().last_save(window))
            .map(|end| match end {
                Ok(name) => crate::shell::saved_text(self.shell.texts(), &language, name),
                Err(error) => self.shell.texts().error(&language, error),
            })
            .unwrap_or_default();
        let source = front.and_then(|front| self.titles.get(&front)).cloned();
        let now = Instant::now();
        for (id, app) in self.kinds.apps() {
            if app != AppWindow::TimingLog {
                continue;
            }
            let root = ctx.render_root(id);
            let wake = crate::log_window::refresh(
                root,
                self.shell.session().timing(),
                self.shell.texts(),
                &language,
                (session.map(|window| window.0), status.clone()),
                now,
            );
            if let Some(at) = wake {
                self.wake_at = Some(self.wake_at.map_or(at, |asked| asked.min(at)));
            }
            let source = source.clone().unwrap_or_else(|| {
                crate::content::text(
                    self.shell.texts(),
                    &ifpdf_view_commands::Text::Key(TextKey::message("log-window-all")),
                )
            });
            let title = (self.shell.texts())
                .get(
                    &language,
                    &TextKey::message("log-window-title"),
                    &[("source", source)],
                )
                .unwrap_or_default();
            if self.titles.get(&id) != Some(&title) {
                ctx.window(id).handle().set_title(&title);
                self.titles.insert(id, title);
            }
        }
    }

    /// The Report windows refreshed from the session: the thumbnail of the
    /// reported window's snapshot shown, a new snapshot asked after the clearing, the title in
    /// the interface's language.
    fn refresh_reports(&mut self, ctx: &mut DriverCtx<'_>) {
        let ids: Vec<WindowId> = self.reports.keys().copied().collect();
        let here = (self.identity.site, self.pastes());
        for id in ids {
            let thumbnail = self.report_shots.thumbnail(&self.shell).cloned();
            let Some(state) = self.reports.get_mut(&id) else {
                continue;
            };
            let root = ctx.render_root(id);
            let (session, texts) = (self.shell.session(), self.shell.texts());
            let run = crate::report_window::refresh(
                root,
                state,
                (session, here),
                thumbnail.as_ref(),
                texts,
            );
            crate::report_window::back(root, state);
            crate::report_window::repaint(root, state, Instant::now());
            if let Some(at) = crate::report_window::wake(state) {
                self.wake_at = Some(self.wake_at.map_or(at, |asked| asked.min(at)));
            }
            let title = crate::report_window::title(texts, &session.language());
            if self.titles.get(&id) != Some(&title) {
                ctx.window(id).handle().set_title(&title);
                self.titles.insert(id, title);
            }
            if let Some(run) = run {
                let command = run.id.clone();
                self.run_from(id, &command, |shell, window| shell.run(window, run), ctx);
            }
        }
    }

    /// An address handed to the browser from an application window; where none opens, `error` told
    /// in the front document window.
    fn browse(&mut self, address: String, error: ifpdf_view_commands::Error) {
        if let Some(window) = self.kinds.front_session()
            && let Some(id) = self.masonry_window(window)
        {
            let proxy = self.proxy.clone();
            let failed = move || send(&proxy, id, Signal::NotOpened(None, error));
            crate::platform::browse::browse(address, failed);
        }
    }




    fn app_action(
        &mut self,
        id: WindowId,
        ctx: &mut DriverCtx<'_>,
        widget: WidgetId,
        action: ErasedAction,
    ) {
        use crate::log_window::{LIST, LogAct};
        match self.kinds.kind(id) {
            Some(Kind::App(AppWindow::TimingLog)) => {}
            Some(Kind::App(AppWindow::Settings)) => {
                let Some(state) = self.settings.get_mut(&id) else {
                    return;
                };
                let text = gives_text(&action);
                let root = ctx.render_root(id);
                let run = crate::settings_window::act(root, state, widget, action);
                crate::settings_window::into_view(ctx.render_root(id), state);
                let window = self.runs_in(id);
                match run {
                    Some(Input::Run(run)) => {
                        let takes = !text && half_typed::come_before(&self.shell, &run);
                        self.after_typed(id, window, takes, ctx, |driver, ctx| {
                            driver.run_asked(id, Some(run), ctx);
                        });
                    }
                    Some(input) => {
                        if let Some(window) = self.runs_in(id) {
                            self.shell.input(window, input);
                        }
                    }
                    None => {}
                }
                return;
            }
            Some(Kind::App(AppWindow::Report)) => {
                use crate::report_window::Asked;
                let asked = (self.reports.get(&id))
                    .and_then(|state| crate::report_window::act(state, (widget, &action)));
                match asked {
                    Some(Asked::Close) => send(&self.proxy, id, Signal::Close),
                    Some(Asked::Run(run)) => {
                        let command = run.id.clone();
                        self.run_from(id, &command, |shell, window| shell.run(window, run), ctx);
                    }
                    Some(Asked::Browse { address, error }) => self.browse(address, error),
                    Some(Asked::Copy(text)) => self.copy(id, text, ctx),
                    None => {}
                }
                return;
            }
            Some(Kind::App(AppWindow::Update)) => {
                use crate::update_window::Asked;
                let asked = (self.updates.get(&id))
                    .and_then(|state| crate::update_window::act(state, (widget, &action)));
                let mut run = |run: Invocation, ctx: &mut DriverCtx<'_>| {
                    let command = run.id.clone();
                    self.run_from(id, &command, |shell, window| shell.run(window, run), ctx);
                };
                match asked {
                    Some(Asked::Run(asked)) => run(asked, ctx),
                    Some(Asked::RunAndClose(asked)) => {
                        run(asked, ctx);
                        send(&self.proxy, id, Signal::Close);
                    }
                    Some(Asked::Copy(text)) => {
                        self.copy(id, text, ctx);
                        self.shell.update_command_copied();
                    }
                    Some(Asked::Show(path)) => self.show_file(id, path),
                    Some(Asked::Close) => send(&self.proxy, id, Signal::Close),
                    Some(Asked::Yes | Asked::Drop) | None => {}
                }
                return;
            }
            Some(Kind::App(AppWindow::Question)) => {
                use crate::update_window::Asked;
                let asked = (self.questions.get(&id))
                    .and_then(|state| crate::update_window::act(state, (widget, &action)));
                match asked {
                    // With nothing left to ask it only closes.
                    Some(asked @ (Asked::Yes | Asked::Drop)) => {
                        if self.answer(Some(asked == Asked::Yes), ctx) {
                            send(&self.proxy, id, Signal::CloseAnswered);
                        }
                    }
                    Some(Asked::Show(path)) => self.show_file(id, path),
                    Some(Asked::Close) => send(&self.proxy, id, Signal::Close),
                    _ => {}
                }
                return;
            }
            Some(Kind::App(AppWindow::About)) => {
                use crate::about_window::Asked;
                let (texts, front) = (self.shell.texts(), self.kinds.front_session());
                let asked = self.abouts.get(&id).and_then(|state| {
                    crate::about_window::act(state, texts, (widget, &action), front)
                });
                match asked {
                    Some(Asked::Close) => send(&self.proxy, id, Signal::Close),
                    // The program's own address, told whole.
                    Some(Asked::Request(WindowRequest::Browse { address, .. })) => {
                        let error = not_browsed(&address);
                        self.browse(address, error);
                    }
                    Some(Asked::Request(request)) => self.ask(request, ctx),
                    Some(Asked::Copy(text)) => self.copy(id, text, ctx),
                    None => {}
                }
                return;
            }
            Some(Kind::App(AppWindow::Help)) => {
                let web = (self.helps.get(&id))
                    .and_then(|state| crate::help_window::web(state, (widget, &action)));
                if let Some(address) = web {
                    let error = not_browsed(&address);
                    self.browse(address, error);
                    return;
                }
                let run = self.helps.get_mut(&id).and_then(|state| {
                    let (registrar, texts) = (self.shell.registrar(), self.shell.texts());
                    let root = ctx.render_root(id);
                    crate::help_window::act(root, state, registrar, texts, (widget, &action))
                });
                self.run_asked(id, run, ctx);
                return;
            }
            _ => return,
        }
        let act = match action.downcast::<LogAct>() {
            Ok(act) => Some(*act),
            Err(_) => None,
        };
        let save = act.is_some_and(|act| crate::log_window::act(ctx.render_root(id), act));
        if save {
            let save = ifpdf_view_commands::timing::LOG_SAVE.as_str();
            let run = ifpdf_view_commands::Invocation::bare(save);
            self.run_from(id, save, |shell, window| shell.run(window, run), ctx);
            return;
        }
        let texts = self.shell.texts();
        let language = self.shell.session().language();
        ctx.render_root(id).edit_widget_with_tag(LIST, |mut list| {
            crate::log_window::format(&mut list, texts, &language);
        });
    }

    /// The field of a panel's own window or of the settings window whose list `chord` opens.
    fn list_of(&self, id: WindowId, chord: Chord) -> Option<WidgetId> {
        match self.kinds.fields(id) {
            Fields::Panel => crate::panel_window::takes_key(self.panels.get(&id)?, chord),
            Fields::Settings => crate::settings_window::takes_key(self.settings.get(&id)?, chord),
            Fields::Document | Fields::Help | Fields::Nobody => None,
        }
    }

    /// What a step of the number of the field in use of a panel's own window or of the settings
    /// window runs, if `chord` is one.
    fn step_of(
        &self,
        id: WindowId,
        chord: Chord,
        ctx: &mut DriverCtx<'_>,
    ) -> Option<Option<Invocation>> {
        let root = ctx.render_root(id);
        match self.kinds.fields(id) {
            Fields::Panel => crate::panel_window::step(root, self.panels.get(&id)?, chord),
            Fields::Settings => crate::settings_window::step(root, self.settings.get(&id)?, chord),
            Fields::Document | Fields::Help | Fields::Nobody => None,
        }
    }

    /// Whether a text's menu, or a document window's menu or list, is open, which has all keys but Quit's
    /// ([`frame::lists`], [`frame::fate`]).
    fn lists(&self, id: WindowId, ctx: &mut DriverCtx<'_>) -> bool {
        let root = ctx.render_root(id);
        let state = self.frames.get(&id);
        crate::keys::lent(root).is_some() || state.is_some_and(|state| frame::lists(root, state))
    }

    /// The signal of a key the window's field in use gives away before Masonry sees it, if it does.
    fn takes_key(
        &self,
        handle: HandleId,
        key: &KeyEvent,
        modifiers: ModifiersState,
    ) -> Option<(WindowId, Signal)> {
        let id = *self.handles.get(&handle)?;
        let event = ui_events_winit::keyboard::from_winit_keyboard_event(key.clone(), modifiers);
        // A menu that has the keys of a text field keeps them all, in every kind of window.
        if let Some(taken) = frame::lent_key(self.lent, self.frames.get(&id), &event) {
            return taken.map(|(chord, key)| (id, Signal::Key(chord, key, event.repeat)));
        }
        let settings = self.settings.get(&id);
        if let Some(heard) = settings.and_then(|state| crate::settings_window::hears(state, &event))
        {
            return Some((id, Signal::Heard(heard)));
        }
        let asks = self.file_questions.get(&id);
        if asks.is_some_and(|state| crate::file_question::hears(state, &event)) {
            return Some((id, Signal::Heard(crate::settings_window::Heard::Shut)));
        }
        let bound = |chord| frame::bound_chord(&self.shell, chord);
        let (chord, key) = match self.kinds.fields(id) {
            Fields::Document => frame::takes_key(self.frames.get(&id)?, &event, bound)?,
            Fields::Panel => crate::panel_window::gives_key(self.panels.get(&id)?, &event, bound)?,
            Fields::Settings => {
                crate::settings_window::gives_key(self.settings.get(&id)?, &event, bound)?
            }
            Fields::Help => crate::keys::of(&event)
                .filter(|(chord, _)| self.kinds.help_step(id, *chord).is_some())?,
            Fields::Nobody => return None,
        };
        Some((id, Signal::Key(chord, key, event.repeat)))
    }

    /// Reads the display of window `id` by [`look`]: described anew also after a focus on a system
    /// that tells moves.
    fn read_display(
        &mut self,
        id: WindowId,
        ctx: &mut DriverCtx<'_>,
        after: Look,
    ) -> Option<Option<ifpdf_view_commands::Display>> {
        let handle = ctx.window(id).handle();
        let scale = handle.scale_factor();
        let monitor = crate::platform::display::current(handle);
        if let Some(key) = monitor.as_ref().and_then(crate::platform::display::key) {
            self.give_areas(id, handle, &key);
        }
        let again = !cfg!(target_os = "linux") && after == Look::Focused;
        let mut seen = self.seen.remove(&id);
        let pixels = monitor.as_ref().map(|monitor| monitor.size().into());
        let read = look(&mut seen, monitor, pixels, scale, again, |monitor| {
            crate::platform::display::describe(Some(handle), monitor, scale)
        });
        if let Some(seen) = seen {
            self.seen.insert(id, seen);
        }
        if let Some(new) = &read {
            tracing::debug!(display = ?new, scale, "a window's display");
        }
        read
    }

    /// The display of window `id` looked at after `look`'s event, passed on where it changed:
    /// with the area that follows, or alone. Whether anything was passed on.
    fn look_display(&mut self, id: WindowId, ctx: &mut DriverCtx<'_>, look: Look) -> bool {
        let window = self.windows.get(&id).copied();
        let mut passed = false;
        if look == Look::Redraw {
            if let (Some(window), Some(display)) = (window, self.pending.remove(&id)) {
                self.shell.set_display(window, display);
                passed = true;
            }
            if !cfg!(target_os = "linux") {
                return passed;
            }
        }
        let read = self.read_display(id, ctx, look);
        // Two displays of one description have each their own profile.
        passed |= self.give_color(id);
        let Some(display) = read else {
            return passed;
        };
        match window {
            Some(_) if look == Look::Area => {
                self.pending.insert(id, display);
                passed
            }
            Some(window) => {
                self.shell.set_display(window, display);
                true
            }
            None => self.settings_display(id, display),
        }
    }

    /// Finds the displays under the window `id`, which the system names `key`, and makes its areas of
    /// their tables; a window whose areas are others than before is asked for a redraw.
    fn give_areas(&mut self, id: WindowId, handle: &Window, key: &str) {
        let (window, displays) = place::displays(handle, key);
        let mut on: Vec<_> = place::under(window, displays.iter().map(|(_, at)| *at))
            .into_iter()
            .filter_map(|n| Some(displays.get(n)?.0.clone()))
            .collect();
        if on.is_empty() {
            on.push(key.to_string());
        }
        self.on.insert(id, on);
        let of = |(key, at): (String, _)| {
            let color = screen_color::of(&self.colors, &key);
            (at, color.and_then(ScreenColor::table).cloned())
        };
        let tables: Vec<_> = displays.into_iter().map(of).collect();
        let areas = place::parts(self.profiles, window, &tables);
        let none = areas.is_empty();
        let before = self.areas.insert(id, areas).unwrap_or_default();
        if self.areas.get(&id) == Some(&before) {
            return;
        }
        if none {
            crate::renderer::forget(id);
        }
        handle.request_redraw();
    }

    /// Makes the areas of every window anew, after another answer of the displays' reader or another
    /// choice of the person's.
    fn give_all_areas(&mut self, ctx: &mut DriverCtx<'_>) {
        let tables = || self.colors.iter().map(ScreenColor::table);
        let shared = tables().next().flatten();
        let shared = shared.filter(|_| self.profiles && tables().all(|table| table == shared));
        crate::renderer::share(shared.cloned());
        let windows: Vec<_> = (self.on.iter())
            .filter_map(|(&id, on)| Some((id, on.first()?.clone())))
            .collect();
        for (id, key) in windows {
            self.give_areas(id, ctx.window(id).handle(), &key);
        }
    }

    /// Nothing is left of the colors of a window that is closed.
    fn forget_color(&mut self, id: WindowId) {
        self.on.remove(&id);
        self.areas.remove(&id);
        crate::renderer::forget(id);
    }

    /// Gives the document window `id` the color of the display with the larger part of it, and what
    /// there is to say of the others. Whether it is another one than before.
    fn give_color(&mut self, id: WindowId) -> bool {
        let Some(&window) = self.windows.get(&id) else {
            return false;
        };
        let on = self.on.get(&id).map_or(&[][..], Vec::as_slice);
        let color = on.split_first().and_then(|(key, others)| {
            let color = screen_color::of(&self.colors, key)?;
            let display = self.seen.get(&id).and_then(|seen| seen.display.as_ref());
            let name = display.map_or(key, |display| &display.name);
            let other = |key: &String| match screen_color::of(&self.colors, key) {
                Some(color) => color.told(key),
                None => ScreenColor::unknown(key).told(key),
            };
            // Only on Wayland does the system not tell on which of them the window stands.
            let several = cfg!(target_os = "linux") && self.colors.len() > 1;
            Some(DisplayColor {
                among: several.then(|| name.clone()),
                beside: others.iter().map(other).collect(),
                ..color.told(name)
            })
        });
        self.shell.set_color(window, color)
    }

    /// The Settings window's display changed: kept in its state, the View tab rebuilt.
    /// Whether it is the Settings window.
    fn settings_display(
        &mut self,
        id: WindowId,
        display: Option<ifpdf_view_commands::Display>,
    ) -> bool {
        match self.settings.get_mut(&id) {
            Some(state) => {
                crate::settings_window::set_display(state, display);
                true
            }
            None => false,
        }
    }

    /// The document window of a winit window, Masonry's and the session's.
    fn session_window(
        &self,
        handle: HandleId,
    ) -> Option<(WindowId, ifpdf_view_commands::WindowId)> {
        let id = *self.handles.get(&handle)?;
        Some((id, *self.windows.get(&id)?))
    }

    /// The window of a winit window whose hands are told: its document's session
    /// window, and its panel where it is a panel's own.
    fn hands_window(
        &self,
        handle: HandleId,
    ) -> Option<(
        WindowId,
        ifpdf_view_commands::WindowId,
        Option<&'static str>,
    )> {
        let id = *self.handles.get(&handle)?;
        let (window, panel) = self.kinds.hands_of(id)?;
        Some((id, window, panel))
    }

    /// The window of the system a document stands in, shown there or not.
    fn masonry_window(&self, window: ifpdf_view_commands::WindowId) -> Option<WindowId> {
        let row = self.shell.session().row(window)?;
        let mut rows = self.rows.iter();
        rows.find(|(_, of)| **of == row).map(|(&id, _)| id)
    }

    /// Brings the windows of the system to the rows of the session, first in every round after
    /// commands: one whose row shows another document takes it over with all that is told of a window
    /// once, one without a row goes by a signal of its own
    /// ([`Driver::close`] says why), and a row without a window gets one.
    fn follow_tabs(&mut self, ctx: &mut DriverCtx<'_>) {
        // The program ends: its windows go by the way of that.
        if self.shell.session().windows().is_empty() {
            return;
        }
        let shown = |driver: &Self, id: &WindowId| {
            let row = driver.rows.get(id)?;
            driver.shell.session().row_shown(*row)
        };
        let gone = |(id, _): &(WindowId, _)| shown(self, id).is_none();
        let windows: Vec<_> = self.windows.iter().map(|(&id, &was)| (id, was)).collect();
        for (id, was) in windows.iter().copied().filter(gone).collect::<Vec<_>>() {
            // Its document may stand in another window by now.
            if self.shell.session().view(was).is_some()
                && let Some(state) = self.frames.get(&id)
            {
                frame::leave_field(ctx.render_root(id), state, &mut self.shell, was);
            }
            for panel in self.kinds.panels(was) {
                self.take_typed(panel, ctx);
                self.kinds.remove(panel);
                self.panels.remove(&panel);
                send(&self.proxy, panel, Signal::Gone);
            }
            self.panel_places.retain(|(of, _), _| *of != was);
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            self.menus.close(was);
            self.rows.remove(&id);
            self.windows.remove(&id);
            self.kinds.remove(id);
            send(&self.proxy, id, Signal::Gone);
        }
        let turned: Vec<_> = (windows.into_iter())
            .filter_map(|(id, was)| Some((id, was, shown(self, &id)?)))
            .filter(|(id, was, now)| {
                let differ = |state| frame::panes_differ(state, &self.shell, *now);
                was != now || self.frames.get(id).is_some_and(differ)
            })
            .collect();
        for (id, was, now) in &turned {
            if was != now {
                self.shell.turned_from(*was);
            }
            let display = self.pending.remove(id);
            let display = display.or_else(|| self.seen.get(id).map(|seen| seen.display.clone()));
            if let Some(state) = self.frames.get_mut(id) {
                let root = ctx.render_root(*id);
                let shell = &mut self.shell;
                frame::turned(root, state, shell, (*was, *now), display.flatten());
            }
        }
        // The panes alone are others there: all that goes by the active one stands.
        let turned: Vec<_> = (turned.into_iter())
            .filter(|(_, was, now)| was != now)
            .collect();
        if !turned.is_empty() {
            let pairs: Vec<_> = turned.iter().map(|(_, was, now)| (*was, *now)).collect();
            let of = |window| crate::windows::now_of(&pairs, window);
            self.kinds.turned(&pairs);
            for (id, state) in &mut self.panels {
                let now = of(state.window);
                crate::panel_window::turned(ctx.render_root(*id), state, &mut self.shell, now);
            }
            let places = take(&mut self.panel_places).into_iter();
            self.panel_places = (places.map(|((of_, panel), at)| ((of(of_), panel), at))).collect();
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            self.menus.turned(&pairs);
        }
        for (id, was, now) in turned {
            self.windows.insert(id, now);
            self.give_color(id);
            if self.kinds.front() == Some(id) {
                self.shell.set_front(now);
            }
            if self.kinds.focused() == Some(id) {
                self.shell.focus_on(now, None);
                if self.shell.turned_in_focus(was, now) {
                    send(&self.proxy, id, Signal::Wake);
                }
            }
        }
        for row in self.shell.session().rows() {
            if !self.rows.values().any(|of| *of == row)
                && let Some(window) = self.shell.session().row_shown(row)
                && let Some(front) = self.kinds.front()
            {
                let handle = ctx.window(front).handle();
                let (size, at) = place::beside(handle);
                let let_go = self.let_go.take_if(|(tab, _)| *tab == window);
                let at = match let_go {
                    Some((_, pointer)) => place::at_pointer(handle, size, pointer).or(at),
                    None => at,
                };
                let attributes = document_attributes(&self.identity, size);
                self.window_of(window, attributes, at, ctx);
            }
        }
    }

    /// The document `tab`, dragged out of the row of the window `id` and let go at `at`, a point of
    /// its inside or past it: over the frame of its own window it stays; over
    /// another document window it goes there, over the row at the place, else right of the tab shown;
    /// elsewhere it gets a window of its own at the pointer.
    fn tab_away(
        &mut self,
        id: WindowId,
        tab: ifpdf_view_commands::WindowId,
        at: Point,
        ctx: &mut DriverCtx<'_>,
    ) {
        let Some(&window) = self.windows.get(&id) else {
            return;
        };
        let handle = ctx.window(id).handle();
        if place::holds(handle, at) {
            return;
        }
        let under = crate::platform::pointer::under(handle);
        let over = under.and_then(|under| {
            (self.windows.keys().copied()).find(|id| {
                let number = crate::platform::pointer::number(ctx.window(*id).handle());
                number == Some(under)
            })
        });
        tracing::info!(?tab, ?at, ?over, "a tab let go outside its window");
        let settings = match over {
            Some(over) if over == id => return,
            Some(over) => {
                let at = crate::platform::pointer::within(ctx.window(over).handle());
                let slot = at.and_then(|at| frame::tab_slot(ctx.render_root(over), at));
                let to = self.windows.get(&over).map(|window| window.0);
                match slot {
                    Some(slot) => serde_json::json!({ "tab": tab.0, "to": to, "at": slot }),
                    None => serde_json::json!({ "tab": tab.0, "to": to }),
                }
            }
            None => {
                let pointer = place::on_screen(ctx.window(id).handle(), at);
                self.let_go = pointer.map(|pointer| (tab, pointer));
                serde_json::json!({ "tab": tab.0 })
            }
        };
        let run = crate::menu::run(ifpdf_view_commands::TAB_MOVE.as_str(), settings);
        self.shell.input(window, Input::Run(run));
    }

    /// A new document window beside the front one, as large ([`place::beside`]); the system gives it
    /// the focus as it shows, on Linux by the activation `token`.
    fn new_window(
        &mut self,
        token: Option<String>,
        ctx: &mut DriverCtx<'_>,
    ) -> Option<(WindowId, ifpdf_view_commands::WindowId)> {
        let front = self.kinds.front()?;
        let (size, at) = place::beside(ctx.window(front).handle());
        let attributes = document_attributes(&self.identity, size);
        #[cfg(target_os = "linux")]
        let attributes = with_token(attributes, token);
        #[cfg(not(target_os = "linux"))]
        let _ = token;
        let made = self.document_window(attributes, at, ctx);
        #[cfg(target_os = "linux")]
        self.asked.insert(
            made.0,
            Asked {
                least: None,
                size,
                until: None,
            },
        );
        Some(made)
    }

    /// Files that came together to the window `id`, every way in: each document to a window of its
    /// own, or all to the window given to ([`Shell::group`]). The window of the first one; none
    /// where it could not be made or a question stands first.
    fn open_files(
        &mut self,
        id: WindowId,
        mut came: Came,
        token: Option<String>,
        ctx: &mut DriverCtx<'_>,
    ) -> Option<ifpdf_view_commands::WindowId> {
        let given = self.kinds.given(id, came.from);
        let Some((id, window, from)) =
            given.and_then(|(id, from)| Some((id, *self.windows.get(&id)?, from)))
        else {
            tracing::info!(
                files = came.paths.len(),
                "files for a window that is closed"
            );
            return None;
        };
        came.from = from;
        if from == OpenFrom::Drop {
            // winit's drop has no place; its signal comes in the same turn of the loop.
            let at = came.at;
            let at = at.or_else(|| crate::platform::pointer::within(ctx.window(id).handle()));
            came.on_row = at.is_some_and(|at| frame::tab_slot(ctx.render_root(id), at).is_some());
            tracing::debug!(?at, on_row = came.on_row, "where the files were dropped");
        }
        let group = self.shell.group(window, came);
        if crate::question::is_asked_of(&group) {
            self.question.ask(Held { window, group });
            self.show_by(AppWindow::Question, token, ctx);
            None
        } else {
            self.open_group(id, &group, token, ctx)
        }
    }

    /// Tells the attendants a start with parameters, once its files are being opened; one without
    /// is told by its files alone.
    fn tell_start(
        &mut self,
        values: Values,
        files: &[PathBuf],
        window: Option<ifpdf_view_commands::WindowId>,
    ) {
        if !values.is_empty() {
            let files = files.iter().map(crate::copies::absolute).collect();
            let start = ifpdf_view_commands::Start::new(values, files, window);
            self.shell.session_mut().started(start);
        }
    }

    /// Shows the file in its folder, asked in the window `id` of the updates' frame. A failure is told
    /// in a document window's status line, for that window has none.
    fn show_file(&self, id: WindowId, path: PathBuf) {
        let (proxy, told) = (self.proxy.clone(), path.display().to_string());
        let front = self.kinds.front_session();
        let front = front.and_then(|window| self.masonry_window(window));
        let to = front.unwrap_or(id);
        let failed = move || send(&proxy, to, Signal::NotRevealed(None, told));
        crate::platform::reveal::reveal(path, failed);
    }

    /// The question's answer, Yes or, where that is offered, Don't Save, none for Cancel; whether
    /// none is left to ask. The groups answered Yes then open, each
    /// where it was given to, else at the front document window; the question's window is the
    /// caller's to close.
    fn answer(&mut self, save: Option<bool>, ctx: &mut DriverCtx<'_>) -> bool {
        let yes = save.is_some();
        if matches!(
            self.question.shown(),
            Some(crate::question::Shown::Leave(Left::Unsaved(_)))
        ) {
            let leave = self.ending.leave(None);
            take_before_answer(&mut DriverGoing { driver: self, ctx }, leave, save);
        }
        match self.question.shown() {
            None => return false,
            Some(crate::question::Shown::Leave(left)) => {
                // The round after this goes on, or brings the report forward.
                let of = self.ending.leave(None).window();
                let going = of.map(|window| self.shell.going(window));
                let going: Vec<_> = match going {
                    None => vec![None],
                    Some(going) => going.into_iter().map(Some).collect(),
                };
                match (left, save) {
                    (_, None) => {}
                    (Left::Unsaved(_), Some(save)) => {
                        for of in going {
                            self.shell.session_mut().answer_unsaved(of, save);
                        }
                    }
                    (Left::Program(_) | Left::Document(..), Some(_)) => {
                        for of in going {
                            self.shell.session_mut().give_up_saves(of);
                        }
                        if of.is_none() {
                            self.shell.stop_saves();
                        }
                    }
                }
                self.ending.answer(yes);
            }
            Some(_) => {}
        }
        let Some(groups) = self.question.answer(yes) else {
            return false;
        };
        for Held { window, mut group } in groups {
            let id = self.masonry_window(window).or_else(|| {
                group.leave_tool();
                self.kinds.front()
            });
            if let Some(id) = id {
                self.open_group(id, &group, None, ctx);
            }
        }
        true
    }

    /// Opens a group given to the document window `id`, the front one for files from outside View:
    /// there, in tabs of it, or in windows of their own ([`Windows::for_files`]), each coming to the front, the last
    /// one's staying there, on Linux by the activation `token`. The window of the first of them.
    fn open_group(
        &mut self,
        id: WindowId,
        group: &Group,
        mut token: Option<String>,
        ctx: &mut DriverCtx<'_>,
    ) -> Option<ifpdf_view_commands::WindowId> {
        let window = *self.windows.get(&id)?;
        let outside = group.from.outside();
        let mut together = self.shell.open_here(window, group);
        // What was put aside there runs no job that would wake the round that asks.
        self.wake_after(true);
        if group.parts.is_empty() {
            self.shell.keep(together);
            // macOS brings the program forward itself.
            if outside && !cfg!(target_os = "macos") {
                self.bring_forward(id, token, ctx);
            }
            return Some(window);
        }
        if group.tabs {
            let first = self.shell.open_tabs(window, group, &mut together);
            self.shell.keep(together);
            if outside && !cfg!(target_os = "macos") {
                self.bring_forward(id, token, ctx);
            }
            return first;
        }
        let mut first = None;
        if !outside {
            // The new windows stand beside it.
            self.set_front(id);
        }
        let count = group.parts.len();
        let given = (!outside).then_some(id);
        let places = (self.kinds).for_files(count, given, |window| self.shell.is_empty(window));
        for (at, (place, files)) in places.into_iter().zip(&group.parts).enumerate() {
            let token = token.take_if(|_| at + 1 == count);
            let taken = match place {
                Some(id) => {
                    self.bring_forward(id, token, ctx);
                    self.windows.get(&id).map(|window| (id, *window))
                }
                None => self.new_window(token, ctx),
            };
            let Some((id, window)) = taken else {
                break;
            };
            #[cfg(target_os = "windows")]
            if place.is_none() {
                self.bring_forward(id, None, ctx);
            }
            // The system's word comes later: the next new window stands beside this one.
            self.set_front(id);
            // Nor does the front one of the windows made again take the focus back.
            if let Some((held, _)) = &mut self.front_held {
                *held = id;
            }
            first = first.or(Some(window));
            let (made, from) = (place.is_none(), group.from);
            (self.shell).open_part(window, made, files, from, &mut together);
        }
        self.shell.keep(together);
        first
    }

    /// Brings a document window to the front with the focus, as far as the system lets this
    /// process: on Wayland by the activation `token` alone, on Windows by the right the process
    /// that gave the files passed on, and not before the window is shown.
    fn bring_forward(&mut self, id: WindowId, token: Option<String>, ctx: &mut DriverCtx<'_>) {
        let handle = ctx.window(id).handle();
        #[cfg(target_os = "windows")]
        {
            self.raised.retain(|other| *other != id);
            if handle.is_visible() == Some(false) {
                self.raised.push(id);
            } else {
                foreground(handle);
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            handle.set_minimized(false);
            handle.focus_window();
        }
        #[cfg(target_os = "linux")]
        if let (Some(drops), Some(token)) = (&self.drops, token) {
            drops.activate(id, token);
        }
        #[cfg(not(target_os = "linux"))]
        let _ = token;
    }

    /// A document window a person picked by its row of the Window menu comes to the front. On
    /// Wayland by a token View's own worker asks for the act in the window in front.
    fn front(&mut self, id: WindowId, ctx: &mut DriverCtx<'_>) {
        #[cfg(target_os = "linux")]
        if self.wayland(ctx) {
            if let Some(drops) = &self.drops {
                drops.front(self.kinds.focused().unwrap_or(id), id);
            }
            return;
        }
        self.bring_forward(id, None, ctx);
    }

    /// Whether the files of another copy are taken now: the start still waits, and this copy neither
    /// ends nor is being updated, for then the files would go with it.
    fn takes(&self, request: &crate::copies::Request) -> bool {
        request.is_in_time()
            && !self.exit
            && !self.ending.is_coming()
            && *self.shell.session().update_state() != UpdateState::Starting
            && !self.updating.is_under_way()
    }

    /// The windows of the last run made again, one for a row of tabs: from the back one, which `first`, the window of the
    /// start, becomes, to the front one, for on Wayland no program can raise a window. Each at its
    /// place, with its file.
    fn reopen(&mut self, first: WindowId, again: &Again, ctx: &mut DriverCtx<'_>) {
        let mut windows = Vec::new();
        for row in again.rows() {
            let Some(kept) = again.windows.get(row.shown) else {
                continue;
            };
            let handle = ctx.window(first).handle();
            let at = (kept.place.as_ref()).and_then(|place| place::back(handle, place));
            let made = if windows.is_empty() {
                if let Some(at) = at {
                    handle.set_outer_position(place::point(at));
                }
                self.windows.get(&first).map(|window| (first, *window))
            } else {
                let attributes = kept_attributes(&self.identity, kept.place);
                Some(self.document_window(attributes, at.map(place::point), ctx))
            };
            let Some((id, window)) = made else {
                return;
            };
            if let Some(held) = place::Held::of(at, id != first, Instant::now()) {
                self.held.insert(id, held);
            }
            #[cfg(target_os = "linux")]
            if let Some(place) = kept.place.filter(|p| !p.maximized && !p.full_screen) {
                let [width, height] = place.size;
                let size = LogicalSize::new(width, height);
                let until = Instant::now() + place::HOLD;
                let asked = Asked {
                    least: None,
                    size,
                    until: Some(until),
                };
                self.asked.insert(id, asked);
            }
            // The system's word comes later, and a file given at the start goes to the front one.
            self.set_front(id);
            windows.push(window);
        }
        if cfg!(target_os = "macos") {
            self.front_held = self.kinds.front().map(|front| (front, Instant::now()));
        }
        self.shell.reopen(&windows, again);
    }

    /// Tells the session where every document window stands, for the start that makes them again.
    fn tell_places(&mut self, ctx: &mut DriverCtx<'_>) {
        for (&id, &window) in &self.windows {
            let place = self.place_now(id, ctx.window(id).handle());
            self.shell.set_window_place(window, place);
        }
    }

    /// Where the document window `id` stands, or stood before it was minimized.
    fn place_now(&self, id: WindowId, window: &Window) -> WindowPlace {
        let stood = (self.stood.get(&id)).filter(|_| window.is_minimized() == Some(true));
        stood.copied().unwrap_or_else(|| place::place_of(window))
    }

    /// Window › Arrange: the document windows a person can see now share the work area of the
    /// display of `from`, the window the command ran in, side by side or `stacked`. Everything is asked
    /// before anything moves. The focus stays, and the others come right under its window.
    fn arrange(&mut self, from: WindowId, stacked: bool, ctx: &mut DriverCtx<'_>) {
        // Each window of the system once, by its tab shown.
        let session = self.shell.session();
        let open: Vec<_> = (session.rows().into_iter())
            .filter_map(|row| session.row_shown(row))
            .collect();
        let focused = self.kinds.focused().unwrap_or(from);
        let mut states = Vec::new();
        let mut windows = Vec::new();
        for id in (open.into_iter()).filter_map(|window| self.masonry_window(window)) {
            let handle = ctx.window(id).handle();
            let state = if handle.fullscreen().is_some() {
                place::State::Elsewhere
            } else if handle.is_minimized() == Some(true) {
                place::State::Minimized
            } else if crate::platform::display::here(handle) {
                place::State::Here
            } else {
                place::State::Elsewhere
            };
            states.push(state);
            windows.push((id, state, self.place_now(id, handle)));
        }
        tracing::info!(?states, stacked, "windows to arrange");
        let taking: Vec<_> = (place::taking(&states).into_iter())
            .filter_map(|at| windows.get(at))
            .collect();
        let Some(&first) = taking.first() else {
            return;
        };
        let full = ctx.window(from).handle().fullscreen().is_some();
        let source = (windows.iter()).find(|(id, ..)| *id == from && !full);
        let (source, _, stands) = source.unwrap_or(first);
        let Some((work, unit)) = place::room(ctx.window(*source).handle(), stands) else {
            return;
        };
        let corners: Vec<[f64; 2]> = (taking.iter())
            .map(|(.., stands)| place::corner(stands).unwrap_or(work[0]))
            .collect();
        for (id, state, _) in &taking {
            let handle = ctx.window(*id).handle();
            if *state == place::State::Minimized {
                handle.set_minimized(false);
            }
            // The borders of a maximized window are others. Asked after the restore: winit calls no
            // minimized window maximized.
            if cfg!(target_os = "windows") && handle.is_maximized() {
                handle.set_maximized(false);
            }
        }
        let Some(borders) = place::Borders::of(ctx.window(first.0).handle()) else {
            return;
        };
        let least = [LEAST.width + borders.rim[0], LEAST.height + borders.rim[1]];
        let cells = place::tiled(taking.len(), stacked, work, least.map(|side| side * unit));
        let holds: Vec<usize> = cells.iter().map(Vec::len).collect();
        let order = place::seated(&corners, &holds, stacked);
        let seats = (order.into_iter()).filter_map(|at| taking.get(at));
        for (cell, (id, ..)) in cells.into_iter().flatten().zip(seats) {
            let at = place::fill(ctx.window(*id).handle(), cell, &borders, unit);
            // The system may move it by itself a moment later.
            match place::Held::of(Some(at), false, Instant::now()) {
                Some(held) => self.held.insert(*id, held),
                None => self.held.remove(id),
            };
        }
        // On macOS a restored window takes the focus once its animation has ended.
        if cfg!(target_os = "macos") {
            self.restored = (taking.iter())
                .filter(|(_, state, _)| *state == place::State::Minimized)
                .map(|(id, ..)| *id)
                .collect();
            if !self.restored.is_empty() {
                self.front_held = Some((focused, Instant::now()));
            }
        }
        if full {
            return;
        }
        if !ctx.window(focused).handle().has_focus() {
            #[cfg(target_os = "windows")]
            foreground(ctx.window(focused).handle());
            #[cfg(not(target_os = "windows"))]
            ctx.window(focused).handle().focus_window();
        }
        let Some(top) = crate::platform::display::number(ctx.window(focused).handle()) else {
            return;
        };
        let mut below: Vec<WindowId> = (taking.iter().map(|(id, ..)| *id))
            .filter(|id| *id != focused)
            .collect();
        // The last one comes right under.
        below.sort_by_key(|id| *id == from);
        for id in below {
            crate::platform::display::under(ctx.window(id).handle(), top);
        }
    }

    /// The window `id` has the focus. On macOS a window made in full screen takes it a moment after
    /// the windows made later have shown, and the display goes to its space: the front one of those
    /// made again takes it back. So does the window that had it from one Window › Arrange restored,
    /// once: a person's own click on that one after counts.
    fn hold_front(&mut self, id: WindowId, ctx: &mut DriverCtx<'_>) {
        let over = |(_, since): &mut (WindowId, Instant)| since.elapsed() >= place::HOLD;
        self.front_held.take_if(over);
        let restored = self.restored.iter().position(|of| *of == id);
        if let Some((front, _)) = self.front_held
            && front != id
            && (restored.is_some() || ctx.window(id).handle().fullscreen().is_some())
        {
            if let Some(at) = restored {
                self.restored.swap_remove(at);
            }
            ctx.window(front).handle().focus_window();
        }
    }

    /// The window `id` is in front: a document window as such, by a panel's own the one it belongs
    /// to.
    fn set_front(&mut self, id: WindowId) {
        self.kinds.focus(id);
        if let Some(window) = self.kinds.front_session() {
            self.shell.set_front(window);
        }
    }

    /// A document window more, empty, of these `attributes`, to stand at `at`, with the arrangement of
    /// new windows.
    ///
    /// Its handle is known at once, so that its first focus event finds the window and macOS's menus
    /// take its model.
    fn document_window(
        &mut self,
        attributes: WindowAttributes,
        at: Option<Position>,
        ctx: &mut DriverCtx<'_>,
    ) -> (WindowId, ifpdf_view_commands::WindowId) {
        let window = self.shell.open_window();
        (self.window_of(window, attributes, at, ctx), window)
    }

    /// The window of the system for `window` of the session, which has none, and so for its row.
    fn window_of(
        &mut self,
        window: ifpdf_view_commands::WindowId,
        attributes: WindowAttributes,
        at: Option<Position>,
        ctx: &mut DriverCtx<'_>,
    ) -> WindowId {
        crate::content::set_language(self.shell.session().language());
        let middle = self.shell.session().middle();
        let (root, state) = frame::frame(self.shell.texts(), self.platform, middle);
        let id = WindowId::next();
        let attributes = self.hidden(id, attributes);
        // GNOME's window manager passes over a place set on a hidden window.
        #[cfg(target_os = "linux")]
        let attributes = match at {
            Some(at) => attributes.with_position(at),
            None => attributes,
        };
        ctx.create_window(
            NewWindow::new_with_id(id, attributes, root.erased()).with_base_color(BASE),
        );
        // While the toolkit keeps it hidden. Not by the attributes: on macOS winit divides their
        // place by the main display's scale.
        #[cfg(not(target_os = "linux"))]
        if let Some(at) = at {
            ctx.window(id).handle().set_outer_position(at);
        }
        self.kinds.add(id, Kind::Document(window));
        self.windows.insert(id, window);
        self.rows
            .extend(self.shell.session().row(window).map(|row| (id, row)));
        self.shell.watch_pointer(window, state.pointer());
        self.frames.insert(id, state);
        self.bind(id, ctx);
        id
    }

    /// The keyboard's layout told by the system, at the start and whenever it may be another: the
    /// one place that gives it to the session. Whether it is another.
    fn set_layout(&mut self, layout: Layout) -> bool {
        if self.layout.as_ref() == Some(&layout) {
            return false;
        }
        let [alone, primary] = layout.signs();
        tracing::debug!(alone, primary, "keyboard layout");
        self.shell.set_layout(layout.clone());
        self.layout = Some(layout);
        true
    }

    /// The handle of the system window of `id` known, so that its events find it; on Windows it
    /// tells of another keyboard layout from now on.
    fn learn(&mut self, id: WindowId, ctx: &mut DriverCtx<'_>) {
        let window = ctx.window(id).handle();
        self.handles.insert(window.id(), id);
        #[cfg(target_os = "windows")]
        {
            use masonry_winit::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let raw = window.window_handle().map(|handle| handle.as_raw());
            if let Ok(RawWindowHandle::Win32(handle)) = raw {
                let proxy = self.proxy.clone();
                crate::platform::layout::watch(handle.hwnd.get(), move || {
                    send(&proxy, id, Signal::Layout(None));
                });
            }
        }
    }

    /// What a document window just made needs of its system window: its handle known, so that events
    /// and drops find it, its least size on Linux, its menus.
    fn bind(&mut self, id: WindowId, ctx: &mut DriverCtx<'_>) {
        self.learn(id, ctx);
        #[cfg(target_os = "linux")]
        hold_least(ctx.window(id).handle(), LEAST);
        #[cfg(target_os = "linux")]
        if let Some(drops) = &self.drops {
            use masonry_winit::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let window = ctx.window(id).handle().window_handle();
            if let Ok(RawWindowHandle::Wayland(surface)) = window.map(|handle| handle.as_raw()) {
                drops.bind(surface.surface, id);
            }
        }
        #[cfg(target_os = "macos")]
        crate::platform::macos::keep_keys();
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        self.install_menus(id, ctx);
    }

    /// The own window of `panel` of `window`: brought to the front where it is open, else made, the
    /// first time 40 logical pixels right and down of the document window, after where it last was in
    /// this run.
    fn open_panel(
        &mut self,
        window: ifpdf_view_commands::WindowId,
        panel: &'static str,
        ctx: &mut DriverCtx<'_>,
    ) {
        use crate::panel_window::{MIN_SIZE, OFFSET, SIZE, WINDOW};
        if let Some(id) = self.kinds.panel(window, panel) {
            let handle = ctx.window(id).handle();
            handle.set_minimized(false);
            handle.focus_window();
            return;
        }
        let Some(document) = self.masonry_window(window) else {
            return;
        };
        let (root, state) = crate::panel_window::root(window, panel);
        let content = self.shell.session().window_content(window, panel);
        let title = crate::panel_window::title(self.shell.texts(), &content);
        let place = self
            .panel_places
            .get(&(window, panel))
            .copied()
            .or_else(|| {
                let handle = ctx.window(document).handle();
                let at = place::stands(handle)?;
                Some(place::moved(at, OFFSET, handle.scale_factor()))
            });
        let id = WindowId::next();
        let attributes = Window::default_attributes()
            .with_title(title.clone())
            .with_inner_size(LogicalSize::new(SIZE.0, SIZE.1))
            .with_min_inner_size(LogicalSize::new(MIN_SIZE.0, MIN_SIZE.1));
        // Off Linux after the making, as in `document_window`: macOS takes the attributes' place for
        // the content's, and the one kept is the frame's.
        #[cfg(target_os = "linux")]
        let attributes = match place {
            Some(place) => attributes.with_position(place),
            None => attributes,
        };
        let attributes = with_identity(attributes, &self.identity);
        let attributes = self.hidden(id, attributes);
        ctx.create_window(
            NewWindow::new_with_id(id, attributes, root.erased()).with_base_color(WINDOW),
        );
        #[cfg(not(target_os = "linux"))]
        if let Some(place) = place {
            ctx.window(id).handle().set_outer_position(place);
        }
        #[cfg(target_os = "linux")]
        hold_least(
            ctx.window(id).handle(),
            LogicalSize::new(MIN_SIZE.0, MIN_SIZE.1),
        );
        self.learn(id, ctx);
        self.kinds.add(id, Kind::Panel(window, panel));
        self.titles.insert(id, title);
        self.panels.insert(id, state);
    }

    /// A window about to be made: past the toolkit, or once a graphics device was lost, hidden, to be
    /// shown with its first frame (`Application::first_frames`).
    fn hidden(
        &mut self,
        id: WindowId,
        attributes: masonry_winit::winit::window::WindowAttributes,
    ) -> masonry_winit::winit::window::WindowAttributes {
        if !past_the_toolkit() && !self.hides && !crate::renderer::lost() {
            self.made.push(id);
            return attributes;
        }
        self.unshown.push(id);
        attributes.with_visible(false)
    }

    /// A window about to be closed: nothing waits for it any more.
    fn gone(&mut self, id: WindowId) {
        self.unshown.retain(|other| *other != id);
        self.made.retain(|other| *other != id);
        self.listened.remove(&id);
        self.gone.push(id);
        #[cfg(target_os = "windows")]
        self.own.closed(id);
    }

    /// Closes a panel's own window, its place kept for the next; the panel shows in its place again.
    /// Whether a version of the file that waited for the hands on it has come.
    fn close_panel(&mut self, id: WindowId, ctx: &mut DriverCtx<'_>) -> bool {
        let Some(Kind::Panel(window, panel)) = self.kinds.kind(id) else {
            return false;
        };
        if let Some(at) = place::stands(ctx.window(id).handle()) {
            self.panel_places.insert((window, panel), at);
        }
        let came = self.shell.panel_window_closed(window, panel);
        self.kinds.remove(id);
        self.titles.remove(&id);
        self.panels.remove(&id);
        self.handles.retain(|_, other| *other != id);
        self.gone(id);
        self.forget_color(id);
        self.move_cell(id);
        #[cfg(target_os = "macos")]
        crate::platform::macos::show_pointer(ctx.window(id).handle(), None);
        ctx.close_window(id);
        came
    }

    /// The windows of the questions about files brought to what the session has of them; one whose
    /// question ended closes, by a signal of its own ([`Driver::close`]); then the one that is to open
    /// now is made ([`Windows::asks_now`]).
    fn refresh_file_questions(&mut self, ctx: &mut DriverCtx<'_>) {
        for (id, state) in &mut self.file_questions {
            if state.ended {
                continue;
            }
            let window = state.window;
            let Some(question) = self.shell.session_mut().file_question(window) else {
                state.ended = true;
                send(&self.proxy, *id, Signal::Close);
                continue;
            };
            let of = (self.shell.texts(), self.shell.session().language());
            crate::file_question::round(ctx.render_root(*id), state, question, of);
            if self.shell.session_mut().file_question_to_front(window) {
                let handle = ctx.window(*id).handle();
                handle.set_minimized(false);
                handle.focus_window();
            }
            let title = self
                .shell
                .document_name(window)
                .unwrap_or_default()
                .to_string();
            if self.titles.get(id) != Some(&title) {
                ctx.window(*id).handle().set_title(&title);
                self.titles.insert(*id, title);
            }
        }
        let session = self.shell.session();
        let hands = |id: WindowId| match self.frames.get(&id) {
            Some(state) => frame::hands(ctx.render_root(id), state),
            None => Hands::Busy,
        };
        let asks = |window| session.asks_file(window);
        let could = self.kinds.asks_now(self.shell.in_focus(), asks, hands);
        // Its row in Messages was pressed: at once.
        let pressed = could.filter(|of| self.shell.session_mut().file_question_to_front(*of));
        let settled = crate::windows::settled(&mut self.file_question_waits, could, Instant::now());
        if let Some(window) = pressed.or(settled) {
            self.file_question_waits = None;
            self.open_file_question(window, ctx);
        }
        if let Some((_, at)) = self.file_question_waits {
            self.wake_at = Some(self.wake_at.map_or(at, |asked| asked.min(at)));
        }
    }

    /// The window of the question about the file of `window`, over its document window.
    fn open_file_question(
        &mut self,
        window: ifpdf_view_commands::WindowId,
        ctx: &mut DriverCtx<'_>,
    ) {
        use crate::file_question::{MIN_SIZE, SIZE};
        let Some(document) = self.masonry_window(window) else {
            return;
        };
        let Some(question) = self.shell.session_mut().file_question(window) else {
            return;
        };
        let title = self
            .shell
            .document_name(window)
            .unwrap_or_default()
            .to_string();
        let place = place::over(ctx.window(document).handle(), SIZE);
        let (root, state) = crate::file_question::root(window);
        let id = WindowId::next();
        let attributes = Window::default_attributes()
            .with_title(title.clone())
            .with_inner_size(LogicalSize::new(SIZE.0, SIZE.1))
            .with_min_inner_size(LogicalSize::new(MIN_SIZE.0, MIN_SIZE.1));
        // Off Linux after the making, as in `open_panel`.
        #[cfg(target_os = "linux")]
        let attributes = match place {
            Some(place) => attributes.with_position(place),
            None => attributes,
        };
        let attributes = with_identity(attributes, &self.identity);
        #[cfg(target_os = "windows")]
        let attributes = crate::platform::over::owned(attributes, ctx.window(document).handle());
        let attributes = self.hidden(id, attributes);
        ctx.create_window(
            NewWindow::new_with_id(id, attributes, root.erased())
                .with_base_color(crate::panel_window::WINDOW),
        );
        #[cfg(not(target_os = "linux"))]
        if let Some(place) = place {
            ctx.window(id).handle().set_outer_position(place);
        }
        #[cfg(target_os = "linux")]
        {
            use crate::platform::over::{Own, stand};
            let above = Own::of(ctx.window(id).handle());
            let below = Own::of(ctx.window(document).handle());
            if let (Some(above), Some(below)) = (above, below) {
                stand(&above, &below);
            }
            let least = LogicalSize::new(MIN_SIZE.0, MIN_SIZE.1);
            hold_least(ctx.window(id).handle(), least);
        }
        #[cfg(target_os = "macos")]
        self.not_over.push(id);
        self.learn(id, ctx);
        self.kinds.add(id, Kind::FileQuestion(window));
        self.titles.insert(id, title);
        let state = self.file_questions.entry(id).or_insert(state);
        let of = (self.shell.texts(), self.shell.session().language());
        crate::file_question::round(ctx.render_root(id), state, question, of);
    }

    /// Closes the window of a question about a file.
    fn close_file_question(&mut self, id: WindowId, ctx: &mut DriverCtx<'_>) {
        self.kinds.remove(id);
        self.titles.remove(&id);
        self.file_questions.remove(&id);
        #[cfg(target_os = "macos")]
        self.not_over.retain(|other| *other != id);
        self.handles.retain(|_, other| *other != id);
        self.gone(id);
        self.forget_color(id);
        self.move_cell(id);
        #[cfg(target_os = "macos")]
        crate::platform::macos::show_pointer(ctx.window(id).handle(), None);
        ctx.close_window(id);
    }

    /// The panels' own windows brought to what their guests show, their titles too.
    fn refresh_panels(&mut self, ctx: &mut DriverCtx<'_>) {
        for (id, state) in &mut self.panels {
            let root = ctx.render_root(*id);
            let title = crate::panel_window::round(root, state, &mut self.shell);
            // The round may have closed the picker or made a field anew, with no event of the window.
            let hands = crate::panel_window::hands(root, state);
            if let Some((window, panel)) = self.kinds.hands_of(*id)
                && self.shell.hands(window, panel, hands)
            {
                send(&self.proxy, *id, Signal::Wake);
            }
            if let Some(at) = crate::panel_window::wake(state, Instant::now()) {
                self.wake_at = Some(self.wake_at.map_or(at, |asked| asked.min(at)));
            }
            if self.titles.get(id) != Some(&title) {
                ctx.window(*id).handle().set_title(&title);
                self.titles.insert(*id, title);
            }
        }
    }

    /// Closes a window; the last document window closes the application windows and ends the
    /// application; a document window closes its panels' own.
    ///
    /// Called, as [`Driver::close_app`] and [`Driver::close_panel`] are, only where no window of the
    /// round is yet to be drawn again: from [`Signal::Close`], [`Signal::ClosePanel`] and the
    /// person's close, `on_close_requested`, never from a command or a key. masonry_winit 0.5.0
    /// notes the redraws a round asks before it gives the key on, and unwraps each noted window at
    /// the round's end: one closed meanwhile ends the program.
    /// `Show::Remake` alone closes inside a round, in one act with the making anew, else two
    /// Settings windows stand at once: the window it closes never has the focus, so that its key
    /// is not the one handled.
    ///
    /// A value typed in a window that closes is taken first, while the document window it runs in is
    /// there, and before anything is asked about unsaved work ([`Driver::may_go`]).
    /// The person's close brings no round of its own: where a command ran, a document window that
    /// remains is woken to show it, and off macOS for its Window menu too.
    fn close(&mut self, id: WindowId, ctx: &mut DriverCtx<'_>) {
        if self.questions.contains_key(&id) && self.question.shown().is_some() {
            // No, whichever way the person closes it. The window stays for the next group that
            // waits, filled anew by the round it is woken for: the title bar's button brings none.
            if self.answer(None, ctx) {
                self.close_app(id, ctx);
            }
            self.wake_after(true);
            return;
        }
        if matches!(self.kinds.kind(id), Some(Kind::App(_))) {
            let ran = self.take_typed(id, ctx);
            self.close_app(id, ctx);
            self.wake_after(ran);
            return;
        }
        if matches!(self.kinds.kind(id), Some(Kind::Panel(..))) {
            let ran = self.take_typed(id, ctx);
            let came = self.close_panel(id, ctx);
            self.wake_after(ran || came);
            return;
        }
        if let Some(state) = self.file_questions.get(&id) {
            // Nothing chosen in it is kept; one that ended leaves a later question alone.
            if !state.ended {
                (self.shell.session_mut()).file_question_closed(state.window);
            }
            self.close_file_question(id, ctx);
            self.wake_after(true);
            return;
        }
        let mut ran = false;
        // Asked before anything closes: with the last window the program ends, with another
        // one its documents go, all of its row by one question.
        if let Some(&window) = self.windows.get(&id) {
            let last = self.windows.len() == 1;
            let leave = match last {
                true => Leave::Program,
                false => Leave::Window(window),
            };
            (self.shell).set_whole((!last).then_some(Whole::Window { by: window }));
            if !self.may_go(leave, last, ctx) {
                return;
            }
            self.shell.set_whole(None);
        }
        let tabs =
            (self.windows.get(&id)).map(|window| self.shell.session().tabs(*window).to_vec());
        let tabs = tabs.unwrap_or_default();
        for tab in &tabs {
            if let Some(question) = self.kinds.file_question(*tab) {
                self.close_file_question(question, ctx);
            }
        }
        let own = (self.windows.get(&id)).map(|window| self.kinds.panels(*window));
        for panel in own.unwrap_or_default() {
            ran |= self.close_panel(panel, ctx);
        }
        let closed = self.kinds.remove(id);
        // With the last window the application ends: off the screen here, for on X11 winit sends
        // the closing of a window only with a later request.
        #[cfg(not(target_os = "macos"))]
        if closed.end {
            self.hide_all(ctx);
        }
        if let Some(window) = self.windows.remove(&id) {
            self.panel_places.retain(|(of, _), _| *of != window);
            // Its bar removed before the window closes (Windows).
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            self.menus.close(window);
        }
        self.rows.remove(&id);
        if let Some(tab) = tabs.first() {
            self.shell.close_row(*tab);
        }
        for tab in tabs {
            self.dialog(tab, false, true);
        }
        self.take_down(id, ctx);
        for app in closed.apps {
            self.close_app(app, ctx);
        }
        if closed.end || self.windows.is_empty() {
            self.end(ctx);
        } else {
            // Its row goes from the Window menu of the windows that remain.
            self.wake_after(ran || cfg!(not(target_os = "macos")));
        }
    }

    /// Closes the document of `window` alone. One of several goes from its row, and the one shown before
    /// it comes back by the next round; the last one goes with its window.
    fn close_tab(&mut self, window: ifpdf_view_commands::WindowId, ctx: &mut DriverCtx<'_>) {
        let Some(id) = self.masonry_window(window) else {
            return;
        };
        if self.shell.session().tabs(window).len() < 2 {
            self.close(id, ctx);
            return;
        }
        self.shell.set_whole(None);
        if self.may_go(Leave::Window(window), false, ctx) {
            self.end_tabs(&[window], ctx);
            self.wake_after(true);
        }
    }

    /// Closes the other documents of the window `stays` stands in, asking about all of them by one
    /// question, and shows it.
    fn close_others(&mut self, stays: ifpdf_view_commands::WindowId, ctx: &mut DriverCtx<'_>) {
        let others = self.shell.others(stays);
        let (Some(_), Some(&by)) = (self.masonry_window(stays), others.first()) else {
            return;
        };
        self.shell.set_whole(Some(Whole::Others { stays, by }));
        if !self.may_go(Leave::Window(by), false, ctx) {
            return;
        }
        self.shell.set_whole(None);
        self.end_tabs(&others, ctx);
        self.wake_after(true);
    }

    /// The documents of `tabs` go from their window's row, which keeps another one.
    fn end_tabs(&mut self, tabs: &[ifpdf_view_commands::WindowId], ctx: &mut DriverCtx<'_>) {
        for tab in tabs {
            if let Some(question) = self.kinds.file_question(*tab) {
                self.close_file_question(question, ctx);
            }
        }
        self.shell.close_windows(tabs);
        for tab in tabs {
            self.dialog(*tab, false, true);
        }
    }

    /// Whether what `leave` names goes now. Where its documents have unsaved work, or it is the
    /// program (`always`), it is looked at first, by the one question there is; what comes later comes
    /// by a signal.
    fn may_go(&mut self, leave: Leave, always: bool, ctx: &mut DriverCtx<'_>) -> bool {
        let going = &mut DriverGoing { driver: self, ctx };
        let (ran, act) = take_then_look(going, leave, always, Instant::now());
        self.wake_after(ran);
        let Some(act) = act else {
            return true;
        };
        let goes = match leave {
            Leave::Program => Act::End,
            leave => Act::Go(leave),
        };
        if act != goes {
            if !self.comes_of(act, ctx) {
                self.wake_after(true);
            }
            return false;
        }
        self.end_question();
        true
    }

    /// The system's save dialog over `window`, `name` suggested, in the folder given: the answer runs
    /// `invocation` with its path at `key`.
    fn ask_save(
        &mut self,
        window: ifpdf_view_commands::WindowId,
        invocation: Invocation,
        key: &'static str,
        (name, folder): (String, Option<PathBuf>),
        ctx: &mut DriverCtx<'_>,
    ) {
        let Some(id) = self.masonry_window(window) else {
            return;
        };
        let over = self.kinds.over(window).unwrap_or(id);
        let over = ctx.window(over).handle();
        let document = asked_over(&self.shell, window, &invocation);
        let run = (invocation, document);
        self.dialog(window, true, false);
        let to = (id, window);
        crate::dialog::save(self.proxy.clone(), to, over, run, key, (name, folder));
    }

    /// A dialog for the place of a file opens over the document of `window`, or is over. While all of a
    /// row are being left it is over what is left, whichever of them asked ([`Shell::goes_by`]).
    fn dialog(&mut self, window: ifpdf_view_commands::WindowId, open: bool, named: bool) {
        let stands = self.dialogs.iter().position(|(of, _)| *of == window);
        let by = match stands.filter(|_| !open) {
            Some(at) => self.dialogs.remove(at).1,
            None => self.shell.goes_by(window),
        };
        if open {
            self.dialogs.push((window, by));
        }
        self.ending.dialog(by, open, named);
    }

    /// What the program has of a window of the system goes, and so does the window; its documents are
    /// closed or stand in another one.
    fn take_down(&mut self, id: WindowId, ctx: &mut DriverCtx<'_>) {
        if !self.handles.values().any(|of| *of == id) {
            return;
        }
        self.frames.remove(&id);
        self.seen.remove(&id);
        self.pending.remove(&id);
        self.titles.remove(&id);
        self.cursor_shown.remove(&id);
        self.surface_asked.remove(&id);
        self.stirred.remove(&id);
        self.held.remove(&id);
        self.stood.remove(&id);
        self.front_held.take_if(|(front, _)| *front == id);
        self.restored.retain(|of| *of != id);
        #[cfg(target_os = "linux")]
        self.asked.remove(&id);
        self.handles.retain(|_, other| *other != id);
        self.gone(id);
        self.forget_color(id);
        #[cfg(target_os = "linux")]
        if let Some(drops) = &self.drops {
            drops.unbind(id);
        }
        self.move_cell(id);
        #[cfg(target_os = "macos")]
        crate::platform::macos::show_pointer(ctx.window(id).handle(), None);
        ctx.close_window(id);
    }

    /// The document an error of the system is told in: `of`, that asked, while it is open, else the one
    /// shown by the window `id`.
    fn told_in(
        &self,
        id: WindowId,
        of: Option<ifpdf_view_commands::WindowId>,
    ) -> Option<ifpdf_view_commands::WindowId> {
        match of {
            Some(window) => self.masonry_window(window).map(|_| window),
            None => self.windows.get(&id).copied(),
        }
    }

    /// [`Self::take_typed`] for every window that goes with what `leave` names: at the
    /// program's end all of them; else the document window that shows one of its documents, and that
    /// one's panels' own. Whether a command ran. A text taken is not run again.
    fn take_going(&mut self, leave: Leave, ctx: &mut DriverCtx<'_>) -> bool {
        let ids: Vec<WindowId> = match leave.window() {
            None => (self.windows.keys())
                .chain(self.panels.keys())
                .chain(self.settings.keys())
                .copied()
                .collect(),
            Some(window) => {
                let going = self.shell.going(window);
                let shown = self.masonry_window(window).and_then(|id| {
                    let shown = self
                        .windows
                        .get(&id)
                        .filter(|shown| going.contains(shown))?;
                    Some((id, *shown))
                });
                match shown {
                    Some((id, shown)) => std::iter::once(id)
                        .chain(self.kinds.panels(shown))
                        .collect(),
                    None => Vec::new(),
                }
            }
        };
        let mut ran = false;
        for id in ids {
            ran |= self.take_typed(id, ctx);
        }
        ran
    }

    /// The value typed and not taken yet in the window `id`, a document window, a panel's own or the
    /// Settings window, which is about to go, run as any command of that window; whether one ran.
    /// One the field does not take goes with the window, untold.
    fn take_typed(&mut self, id: WindowId, ctx: &mut DriverCtx<'_>) -> bool {
        if let (Some(&window), Some(state)) = (self.windows.get(&id), self.frames.get(&id)) {
            let root = ctx.render_root(id);
            return frame::take_closing(root, state, &mut self.shell, window);
        }
        let read = if let Some(state) = self.settings.get(&id) {
            crate::settings_window::closing(ctx.render_root(id), state)
        } else if let Some(state) = self.panels.get(&id) {
            crate::panel_window::closing(ctx.render_root(id), state, self.shell.session())
        } else {
            Ok(None)
        };
        let run = read.ok().flatten().map(|ran| ran.run);
        let ran = run.is_some();
        self.run_asked(id, run, ctx);
        ran
    }

    /// What is half typed in the window `id`, and in the other windows of its document, before a command of
    /// the person's in `id` ([`half_typed`]).
    fn half_typed(&self, id: WindowId, ctx: &mut DriverCtx<'_>) -> Vec<Input> {
        let mut ids = vec![id];
        let document = match self.kinds.kind(id) {
            Some(Kind::Panel(window, _)) => {
                ids.extend(self.masonry_window(window));
                Some(window)
            }
            _ => self.windows.get(&id).copied(),
        };
        if let Some(window) = document {
            let others = self.kinds.panels(window).into_iter();
            ids.extend(others.filter(|own| *own != id));
        }
        let session = self.shell.session();
        let typed = |id: WindowId| {
            let root = ctx.render_root(id);
            if let Some(state) = self.frames.get(&id) {
                frame::half_typed(root, state, session)
            } else if let Some(state) = self.panels.get(&id) {
                crate::panel_window::half_typed(root, state, session)
            } else {
                crate::settings_window::half_typed(root, self.settings.get(&id)?)
            }
        };
        ids.into_iter().filter_map(typed).collect()
    }

    /// `command` of the person's in the window `id`, and before it, where it `takes` that, what is half typed
    /// there ([`half_typed::around`]); `window`: where the commands from `id` run, without one none of them
    /// does.
    fn after_typed(
        &mut self,
        id: WindowId,
        window: Option<ifpdf_view_commands::WindowId>,
        takes: bool,
        ctx: &mut DriverCtx<'_>,
        command: impl FnOnce(&mut Self, &mut DriverCtx<'_>),
    ) {
        let Some(window) = window.filter(|_| takes) else {
            return command(self, ctx);
        };
        let texts = self.half_typed(id, ctx);
        half_typed::around(
            self,
            |driver| &mut driver.shell,
            window,
            texts,
            |driver| command(driver, ctx),
        );
    }

    /// A round for a document window that is there, where a command ran as a window closed.
    fn wake_after(&self, ran: bool) {
        if ran && let Some(id) = self.windows.keys().next() {
            send(&self.proxy, *id, Signal::Wake);
        }
    }

    /// The focus cell off a closed window: to the front document window, else any.
    #[cfg_attr(target_os = "linux", allow(clippy::unused_self))]
    fn move_cell(&mut self, closed: WindowId) {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        if let Ok(mut cell) = self.cell.lock()
            && *cell == closed
            && let Some(other) =
                (self.kinds.front()).or_else(|| self.windows.keys().next().copied())
        {
            *cell = other;
        }
        #[cfg(target_os = "linux")]
        let _ = closed;
    }

    /// An application window focused or fronted: the Settings and the About window ask one
    /// repaint with no event of its own,
    /// by the wake-up the Memory tab uses.
    fn fronted(&mut self, id: WindowId) {
        let now = Instant::now();
        let wake = if let Some(state) = self.settings.get_mut(&id) {
            crate::settings_window::fronted(state, now);
            crate::settings_window::wake(state, self.shell.session(), now)
        } else if let Some(state) = self.abouts.get_mut(&id) {
            crate::about_window::fronted(state, now);
            crate::about_window::wake(state)
        } else if let Some(state) = self.reports.get_mut(&id) {
            crate::report_window::fronted(state, now);
            crate::report_window::wake(state)
        } else if let Some(state) =
            (self.updates.get_mut(&id)).or_else(|| self.questions.get_mut(&id))
        {
            crate::update_window::fronted(state, now);
            crate::update_window::wake(state)
        } else if let Some(state) = self.helps.get_mut(&id) {
            crate::help_window::fronted(state, now);
            crate::help_window::wake(state, now)
        } else {
            return;
        };
        if let Some(at) = wake {
            self.wake_at = Some(self.wake_at.map_or(at, |asked| asked.min(at)));
        }
    }

    /// Closes an application window.
    fn close_app(&mut self, id: WindowId, ctx: &mut DriverCtx<'_>) {
        self.kinds.remove(id);
        self.titles.remove(&id);
        if self.settings.remove(&id).is_some() {
            self.shell.settings_shown(None);
        }
        self.seen.remove(&id);
        self.abouts.remove(&id);
        self.reports.remove(&id);
        self.updates.remove(&id);
        self.questions.remove(&id);
        // The pictures' thread ends with its state (`help_pictures::Runner`'s drop).
        self.helps.remove(&id);
        #[cfg(target_os = "linux")]
        self.asked.remove(&id);
        self.handles.retain(|_, other| *other != id);
        self.gone(id);
        self.forget_color(id);
        self.move_cell(id);
        ctx.close_window(id);
    }

    /// `WindowRequest::Show`: an application window made, or brought to the front
    /// (unminimized, then focused); under Wayland, where neither works, made again unless it is
    /// the focused one.
    fn show(&mut self, app: AppWindow, ctx: &mut DriverCtx<'_>) {
        self.show_by(app, None, ctx);
    }

    /// [`Driver::show`], on Linux by the activation `token` of the start that asked for it.
    fn show_by(&mut self, app: AppWindow, token: Option<String>, ctx: &mut DriverCtx<'_>) {
        let wayland = self.wayland(ctx);
        let mut show = self.kinds.show(app, wayland);
        // The last of View's windows with the focus may stand behind another program's, whose
        // start asks for it.
        if let (Show::Nothing, Some(id)) = (&show, self.kinds.app(app))
            && !ctx.window(id).handle().has_focus()
        {
            show = Show::Remake(id);
        }
        match show {
            Show::Make => self.make_app(app, token, ctx),
            Show::Front(id) => {
                let handle = ctx.window(id).handle();
                handle.set_minimized(false);
                handle.focus_window();
                self.fronted(id);
            }
            Show::Remake(id) => {
                self.take_typed(id, ctx);
                self.close_app(id, ctx);
                self.make_app(app, token, ctx);
            }
            Show::Nothing => {}
        }
    }

    /// Makes an application window: its root, its size, the document window's base color; its
    /// handle bound at once (masonry_winit makes the winit window in `create_window`).
    #[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
    fn make_app(&mut self, app: AppWindow, token: Option<String>, ctx: &mut DriverCtx<'_>) {
        let language = self.shell.session().language();
        crate::content::set_language(language.clone());
        let id = WindowId::next();
        let texts = self.shell.texts();
        let (title, (width, height), (least_width, least_height), base, root) = match app {
            AppWindow::TimingLog => (
                crate::content::text(
                    texts,
                    &ifpdf_view_commands::Text::Key(TextKey::message("command-log-window")),
                ),
                crate::log_window::SIZE,
                crate::log_window::MIN_SIZE,
                look::color::GROUND,
                crate::log_window::root(crate::log_window::BarTexts::new(texts, &language))
                    .erased(),
            ),
            AppWindow::Settings => {
                let (root, state) = crate::settings_window::root(Instant::now());
                self.settings.insert(id, state);
                (
                    crate::settings_window::title(texts, &language),
                    crate::settings_window::size(self.shell.session()),
                    crate::settings_window::size(self.shell.session()),
                    crate::settings_window::WINDOW,
                    root.erased(),
                )
            }
            AppWindow::About => {
                let graphics = self.shell.session().timing().graphics();
                let about = crate::about_window::About::of_the_run(&self.identity, graphics);
                let size = crate::about_window::size(&about);
                let (root, state) = crate::about_window::root(about, texts, Instant::now());
                let title = crate::about_window::title(&state, texts, &language);
                self.abouts.insert(id, state);
                (
                    title,
                    size,
                    size,
                    crate::settings_window::WINDOW,
                    root.erased(),
                )
            }
            AppWindow::Report => {
                let thumbnail = self.report_shots.thumbnail(&self.shell);
                let session = self.shell.session();
                let here = (self.identity.site, self.pastes());
                let model = crate::report_window::model(session, &mut None, here, thumbnail);
                let (root, state) = crate::report_window::root(&model, texts, Instant::now());
                self.reports.insert(id, state);
                (
                    crate::report_window::title(texts, &language),
                    crate::report_window::SIZE,
                    crate::report_window::MIN_SIZE,
                    crate::settings_window::WINDOW,
                    root.erased(),
                )
            }
            AppWindow::Update => {
                let (root, state) = crate::update_window::root(Instant::now());
                self.updates.insert(id, state);
                (
                    crate::update_window::title(texts, &language),
                    crate::update_window::SIZE,
                    crate::update_window::MIN_SIZE,
                    crate::settings_window::WINDOW,
                    root.erased(),
                )
            }
            AppWindow::Question => {
                let (root, state) = crate::question::root(Instant::now());
                self.questions.insert(id, state);
                // As a start's own window it comes to the front, once it is shown.
                #[cfg(target_os = "windows")]
                self.raised.push(id);
                (
                    self.identity.name.clone(),
                    crate::update_window::SIZE,
                    crate::update_window::MIN_SIZE,
                    crate::settings_window::WINDOW,
                    root.erased(),
                )
            }
            AppWindow::Help => {
                let platform = ifpdf_view_commands::Platform::current();
                let help = self.help;
                let draw = move |asked: &_, cancel: &_| help_picture(help, asked, cancel);
                let made = crate::help_window::Made {
                    help,
                    app: self.identity.name.clone(),
                    since: self.since,
                    site: self.identity.site,
                    platform,
                    runner: crate::help_pictures::Runner::new(Box::new(draw)),
                    cache: crate::help_pictures::Cache::new(
                        self.help_root.clone(),
                        self.identity.build.as_ref().map(|build| build.number),
                    ),
                };
                let (root, state) =
                    crate::help_window::root(made, texts, language.clone(), Instant::now());
                let title = crate::help_window::title(&state, texts);
                self.helps.insert(id, state);
                (
                    title,
                    crate::help_window::SIZE,
                    crate::help_window::MIN_SIZE,
                    crate::settings_window::WINDOW,
                    root.erased(),
                )
            }
            _ => {
                tracing::warn!(?app, "an application window with no root; not made");
                return;
            }
        };
        let attributes = Window::default_attributes()
            .with_title(title)
            .with_inner_size(LogicalSize::new(width, height))
            .with_min_inner_size(LogicalSize::new(least_width, least_height));
        let attributes = with_identity(attributes, &self.identity);
        #[cfg(target_os = "linux")]
        let attributes = with_token(attributes, token);
        let attributes = self.hidden(id, attributes);
        ctx.create_window(NewWindow::new_with_id(id, attributes, root).with_base_color(base));
        #[cfg(target_os = "linux")]
        hold_least(
            ctx.window(id).handle(),
            LogicalSize::new(least_width, least_height),
        );
        #[cfg(target_os = "linux")]
        self.asked.insert(
            id,
            Asked {
                least: Some((least_width, least_height).into()),
                size: (width, height).into(),
                until: None,
            },
        );
        if app == AppWindow::About {
            crate::about_window::dress(ctx.render_root(id));
        }
        if let Some(state) = self.reports.get(&id) {
            crate::report_window::caret(ctx.render_root(id), state);
        }
        self.learn(id, ctx);
        self.kinds.add(id, Kind::App(app));
    }

    /// Whether the windows are Wayland's, by a document window's handle.
    #[cfg_attr(not(target_os = "linux"), allow(clippy::unused_self))]
    fn wayland(&self, ctx: &mut DriverCtx<'_>) -> bool {
        #[cfg(target_os = "linux")]
        {
            use masonry_winit::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Some(&id) = self.windows.keys().next() {
                let raw = ctx.window(id).handle().window_handle().map(|h| h.as_raw());
                return matches!(raw, Ok(RawWindowHandle::Wayland(_)));
            }
        }
        let _ = ctx;
        false
    }

    /// Runs what an application window or a panel's own asks for, if it asks for anything
    /// ([`Driver::run_from`]).
    fn run_asked(&mut self, id: WindowId, run: Option<Invocation>, ctx: &mut DriverCtx<'_>) {
        if let Some(run) = run {
            let command = run.id.clone();
            self.run_from(id, &command, |shell, window| shell.run(window, run), ctx);
        }
    }

    /// The session window the commands from `id` run in.
    fn runs_in(&self, id: WindowId) -> Option<ifpdf_view_commands::WindowId> {
        match self.kinds.command(id, "") {
            Route::Run(window) => Some(window),
            Route::Close(_) | Route::Minimize(_) | Route::Dropped => None,
        }
    }

    /// A command from an application window: `window.close` and `window.minimize` act on it,
    /// every other runs in the front document window.
    fn run_from(
        &mut self,
        id: WindowId,
        command: &str,
        run: impl FnOnce(&mut Shell, ifpdf_view_commands::WindowId),
        ctx: &mut DriverCtx<'_>,
    ) {
        match self.kinds.command(id, command) {
            Route::Run(window) => run(&mut self.shell, window),
            Route::Close(app) => send(&self.proxy, app, Signal::Close),
            Route::Minimize(app) => ctx.window(app).handle().set_minimized(true),
            Route::Dropped => tracing::info!(command, "no document window: dropped"),
        }
    }

    /// A key no widget of an application window took: a chord with Primary or Control, or of a
    /// function key, that the map in effect binds runs as its command, every other key goes to the
    /// window's widgets; Escape alone closes the About window.
    fn app_key(&mut self, id: WindowId, event: &TextEvent, ctx: &mut DriverCtx<'_>) {
        let TextEvent::Keyboard(key) = event else {
            return;
        };
        if self.kinds.fields(id) == Fields::Help
            && let Some(own) = crate::help_window::key(ctx.render_root(id), key)
        {
            if let Some(text) = own.copy {
                self.copy(id, text, ctx);
            }
            return;
        }
        let repeat = key.repeat;
        let Some((chord, key)) = crate::keys::of(key) else {
            return;
        };
        self.app_chord(id, chord, (&key, repeat), ctx);
    }

    /// [`Self::app_key`] by its chord: also the one a field in use gave away ([`Self::takes_key`]).
    /// Of a held key, `repeat`, only a command that steps runs; what is half typed comes before it.
    fn app_chord(
        &mut self,
        id: WindowId,
        chord: Chord,
        (key, repeat): (&ifpdf_view_commands::KeyEvent, bool),
        ctx: &mut DriverCtx<'_>,
    ) {
        let shell = &self.shell;
        match self
            .kinds
            .key(id, chord, |chord| frame::bound_chord(shell, chord))
        {
            KeyRoute::Command if repeat && !shell.repeats(chord) => {}
            KeyRoute::Command => {
                let run = self.shell.session().shortcuts().run_of(chord);
                let Some(command) = run.map(|run| run.id.clone()) else {
                    return;
                };
                let window = self.runs_in(id);
                let takes = window.is_some_and(|window| {
                    half_typed::come_before_key(&self.shell, window, chord, repeat)
                });
                self.after_typed(id, window, takes, ctx, |driver, ctx| {
                    let run = |shell: &mut Shell, window| {
                        shell.key(window, chord, key);
                        shell.drop_swap();
                    };
                    driver.run_from(id, &command, run, ctx);
                });
            }
            KeyRoute::Widgets => match self.kinds.kind(id) {
                Some(Kind::App(AppWindow::TimingLog)) => {
                    use crate::widgets::log_list::LogList;
                    let texts = self.shell.texts();
                    let language = self.shell.session().language();
                    let list = crate::log_window::LIST;
                    ctx.render_root(id).edit_widget_with_tag(list, |mut list| {
                        if LogList::key(&mut list, key.key) {
                            crate::log_window::format(&mut list, texts, &language);
                        }
                    });
                }
                Some(Kind::App(
                    AppWindow::About | AppWindow::Report | AppWindow::Update | AppWindow::Question,
                )) if chord == Chord::new(Mods::NONE, Key::Escape) => {
                    send(&self.proxy, id, Signal::Close);
                }
                Some(Kind::FileQuestion(_)) if chord == Chord::new(Mods::NONE, Key::Escape) => {
                    send(&self.proxy, id, Signal::Close);
                }
                // The widgets of the Settings and the About window had the key first (Tab,
                // Space, Enter): nothing left.
                _ => {}
            },
            KeyRoute::Document => {}
        }
    }

    /// The application ends: the session's windows closed, the handler told, and on macOS the toolkit;
    /// elsewhere the handler ends the loop once the windows went ([`Self::leave`]).
    fn end(&mut self, ctx: &mut DriverCtx<'_>) {
        self.shell.quit();
        #[cfg(target_os = "macos")]
        crate::platform::macos::set_asks_at_end(false);
        if cfg!(target_os = "macos") {
            ctx.exit();
        }
        self.exit = true;
    }

    /// Every window there is goes from the screen; on Wayland only its closing does that.
    #[cfg(not(target_os = "macos"))]
    fn hide_all(&self, ctx: &mut DriverCtx<'_>) {
        for &id in self.handles.values() {
            ctx.window(id).handle().set_visible(false);
        }
    }

    /// The windows left at the end go from the screen, then each is closed: in an event of its own, as
    /// [`Self::close`] says.
    #[cfg(not(target_os = "macos"))]
    fn leave(&mut self, ctx: &mut DriverCtx<'_>) {
        self.hide_all(ctx);
        for id in take(&mut self.handles).into_values() {
            #[cfg(target_os = "windows")]
            {
                if let Some(&window) = self.windows.get(&id) {
                    self.menus.close(window);
                }
                self.own.closed(id);
            }
            #[cfg(target_os = "linux")]
            if let Some(drops) = &self.drops {
                drops.unbind(id);
            }
            ctx.close_window(id);
        }
    }
}

/// Where something is left: the program's windows for the driver, a bench's for a test. The
/// four functions below hold one order: a text half typed runs before unsaved work is looked at.
trait Going {
    /// The texts typed in what goes with `leave` run ([`Driver::take_going`]).
    fn take(&mut self, leave: Leave) -> bool;
    fn parts(&mut self) -> (&mut Shell, &mut Ending);
}

struct DriverGoing<'a, 'b> {
    driver: &'a mut Driver,
    ctx: &'a mut DriverCtx<'b>,
}

impl Going for DriverGoing<'_, '_> {
    fn take(&mut self, leave: Leave) -> bool {
        self.driver.take_going(leave, self.ctx)
    }

    fn parts(&mut self) -> (&mut Shell, &mut Ending) {
        (&mut self.driver.shell, &mut self.driver.ending)
    }
}

/// [`take_requests`], after the texts where the program's end is asked for.
fn take_then_round(
    going: &mut impl Going,
    by: Option<By>,
    now: Instant,
) -> (Act, Vec<WindowRequest>) {
    if by.is_some() || going.parts().0.quit_asked() {
        going.take(Leave::Program);
    }
    let (shell, ending) = going.parts();
    take_requests(shell, ending, by, now)
}

/// The first look at what `leave` names, after the texts: whether a command ran, and what comes of
/// it; none where it goes unlooked, having no unsaved work and not being the program (`always`).
fn take_then_look(
    going: &mut impl Going,
    leave: Leave,
    always: bool,
    now: Instant,
) -> (bool, Option<Act>) {
    // What it makes unsaved is in the question.
    let ran = going.take(leave);
    let (shell, ending) = going.parts();
    let of = leave.window().map(|window| shell.going(window));
    let worked = |tab: &ifpdf_view_commands::WindowId| {
        shell.is_worked_on(*tab) || shell.session().closing_held(Some(*tab))
    };
    if !always && !of.unwrap_or_default().iter().any(worked) {
        return (ran, None);
    }
    let begin = Some((leave, By::Person));
    (ran, Some(end_of(shell, ending, begin, now)))
}

/// Before the program's unsaved work is saved by the answer: what was typed since the question came
/// is saved with it. Not before Don't Save, which would give up work the question never named.
fn take_before_answer(going: &mut impl Going, leave: Leave, save: Option<bool>) {
    if leave == Leave::Program && save == Some(true) {
        going.take(leave);
    }
}

/// The program is about to end: what was typed since it was last looked at runs. Where that leaves
/// unsaved work not given up, or something not put away, what comes of looking anew, instead of the end.
fn take_before_end(going: &mut impl Going, now: Instant) -> Option<Act> {
    let ran = going.take(Leave::Program);
    let (shell, ending) = going.parts();
    let session = shell.session();
    if !ran || (session.unsaved(None).is_empty() && !session.closing_held(None)) {
        return None;
    }
    let begin = Some((Leave::Program, By::Person));
    Some(end_of(shell, ending, begin, now))
}

/// The shell's requests of a round for the toolkit, and what comes of a leaving: of the program's end,
/// asked for `by` the system or among them, or of another file for a window whose document has unsaved
/// work, one at a time. Where the program ends in this round ([`Driver::end`] closes the
/// session's windows) the other requests are dropped; where it waits or asks they run, for the
/// person may go on.
fn take_requests(
    shell: &mut Shell,
    ending: &mut Ending,
    by: Option<By>,
    now: Instant,
) -> (Act, Vec<WindowRequest>) {
    let mut requests = shell.take_requests();
    let update = requests.contains(&WindowRequest::End);
    let held = shell.session().closing_held(None);
    let by = by.or((update && held).then_some(By::Update));
    let quit = by.or(requests
        .contains(&WindowRequest::Quit)
        .then_some(By::Person));
    let leaves = requests.extract_if(.., |request| matches!(request, WindowRequest::Leave { .. }));
    let leaves: Vec<_> = leaves
        .filter_map(|request| match request {
            WindowRequest::Leave { window, then } => Some((window, Then::Run(then))),
            _ => None,
        })
        .collect();
    let file = shell.take_aside(leaves, ending.is_off() && quit.is_none());
    let begin = (quit.map(|by| (Leave::Program, by)))
        .or_else(|| file.map(|window| (Leave::File(window), By::Person)));
    let act = match update && !held {
        true => Act::End,
        false => end_of(shell, ending, begin, now),
    };
    match act {
        Act::End => requests.clear(),
        _ => {
            requests.retain(|request| !matches!(request, WindowRequest::Quit | WindowRequest::End))
        }
    }
    (act, requests)
}

/// What comes of a leaving now, `begin` where one begins, by what is at risk ([`Ending::look`]).
fn end_of(shell: &mut Shell, ending: &mut Ending, begin: Option<(Leave, By)>, now: Instant) -> Act {
    let rests = begin.is_none() && ending.is_off();
    // At rest a failure of any window is told and over: a leaving that comes later is not for it.
    let of = match rests {
        true => None,
        false => ending.leave(begin.map(|(leave, _)| leave)).window(),
    };
    let going: Vec<_> = match of {
        None => vec![None],
        Some(window) => shell.going(window).into_iter().map(Some).collect(),
    };
    let session = shell.session_mut();
    let mut seen = ending::Seen {
        risk: session.at_risk(),
        ..ending::Seen::default()
    };
    // Each one is asked: what it says by this is said once.
    for of in going.iter().copied() {
        let failed = match of {
            Some(window) => session.take_failed_save_of(window),
            None => session.take_failed_save(),
        };
        seen.failed = seen.failed.or(failed);
        seen.writes |= session.append_writes(of);
        seen.saves |= session.saves_unsaved(of);
        seen.unsaved += if rests { 0 } else { session.unsaved(of).len() };
        seen.stays |= session.take_stay(of);
        seen.holds |= !rests && session.closing_held(of);
    }
    let act = ending.look(begin, seen, now);
    if act == (Act::Hold { tell: true }) {
        for of in going {
            session.tell_closing(of);
        }
    } else if ending.is_off() {
        session.closing_over();
    }
    if matches!(act, Act::Stay(_)) {
        shell.stay();
    }
    act
}

impl Driver {
    /// The log's line of the application's first frame, once; then the reader of the displays' colors
    /// starts, so that no start waits for it.
    fn first_frame_line(&mut self) {
        if !std::mem::replace(&mut self.first_frame, true) {
            tracing::info!(ms = self.started.elapsed().as_millis(), "first frame");
            self.shell.first_frame_drawn();
            if let Some(unread) = self.shell.take_unread() {
                self.question.tell(unread);
                if let Some(&id) = self.windows.keys().next() {
                    send(&self.proxy, id, Signal::Wake);
                }
            }
            let (proxy, any) = (self.proxy.clone(), WindowId::next());
            let language = self.shell.session().language();
            let tell = move |colors| send(&proxy, any, Signal::Colors(colors));
            self.reader = Some(screen_color::start(language.tag(), tell));
        }
    }

    /// An event of the window `id`, or a wake: the first one after its last frame is kept.
    fn stirs(&mut self, id: WindowId) {
        self.stirred.entry(id).or_insert_with(Instant::now);
    }

    /// A redraw of a window from `began` to `ended`: the renderer's time, the
    /// surface's paints and the image atlas's reports of the frame go to the session; `parts`
    /// holds what `own` adds to them.
    /// `Some`: the frame got no picture and the window's surface is to be set up again, the value
    /// saying whether to ask for a new frame ([`no_picture`]).
    fn frame_drawn(
        &mut self,
        id: WindowId,
        times: (Instant, Instant),
        mut parts: Parts,
    ) -> Option<bool> {
        parts.event = self.stirred.remove(&id);
        // Taken for every window, so that none is left for a later frame; one left by the
        // toolkit's first frame of a window is older than this one. A refusal is told only with
        // the frame that drew it.
        parts.drawn = crate::renderer::take_drawn().filter(|(from, _)| *from >= times.0);
        parts.refused = crate::renderer::take_refused().filter(|_| parts.drawn.is_some());
        let conversion = crate::renderer::take_conversion().filter(|of| of.began >= times.0);
        parts.converted = conversion.map(|of| (of.took, of.bytes));
        let drawn = parts.drawn.is_some();
        let took = times.1.saturating_duration_since(times.0);
        let asked = self.surface_asked.contains(&id);
        let again = no_picture(took, drawn, past_the_toolkit(), asked);
        if drawn {
            self.surface_asked.remove(&id);
        } else if again == Some(true) {
            self.surface_asked.insert(id);
        }
        parts.again = again.is_some();
        let Some(&window) = self.windows.get(&id) else {
            return again;
        };
        let paint = self.frames.get(&id).and_then(frame::painted);
        let before = self.shell.session().timing().pushed();
        self.shell
            .frame_drawn(window, times, parts, paint, atlas::take());
        // A redraw is no round of the driver: an open log window reads the `shown-*`
        // milestones and the action's end a frame logged by a wake-up within its 250 ms, not
        // at the next event's round. A bare `frame` line asks none: it tells of nothing new,
        // and a window that redraws while idle would wake the loop four times a second. A round
        // redraws only the windows whose picture changed: one at rest beside a dragged one draws
        // no frame.
        let lines = (self.shell.session().timing().pushed()).saturating_sub(before);
        if lines > 1 && !self.kinds.apps().is_empty() {
            let at = Instant::now() + ifpdf_view_commands::log_rows::EVERY;
            self.wake_at = Some(self.wake_at.map_or(at, |asked| asked.min(at)));
        }
        again
    }
}

/// The image atlas's reports: vello 0.12.1 writes them through the `log` crate at
/// debug, target `vello::render` (its `src/render.rs`, pinned by `Cargo.lock`), on a frame where
/// the atlas's size, uploads or evictions changed: `image atlas WxH: <action>, N upload(s)`,
/// with `, M eviction(s)` after it when any. A raise of vello rechecks the forms.
pub(crate) mod atlas {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, OnceLock};

    use ifpdf_view_commands::timing::Atlas;

    use crate::program_log::ProgramLog;

    /// The reports summed until read: the last size (width in the high half, 0 for none), the
    /// uploads and the evictions. The process has one logger, so every crate's warnings and errors
    /// come here too and go on to the program's log.
    #[derive(Default)]
    pub(crate) struct Reader {
        size: AtomicU64,
        uploads: AtomicU64,
        evicted: AtomicU64,
        pub(crate) log: OnceLock<Arc<ProgramLog>>,
    }

    static READER: Reader = Reader {
        size: AtomicU64::new(0),
        uploads: AtomicU64::new(0),
        evicted: AtomicU64::new(0),
        log: OnceLock::new(),
    };

    /// Our logger is the process's: else the fields are left out.
    static SET: AtomicBool = AtomicBool::new(false);

    /// Sets the reader as the process's `log` logger, at debug; a logger already set leaves
    /// the atlas's fields out.
    pub(crate) fn install() {
        if log::set_logger(&READER).is_ok() {
            log::set_max_level(log::LevelFilter::Debug);
            SET.store(true, Ordering::Relaxed);
        }
    }

    /// Warnings and errors go to `log` from now on.
    pub(crate) fn hand_to(log: Arc<ProgramLog>) {
        let _ = READER.log.set(log);
    }

    /// The frame's reports, reset; all `None` when our logger is not the process's.
    pub(crate) fn take() -> Atlas {
        if SET.load(Ordering::Relaxed) {
            READER.take()
        } else {
            Atlas::default()
        }
    }

    impl Reader {
        pub(crate) fn take(&self) -> Atlas {
            let size = self.size.load(Ordering::Relaxed);
            Atlas {
                size: (size != 0).then_some(((size >> 32) as u32, size as u32)),
                uploads: Some(self.uploads.swap(0, Ordering::Relaxed)),
                evicted: Some(self.evicted.swap(0, Ordering::Relaxed)),
            }
        }

        /// Adds one message; another form changes nothing.
        fn read(&self, message: &str) {
            let Some((size, uploads, evicted)) = parse(message) else {
                return;
            };
            self.size.store(
                u64::from(size.0) << 32 | u64::from(size.1),
                Ordering::Relaxed,
            );
            self.uploads.fetch_add(uploads, Ordering::Relaxed);
            self.evicted.fetch_add(evicted, Ordering::Relaxed);
        }
    }

    /// The size, uploads and evictions of one message of the two forms.
    fn parse(message: &str) -> Option<((u32, u32), u64, u64)> {
        let rest = message.strip_prefix("image atlas ")?;
        let (size, rest) = rest.split_once(": ")?;
        let (width, height) = size.split_once('x')?;
        let size = (width.parse().ok()?, height.parse().ok()?);
        let mut parts = rest.split(", ");
        let _action = parts.next()?;
        let uploads = parts.next()?.strip_suffix(" upload(s)")?.parse().ok()?;
        let evicted = match parts.next() {
            Some(part) => part.strip_suffix(" eviction(s)")?.parse().ok()?,
            None => 0,
        };
        parts.next().is_none().then_some((size, uploads, evicted))
    }

    impl log::Log for Reader {
        fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
            metadata.level() <= log::Level::Warn
                || metadata.level() <= log::Level::Debug && metadata.target().starts_with("vello")
        }

        fn log(&self, record: &log::Record<'_>) {
            if let Some(log) = self.log.get() {
                log.record(record);
            }
            if record.target() != "vello::render" || record.level() != log::Level::Debug {
                return;
            }
            self.read(&record.args().to_string());
        }

        fn flush(&self) {}
    }

    #[cfg(test)]
    mod tests {
        use log::Log;

        use super::Reader;

        fn record(reader: &Reader, target: &str, message: std::fmt::Arguments<'_>) {
            reader.log(
                &log::Record::builder()
                    .level(log::Level::Debug)
                    .target(target)
                    .args(message)
                    .build(),
            );
        }

        /// vello 0.12.1's two forms give the size, uploads and evictions, summed until
        /// read and reset; another target or another form changes nothing.
        #[test]
        fn the_atlas_reader() {
            let reader = Reader::default();
            let render = "vello::render";
            record(
                &reader,
                render,
                format_args!(
                    "image atlas {}x{}: {:?}, {} upload(s)",
                    2048, 1024, "Created", 3
                ),
            );
            record(
                &reader,
                render,
                format_args!(
                    "image atlas {}x{}: {:?}, {} upload(s), {} eviction(s)",
                    4096, 2048, "Resized", 5, 2
                ),
            );
            record(
                &reader,
                "vello::other",
                format_args!("image atlas 8x8: Reused, 7 upload(s)"),
            );
            record(
                &reader,
                render,
                format_args!("render atlas 8x8: Reused, 7 upload(s)"),
            );
            record(
                &reader,
                render,
                format_args!("image atlas 8x8: Reused, 7 uploads"),
            );
            let first = reader.take();
            assert_eq!(first.size, Some((4096, 2048)), "the last size");
            assert_eq!(first.uploads, Some(3 + 5));
            assert_eq!(first.evicted, Some(2));
            let second = reader.take();
            assert_eq!(second.size, Some((4096, 2048)), "the size stays");
            assert_eq!(
                (second.uploads, second.evicted),
                (Some(0), Some(0)),
                "reset"
            );
        }
    }
}

impl Driver {
    /// The canvases of a window: of its panels, or of the panel whose own it is.
    fn canvases(&self, id: WindowId) -> Vec<WidgetId> {
        let of_frame = self.frames.get(&id).into_iter().flat_map(frame::canvases);
        let own = self.panels.get(&id).and_then(crate::panel_window::canvases);
        of_frame.chain(own).collect()
    }

    /// Our pointer picture over the icon Masonry shows ([`crate::pointer::over`]), in every window:
    /// set when the icon has newly appeared or another picture is wanted. Masonry sets the pointer again only when its icon
    /// changes, so the picture stays while the icon does.
    fn set_pointer(&mut self, id: WindowId, ctx: &mut DriverCtx<'_>) {
        let root = ctx.render_root(id);
        let pane = (self.frames.get(&id)).and_then(|state| frame::pointed(root, state));
        let look = crate::canvas::pointed(root, self.canvases(id)).or_else(|| {
            pane.or_else(|| self.windows.get(&id).copied())
                .map(|window| crate::pointer::look(self.shell.shape(window), self.platform))
        });
        let icon = root.cursor_icon();
        // On macOS winit takes a picture's pixels for points, whatever the display; the view gives
        // the system a cursor with a picture for each scale (`platform::macos::show_pointer`).
        let scale = match self.platform {
            Platform::MacOs => 1.0,
            _ => ctx.window(id).handle().scale_factor(),
        };
        let wanted = crate::pointer::over(icon, look, self.platform)
            .map(|shape| (shape, crate::pointer::side(scale)));
        #[cfg(target_os = "macos")]
        crate::platform::macos::show_pointer(
            ctx.window(id).handle(),
            wanted.map(|(shape, _)| shape),
        );
        if self.cursor_shown.get(&id) == Some(&(icon, wanted)) {
            return;
        }
        if let Some(picture) = wanted {
            let Some(cursor) = self.cursors.get(&picture) else {
                self.no_cursors = Some(scale);
                return;
            };
            ctx.window(id).handle().set_cursor(cursor.clone());
        }
        self.cursor_shown.insert(id, (icon, wanted));
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
impl Driver {
    /// A window gained focus: the cell names it; on macOS the menus take its model at once.
    fn focus(&mut self, handle: HandleId) {
        let Some(&id) = self.handles.get(&handle) else {
            return;
        };
        if let Ok(mut cell) = self.cell.lock() {
            *cell = id;
        }
        #[cfg(target_os = "macos")]
        if let Some(window) = self.kinds.menu_window(id)
            && self.menus.is_installed(window)
        {
            let model = crate::menu::model(&self.shell, window, self.platform);
            let model = self.of_front(id, model);
            let keys = self.shell.session().shortcuts();
            self.menus.update(window, &model, keys);
        }
    }

    /// The menu bar's `menus` as macOS has them with the window `front` in front.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    fn of_front(&self, front: WindowId, menus: Vec<crate::menu::Menu>) -> Vec<crate::menu::Menu> {
        let state = self.settings.get(&front);
        let takes = state.is_some_and(crate::settings_window::takes_keys);
        crate::menu::of_front(menus, self.kinds.fields(front), takes)
    }

    /// The menus of a document window installed: on macOS its model for the one menu bar; on Windows
    /// its own bar, then the client brought back to the size it had, since winit counts the bar once
    /// it is set. A maximized window keeps its frame: winit takes a size as the end of that state.
    fn install_menus(&mut self, id: WindowId, ctx: &mut DriverCtx<'_>) {
        let Some(&window) = self.windows.get(&id) else {
            return;
        };
        if self.menus.is_installed(window) {
            return;
        }
        #[cfg(target_os = "windows")]
        let size = {
            let handle = ctx.window(id).handle();
            (!handle.is_maximized()).then(|| handle.inner_size())
        };
        #[cfg(target_os = "windows")]
        {
            use masonry_winit::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let raw = ctx.window(id).handle().window_handle().map(|h| h.as_raw());
            if let Ok(RawWindowHandle::Win32(handle)) = raw {
                self.menus.bind(window, handle.hwnd.get());
                let hold = self.shell.alt_hold(window);
                crate::platform::alt_hold::watch(handle.hwnd.get(), hold);
                screen_color::follow(handle.hwnd.get());
            }
        }
        let model = crate::menu::model(&self.shell, window, self.platform);
        let keys = self.shell.session().shortcuts();
        self.menus.update(window, &model, keys);
        #[cfg(target_os = "windows")]
        if let Some(size) = size
            && self.menus.is_installed(window)
        {
            let _ = ctx.window(id).handle().request_inner_size(size);
        }
        #[cfg(target_os = "macos")]
        let _ = ctx;
    }
}

impl Driver {
    /// Makes the shell's part of a round owed by the moves before: what is given next finds the
    /// state it always found. The windows are refreshed after it.
    fn pay(&mut self) {
        if self.shell.owes().is_some() {
            self.shell.poll();
        }
    }

    /// [`Self::give`] of what a widget gave, and before it, where that is a command of the person's
    /// (`commands`: the widget is a control), what is half typed.
    fn give_after(
        &mut self,
        id: WindowId,
        ctx: &mut DriverCtx<'_>,
        window: ifpdf_view_commands::WindowId,
        (input, commands): (Input, bool),
    ) -> bool {
        if !commands || !half_typed::come_before_input(&self.shell, &input) {
            return self.give(id, ctx, window, input);
        }
        self.pay();
        self.after_typed(id, Some(window), true, ctx, |driver, _| {
            driver.shell.input(window, input);
        });
        false
    }

    /// Gives the shell an input of the window `id`. True: it was a move or a turn of the wheel, and
    /// the round after it waits ([`Shell::due`]), the redraw asked here, or a hover's refresh does
    /// ([`Shell::hovered`]); the moves come many to a frame, and a round for each would leave the
    /// frames no time.
    fn give(
        &mut self,
        id: WindowId,
        ctx: &mut DriverCtx<'_>,
        window: ifpdf_view_commands::WindowId,
        input: Input,
    ) -> bool {
        let moves = match &input {
            Input::Pointer(event) => {
                matches!(event.kind, PointerKind::Move | PointerKind::Wheel { .. })
            }
            Input::Navigate(_) => true,
            _ => false,
        };
        if !(self.moving && moves) {
            self.pay();
            self.shell.input(window, input);
            return false;
        }
        let within = ctx.window(id).handle().id().into();
        self.shell.moved(within, window, input);
        if self.shell.owes().is_none() {
            return !self.shell.hovered(Instant::now());
        }
        ctx.window(id).handle().request_redraw();
        true
    }
}

impl AppDriver for Driver {
    fn on_action(
        &mut self,
        id: WindowId,
        ctx: &mut DriverCtx<'_>,
        widget: WidgetId,
        action: ErasedAction,
    ) {
        let Some(action) = self.of_text(id, ctx, widget, action) else {
            return self.after(ctx);
        };
        if matches!(self.kinds.kind(id), Some(Kind::App(_))) {
            self.pay();
            self.app_action(id, ctx, widget, action);
            self.after(ctx);
            return;
        }
        if let Some(Kind::Panel(window, _)) = self.kinds.kind(id) {
            let state = self.panels.get(&id);
            let text = gives_text(&action);
            let input = state.and_then(|state| {
                let input = crate::panel_window::act(state, widget, action)?;
                let commands = crate::panel_window::commands(state, widget, text, &input);
                Some((input, commands))
            });
            if let Some(state) = self.panels.get(&id) {
                crate::panel_window::into_view(ctx.render_root(id), state);
            }
            if let Some((input, commands)) = input
                && self.give_after(id, ctx, window, (input, commands))
            {
                return;
            }
            self.after(ctx);
            return;
        }
        if let Some(state) = self.file_questions.get(&id) {
            use crate::file_question::Asked;
            let asked = crate::file_question::act(state, widget, &action);
            crate::file_question::into_view(ctx.render_root(id), state);
            let window = state.window;
            let session = self.shell.session_mut();
            match asked {
                Some(Asked::Draft(draft)) => session.file_question_set(window, draft),
                Some(Asked::Run) => {
                    if let Some(run) = session.file_question_run(window) {
                        self.pay();
                        self.shell.input(window, Input::Run(run));
                    }
                }
                Some(Asked::Refused(error)) => self.shell.input(window, Input::Refused(error)),
                None => {}
            }
            self.after(ctx);
            return;
        }
        let active = self.windows.get(&id).copied();
        let mut meant = None;
        let mut commands = false;
        let input = self.frames.get(&id).and_then(|state| {
            meant = active.map(|active| frame::meant_for(state, widget, &action, active));
            let text = gives_text(&action);
            let input = frame::input_of(state, widget, action);
            commands =
                (input.as_ref()).is_some_and(|input| frame::commands(state, widget, text, input));
            frame::into_view(ctx.render_root(id), state);
            input
        });
        if let (Some(active), Some((window, other)), Some(input)) = (active, meant, input) {
            // What is done in a pane goes to its document, and a press makes it the active one first,
            // so that what stands half typed runs in the file it was typed for.
            if other && input.activates() {
                self.shell.press_in(active, window);
                self.follow_tabs(ctx);
            }
            match input {
                // The display read with the area, or waiting for it: one layout.
                Input::Area {
                    width,
                    height,
                    scale,
                } => {
                    self.pay();
                    match self.pending.remove(&id) {
                        Some(display) => {
                            self.shell.set_place(window, width, height, scale, display);
                        }
                        None => match self.read_display(id, ctx, Look::Area) {
                            Some(display) => {
                                self.shell.set_place(window, width, height, scale, display);
                            }
                            None => self.shell.input(
                                window,
                                Input::Area {
                                    width,
                                    height,
                                    scale,
                                },
                            ),
                        },
                    }
                    self.give_color(id);
                }
                Input::Tab(TabAct::Away(tab, at)) => {
                    self.pay();
                    self.tab_away(id, ifpdf_view_commands::WindowId(tab.0), at, ctx);
                }
                input => {
                    if self.give_after(id, ctx, window, (input, commands)) {
                        return;
                    }
                }
            }
        }
        self.after(ctx);
    }

    fn on_async_action(&mut self, id: WindowId, ctx: &mut DriverCtx<'_>, action: ErasedAction) {
        if let Ok(signal) = action.downcast::<Signal>() {
            match *signal {
                // Nothing of the shell changes by these: no round after them.
                Signal::Pointer => {
                    self.set_pointer(id, ctx);
                    return;
                }
                // What a part then runs comes as its widget's action.
                Signal::Modifiers(mods) => {
                    let canvases = self.canvases(id);
                    crate::canvas::modifiers(ctx.render_root(id), canvases, mods);
                    return;
                }
                Signal::Redraw => {
                    ctx.window(id).handle().request_redraw();
                    return;
                }
                Signal::RedrawAll => {
                    for &id in self.handles.values() {
                        ctx.window(id).handle().request_redraw();
                    }
                    return;
                }
                Signal::Settle => return,
                Signal::Colors(colors) => {
                    self.colors = colors;
                    self.give_all_areas(ctx);
                    let windows: Vec<_> = self.windows.keys().copied().collect();
                    let given = windows.into_iter().map(|id| self.give_color(id));
                    // Each is given, and no round is made for none.
                    if !given.fold(false, |any, given| any | given) {
                        return;
                    }
                }
                // The toolkit drops the surface of a window of no size, and panics if asked to
                // set up one that is not there.
                Signal::Surface { ask } => {
                    let handle = ctx.window(id).handle();
                    let size = handle.inner_size();
                    self.has_surface = size.width > 0 && size.height > 0;
                    if ask {
                        handle.request_redraw();
                    }
                    return;
                }
                #[cfg(target_os = "windows")]
                Signal::Learn => {
                    self.handles.insert(ctx.window(id).handle().id(), id);
                    return;
                }
                #[cfg(target_os = "windows")]
                Signal::Draw { first } => {
                    self.draw(id, ctx, first);
                    return;
                }
                Signal::Describe => {
                    (ctx.render_root(id))
                        .handle_window_event(masonry::core::WindowEvent::EnableAccessTree);
                    return;
                }
                Signal::Show => {
                    ctx.window(id).handle().set_visible(true);
                    return;
                }
                #[cfg(target_os = "windows")]
                Signal::Raise => {
                    if self.raised.contains(&id) {
                        self.bring_forward(id, None, ctx);
                    }
                    return;
                }
                Signal::Wake => {
                    self.shell.poll();
                }
                #[cfg(target_os = "macos")]
                Signal::Terminate => self.terminate = true,
                Signal::Pressure(level) => {
                    self.shell.on_pressure(level);
                }
                #[cfg(not(target_os = "macos"))]
                Signal::Leave => {
                    self.leave(ctx);
                    return;
                }
                Signal::Close => self.close(id, ctx),
                Signal::CloseFailed(window, number) => {
                    if self.shell.closes(window, number) {
                        self.close_tab(window, ctx);
                    }
                }
                Signal::CloseTab(window) => self.close_tab(window, ctx),
                Signal::CloseOthers(window) => self.close_others(window, ctx),
                Signal::Gone => {
                    self.take_down(id, ctx);
                    self.wake_after(true);
                    return;
                }
                Signal::CloseAnswered => {
                    if self.questions.contains_key(&id) && self.question.shown().is_none() {
                        self.close(id, ctx);
                    }
                }
                Signal::ClosePanel => {
                    let Some(Kind::Panel(window, panel)) = self.kinds.kind(id) else {
                        return;
                    };
                    if !self.shell.session().panel_window(window, panel) {
                        self.close(id, ctx);
                    }
                }
                #[cfg(target_os = "macos")]
                Signal::Over => {
                    let window = ctx.window(id).handle();
                    if window.is_visible() == Some(true)
                        && let Some(Kind::FileQuestion(of)) = self.kinds.kind(id)
                        && let Some(document) = self.masonry_window(of)
                    {
                        use crate::platform::over::{Own, stand};
                        let above = Own::of(ctx.window(id).handle());
                        let below = Own::of(ctx.window(document).handle());
                        if let (Some(above), Some(below)) = (above, below) {
                            stand(&above, &below);
                        }
                        self.not_over.retain(|other| *other != id);
                    }
                    return;
                }
                Signal::Shoot => {}
                Signal::Hands => {
                    let Some((window, panel)) = self.kinds.hands_of(id) else {
                        return;
                    };
                    let root = ctx.render_root(id);
                    let hands = match panel {
                        None => (self.frames.get(&id)).map(|state| frame::hands(root, state)),
                        Some(_) => (self.panels.get(&id))
                            .map(|state| crate::panel_window::hands(root, state)),
                    };
                    let Some(hands) = hands else {
                        return;
                    };
                    // The question about the file waits for the hands on the document's window alone.
                    let asks = |of| self.shell.session().asks_file(of);
                    let due = match panel {
                        None => self.kinds.asks_now(self.shell.in_focus(), asks, |_| hands),
                        Some(_) => None,
                    };
                    if !self.shell.hands(window, panel, hands) && due != Some(window) {
                        return;
                    }
                }
                Signal::Focused => {
                    self.focused = ctx.render_root(id).focused_widget();
                    return;
                }
                Signal::Followed(before) => {
                    let noted = (self.frames.get(&id).map(|state| &state.noted))
                        .or_else(|| self.panels.get(&id).map(|state| &state.noted));
                    frame::follow(ctx.render_root(id), before, noted);
                    return;
                }
                Signal::Noted => {
                    let noted = (self.frames.get(&id).map(|state| &state.noted))
                        .or_else(|| self.panels.get(&id).map(|state| &state.noted));
                    if let Some(noted) = noted {
                        frame::note(ctx.render_root(id), noted);
                    }
                    return;
                }
                Signal::MenuKey => {
                    let found = crate::keys::menu_key(ctx.render_root(id));
                    let page = found == crate::keys::MenuKey::Nothing;
                    let Some(&window) = self.windows.get(&id).filter(|_| page) else {
                        return;
                    };
                    self.shell.tool_menu(window);
                }
                Signal::InText => {
                    let root = ctx.render_root(id);
                    self.in_text = crate::keys::in_text(root);
                    self.at_press = crate::keys::at_press(root);
                    self.lent = crate::keys::lent(root);
                    #[cfg(target_os = "macos")]
                    self.tell_text(ctx);
                    return;
                }
                #[cfg(not(target_os = "macos"))]
                Signal::Lights => {
                    let text = crate::keys::focused_text(ctx.render_root(id));
                    if self.frames.get(&id).is_none_or(|state| state.text == text) {
                        return;
                    }
                }
                Signal::Layout(told) => {
                    let layout = told.map(|told| *told);
                    let layout = layout.or_else(crate::platform::layout::read);
                    if !layout.is_some_and(|layout| self.set_layout(layout)) {
                        return;
                    }
                }
                Signal::NoDeadKey => {
                    ctx.window(id).handle().reset_dead_keys();
                    return;
                }
                #[cfg(target_os = "linux")]
                Signal::Sized(size) => {
                    let Some(&asked) = self.asked.get(&id) else {
                        return;
                    };
                    let window = ctx.window(id).handle();
                    let scale = window.scale_factor();
                    let whole = asked.size.to_physical::<u32>(scale);
                    // Its first other size settles it, but for a short one of a window made again: a
                    // later one is the person's.
                    if size != whole {
                        self.asked.remove(&id);
                        let short = if let Some(least) = asked.least {
                            let floor = least.to_physical::<u32>(scale);
                            size.width < floor.width || size.height < floor.height
                        } else {
                            // Winit rounds each of the three to whole pixels by itself.
                            let bar = window.outer_size().height.abs_diff(size.height);
                            bar > 1
                                && size.width == whole.width
                                && (size.height + bar).abs_diff(whole.height) <= 1
                        };
                        if short {
                            if asked.until.is_some_and(|until| Instant::now() < until) {
                                self.asked.insert(id, asked);
                            }
                            self.grown = window.request_inner_size(asked.size);
                        }
                    }
                    return;
                }
                Signal::Display(look) => {
                    if look == Look::Moved
                        && let Some(held) = self.held.remove(&id)
                        && let Some(held) = held.moved(ctx.window(id).handle())
                    {
                        self.held.insert(id, held);
                    }
                    let handle = ctx.window(id).handle();
                    if cfg!(target_os = "windows")
                        && self.windows.contains_key(&id)
                        && handle.is_minimized() != Some(true)
                    {
                        self.stood.insert(id, place::place_of(handle));
                    }
                    if look == Look::Focused {
                        if let Some(reader) = &self.reader {
                            reader.look();
                        }
                        self.hold_front(id, ctx);
                    }
                    if !self.look_display(id, ctx, look) {
                        return;
                    }
                }
                Signal::Shot(window, png, (width, height, rgba)) => {
                    let thumbnail = crate::report_window::thumbnail(width, height, rgba);
                    let shots = &mut self.report_shots;
                    shots.came(&mut self.shell, window, png, thumbnail);
                }
                Signal::Picture(sends, came) => {
                    if let Err(error) = self.shell.paste_report_picture(sends, came)
                        && let Some(window) = self.kinds.front_session()
                    {
                        self.shell.refuse(window, error);
                    }
                }
                #[cfg(any(target_os = "macos", target_os = "windows"))]
                Signal::PasteKey(held) => {
                    self.field_took = self.paste_in_report(id, held, ctx);
                    if !self.field_took {
                        return;
                    }
                }
                #[cfg(target_os = "linux")]
                Signal::PastePicture => {
                    if !self.reports.contains_key(&id) {
                        return;
                    }
                    self.run_paste(id, ctx);
                }
                Signal::NotOpened(of, error) => {
                    if let Some(window) = self.told_in(id, of) {
                        self.shell.refuse(window, error);
                    }
                }
                Signal::NotRevealed(of, path) => {
                    if let Some(window) = self.told_in(id, of) {
                        let error = ifpdf_view_commands::Error::new("file.reveal");
                        self.shell.refuse(window, error.arg("path", path));
                    }
                }
                #[cfg(target_os = "linux")]
                Signal::NotCopied => self.refuse(NOT_COPIED),
                #[cfg(target_os = "linux")]
                Signal::NotPasted => self.refuse(NOT_PASTED),
                #[cfg(target_os = "linux")]
                Signal::NotDropped => self.refuse(NOT_DROPPED),
                #[cfg(target_os = "linux")]
                Signal::Field(asked, held) => {
                    self.field_took = self.field(id, (asked, held), ctx);
                    if !self.field_took {
                        return;
                    }
                }
                // The person has gone on where the field has lost the focus: dropped in silence.
                #[cfg(target_os = "linux")]
                Signal::Pasted(field, text) => {
                    let root = ctx.render_root(id);
                    if root.focused_widget() == Some(field) {
                        // Asked for before a menu took the field's keys: it goes in, the menu closes.
                        crate::keys::take_back(root);
                        root.handle_text_event(TextEvent::ClipboardPaste(text));
                    }
                }
                Signal::Bind => self.bind(id, ctx),
                Signal::Reopen(again) => self.reopen(id, &again, ctx),
                Signal::Given(request, reply) => {
                    // The answer first: the start waits for it.
                    let takes = self.takes(&request);
                    let told = reply.send(takes);
                    if !takes || told.is_err() {
                        return;
                    }
                    // Files for the person's work, also where no window gains the focus by them.
                    self.ending.left();
                    let files = request.paths.clone();
                    let came = Came::new(request.paths, OpenFrom::OpenUrls);
                    let window = self.open_files(id, came, request.token, ctx);
                    // The start it came from is what the system launched, not this copy.
                    #[cfg(target_os = "macos")]
                    {
                        crate::platform::macos::come_forward();
                        if window.is_some()
                            && let Some(front) = self.kinds.front()
                        {
                            self.bring_forward(front, None, ctx);
                        }
                    }
                    self.tell_start(request.values, &files, window);
                }
                Signal::Paths(came) => {
                    self.open_files(id, came, None, ctx);
                }
                Signal::Started(came, values) => {
                    let files = came.paths.clone();
                    // With no file the window is there: nothing is asked of it.
                    let window = match files.is_empty() {
                        true => self.windows.get(&id).copied(),
                        false => self.open_files(id, came, None, ctx),
                    };
                    self.tell_start(values, &files, window);
                }
                Signal::Run {
                    invocation,
                    key,
                    asked,
                    document,
                } => {
                    let asked = Some(asked).filter(|window| self.masonry_window(*window).is_some());
                    let windows = (asked, self.windows.get(&id).copied());
                    if let Some(window) = asked {
                        self.dialog(window, false, true);
                    }
                    let run = (invocation, key);
                    answered(&mut self.shell, windows, run, document.as_ref());
                }
                Signal::AddFile {
                    asked,
                    document,
                    path,
                } => {
                    if self.masonry_window(asked).is_some() {
                        self.dialog(asked, false, true);
                        self.shell.add_file(asked, &document, path);
                    }
                }
                Signal::Unnamed(window) => {
                    if self.masonry_window(window).is_some() {
                        self.dialog(window, false, false);
                    }
                }
                Signal::Key(chord, key, repeat) => match self.kinds.fields(id) {
                    Fields::Document => {
                        if let (Some(&window), Some(state)) =
                            (self.windows.get(&id), self.frames.get(&id))
                        {
                            let root = ctx.render_root(id);
                            let shell = &mut self.shell;
                            let own =
                                frame::run_taken(root, state, shell, window, chord, &key, repeat);
                            let runs = !own && (!repeat || self.shell.repeats(chord));
                            let takes = runs
                                && half_typed::come_before_key(&self.shell, window, chord, repeat);
                            self.after_typed(id, Some(window), takes, ctx, |driver, _| {
                                if runs {
                                    driver.shell.key(window, chord, &key);
                                }
                            });
                        }
                    }
                    Fields::Panel | Fields::Settings => {
                        if let Some(field) = self.list_of(id, chord) {
                            ctx.render_root(id).open_list(field);
                        } else if let Some(run) = self.step_of(id, chord, ctx) {
                            self.run_asked(id, run, ctx);
                        } else {
                            self.app_chord(id, chord, (&key, repeat), ctx);
                        }
                    }
                    Fields::Help => match self.kinds.help_step(id, chord) {
                        // Never `app_chord`: the document's zoom has the same chords.
                        Some(step) => {
                            let run = (self.helps.get(&id))
                                .and_then(|state| crate::help_window::ask_size(state, step));
                            self.run_asked(id, run, ctx);
                        }
                        None => self.app_chord(id, chord, (&key, repeat), ctx),
                    },
                    Fields::Nobody => self.app_chord(id, chord, (&key, repeat), ctx),
                },
                Signal::SideButton { back } => {
                    if !self.lists(id, ctx)
                        && let Some(&window) = self.windows.get(&id)
                    {
                        self.shell.side_button(window, back);
                    }
                }
                Signal::Heard(heard) => {
                    if let Some(state) = self.file_questions.get(&id) {
                        crate::file_question::shut(ctx.render_root(id), state);
                    }
                    let run = self.settings.get_mut(&id).and_then(|state| {
                        crate::settings_window::heard(ctx.render_root(id), state, heard)
                    });
                    self.run_asked(id, run, ctx);
                }
                #[cfg(target_os = "macos")]
                Signal::Edit(edit) => {
                    if !self.edit(id, edit, ctx) {
                        return;
                    }
                }

                #[cfg(any(target_os = "macos", target_os = "windows"))]
                Signal::Menu(item, called) => match self.menus.resolve(&item) {
                    // Resolved all the same: the system has turned the item's check.
                    Some((_, run))
                        if frame::held_back(called != Called::Choice, &run.id)
                            && self.lists(id, ctx) => {}
                    // The system calls the item for each repeat of a held key, too.
                    Some((_, run)) if called == Called::Held && !self.shell.steps(&run.id) => {}
                    // The Edit menu of Windows, for the text field of the bar's window.
                    Some((window, run)) if Edit::of(&run).is_some() => {
                        if let Some((id, edit)) = self.masonry_window(window).zip(Edit::of(&run)) {
                            self.edit(id, edit, ctx);
                        }
                    }
                    Some((window, run)) if self.windows.contains_key(&id) => {
                        let takes = half_typed::come_before(&self.shell, &run);
                        self.after_typed(id, Some(window), takes, ctx, |driver, _| {
                            driver.shell.menu(window, run);
                        });
                    }
                    Some((_, run)) => {
                        let takes = half_typed::come_before(&self.shell, &run);
                        let window = self.runs_in(id);
                        self.after_typed(id, window, takes, ctx, |driver, ctx| {
                            let command = run.id.clone();
                            let run = |shell: &mut Shell, window| shell.menu(window, run);
                            driver.run_from(id, &command, run, ctx);
                        });
                    }
                    None => tracing::info!(
                        item = crate::menu::native::printed_id(&item),
                        "a menu event of no item; dropped"
                    ),
                },
            }
        }
        self.after(ctx);
    }

    fn on_root_text_event(&mut self, id: WindowId, ctx: &mut DriverCtx<'_>, event: TextEvent) {
        if let Some(&window) = self.windows.get(&id) {
            let focused = ctx.render_root(id).focused_widget().is_some();
            let takes = half_typed::come_before_event(&self.shell, window, &event);
            self.after_typed(id, Some(window), takes, ctx, |driver, _| {
                view::text_event(&mut driver.shell, window, &event, focused);
            });
        } else {
            self.app_key(id, &event, ctx);
        }
        self.after(ctx);
    }

    fn on_close_requested(&mut self, id: WindowId, ctx: &mut DriverCtx<'_>) {
        self.close(id, ctx);
    }

    fn on_wgpu_ready(&mut self, wgpu: &WgpuContext<'_>) {
        // Before the renderer is made and before the command line's files are opened, so their
        // logs begin with it.
        let info = wgpu.adapter.get_info();
        let any = WindowId::next();
        let frames = Mutex::new(self.proxy.clone());
        let turns = Mutex::new(self.proxy.clone());
        let again = move || {
            if let Ok(proxy) = frames.lock() {
                send(&proxy, any, Signal::RedrawAll);
            }
        };
        let wake = move || {
            if let Ok(proxy) = turns.lock() {
                send(&proxy, any, Signal::Settle);
            }
        };
        crate::renderer::watch(wgpu.device, wgpu.queue, again, wake);
        let past = crate::renderer::chosen(&info) == DrawnBy::Window;
        #[cfg(target_os = "windows")]
        let handed_over = past_the_toolkit() && !past;
        crate::renderer::set_past_the_toolkit(past);
        let graphics = crate::renderer::graphics(&info);
        // Of the windows somebody listens to `Application::ask_for_all` gives the whole tree.
        #[cfg(target_os = "windows")]
        if handed_over {
            self.hand_over(graphics.renderer, "new device", None);
        }
        tracing::info!(?graphics, "what draws the windows");
        if let Some(log) = crate::program_log::current() {
            let Graphics {
                adapter,
                kind,
                backend,
                renderer,
            } = &graphics;
            let text = format!("graphics: {adapter}, {kind}, by {backend}; drawn by {renderer}");
            log.tell(Level::INFO, &text);
        }
        self.shell.set_graphics(graphics);
        self.cards.met(info.device_type);
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use ifpdf_view_commands::{
        AppWindow, Attendant, Attending, Command, CommandId, Content, DocumentId, Error, Extension,
        FLEXO, Invocation, KeysNote, Language, NoOutput, NoSettings, Panel, PanelSpec, PanelView,
        QUIT, Registrar, RunContext, Spec, Text, TextKey, Turn, ViewExtension, WindowId,
        WindowRequest,
    };
    use masonry::widgets::Flex;
    use masonry_testing::{TestHarness, TestHarnessParams};
    use serde_json::json;

    use super::{
        Act, Ask, Ending, Going, Leave, answered, asked_over, look, not_browsed_site,
        take_before_answer, take_before_end, take_requests, take_then_look, take_then_round,
    };
    use crate::frame;
    use crate::shell::groups::Came;
    use crate::shell::{OpenFrom, Shell};
    use crate::testing::{self, Bench, acme, default_property_set};
    use crate::view::tests::{File, Stub, three_pages};
    use crate::view::{self, OPEN_BUTTON};

    /// a window on no display after a known one keeps the description, and the display it
    /// comes to next is passed on once; the known one come back at another scale is described anew.
    /// so is one of another resolution at the same scale.
    #[test]
    fn the_display_stays_until_another_is_seen() {
        let sized = |wide: u32, scale: f64| {
            move |monitor: &u32| ifpdf_view_commands::Display {
                name: monitor.to_string(),
                logical: [f64::from(wide) / scale, 1080.0 / scale],
                reported: None,
                model: None,
            }
        };
        let mut seen = None;
        let mut wide = |wide: u32, monitor: Option<u32>, scale: f64| {
            let pixels = monitor.map(|_| [wide, 1080]);
            look(&mut seen, monitor, pixels, scale, false, sized(wide, scale))
        };
        let describe = |scale: f64| sized(1920, scale);
        let mut at = |monitor: Option<u32>, scale: f64| wide(1920, monitor, scale);
        let on = |monitor: u32, scale: f64| Some(Some(describe(scale)(&monitor)));
        assert_eq!(at(None, 1.0), Some(None), "no display was known");
        assert_eq!(at(Some(1), 1.0), on(1, 1.0));
        assert_eq!(at(None, 1.0), None, "the description stays");
        assert_eq!(at(None, 2.0), None);
        assert_eq!(at(Some(2), 1.0), on(2, 1.0));
        assert_eq!(at(Some(2), 1.0), None, "passed on once");
        assert_eq!(at(None, 2.0), None);
        assert_eq!(at(Some(2), 2.0), on(2, 2.0));
        assert_eq!(at(None, 2.0), None);
        assert_eq!(at(Some(2), 2.0), None, "the same display is no news");
        assert_eq!(wide(1280, Some(2), 2.0), Some(Some(sized(1280, 2.0)(&2))));
        assert_eq!(wide(1280, Some(2), 2.0), None, "passed on once");
    }

    /// The documents this extension has unsaved work in.
    struct Works(Arc<Mutex<Vec<DocumentId>>>);

    impl Extension for Works {
        fn name(&self) -> &'static str {
            "works"
        }

        fn register(&self, r: &mut Registrar) -> Result<(), Error> {
            r.program_attendant("test.works", Box::new(Works(Arc::clone(&self.0))))
        }
    }

    impl Attendant for Works {
        fn unsaved(&self, _: WindowId, document: DocumentId) -> Option<Text> {
            let works = self.0.lock().expect("whole").contains(&document);
            works.then(|| Text::Plain("1 note".to_string()))
        }

        fn turn(&mut self, _: &mut Attending<'_>) -> Turn {
            Turn::default()
        }
    }

    /// a document and a file for the tool of the window, dropped together over unsaved work.
    /// Defect: a command that acts on the document being left.
    #[test]
    fn a_group_waits_for_the_answer_about_unsaved_work() {
        let (open, other) = (
            File::new("group-over-work", &three_pages()),
            File::new("group-that-comes", &three_pages()),
        );
        let curve = other.path().with_extension("csv");
        std::fs::write(&curve, ifpdf_view_document::testing::made_csv()).expect("written");
        let works = Arc::new(Mutex::new(Vec::new()));
        let (mut shell, window) = one_window(Some(&Works(Arc::clone(&works))));
        shell.open_path(window, open.path(), OpenFrom::CommandLine);
        shell.settle();
        let id = "check.pick".to_string();
        let settings = json!({ "id": FLEXO, "on": true });
        shell.run(window, Invocation { id, settings });
        let shown = |shell: &Shell| {
            let view = shell.session().view(window).expect("the window");
            view.document().expect("a document")
        };
        let first = shown(&shell);
        works.lock().expect("whole").push(first);
        shell.settle();

        let mut ending = Ending::default();
        let mut round = |shell: &mut Shell, yes: Option<bool>| {
            if let Some(yes) = yes {
                ending.answer(yes);
            }
            take_requests(shell, &mut ending, None, Instant::now()).0
        };
        let ask = Act::Ask {
            ask: Ask::Unsaved,
            forward: true,
        };
        let paths = vec![other.path().to_path_buf(), curve.clone()];
        for goes in [false, true] {
            shell.ran.clear();
            let group = shell.group(window, Came::new(paths.clone(), OpenFrom::Drop));
            let together = shell.open_here(window, &group);
            shell.keep(together);
            assert_eq!(round(&mut shell, None), ask);
            assert_eq!(shell.ran, [], "nothing before the answer");
            if goes {
                (shell.session_mut()).answer_unsaved(Some(window), false);
                let leave = Leave::File(window);
                assert_eq!(round(&mut shell, Some(true)), Act::Go(leave));
                shell.go_on(window);
            } else {
                assert_eq!(round(&mut shell, Some(false)), Act::Stay(None));
                shell.go_on(window);
            }
            let settings = json!({ "path": curve });
            let id = "flexo.curve".to_string();
            let opens = Invocation::open_path(&other.path().to_string_lossy());
            let both = vec![Invocation { id, settings }, opens];
            assert_eq!(shell.ran, if goes { both } else { Vec::new() });
            shell.settle();
            assert_eq!(shown(&shell) != first, goes);
        }
        std::fs::remove_file(&curve).ok();

        // A save that fails after that leaving is over: a Quit much later is not for it.
        shell.run(window, Invocation::bare("app.keys.duplicate"));
        let nowhere = other.path().with_extension("nowhere").join("keys.json");
        let settings = json!({ "path": nowhere });
        let id = "app.keys.export".to_string();
        shell.run(window, Invocation { id, settings });
        shell.settle();
        let note = shell.session().keys_note();
        assert!(matches!(note, Some(KeysNote::Failed(_))), "{note:?}");
        assert!(!shell.session().at_risk().file);
        assert_eq!(round(&mut shell, None), Act::Nothing);
        shell.run(window, Invocation::bare(QUIT.as_str()));
        assert_eq!(round(&mut shell, None), Act::End);
    }

    /// The driver's round on the test harness: the jobs settle, the requests are taken (the
    /// program's end closes the session's windows), the view is refreshed, the widgets' actions go
    /// to the shell; whether a widget acted, and what comes of the end, with the other requests.
    fn round(
        harness: &mut TestHarness<Flex>,
        (shell, ending): (&mut Shell, &mut Ending),
        window: WindowId,
    ) -> (bool, Act, Vec<WindowRequest>) {
        shell.settle();
        let (act, requests) = take_requests(shell, ending, None, Instant::now());
        if act == Act::End {
            shell.quit();
        }
        let bodies = view::bodies(harness);
        let _ = frame::refresh_panes(harness, shell, window, &bodies);
        let open = harness.get_widget(OPEN_BUTTON).id();
        let mut acted = false;
        while let Some((action, widget)) = harness.pop_action_erased() {
            acted = true;
            if let Some(input) = view::input_of(action, widget == open) {
                shell.input(window, input);
            }
        }
        (acted, act, requests)
    }

    /// Quit with a document shown: the driver's rounds settle, as they do before it,
    /// and Quit's round ends the application
    /// (the re-check's process waited for the next event). With a report typed Quit's round closes
    /// nothing and keeps the round's other request; the answer's round ends the application.
    #[test]
    fn quit_settles() {
        let file = File::new("quit", &three_pages());
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
            .expect("the shell starts");
        let window = shell.open_window();
        let text = |id: &str| {
            shell
                .texts()
                .get(&Language::ENGLISH, &TextKey::message(id), &[])
                .expect("the text exists")
        };
        let (center, ..) = view::center(&text("view-empty"), &text("view-open"));
        let mut params = TestHarnessParams::default();
        params.window_size = (800, 600).into();
        let mut harness = TestHarness::create_with(default_property_set(), center, params);
        shell.open_path(window, file.path(), OpenFrom::CommandLine);
        let mut ending = Ending::default();
        // Rounds until no widget acts (at most 100): whether they settled, and whether one of
        // them ended the application.
        let mut settle = |harness: &mut TestHarness<Flex>, shell: &mut Shell| {
            let mut ended = false;
            for _ in 0..100 {
                let (acted, act, _) = round(harness, (shell, &mut ending), window);
                ended |= act == Act::End;
                if !acted {
                    return (true, ended);
                }
            }
            (false, ended)
        };
        assert_eq!(
            settle(&mut harness, &mut shell),
            (true, false),
            "the document's rounds settle and go on"
        );
        shell.run(window, Invocation::bare(QUIT.as_str()));
        let (settled, ended) = settle(&mut harness, &mut shell);
        assert!(settled, "Quit's rounds settle");
        assert!(ended, "Quit's round ends the application");
        assert!(shell.session().windows().is_empty());

        let window = shell.open_window();
        let id = "report.edit".to_string();
        let settings = serde_json::json!({ "title": "The page is black" });
        shell.run(window, Invocation { id, settings });
        shell.run(window, Invocation::bare("help.about"));
        shell.run(window, Invocation::bare(QUIT.as_str()));
        let mut ending = Ending::default();
        let (_, act, requests) = round(&mut harness, (&mut shell, &mut ending), window);
        assert!(matches!(act, Act::Ask { forward: true, .. }), "{act:?}");
        assert_eq!(requests, [WindowRequest::Show(AppWindow::About)]);
        assert_eq!(shell.session().windows(), [window]);
        ending.answer(true);
        let (_, act, _) = round(&mut harness, (&mut shell, &mut ending), window);
        assert_eq!(act, Act::End);
        assert!(shell.session().windows().is_empty());
    }

    /// A shell of View's own commands with one window.
    fn one_window(extension: Option<&dyn Extension>) -> (Shell, WindowId) {
        let mut registrar = Registrar::new();
        registrar.add(&ViewExtension).expect("View's extension");
        if let Some(extension) = extension {
            registrar.add(extension).expect("the extension");
        }
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
            .expect("the shell starts");
        let window = shell.open_window();
        (shell, window)
    }

    fn message(shell: &Shell, window: WindowId) -> Option<Error> {
        let view = shell.session().view(window).expect("the window");
        view.message().cloned()
    }

    /// The command `id` asks for a file, and `meanwhile` passes before the person has chosen `path`:
    /// the answer comes back as the driver takes it.
    fn asks(
        (shell, window): (&mut Shell, WindowId),
        id: &str,
        path: &Path,
        meanwhile: impl FnOnce(&mut Shell),
    ) {
        shell.run(window, Invocation::bare(id));
        let ending = &mut Ending::default();
        let (_, requests) = take_requests(shell, ending, None, Instant::now());
        let [
            WindowRequest::SaveFile {
                invocation, key, ..
            }
            | WindowRequest::SaveFileIn {
                invocation, key, ..
            },
        ] = &requests[..]
        else {
            panic!("{requests:?}");
        };
        let document = asked_over(shell, window, invocation);
        meanwhile(shell);
        shell.settle();
        let mut invocation = invocation.clone();
        invocation.settings[*key] = json!(path);
        let windows = (Some(window), Some(window));
        answered(shell, windows, (invocation, key), document.as_ref());
        let start = crate::hang_tests::start();
        while shell.session().saving() {
            shell.poll();
            start.check("the save ends");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// a file chosen in a dialog goes to the document it was chosen for. With another one in
    /// the window by then a document's command does not run, nothing is written and the window says so;
    /// after a reload it runs, and an application's runs over any document.
    #[test]
    fn a_dialogs_answer_goes_to_its_document() {
        let [one, two, out] =
            ["answer-one", "answer-two", "answer-out"].map(|name| File::new(name, &three_pages()));
        let to = |name: &str| out.path().with_file_name(name);
        let (mut shell, window) = one_window(Some(&Keeps));
        let open = |shell: &mut Shell, file: &File| {
            shell.open_path(window, file.path(), OpenFrom::Drop);
            shell.settle();
        };

        open(&mut shell, &one);
        let kept = to("kept.zip");
        asks((&mut shell, window), "log.report", &kept, |shell| {
            let before = shell.session().view(window).unwrap().document();
            let mut other = three_pages();
            other.extend_from_slice(b"\n% another version\n");
            std::fs::write(one.path(), other).expect("another version");
            shell.run(window, Invocation::bare("file.reload"));
            shell.settle();
            let after = shell.session().view(window).unwrap().document();
            assert_ne!(before, after, "it was read anew");
        });
        assert_eq!((message(&shell, window), kept.exists()), (None, true));

        let lost = to("lost.zip");
        asks((&mut shell, window), "log.report", &lost, |shell| {
            open(shell, &two);
        });
        let another = Error::new("window.another").arg("name", "lost.zip");
        assert_eq!(message(&shell, window), Some(another));
        assert!(!lost.exists(), "nothing is written");

        let log = to("log.jsonl");
        asks((&mut shell, window), "log.save", &log, |shell| {
            open(shell, &one);
        });
        assert_eq!((message(&shell, window), log.exists()), (None, true));

        // The dialog open in a folder the command gives.
        for (name, turns) in [("kept.txt", false), ("lost.txt", true)] {
            let path = to(name);
            asks((&mut shell, window), "keeps.copy", &path, |shell| {
                if turns {
                    open(shell, &two);
                }
            });
            let another = turns.then(|| Error::new("window.another").arg("name", name));
            assert_eq!((message(&shell, window), path.exists()), (another, !turns));
        }
    }

    /// A command of a document that saves into a folder of its own, its dialog open there.
    struct Keeps;

    impl Extension for Keeps {
        fn name(&self) -> &'static str {
            "keeps"
        }

        fn register(&self, r: &mut Registrar) -> Result<(), Error> {
            r.command(Keeps)?;
            r.texts(Language::ENGLISH, "command-keeps-copy = Keep a Copy\n")
        }
    }

    /// The settings of `keeps.copy`: the file, or none, and the dialog asks.
    #[derive(Default, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
    struct Kept {
        path: Option<PathBuf>,
    }

    impl Command for Keeps {
        type Settings = Kept;
        type Output = NoOutput;

        fn spec(&self) -> Spec {
            Spec::new(CommandId::new("keeps.copy"))
        }

        fn run(&self, cx: &mut RunContext<'_>, kept: Kept) -> Result<NoOutput, Error> {
            match kept.path {
                Some(path) => std::fs::write(path, "kept").expect("it is written"),
                None => cx.request(WindowRequest::SaveFileIn {
                    window: cx.window().expect("a window"),
                    invocation: Invocation::bare("keeps.copy"),
                    key: "path",
                    name: "copy.txt".to_string(),
                    folder: std::env::temp_dir(),
                }),
            }
            Ok(NoOutput {})
        }
    }

    /// An extension with a command of a document that takes several files, asked for by the dialog.
    struct Picks;

    impl Extension for Picks {
        fn name(&self) -> &'static str {
            "picks"
        }

        fn register(&self, r: &mut Registrar) -> Result<(), Error> {
            r.command(Picks)?;
            r.texts(Language::ENGLISH, "command-picks-add = Add\n")
        }
    }

    /// The settings of `picks.add`: the files, or none, and the dialog asks.
    #[derive(Default, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
    struct Picked {
        paths: Option<Vec<String>>,
    }

    impl Command for Picks {
        type Settings = Picked;
        type Output = NoOutput;

        fn spec(&self) -> Spec {
            Spec::new(CommandId::new("picks.add"))
        }

        fn run(&self, cx: &mut RunContext<'_>, picked: Picked) -> Result<NoOutput, Error> {
            if picked.paths.is_none() {
                cx.request(WindowRequest::OpenFile {
                    window: cx.window().expect("a window"),
                    invocation: Invocation::bare("picks.add"),
                    key: "paths",
                    extensions: &["pdf"],
                    several: true,
                });
            }
            Ok(NoOutput {})
        }
    }

    /// several files chosen in a dialog run the command once, with all of them, over the
    /// document it was asked over; with another one there by then, or its window closed, it does not
    /// run, and the window says how many files nothing was done with.
    #[test]
    fn several_files_run_a_command_once() {
        let [one, two] = ["several-one", "several-two"].map(|name| File::new(name, &three_pages()));
        let (mut shell, window) = one_window(Some(&Picks));
        let picked = ["/b.pdf", "/a.pdf", "/c.pdf"].map(PathBuf::from);
        let mut picks = |open_then: Option<&File>, closed: bool| {
            shell.open_path(window, one.path(), OpenFrom::Drop);
            shell.settle();
            shell.run(window, Invocation::bare("picks.add"));
            let (_, requests) =
                take_requests(&mut shell, &mut Ending::default(), None, Instant::now());
            let [
                WindowRequest::OpenFile {
                    invocation,
                    key,
                    several,
                    ..
                },
            ] = &requests[..]
            else {
                panic!("{requests:?}");
            };
            let document = asked_over(&shell, window, invocation);
            if let Some(file) = open_then {
                shell.open_path(window, file.path(), OpenFrom::Drop);
                shell.settle();
            }
            let run = crate::dialog::chosen(invocation.clone(), (key, *several), &picked);
            shell.ran.clear();
            let windows = ((!closed).then_some(window), Some(window));
            let run = (run.expect("they are chosen"), *key);
            answered(&mut shell, windows, run, document.as_ref());
            (std::mem::take(&mut shell.ran), message(&shell, window))
        };
        let run = Invocation {
            id: "picks.add".to_string(),
            settings: json!({ "paths": ["/b.pdf", "/a.pdf", "/c.pdf"] }),
        };
        assert_eq!(picks(None, false), (vec![run], None));
        let another = Error::new("window.another.several").arg("number", 3);
        assert_eq!(picks(Some(&two), false), (vec![], Some(another)));
        let closed = Error::new("window.closed.several").arg("number", 3);
        assert_eq!(picks(None, true), (vec![], Some(closed)));
    }

    /// An extension whose command hands a payment page to the browser.
    struct Pays;

    /// Its parts after the site, and the name before it, are nobody else's business.
    const PAGE: &str = "https://buyer:word@pay.example.com:8443/pay4711?token=s3cret#sum99";

    impl Extension for Pays {
        fn name(&self) -> &'static str {
            "pays"
        }

        fn register(&self, r: &mut Registrar) -> Result<(), Error> {
            r.command(Pays)?;
            r.texts(Language::ENGLISH, "command-pays-page = Pay\n")
        }
    }

    impl Command for Pays {
        type Settings = NoSettings;
        type Output = NoOutput;

        fn spec(&self) -> Spec {
            Spec::new(CommandId::new("pays.page"))
        }

        fn run(&self, cx: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
            let window = cx.window().expect("a window");
            let address = PAGE.to_string();
            cx.request(WindowRequest::Browse { window, address });
            Ok(NoOutput {})
        }
    }

    /// Every field of every event, more than the program's log takes.
    #[derive(Clone, Default)]
    struct Lines(Arc<Mutex<String>>);

    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Lines {
        fn on_event(
            &self,
            event: &tracing::Event<'_>,
            _: tracing_subscriber::layer::Context<'_, S>,
        ) {
            let mut lines = self.0.lock().expect("the lines");
            event.record(
                &mut |field: &tracing::field::Field, value: &dyn std::fmt::Debug| {
                    lines.push_str(&format!("{field}={value:?} "));
                },
            );
            lines.push('\n');
        }
    }

    /// no browser opens for an address of an extension. The message holds its site alone, and
    /// the program's log, the timing log and a report nothing of the rest; a letter's address shows its
    /// kind.
    #[test]
    fn an_extensions_address_is_told_by_its_site() {
        // A second one alive: with one alone, tracing keeps the word of whichever thread comes to a
        // line first, here also one of another test (`callsite.rs`, `has_just_one`).
        let _second = tracing::Dispatch::new(tracing_subscriber::registry());
        let lines = Lines::default();
        let below = tracing_subscriber::registry();
        let subscriber = tracing_subscriber::layer::SubscriberExt::with(below, lines.clone());
        let log = File::named("browser-site", "program.log", b"");
        let (told, report) = tracing::subscriber::with_default(subscriber, || {
            let (mut shell, window) = one_window(Some(&Pays));
            shell.run(window, Invocation::bare("pays.page"));
            let ending = &mut Ending::default();
            let (_, requests) = take_requests(&mut shell, ending, None, Instant::now());
            let [WindowRequest::Browse { address, .. }] = &requests[..] else {
                panic!("{requests:?}");
            };
            assert_eq!(address, PAGE, "the browser gets it whole");
            shell.refuse(window, not_browsed_site(address));
            shell.settle();
            tracing::warn!("the end");
            let error = message(&shell, window).expect("it is told");
            let args: Vec<_> = (error.args.iter())
                .map(|(name, value)| (*name, value.as_str().into()))
                .collect();
            let told = (shell.texts())
                .get(&Language::ENGLISH, &TextKey::error(error.code), &args)
                .expect("the text exists");
            let written = lines.0.lock().expect("the lines").clone();
            std::fs::write(log.path(), written).expect("the log");
            shell.set_report_logs(vec![log.path().to_path_buf()]);
            let job = (shell.session().report_job(Some(window), false)).expect("the job");
            (told, job.entries().expect("the entries"))
        });
        assert!(told.contains("https://pay.example.com:8443"), "{told}");
        let text = |name: &str| {
            let entry = report.iter().find(|(entry, _)| *entry == name);
            String::from_utf8_lossy(&entry.expect(name).1).into_owned()
        };
        assert!(text("program.log").contains("the end"), "the log is heard");
        assert!(text("session-log.jsonl").contains("pays.page"));
        let all = (report.iter()).map(|(name, _)| (*name, text(name)));
        for (name, text) in all.chain([("the message", told)]) {
            for part in ["buyer", "pay4711", "s3cret", "sum99"] {
                assert!(!text.contains(part), "{part} in {name}: {text}");
            }
        }
        for (address, site) in [
            ("mailto:anna@example.com?subject=4711", "mailto:"),
            (
                "mailto:anna@example.com?body=https://pay.example.com/s3cret",
                "mailto:",
            ),
            ("anna@example.com", ":"),
        ] {
            assert_eq!(
                not_browsed_site(address).get("site"),
                Some(site),
                "{address}"
            );
        }
    }

    /// A command that writes a note, which is then unsaved work, and a section with a form's field
    /// for it, to which no chord is taken.
    #[derive(Clone, Default)]
    struct Notes(Arc<Mutex<Vec<String>>>);

    #[derive(Default, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
    struct Noted {
        value: String,
    }

    impl Command for Notes {
        type Settings = Noted;
        type Output = NoOutput;

        fn spec(&self) -> Spec {
            Spec::new(CommandId::new("notes.write"))
        }

        fn run(&self, _: &mut RunContext<'_>, noted: Noted) -> Result<NoOutput, Error> {
            self.0.lock().expect("whole").push(noted.value);
            Ok(NoOutput {})
        }
    }

    impl Attendant for Notes {
        fn unsaved(&self, _: WindowId, _: DocumentId) -> Option<Text> {
            let notes = self.0.lock().expect("whole");
            (!notes.is_empty()).then(|| Text::Plain(notes.join(", ")))
        }

        fn turn(&mut self, _: &mut Attending<'_>) -> Turn {
            Turn::default()
        }
    }

    impl Panel for Notes {
        fn spec(&self) -> PanelSpec {
            PanelSpec::side("notes.all")
        }

        fn content(&self, _: &PanelView<'_>) -> Content {
            Content::Field {
                label: Text::Plain("Note".to_string()),
                value: json!(""),
                run: Invocation::bare("notes.write"),
                key: "value".to_string(),
            }
        }
    }

    impl Extension for Notes {
        fn name(&self) -> &'static str {
            "notes"
        }

        fn register(&self, r: &mut Registrar) -> Result<(), Error> {
            r.command(self.clone())?;
            r.panel(Box::new(self.clone()))?;
            r.program_attendant("notes.works", Box::new(self.clone()))?;
            let texts = "panel-notes-all = Notes\ncommand-notes-write = Write\n";
            r.texts(Language::ENGLISH, texts)
        }
    }

    /// What the driver's order asks of, on a bench: its document window and a panel's own.
    struct Benched {
        bench: Bench,
        ending: Ending,
    }

    impl Going for Benched {
        fn take(&mut self, _: Leave) -> bool {
            let Bench {
                harness,
                state,
                shell,
                window,
                ..
            } = &mut self.bench;
            let (window, mut ran) = (*window, false);
            ran |= frame::take_closing(harness, state, shell, window);
            let own = self.bench.panel_window(acme::PANEL);
            let typed = own.and_then(|mut own| own.closing().expect("the field takes it"));
            if let Some(run) = typed {
                self.bench.shell.run(window, run.run);
                ran = true;
            }
            ran
        }

        fn parts(&mut self) -> (&mut Shell, &mut Ending) {
            (&mut self.bench.shell, &mut self.ending)
        }
    }

    /// a text half typed runs before anything is asked about unsaved work, at the close of
    /// the window, at Quit and at the close of a panel's own window with it; after Cancel a second
    /// close does not run it again. One typed while the question stands is saved by Save, and one
    /// typed after the answer is asked about before the program ends.
    #[test]
    fn a_half_typed_text_is_asked_about() {
        use ifpdf_view_extension as wire;

        let notes = Notes::default();
        let field = wire::Content::Entry {
            label: wire::Text::Plain("Beside".to_string()),
            list: wire::Text::Plain("Notes".to_string()),
            value: wire::Text::Plain(String::new()),
            takes: wire::Takes::Words,
            rows: Vec::new(),
            tabs: None,
            run: wire::Invocation {
                id: "notes.write".to_string(),
                settings: json!({}),
            },
            key: "value".to_string(),
            wide: false,
            entered: None,
            focus: false,
        };
        let beside = acme::Beside::default();
        *beside.lock().expect("whole") = Some(vec![field]);
        let (mut registrar, _) = acme::registrar_with(Default::default(), beside);
        registrar.add(&notes).expect("it registers");
        let mut bench =
            testing::bench_at("Acme", registrar, Arc::new(Stub), (1200, 1000), 1.0, None);
        let file = File::new("half-typed", &three_pages());
        bench.open(file.path());
        let window = bench.window;
        let ending = Ending::default();
        let mut going = Benched { bench, ending };
        let written = || notes.0.lock().expect("whole").clone();
        let type_in = |going: &mut Benched, text: &str| {
            let at = going.bench.find("notes.write", &json!({}))[0];
            going.bench.click(at);
            going.bench.type_text(text);
        };
        let ask = Act::Ask {
            ask: Ask::Unsaved,
            forward: true,
        };
        let now = Instant::now();
        let cancel = |going: &mut Benched| {
            going.ending.answer(false);
            let (act, _) = take_then_round(going, None, now);
            assert_eq!(act, Act::Stay(None));
        };

        type_in(&mut going, "one");
        assert_eq!(written(), Vec::<String>::new());
        assert!(
            !going.bench.shell.is_worked_on(window),
            "nothing to ask about"
        );

        // The title bar's button of the only window.
        let (ran, act) = take_then_look(&mut going, Leave::Program, true, now);
        assert!(ran);
        assert_eq!(act, Some(ask));
        assert_eq!(written(), ["one"]);
        cancel(&mut going);

        // The close of the window or of its tab: asked again, nothing run again.
        let leave = Leave::Window(window);
        let (ran, act) = take_then_look(&mut going, leave, false, now);
        assert!(!ran);
        assert_eq!(act, Some(ask));
        cancel(&mut going);
        assert_eq!(written(), ["one"]);

        // A Quit by a menu, which leaves the focus in the field.
        type_in(&mut going, "two");
        going
            .bench
            .shell
            .run(window, Invocation::bare(QUIT.as_str()));
        assert_eq!(take_then_round(&mut going, None, now).0, ask);
        assert_eq!(written().len(), 2);

        // Typed while the question stands: Save saves it, Don't Save leaves it for the end.
        type_in(&mut going, "three");
        take_before_answer(&mut going, Leave::Program, Some(false));
        assert_eq!(written().len(), 2);
        take_before_answer(&mut going, Leave::Program, Some(true));
        assert_eq!(written().len(), 3);
        notes.0.lock().expect("whole").clear();
        going.ending.answer(true);

        // Typed after the answer: the end is put off and the question comes again.
        type_in(&mut going, "later");
        assert_eq!(take_then_round(&mut going, None, now).0, Act::End);
        assert_eq!(take_before_end(&mut going, now), Some(ask));
        assert_eq!(written().len(), 1);
        cancel(&mut going);

        going.bench.run(acme::WINDOW, json!({}));
        let mut own = going.bench.panel_window(acme::PANEL).expect("it is open");
        let at = own.find("notes.write", &json!({}))[0];
        own.click(at);
        own.type_text("beside");
        let (ran, act) = take_then_look(&mut going, Leave::Program, true, now);
        assert!(ran);
        assert_eq!(act, Some(ask));
        assert!(written()[1].ends_with("beside"), "{:?}", written());
    }
}
