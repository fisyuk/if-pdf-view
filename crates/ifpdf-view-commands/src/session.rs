//! The session and the run context. The session is the headless
//! state commands act on: its windows with their views, the open documents, the host "files on a
//! disk" and the jobs it started. The run context gives a running command the session, the window
//! it runs in, requests to the Window and jobs.
//!
//! Jobs belong to the session: each is tagged with its window and that window's generation of its
//! kind, of pictures or of openings. [`Session::poll`] applies the finished ones on the calling
//! thread, drops a stopped or superseded one, and starts the pictures the views need: one picture
//! and one opening in flight per window. A change of page or of ppi stops the picture in flight
//! only; a new opening, `view.draw.stop` and closing stop both. A file is read, and a PDF of it
//! made, apart from the workers that draw. A window asks no picture for the first [`READING`] of a
//! reading, which an ordinary file is over by; from then on the document shown is drawn, read and
//! searched as before, until the other one comes. Applying an
//! opening raises the picture generation; a change that keeps page and ppi stops nothing. The
//! renderer's `size` and `raster`, called on the calling thread, run under a panic border: a panic
//! is a refusal of the page.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::Duration;

use ifpdf_host::Cancel;
use ifpdf_view_document::{
    ColorFacts, ColorWalk, Document, Guard, NotOpened, Tilt, WalkEnd, WalkStop, refused,
};
use ifpdf_view_drawing::{
    CUT_PAGE_BYTES, DrawError, FREED_AT_ONCE, FoundBeside, InkKind, KEPT_BYTES, Kept, KeptCounts,
    LayerChoice, OVERVIEW, PictureProfile, Render, ShownInks, TILE_CACHE_BYTES, TileCache,
    TileStore, ViewImage, output_key, overview, plates_key,
};
use ifpdf_view_host::disk::DiskHost;
use ifpdf_view_host::watch::Look;
use ifpdf_view_host::{
    Digest, DocumentInfo, Documents, Handle, HostError, InkDefinition, Resources, Stop, VersionTag,
};

use crate::Error;
use crate::around::{Around, RestOrder};
use crate::arrangement::Arrangement;
use crate::display::Display;
use crate::extension::{Check, Invocation, PanelContext, PanelSpec, Text};
use crate::history::Spot;
use crate::info::InfoState;
use crate::inks::Inks;
use crate::jobs::{Job, JobError, JobHandle, JobResult, JobStop, Jobs, Wake, panic_message};
use crate::methods::{MethodName, Methods};
use crate::navigator::NAVIGATOR;
use crate::prepare::{Ended, PREPARE_CALLS, PREPARE_MARK, PREPARE_SIDE, Prepare};
use crate::remarks::Remark;
use crate::split::{CallRule, Estimate, Marks};
use crate::tabs::{RowId, Rows};
use crate::texts::Texts;
use crate::units::Units;
use crate::view::{
    Coming, DocumentId, DrawState, Ground, Held, Keep, Loose, Need, Orientation, Overview,
    PictureOf, View, Zoom, apply, asked, contains,
};

/// The commands the registry refuses while their window waits for its level, beside the
/// view's own changes (zoom, pan, page, turn) the session refuses itself: the layers and inks
/// shown, and the tools' actions on the page. An id ending in `.` names every command under it.
/// View's own commands alone, as every command passes the one registry (principle 4): an
/// extension's says it of itself ([`ifpdf_view_extension::CommandDecl::refused_waiting`]).
pub(crate) const REFUSED_WAITING: &[&str] = &[
    "layer.",
    "profiles.used",
    "ink.visible",
    "ink.alone",
    "ink.alone.next",
    "ink.alone.previous",
    "ink.all",
    "ink.black",
    "meter.point",
    "meter.area",
    "notes.show",
    "omitted.show",
    "remarks.show",
    "repaired.show",
    "repeat.on",
    "tool.deeper",
    "view.link",
    "view.link.mirror",
    "view.link.point",
    "view.link.points.clear",
    "view.link.turn",
];

#[path = "area.rs"]
pub(crate) mod area;
#[path = "attend.rs"]
pub(crate) mod attend;
#[path = "barcodes.rs"]
pub(crate) mod barcodes;
#[path = "breaks.rs"]
pub(crate) mod breaks;
#[path = "canvas.rs"]
pub(crate) mod canvas;
#[path = "catch.rs"]
pub(crate) mod catch;
#[path = "changed.rs"]
pub(crate) mod changed;
#[path = "comment_pass.rs"]
pub(crate) mod comment_pass;
#[path = "comments.rs"]
pub(crate) mod comments;
#[cfg(test)]
#[path = "../tests/counting/mod.rs"]
pub(crate) mod counting;
#[path = "curve.rs"]
pub(crate) mod curve;
#[path = "debug.rs"]
pub(crate) mod debug;
#[path = "deeper.rs"]
pub(crate) mod deeper;
#[path = "differences.rs"]
pub(crate) mod differences;
#[path = "edges.rs"]
pub(crate) mod edges;
#[path = "ended.rs"]
mod ended;
#[path = "file_question.rs"]
pub(crate) mod file_question;
#[path = "file_shares.rs"]
pub(crate) mod file_shares;
#[path = "flexo.rs"]
pub(crate) mod flexo;
#[path = "geometry.rs"]
pub(crate) mod geometry;
#[path = "given.rs"]
pub(crate) mod given;
#[path = "held_frame.rs"]
pub(crate) mod held_frame;
#[path = "key_sets.rs"]
pub(crate) mod key_sets;
#[path = "letters.rs"]
pub(crate) mod letters;
#[path = "linked.rs"]
pub(crate) mod linked;
#[path = "memory.rs"]
pub(crate) mod memory;
#[path = "meter.rs"]
pub(crate) mod meter;
#[path = "misregistration.rs"]
pub(crate) mod misregistration;
#[path = "modes.rs"]
pub(crate) mod modes;
#[path = "object_profiles.rs"]
pub(crate) mod object_profiles;
#[path = "objects.rs"]
pub(crate) mod objects;
#[path = "omitted.rs"]
pub(crate) mod omitted;
#[path = "open_files.rs"]
pub(crate) mod open_files;
#[path = "originals.rs"]
pub(crate) mod originals;
#[path = "overlaps.rs"]
pub(crate) mod overlaps;
#[path = "paints_out.rs"]
pub(crate) mod paints_out;
#[path = "panel_window.rs"]
pub(crate) mod panel_window;
#[path = "panes.rs"]
pub(crate) mod panes;
#[path = "pass.rs"]
pub(crate) mod pass;
#[path = "picture.rs"]
pub(crate) mod picture;
#[path = "places.rs"]
pub(crate) mod places;
#[path = "quality.rs"]
pub(crate) mod quality;
#[path = "remake.rs"]
mod remake;
#[path = "repeat.rs"]
pub(crate) mod repeat;
#[path = "rows.rs"]
pub(crate) mod rows;
#[path = "schedule.rs"]
pub(crate) mod schedule;
#[path = "search.rs"]
pub(crate) mod search;
#[path = "settings.rs"]
pub(crate) mod settings;
#[path = "simulation.rs"]
pub(crate) mod simulation;
#[path = "smoothing.rs"]
pub(crate) mod smoothing;
#[path = "sums.rs"]
pub(crate) mod sums;
#[path = "swap.rs"]
pub(crate) mod swap;
#[path = "thumbnails.rs"]
pub(crate) mod thumbnails;
#[path = "timing.rs"]
pub mod timing;
#[path = "toolbar.rs"]
pub(crate) mod toolbar;
#[path = "trial.rs"]
pub(crate) mod trial;
#[path = "turn.rs"]
pub(crate) mod turn;

use file_shares::{FileShares, Hold, Stopper, Weighs};
use given::Opening;
use schedule::{raise_composite, raise_picture};
use timing::{CallLog, JobLog, PollStages, Timing};



pub(crate) const QUICK_FIRST: bool = true;

/// Whether a need's first picture is asked rough: one that may miss fine details, sooner
/// than the exact one after it.
const ROUGH_FIRST: bool = true;

/// A reduction in flight: the document, the page, the frame repeated and the angle it is of, and the
/// image it reads.
struct OverviewJob {
    of: (
        Option<DocumentId>,
        usize,
        Option<ifpdf_view_drawing::Repeat>,
        Tilt,
    ),
    source: Weak<ViewImage>,
    handle: JobHandle,
}

/// A window of the session; the Window crate maps it to its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowId(pub u64);

/// Where an opening takes its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A local path, registered with the disk host inside the opening job.
    Path(PathBuf),
    /// A handle of the session's disk host.
    Handle(Handle),
}

/// The system's memory pressure, as the application's adapter reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pressure {
    #[default]
    Normal,
    Warning,
    Critical,
}

/// What a warning of memory pressure leaves the tile cache: 1 GiB, every machine's cache before
/// Unlimited.
const WARNED_BYTES: u64 = 1 << 30;

/// The most bytes of pictures all hidden tabs keep together.
const HIDDEN_BYTES: u64 = 256 << 20;

/// How long the document shown stands still while a file is read in its place: an ordinary file is
/// read by then, and no picture is begun to be thrown away.
pub(crate) const READING: Duration = Duration::from_millis(100);

/// The limit of each document's kept store and of their sum: a quarter of the
/// machine's `memory`, `KEPT_BYTES` when it is unknown.
fn kept_limit(memory: Option<u64>) -> u64 {
    memory.map_or(KEPT_BYTES, |bytes| bytes / 4)
}

/// The least the files beside a long one leave the kept stores, in bytes.
const STORES_LEAST: u64 = 1 << 30;

/// The kept stores' limit `quarter` beside files of `long` bytes ([`FileShares::long_bytes`]), 0
/// where none is a long one: these, the stores and the tiles take a half of the `memory` together.
///
fn kept_beside(quarter: u64, memory: Option<u64>, long: u64) -> u64 {
    let Some(memory) = memory.filter(|_| long > 0) else {
        return quarter;
    };
    let left = (memory / 2).saturating_sub(long.saturating_add(settings::TILES_LEAST));
    quarter.min(left.max(STORES_LEAST))
}

/// The working memory the level's calls at once may hold on a machine of `memory` bytes.
fn prepare_share(memory: Option<u64>) -> u64 {
    memory.map_or(crate::prepare::PREPARE_CALL_BYTES, |bytes| bytes / 8)
}

/// The sides of a page's raster at a ppi, the sheet that all of the page stands by in a window,
/// and which row of it the page stands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageSheet {
    pub sides: (u32, u32),
    /// The page stands on the bottom row, as the engine draws it; a page of a format's file stands
    /// on the top one.
    pub bottom: bool,
}

impl PageSheet {
    /// The sheet of a raster of `sides` of a page of `document`.
    fn of(document: &Document, sides: (u32, u32)) -> PageSheet {
        PageSheet {
            sides,
            bottom: on_bottom_row(document),
        }
    }
}

/// Whether a page of `document` stands on the bottom row of its raster, as the engine draws it; a
/// page of a format's file stands on the top one.
fn on_bottom_row(document: &Document) -> bool {
    document.format().is_none()
}

/// A sheet asked for and what it is of; `None` where the engine gave none.
type KeptSheet = ((DocumentId, usize, u32, Tilt), Option<PageSheet>);

/// The version of a file that a window shows, as an append names it ([`Session::base`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Base {
    pub handle: Handle,
    pub version: VersionTag,
    /// Its length: where the addition begins.
    pub length: u64,
}

/// An open document.
struct Open {
    document: Document,
    /// Its hold on the share of the memory its file's bytes take.
    hold: Hold,
    /// The profile its pictures are shown through.
    picture: PictureProfile,
    kept: Kept,
    /// The split rule's marks, forgotten with the document.
    marks: Marks,
    /// What it was opened by, and is opened again by.
    source: Source,
    /// Its handle, by which the host is asked of it.
    handle: Handle,
    /// The documents this one was made anew from, and those it was before its area was turned
    /// ([`area`]), one after another, the last one last ([`attend::News::Opened`]).
    anew_of: Vec<DocumentId>,
    /// The file no save replaces: the disk host's, whether a path or a handle opened it.
    file: Option<PathBuf>,
    /// The path the disk cache next to the file goes by; none for a host's document, and where the
    /// opening did not learn it in time.
    beside: Option<PathBuf>,
    /// The version of the file it shows, or another one found to hold the same bytes
    /// ([`changed`]).
    version: Look,
    /// The remarks about it ([`crate::remarks`]): what the maker of a made PDF says of it, errors
    /// first; of any other View's own warnings, once its information has arrived.
    remarks: Vec<Remark>,
    /// The words of the strip over its pages: it is seen through a profile that is not the file's, and
    /// its colors may no longer match by it. Made with its warnings alone.
    foreign: Option<Text>,
    /// What the person answered about it ([`file_question`](file_question)): given to every
    /// making of it from then on, kept nowhere else.
    answer: Option<serde_json::Value>,
    /// What the maker of a made PDF asks about its file, its own JSON; of a document of pages what its
    /// reader put there ([`ifpdf_view_extension::Sheets::about`]).
    about: Option<serde_json::Value>,
    /// The file as its format's reader described it, where its pages are a reader's.
    reader: Option<Arc<crate::guest::ReaderFile>>,
    /// The ring's calls' growth of the kept store, summed since the opening.
    around_grown: u64,
    /// The bytes of the ring's tiles queued to disk since the opening.
    around_bytes: u64,
    /// A ring call would have passed the disk cap: the ring stops for the document.
    around_capped: bool,
    /// The level's calls at rest's growth of the kept store, summed since the opening.
    ///
    prepare_grown: u64,
    /// The bytes of the level's tiles queued to disk since the opening.
    prepare_bytes: u64,
    /// The level reached the disk share: it ends for the document.
    prepare_capped: bool,
    /// The map's calls' growth of the kept store, summed since the opening.
    map_grown: u64,
    /// The largest growth of the kept store by one map call since the opening.
    map_grown_most: u64,
    /// The bytes of the map's tiles queued to disk since the opening.
    map_bytes: u64,
    /// A map call would have passed the map's disk share: past it the map pins only.
    map_capped: bool,
    /// The number the ways of Simulate Misregistration are drawn from, for every window of the
    /// document: 0 at first, the next with Shift Again. A document
    /// made anew has that of the one before it.
    seed: u32,
    /// The barcodes found on its pages.
    codes: barcodes::Codes,
    /// The die lines read on its pages, by page and ink, the last [`repeat::DIES`].
    ///
    dies: Vec<repeat::KeptDie>,
    /// The tree of each page's forms, as Objects read it.
    layouts: HashMap<usize, objects::Kept>,
    /// The files each extension holds with it, by its id ([`Session::hold_files`]).
    held: HashMap<&'static str, Vec<PathBuf>>,
    /// Each page's sides, read when Pages first shows them.
    sides: thumbnails::Sides,
    /// When it came into its window: its pictures in small wait for its information from then.
    ///
    came: std::time::Instant,
    /// Its pages in small.
    small: thumbnails::Small,
    /// What is known of the embedded profiles of its CMYK objects.
    profiles: object_profiles::Known,
    /// The walk of its pages for the warnings of its colors, while pages are left to walk.
    walking: Option<Walking>,
    /// A walk of its pages was begun, or found none to walk: it is made once, for which colors and
    /// profiles stand where does not depend on the simulation profile.
    walk_made: bool,
    /// What the walk told, once it ended.
    walked: Option<Arc<ColorFacts>>,
}

/// The walk of a document's pages.
struct Walking {
    document: Document,
    walk: Arc<ColorWalk>,
    /// The pages done, however the jobs that walked them ended: what each job gave. Millions of
    /// pages are neither copied nor freed on the interface's thread.
    done: Vec<WalkedPages>,
}

/// The pages a job of a walk has walked.
type WalkedPages = Arc<Vec<(u32, WalkEnd)>>;

/// The walk in flight, the session's one.
struct WalkJob {
    document: DocumentId,
    /// The [`plates_key`] it reads the profiles it finds by.
    output: Option<[u8; 32]>,
    handle: JobHandle,
    log: JobLog,
    stop: Arc<WalkStop>,
    /// No page begins any more: the one begun first may run on, on one core.
    gave_way: bool,
}

/// What a walk's job gives: the pages it has walked, and once none is left what they tell.
struct Walked {
    pages: WalkedPages,
    facts: Option<(ColorFacts, object_profiles::Walked)>,
}

impl Open {
    /// The path it was opened from; none for a host's handle.
    fn path(&self) -> Option<&Path> {
        match &self.source {
            Source::Path(path) => Some(path),
            Source::Handle(_) => None,
        }
    }

    /// Takes the document's information, `info`, with the profiles read by it, and tells whether
    /// pages are to be walked for the warnings: once, whatever the simulation profile is after.
    fn take_info(
        &mut self,
        info: &ifpdf_view_document::FileInfo,
        profiles: object_profiles::Gathered,
    ) -> bool {
        self.profiles.set_read(profiles);
        if std::mem::replace(&mut self.walk_made, true) {
            return false;
        }
        // Made by the job that read the information.
        let walk = self.document.color_walk(info);
        self.walking = walk
            .filter(|walk| !walk.chosen().is_empty())
            .map(|walk| Walking {
                document: self.document.clone(),
                walk,
                done: Vec::new(),
            });
        self.walking.is_some()
    }
}

/// What the gathering of a document's information gives.
type GatheredInfo = (
    Arc<ifpdf_view_document::FileInfo>,
    object_profiles::Gathered,
);

/// The one gathering spawned.
struct InfoJob {
    document: DocumentId,
    /// The [`plates_key`] it gathers by: which inks get nothing depends on it.
    output: Option<[u8; 32]>,
    handle: JobHandle,
    log: JobLog,
}

/// The information gathered before its version is shown ([`Way::Version`]), with the profiles read
/// by it.
pub(crate) struct Arrived {
    pub state: InfoState,
    pub profiles: object_profiles::Gathered,
}

/// Where an opening looks for the disk cache next to its file.
#[derive(Clone)]
pub(crate) struct Beside {
    disk: Arc<DiskHost>,
    store: Option<TileStore>,
}

impl Beside {
    /// What lies next to the file of `handle`; the job's thread waits two seconds at most.
    fn look(&self, handle: &Handle, document: &Document, stop: &JobStop) -> Option<FoundBeside> {
        let (store, file) = (self.store.as_ref()?, self.disk.path(handle)?);
        store.look(&file, document.hash(), || stop.is_stopped())
    }
}

/// What an opening job gives.
pub(crate) struct Opened {
    pub name: String,
    /// The document's handle, which the host's resources are asked for.
    pub handle: Handle,
    /// The version of the file it was made of.
    pub version: Look,
    pub document: Document,
    /// Its hold on the share of the memory its file's bytes take.
    pub hold: Hold,
    pub picture: PictureProfile,
    pub kept: Kept,
    /// What lies next to the file of the disk cache.
    pub beside: Option<FoundBeside>,
    /// What the maker of a made PDF says of it, errors first ([`crate::remarks`]); empty for any
    /// other, whose warnings come with its information.
    pub remarks: Vec<Remark>,
    /// The answer it was made by, and what its maker asks about its file.
    pub answer: Option<serde_json::Value>,
    pub about: Option<serde_json::Value>,
    /// [`MadeBeside::reader`].
    pub reader: Option<Arc<crate::guest::ReaderFile>>,
}

/// An opening again of the document shown, by its opening generation.
#[derive(Clone)]
struct Remaking {
    generation: u64,
    answer: Option<Answered>,
    /// What a document of pages is described with.
    again: crate::guest::Again,
}

/// What an opening job gives in place of [`Opened`] where a PDF is to be made of the file: what the
/// job apart from the workers that draw makes it of.
struct Making {
    name: String,
    handle: Handle,
    version: Look,
    format: crate::guest::Format,
    bytes: Arc<Vec<u8>>,
    hold: Hold,
    /// The file as the files beside it are found by.
    at: crate::guest::neighbors::Opened,
    folders: Arc<crate::guest::neighbors::Folders>,
    /// The settings of the format's extension as the opening began.
    settings: serde_json::Value,
    /// The person's answer about the document made anew.
    answer: Option<serde_json::Value>,
    /// The protection against PDF bombs as the opening began.
    guard: Guard,
}

/// How a document comes into its window ([`Session::install`]).
enum Way {
    /// The person opened a file: page 1, fit, nothing set.
    Opening,
    /// It was opened to make the one shown anew: where it is that ([`Session::made_anew_alike`]) the
    /// window keeps its place and what the person set ([`View::made_anew`]), else as an opening.
    Anew,
    /// It is what the file of the one shown holds now: made anew, or another version, of which the
    /// window keeps what holds there ([`View::reloaded`]); with its information where that is
    /// gathered.
    Version(Option<Arrived>),
    /// It is the same document written anew by this program, in its file or in another one the window
    /// goes over to: with as many pages and the page shown of the same size the window keeps all a
    /// document made anew does, else what a version of its file does; the layers by their objects
    /// ([`ViewLayers::carried`](crate::ViewLayers::carried)).
    Kept(Option<Arrived>),
}

/// [`View::anchors`] of `document`.
fn anchors(document: &Document) -> Arc<[[f64; 2]]> {
    let pages = document.format().map(|file| file.pages());
    pages
        .unwrap_or_default()
        .iter()
        .map(|page| page.anchor)
        .collect()
}

/// What the view of a document has of it as it comes ([`Session::next_view`]).
struct Next {
    id: DocumentId,
    name: String,
    pages: usize,
    means: bool,
    lines: bool,
    /// [`View::anchors`].
    anchors: Arc<[[f64; 2]]>,
    boxes: Option<Result<ifpdf_view_drawing::PageBoxes, Error>>,
    given: Option<simulation::Gift>,
    /// [`View::strip_closed`].
    strip_closed: bool,
    output: Option<[u8; 32]>,
    /// [`Document::shows_media`].
    media: bool,
    /// Since when it waits for "Prepare on Open".
    waits: Option<std::time::Instant>,
}

/// What the extensions that make PDFs are given beside the file, by the extension.
#[derive(Clone, Default)]
struct MakerSettings {
    by: HashMap<&'static str, Given>,
    /// The document of the same file a reload stands for: a format's reader describes the new version by
    /// its answer, and its files keep their numbers.
    before: Option<Arc<crate::guest::ReaderFile>>,
    folders: Arc<crate::guest::neighbors::Folders>,
}

/// What an extension that makes PDFs is given beside the file.
#[derive(Clone, Default)]
struct Given {
    /// Its settings.
    settings: serde_json::Value,
    /// The person's answer about the document made anew, by one of its formats.
    answer: Option<Answered>,
}

/// The person's answer about a document ([`ifpdf_view_extension::Effect::RemakeFile`]).
#[derive(Clone)]
struct Answered {
    /// The format that made the document: no other is given the answer.
    format: String,
    answer: serde_json::Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A plates job (`fetch`), under the picture generation.
    Plates,
    /// A composite job, under the composite generation (and a trial's, for its bases).
    Composite,
    /// A trial's apply job.
    Apply,
    /// The first [`READING`] of the reading of an opening's file, under the opening generation: the
    /// document shown stands still.
    Opening,
    /// The opening's work beside the document shown, which lives, under the same generation: a
    /// reading that goes on, on the lane of the readings, or the making of the PDF of the file read, on
    /// the lane apart.
    Making,
    /// The second half of a reload of the document shown, or the gathering of its information,
    /// under the reload's own number ([`changed`]).
    Reload,
    /// A held place's reading of the ink meter, under the window's meter generation.
    Meter,
    /// A held point read once more with the embedded profiles ignored, under the same generation.
    ///
    Original,
    /// A ground's plates job, under the ground's own generation.
    Ground,
    /// The host's ink definitions of a document shown, under the document's own number.
    ///
    Host,
    /// A ring call at rest, under the view's ring generation.
    Around,
    /// A block call of the level ahead, while its window waits or at rest, under the view's
    /// level generation.
    Prepare,
    /// A job of the deeper zoom, its tiles or their composites, under its own generation.
    ///
    Deeper,
    /// A call for the layers of the page's comments and their making, under the view's own number
    /// ([`comment_pass`]).
    CommentLayers,
    /// A map call at rest, one in the session, under the view's map generation.
    ///
    Map,
    /// A piece of a tool's search over the page, under the view's search generation.
    ///
    Search,
    /// A block of the check of a page's total coverage, under its call's own number.
    ///
    Coverage,
    /// The comparison of the pages of a tab Differences.
    Differences,
    /// The reading of a plate's codes from the bits drawn; it calls no engine.
    Codes,
    /// The reading of a barcode frame, its calls and its looks, under its own generation.
    ///
    Frame,
    /// The walk of a page's painted geometry for the Size Gauge's catch, under the view's
    /// geometry generation.
    Geometry,
    /// The walk for the widths of a page's strokes for the Tape Measure, once its geometry is held,
    /// under the generation of that.
    Widths,
    /// The reading of a page's live text for the Size Gauge's readout, under the view's letters
    /// generation.
    Letters,
    /// The open questions of a window's newest move, on a thread of its own, under the move's number.
    ///
    Catch,
    /// The reading of a PDF page's forms and their layout data for Objects, under its own
    /// generation.
    Objects,
    /// What the engine shows of a file's membership dictionaries under a window's layers, under its
    /// own generation.
    Memberships,
}

/// What a window's view asks next.
enum Ask {
    /// A need's first job: a new region, ppi or page, or the full pass after a quick one.
    New(Box<Need>),
    /// The held pass's next call, the visible region now.
    Next(ifpdf_view_drawing::Region),
    /// The ground at a ppi.
    Ground(u32),
}

/// A job the session started.
struct Running {
    window: WindowId,
    kind: Kind,
    generation: u64,
    /// The trial generation of a trial's job; 0 for any other.
    trial: u64,
    handle: JobHandle,
    /// Its timing log: ordinal, action, spawn, stop.
    log: JobLog,
}

/// What is of a window of the system and not of a document in it: its panels, and what the hand
/// holds there.
#[derive(Clone)]
struct Frame {
    hand: Hand,
    /// Its form: the toolbar, the usual layout and those by name.
    arrangement: Arrangement,
    /// The tab the panels go by: theirs is its arrangement.
    ///
    panels_of: WindowId,
    /// The ids of an arrangement with the column and of the drawer that stood in it as the last round
    /// settled it ([`Session::settle_drawers`]); not stored.
    stands: Option<(&'static str, Option<&'static str>)>,
    /// The id of an arrangement whose column had no tab to show then: the window has the rail and the
    /// drawers of the usual one while it stays so; not stored.
    bare: Option<&'static str>,
    /// Whether anybody sees it, as the Window last said ([`Session::set_seen`]).
    seen: bool,
    /// What the long lists of its panels have places for, by panel ([`Session::set_rows_near`]):
    /// the list is the window's, so the tab turned to is asked for the places that stand.
    rows_near: rows::Places,
}

/// The tool in hand, with the check that is on: the two are tied.
#[derive(Clone)]
struct Hand {
    tool: String,
    /// The tool a section's tool came in place of: given
    /// back when its section closes with its tool in the hand; Hand where none.
    kept: Option<String>,
    /// The user picked another tool while a section with a tool is on: its marks on the page and
    /// its words in the status line are not drawn until its tool comes back.
    aside: bool,
    /// The check that is on. The tab shown has it in its view too, unless its mode keeps it off
    /// ([`Session::check_of_hand`]).
    check: Option<&'static str>,
}

/// A window's ring readouts: the pans since the last rest as (served, new), the last
/// rest's ring as (calls, engine time); each `None` before any.
pub type AroundReadouts = (Option<(usize, usize)>, Option<(usize, Duration)>);

/// An area as the Window reports it: sides not under 0, a display scale above 0 (1 else).
fn area_of(width: f64, height: f64, scale: f64) -> crate::view::Area {
    crate::view::Area {
        width: width.max(0.0),
        height: height.max(0.0),
        scale: if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        },
    }
}

/// The headless state commands act on. No toolkit type: the Window draws it, an MCP server or a
/// server's runner reads it.
pub struct Session {
    windows: Vec<WindowId>,
    next: u64,
    render: Arc<dyn Render>,
    /// The tiles of every window's needs, over the disk store when one is set.
    cache: TileCache,
    /// The cache's count of changed page notes at the last poll: a change refreshes the panels.
    ///
    notes_seen: u64,
    /// The same count when the profiles were last heard ([`Session::hear_profiles`]).
    profiles_heard: u64,
    /// The windows' repairs as last asked, each kept while its page's set and its sight hold.
    ///
    repaired: omitted::KeptRepaired,
    /// The windows' page sheets as last asked, one a window ([`Session::sheet`]).
    sheets: std::sync::Mutex<HashMap<WindowId, KeptSheet>>,
    /// The wheel's part of a notch not yet turned to a page.
    pub(crate) notches: std::sync::Mutex<Option<crate::viewing::Notches>>,
    /// When each window's overlay was last asked for.
    looked: places::Looked,
    /// The system's word on motion ([`Session::set_reduced_motion`]).
    reduced_motion: Option<Box<dyn Fn() -> bool + Send + Sync>>,
    disk: Arc<DiskHost>,
    /// The library of printing methods of the application settings, given to
    /// every window's inks.
    methods: Arc<Methods>,
    /// The host the ink definitions are asked from: the disk host by default.
    resources: Arc<dyn Resources>,
    /// The documents whose host job is still to start, each with its window and its handle.
    host_queue: Vec<(WindowId, DocumentId, Handle)>,
    documents: HashMap<DocumentId, Open>,
    next_document: u64,
    /// Each window's last opening: its generation and what it opens.
    opening_sources: HashMap<WindowId, (u64, Source)>,
    /// The files of the documents shown, as other programs change them ([`changed`]).
    files: changed::Files,
    /// The openings that make the document their window shows anew, by their generation
    /// ([`Session::makes_anew`]), each with the answer it is made by.
    remaking: HashMap<WindowId, Remaking>,
    /// The questions about files that are open ([`file_question`]).
    asking: HashMap<WindowId, file_question::Asking>,
    /// The files that go to a command, given while their windows' documents opened.
    given: Vec<given::Waiting>,
    /// The files that come with the next one brought to a window ([`Session::bring_with`]).
    with: Option<(WindowId, Vec<String>)>,
    /// The openings watched, and the number of the last watch.
    watched: Vec<given::Watched>,
    next_watch: u64,
    /// The PDF windows' trees of Objects.
    objects: objects::Objects,
    /// The folder of View's settings files; none without a store.
    settings_folder: Option<PathBuf>,
    views: HashMap<WindowId, View>,
    running: Vec<Running>,
    /// The registered tools' ids, in registration order.
    tools: Vec<&'static str>,
    /// The extension of each id of a command, a tool or a quality control tool that one registered;
    /// an id absent is the application's.
    pub(crate) owners: HashMap<&'static str, &'static str>,
    /// The ids of `owners` that are commands.
    pub(crate) commands: HashSet<&'static str>,
    /// Every extension registered, one with neither a command nor a tool too.
    pub(crate) registered: Vec<&'static str>,
    /// The tools that can be taken only at times, by id.
    gates: HashMap<&'static str, crate::ToolGate>,
    /// How many times a command showed the Settings window, and the tab the last one asked for:
    /// the window's way to pick the tab.
    settings_asked: (u64, Option<crate::SettingsTab>),
    /// The tab Controls shows the mouse's part, for as long as the program runs.
    pub(crate) controls_mouse: bool,
    /// The last message an attendant told in a window, and its id: what it may take back while the
    /// window's message is still that one.
    told_by: HashMap<WindowId, (&'static str, Error)>,
    /// The error of the last command refused in a window: its message goes at the person's next
    /// command while it is still that one.
    refused: HashMap<WindowId, Error>,
    /// The Flatpak sandbox the program runs in; none outside one.
    sandbox: Option<Arc<Sandbox>>,
    /// What each window's opening lacked to see its file.
    unseen: HashMap<WindowId, Unseen>,
    /// The document the last request of a window's command for a file was made over, by the
    /// command's id ([`Session::asked_over`]).
    asked_over: HashMap<(WindowId, String), Source>,
    /// The tab the Settings window shows, as it last said.
    pub(crate) settings_shown: Option<crate::SettingsTab>,
    /// The lengths of a ruler taken for a display ([`Session::lengths_taken`]).
    pub(crate) lengths_taken: u64,
    /// What the Extensions tab lists beside `BUILT_IN`: each extension's icon, the
    /// registered guests, the loader's refusals.
    pub(crate) listing: settings::Listing,
    /// The registered panels' specs, in registration order.
    panels: Vec<PanelSpec>,
    /// Who registered each panel, by its id: apart from `owners`, a panel's id being also a
    /// command's.
    panel_sources: HashMap<&'static str, &'static str>,
    /// The panel in the middle of a window made of parts, not among `panels`.
    middle: Option<&'static str>,
    /// What the program's window has beside it, and the panel of its status line, not among `panels`.
    edges: edges::Edges,
    state_panel: Option<&'static str>,
    /// The toolbars the program gives.
    toolbars: toolbar::Toolbars,
    /// The registered quality control tools, in the palette's order.
    checks: Vec<Arc<dyn Check>>,
    /// The owners of the composite's fields `Repeat` and `Outlines`: the registrar's, else,
    /// in a session given no points, the core's own.
    fields: Vec<crate::extension::FieldEntry>,
    /// The modes of the window beside Preview, each with its extension: the registrar's, else
    /// those of `view.modes`.
    modes: Vec<crate::extension::ModeEntry>,
    /// The switches beside any quality control tool, by their extensions.
    switches: Vec<crate::extension::SwitchEntry>,
    /// The file formats the extensions read, in the order they registered.
    pub(crate) formats: Vec<crate::guest::Format>,
    /// The instances of their readers, a quarter of the machine's memory for all open files.
    readers: Arc<crate::guest::Readers>,
    /// The folders looked into for the files beside those, and the calls left behind there.
    folders: Arc<crate::guest::neighbors::Folders>,
    /// The finders registered: the core's, and the guests' once points are given.
    finders: Vec<held_frame::FinderEntry>,
    /// The commands that take a color, each with its answer to the picker of its mark.
    picks: Vec<quality::PickEntry>,
    /// What each tool reads while it is in hand, the core's and the guests'.
    reads: Vec<crate::extension::ReadEntry>,
    /// The program's id, with which the names of the files it suggests begin.
    program: String,
    /// Which documents share a window of the system.
    tabs: Rows<WindowId>,
    frames: HashMap<RowId, Frame>,
    /// The arrangement a new window starts with: the store's at start, then the one last
    /// changed in any window.
    start: Arrangement,
    /// The arrangements by name the extensions declare.
    named: Vec<turn::Named>,
    /// The arrangement an extension last said for each tab, by its id. Beside the views, which a reload
    /// and another document replace.
    words: HashMap<WindowId, &'static str>,
    /// Another arrangement is in effect somewhere than at the last poll.
    rearranged: bool,
    /// The sets of keys with the map in effect; the stored pieces are in the start's
    /// arrangement.
    keys: ifpdf_program::key_sets::KeySets,
    /// An arrangement changed since the last [`Session::take_arrangement_change`].
    changed: bool,
    /// The file information of each open document.
    info: HashMap<DocumentId, InfoState>,
    /// What the guests are answered of the press and of the file information, made once.
    pub(crate) shared: crate::guest::Shared,
    /// The documents waiting for their gathering, in the order they opened.
    info_queue: VecDeque<DocumentId>,
    info_job: Option<InfoJob>,
    /// The documents with pages left to walk for the warnings of their colors, in the order of their
    /// information, but for the one being walked ([`Walking`]).
    walk_queue: VecDeque<DocumentId>,
    walk_job: Option<WalkJob>,
    /// The comments of each open document and their reading.
    comments: comments::Reading,
    /// The die lines being read.
    die_jobs: Vec<repeat::DieJob>,
    /// The reductions in flight for the navigator, at most one a window; outside `running`, for
    /// no picture waits for them.
    overview_jobs: HashMap<WindowId, OverviewJob>,
    /// The profiles given for a window's document and for the files opened that are being read
    /// ([`simulation`]).
    gifts: HashMap<simulation::GiftFor, simulation::GiftJob>,
    /// The profile the files opened from now on are seen through.
    standing: Option<simulation::Standing>,
    /// The documents opened that wait for one that may come, each with the job that opened it
    /// ([`Session::waits_at_door`]).
    at_door: Vec<(Running, JobResult)>,
    /// How a pass's cells go to engine calls.
    call_rule: CallRule,
    /// Whether a first picture is asked rough ([`ROUGH_FIRST`]); off only in tests of the exact
    /// k 1 pass, whose calls it changes.
    rough: bool,
    /// The most strips a k 1 call of a view's own pass goes in
    /// ([`ifpdf_view_drawing::work::STRIPS`]).
    strips: usize,
    /// Whether views ask a ground; off only in tests whose call counts it changes.
    ground: bool,
    /// The limit of each document's kept store and of their sum.
    kept_limit: u64,
    /// The limit of the pictures of the hidden tabs, [`HIDDEN_BYTES`] but in tests.
    hidden_limit: u64,
    /// A tab was turned to whose picture is there and not on the screen yet: nothing is asked
    /// before it is ([`Session::refreshed`]).
    turned: bool,
    /// The windows whose two files blink.
    blinks: std::collections::BTreeMap<crate::tabs::RowId, swap::Blink>,
    /// What each tab Differences and its second file last had in common.
    differences_common: HashMap<WindowId, differences::AsFile>,
    /// The guests are told of the changed rows once what runs is done ([`Session::telling_tabs`]).
    tabs_told_after: bool,
    /// Over these bytes a view's layers of comments of no cell it shows go ([`comment_pass`]).
    comment_layer_bytes: u64,
    /// The windows by when they were last in front, the front one last.
    front: Vec<WindowId>,
    /// The memory pressure last reported.
    pressure: Pressure,
    /// The timing log.
    timing: Timing,
    /// The report of a problem, its draft and its saves.
    report: crate::problem::Report,
    /// The updates of the program.
    updates: crate::updates::Updates,
    /// The commands the program leaves out for want of what they open or act on
    /// ([`Session::set_site`], [`Session::set_licenses`], [`Session::set_arrangements`]).
    pub(crate) without: BTreeSet<&'static str>,
    /// The places of the windows and of their documents over a restart.
    reopening: crate::reopen::Reopening,
    /// The windows whose open action is evaluated at the end of this poll.
    touched: Vec<WindowId>,
    /// This poll's stages.
    stages: PollStages,
    /// The instant the last poll began to start work: a rest or a wait over by then was seen by it, a
    /// later one brings the next poll ([`Session::wakes`]).
    polled: std::time::Instant,
    /// How long no move makes a view's rest: 0 here, so
    /// that every bench and test sees today's turns; the application sets its own.
    rest: Duration,
    /// The most a tool's search keeps of the page's decoded parts, bytes.
    search_store: u64,
    /// The bytes of the pieces each window holds of its pictures ([`Session::set_window_bytes`]).
    window_bytes: HashMap<WindowId, u64>,
    /// The finders' stores let go since the last reclaim, while they are freed.
    stores_going: Option<barcodes::Going>,
    /// Each store let go is freed 50 ms late, and counted then: for the tests of this crate.
    #[cfg(test)]
    stores_freed: Option<Arc<std::sync::atomic::AtomicUsize>>,
    /// The passes of the finders over the pages of the open documents.
    passes: pass::Passes,
    /// The pages whose total coverage is checked at the measurement resolution.
    ///
    coverage: sums::Coverage,
    differing: differences::Search,
    /// The ring around every window's view: Off here, so that every bench sees today's
    /// calls; the application sets its own, the stored arrangement's or the arrangement's
    /// default.
    around: Around,
    /// The order of the ring and the sharp pass at rest.
    rest_order: RestOrder,
    /// The level ahead: Off here, so that every bench and test opens and rests
    /// as before; the application sets `Rest` or `Open` from the arrangement.
    prepare: Prepare,
    /// The level's block side in cells and its most calls at once: the constants but in
    /// `tile_time`'s runs.
    prepare_side: u32,
    prepare_calls: usize,
    /// The working memory the level's calls at once may hold, M / 8: a seam.
    prepare_share: u64,
    /// The machine's memory in bytes, read once at the start: what the Memory Cache offers and
    /// what Unlimited means.
    pub(crate) machine_memory: Option<u64>,
    /// What the files being read and those open take of it.
    file_shares: FileShares,
    /// The tiles' and the kept stores' bound together in bytes while the Memory Cache works as
    /// Unlimited; none here, so that a bench's cache keeps its own bound.
    pub(crate) unlimited: Option<u64>,
    /// How long a window waits before its mark shows: a seam for the tests.
    prepare_mark: Duration,
    /// How long a reading keeps the document shown still: [`READING`] but in tests.
    reading: Duration,
    /// The job pool's workers, as the last poll saw them (2, the least pool, before it): the
    /// level's calls at once leave one of them to the fit and the ring.
    pool: usize,
    /// The map for the lens in every window: Off here, as
    /// the ring, so that every bench sees today's calls; the application sets its own.
    map: bool,
    /// The bytes the maps' pins hold, summed over every window's map: the quarter of
    /// the cache's bound is the session's.
    map_pinned: u64,
    /// The windows whose tool has an aim: the map goes before the ring there.
    measuring: HashSet<WindowId>,
    /// The questions of the tools' catches and the purse they draw on: behind a lock, for they are
    /// asked of the session as it is read.
    catches: Mutex<catch::Catches>,
    /// A text for the clipboard, until the shell takes it.
    copied: Option<String>,
    /// The read of a curve file of Simulate Flexo on its way, and the look after it.
    curve: curve::CurveState,
    /// The last unit in effect that was not points, where a click on the toolbar's units goes from
    /// points; never stored.
    units_back: Units,
    /// File › Open Recent: the list every window's menus show.
    recent: crate::Recent,
    /// The list's changes the store has not taken yet.
    recent_changes: Vec<crate::RecentChange>,
    /// Called after closed documents, views, or evicted tiles are dropped to return memory to the
    /// OS, but not for the tiles a poll evicts.
    reclaim: Option<Wake>,
    /// The contents of the documents closed with `app.cache.free` off, whose tiles the memory
    /// cache may hold still.
    closed_kept: HashSet<[u8; 32]>,
    /// The modules' own parts: their attendants, what is asked of the Window, which of them ended.
    attendance: attend::Attendance,
    /// What the grids of the Pages drawers have in view.
    near: HashMap<WindowId, thumbnails::Near>,
    /// The windows that wait for the end of a call, and the picture generation it is of
    /// ([`Session::lets_finish`]).
    let_finish: HashMap<WindowId, u64>,
    /// How the colors of each window's display are seen; none before the system's first answer.
    colors: HashMap<WindowId, crate::display::DisplayColor>,
    /// The drawing of the pages in small.
    thumbnailing: thumbnails::Thumbnailing,
    /// The pictures of the panels: their sizes, the workers they are drawn on.
    pictures: picture::Pictures,
    /// The canvases registered: their parts are the shell's ([`crate::CanvasParts`]).
    canvases: Vec<Arc<canvas::Maker>>,
    /// The number of the document that came last into each window ([`Session::page_document`]).
    came_in: HashMap<WindowId, u64>,
    /// The panels in their own windows.
    panel_windows: panel_window::Open,
    /// The windows linked with each other.
    linked: linked::Linked,
}

impl Session {
    /// A session that draws by `render`.
    pub fn new(render: Arc<dyn Render>) -> Session {
        let memory = ifpdf_host::physical_memory();
        let disk = Arc::new(DiskHost::new());
        let (fields, modes) = own_fields();
        Session {
            windows: Vec::new(),
            next: 0,
            render,
            cache: TileCache::new(TILE_CACHE_BYTES, None),
            notes_seen: 0,
            profiles_heard: 0,
            methods: Arc::default(),
            repaired: omitted::KeptRepaired::default(),
            sheets: std::sync::Mutex::default(),
            notches: std::sync::Mutex::default(),
            looked: places::Looked::default(),
            reduced_motion: None,
            resources: Arc::clone(&disk) as Arc<dyn Resources>,
            disk,
            host_queue: Vec::new(),
            documents: HashMap::new(),
            next_document: 0,
            opening_sources: HashMap::new(),
            files: changed::Files::default(),
            remaking: HashMap::new(),
            asking: HashMap::new(),
            objects: objects::Objects::default(),
            given: Vec::new(),
            with: None,
            watched: Vec::new(),
            next_watch: 0,
            settings_folder: None,
            views: HashMap::new(),
            running: Vec::new(),
            tools: Vec::new(),
            owners: HashMap::new(),
            commands: HashSet::new(),
            registered: Vec::new(),
            gates: HashMap::new(),
            settings_asked: (0, None),
            controls_mouse: false,
            told_by: HashMap::new(),
            refused: HashMap::new(),
            sandbox: None,
            unseen: HashMap::new(),
            asked_over: HashMap::new(),
            settings_shown: None,
            lengths_taken: 0,
            listing: settings::Listing::default(),
            panels: Vec::new(),
            panel_sources: HashMap::new(),
            middle: None,
            edges: edges::Edges::default(),
            state_panel: None,
            toolbars: Default::default(),
            checks: Vec::new(),
            fields,
            modes,
            switches: own_switches(),
            formats: Vec::new(),
            readers: crate::guest::Readers::new(kept_limit(memory), crate::guest::IDLE),
            folders: Arc::default(),
            finders: Vec::new(),
            picks: own_picks(),
            reads: Vec::new(),
            program: "ifpdf-view".to_string(),
            tabs: Rows::default(),
            frames: HashMap::new(),
            start: Arrangement::defaults(&[]),
            named: Vec::new(),
            words: HashMap::new(),
            rearranged: false,
            keys: ifpdf_program::key_sets::KeySets::new(&crate::ready_sets::READY_SETS),
            changed: false,
            info: HashMap::new(),
            shared: Default::default(),
            info_queue: VecDeque::new(),
            info_job: None,
            walk_queue: VecDeque::new(),
            walk_job: None,
            comments: comments::Reading::default(),
            die_jobs: Vec::new(),
            overview_jobs: HashMap::new(),
            gifts: HashMap::new(),
            standing: None,
            at_door: Vec::new(),
            call_rule: CallRule::default(),
            rough: ROUGH_FIRST,
            strips: ifpdf_view_drawing::work::STRIPS,
            ground: true,
            kept_limit: kept_limit(memory),
            hidden_limit: HIDDEN_BYTES,
            turned: false,
            blinks: std::collections::BTreeMap::new(),
            differences_common: HashMap::new(),
            tabs_told_after: false,
            comment_layer_bytes: comment_pass::COMMENT_LAYER_BYTES,
            front: Vec::new(),
            pressure: Pressure::Normal,
            timing: Timing::new(),
            report: crate::problem::Report::default(),
            updates: crate::updates::Updates::default(),
            without: BTreeSet::new(),
            reopening: crate::reopen::Reopening::default(),
            touched: Vec::new(),
            stages: PollStages::new(std::time::Instant::now()),
            polled: std::time::Instant::now(),
            rest: Duration::ZERO,
            search_store: barcodes::KEPT,
            window_bytes: HashMap::new(),
            stores_going: None,
            #[cfg(test)]
            stores_freed: None,
            passes: pass::Passes::default(),
            coverage: sums::Coverage::new(),
            differing: differences::Search::new(),
            around: Around::Off,
            rest_order: RestOrder::Auto,
            prepare: Prepare::Off,
            prepare_side: PREPARE_SIDE,
            prepare_calls: PREPARE_CALLS,
            prepare_share: prepare_share(memory),
            prepare_mark: PREPARE_MARK,
            reading: READING,
            machine_memory: memory,
            file_shares: FileShares::default(),
            unlimited: None,
            pool: 2,
            map: false,
            map_pinned: 0,
            measuring: HashSet::new(),
            copied: None,
            curve: curve::CurveState::new(),
            units_back: Units::default(),
            recent: crate::Recent::default(),
            recent_changes: Vec::new(),
            reclaim: None,
            closed_kept: HashSet::new(),
            attendance: attend::Attendance::default(),
            near: HashMap::new(),
            let_finish: HashMap::new(),
            colors: HashMap::new(),
            thumbnailing: thumbnails::Thumbnailing::default(),
            pictures: picture::Pictures::default(),
            canvases: Vec::new(),
            came_in: HashMap::new(),
            panel_windows: Vec::new(),
            linked: linked::Linked::default(),
            catches: Mutex::default(),
        }
    }

    /// Sets the hook called after closed documents, views, or evicted tiles are dropped.
    pub fn set_reclaim(&mut self, reclaim: Option<Wake>) {
        self.reclaim = reclaim;
    }

    /// Lets go a job's result that nobody takes any more, off the caller's thread: it may be the
    /// last holder of a document of gigabytes.
    fn drop_result<T: Send + 'static>(&self, result: Result<T, JobError>) {
        if let Ok(value) = result {
            self.drop_and_reclaim(value, true);
        }
    }

    /// Drops `value` strictly before calling the reclaim hook, off the caller's thread when
    /// `off_thread` is true (falling back inline if spawning fails).
    pub(crate) fn drop_and_reclaim<T: Send + 'static>(&self, value: T, off_thread: bool) {
        if off_thread {
            let reclaim = self.reclaim.clone();
            let spawned = std::thread::Builder::new()
                .name("document freed".to_string())
                .spawn(move || {
                    drop(value);
                    if let Some(reclaim) = reclaim {
                        let _ = catch_unwind(AssertUnwindSafe(&*reclaim));
                    }
                });
            if spawned.is_err()
                && let Some(reclaim) = &self.reclaim
            {
                let _ = catch_unwind(AssertUnwindSafe(&**reclaim));
            }
        } else {
            drop(value);
            if let Some(reclaim) = &self.reclaim {
                let _ = catch_unwind(AssertUnwindSafe(&**reclaim));
            }
        }
    }

    /// The recent files of File › Open Recent.
    pub fn recent(&self) -> &crate::Recent {
        &self.recent
    }

    /// The recent files as the store holds them after this run's changes, but for those that
    /// have no way but a command: such a file opens no document, so nothing lists it. One that a
    /// format opens too stays, that format on or off.
    pub fn set_recent(&mut self, mut recent: crate::Recent) {
        recent.keep(|file| !crate::guest::command_alone(self.formats_known(), file));
        self.recent = recent;
    }

    /// The list's changes since the last call, in order, for the store.
    pub fn take_recent_changes(&mut self) -> Vec<crate::RecentChange> {
        std::mem::take(&mut self.recent_changes)
    }

    /// A change of the recent files: applied at once for every window's menus, kept for the
    /// store.
    pub(crate) fn change_recent(&mut self, change: crate::RecentChange) {
        self.recent.apply(&change);
        self.recent_changes.push(change);
    }

    /// A document shown from `path` enters the recent files, the path made absolute but not
    /// canonical: a link stays as the user named it.
    pub(crate) fn opened_recent(&mut self, path: Option<&Path>) {
        let Some(path) = path else {
            return;
        };
        match std::path::absolute(path) {
            Ok(path) => match path.into_os_string().into_string() {
                Ok(path) => self.change_recent(crate::RecentChange::Opened(path)),
                Err(_) => tracing::info!("a path that is not Unicode is not listed"),
            },
            Err(error) => tracing::info!(%error, "a path not made absolute is not listed"),
        }
    }

    /// Sets how long no move makes a view's rest: the work
    /// at rest (the sharp pass after a quick one, a pass's calls after a move) waits for it.
    pub fn set_rest(&mut self, rest: Duration) {
        self.rest = rest;
    }

    /// Sets how long the document shown stands still while a file is read in its place, 100 ms by
    /// default: for the tests, which are not to begin a picture on a slow machine.
    pub fn set_reading(&mut self, reading: Duration) {
        self.reading = reading;
    }

    /// Lists `names` files beside the opened one at most, and lets a making read `bytes` of others: for
    /// the tests, which are not to write a thousand files.
    pub fn set_beside(&mut self, names: usize, bytes: u64) {
        self.folders.bound(names, bytes);
    }

    /// Sets how long an instance of a format's reader stays at rest before it is let go, before the
    /// openings: for the tests.
    pub fn set_reader_idle(&mut self, idle: Duration) {
        self.readers = crate::guest::Readers::new(self.kept_limit, idle);
    }

    /// Sets the most the store of a tool's search may hold, in bytes, never over an eighth of the
    /// machine's memory; for the searches begun after it.
    pub fn set_search_store(&mut self, bytes: u64) {
        self.search_store = bytes;
    }

    /// Sets the ring around every window's view; Off stops every ring in flight. A size
    /// applies at the next rest.
    pub fn set_around(&mut self, around: Around) {
        self.around = around;
        if around == Around::Off {
            self.stop_around_all();
        }
    }

    /// Sets the level ahead: `Open` waits at the openings after it; any other state ends
    /// every wait (the level goes on at rest), and `Off` stops every level call too.
    pub fn set_prepare(&mut self, prepare: Prepare) {
        self.prepare = prepare;
        if prepare != Prepare::Open {
            for window in self.windows.clone() {
                self.end_wait(window, Ended::User);
            }
        }
        if prepare == Prepare::Off {
            self.stop_prepare_all();
        }
    }

    /// The level ahead's state.
    pub fn prepare(&self) -> Prepare {
        self.prepare
    }

    /// Sets the level's block side in cells and its most calls at once (`tile_time`'s
    /// `--prepare-side` and `--prepare-calls`), for the plans after it.
    pub fn set_prepare_blocks(&mut self, side: u32, calls: usize) {
        self.prepare_side = side.max(1);
        self.prepare_calls = calls.max(1);
    }

    /// Sets the working memory the level's calls at once may hold, M / 8 by default
    /// (`tile_time`'s `--prepare-memory`).
    pub fn set_prepare_memory(&mut self, bytes: u64) {
        self.prepare_share = bytes;
    }

    /// Sets the machine's memory as if read at the start, with all that goes by it, before
    /// the openings and before a share of it is set by itself: for tests, whose offered Memory Cache
    /// must not depend on the machine they run on, and for `tile_time`'s `--memory`.
    pub fn set_machine_memory(&mut self, bytes: Option<u64>) {
        self.machine_memory = bytes;
        self.keep_most(kept_limit(bytes));
        self.prepare_share = prepare_share(bytes);
        self.bound_tile_memory();
    }

    /// Sets how long a window waits before its mark shows: for the tests of this crate.
    #[cfg(test)]
    pub(crate) fn set_prepare_mark(&mut self, after: Duration) {
        self.prepare_mark = after;
    }

    /// The most level calls at once: `N` = min(the calls, ⌊share / m(S)⌋, the pool's
    /// workers less one), at least 1; the worker left runs the fit and the ring, and a call with no
    /// full pass beside it asks ⌈B / N⌉ threads over this `N`, so the calls at once use every core
    /// (principle 10); beside one, [`Session::prepare_beside`].
    pub(crate) fn prepare_n(&self) -> usize {
        self.prepare_calls
            .min(self.prepare_fit())
            .min(self.pool.saturating_sub(1))
            .max(1)
    }

    /// The calls whose working memory the level's share holds: ⌊share / m(S)⌋.
    fn prepare_fit(&self) -> usize {
        let fit = self.prepare_share / crate::prepare::PREPARE_CALL_BYTES;
        usize::try_from(fit).unwrap_or(usize::MAX)
    }

    /// The most level calls and views' own passes in flight together, and the threads each asks
    /// while a window's go side by side.
    pub(crate) fn prepare_beside(&self) -> (usize, usize) {
        let threads = ifpdf_view_drawing::work::Budget::process().threads();
        crate::prepare::beside(self.pool, self.prepare_fit(), self.prepare_n(), threads)
    }

    /// While `window` waits for its level, the share of the wait's cells done, 0 to 1: the
    /// first picture's, done from the start, and `L`'s planned ones. `None` with no wait, in the
    /// wait's first `PREPARE_MARK` (no sign for a short wait) and until `L` is planned, at the poll
    /// that shows the first picture: until then the window looks as at any opening.
    pub fn preparing(&self, window: WindowId) -> Option<f64> {
        let view = self.views.get(&window)?;
        let since = view.prepare.waits?;
        (view.prepare.planned > 0 && since.elapsed() >= self.prepare_mark)
            .then(|| view.prepare.share())
    }

    /// Ends `window`'s wait, if it waits: the window opens; its level goes on at rest.
    /// The timing log's `prepared` line takes its time since the install and its cause.
    pub(crate) fn end_wait(&mut self, window: WindowId, ended: Ended) {
        if let Some(view) = self.views.get_mut(&window)
            && let Some(since) = view.prepare.waits.take()
        {
            view.prepare.ended = Some(ended);
            self.prepared_line(window, since.elapsed(), ended);
        }
    }

    /// Stops a window's level: its plan dropped, its calls stopped; its wait goes on.
    pub(crate) fn stop_prepare(&mut self, window: WindowId) {
        if let Some(view) = self.views.get_mut(&window) {
            view.prepare.stop();
        }
        self.stop_jobs(window, Some(Kind::Prepare));
    }

    /// Stops every window's level.
    fn stop_prepare_all(&mut self) {
        for window in self.windows.clone() {
            self.stop_prepare(window);
        }
    }

    /// Whether the registry refuses the command of `spec` in `window` now: the window waits
    /// for its level and the command is one of [`REFUSED_WAITING`] or an extension's that says so.
    pub(crate) fn refuses_waiting(&self, window: Option<WindowId>, spec: &crate::Spec) -> bool {
        let id = spec.id.as_str();
        window.is_some_and(|window| self.waiting(window))
            && (spec.refuses_waiting()
                || REFUSED_WAITING.iter().any(|refused| {
                    id == *refused || (refused.ends_with('.') && id.starts_with(refused))
                }))
    }

    /// Whether `window` waits for its level, its mark shown or not yet: the shell drops
    /// the page's gestures meanwhile.
    pub fn waiting(&self, window: WindowId) -> bool {
        (self.views.get(&window)).is_some_and(|view| view.prepare.waits.is_some())
    }

    /// A change of a waiting window's view refused: `view.preparing` as its message, a
    /// refusal as the registry's ([`Session::refuse_command`]), and nothing changed. Whether it
    /// waits.
    pub(crate) fn refused_waiting(&mut self, window: WindowId) -> bool {
        let waits = self.waiting(window);
        if waits {
            self.refuse_command(window, Error::new("view.preparing"));
        }
        waits
    }

    /// Sets the order of the ring and the sharp pass at rest: it applies at the next
    /// rest.
    pub fn set_rest_order(&mut self, order: RestOrder) {
        self.rest_order = order;
    }

    /// Sets the map for the lens in every window; Off stops every map and
    /// releases its pins.
    pub fn set_map(&mut self, on: bool) {
        self.map = on;
        if !on {
            for window in self.windows.clone() {
                self.release_map(window);
            }
        }
    }

    /// Whether the session draws the map for the lens.
    pub fn map_on(&self) -> bool {
        self.map
    }

    /// What the maps have done: the bytes of the session's pins,
    /// and summed over the open documents the bytes the map wrote to the disk and its growth of
    /// their kept stores.
    pub fn map_counts(&self) -> [u64; 3] {
        let documents = self.documents.values();
        let (written, grown) = documents.fold((0u64, 0u64), |(written, grown), open| {
            (
                written.saturating_add(open.map_bytes),
                grown.saturating_add(open.map_grown),
            )
        });
        [self.map_pinned, written, grown]
    }

    /// The pieces of `window`'s map plan not yet asked, and whether its call runs; `None` with
    /// no plan (none yet, or stopped until the next rest).
    pub fn map_left(&self, window: WindowId) -> Option<(usize, bool)> {
        let view = self.views.get(&window)?;
        (view.map.key.is_some()).then_some((view.map.pieces.len(), view.map.in_flight))
    }

    /// Stops a window's map and releases its pins.
    fn release_map(&mut self, window: WindowId) {
        if let Some(view) = self.views.get_mut(&window) {
            let flying = view.map.in_flight;
            view.map.stop();
            self.map_pinned = self.map_pinned.saturating_sub(view.map.release());
            if flying {
                self.stop_jobs(window, Some(Kind::Map));
            }
        }
    }

    /// Stops the session's map call, its plan dropped; its pins stay. The walk for the
    /// warnings of colors gives way with it.
    pub(super) fn stop_maps(&mut self) {
        self.walk_gives_way();
        for window in self.windows.clone() {
            let Some(view) = self.views.get_mut(&window) else {
                continue;
            };
            let flying = view.map.in_flight;
            view.map.stop();
            if flying {
                self.stop_jobs(window, Some(Kind::Map));
            }
        }
    }

    /// Tells the session whether `window`'s tool has an aim, `Aim::Never` or not:
    /// the shell calls it as the tool's kind changes, whatever Alt or the switch say.
    pub fn set_measuring(&mut self, window: WindowId, measuring: bool) {
        if measuring {
            self.measuring.insert(window);
        } else {
            self.measuring.remove(&window);
        }
    }

    /// Whether `window`'s tool has an aim, as the shell last said.
    pub fn measuring(&self, window: WindowId) -> bool {
        self.measuring.contains(&window)
    }

    /// The ring's size and the order at rest the session draws with.
    pub fn around(&self) -> (Around, RestOrder) {
        (self.around, self.rest_order)
    }

    /// A window's ring readouts: the pans since the last rest as (served, new), and the
    /// last rest's ring as (calls, engine time); each `None` before any.
    pub fn around_readouts(&self, window: WindowId) -> AroundReadouts {
        self.views.get(&window).map_or((None, None), |view| {
            let pan = view.around.pan.map(|(_, _, served, new)| (served, new));
            (pan, view.around.last)
        })
    }

    /// Stops every window's ring and the map: each plan dropped,
    /// each job stopped; the tiles already queued and the map's pins stay.
    fn stop_around_all(&mut self) {
        self.stop_maps();
        for window in self.windows.clone() {
            let Some(view) = self.views.get_mut(&window) else {
                continue;
            };
            let flying = view.around.in_flight;
            view.around.stop();
            if flying {
                self.stop_jobs(window, Some(Kind::Around));
            }
        }
    }

    /// The instant the session reaches its rest: the latest move of every view plus the
    /// rest; `None` before any move.
    fn session_rest(&self) -> Option<std::time::Instant> {
        self.views
            .values()
            .filter(|view| !view.hidden)
            .filter_map(|view| view.moved.as_ref().map(|(_, moved)| *moved + self.rest))
            .max()
    }

    /// The earliest instant at which work waiting for a view's rest may start: the shell
    /// wakes its loop then, so that a view at rest gets its work with no further event. Past already
    /// where the rest ended after the last poll, until a poll has seen it over. `None` when
    /// no work waits for a rest.
    pub fn wake_at(&self) -> Option<std::time::Instant> {
        self.wakes(true)
    }

    /// [`Session::wake_at`] but for the map's rest, the end of a format's reader at rest and a
    /// blinking frame:
    /// `tile_time` never waits for either.
    pub fn wake_at_but_map(&self) -> Option<std::time::Instant> {
        self.wakes(false)
    }

    /// [`Session::wake_at`], the map's rest and the readers' end counted with `with_map`.
    fn wakes(&self, with_map: bool) -> Option<std::time::Instant> {
        let now = std::time::Instant::now();
        // What the last poll held back is waked for until a poll has seen its time come: against
        // `now`, a time that came between the two would be lost.
        let polled = self.polled;
        // The ring waits for the session's rest.
        let ring = self.session_rest().filter(|at| {
            *at > polled
                && self.windows.iter().any(|window| {
                    matches!(self.need(*window), Ok(None)) && self.around_ready(*window)
                })
        });
        // So does the map.
        let map = self.session_rest().filter(|at| {
            with_map
                && *at > polled
                && self
                    .windows
                    .iter()
                    .any(|window| matches!(self.need(*window), Ok(None)) && self.map_ready(*window))
        });
        // So does the walk for the warnings of colors.
        let walk = self
            .session_rest()
            .filter(|at| with_map && *at > polled && self.walk_due());
        // So does the level; a waiting window's mark shows after its first
        // `PREPARE_MARK`.
        let level = self.session_rest().filter(|at| {
            *at > polled && (self.windows.iter()).any(|window| self.prepare_ready(*window))
        });
        let shown = || (self.windows.iter()).filter(|window| !self.hidden(**window));
        let mark = shown().filter_map(|window| {
            let at = self.views.get(window)?.prepare.waits? + self.prepare_mark;
            (at > polled).then_some(at)
        });
        // So does a tool's search: with no ring nothing else wakes it.
        let search = self.session_rest().filter(|at| {
            *at > polled && (self.windows.iter()).any(|window| self.search_due(*window))
        });
        // A format's reader at rest is let go when its time is over. A measurement does not wait for
        // it, as it does not for the map.
        let readers = self.readers.wake().filter(|_| with_map);
        shown()
            .filter_map(|window| {
                let view = self.views.get(window)?;
                let (_, moved) = view.moved.as_ref()?;
                let at = *moved + self.rest;
                (at > polled
                    && matches!(self.need_at(*window, Some(polled)), Ok(None))
                    && matches!(self.need_at(*window, None), Ok(Some(_))))
                .then_some(at)
            })
            .chain(ring)
            .chain(map)
            .chain(walk)
            .chain(level)
            .chain(mark)
            .chain(self.deeper_wakes(polled))
            // The end of a movement of the zoom, due or not: no other poll is sure to come.
            .chain(shown().filter_map(|window| {
                let view = self.views.get(window)?;
                view.lands_at(self.rest)
            }))
            .chain(search)
            .chain(self.check_wake(polled))
            .chain(self.differences_wake(polled))
            .chain(self.thumbnails_wake(polled))
            .chain(self.readings_wake(now))
            .chain(self.door_opens().then_some(now))
            .chain(readers)
            // A measurement does not wait for the end of a blinking either.
            .chain(self.blink_wake().filter(|_| with_map))
            .chain(self.brought_wake().filter(|_| with_map))
            // Nor for the places the rows of a page turned from hold in Objects.
            .chain(self.objects_wake().filter(|_| with_map))
            .chain(self.beat_wake().filter(|_| with_map))
            .chain(self.frame_wakes(polled))
            .chain(self.attendance_waits().then_some(now))
            .chain(self.attendance_wakes())
            .chain(self.updates.wake())
            .chain(self.reload_wakes(now))
            .min()
    }

    /// Stamps each view's last move: at this poll, its (page, ppi, layers,
    /// ceiling, visible region) differs from the last poll's.
    /// A move in any window stops every window's ring at this poll, before any new need's call
    /// starts.
    fn stamp_moves(&mut self, now: std::time::Instant) {
        let mut moved = false;
        let mut released = Vec::new();
        let rest = self.rest;
        for window in self.windows.clone() {
            // One led while it is hidden has moved once it is shown.
            let Some(key) = self.move_key(window).filter(|_| !self.hidden(window)) else {
                continue;
            };
            if let Some(view) = self.views.get_mut(&window)
                && view.moved.as_ref().is_none_or(|(last, _)| *last != key)
            {
                // The first pan after a rest starts the pans' served count.
                let pan = view.moved.as_ref().is_some_and(|(last, at)| {
                    (last.0, last.1) == (key.0, key.1) && now >= *at + rest
                });
                if pan {
                    view.around.pan = Some((key.0, key.1, 0, 0));
                }
                // Another page, ppi or ceiling releases the map's pins: another
                // ceiling draws at another k.
                if view
                    .moved
                    .as_ref()
                    .is_some_and(|(last, _)| (last.0, last.1, last.3) != (key.0, key.1, key.3))
                {
                    released.push(window);
                }
                view.moved = Some((key, now));
                moved = true;
            }
        }
        for window in released {
            self.release_map(window);
        }
        if moved {
            self.stop_around_all();
            self.stop_prepare_all();
            self.stop_searches();
            self.stop_thumbnails(|_, _| true);
        }
    }

    /// The views whose movement of the zoom is over at `now` land ([`View::land`]), and one whose
    /// scale changed leads the windows linked with it as a resize does. It is no move: where the ppi
    /// stays, a view keeps the instant of its last move, and a window led its state too, stopped or
    /// refused. A window led to another ppi has moved. Whether a scale changed.
    fn land(&mut self, now: std::time::Instant) -> bool {
        let rest = self.rest;
        let mut landed = false;
        for window in self.windows.clone() {
            let Some(view) = self.views.get_mut(&window) else {
                continue;
            };
            if view.lands_at(rest).is_none_or(|at| at > now) {
                continue;
            }
            let (scale, drawn) = (view.scale, view.picture_of());
            view.land();
            if view.scale == scale {
                continue;
            }
            landed = true;
            let led: Vec<_> = self
                .linked_with(window)
                .into_iter()
                .filter_map(|led| {
                    let view = self.views.get(&led)?;
                    Some((led, view.picture_of(), view.state.clone()))
                })
                .collect();
            self.sized_anew(window, scale);
            self.keep_move(window, drawn);
            for (led, drawn, state) in led {
                if self.keep_move(led, drawn)
                    && let Some(view) = self.views.get_mut(&led)
                {
                    view.state = state;
                }
            }
        }
        if landed {
            self.stamp_moves(now);
        }
        landed
    }

    /// The region a view shows changed by no move: while its picture is of `drawn`, the
    /// instant of its last move stays. Whether they are.
    fn keep_move(&mut self, window: WindowId, drawn: PictureOf) -> bool {
        let stays = |view: &View| view.picture_of() == drawn;
        if !self.views.get(&window).is_some_and(stays) {
            return false;
        }
        if let Some(key) = self.move_key(window)
            && let Some(view) = self.views.get_mut(&window)
            && let Some((last, _)) = &mut view.moved
        {
            *last = key;
        }
        true
    }

    /// A view's (page, ppi, layers, ceiling, region read) now, if it shows a page: the visible
    /// region, with a shift what it reads ([`View::reads`]).
    fn move_key(&self, window: WindowId) -> Option<crate::view::MoveKey> {
        let view = self.views.get(&window)?;
        let open = view.document.and_then(|id| self.documents.get(&id))?;
        let ppi = view.ppi();
        let document = view.picture_document(&open.document);
        let raster = guarded(|| self.render.raster(document, view.page, ppi)).ok()?;
        let visible = view.reads(&view.field(raster, ppi), ppi)?;
        Some((
            view.page,
            ppi,
            view.picture_drawn(),
            view.ceiling(),
            visible,
            view.repetition(),
        ))
    }

    /// Sets the kept stores' limit before the openings: for the tests of this crate.
    #[cfg(test)]
    pub(crate) fn set_kept_limit(&mut self, bytes: u64) {
        self.keep_most(bytes);
    }

    /// The kept stores' limit, and the formats' readers', are `bytes`.
    fn keep_most(&mut self, bytes: u64) {
        self.kept_limit = bytes;
        self.readers = crate::guest::Readers::new(bytes, crate::guest::IDLE);
    }

    /// The bytes of the files beside a long one ([`FileShares::long_bytes`]).
    pub(crate) fn long_bytes(&self) -> u64 {
        self.file_shares.long_bytes(None)
    }

    /// The bytes the open documents' kept stores hold, the walks of their pages among
    /// them, and the windows' lists of letters, a list for each window.
    pub fn kept_held(&self) -> u64 {
        let stores: u64 = self.documents.values().map(|open| open.kept.held()).sum();
        let letters: u64 = self.views.values().map(|view| view.letters.bytes()).sum();
        stores + letters
    }

    /// The walks of pages started for the open documents:
    /// the timing log and the tests read it.
    pub fn kept_walks_started(&self) -> u64 {
        (self.documents.values())
            .map(|open| open.kept.walks_started())
            .sum()
    }

    /// Lets go of every page's walk and list of letters that nothing reads, in every window:
    /// at each poll under memory pressure, and over
    /// the kept stores' limit before any store. Their memory is freed and reclaimed off this thread,
    /// for the pressure's own reclaim came before; what is read stays, for the next poll would only
    /// walk it again.
    fn drop_unread(&mut self) {
        let mut walks = Vec::new();
        let mut lists = Vec::new();
        for window in self.windows.clone() {
            walks.extend(self.take_unread_geometry(window));
            lists.extend(self.take_unread_letters(window));
        }
        if !(walks.is_empty() && lists.is_empty()) {
            self.drop_and_reclaim((walks, lists), true);
        }
    }

    /// The renders the open documents' kept stores served from a page record.
    pub fn kept_page_hits(&self) -> u64 {
        self.documents
            .values()
            .map(|open| open.kept.page_hits())
            .sum()
    }

    /// The records the open documents' kept stores evicted.
    ///
    pub fn kept_evicted(&self) -> u64 {
        self.documents
            .values()
            .map(|open| open.kept.stats().evicted)
            .sum()
    }

    /// The open documents' kept stores' counters, each summed.
    pub fn kept_counts(&self) -> KeptCounts {
        self.documents.values().map(|open| open.kept.stats()).fold(
            KeptCounts::default(),
            |sum, one| KeptCounts {
                held: sum.held + one.held,
                items: sum.items + one.items,
                pages: sum.pages + one.pages,
                evicted: sum.evicted + one.evicted,
                hits: sum.hits + one.hits,
                misses: sum.misses + one.misses,
                page_hits: sum.page_hits + one.page_hits,
                prepared_hits: sum.prepared_hits + one.prepared_hits,
                prepared_held: sum.prepared_held + one.prepared_held,
                cut_pages_dropped: sum.cut_pages_dropped + one.cut_pages_dropped,
                image_misses: sum.image_misses + one.image_misses,
                resumed: sum.resumed + one.resumed,
                alone: sum.alone + one.alone,
            },
        )
    }

    /// Whether a window's ring job runs.
    pub fn around_running(&self, window: WindowId) -> bool {
        self.views
            .get(&window)
            .is_some_and(|view| view.around.in_flight)
    }

    /// Records `window` as the one in front, as the system's focus says; until a call,
    /// the last window opened.
    pub fn set_front(&mut self, window: WindowId) {
        if self.windows.contains(&window) {
            self.front.retain(|w| *w != window);
            self.front.push(window);
        }
    }

    /// The report's draft.
    pub(crate) fn draft(&self) -> &crate::problem::Draft {
        &self.report.draft
    }

    pub(crate) fn draft_mut(&mut self) -> &mut crate::problem::Draft {
        &mut self.report.draft
    }

    pub(crate) fn report_mut(&mut self) -> &mut crate::problem::Report {
        &mut self.report
    }

    /// The report with the Timing Log, which takes a line at each end of its sending.
    pub(crate) fn report_and_log(&mut self) -> (&mut crate::problem::Report, &mut Timing) {
        (&mut self.report, &mut self.timing)
    }

    pub(crate) fn report_ref(&self) -> &crate::problem::Report {
        &self.report
    }

    pub(crate) fn updates_mut(&mut self) -> &mut crate::updates::Updates {
        &mut self.updates
    }

    pub(crate) fn reopening_mut(&mut self) -> &mut crate::reopen::Reopening {
        &mut self.reopening
    }

    pub(crate) fn reopening_ref(&self) -> &crate::reopen::Reopening {
        &self.reopening
    }

    /// How late the window was last in front among the others; none: never.
    pub(crate) fn front_order(&self, window: WindowId) -> Option<usize> {
        self.front.iter().position(|front| *front == window)
    }

    /// Whether a saved report is being written.
    pub(crate) fn report_saving(&self) -> bool {
        self.report.saving()
    }

    /// The file a window opens now, if from a path.
    pub(crate) fn opening_path(&self, window: WindowId) -> Option<&Path> {
        match &self.opening_sources.get(&window)?.1 {
            Source::Path(path) => Some(path),
            Source::Handle(_) => None,
        }
    }

    pub(crate) fn updates_ref(&self) -> &crate::updates::Updates {
        &self.updates
    }

    /// The window a report is of: the document window a command ran in; from none
    /// or an application window, the document window last in front.
    pub(crate) fn reported_window(&self, ran_in: Option<WindowId>) -> Option<WindowId> {
        let shown = |window: &WindowId| self.windows.contains(window);
        ran_in
            .filter(shown)
            .or_else(|| self.front.iter().rev().copied().find(shown))
    }

    /// The document a window shows.
    pub(crate) fn shown_document(&self, window: WindowId) -> Option<DocumentId> {
        self.views.get(&window).and_then(|view| view.document)
    }

    /// What the document `window` shows was opened from: the same through a reload.
    fn source_shown(&self, window: WindowId) -> Option<&Source> {
        let open = self.documents.get(&self.shown_document(window)?)?;
        Some(&open.source)
    }

    /// Keeps the document a request for a file is made over, where it is made and there
    /// alone: the round that hands it to the Window may bring another one.
    pub(crate) fn note_asked_over(&mut self, request: &WindowRequest) {
        let (WindowRequest::SaveFile {
            window, invocation, ..
        }
        | WindowRequest::SaveFileIn {
            window, invocation, ..
        }
        | WindowRequest::OpenFile {
            window, invocation, ..
        }) = request
        else {
            return;
        };
        let key = (*window, invocation.id.clone());
        match self.source_shown(*window).cloned() {
            Some(source) => self.asked_over.insert(key, source),
            None => self.asked_over.remove(&key),
        };
    }

    /// The document `window` showed as its command `command` last asked for a file
    /// ([`WindowRequest::SaveFile`], [`WindowRequest::OpenFile`]), by what it was opened from; none
    /// where it showed none.
    pub fn asked_over(&self, window: WindowId, command: &str) -> Option<Source> {
        self.asked_over.get(&(window, command.to_string())).cloned()
    }

    /// Sets the limit of the hidden tabs' pictures: for the tests of this crate.
    #[cfg(test)]
    pub(crate) fn set_hidden_limit(&mut self, bytes: u64) {
        self.hidden_limit = bytes;
    }

    /// Whether `window` still shows the document `asked` over ([`Session::asked_over`]): a version
    /// of its file read anew is the same document.
    pub fn still_over(&self, window: WindowId, asked: &Source) -> bool {
        self.source_shown(window) == Some(asked)
    }

    /// The system's memory pressure: acts only when the level rises above the last one
    /// reported, a repeated or lower report only recorded. Warning clears the kept stores of the
    /// documents not in the front window and with no work in flight, lets the formats' readers at
    /// rest go and shrinks the tile cache to
    /// [`WARNED_BYTES`] once, its bound as before; critical clears every store, the tile
    /// cache down to the held tiles, each view's kept composites down to the pinned ones and the
    /// pictures of the hidden tabs. What
    /// nothing reads of the pages' walks and letters goes at the next poll ([`Session::drop_unread`]).
    pub fn on_pressure(&mut self, level: Pressure) {
        let rises = level > self.pressure;
        if rises {
            let stores: Vec<_> = (self.documents.values_mut())
                .map(|open| (open.codes.take_store(), open.small.take_store()))
                .filter(|(codes, small)| codes.is_some() || small.is_some())
                .collect();
            if !stores.is_empty() {
                self.drop_and_reclaim(stores, true);
            }
            // Each in flight holds the store dropped; those in view are asked again without one.
            self.stop_thumbnails(|_, _| true);
            self.check_pressed();
            self.differences_pressed();
            self.readers.rest_all();
        }
        if level != self.pressure {
            self.timing_pressure(level);
            self.note(attend::News::Pressure(level));
        }
        self.pressure = level;
        if !rises {
            return;
        }
        self.stop_walk();
        for window in self.windows.clone() {
            self.release_map(window);
        }
        match level {
            Pressure::Normal => {}
            Pressure::Warning => {
                for id in self.background() {
                    if let Some(open) = self.documents.get(&id) {
                        open.kept.clear();
                    }
                }
                let dropped = self.cache.shrink_later(WARNED_BYTES);
                let off = dropped.len() > FREED_AT_ONCE;
                self.drop_and_reclaim(dropped, off);
            }
            Pressure::Critical => {
                for open in self.documents.values() {
                    open.kept.clear();
                }
                for view in self.views.values_mut() {
                    let pinned = &view.composites;
                    view.composites_kept
                        .retain_pinned(|key| pinned.contains_key(key));
                    Self::drop_far_comments(view);
                }
                self.keep_pictures(0);
                let dropped = self.cache.trim_later();
                let off = dropped.len() > FREED_AT_ONCE;
                self.drop_and_reclaim(dropped, off);
            }
        }
    }

    /// The open documents not shown in the front window and with no work in flight, the least
    /// recently in front first.
    fn background(&self) -> Vec<DocumentId> {
        let front = self
            .front
            .last()
            .and_then(|window| self.views.get(window))
            .and_then(|view| view.document);
        let mut ids: Vec<(Option<usize>, DocumentId)> = self
            .documents
            .keys()
            .filter(|id| Some(**id) != front && !self.working(**id))
            .map(|id| {
                let last = self.front.iter().rposition(|window| {
                    self.views
                        .get(window)
                        .is_some_and(|view| view.document == Some(*id))
                });
                (last, *id)
            })
            .collect();
        ids.sort_by_key(|(last, id)| (*last, id.0));
        ids.into_iter().map(|(_, id)| id).collect()
    }

    /// Whether a document has work in flight: a plates or ground job of one of its
    /// windows running, or a need of one of them not yet asked.
    fn working(&self, id: DocumentId) -> bool {
        self.windows.iter().any(|window| {
            self.views
                .get(window)
                .is_some_and(|view| view.document == Some(id))
                && (self.running.iter().any(|job| {
                    job.window == *window && matches!(job.kind, Kind::Plates | Kind::Ground)
                }) || matches!(self.need(*window), Ok(Some(_))))
        })
    }

    /// While the open documents' kept stores hold more than the limit: lets go of the walks and
    /// letters nothing reads, then clears background stores, the least recently in front first; keeps
    /// the finders' stores within theirs; then gives the tiles what they all leave of Unlimited,
    /// a long file and those beside it too; the hidden tabs' pictures within their own limit;
    /// at every poll.
    fn keep_within(&mut self) {
        let limit = kept_beside(self.kept_limit, self.machine_memory, self.long_bytes());
        let mut held = self.kept_held();
        if held > limit {
            self.drop_unread();
            held = self.kept_held();
            for id in self.background() {
                if held <= limit {
                    break;
                }
                if let Some(open) = self.documents.get(&id) {
                    open.kept.clear();
                    // Anew: a walk that a window reads outlives the store's clearing.
                    held = self.kept_held();
                }
            }
        }
        self.keep_finders_within();
        self.keep_pictures(self.hidden_limit);
        self.fit_tile_memory(self.beside_tiles());
        self.reclaim_stores();
    }

    /// While the hidden tabs' pictures hold more than `limit`, the one shown longest ago gives its
    /// up; its ground stays, and it draws anew when it is shown.
    fn keep_pictures(&mut self, limit: u64) {
        let bytes = |view: &View| (view.shown.as_ref()).map_or(0, |image| image.rgba.len() as u64);
        let hidden = |window: &WindowId| self.views.get(window).filter(|view| view.hidden);
        let mut held: u64 = self.front.iter().filter_map(hidden).map(bytes).sum();
        let mut dropped = Vec::new();
        for window in &self.front {
            if held <= limit {
                break;
            }
            let Some(view) = self.views.get_mut(window).filter(|view| view.hidden) else {
                continue;
            };
            held -= bytes(view);
            dropped.push((view.shown.take(), view.partial.take()));
            view.shown_key = None;
            view.shown_treatment = None;
            view.shown_quick = false;
            view.stands = false;
        }
        if !dropped.is_empty() {
            self.drop_and_reclaim(dropped, true);
        }
    }

    /// Sets how a pass's cells go to engine calls: by each page's mark by default.
    pub fn set_call_rule(&mut self, rule: CallRule) {
        self.call_rule = rule;
    }

    /// Whether views ask a ground; on by default.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn set_ground(&mut self, on: bool) {
        self.ground = on;
    }

    /// Whether first pictures are asked rough; on by default.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn set_rough(&mut self, on: bool) {
        self.rough = on;
    }

    /// The most strips a k 1 call of a view's own pass goes in, 1 for one call:
    /// [`ifpdf_view_drawing::work::STRIPS`] but in the speed driver and in tests.
    #[doc(hidden)]
    pub fn set_strips(&mut self, most: usize) {
        self.strips = most;
    }

    /// Sets the estimate of the window's document's page at a pass kind and the ppi's octave.
    ///
    #[cfg(test)]
    pub(crate) fn set_estimate(
        &mut self,
        window: WindowId,
        pass: (usize, u8, u32),
        fixed: f64,
        cell: f64,
    ) {
        let document = self.views.get(&window).and_then(|view| view.document);
        if let Some(open) = document.and_then(|id| self.documents.get_mut(&id)) {
            open.marks.set_estimate(pass, fixed, cell);
        }
    }

    /// The split rule's probe verdicts of the window's document: f̂ and ĉ by page,
    /// pass kind and octave, for the measurements.
    pub fn call_estimates(&self, window: WindowId) -> Vec<Estimate> {
        self.views
            .get(&window)
            .and_then(|view| view.document)
            .and_then(|id| self.documents.get(&id))
            .map(|open| open.marks.estimates())
            .unwrap_or_default()
    }

    /// Draws from `cache` (the application's, over its disk store) from now on; with
    /// `app.cache.free.disk` on, what an earlier run left in the store goes now.
    pub fn set_tile_cache(&mut self, cache: TileCache) {
        self.cache = cache;
        self.keep_open_tiles();
    }

    /// Sets the extension of each id of a command, a tool or a quality control tool: the
    /// registrar's way, with its points.
    pub fn set_owners(&mut self, owners: HashMap<&'static str, &'static str>) {
        self.owners = owners;
    }

    /// Sets which ids are commands, and the extensions registered: the registrar's way, with its
    /// points.
    pub(crate) fn set_registered(
        &mut self,
        commands: HashSet<&'static str>,
        extensions: Vec<&'static str>,
    ) {
        self.commands = commands;
        self.registered = extensions;
    }

    /// Whether the command `id` is registered, gray or not: what runs one that is not is not shown.
    /// The Window's own, which no registry has (`display.calibrate`), is not. A session that no registrar
    /// gave its points to ([`Registrar::give_points`](crate::Registrar::give_points)) cannot tell and
    /// says yes.
    pub fn registered(&self, id: &str) -> bool {
        self.commands.is_empty() || self.commands.contains(id)
    }

    /// The tools' gates, by id: the registrar's way, with its points.
    pub fn set_gates(&mut self, gates: HashMap<&'static str, crate::ToolGate>) {
        self.gates = gates;
    }

    /// Whether the tool `id` can be taken in `window` now: its gate, if it has one, open.
    /// The one predicate of the toolbar's and the menus' graying, of `tool.pick`'s refusal and of
    /// the hand's return. A gray one ([`Session::gray`]) cannot.
    pub fn tool_available(&self, window: WindowId, id: &str) -> bool {
        !self.gray(id)
            && !(self.is_differences(window) && self.of_another(id))
            && self.gates.get(id).is_none_or(|gate| gate(self, window))
    }

    /// Whether the command `id` has anything to act on in `window` now: not one of those that ask
    /// what no reader of a format gives, smoothing and outlines, over a document that is not a PDF,
    /// the modes' by any extension; nor
    /// smoothing over pages of lines alone, which are drawn with none ([`View::ceiling`]); nor the
    /// embedded profiles of CMYK objects where the document has none that differs; nor the return to the
    /// file's own profile where none is given, or one is being read; nor Simulate Seamless Print over a page
    /// shown at an angle; nor the angle where the page stands upright ([`Session::can_turn`]); nor Arrange
    /// with one window; nor the link's with no window to link with, or none linked. The one
    /// predicate of the menus' and the toolbar's graying and of the window's run of a command, by a
    /// key too. A gray one ([`Session::gray`]) has not, whatever it would act on.
    pub fn command_available(&self, window: WindowId, id: &str) -> bool {
        if self.gray(id) || self.is_differences(window) && self.off_differences(id) {
            return false;
        }
        const SMOOTHS: [crate::CommandId; 2] = [smoothing::SMOOTHING, smoothing::SMOOTHING_SET];
        let smooths = || SMOOTHS.iter().any(|of| of.as_str() == id);
        if id == crate::viewing::RELOAD.as_str() {
            return self.can_reload(window);
        }
        if id == simulation::SIMULATION_OWN.as_str() {
            return self.has_foreign_profile(window);
        }
        if ARRANGES.iter().any(|of| of.as_str() == id) {
            return self.frames.len() >= 2;
        }
        if id == crate::arrangement::DRAWER_SHOWN.as_str() {
            return self.in_named(window);
        }
        if let Some(available) = self.link_available(window, id) {
            return available;
        }
        if let Some(available) = self.tab_available(window, id) {
            return available;
        }
        if id == crate::viewing::TURN_TO.as_str() {
            return self.can_turn(window);
        }
        let Some(view) = self.views.get(&window) else {
            return true;
        };
        // It repeats an upright frame.
        if id == repeat::REPEAT_ON.as_str() && !view.repeats() && view.askew().is_some() {
            return false;
        }
        if object_profiles::PROFILES_USED.as_str() == id {
            return self.has_object_profiles(window);
        }
        !((view.means || view.lines) && smooths() || view.means && self.mode_entry(id).is_some())
    }

    /// Whether the page of `window` can be shown at any angle: not
    /// with no page, not while the window repeats its page, not in the tab Differences, and not where the
    /// file's reader draws upright pages alone.
    pub(crate) fn can_turn(&self, window: WindowId) -> bool {
        let Some(view) = self.views.get(&window) else {
            return false;
        };
        let turns = || {
            let open = view.document.and_then(|id| self.documents.get(&id));
            open.is_some_and(|open| open.document.turns())
        };
        !view.repeats() && !self.is_differences(window) && turns()
    }

    /// The window's tool in hand gives way to the Hand once it cannot be taken.
    fn release_tools(&mut self, window: WindowId) {
        let Some(tool) = self.tool(window) else {
            return;
        };
        if !self.tool_available(window, tool) {
            _ = self.pick_tool(window, crate::viewing::HAND);
        }
    }

    /// Takes the owners of the composite's fields, once every extension has registered.
    pub(crate) fn set_fields(&mut self, fields: Vec<crate::extension::FieldEntry>) {
        self.fields = fields;
    }

    /// Takes the modes of the window beside Preview, once every extension has registered.
    pub(crate) fn set_modes(&mut self, modes: Vec<crate::extension::ModeEntry>) {
        self.modes = modes;
    }

    /// The formats beside PDF that open now, their extensions on, but for those the program leaves
    /// out ([`Session::formats_known`]): each one's name and the file extensions it names. A file
    /// that goes to a command opens no document.
    pub fn formats(&self) -> impl Iterator<Item = (&str, &[String])> {
        self.formats_known()
            .filter(|format| format.opens())
            .filter(|format| self.extension_on(format.extension()))
            .map(|format| (&*format.decl().name, &*format.decl().extensions))
    }

    /// The formats without those the program leaves out
    /// ([`crate::Availability::withheld_formats`]) and those whose files go to a command it leaves
    /// out ([`crate::Availability::withheld`]): a file of such a format is one View does not know.
    pub(crate) fn formats_known(&self) -> impl Iterator<Item = &crate::guest::Format> + Clone {
        (self.formats.iter()).filter(|format| {
            !self.withheld_format(&format.decl().id)
                && (format.command()).is_none_or(|command| !self.withheld(command))
        })
    }

    /// Takes the formats the extensions read, once every one has registered.
    pub(crate) fn set_formats(&mut self, formats: Vec<crate::guest::Format>) {
        self.formats = formats;
    }

    /// Takes the switches beside any quality control tool, once every extension has registered.
    pub(crate) fn set_switches(&mut self, switches: Vec<crate::extension::SwitchEntry>) {
        self.switches = switches;
    }

    /// The switches offered beside any quality control tool (their extensions on), in the order
    /// they registered.
    pub(crate) fn switches(&self) -> impl Iterator<Item = &dyn crate::extension::Switch> {
        (self.switches.iter())
            .filter(|entry| self.extension_on(entry.source))
            .map(|entry| entry.switch.as_ref())
    }

    /// The part of `field` of the window's treatment, by its owner while its extension is on: of
    /// `Outlines` the owner of the window's mode, none in Preview.
    pub(crate) fn field_part(
        &self,
        field: crate::extension::TreatField,
        window: WindowId,
    ) -> Option<crate::view::Treatment> {
        // A document that is not a PDF has no outlines: a mode kept from another shows it as it is.
        //
        let of_mode = match field {
            crate::extension::TreatField::Repeat => None,
            crate::extension::TreatField::Outlines => {
                let means = self.views.get(&window).is_some_and(|view| view.means);
                Some(self.mode_owner(window).filter(|_| !means)?)
            }
        };
        let entry = (self.fields.iter())
            .filter(|entry| of_mode.is_none_or(|owner| owner == entry.source))
            .find(|entry| entry.field == field)?;
        (self.extension_on(entry.source)).then(|| entry.owner.treatment(self, window))
    }

    /// The extension `id` is on, whoever holds the id: not switched off by the user, and not
    /// unavailable ([`crate::Availability`]). One left out of the program with no module's guest in
    /// its place is off; any other id the switch does not act on is on, whatever the store holds
    /// for it. One stopped is on too, though nothing of it is called any more:
    /// [`Session::extension_stopped`].
    pub fn extension_on(&self, id: &str) -> bool {
        !self.left_out(id)
            && self.unavailable(id).is_none()
            && (!self.switchable(id) || self.chosen(id))
    }

    /// The extension `id` is stopped: a call of its guest, of its attendant or of another own part
    /// panicked, or its guest failed so that View ended it. It is so from that moment to the end of
    /// the session, whatever its switch. It takes no lock, so it may be asked at every turn and inside
    /// a call of any extension. False of one only switched off, and of an id that is no extension's.
    pub fn extension_stopped(&self, id: &str) -> bool {
        self.guest(id).is_some_and(|guest| guest.is_stopped())
    }

    /// The user's own switch of the extension `id`.
    pub(crate) fn chosen(&self, id: &str) -> bool {
        self.start.extensions.get(id) != Some(&false)
    }

    /// The one predicate of the switch: the command, tool or quality control tool `id` is
    /// offered, its extension on and itself not left out by the program
    /// ([`crate::Availability::withheld`], [`Session::set_site`]) nor by the system. Asked by
    /// everything a window offers and by the registry's run. A gray one ([`Session::gray`]) is
    /// offered, to stand at its place, also where its extension is unavailable; the user's own
    /// switch of that extension wins.
    pub fn offers(&self, id: &str) -> bool {
        let stands = |extension: &str| {
            self.extension_on(extension)
                || self.gray(id) && !self.left_out(extension) && self.chosen(extension)
        };
        !self.withheld(id)
            && !self.not_here().iter().any(|not| not.as_str() == id)
            && (self.owners.get(id)).is_none_or(|extension| stands(extension))
    }

    /// The commands this system cannot carry out: on Linux those of Window › Arrange, for on Wayland
    /// a client cannot place a window and on X11 View knows no work area.
    pub(crate) fn not_here(&self) -> &'static [crate::CommandId] {
        match self.keys.platform() {
            crate::Platform::Linux => &ARRANGES,
            _ => &[],
        }
    }

    /// The extension that registered the command, tool or quality control tool `id`.
    pub fn owner(&self, id: &str) -> Option<&'static str> {
        self.owners.get(id).copied()
    }

    /// Takes the registered tools and panels, with who registered each panel, once every
    /// extension has registered: commands cannot see the registrar. Refuses a panel whose
    /// context names a tool nobody registered (`panel.context`), so the order of registration
    /// does not matter and a misspelled name stops the start.
    pub fn set_points(
        &mut self,
        tools: Vec<&'static str>,
        panels: Vec<(&'static str, PanelSpec)>,
    ) -> Result<(), Error> {
        for (source, spec) in &panels {
            for context in &spec.contexts {
                let PanelContext::Tool(tool) = context else {
                    continue;
                };
                if !tools.contains(tool) {
                    return Err(Error::new("panel.context")
                        .arg("panel", spec.id)
                        .arg("context", tool)
                        .arg("source", source));
                }
            }
        }
        self.tools = tools;
        let first = self.panel_sources.is_empty();
        self.panel_sources = (panels.iter())
            .map(|(source, spec)| (spec.id, *source))
            .collect();
        self.panels = (panels.into_iter().map(|(_, spec)| spec))
            .filter(|spec| ![self.middle, self.state_panel].contains(&Some(spec.id)))
            .collect();
        let start = std::mem::replace(&mut self.start, Arrangement::defaults(&[]));
        self.start = start.merge(&self.panels);
        if first && self.middle.is_some() {
            self.start.layout = self.first_layout();
        }
        for frame in self.frames.values_mut() {
            let arrangement = std::mem::replace(&mut frame.arrangement, self.start.clone());
            frame.arrangement = arrangement.merge(&self.panels);
        }
        self.bring_arrangements();
        Ok(())
    }

    /// The current tool of a window.
    pub fn tool(&self, window: WindowId) -> Option<&str> {
        self.hand(window).map(|hand| hand.tool.as_str())
    }

    /// Whether a page is on the screen in some window.
    pub(crate) fn shows_a_page(&self) -> bool {
        self.views.values().any(|view| view.shown().is_some())
    }

    /// The arrangement of a window's frame.
    pub fn arrangement(&self, window: WindowId) -> Option<&Arrangement> {
        self.frame(window).map(|frame| &frame.arrangement)
    }

    /// Sets the arrangement a new window starts with, merged with the registered panels: the
    /// store's, read at start.
    /// A stored fixed Piece Size sets the call rule; a stored Auto leaves it as it is, so a
    /// rule set before (`set_call_rule`) stays. The memory cache takes the stored
    /// bound.
    pub fn set_start_arrangement(&mut self, arrangement: Arrangement) {
        self.start = arrangement.merge(&self.panels);
        self.bring_start();
        self.tell_switches();
        self.timing.set_keep(self.start.keep_logs);
        if self.start.piece != 0 {
            self.call_rule = CallRule::Blocks(self.start.piece);
        }
        self.around = Around::of(&self.start.around);
        self.rest_order = RestOrder::of(&self.start.rest_order);
        self.map = self.start.deeper_map;
        self.bound_tile_memory();
        self.remake_methods();
        self.spread_overlay();
        self.spread_process();
        // The store is read after the extensions registered: a built-in one's settings come from
        // the keys it kept before, once and here alone.
        self.settings_from_before();
        self.remake_shortcuts();
        self.keys.tell_unread_later();
        self.tell_unread_keys();
    }

    /// The arrangement a new window starts with.
    pub fn start_arrangement(&self) -> &Arrangement {
        &self.start
    }

    /// The arrangement last changed, if any changed since the last call: what the store writes.
    pub fn take_arrangement_change(&mut self) -> Option<Arrangement> {
        std::mem::take(&mut self.changed).then(|| self.start.clone())
    }

    /// `tool.pick`: makes the registered tool `id` the window's current tool (`tool.unknown`
    /// else), by [`Session::pick_tool_by`], reading the page shown where its section's setting
    /// asks.
    pub(crate) fn pick_tool(&mut self, window: WindowId, id: &str) -> Result<(), Error> {
        self.pick_tool_by(window, id, true)
    }

    /// The check whose section holds a tool.
    fn holder(&self, tool: &str) -> Option<&'static str> {
        self.checks()
            .find(|check| check.tool() == Some(tool))
            .map(|check| check.spec().id)
    }

    /// Whether the section on in a window, one with a tool, was left for another tool: its marks
    /// and its words are not drawn.
    pub(crate) fn section_aside(&self, window: WindowId) -> bool {
        self.hand(window).is_some_and(|hand| hand.aside)
    }





    pub(crate) fn pick_tool_by(
        &mut self,
        window: WindowId,
        id: &str,
        reads: bool,
    ) -> Result<(), Error> {
        let Some(&tool) = self.tools.iter().find(|tool| **tool == id) else {
            return Err(Error::new("tool.unknown").arg("id", id));
        };
        self.gray_tool(tool)?;
        if !self.offers(tool) {
            return Err(self.off_error(self.owner(tool).unwrap_or(tool)));
        }
        if !self.tool_available(window, tool) {
            return Err(Error::new("tool.unavailable").arg("id", tool));
        }
        let Some(was) = self.hand(window).map(|hand| hand.tool.clone()) else {
            return Ok(());
        };
        let section = self.holder(tool);
        let held = self.holder(&was).is_some();
        if let Some(check) = section {
            if self.view(window).and_then(|view| view.check) != Some(check) {
                self.put_check(window, check);
            }
            self.show_section(window, crate::QUALITY);
        }
        let on_tool = (self.check(window)).is_some_and(|check| check.tool().is_some());
        if let Some(hand) = self.hand_mut(window) {
            if section.is_some() {
                if was != tool && !held {
                    hand.kept = Some(was.clone());
                }
                hand.aside = false;
            } else if was != tool && on_tool {
                hand.aside = true;
            }
        }
        self.take_tool(window, tool, true);
        if was != tool && reads {
            self.read_by_setting(window, tool)?;
        }
        Ok(())
    }

    /// The page shown read where the tool's section asks it at each pick:
    /// a guest's tool is told to its guest
    /// ([`Session::tell_shown`]), whose own setting decides.
    fn read_by_setting(&mut self, window: WindowId, tool: &str) -> Result<(), Error> {
        let shown = (self.views.get(&window)).is_some_and(|view| view.document.is_some());
        if !shown {
            return Ok(());
        }
        self.tell_shown(window, tool);
        Ok(())
    }

    /// The hand changed to `tool`, a registered one: a drawer whose context stops holding closes,
    /// and a press of the Ink Meter is cut. A drawer offered by its guest's answer closes only
    /// where that held before the change and does not after it: one the page alone hides stays
    /// open for when the page comes back. None closes in an arrangement with the column: another one
    /// stands there for it and the width stays, so it comes back with its tool and moves nothing.
    /// `clears`: another tool takes the frame held away;
    /// a session's own put of a check gives a tool back with the frame just read kept.
    pub(crate) fn take_tool(&mut self, window: WindowId, tool: &'static str, clears: bool) {
        let Some(was) = self.hand(window).map(|hand| hand.tool.clone()) else {
            return;
        };
        // The points are set in files that stand still.
        if tool == linked::LINK_POINTS.as_str() {
            self.stop_blinking(window);
        }
        // Of a layout not in effect the tabs that have it are asked: a guest may offer its drawer in
        // one of them and not in this one.
        let holds = |session: &Session, of: Option<&'static str>, open: &str| {
            let spec = session.panels.iter().find(|p| p.id == open);
            let tabs = session.tabs_of_layout(window, of);
            let offered = |p: &PanelSpec, tab| session.drawer_offered_in(tab, p, false);
            spec.is_some_and(|p| tabs.iter().any(|tab| offered(p, *tab)))
        };
        // The tool is the window's, so this is of every layout it has, not of the one in effect alone:
        // else a drawer would open by itself in another tab once the tool is back.
        let mut drawers = self.open_drawers(window);
        drawers.retain(|(of, _)| !of.is_some_and(|of| self.column_of(of)));
        drawers.retain(|(of, open)| {
            let spec = self.panels.iter().find(|p| p.id == open);
            let asked = spec.is_some_and(|p| p.contexts.contains(&PanelContext::Asked));
            !asked || holds(self, *of, open)
        });
        if was != tool && clears {
            self.clear_frame(window);
        }
        if was != tool {
            self.forget_brought(window);
            // Another tool asks for the page's walk and letters anew, stopped or not.
            if let Some(view) = self.views.get_mut(&window) {
                view.geometry.stopped = false;
                view.letters.stopped = false;
            }
        }
        if let Some(hand) = self.hand_mut(window) {
            hand.tool = tool.to_string();
        }
        for (of, open) in drawers {
            if !holds(self, of, &open) {
                self.close_drawer(window, of, &open);
            }
        }
        self.cut_press(window);
    }

    /// The hand after the check on in a window changed from `before` to `after`: with
    /// `hand` (`check.pick`), a section's tool comes into it; a section closed, or replaced, with
    /// its tool in the hand gives the kept tool back, Hand where none; the session's own put of
    /// a check moves the hand only so (`hand` false), the frame just read staying.
    pub(crate) fn check_hand(
        &mut self,
        window: WindowId,
        before: Option<&'static str>,
        after: Option<&'static str>,
        hand: bool,
    ) {
        let tool_of = |id: Option<&'static str>| {
            let check = id.and_then(|id| self.checks().find(|c| c.spec().id == id));
            check.and_then(|check| check.tool())
        };
        let (old, new) = (tool_of(before), tool_of(after));
        let now = self.tool(window).map(str::to_string);
        let holds_old = old.is_some() && now.as_deref() == old;
        let holds_new = new.is_some() && now.as_deref() == new;
        if before != after
            && let Some(hand) = self.hand_mut(window)
        {
            hand.aside = false;
        }
        if let Some(new) = new.filter(|_| hand && !holds_new) {
            _ = self.pick_tool_by(window, new, true);
        } else if holds_old && before != after {
            let kept = (self.hand_mut(window)).and_then(|hand| hand.kept.take());
            let back = kept
                .filter(|kept| !self.gray(kept))
                .and_then(|kept| self.tools.iter().copied().find(|tool| *tool == kept))
                .unwrap_or(crate::HAND);
            self.take_tool(window, back, hand);
        }
    }

    /// The registered tools' ids, in registration order.
    pub fn tools(&self) -> &[&'static str] {
        &self.tools
    }

    /// The registered panels' specs, in registration order, those of an extension off among
    /// them, without the one in the middle ([`Session::middle`]): what an arrangement is merged with. What a window offers is
    /// [`Session::offered_panels`].
    pub fn panels(&self) -> &[PanelSpec] {
        &self.panels
    }

    /// The panels a window offers: the registered ones whose extension is on, in
    /// registration order. Read by everything that shows, lists or opens a panel.
    pub fn offered_panels(&self) -> Vec<&PanelSpec> {
        (self.panels.iter())
            .filter(|spec| self.panel_off(spec.id).is_none())
            .collect()
    }

    /// The extension that registered the panel `id`.
    pub(crate) fn panel_source(&self, id: &str) -> Option<&'static str> {
        self.panel_sources.get(id).copied()
    }

    /// The extension of the panel `id`, when it is switched off.
    pub(crate) fn panel_off(&self, id: &str) -> Option<&'static str> {
        (self.panel_source(id)).filter(|source| !self.extension_on(source))
    }

    /// Asks the ink definitions of each later opening from `resources`.
    pub fn set_resources(&mut self, resources: Arc<dyn Resources>) {
        self.resources = resources;
    }

    /// What an append to the file of `document` builds on, by the host [`Session::disk`]: the version
    /// shown. It stays right for `ifpdf_view_host::append_rebuilt` after appends of this program that
    /// are not shown yet; where another program has written since, the append is refused and nothing is
    /// written. None where [`Session::document_path`] gives none: a PDF an extension made, a document of
    /// a host.
    pub fn base(&self, document: DocumentId) -> Option<Base> {
        self.document_path(document)?;
        let open = self.documents.get(&document)?;
        let shown = Digest(open.document.file_hash());
        let (version, length) = (&open.version.version, open.version.length);
        self.disk.hold(&open.handle, version, length, shown);
        Some(Base {
            handle: open.handle.clone(),
            version: self.disk.told(&open.handle, version),
            length: open.version.length,
        })
    }

    /// The host "files on a disk".
    pub fn disk(&self) -> &Arc<DiskHost> {
        &self.disk
    }

    /// The open windows, in the order they opened.
    pub fn windows(&self) -> &[WindowId] {
        &self.windows
    }

    fn next_window(&mut self) -> WindowId {
        self.next += 1;
        WindowId(self.next)
    }

    /// Records a new window with an empty view.
    pub fn open_window(&mut self) -> WindowId {
        self.forget_closed();
        let id = self.next_window();
        let row = self.tabs.alone(id);
        self.windows.push(id);
        self.front.push(id);
        let smoothing =
            smoothing::Smoothing::stored(self.start.smoothing, self.start.smoothing_grid);
        self.views.insert(
            id,
            View {
                smoothing,
                units: self.units(),
                inks: Inks::of(Arc::clone(&self.methods), self.overlay()),
                ..View::default()
            },
        );
        self.frames.insert(row, self.new_frame(id));
        self.timing_window(id, true);
        id
    }

    /// Forgets a window, stopping its jobs; `false` if it was not open.
    pub fn close_window(&mut self, id: WindowId) -> bool {
        self.telling_tabs(|session| session.forget_window(id))
    }

    pub(super) fn forget_window(&mut self, id: WindowId) -> bool {
        self.end_differences_of(id);
        let differences = self.tabs.compared(id);
        self.stop_blinking_of(id);
        let before = self.windows.len();
        if self.unopened(id) {
            self.pane_goes_back(id);
        }
        self.keep_closed(id);
        self.work_goes(id);
        if self.windows.contains(&id) {
            self.end_wait(id, Ended::Closed);
            self.timing_window(id, false);
        }
        self.windows.retain(|window| *window != id);
        self.stop_jobs(id, None);
        let jobs = self
            .running
            .extract_if(.., |job| job.window == id)
            .collect();
        self.overview_jobs.remove(&id);
        self.end_gift(simulation::GiftFor::Window(id));
        let at_door: Vec<_> = (self.at_door)
            .extract_if(.., |(job, _)| job.window == id)
            .collect();
        for (_, result) in at_door {
            self.drop_result(result);
        }
        self.release_map(id);
        self.measuring.remove(&id);
        let removed_view = self.views.remove(&id);
        self.tell_guests(id, |window| ifpdf_view_extension::Request::Closed {
            window,
        });
        self.unlink(id);
        self.drop_waiting(id);
        self.forget_objects(id);
        self.forget_catch(id);
        self.pictures.forget(id);
        self.near.remove(&id);
        self.let_finish.remove(&id);
        self.came_in.remove(&id);
        self.window_bytes.remove(&id);
        self.colors.remove(&id);
        self.words.remove(&id);
        let (row, seen) = (self.tabs.of(id), self.tabs.is_seen(id));
        // The tab shown now takes its place among the windows in front.
        if let Some(shown) = self.tabs.close(id)
            && self.views.get(&shown).is_some_and(|view| view.hidden)
        {
            self.front_after(shown, id);
        }
        if let Some(row) = row {
            // A hidden tab that closes changes no pane.
            self.panels_follow(row, seen);
            self.drop_empty_row(row);
        }
        (self.repaired.get_mut())
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&id);
        (self.sheets.get_mut())
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&id);
        (self.looked.get_mut())
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&id);
        self.opening_sources.remove(&id);
        self.end_reload(id);
        self.files.forget(id);
        self.remaking.remove(&id);
        self.asking.remove(&id);
        self.told_by.remove(&id);
        self.refused.remove(&id);
        self.unseen.remove(&id);
        self.asked_over.retain(|(window, _), _| *window != id);
        self.drop_unused_with(removed_view, jobs);
        self.front.retain(|window| *window != id);
        self.settle_tabs();
        if let Some(of) = differences {
            self.linked.links.untie(id);
            self.differences_common.remove(&id);
            self.differing.forget(id);
            for file in of.files() {
                self.see(file, self.seen_now(file));
            }
        }
        self.panes_changed();
        self.windows.len() != before
    }

    /// The view of a window.
    pub fn view(&self, window: WindowId) -> Option<&View> {
        self.views.get(&window)
    }

    /// The pointer over a window's surface: its point over the shown page, `None` off
    /// it, and its place on the surface with the modifiers, `None` after a `Leave`. The
    /// shell calls it on every pointer event, before the tool's; it stores the two only.
    pub fn pointer(&mut self, window: WindowId, event: &crate::PointerEvent) {
        if let Some(view) = self.views.get_mut(&window) {
            view.pointer = event.page;
            let at = [event.surface.x, event.surface.y];
            view.pointer_at = (event.kind != crate::PointerKind::Leave).then_some((at, event.mods));
        }
    }

    /// Whether a job of the session runs.
    pub fn busy(&self) -> bool {
        self.map_runs() || self.walk_job.is_some() || self.busy_but_map()
    }

    /// Whether the map's job runs.
    pub fn map_runs(&self) -> bool {
        self.running.iter().any(|job| job.kind == Kind::Map)
    }

    /// Whether a job of the session runs but the map's and the walk's for the warnings of colors:
    /// `tile_time` never waits for either.
    pub fn busy_but_map(&self) -> bool {
        self.works_but_map() || self.attendance_busy()
    }

    /// Whether a job of View's own runs, the map's too.
    fn works(&self) -> bool {
        self.map_runs() || self.walk_job.is_some() || self.works_but_map()
    }

    fn works_but_map(&self) -> bool {
        self.running.iter().any(|job| job.kind != Kind::Map)
            || self.info_job.is_some()
            || self.comments.runs()
            || !self.die_jobs.is_empty()
            || !self.overview_jobs.is_empty()
            || !self.gifts.is_empty()
            || !self.at_door.is_empty()
            || self.thumbnailing.runs()
            || self.curve.busy()
            || self.keys.busy()
            || self.files.reading()
    }

    /// The file information of an open document; `None` for a document no view shows.
    pub fn file_info(&self, document: DocumentId) -> Option<&InfoState> {
        self.info.get(&document)
    }

    /// The profile the pictures of an open document are shown through; `None` for a document no
    /// view shows.
    pub fn picture_profile(&self, document: DocumentId) -> Option<&PictureProfile> {
        self.documents.get(&document).map(|open| &open.picture)
    }

    /// Whether the window shows its page at an angle with an image that asks to be smoothed where it is
    /// enlarged: the engine has no such filter on a slant; or is of
    /// a link with a file at an angle, and is drawn without it. Not said before the
    /// file's record is read.
    pub fn images_unsmoothed(&self, window: WindowId) -> bool {
        (self.views.get(&window))
            .is_some_and(|view| (view.tilt != Tilt::NONE || view.unsmoothed) && self.smooths(view))
    }

    /// Whether the page `view` shows has an image that asks to be smoothed, once the file's record tells.
    fn smooths(&self, view: &View) -> bool {
        let info = view.document.and_then(|id| self.info.get(&id));
        info.is_some_and(|info| match info {
            InfoState::Ready(info) => {
                info.filters_images(view.page, view.layers.choice == LayerChoice::Document)
            }
            InfoState::Reading | InfoState::Failed(_) => false,
        })
    }

    /// All files of a link of which one is at an angle are drawn without the smoothing of images, where
    /// the page shown has such an image: on a slant the engine has none,
    /// and an image slanted in its file, which the angle brings upright, would be smoothed alone. The tab
    /// Differences as its second file. Whether one changed.
    fn unsmooth_linked(&mut self) -> bool {
        let leans = |view: &View| view.tilt != Tilt::NONE;
        if !(self.views.values()).any(|view| leans(view) || view.unsmoothed) {
            return false;
        }
        let unsmoothed = |view: &View, window: WindowId| {
            let others = self.linked.links.others(window);
            let mut others = others
                .iter()
                .filter_map(|other| self.views.get(other))
                .peekable();
            let at_an_angle = others.peek().is_some() && (leans(view) || others.any(leans));
            at_an_angle && self.smooths(view)
        };
        let changed = self.views.iter().filter_map(|(window, view)| {
            let mark = unsmoothed(view, *window);
            (mark != view.unsmoothed).then_some((*window, mark))
        });
        let changed: Vec<(WindowId, bool)> = changed.collect();
        for (window, mark) in &changed {
            self.restart_picture(*window, |view| view.unsmoothed = *mark);
            self.forget_prepared(*window);
        }
        !changed.is_empty()
    }

    /// The status line's words on the picture of a window: by which profile it is.
    pub fn preview_status(&self, window: WindowId) -> &'static str {
        let document = self.views.get(&window).and_then(|view| view.document);
        match document.and_then(|id| self.picture_profile(id)) {
            Some(PictureProfile::Own { .. }) => "status-preview-own",
            _ => "status-preview",
        }
    }

    /// The Window tells how the colors of the display `window` is on are seen, none before the
    /// system's answer. Whether it is another one than before.
    pub fn set_color(
        &mut self,
        window: WindowId,
        color: Option<crate::display::DisplayColor>,
    ) -> bool {
        let mut another = false;
        for window in self.told_of(window) {
            if self.colors.get(&window) != color.as_ref() {
                another = true;
                match color.clone() {
                    Some(color) => self.colors.insert(window, color),
                    None => self.colors.remove(&window),
                };
            }
        }
        another
    }

    /// The status line's words on by which profile the colors of `window` are seen; none before the
    /// system's answer, and where nobody asks the system.
    pub fn color_status(&self, window: WindowId) -> Option<crate::display::ColorStatus> {
        Some(self.colors.get(&window)?.status(self.start.display_profile))
    }

    /// Changes the view of a window by `change`.
    pub(crate) fn with_view(&mut self, window: WindowId, change: impl FnOnce(&mut View)) {
        if let Some(view) = self.views.get_mut(&window) {
            change(view);
        }
    }

    /// Sets a window's last message for a refusal the Window finds before any command runs
    /// (a path that is not Unicode).
    pub fn refuse(&mut self, window: WindowId, error: Error) {
        self.told_by.remove(&window);
        self.refused.remove(&window);
        if let Some(unseen) = self.unseen.get_mut(&window) {
            unseen.told = None;
        }
        if let Some(view) = self.views.get_mut(&window) {
            view.message = Some(error);
        }
    }

    /// As [`Session::refuse`], of a command the window refused, or of a text a field did not take: it
    /// stands until the person's next command ([`Session::drop_refusal`]).
    pub fn refuse_command(&mut self, window: WindowId, error: Error) {
        self.refuse(window, error.clone());
        if self.views.contains_key(&window) {
            self.refused.insert(window, error);
        }
    }

    /// The word of the last refused command goes, a command of the person's running in the window; any
    /// other message stays.
    pub fn drop_refusal(&mut self, window: WindowId) {
        let Some(refused) = self.refused.remove(&window) else {
            return;
        };
        if let Some(view) = self.views.get_mut(&window)
            && view.message() == Some(&refused)
        {
            view.message = None;
        }
    }

    /// Whether the window's message is the word of a refused command, which [`Session::drop_refusal`]
    /// will end.
    pub fn command_refused(&self, window: WindowId) -> bool {
        (self.refused.get(&window)).is_some_and(|refused| {
            (self.views.get(&window)).is_some_and(|view| view.message() == Some(refused))
        })
    }

    /// As [`Session::refuse`], for files opened together whose openings each lacked `permission`
    /// ([`Session::lacked`]): the window keeps it with the message, as with the failure of its own
    /// opening.
    pub fn refuse_lacking(&mut self, window: WindowId, error: Error, permission: FilePermission) {
        self.refuse(window, error.clone());
        self.unseen.entry(window).or_default().told = Some((error, permission));
    }

    /// The permission that would have shown the program the file of the window's opening of this
    /// `number`, which failed; none once a later one has failed there.
    pub fn lacked(&self, window: WindowId, number: u64) -> Option<FilePermission> {
        let (of, permission) = self.unseen.get(&window)?.failed?;
        (of == number).then_some(permission)
    }

    /// [`Sandbox::installation`] of the one the program runs in.
    pub(crate) fn installation(&self) -> Option<&'static str> {
        self.sandbox.as_ref()?.installation()
    }

    /// The Flatpak sandbox the program runs in, which the Window reads at its start.
    pub fn set_sandbox(&mut self, sandbox: Option<Sandbox>) {
        self.sandbox = sandbox.map(Arc::new);
    }

    /// The permission that would have shown the program the file of the window's last opening, or each
    /// file of a group, while the window's message is that failure. It is the opening's own word, never
    /// an argument of the message: an extension may tell any message.
    pub fn lacking(&self, window: WindowId) -> Option<FilePermission> {
        let (error, permission) = self.unseen.get(&window)?.told.as_ref()?;
        (self.view(window)?.message() == Some(error)).then_some(*permission)
    }

    /// The Window reports the document area of a window: logical pixels and its display scale.
    /// Fit fits again; a fixed scale keeps the page point at the area's center, but near an edge of
    /// the page a larger area moves that point rather than add gray, and the former area gives it
    /// back (`View::stand`);
    /// `Natural` and `Pixels` are recomputed. The display stays.
    pub fn set_area(&mut self, window: WindowId, width: f64, height: f64, scale: f64) {
        let area = area_of(width, height, scale);
        self.place_told(window, Some(area), None);
    }

    /// The Window reports where the free part of the document area of a window begins, below the bars and
    /// strips that lie over its top, logical pixels from there. The page stands where it stood; its signs stand below
    /// ([`Session::signs`]).
    pub fn set_free_top(&mut self, window: WindowId, top: f64) {
        for tab in self.area_of_tab(window) {
            if let Some(view) = self.views.get_mut(&tab) {
                view.free_top = top;
            }
        }
    }

    /// The Window reports the display its window is on; none where the system names none.
    /// Natural Size follows it; a fixed scale stays, and its
    /// percent changes.
    pub fn set_display(&mut self, window: WindowId, display: Option<Display>) {
        self.place_told(window, None, Some(display));
    }

    /// The area and the display of an event that reports both (a move across scales): one
    /// layout.
    pub fn set_place(
        &mut self,
        window: WindowId,
        width: f64,
        height: f64,
        scale: f64,
        display: Option<Display>,
    ) {
        let area = area_of(width, height, scale);
        self.place_told(window, Some(area), Some(display));
    }

    /// [`Session::place`] of what a window of the system tells of `window`. Its tabs share one place
    /// for the page: what it tells of the tab shown is that of every hidden tab linked with
    /// nothing or with the one shown, so that one turned to stands right from its first picture. A tab linked
    /// elsewhere only takes it at the turn: taken unseen, its zoom would leave the ratio kept by its
    /// link, or move a page of another window.
    fn place_told(
        &mut self,
        window: WindowId,
        area: Option<crate::view::Area>,
        display: Option<Option<Display>>,
    ) {
        // The display is the window's, the area the pane's.
        let (drawn, here) = (self.told_of(window), self.area_of_tab(window));
        let mut unseen = self.tabs(window).to_vec();
        unseen.retain(|tab| {
            let linked = self.linked_with(*tab);
            let shares = linked.is_empty() || linked.contains(&window);
            self.is_shown(window) && !drawn.contains(tab) && shares
        });
        // These take it first: what is drawn, leading, moves them within their new limits.
        let unseen: Vec<_> = (unseen.into_iter())
            .filter_map(|tab| Some((tab, self.take_place(tab, area, display.clone())?)))
            .collect();
        for window in drawn {
            self.place(
                window,
                area.filter(|_| here.contains(&window)),
                display.clone(),
            );
        }
        for (tab, scale) in unseen {
            self.sized_unseen(tab, scale);
        }
    }

    /// [`Session::take_place`], and where anything changed, the zoom lead by [`Session::sized_anew`].
    pub(crate) fn place(
        &mut self,
        window: WindowId,
        area: Option<crate::view::Area>,
        display: Option<Option<Display>>,
    ) {
        if let Some(scale) = self.take_place(window, area, display) {
            self.sized_anew(window, scale);
        }
    }

    /// Takes the area and the display given, the view's own where none, and the pixels per inch
    /// the kept widths give the display; where any changed, lays the view out once, as an area
    /// action unless the tab is hidden, and gives the scale it had. Nothing changed, nothing is done.
    ///
    fn take_place(
        &mut self,
        window: WindowId,
        area: Option<crate::view::Area>,
        display: Option<Option<Display>>,
    ) -> Option<f64> {
        let kept = self.kept_displays().to_vec();
        let view = self.views.get(&window)?;
        let area = area.unwrap_or(view.area);
        let display = display.unwrap_or_else(|| view.display.clone());
        let (ppi, measure) = crate::display::in_effect(display.as_ref(), &kept);
        if view.area == area
            && view.display == display
            && view.display_ppi == ppi
            && view.measure == measure
        {
            return None;
        }
        let begun = (!self.hidden(window))
            .then(|| self.area_begin(window))
            .flatten();
        let view = self.views.get_mut(&window)?;
        if view.display != display || view.display_ppi != ppi {
            let described = &display;
            tracing::info!(
                window = window.0,
                described = ?described,
                ppi,
                source = ?measure,
                "the window's display"
            );
        }
        let scale = view.scale;
        view.display = display;
        view.display_ppi = ppi;
        view.measure = measure;
        let before = view.drawn().lines;
        view.area = area;
        view.relayout(Keep::Place);
        if view.drawn().lines != before {
            self.forget_prepared(window);
        }
        self.area_ran(begun);
        Some(scale)
    }

    /// Opens `source` in `window`: an opening job under a new opening generation; the opening
    /// and the picture in flight are stopped, and the view no longer counts as drawing.
    pub fn open(&mut self, window: WindowId, source: Source, jobs: &Jobs) {
        self.file_question_closed(window);
        self.begin_opening(window, source, None, jobs);
        self.drop_waiting(window);
    }

    /// [`Session::open`] but for the files that wait for the window's document; `answer` is that of
    /// the document made anew. The document shown stands still for the first [`READING`] of the
    /// reading, and lives again where that goes on ([`Session::go_on_beside`]), once a PDF of the file
    /// is being made ([`Session::start_making`]) or the opening failed.
    fn begin_opening(
        &mut self,
        window: WindowId,
        source: Source,
        answer: Option<Answered>,
        jobs: &Jobs,
    ) {
        let Some(generation) = self.opens_now(window, &source) else {
            return;
        };
        let beside = self.looks_beside();
        let shows = self.shows(window, true);
        let readers = Arc::clone(&self.readers);
        let formats: Vec<_> = self.formats_known().cloned().collect();
        let settings = self.maker_settings(&formats, answer);
        let guard = self.opening_guard();
        let sandbox = self.sandbox.clone();
        let lacks = Arc::new(OnceLock::new());
        self.unseen.entry(window).or_default().asked = Arc::clone(&lacks);
        let job = Job::new(move |stop| {
            let formats = (&formats[..], &readers, &settings, guard);
            let sandbox = (sandbox.as_deref(), &*lacks);
            open_job(&beside, formats, sandbox, source, shows, stop)
        });
        self.opening_runs(window, generation, job, jobs);
    }

    /// The document shown in `window`, of which `reader` describes the pages, opens again as
    /// `again` has it: nothing of its file is read, so what
    /// is known of a newer version of it stays. The generation of the opening.
    fn begin_again(
        &mut self,
        window: WindowId,
        reader: &Arc<crate::guest::ReaderFile>,
        again: crate::guest::Again,
        jobs: &Jobs,
    ) -> Option<u64> {
        let open = self.shown(window)?;
        let (source, of) = (
            open.source.clone(),
            (open.handle.clone(), open.version.clone()),
        );
        let name = self.views.get(&window)?.name.clone()?;
        let waits = self.reload_waits(window);
        let generation = self.opens_now(window, &source)?;
        self.reload_comes_again(window, waits);
        let (beside, shows) = (self.looks_beside(), self.shows(window, true));
        let reader = Arc::clone(reader);
        let job = Job::new(move |stop| {
            let (document, made) = reader.again(again, stop)?;
            let bytes = document.made_bytes().unwrap_or_else(|| document.bytes());
            let by = Some(Stopper::Job(stop.clone()));
            let hold = (shows.weighs.shares).take_unweighed(bytes, by);
            opened(
                (name, of.0, of.1, hold),
                document,
                made,
                shows,
                &beside,
                stop,
            )
        });
        self.opening_runs(window, generation, job, jobs);
        Some(generation)
    }

    /// Ends what `window` does, for it opens `source` now: the generation of that opening.
    fn opens_now(&mut self, window: WindowId, source: &Source) -> Option<u64> {
        if !self.views.contains_key(&window) {
            return None;
        }
        self.forget_closed();
        self.timing_opening(window);
        // Its own window's piece of any kind; of the others a look runs on.
        self.stop_search(window);
        self.stop_searches();
        self.clear_frame(window);
        let view = self.views.get_mut(&window)?;
        view.opening_generation += 1;
        raise_picture(view);
        trial::drop_trial(view);
        view.in_flight = None;
        view.composing = None;
        stop_ground(view);
        view.coming = Coming::Reads;
        // The old document's picture is stopped; it is asked again where the reading takes long.
        if view.state == DrawState::Drawing {
            view.state = DrawState::Idle;
        }
        let generation = view.opening_generation;
        (self.opening_sources).insert(window, (generation, source.clone()));
        self.end_reload(window);
        self.stop_but_host(window);
        Some(generation)
    }

    fn opening_runs(&mut self, window: WindowId, generation: u64, job: Job, jobs: &Jobs) {
        let handle = jobs.spawn_reading(job);
        let log = self.job_spawned(Some(window), "opening", Vec::new());
        self.running.push(Running {
            window,
            kind: Kind::Opening,
            generation,
            trial: 0,
            handle,
            log,
        });
    }

    /// The settings of the extensions of `formats` that make PDFs, with the person's `answer`.
    fn maker_settings(
        &self,
        formats: &[crate::guest::Format],
        answer: Option<Answered>,
    ) -> MakerSettings {
        let of_makers = &self.start_arrangement().extension_settings;
        let by = (formats.iter())
            .filter(|format| format.gives_pdf())
            .map(|format| {
                let id = format.extension();
                let given = Given {
                    settings: of_makers.get(id).cloned().unwrap_or_default(),
                    answer: answer.clone(),
                };
                (id, given)
            })
            .collect();
        MakerSettings {
            by,
            before: None,
            folders: Arc::clone(&self.folders),
        }
    }

    /// `view.draw.stop`: stops the picture and the opening in flight; nothing draws until the
    /// view changes. The print's numbers that wait are taken first, or the next poll would find
    /// them changed and draw again.
    pub fn stop_drawing(&mut self, window: WindowId) {
        if !self.views.contains_key(&window) {
            return;
        }
        // While the window waits it ends the wait only: the level goes on at rest.
        if self
            .views
            .get(&window)
            .is_some_and(|view| view.prepare.waits.is_some())
        {
            self.end_wait(window, Ended::User);
            return;
        }
        // Whether the stop leaves the window half drawn, asked before it gives the picture a new
        // generation; a second one changes nothing in it.
        let short = (self.views.get(&window)).is_some_and(|view| match view.state {
            DrawState::Stopped => view.stopped_short,
            DrawState::Refused(_) => false,
            _ => !view.finished(),
        });
        if self.numbers_wait(window) {
            self.treat(window);
        }
        self.timing_stopped(window);
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        raise_picture(view);
        view.opening_generation += 1;
        view.in_flight = None;
        view.composing = None;
        stop_ground(view);
        if let Some(trial) = &mut view.trial {
            trial.applying = false;
        }
        view.coming = Coming::Nothing;
        view.around.stop();
        view.comment_layers.stop();
        view.prepare.stop();
        view.map.stop();
        view.deeper.stop();
        // A stop ends a Piece Size redraw's filter, as a failed pass does: the next
        // view change draws by the usual rule.
        view.fresh = None;
        view.drop_picture_before();
        if view.document.is_some() {
            view.state = DrawState::Stopped;
            view.stopped_short = short;
        }
        self.drop_waiting(window);
        self.leave_reload(window);
        self.stop_check_in(window);
        self.stop_differences();
        self.hold_geometry(window);
        self.hold_letters(window);
        self.hold_memberships(window);
        // Nobody would begin a reload again that nothing told of.
        let quiet = self.reloads_quietly(window);
        self.stop_kinds(window, |kind| {
            kind != Kind::Host && !(quiet && kind == Kind::Reload)
        });
        self.halt_meter(window);
        self.halt_passes(window);
        self.halt_frame(window);
        let document = self.shown_document(window).map(attend::JobOf::Document);
        self.stop_attended(|_, of| of == attend::JobOf::Window(window) || Some(of) == document);
        self.note(attend::News::Stopped { window });
        // The area wished while the file was read whose reading this stop ended.
        self.turn_area(window);
    }

    /// Goes to the page `to` gives from the page shown and the page count; a page outside the
    /// document changes nothing. The zoom mode stays: fit fits the new page, a fixed scale shows
    /// its top left corner.
    pub fn go_to_page(&mut self, window: WindowId, to: impl FnOnce(usize, usize) -> usize) {
        self.telling_links(|session| session.turn_to_page(window, to));
    }

    /// The whole of [`Session::go_to_page`] but the news of the links.
    fn turn_to_page(&mut self, window: WindowId, to: impl FnOnce(usize, usize) -> usize) {
        if self.refused_waiting(window) {
            return;
        }
        let from = self.spot(window);
        let Some(view) = self.views.get(&window) else {
            return;
        };
        let Some(id) = view.document else {
            return;
        };
        let page = to(view.page, view.pages);
        if page == view.page || page == 0 || page > view.pages {
            return;
        }
        self.drop_notches(window, page);
        let size = self
            .documents
            .get(&id)
            .map(|open| guarded(|| self.render.size(&open.document, page)));
        let boxes = self.documents.get(&id).map(|open| {
            guarded(|| self.render.boxes(&open.document, page)).map_err(|e| draw_error(&e))
        });
        self.clear_mark(window);
        self.clear_frame(window);
        self.cut_press(window);
        self.stop_jobs(window, Some(Kind::Ground));
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        view.page = page;
        view.brought = None;
        view.zoomed_in = None;
        view.boxes = boxes;
        view.shown = None;
        view.shown_key = None;
        view.shown_treatment = None;
        view.shown_quick = false;
        view.held = None;
        view.partial = None;
        view.ground = Ground {
            generation: view.ground.generation + 1,
            ..Ground::default()
        };
        view.overview = None;
        view.composites.clear();
        if let Some(trial) = &mut view.trial {
            trial.bases.clear();
            trial.folds.clear();
            trial.owns.clear();
            trial.own_folds.clear();
            trial.spare = None;
        }
        view.state = DrawState::Idle;
        match size {
            Some(Ok(size)) => {
                if let Some(open) = self.documents.get(&id) {
                    view.take_page(&open.document, size);
                }
                self.lay_out(window);
            }
            Some(Err(error)) => refuse_page(view, &error),
            None => {}
        }
        self.refresh_inks(window);
        self.tell_guests(window, |window| ifpdf_view_extension::Request::Page {
            window,
        });
        self.moved_from(window, from);
    }

    /// Lays out the page a window just came to; with a repeat its frame is taken first, for the
    /// stage is the frame's.
    fn lay_out(&mut self, window: WindowId) {
        if self.views.get(&window).is_some_and(View::repeats) {
            self.treat(window);
        }
        self.with_view(window, |view| view.relayout(Keep::Corner));
    }

    /// Sets the zoom mode, keeping the page point at `at` (logical pixels of the area; the
    /// center by default); near an edge of the page the zoom moves that point rather than add gray,
    /// and a zoom back about it gives the place back (`View::stand`).
    pub fn set_zoom(&mut self, window: WindowId, zoom: Zoom, at: Option<[f64; 2]>) {
        self.zoom_to(window, at, |_| Some((zoom, None)));
    }

    /// Gives the view the zoom `to` makes of it, with its movement where it is a part of one
    /// ([`Session::set_zoom`]); where `to` gives none, nothing changes.
    fn zoom_to(
        &mut self,
        window: WindowId,
        at: Option<[f64; 2]>,
        to: impl FnOnce(&View) -> Option<(Zoom, Option<Loose>)>,
    ) {
        if self.refused_waiting(window) {
            return;
        }
        let from = self.spot(window);
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        if view.document.is_none() {
            return;
        }
        let Some((zoom, loose)) = to(view) else {
            return;
        };
        view.zoom = zoom;
        view.loose = loose;
        let at = at.unwrap_or_else(|| view.center());
        view.relayout(Keep::Zoom(at));
        resume(view);
        self.moved_from(window, from);
    }

    /// Zooms so the rectangle `[left, top, right, bottom]` (logical pixels of the area) fills
    /// the area: the scale times the smaller ratio of the area's side to the
    /// rectangle's, a side of zero length left out, within the level's limits and of a whole ppi,
    /// rounded down as Fit's, so that the whole rectangle stays in the window; the rectangle's
    /// center goes to the area's, then the pan limits hold. With no document, or a rectangle
    /// with no side, nothing.
    pub fn zoom_rect(&mut self, window: WindowId, [left, top, right, bottom]: [f64; 4]) {
        if self.refused_waiting(window) {
            return;
        }
        let spot = self.spot(window);
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        if view.document.is_none() {
            return;
        }
        let area = view.area();
        let ratios = [(area.width, right - left), (area.height, bottom - top)];
        let factor = ratios
            .into_iter()
            .filter(|(_, side)| *side > 0.0)
            .map(|(area, side)| area / side)
            .fold(f64::INFINITY, f64::min);
        if !(factor.is_finite() && factor > 0.0) {
            return;
        }
        let Some(zoom) = view.zoom_filling(factor) else {
            return;
        };
        view.zoom = zoom;
        view.loose = None;
        let from = [(left + right) / 2.0, (top + bottom) / 2.0];
        let to = view.center();
        view.relayout(Keep::Move { from, to });
        resume(view);
        self.moved_from(window, spot);
    }

    /// Brings a rectangle of the page shown to the middle of the window, where it fills half the
    /// document's area; a rectangle of nearly that size already, or larger, only moves there: equal
    /// ones are looked at one after another without a new zoom, and none is brought farther.
    pub(crate) fn bring(&mut self, window: WindowId, rect: crate::PageRect) {
        if self.refused_waiting(window) {
            return;
        }
        let Some(view) = self
            .views
            .get(&window)
            .filter(|view| view.page == rect.page)
        else {
            return;
        };
        let Some([left, top, right, bottom]) = meter::shown_rect(view, rect) else {
            return;
        };
        let ends = [
            view.area_point([left, top]),
            view.area_point([right, bottom]),
        ];
        let [Some([x0, y0]), Some([x1, y1])] = ends else {
            return;
        };
        let (middle, sides) = (
            [(x0 + x1) / 2.0, (y0 + y1) / 2.0],
            [(x1 - x0).abs().max(1.0), (y1 - y0).abs().max(1.0)],
        );
        let area = view.area();
        let factor = (area.width / sides[0]).min(area.height / sides[1]) / 2.0;
        if factor <= 1.1 {
            let center = view.center();
            self.pan(window, center[0] - middle[0], center[1] - middle[1]);
        } else {
            let [x, y] = middle;
            let [w, h] = sides;
            self.zoom_rect(window, [x - w, y - h, x + w, y + h]);
        }
    }

    /// Gives a text to the clipboard: the shell takes it after the command.
    pub fn copy(&mut self, text: String) {
        self.copied = Some(text);
    }

    /// The text for the clipboard, once.
    pub fn take_copy(&mut self) -> Option<String> {
        self.copied.take()
    }

    /// Zooms by `factor`, keeping the area's center ([`Session::zoom_about`]).
    pub fn zoom_by(&mut self, window: WindowId, factor: f64) {
        self.zoom_about(window, factor, None);
    }

    /// Zooms by `factor` from where the steps before came to, keeping the page point at `at`
    /// (logical pixels of the area; the center by default). A step is shown at the whole ppi beside
    /// at once, a part of a movement exact until the view rests ([`View::zoomed_by`]); a factor
    /// that changes no zoom changes nothing.
    pub(crate) fn zoom_about(&mut self, window: WindowId, factor: f64, at: Option<[f64; 2]>) {
        self.zoom_to(window, at, |view| view.zoomed_by(factor));
    }

    /// Changes how the window shows its page by `f`, keeping the page point under the
    /// area's center; then Fit fits the shown sides again and the pan limits hold. With no
    /// document, nothing. It stops nothing: the page and, but for a Fit that changes the scale,
    /// the ppi stay, and the shown picture stands at once in the new orientation.
    pub fn orient(&mut self, window: WindowId, f: impl FnOnce(Orientation) -> Orientation) {
        self.look(window, None, |orientation, tilt| (f(orientation), tilt));
    }

    /// [`Session::orient`] with the angle the page is shown turned by beside the orientation,
    /// keeping the page point at `at` (logical pixels of the area;
    /// the center by default). Another angle is another picture: the one shown stands until the new one
    /// comes. While the window repeats its page the angle stays as it is (10), and so does that of a linked
    /// file, whatever `f` gives; one whose reader draws no page at an angle (15) stands
    /// upright.
    pub fn look(
        &mut self,
        window: WindowId,
        at: Option<[f64; 2]>,
        f: impl FnOnce(Orientation, Tilt) -> (Orientation, Tilt),
    ) {
        let linked = self.linked(window);
        self.turn_linked(window, at, |orientation, tilt| {
            let (orientation, to) = f(orientation, tilt);
            (orientation, if linked { tilt } else { to })
        });
    }

    /// [`Session::look`] that gives a linked file another angle too: who calls it writes the stands made
    /// for that angle in the same run.
    pub(super) fn turn_linked(
        &mut self,
        window: WindowId,
        at: Option<[f64; 2]>,
        f: impl FnOnce(Orientation, Tilt) -> (Orientation, Tilt),
    ) {
        if self.refused_waiting(window) {
            return;
        }
        let from = self.spot(window);
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        if view.document.is_none() {
            return;
        }
        let center = at.unwrap_or_else(|| view.center());
        let mut point = view.page_point(center);
        let back = view.orientation.back();
        let (orientation, tilt) = f(view.orientation, view.tilt);
        view.orientation = orientation;
        let open = view.document.and_then(|id| self.documents.get(&id));
        let turns = open.is_some_and(|open| open.document.turns());
        let tilt = if turns { tilt } else { Tilt::NONE };
        let leans = tilt != view.tilt && !view.repeats();
        if let Some(open) = open.filter(|_| leans) {
            let upright = point.and_then(|point| view.upright_point(point));
            view.lean_anew(&open.document, tilt);
            point =
                (upright.zip(view.upright)).map(|(point, size)| apply(tilt.affine(size), point));
        }
        // The side reverses an Opaque ink's covering: the covered composites and the
        // trial's bases of the other side are stale. Technical and Varnish inks lie over all.
        if view.orientation.back() != back
            && (view.inks.every().iter()).any(|ink| view.inks.kind(&ink.name) == InkKind::Opaque)
        {
            raise_composite(view);
        }
        if let Some(at) = point.and_then(|point| view.area_point(point)) {
            view.origin = [
                view.origin[0] + center[0] - at[0],
                view.origin[1] + center[1] - at[1],
            ];
        }
        view.relayout(Keep::At(center));
        resume(view);
        if leans {
            self.leant(window);
            // At once: the tab is led by the file below, as a page of its sides.
            if let Some(of) = self.differences_of(window).filter(|of| of.second == window) {
                self.lean_as(of.tab, window);
            }
        }
        self.moved_from(window, from);
    }

    /// The page of `window` stands at another angle ([`View::lean_anew`]).
    fn leant(&mut self, window: WindowId) {
        self.restart_picture(window, |_| ());
        // The way the inks are shifted by turns with the page.
        self.sync_over(window);
        self.tell_guests(window, |window| ifpdf_view_extension::Request::Frame {
            window,
        });
    }

    /// The view `window` leans as `as_file` does, both on one document.
    pub(super) fn lean_as(&mut self, window: WindowId, as_file: WindowId) {
        let Some((document, tilt)) =
            (self.views.get(&as_file)).and_then(|view| Some((view.document?, view.tilt)))
        else {
            return;
        };
        let view = (self.views.get_mut(&window))
            .filter(|view| view.document == Some(document) && view.tilt != tilt);
        if let Some((view, open)) = view.zip(self.documents.get(&document)) {
            view.lean_anew(&open.document, tilt);
            view.relayout(Keep::Place);
            self.leant(window);
        }
    }

    /// Moves the page by `(dx, dy)` logical pixels within the pan limits.
    pub fn pan(&mut self, window: WindowId, dx: f64, dy: f64) {
        if self.refused_waiting(window) {
            return;
        }
        let from = self.spot(window);
        if let Some(view) = self.views.get_mut(&window)
            && view.document.is_some()
        {
            view.pan(dx, dy);
            resume(view);
            self.moved_from(window, from);
        }
    }

    /// The place the window shows now.
    pub(crate) fn spot(&self, window: WindowId) -> Option<Spot> {
        self.views.get(&window)?.spot()
    }

    /// Tells the window's history that its view may have moved from `from`, and moves the windows
    /// linked with it. The five functions above are all that move a view after its opening,
    /// and the switch of the repeat; a resize, a new frame and the end of a movement of
    /// the zoom lead by [`Session::sized_anew`].
    pub(crate) fn moved_from(&mut self, window: WindowId, from: Option<Spot>) {
        self.end_zoomed_in(window);
        self.note_move(window, from);
        self.lead_from(window, from);
    }

    /// Writes the move of a view from `from` into its history.
    fn note_move(&mut self, window: WindowId, from: Option<Spot>) {
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        if let (Some(from), Some(here)) = (from, view.spot())
            && !here.near(&from, 1e-6)
        {
            view.history.leave(from, std::time::Instant::now());
        }
    }

    /// The view goes to the place before (`back`) or after in its history; at either end
    /// nothing changes.
    pub fn step_view(&mut self, window: WindowId, back: bool) {
        if self.refused_waiting(window) {
            return;
        }
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        let Some(here) = view.spot() else {
            return;
        };
        let Some(to) = view.history.step(here, back) else {
            return;
        };
        self.go_to_spot(window, &to);
        self.lead_from(window, Some(here));
    }

    /// The view goes to `to`, a place of its document; its history has no part in it.
    pub(crate) fn go_to_spot(&mut self, window: WindowId, to: &Spot) {
        self.in_one_step(window, |session| {
            session.go_to_page(window, |_, _| to.page);
            session.look(window, None, |_, _| (to.orientation, to.tilt));
            session.set_zoom(window, to.zoom, None);
            // The last of all: the pan limits are those of the page, the turn and the scale.
            if let Some(view) = session.views.get_mut(&window)
                && let Some(at) = view.spot_at(to)
            {
                let middle = view.center();
                view.pan(middle[0] - at[0], middle[1] - at[1]);
            }
        });
    }

    /// Applies every finished job on the calling thread and starts the pictures the views need;
    /// whether anything shown changed.
    pub fn poll(&mut self, jobs: &Jobs) -> bool {
        if self.turned {
            return false;
        }
        let began = std::time::Instant::now();
        self.stages = PollStages::new(began);
        self.touched.clear();
        self.timing.set_workers(jobs.workers());
        self.pool = jobs.workers();
        let asked = self.asked();
        // Before the results: a job of an extension gone since is stopped, not applied.
        let mut changed = self.poll_availability();
        changed |= self.end_stopped(began);
        let mut done = Vec::new();
        for job in std::mem::take(&mut self.running) {
            match job.handle.try_result() {
                Some(result) => done.push((job, result)),
                None => self.running.push(job),
            }
        }
        self.stages.results = done.len();
        // Every result's `job.end` at the poll's start before any is applied: an applied result
        // writes its lines later (`placed`), and the log's `t` never goes back.
        for (job, result) in &done {
            self.job_result(job, result, began);
        }
        for (job, result) in done {
            if !self.touched.contains(&job.window) {
                self.touched.push(job.window);
            }
            changed |= match job.kind {
                Kind::Plates => self.apply_plates(job.window, job.generation, result),
                Kind::Composite => {
                    self.apply_composite(job.window, job.generation, job.trial, result)
                }
                Kind::Apply => self.apply_applied(job.window, result),
                // Of an opening since ended or replaced: a document of gigabytes may be in it.
                Kind::Opening | Kind::Making if !self.awaits(job.window, job.generation) => {
                    self.drop_result(result);
                    false
                }
                // A reading that took long is a `Making` by now ([`Session::go_on_beside`]).
                Kind::Opening | Kind::Making => match making_of(result) {
                    Ok(making) => self.start_making(job.window, job.generation, making, jobs),
                    Err(result) if self.waits_at_door(job.window, &result) => {
                        self.at_door.push((job, result));
                        false
                    }
                    Err(result) => self.apply_opening(job.window, job.generation, result),
                },
                Kind::Reload => self.apply_reload(job.window, job.generation, result),
                Kind::Meter => {
                    let changed = self.apply_meter(job.window, job.generation, result);
                    if changed {
                        self.area_read(job.window);
                    }
                    changed
                }
                Kind::Original => self.apply_original(job.window, job.generation, result),
                Kind::Ground => self.apply_ground(job.window, job.generation, result),
                Kind::Host => self.apply_host(job.window, job.generation, result),
                Kind::Around => self.apply_around(job.window, job.generation, result),
                Kind::Prepare => self.apply_prepare(job.window, job.generation, result),
                Kind::Deeper => self.apply_deeper(job.window, job.generation, result),
                Kind::CommentLayers => {
                    self.apply_comment_layers(job.window, job.generation, result)
                }
                Kind::Map => self.apply_map(job.window, job.generation, result),
                Kind::Search => self.apply_search(job.window, job.generation, result),
                Kind::Coverage => self.apply_check(job.generation, result),
                Kind::Differences => self.apply_differences(job.generation, result),
                Kind::Codes => self.apply_reading(job.window, result),
                Kind::Frame => self.apply_frame(job.window, job.generation, result),
                Kind::Geometry => self.apply_geometry(job.window, job.generation, result),
                Kind::Widths => self.apply_widths(job.window, job.generation, result),
                Kind::Letters => self.apply_letters(job.window, job.generation, result),
                Kind::Objects => self.apply_objects(job.window, job.generation, result),
                Kind::Memberships => self.apply_memberships(job.window, job.generation, result),
                Kind::Catch => {
                    self.apply_catch(job.window, job.generation, result);
                    false
                }
            };
        }
        changed |= self.apply_info();
        changed |= self.apply_walk();
        changed |= self.apply_comments();
        // Before the points are read again: they ask whether the page has such a profile.
        self.hear_profiles(false);
        changed |= self.apply_dies();
        changed |= self.poll_saves();
        changed |= self.report.poll(jobs, &mut self.timing);
        let language = self.language();
        changed |= self.updates.poll(jobs, language.tag());
        changed |= self.check_by_itself(jobs);
        self.hand_over(jobs);
        changed |= self.poll_files(jobs);
        changed |= self.poll_gifts(jobs);
        changed |= self.poll_reopening();
        changed |= self.poll_curve();
        changed |= self.poll_key_files();
        changed |= self.attend(jobs);
        changed |= std::mem::take(&mut self.rearranged);
        // After the attendants, which may say an arrangement, and before the pictures start.
        changed |= self.settle_drawers();
        self.end_goings();
        // After the attendants, which may stop or end the one that opens it, and before the
        // pictures start: no later poll is sure to come.
        if self.methods.open != self.methods_open() {
            self.remake_methods();
            changed = true;
        }
        changed |= self.join_panes();
        let applied = std::time::Instant::now();
        self.polled = applied;
        self.stamp_moves(applied);
        changed |= self.land(applied);
        // Before the treatments are made: no later poll is sure to come.
        changed |= self.differences_as_file();
        changed |= self.unsmooth_linked();
        self.settle_check();
        self.settle_differences();
        self.go_on_beside(applied);
        changed |= self.turn_long();
        let running = self.running.len();
        changed |= self.schedule(jobs);
        changed |= self.schedule_thumbnails();
        changed |= self.schedule_overviews(jobs);
        changed |= self.schedule_meter(jobs);
        changed |= self.schedule_frames(jobs);
        if self.walk_waited() {
            self.walk_gives_way();
        }
        self.schedule_check(jobs);
        changed |= self.schedule_differences(jobs);
        changed |= self.schedule_search(jobs);
        changed |= self.schedule_dies(jobs);
        self.schedule_geometry(jobs);
        self.schedule_letters(jobs);
        self.schedule_catch(jobs);
        changed |= self.schedule_objects(jobs);
        self.schedule_memberships(jobs);
        // A page's notes that changed refresh the panels, as a pass's end does: an
        // open Messages gains the rows of a page drawn.
        let notes = self.cache.notes_changes();
        changed |= notes != self.notes_seen;
        self.notes_seen = notes;
        self.start_info(jobs);
        self.start_walk(jobs);
        self.start_comments(jobs);
        self.start_host(jobs);
        self.start_look(jobs);
        self.start_attended(jobs);
        if self.pressure > Pressure::Normal {
            self.drop_unread();
        }
        self.keep_within();
        // The formats' readers that nothing has asked for a time: theirs is memory.
        self.readers.rest(std::time::Instant::now());
        // A hidden document that cannot have the tool would take it from the whole row.
        for row in self.rows() {
            if let Some(window) = self.row_shown(row) {
                self.release_tools(window);
            }
        }
        self.stages.apply = applied.duration_since(began);
        self.stages.schedule = applied.elapsed();
        self.stages.spawned |= self.running.len() > running;
        let touched = std::mem::take(&mut self.touched);
        self.poll_line(self.stages, &touched);
        self.touched = touched;
        changed || self.asked() > asked
    }

    /// A job's result taken: its `job.end` line, and a
    /// plates job's full k recorded.
    fn job_result(&mut self, job: &Running, result: &JobResult, at: std::time::Instant) {
        if !self.timing.on() {
            return;
        }
        let current = self.views.get(&job.window).map(|view| match job.kind {
            Kind::Plates => view.picture_generation,
            Kind::Composite => view.composite_generation,
            Kind::Opening | Kind::Making => view.opening_generation,
            Kind::Host => view.document.map_or(0, |id| id.0),
            Kind::Meter | Kind::Original => view.meter_generation,
            Kind::Ground => view.ground.generation,
            Kind::Around => view.around.generation,
            Kind::Prepare => view.prepare.generation,
            Kind::Deeper => view.deeper.generation(),
            Kind::CommentLayers => view.comment_layers.generation,
            Kind::Map => view.map.generation,
            Kind::Search => view.search.generation,
            Kind::Frame => view.held_frame.generation,
            Kind::Geometry | Kind::Widths => view.geometry.generation,
            Kind::Letters => view.letters.generation,
            Kind::Reload => self.files.reload_number(job.window).unwrap_or_default(),
            Kind::Apply
            | Kind::Coverage
            | Kind::Differences
            | Kind::Codes
            | Kind::Objects
            | Kind::Memberships
            | Kind::Catch => job.generation,
        });
        let (outcome, code) = match result {
            Ok(_) if job.log.stop.is_some() => ("stopped", None),
            Ok(_) if current != Some(job.generation) => ("stale", None),
            Ok(_) => ("finished", None),
            Err(JobError::Stopped) => ("stopped", None),
            Err(error) => ("failed", Some(error.to_error().code)),
        };
        let call = result
            .as_ref()
            .ok()
            .and_then(|value| schedule::call_log(value.as_ref()));
        let ran = CallLog::ran(&job.handle, outcome);
        if let (Some(call), "finished") = (&call, outcome)
            && let Some(full) = call.1.clone()
        {
            self.record_full_k(job.window, full);
        }
        let kind = Session::job_kind(job.kind);
        self.job_ended(
            Some(job.window),
            kind,
            &job.log,
            (outcome, code),
            call.as_ref().map(|(log, _)| log).or(ran.as_ref()),
            at,
        );
    }

    /// Spawns the host's job of each document installed: its ink definitions for the document's
    /// handle. A host error gives none, with a debug trace.
    fn start_host(&mut self, jobs: &Jobs) {
        for (window, document, handle) in std::mem::take(&mut self.host_queue) {
            let resources = Arc::clone(&self.resources);
            let job = jobs.spawn(Job::new(move |_| {
                let definitions = resources.inks(&handle).unwrap_or_else(|error| {
                    tracing::debug!(%error, "the host's ink definitions");
                    Vec::new()
                });
                Ok(Box::new(definitions))
            }));
            let log = self.job_spawned(Some(window), "host", Vec::new());
            self.running.push(Running {
                window,
                kind: Kind::Host,
                generation: document.0,
                trial: 0,
                handle: job,
                log,
            });
        }
    }

    /// Applies the host's ink definitions of the document of number `document`, while the window
    /// shows it: an opening begun or stopped since changes nothing of them.
    fn apply_host(&mut self, window: WindowId, document: u64, result: JobResult) -> bool {
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        if view.document != Some(DocumentId(document)) {
            return false;
        }
        let definitions = match result {
            Ok(value) => value
                .downcast::<Vec<InkDefinition>>()
                .map(|definitions| *definitions)
                .unwrap_or_default(),
            Err(JobError::Stopped) => return false,
            Err(error) => {
                tracing::debug!(error = %error.to_error(), "the host's ink definitions");
                Vec::new()
            }
        };
        view.inks.host = Some(definitions);
        self.arrive(window);
        true
    }

    /// The inks listed again on a source's arrival; a change of the inks shown
    /// raises the composite generation only, as an ink command does.
    fn arrive(&mut self, window: WindowId) {
        let before = self.shown_inks(window);
        self.refresh_inks(window);
        self.compose_if_shown_differs(window, &before);
    }

    /// Raises the composite generation of a window whose inks shown are other than `before`;
    /// a stopped drawing goes on.
    pub(crate) fn compose_if_shown_differs(&mut self, window: WindowId, before: &ShownInks) {
        let after = self.shown_inks(window);
        if let Some(view) = self.views.get_mut(&window)
            && *before != after
        {
            raise_composite(view);
            if matches!(view.state, DrawState::Stopped) {
                view.state = DrawState::Idle;
            }
        }
    }

    /// The library of printing methods.
    pub(crate) fn library(&self) -> &Methods {
        &self.methods
    }

    /// The methods an ink of `window` can be given in its picker: the built-ins, the
    /// user's own, then the names its document gives, or an ink of it has, that no entry has.
    /// "Not Set" is not among them.
    pub fn method_choices(&self, window: WindowId) -> Vec<MethodName> {
        let none = || Inks::of(Arc::clone(&self.methods), self.overlay()).method_choices();
        (self.views.get(&window)).map_or_else(none, |view| view.inks.method_choices())
    }

    /// The methods an ink of an open window has and no entry does, each once, in the order of the
    /// windows and their inks.
    pub(crate) fn named_in_documents(&self) -> Vec<MethodName> {
        let mut named: Vec<MethodName> = Vec::new();
        let inks = (self.windows.iter())
            .filter_map(|window| self.views.get(window))
            .map(|view| &view.inks);
        for inks in inks {
            for listed in inks.list() {
                if let Some(method @ MethodName::Own(_)) = inks.method(&listed.name)
                    && !self.methods.has_own(&method)
                    && !named.contains(&method)
                {
                    named.push(method);
                }
            }
        }
        named
    }

    /// Makes the library of printing methods again from the application settings; every window's
    /// inks are worked out by it, and a window whose inks shown change composes again.
    pub(crate) fn remake_methods(&mut self) {
        let mut methods = Methods::of(&self.start.methods);
        methods.open = self.methods_open();
        let methods = Arc::new(methods);
        if methods == self.methods {
            return;
        }
        self.methods = Arc::clone(&methods);
        for window in self.windows.clone() {
            let before = self.shown_inks(window);
            if let Some(view) = self.views.get_mut(&window) {
                view.inks.set_methods(Arc::clone(&methods));
            }
            self.compose_if_shown_differs(window, &before);
        }
    }

    /// Applies the gathering's result when it has arrived: the data, or `info.read` for a
    /// panic; a forgotten document's result is dropped. The next queued gathering starts only
    /// after this.
    fn apply_info(&mut self) -> bool {
        let Some(job) = self.info_job.take() else {
            return false;
        };
        let Some(result) = job.handle.try_result() else {
            self.info_job = Some(job);
            return false;
        };
        let (id, output) = (job.document, job.output);
        let outcome = match &result {
            Ok(_) => "finished",
            Err(JobError::Stopped) => "stopped",
            Err(_) => "failed",
        };
        let gathered =
            (result.as_ref().ok()).and_then(|value| value.downcast_ref::<GatheredInfo>());
        let call = CallLog {
            inks: gathered.and_then(|(info, _)| Some(info.inks().ok()?.len())),
            layers: gathered.and_then(|(info, _)| Some(info.layers().ok()?.items.len())),
            ..CallLog::ran(&job.handle, outcome).unwrap_or_default()
        };
        self.job_ended(
            None,
            "info",
            &job.log,
            (outcome, None),
            Some(&call),
            std::time::Instant::now(),
        );
        let present = self
            .documents
            .get(&id)
            .map(|open| plates_key(&open.document));
        let (Some(state), Some(present)) = (self.info.get_mut(&id), present) else {
            self.drop_and_reclaim(result, true);
            return false;
        };
        if matches!(result, Err(JobError::Stopped)) || output != present {
            // Stopped is that of a forgotten document or of another profile; read again if the
            // document is here. What there is of it stays.
            self.ask_information(id);
            self.drop_result(result);
            return false;
        }
        let mut profiles = object_profiles::Gathered::none(output);
        let read = match result {
            Ok(value) => match value.downcast::<GatheredInfo>() {
                Ok(gathered) => {
                    let (info, read) = *gathered;
                    profiles = read;
                    InfoState::Ready(info)
                }
                Err(_) => InfoState::Failed(not_the_information()),
            },
            Err(error) => InfoState::Failed(not_gathered(&error)),
        };
        let before = std::mem::replace(state, read);
        let state = state.clone();
        self.know(id, &state, profiles);
        self.warn_of_colors(id);
        if matches!(before, InfoState::Ready(_)) {
            self.drop_and_reclaim(before, true);
        }
        self.hear_profiles(true);
        let windows: Vec<WindowId> = self
            .views
            .iter()
            .filter(|(_, view)| view.document == Some(id))
            .map(|(window, _)| *window)
            .collect();
        for window in windows {
            self.arrive(window);
            self.relayer(window);
        }
        true
    }

    /// The document `id` takes what `state`, its information, tells, with the profiles read by it.
    fn know(&mut self, id: DocumentId, state: &InfoState, profiles: object_profiles::Gathered) {
        let Some(open) = self.documents.get_mut(&id) else {
            return;
        };
        let walks = match state {
            InfoState::Ready(info) => open.take_info(info, profiles),
            InfoState::Reading | InfoState::Failed(_) => {
                open.profiles.set_read(profiles);
                false
            }
        };
        if walks {
            self.walk_queue.push_back(id);
        }
    }

    /// Queues the gathering of the information of the document `id` where none is there, or what is
    /// there was read by another simulation profile than its present one, and none is on its way. One
    /// in flight by another profile is stopped. What is there stays shown meanwhile.
    fn ask_information(&mut self, id: DocumentId) {
        let Some(output) = self.stale_information(id) else {
            return;
        };
        if let Some(job) = (self.info_job.as_mut()).filter(|job| job.document == id) {
            if job.output == output && !job.handle.stopper().is_stopped() {
                return;
            }
            job.handle.stop();
        }
        if !self.info_queue.contains(&id) {
            self.info_queue.push_back(id);
        }
    }

    /// The [`plates_key`] the information of the document `id` is to be gathered by; none where what
    /// is there was read by it, and for a document no view shows.
    fn stale_information(&self, id: DocumentId) -> Option<Option<[u8; 32]>> {
        let open = self.documents.get(&id)?;
        let output = plates_key(&open.document);
        let there = matches!(
            self.info.get(&id),
            Some(InfoState::Ready(_) | InfoState::Failed(_))
        );
        (!there || !open.profiles.read_by(output)).then_some(output)
    }

    /// Spawns the gathering of the first queued document while none runs: at most one worker
    /// gathers, the others stay free for pictures. The document is taken as it is seen now.
    fn start_info(&mut self, jobs: &Jobs) {
        if self.info_job.is_some() {
            return;
        }
        while let Some(id) = self.info_queue.pop_front() {
            // A profile given and taken back meanwhile left all as it was.
            let (Some(output), Some(open)) = (self.stale_information(id), self.documents.get(&id))
            else {
                continue;
            };
            let (document, facts) = (open.document.clone(), open.walked.clone());
            let (render, wake) = (Arc::clone(&self.render), jobs.waker());
            let handle = jobs.spawn(Job::new(move |stop| {
                let facts = facts.as_deref();
                let gathered = gathered(render.as_ref(), &document, facts, &wake, stop)?;
                Ok(Box::new(gathered))
            }));
            let log = self.job_spawned(None, "info", Vec::new());
            self.info_job = Some(InfoJob {
                document: id,
                output,
                handle,
                log,
            });
            return;
        }
    }

    /// Whether a walk for the warnings of colors is to start: a document has pages left to walk, and
    /// none runs, a page of a walk that gave way counted.
    fn walk_due(&self) -> bool {
        self.walk_job.is_none() && !self.walk_queue.is_empty()
    }

    /// Whether a walk runs that has not given way.
    pub(super) fn walk_whole(&self) -> bool {
        self.walk_job.as_ref().is_some_and(|job| !job.gave_way)
    }

    /// Whether the map waits for the walk: one is due or runs on all its threads. A page that runs on
    /// from a walk that gave way holds nothing at rest.
    pub(super) fn walk_holds_map(&self) -> bool {
        self.walk_due() || self.walk_whole()
    }

    /// Whether the level made at rest waits for the walk, as for the map, which comes after it.
    pub(super) fn walk_goes(&self) -> bool {
        self.walk_whole() || self.walk_due() && self.walk_may()
    }

    /// Whether what a person waits for before the walk is due or runs: a check of the total
    /// coverage, a tool's search, a page in small of the Pages drawer. One only wanted, which has no
    /// room, holds nothing: it stays wanted for good.
    fn walk_waited(&self) -> bool {
        self.thumbnailing.runs()
            || self.check_waited()
            || self.search_in_flight()
            || self.windows.iter().any(|window| self.search_due(*window))
    }

    /// Whether the walk may start now: after all work at rest but the page map, which has conditions
    /// of its own ([`Session::map_ready`]) that are false for good once it is done or switched off.
    fn walk_may(&self) -> bool {
        self.at_last(|_| true) && !self.walk_waited() && !self.level_comes()
    }

    /// The walk gives way: no page begins, those in hand stop, but for the one begun first. That one
    /// runs to its end, or a heavy page would begin anew at each zoom and never end.
    pub(super) fn walk_gives_way(&mut self) {
        if let Some(job) = self.walk_job.as_mut().filter(|job| !job.gave_way) {
            job.stop.give_way();
            job.gave_way = true;
        }
    }

    /// Stops the walk with every page in hand; the pages done are kept.
    fn stop_walk(&mut self) {
        if let Some(job) = &mut self.walk_job {
            job.stop.stop();
            job.gave_way = true;
        }
    }

    /// Starts the walk of the pages left of the first document that has some, where it may.
    fn start_walk(&mut self, jobs: &Jobs) {
        if !self.walk_due() || !self.walk_may() {
            return;
        }
        while let Some(id) = self.walk_queue.pop_front() {
            let open = self.documents.get(&id);
            let Some(walking) = open.and_then(|open| open.walking.as_ref()) else {
                continue;
            };
            let (walk, done) = (Arc::clone(&walking.walk), walking.done.clone());
            let document = walking.document.clone();
            let output = plates_key(&document);
            let stop = Arc::new(WalkStop::default());
            let (render, flag) = (Arc::clone(&self.render), Arc::clone(&stop));
            let handle = jobs.spawn(Job::new(move |ended| {
                let hook = Arc::clone(&flag);
                ended.on_stop(move || hook.stop());
                let (pages, facts) = walked(render.as_ref(), &walk, &done, &flag);
                // Stopped among the profiles, it goes on with them at the next rest: no page is left.
                let facts = facts.and_then(|facts| {
                    let stopped = || flag.is_stopped();
                    let profiles = object_profiles::walked(&document, &walk, &facts, stopped)?;
                    Some((facts, profiles))
                });
                let pages = Arc::new(pages);
                Ok(Box::new(Walked { pages, facts }))
            }));
            let log = self.job_spawned(None, "walk", Vec::new());
            self.walk_job = Some(WalkJob {
                document: id,
                output,
                handle,
                log,
                stop,
                gave_way: false,
            });
            return;
        }
    }

    /// Applies the walk's result when it has arrived: its pages are kept, and with the last of them
    /// the facts join the warnings. The facts of one that failed are dropped, and it is not begun
    /// again.
    fn apply_walk(&mut self) -> bool {
        let Some(job) = self.walk_job.take() else {
            return false;
        };
        let Some(result) = job.handle.try_result() else {
            self.walk_job = Some(job);
            return false;
        };
        let result = result.map(|value| value.downcast::<Walked>().ok());
        let outcome = match &result {
            Ok(Some(walked)) if walked.facts.is_some() => "finished",
            Ok(Some(_)) | Err(JobError::Stopped) => "stopped",
            Ok(None) | Err(_) => "failed",
        };
        let call = CallLog::ran(&job.handle, outcome);
        self.job_ended(
            None,
            "walk",
            &job.log,
            (outcome, None),
            call.as_ref(),
            std::time::Instant::now(),
        );
        let id = job.document;
        let Some(open) = self.documents.get_mut(&id) else {
            self.drop_result(result);
            return false;
        };
        let Some(walked) = result.ok().flatten().map(|walked| *walked) else {
            if let Some(walking) = open.walking.take() {
                walking.walk.release_profiles();
                self.drop_and_reclaim(walking, true);
            }
            return false;
        };
        // The profiles of one begun under another simulation profile are read again; its pages stand.
        let present = job.output == plates_key(&open.document);
        let Some((facts, profiles)) = walked.facts.filter(|_| present) else {
            if let Some(walking) = &mut open.walking {
                walking.done.push(walked.pages);
            }
            self.walk_queue.push_front(id);
            return false;
        };
        let gone = (open.walking.take(), walked.pages);
        open.walked = Some(Arc::new(facts));
        open.profiles.set_walked(profiles, job.output);
        self.warn_of_colors(id);
        self.drop_and_reclaim(gone, true);
        true
    }

    /// Whether the warnings of the document `window` shows are whole: its pages are walked, or none
    /// will be.
    pub(crate) fn walked(&self, window: WindowId) -> bool {
        let id = self.views.get(&window).and_then(|view| view.document);
        let Some((id, open)) = id.and_then(|id| Some((id, self.documents.get(&id)?))) else {
            return false;
        };
        let read = !matches!(self.info.get(&id), None | Some(InfoState::Reading));
        open.document.made().is_some() || read && open.walking.is_none()
    }

    /// Makes each window's small picture follow its whole-page one
    /// while the navigator shows: takes the reduction that has ended, then starts one if the
    /// source is another, at most one in flight a window. With no source the last picture stays,
    /// but where no other can come.
    fn schedule_overviews(&mut self, jobs: &Jobs) -> bool {
        let mut changed = false;
        let navigates = |window: &WindowId| {
            self.layout(*window).is_some_and(|layout| {
                let section = layout.section(NAVIGATOR);
                layout.side && section.is_some_and(|s| s.open && !s.folded)
            })
        };
        let navigate: HashSet<WindowId> = self.views.keys().copied().filter(navigates).collect();
        for (window, view) in &mut self.views {
            if view.hidden {
                self.overview_jobs.remove(window);
                continue;
            }
            if let Some(job) = self.overview_jobs.remove(window) {
                match job.handle.try_result() {
                    None => {
                        self.overview_jobs.insert(*window, job);
                    }
                    Some(result) if job.of == overview_of(view) => {
                        if let Ok(Ok(image)) = result.map(|value| value.downcast::<ViewImage>()) {
                            view.overview = Some(Overview {
                                image: Arc::new(*image),
                                source: job.source,
                            });
                            changed = true;
                        }
                    }
                    Some(_) => {}
                }
            }
            if !navigate.contains(window) {
                continue;
            }
            let Some(source) = view.whole_page_image().cloned() else {
                if view.overview.is_some() && !view.whole_page_comes() {
                    view.overview = None;
                    changed = true;
                }
                continue;
            };
            let made = |from: &Weak<ViewImage>| std::ptr::eq(from.as_ptr(), Arc::as_ptr(&source));
            let is_made = view.overview.as_ref().is_some_and(|o| made(&o.source));
            if is_made || self.overview_jobs.contains_key(window) {
                continue;
            }
            let job = OverviewJob {
                of: overview_of(view),
                source: Arc::downgrade(&source),
                handle: jobs.spawn(Job::new(move |_| Ok(Box::new(overview(&source, OVERVIEW))))),
            };
            self.overview_jobs.insert(*window, job);
        }
        changed
    }

    /// Waits until no job of the session runs, applying each: the headless runner's and the
    /// tests' way; the Window never calls it.
    pub fn settle(&mut self, jobs: &Jobs) {
        loop {
            self.poll(jobs);
            if !self.busy() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// The remarks about the file `window` shows: what the maker of its PDF says of it, errors,
    /// warnings, notes, each in the order given; of a file that is a PDF itself View's own warnings:
    /// of its output intent left out, and of the colors View converts once its information has
    /// arrived.
    pub(crate) fn remarks(&self, window: WindowId) -> &[Remark] {
        let id = self.views.get(&window).and_then(|view| view.document);
        id.and_then(|id| self.documents.get(&id))
            .map_or(&[], |open| &open.remarks)
    }

    /// Whether `generation` is that of the present opening of `window`.
    fn awaits(&self, window: WindowId, generation: u64) -> bool {
        (self.views.get(&window)).is_some_and(|view| view.opening_generation == generation)
    }

    /// The readings that have taken [`READING`] by `now` go on beside the documents shown: as jobs of
    /// [`Kind::Making`], which hold back no work of any window, those stopped or of an opening since
    /// replaced too, for the engine's parse returns in its own time; and where a window still waits
    /// for one, its document lives again. One that is over and waits for a profile goes on so too.
    fn go_on_beside(&mut self, now: std::time::Instant) {
        let mut windows = Vec::new();
        let at_door = self.at_door.iter_mut().map(|(job, _)| job);
        for job in self.running.iter_mut().chain(at_door) {
            if job.kind == Kind::Opening && job.log.spawned + self.reading <= now {
                job.kind = Kind::Making;
                windows.push((job.window, job.generation));
            }
        }
        for (window, generation) in windows {
            let view = self.views.get_mut(&window);
            if let Some(view) = view.filter(|view| view.opening_generation == generation) {
                view.coming = Coming::Makes;
                self.turn_area(window);
            }
        }
    }

    /// When the next reading goes on beside its document ([`Session::go_on_beside`]); an end already
    /// past is `now`, for the poll before it may have come too early.
    fn readings_wake(&self, now: std::time::Instant) -> Option<std::time::Instant> {
        let at_door = self.at_door.iter().map(|(job, _)| job);
        let readings = (self.running.iter().chain(at_door)).filter(|job| job.kind == Kind::Opening);
        let ends = readings.map(|job| job.log.spawned + self.reading);
        ends.min().map(|at| at.max(now))
    }

    /// Starts the second job of an opening, which makes the PDF of the file read by the first, apart
    /// from the workers that draw: of the same window and generation, so what ends an opening ends
    /// it, and the opening's file stays the window's until it is over. The document shown lives from
    /// here on, if it did not already: the same poll asks for its picture. Of an opening stopped or replaced since, or of a
    /// window gone, what was read is dropped.
    fn start_making(
        &mut self,
        window: WindowId,
        generation: u64,
        making: Making,
        jobs: &Jobs,
    ) -> bool {
        let view = self.views.get_mut(&window);
        let Some(view) = view.filter(|view| view.opening_generation == generation) else {
            return false;
        };
        view.coming = Coming::Makes;
        self.turn_area(window);
        let shows = self.shows(window, true);
        let (shares, hold) = (self.file_shares.clone(), making.hold.number());
        let (render, beside) = (Arc::clone(&self.render), self.looks_beside());
        let handle = jobs.spawn_apart(Job::new(move |stop| {
            make_job(making, shows, render.as_ref(), &beside, stop)
        }));
        shares.goes_with(hold, handle.stopper());
        let log = self.job_spawned(Some(window), "opening", Vec::new());
        self.running.push(Running {
            window,
            kind: Kind::Making,
            generation,
            trial: 0,
            handle,
            log,
        });
        self.stages.spawned = true;
        false
    }

    /// Applies a finished opening if its generation is the window's current one: the view shows
    /// the new document at page 1, fit, with no picture, and the picture generation is raised. One
    /// that makes the document shown anew keeps what the person set, and is no new file to
    /// Recent Files.
    pub(crate) fn apply_opening(
        &mut self,
        window: WindowId,
        generation: u64,
        result: JobResult,
    ) -> bool {
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        if generation != view.opening_generation {
            return false;
        }
        view.coming = Coming::Nothing;
        let anew = (self.remaking.remove(&window)).is_some_and(|of| of.generation == generation);
        // What it says of itself is no attendant's to take back, though one told the same.
        if !matches!(result, Err(JobError::Stopped)) {
            self.told_by.remove(&window);
        }
        let opened = match result {
            Ok(value) => match value.downcast::<Opened>() {
                Ok(opened) => *opened,
                Err(_) => {
                    let error = Error::new("job.panicked").arg("message", "not a document");
                    self.opening_failed(window, generation, error);
                    return true;
                }
            },
            Err(JobError::Stopped) => {
                self.opening_stopped(window);
                self.turn_area(window);
                self.opening_ended(window, generation, Opening::Left);
                return false;
            }
            Err(error) => {
                let error = error.to_error();
                if let Some(unseen) = self.unseen.get_mut(&window) {
                    let lacks = unseen.asked.get().copied();
                    unseen.told = lacks.map(|permission| (error.clone(), permission));
                    unseen.failed = lacks.map(|permission| (generation, permission));
                }
                self.opening_failed(window, generation, error);
                return true;
            }
        };
        let source = (self.opening_sources.remove(&window))
            .filter(|(opening, _)| *opening == generation)
            .map_or_else(
                || Source::Handle(opened.handle.clone()),
                |(_, source)| source,
            );
        // Work begun while the other file was made, and not given up.
        if !anew && !self.unsaved_work(window).is_empty() {
            self.drop_result(Ok(opened));
            self.opening_stopped(window);
            self.turn_area(window);
            self.opening_ended(window, generation, Opening::Left);
            let then = crate::viewing::open_source(&source);
            self.ask_window([WindowRequest::Leave { window, then }]);
            return true;
        }
        let path = match &source {
            Source::Path(path) if !anew => Some(path.clone()),
            _ => None,
        };
        let way = if anew { Way::Anew } else { Way::Opening };
        let installed = self.install(window, opened, source, way);
        if installed {
            self.opened_recent(path.as_deref());
        }
        let ended = match installed {
            true => Opening::Shown,
            false => Opening::Left,
        };
        self.opening_ended(window, generation, ended);
        installed
    }

    /// The opening `generation` of `window` ended with `error`: the document shown stays, by the area
    /// wished while the file was read. It is turned before the error is told, for the turn takes the
    /// view anew.
    fn opening_failed(&mut self, window: WindowId, generation: u64, error: Error) {
        self.document_line(window, Some(&error));
        self.turn_area(window);
        if let Some(view) = self.views.get_mut(&window) {
            view.message = Some(error.clone());
            view.unopened = view.document.is_none();
        }
        self.opening_ended(window, generation, Opening::Failed(error, generation));
    }

    /// The file `window` was to go over to does not open: told as the end of an opening is, and the
    /// document shown stays.
    fn over_failed(&mut self, window: WindowId, error: Error) {
        self.document_line(window, Some(&error));
        if let Some(view) = self.views.get_mut(&window) {
            view.message = Some(error);
        }
    }

    /// The documents `document` is made anew of: the same file with as many pages, and the page shown of
    /// the size it had, or a version of it this program wrote.
    pub fn anew_of(&self, document: DocumentId) -> &[DocumentId] {
        let open = self.documents.get(&document);
        open.map_or(&[], |open| &open.anew_of)
    }

    /// Whether `new` is the document `window` shows made anew ([`Open::is_made_anew`]) and the page
    /// shown has the size it had.
    fn made_anew_alike(&self, window: WindowId, new: &Opened) -> bool {
        let Some(view) = self.views.get(&window) else {
            return false;
        };
        let open = view.document.and_then(|id| self.documents.get(&id));
        let anchor =
            (view.page.checked_sub(1)).and_then(|at| anchors(&new.document).get(at).copied());
        open.is_some_and(|open| open.is_made_anew(new))
            && self.page_holds(view, &new.document)
            && view.anchor() == anchor
    }

    /// Whether the page `view` shows has the size it had in `new`.
    fn page_holds(&self, view: &View, new: &Document) -> bool {
        let size = guarded(|| self.render.size(new, view.page));
        view.upright.is_some() && size.ok() == view.upright
    }

    /// Whether the places on the pages of the document `window` shows hold in `new`, written anew by
    /// this program: as many pages, and the page shown of the same size.
    fn places_hold(&self, window: WindowId, new: &Document) -> bool {
        (self.views.get(&window))
            .is_some_and(|view| view.pages == new.page_count() && self.page_holds(view, new))
    }

    /// Where an opening of now looks for the disk cache next to its file.
    fn looks_beside(&self) -> Beside {
        Beside {
            disk: Arc::clone(&self.disk),
            store: self.cache.store().cloned(),
        }
    }

    /// Shows an opened document in the window in place of the old one, by its `way`.
    fn install(&mut self, window: WindowId, opened: Opened, source: Source, way: Way) -> bool {
        self.telling_links(|session| session.put_in(window, opened, source, way))
    }

    /// The whole of [`Session::install`] but the news of the links.
    fn put_in(&mut self, window: WindowId, mut opened: Opened, source: Source, way: Way) -> bool {
        // First of all: nothing is asked of the document under another profile. A file the person
        // opens has its own, or the one that stands for the files opened.
        let gift = self.gift_for(window, &way, &opened.picture);
        let strip_closed = !matches!(way, Way::Opening)
            && (self.views.get(&window)).is_some_and(|view| view.strip_closed);
        opened.seen_through(gift.as_ref());
        if let (Way::Opening, Some(gift)) = (&way, &gift) {
            simulation::log_in_force(window, Some(gift.by), &opened.document);
        }
        // As the window wishes it now: the job that made it may have begun before.
        let whole = (self.views.get(&window)).is_some_and(|view| view.whole_media);
        opened.document = area::wished(&opened.document, whole);
        let (output, media) = (output_key(&opened.document), opened.document.shows_media());
        // The old document may be at work: drawn, read, searched.
        self.stop_search(window);
        self.stop_searches();
        self.clear_frame(window);
        self.stop_jobs(window, None);
        opened.hold.stays();
        let asked = match way {
            Way::Opening => None,
            Way::Anew | Way::Version(_) | Way::Kept(_) => Some(self.asked_before(window)),
        };
        let made_anew = match way {
            Way::Opening => false,
            Way::Kept(_) => self.places_hold(window, &opened.document),
            _ => self.made_anew_alike(window, &opened),
        };
        // Of a document of pages by the light way, its size and its anchor other ones or not.
        let described = (self.shown(window)).is_some_and(|open| open.is_described_anew(&opened));
        // Another version, once it is not the same one made anew: what it is shown as is found while
        // both files' information is at hand.
        let reloads = matches!(way, Way::Version(_) | Way::Kept(_));
        let kept = matches!(way, Way::Kept(_));
        if !(made_anew || kept) {
            self.work_goes(window);
        }
        let information = match way {
            Way::Kept(information) => information,
            Way::Version(information) if !made_anew => information,
            _ => None,
        };
        let moved = described && !made_anew;
        let crossing = (moved || (reloads && (kept || !made_anew)))
            .then(|| {
                self.crossing(
                    window,
                    &opened.document,
                    information.as_ref().map(|of| &of.state),
                    kept,
                )
            })
            .flatten();
        self.release_map(window);
        self.near.remove(&window);
        // The light way read nothing: what is known of a newer version is as true of this document.
        if !described {
            self.files.shows_another(window);
        }
        if (opened.reader.as_ref()).is_some_and(|reader| reader.answer().is_some()) {
            self.cache.keep_from_store(&opened.document.hash());
        }
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        self.cache.admit(&opened.document.hash());
        // The old document's picture in flight is stopped: the new document's first need may
        // have its page, ppi and region, so only the generation tells them apart.
        raise_picture(view);
        trial::drop_trial(view);
        view.in_flight = None;
        view.composing = None;
        let (at, old) = (view.page, view.document.filter(|_| made_anew));
        self.next_document += 1;
        let id = DocumentId(self.next_document);
        self.came_in.insert(window, id.0);
        let pages = opened.document.page_count();
        let means = opened.document.format().is_some();
        let lines = opened.document.made().is_some_and(|made| made.lines);
        let anchors = anchors(&opened.document);
        let before = old.and_then(|id| self.documents.get(&id));
        let anew_of = before.map_or_else(Vec::new, |open| {
            open.anew_of.iter().copied().chain(old).collect()
        });
        let again = before.is_some();
        let seed = before.map_or(0, |open| open.seed);
        let page = match &crossing {
            Some(crossing) => crossing.page,
            None if again => at,
            None => 1,
        };
        let size = (pages > 0).then(|| guarded(|| self.render.size(&opened.document, page)));
        let boxes = (pages > 0).then(|| {
            guarded(|| self.render.boxes(&opened.document, page)).map_err(|e| draw_error(&e))
        });
        let file = self.disk.path(&opened.handle);
        let beside = opened.beside.map(|found| {
            let path = found.file().to_path_buf();
            if let Some(store) = self.cache.store() {
                store.found(opened.document.hash(), found);
            }
            path
        });
        let mut profiles = object_profiles::Known::default();
        profiles.under(&opened.document);
        self.documents.insert(
            id,
            Open {
                document: opened.document,
                hold: opened.hold,
                picture: opened.picture,
                kept: opened.kept,
                marks: Marks::default(),
                around_grown: 0,
                around_bytes: 0,
                around_capped: false,
                prepare_grown: 0,
                prepare_bytes: 0,
                prepare_capped: false,
                map_grown: 0,
                map_grown_most: 0,
                map_bytes: 0,
                map_capped: false,
                seed,
                codes: barcodes::Codes::default(),
                dies: Vec::new(),
                layouts: HashMap::new(),
                held: HashMap::new(),
                sides: thumbnails::Sides::default(),
                came: std::time::Instant::now(),
                small: thumbnails::Small::default(),
                profiles,
                walking: None,
                walk_made: false,
                walked: None,
                source,
                handle: opened.handle.clone(),
                anew_of,
                file,
                beside,
                version: opened.version,
                remarks: opened.remarks,
                foreign: None,
                answer: opened.answer,
                about: opened.about,
                reader: opened.reader,
            },
        );
        if made_anew || kept {
            self.work_moves(window, id);
        }
        self.keep_open_tiles();
        match information {
            Some(Arrived { state, profiles }) => {
                self.know(id, &state, profiles);
                self.info.insert(id, state);
            }
            None => {
                self.info.insert(id, InfoState::Reading);
            }
        }
        self.host_queue.push((window, id, opened.handle.clone()));
        // "Prepare on Open" waits from the install, with a disk that takes its tiles only; a
        // document made anew, or another version of the file shown, is no file the person opens,
        // and its level is made at rest.
        let opens = !again && !reloads && !moved;
        let takes = (self.documents.get(&id)).is_some_and(|open| self.takes(open));
        let waits = (self.prepare == Prepare::Open && takes && opens).then(std::time::Instant::now);
        let mut old_view = None;
        let next = Next {
            id,
            name: opened.name.clone(),
            pages,
            means,
            lines,
            anchors,
            boxes,
            given: gift,
            strip_closed,
            output,
            media,
            waits,
        };
        if let Some(next) = self.next_view(window, next)
            && let Some(view) = self.views.get_mut(&window)
        {
            let crosses = crossing.is_some();
            let next = match crossing {
                Some(crossing) if again => (next.made_anew(view).listing(crossing))
                    .under_picture_of(view)
                    .with_overview_of(view),
                Some(crossing) if moved => next.reloaded(view, crossing).under_picture_of(view),
                Some(crossing) => next.reloaded(view, crossing),
                None if again && described => {
                    (next.made_anew(view).under_picture_of(view)).with_overview_of(view)
                }
                None if again => next.made_anew(view),
                None => next,
            };
            let old = std::mem::replace(view, next);
            let place = old.spot();
            let held = old.held();
            let was = (old.page, old.upright);
            old_view = Some(old);
            match size {
                None => view.message = Some(Error::new("open.empty").arg("name", &opened.name)),
                Some(Ok(size)) => {
                    if let Some(open) = self.documents.get(&id) {
                        view.take_page(&open.document, size);
                    }
                    if again {
                        if view.repeats() {
                            self.treat(window);
                        }
                        self.with_view(window, |view| view.relayout(Keep::Place));
                    } else if crosses && was.0 == page {
                        let other = was.1 != Some(size);
                        self.stay(window, place.filter(|_| other), held);
                    } else {
                        self.lay_out(window);
                    }
                }
                Some(Err(error)) => refuse_page(view, &error),
            }
        }
        self.drop_unused_with(old_view, Vec::new());
        // By the information that came with a version too, and by what the window chose of profiles:
        // its new view stands.
        self.warn_of_colors(id);
        // What came with the document, or was carried over, may be of a profile taken back or given
        // since.
        self.ask_information(id);
        self.refresh_inks(window);
        if reloads {
            // The information may be there already: the first picture is drawn by it, and the
            // engine's answers kept of this version are heard.
            self.hear_profiles(true);
            self.relayer(window);
        }
        self.document_line(window, None);
        // The Tape Measure's held line goes, but of the document made anew; its flags stay with the
        // window.
        let news: fn(u64) -> ifpdf_view_extension::Request = match again {
            true => |window| ifpdf_view_extension::Request::Opened {
                window,
                again: true,
            },
            false => |window| ifpdf_view_extension::Request::Opened {
                window,
                again: false,
            },
        };
        self.asks_anew(window, asked);
        self.tell_guests(window, news);
        if opens {
            self.unlink(window);
            self.mark_joins(window);
        } else {
            self.reloaded_linked(window);
        }
        true
    }

    /// What another document begins with in the window of `view`: what is the window's own, and how the
    /// person looked at the last one there.
    pub(super) fn begun_as(&self, view: &View) -> View {
        View {
            line_width: self.line_width(),
            area: view.area,
            free_top: view.free_top,
            units: view.units,
            smoothing: view.smoothing,
            boxes_shown: view.boxes_shown,
            whole_media: view.whole_media,
            mode: view.mode,
            check: view.check,
            repeat: view.repeat,
            meter: meter::MeterState {
                mode: view.meter.mode,
                ..meter::MeterState::default()
            },
            // The window's display stays with the window, not the document: Natural Size and
            // the real size's percent read it after an opening.
            display: view.display.clone(),
            display_ppi: view.display_ppi,
            measure: view.measure,
            inks: Inks::of(Arc::clone(&self.methods), view.inks.overlay),
            profiles: self.opening_profiles(),
            ..View::default()
        }
    }

    /// The view of a document that comes into `window`, or stands there by its other area: with what
    /// is the window's own, and nothing the person had in the old one. The numbers of what was in
    /// flight are raised.
    fn next_view(&self, window: WindowId, next: Next) -> Option<View> {
        let view = self.views.get(&window)?;
        Some(View {
            document: Some(next.id),
            name: Some(next.name),
            pages: next.pages,
            means: next.means,
            lines: next.lines,
            anchors: next.anchors,
            picture_generation: view.picture_generation,
            composite_generation: view.composite_generation,
            trial_generation: view.trial_generation,
            opening_generation: view.opening_generation,
            ground: Ground {
                generation: view.ground.generation + 1,
                ..Ground::default()
            },
            boxes: next.boxes,
            given: next.given,
            strip_closed: next.strip_closed,
            output: next.output,
            media: next.media,
            // A list shown whole stays with its document.
            whole: [false; 4],
            meter: meter::MeterState {
                mode: view.meter.mode,
                epoch: view.meter.epoch + 1,
                ..meter::MeterState::default()
            },
            meter_generation: view.meter_generation + 1,
            // A job of the old document, stopped above, may still deliver: its number stays
            // stale. `start_die` raises its own before use.
            geometry: geometry::Geometry::after(&view.geometry),
            letters: letters::HeldLetters::after(&view.letters),
            held_frame: held_frame::FrameHeld {
                generation: view.held_frame.generation + 1,
                ..held_frame::FrameHeld::default()
            },
            deeper: deeper::Deeper::after(&view.deeper),
            comment_layers: comment_pass::CommentLayers::after(&view.comment_layers),
            map: crate::map::MapState {
                generation: view.map.generation + 1,
                ..crate::map::MapState::default()
            },
            die_generation: view.die_generation,
            around: crate::around::AroundState {
                generation: view.around.generation + 1,
                ..crate::around::AroundState::default()
            },
            search: search::SearchState {
                generation: view.search.generation + 1,
                ..search::SearchState::default()
            },
            prepare: crate::prepare::PrepareState {
                generation: view.prepare.generation + 1,
                waits: next.waits,
                ..crate::prepare::PrepareState::default()
            },
            hidden: view.hidden,
            ..self.begun_as(view)
        })
    }

    /// Starts what a window's view asks now, if anything (one engine call per window): a new
    /// need's first job, stopping a plates job in flight of another page or ppi; the held pass's
    /// next call; the ground. A window that follows another may start nothing yet
    /// ([`Session::waits_for_leader`]). Whether anything changed.
    fn ask(&mut self, window: WindowId, jobs: &Jobs) -> bool {
        if let Some(view) = self.views.get_mut(&window) {
            view.held_back = false;
        }
        self.ground_cap(window);
        let ask = match self.need(window) {
            Ok(ask) => ask,
            Err(error) => {
                if let Some(view) = self.views.get_mut(&window) {
                    refuse_page(view, &error);
                }
                return true;
            }
        };
        let Some(ask) = ask else {
            // The page's comments, before all that is drawn ahead.
            if self.start_comment_layers(window, jobs) {
                return true;
            }
            // Work at rest: the ring's next call. The sharp pass is asked now if a plan
            // with nothing to draw held it back, or if the rest came since the need was asked: no
            // later wake would ask it.
            if self.start_around(window, jobs) {
                return true;
            }
            if matches!(self.need(window), Ok(Some(_))) {
                return self.ask(window, jobs);
            }
            // The map for the lens.
            if self.start_map(window, jobs) {
                return true;
            }
            // The level ahead, its order among them its own.
            if self.start_prepare(window, jobs) {
                return true;
            }
            self.need_none(window);
            return false;
        };
        // What any window draws goes before a search, and its own before its frame.
        self.stop_searches();
        self.let_frame_go(window);
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        // One engine call per window: what the view asks stops its ring, and the
        // session's map.
        if view.around.in_flight {
            view.around.stop();
            self.stop_jobs(window, Some(Kind::Around));
        }
        self.stop_maps();
        self.stop_comment_layers(window);
        self.stop_deeper(window);
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        let mut stopped = false;
        if view.ground.in_flight.is_some() {
            // The ground's call finishes first: it is the safety net, one call at k = 1;
            // but a move leaving the held need while a whole-page picture stands stops it,
            // and the ground is asked again when due.
            let leaves = matches!(&ask, Ask::New(need) if leaves(view, need));
            if !(leaves && whole_page(view)) {
                if matches!(ask, Ask::New(_)) {
                    self.need_skipped(window, "ground");
                }
                return false;
            }
            stop_ground(view);
            self.stop_jobs(window, Some(Kind::Ground));
            stopped = true;
        }
        let roughs = self
            .views
            .get(&window)
            .is_some_and(|view| self.roughs(view));
        if self.lets_finish(window, &ask) {
            self.need_skipped(window, "flight");
            return false;
        }
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        if let Some(flight) = &view.in_flight {
            let need = match &ask {
                Ask::New(need) => &**need,
                Ask::Next(visible) => {
                    // A margin strip is stopped by a move that uncovers a missing screen
                    // cell outside it; the held pass goes on, its composites kept,
                    // the screen's cells first.
                    if !(*visible != flight.visible && strip_stopped(view, *visible)) {
                        return false;
                    }
                    view.picture_generation += 1;
                    view.in_flight = None;
                    self.stop_jobs(window, Some(Kind::Plates));
                    self.start_asked(window, ask, jobs);
                    return true;
                }
                Ask::Ground(_) => return false,
            };
            if flight.page == need.page
                && flight.ppi == need.ppi
                && flight.drawn == need.drawn
                && flight.field == need.field
            {
                match finishes(view, need, roughs) {
                    // Its call is not chosen yet: decided at a later poll.
                    // It finishes and is shown; the latest need is asked when it returns.
                    None | Some(true) => {
                        self.need_skipped(window, "flight");
                        return false;
                    }
                    Some(false) => {}
                }
            }
            raise_picture(view);
            view.in_flight = None;
            view.composing = None;
            self.stop_jobs(window, Some(Kind::Plates));
            self.stop_jobs(window, Some(Kind::Composite));
            stopped = true;
        }
        self.start_asked(window, ask, jobs) || stopped
    }

    /// Whether `window` starts nothing of its `ask` yet, for a call of the same page decodes an image
    /// over the engine's limit: it cannot be stopped, and its decode would be lost. The call ends, its
    /// picture is shown, and the latest need is asked then, from the store.
    ///
    fn lets_finish(&mut self, window: WindowId, ask: &Ask) -> bool {
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        let generation = view.picture_generation;
        let let_on = self.let_finish.remove(&window) == Some(generation);
        let asked = match ask {
            Ask::New(need) => Some(need.page),
            Ask::Next(_) | Ask::Ground(_) => None,
        };
        let Some(flight) = &view.in_flight else {
            if let_on && asked == Some(view.page) {
                lay_under(view);
            }
            return false;
        };
        let open = view.document.and_then(|id| self.documents.get(&id));
        // The turn is given back a little before the call's job ends.
        let waits = asked.is_none_or(|page| page == flight.page)
            && (let_on || open.is_some_and(|open| open.kept.has_turn(flight.page)));
        if waits {
            self.let_finish.insert(window, generation);
        }
        waits
    }

    /// Starts what a window's view asks, unless it waits for the window it follows; whether it
    /// started.
    fn start_asked(&mut self, window: WindowId, ask: Ask, jobs: &Jobs) -> bool {
        if self.waits_for_leader(window, &ask) {
            if let Some(view) = self.views.get_mut(&window) {
                view.held_back = true;
                view.state = DrawState::Drawing;
            }
            self.need_skipped(window, "leader");
            return false;
        }
        match ask {
            Ask::New(need) => self.start_plates(window, *need, jobs),
            Ask::Next(visible) => self.start_next(window, visible, jobs),
            Ask::Ground(ppi) => self.start_ground(window, ppi, jobs),
        }
        true
    }

    /// Whether `window` starts nothing yet, for the one it follows has work under way: the
    /// processor is the leader's until it is sharp. The leader's work, not
    /// its need: the end of its work brings a poll, while a need can wait for a rest as long as
    /// the hand moves. Only over a picture of its whole page, and for another place of it: an
    /// empty page, and what is changed in the window itself, wait for nobody.
    ///
    /// Of two files that blink the one shown is drawn first, whoever led last: the one
    /// behind it starts nothing meanwhile, for nobody sees its empty page, and is not waited for.
    fn waits_for_leader(&self, window: WindowId, ask: &Ask) -> bool {
        if let Some([shown, behind]) = self.blinking(window) {
            if window == behind {
                return self.draws(shown);
            }
            if self.followed(window) == Some(behind) {
                return false;
            }
        }
        self.followed(window).is_some_and(|of| self.draws(of))
            && self.views.get(&window).is_some_and(|view| {
                let elsewhere = match (ask, &view.held) {
                    (Ask::New(need), Some(held)) => {
                        (held.need.page, &held.need.drawn, held.ceiling)
                            == (need.page, &need.drawn, view.ceiling())
                    }
                    (Ask::New(_), None) => false,
                    (Ask::Next(_) | Ask::Ground(_), _) => true,
                };
                elsewhere && whole_page(view)
            })
    }

    /// Whether an engine call or a composite of `window`'s picture is under way.
    fn draws(&self, window: WindowId) -> bool {
        self.views.get(&window).is_some_and(|view| {
            view.in_flight.is_some() || view.ground.in_flight.is_some() || view.composing.is_some()
        })
    }

    /// Whether a composite of `window`'s picture is under way.
    fn composes(&self, window: WindowId) -> bool {
        (self.views.get(&window)).is_some_and(|view| view.composing.is_some())
    }

    /// Whether `window` composes nothing yet, for the one that gave it its inks composes them itself;
    /// only over a picture of its whole page, as [`Session::waits_for_leader`]. Not for
    /// the engine's calls of that window: a sharp pass can be long, and its inks show before it ends.
    fn waits_for_inks(&self, window: WindowId) -> bool {
        if let Some([shown, behind]) = self.blinking(window) {
            if window == behind {
                return self.composes(shown);
            }
            if self.inked_by(window) == Some(behind) {
                return false;
            }
        }
        self.inked_by(window).is_some_and(|by| self.composes(by))
            && self.views.get(&window).is_some_and(whole_page)
    }

    /// Makes each window's treatment what its tool and its inks ask, then starts what
    /// each view asks, one engine call per window: a new need's first job,
    /// stopping a plates job in flight of another page or ppi; the held pass's next call; the
    /// ground. Then the composites and the pictures of each. While the print's numbers wait for
    /// a picture, it is shown first, so that the poll that shows it takes them:
    /// nothing would wake a later one. The windows
    /// that follow another come last, each after all their leader starts; the
    /// one whose inks others took, first of all until it has composed them.
    fn schedule(&mut self, jobs: &Jobs) -> bool {
        let mut changed = false;
        // All of them before any is asked: a new stage may lead.
        for window in self.windows.clone() {
            if self.numbers_wait(window) {
                changed |= self.refresh_touched(window, jobs);
            }
            self.sync_over(window);
        }
        let inked = self.linked.inked;
        // The one behind of two that blink comes last of all.
        let (behind, windows): (Vec<WindowId>, Vec<WindowId>) =
            (self.windows.iter()).partition(|window| {
                self.blinking(**window)
                    .is_some_and(|[_, of]| of == **window)
            });
        let (first, rest): (Vec<WindowId>, Vec<WindowId>) =
            (windows.into_iter()).partition(|window| Some(*window) == inked);
        changed |= self.schedule_of(&first, jobs);
        if !inked.is_some_and(|window| self.composes(window)) {
            self.linked.inked = None;
        }
        let (follow, lead): (Vec<WindowId>, Vec<WindowId>) =
            (rest.into_iter()).partition(|window| self.followed(*window).is_some());
        changed |= self.schedule_of(&lead, jobs);
        changed |= self.schedule_of(&follow, jobs);
        changed |= self.schedule_of(&behind, jobs);
        changed
    }

    /// What [`Session::schedule`] starts for `windows`, one engine call each, then their
    /// composites and pictures.
    fn schedule_of(&mut self, windows: &[WindowId], jobs: &Jobs) -> bool {
        let mut changed = false;
        for &window in windows {
            self.settle_comments(window);
            changed |= self.ask(window, jobs);
        }
        for &window in windows {
            changed |= self.schedule_composites(window, jobs);
            let refreshed = self.refresh_touched(window, jobs);
            changed |= refreshed;
            // A quick image just shown: its full pass is asked at once when the window is
            // at rest, else at its rest.
            if refreshed
                && self
                    .views
                    .get(&window)
                    .is_some_and(|view| view.shown_quick && view.in_flight.is_none())
                && self.ask(window, jobs)
            {
                changed |= self.schedule_composites(window, jobs);
                changed |= self.refresh_image(window, jobs);
            }
            if let Some(view) = self.views.get_mut(&window)
                && view.state == DrawState::Drawing
                && view.in_flight.is_none()
                && view.composing.is_none()
                && view.ground.in_flight.is_none()
                && !view.around.in_flight
                && !view.comment_layers.in_flight
                && !view.held_back
            {
                view.state = DrawState::Idle;
            }
            // Last of all, once the view has its own; the view's state knows nothing
            // of it.
            self.start_deeper(window, jobs);
            // The work at rest again: the poll that showed the full picture starts it, with no
            // event after it.
            if matches!(self.need(window), Ok(None)) {
                self.start_comment_layers(window, jobs);
                self.start_around(window, jobs);
                self.start_map(window, jobs);
                // The rest may have come since: what it lets the view ask is asked in this poll.
                if matches!(self.need(window), Ok(Some(_))) {
                    changed |= self.ask(window, jobs);
                }
            }
            // The level too, and a wait that can no longer end by its level ends.
            self.start_prepare(window, jobs);
        }
        changed
    }

    /// [`Session::refresh_image`], the window noted for the poll's line when it changed.
    fn refresh_touched(&mut self, window: WindowId, jobs: &Jobs) -> bool {
        let refreshed = self.refresh_image(window, jobs);
        if refreshed && !self.touched.contains(&window) {
            self.touched.push(window);
        }
        refreshed
    }

    /// [`on_bottom_row`] of the window's document; as the engine's while none is open.
    pub(crate) fn on_bottom_row(&self, view: &View) -> bool {
        (view.document.and_then(|id| self.documents.get(&id)))
            .is_none_or(|open| on_bottom_row(&open.document))
    }

    /// The sheet of the window's page at the view's ppi now, that of the tiles to come: right in
    /// the first frame after a zoom, before any poll. The engine is asked once a page,
    /// ppi and angle. `None` with no page, or where the engine gives no raster.
    pub fn sheet(&self, window: WindowId) -> Option<PageSheet> {
        let view = self.views.get(&window)?;
        view.size?;
        let id = view.document?;
        let open = self.documents.get(&id)?;
        let of = (id, view.page, view.ppi(), view.tilt);
        let mut kept = (self.sheets.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, sheet)) = kept.get(&window).filter(|(kept, _)| *kept == of) {
            return *sheet;
        }
        let document = view.picture_document(&open.document);
        let sides = guarded(|| self.render.raster(document, view.page, of.2)).ok();
        let sheet = sides.map(|sides| PageSheet::of(document, sides));
        kept.insert(window, (of, sheet));
        sheet
    }

    /// What a window's view asks now, if anything: a new need when the visible
    /// region leaves the held one or uncovers a cell its quick pass left out,
    /// or the pass lost cells; else the held pass's next call; then the ground when
    /// due; then the full pass after a quick one.
    fn need(&self, window: WindowId) -> Result<Option<Ask>, DrawError> {
        self.need_at(window, Some(std::time::Instant::now()))
    }

    /// [`Session::need`] at the instant `now`, its work at rest waiting for the rest;
    /// `None`, as if every view were at rest.
    fn need_at(
        &self,
        window: WindowId,
        now: Option<std::time::Instant>,
    ) -> Result<Option<Ask>, DrawError> {
        let Some(view) = self.views.get(&window) else {
            return Ok(None);
        };
        // For the first `READING` of a file read in its place the old document asks nothing: its
        // picture, stopped by the opening, would be begun to be thrown away. A longer reading, the
        // making of a PDF or a failure resumes it.
        if view.asks_nothing()
            || matches!(view.state, DrawState::Stopped | DrawState::Refused(_))
            || view.size.is_none()
        {
            return Ok(None);
        }
        let Some(open) = view.document.and_then(|id| self.documents.get(&id)) else {
            return Ok(None);
        };
        let ceiling = view.ceiling();
        let ppi = view.ppi();
        let document = view.picture_document(&open.document);
        let sheet = guarded(|| self.render.raster(document, view.page, ppi))?;
        let field = view.field(sheet, ppi);
        let past = view.past(&field, ppi);
        // What the window shows, and with a shift what that reads.
        let Some(visible) = view.reads(&field, ppi) else {
            return Ok(None);
        };
        if let Some(held) = &view.held
            && held.need.page == view.page
            && held.need.ppi == ppi
            && held.need.drawn == view.picture_drawn()
            && held.need.field == field
            && held.need.past >= past
            && contains(held.need.region, visible)
            && (!held.remaining.is_empty() || held.complete())
            && brings(view, held, visible, self.roughs(view))
        {
            // A move after the pass was held holds its next call until the rest, but not
            // while a k 1 pass misses a cell of the screen.
            let moved = view
                .moved
                .as_ref()
                .is_some_and(|(_, moved)| *moved > held.since);
            if !held.remaining.is_empty()
                && (!(moved && self.moving(view, now))
                    || screen_misses(held, visible, self.roughs(view)))
            {
                return Ok(Some(Ask::Next(visible)));
            }
            if let Some(ground) = self.ground_due(view, &field, visible) {
                return Ok(Some(Ask::Ground(ground)));
            }
            // The full pass once the quick image is shown: its first job returns at once,
            // and its tiles would take the quick ones' place before their image.
            let quick_shown = view.shown_key.as_ref().is_some_and(|key| {
                key.k == held.k() && key.is_of(held.need.of()) && key.region == view.imaged(held)
            });
            // The sharp pass waits for the window's rest, and for the ring when the order
            // puts the ring first.
            let rests = held.remaining.is_empty() && !self.moving(view, now);
            let sharp = QUICK_FIRST && held.quick && quick_shown && rests;
            return Ok((sharp && !self.around_first(window, held, now)).then(|| {
                Ask::New(Box::new(Need {
                    max_k: ceiling,
                    rough: false,
                    visible,
                    ..held.need.clone()
                }))
            }));
        }
        // Back at a tab with its sharp picture, a quick pass would put a rougher one in its place.
        let stands = view.kept_stands(&field, visible);
        let mut need = Need {
            page: view.page,
            ppi,
            region: asked(visible, field.raster),
            max_k: if QUICK_FIRST && ceiling > 1 && !stands {
                1
            } else {
                ceiling
            },
            rough: false,
            field,
            past,
            drawn: view.picture_drawn(),
            visible,
        };
        need.rough = !stands && self.roughs(view) && !need.whole(visible);
        Ok(Some(Ask::New(Box::new(need))))
    }

    /// Whether a view's first pictures are asked rough, but of the whole page
    /// ([`Need::whole`]): not while its tool goes by exact tiles alone, nor of a file that is not a
    /// PDF, whose reader draws one picture whatever is asked, nor of pages of lines alone, whose
    /// exact pass at k 1 costs what a rough one does and gives the same picture.
    fn roughs(&self, view: &View) -> bool {
        QUICK_FIRST && self.rough && !view.means && !view.lines && !view.exact_only()
    }

    /// Whether a view has moved within the rest before `now`; never with `now` `None`.
    fn moving(&self, view: &View, now: Option<std::time::Instant>) -> bool {
        now.zip(view.moved.as_ref())
            .is_some_and(|(now, (_, moved))| now < *moved + self.rest)
    }

    /// Draws the view of a window again after `change` of what its page is drawn with: the picture
    /// generation raised, the shown image kept, a refused or stopped page asked again, the held
    /// reading dropped, the levels drawn ahead by the old way planned anew.
    pub(crate) fn draw_anew(&mut self, window: WindowId, change: impl FnOnce(&mut View)) {
        let document = (self.views.get(&window))
            .and_then(|view| view.document.filter(|_| view.tilted.is_some()))
            .and_then(|id| Some(self.documents.get(&id)?.document.clone()));
        self.restart_picture(window, |view| {
            change(view);
            // The document may be seen through another profile: so is the one turned.
            if let Some(document) = &document {
                view.lean(document, view.tilt);
            }
            if (view.message.as_ref()).is_some_and(|message| message.code.starts_with("draw.")) {
                view.message = None;
            }
        });
        self.raise_meter(window);
        self.forget_prepared(window);
    }

    /// Draws a window's view again after `change`: the picture generation raised,
    /// the shown image kept, the plates, ground and composites in flight stopped,
    /// a refused or stopped page asked again. The
    /// image kept shows the old drawing: the marks on it are not the present one's
    /// ([`Session::checked`]).
    pub(crate) fn restart_picture(&mut self, window: WindowId, change: impl FnOnce(&mut View)) {
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        change(view);
        view.shown_treatment = None;
        raise_picture(view);
        view.in_flight = None;
        view.composing = None;
        // The ground and the tile pictures show the old drawing.
        view.partial = None;
        view.ground.held = None;
        view.ground.composites.clear();
        view.ground.image = None;
        view.ground.bridged = false;
        stop_ground(view);
        view.comment_layers.stop();
        resume(view);
        self.stop_jobs(window, Some(Kind::Plates));
        self.stop_jobs(window, Some(Kind::Ground));
        self.stop_jobs(window, Some(Kind::Composite));
        self.stop_jobs(window, Some(Kind::CommentLayers));
    }

    /// Stops the jobs of a window, of one kind or of all.
    fn stop_jobs(&mut self, window: WindowId, kind: Option<Kind>) {
        self.stop_kinds(window, |of| kind.is_none_or(|kind| kind == of));
    }

    /// Stops every job of a window but the host's: its answer is the document's, which stays.
    fn stop_but_host(&mut self, window: WindowId) {
        self.stop_kinds(window, |kind| kind != Kind::Host);
    }

    fn stop_kinds(&mut self, window: WindowId, stops: impl Fn(Kind) -> bool) {
        let now = std::time::Instant::now();
        for job in &mut self.running {
            if job.window == window && stops(job.kind) {
                job.handle.stop();
                job.log.stop.get_or_insert(now);
            }
        }
        // An opening that is over and waits for a profile: its file counts no more.
        for (job, _) in &self.at_door {
            if job.window == window && stops(job.kind) {
                job.handle.stop();
            }
        }
    }

    /// Forgets the documents no view shows, with their file information, which holds something of
    /// every page and is dropped off the thread with them: a queued gathering
    /// leaves the queue, a spawned one is stopped (one no worker has started never runs; a
    /// started one ends at the engine's next poll) and its result is dropped when it arrives. With
    /// them go `dropped_view` and `jobs`, those of a window that closes: one may have sent a
    /// document already.
    fn drop_unused_with(&mut self, dropped_view: Option<View>, jobs: Vec<Running>) {
        let shown: Vec<DocumentId> = self.views.values().filter_map(|v| v.document).collect();
        let forgotten = if self.start.free_on_close {
            self.forget_tiles(&shown)
        } else {
            let closed = self.closed_contents(&shown);
            self.closed_kept.extend(closed);
            Vec::new()
        };
        let removed_ids: Vec<DocumentId> = self
            .documents
            .keys()
            .copied()
            .filter(|id| !shown.contains(id))
            .collect();
        let mut removed_docs = Vec::with_capacity(removed_ids.len());
        for id in removed_ids {
            if let Some(open) = self.documents.remove(&id) {
                open.hold.end();
                removed_docs.push(open);
            }
        }
        self.codes_left_behind();
        self.check_left_behind();
        self.differences_left_behind();
        let info: Vec<_> = (self.info)
            .extract_if(|id, _| !shown.contains(id))
            .collect();
        self.comments.drop_unused(&shown);
        self.shared.drop_unused(&shown);
        self.info_queue.retain(|id| shown.contains(id));
        self.walk_queue.retain(|id| shown.contains(id));
        if let Some(job) = (self.walk_job.as_ref()).filter(|job| !shown.contains(&job.document)) {
            job.handle.stop();
        }
        self.timing.forget_documents(&shown);
        if let Some(job) = (self.info_job.as_ref()).filter(|job| !shown.contains(&job.document)) {
            job.handle.stop();
        }
        self.thumbnailing.stop_readings(&shown);
        let had_work = !removed_docs.is_empty()
            || !info.is_empty()
            || !jobs.is_empty()
            || forgotten.iter().any(|d| !d.is_empty())
            || dropped_view.as_ref().is_some_and(|v| v.document.is_some());
        if had_work {
            self.drop_and_reclaim((dropped_view, removed_docs, info, forgotten, jobs), true);
        }
        self.keep_open_tiles();
    }

    /// The jobs in flight of a window, of a kind: for the tests of this crate.
    #[cfg(test)]
    fn stops(&self, window: WindowId, kind: Kind) -> Vec<JobStop> {
        self.running
            .iter()
            .filter(|job| job.window == window && job.kind == kind)
            .map(|job| job.handle.stopper())
            .collect()
    }
}

/// The owners of the composite's fields and the modes of the window as their registration gives
/// them: the switch's repeat, the core's; the outlines and the modes of `view.modes`'s
/// built-in guest, made once for the process.
fn own_fields() -> (
    Vec<crate::extension::FieldEntry>,
    Vec<crate::extension::ModeEntry>,
) {
    use crate::extension::{FieldEntry, ModeEntry, TreatField};
    static OUTLINES: std::sync::OnceLock<(Vec<FieldEntry>, Vec<ModeEntry>)> =
        std::sync::OnceLock::new();
    let (outlines, modes) =
        OUTLINES.get_or_init(|| crate::guest::built_in_fields(ifpdf_view_modes::guest()));
    let repeat = FieldEntry {
        source: crate::registry::APPLICATION,
        field: TreatField::Repeat,
        owner: Arc::new(repeat::RepeatField),
    };
    let fields = std::iter::once(repeat).chain(outlines.iter().cloned());
    (fields.collect(), modes.clone())
}

/// The switches beside any quality control tool as their registration gives them: Simulate
/// Seamless Print's, of its built-in guest, made once for the process.
fn own_switches() -> Vec<crate::extension::SwitchEntry> {
    static MADE: std::sync::OnceLock<Vec<crate::extension::SwitchEntry>> =
        std::sync::OnceLock::new();
    (MADE.get_or_init(|| crate::guest::built_in_switches(ifpdf_view_seamless::guest()))).clone()
}

/// The core's own commands that take a color, as their registration gives them.
fn own_picks() -> Vec<quality::PickEntry> {
    let entry =
        |command: &'static str, pick: quality::ColorPick| quality::PickEntry { command, pick };
    vec![entry(
        repeat::REPEAT_COLOR.as_str(),
        Arc::new(repeat::repeat_pick),
    )]
}

#[cfg(test)]
#[path = "guest/beside_tests.rs"]
mod beside_tests;
#[cfg(test)]
#[path = "session_tests.rs"]
pub(crate) mod tests;

/// Whether a new need leaves the view's held need (or the need in flight): another page, ppi
/// or way of drawing, or its visible region outside the held need's region.
fn leaves(view: &View, need: &Need) -> bool {
    let held = view.held.as_ref().map(|held| &held.need);
    held.or(view.in_flight.as_ref()).is_none_or(|held| {
        held.page != need.page
            || held.ppi != need.ppi
            || held.drawn != need.drawn
            || held.field != need.field
            || held.past < need.past
            || !contains(held.region, need.visible)
    })
}

/// Whether a need's pass goes over the first picture of its cells: above k 1, or where that
/// picture is `rough` the exact one at k 1 too, but of the whole page.
fn second(need: &Need, rough: bool) -> bool {
    need.max_k > 1 || (rough && !need.rough && !need.whole(need.visible))
}

/// Whether a held first pass has cells of the `visible` region left to ask.
fn screen_misses(held: &Held, visible: ifpdf_view_drawing::Region, rough: bool) -> bool {
    !second(&held.need, rough)
        && (held.need.cells_of(visible).iter()).any(|cell| held.remaining.contains(cell))
}

/// Whether a held pass brings every cell of the `visible` region soon enough. A quick pass going
/// screen first ends without its margin, as a rough one does, so a move that
/// uncovers a cell neither held nor left to ask is a new need. So is one
/// that uncovers, under the pass after such a picture, rough or not, a cell neither its
/// own tiles nor that picture's hold: its first tile comes sooner than the pass. Any other pass
/// brings its whole need, one with nothing under it too, or each step of a drag began it anew: also
/// that of a tab turned to, under which its sharp picture stands ([`View::stands`]).
fn brings(view: &View, held: &Held, visible: ifpdf_view_drawing::Region, rough: bool) -> bool {
    let holds = |held: &Held, cell: &(u32, u32)| {
        (held.tiles.iter()).any(|tile| (tile.key.column, tile.key.row) == *cell)
    };
    let cells = held.need.cells_of(visible);
    if held.quick {
        return held.scope.is_none()
            || (cells.iter()).all(|cell| held.remaining.contains(cell) || holds(held, cell));
    }
    let under = view.under(held);
    let ends = !view.stands && (rough || under.is_some_and(|under| under.scope.is_some()));
    (!ends || held.need.whole(visible))
        || (cells.iter())
            .all(|cell| holds(held, cell) || under.is_some_and(|under| holds(under, cell)))
}

/// Whether the window draws a picture of the whole page, or with a repeat of the whole
/// stage: this page's ground image, held or bridged, or a shown image of its whole raster.
fn whole_page(view: &View) -> bool {
    view.ground
        .image
        .as_ref()
        .is_some_and(|image| image.page == view.page)
        || view.shown.as_ref().is_some_and(|image| {
            view.of_stage()
                && image.region.x == 0
                && image.region.y == 0
                && (image.region.width, image.region.height) == image.raster
        })
}

/// What a reduction of the page `view` shows is of ([`OverviewJob`]).
fn overview_of(
    view: &View,
) -> (
    Option<DocumentId>,
    usize,
    Option<ifpdf_view_drawing::Repeat>,
    Tilt,
) {
    (view.document, view.page, view.repetition(), view.tilt)
}

impl View {
    /// The whole-page picture the view already holds, the navigator's source:
    /// the shown one when it is of the whole raster in the
    /// inks' own colors and the window draws it ([`View::shown_gives_way`]), else the ground's;
    /// none while a trial's color shows.
    pub(crate) fn whole_page_image(&self) -> Option<&Arc<ViewImage>> {
        if !matches!(Session::want(self), schedule::What::Shown(_)) {
            return None;
        }
        let shown = self.shown.as_ref().filter(|image| {
            let whole = (image.region.x, image.region.y) == (0, 0)
                && (image.region.width, image.region.height) == image.raster;
            let key = self.shown_key.as_ref();
            whole
                && self.of_stage()
                && !self.shown_gives_way()
                && key.is_some_and(|key| matches!(key.what, schedule::What::Shown(_)))
        });
        (shown.or(self.ground.image.as_ref()))
            .filter(|image| (image.page, image.tilt) == (self.page, self.tilt))
    }

    /// Whether a whole-page picture can still come where the view shows a part of the page: not
    /// once the ground it would ask is refused, or the page has no ground; `true` in a trial,
    /// which ends.
    fn whole_page_comes(&self) -> bool {
        if !matches!(Session::want(self), schedule::What::Shown(_)) {
            return true;
        }
        let (page, frame) = (self.page, self.repetition());
        let Some((.., cap)) =
            (self.ground.cap.as_ref()).filter(|of| (of.0, &of.1) == (page, &frame))
        else {
            return true;
        };
        let refused = |cap: u32| {
            let ppi = cap.min(self.ppi());
            let wanted = (page, ppi, self.drawn_at(ppi), frame);
            self.ground.refused.as_ref() == Some(&wanted)
        };
        cap.is_some_and(|cap| !refused(cap))
    }
}

/// Whether a margin strip in flight is stopped by a move inside the held need: only when
/// the new visible region has a cell neither held nor in the strip, so the screen goes first;
/// a screen all held or in the strip lets it run on, or a slow drag would restart the margin
/// at every frame.
fn strip_stopped(view: &View, visible: ifpdf_view_drawing::Region) -> bool {
    let call = view
        .flight_call
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let (Some((cells, true)), Some(held)) = (call, view.held.as_ref()) else {
        return false;
    };
    held.need.cells_of(visible).iter().any(|cell| {
        !cells.contains(cell)
            && !held
                .tiles
                .iter()
                .any(|tile| (tile.key.column, tile.key.row) == *cell)
    })
}

/// Whether the plates call in flight finishes for a new need of its page, ppi and layers:
/// a margin strip never, nor a call whose first picture stands already;
/// any other only if it holds at least half of the cells meeting the new visible
/// region, or at least half its own cells meet that region. `None` while its job has not chosen
/// its call.
fn finishes(view: &View, need: &Need, rough: bool) -> Option<bool> {
    let call = view
        .flight_call
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let (cells, strip) = call?;
    let sharp = (view.in_flight.as_ref()).is_some_and(|need| second(need, rough));
    if strip || sharp || cells.is_empty() {
        return Some(false);
    }
    let screen = need.cells_of(need.visible);
    if screen.is_empty() {
        return Some(false);
    }
    let hold = cells.iter().filter(|cell| screen.contains(cell)).count();
    Some(2 * hold >= screen.len() || 2 * hold >= cells.len())
}

/// Lays the held pass, of another ppi than the view's by now, under the pictures to come, as the
/// ground: one of the whole page where the window draws none. Its image would not be made else.
fn lay_under(view: &mut View) {
    if whole_page(view) {
        return;
    }
    let Some(held) = &view.held else {
        return;
    };
    let need = &held.need;
    let frame = need.field.repeats() == view.repetition().is_some();
    if (need.page, &need.drawn) == (view.page, &view.drawn_at(need.ppi))
        && frame
        && need.region == need.field.whole()
        && held.complete()
    {
        view.ground.held = Some(crate::view::GroundTiles {
            page: need.page,
            ppi: need.ppi,
            field: need.field,
            drawn: need.drawn.clone(),
            tiles: held.tiles.clone(),
        });
        view.ground.composites.clear();
        view.ground.made = None;
    }
}

/// Stops a view's ground: its generation raised, its job in flight let go.
fn stop_ground(view: &mut View) {
    view.ground.generation += 1;
    view.ground.in_flight = None;
}

/// The view after a view change: a stopped or refused view draws again.
fn resume(view: &mut View) {
    if matches!(view.state, DrawState::Stopped | DrawState::Refused(_)) {
        view.state = DrawState::Idle;
    }
}

/// A refusal of the page: the state and the window's message.
fn refuse(view: &mut View, error: Error) {
    view.in_flight = None;
    // A failed pass ends a Piece Size redraw's filter.
    view.fresh = None;
    view.drop_picture_before();
    view.state = DrawState::Refused(error.clone());
    view.message = Some(error);
}

/// Calls the renderer on the interface thread (`size`, `raster`) under a panic border: a panic
/// of the engine on a broken file is a `draw.page` refusal of the page, not the end of the
/// process (principle 8).
pub(crate) fn guarded<T>(call: impl FnOnce() -> Result<T, DrawError>) -> Result<T, DrawError> {
    catch_unwind(AssertUnwindSafe(call)).unwrap_or_else(|payload| {
        Err(DrawError::Refused {
            code: "draw.page",
            message: format!("panicked: {}", panic_message(payload.as_ref())),
        })
    })
}

fn refuse_page(view: &mut View, error: &DrawError) {
    match error {
        DrawError::Canceled => {}
        error => refuse(view, draw_error(error)),
    }
}

/// The error of a gathering that gave another thing than an information, which no file causes.
fn not_the_information() -> Error {
    Error::new("info.read").arg("reason", "not the information")
}

/// The error of a gathering that ended without an information: its own, else the panic's words.
fn not_gathered(error: &JobError) -> Error {
    match error {
        JobError::Panicked(message) => Error::new("info.read").arg("reason", message),
        other => other.to_error(),
    }
}

/// The error a person reads for a refusal of the drawing: `draw.empty` for a page with nothing
/// to draw, `draw.page` for every other, with the engine's code, its message without that code, and
/// `why`, by which the texts choose the sentence.
pub(crate) fn draw_error(error: &DrawError) -> Error {
    match error {
        DrawError::Refused { code, message } => {
            let message = (message.strip_prefix(code))
                .and_then(|rest| rest.strip_prefix(": "))
                .unwrap_or(message);
            let told =
                |error: &'static str| Error::new(error).arg("code", code).arg("message", message);
            if *code == "draw.empty" {
                return told("draw.empty");
            }
            told("draw.page").arg("why", crate::error::why(code))
        }
        DrawError::Reader { code, args } => Error {
            code,
            args: args.clone(),
        },
        other => Error::new("draw.page")
            .arg("code", "draw.canceled")
            .arg("message", other)
            .arg("why", "other"),
    }
}

/// The refusal of a path that is not valid Unicode, its lossy form in the message: the Window
/// sets it as the window's message through [`Session::refuse`].
pub fn path_refused(path: &Path) -> Error {
    Error::new("open.path").arg("path", path.to_string_lossy())
}

/// The least permission of a Flatpak that shows the program a file it does not see: the home
/// folder, or every place of the person's disks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilePermission {
    Home,
    Host,
}

/// What a window's opening lacked to see its file: said by the job as it fails, kept with the
/// failure it is told by.
#[derive(Default)]
struct Unseen {
    asked: Arc<OnceLock<FilePermission>>,
    told: Option<(Error, FilePermission)>,
    /// The same of the last opening that failed, by its number: for a group's message
    /// ([`Session::lacked`]).
    failed: Option<(u64, FilePermission)>,
}

/// The Flatpak sandbox the program runs in: its name, and which files it was given to see.
#[derive(Clone, Debug)]
pub struct Sandbox {
    /// Its `/.flatpak-info`, which Flatpak writes there with the permissions in force
    /// (<https://docs.flatpak.org/en/latest/flatpak-command-reference.html#flatpak-metadata>).
    info: String,
    home: Option<PathBuf>,
}

/// The folders of the host that no permission shows
/// (<https://docs.flatpak.org/en/latest/sandbox-permissions.html#reserved-paths>).
const RESERVED: [&str; 12] = [
    "/app",
    "/bin",
    "/dev",
    "/etc",
    "/lib",
    "/lib32",
    "/lib64",
    "/proc",
    "/run/flatpak",
    "/run/host",
    "/sbin",
    "/usr",
];

/// The folders `--filesystem=host` does not give, only a permission that names them or a folder in
/// them (the same page), an inner one before its outer; of `/run`, `host` gives `/run/media` alone.
///
const BY_NAME: [&str; 8] = [
    "/boot",
    "/efi",
    "/root",
    "/run",
    "/sys",
    "/tmp",
    "/var/lib/flatpak",
    "/var",
];

/// The same in the home folder: of other programs and of Flatpak itself.
const BY_NAME_HOME: [&str; 2] = [".var/app", ".local/share/flatpak"];

/// The most links [`followed`] goes through on one path, the kernel's own bound
/// (<https://man7.org/linux/man-pages/man7/path_resolution.7.html>).
const LINKS: usize = 40;

impl Sandbox {
    /// Of the text of its `/.flatpak-info` and the person's home folder.
    pub fn new(info: String, home: Option<PathBuf>) -> Sandbox {
        Sandbox { info, home }
    }

    /// The option of `flatpak install` for the installation the running package is of, by the folder
    /// it lies in: everybody's or the person's own; none of another, whose name the sandbox does not
    /// tell (<https://docs.flatpak.org/en/latest/flatpak-command-reference.html#flatpak-install>).
    pub(crate) fn installation(&self) -> Option<&'static str> {
        let program = Path::new(self.value("[Instance]", "app-path")?);
        let own = self
            .home
            .as_ref()
            .is_some_and(|home| program.starts_with(home));
        match program.starts_with("/var/lib/flatpak") {
            true => Some("--system"),
            false => own.then_some("--user"),
        }
    }

    /// The application id of the running package; none where the name is not of the form of one, a
    /// bus name of D-Bus (<https://docs.flatpak.org/en/latest/conventions.html>,
    /// <https://dbus.freedesktop.org/doc/dbus-specification.html#message-protocol-names>): a person
    /// pastes it into a terminal.
    pub fn id(&self) -> Option<&str> {
        let id = self.value("[Application]", "name")?;
        let element = |element: &str| {
            let first = element.chars().next();
            first.is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
                && (element.chars()).all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        };
        (id.len() <= 255 && id.contains('.') && id.split('.').all(element)).then_some(id)
    }

    /// The value of `key` in the group `group`, whole.
    fn value(&self, group: &str, key: &str) -> Option<&str> {
        let lines = self.info.lines().map(str::trim);
        let mut of_group = lines
            .skip_while(move |line| *line != group)
            .skip(1)
            .take_while(|line| !line.starts_with('['));
        of_group.find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
    }

    /// Why no file is found at `path`: `None` where the sandbox sees the place, so the file is not
    /// there; else the permission that shows the place to the program, if there is one. The place is
    /// where the links the sandbox sees lead: a link in a folder it was given may point out of it. A
    /// folder the sandbox does not see is not the working directory either: Flatpak starts the
    /// program in the home folder then, so a relative path counts from there.
    ///
    fn hides(&self, path: &Path) -> Option<Option<FilePermission>> {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let home = (self.home.as_deref()).map(|home| followed(home, None));
        let home = home.as_deref();
        let path = followed(&path, home);
        let in_home = home.is_some_and(|home| path.starts_with(home));
        let withheld = withheld(&path, home);
        // Flatpak shows the target of a link a permission names.
        let named = |folder: &Path| {
            let folder = followed(folder, home);
            path.starts_with(&folder)
                && (withheld.as_ref()).is_none_or(|own| {
                    folder.starts_with(own) && !RESERVED.iter().any(|kept| own == Path::new(kept))
                })
        };
        let given = |value: &str| {
            let place = value.rsplit_once(':').map_or(value, |(place, _)| place);
            match (place, place.strip_prefix("~/")) {
                ("host", _) => withheld.is_none(),
                ("home", _) => withheld.is_none() && in_home,
                (_, Some(under)) => home.is_some_and(|home| named(&home.join(under))),
                _ => place.starts_with('/') && named(Path::new(place)),
            }
        };
        let filesystems = self.value("[Context]", "filesystems").unwrap_or_default();
        if filesystems.split(';').any(given) {
            return None;
        }
        Some(match (withheld, in_home) {
            (Some(_), _) => None,
            (None, true) => Some(FilePermission::Home),
            (None, false) => Some(FilePermission::Host),
        })
    }
}

/// The folder `path` is in that neither `home` nor `host` gives to a sandbox.
fn withheld(path: &Path, home: Option<&Path>) -> Option<PathBuf> {
    if let Some(home) = home.filter(|home| path.starts_with(home)) {
        let mut own = BY_NAME_HOME.iter().map(|own| home.join(own));
        return own.find(|own| path.starts_with(own));
    }
    if path.starts_with("/run/media") {
        return None;
    }
    let mut own = RESERVED.iter().chain(&BY_NAME).map(PathBuf::from);
    own.find(|own| path.starts_with(own))
}

/// The place of an absolute path, without `.` and `..`: a link the program sees is followed, except
/// in the folders withheld, where the sandbox has its own and not the host's. The home folders keep
/// their usual name: `/home` itself is not followed, and `/var/home`, where it leads on an
/// image-based system
/// (<https://docs.fedoraproject.org/en-US/fedora-silverblue/technical-information/>), is `/home`.
fn followed(path: &Path, home: Option<&Path>) -> PathBuf {
    let parts = |path: &Path| {
        let parts = path.components().rev();
        parts
            .map(|part| part.as_os_str().to_owned())
            .collect::<Vec<_>>()
    };
    let usual = |path: &Path| match path.strip_prefix("/var/home") {
        Ok(under) => Path::new("/home").join(under),
        Err(_) => path.to_path_buf(),
    };
    let mut place = PathBuf::new();
    let mut links = 0;
    let mut left = parts(path);
    while let Some(part) = left.pop() {
        if part == ".." {
            place.pop();
        } else if part != "." {
            // The root of a link's absolute target takes the place of all before it.
            place.push(part);
            if links < LINKS
                && place != Path::new("/home")
                && withheld(&usual(&place), home).is_none()
                && let Ok(target) = std::fs::read_link(&place)
            {
                links += 1;
                place.pop();
                left.extend(parts(&target));
            }
        }
    }
    usual(&place)
}

/// The refusal of the host to give the file `name`, at `path` where it was asked for by one:
/// `reason` is the host's own, for a log; `why` picks the words a person reads, `message` stands in
/// those of a system or a host with a message of its own. A path not found in Flatpak may be there
/// and not shown to the program, which cannot tell the two apart; the permission then shows it.
fn host_refused(
    name: &str,
    error: &HostError,
    path: Option<&Path>,
    sandbox: Option<&Sandbox>,
) -> (Error, Option<FilePermission>) {
    let mut lacks = None;
    let (why, message) = match error {
        HostError::NotFound => match path.zip(sandbox).and_then(|(path, of)| of.hides(path)) {
            Some(permission) => {
                lacks = permission;
                ("flatpak", None)
            }
            None => ("not-found", None),
        },
        HostError::Changed => ("changed", None),
        HostError::Expired => ("expired", None),
        HostError::Refused(message) => ("refused", Some(message)),
        HostError::Io(message) => ("io", Some(message)),
        // No opening meets them; the words say that the file cannot be read, and no code.
        _ => ("other", None),
    };
    let mut refused = Error::new("open.host")
        .arg("name", name)
        .arg("reason", error)
        .arg("why", why);
    if let Some(message) = message {
        refused = refused.arg("message", message);
    }
    (refused, lacks)
}

/// A file read whole: what the first half of an opening ends with.
#[derive(Clone)]
struct FileRead {
    handle: Handle,
    info: DocumentInfo,
    bytes: Arc<Vec<u8>>,
    hold: Hold,
    /// The path it was opened by, whose folder holds the files beside it.
    path: PathBuf,
}

/// Why a file was not read.
#[derive(Clone)]
enum Unread {
    /// The host's word.
    Host(HostError),
    /// It is not to be read, by its name or its length.
    Refused(Error),
}

impl From<HostError> for Unread {
    fn from(error: HostError) -> Unread {
        Unread::Host(error)
    }
}

/// Reads the version of a handle's file from its start to the end given.
type ReadTo<'a> = &'a dyn Fn(&Handle, &DocumentInfo, u64) -> Result<Vec<u8>, HostError>;

/// The first half of an opening, everything of it that touches the disk: the registration
/// of a path with the disk host, taken anew each time, for a link may point elsewhere now; the
/// file's version by `describe`; what is refused before it is read, by its length as `weighs` says;
/// the bytes by `read`, which `stop` ends.
fn read_file(
    disk: &DiskHost,
    formats: &[crate::guest::Format],
    source: Source,
    describe: &dyn Fn(&Handle) -> Result<DocumentInfo, HostError>,
    read: ReadTo,
    (weighs, stop): (&Weighs, Stopper),
) -> Result<FileRead, Unread> {
    let (handle, path) = match source {
        Source::Path(path) => (disk.handle(&path)?, path),
        Source::Handle(handle) => {
            let path = disk.path(&handle).unwrap_or_default();
            (handle, path)
        }
    };
    let info = describe(&handle)?;
    let name = &info.display_name;
    // A file with no way but a command opens no document, and a host has no path to give the
    // command.
    if crate::guest::command_alone(formats.iter(), name) {
        return Err(Unread::Refused(
            Error::new("open.command").arg("name", name),
        ));
    }
    let decls = (formats.iter())
        .filter(|format| format.opens())
        .map(|format| format.decl());
    // A PDF too long for this machine is refused before it is read; the format of such a file is told
    // by its head.
    let (length, shares) = (info.length, &weighs.shares);
    let (bound, hold) = shares.take(length, weighs, Some(stop.clone()));
    let head = match crate::guest::Format::head_length(decls.clone(), length, bound.longest) {
        0 => Vec::new(),
        head => read(&handle, &info, head)?,
    };
    if let Some(error) = crate::guest::Format::length_refused(decls, name, length, &head, bound) {
        return Err(Unread::Refused(no_pdf(name, &error)));
    }
    let hold = hold.unwrap_or_else(|| shares.take_unweighed(length, Some(stop)));
    let bytes = Arc::new(read(&handle, &info, length)?);
    Ok(FileRead {
        handle,
        info,
        bytes,
        hold,
        path,
    })
}

/// A file that is no PDF the engine opens.
fn no_pdf(name: &str, refused: &NotOpened) -> Error {
    Error::new("open.pdf")
        .arg("name", name)
        .arg("reason", &refused.reason)
        .arg("code", refused.code)
        .arg("why", refused.why)
}

/// The refusal of a `source` whose file was not read. One the `sandbox` does not show sets `lacks`.
fn unread(
    error: Unread,
    source: &Source,
    sandbox: Option<&Sandbox>,
    lacks: &OnceLock<FilePermission>,
) -> JobError {
    let error = match error {
        Unread::Refused(error) => return JobError::Failed(error),
        Unread::Host(HostError::Stopped) => return JobError::Stopped,
        Unread::Host(error) => error,
    };
    let (shown_name, path) = match source {
        Source::Path(path) => (path.to_string_lossy().into_owned(), Some(path.as_path())),
        Source::Handle(handle) => (handle.as_str().to_string(), None),
    };
    let (refused, lacking) = host_refused(&shown_name, &error, path, sandbox);
    if let Some(permission) = lacking {
        // The first word stands: a job ends at its first failure.
        let _ = lacks.set(permission);
    }
    JobError::Failed(refused)
}

/// The opening job: the file read ([`read_file`]; stopped through the host's `Stop`), then the
/// document of it ([`parse_file`]).
fn open_job(
    beside: &Beside,
    (formats, readers, settings, guard): (
        &[crate::guest::Format],
        &Arc<crate::guest::Readers>,
        &MakerSettings,
        Guard,
    ),
    (sandbox, lacks): (Option<&Sandbox>, &OnceLock<FilePermission>),
    source: Source,
    shows: area::Shows,
    stop: &JobStop,
) -> JobResult {
    let disk = beside.disk.as_ref();
    let host_stop = Stop::new();
    stop.on_stop({
        let host_stop = host_stop.clone();
        move || host_stop.stop()
    });
    let read = |handle: &Handle, info: &DocumentInfo, to| {
        disk.read(handle, &info.version, 0..to, &host_stop)
    };
    // Nothing is asked of whose version it is, so nothing is compared.
    let describe = |handle: &Handle| disk.current(handle);
    let by = (&shows.weighs, Stopper::Job(stop.clone()));
    let file = read_file(disk, formats, source.clone(), &describe, &read, by)
        .map_err(|error| unread(error, &source, sandbox, lacks))?;
    parse_file(
        file,
        (formats, readers, settings, guard),
        shows,
        beside,
        stop,
    )
}

/// The second half of an opening, which touches no disk: the engine's open (not interruptible: a
/// stop during it takes effect when it returns) or that of the reader of the format the file is of
/// `formats`, one of the session's `readers`, and the
/// document's store. Of a format that gives a PDF it ends with the [`Making`], for the job that makes
/// it.
fn parse_file(
    file: FileRead,
    (formats, readers, settings, guard): (
        &[crate::guest::Format],
        &Arc<crate::guest::Readers>,
        &MakerSettings,
        Guard,
    ),
    shows: area::Shows,
    beside: &Beside,
    stop: &JobStop,
) -> JobResult {
    let FileRead {
        handle,
        info,
        bytes,
        hold,
        path,
    } = file;
    let at = crate::guest::neighbors::Opened {
        path,
        length: info.length,
        modified: ifpdf_view_host::neighbors::modified_of(&info.version),
    };
    let version = Look {
        length: info.length,
        version: info.version,
    };
    let name = &info.display_name;
    let no_pdf = |refused: NotOpened| JobError::Failed(no_pdf(name, &refused));
    let opens: Vec<_> = formats.iter().filter(|format| format.opens()).collect();
    let of = |format: &crate::guest::Format| {
        let given = settings.by.get(format.extension());
        given
            .map(|given| given.settings.clone())
            .unwrap_or_default()
    };
    let answer = |format: &crate::guest::Format| {
        let answered = settings.by.get(format.extension())?.answer.as_ref()?;
        (answered.format == format.decl().id).then(|| answered.answer.clone())
    };
    // A PDF of a name some format asks about: that format makes its document, or the engine opens it.
    if let Some(format) = crate::guest::asked(&opens, name, &bytes) {
        let own = of(format);
        if format.takes_pdf(&bytes, &own, crate::guest::QUESTION_MOST, stop)? {
            return Ok(Box::new(Making {
                answer: answer(format),
                name: info.display_name,
                handle,
                version,
                format: format.clone(),
                bytes,
                hold,
                at,
                folders: Arc::clone(&settings.folders),
                settings: own,
                guard,
            }));
        }
        let document =
            Document::open_shared(bytes, guard).map_err(|error| no_pdf(refused(&error, guard)))?;
        let name = (info.display_name, handle, version, hold);
        let made = MadeBeside::default();
        return opened(name, document, made, shows, beside, stop);
    }
    // The format is one that can be asked; only where none of those claims the file is it one that
    // is off or stopped, whose refusal says so.
    let claimed = |among: &[&crate::guest::Format]| {
        let decls = among.iter().map(|format| format.decl());
        let at = crate::guest::claims(decls, name, &bytes)?;
        among.get(at).map(|format| (*format).clone())
    };
    let can: Vec<_> = (opens.iter().copied())
        .filter(|format| format.refusal().is_none())
        .collect();
    let (document, beside_it) = match claimed(&can).or_else(|| claimed(&opens)) {
        Some(format) if format.gives_pdf() => {
            return Ok(Box::new(Making {
                name: info.display_name,
                handle,
                version,
                settings: of(&format),
                answer: answer(&format),
                format,
                bytes,
                hold,
                at,
                folders: Arc::clone(&settings.folders),
                guard,
            }));
        }
        Some(format) => {
            let around = (readers, &settings.folders);
            format.open(bytes, at, around, settings.before.as_deref(), stop)?
        }
        None => {
            let document = Document::open_shared(bytes, guard)
                .map_err(|error| no_pdf(refused(&error, guard)))?;
            (document, MadeBeside::default())
        }
    };
    opened(
        (info.display_name, handle, version, hold),
        document,
        beside_it,
        shows,
        beside,
        stop,
    )
}

/// The information of `document`. A forgotten document's job is stopped (`drop_unused`): the engine
/// ends the gathering at its next poll, and a set stop drops whatever the call gave. `walked`: what
/// the walk of its pages told, if that has ended, whose profiles are read by the same document.
/// `wake`: the pool's.
fn gathered(
    render: &dyn Render,
    document: &Document,
    walked: Option<&ColorFacts>,
    wake: &Wake,
    stop: &JobStop,
) -> Result<GatheredInfo, JobError> {
    let cancel = Cancel::new();
    stop.on_stop({
        let cancel = cancel.clone();
        move || cancel.cancel()
    });
    // Kept in the document, and first of all: a window that wishes the media boxes of a long one
    // waits for it alone, its loop asleep ([`Session::turn_long`]).
    if document.cropped_known().is_none() && !stop.is_stopped() {
        document.cropped();
        if document.page_count() > thumbnails::AT_ONCE {
            wake();
        }
    }
    let info = render.info(document, &cancel);
    if stop.is_stopped() {
        return Err(JobError::Stopped);
    }
    if let Ok(report) = &info.report {
        for note in &report.notes {
            tracing::debug!(code = %note.code, page = ?note.page, "{}", note.text);
        }
    }
    let read = object_profiles::read(document, &info, || stop.is_stopped());
    // Kept in the document: which pages are to be walked is asked on the interface's thread.
    let walk = document.color_walk(&info);
    let walked = (walked.zip(walk)).and_then(|(facts, walk)| {
        object_profiles::walked(document, &walk, facts, || stop.is_stopped())
    });
    let profiles = object_profiles::Gathered {
        output: plates_key(document),
        read,
        walked,
    };
    if stop.is_stopped() {
        return Err(JobError::Stopped);
    }
    Ok((Arc::new(info), profiles))
}

/// The walk of the pages of `walk` that are not among those `done`, until `stop` ends it.
fn walked(
    render: &dyn Render,
    walk: &ColorWalk,
    done: &[WalkedPages],
    stop: &WalkStop,
) -> (Vec<(u32, WalkEnd)>, Option<ColorFacts>) {
    let done = || done.iter().flat_map(|pages| pages.iter());
    let known: HashSet<u32> = done().map(|(page, _)| *page).collect();
    let left: Vec<u32> = (walk.chosen().iter().copied())
        .filter(|page| !known.contains(page))
        .collect();
    let ended = Mutex::new(Vec::new());
    render.color_walk(walk, &left, stop, &|page, end| {
        if !matches!(end, WalkEnd::Stopped) {
            let mut ended = ended.lock().unwrap_or_else(PoisonError::into_inner);
            ended.push((page, end));
        }
    });
    let pages = ended.into_inner().unwrap_or_else(PoisonError::into_inner);
    let facts = (pages.len() == left.len())
        .then(|| ColorFacts::of(done().chain(&pages).map(|(page, end)| (*page, end))));
    (pages, facts)
}

/// What a making gives beside the PDF; nothing for any other document.
#[derive(Default)]
pub(crate) struct MadeBeside {
    pub remarks: Vec<Remark>,
    /// The answer it was made by.
    pub answer: Option<serde_json::Value>,
    /// What the maker asks about the file, or a reader told of its document.
    pub about: Option<serde_json::Value>,
    /// The file as its format's reader described it, where its pages are a reader's.
    pub reader: Option<Arc<crate::guest::ReaderFile>>,
}

/// The end of an opening: the document with its store, and what lies next to its file.
fn opened(
    (name, handle, version, hold): (String, Handle, Look, Hold),
    document: Document,
    made: MadeBeside,
    shows: area::Shows,
    beside: &Beside,
    stop: &JobStop,
) -> JobResult {
    if stop.is_stopped() {
        return Err(JobError::Stopped);
    }
    // The engine opens a page tree with no pages; here such a file is one that does not open, so the
    // document shown before stays.
    if document.page_count() == 0 {
        return Err(JobError::Failed(
            Error::new("open.empty").arg("name", &name),
        ));
    }
    let document = document.by_media(shows.whole).under(shows.given);
    // Here, off the interface's thread, which asks for swatches by the same link.
    let picture = ifpdf_view_drawing::prepare(&document);
    let weighs = &shows.weighs;
    let long = weighs.shares.long_bytes(weighs.own);
    let limit = kept_beside(shows.limit, weighs.memory, long);
    let kept = Kept::with_cut_pages(&document, limit, CUT_PAGE_BYTES);
    // Nothing of a document by an answer is kept on the disk.
    let answered = (made.reader.as_ref()).is_some_and(|reader| reader.answer().is_some());
    let beside = match answered {
        true => None,
        false => beside.look(&handle, &document, stop),
    };
    Ok(Box::new(Opened {
        name,
        handle,
        version,
        document,
        hold,
        picture,
        kept,
        beside,
        remarks: made.remarks,
        answer: made.answer,
        about: made.about,
        reader: made.reader,
    }))
}

/// The second job of an opening whose format gives a PDF.
fn make_job(
    making: Making,
    shows: area::Shows,
    render: &dyn Render,
    beside: &Beside,
    stop: &JobStop,
) -> JobResult {
    let Making {
        name,
        handle,
        version,
        format,
        bytes,
        hold,
        at,
        folders,
        settings,
        answer,
        guard,
    } = making;
    let given = (&settings, answer, guard);
    let (document, made) = format.make(&name, bytes, (&at, &folders), given, render, stop)?;
    // The PDF's own bytes stand from here on; its source's are gone.
    let bytes = document.made_bytes().unwrap_or_else(|| document.bytes());
    let made_hold = (shows.weighs.shares).take_unweighed(bytes, Some(Stopper::Job(stop.clone())));
    drop(hold);
    let of = (name, handle, version, made_hold);
    opened(of, document, made, shows, beside, stop)
}

/// The making an opening job ended with, or its result.
fn making_of(result: JobResult) -> Result<Making, JobResult> {
    match result.map(|value| value.downcast::<Making>()) {
        Ok(Ok(making)) => Ok(*making),
        Ok(Err(value)) => Err(Ok(value)),
        Err(error) => Err(Err(error)),
    }
}

/// The two commands of Window › Arrange.
const ARRANGES: [crate::CommandId; 2] = [
    crate::builtin::ARRANGE_SIDE,
    crate::builtin::ARRANGE_STACKED,
];

/// What a command asks of the Window.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub enum WindowRequest {
    NewWindow,
    /// Close the document: its window of the system goes with the last one there.
    Close(WindowId),
    /// Close the window of the system the document stands in, with every document in it.
    CloseAll(WindowId),
    /// Close every document of that window but this one.
    CloseOthers(WindowId),
    /// Minimize the window.
    Minimize(WindowId),
    /// Bring the document window to the front, out of the minimized state too; a headless runner
    /// drops it.
    Front(WindowId),
    /// Put the document windows side by side, or one above the other if `stacked`, on the display of
    /// `window`, the one the command ran in; a headless runner drops it.
    Arrange {
        window: WindowId,
        stacked: bool,
    },
    /// The person quits: the Window asks first where [`Session::at_risk`] has something.
    Quit,
    /// The program ends unasked: the Update window has named what is lost.
    End,
    /// `then` puts something else in the place of the document of `window`, which has unsaved work
    /// ([`Session::unsaved`]): the Window asks about that first and runs `then` in the window after the
    /// answer, or not at all. A headless runner refuses it.
    Leave {
        window: WindowId,
        then: Invocation,
    },
    /// Ask the person for the settings of a step whose settings are incomplete; a headless
    /// runner answers from an action's given settings or refuses.
    Ask(Invocation),
    /// Ask the person for a file by the system's file dialog; the chosen path runs `file.open`.
    ChooseFile(WindowId),
    /// Ask the person where to save by the system's save dialog, `name` suggested; the chosen
    /// path runs `invocation` again with it as the setting `key`. The name
    /// is given with its real extension: the dialog of macOS and Windows takes its type from it.
    /// A document's command, one without the mark [`crate::Spec::application`], does not run where
    /// the window shows another document by the answer.
    SaveFile {
        window: WindowId,
        invocation: Invocation,
        key: &'static str,
        name: String,
    },
    /// As [`WindowRequest::SaveFile`], the dialog open at `folder`, an absolute path. Nobody asks the disk
    /// for it: where the folder is gone the dialog opens where it would have opened without one.
    SaveFileIn {
        window: WindowId,
        invocation: Invocation,
        key: &'static str,
        name: String,
        folder: PathBuf,
    },
    /// Ask the person for a file to read by the system's dialog, of one of `extensions`; the
    /// answer runs `invocation` again, once: the mirror of `SaveFile`, another document
    /// in the window by the answer included. The setting `key` is the chosen path, a string; with
    /// `several`, by which the person may pick more than one file, always an array of the paths, one
    /// too, in the order the system gives them. Of paths not all Unicode nothing runs.
    OpenFile {
        window: WindowId,
        invocation: Invocation,
        key: &'static str,
        extensions: &'static [&'static str],
        several: bool,
    },
    /// Ask the person for one more file for `document`, which `window` shows, of the format named
    /// `format` with these `extensions`; the answer goes to [`Session::add_file`], so that no command
    /// and no extension has the path. A headless runner drops it.
    AddFile {
        window: WindowId,
        document: Source,
        format: String,
        extensions: Vec<String>,
    },
    /// Show an application window: made, or brought to the front when open;
    /// a headless runner drops it.
    Show(AppWindow),
    /// Show the Help window, made or brought to the front, at `page`: a page id, or a reference
    /// `tool:`, `panel:`, `check:` or `cmd:`. `None`: at the page of what `window` works
    /// with. A headless runner drops it.
    Help {
        window: Option<WindowId>,
        page: Option<String>,
    },
    /// Open the help on the program's site at `page`, a page id or a reference as
    /// [`WindowRequest::Help`] takes it; `None`: the start page. The Window makes the
    /// address from the program's site; a headless runner drops it.
    HelpSite {
        page: Option<String>,
    },
    /// Open the list of what the program is built with and its licenses with the system;
    /// a failure is told in `window`. A headless runner drops it.
    Licenses {
        window: Option<WindowId>,
    },
    /// Hand an address to the system's browser, never one from
    /// a file or a command's settings; a failure is told in `window`, by the site of the address
    /// alone. Printable ASCII of at most 2048 bytes, `https://` or `mailto:`, in a debug
    /// build also `http://localhost:<port>`: any other is dropped with a warning in the log.
    /// The program reads nothing back; a headless runner drops
    /// it.
    Browse {
        window: WindowId,
        address: String,
    },
    /// Show a file in the system's file manager: one an extension found,
    /// never a path from a file or a command's settings; a failure is told in `window`. A headless
    /// runner drops it.
    Reveal {
        window: WindowId,
        path: std::path::PathBuf,
    },
    /// Draw the window's own scene again as the report's snapshot, given back by
    /// `Session::set_report_snapshot`; a headless runner drops it.
    Snapshot(WindowId),
    /// Read the picture on the clipboard for the report of a problem, given back with this number by
    /// `Session::paste_report_picture`; a headless runner drops it.
    PastePicture(u64),
    /// Show `panel` in its own window, open already: bring that to the front; or close it.
    /// Dropped for a panel that declares none; a headless runner
    /// drops it too.
    PanelWindow {
        window: WindowId,
        panel: &'static str,
        on: bool,
    },
    /// Run a command, in a window or in none, once the poll is over: carried out by
    /// [`crate::Registry::run_asked`], never by the Window.
    Run {
        window: Option<WindowId>,
        run: Invocation,
    },
}

/// A window of the application that shows no document: one
/// of each kind, its root its own widgets.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AppWindow {
    /// The timing log, line by line.
    TimingLog,
    /// The application's settings.
    Settings,
    /// The application's version, its build and the system it runs on.
    About,
    /// Help › Report a Problem….
    Report,
    /// Check for Updates…, while the program has a source of them.
    Update,
    /// The help: one per application, made or brought forward by `WindowRequest::Help`.
    Help,
    /// The question before files opened together make many windows, made by the Window.
    Question,
}

/// What a running command gets.
pub struct RunContext<'a> {
    session: &'a mut Session,
    window: Option<WindowId>,
    jobs: &'a Jobs,
    requests: Vec<WindowRequest>,
    started: Vec<JobHandle>,
    /// The file `file.open` was given whose command runs next ([`RunContext::give`]).
    given: Option<given::Given>,
    /// What makes words of a [`Text`] ([`RunContext::with_texts`]).
    texts: Option<&'a Texts>,
}

impl<'a> RunContext<'a> {
    /// A context over `session`, in `window` (`None` headless), with the pool `jobs`.
    pub fn new(session: &'a mut Session, window: Option<WindowId>, jobs: &'a Jobs) -> Self {
        RunContext {
            session,
            window,
            jobs,
            requests: Vec::new(),
            started: Vec::new(),
            given: None,
            texts: None,
        }
    }

    /// With the tables `texts`, for a command whose output has words; with none it gives the ids of
    /// their keys.
    pub fn with_texts(self, texts: &'a Texts) -> Self {
        RunContext {
            texts: Some(texts),
            ..self
        }
    }

    pub(crate) fn texts(&self) -> Option<&'a Texts> {
        self.texts
    }

    pub fn session(&mut self) -> &mut Session {
        self.session
    }

    /// The session and the pool, for a command that starts the session's own jobs.
    pub fn session_and_jobs(&mut self) -> (&mut Session, &Jobs) {
        (self.session, self.jobs)
    }

    /// The window the command runs in; `None` headless.
    pub fn window(&self) -> Option<WindowId> {
        self.window
    }

    /// Asks the Window for something; the Window takes the requests after the command. A command
    /// asked for ([`WindowRequest::Run`]) waits in the session for [`crate::Registry::run_asked`].
    pub fn request(&mut self, request: WindowRequest) {
        self.session.note_asked_over(&request);
        self.hand_on(request);
    }

    /// [`RunContext::request`] of what was asked before and waited in the session: the document it was
    /// asked over is noted already, and the window may show another one by now.
    pub(crate) fn hand_on(&mut self, request: WindowRequest) {
        match request {
            WindowRequest::Run { .. } => self.session.ask_window([request]),
            _ if self.session.window_asked(&request) => self.requests.push(request),
            _ => {}
        }
    }

    /// Starts long work; its handle waits in the context for whoever ran the command.
    pub fn spawn(&mut self, job: Job) -> JobStop {
        let handle = self.jobs.spawn(job);
        let stop = handle.stopper();
        self.started.push(handle);
        stop
    }

    /// The requests made so far, taken.
    pub fn take_requests(&mut self) -> Vec<WindowRequest> {
        std::mem::take(&mut self.requests)
    }

    /// The jobs started so far, taken: the Window applies their results on its thread, a
    /// headless runner waits for them.
    pub fn take_jobs(&mut self) -> Vec<JobHandle> {
        std::mem::take(&mut self.started)
    }
}

impl Session {
    /// The folder View keeps its settings files in, for the files of a module's own beside them;
    /// none where nothing is kept. It may not exist yet: the writer makes it. Several running copies
    /// of the program share it.
    pub fn settings_folder(&self) -> Option<&Path> {
        self.settings_folder.as_deref()
    }

    /// Sets the settings folder (given by the window crate at start).
    pub fn set_settings_folder(&mut self, folder: Option<PathBuf>) {
        self.settings_folder = folder;
    }
}
