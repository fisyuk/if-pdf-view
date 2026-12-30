//! File drops on Wayland: winit 0.30.13 gives no drop events there,
//! so View keeps its own `wl_data_device` on winit's connection. It takes
//! `text/uri-list`, only local `file:` URIs become paths, and only by copy: under move the source
//! may delete the file once View finishes. In a Flatpak sandbox, which cannot read a host's path,
//! it prefers the file transfer portal's key (`application/vnd.portal.filetransfer`) and asks the
//! portal for the files on a thread of its own; outside a sandbox that type is not taken.
//!
//! The clipboard is the same protocol object, and the toolkit has none here that works in the
//! package: so the worker also gives a copied text to the system
//! and serves its readers, says when the system did not take it (`clipboard::became`), and reads
//! the text for a paste. For the Report window it also says that a picture is there, and reads it.
//! A text and a picture of the clipboard never go into a log.
//!
//! It runs on a thread of its own, `wayland drops`, because winit's loop, woken by events it did
//! not dispatch itself, goes back to waiting without calling the handler, and a
//! drag brings data device events and no pointer events: a queue dispatched by the interface
//! thread would sit until something else woke the loop. The worker polls the connection, a stop
//! pipe and the pipes of the texts being read and written, one `read` or `write` per readiness,
//! and alone holds every Wayland object of ours; `Drops` holds only the stop pipe, the channel of
//! the clipboard's asks, the map of bound surfaces and the thread. A byte in the stop pipe means
//! "look into the channel", its end "stop": `Drops::stop` ends and joins the worker before winit
//! drops its connection. No request it sends can raise a protocol error, since any protocol error
//! ends winit's connection: `finish` and `set_actions` go only to an offer that allows them, a
//! seat is asked for a keyboard or a pointer only once it names them, and a source is set once.

#![allow(unsafe_code)]

use std::collections::HashMap;
use std::ffi::{OsString, c_void};
use std::fs::File;
use std::io::{ErrorKind, PipeReader, PipeWriter, Read, Write};
use std::mem::take;
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use masonry::core::WidgetId;
use masonry_winit::app::{EventLoopProxy, WindowId};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use smithay_client_toolkit::activation::ActivationState;
use smithay_client_toolkit::compositor::SurfaceData;
use smithay_client_toolkit::globals::{GlobalData, ProvidesBoundGlobal as _};
use smithay_client_toolkit::output::OutputData;
use smithay_client_toolkit::reexports::protocols::xdg::activation::v1::client::xdg_activation_token_v1::{
    self, XdgActivationTokenV1,
};
use smithay_client_toolkit::reexports::protocols::xdg::activation::v1::client::xdg_activation_v1::{
    self, XdgActivationV1,
};
use wayland_backend::client::{Backend, ObjectId, WaylandError};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_data_source::{self, WlDataSource};
use wayland_client::protocol::wl_keyboard::{self, KeymapFormat, WlKeyboard};
use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::protocol::wl_pointer::{self, WlPointer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, Capability, WlSeat};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, event_created_child,
};

use ifpdf_view_commands::Layout;
use ifpdf_view_commands::problem::{NoPicture, limits};

use crate::app::{Signal, send};
use crate::clipboard::{Asker, Became, Holds, Seen, Takes, became, takes};
use crate::platform::display::{Entered, Output};
use crate::platform::layout::Keymap;
use crate::platform::{uri_list_paths, uri_name};
use crate::shell::OpenFrom;
use crate::shell::groups::Came;

/// A file list.
const URI_LIST: &str = "text/uri-list";
/// The key of files passed by the file transfer portal.
const FILE_TRANSFER: &str = "application/vnd.portal.filetransfer";
/// A file a Flatpak sandbox has and a host does not.
const SANDBOX_MARK: &str = "/.flatpak-info";
/// The longest wait for the file transfer portal's answer.
const PORTAL_TIMEOUT: Duration = Duration::from_secs(10);
/// A longer list is abandoned.
const LIMIT: usize = 1 << 20;
/// The bytes of one `read`.
const CHUNK: usize = 16 * 1024;
/// The clipboard's types View gives and takes, all of them UTF-8 text, the best first.
const TEXTS: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
/// The types of a picture View takes for the report, as they are, the best first.
const PICTURES: [&str; 2] = ["image/png", "image/jpeg"];
/// The bytes of one `write`: what a pipe ready for writing takes without waiting (`PIPE_BUF`,
/// <https://man7.org/linux/man-pages/man7/pipe.7.html>).
const PIECE: usize = 4096;
/// How long a copy waits for a sign that the system took it.
const COPIED_IN: Duration = Duration::from_secs(1);
/// The longest wait for the text of a paste.
const PASTED_IN: Duration = Duration::from_secs(3);
/// The longest wait for a picture: its source may encode it only when asked.
const PICTURE_IN: Duration = Duration::from_secs(10);
/// The highest `wl_seat` version whose events are known here.
const SEAT_VERSION: u32 = 5;

/// Bound surfaces by their protocol id, shared by the interface thread and the worker.
type Surfaces = Arc<Mutex<HashMap<u32, Bound>>>;

/// winit's surface of a window.
struct Bound {
    window: WindowId,
    surface: ObjectId,
}

fn locked(surfaces: &Surfaces) -> Option<MutexGuard<'_, HashMap<u32, Bound>>> {
    surfaces.lock().ok()
}

/// What the interface thread asks of the clipboard.
enum Ask {
    /// Put the text on the clipboard; a refusal is told by way of the window.
    Copy(WindowId, String),
    /// Read the clipboard's text for the field of the window, if one has the focus; `picture`: where
    /// a picture is there and no text, say so.
    Paste {
        window: WindowId,
        field: Option<WidgetId>,
        picture: bool,
    },
    /// Read the clipboard's picture for the report, asked at this count of its Sends.
    Picture(u64),
    /// Bring the window to the front by the right the desktop gave with this token.
    Activate(WindowId, String),
    /// Bring the second window to the front, by the person's act in the first.
    Front(WindowId, WindowId),
}

/// The worker of the drops and the clipboard, seen from the interface thread; dropping it ends the
/// worker and waits for it.
pub(crate) struct Drops {
    stop: Option<PipeWriter>,
    asks: Sender<Ask>,
    surfaces: Surfaces,
    worker: Option<JoinHandle<()>>,
}

impl Drops {
    /// Starts the worker on winit's Wayland display. When it cannot start, there are no drops,
    /// and every copy and paste is refused.
    pub(crate) fn start(display: NonNull<c_void>, proxy: EventLoopProxy) -> Drops {
        let (asks, asked) = channel();
        let mut drops = Drops {
            stop: None,
            asks,
            surfaces: Surfaces::default(),
            worker: None,
        };
        let (stop_end, stop) = match std::io::pipe() {
            Ok(pipe) => pipe,
            Err(error) => {
                tracing::warn!(%error, "drops and the clipboard are off: no stop pipe");
                return drops;
            }
        };
        let shared = Arc::clone(&drops.surfaces);
        let address = display.as_ptr().expose_provenance();
        let spawned = std::thread::Builder::new()
            .name("wayland drops".to_string())
            .spawn(move || {
                let display = std::ptr::with_exposed_provenance_mut::<c_void>(address);
                // SAFETY: the display is winit's, alive while masonry's state holds winit's
                // connection. Dropping `Drops` joins this thread: in `exiting`, and on a panic
                // before that state, since `Application` declares `driver` before `state`. So
                // the guest backend and every clone of it are gone before the display.
                let backend = unsafe { Backend::from_foreign_display(display.cast()) };
                let connection = Connection::from_backend(backend);
                work(connection, (stop_end, asked), shared, proxy);
            });
        match spawned {
            Ok(worker) => {
                drops.stop = Some(stop);
                drops.worker = Some(worker);
            }
            Err(error) => {
                tracing::warn!(%error, "drops and the clipboard are off: no worker");
            }
        }
        drops
    }

    /// Puts `text` on the clipboard; `false` when there is no worker to do it. That the system did
    /// not take it comes later, as `Signal::NotCopied`.
    pub(crate) fn copy(&self, window: WindowId, text: String) -> bool {
        self.ask(Ask::Copy(window, text))
    }

    /// Reads the clipboard's text for `field` of `window`; `false` when there is no worker to do
    /// it. The text comes as `Signal::Pasted`, a failure as `Signal::NotPasted`. A clipboard without
    /// a text brings nothing, but with `picture` asked and one there `Signal::PastePicture`.
    pub(crate) fn paste(&self, window: WindowId, field: Option<WidgetId>, picture: bool) -> bool {
        self.ask(Ask::Paste {
            window,
            field,
            picture,
        })
    }

    /// Reads the clipboard's picture for the report, asked at the count `sends`; `false` when there
    /// is no worker to do it. What came of it comes as `Signal::Picture`; asked again while one is on
    /// its way, nothing more is read.
    pub(crate) fn picture(&self, sends: u64) -> bool {
        self.ask(Ask::Picture(sends))
    }

    /// Brings `window` to the front with the focus by the activation `token` a request came with;
    /// what a token no longer good does is the compositor's.
    pub(crate) fn activate(&self, window: WindowId, token: String) {
        if !self.ask(Ask::Activate(window, token)) {
            tracing::info!("no worker to bring the window to the front");
        }
    }

    /// Brings `window` to the front with the focus by a token asked for the person's last act in the
    /// window `from`: the toolkit asks for one without the act, and GNOME then only says that the
    /// window is ready.
    pub(crate) fn front(&self, from: WindowId, window: WindowId) {
        if !self.ask(Ask::Front(from, window)) {
            tracing::info!("no worker to bring the window to the front");
        }
    }

    /// The ask into the channel, then the byte that has the worker look there. The worker's end of
    /// both goes with it.
    fn ask(&self, ask: Ask) -> bool {
        self.asks.send(ask).is_ok()
            && (self.stop.as_ref()).is_some_and(|mut stop| stop.write_all(&[0]).is_ok())
    }

    /// Lets drops onto `surface`, winit's `wl_surface` of `window`, reach the window.
    pub(crate) fn bind(&self, surface: NonNull<c_void>, window: WindowId) {
        // SAFETY: the pointer is the `wl_surface` winit gave for a live window, alive until
        // `unbind` in `Driver::close`; the id is used only here, for its protocol id.
        let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.as_ptr().cast()) };
        match id {
            Ok(id) => {
                if let Some(mut surfaces) = locked(&self.surfaces) {
                    let protocol = id.protocol_id();
                    let bound = Bound {
                        window,
                        surface: id,
                    };
                    surfaces.insert(protocol, bound);
                }
            }
            Err(error) => tracing::warn!(%error, "drops onto a window are off: not a surface"),
        }
    }

    /// Forgets the window's surface.
    pub(crate) fn unbind(&self, window: WindowId) {
        if let Some(mut surfaces) = locked(&self.surfaces) {
            surfaces.retain(|_, bound| bound.window != window);
        }
    }

    /// Ends the worker and waits for it; it cleans its objects up first.
    pub(crate) fn stop(self) {
        drop(self);
    }
}

impl Drop for Drops {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            tracing::warn!("the worker of drops and the clipboard panicked");
        }
    }
}

/// The state of one offer, in its user data.
#[derive(Default)]
struct OfferData(Mutex<Offer>);

struct Offer {
    types: Vec<String>,
    /// The source's actions (version 3).
    source: DndAction,
    /// The last action received (version 3).
    action: DndAction,
    /// The window a drag over it was accepted for.
    window: Option<WindowId>,
    /// The type accepted for it.
    kind: Option<&'static str>,
    /// Where the drag is in that window, logical.
    at: (f64, f64),
}

impl Default for Offer {
    fn default() -> Self {
        Offer {
            types: Vec::new(),
            source: DndAction::empty(),
            action: DndAction::empty(),
            window: None,
            kind: None,
            at: (0.0, 0.0),
        }
    }
}

impl OfferData {
    fn with<T>(&self, f: impl FnOnce(&mut Offer) -> T) -> Option<T> {
        self.0.lock().ok().map(|mut offer| f(&mut offer))
    }
}

fn offer_state<T>(offer: &WlDataOffer, f: impl FnOnce(&mut Offer) -> T) -> Option<T> {
    offer.data::<OfferData>().and_then(|data| data.with(f))
}

/// A seat, its data device, the current drag offer and the clipboard's.
struct Seat {
    name: u32,
    seat: WlSeat,
    device: WlDataDevice,
    drag: Option<WlDataOffer>,
    /// What the clipboard holds, as last told; `None`: nothing.
    selection: Option<WlDataOffer>,
    keyboard: Option<WlKeyboard>,
    pointer: Option<WlPointer>,
    /// The newest serial of the person's own act: the keyboard coming or a key, a button.
    serial: Option<u32>,
    /// The keyboard is with a window of View.
    focused: bool,
    /// The keymap of the keyboard, none before the first or after one that is not read, and the
    /// layout of it in effect.
    keymap: Option<Keymap>,
    group: u32,
}

/// A drop being read.
struct Reading {
    offer: WlDataOffer,
    pipe: PipeReader,
    bytes: Vec<u8>,
    window: WindowId,
    at: (f64, f64),
    kind: &'static str,
}

/// A copied text given to the system.
struct Source {
    source: WlDataSource,
    text: Arc<str>,
    seat: u32,
    serial: u32,
}

/// The newest copy, until it is known what became of it.
struct Judged {
    source: WlDataSource,
    window: WindowId,
    seat: u32,
    since: Instant,
    seen: Vec<Seen>,
}

/// A copied text being written to a reader.
struct Writing {
    file: File,
    text: Arc<str>,
    written: usize,
}

/// The clipboard's text being read for a field.
struct Pasting {
    pipe: PipeReader,
    bytes: Vec<u8>,
    window: WindowId,
    widget: WidgetId,
    until: Instant,
}

/// The clipboard's picture being read for the report.
struct Taking {
    pipe: PipeReader,
    bytes: Vec<u8>,
    sends: u64,
    until: Instant,
}

struct Worker {
    surfaces: Surfaces,
    proxy: EventLoopProxy,
    manager: WlDataDeviceManager,
    seats: Vec<Seat>,
    reads: Vec<Reading>,
    asks: Receiver<Ask>,
    /// The seat the person last used.
    used: Option<u32>,
    /// The texts given to the system, the newest last.
    sources: Vec<Source>,
    judged: Option<Judged>,
    writes: Vec<Writing>,
    pasting: Option<Pasting>,
    /// Of its own beside `pasting`: a text pasted meanwhile does not drop the picture.
    taking: Option<Taking>,
    /// View runs in a Flatpak sandbox.
    sandboxed: bool,
    /// `xdg_activation_v1`, where the compositor has it.
    activation: Option<ActivationState>,
}

/// The worker's thread: binds the globals, then polls until the stop pipe ends.
fn work(
    connection: Connection,
    (stop, asks): (PipeReader, Receiver<Ask>),
    surfaces: Surfaces,
    proxy: EventLoopProxy,
) {
    let (globals, mut queue) = match registry_queue_init::<Worker>(&connection) {
        Ok(init) => init,
        Err(error) => {
            tracing::warn!(%error, "drops and the clipboard are off: no registry");
            return;
        }
    };
    let handle = queue.handle();
    let manager: WlDataDeviceManager = match globals.bind(&handle, 1..=3, ()) {
        Ok(manager) => manager,
        Err(error) => {
            tracing::warn!(%error, "drops and the clipboard are off: no data device manager");
            return;
        }
    };
    let mut worker = Worker {
        surfaces,
        proxy,
        manager,
        seats: Vec::new(),
        reads: Vec::new(),
        asks,
        used: None,
        sources: Vec::new(),
        judged: None,
        writes: Vec::new(),
        pasting: None,
        taking: None,
        sandboxed: std::path::Path::new(SANDBOX_MARK).exists(),
        activation: ActivationState::bind(&globals, &handle).ok(),
    };
    let seats: Vec<(u32, u32)> = globals.contents().with_list(|list| {
        list.iter()
            .filter(|global| global.interface == WlSeat::interface().name)
            .map(|global| (global.name, global.version))
            .collect()
    });
    for &(name, version) in &seats {
        worker.add_seat(globals.registry(), (name, version), &handle);
    }
    tracing::info!(
        manager = worker.manager.version(),
        seats = ?seats,
        sandboxed = worker.sandboxed,
        "drops on Wayland"
    );
    worker.run(&connection, &mut queue, &stop);
}

/// Whether poll(2) reported a descriptor ready: for what it was asked, hung up or failed (the last
/// two come unasked).
fn ready(fd: &PollFd<'_>) -> bool {
    fd.revents()
        .intersects(PollFlags::IN | PollFlags::OUT | PollFlags::HUP | PollFlags::ERR)
}

fn would_block(error: &WaylandError) -> bool {
    matches!(error, WaylandError::Io(error) if error.kind() == ErrorKind::WouldBlock)
}

impl Worker {
    fn run(&mut self, connection: &Connection, queue: &mut EventQueue<Worker>, stop: &PipeReader) {
        let handle = queue.handle();
        loop {
            // Before the asks: winit has read the key that asked, so its serial is queued here.
            if let Err(error) = queue.dispatch_pending(self) {
                tracing::warn!(%error, "drops and the clipboard are off: a dispatch failed");
                return;
            }
            while let Ok(ask) = self.asks.try_recv() {
                match ask {
                    Ask::Copy(window, text) => self.copy(window, text, &handle),
                    Ask::Paste {
                        window,
                        field,
                        picture,
                    } => self.paste(connection, window, (field, picture)),
                    Ask::Picture(sends) => self.take(connection, sends),
                    Ask::Activate(window, token) => self.activate(connection, window, token),
                    Ask::Front(from, window) => self.front(connection, (from, window), &handle),
                }
            }
            self.judge();
            self.late();
            if let Err(error) = queue.flush()
                && !would_block(&error)
            {
                tracing::warn!(%error, "drops and the clipboard are off: the connection failed");
                return;
            }
            // `None`: events are already queued; dispatch them first.
            let Some(guard) = queue.prepare_read() else {
                continue;
            };
            let flags: Vec<bool> = {
                let connection_fd = guard.connection_fd();
                let mut fds = Vec::with_capacity(4 + self.reads.len() + self.writes.len());
                fds.push(PollFd::from_borrowed_fd(connection_fd, PollFlags::IN));
                fds.push(PollFd::new(stop, PollFlags::IN));
                for reading in &self.reads {
                    fds.push(PollFd::new(&reading.pipe, PollFlags::IN));
                }
                for writing in &self.writes {
                    fds.push(PollFd::new(&writing.file, PollFlags::OUT));
                }
                if let Some(pasting) = &self.pasting {
                    fds.push(PollFd::new(&pasting.pipe, PollFlags::IN));
                }
                if let Some(taking) = &self.taking {
                    fds.push(PollFd::new(&taking.pipe, PollFlags::IN));
                }
                let wait = (self.wait()).and_then(|wait| Timespec::try_from(wait).ok());
                match poll(&mut fds, wait.as_ref()) {
                    Ok(_) => {}
                    Err(Errno::INTR) => continue,
                    Err(error) => {
                        tracing::warn!(%error, "drops and the clipboard are off: poll failed");
                        return;
                    }
                }
                fds.iter().map(ready).collect()
            };
            let mut flags = flags.into_iter();
            if flags.next().unwrap_or(false) {
                if let Err(error) = guard.read()
                    && !would_block(&error)
                {
                    tracing::warn!(%error, "drops and the clipboard are off: the connection failed");
                    return;
                }
            } else {
                // Cancels our read, so winit's own read never waits on it.
                drop(guard);
            }
            if flags.next().unwrap_or(false) && ended(stop) {
                self.stop(connection);
                return;
            }
            for reading in take(&mut self.reads) {
                let reading = if flags.next().unwrap_or(false) {
                    self.read(connection, reading)
                } else {
                    Some(reading)
                };
                self.reads.extend(reading);
            }
            for writing in take(&mut self.writes) {
                let writing = if flags.next().unwrap_or(false) {
                    write(writing)
                } else {
                    Some(writing)
                };
                self.writes.extend(writing);
            }
            if let Some(pasting) = self.pasting.take() {
                self.pasting = if flags.next().unwrap_or(false) {
                    self.read_paste(pasting)
                } else {
                    Some(pasting)
                };
            }
            if let Some(taking) = self.taking.take() {
                self.taking = if flags.next().unwrap_or(false) {
                    self.read_picture(taking)
                } else {
                    Some(taking)
                };
            }
        }
    }

    /// The longest the poll may wait: until the copy is judged or the paste or the picture is late.
    fn wait(&self) -> Option<Duration> {
        let judged = self.judged.as_ref().map(|judged| judged.since + COPIED_IN);
        let late = self.pasting.as_ref().map(|pasting| pasting.until);
        let picture = self.taking.as_ref().map(|taking| taking.until);
        let until = judged.into_iter().chain(late).chain(picture).min()?;
        Some(until.saturating_duration_since(Instant::now()))
    }

    /// The seat a copy or a paste is of: the one last used, else the first.
    fn used(&self) -> Option<&Seat> {
        (self.seats.iter())
            .find(|seat| Some(seat.name) == self.used)
            .or(self.seats.first())
    }

    /// Gives a text to the system as the clipboard's, by the newest serial of the person's act. A
    /// source of the same serial goes first: while it lives, GNOME 47 to 50.2 drops the second
    /// request without a word.
    fn copy(&mut self, window: WindowId, text: String, handle: &QueueHandle<Worker>) {
        let used = self.used();
        let given = used.and_then(|seat| {
            let serial = seat.serial?;
            Some((seat.name, serial, seat.focused, seat.device.clone()))
        });
        let Some((seat, serial, focused, device)) = given else {
            tracing::info!("a copy refused: the person has done nothing in a window yet");
            send(&self.proxy, window, Signal::NotCopied);
            return;
        };
        self.drop_sources(|source| source.seat == seat && source.serial == serial);
        let source = self.manager.create_data_source(handle, ());
        for kind in TEXTS {
            source.offer(kind.to_string());
        }
        device.set_selection(Some(&source), serial);
        self.judged = Some(Judged {
            source: source.clone(),
            window,
            seat,
            since: Instant::now(),
            seen: if focused {
                Vec::new()
            } else {
                vec![Seen::Left]
            },
        });
        self.sources.push(Source {
            source,
            text: text.into(),
            seat,
            serial,
        });
    }

    /// Asks for the token that brings `window` to the front, for the act in the window `from`; it
    /// comes to the dispatch of `XdgActivationTokenV1`.
    fn front(
        &self,
        connection: &Connection,
        (from, window): (WindowId, WindowId),
        handle: &QueueHandle<Worker>,
    ) {
        let activation = (self.activation.as_ref()).and_then(|state| state.bound_global().ok());
        let Some(activation) = activation else {
            tracing::info!("the compositor activates no window");
            return;
        };
        let token = activation.get_activation_token(handle, window);
        let used = (self.seats.iter()).find(|seat| Some(seat.name) == self.used);
        if let Some((seat, serial)) = used.and_then(|seat| Some((seat, seat.serial?))) {
            token.set_serial(serial, &seat.seat);
        }
        // Held through the request, as in `activate`.
        let surfaces = locked(&self.surfaces);
        let bound = (surfaces.iter())
            .flat_map(|surfaces| surfaces.values())
            .find(|bound| bound.window == from);
        let surface = bound.map(|bound| WlSurface::from_id(connection, bound.surface.clone()));
        if let Some(Ok(surface)) = surface {
            token.set_surface(&surface);
        }
        token.commit();
        flush(connection);
    }

    /// Brings a window that is there to the front by `token`.
    fn activate(&self, connection: &Connection, window: WindowId, token: String) {
        let Some(activation) = &self.activation else {
            tracing::info!("the compositor activates no window");
            return;
        };
        // Held through the request: a window is not destroyed before `unbind` has the map.
        let surfaces = locked(&self.surfaces);
        let bound = (surfaces.iter())
            .flat_map(|surfaces| surfaces.values())
            .find(|bound| bound.window == window);
        let surface = bound.map(|bound| WlSurface::from_id(connection, bound.surface.clone()));
        if let Some(Ok(surface)) = surface {
            activation.activate::<Worker>(&surface, token);
            flush(connection);
        }
    }

    /// Destroys the sources that `gone` names.
    fn drop_sources(&mut self, gone: impl Fn(&Source) -> bool) {
        self.sources.retain(|source| {
            let gone = gone(source);
            if gone {
                source.source.destroy();
            }
            !gone
        });
    }

    /// Notes what the system told for the newest copy.
    fn saw(&mut self, seen: Seen, of: impl Fn(&Judged) -> bool) {
        if let Some(judged) = self.judged.as_mut().filter(|judged| of(judged)) {
            judged.seen.push(seen);
        }
    }

    /// Tells the person of the newest copy, once it is known that the system did not take it. Its
    /// source stays: if the system took it without telling, the clipboard keeps the text.
    fn judge(&mut self) {
        let Some(judged) = &self.judged else {
            return;
        };
        match became(&judged.seen, judged.since.elapsed() >= COPIED_IN) {
            None => return,
            Some(Became::NotCopied) => {
                tracing::info!(seen = ?judged.seen, "a copy refused by the system");
                send(&self.proxy, judged.window, Signal::NotCopied);
            }
            Some(Became::Copied | Became::Unknown) => {}
        }
        self.judged = None;
    }

    /// Begins to read the clipboard's text for a field; a newer paste drops the older. Nothing on
    /// the clipboard, or no text: nothing happens, but a picture is told where it is asked for.
    fn paste(
        &mut self,
        connection: &Connection,
        window: WindowId,
        (field, picture): (Option<WidgetId>, bool),
    ) {
        self.pasting = None;
        let Some(offer) = self.used().and_then(|seat| seat.selection.clone()) else {
            return;
        };
        let offered = offer_state(&offer, |state| {
            (holds(&state.types), text_type(&state.types))
        });
        let Some((holds, kind)) = offered else {
            return;
        };
        if picture && takes(holds, Asker::Key) == Takes::Picture {
            send(&self.proxy, window, Signal::PastePicture);
        }
        let (Some(kind), Some(widget)) = (kind, field) else {
            return;
        };
        let (pipe, write) = match std::io::pipe() {
            Ok(pipe) => pipe,
            Err(error) => {
                tracing::warn!(%error, "a paste abandoned: no pipe");
                send(&self.proxy, window, Signal::NotPasted);
                return;
            }
        };
        offer.receive(kind.to_string(), write.as_fd());
        flush(connection);
        // As a drop's: the read end reaches its end once the source closes its own.
        drop(write);
        self.pasting = Some(Pasting {
            pipe,
            bytes: Vec::new(),
            window,
            widget,
            until: Instant::now() + PASTED_IN,
        });
    }

    /// Begins to read the clipboard's picture for the report; not while one is on its way.
    fn take(&mut self, connection: &Connection, sends: u64) {
        if self.taking.is_some() {
            return;
        }
        let offer = self.used().and_then(|seat| seat.selection.clone());
        // Only the picture's type is asked for: a text beside it does not matter to the button.
        let taken = offer.and_then(|offer| {
            let kind = offer_state(&offer, |state| {
                let picture = takes(holds(&state.types), Asker::Button) == Takes::Picture;
                picture_type(&state.types).filter(|_| picture)
            });
            Some((offer, kind.flatten()?))
        });
        let Some((offer, kind)) = taken else {
            self.came(sends, Err(NoPicture::None));
            return;
        };
        let (pipe, write) = match std::io::pipe() {
            Ok(pipe) => pipe,
            Err(error) => {
                tracing::warn!(%error, "a picture abandoned: no pipe");
                self.came(sends, Err(NoPicture::Unread));
                return;
            }
        };
        offer.receive(kind.to_string(), write.as_fd());
        flush(connection);
        // As a drop's.
        drop(write);
        self.taking = Some(Taking {
            pipe,
            bytes: Vec::new(),
            sends,
            until: Instant::now() + PICTURE_IN,
        });
    }

    /// Tells what came of a picture asked at the count `sends`; the driver finds a window for it:
    /// this one is nobody's.
    fn came(&self, sends: u64, came: Result<Vec<u8>, NoPicture>) {
        send(&self.proxy, WindowId::next(), Signal::Picture(sends, came));
    }

    /// One `read` of the picture's ready pipe; `None` once it is told. It stops past the bound of a
    /// picture, which the session then refuses by the bytes it has.
    fn read_picture(&self, mut taking: Taking) -> Option<Taking> {
        let mut chunk = [0_u8; CHUNK];
        let came = match taking.pipe.read(&mut chunk) {
            Ok(0) if taking.bytes.is_empty() => Err(NoPicture::Unread),
            Ok(0) => Ok(taking.bytes),
            Ok(count) => {
                taking.bytes.extend(chunk.iter().take(count));
                if taking.bytes.len() <= limits::PICTURE {
                    return Some(taking);
                }
                Ok(taking.bytes)
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => return Some(taking),
            Err(error) => {
                tracing::warn!(%error, "a picture abandoned: its pipe failed");
                Err(NoPicture::Unread)
            }
        };
        self.came(taking.sends, came);
        None
    }

    /// Gives up a paste whose text did not come in time, and a picture that did not.
    fn late(&mut self) {
        let late = |taking: &mut Taking| taking.until <= Instant::now();
        if let Some(taking) = self.taking.take_if(late) {
            tracing::warn!("a picture abandoned: it did not come in time");
            self.came(taking.sends, Err(NoPicture::Unread));
        }
        let late = |pasting: &mut Pasting| pasting.until <= Instant::now();
        if let Some(pasting) = self.pasting.take_if(late) {
            tracing::warn!("a paste abandoned: its text did not come in time");
            send(&self.proxy, pasting.window, Signal::NotPasted);
        }
    }

    /// One `read` of a paste's ready pipe; `None` once its text is given or it failed.
    fn read_paste(&self, mut pasting: Pasting) -> Option<Pasting> {
        let mut chunk = [0_u8; CHUNK];
        let failure = match pasting.pipe.read(&mut chunk) {
            // No text is no failure: nothing changes.
            Ok(0) if pasting.bytes.is_empty() => return None,
            Ok(0) => match String::from_utf8(pasting.bytes) {
                Ok(text) => {
                    let signal = Signal::Pasted(pasting.widget, text);
                    send(&self.proxy, pasting.window, signal);
                    return None;
                }
                Err(_) => "not UTF-8",
            },
            Ok(count) => {
                pasting.bytes.extend(chunk.iter().take(count));
                if pasting.bytes.len() <= LIMIT {
                    return Some(pasting);
                }
                "over 1 MiB"
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => return Some(pasting),
            Err(_) => "its pipe failed",
        };
        tracing::warn!(failure, "a paste abandoned");
        send(&self.proxy, pasting.window, Signal::NotPasted);
        None
    }

    /// One `read` of a ready drop pipe; `None` once the drop is done or abandoned.
    fn read(&self, connection: &Connection, mut reading: Reading) -> Option<Reading> {
        let mut chunk = [0_u8; CHUNK];
        match reading.pipe.read(&mut chunk) {
            Ok(0) => {
                self.finish(connection, reading);
                None
            }
            Ok(count) => {
                reading.bytes.extend(chunk.iter().take(count));
                if reading.bytes.len() > LIMIT {
                    tracing::warn!(window = ?reading.window, "a drop abandoned: its list is over 1 MiB");
                    abandon(connection, &reading.offer);
                    send(&self.proxy, reading.window, Signal::NotDropped);
                    None
                } else {
                    Some(reading)
                }
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => Some(reading),
            Err(error) => {
                tracing::warn!(window = ?reading.window, %error, "a drop abandoned: its pipe failed");
                abandon(connection, &reading.offer);
                send(&self.proxy, reading.window, Signal::NotDropped);
                None
            }
        }
    }

    /// A drop read to its end: `finish` (version 3), `destroy`, and the paths to the window.
    fn finish(&self, connection: &Connection, reading: Reading) {
        let finished = reading.offer.version() >= 3;
        if finished {
            reading.offer.finish();
        }
        reading.offer.destroy();
        flush(connection);
        if reading.kind == FILE_TRANSFER {
            tracing::info!(
                window = ?reading.window,
                finish = finished,
                "a drop through the file transfer portal"
            );
            let place = (reading.window, reading.at);
            retrieve(self.proxy.clone(), place, &reading.bytes);
            return;
        }
        let (paths, ignored) = uri_list_paths(&reading.bytes);
        let paths: Vec<PathBuf> = paths
            .into_iter()
            .map(|path| PathBuf::from(OsString::from_vec(path)))
            .collect();
        tracing::info!(
            window = ?reading.window,
            action = if finished { "copy" } else { "copy (version below 3)" },
            finish = finished,
            paths = paths.len(),
            ignored = ignored.len(),
            "a drop"
        );
        for (_, line) in &ignored {
            tracing::info!(line = %line, "a dropped line ignored: not a local file");
        }
        if !paths.is_empty() || !ignored.is_empty() {
            let lost = ignored.iter().map(|(at, line)| (*at, uri_name(line)));
            let came = Came {
                paths,
                lost: lost.collect(),
                at: Some(reading.at.into()),
                ..Came::new(Vec::new(), OpenFrom::Drop)
            };
            send(&self.proxy, reading.window, Signal::Paths(came));
        }
    }

    fn add_seat(
        &mut self,
        registry: &WlRegistry,
        (name, version): (u32, u32),
        handle: &QueueHandle<Worker>,
    ) {
        let seat: WlSeat = registry.bind(name, version.min(SEAT_VERSION), handle, name);
        let device = self.manager.get_data_device(&seat, handle, ());
        self.seats.push(Seat {
            name,
            seat,
            device,
            drag: None,
            selection: None,
            keyboard: None,
            pointer: None,
            serial: None,
            focused: false,
            keymap: None,
            group: 0,
        });
    }

    fn remove_seat(&mut self, name: u32) {
        let (gone, kept): (Vec<Seat>, Vec<Seat>) = take(&mut self.seats)
            .into_iter()
            .partition(|seat| seat.name == name);
        self.seats = kept;
        if gone.is_empty() {
            return;
        }
        for seat in gone {
            release(seat);
        }
        self.saw(Seen::Left, |judged| judged.seat == name);
        self.drop_sources(|source| source.seat == name);
    }

    /// The seat's keyboard and pointer taken once it names them, and given back when they go: a
    /// seat that never had one answers the request with a protocol error (`wl_seat.get_keyboard`,
    /// <https://wayland.app/protocols/wayland#wl_seat>).
    fn capabilities(&mut self, name: u32, has: Capability, handle: &QueueHandle<Worker>) {
        let Some(seat) = self.seats.iter_mut().find(|seat| seat.name == name) else {
            return;
        };
        if !has.contains(Capability::Pointer) {
            seat.pointer.take().iter().for_each(release_pointer);
        } else if seat.pointer.is_none() {
            seat.pointer = Some(seat.seat.get_pointer(handle, name));
        }
        if !has.contains(Capability::Keyboard) {
            seat.keyboard.take().iter().for_each(release_keyboard);
            seat.focused = false;
            self.saw(Seen::Left, |judged| judged.seat == name);
        } else if seat.keyboard.is_none() {
            seat.keyboard = Some(seat.seat.get_keyboard(handle, name));
        }
    }

    /// The person acted on the seat; `focused`: the keyboard came to View, or went.
    fn acted(&mut self, name: u32, serial: Option<u32>, focused: Option<bool>) {
        if let Some(seat) = self.seats.iter_mut().find(|seat| seat.name == name) {
            seat.serial = serial.or(seat.serial);
            seat.focused = focused.unwrap_or(seat.focused);
        }
        if serial.is_some() {
            self.used = Some(name);
        }
        if focused == Some(false) {
            self.saw(Seen::Left, |judged| judged.seat == name);
        }
    }

    /// The keyboard of the seat has another keymap or another layout of it: told if the seat is the
    /// one in use. Without a keymap that is read it is the US layout.
    fn layout(&self, name: u32) {
        let Some(seat) = self.seats.iter().find(|seat| seat.name == name) else {
            return;
        };
        let in_use = seat.focused || self.used.is_none_or(|used| used == name);
        if in_use {
            let keymap = seat.keymap.as_ref();
            let layout = keymap.map_or_else(Layout::default, |keymap| keymap.layout(seat.group));
            // The driver finds a window for it: this one is nobody's.
            let window = WindowId::next();
            send(&self.proxy, window, Signal::Layout(Some(Box::new(layout))));
        }
    }

    /// What the clipboard holds now. A newer text stands there, so the older copies' sources go:
    /// one whose request the compositor dropped gets no end event.
    fn selected(&mut self, device: &WlDataDevice, offer: Option<WlDataOffer>) {
        let Some(seat) = self.seat(device) else {
            if let Some(offer) = offer {
                offer.destroy();
            }
            return;
        };
        let name = seat.name;
        let holds = offer.is_some();
        if let Some(previous) = std::mem::replace(&mut seat.selection, offer) {
            previous.destroy();
        }
        if holds {
            self.saw(Seen::Selection, |judged| judged.seat == name);
        }
        let newest = self.sources.last().map(|newest| newest.source.clone());
        self.drop_sources(|source| source.seat == name && Some(&source.source) != newest.as_ref());
    }

    /// At the stop pipe's end: every offer destroyed (no `finish`), the copies' sources, the data
    /// devices, keyboards and pointers released; what is being read or written is dropped.
    fn stop(&mut self, connection: &Connection) {
        self.judged = None;
        self.pasting = None;
        self.taking = None;
        self.writes.clear();
        self.drop_sources(|_| true);
        for seat in take(&mut self.seats) {
            release(seat);
        }
        for reading in take(&mut self.reads) {
            reading.offer.destroy();
        }
        flush(connection);
    }

    fn seat(&mut self, device: &WlDataDevice) -> Option<&mut Seat> {
        self.seats.iter_mut().find(|seat| seat.device == *device)
    }

    fn window_of(&self, surface: &WlSurface) -> Option<WindowId> {
        locked(&self.surfaces)
            .and_then(|surfaces| Some(surfaces.get(&surface.id().protocol_id())?.window))
    }

    /// A drag enters a surface: the offer is taken only over a bound surface, with a type of
    /// [`taken_type`] offered and, from version 3, copy among the source's actions.
    fn enter(
        &mut self,
        device: &WlDataDevice,
        serial: u32,
        (surface, at): (&WlSurface, (f64, f64)),
        offer: Option<WlDataOffer>,
    ) {
        let window = self.window_of(surface);
        let sandboxed = self.sandboxed;
        let Some(seat) = self.seat(device) else {
            if let Some(offer) = offer {
                offer.destroy();
            }
            return;
        };
        if let Some(previous) = seat.drag.take() {
            previous.destroy();
        }
        let Some(offer) = offer else {
            return;
        };
        let actions = offer.version() >= 3;
        let taken = offer_state(&offer, |state| {
            let kind = taken_type(&state.types, sandboxed)
                .filter(|_| window.is_some())
                .filter(|_| !actions || state.source.contains(DndAction::Copy));
            state.kind = kind;
            state.at = at;
            state.window = window.filter(|_| kind.is_some());
            kind
        })
        .flatten();
        if let Some(kind) = taken {
            offer.accept(serial, Some(kind.to_string()));
            if actions {
                offer.set_actions(DndAction::Copy, DndAction::Copy);
            }
        } else {
            offer.accept(serial, None);
        }
        seat.drag = Some(offer);
    }

    /// A drop: read when accepted and, from version 3, copy was the action received.
    fn drop_offer(&mut self, connection: &Connection, device: &WlDataDevice) {
        let Some(offer) = self.seat(device).and_then(|seat| seat.drag.take()) else {
            return;
        };
        let actions = offer.version() >= 3;
        let taken = offer_state(&offer, |state| {
            state
                .window
                .zip(state.kind)
                .map(|(window, kind)| (window, kind, state.at))
                .filter(|_| !actions || state.action == DndAction::Copy)
        })
        .flatten();
        let Some((window, kind, at)) = taken else {
            tracing::info!("a drop refused: not a file list taken by copy");
            offer.destroy();
            return;
        };
        let (pipe, write) = match std::io::pipe() {
            Ok(pipe) => pipe,
            Err(error) => {
                tracing::warn!(%error, "a drop abandoned: no pipe");
                offer.destroy();
                send(&self.proxy, window, Signal::NotDropped);
                return;
            }
        };
        offer.receive(kind.to_string(), write.as_fd());
        flush(connection);
        // The request holds its own copy of the descriptor: once the source closes its end,
        // the read end reaches its end.
        drop(write);
        self.reads.push(Reading {
            offer,
            pipe,
            bytes: Vec::new(),
            window,
            at,
            kind,
        });
    }
}

/// Empties the stop pipe of the bytes that say "look into the channel", as far as one `read` goes;
/// `true` at its end.
fn ended(mut stop: &PipeReader) -> bool {
    let mut bytes = [0_u8; 64];
    match stop.read(&mut bytes) {
        Ok(count) => count == 0,
        Err(error) => error.kind() != ErrorKind::Interrupted,
    }
}

/// One `write` to a ready reader of a copied text; `None` once it has all of it or has gone.
fn write(mut writing: Writing) -> Option<Writing> {
    let left = writing.text.as_bytes().get(writing.written..)?;
    match writing.file.write(left.get(..PIECE).unwrap_or(left)) {
        Ok(0) => None,
        Ok(count) => {
            writing.written += count;
            (writing.written < writing.text.len()).then_some(writing)
        }
        Err(error) if matches!(error.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock) => {
            Some(writing)
        }
        Err(error) => {
            tracing::debug!(%error, "a reader of the copied text has gone");
            None
        }
    }
}

/// The type a paste takes from an offer of `types`: the best of [`TEXTS`] offered.
fn text_type(types: &[String]) -> Option<&'static str> {
    (TEXTS.into_iter()).find(|kind| types.iter().any(|offered| offered == kind))
}

/// The type a picture is taken by from an offer of `types`: the best of [`PICTURES`] offered.
fn picture_type(types: &[String]) -> Option<&'static str> {
    (PICTURES.into_iter()).find(|kind| types.iter().any(|offered| offered == kind))
}

/// What an offer of `types` holds for a paste in the Report window. Never a file: a file list and a
/// web address have one type, `text/uri-list`.
fn holds(types: &[String]) -> Holds {
    Holds {
        text: text_type(types).is_some(),
        picture: picture_type(types).is_some(),
        file: false,
    }
}

/// The type taken from an offer of `types`: in a sandbox the file transfer portal's key first,
/// then a file list; outside a sandbox only a file list.
fn taken_type(types: &[String], sandboxed: bool) -> Option<&'static str> {
    let offered = |kind: &str| types.iter().any(|offered| offered == kind);
    if sandboxed && offered(FILE_TRANSFER) {
        Some(FILE_TRANSFER)
    } else if offered(URI_LIST) {
        Some(URI_LIST)
    } else {
        None
    }
}

/// Asks the file transfer portal for the files of the dropped `key` on a thread of its own, so a
/// slow portal never holds the worker, and sends them to `window`.
fn retrieve(proxy: EventLoopProxy, (window, at): (WindowId, (f64, f64)), key: &[u8]) {
    // The data is the key as text; a terminating NUL or line end is not part
    // of it.
    let key = match std::str::from_utf8(key) {
        Ok(key) => key.trim_end_matches(['\0', '\n', '\r']).to_string(),
        Err(_) => {
            tracing::warn!(
                ?window,
                "a drop abandoned: the file transfer key is not text"
            );
            send(&proxy, window, Signal::NotDropped);
            return;
        }
    };
    let told = proxy.clone();
    let spawned = std::thread::Builder::new()
        .name("file transfer".to_string())
        .spawn(move || match retrieve_files(&key) {
            Ok(files) => {
                tracing::info!(?window, paths = files.len(), "a drop: the portal's files");
                if !files.is_empty() {
                    let paths = files.into_iter().map(PathBuf::from).collect();
                    let mut came = Came::new(paths, OpenFrom::Drop);
                    came.at = Some(at.into());
                    send(&proxy, window, Signal::Paths(came));
                }
            }
            Err(error) => {
                tracing::warn!(?window, %error, "a drop abandoned: the file transfer portal failed");
                send(&proxy, window, Signal::NotDropped);
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(?window, %error, "a drop abandoned: no thread for the portal");
        send(&told, window, Signal::NotDropped);
    }
}

/// `org.freedesktop.portal.FileTransfer.RetrieveFiles(key, {})` on the session bus: the paths
/// the document portal exported for View.
fn retrieve_files(key: &str) -> zbus::Result<Vec<String>> {
    let connection = zbus::blocking::connection::Builder::session()?
        .method_timeout(PORTAL_TIMEOUT)
        .build()?;
    let options: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
    let reply = connection.call_method(
        Some("org.freedesktop.portal.Documents"),
        "/org/freedesktop/portal/documents",
        Some("org.freedesktop.portal.FileTransfer"),
        "RetrieveFiles",
        &(key, options),
    )?;
    reply.body().deserialize()
}

fn release(seat: Seat) {
    for offer in seat.drag.iter().chain(&seat.selection) {
        offer.destroy();
    }
    seat.keyboard.iter().for_each(release_keyboard);
    seat.pointer.iter().for_each(release_pointer);
    if seat.device.version() >= 2 {
        seat.device.release();
    }
    if seat.seat.version() >= 5 {
        seat.seat.release();
    }
}

fn release_keyboard(keyboard: &WlKeyboard) {
    if keyboard.version() >= 3 {
        keyboard.release();
    }
}

fn release_pointer(pointer: &WlPointer) {
    if pointer.version() >= 3 {
        pointer.release();
    }
}

/// An offer given up while being read: destroyed without `finish`.
fn abandon(connection: &Connection, offer: &WlDataOffer) {
    offer.destroy();
    flush(connection);
}

fn flush(connection: &Connection) {
    if let Err(error) = connection.flush()
        && !would_block(&error)
    {
        tracing::warn!(%error, "the drop worker's flush failed");
    }
}

/// The token asked for the window has come (`Worker::front`).
impl Dispatch<XdgActivationTokenV1, WindowId> for Worker {
    fn event(
        worker: &mut Worker,
        asked: &XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        &window: &WindowId,
        connection: &Connection,
        _: &QueueHandle<Worker>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token } = event {
            asked.destroy();
            worker.activate(connection, window, token);
        }
    }
}

/// It has no events.
impl Dispatch<XdgActivationV1, GlobalData> for Worker {
    fn event(
        _: &mut Worker,
        _: &XdgActivationV1,
        _: xdg_activation_v1::Event,
        _: &GlobalData,
        _: &Connection,
        _: &QueueHandle<Worker>,
    ) {
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Worker {
    fn event(
        worker: &mut Worker,
        registry: &WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        handle: &QueueHandle<Worker>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == WlSeat::interface().name => {
                worker.add_seat(registry, (name, version), handle);
                tracing::info!(seat = name, "drops on Wayland: a seat added");
            }
            wl_registry::Event::GlobalRemove { name } => worker.remove_seat(name),
            _ => {}
        }
    }
}

impl Dispatch<WlSeat, u32> for Worker {
    fn event(
        worker: &mut Worker,
        _: &WlSeat,
        event: wl_seat::Event,
        name: &u32,
        _: &Connection,
        handle: &QueueHandle<Worker>,
    ) {
        if let wl_seat::Event::Capabilities { capabilities } = event {
            let has = match capabilities {
                WEnum::Value(has) => has,
                WEnum::Unknown(bits) => Capability::from_bits_truncate(bits),
            };
            worker.capabilities(*name, has, handle);
        }
    }
}

impl Dispatch<WlKeyboard, u32> for Worker {
    fn event(
        worker: &mut Worker,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        name: &u32,
        _: &Connection,
        _: &QueueHandle<Worker>,
    ) {
        match event {
            wl_keyboard::Event::Enter { serial, .. } => {
                worker.acted(*name, Some(serial), Some(true));
            }
            wl_keyboard::Event::Leave { .. } => worker.acted(*name, None, Some(false)),
            wl_keyboard::Event::Key { serial, .. } => worker.acted(*name, Some(serial), None),
            wl_keyboard::Event::Keymap { format, fd, size } => {
                let read = match format {
                    WEnum::Value(KeymapFormat::XkbV1) => Keymap::of_file(fd, size),
                    other => Err(format!("a keymap of the format {other:?}")),
                };
                if let Err(why) = &read {
                    tracing::warn!(why, "the keyboard layout is the US one");
                }
                if let Some(seat) = worker.seats.iter_mut().find(|seat| seat.name == *name) {
                    (seat.keymap, seat.group) = (read.ok(), 0);
                }
                worker.layout(*name);
            }
            // After every `enter` too.
            wl_keyboard::Event::Modifiers { group, .. } => {
                if let Some(seat) = worker.seats.iter_mut().find(|seat| seat.name == *name) {
                    seat.group = group;
                }
                worker.layout(*name);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlPointer, u32> for Worker {
    fn event(
        worker: &mut Worker,
        _: &WlPointer,
        event: wl_pointer::Event,
        name: &u32,
        _: &Connection,
        _: &QueueHandle<Worker>,
    ) {
        if let wl_pointer::Event::Button { serial, .. } = event {
            worker.acted(*name, Some(serial), None);
        }
    }
}

impl Dispatch<WlDataSource, ()> for Worker {
    fn event(
        worker: &mut Worker,
        source: &WlDataSource,
        event: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Worker>,
    ) {
        match event {
            // Every type offered is the same text.
            wl_data_source::Event::Send { fd, .. } => {
                let given = worker.sources.iter().find(|given| given.source == *source);
                if let Some(given) = given {
                    worker.writes.push(Writing {
                        file: File::from(fd),
                        text: Arc::clone(&given.text),
                        written: 0,
                    });
                }
                worker.saw(Seen::Send, |judged| judged.source == *source);
            }
            wl_data_source::Event::Cancelled => {
                worker.drop_sources(|given| given.source == *source);
                worker.saw(Seen::End, |judged| judged.source == *source);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataDeviceManager, ()> for Worker {
    fn event(
        _: &mut Worker,
        _: &WlDataDeviceManager,
        _: <WlDataDeviceManager as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Worker>,
    ) {
    }
}

impl Dispatch<WlDataDevice, ()> for Worker {
    fn event(
        worker: &mut Worker,
        device: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        connection: &Connection,
        _: &QueueHandle<Worker>,
    ) {
        match event {
            wl_data_device::Event::Enter {
                serial,
                surface,
                x,
                y,
                id,
            } => worker.enter(device, serial, (&surface, (x, y)), id),
            wl_data_device::Event::Motion { x, y, .. } => {
                if let Some(offer) = worker.seat(device).and_then(|seat| seat.drag.as_ref()) {
                    offer_state(offer, |state| state.at = (x, y));
                }
            }
            wl_data_device::Event::Leave => {
                // Never a dropped offer: `drop` took it.
                if let Some(offer) = worker.seat(device).and_then(|seat| seat.drag.take()) {
                    offer.destroy();
                }
            }
            wl_data_device::Event::Drop => worker.drop_offer(connection, device),
            wl_data_device::Event::Selection { id } => worker.selected(device, id),
            _ => {}
        }
    }

    // `data_offer` (opcode 0) creates the offer.
    event_created_child!(Worker, WlDataDevice, [
        0 => (WlDataOffer, OfferData::default())
    ]);
}

impl Dispatch<WlDataOffer, OfferData> for Worker {
    fn event(
        _: &mut Worker,
        _: &WlDataOffer,
        event: wl_data_offer::Event,
        data: &OfferData,
        _: &Connection,
        _: &QueueHandle<Worker>,
    ) {
        data.with(|offer| match event {
            wl_data_offer::Event::Offer { mime_type } => offer.types.push(mime_type),
            wl_data_offer::Event::SourceActions {
                source_actions: WEnum::Value(actions),
            } => offer.source = actions,
            wl_data_offer::Event::Action {
                dnd_action: WEnum::Value(action),
            } => offer.action = action,
            _ => {}
        });
    }
}

/// The outputs `surface`, the `wl_surface` of a living window, is on, in the order it came to them,
/// as winit's toolkit keeps them in the surface's data: nothing is asked of the
/// compositor. View binds no `wl_output` of its own: the compositor would name that one too in
/// `wl_surface.enter`, and once released it comes to the surface as a null object. None where the
/// surface has no such data.
fn surface_outputs(
    display: NonNull<c_void>,
    surface: NonNull<c_void>,
) -> impl Iterator<Item = WlOutput> {
    // SAFETY: the display is winit's, alive while its event loop runs, on whose thread this is
    // called; the guest backend is dropped before this returns, and the outputs are winit's own.
    let backend = unsafe { Backend::from_foreign_display(display.as_ptr().cast()) };
    let connection = Connection::from_backend(backend);
    // SAFETY: the pointer is the `wl_surface` winit gave for a window alive during this call.
    let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.as_ptr().cast()) };
    let surface = id.and_then(|id| WlSurface::from_id(&connection, id)).ok();
    let outputs = (surface.as_ref())
        .and_then(|surface| surface.data::<SurfaceData>())
        .map(SurfaceData::outputs);
    outputs.into_iter().flatten()
}

/// The outputs of [`surface_outputs`] for the choice of the window's display.
pub(crate) fn entered(display: NonNull<c_void>, surface: NonNull<c_void>) -> Vec<Entered> {
    surface_outputs(display, surface)
        .map(|output| Entered {
            id: (output.data::<OutputData>()).map(|data| data.with_output_info(|info| info.id)),
            alive: output.is_alive(),
        })
        .collect()
}

/// What the output `id` of [`surface_outputs`] says of itself; none where the surface is not on it.
pub(crate) fn output(
    display: NonNull<c_void>,
    surface: NonNull<c_void>,
    id: u32,
) -> Option<Output> {
    surface_outputs(display, surface).find_map(|output| {
        output.data::<OutputData>()?.with_output_info(|info| {
            (info.id == id).then(|| Output {
                connector: info.name.clone().unwrap_or_default(),
                make: info.make.clone(),
                model: info.model.clone(),
                millimeters: info.physical_size.into(),
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The file transfer portal's key is taken only in a sandbox, and first there; a file list
    /// otherwise.
    #[test]
    fn the_portal_key_only_in_a_sandbox() {
        let both = [URI_LIST.to_string(), FILE_TRANSFER.to_string()];
        let key = [FILE_TRANSFER.to_string()];
        let list = [URI_LIST.to_string()];
        assert_eq!(taken_type(&both, true), Some(FILE_TRANSFER));
        assert_eq!(taken_type(&both, false), Some(URI_LIST));
        assert_eq!(taken_type(&key, false), None);
        assert_eq!(taken_type(&list, true), Some(URI_LIST));
    }

    /// What the types of an offer hold for a paste in the Report window: a list of web addresses
    /// beside a text loses no text, and alone it is no file.
    #[test]
    fn what_an_offer_holds() {
        for (types, text, picture) in [
            (&[URI_LIST, "text/plain;charset=utf-8"][..], true, false),
            (&["text/html", "image/jpeg", "image/png"], false, true),
            (&["image/png", "UTF8_STRING"], true, true),
            (&[URI_LIST], false, false),
            (&["image/bmp"], false, false),
        ] {
            let types: Vec<String> = types.iter().map(|kind| kind.to_string()).collect();
            let wanted = Holds {
                text,
                picture,
                file: false,
            };
            assert_eq!(holds(&types), wanted, "{types:?}");
        }
        let both = PICTURES.map(str::to_string);
        assert_eq!(picture_type(&both), Some("image/png"), "the best first");
    }
}
