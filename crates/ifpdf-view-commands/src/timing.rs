//! The timing log: the session's events in a bounded
//! ring, the actions of each window with their kinds and milestones, the jobs with where their
//! time went, and the log's own cost. It holds no personal data: our own ids and codes,
//! numbers and booleans, a document by its ordinal and its hash's 16 hex digits.
//!
//! Every hook runs on the interface thread; the jobs' instants and counters travel in their
//! results. Lines are formatted only when a log is written.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Barrier, Mutex, OnceLock, PoisonError, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ifpdf_view_document::Tilt;
use ifpdf_view_drawing::{Drawn, ImageFilter, KeptCounts, Region};
use ifpdf_view_extension::Level;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

pub use ifpdf_program::LOG_KEEP;

use super::open_files::{OpenFiles, failed, write_streamed, write_whole};
use super::{AppWindow, Kind, RunContext, Session, WindowId, WindowRequest};
use crate::Error;
use crate::extension::Invocation;
use crate::info::InfoState;
use crate::jobs::{Job, JobError, JobHandle, JobStop, Jobs};
use crate::keys::{Chord, Key, Mods};
use crate::milestones::{Inputs, Rule, Tracker};
use crate::problem::zip::{self, Method, Zip, ZipError};
use crate::registry::{Command, CommandId, MenuId, MenuPlace, NoOutput, NoSettings, Spec};
use crate::split::CallMark;
use crate::view::{Area, DocumentId, DrawState, Orientation};

/// The ring's bounds: events and bytes, each event counted by its size and its heap.
pub const RING_EVENTS: usize = 32_768;
pub const RING_BYTES: usize = 8 << 20;
/// The actions a window's summaries keep.
pub const SUMMARIES: usize = 50;
/// How often a poll line reads the resident memory at most.
const RESIDENT_EVERY: Duration = Duration::from_millis(250);

/// A field's value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Int(i64),
    /// Milliseconds, written with 3 decimals; a non-finite one is left out.
    Ms(f64),
    /// A number written with 3 decimals; a non-finite one is left out.
    Num(f64),
    Bool(bool),
    /// One of our own codes.
    Code(&'static str),
    /// One of our own ids that is not static (a command's).
    Text(String),
    Ints(Vec<i64>),
    /// A list of our own codes.
    Codes(Vec<&'static str>),
    Cells(Vec<(u32, u32)>),

    Json(Json),
    Fields(Vec<(&'static str, Value)>),
}

macro_rules! ints {
    ($($t:ty),*) => {$(
        impl From<$t> for Value {
            fn from(value: $t) -> Value {
                Value::Int(i64::try_from(value).unwrap_or(i64::MAX))
            }
        }
    )*};
}
ints!(u8, u32, u64, usize, i64);

impl From<bool> for Value {
    fn from(value: bool) -> Value {
        Value::Bool(value)
    }
}

impl From<&'static str> for Value {
    fn from(value: &'static str) -> Value {
        Value::Code(value)
    }
}

impl From<Duration> for Value {
    fn from(value: Duration) -> Value {
        Value::Ms(value.as_secs_f64() * 1000.0)
    }
}

impl From<Region> for Value {
    fn from(region: Region) -> Value {
        Value::Ints(vec![
            region.x.into(),
            region.y.into(),
            region.width.into(),
            region.height.into(),
        ])
    }
}

impl From<(u32, u32)> for Value {
    fn from((a, b): (u32, u32)) -> Value {
        Value::Ints(vec![a.into(), b.into()])
    }
}

impl Value {
    /// The heap the value holds.
    fn heap(&self) -> usize {
        match self {
            Value::Text(text) => text.capacity(),
            Value::Ints(ints) => ints.capacity() * size_of::<i64>(),
            Value::Codes(codes) => codes.capacity() * size_of::<&str>(),
            Value::Cells(cells) => cells.capacity() * size_of::<(u32, u32)>(),
            Value::Json(json) => json.to_string().len(),
            Value::Fields(fields) => {
                fields.capacity() * size_of::<(&str, Value)>()
                    + fields.iter().map(|(_, value)| value.heap()).sum::<usize>()
            }
            _ => 0,
        }
    }

    /// Whether the value is written: a non-finite number is left out, never `null`.
    fn written(&self) -> bool {
        match self {
            Value::Ms(value) | Value::Num(value) => value.is_finite(),
            _ => true,
        }
    }

    fn write(&self, out: &mut String) {
        match self {
            Value::Int(value) => {
                let _ = write!(out, "{value}");
            }
            Value::Ms(value) | Value::Num(value) => {
                let _ = write!(out, "{value:.3}");
            }
            Value::Bool(value) => {
                let _ = write!(out, "{value}");
            }
            Value::Code(text) => string(out, text),
            Value::Text(text) => string(out, text),
            Value::Ints(ints) => {
                out.push('[');
                for (index, value) in ints.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    let _ = write!(out, "{value}");
                }
                out.push(']');
            }
            Value::Codes(codes) => {
                out.push('[');
                for (index, code) in codes.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    string(out, code);
                }
                out.push(']');
            }
            Value::Cells(cells) => {
                out.push('[');
                for (index, (column, row)) in cells.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    let _ = write!(out, "[{column},{row}]");
                }
                out.push(']');
            }
            Value::Json(json) => out.push_str(&json.to_string()),
            Value::Fields(fields) => {
                out.push('{');
                let mut first = true;
                for (key, value) in fields.iter().filter(|(_, value)| value.written()) {
                    if !first {
                        out.push(',');
                    }
                    first = false;
                    string(out, key);
                    out.push(':');
                    value.write(out);
                }
                out.push('}');
            }
        }
    }
}

fn string(out: &mut String, text: &str) {
    out.push_str(&serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_string()));
}


#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub t: f64,
    pub name: &'static str,
    pub fields: Vec<(&'static str, Value)>,
}

/// The engine's code in an error of an opening or of a page, which the window does not show. Of
/// any other error nothing: an extension's argument may hold words of a file.
fn cause(error: &Error) -> Option<Value> {
    matches!(error.code, "open.pdf" | "format.pdf" | "draw.page")
        .then(|| error.get("code").map(|code| Value::Text(code.to_string())))
        .flatten()
}

impl Event {
    pub(crate) fn new(name: &'static str) -> Event {
        Event {
            t: 0.0,
            name,
            fields: Vec::new(),
        }
    }

    pub(crate) fn with(mut self, key: &'static str, value: impl Into<Value>) -> Event {
        self.fields.push((key, value.into()));
        self
    }

    pub(crate) fn maybe<V: Into<Value>>(self, key: &'static str, value: Option<V>) -> Event {
        match value {
            Some(value) => self.with(key, value),
            None => self,
        }
    }

    /// A field's value.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.fields.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
    }

    /// An integer field.
    pub fn int(&self, key: &str) -> Option<i64> {
        match self.get(key)? {
            Value::Int(value) => Some(*value),
            _ => None,
        }
    }

    /// A ms or number field.
    pub fn ms(&self, key: &str) -> Option<f64> {
        match self.get(key)? {
            Value::Ms(value) | Value::Num(value) => Some(*value),
            _ => None,
        }
    }

    /// A code or text field.
    pub fn text(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Value::Code(text) => Some(text),
            Value::Text(text) => Some(text),
            _ => None,
        }
    }

    /// Its size and its heap: the ring's count.
    pub fn bytes(&self) -> usize {
        size_of::<Event>()
            + self.fields.capacity() * size_of::<(&str, Value)>()
            + self.fields.iter().map(|(_, v)| v.heap()).sum::<usize>()
    }

    /// Its JSON line, `t` first and `event` second, ended by a line feed.
    pub fn write(&self, out: &mut String) {
        let _ = write!(out, "{{\"t\":{:.3},\"event\":", self.t.max(0.0));
        string(out, self.name);
        for (key, value) in self.fields.iter().filter(|(_, value)| value.written()) {
            out.push(',');
            string(out, key);
            out.push(':');
            value.write(out);
        }
        out.push_str("}\n");
    }
}

/// The ring: the newest events within its bounds, the dropped ones counted.
struct Ring {
    /// Each event with its count, taken once at its push.
    events: VecDeque<(Arc<Event>, usize)>,
    bytes: usize,
    lost: u64,
    /// Every event pushed, counted: the number of the next.
    pushed: u64,
    max_events: usize,
    max_bytes: usize,
}

impl Ring {
    fn push(&mut self, event: Arc<Event>) {
        self.pushed += 1;
        let bytes = event.bytes();
        self.bytes += bytes;
        self.events.push_back((event, bytes));
        while self.events.len() > self.max_events || self.bytes > self.max_bytes {
            let Some((_, old)) = self.events.pop_front() else {
                break;
            };
            self.bytes = self.bytes.saturating_sub(old);
            self.lost += 1;
        }
    }
}

/// An action's line in the drawer: its command, place and times.
#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub a: u64,
    /// The command's id; `None` for an area action.
    pub command: Option<String>,
    pub kind: &'static str,
    /// The zoom in percent and the page after the command.
    pub zoom: f64,
    pub page: usize,
    pub first: Option<f64>,
    pub screen: Option<f64>,
    pub sharp: Option<f64>,
    pub shown: Option<f64>,
    /// The engine calls ended so far: counted at each call's end, as `engine_ms`,
    /// and set again at the action's end.
    pub calls: u64,
    /// The engine time of those calls, ms, unrounded.
    pub engine_ms: f64,
    /// The split rule's choice at the action's last need of each pass kind, the quick pass's
    /// then the full one's: `None` no need of that kind; `Some(None)` unprobed under Auto.
    pub marks: [Option<Option<CallMark>>; 2],
    /// `None` while open; else the outcome of its `action.end`.
    pub outcome: Option<&'static str>,
}

/// The view's state an action's kind is read from.
#[derive(Clone, Debug, PartialEq)]
struct State {
    document: Option<DocumentId>,
    /// Behind another tab of its window.
    hidden: bool,
    opening: u64,
    page: usize,
    ppi: u32,
    picture: u64,
    composite: u64,
    orientation: Orientation,
    tilt: Tilt,
    /// The window's smoothing ceiling.
    smoothing: u8,
    /// The smoothing setting's own ceiling, whatever the window's tool goes by.
    set: u8,
    /// The filter of the window's images.
    images: ImageFilter,
    /// The window's Piece Size redraws.
    redraws: u64,
    origin: [f64; 2],
    scale: f64,
    area: Area,
}

/// A window's open action.
struct Action {
    a: u64,
    start: Instant,
    tracker: Option<Tracker>,
    written: [bool; 4],
    calls: u64,
    engine_ms: f64,
    /// The ring's calls and their engine time, apart from the screen's.
    around_calls: u64,
    around_ms: f64,
    megapixels: f64,
    composites: u64,
    frames: u64,
    log: Duration,
    log_max: Duration,
    share: Duration,
    /// When `first`, `screen` and `sharp` were met, and whether a frame showed each.
    met: [Option<Instant>; 3],
    shown: [bool; 3],
}

impl Action {
    fn new(a: u64, start: Instant, tracker: Option<Tracker>) -> Action {
        Action {
            a,
            start,
            tracker,
            written: [false; 4],
            calls: 0,
            engine_ms: 0.0,
            around_calls: 0,
            around_ms: 0.0,
            megapixels: 0.0,
            composites: 0,
            frames: 0,
            log: Duration::ZERO,
            log_max: Duration::ZERO,
            share: Duration::ZERO,
            met: [None; 3],
            shown: [false; 3],
        }
    }
}

/// The action of an opening from its command to its `document` line: the window's current one
/// is meanwhile the document's still shown. `rows` has its row, `row` a copy, for many actions made
/// meanwhile drop that one.
struct Opening {
    action: Action,
    row: Summary,
}

/// What the log keeps of a window.
#[derive(Default)]
struct WindowLog {
    open: Option<Action>,
    opening: Option<Opening>,
    rows: VecDeque<Summary>,
    /// The first poll whose ask was skipped, and why.
    skip: Option<(Instant, &'static str)>,
    /// The pan summed since the last change of ppi, in device pixels, and that ppi.
    pan: f64,
    pan_ppi: u32,
    /// A change since the drawer last read the rows, and the changes counted.
    changed: bool,
    generation: u64,
    /// The window reports its frames: its actions end at `shown-sharp`.
    frames: bool,
    /// Pointer moves with no button held since the last `pointer` line.
    moves: u64,
}

/// A command about to run: taken before it, closed after it.
pub(crate) struct Begun {
    window: WindowId,
    a: u64,
    /// The command's id; `None` for an area action.
    command: Option<String>,
    start: Instant,
    before: Option<State>,
    tracker: Option<Tracker>,
    area: bool,
}

/// A job's log: its ordinal, its action, its spawn and the stop asked of it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct JobLog {
    pub id: u64,
    pub a: Option<u64>,
    pub spawned: Instant,
    pub stop: Option<Instant>,
}

impl JobLog {
    pub(crate) fn none() -> JobLog {
        JobLog {
            id: 0,
            a: None,
            spawned: Instant::now(),
            stop: None,
        }
    }
}

/// What a ring job did.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RingLog {
    /// The tiles queued for the store's writer, and those not queued.
    pub written: usize,
    pub unwritten: usize,
    /// No call made: the tiles would pass the disk cap.
    pub capped: bool,
    /// The bytes of the tiles queued.
    pub bytes: u64,
    /// The `Render::plates` call's time; `None` with no call.
    pub engine: Option<Duration>,
    /// A level call's time in the store's writer queue; `None` for the ring's.
    pub write_wait: Option<Duration>,
}

/// What a plates or ground job measured on its worker: instants and counts only.
#[derive(Clone, Debug, Default)]
pub(crate) struct CallLog {
    pub start: Option<Instant>,
    pub end: Option<Instant>,
    pub lookup: Option<Duration>,
    pub found: usize,
    pub disk: u64,
    pub missing: Option<usize>,
    pub missing_area: Option<u64>,
    pub call_start: Option<Instant>,
    pub engine: Option<Duration>,
    pub k: Option<u8>,
    pub region: Option<Region>,
    pub kept: Option<usize>,
    pub dropped: Option<usize>,
    /// The tiles that came from next to the file during a plates call, and whether they ended it;
    /// the k of the ppi's record there where it is not `k`.
    pub came: Option<usize>,
    pub ended: bool,
    pub record_k: Option<u8>,
    pub megapixels: f64,
    pub store: Option<(KeptCounts, KeptCounts)>,
    pub in_flight: Option<usize>,
    /// A plates job's first lookup: the visible cells its need lacked that the disk gave at
    /// k 1, the ring's tiles.
    pub around: Option<usize>,
    /// A ring job's outcome.
    pub ring: Option<RingLog>,
    /// The grant's threads and the other grants' threads when it was taken.
    pub grant: Option<(usize, usize)>,
    /// The strips a plates call went in; `None` for one call.
    pub strips: Option<usize>,
    /// A composite job's composites.
    pub composites: Option<usize>,
    /// The inks and the layers a gathering of the file's information counted.
    pub inks: Option<usize>,
    pub layers: Option<usize>,
    pub took: Option<Duration>,
    /// A composite job's threads' priority classes.
    pub classes: Option<Vec<&'static str>>,
}

impl CallLog {
    /// The log of a job whose result brings none: when it ran, by the pool ([`JobHandle::ran`]).
    /// A stopped one has none, so that a sum of `job_ms` holds only work that ended.
    pub(crate) fn ran(handle: &JobHandle, outcome: &str) -> Option<CallLog> {
        let (start, end) = handle.ran().filter(|_| outcome != "stopped")?;
        Some(CallLog {
            start: Some(start),
            end: Some(end),
            ..CallLog::default()
        })
    }
}

/// A save's view of the log: the header and the ring's events, shared, never copied.
pub struct Snapshot {
    header: Event,
    events: Vec<Arc<Event>>,
}

impl Snapshot {
    /// Its JSON lines: the `log` line, then every event.
    pub fn text(&self) -> String {
        self.text_of(|_| true)
    }

    /// Its JSON lines: the `log` line, then the events `kept` keeps.
    fn text_of(&self, kept: impl Fn(&Event) -> bool) -> String {
        let mut out = String::new();
        self.header.write(&mut out);
        for event in self.events.iter().filter(|event| kept(event)) {
            event.write(&mut out);
        }
        out
    }

    pub fn header(&self) -> &Event {
        &self.header
    }

    pub fn events(&self) -> &[Arc<Event>] {
        &self.events
    }
}

/// What draws the windows: the graphics adapter and the
/// renderer chosen for it. They name the machine, not the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Graphics {
    /// The system's name of the adapter.
    pub adapter: String,
    /// `cpu` (the system's software adapter), `integrated`, `discrete`, `virtual` or `other`.
    pub kind: &'static str,
    /// The system's graphics interface: `dx12`, `metal`, `vulkan`, `gl`.
    pub backend: &'static str,
    /// `card`, `processor` or `window` (the processor, straight to the window).
    pub renderer: &'static str,
}

/// The session's timing log.
pub struct Timing {
    on: bool,
    origin: Instant,
    wall: SystemTime,
    ring: Ring,
    next_action: u64,
    next_job: u64,
    workers: Option<usize>,
    /// What draws the windows, once the application knows its adapter.
    graphics: Option<Graphics>,
    /// The system's name and version, as the application reads it.
    system_name: Option<String>,
    /// The commit of a program built with no `IFPDF_VIEW_COMMIT`.
    source: Option<String>,
    /// The setting "Keep Timing Logs of Files", shared with the disk logs' writer, which
    /// reads it before each line.
    keep: Arc<AtomicBool>,
    windows: HashMap<WindowId, WindowLog>,
    /// The full pass's k by document, page, ppi, smoothing ceiling and way of drawing.
    ///
    full_k: HashMap<FullKey, Vec<(Drawn, u8)>>,
    /// Polls since the last poll line.
    idle: u64,
    /// A command ran since the last poll line.
    commanded: bool,
    /// `view.draw.stop` ran in the command now running.
    stopped: bool,
    /// The window whose command runs and that command's action: an opening's first job starts
    /// before its action is anywhere else.
    running: Option<(WindowId, u64)>,
    resident: Option<(Instant, u64)>,
    resident_reader: Option<fn() -> Option<u64>>,
    /// The saves running, by window, each with its file's name.
    saves: Vec<(Option<WindowId>, String, JobHandle)>,
    /// The window that tells the error of a save that failed, until the program's end asks
    /// ([`Session::take_failed_save`]).
    failed: Option<WindowId>,
    /// Each window's last save's end: the file's name, or the error.
    saved: HashMap<WindowId, Result<String, Error>>,
    /// The windows whose status bar still tells the save that succeeded.
    told: HashSet<WindowId>,
    /// The interface thread's priority class and the workers' as each started.
    classes: Option<(Option<&'static str>, Classes)>,
    /// The `threads` line is written.
    threads_written: bool,
    /// The earliest wake-up a stale drawer asked of the window's loop.
    wake: Mutex<Option<Instant>>,
    /// The disk logs' writer, when the session has a log folder.
    disk: Option<Disk>,
    /// Where each window's events go on disk.
    routes: HashMap<WindowId, Route>,
    /// The window whose command runs, and its events held until the command ran, at most the
    /// channel's size of them: an opening is known only after its command.
    command: Option<(WindowId, Vec<Arc<Event>>)>,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing::new()
    }
}

impl Timing {
    pub fn new() -> Timing {
        Timing {
            on: true,
            origin: Instant::now(),
            wall: SystemTime::now(),
            ring: Ring {
                events: VecDeque::new(),
                bytes: 0,
                lost: 0,
                pushed: 0,
                max_events: RING_EVENTS,
                max_bytes: RING_BYTES,
            },
            next_action: 0,
            next_job: 0,
            workers: None,
            graphics: None,
            system_name: None,
            source: None,
            keep: Arc::new(AtomicBool::new(true)),
            windows: HashMap::new(),
            full_k: HashMap::new(),
            idle: 0,
            commanded: false,
            stopped: false,
            running: None,
            resident: None,
            resident_reader: None,
            saves: Vec::new(),
            failed: None,
            saved: HashMap::new(),
            told: HashSet::new(),
            classes: None,
            threads_written: false,
            wake: Mutex::new(None),
            disk: None,
            routes: HashMap::new(),
            command: None,
        }
    }

    /// Whether the log records.
    pub fn on(&self) -> bool {
        self.on
    }

    /// The events held, oldest first.
    pub fn events(&self) -> Vec<Arc<Event>> {
        self.ring
            .events
            .iter()
            .map(|(event, _)| Arc::clone(event))
            .collect()
    }

    /// The events held numbered from the `n`-th pushed (0 the first ever), shared, and the
    /// number of the oldest held: a reader takes only what it has not read.
    pub fn since(&self, n: u64) -> (Vec<Arc<Event>>, u64) {
        let held = self.ring.events.len();
        let oldest = self.ring.pushed - held as u64;
        let skip = usize::try_from(n.saturating_sub(oldest)).map_or(held, |skip| skip.min(held));
        let events = self.ring.events.range(skip..);
        (events.map(|(event, _)| Arc::clone(event)).collect(), oldest)
    }

    /// The events pushed since the log began, counted.
    pub fn pushed(&self) -> u64 {
        self.ring.pushed
    }

    /// The events dropped by the ring's bounds.
    pub fn lost(&self) -> u64 {
        self.ring.lost
    }

    /// The bytes the ring holds, by its own count.
    pub fn held_bytes(&self) -> usize {
        self.ring.bytes
    }

    /// The setting "Keep Timing Logs of Files" the header reports.
    pub fn keep(&self) -> bool {
        self.keep.load(Ordering::Relaxed)
    }

    /// Sets the setting: the arrangement's at start, `log.keep` after.
    pub fn set_keep(&mut self, keep: bool) {
        self.keep_logs(keep);
    }

    /// A window's action summaries, newest first, and whether they changed since the last
    /// call that took the change.
    pub fn summaries(&self, window: WindowId) -> Vec<Summary> {
        self.windows
            .get(&window)
            .map(|log| log.rows.iter().rev().cloned().collect())
            .unwrap_or_default()
    }

    /// A window's newest action row, without cloning the window's rows.
    pub fn last(&self, window: WindowId) -> Option<&Summary> {
        self.windows.get(&window)?.rows.back()
    }

    /// A window's changes of its summaries and its last save's end, counted: the drawer builds
    /// its content again only when it moved.
    pub fn generation(&self, window: WindowId) -> u64 {
        self.windows.get(&window).map_or(0, |log| log.generation)
    }

    /// Whether a window's summaries changed since the last [`Timing::take_changed`].
    pub fn take_changed(&mut self, window: WindowId) -> bool {
        self.windows
            .get_mut(&window)
            .is_some_and(|log| std::mem::take(&mut log.changed))
    }

    /// A drawer showing content older than the log asks the window's loop to wake at `at`, so
    /// it is built again with no input; of several asks the earliest is kept.
    pub(crate) fn ask_wake(&self, at: Instant) {
        let mut wake = self.wake.lock().unwrap_or_else(PoisonError::into_inner);
        *wake = Some(wake.map_or(at, |asked| asked.min(at)));
    }

    /// The wake-up asked since the last call, for the window's loop.
    pub fn take_wake(&mut self) -> Option<Instant> {
        self.wake
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// The ms from the log's start at `at`.
    pub fn ms_at(&self, at: Instant) -> f64 {
        at.saturating_duration_since(self.origin).as_secs_f64() * 1000.0
    }

    /// The log's start, as the full UTC time.
    pub fn wall(&self) -> String {
        utc(self.wall)
    }

    /// A snapshot for a save: the header and the events, shared.
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            header: self.header(),
            events: self.events(),
        }
    }

    /// The `log` line.
    pub fn header(&self) -> Event {
        let budget = ifpdf_view_drawing::work::Budget::process().threads();
        let graphics = self.graphics.as_ref();

        let given = option_env!("IFPDF_VIEW_COMMIT").filter(|commit| !commit.is_empty());
        let commit = match (given, &self.source) {
            (Some(commit), _) => Some(Value::Code(commit)),
            (None, source) => source.clone().map(Value::Text),
        };
        Event::new("log")
            .with("wall", Value::Text(self.wall()))
            .with("app", "ifpdf-view")
            .with("version", env!("CARGO_PKG_VERSION"))
            .maybe("commit", commit)
            .with("engine", &ifpdf_view_drawing::ENGINE_REV[..9])
            .with(
                "profile",
                if cfg!(debug_assertions) {
                    "debug"
                } else {
                    "release"
                },
            )
            .with("system", std::env::consts::OS)
            .maybe("system_name", self.system_name.clone().map(Value::Text))
            .with("arch", std::env::consts::ARCH)
            .maybe(
                "cores",
                std::thread::available_parallelism().ok().map(usize::from),
            )
            .maybe("workers", self.workers)
            .with("budget", budget)
            .maybe(
                "memory_mib",
                ifpdf_host::physical_memory().map(|bytes| bytes >> 20),
            )
            .maybe("adapter", graphics.map(|g| Value::Text(g.adapter.clone())))
            .maybe("adapter_kind", graphics.map(|g| g.kind))
            .maybe("backend", graphics.map(|g| g.backend))
            .maybe("renderer", graphics.map(|g| g.renderer))
            .with("keep", self.keep())
            .with("lost", self.ring.lost)
    }

    /// Records an event at `at`.
    pub(crate) fn push_at(&mut self, at: Instant, event: Event) {
        self.push_via(at, event, Via::Route);
    }

    /// Records an event at `at`, sent to its disk log `via`.
    fn push_via(&mut self, at: Instant, mut event: Event, via: Via<'_>) {
        if !self.on {
            return;
        }
        event.t = self.ms_at(at);
        debug_assert!(
            self.ring
                .events
                .back()
                .is_none_or(|(last, _)| last.t <= event.t),
            "the log's t never decreases: {} after {:?}",
            event.name,
            self.ring.events.back().map(|(last, _)| (last.name, last.t))
        );
        let event = Arc::new(event);
        match via {
            Via::Route => self.route(&event),
            Via::Touched(touched) => self.route_poll(&event, touched),
            Via::Application => self.send(Target::Application, &event),
        }
        self.ring.push(event);
    }

    pub(crate) fn push(&mut self, event: Event) {
        self.push_at(Instant::now(), event);
    }

    /// Charges the log's own time to a window's open action, or to every open one.
    pub(crate) fn charge(&mut self, window: Option<WindowId>, cost: Duration) {
        for (id, log) in &mut self.windows {
            if window.is_none_or(|window| window == *id)
                && let Some(action) = &mut log.open
            {
                action.log += cost;
                action.share += cost;
            }
        }
    }

    /// Ends a share of the log's time: a poll's, or a command's.
    fn fold_shares(&mut self) {
        for log in self.windows.values_mut() {
            if let Some(action) = &mut log.open {
                action.log_max = action.log_max.max(action.share);
                action.share = Duration::ZERO;
            }
        }
    }

    /// The pool's worker count, for the header.
    pub(crate) fn set_workers(&mut self, workers: usize) {
        if self.workers != Some(workers) {
            self.workers = Some(workers);
            self.send_header();
        }
    }

    /// The system's name with its version, and the commit git told a build of no other, for the
    /// header; given by the application.
    pub fn set_program(&mut self, system: String, source: Option<String>) {
        if self.system_name.as_ref() != Some(&system) || self.source != source {
            (self.system_name, self.source) = (Some(system), source);
            self.send_header();
        }
    }

    /// What draws the windows, for the header and the Debug drawer, given by the
    /// application once its adapter is known.
    pub fn set_graphics(&mut self, graphics: Graphics) {
        if self.graphics.as_ref() != Some(&graphics) {
            self.graphics = Some(graphics);
            self.send_header();
        }
    }

    /// Another renderer draws the windows from now on, since the one before failed: `why` names
    /// the system's call that refused, or what was missing, `os_error` is the system's number
    /// for it. The logs already open say so by a `renderer` line, for a second head would begin
    /// a session; the files begun later say it by their head.
    pub fn change_renderer(
        &mut self,
        renderer: &'static str,
        why: &'static str,
        os_error: Option<i32>,
    ) {
        let Some(graphics) = &mut self.graphics else {
            return;
        };
        let was = std::mem::replace(&mut graphics.renderer, renderer);
        self.push(
            Event::new("renderer")
                .with("renderer", renderer)
                .with("was", was)
                .with("why", why)
                .maybe("os_error", os_error.map(i64::from)),
        );
        self.send_header();
    }

    /// What draws the windows; `None` until the application knows its adapter.
    pub fn graphics(&self) -> Option<&Graphics> {
        self.graphics.as_ref()
    }

    /// The reader of the process's resident memory, given by the application.
    pub fn set_resident_reader(&mut self, reader: fn() -> Option<u64>) {
        self.resident_reader = Some(reader);
    }

    /// The interface thread's priority class and the pool's workers', given by the
    /// application: the `threads` line is written at the first composite job's end.
    pub fn set_classes(&mut self, interface: Option<&'static str>, workers: Classes) {
        self.classes = Some((interface, workers));
    }

    /// The actions begun so far: a hook reads it before and after a handler to name the action
    /// it made.
    pub fn actions(&self) -> u64 {
        self.next_action
    }

    /// The process's resident memory in MiB, read at most every 250 ms.
    fn resident_mib(&mut self, now: Instant) -> Option<u64> {
        let reader = self.resident_reader?;
        if let Some((at, value)) = self.resident
            && now.duration_since(at) < RESIDENT_EVERY
        {
            return Some(value);
        }
        let value = reader()? >> 20;
        self.resident = Some((now, value));
        Some(value)
    }

    /// The log of a job of `kind` that starts now. An opening's is of its opening's action, never of
    /// the window's current one, the document's still shown.
    fn next_job_log(&mut self, window: Option<WindowId>, kind: &str) -> JobLog {
        self.next_job += 1;
        let a = window.and_then(|window| match kind {
            OPENING => (self.running)
                .filter(|(of, _)| *of == window)
                .map(|(_, a)| a)
                .or_else(|| self.opening(window)),
            _ => self.current(window),
        });
        JobLog {
            id: self.next_job,
            a,
            spawned: Instant::now(),
            stop: None,
        }
    }

    /// The window's open action's ordinal.
    fn current(&self, window: WindowId) -> Option<u64> {
        self.windows.get(&window)?.open.as_ref().map(|a| a.a)
    }

    /// The ordinal of the action whose opening is on its way into the window.
    fn opening(&self, window: WindowId) -> Option<u64> {
        let opening = self.windows.get(&window)?.opening.as_ref();
        opening.map(|opening| opening.action.a)
    }

    fn row(&mut self, window: WindowId, a: u64) -> Option<&mut Summary> {
        let log = self.windows.get_mut(&window)?;
        log.changed = true;
        log.generation += 1;
        log.rows.iter_mut().rev().find(|row| row.a == a)
    }

    /// Ends a window's open action with `outcome`.
    fn end(&mut self, window: WindowId, at: Instant, outcome: &'static str, by: Option<u64>) {
        let Some(action) = self
            .windows
            .get_mut(&window)
            .and_then(|log| log.open.take())
        else {
            return;
        };
        self.action_end(window, &action, (at, Via::Route), outcome, by);
    }

    /// Ends the action of an opening that came to no document: its held lines, then its end, go
    /// to `application.jsonl`.
    fn end_opening(&mut self, window: WindowId, outcome: &'static str, by: Option<u64>) {
        let log = self.windows.get_mut(&window);
        let Some(opening) = log.and_then(|log| log.opening.take()) else {
            return;
        };
        let to = (Instant::now(), Via::Application);
        self.action_end(window, &opening.action, to, outcome, by);
    }

    fn action_end(
        &mut self,
        window: WindowId,
        action: &Action,
        (at, via): (Instant, Via<'_>),
        outcome: &'static str,
        by: Option<u64>,
    ) {
        let log_max = action.log_max.max(action.share);
        self.push_via(
            at,
            Event::new("action.end")
                .with("w", window.0)
                .with("a", action.a)
                .with("outcome", outcome)
                .maybe("by", by)
                .with("calls", action.calls)
                .with("engine_ms", Value::Ms(action.engine_ms))
                .with("around_calls", action.around_calls)
                .with("around_ms", Value::Ms(action.around_ms))
                .with("megapixels", Value::Num(action.megapixels))
                .with("composites", action.composites)
                .with("frames", action.frames)
                .with("log_ms", action.log)
                .with("log_max_ms", log_max),
            via,
        );
        let (calls, engine_ms) = (action.calls, action.engine_ms);
        if let Some(row) = self.row(window, action.a) {
            row.outcome = Some(outcome);
            row.calls = calls;
            row.engine_ms = engine_ms;
        }
    }

    /// Forgets the full k of the documents no window shows.
    pub(crate) fn forget_documents(&mut self, shown: &[DocumentId]) {
        self.full_k
            .retain(|(document, _, _, _), _| shown.contains(document));
    }

    /// The full k of a document's page at a ppi, a smoothing ceiling and a way of drawing, once a
    /// full call returned.
    fn full_k(
        &self,
        document: DocumentId,
        (page, ppi, ceiling): (usize, u32, u8),
        drawn: &Drawn,
    ) -> Option<u8> {
        self.full_k
            .get(&(document, page, ppi, ceiling))?
            .iter()
            .find(|(choice, _)| choice == drawn)
            .map(|(_, k)| *k)
    }
}

/// A full UTC time in ISO 8601 with milliseconds: days to the civil date by the proleptic
/// Gregorian calendar.
pub fn utc(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let seconds = since.as_secs();
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    let (year, month, day) = civil(i64::try_from(days).unwrap_or(0));
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60,
        since.subsec_millis()
    )
}

/// The year, month and day of a count of days since 1970-01-01. Eras of 400 years (146,097
/// days) from 0000-03-01; a year from March, so the leap day ends it.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = u32::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
    let month = u32::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}




fn settings(value: &Json) -> Option<Json> {
    match value {
        Json::Number(_) | Json::Bool(_) => Some(value.clone()),
        Json::Array(items) if !items.is_empty() && items.iter().all(Json::is_string) => None,
        Json::Array(items) => Some(Json::Array(items.iter().filter_map(settings).collect())),
        Json::Object(map) => Some(Json::Object(
            map.iter()
                .filter_map(|(key, value)| Some((key.clone(), settings(value)?)))
                .collect(),
        )),
        Json::String(_) | Json::Null => None,
    }
}

/// The kind of an action from the view's state before and after it.
fn kind(before: &State, after: &State) -> &'static str {
    if before.opening != after.opening {
        "open"
    } else if before.document.is_none() || after.document.is_none() {
        "none"
    } else if before.hidden != after.hidden {
        "tab"
    } else if before.page != after.page {
        "page"
    } else if before.ppi != after.ppi {
        "zoom"
    } else if (before.orientation, before.tilt) != (after.orientation, after.tilt) {
        "turn"
    } else if before.redraws != after.redraws {
        // Before "layers": the redraw raises the picture generation too.
        "piece"
    } else if before.smoothing != after.smoothing || before.images != after.images {
        // Before "layers": the switch raises the picture generation too, and so does
        // a new filter of images, a tool picked with Smooth Edges off.
        if before.smoothing != after.smoothing && before.set != after.set {
            "smoothing"
        } else {
            // The person's setting is as it was: a tool goes by other samples, or no longer does.
            "tool"
        }
    } else if before.picture != after.picture {
        "layers"
    } else if before.composite != after.composite {
        "ink"
    } else if before.origin != after.origin
        || before.scale != after.scale
        || before.area != after.area
    {
        "pan"
    } else {
        "none"
    }
}

fn rule(kind: &str) -> Rule {
    match kind {
        "pan" => Rule::Pan,
        "ink" => Rule::Ink,
        _ => Rule::Drawn,
    }
}

/// The kind code of an opening's jobs.
const OPENING: &str = "opening";

const NAMES: [&str; 4] = ["first", "screen", "sharp", "settled"];

impl Session {
    /// The timing log.
    pub fn timing(&self) -> &Timing {
        &self.timing
    }

    /// The timing log, to take its drawer's changes.
    pub fn timing_mut(&mut self) -> &mut Timing {
        &mut self.timing
    }

    /// Turns the timing log on or off: the measurements' seam; on by default.
    pub fn set_timing(&mut self, on: bool) {
        self.timing.on = on;
        if !on {
            self.timing.windows.clear();
        }
    }

    fn state(&self, window: WindowId) -> Option<State> {
        let view = self.views.get(&window)?;
        Some(State {
            document: view.document,
            hidden: view.hidden,
            opening: view.opening_generation,
            page: view.page,
            ppi: view.ppi(),
            picture: view.picture_generation,
            composite: view.composite_generation,
            orientation: view.orientation,
            tilt: view.tilt,
            smoothing: view.ceiling(),
            set: view.smoothing.ceiling(),
            images: view.images(),
            redraws: view.redraws,
            origin: view.origin,
            scale: view.scale,
            area: view.area,
        })
    }

    /// The tracker's inputs of a window now: the raster `need` reads, the region
    /// `View::visible` gives, the full k recorded from the plates jobs under the window's
    /// smoothing ceiling, whatever the ceiling.
    fn inputs(&self, window: WindowId) -> Option<Inputs> {
        let view = self.views.get(&window)?;
        let id = view.document?;
        let open = self.documents.get(&id)?;
        let ppi = view.ppi();
        let document = view.picture_document(&open.document);
        let raster = super::guarded(|| self.render.raster(document, view.page, ppi)).ok()?;
        let field = view.field(raster, ppi);
        let visible = view.visible(&field, ppi)?;
        Some(Inputs {
            raster: field.raster,
            visible,
            full_k: self
                .timing
                .full_k(id, (view.page, ppi, view.ceiling()), &view.picture_drawn()),
        })
    }

    /// A command starts in `window`: its `action` line; the tracker made at the command.
    pub(crate) fn action_begin(
        &mut self,
        window: Option<WindowId>,
        command: &str,
        given: &Json,
    ) -> Option<Begun> {
        let window = window?;
        if !self.timing.on || !self.views.contains_key(&window) {
            return None;
        }
        let start = Instant::now();
        self.timing.command_begins(window);
        self.timing.next_action += 1;
        let a = self.timing.next_action;
        let mut event = Event::new("action")
            .with("w", window.0)
            .with("a", a)
            .with("command", Value::Text(command.to_string()));
        if let Some(given) = settings(given) {
            event = event.with("settings", Value::Json(given));
        }
        self.timing.push_at(start, event);
        self.timing.commanded = true;
        self.timing.stopped = false;
        self.timing.running = Some((window, a));
        let begun = Begun {
            window,
            a,
            command: Some(command.to_string()),
            start,
            before: self.state(window),
            tracker: Some(Tracker::new(self, window, Rule::Drawn)),
            area: false,
        };
        self.timing.charge(Some(window), start.elapsed());
        Some(begun)
    }

    /// The command of `begun` ran: its kind, its `view` line, and the window's open
    /// action overtaken unless the kind is `none`; a refusal ends it `refused`.
    pub(crate) fn action_ran(&mut self, begun: Option<Begun>, outcome: Result<(), &Error>) {
        if let Some(begun) = &begun {
            let own = (begun.window, begun.a);
            self.timing.running.take_if(|running| *running == own);
        }
        self.action_closed(begun, outcome);
        self.timing.command_ran();
    }

    fn action_closed(&mut self, begun: Option<Begun>, outcome: Result<(), &Error>) {
        let Some(begun) = begun else {
            return;
        };
        let hook = Instant::now();
        let window = begun.window;
        if let Err(error) = outcome {
            self.timing.push(
                Event::new("refused")
                    .with("w", window.0)
                    .with("a", begun.a)
                    .with("code", error.code)
                    .maybe("cause", cause(error)),
            );
            self.end_at_once(window, begun.a, "refused");
            return;
        }
        let after = self.state(window);
        let kind = match (&begun.before, &after) {
            _ if self.timing.stopped => "none",
            (Some(before), Some(after)) => kind(before, after),
            _ => "none",
        };
        self.timing.stopped = false;
        let keeps = begun.area
            && kind != "open"
            && begun
                .before
                .as_ref()
                .zip(after.as_ref())
                .is_some_and(|(b, a)| b.page == a.page && b.ppi == a.ppi);
        if kind != "none" && kind != "open" {
            self.view_line(window, begun.a, kind);
        }
        if kind == "none" || keeps {
            self.end_at_once(window, begun.a, "done");
            self.timing.charge(Some(window), hook.elapsed());
            return;
        }
        self.timing
            .end(window, Instant::now(), "overtaken", Some(begun.a));
        let tracker = begun.tracker.map(|tracker| {
            let tracker = tracker.with_rule(rule(kind));
            match kind {
                // A Piece Size redraw drops every picture: each visible cell is new.
                "piece" => tracker.redrawn(),
                "smoothing" | "tool" => tracker.within_ceiling(),
                _ => tracker,
            }
        });
        let summary = self.summary(window, begun.a, begun.command, kind);
        if kind == "open" {
            // One whose file was still on its way gives way to this one.
            (self.timing).end_opening(window, "overtaken", Some(begun.a));
        }
        let log = self.timing.windows.entry(window).or_default();
        let action = Action::new(begun.a, begun.start, tracker);
        if kind == "open" {
            log.opening = Some(Opening {
                action,
                row: summary.clone(),
            });
        } else {
            log.open = Some(action);
        }
        log.rows.push_back(summary);
        while log.rows.len() > SUMMARIES {
            log.rows.pop_front();
        }
        log.changed = true;
        log.generation += 1;
        if kind == "pan"
            && let (Some(before), Some(after)) = (&begun.before, &after)
        {
            let scale = after.area.scale;
            log.pan += (after.origin[0] - before.origin[0])
                .hypot(after.origin[1] - before.origin[1])
                * scale;
        }
        self.evaluate(window, Instant::now());
        self.timing.charge(Some(window), hook.elapsed());
        self.timing.fold_shares();
    }

    /// An action logged and ended at once, overtaking nothing.
    fn end_at_once(&mut self, window: WindowId, a: u64, outcome: &'static str) {
        self.timing.push(
            Event::new("action.end")
                .with("w", window.0)
                .with("a", a)
                .with("outcome", outcome),
        );
    }

    fn summary(
        &self,
        window: WindowId,
        a: u64,
        command: Option<String>,
        kind: &'static str,
    ) -> Summary {
        let view = self.views.get(&window);
        Summary {
            a,
            command,
            kind,
            zoom: view.map_or(0.0, crate::View::percent),
            page: view.map_or(0, |view| view.page),
            first: None,
            screen: None,
            sharp: None,
            shown: None,
            calls: 0,
            engine_ms: 0.0,
            marks: [None; 2],
            outcome: None,
        }
    }

    /// The `view` line of an action.
    fn view_line(&mut self, window: WindowId, a: u64, kind: &'static str) {
        let Some(view) = self.views.get(&window) else {
            return;
        };
        let inputs = self.inputs(window);
        // Until the file's information is gathered nobody knows its inks.
        let inks = self.inks_known(view).then(|| {
            let list = view.inks.list().iter().enumerate();
            let shown = list.filter(|(_, ink)| view.inks.is_shown(&ink.name));
            Value::Ints(
                shown
                    .map(|(index, _)| i64::try_from(index + 1).unwrap_or(0))
                    .collect(),
            )
        });
        let layers: Vec<i64> = view
            .layers
            .changes
            .iter()
            .filter(|(_, on)| !**on)
            .map(|(item, _)| i64::try_from(*item).unwrap_or(0))
            .collect();
        // The Piece Size in force: `auto` or the side.
        let piece = match self.piece() {
            crate::PieceSize::Auto => Value::Code("auto"),
            fixed => fixed.side().into(),
        };
        let event = Event::new("view")
            .with("w", window.0)
            .with("a", a)
            .with("kind", kind)
            .maybe("doc", view.document.map(|id| id.0))
            .with("page", view.page)
            .with("ppi", view.ppi())
            .with("zoom", Value::Num(view.percent()))
            .with("turn", u32::from(view.orientation.turns()) * 90)
            .with("smooth", view.ceiling())
            .with("piece", piece)
            .maybe("visible", inputs.map(|inputs| inputs.visible))
            .maybe("raster", inputs.map(|inputs| inputs.raster))
            .maybe("inks", inks)
            .with("layers", Value::Ints(layers));
        self.timing.push(event);
    }

    /// Whether the information of the document `view` shows is gathered: its list of inks is
    /// whole only then.
    fn inks_known(&self, view: &crate::View) -> bool {
        let info = view.document.and_then(|id| self.file_info(id));
        matches!(info, Some(InfoState::Ready(_)))
    }

    /// `Session::set_area` is about to change the area: an area action.
    pub(crate) fn area_begin(&mut self, window: WindowId) -> Option<Begun> {
        if !self.timing.on || !self.views.contains_key(&window) {
            return None;
        }
        let start = Instant::now();
        self.timing.next_action += 1;
        let a = self.timing.next_action;
        self.timing.commanded = true;
        self.timing.stopped = false;
        let begun = Begun {
            window,
            a,
            command: None,
            start,
            before: self.state(window),
            tracker: Some(Tracker::new(self, window, Rule::Drawn)),
            area: true,
        };
        self.timing.charge(Some(window), start.elapsed());
        Some(begun)
    }

    /// The area changed: its `area` line, then the action as any command's.
    pub(crate) fn area_ran(&mut self, begun: Option<Begun>) {
        let Some(begun) = begun else {
            return;
        };
        if let Some(view) = self.views.get(&begun.window) {
            let area = view.area;
            let device = |side: f64| (side * area.scale).round().max(0.0) as u64;
            self.timing.push_at(
                begun.start,
                Event::new("area")
                    .with("w", begun.window.0)
                    .with("a", begun.a)
                    .with("width", Value::Num(area.width))
                    .with("height", Value::Num(area.height))
                    .with("scale", Value::Num(area.scale))
                    .with(
                        "device",
                        Value::Ints(vec![
                            i64::try_from(device(area.width)).unwrap_or(0),
                            i64::try_from(device(area.height)).unwrap_or(0),
                        ]),
                    ),
            );
        }
        self.action_ran(Some(begun), Ok(()));
    }

    /// A window that follows another is about to be moved. Nothing is
    /// written yet: it may stand there already.
    pub(crate) fn follow_begin(&self, window: WindowId) -> Option<Begun> {
        if !self.timing.on || !self.views.contains_key(&window) {
            return None;
        }
        Some(Begun {
            window,
            a: 0,
            command: Some(crate::viewing::LINK.as_str().to_string()),
            start: Instant::now(),
            before: self.state(window),
            tracker: Some(Tracker::new(self, window, Rule::Drawn)),
            area: false,
        })
    }

    /// The window followed `leader`: an action of its own, so that its drawing does not count for
    /// what it did last. The command of the leader still runs, and the events held for it stay.
    pub(crate) fn follow_ran(&mut self, begun: Option<Begun>, leader: WindowId) {
        let Some(mut begun) = begun else {
            return;
        };
        self.timing.next_action += 1;
        begun.a = self.timing.next_action;
        self.timing.commanded = true;
        self.timing.push_at(
            begun.start,
            Event::new("action")
                .with("w", begun.window.0)
                .with("a", begun.a)
                .with(
                    "command",
                    Value::Text(crate::viewing::LINK.as_str().to_string()),
                )
                .with("leader", leader.0),
        );
        self.action_closed(Some(begun), Ok(()));
    }

    /// Evaluates a window's open action at `at`: its milestones, `settled`, a refusal of
    /// its page, its end.
    pub(crate) fn evaluate(&mut self, window: WindowId, at: Instant) {
        if self.timing.current(window).is_none() {
            return;
        }
        let inputs = self.inputs(window);
        let refused = match self.views.get(&window).map(|view| &view.state) {
            Some(DrawState::Refused(error)) => Some((error.code, cause(error))),
            _ => None,
        };
        let quiet = self.on_screen(window) && !self.window_busy(window);
        let Some(mut action) = self
            .timing
            .windows
            .get_mut(&window)
            .and_then(|log| log.open.take())
        else {
            return;
        };
        let now = at.saturating_duration_since(action.start).as_secs_f64() * 1000.0;
        if let Some(tracker) = &mut action.tracker {
            tracker.update(self, window, now, inputs);
            tracker.settle(now, quiet);
        }
        let reached = action
            .tracker
            .as_ref()
            .map(|tracker| tracker.milestones().clone())
            .unwrap_or_default();
        let a = action.a;
        let values = [
            (reached.first, None),
            (reached.screen, reached.k_screen),
            (reached.sharp, reached.k_sharp),
            (reached.settled, None),
        ];
        let mut events = Vec::new();
        for (index, ((name, (value, k)), written)) in NAMES
            .iter()
            .zip(values)
            .zip(&mut action.written)
            .enumerate()
        {
            if let Some(ms) = value
                && !*written
            {
                *written = true;
                if let Some(met) = action.met.get_mut(index) {
                    *met = Some(at);
                }
                events.push(
                    Event::new("milestone")
                        .with("w", window.0)
                        .with("a", a)
                        .with("name", *name)
                        .with("ms", Value::Ms(ms))
                        .maybe("k", k),
                );
            }
        }
        // In a window that reports frames, the action ends once a frame showed `sharp`.
        let frames = self
            .timing
            .windows
            .get(&window)
            .is_some_and(|log| log.frames);
        let settled = reached.settled.is_some() && (!frames || action.shown[2]);
        if let Some(log) = self.timing.windows.get_mut(&window) {
            log.open = Some(action);
        }
        let changed = !events.is_empty();
        for event in events {
            self.timing.push_at(at, event);
        }
        if changed && let Some(row) = self.timing.row(window, a) {
            row.first = reached.first;
            row.screen = reached.screen;
            row.sharp = reached.sharp;
        }
        if let Some((code, cause)) = refused {
            self.timing.push_at(
                at,
                Event::new("refused")
                    .with("w", window.0)
                    .with("a", a)
                    .with("code", code)
                    .maybe("cause", cause),
            );
            self.timing.end(window, at, "refused", None);
        } else if settled {
            self.timing.end(window, at, "done", None);
        }
    }

    /// Whether a job of the window runs: its own `running` entries, and its document's file
    /// information, not the session-wide `busy()`. The reading of another document's file from
    /// its first [`READING`](super::READING) on, the making of its PDF and a reload go beside the
    /// document shown and are no work of what was asked of it.
    fn window_busy(&self, window: WindowId) -> bool {
        let document = self.views.get(&window).and_then(|view| view.document);
        let beside = |kind| matches!(kind, Kind::Making | Kind::Reload);
        (self.running.iter()).any(|job| job.window == window && !beside(job.kind))
            || self
                .info_job
                .as_ref()
                .is_some_and(|job| Some(job.document) == document)
    }

    /// A job spawned: its log, and its `job` line with `detail`.
    pub(crate) fn job_spawned(
        &mut self,
        window: Option<WindowId>,
        kind: &'static str,
        detail: Vec<(&'static str, Value)>,
    ) -> JobLog {
        if !self.timing.on {
            return JobLog::none();
        }
        let hook = Instant::now();
        let log = self.timing.next_job_log(window, kind);
        let mut event = Event::new("job")
            .maybe("w", window.map(|w| w.0))
            .maybe("a", log.a)
            .with("id", log.id)
            .with("kind", kind);
        event.fields.extend(detail);
        self.timing.push_at(log.spawned, event);
        self.timing.charge(window, hook.elapsed());
        log
    }

    /// A job's result taken at `at`: its `job.end` line, its sums on its own action.
    pub(crate) fn job_ended(
        &mut self,
        window: Option<WindowId>,
        kind: &'static str,
        log: &JobLog,
        (outcome, code): (&'static str, Option<&'static str>),
        call: Option<&CallLog>,
        at: Instant,
    ) {
        if !self.timing.on || log.id == 0 {
            return;
        }
        let hook = Instant::now();
        let ms = |from: Instant, to: Instant| Value::from(to.saturating_duration_since(from));
        let timing = &self.timing;
        let mut event = Event::new("job.end")
            .maybe("w", window.map(|w| w.0))
            .maybe("a", log.a)
            .with("id", log.id)
            .with("kind", kind)
            .with("outcome", outcome)
            .maybe("code", code);
        let call = call.cloned().unwrap_or_default();
        if let Some(start) = call.start {
            event = event
                .with("start", Value::Ms(timing.ms_at(start)))
                .with("queue_ms", ms(log.spawned, start))
                .maybe("job_ms", call.end.map(|end| ms(start, end)))
                .maybe("poll_wait_ms", call.end.map(|end| ms(end, at)));
        }
        event = event
            .maybe("stop_ms", log.stop.map(|stop| ms(stop, at)))
            .maybe("threads", call.grant.map(|(threads, _)| threads))
            .maybe("threads_busy", call.grant.map(|(_, busy)| busy))
            .maybe("strips", call.strips);
        if kind == "plates" || kind == "ground" {
            event = event
                .maybe("lookup_ms", call.lookup)
                .maybe(
                    "memory",
                    call.lookup.map(|_| {
                        call.found
                            .saturating_sub(usize::try_from(call.disk).unwrap_or(0))
                    }),
                )
                .maybe("disk", call.lookup.map(|_| call.disk))
                .maybe("around", call.around)
                .maybe("missing", call.missing)
                .maybe("missing_area", call.missing_area)
                .maybe(
                    "call_start",
                    call.call_start.map(|at| Value::Ms(timing.ms_at(at))),
                )
                .maybe("engine_ms", call.engine)
                .maybe("k", call.k)
                .maybe("record_k", call.record_k)
                .maybe("came", call.came)
                .maybe("ended", call.ended.then_some(1usize))
                .maybe("region", call.region)
                .maybe("kept", call.kept)
                .maybe(
                    "dropped",
                    call.dropped.map(|dropped| {
                        dropped
                            + if outcome == "stale" {
                                call.kept.unwrap_or(0)
                            } else {
                                0
                            }
                    }),
                )
                .maybe(
                    "megapixels",
                    call.engine.map(|_| Value::Num(call.megapixels)),
                )
                .maybe(
                    "store",
                    call.store.map(|(before, after)| {
                        Value::Fields(vec![
                            ("held", after.held.into()),
                            ("items", after.items.into()),
                            ("pages", after.pages.into()),
                            ("evicted", after.evicted.into()),
                            ("hits", after.hits.saturating_sub(before.hits).into()),
                            ("misses", after.misses.saturating_sub(before.misses).into()),
                            (
                                "page_hits",
                                after.page_hits.saturating_sub(before.page_hits).into(),
                            ),
                            (
                                "prepared_hits",
                                (after.prepared_hits.saturating_sub(before.prepared_hits)).into(),
                            ),
                        ])
                    }),
                )
                .maybe("in_flight", call.in_flight);
        }
        if let Some(ring) = call.ring.filter(|_| matches!(kind, "around" | "prepare")) {
            event = event
                .maybe("engine_ms", ring.engine)
                .with("written", ring.written)
                .with("unwritten", ring.unwritten)
                .with("capped", Value::Bool(ring.capped))
                .with("bytes", ring.bytes)
                .maybe("write_ms", ring.write_wait);
        }
        if kind == "coverage" {
            event = event.maybe("engine_ms", call.engine);
        }
        if kind == "composite" {
            event = event.maybe("ms", call.took).maybe("tiles", call.composites);
        }
        if kind == "info" {
            event = event.maybe("inks", call.inks).maybe("layers", call.layers);
        }
        self.timing.push_at(at, event);
        if kind == "composite"
            && !self.timing.threads_written
            && let Some((interface, workers)) = &self.timing.classes
        {
            let workers: Vec<&'static str> = workers
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            let event = Event::new("threads")
                .maybe("interface", *interface)
                .with("workers", Value::Codes(workers))
                .maybe("composite", call.classes.clone().map(Value::Codes));
            self.timing.threads_written = true;
            CLASSES_WANTED.store(false, Ordering::Relaxed);
            self.timing.push_at(at, event);
        }
        // A ring's end moves the window's log generation, so that the Debug drawer's readouts
        // are built again with no new action.
        if kind == "around"
            && let Some(log) = window.and_then(|window| self.timing.windows.get_mut(&window))
        {
            log.changed = true;
            log.generation += 1;
        }
        let mut counted = None;
        if let (Some(window), Some(a)) = (window, log.a)
            && let Some(action) = self
                .timing
                .windows
                .get_mut(&window)
                .and_then(|log| log.open.as_mut())
                .filter(|action| action.a == a)
        {
            if call.engine.is_some() {
                action.calls += 1;
                action.engine_ms += call.engine.map_or(0.0, |d| d.as_secs_f64() * 1000.0);
                action.megapixels += call.megapixels;
                counted = Some((window, a, action.calls, action.engine_ms));
            }
            if kind == "composite" && outcome == "finished" {
                action.composites += call.composites.unwrap_or(0) as u64;
            }
            // The ring's calls stay out of the screen's `calls`: its `CallLog` has no
            // `engine`, its call's time is in `ring`.
            // A level call is in neither.
            if let Some(engine) =
                (call.ring.filter(|_| kind == "around")).and_then(|ring| ring.engine)
            {
                action.around_calls += 1;
                action.around_ms += engine.as_secs_f64() * 1000.0;
            }
        }
        // the row takes the calls and their engine time at each call's end, so the
        // Debug drawer's readout climbs while the action draws.
        if let Some((window, a, calls, engine_ms)) = counted
            && let Some(row) = self.timing.row(window, a)
        {
            row.calls = calls;
            row.engine_ms = engine_ms;
        }
        self.timing.charge(window, hook.elapsed());
    }

    /// A plates job's full k, recorded as the driver records it: the k of the first tile
    /// of a full call, its `max_k` equal to its smoothing ceiling,
    /// kept under that ceiling.
    pub(crate) fn record_full_k(&mut self, window: WindowId, full: FullK) {
        let (page, ppi, drawn, ceiling, k) = full;
        let Some(document) = self.views.get(&window).and_then(|view| view.document) else {
            return;
        };
        let entry = self
            .timing
            .full_k
            .entry((document, page, ppi, ceiling))
            .or_default();
        match entry.iter_mut().find(|(choice, _)| *choice == drawn) {
            Some(held) => held.1 = k,
            None => entry.push((drawn, k)),
        }
    }

    /// `schedule` skipped an ask of a window's need: the first such poll is kept.
    pub(crate) fn need_skipped(&mut self, window: WindowId, why: &'static str) {
        if self.timing.on {
            self.timing
                .windows
                .entry(window)
                .or_default()
                .skip
                .get_or_insert((Instant::now(), why));
        }
    }

    /// No ask of a window's need is waiting.
    pub(crate) fn need_none(&mut self, window: WindowId) {
        if let Some(log) = self.timing.windows.get_mut(&window) {
            log.skip = None;
        }
    }

    /// A need's first job is spawned: its `need` line with what held it back; the action's
    /// row keeps the split rule's choice `mark` for the need's pass kind, `quick` or full, as the
    /// line carries them.
    pub(crate) fn need_started(
        &mut self,
        window: WindowId,
        why: &'static str,
        detail: Vec<(&'static str, Value)>,
        (quick, mark): (bool, Option<CallMark>),
    ) {
        if !self.timing.on {
            return;
        }
        let now = Instant::now();
        let ppi = self.views.get(&window).map_or(0, |view| view.ppi());
        let a = self.timing.current(window);
        let log = self.timing.windows.entry(window).or_default();
        let skip = log.skip.take();
        if log.pan_ppi != ppi {
            log.pan_ppi = ppi;
            log.pan = 0.0;
        }
        let pan = log.pan;
        let mut event = Event::new("need")
            .with("w", window.0)
            .maybe("a", a)
            .with("why", why);
        event.fields.extend(detail);
        let wanted = skip.map_or(now, |(at, _)| at);
        event = event
            .with("pan", Value::Num(pan))
            .with("wanted", Value::Ms(self.timing.ms_at(wanted)))
            .with("blocked", skip.map_or("none", |(_, why)| why))
            .with("blocked_ms", now.saturating_duration_since(wanted));
        self.timing.push_at(now, event);
        if let Some(a) = a
            && let Some(row) = self.timing.row(window, a)
            && let Some(pass) = row.marks.get_mut(usize::from(!quick))
        {
            *pass = Some(mark);
        }
        self.timing.charge(Some(window), now.elapsed());
    }

    /// The poll's line, when it applied a result, spawned a job, placed a picture or
    /// followed a command; an empty one counted in the next line's `idle`. Then the open actions
    /// of the windows `touched` are evaluated.
    pub(crate) fn poll_line(&mut self, stages: PollStages, touched: &[WindowId]) {
        if !self.timing.on {
            return;
        }
        let hook = Instant::now();
        for &window in touched {
            self.evaluate(window, hook);
        }
        let busy = stages.results > 0 || stages.spawned || stages.placed > 0;
        if busy || std::mem::take(&mut self.timing.commanded) {
            let cache = self.cache.stats();
            let composites: usize = self.views.values().map(|v| v.composites_kept.len()).sum();
            let memory = self.memory();
            let resident = self.timing.resident_mib(hook);
            let idle = std::mem::take(&mut self.timing.idle);
            self.timing.push_via(
                hook,
                Event::new("poll")
                    .with("ms", hook.saturating_duration_since(stages.began))
                    .with("apply_ms", stages.apply)
                    .with("schedule_ms", stages.schedule)
                    .with("image_ms", stages.image)
                    .with("image_bytes", stages.image_bytes)
                    .with("placed", stages.placed)
                    .with("placed_bytes", stages.placed_bytes)
                    .with(
                        "cache",
                        Value::Fields(vec![
                            ("tiles", cache.tiles.into()),
                            ("bytes", cache.bytes.into()),
                            ("pinned", cache.pinned.into()),
                            ("bound", cache.bound.into()),
                        ]),
                    )
                    .with("kept_held", memory.stores)
                    .with("walks", self.kept_walks_started())
                    .with("composites_kept", composites)
                    .with("composite_bytes", memory.composites)
                    .with("picture_bytes", memory.pictures)
                    .with("window_bytes", memory.window)
                    .with("finder_bytes", memory.finders)
                    .with("small_bytes", memory.small)
                    .maybe("resident_mib", resident)
                    .with("idle", idle),
                Via::Touched(touched),
            );
        } else {
            self.timing.idle += 1;
        }
        self.timing.charge(None, hook.elapsed());
        self.timing.fold_shares();
    }

    /// A window placed new pictures at this poll.
    pub(crate) fn placed_line(&mut self, window: WindowId, pictures: usize, cells: usize, k: u8) {
        let a = self.timing.current(window);
        self.timing.push(
            Event::new("placed")
                .with("w", window.0)
                .maybe("a", a)
                .with("pictures", pictures)
                .with("cells", cells)
                .with("k", k),
        );
    }

    /// A window's wait for its level ended: its time since the install and its
    /// cause, `done`, `capped`, `user` or `closed`.
    pub(crate) fn prepared_line(
        &mut self,
        window: WindowId,
        waited: Duration,
        ended: crate::prepare::Ended,
    ) {
        let a = self.timing.current(window);
        self.timing.push(
            Event::new("prepared")
                .with("w", window.0)
                .maybe("a", a)
                .with("ms", Value::Ms(waited.as_secs_f64() * 1000.0))
                .with("cause", ended.code()),
        );
    }

    /// `view.draw.stop`: the window's open action and its opening's end `stopped`; the
    /// command's own action is of kind `none`.
    pub(crate) fn timing_stopped(&mut self, window: WindowId) {
        self.timing.stopped = true;
        self.timing.end(window, Instant::now(), "stopped", None);
        self.opening_stopped(window);
    }

    /// The opening of `window` ended with no document and no failure: its events go to
    /// `application.jsonl`.
    pub(crate) fn opening_stopped(&mut self, window: WindowId) {
        self.timing.opening_dropped(window);
        self.timing.end_opening(window, "stopped", None);
    }

    /// An opening starts in `window`: its events wait for its `document` line.
    pub(crate) fn timing_opening(&mut self, window: WindowId) {
        let shown = self.timing.routes.get(&window).and_then(Route::document);
        self.timing.set_route(
            window,
            Some(Route::Opening {
                held: Vec::new(),
                shown,
            }),
        );
    }

    /// The route of the document a window shows.
    fn document_route(&self, window: WindowId) -> Route {
        self.document_key(window)
            .map_or(Route::Application, Route::Document)
    }

    /// A window opened or closed; closing ends its open action.
    pub(crate) fn timing_window(&mut self, window: WindowId, open: bool) {
        if !open {
            self.timing.end(window, Instant::now(), "closed", None);
            self.timing.opening_dropped(window);
            self.timing.end_opening(window, "closed", None);
            self.timing.windows.remove(&window);
            self.timing.saved.remove(&window);
            self.timing.told.remove(&window);
        }
        self.timing.push(
            Event::new("window")
                .with("w", window.0)
                .with("state", if open { "open" } else { "closed" }),
        );
        self.timing
            .set_route(window, open.then_some(Route::Application));
    }

    /// The memory pressure's level changed.
    pub(crate) fn timing_pressure(&mut self, level: super::Pressure) {
        let level = match level {
            super::Pressure::Normal => "normal",
            super::Pressure::Warning => "warning",
            super::Pressure::Critical => "critical",
        };
        self.timing
            .push(Event::new("pressure").with("level", level));
    }

    /// The extension `id` was stopped in its call `call`: what
    /// it said is not here, for it may hold words of a file.
    pub(crate) fn timing_extension(&mut self, at: Instant, id: &'static str, call: String) {
        let event = Event::new("extension").with("ext", id);
        self.timing
            .push_at(at, event.with("call", Value::Text(call)));
    }

    /// The bytes the state of `id`'s attendant holds, by its own count, at its turn after the
    /// memory pressure changed.
    pub(crate) fn timing_held(&mut self, id: &'static str, bytes: u64) {
        self.timing
            .push(Event::new("held").with("ext", id).with("bytes", bytes));
    }

    /// A failure in `window`, to the application's log: a refused
    /// opening's, or one that [`Session::refusal_line`] tells.
    fn failure_line(&mut self, window: WindowId, a: Option<u64>, error: &Error) {
        let event = Event::new("document").with("w", window.0).maybe("a", a);
        let event = (event.with("code", error.code)).maybe("cause", cause(error));
        self.timing
            .push_via(Instant::now(), event, Via::Application);
    }

    /// The line of a failure an attendant tells in `window`. An opening that goes on there keeps
    /// its own: its held lines wait for its document.
    pub(crate) fn refusal_line(&mut self, window: WindowId, error: &Error) {
        let a = self.timing.current(window);
        self.failure_line(window, a, error);
    }

    /// An opening ended, then the `open` action's `view` line. Where a command
    /// of the window began it, its action becomes the window's current one here, the newest row, and
    /// ends the one of the document shown until now, in that one's log.
    pub(crate) fn document_line(&mut self, window: WindowId, error: Option<&Error>) {
        if !self.timing.on {
            return;
        }
        let opening = self.timing.opening(window);
        // The opening's held events go to the new document's log, or a refused one's to
        // `application.jsonl`, with its `document` line.
        if let Some(error) = error {
            self.timing.opening_dropped(window);
            self.failure_line(window, opening, error);
            self.timing.end_opening(window, "refused", None);
            return;
        }
        if opening.is_some() {
            (self.timing).end(window, Instant::now(), "overtaken", opening);
        }
        let opened = self.document_route(window);
        self.timing.set_route(window, Some(opened));
        self.timing.opening_shown(window);
        let a = self.timing.current(window);
        let mut event = Event::new("document").with("w", window.0).maybe("a", a);
        if let Some(view) = self.views.get(&window)
            && let Some(open) = view.document.and_then(|id| self.documents.get(&id))
        {
            let hash = open.document.file_hash();
            let hex: String = hash.iter().take(8).map(|b| format!("{b:02x}")).collect();
            event = event
                .maybe("doc", view.document.map(|id| id.0))
                .with("hash", Value::Text(hex))
                .with("bytes", open.document.bytes())
                .with("pages", open.document.page_count())
                .with("hash_ms", open.document.hash_time());
            if let (Some(made), Some(bytes)) = (open.document.made(), open.document.made_bytes()) {
                event = event
                    .with("made", Value::Text(made.id.clone()))
                    .with("made_bytes", bytes)
                    .with("make_ms", made.time);
                for (field, level) in [
                    ("remark_errors", Level::Error),
                    ("remark_warnings", Level::Warning),
                    ("remark_notes", Level::Note),
                ] {
                    event = event.with(field, crate::remarks::count(&open.remarks, level));
                }
            }
        }
        self.timing.push(event);
        if let Some(a) = a {
            self.view_line(window, a, "open");
        }
    }

    /// The kind code of a job: an own code (letters, digits, `.`, `-`, `_`, `:` alone),
    /// which a report's scrub leaves as it is; a space would let a user name cut it.
    pub(super) fn job_kind(kind: Kind) -> &'static str {
        match kind {
            Kind::Plates => "plates",
            Kind::Composite => "composite",
            Kind::Apply => "apply",
            Kind::Opening | Kind::Making => OPENING,
            Kind::Reload => "reload",
            Kind::Meter => "meter",
            Kind::Original => "original",
            Kind::Ground => "ground",
            Kind::Host => "host",
            Kind::Around => "around",
            Kind::Prepare => "prepare",
            Kind::Deeper => "deeper",
            Kind::CommentLayers => "comment-layers",
            Kind::Map => "map",
            Kind::Search => "search",
            Kind::Coverage => "coverage",
            Kind::Differences => "differences",
            Kind::Codes => "codes",
            Kind::Frame => "frame",
            Kind::Geometry => "geometry",
            Kind::Widths => "widths",
            Kind::Letters => "letters",
            Kind::Catch => "catch",
            Kind::Objects => "objects",
            Kind::Memberships => "memberships",
        }
    }

    /// Every kind's code, for the test of their words (`log_rows.rs`).
    #[cfg(test)]
    pub(crate) fn job_kinds() -> Vec<&'static str> {
        // The kinds one after another: a new one does not compile without its place here.
        let next = |kind: Kind| {
            Some(match kind {
                Kind::Plates => Kind::Composite,
                Kind::Composite => Kind::Apply,
                Kind::Apply => Kind::Opening,
                Kind::Opening => Kind::Making,
                Kind::Making => Kind::Reload,
                Kind::Reload => Kind::Meter,
                Kind::Meter => Kind::Original,
                Kind::Original => Kind::Ground,
                Kind::Ground => Kind::Host,
                Kind::Host => Kind::Around,
                Kind::Around => Kind::Prepare,
                Kind::Prepare => Kind::Deeper,
                Kind::Deeper => Kind::CommentLayers,
                Kind::CommentLayers => Kind::Map,
                Kind::Map => Kind::Search,
                Kind::Search => Kind::Coverage,
                Kind::Coverage => Kind::Differences,
                Kind::Differences => Kind::Codes,
                Kind::Codes => Kind::Frame,
                Kind::Frame => Kind::Geometry,
                Kind::Geometry => Kind::Widths,
                Kind::Widths => Kind::Letters,
                Kind::Letters => Kind::Catch,
                Kind::Catch => Kind::Objects,
                Kind::Objects => Kind::Memberships,
                Kind::Memberships => return None,
            })
        };
        std::iter::successors(Some(Kind::Plates), |kind| next(*kind))
            .map(Session::job_kind)
            .collect()
    }
}

/// A full call's page, ppi, way of drawing, smoothing ceiling and the k of its first tile.
///
pub(crate) type FullK = (usize, u32, Drawn, u8, u8);

/// The key of a full k: document, page, ppi and smoothing ceiling.
type FullKey = (DocumentId, usize, u32, u8);

/// The workers' priority classes, each pushed as it starts.
pub type Classes = Arc<Mutex<Vec<&'static str>>>;

/// The names of the milestones a frame shows.
const SHOWN: [&str; 3] = ["shown-first", "shown-screen", "shown-sharp"];

/// What the document surface drew in a frame, from the cell it fills in its paint.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Paint {
    /// The paint's own time, summed over the frame's paints.
    pub ms: Duration,
    pub pieces: usize,
    /// Pieces of its pictures not drawn: wholly outside or under the pictures above.
    pub culled: usize,
    /// Pieces drawn now and not in the surface's previous frame, and their bytes.
    pub fresh: usize,
    pub fresh_bytes: u64,
    pub pictures: usize,
}

/// What a frame's time went to, beside its beginning and end, and what went wrong
/// with it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parts {
    /// When the first event the window got after its last frame came, a move of the hand, a wheel step or
    /// a wake; `None` where the frame followed none.
    pub event: Option<Instant>,
    /// When the renderer began and ended; `None` where it drew nothing.
    pub drawn: Option<(Instant, Instant)>,
    /// The time, a part of what went before `drawn`, in which the scene was brought to the colors of its
    /// displays, and the bytes of the images converted anew; `None` where nothing is converted.
    pub converted: Option<(Duration, usize)>,
    /// The nodes of the accessibility tree's update, in a window drawn past the toolkit since a
    /// program first asked for its tree.
    pub nodes: Option<usize>,
    /// The time the toolkit took before this frame to hand that tree over.
    pub told: Option<Duration>,
    /// The renderer's error, where it refused the frame's picture.
    pub refused: Option<String>,
    /// The window got no picture to draw into, and its surface is set up again; a window of no
    /// size has no surface, and nothing is set up for it.
    pub again: bool,
}

/// The image atlas as the renderer reported it over a frame; `None` where no report is
/// read (no logger of ours, or a message that does not parse).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Atlas {
    pub size: Option<(u32, u32)>,
    pub uploads: Option<u64>,
    pub evicted: Option<u64>,
}

/// The reader of the calling thread's priority class, set once by the application.
static CLASS_READER: OnceLock<fn() -> Option<&'static str>> = OnceLock::new();

/// Whether the composite jobs' threads still read their priority classes: cleared once the
/// `threads` line is written, the classes read at the first composite job alone.
static CLASSES_WANTED: AtomicBool = AtomicBool::new(true);

/// Whether a composite job's threads read their priority classes.
pub(crate) fn classes_wanted() -> bool {
    CLASSES_WANTED.load(Ordering::Relaxed)
}

/// Sets the reader of a thread's priority class; a second call changes nothing.
pub fn set_class_reader(reader: fn() -> Option<&'static str>) {
    let _ = CLASS_READER.set(reader);
}

/// The calling thread's priority class, where the application gave a reader.
pub fn thread_class() -> Option<&'static str> {
    CLASS_READER.get().and_then(|reader| reader())
}

impl Session {
    /// A frame of `window` drawn from `began` to `ended`: its `frame` line, and the
    /// `shown-*` milestones of the window's open action met by a frame begun after them; from
    /// the first frame on, the window's actions end at `shown-sharp`.
    pub fn frame_drawn(
        &mut self,
        window: WindowId,
        (began, ended): (Instant, Instant),
        parts: Parts,
        paint: Option<Paint>,
        atlas: Atlas,
    ) {
        if !self.timing.on || !self.views.contains_key(&window) {
            return;
        }
        let hook = Instant::now();
        let log = self.timing.windows.entry(window).or_default();
        log.frames = true;
        let mut shown = Vec::new();
        let mut a = None;
        let mut done = false;
        if let Some(action) = &mut log.open {
            a = Some(action.a);
            action.frames += 1;
            for ((name, met), was) in SHOWN.iter().zip(action.met).zip(&mut action.shown) {
                if !*was && met.is_some_and(|met| began > met) {
                    *was = true;
                    shown.push((*name, ended.saturating_duration_since(action.start)));
                }
            }
            done = action.shown[2]
                && action
                    .tracker
                    .as_ref()
                    .is_some_and(|tracker| tracker.milestones().settled.is_some());
        }
        let mut event = Event::new("frame")
            .with("w", window.0)
            .maybe("a", a)
            .with("began", Value::Ms(self.timing.ms_at(began)))
            .maybe(
                "event_ms",
                parts
                    .event
                    .map(|event| began.saturating_duration_since(event)),
            )
            .with("frame_ms", ended.saturating_duration_since(began));
        if let Some((from, to)) = parts.drawn {
            event = event
                .with("scene_ms", from.saturating_duration_since(began))
                .with("draw_ms", to.saturating_duration_since(from))
                .with("screen_ms", ended.saturating_duration_since(to));
        }
        if let Some((took, bytes)) = parts.converted {
            event = event.with("color_ms", took).with("color_bytes", bytes);
        }
        event = event
            .maybe("nodes", parts.nodes)
            .maybe("told_ms", parts.told)
            .maybe("refused", parts.refused.map(Value::Text))
            .maybe("surface", parts.again.then_some("again"));
        if let Some(paint) = paint {
            event = event
                .with("paint_ms", paint.ms)
                .with("pieces", paint.pieces)
                .with("culled", paint.culled)
                .with("fresh", paint.fresh)
                .with("fresh_bytes", paint.fresh_bytes)
                .with("pictures", paint.pictures);
        }
        event = event
            .maybe("atlas", atlas.size)
            .maybe("uploads", atlas.uploads)
            .maybe("evicted", atlas.evicted);
        self.timing.push_at(ended, event);
        for (name, ms) in shown {
            if let Some(a) = a {
                self.timing.push_at(
                    ended,
                    Event::new("milestone")
                        .with("w", window.0)
                        .with("a", a)
                        .with("name", name)
                        .with("ms", ms),
                );
                if name == "shown-sharp"
                    && let Some(row) = self.timing.row(window, a)
                {
                    row.shown = Some(ms.as_secs_f64() * 1000.0);
                }
            }
        }
        if done {
            self.timing.end(window, ended, "done", None);
        }
        self.timing.charge(Some(window), hook.elapsed());
    }

    /// A refresh of what `window` shows: `ms` in all, `shown` the shell's making of what
    /// it shows, `set` the surface's taking of it with the pieces it cut and their bytes.
    pub fn refresh_line(
        &mut self,
        window: WindowId,
        (ms, shown, set): (Duration, Duration, Duration),
        (cut, cut_bytes): (usize, u64),
    ) {
        if !self.timing.on {
            return;
        }
        let hook = Instant::now();
        self.timing.push_at(
            hook,
            Event::new("refresh")
                .with("w", window.0)
                .with("ms", ms)
                .with("shown_ms", shown)
                .with("set_ms", set)
                .with("cut", cut)
                .with("cut_bytes", cut_bytes),
        );
        self.timing.charge(Some(window), hook.elapsed());
    }

    /// A pointer event the shell handled: `logged` for a press, a release, a wheel step
    /// and a move while a button is held; any other move is only counted, for the next line's
    /// `moves`. `actions` is [`Timing::actions`] read before the handler: an action begun in
    /// it is the event's `a`.
    pub fn pointer_line(
        &mut self,
        window: WindowId,
        (kind, logged): (&'static str, bool),
        woke: Option<Duration>,
        handler: Duration,
        actions: u64,
    ) {
        if !self.timing.on || !self.views.contains_key(&window) {
            return;
        }
        let hook = Instant::now();
        let made = (self.timing.next_action > actions).then_some(self.timing.next_action);
        let log = self.timing.windows.entry(window).or_default();
        if !logged {
            log.moves += 1;
            return;
        }
        let moves = std::mem::take(&mut log.moves);
        self.timing.push_at(
            hook,
            Event::new("pointer")
                .with("w", window.0)
                .maybe("a", made)
                .with("kind", kind)
                .maybe("woke_ms", woke)
                .with("handler_ms", handler)
                .maybe("moves", (moves > 0).then_some(moves)),
        );
        self.timing.charge(Some(window), hook.elapsed());
    }
}

/// `log.save`: the session's timing log as a file.
pub const LOG_SAVE: CommandId = CommandId::new("log.save");

/// The settings of `log.save`: the file's path, or none (the Window asks by the save dialog).
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveSettings {
    /// Where the log is written, never over a file open in View; left out, the save dialog asks.
    #[serde(default)]
    pub path: Option<String>,
}

/// `log.save`.
pub(crate) struct SaveLog;

impl Command for SaveLog {
    type Settings = SaveSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(LOG_SAVE)
            .application()
            .mcp()
            .menu(MenuPlace::new(MenuId::Help, 1, 1))
            .chord(Chord::new(Mods::PRIMARY.with(Mods::SHIFT), Key::L))
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: SaveSettings) -> Result<NoOutput, Error> {
        let window = cx.window();
        match settings.path {
            Some(path) => {
                let (session, jobs) = cx.session_and_jobs();
                session.save_log(window, PathBuf::from(path), jobs);
            }
            None => {
                let window = window
                    .ok_or_else(|| Error::new("command.window").arg("id", LOG_SAVE.as_str()))?;
                let name = cx.session().file_name("timing", "jsonl");
                cx.request(WindowRequest::SaveFile {
                    window,
                    invocation: Invocation::bare(LOG_SAVE.as_str()),
                    key: "path",
                    name,
                });
            }
        }
        Ok(NoOutput {})
    }
}

impl Session {
    /// Takes the program's id ([`crate::Registrar::program`]).
    pub(crate) fn set_program(&mut self, id: &str) {
        self.program = id.to_string();
    }

    /// The program's id, with which the names of the files it suggests begin.
    pub(crate) fn program(&self) -> &str {
        &self.program
    }

    /// The name suggested for a file of the kind `of` saved now, `<id>-<of>-<time>.<ending>`.
    pub(crate) fn file_name(&self, of: &str, ending: &str) -> String {
        format!(
            "{}-{of}-{}.{ending}",
            self.program,
            stamp(SystemTime::now())
        )
    }
}

/// `YYYYMMDD-HHMMSS` in UTC: the suggested names' stamp.
pub fn stamp(time: SystemTime) -> String {
    let utc = utc(time);
    let digits: String = utc.chars().take(19).filter(char::is_ascii_digit).collect();
    format!(
        "{}-{}",
        digits.get(..8).unwrap_or(""),
        digits.get(8..).unwrap_or("")
    )
}

/// Writes `text` to `path` by a temporary name beside it, then renames it.
/// The scrub of a report's text: the home folder as written, with each
/// `\\` doubled (as JSON writes it) and with `/` for `\\`, becomes `~`; the user name as a whole
/// word (bounded by characters that are not letters or digits), when it has 3 characters or
/// more, becomes `<user>`. The timing log holds no path or name by its design; the scrub keeps
/// a later field or a system message from bringing one into a report. The program's own name
/// ([`PROGRAM`]) standing in a sentence stays whole for a user named as a part of it.
///
/// In a line of the timing log (`{"t":`, as `Event::write` writes it) a string of letters,
/// digits and `.`, `-`, `_`, `:` alone is one of the log's own codes or ids and keeps the
/// name: a user named as one of the log's words would
/// otherwise turn `"event":"view"`, `view.zoom.set` and `ifpdf-view` into `<user>`, and the
/// report's file log would no longer be the disk log. The name still goes from such a line's
/// other strings (a path, a message), and from every other line as above.
pub fn scrub(text: &str, home: &str, user: &str) -> String {
    let mut out = text.to_string();
    if home.chars().count() > 1 {
        let mut forms = vec![
            home.to_string(),
            home.replace('\\', "\\\\"),
            home.replace('\\', "/"),
        ];
        // The longest first, so the doubled form goes whole before its plain prefix.
        forms.sort_by_key(|form| std::cmp::Reverse(form.len()));
        forms.dedup();
        for form in forms {
            out = out.replace(&form, "~");
        }
    }
    if user.chars().count() < 3 {
        return out;
    }
    let mut scrubbed = String::with_capacity(out.len());
    for line in out.split_inclusive('\n') {
        if line.starts_with("{\"t\":") {
            scrub_log_line(line, user, &mut scrubbed);
        } else {
            scrub_word(line, user, &mut scrubbed);
        }
    }
    scrubbed
}

/// The program's name as its logs write it.
const PROGRAM: &str = "ifpdf-view";

/// Whether the `user` at `at` of `text` is a part of [`PROGRAM`] standing as a word of a sentence:
/// between spaces, quotes, brackets or a sentence's marks. In a path or a longer name it is not one,
/// and a user named as the whole of it is not a part.
fn of_the_program(text: &str, at: usize, user: &str) -> bool {
    let word = |start: usize| {
        let Some((before, rest)) = text.split_at_checked(start) else {
            return false;
        };
        let Some(after) = rest.strip_prefix(PROGRAM) else {
            return false;
        };
        let opens = |c: char| c.is_whitespace() || "\"'`([".contains(c);
        let ends = |c: char| c.is_whitespace() || "\"'`)],;:!?".contains(c);
        let after = after.strip_prefix('.').map_or_else(
            || after.chars().next().is_none_or(ends),
            |after| after.chars().next().is_none_or(char::is_whitespace),
        );
        before.chars().next_back().is_none_or(opens) && after
    };
    user != PROGRAM
        && (PROGRAM.match_indices(user)).any(|(from, _)| at.checked_sub(from).is_some_and(word))
}

/// `text` into `out`, the user name as a whole word (bounded by characters that are not letters
/// or digits) written as `<user>`, but for the program's own name ([`of_the_program`]).
fn scrub_word(text: &str, user: &str, out: &mut String) {
    let mut last = 0;
    for (at, _) in text.match_indices(user) {
        let before = text[..at].chars().next_back();
        let after = text[at + user.len()..].chars().next();
        if at < last
            || before.is_some_and(char::is_alphanumeric)
            || after.is_some_and(char::is_alphanumeric)
            || of_the_program(text, at, user)
        {
            continue;
        }
        out.push_str(&text[last..at]);
        out.push_str("<user>");
        last = at + user.len();
    }
    out.push_str(&text[last..]);
}

/// One line of the timing log into `out`: a string of the log's own codes and ids (letters,
/// digits and `.`, `-`, `_`, `:` alone) as it is; the user name out of its other strings by
/// `scrub_word`. A string the line's end cuts runs to that end.
fn scrub_log_line(line: &str, user: &str, out: &mut String) {
    let own = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ':');
    let mut rest = line;
    while let Some(open) = rest.find('"') {
        out.push_str(&rest[..=open]);
        rest = &rest[open + 1..];
        let mut end = rest.len();
        let mut escaped = false;
        for (at, c) in rest.char_indices() {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => {
                    end = at;
                    break;
                }
                _ => {}
            }
        }
        let (inner, after) = rest.split_at(end);
        if inner.chars().all(own) {
            out.push_str(inner);
        } else {
            scrub_word(inner, user, out);
        }
        rest = after;
        if let Some(after) = rest.strip_prefix('"') {
            out.push('"');
            rest = after;
        }
    }
    out.push_str(rest);
}

/// The name a save's end tells its file by.
fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

impl Session {
    /// Saves the timing log to `path` on a job the log holds: a snapshot sharing the
    /// ring's events, formatted and written on the job.
    pub(crate) fn save_log(&mut self, window: Option<WindowId>, path: PathBuf, jobs: &Jobs) {
        let snapshot = self.timing.snapshot();
        let open = self.open_files();
        let name = file_name(&path);
        let handle = jobs.spawn(Job::new(move |stop| {
            write_whole(&open, &path, snapshot.text().as_bytes(), "log.write", stop)
                .map_err(JobError::Failed)?;
            Ok(Box::new(()))
        }));
        self.timing.saves.push((window, name, handle));
    }

    /// Whether a save of the timing log, or of a report's zip, runs.
    pub fn saving(&self) -> bool {
        !self.timing.saves.is_empty() || self.report.saving()
    }

    /// The end of a window's last save: the file's name, or its error (the drawer's line).
    pub fn last_save(&self, window: WindowId) -> Option<&Result<String, Error>> {
        self.timing.saved.get(&window)
    }

    /// The name of the file a window's last save wrote, until [`Session::drop_saved_word`]: the
    /// status bar's word.
    pub fn saved_word(&self, window: WindowId) -> Option<&str> {
        let told = self.timing.told.contains(&window);
        let end = self.last_save(window).filter(|_| told)?;
        end.as_deref().ok()
    }

    /// The status bar's word of a save goes, a command of the person's running in the window;
    /// [`Session::last_save`] stays.
    pub fn drop_saved_word(&mut self, window: WindowId) {
        self.timing.told.remove(&window);
    }

    /// The one end of a window's save: the file's name, never its path, or the error. The
    /// last end wins: an error is the window's message, and a save that succeeds takes back the
    /// message that is the error the save before it ended with, no other. Nothing for a window
    /// that is gone.
    pub(crate) fn end_save(&mut self, window: WindowId, end: Result<String, Error>) {
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        match &end {
            Ok(_) => {
                let last = self.timing.saved.get(&window);
                let last = last.and_then(|end| end.as_ref().err());
                if last.is_some() && view.message() == last {
                    view.message = None;
                }
                self.timing.told.insert(window);
            }
            Err(error) => {
                self.refuse(window, error.clone());
                self.timing.told.remove(&window);
            }
        }
        self.timing.saved.insert(window, end);
        if let Some(log) = self.timing.windows.get_mut(&window) {
            log.changed = true;
            log.generation += 1;
        }
    }

    /// Whether a saved log or another file is being written.
    pub(crate) fn log_saving(&self) -> bool {
        !self.timing.saves.is_empty()
    }

    /// The program's end: waits for the saves still running, by [`crate::jobs::finish`]. A large
    /// copy begun shortly before does not end in that time (a log-out does not wait for more): it
    /// is stopped, and a line in the program's log is all that tells it.
    pub fn finish_saves(&mut self, deadline: Instant) {
        let mut saves = self.take_key_exports();
        saves.extend(self.report.take_saves());
        let logs = std::mem::take(&mut self.timing.saves);
        saves.extend(logs.into_iter().map(|(_, _, handle)| handle));
        crate::jobs::finish(saves, deadline);
    }

    /// Tells the saves running to stop, without a wait: the person has given them up.
    pub fn stop_saves(&self) {
        let logs = self.timing.saves.iter().map(|(_, _, handle)| handle);
        for save in logs.chain(self.report.saves()).chain(self.key_exports()) {
            save.stop();
        }
    }

    /// The window that tells a save's failure since the last call: any, or `window` alone.
    pub(crate) fn take_failed_log(&mut self, window: Option<WindowId>) -> Option<WindowId> {
        (self.timing.failed).take_if(|failed| window.is_none_or(|window| window == *failed))
    }

    /// An extension's own save failed in `window`, which tells the error.
    pub(crate) fn save_failed(&mut self, window: WindowId) {
        self.timing.failed = Some(window);
    }

    /// Takes the ended saves at a poll, each by [`Session::end_save`]. The error of one whose
    /// window is gone, or that was asked for in none, is told in the front window.
    pub(crate) fn poll_saves(&mut self) -> bool {
        let mut changed = false;
        for (window, name, handle) in std::mem::take(&mut self.timing.saves) {
            let Some(result) = handle.try_result() else {
                self.timing.saves.push((window, name, handle));
                continue;
            };
            let end = result.map(|_| name).map_err(|error| error.to_error());
            let window = window.filter(|window| self.views.contains_key(window));
            if end.is_err() {
                self.timing.failed = window.or_else(|| self.windows_by_front().pop());
            }
            match (window, end) {
                (Some(window), end) => self.end_save(window, end),
                (None, Err(error)) => {
                    if let Some(front) = self.timing.failed {
                        self.refuse(front, error);
                    }
                }
                (None, Ok(_)) => {}
            }
            changed = true;
        }
        changed
    }
}

/// A poll's stages.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PollStages {
    pub began: Instant,
    pub apply: Duration,
    pub schedule: Duration,
    pub image: Duration,
    pub image_bytes: u64,
    pub placed: usize,
    pub placed_bytes: u64,
    pub results: usize,
    pub spawned: bool,
}

impl PollStages {
    pub(crate) fn new(began: Instant) -> PollStages {
        PollStages {
            began,
            apply: Duration::ZERO,
            schedule: Duration::ZERO,
            image: Duration::ZERO,
            image_bytes: 0,
            placed: 0,
            placed_bytes: 0,
            results: 0,
            spawned: false,
        }
    }
}

/// A log's bound on disk: the line that would pass it goes to a new file.
pub const LOG_BYTES: u64 = 4 << 20;
/// The logs folder's bound: the least recently modified logs are removed past it.
pub const FOLDER_BYTES: u64 = 64 << 20;
/// Logs, and empty locks whose log is gone, last modified longer ago are removed at a
/// session's start.
const KEEP_FOR: Duration = Duration::from_secs(30 * 86_400);
/// The writer's channel: the interface thread never waits on it.
const CHANNEL: usize = 4096;
/// The writer flushes at least this often.
const FLUSH_EVERY: Duration = Duration::from_secs(1);
/// A refused log is tried again this long after its refusal.
const AGAIN: Duration = Duration::from_secs(30);
/// The writer's end is awaited at most this long: a hung disk does not hang quitting; past it,
/// the writer's thread is left.
const END_WAIT: Duration = Duration::from_secs(2);

/// The file a line goes to: `application.jsonl`, or a document's `<h>.jsonl` by its hash's
/// first 8 bytes. Held events reach a log after later lines: readers sort a disk log
/// by `t`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Target {
    Application,
    Document(u64),
}

impl Target {
    fn stem(self) -> String {
        match self {
            Target::Application => "application".to_string(),
            Target::Document(hash) => format!("{hash:016x}"),
        }
    }
}



#[derive(Clone, Copy, Debug)]
pub(crate) struct Bounds {
    pub log: u64,
    pub folder: u64,
    /// How long after a refusal a log is tried again.
    pub again: Duration,
    /// Opens a log's file, created when it is not there: to append, or (`true`) emptied.
    pub open: fn(&Path, bool) -> std::io::Result<File>,
}

impl Bounds {
    pub(crate) const DEFAULT: Bounds = Bounds {
        log: LOG_BYTES,
        folder: FOLDER_BYTES,
        again: AGAIN,
        open: open_log,
    };
}

/// Opens a log's file to append, or a new or emptied one.
fn open_log(path: &Path, empty: bool) -> std::io::Result<File> {
    if empty {
        File::create(path)
    } else {
        OpenOptions::new().create(true).append(true).open(path)
    }
}

/// What the interface thread sends the writer.
enum Message {
    /// A line for `to`, after `dropped` lines the full channel dropped.
    Line {
        to: Target,
        event: Arc<Event>,
        dropped: u64,
    },
    /// The `log` line every file begins with from now on.
    Header(Box<Event>),
    /// A log no window shows any more: closed, its lock released.
    Release(Target),
    /// Everything sent so far written out, then an answer.
    Flush(mpsc::Sender<()>),
    /// A report's `file-log.jsonl`: after a flush, the target's log files, `.1` then
    /// the current, opened and answered with their lengths; the report's job copies them.
    Copy {
        target: Target,
        answer: mpsc::Sender<Copied>,
    },
}

/// The writer's answer to [`Message::Copy`].
enum Copied {
    /// The log's files, `.1` then the current, each with its length at the flush: the job
    /// copies that much, so it alone writes into the report, and lines written after stay out.
    Files(Vec<(File, u64)>),
    /// This process holds no disk log of the target, or the setting is off.
    NoLog,
    /// The copy failed, by its error's kind.
    Failed(std::io::ErrorKind),
}

/// How an event finds its disk log.
#[derive(Clone, Copy)]
enum Via<'a> {
    /// By its name and its window's route.
    Route,
    /// A `poll` line: to the logs of the documents its touched windows show, else to
    /// `application.jsonl`.
    Touched(&'a [WindowId]),
    /// A refused opening's `document` line.
    Application,
}

/// Where a window's events go.
#[derive(Default)]
enum Route {
    /// `application.jsonl`: no document shown.
    #[default]
    Application,
    Document(u64),
    /// An opening runs: its events wait until its `document` line names the log, at most the
    /// channel's size of them; the document the window still shows keeps its log and its own
    /// events. With none shown every event of the window waits.
    Opening {
        held: Vec<Arc<Event>>,
        shown: Option<u64>,
    },
}

impl Route {
    /// The document whose log the route keeps.
    fn document(&self) -> Option<u64> {
        match self {
            Route::Document(hash) => Some(*hash),
            Route::Opening { shown, .. } => *shown,
            Route::Application => None,
        }
    }
}

/// The interface thread's end of the disk logs' writer: sends never wait, a full channel
/// drops the line and counts it; dropped, it lets the writer write what it holds and waits for
/// its end, at most [`END_WAIT`].
pub(crate) struct Disk {
    sender: Option<mpsc::SyncSender<Message>>,
    /// Lines dropped since the last one sent.
    dropped: u64,
    /// Messages other than lines waiting for room, in order.
    waiting: VecDeque<Message>,
    /// The drops no later line carried, for the writer's end.
    leftover: Arc<AtomicU64>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// The writer's word that it ended.
    done: mpsc::Receiver<()>,
}

impl Disk {



    pub(crate) fn start(
        folder: PathBuf,
        header: Event,
        origin: Instant,
        bounds: Bounds,
        gate: Option<Arc<Barrier>>,
        keep: Arc<AtomicBool>,
    ) -> Disk {
        let (sender, receiver) = mpsc::sync_channel(CHANNEL);
        let leftover = Arc::new(AtomicU64::new(0));
        let writer = Writer::new(folder, header, origin, bounds, keep);
        let left = Arc::clone(&leftover);
        let (ended, done) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("ifpdf-view-logs".to_string())
            .spawn(move || {
                writer.run(&receiver, &left, gate.as_deref());
                let _ = ended.send(());
            })
            .ok();
        Disk {
            sender: thread.is_some().then_some(sender),
            dropped: 0,
            waiting: VecDeque::new(),
            leftover,
            thread,
            done,
        }
    }

    /// Sends the messages waiting for room; whether none waits.
    fn send_waiting(&mut self) -> bool {
        let Some(sender) = &self.sender else {
            self.waiting.clear();
            return true;
        };
        while let Some(message) = self.waiting.pop_front() {
            match sender.try_send(message) {
                Ok(()) => {}
                Err(mpsc::TrySendError::Full(message)) => {
                    self.waiting.push_front(message);
                    return false;
                }
                Err(mpsc::TrySendError::Disconnected(_)) => self.waiting.clear(),
            }
        }
        true
    }

    /// Sends a line for `to`; never waits: with no room it is dropped and counted.
    pub(crate) fn send(&mut self, to: Target, event: &Arc<Event>) {
        if !self.send_waiting() {
            self.dropped += 1;
            return;
        }
        let Some(sender) = &self.sender else {
            return;
        };
        let line = Message::Line {
            to,
            event: Arc::clone(event),
            dropped: self.dropped,
        };
        match sender.try_send(line) {
            Ok(()) => self.dropped = 0,
            Err(mpsc::TrySendError::Full(_)) => self.dropped += 1,
            Err(mpsc::TrySendError::Disconnected(_)) => {}
        }
    }

    /// Sends a message other than a line, in order with the lines; never waits.
    fn tell(&mut self, message: Message) {
        self.waiting.push_back(message);
        self.send_waiting();
    }

    /// Waits at most `wait` until the writer wrote out every line sent before: the tests' and
    /// a report's sync point, never the interface thread's.
    pub(crate) fn sync(&mut self, wait: Duration) -> bool {
        let (answer, answered) = mpsc::channel();
        self.tell(Message::Flush(answer));
        let start = Instant::now();
        while !self.send_waiting() {
            if start.elapsed() > wait {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        answered
            .recv_timeout(wait.saturating_sub(start.elapsed()))
            .is_ok()
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        self.send_waiting();
        self.leftover.fetch_add(self.dropped, Ordering::Relaxed);
        self.sender = None;
        if let Some(thread) = self.thread.take() {
            // A writer that has not ended within the bound is left to the process's end.
            match self.done.recv_timeout(END_WAIT) {
                Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                    let _ = thread.join();
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

/// An open log of the writer: its file, its bytes, the lock it holds.
struct Log {
    file: std::io::BufWriter<File>,
    bytes: u64,
    /// The file holds its header alone, written into an empty file: no line rotates it.
    fresh: bool,
    /// What each line written since the last good flush counts for ([`counts`]), one per line
    /// end: those the buffer still holds are its last.
    pending: Vec<u64>,
    _lock: File,
}

impl Log {
    /// Writes the buffer out; whether it is written whole.
    fn flush(&mut self) -> bool {
        let written = self.file.flush().is_ok();
        if written {
            self.pending.clear();
        }
        written
    }

    /// Closes the log without writing: how many events are lost with its buffer, a line cut in
    /// the middle among them.
    fn abandon(self) -> u64 {
        let (_, rest) = self.file.into_parts();
        let ends = rest.map_or_else(
            |_| self.pending.len(),
            |rest| rest.iter().filter(|byte| **byte == b'\n').count(),
        );
        self.pending.iter().rev().take(ends).sum()
    }
}

/// A log another process holds, or that cannot be written: its lines stay in the ring.
#[derive(Default)]
struct Refused {
    /// When it was refused last: it is tried again [`Bounds::again`] later, at once with none.
    at: Option<Instant>,
    /// The events not on the disk since: the `dropped` line of its return tells them.
    lost: u64,
}

/// How many events a line stands for: a head for none, a `dropped` line for those it counts,
/// any other for itself.
fn counts(event: &Event) -> u64 {
    match event.name {
        "log" => 0,
        "dropped" => event
            .int("lines")
            .and_then(|lines| u64::try_from(lines).ok())
            .unwrap_or(0),
        _ => 1,
    }
}

/// The writer's thread: formats the lines, writes them to their logs within the bounds,
/// takes and keeps each log's lock, and removes old logs.
struct Writer {
    folder: PathBuf,
    bounds: Bounds,
    header: Event,
    origin: Instant,
    /// The setting "Keep Timing Logs of Files", read before each line.
    keep: Arc<AtomicBool>,
    logs: HashMap<Target, Log>,
    /// The logs that cannot be written now.
    refused: HashMap<Target, Refused>,
    /// The last log written: the end's `dropped` line goes there.
    last: Option<Target>,
    line: String,
    flushed: Instant,
}

/// Takes the lock of a log's `stem` in `folder`, without waiting: the open lock file, or `None`
/// when another writer holds it or it cannot be opened.
fn take_lock(folder: &Path, stem: &str) -> Option<File> {
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(folder.join(format!("{stem}.lock")))
        .ok()?;
    lock.try_lock().ok()?;
    Some(lock)
}

/// The stem of a log's file name (`<stem>.jsonl`, `<stem>.1.jsonl`), or of a lock's.
fn log_stem(name: &str) -> Option<&str> {
    let stem = name.strip_suffix(".jsonl")?;
    Some(stem.strip_suffix(".1").unwrap_or(stem))
}

/// Whether a file's last byte is not a line's end: its last line is torn.
fn torn(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut last = [0];
    file.seek(SeekFrom::End(-1)).is_ok() && file.read_exact(&mut last).is_ok() && last != *b"\n"
}

/// A folder's entries: name, bytes, last modified. Each file is asked by its path: on Windows a
/// folder's listing keeps the size a file had when it was last closed.
fn entries(folder: &Path) -> Vec<(String, u64, SystemTime)> {
    let Ok(read) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    read.filter_map(|entry| {
        let entry = entry.ok()?;
        let meta = std::fs::symlink_metadata(entry.path()).ok()?;
        if !meta.is_file() {
            return None;
        }
        let name = entry.file_name().into_string().ok()?;
        Some((name, meta.len(), meta.modified().unwrap_or(UNIX_EPOCH)))
    })
    .collect()
}

impl Writer {
    fn new(
        folder: PathBuf,
        header: Event,
        origin: Instant,
        bounds: Bounds,
        keep: Arc<AtomicBool>,
    ) -> Writer {
        Writer {
            folder,
            bounds,
            header,
            origin,
            keep,
            logs: HashMap::new(),
            refused: HashMap::new(),
            last: None,
            line: String::new(),
            flushed: Instant::now(),
        }
    }

    fn run(
        mut self,
        receiver: &mpsc::Receiver<Message>,
        leftover: &AtomicU64,
        gate: Option<&Barrier>,
    ) {
        let _ = std::fs::create_dir_all(&self.folder);
        self.clean_start();
        if let Some(gate) = gate {
            gate.wait();
        }
        loop {
            let wait = FLUSH_EVERY.saturating_sub(self.flushed.elapsed());
            let message = receiver.recv_timeout(wait);
            self.kept();
            match message {
                Ok(message) => self.take(message),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            if self.flushed.elapsed() >= FLUSH_EVERY {
                self.flush();
            }
        }
        let dropped = leftover.load(Ordering::Relaxed);
        if dropped > 0 {
            let mut event = Event::new("dropped").with("lines", dropped);
            event.t = self.origin.elapsed().as_secs_f64() * 1000.0;
            self.write(self.last.unwrap_or(Target::Application), &event);
        }
        self.flush();
    }

    fn take(&mut self, message: Message) {
        match message {
            Message::Line { to, event, dropped } => {
                if dropped > 0 {
                    let mut line = Event::new("dropped").with("lines", dropped);
                    line.t = event.t;
                    self.write(to, &line);
                }
                self.write(to, &event);
            }
            Message::Header(header) => self.header = *header,
            Message::Release(target) => {
                if let Some(mut log) = self.logs.remove(&target)
                    && !log.flush()
                {
                    let lost = log.abandon();
                    self.refuse(target, lost);
                }
                // The document opened again tries its log at once; what was lost stays counted.
                if let Some(refused) = self.refused.get_mut(&target) {
                    refused.at = None;
                }
            }
            Message::Flush(answer) => {
                self.flush();
                let _ = answer.send(());
            }
            Message::Copy { target, answer } => {
                let _ = answer.send(self.copy(target));
            }
        }
    }

    /// The target's log files, `.1` then the current, opened after a flush with their
    /// lengths then.
    fn copy(&mut self, target: Target) -> Copied {
        if !self.kept() || !self.logs.contains_key(&target) {
            return Copied::NoLog;
        }
        self.flush();
        let stem = target.stem();
        let mut files = Vec::new();
        for rotated in [true, false] {
            let opened = File::open(self.path(&stem, rotated))
                .and_then(|file| Ok((file.metadata()?.len(), file)));
            match opened {
                Ok((length, file)) => files.push((file, length)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Copied::Failed(error.kind()),
            }
        }
        Copied::Files(files)
    }

    /// Whether the setting keeps the logs; off, every log is closed and its lock released.
    fn kept(&mut self) -> bool {
        if self.keep.load(Ordering::Relaxed) {
            return true;
        }
        if !self.logs.is_empty() || !self.refused.is_empty() {
            self.flush();
            self.logs.clear();
            self.refused.clear();
        }
        false
    }

    /// Writes the buffers out. A failure is let be: the buffer keeps its lines, and the next
    /// flush tries again.
    fn flush(&mut self) {
        for log in self.logs.values_mut() {
            log.flush();
        }
        self.flushed = Instant::now();
    }

    fn path(&self, stem: &str, rotated: bool) -> PathBuf {
        self.folder.join(if rotated {
            format!("{stem}.1.jsonl")
        } else {
            format!("{stem}.jsonl")
        })
    }

    /// Refuses a log for [`Bounds::again`], `lost` more events of it not on the disk.
    fn refuse(&mut self, to: Target, lost: u64) {
        let refused = self.refused.entry(to).or_default();
        refused.at = Some(Instant::now());
        refused.lost += lost;
    }

    /// Writes `event`'s line to its log, a new file past the log's bound. A log that cannot be
    /// written is refused: its lines are counted, no lock and no file is tried until
    /// [`Bounds::again`] has passed, then a line tries it once more ([`Writer::come_back`]).
    /// With the setting off, nothing.
    fn write(&mut self, to: Target, event: &Event) {
        if !self.kept() {
            return;
        }
        let counts = counts(event);
        if let Some(refused) = self.refused.get_mut(&to) {
            if refused
                .at
                .is_some_and(|at| at.elapsed() < self.bounds.again)
            {
                refused.lost += counts;
                return;
            }
            if !self.come_back(to, event.t) {
                self.refuse(to, counts);
                return;
            }
        }
        self.line.clear();
        event.write(&mut self.line);
        let length = self.line.len() as u64;
        let rotate = match self.logs.get(&to) {
            Some(log) => !log.fresh && log.bytes + length > self.bounds.log,
            None => {
                if !self.open(to, "") {
                    self.refuse(to, counts);
                    return;
                }
                false
            }
        };
        if rotate && let Err(lost) = self.rotate(to) {
            self.refuse(to, lost + counts);
            return;
        }
        let Some(log) = self.logs.get_mut(&to) else {
            return;
        };
        if log.file.write_all(self.line.as_bytes()).is_err() {
            // A line the writer refused is not in its buffer.
            let lost = self.logs.remove(&to).map_or(0, Log::abandon);
            self.refuse(to, lost + counts);
            return;
        }
        log.pending.push(counts);
        log.bytes += length;
        log.fresh = false;
        self.last = Some(to);
    }

    /// Tries a refused log again: its head and a `dropped` line with what was lost, on the disk
    /// at once. A full disk opens a file and keeps its head in the buffer, so only a good flush
    /// ends the refusal; else the count stays as it was.
    fn come_back(&mut self, to: Target, t: f64) -> bool {
        let lost = self.refused.get(&to).map_or(0, |refused| refused.lost);
        let mut line = String::new();
        if lost > 0 {
            let mut event = Event::new("dropped").with("lines", lost);
            event.t = t;
            event.write(&mut line);
        }
        if !self.open(to, &line) {
            return false;
        }
        if !self.logs.get_mut(&to).is_some_and(Log::flush) {
            if let Some(log) = self.logs.remove(&to) {
                log.abandon();
            }
            return false;
        }
        self.refused.remove(&to);
        true
    }

    /// The header's line.
    fn header_line(&self) -> String {
        let mut line = String::new();
        self.header.write(&mut line);
        line
    }

    /// Opens a log: takes its lock (another process's log is refused), sets the lock's modified
    /// time, appends to its file a header and `after`, a line or nothing (a file that they would
    /// take past the bound is rotated first), then keeps the folder within its bound.
    fn open(&mut self, to: Target, after: &str) -> bool {
        let stem = to.stem();
        let Some(lock) = take_lock(&self.folder, &stem) else {
            return false;
        };
        let _ = lock.set_modified(SystemTime::now());
        let path = self.path(&stem, false);
        let header = self.header_line() + after;
        let had = std::fs::metadata(&path).map_or(0, |meta| meta.len());
        if had > 0
            && had + header.len() as u64 > self.bounds.log
            && std::fs::rename(&path, self.path(&stem, true)).is_err()
        {
            return false;
        }
        let Ok(file) = (self.bounds.open)(&path, false) else {
            return false;
        };
        let bytes = file.metadata().map_or(0, |meta| meta.len());
        // A last line torn, as by a session that ended within it, is ended before the header.
        let header = if bytes > 0 && torn(&path) {
            format!("\n{header}")
        } else {
            header
        };
        let mut file = std::io::BufWriter::new(file);
        if file.write_all(header.as_bytes()).is_err() {
            // Nothing of a file that takes no bytes is written at its drop.
            let _ = file.into_parts();
            return false;
        }
        self.logs.insert(
            to,
            Log {
                file,
                bytes: bytes + header.len() as u64,
                fresh: bytes == 0 && after.is_empty(),
                pending: vec![0; header.matches('\n').count()],
                _lock: lock,
            },
        );
        self.clean_folder();
        true
    }

    /// Rotates a log: its file renamed `<stem>.1.jsonl` (replacing an older one), a new file
    /// begun with the header; then the folder kept within its bound. A failure gives the events
    /// lost with the old file's buffer.
    fn rotate(&mut self, to: Target) -> Result<(), u64> {
        let stem = to.stem();
        let header = self.header_line();
        let (path, rotated) = (self.path(&stem, false), self.path(&stem, true));
        let Some(mut old) = self.logs.remove(&to) else {
            return Err(0);
        };
        if !old.flush() {
            return Err(old.abandon());
        }
        // Closed before the rename: a system may refuse to rename an open file.
        let Log { file, _lock, .. } = old;
        drop(file);
        let created =
            std::fs::rename(&path, &rotated).and_then(|()| (self.bounds.open)(&path, true));
        let Ok(file) = created else {
            return Err(0);
        };
        let mut file = std::io::BufWriter::new(file);
        if file.write_all(header.as_bytes()).is_err() {
            let _ = file.into_parts();
            return Err(0);
        }
        self.logs.insert(
            to,
            Log {
                file,
                bytes: header.len() as u64,
                fresh: true,
                pending: vec![0],
                _lock,
            },
        );
        self.clean_folder();
        Ok(())
    }

    /// Removes a log's files, `<stem>.jsonl` and `<stem>.1.jsonl`, by taking its lock first; the
    /// lock file stays. The bytes removed, or `None` when another writer holds it.
    fn remove_log(&self, stem: &str, names: &[&str]) -> Option<u64> {
        let lock = take_lock(&self.folder, stem)?;
        let mut removed = 0;
        for name in names {
            let path = self.folder.join(name);
            let bytes = std::fs::metadata(&path).map_or(0, |meta| meta.len());
            if std::fs::remove_file(&path).is_ok() {
                removed += bytes;
            }
        }
        drop(lock);
        Some(removed)
    }

    /// A stem this writer holds.
    fn holds(&self, stem: &str) -> bool {
        self.logs.keys().any(|target| target.stem() == stem)
    }

    /// The start's removal: logs last modified over 30 days ago, then empty locks over 30
    /// days old whose lock is free and whose log is gone, then the folder's bound.
    fn clean_start(&mut self) {
        let now = SystemTime::now();
        let old =
            |modified: SystemTime| now.duration_since(modified).is_ok_and(|age| age > KEEP_FOR);
        for (name, _, modified) in entries(&self.folder) {
            if let Some(stem) = log_stem(&name)
                && old(modified)
            {
                self.remove_log(stem, &[&name]);
            }
        }
        let listed = entries(&self.folder);
        for (name, _, modified) in &listed {
            let Some(stem) = name.strip_suffix(".lock") else {
                continue;
            };
            let logged = listed
                .iter()
                .any(|(other, _, _)| log_stem(other) == Some(stem));
            if logged || !old(*modified) {
                continue;
            }
            // Removed while held, so no writer takes the file between the check and the
            // removal.
            if let Some(lock) = take_lock(&self.folder, stem) {
                let _ = std::fs::remove_file(self.folder.join(name));
                drop(lock);
            }
        }
        self.clean_folder();
    }

    /// Keeps the folder within its bound: the least recently modified logs are removed
    /// until it is, never one a writer holds.
    fn clean_folder(&mut self) {
        self.flush();
        let listed = entries(&self.folder);
        let mut total: u64 = listed.iter().map(|(_, bytes, _)| bytes).sum();
        if total <= self.bounds.folder {
            return;
        }
        // Each log by its stem, its files and its newest modification, oldest first.
        let mut logs: Vec<(&str, Vec<&str>, SystemTime)> = Vec::new();
        for (name, _, modified) in &listed {
            let Some(stem) = log_stem(name) else {
                continue;
            };
            match logs.iter_mut().find(|(s, _, _)| *s == stem) {
                Some((_, names, newest)) => {
                    names.push(name);
                    *newest = (*newest).max(*modified);
                }
                None => logs.push((stem, vec![name], *modified)),
            }
        }
        logs.sort_by_key(|(_, _, newest)| *newest);
        for (stem, names, _) in logs {
            if total <= self.bounds.folder {
                break;
            }
            if self.holds(stem) {
                continue;
            }
            if let Some(removed) = self.remove_log(stem, &names) {
                total = total.saturating_sub(removed);
            }
        }
    }
}

impl Timing {
    /// Sends `event` to its disk log, when the session keeps them: the application's own
    /// events to `application.jsonl`, `pressure` and `renderer` there and to every shown
    /// document's log, a window's by its route, a running command's window's held until the
    /// command ran.
    fn route(&mut self, event: &Arc<Event>) {
        if !self.keep() || self.disk.is_none() {
            return;
        }
        match event.name {
            "log" | "window" | "threads" => self.send(Target::Application, event),
            "pressure" | "renderer" => {
                self.send(Target::Application, event);
                for hash in self.shown() {
                    self.send(Target::Document(hash), event);
                }
            }
            _ => {
                let window = match event.fields.first() {
                    Some(("w", Value::Int(w))) => WindowId(u64::try_from(*w).unwrap_or(0)),
                    _ => return self.send(Target::Application, event),
                };
                if let Some((running, held)) = &mut self.command
                    && *running == window
                {
                    hold(held, &mut self.disk, event);
                    return;
                }
                self.route_window(window, event);
            }
        }
    }

    /// Sends a `poll` line to the logs of the documents the windows `touched` show.
    fn route_poll(&mut self, event: &Arc<Event>, touched: &[WindowId]) {
        if !self.keep() || self.disk.is_none() {
            return;
        }
        let mut sent = Vec::new();
        for window in touched {
            if let Some(hash) = self.routes.get(window).and_then(Route::document)
                && !sent.contains(&hash)
            {
                sent.push(hash);
            }
        }
        if sent.is_empty() {
            self.send(Target::Application, event);
        }
        for hash in sent {
            self.send(Target::Document(hash), event);
        }
    }

    /// Sends an event of `window` by its route. While an opening runs over a document, the lines of
    /// its action and of its jobs wait; the others are of the document shown.
    fn route_window(&mut self, window: WindowId, event: &Arc<Event>) {
        let opening = self.opening(window);
        let of_opening = || {
            let a = event.int("a").and_then(|a| u64::try_from(a).ok());
            opening.is_some() && a == opening || event.text("kind") == Some(OPENING)
        };
        match self.routes.get_mut(&window) {
            Some(Route::Opening {
                shown: Some(hash), ..
            }) if !of_opening() => {
                let hash = *hash;
                self.send(Target::Document(hash), event);
            }
            Some(Route::Opening { held, .. }) => hold(held, &mut self.disk, event),
            Some(Route::Document(hash)) => {
                let hash = *hash;
                self.send(Target::Document(hash), event);
            }
            Some(Route::Application) | None => self.send(Target::Application, event),
        }
    }

    fn send(&mut self, to: Target, event: &Arc<Event>) {
        if self.keep()
            && let Some(disk) = &mut self.disk
        {
            disk.send(to, event);
        }
    }

    /// The documents the windows show, each once.
    fn shown(&self) -> Vec<u64> {
        let mut shown = Vec::new();
        for hash in self.routes.values().filter_map(Route::document) {
            if !shown.contains(&hash) {
                shown.push(hash);
            }
        }
        shown
    }

    /// Sets a window's route (`None`: it is closed); a document's log no window shows any more
    /// is released. An opening's held events go by the new route, or to `application.jsonl`
    /// when a new opening replaces it or the window closed.
    fn set_route(&mut self, window: WindowId, route: Option<Route>) {
        let old = match route {
            Some(route) => self.routes.insert(window, route),
            None => self.routes.remove(&window),
        };
        let Some(old) = old else {
            return;
        };
        let document = old.document();
        if let Route::Opening { held, .. } = old {
            let opening = matches!(self.routes.get(&window), Some(Route::Opening { .. }));
            for event in held {
                if opening {
                    self.send(Target::Application, &event);
                } else {
                    self.route_window(window, &event);
                }
            }
        }
        self.release(document);
    }

    /// Releases the log of a document a window has left, unless another one shows it.
    fn release(&mut self, document: Option<u64>) {
        if let Some(hash) = document
            && !self.shown().contains(&hash)
            && let Some(disk) = &mut self.disk
        {
            disk.tell(Message::Release(Target::Document(hash)));
        }
    }

    /// A refused or stopped opening: its held events go to `application.jsonl`, the window's
    /// to the document it still shows.
    fn opening_dropped(&mut self, window: WindowId) {
        let Some(Route::Opening { held, shown }) = self.routes.get_mut(&window) else {
            return;
        };
        let (held, shown) = (std::mem::take(held), *shown);
        self.routes
            .insert(window, shown.map_or(Route::Application, Route::Document));
        for event in held {
            self.send(Target::Application, &event);
        }
    }

    /// The document of an opening is shown: its action is the window's current one, its row the
    /// newest.
    fn opening_shown(&mut self, window: WindowId) {
        let Some(log) = self.windows.get_mut(&window) else {
            return;
        };
        let Some(Opening { action, row }) = log.opening.take() else {
            return;
        };
        log.rows.retain(|held| held.a != action.a);
        log.rows.push_back(row);
        while log.rows.len() > SUMMARIES {
            log.rows.pop_front();
        }
        log.open = Some(action);
        log.changed = true;
        log.generation += 1;
    }

    /// A command starts in `window`: its events wait until it ran, when its route is known.
    fn command_begins(&mut self, window: WindowId) {
        self.command_ran();
        if self.keep() && self.disk.is_some() {
            self.command = Some((window, Vec::new()));
        }
    }

    /// The running command ran: its window's events go by the route it left.
    fn command_ran(&mut self) {
        if let Some((window, held)) = self.command.take() {
            for event in held {
                self.route_window(window, &event);
            }
        }
    }

    /// Sends the `log` line files begin with from now on: at a start, at the setting turned
    /// on, once the workers are known, once the system's name is, once the graphics adapter is, at
    /// another renderer.
    fn send_header(&mut self) {
        let header = self.header();
        if let Some(disk) = &mut self.disk {
            disk.tell(Message::Header(Box::new(header)));
        }
    }

    /// Turns the disk logs on or off: off, the
    /// openings' held events are dropped, and the writer, reading the shared setting, skips
    /// the lines it holds and closes every log, its lock released, with no message.
    fn keep_logs(&mut self, keep: bool) {
        if keep == self.keep() {
            return;
        }
        self.keep.store(keep, Ordering::Relaxed);
        if keep {
            self.send_header();
        } else {
            self.command = None;
            for route in self.routes.values_mut() {
                if let Route::Opening { held, .. } = route {
                    held.clear();
                }
            }
        }
        for log in self.windows.values_mut() {
            log.changed = true;
            log.generation += 1;
        }
    }

    /// Waits at most `wait` until the disk writer wrote out every line sent: for tests.
    pub fn sync_disk(&mut self, wait: Duration) -> bool {
        self.disk.as_mut().is_none_or(|disk| disk.sync(wait))
    }
}

/// Holds an event until its log is known, at most the channel's size: past it, the event
/// is counted into the next `dropped` line, as a line the full channel dropped.
fn hold(held: &mut Vec<Arc<Event>>, disk: &mut Option<Disk>, event: &Arc<Event>) {
    if held.len() < CHANNEL {
        held.push(Arc::clone(event));
    } else if let Some(disk) = disk {
        disk.dropped += 1;
    }
}

/// The first 8 bytes of a document's hash: its log's name.
fn hash_key(hash: &[u8; 32]) -> u64 {
    let mut first = [0; 8];
    first.copy_from_slice(&hash[..8]);
    u64::from_be_bytes(first)
}

impl Session {
    /// Gives the timing log the folder of its disk logs, or takes it away; the writer
    /// starts there, removing old logs first. The shell gives it at start.
    pub fn set_log_folder(&mut self, folder: Option<PathBuf>) {
        self.timing.command = None;
        self.timing.disk = None;
        let Some(folder) = folder else {
            return;
        };
        let header = self.timing.header();
        self.timing.disk = Some(Disk::start(
            folder,
            header,
            self.timing.origin,
            Bounds::DEFAULT,
            None,
            Arc::clone(&self.timing.keep),
        ));
        for window in self.windows.clone() {
            self.timing_follows(window);
        }
    }

    /// The events of `window` go to the log of the document it shows now, which no opening of its
    /// own brought there. An opening under way there goes on: its own events wait for its document,
    /// and refused, it leaves the window with this one.
    pub(crate) fn timing_follows(&mut self, window: WindowId) {
        let now = self.document_key(window);
        if let Some(Route::Opening { shown, .. }) = self.timing.routes.get_mut(&window) {
            let left = std::mem::replace(shown, now);
            self.timing.release(left);
        } else {
            let route = self.document_route(window);
            self.timing.set_route(window, Some(route));
        }
    }

    /// The disk logs' key of the document a window shows.
    fn document_key(&self, window: WindowId) -> Option<u64> {
        let view = self.views.get(&window)?;
        let open = self.documents.get(&view.document?)?;
        Some(hash_key(&open.document.file_hash()))
    }

    /// `log.keep`: the setting "Keep Timing Logs of Files" of every window and of the start
    /// arrangement, marked for the store.
    pub(crate) fn set_keep_logs(&mut self, on: bool) {
        let mut changed = self.start.keep_logs != on;
        self.start.keep_logs = on;
        for frame in self.frames.values_mut() {
            changed |= frame.arrangement.keep_logs != on;
            frame.arrangement.keep_logs = on;
        }
        self.changed |= changed;
        self.timing.keep_logs(on);
    }
}

/// `log.report`: a report as one zip.
pub const LOG_REPORT: CommandId = CommandId::new("log.report");

/// `log.window`: the Timing Log window.
pub const LOG_WINDOW: CommandId = CommandId::new("log.window");

/// `log.window`: no MCP tool, a window means nothing to an MCP client.
pub(crate) struct ShowLog;

impl Command for ShowLog {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(LOG_WINDOW)
            .menu(MenuPlace::new(MenuId::Window, 0, 4))
            .chord(Chord::new(Mods::PRIMARY.with(Mods::SHIFT), Key::T))
    }

    fn run(&self, cx: &mut RunContext<'_>, _settings: NoSettings) -> Result<NoOutput, Error> {
        cx.request(WindowRequest::Show(AppWindow::TimingLog));
        Ok(NoOutput {})
    }
}

/// The settings of `log.report`: the zip's path, or none (the Window asks by the save
/// dialog); whether the window's file goes in, and which file the dialog was about.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReportSettings {
    /// Where the zip is written, never over a file open in View; left out, the save dialog asks.
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub attach: bool,
    /// With `attach`: the mark View gave the window's file when it asked for `path`. The window
    /// showing another file by then refuses the report; left out, the window's file goes.
    #[serde(default)]
    pub file: Option<String>,
}

/// `log.report`: no MCP tool, `attach` copies the person's file; Help's two items are
/// `menu.rs`'s.
pub(crate) struct Report;

impl Command for Report {
    type Settings = ReportSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(LOG_REPORT)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: ReportSettings) -> Result<NoOutput, Error> {
        let window = cx
            .window()
            .ok_or_else(|| Error::new("command.window").arg("id", LOG_REPORT.as_str()))?;
        let (session, jobs) = cx.session_and_jobs();
        let mut file = None;
        let begun = match (&settings.path, &settings.file) {
            (Some(_), Some(file)) if settings.attach && !session.still_shows(window, file) => {
                Err(Error::new("report.attach").arg("reason", "changed"))
            }
            (Some(path), _) => session.report(window, PathBuf::from(path), settings.attach, jobs),
            // A file that cannot go in is refused before the dialog, and the dialog is about the
            // one that can.
            (None, _) if settings.attach => session.attach_path(window).map(|path| {
                file = Some(file_mark(&path));
            }),
            (None, _) => Ok(()),
        };
        // It comes before any job, and is a save's end all the same.
        if let Err(error) = begun {
            session.end_save(window, Err(error.clone()));
            return Err(error);
        }
        if settings.path.is_none() {
            let attach = settings.attach;
            let asked = match file {
                Some(file) => serde_json::json!({ "attach": attach, "file": file }),
                None => serde_json::json!({ "attach": attach }),
            };
            let name = cx.session().file_name("report", "zip");
            cx.request(WindowRequest::SaveFile {
                window,
                invocation: Invocation {
                    id: LOG_REPORT.as_str().to_string(),
                    settings: asked,
                },
                key: "path",
                name,
            });
        }
        Ok(NoOutput {})
    }
}

/// The mark by which `log.report` knows the file at `path` again within this run of View: of the
/// path, so that a version read anew is the same file, and no name of it, for settings are kept.
fn file_mark(path: &Path) -> String {
    let mut hasher = std::hash::DefaultHasher::new();
    std::hash::Hash::hash(path, &mut hasher);
    format!("{:016x}", std::hash::Hasher::finish(&hasher))
}

/// A report's job waits at most this long for the writer's copy of the file log.
const COPY_WAIT: Duration = Duration::from_secs(5);

/// The opened file a report's zip takes: its path, the name it has there and the SHA-256 of
/// what was opened.
struct Attached {
    path: PathBuf,
    name: String,
    hash: [u8; 32],
}

/// What a report's entries need, taken on the interface thread: no event copied or formatted.
/// `log.report`'s zip and the report of a problem share it.
pub struct ReportJob {
    snapshot: Snapshot,
    /// The reported window; none, and the report has no file log and every event of the session.
    window: Option<i64>,
    /// The windows showing its document (or, with none, no document): the ring's file log.
    showing: Vec<i64>,
    target: Target,
    /// The writer's end, when the setting keeps the disk logs.
    sender: Option<mpsc::SyncSender<Message>>,
    keep: bool,

    about: Vec<(&'static str, Value)>,
    /// With `attach`: the opened file; `log.report`'s zip alone takes it.
    attach: Option<Attached>,
    /// The home folder and the user name the scrub takes out.
    pub(crate) home: String,
    pub(crate) user: String,
    /// The files of the program's own log, the older first.
    program: Vec<PathBuf>,
}

/// The most bytes of the program's log a report takes: what one run writes at most.
pub(crate) const PROGRAM_LOG: u64 = 1 << 20;

/// The last `most` bytes of `files`, one after another, from the start of a line; a file that is
/// not there or cannot be read is left out. `None`: nothing of them.
fn last_lines(files: &[PathBuf], most: u64) -> Option<String> {
    use std::io::{Seek as _, SeekFrom};
    // A byte over the bound tells whether the cut falls at the start of a line.
    let mut left = most.saturating_add(1);
    let mut parts = Vec::new();
    for path in files.iter().rev() {
        let read = || -> std::io::Result<Vec<u8>> {
            let mut file = File::open(path)?;
            let length = file.metadata()?.len();
            file.seek(SeekFrom::Start(length.saturating_sub(left)))?;
            let mut bytes = Vec::new();
            file.take(length.min(left)).read_to_end(&mut bytes)?;
            Ok(bytes)
        };
        let Ok(bytes) = read() else {
            continue;
        };
        left = left.saturating_sub(bytes.len() as u64);
        parts.push(bytes);
    }
    parts.reverse();
    let bytes = parts.concat();
    let from = match left {
        0 => bytes.iter().position(|byte| *byte == b'\n')? + 1,
        _ => 0,
    };
    let kept = bytes.get(from..).filter(|kept| !kept.is_empty())?;
    Some(String::from_utf8_lossy(kept).into_owned())
}

impl ReportJob {
    /// The report's entries, scrubbed, in their order: `about.txt`, with a reported
    /// window `file-log.jsonl`, then `session-log.jsonl`, then the end of the program's own log as
    /// `program.log`, where there is one; never the document.
    pub fn entries(&self) -> Result<Vec<(&'static str, Vec<u8>)>, Error> {
        let mut entries = Vec::new();
        fill_report(self, &mut Sink::Entries(&mut entries))?;
        Ok(entries)
    }
}

/// The home folder and the user name of the scrub: `HOME` and `USER`, on Windows
/// `USERPROFILE` and `USERNAME`.
pub fn who() -> (String, String) {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    if cfg!(windows) {
        (var("USERPROFILE"), var("USERNAME"))
    } else {
        (var("HOME"), var("USER"))
    }
}

/// `report.attach` where no document is open, or no window is there to have one.
pub(crate) fn nothing_to_attach() -> Error {
    Error::new("report.attach").arg("reason", "empty")
}

impl Session {
    /// The path a window's document was opened from, for a report's `attach`: a document from
    /// a host's handle refuses it, and so does no document, with a reason of its own.
    pub(crate) fn attach_path(&self, window: WindowId) -> Result<PathBuf, Error> {
        self.views
            .get(&window)
            .and_then(|view| view.document)
            .and_then(|id| self.documents.get(&id))
            .ok_or_else(nothing_to_attach)?
            .path()
            .map(Path::to_path_buf)
            .ok_or_else(|| Error::new("report.attach"))
    }

    /// Whether `window` shows the file of the mark `file` ([`file_mark`]).
    fn still_shows(&self, window: WindowId, file: &str) -> bool {
        (self.attach_path(window)).is_ok_and(|path| file_mark(&path) == file)
    }

    /// `log.report` to `path` on a job the log holds, as a save: its end is the
    /// window's last end.
    pub(crate) fn report(
        &mut self,
        window: WindowId,
        path: PathBuf,
        attach: bool,
        jobs: &Jobs,
    ) -> Result<(), Error> {
        let job = self.report_job(Some(window), attach)?;
        let open = self.open_files();
        let name = file_name(&path);
        let handle = jobs.spawn(Job::new(move |stop| {
            write_report(&job, &open, &path, zip::MAX, stop).map_err(JobError::Failed)?;
            Ok(Box::new(()))
        }));
        self.timing.saves.push((Some(window), name, handle));
        Ok(())
    }

    /// What a report of `window` (or of the session, with none) needs, taken now; with
    /// `attach`, the window's file, which only `log.report`'s zip takes.
    pub fn report_job(&self, window: Option<WindowId>, attach: bool) -> Result<ReportJob, Error> {
        let attach = match (attach, window) {
            (true, Some(window)) => {
                let path = self.attach_path(window)?;
                let open = self.views.get(&window).and_then(|view| view.document);
                let open = open.and_then(|id| self.documents.get(&id));
                open.map(|open| Attached {
                    name: attached_name(&path, &open.document),
                    path,
                    hash: open.document.file_hash(),
                })
            }
            (true, None) => return Err(nothing_to_attach()),
            (false, _) => None,
        };
        let key = window.and_then(|window| self.document_key(window));
        let ordinal = |window: &WindowId| i64::try_from(window.0).unwrap_or(i64::MAX);
        let showing = match window {
            Some(_) => self
                .windows
                .iter()
                .filter(|shown| self.document_key(**shown) == key)
                .map(ordinal)
                .collect(),
            None => Vec::new(),
        };
        let keep = self.timing.keep();
        let sender = self
            .timing
            .disk
            .as_ref()
            .and_then(|disk| disk.sender.clone())
            .filter(|_| keep && window.is_some());
        let (home, user) = who();
        Ok(ReportJob {
            snapshot: self.timing.snapshot(),
            window: window.as_ref().map(ordinal),
            showing,
            target: key.map_or(Target::Application, Target::Document),
            sender,
            keep,
            about: self.about(window),
            attach,
            home,
            user,
            program: self.report_ref().program_logs().to_vec(),
        })
    }



    fn about(&self, window: Option<WindowId>) -> Vec<(&'static str, Value)> {
        const FROM_HEADER: [&str; 9] = [
            "version",
            "commit",
            "engine",
            "system",
            "system_name",
            "arch",
            "cores",
            "memory_mib",
            "keep",
        ];
        let mut about: Vec<(&'static str, Value)> = self
            .timing
            .header()
            .fields
            .into_iter()
            .filter(|(key, _)| FROM_HEADER.contains(key))
            .collect();
        let Some((window, view)) = window.and_then(|w| self.views.get(&w).map(|view| (w, view)))
        else {
            return about;
        };
        about.push(("scale", Value::Num(view.area.scale)));
        about.push(("width", Value::Num(view.area.width)));
        about.push(("height", Value::Num(view.area.height)));
        if let Some(open) = view.document.and_then(|id| self.documents.get(&id)) {
            let hash = open.document.file_hash();
            let hex: String = hash.iter().take(8).map(|b| format!("{b:02x}")).collect();
            about.extend([
                ("doc", Value::Int(view.document.map_or(0, |id| id.0 as i64))),
                ("hash", Value::Text(hex)),
                ("bytes", Value::from(open.document.bytes())),
                ("pages", Value::from(open.document.page_count())),
            ]);
            if self.inks_known(view) {
                about.push(("inks", Value::from(view.inks.list().len())));
            }
            // The file's layers, once its information is gathered.
            if let Some(Ok(layers)) = self.layers_of(window) {
                about.push(("layers", Value::from(layers.items.len())));
            }
        }
        about
    }
}

/// A report's write error, by its kind alone.
fn report_error(kind: std::io::ErrorKind) -> Error {
    failed("report.write", kind)
}

/// A zip's error as a report's: one over the limit has a message of its own, which tells to save
/// the report without the file; a report's names are plain.
fn zip_error(error: ZipError) -> Error {
    match error {
        ZipError::Io(kind) => report_error(kind),
        error => Error::new("report.write").arg("reason", format!("{error:?}")),
    }
}

/// A report's job: the report as one zip of at most `limit` bytes at `target`, written as
/// every save is ([`write_streamed`]).
pub(crate) fn write_report(
    job: &ReportJob,
    open: &OpenFiles,
    target: &Path,
    limit: u64,
    stop: &JobStop,
) -> Result<(), Error> {
    fill_report(
        job,
        &mut Sink::Zip {
            open,
            target,
            limit,
            stop,
        },
    )
}

/// Asks the writer for the target's disk log files; its answer, or none within
/// [`COPY_WAIT`].
fn ask_copy(sender: &mpsc::SyncSender<Message>, target: Target) -> Option<Copied> {
    let (answer, answered) = mpsc::channel();
    let mut message = Message::Copy { target, answer };
    let start = Instant::now();
    loop {
        match sender.try_send(message) {
            Ok(()) => break,
            Err(mpsc::TrySendError::Full(back)) if start.elapsed() < COPY_WAIT => {
                message = back;
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(_) => return None,
        }
    }
    answered
        .recv_timeout(COPY_WAIT.saturating_sub(start.elapsed()))
        .ok()
}

/// Where [`fill_report`] writes: `log.report`'s zip at `target`, of at most `limit`
/// bytes and the one place that ever takes the document, or a report's entries in memory, for the
/// zip of a problem's report.
enum Sink<'a> {
    Zip {
        open: &'a OpenFiles,
        target: &'a Path,
        limit: u64,
        stop: &'a JobStop,
    },
    Entries(&'a mut Vec<(&'static str, Vec<u8>)>),
}

/// Writes a report's entries into `sink`, the logs scrubbed whole, `about.txt` by its
/// values that are texts: its keys, its codes and our own words stay, whatever the user's name.
/// `about.txt`, with a reported window `file-log.jsonl`, then `session-log.jsonl`, and as entries
/// in memory the end of the program's log after them; in `log.report`'s zip, with
/// `attach`, first of all the opened file by [`attached_name`], streamed: `about.txt` tells
/// whether it is still the file opened.
fn fill_report(job: &ReportJob, sink: &mut Sink<'_>) -> Result<(), Error> {
    let scrubbed = |text: &str| scrub(text, &job.home, &job.user).into_bytes();
    let mut file_log = None;
    if job.window.is_some() {
        let copied = match &job.sender {
            Some(sender) => ask_copy(sender, job.target),
            None => None,
        };
        file_log = Some(match copied {
            Some(Copied::Files(files)) => {
                let mut bytes = Vec::new();
                for (file, length) in files {
                    file.take(length)
                        .read_to_end(&mut bytes)
                        .map_err(|error| report_error(error.kind()))?;
                }
                (
                    String::from_utf8_lossy(&bytes).into_owned(),
                    "the file's disk log",
                )
            }
            Some(Copied::Failed(kind)) => return Err(report_error(kind)),
            answer @ (Some(Copied::NoLog) | None) => {
                let showing =
                    |event: &Event| event.int("w").is_some_and(|w| job.showing.contains(&w));
                let from = match (job.keep, job.sender.is_some(), answer.is_some()) {
                    (false, _, _) => "the session's events of its windows: the setting is off",
                    (true, true, false) => {
                        "the session's events of its windows: the disk logs' writer did not answer"
                    }
                    _ => {
                        "the session's events of its windows: this process keeps no disk log of it"
                    }
                };
                (job.snapshot.text_of(showing), from)
            }
        });
    }
    let session_log = match job.window {
        Some(window) => job
            .snapshot
            .text_of(|event: &Event| event.int("w").is_none_or(|w| w == window)),
        None => job.snapshot.text(),
    };
    let mut about = String::new();
    for (key, value) in &job.about {
        let _ = write!(about, "{key}: ");
        match value {
            Value::Text(text) => about.push_str(&scrub(text, &job.home, &job.user)),
            Value::Code(code) => about.push_str(code),
            value => value.write(&mut about),
        }
        about.push('\n');
    }
    if let Some((_, from)) = &file_log {
        let _ = writeln!(about, "file-log.jsonl: {from}");
    }
    let mut logs = Vec::new();
    if let Some((text, _)) = &file_log {
        logs.push(("file-log.jsonl", scrubbed(text)));
    }
    logs.push(("session-log.jsonl", scrubbed(&session_log)));
    let (open, target, limit, stop) = match sink {
        Sink::Entries(entries) => {
            entries.push(("about.txt", about.into_bytes()));
            entries.append(&mut logs);
            if let Some(text) = last_lines(&job.program, PROGRAM_LOG) {
                entries.push(("program.log", scrubbed(&text)));
            }
            return Ok(());
        }
        Sink::Zip {
            open,
            target,
            limit,
            stop,
        } => (*open, *target, *limit, *stop),
    };
    // The document's file, opened and measured before the zip's is made.
    let mut document = None;
    if let Some(attached) = &job.attach {
        let file = File::open(&attached.path).map_err(|error| report_error(error.kind()))?;
        let bytes = (file.metadata()).map_err(|error| report_error(error.kind()))?;
        let texts = logs.iter().map(|(name, text)| (*name, text.len() as u64));
        let entries = texts.chain([
            ("about.txt", about.len() as u64),
            (attached.name.as_str(), bytes.len()),
        ]);
        if zip::stored_length(entries) > limit {
            return Err(zip_error(ZipError::TooLarge));
        }
        document = Some((attached, file));
    }
    write_streamed(open, target, "report.write", stop, |out| {
        let mut zip = Zip::over(out, limit, SystemTime::now());
        let (name, told) = match document {
            Some((attached, mut file)) => {
                use sha2::Digest as _;
                let mut hash = sha2::Sha256::new();
                zip.add_stored(&attached.name, &mut file, |read| hash.update(read))
                    .map_err(zip_error)?;
                let told = if <[u8; 32]>::from(hash.finalize()) == attached.hash {
                    "attached, its SHA-256 matches the opened file's"
                } else {
                    "attached, its SHA-256 differs from the opened file's: the file changed"
                };
                (attached.name.as_str(), told)
            }
            None => ("document.pdf", "not attached"),
        };
        let _ = writeln!(about, "{name}: {told}");
        logs.insert(0, ("about.txt", std::mem::take(&mut about).into_bytes()));
        for (name, text) in &logs {
            zip.add(name, text, Method::Deflate).map_err(zip_error)?;
        }
        zip.end().map(drop).map_err(zip_error)
    })
}

/// The longest extension of a file's name an attachment keeps, bytes.
const EXTENSION_MAX: usize = 16;

/// The attachment's name, never the file's own: `document.pdf` for a PDF, for another
/// format's file, one a PDF was made of among them, `document` with the extension of its
/// `path` where that is a plain word.
fn attached_name(path: &Path, document: &ifpdf_view_document::Document) -> String {
    if document.format().is_none() && document.made().is_none() {
        return "document.pdf".to_string();
    }
    let plain = |word: &&str| {
        (1..=EXTENSION_MAX).contains(&word.len())
            && word.bytes().all(|byte| byte.is_ascii_alphanumeric())
    };
    match path
        .extension()
        .and_then(|word| word.to_str())
        .filter(plain)
    {
        Some(word) => format!("document.{}", word.to_lowercase()),
        None => "document".to_string(),
    }
}

/// The settings of `log.keep`: on or off; left out, it toggles.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeepSettings {
    #[serde(default)]
    pub on: Option<bool>,
}

/// `log.keep`: no MCP tool.
pub(crate) struct KeepLogs;

impl Command for KeepLogs {
    type Settings = KeepSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(LOG_KEEP).menu(MenuPlace::new(MenuId::Help, 1, 2))
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: KeepSettings) -> Result<NoOutput, Error> {
        let session = cx.session();
        let on = settings.on.unwrap_or(!session.timing.keep());
        session.set_keep_logs(on);
        Ok(NoOutput {})
    }

    fn checked(&self, session: &Session, _window: WindowId) -> Option<bool> {
        Some(session.timing.keep())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// the ring's bounds.
    #[test]
    fn the_rings_bounds() {
        let mut timing = Timing::new();
        let cells: Vec<(u32, u32)> = (0..126).map(|i| (i, i)).collect();
        for id in 0..40_000_u64 {
            timing.push(
                Event::new("job")
                    .with("id", id)
                    .with("cells", Value::Cells(cells.clone())),
            );
        }
        assert!(
            timing.held_bytes() <= RING_BYTES,
            "within 8 MiB by its count"
        );
        let events = timing.events();
        assert_eq!(
            events.last().and_then(|e| e.int("id")),
            Some(39_999),
            "the newest kept"
        );
        let dropped = 40_000 - events.len() as u64;
        assert!(dropped > 0);
        assert_eq!(timing.lost(), dropped, "lost counts the dropped");
        assert_eq!(timing.snapshot().header().int("lost"), Some(dropped as i64));

        let mut timing = Timing::new();
        for _ in 0..40_000 {
            timing.push(Event::new("pointer").with("kind", "move"));
        }
        assert!(timing.events().len() <= RING_EVENTS, "at most 32,768 held");
        let dropped = 40_000 - timing.events().len() as u64;
        assert_eq!(timing.lost(), dropped);
        let text = timing.snapshot().text();
        let first = text.lines().next().unwrap_or_default();
        assert!(
            first.contains(&format!("\"lost\":{dropped}")),
            "the save's log line: {first}"
        );
    }

    /// A fresh folder under the system's temporary one.
    fn scratch(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("ifpdf-16-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// The setting on, as a writer's at start.
    fn keeping() -> Arc<AtomicBool> {
        Arc::new(AtomicBool::new(true))
    }

    /// A file's lines, each parsed whole as a JSON object.
    fn json_lines(path: &Path) -> Vec<Json> {
        std::fs::read_to_string(path)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
            .lines()
            .map(|line| match serde_json::from_str::<Json>(line) {
                Ok(json) if json.is_object() => json,
                other => panic!("a whole line: {line} ({other:?})"),
            })
            .collect()
    }

    /// The `.jsonl` files' bytes in a folder.
    fn logs_bytes(folder: &Path) -> u64 {
        entries(folder)
            .iter()
            .filter(|(name, _, _)| name.ends_with(".jsonl"))
            .map(|(_, bytes, _)| bytes)
            .sum()
    }

    /// A `job` line of window `w` with 20 cells, about 200 bytes.
    fn job_line(w: u64, id: u64) -> Arc<Event> {
        let mut event = Event::new("job")
            .with("w", w)
            .with("id", id)
            .with("cells", Value::Cells(vec![(12, 34); 20]));
        event.t = id as f64;
        Arc::new(event)
    }

    /// a log's bound and its rotation, the folder's bound, two writers on one folder,
    /// the 30 days' removal, a torn last line.
    #[test]
    fn the_disk_logs_bounds_rotation_and_two_writers() {
        let folder = scratch("t-d1");
        let bounds = Bounds {
            log: 4096,
            folder: 16_384,
            ..Bounds::DEFAULT
        };
        let header = Timing::new().header();
        let origin = Instant::now();
        let [a, b, c, d] = [0xa1_u64, 0xb2, 0xc3, 0xd4].map(Target::Document);
        let file = |target: Target, rotated: bool| {
            folder.join(if rotated {
                format!("{}.1.jsonl", target.stem())
            } else {
                format!("{}.jsonl", target.stem())
            })
        };
        let mut first = Disk::start(
            folder.clone(),
            header.clone(),
            origin,
            bounds,
            None,
            keeping(),
        );
        for id in 0..30 {
            first.send(a, &job_line(1, id));
        }
        assert!(first.sync(Duration::from_secs(5)));
        assert!(file(a, true).exists(), "the log rotated");
        let current = std::fs::metadata(file(a, false)).unwrap().len();
        assert!(current <= 4096, "the log within 4 KiB: {current}");
        let lines = json_lines(&file(a, false));
        assert_eq!(
            lines[0]["event"], "log",
            "a new file begins with a log line"
        );
        let wall = lines[0]["wall"].as_str().unwrap();
        assert!(
            wall.len() == 24 && wall.as_bytes()[10] == b'T' && wall.ends_with('Z'),
            "a full UTC time: {wall}"
        );
        let ids: Vec<u64> = [file(a, true), file(a, false)]
            .iter()
            .flat_map(|path| json_lines(path))
            .filter_map(|line| line["id"].as_u64())
            .collect();
        assert_eq!(
            ids,
            (0..30).collect::<Vec<_>>(),
            "every line whole in one file"
        );

        // Three more documents' logs take the folder past its bound: the held `a`, least recently
        // modified, stays; of the released `b` and the small `d`, the older `b` goes, its lock
        // kept, and `d` stays.
        std::thread::sleep(Duration::from_millis(20));
        for id in 0..30 {
            first.send(b, &job_line(1, id));
        }
        first.tell(Message::Release(b));
        assert!(first.sync(Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(20));
        for id in 0..2 {
            first.send(d, &job_line(1, id));
        }
        first.tell(Message::Release(d));
        assert!(first.sync(Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(20));
        for id in 0..30 {
            first.send(c, &job_line(1, id));
        }
        assert!(first.sync(Duration::from_secs(5)));
        assert!(
            logs_bytes(&folder) <= 16_384,
            "the folder within its bound: {}",
            logs_bytes(&folder)
        );
        assert!(
            file(a, false).exists() && file(a, true).exists(),
            "a held log stays"
        );
        assert!(
            !file(b, false).exists() && !file(b, true).exists(),
            "the oldest free log goes"
        );
        assert!(file(d, false).exists(), "a newer free log stays");
        assert!(
            folder.join(format!("{}.lock", b.stem())).exists(),
            "its lock stays"
        );
        assert!(file(c, false).exists());

        // A second writer, as a second process's: its cleanup (a folder bound of 0) leaves the
        // first's logs, it cannot take `a`'s lock, and its ring keeps that document's events.
        let tight = Bounds {
            log: 4096,
            folder: 0,
            ..Bounds::DEFAULT
        };
        let second = Disk::start(folder.clone(), header, origin, tight, None, keeping());
        let mut timing = Timing::new();
        timing.disk = Some(second);
        timing.routes.insert(WindowId(2), Route::Document(0xa1));
        for id in 100..110_u64 {
            timing.push(Event::new("job").with("w", 2_u64).with("id", id));
        }
        assert!(timing.sync_disk(Duration::from_secs(5)));
        assert!(first.sync(Duration::from_secs(5)));
        assert!(
            file(a, false).exists() && file(a, true).exists(),
            "its cleanup leaves the first's log"
        );
        for path in [file(a, true), file(a, false)] {
            assert!(
                json_lines(&path)
                    .iter()
                    .all(|line| line["event"] == "log" || line["w"] == 1),
                "the first's lines alone"
            );
        }
        assert_eq!(
            timing
                .events()
                .iter()
                .filter(|event| event.int("w") == Some(2))
                .count(),
            10,
            "the second's ring keeps them"
        );
        drop(timing);
        drop(first);
        let _ = std::fs::remove_dir_all(&folder);

        // The start's removal: logs over 30 days old by their own time, their locks kept; empty
        // locks over 30 days old whose log is gone.
        let folder = scratch("t-d1-days");
        let day = Duration::from_secs(86_400);
        let now = SystemTime::now();
        let made = |name: &str, age: Duration| {
            let path = folder.join(name);
            std::fs::write(&path, if name.ends_with(".jsonl") { "{}\n" } else { "" }).unwrap();
            let file = OpenOptions::new().write(true).open(&path).unwrap();
            file.set_modified(now - age).unwrap();
        };
        made("00000000000000aa.jsonl", day * 31);
        made("00000000000000aa.lock", Duration::ZERO);
        made("00000000000000bb.jsonl", day * 29);
        made("00000000000000cc.lock", day * 29);
        made("00000000000000dd.lock", day * 31);
        let disk = Disk::start(
            folder.clone(),
            Timing::new().header(),
            origin,
            Bounds::DEFAULT,
            None,
            keeping(),
        );
        drop(disk);
        let exists = |name: &str| folder.join(name).exists();
        assert!(
            !exists("00000000000000aa.jsonl"),
            "a log of 31 days removed"
        );
        assert!(
            exists("00000000000000aa.lock"),
            "the 31 days' log's lock kept"
        );
        assert!(exists("00000000000000bb.jsonl"), "a log of 29 days kept");
        assert!(
            exists("00000000000000cc.lock"),
            "an empty lock of 29 days kept"
        );
        assert!(
            !exists("00000000000000dd.lock"),
            "an empty lock of 31 days removed"
        );
        let _ = std::fs::remove_dir_all(&folder);

        // A log whose last line is torn, as by a session that ended within it: the next
        // session's header begins a line of its own.
        let folder = scratch("t-d1-torn");
        let log = Target::Document(0xe5);
        let path = folder.join(format!("{}.jsonl", log.stem()));
        let torn = r#"{"t":1.0,"event":"job","w":1,"#;
        std::fs::write(&path, torn).unwrap();
        let mut disk = Disk::start(
            folder.clone(),
            Timing::new().header(),
            origin,
            Bounds::DEFAULT,
            None,
            keeping(),
        );
        disk.send(log, &job_line(1, 7));
        drop(disk);
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines.len(),
            3,
            "the torn line ended before the header: {text}"
        );
        assert_eq!(lines[0], torn, "the torn line as it was");
        let events: Vec<Json> = lines[1..]
            .iter()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(
            (&events[0]["event"], &events[1]["event"]),
            (&Json::from("log"), &Json::from("job")),
            "the header and the line whole"
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// a writer whose sink is held never makes the sender wait: the lines past the
    /// channel are dropped and counted in a `dropped` line, so are an opening's held events past
    /// the channel's size; the setting turned off reaches the lines it holds and its open logs
    /// with no message; its drop waits at most the bound.
    #[test]
    fn the_disk_writer_never_blocks() {
        let folder = scratch("t-d2");
        let gate = Arc::new(Barrier::new(2));
        let disk = Disk::start(
            folder.clone(),
            Timing::new().header(),
            Instant::now(),
            Bounds::DEFAULT,
            Some(Arc::clone(&gate)),
            keeping(),
        );
        let target = Target::Document(0xd2);
        let (done, ended) = mpsc::channel();
        let sender = std::thread::spawn(move || {
            let mut disk = disk;
            for a in 0..10_000_u64 {
                disk.send(
                    target,
                    &Arc::new(Event::new("pointer").with("w", 1_u64).with("a", a)),
                );
            }
            let _ = done.send(());
            disk
        });
        crate::hang_tests::recv(&ended, "the sends end");
        gate.wait();
        let disk = sender.join().unwrap();
        drop(disk);
        let lines = json_lines(&folder.join(format!("{}.jsonl", target.stem())));
        let kept = lines
            .iter()
            .filter(|line| line["event"] == "pointer")
            .count() as u64;
        let dropped: u64 = lines
            .iter()
            .filter(|line| line["event"] == "dropped")
            .map(|line| line["lines"].as_u64().unwrap())
            .sum();
        assert!(dropped > 0, "a dropped line");
        assert_eq!(kept + dropped, 10_000, "kept and dropped");

        // An opening's events, held until its `document` line names their log: at most the
        // channel's size, the rest counted into the next `dropped` line.
        let mut timing = Timing::new();
        let header = timing.header();
        timing.disk = Some(Disk::start(
            folder.clone(),
            header,
            timing.origin,
            Bounds::DEFAULT,
            None,
            Arc::clone(&timing.keep),
        ));
        let window = WindowId(3);
        let opened = Target::Document(0xd3);
        timing.routes.insert(
            window,
            Route::Opening {
                held: Vec::new(),
                shown: None,
            },
        );
        let over = 10;
        for a in 0..CHANNEL as u64 + over {
            timing.push(Event::new("pointer").with("w", 3_u64).with("a", a));
        }
        let Some(Route::Opening { held, .. }) = timing.routes.get(&window) else {
            panic!("the opening runs");
        };
        assert_eq!(held.len(), CHANNEL, "held at most the channel's size");
        timing.set_route(window, Some(Route::Document(0xd3)));
        assert!(timing.sync_disk(Duration::from_secs(5)));
        let lines = json_lines(&folder.join(format!("{}.jsonl", opened.stem())));
        assert_eq!(
            (lines[1]["event"].as_str(), lines[1]["lines"].as_u64()),
            (Some("dropped"), Some(over)),
            "the overflow counted into the next dropped line"
        );
        drop(timing);

        // The setting turned off while the writer is held with lines queued: it skips them.
        // Turned on, a log opened, then off: the writer closes the log and releases its lock,
        // with no message.
        let keep = keeping();
        let gate = Arc::new(Barrier::new(2));
        let mut disk = Disk::start(
            folder.clone(),
            Timing::new().header(),
            Instant::now(),
            Bounds::DEFAULT,
            Some(Arc::clone(&gate)),
            Arc::clone(&keep),
        );
        let queued = Target::Document(0xd5);
        for id in 0..10 {
            disk.send(queued, &job_line(1, id));
        }
        keep.store(false, Ordering::Relaxed);
        gate.wait();
        assert!(disk.sync(Duration::from_secs(5)));
        let log = folder.join(format!("{}.jsonl", queued.stem()));
        assert!(
            !log.exists(),
            "the queued lines skipped with the setting off"
        );
        keep.store(true, Ordering::Relaxed);
        disk.send(queued, &job_line(1, 10));
        assert!(disk.sync(Duration::from_secs(5)));
        assert!(
            take_lock(&folder, &queued.stem()).is_none(),
            "the open log's lock held"
        );
        keep.store(false, Ordering::Relaxed);
        let start = crate::hang_tests::start();
        while take_lock(&folder, &queued.stem()).is_none() {
            start.check("its lock released with no message");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(json_lines(&log).len(), 2, "its header and its one line");
        drop(disk);

        // A writer held as by a hung disk: its drop returns within the bound and leaves the
        // thread, which the gate then lets end.
        let gate = Arc::new(Barrier::new(2));
        let disk = Disk::start(
            folder.clone(),
            Timing::new().header(),
            Instant::now(),
            Bounds::DEFAULT,
            Some(Arc::clone(&gate)),
            keeping(),
        );
        let (done, ended) = mpsc::channel();
        let dropping = std::thread::spawn(move || {
            drop(disk);
            let _ = done.send(());
        });
        // The writer stays held: only a drop that gives up on it at its bound returns.
        crate::hang_tests::recv(&ended, "the drop returns");
        gate.wait();
        dropping.join().unwrap();
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// A writer without its thread, on `folder`.
    fn writer(
        folder: &Path,
        again: Duration,
        open: fn(&Path, bool) -> std::io::Result<File>,
    ) -> Writer {
        let bounds = Bounds {
            again,
            open,
            ..Bounds::DEFAULT
        };
        let origin = Instant::now();
        Writer::new(
            folder.to_path_buf(),
            Timing::new().header(),
            origin,
            bounds,
            keeping(),
        )
    }

    /// A log's lines from `from` on: each its event's name, and its `id` or its `lines`.
    fn told(path: &Path, from: usize) -> Vec<(String, Option<u64>)> {
        json_lines(path)[from..]
            .iter()
            .map(|line| {
                let number = line["id"].as_u64().or(line["lines"].as_u64());
                (line["event"].as_str().unwrap().to_string(), number)
            })
            .collect()
    }

    /// a log another handle holds takes no line until its time has passed since the
    /// refusal; free by then, it begins with its head and the count of what was lost.
    #[test]
    fn a_refused_log_comes_back() {
        let folder = scratch("comes-back");
        let mut writer = writer(&folder, Duration::from_secs(3600), open_log);
        let to = Target::Document(0xf1);
        let path = folder.join(format!("{}.jsonl", to.stem()));
        let held = take_lock(&folder, &to.stem()).unwrap();
        for id in 0..5 {
            writer.write(to, &job_line(1, id));
        }
        drop(held);
        writer.write(to, &job_line(1, 5));
        writer.flush();
        assert!(!path.exists(), "nothing before its time");
        writer.bounds.again = Duration::ZERO;
        writer.write(to, &job_line(1, 6));
        writer.flush();
        let line = |name: &str, number| (name.to_string(), number);
        assert_eq!(
            told(&path, 0),
            [
                line("log", None),
                line("dropped", Some(6)),
                line("job", Some(6))
            ]
        );
        // The document closed and opened again while its log is refused: tried at once, the
        // count kept.
        let other = Target::Document(0xf2);
        let held = take_lock(&folder, &other.stem()).unwrap();
        writer.bounds.again = Duration::from_secs(3600);
        writer.write(other, &job_line(1, 7));
        drop(held);
        writer.take(Message::Release(other));
        writer.write(other, &job_line(1, 8));
        writer.flush();
        assert_eq!(
            told(&folder.join(format!("{}.jsonl", other.stem())), 0),
            [
                line("log", None),
                line("dropped", Some(1)),
                line("job", Some(8))
            ]
        );
        drop(writer);
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// files that open and take no bytes, as on a full disk: every line lost is counted
    /// once, those in the buffer, those a lost `dropped` line stood for and those of a
    /// document closed meanwhile too, over every return that fails.
    #[test]
    fn a_failed_write_is_counted() {
        static FULL: AtomicBool = AtomicBool::new(true);
        static OPENED: AtomicU64 = AtomicU64::new(0);
        fn open(path: &Path, empty: bool) -> std::io::Result<File> {
            let file = open_log(path, empty)?;
            if !FULL.load(Ordering::Relaxed) {
                return Ok(file);
            }
            OPENED.fetch_add(1, Ordering::Relaxed);
            // A file open to read alone fails each write.
            File::open(path)
        }
        let folder = scratch("failed-write");
        let mut writer = writer(&folder, Duration::from_secs(3600), open);
        let [to, closed] = [0xf3, 0xf4].map(Target::Document);
        let path = |to: Target| folder.join(format!("{}.jsonl", to.stem()));

        for id in 0..3 {
            writer.write(closed, &job_line(2, id));
        }
        writer.take(Message::Release(closed));

        // Past the buffer's 8 KB, so a write fails; the full channel told of 7 lines within.
        for id in 0..60 {
            let dropped = if id == 1 { 7 } else { 0 };
            let event = job_line(1, id);
            writer.take(Message::Line { to, event, dropped });
        }
        assert!(
            writer.refused.contains_key(&to),
            "the buffer passed its size"
        );
        let first = OPENED.load(Ordering::Relaxed);
        writer.bounds.again = Duration::ZERO;
        for id in 60..62 {
            writer.write(to, &job_line(1, id));
        }
        assert_eq!(
            OPENED.load(Ordering::Relaxed) - first,
            2,
            "two returns that fail"
        );
        FULL.store(false, Ordering::Relaxed);
        for (to, id) in [(to, 62), (closed, 3)] {
            writer.write(to, &job_line(1, id));
        }
        writer.flush();
        let line = |name: &str, number| (name.to_string(), number);
        assert_eq!(
            told(&path(to), 0),
            [
                line("log", None),
                line("dropped", Some(62 + 7)),
                line("job", Some(62))
            ]
        );
        assert_eq!(
            told(&path(closed), 0),
            [
                line("log", None),
                line("dropped", Some(3)),
                line("job", Some(3))
            ]
        );
        drop(writer);
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// The folder's sizes are the files' own while a writer holds them open. Only on Windows
    /// can this fail, where a folder's listing keeps an open file's old size; on macOS and
    /// Linux it holds by either way of asking.
    #[test]
    fn a_held_logs_size_is_its_own() {
        let folder = scratch("held-size");
        let mut file = open_log(&folder.join("aa.jsonl"), false).unwrap();
        for lines in 1..=3 {
            file.write_all(&[b'\n'; 1000]).unwrap();
            assert_eq!(logs_bytes(&folder), lines * 1000);
        }
        drop(file);
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// for a user named `file`, `about.txt` keeps our own words, and a value that is a text
    /// is scrubbed.
    #[test]
    fn the_scrub_keeps_abouts_own_words() {
        use crate::problem::tests::Scratch;
        use crate::problem::zip_tests::system_unzip;
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        let window = session.open_window();
        let mut job = session.report_job(Some(window), false).unwrap();
        job.user = "file".to_string();
        job.about.push(("file", Value::Code("the file")));
        job.about
            .push(("note", Value::Text("kept by file".to_string())));
        let source = Scratch::new("scrub-source.pdf");
        std::fs::write(&source.0, b"a file").unwrap();
        job.attach = Some(Attached {
            path: source.0.clone(),
            name: "document.pdf".to_string(),
            hash: [0; 32],
        });
        let zip = Scratch::new("scrub.zip");
        let stop = JobStop::new();
        write_report(&job, &session.open_files(), &zip.0, zip::MAX, &stop).unwrap();
        let saved = String::from_utf8(system_unzip(&zip.0, "about.txt")).unwrap();
        let entries = job.entries().unwrap();
        let sent = std::str::from_utf8(&entries[0].1).unwrap();
        for about in [saved.as_str(), sent] {
            let line = |key: &str| about.lines().find_map(|line| line.strip_prefix(key));
            assert_eq!(line("file: "), Some("the file"), "{about}");
            assert_eq!(line("note: "), Some("kept by <user>"), "{about}");
            assert!(
                line("file-log.jsonl: the session's events of its windows").is_some(),
                "{about}"
            );
        }
        assert!(
            saved.ends_with(
                "\ndocument.pdf: attached, its SHA-256 differs from the opened file's: the file \
                 changed\n"
            ),
            "{saved}"
        );
    }

    /// The paths of several files stay out of an action's line as the path of one does, and leave
    /// no empty list behind.
    #[test]
    fn an_action_tells_no_path() {
        let told = |paths: Json| settings(&serde_json::json!({ "at": paths, "page": 2 }));
        let one = told(serde_json::json!("/a.pdf"));
        assert_eq!(one, Some(serde_json::json!({ "page": 2 })));
        assert_eq!(told(serde_json::json!(["/a.pdf", "/b.pdf"])), one);
    }

    #[test]
    fn utc_times() {
        let at = UNIX_EPOCH + Duration::from_millis(951_782_400_123);
        assert_eq!(utc(at), "2000-02-29T00:00:00.123Z");
        assert_eq!(utc(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
    }
}
