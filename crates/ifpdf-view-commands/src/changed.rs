//! The files of the documents shown, as other programs change them:
//! what each window knows of its file, and the reload that brings the
//! version on the disk in place of the one shown.
//!
//! A file is touched by a thread of its own alone ([`thread`]): the looks, the comparison and the
//! reading of a reload. The session is told of a version at rest ([`Taken`]) and answers for each
//! window by itself: the strip, its closing and the reload are the window's.
//!
//! A reload runs beside the document shown: the file's thread reads, the lane apart
//! ([`Jobs::spawn_apart`]) parses and makes, and where the first picture depends on the new file's
//! information ([`Session::asks_information`]) a job gathers that before the installation. No step of
//! it is an opening's: `View::comes` holds back a reload, and the work ahead of the old document.
//!
//! A version that this program's own appends made ([`DiskHost::grown`]) comes by the same way with
//! no word: every window with the file reads it, and what is read tells by its content whether it
//! is ours ([`DiskHost::own`]); then the window goes over to it as the same document
//! ([`Way::Kept`]). What the looks tell meanwhile is put aside. A file server may give the file
//! another time afterwards: two versions are the same where the names they were told by are
//! ([`DiskHost::told`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use ifpdf_view_document::{Document, InkKind};
use ifpdf_view_host::watch::{Look, Mark, Periods};
use ifpdf_view_host::{Digest, HostError, Stop, VersionTag};

use super::{
    Arrived, FileRead, Kind, Open, Opened, Running, Session, Source, Unread, Way, WindowId,
    make_job, making_of, parse_file, unread,
};
use crate::history::Spot;
use crate::info::InfoState;
use crate::jobs::{Job, JobError, JobHandle, JobResult, Jobs};
use crate::view::{Crossing, DocumentId, Keep, View};
use crate::{Error, Invocation, WindowRequest};

#[path = "changed/beside.rs"]
pub(super) mod beside;
#[path = "changed/thread.rs"]
pub(crate) mod thread;

use thread::{Asked, Ops, Thread};

/// How long a reload waits for the hands before the strip says so.
const HANDS: Duration = Duration::from_secs(10);

/// A version of a file found at rest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    pub look: Look,
    pub mark: Mark,
    /// The digest of its bytes, where they were read to compare them: only of one as long as a
    /// version shown.
    pub digest: Option<Digest>,
}

/// What the person's hands do in a window, as the Window tells it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hands {
    /// Nothing that a change of the page would disturb.
    #[default]
    Off,
    /// A list or a picker is open, or a text is half typed.
    Busy,
    /// A button is held.
    Pressing,
}

/// What the strip over the document says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Strip {
    /// Why the new version did not open; none where the file has only changed.
    pub failed: Option<Error>,
    /// A reload runs: the button is gray.
    pub reloading: bool,
}

/// What the status line says of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileStatus {
    /// The version shown is not the one on the disk.
    Changed,
    Reloading,
    /// There is no file at its path: deleted, moved, or its share away.
    Gone,
    /// A reload asked for by hand waits until the file is written.
    Waiting,
}

/// How far a reload is.
enum Phase {
    /// The file's thread reads it.
    Reading,
    /// Its document is made on the lane apart.
    Making,
    /// Its information is gathered.
    Gathering(Box<Opened>),
    /// It waits for the hands, with its information where that was asked for.
    Ready(Box<Opened>, Option<Arrived>),
}

/// What the lane apart gives of a file read: its document, but of the bytes shown none, unless the
/// person asked for it; and whether they are those.
struct Remade {
    same: bool,
    /// They are the bytes shown with this program's own additions behind them.
    own: bool,
    opened: Option<Box<Opened>>,
}

/// A reload that found the file still being written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Waits {
    #[default]
    No,
    /// For the file's rest.
    Rest { by_hand: bool },
    /// The file is at rest: the reload the person asked for is due.
    Due,
}

/// Why a reload began.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Begun {
    ByHand,
    Itself,
    /// This program's own appends made a newer version, the last of them this one.
    Own(VersionTag),
    /// The window goes over to another file with the same document ([`Attending::go_over`]).
    ///
    /// [`Attending::go_over`]: crate::Attending::go_over
    Over(Over),
}

/// Which reading of the file a window goes over to it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Over {
    First,
    /// The first ended with another time: a server may give one to a copy just written.
    Again,
}

/// A reload of a window.
struct Reload {
    /// Its own number among the session's.
    number: u64,
    begun: Begun,
    /// The person asks for it, from its beginning or since.
    by_hand: bool,
    source: Source,
    /// The path whose thread reads it.
    path: PathBuf,
    phase: Phase,
    /// The reading of the file's thread it waits for.
    read: u64,
    /// The version read, once it is.
    version: Option<Look>,
    /// It holds the bytes shown: the document is made anew by it.
    same: bool,
    /// It is the same document written anew by this program.
    kept: bool,
    began: Instant,
}

impl Reload {
    /// Nothing is said of it, and no stop of the person's ends it: he did not ask for it.
    fn quiet(&self) -> bool {
        self.goes_over() || matches!(self.begun, Begun::Own(_)) && !self.by_hand
    }

    fn goes_over(&self) -> bool {
        matches!(self.begun, Begun::Over(_))
    }
}

/// A reload that an opening put off.
#[derive(Default)]
pub(super) struct ReloadWaits {
    waits: Waits,
    over: Option<(PathBuf, Over)>,
}

/// What a window knows of its file.
#[derive(Default)]
struct Known {
    /// The version told that is not the one shown.
    taken: Option<Taken>,
    /// The cross closed the strip on it.
    closed: bool,
    /// The last reload did not bring it.
    failed: Option<Error>,
    /// The person stopped its reload: none starts by itself.
    left: bool,
    /// Since when a reload waits for the hands, and whether the strip tells it.
    held: Option<Instant>,
    late: bool,
    reload: Option<Reload>,
    waits: Waits,
    /// The newest version of our own that was read and is not to be read again: what the file held
    /// was not ours, or did not open.
    judged: Option<VersionTag>,
    /// The newest version of our own whose reading found the file held: it waits for the file's rest.
    put_off: Option<VersionTag>,
    /// The file the window is to go over to from the document it shows.
    over: Option<(PathBuf, Over)>,
}

/// The files of the documents shown.
pub(crate) struct Files {
    known: HashMap<WindowId, Known>,
    hands: HashMap<WindowId, Hands>,
    /// The windows nobody sees: minimized, or covered where the system tells it.
    pub(super) unseen: Vec<WindowId>,
    threads: HashMap<PathBuf, Thread>,
    /// What is due of the files beside the PDFs.
    pub(super) beside: beside::Besides,
    /// The paths told to hold no file.
    gone: Vec<PathBuf>,
    /// How often the threads look; none where no Window asked for looks.
    looks: Option<Periods>,
    /// How the threads touch the disk: another way in tests.
    pub(super) ops: Arc<Ops>,
    /// [`HANDS`], another in tests.
    pub(super) patience: Duration,
    next: u64,
}

impl Default for Files {
    fn default() -> Files {
        Files {
            known: HashMap::new(),
            hands: HashMap::new(),
            unseen: Vec::new(),
            threads: HashMap::new(),
            beside: beside::Besides::default(),
            gone: Vec::new(),
            looks: None,
            ops: Arc::new(Ops::default()),
            patience: HANDS,
            next: 0,
        }
    }
}

impl Files {
    /// Whether a reload reads its file, or the files beside a PDF are due at once: what runs on the
    /// pool's threads the session counts itself.
    pub(super) fn reading(&self) -> bool {
        let reads = |known: &Known| {
            let phase = known.reload.as_ref().map(|reload| &reload.phase);
            matches!(phase, Some(Phase::Reading))
        };
        self.known.values().any(reads) || self.beside.reading()
    }

    /// The number of the reload that runs in `window`.
    pub(super) fn reload_number(&self, window: WindowId) -> Option<u64> {
        let reload = self.known.get(&window)?.reload.as_ref()?;
        Some(reload.number)
    }

    /// `window` comes to show another document, of whose file nothing is told yet.
    pub(super) fn shows_another(&mut self, window: WindowId) {
        self.known.remove(&window);
    }

    /// The window is closed.
    pub(super) fn forget(&mut self, window: WindowId) {
        self.known.remove(&window);
        self.hands.remove(&window);
        self.unseen.retain(|unseen| *unseen != window);
    }
}

impl Known {
    /// The file holds what is shown.
    fn settled(&mut self) {
        self.taken = None;
        self.closed = false;
        self.failed = None;
        self.left = false;
        self.hands_off();
    }

    fn hands_off(&mut self) {
        self.held = None;
        self.late = false;
    }

    /// Whether a reload runs or, asked for by hand, waits for the file. One that waits for the hands
    /// may be let in by hand.
    fn reloads(&self) -> bool {
        let let_in = |reload: &Reload| !reload.by_hand && matches!(reload.phase, Phase::Ready(..));
        let told = |reload: &Reload| !let_in(reload) && !reload.quiet();
        matches!(self.waits, Waits::Rest { by_hand: true } | Waits::Due)
            || self.reload.as_ref().is_some_and(told)
    }

    /// Whether the version told would come by itself where the setting says so.
    fn comes(&self) -> bool {
        let whole = |taken: &Taken| taken.mark != Mark::Unfinished;
        self.taken.as_ref().is_some_and(whole) && self.failed.is_none() && !self.left
    }
}

impl Session {
    /// The threads look at the files of the documents shown from now on, by `periods`; the headless
    /// runner asks for none.
    pub fn watch_files(&mut self, periods: Periods) {
        self.files.looks = Some(periods);
    }

    /// Whether anybody sees `window`: minimized, or covered where the system tells it, it asks for no
    /// look; seen again, for one at once. Its file's thread is told here: no poll is sure to come.
    pub fn set_seen(&mut self, window: WindowId, seen: bool) {
        if let Some(frame) = self.frame_mut(window) {
            frame.seen = seen;
        }
        // Behind another tab nobody sees it.
        for window in self.told_of(window) {
            self.see(window, seen && !self.hidden(window));
        }
    }

    /// A file is seen on the tab Differences too, which looks at none itself.
    pub(super) fn see(&mut self, window: WindowId, seen: bool) {
        if let Some(of) = self.tabs.compared(window) {
            for file in of.files() {
                self.see_file(file, seen || self.seen_now(file));
            }
        } else {
            let of = self.differences_of(window);
            self.see_file(window, seen || of.is_some_and(|of| self.seen_now(of.tab)));
        }
    }

    /// Whether `window` stands in a pane of a window of the system somebody sees.
    pub(super) fn seen_now(&self, window: WindowId) -> bool {
        self.is_seen(window) && self.frame(window).is_none_or(|frame| frame.seen)
    }

    /// Whose file `window` tells of: its own, but on the tab Differences the second file's, or the
    /// first's where only that one has changed.
    fn file_told(&self, window: WindowId) -> WindowId {
        let Some(of) = self.tabs.compared(window) else {
            return window;
        };
        let news = |file| self.file_status(file).is_some() || self.file_strip(file).is_some();
        match news(of.first) && !news(of.second) {
            true => of.first,
            false => of.second,
        }
    }

    fn see_file(&mut self, window: WindowId, seen: bool) {
        self.files.unseen.retain(|unseen| *unseen != window);
        if !seen {
            self.files.unseen.push(window);
        }
        let Some(path) = self.watched_path(window) else {
            return;
        };
        let sees = |of: &WindowId| {
            !self.files.unseen.contains(of) && self.watched_path(*of).as_ref() == Some(&path)
        };
        let any = self.windows.iter().any(sees);
        if let Some(thread) = self.files.threads.get(&path) {
            thread.see(any);
            if seen {
                thread.look();
            }
        }
    }

    /// The file of `window`'s document is looked at now: the window came to the front or is seen
    /// again.
    pub fn look_at_once(&mut self, window: WindowId) {
        if let Some(of) = self.tabs.compared(window) {
            for file in of.files() {
                self.look_at_once(file);
            }
            return;
        }
        let path = self.watched_path(window);
        if let Some(thread) = path.and_then(|path| self.files.threads.get(&path)) {
            thread.look();
        }
    }

    /// What the hands do in `window`: no version comes by itself under them. Whether they went off a
    /// window whose file has changed: a poll is due, for the version may have waited for them.
    pub fn set_hands(&mut self, window: WindowId, hands: Hands) -> bool {
        let before = self.files.hands.insert(window, hands);
        let less = before.is_some_and(|before| before != hands) && hands != Hands::Pressing;
        let known = self.files.known.get(&window);
        let comes = known.is_some_and(|known| known.reload.is_some());
        less && (comes || self.file_status(window).is_some())
    }

    /// The path the file of `window`'s document is watched by: the one it was opened by, for a link
    /// pointed at another file is a change; of one opened by a handle, the disk host's.
    fn watched_path(&self, window: WindowId) -> Option<PathBuf> {
        if self.is_differences(window) {
            return None;
        }
        let id = self.views.get(&window)?.document?;
        match &self.documents.get(&id)?.source {
            Source::Path(path) => Some(path.clone()),
            Source::Handle(handle) => self.disk.path(handle),
        }
    }

    /// Whether `window` shows a document of a file, and none of its reloads runs.
    pub fn can_reload(&self, window: WindowId) -> bool {
        let window = self.file_told(window);
        let known = self.files.known.get(&window);
        self.watched_path(window).is_some()
            && !known.is_some_and(Known::reloads)
            && !self.views.get(&window).is_some_and(View::comes)
    }

    /// The strip over the document of `window`, if one stands there.
    pub fn file_strip(&self, window: WindowId) -> Option<Strip> {
        if self.is_differences(window) {
            return self.file_strip(self.file_told(window));
        }
        let known = self
            .files
            .known
            .get(&window)
            .filter(|known| !known.closed)?;
        // By itself it comes without a word, unless it cannot or waits long.
        let silent = known.comes() && self.reloads_by_itself(window) && !known.late;
        if known.failed.is_none() && (known.taken.is_none() || silent) {
            return None;
        }
        Some(Strip {
            failed: known.failed.clone(),
            reloading: known.reloads(),
        })
    }

    /// Closes the strip of `window` until its file's next change.
    pub fn close_file_strip(&mut self, window: WindowId) {
        let window = self.file_told(window);
        if let Some(known) = self.files.known.get_mut(&window) {
            known.closed = true;
        }
    }

    /// What the status line says of the file of `window`'s document.
    pub fn file_status(&self, window: WindowId) -> Option<FileStatus> {
        if self.is_differences(window) {
            return self.file_status(self.file_told(window));
        }
        let known = self.files.known.get(&window);
        let ready = |reload: &Reload| matches!(reload.phase, Phase::Ready(..));
        let reload = known.and_then(|known| known.reload.as_ref());
        if reload.is_some_and(|reload| !ready(reload) && !reload.quiet()) {
            return Some(FileStatus::Reloading);
        }
        if (self.watched_path(window)).is_some_and(|path| self.files.gone.contains(&path)) {
            return Some(FileStatus::Gone);
        }
        let known = known?;
        if matches!(known.waits, Waits::Rest { by_hand: true }) {
            return Some(FileStatus::Waiting);
        }
        known.taken.as_ref().map(|_| FileStatus::Changed)
    }

    /// Whether a reload of `window` has begun and not ended, its version waiting for the hands too.
    #[cfg(test)]
    pub(super) fn reload_begun(&self, window: WindowId) -> bool {
        (self.files.known.get(&window)).is_some_and(|known| known.reload.is_some())
    }

    /// Whether a changed file is reloaded by itself.
    pub(crate) fn reloads_at_once(&self) -> bool {
        self.file_changed() == crate::session::settings::FileChanged::Reload
    }

    /// Whether a changed file is reloaded by itself in `window`: not over unsaved work.
    pub(super) fn reloads_by_itself(&self, window: WindowId) -> bool {
        self.reloads_at_once() && self.unsaved_work(window).is_empty()
    }

    /// The person switched to reloading at once: what a stopped reload left may come again.
    pub(crate) fn reload_what_stands(&mut self) {
        for known in self.files.known.values_mut() {
            known.left = false;
        }
    }

    /// Reloads the file of `window`'s document as the person asks: what is there now, with no wait for
    /// its rest; or lets the version that waits for the hands in.
    pub fn reload_file(&mut self, window: WindowId, jobs: &Jobs) {
        let window = self.file_told(window);
        if self.watched_path(window).is_none() {
            return;
        }
        let known = self.files.known.entry(window).or_default();
        let reloads = known.reloads();
        match &mut known.reload {
            Some(reload) => reload.by_hand = true,
            None if reloads => {}
            None => self.begin_reload(window, Begun::ByHand, jobs),
        }
        self.beside_anew(window, jobs);
    }

    /// The file at `path` is told to be gone, or there again. Always news.
    pub(super) fn file_gone(&mut self, path: &Path, gone: bool) -> bool {
        tracing::info!(gone, "whether the file is on the disk");
        self.files.gone.retain(|other| other != path);
        if gone {
            self.files.gone.push(path.to_path_buf());
        }
        true
    }

    /// A version at rest is told of the file at `path`: what it is to each window that shows the file.
    /// Whether anything shown changed. Put aside while an append of ours writes the file or a version
    /// of ours waits to be read: the thread looks again.
    pub(super) fn file_taken(&mut self, path: &Path, taken: &Taken) -> bool {
        if self.own_waits(path) {
            for window in self.windows.clone() {
                // The file rests: a version of ours that was held may be read again.
                if self.watched_path(window).as_deref() == Some(path)
                    && let Some(known) = self.files.known.get_mut(&window)
                {
                    known.put_off = None;
                }
            }
            if let Some(thread) = self.files.threads.get(path) {
                thread.disturb();
            }
            return false;
        }
        let mut changed = false;
        for window in self.windows.clone() {
            if self.watched_path(window).as_deref() == Some(path) {
                changed |= self.window_taken(window, taken);
            }
        }
        changed
    }

    fn window_taken(&mut self, window: WindowId, taken: &Taken) -> bool {
        let id = self.views.get(&window).and_then(|view| view.document);
        let Some(open) = id.and_then(|id| self.documents.get_mut(&id)) else {
            return false;
        };
        let (disk, handle) = (&self.disk, &open.handle);
        let alike = |one: &Look, other: &Look| {
            let told = |look: &Look| disk.told(handle, &look.version);
            one == other || one.length == other.length && told(one) == told(other)
        };
        let known_so = alike(&open.version, &taken.look);
        let same = known_so
            || open.version.length == taken.look.length
                && taken.digest == Some(Digest(open.document.file_hash()));
        if same && !known_so {
            open.version.version = disk.named(handle, &open.version.version, &taken.look.version);
        }
        let known = self.files.known.entry(window).or_default();
        let other = |reload: &Reload| {
            (reload.version.as_ref()).is_some_and(|version| !alike(version, &taken.look))
        };
        let outdated = (known.reload.as_ref()).is_some_and(|of| !of.goes_over() && other(of));
        if same {
            // Asked for by hand, it came back to what is shown: there is nothing to bring.
            let waits = std::mem::take(&mut known.waits) != Waits::No;
            let told = known.taken.is_some() || known.failed.is_some() || waits;
            known.settled();
            if outdated {
                self.end_reload(window);
            }
            return told;
        }
        let again = (known.taken.as_ref()).is_some_and(|before| alike(&before.look, &taken.look));
        if !again {
            tracing::info!(
                window = window.0,
                bytes = taken.look.length,
                whole = taken.mark != Mark::Unfinished,
                "the file has changed on disk"
            );
            // The bytes told of already, under another time, bring no closed strip back.
            let bytes = known.taken.as_ref().and_then(|before| before.digest);
            known.closed &= bytes.is_some() && bytes == taken.digest;
            known.failed = None;
            known.left = false;
        }
        known.taken = Some(taken.clone());
        let by_hand = known.waits == Waits::Rest { by_hand: true }
            || outdated && known.reload.as_ref().is_some_and(|reload| reload.by_hand);
        if outdated {
            self.end_reload(window);
        }
        if let Some(known) = self.files.known.get_mut(&window) {
            known.waits = if by_hand { Waits::Due } else { Waits::No };
        }
        true
    }

    /// `window` goes over to the file at `path`, which holds `document` written anew, at the next poll:
    /// nothing where it shows another document by now, or opens one. Whose bytes they are is not asked.
    pub(super) fn go_over(&mut self, window: WindowId, document: DocumentId, path: PathBuf) {
        let view = self.views.get(&window);
        if view.is_none_or(|view| view.document != Some(document) || view.comes()) {
            tracing::info!(window = window.0, "it shows another document, and stays");
            return;
        }
        self.end_reload(window);
        self.files.known.entry(window).or_default().over = Some((path, Over::First));
    }

    /// The files windows go over to.
    pub(super) fn files_over(&self) -> impl Iterator<Item = &PathBuf> {
        self.files.known.values().flat_map(|known| {
            let reload = known.reload.as_ref().filter(|reload| reload.goes_over());
            let over = known.over.as_ref().map(|(path, _)| path);
            over.into_iter().chain(reload.map(|reload| &reload.path))
        })
    }

    /// The newest version this program's own appends made of the one `window` shows, but one that was
    /// judged.
    fn own_newer(&self, window: WindowId) -> Option<VersionTag> {
        let id = self.views.get(&window)?.document?;
        let open = self.documents.get(&id)?;
        let newest = self.disk.grown(&open.handle, &open.version.version).pop()?;
        let known = self.files.known.get(&window);
        let judged = known.and_then(|known| known.judged.as_ref());
        (judged != Some(&newest.version)).then_some(newest.version)
    }

    /// Whether an append of ours writes the file of `window`'s document.
    pub(super) fn own_writes(&self, window: WindowId) -> bool {
        let id = self.views.get(&window).and_then(|view| view.document);
        let open = id.and_then(|id| self.documents.get(&id));
        open.is_some_and(|open| self.disk.appends(Some(&open.handle)))
    }

    /// Whether a reload the person asked for runs in `window`, or waits.
    pub(super) fn reload_comes(&self, window: WindowId) -> bool {
        let known = self.files.known.get(&window);
        known.is_some_and(Known::reloads)
    }

    /// Whether what stands at `path` is, or may be, a version of ours that a window has not taken.
    fn own_waits(&self, path: &Path) -> bool {
        let shows = |window: &&WindowId| self.watched_path(**window).as_deref() == Some(path);
        (self.windows.iter().filter(shows))
            .any(|window| self.own_writes(*window) || self.own_newer(*window).is_some())
    }

    /// The version of ours that `window` is to read now.
    fn own_due(&self, window: WindowId) -> Option<VersionTag> {
        let known = self.files.known.get(&window);
        if known.is_some_and(|known| known.reload.is_some()) || self.own_writes(window) {
            return None;
        }
        let newer = self.own_newer(window)?;
        let put_off = known.and_then(|known| known.put_off.as_ref());
        (put_off != Some(&newer)).then_some(newer)
    }

    /// The version of ours that the reload of `window` began for is not to be read again: the file goes
    /// the ordinary way, by what the looks tell of it.
    fn own_judged(&mut self, window: WindowId) {
        let known = self.files.known.entry(window).or_default();
        let Some(reload) = &known.reload else {
            return;
        };
        if let Begun::Own(version) = &reload.begun {
            known.judged = Some(version.clone());
            if let Some(thread) = self.files.threads.get(&reload.path) {
                thread.disturb();
            }
        }
    }

    /// Ends the reload of `window`, and the wait for one.
    pub(super) fn end_reload(&mut self, window: WindowId) {
        let Some(known) = self.files.known.get_mut(&window) else {
            return;
        };
        known.waits = Waits::No;
        known.over = None;
        known.hands_off();
        let Some(reload) = known.reload.take() else {
            return;
        };
        tracing::info!(window = window.0, "the reload is ended");
        self.stop_jobs(window, Some(Kind::Reload));
        let read = |of: &Reload| of.path == reload.path && of.read == reload.read;
        if let Phase::Reading = reload.phase
            && !(self.files.known.values())
                .filter_map(|known| known.reload.as_ref())
                .any(read)
            && let Some(thread) = self.files.threads.get_mut(&reload.path)
        {
            thread.stop_reading();
        }
        if let Phase::Gathering(opened) | Phase::Ready(opened, _) = &reload.phase {
            opened.hold.end();
        }
        self.drop_and_reclaim(reload.phase, true);
    }

    /// What of a reload of `window` is to come again after an opening that reads nothing of the file: one
    /// asked for by hand, one it goes over to another file by. One by itself comes by the version told.
    pub(super) fn reload_waits(&self, window: WindowId) -> ReloadWaits {
        let Some(known) = self.files.known.get(&window) else {
            return ReloadWaits::default();
        };
        let reload = known.reload.as_ref();
        let over = reload.and_then(|reload| match reload.begun {
            Begun::Over(over) => Some((reload.path.clone(), over)),
            _ => None,
        });
        let by_hand = reload.is_some_and(|reload| reload.by_hand && over.is_none());
        ReloadWaits {
            waits: if by_hand { Waits::Due } else { known.waits },
            over: over.or_else(|| known.over.clone()),
        }
    }

    /// The reload that [`Session::reload_waits`] told is due again.
    pub(super) fn reload_comes_again(&mut self, window: WindowId, waits: ReloadWaits) {
        if let Some(known) = self.files.known.get_mut(&window) {
            (known.waits, known.over) = (waits.waits, waits.over);
        }
    }

    /// Whether a reload of `window` runs that nothing tells of.
    pub(super) fn reloads_quietly(&self, window: WindowId) -> bool {
        let known = self.files.known.get(&window);
        (known.and_then(|known| known.reload.as_ref())).is_some_and(Reload::quiet)
    }

    /// The person stopped what the window does: its reload ends, and none starts by itself until the
    /// file's next change. A version of our own comes all the same, and the file it goes over to.
    pub(super) fn leave_reload(&mut self, window: WindowId) {
        if self.reloads_quietly(window) {
            return;
        }
        self.end_reload(window);
        if let Some(known) = self.files.known.get_mut(&window) {
            known.left = known.taken.is_some();
        }
    }

    /// Takes what the files' threads told, asks them for what is to be looked at now, and moves each
    /// window's reload on; whether anything shown changed.
    pub(super) fn poll_files(&mut self, jobs: &Jobs) -> bool {
        self.sync_threads(jobs);
        self.need_beside(jobs);
        let mut changed = false;
        let paths: Vec<PathBuf> = self.files.threads.keys().cloned().collect();
        for path in paths {
            while let Some(told) = (self.files.threads.get_mut(&path)).and_then(Thread::told) {
                changed |= match told {
                    thread::Told::Taken(taken) => self.file_taken(&path, &taken),
                    thread::Told::Gone(gone) => self.file_gone(&path, gone),
                    thread::Told::Read(read, result) => {
                        self.file_read(&path, read, &result, jobs);
                        true
                    }
                    thread::Told::Beside(read) => self.beside_read(&path, &read),
                };
            }
        }
        // Without looks a thread is there for its readings alone.
        if self.files.looks.is_none() {
            self.files.threads.retain(|_, thread| thread.reads());
        }
        for window in self.windows.clone() {
            changed |= self.move_reload(window, jobs);
        }
        changed
    }

    /// Adds to `asked` what `window`, which shows `open`, asks of the looks at its file.
    pub(super) fn asks(&self, window: WindowId, open: &Open, asked: &mut Asked) {
        let shown = Look {
            length: open.version.length,
            version: self.disk.told(&open.handle, &open.version.version),
        };
        let names = self.disk.names(&open.handle, shown.length);
        if names.first() == Some(&shown.version) {
            asked.own.push((shown.clone(), names));
        }
        asked.shown.push(shown);
        asked.looks = self.files.looks;
        asked.seen |= !self.files.unseen.contains(&window);
        asked.at_once &= self.reloads_by_itself(window);
        asked.beside |= self.reads_beside(&open.document);
    }

    /// The threads there are to be, each with what it is asked now.
    fn sync_threads(&mut self, jobs: &Jobs) {
        let mut wanted: HashMap<PathBuf, Asked> = HashMap::new();
        for window in &self.windows {
            let id = self.views.get(window).and_then(|view| view.document);
            let open = id.and_then(|id| self.documents.get(&id));
            let (Some(path), Some(open)) = (self.watched_path(*window), open) else {
                continue;
            };
            let asked = wanted.entry(path).or_insert_with(|| Asked {
                at_once: true,
                ..Asked::default()
            });
            self.asks(*window, open, asked);
        }
        // The file a window goes over to is read, and not looked at yet.
        for known in self.files.known.values() {
            if let Some(reload) = known.reload.as_ref().filter(|reload| reload.goes_over()) {
                wanted.entry(reload.path.clone()).or_default();
            }
        }
        // A thread goes with its last window, and nobody waits for it.
        self.files
            .threads
            .retain(|path, _| wanted.contains_key(path));
        self.files.gone.retain(|path| wanted.contains_key(path));
        for (path, asked) in wanted {
            let ops = Arc::clone(&self.files.ops);
            match self.files.threads.get_mut(&path) {
                Some(thread) => thread.sync(asked),
                // Without looks one is made as a reload asks for it.
                None if asked.looks.is_none() => {}
                None => {
                    let thread = Thread::start(path.clone(), asked, ops, jobs.waker());
                    self.files.threads.insert(path, thread);
                }
            }
        }
    }

    /// Whether the hands let the reload of `window` go on now; if not, it waits, and is late once it
    /// has waited long.
    fn hands_let(&mut self, window: WindowId, by_hand: bool) -> bool {
        let hands = self.files.hands.get(&window).copied().unwrap_or_default();
        let patience = self.files.patience;
        let known = self.files.known.entry(window).or_default();
        if hands == Hands::Off || by_hand {
            known.held = None;
            return hands != Hands::Pressing;
        }
        let since = *known.held.get_or_insert_with(Instant::now);
        known.late |= since.elapsed() >= patience;
        false
    }

    /// Nothing of `window` waits for the hands now: a wait begun wakes the event loop no more, or it
    /// would do so without end once its time is over. Nothing shown changes.
    fn no_wait_for_hands(&mut self, window: WindowId) -> bool {
        if let Some(known) = self.files.known.get_mut(&window) {
            known.held = None;
        }
        false
    }

    /// When a reload that waits for the hands is late.
    pub(super) fn reload_wakes(&self, now: Instant) -> Option<Instant> {
        let known = self.files.known.values().filter(|known| !known.late);
        let ends = known.filter_map(|known| Some(known.held? + self.files.patience));
        ends.min().map(|at| at.max(now))
    }

    /// Starts the reload of `window` that is due, or installs the one that is ready.
    fn move_reload(&mut self, window: WindowId, jobs: &Jobs) -> bool {
        if self.views.get(&window).is_none_or(View::comes) {
            return false;
        }
        let over = self.files.known.get(&window);
        if let Some((_, over)) = over.and_then(|known| known.over.as_ref()) {
            self.begin_reload(window, Begun::Over(*over), jobs);
            return false;
        }
        if let Some(version) = self.own_due(window) {
            self.begin_reload(window, Begun::Own(version), jobs);
            return false;
        }
        let Some(known) = self.files.known.get(&window) else {
            return false;
        };
        let itself = (known.reload.as_ref()).is_some_and(|reload| {
            let ready = matches!(reload.phase, Phase::Ready(..));
            ready && !reload.by_hand && !reload.kept
        });
        if itself && !self.unsaved_work(window).is_empty() {
            self.reload_ended(window, "the new version is not put in over unsaved work");
            return true;
        }
        if self.goes_over_work(window) {
            self.reload_ended(window, "the person is asked about work begun since");
            let then = Invocation::bare(crate::RELOAD.as_str());
            self.ask_window([WindowRequest::Leave { window, then }]);
            return true;
        }
        let Some(known) = self.files.known.get(&window) else {
            return false;
        };
        let late = known.late;
        let (starts, by_hand) = match &known.reload {
            None if known.waits == Waits::Due => {
                self.begin_reload(window, Begun::ByHand, jobs);
                return true;
            }
            None if known.waits != Waits::No
                || !known.comes()
                || !self.reloads_by_itself(window) =>
            {
                return self.no_wait_for_hands(window);
            }
            None => (true, false),
            Some(Reload {
                phase: Phase::Ready(opened, information),
                same,
                by_hand,
                ..
            }) => {
                if information.is_none() && self.asks_information(window, opened, *same) {
                    self.gather(window, jobs);
                    return true;
                }
                (false, *by_hand)
            }
            Some(_) => return self.no_wait_for_hands(window),
        };
        if !self.hands_let(window, by_hand) {
            return (self.files.known.get(&window)).is_some_and(|known| known.late) != late;
        }
        if starts {
            self.begin_reload(window, Begun::Itself, jobs);
        } else {
            self.install_reload(window);
        }
        true
    }

    /// Whether the reload of `window` the person asked for is ready to take the place of unsaved work
    /// that nothing was asked about: begun while the version was made. The same document made anew
    /// keeps the work.
    fn goes_over_work(&self, window: WindowId) -> bool {
        let known = self.files.known.get(&window);
        let Some(reload) = known.and_then(|known| known.reload.as_ref()) else {
            return false;
        };
        let Phase::Ready(opened, _) = &reload.phase else {
            return false;
        };
        reload.by_hand
            && !reload.kept
            && !self.unsaved_work(window).is_empty()
            && !self.made_anew_alike(window, opened)
    }

    /// Begins a reload of `window`: its file's thread reads, once for all windows that wait for it.
    fn begin_reload(&mut self, window: WindowId, begun: Begun, jobs: &Jobs) {
        let id = self.views.get(&window).and_then(|view| view.document);
        let source = id.and_then(|id| Some(self.documents.get(&id)?.source.clone()));
        let known = self.files.known.get_mut(&window);
        let over = known.and_then(|known| known.over.take());
        let (path, source) = match over {
            Some((path, _)) => (Some(path.clone()), Some(Source::Path(path))),
            None => (self.watched_path(window), source),
        };
        let (Some(path), Some(source)) = (path, source) else {
            return;
        };
        let formats: Vec<_> = self.formats_known().cloned().collect();
        let (disk, ops) = (Arc::clone(&self.disk), Arc::clone(&self.files.ops));
        let of = source.clone();
        let weighs = self.shows(window, false).weighs;
        let read = move |stop: &Stop| ops.read_file(&disk, &formats, of, &weighs, stop);
        let ops = Arc::clone(&self.files.ops);
        let thread = (self.files.threads.entry(path.clone()))
            .or_insert_with(|| Thread::start(path.clone(), Asked::default(), ops, jobs.waker()));
        let read = thread.read(Box::new(read));
        self.files.next += 1;
        let number = self.files.next;
        let known = self.files.known.entry(window).or_default();
        // One asked for by hand that waited goes on by what is read for ours.
        let by_hand = begun == Begun::ByHand || known.waits == Waits::Due;
        known.waits = Waits::No;
        known.held = None;
        tracing::info!(window = window.0, ?begun, "the file is read anew");
        known.reload = Some(Reload {
            number,
            begun,
            by_hand,
            source,
            path,
            phase: Phase::Reading,
            read,
            version: None,
            same: false,
            kept: false,
            began: Instant::now(),
        });
    }

    /// A reading ended: each window that waits for it goes on by itself.
    fn file_read(
        &mut self,
        path: &Path,
        read: u64,
        result: &Result<FileRead, Unread>,
        jobs: &Jobs,
    ) {
        for window in self.windows.clone() {
            let writes = self.own_writes(window);
            let reload = self.files.known.get_mut(&window);
            let Some(reload) = reload.and_then(|known| known.reload.as_mut()) else {
                continue;
            };
            let waits = matches!(reload.phase, Phase::Reading);
            if reload.path != path || reload.read != read || !waits {
                continue;
            }
            let own = match &reload.begun {
                Begun::Own(version) => Some(version.clone()),
                _ => None,
            };
            // What an append of ours is still writing is no version yet.
            let half = Err(Unread::Host(HostError::Changed));
            let over = reload.goes_over();
            let result = if writes && !over { &half } else { result };
            match result {
                Ok(file) => {
                    reload.phase = Phase::Making;
                    self.make_reload(window, file.clone(), jobs);
                }
                Err(error) => {
                    let lacks = OnceLock::new();
                    let sandbox = self.sandbox.as_deref();
                    let refused = unread(error.clone(), &reload.source, sandbox, &lacks);
                    let by_hand = reload.by_hand;
                    if let Some(thread) = self.files.threads.get(path) {
                        thread.disturb();
                    }
                    // With no looks there is nobody to tell of its rest.
                    let looks = self.files.looks.is_some();
                    let held = matches!(error, Unread::Host(HostError::Changed));
                    let first = reload.begun == Begun::Over(Over::First);
                    if held && first {
                        self.reload_ended(window, "the file to go over to is read again");
                        let known = self.files.known.entry(window).or_default();
                        known.over = Some((path.to_path_buf(), Over::Again));
                    } else if held && !by_hand && own.is_some() {
                        self.reload_ended(window, "the file is held, and is read again");
                        self.files.known.entry(window).or_default().put_off = own;
                    } else if looks && held && !over {
                        self.reload_ended(window, "the file is still being written");
                        let known = self.files.known.entry(window).or_default();
                        known.waits = Waits::Rest { by_hand };
                    } else {
                        self.reload_failed(window, &refused);
                    }
                }
            }
        }
    }

    /// Parses and makes the document of the file read, on the lane apart.
    fn make_reload(&mut self, window: WindowId, file: FileRead, jobs: &Jobs) {
        let id = self.views.get(&window).and_then(|view| view.document);
        let Some(open) = id.and_then(|id| self.documents.get(&id)) else {
            return;
        };
        let (of, shown) = (open.version.clone(), Digest(open.document.file_hash()));
        let (disk, doc) = (Arc::clone(&self.disk), open.handle.clone());
        let made = open.document.made().is_some();
        let answer = open.answered();
        let version = Look {
            length: file.info.length,
            version: file.info.version.clone(),
        };
        let known = self.files.known.get_mut(&window);
        let Some(reload) = known.and_then(|known| known.reload.as_mut()) else {
            return;
        };
        reload.version = Some(version);
        // The files a made document links to are not watched: asked for by hand, it is made anew.
        let (number, anew) = (reload.number, made && reload.by_hand);
        let for_own = matches!(reload.begun, Begun::Own(_));
        let over = reload.goes_over();
        let formats: Vec<_> = self.formats_known().cloned().collect();
        let mut settings = self.maker_settings(&formats, answer);
        settings.before = open.reader.clone();
        let reader = open.reader.clone();
        let guard = self.opening_guard();
        let (readers, render) = (Arc::clone(&self.readers), Arc::clone(&self.render));
        let (shows, beside) = (self.shows(window, false), self.looks_beside());
        let (shares, hold) = (self.file_shares.clone(), file.hold.number());
        let handle = jobs.spawn_apart(Job::new(move |stop| {
            let same = file.info.length == of.length && Digest::of(&file.bytes) == shown;
            let ours = |file: &FileRead| {
                let from = (&of.version, of.length, shown);
                disk.own(&doc, from, &file.info.version, &file.bytes)
            };
            let own = over || !same && ours(&file);
            // Read for a version of ours, one of somebody else's waits for its rest and the person.
            // The files beside a document of pages may be others with the opened one as it was.
            let stands = |file: &crate::guest::ReaderFile| {
                let cancel = ifpdf_host::Cancel::new();
                let flag = cancel.clone();
                stop.on_stop(move || flag.cancel());
                ifpdf_view_document::FormatFile::stands(file, &cancel)
            };
            let same_all = same && !anew && reader.as_deref().is_none_or(stands);
            if stop.is_stopped() {
                return Err(JobError::Stopped);
            }
            if !over && (same_all || for_own && !same && !own) {
                let opened = None;
                return Ok(Box::new(Remade { same, own, opened }));
            }
            let by = (&formats[..], &readers, &settings, guard);
            let parsed = parse_file(file, by, shows.clone(), &beside, stop);
            let opened = match making_of(parsed) {
                Ok(making) => make_job(making, shows, render.as_ref(), &beside, stop)?,
                Err(result) => result?,
            };
            let opened = opened.downcast::<Opened>().map_err(|_| {
                JobError::Failed(Error::new("job.panicked").arg("message", "not a document"))
            })?;
            Ok(Box::new(Remade {
                same,
                own,
                opened: Some(opened),
            }))
        }));
        shares.goes_with(hold, handle.stopper());
        self.reload_runs(window, number, handle);
    }

    /// Keeps a job of a reload among those that run.
    fn reload_runs(&mut self, window: WindowId, number: u64, handle: JobHandle) {
        let log = self.job_spawned(Some(window), "reload", Vec::new());
        self.running.push(Running {
            window,
            kind: Kind::Reload,
            generation: number,
            trial: 0,
            handle,
            log,
        });
        self.stages.spawned = true;
    }

    /// Whether the first picture of `opened` depends on its information: a layer not as printed,
    /// another configuration of the layers than the default, or an ink alone that may be gone. Not
    /// for the document made anew, whose layers and inks are the same.
    fn asks_information(&self, window: WindowId, opened: &Opened, same: bool) -> bool {
        let depends = (self.views.get(&window)).is_some_and(|view| {
            let layers = !view.layers.printed() || view.layers.configuration() > 0;
            layers || view.inks.left_alone().is_some()
        });
        depends && !(same && self.made_anew_alike(window, opened))
    }

    /// Gathers the information of the document that is ready, the old one shown meanwhile.
    fn gather(&mut self, window: WindowId, jobs: &Jobs) {
        let known = self.files.known.get_mut(&window);
        let Some(reload) = known.and_then(|known| known.reload.as_mut()) else {
            return;
        };
        let phase = std::mem::replace(&mut reload.phase, Phase::Making);
        let Phase::Ready(opened, _) = phase else {
            reload.phase = phase;
            return;
        };
        let (number, document) = (reload.number, opened.document.clone());
        reload.phase = Phase::Gathering(opened);
        let (render, wake) = (Arc::clone(&self.render), jobs.waker());
        let handle = jobs.spawn(Job::new(move |stop| {
            let gathered = super::gathered(render.as_ref(), &document, None, &wake, stop)?;
            Ok(Box::new(gathered))
        }));
        self.reload_runs(window, number, handle);
    }

    /// Applies the end of a reload's job; whether anything shown changed.
    pub(super) fn apply_reload(
        &mut self,
        window: WindowId,
        number: u64,
        result: JobResult,
    ) -> bool {
        let known = self.files.known.get_mut(&window);
        let reload = known.and_then(|known| known.reload.as_mut());
        let Some(reload) = reload.filter(|reload| reload.number == number) else {
            self.drop_result(result);
            return false;
        };
        let phase = std::mem::replace(&mut reload.phase, Phase::Making);
        if let Phase::Gathering(opened) = phase {
            let output = ifpdf_view_drawing::plates_key(&opened.document);
            let mut profiles = super::object_profiles::Gathered::none(output);
            let state = match result {
                Ok(value) => match value.downcast::<super::GatheredInfo>() {
                    Ok(gathered) => {
                        let (information, read) = *gathered;
                        profiles = read;
                        InfoState::Ready(information)
                    }
                    Err(_) => InfoState::Failed(super::not_the_information()),
                },
                Err(JobError::Stopped) => {
                    self.reload_ended(window, "the reload is stopped");
                    return true;
                }
                Err(error) => InfoState::Failed(super::not_gathered(&error)),
            };
            reload.phase = Phase::Ready(opened, Some(Arrived { state, profiles }));
            return true;
        }
        let remade = match result {
            Ok(value) => value.downcast::<Remade>().map(|remade| *remade).ok(),
            Err(JobError::Stopped) => None,
            Err(error) => {
                self.reload_failed(window, &error);
                return true;
            }
        };
        match remade {
            Some(Remade {
                same,
                own,
                opened: Some(opened),
            }) => {
                reload.same = same;
                reload.kept = own;
                reload.phase = Phase::Ready(opened, None);
            }
            Some(Remade { same: false, .. }) => {
                let by_hand = reload.by_hand;
                self.own_judged(window);
                self.reload_ended(window, "the file holds a version of somebody else's");
                if by_hand {
                    self.files.known.entry(window).or_default().waits = Waits::Due;
                }
            }
            Some(_) => {
                let version = reload.version.take();
                self.own_judged(window);
                self.reload_ended(window, "the file holds the bytes shown");
                let id = self.views.get(&window).and_then(|view| view.document);
                let open = id.and_then(|id| self.documents.get_mut(&id));
                if let Some((open, version)) = open.zip(version) {
                    let named =
                        (self.disk).named(&open.handle, &open.version.version, &version.version);
                    open.version = Look {
                        length: version.length,
                        version: named,
                    };
                }
                self.files.known.entry(window).or_default().settled();
            }
            None => self.reload_ended(window, "the reload is stopped"),
        }
        true
    }

    /// The reload of `window` is over, by `how` it went.
    fn reload_ended(&mut self, window: WindowId, how: &'static str) {
        let known = self.files.known.entry(window).or_default();
        if let Some(reload) = known.reload.take() {
            let ms = reload.began.elapsed().as_millis();
            tracing::info!(window = window.0, ms, "{how}");
        }
    }

    /// The new version did not come: the old document stays, and the strip says why.
    fn reload_failed(&mut self, window: WindowId, error: &JobError) {
        if !matches!(error, JobError::Stopped) {
            self.own_judged(window);
        }
        let known = self.files.known.entry(window).or_default();
        if known.reload.as_ref().is_some_and(Reload::goes_over) {
            self.reload_ended(window, "the window does not go over");
            self.over_failed(window, error.to_error());
            return;
        }
        let version = (known.reload.as_mut()).and_then(|reload| reload.version.take());
        if !matches!(error, JobError::Stopped) {
            known.failed = Some(error.to_error());
            known.closed = false;
            // Read before the looks told of it, it is the version that failed all the same.
            if let Some(look) = version
                && known.taken.as_ref().is_none_or(|taken| taken.look != look)
            {
                known.taken = Some(Taken {
                    look,
                    mark: Mark::Other,
                    digest: None,
                });
            }
        }
        self.reload_ended(window, "the new version cannot be opened");
    }

    /// Shows the version that is ready in place of the old one. The number of the window's opening
    /// is raised, and what waits by the old one goes on by the new: the files that wait for the
    /// window's document, who watches the opening, and the spot a reopened window goes to.
    fn install_reload(&mut self, window: WindowId) {
        let known = self.files.known.get_mut(&window);
        let Some(reload) = known.and_then(|known| known.reload.take()) else {
            return;
        };
        let over = reload.goes_over().then(|| reload.path.clone());
        let Phase::Ready(opened, information) = reload.phase else {
            return;
        };
        if over.is_some() {
            // What was known is of the other file.
            self.files.known.remove(&window);
        }
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        let from = view.opening_generation;
        view.opening_generation += 1;
        let to = view.opening_generation;
        self.reopening_mut().follow(window, from, to);
        self.files_follow(window, from, to);
        self.told_by.remove(&window);
        self.timing_opening(window);
        let way = match reload.kept {
            true => Way::Kept(information),
            false => Way::Version(information),
        };
        self.install(window, *opened, reload.source, way);
        self.differences_go_over(window, false);
        self.opened_recent(over.as_deref());
        let ms = reload.began.elapsed().as_millis();
        tracing::info!(window = window.0, ms, "the new version is shown");
    }

    /// What of `window`'s view holds in `new`, another version of its file, by its `information`
    /// where that was gathered, the layers by their objects where it adds to the one shown (`own`);
    /// none of a window with no view.
    pub(super) fn crossing(
        &self,
        window: WindowId,
        new: &Document,
        information: Option<&InfoState>,
        own: bool,
    ) -> Option<Crossing> {
        let view = self.views.get(&window)?;
        let gathered = match information {
            Some(InfoState::Ready(information)) => Some(information),
            _ => None,
        };
        let all = self.start.process;
        let there = |ink: &str| {
            // A reader told of its inks with the document.
            if let (None, Some(file)) = (gathered, new.format()) {
                let process = all && ifpdf_view_document::PROCESS.contains(&ink);
                return process || file.inks().iter().any(|one| one.name == ink);
            }
            gathered.is_some_and(|information| {
                let mut inks = information.document_inks.iter();
                inks.any(|one| {
                    one.name == ink && (one.declared || (all && one.kind == InkKind::Process))
                })
            })
        };
        let before = self.ready_info(window);
        let (before, new_info) = (before.as_deref(), gathered.map(|new| &**new));
        let pages = new.page_count();
        Some(Crossing {
            page: view.page.min(pages).max(1),
            pages,
            layers: match own {
                true => view.layers.carried(before, new_info),
                false => view.layers.crossed(before, new_info),
            },
            inks_shown: view.inks.left_alone().is_some_and(|ink| !there(ink)),
        })
    }

    /// Lays out the page of a version just installed where the old one stood: by the place kept, or,
    /// where the page has another size, by the page point `spot` had in the middle of the area,
    /// within the limits of the new one; of a page a reader describes, its anchor stays where it was,
    /// `held`, at the same scale, Fit's too where the size is another.
    pub(super) fn stay(
        &mut self,
        window: WindowId,
        spot: Option<Spot>,
        held: Option<crate::view::HeldAnchor>,
    ) {
        if let (Some(held), Some(view)) = (&held, self.views.get_mut(&window))
            && view.zoom == crate::Zoom::Fit
            && view.size != Some(held.size)
        {
            view.zoom = crate::Zoom::Scale(held.scale);
        }
        if self.views.get(&window).is_some_and(View::repeats) {
            self.treat(window);
        }
        self.with_view(window, |view| {
            view.relayout(Keep::Place);
            let anchor = view.anchor().and_then(|anchor| view.area_point(anchor));
            if let Some((held, at)) = held.zip(anchor) {
                view.pan(held.at[0] - at[0], held.at[1] - at[1]);
            } else if let Some(at) = spot.and_then(|spot| view.spot_at(&spot)) {
                let middle = view.center();
                view.pan(middle[0] - at[0], middle[1] - at[1]);
            }
        });
    }
}
