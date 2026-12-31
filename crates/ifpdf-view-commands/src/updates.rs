//! The updates in the session: the check, the
//! download with its waits, and the commands `app.update.*`.
//!
//!
//!
//! The jobs run on a pool of their own: in the session's a download would hold a drawing worker
//! for minutes. It has two workers, so that a job left in a name lookup, which no stop
//! interrupts, does not hold the next one. A wait between two tries is a due time of the session,
//! not a sleep in a job.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ifpdf_view_updates::https::Blocked;
use ifpdf_view_updates::order::{self, Build, Kept, LastCheck, Outcome, Standing};
use ifpdf_view_updates::replace::{
    self, Failed, Mark, OldVersion, Own, Pressed, Reason, Way, look::Rest,
};
use ifpdf_view_updates::running::Running;
use ifpdf_view_updates::signed::{self, Signed};
use ifpdf_view_updates::{Asked, Download, Error as Fault, Newest, Source, Stop, System, fetch};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::extension::{Content, Extension, Registrar, SettingNote, Text};
use crate::jobs::{Job, JobError, JobHandle, Jobs};
use crate::registry::{Command, CommandId, MenuId, MenuPlace, NoOutput, NoSettings, Spec};
use crate::reopen::{Reopen, WRITING};
use crate::session::{AppWindow, RunContext, Session, WindowRequest};
use crate::texts::TextKey;
use crate::{DocumentId, Error, Invocation};

/// `app.update.check`: shows the window of the updates, and checks anew unless something runs.
pub const UPDATE_CHECK: CommandId = CommandId::new("app.update.check");
/// `app.update.download`: begins the download, goes on with it, or tries again at once.
pub const UPDATE_DOWNLOAD: CommandId = CommandId::new("app.update.download");
/// `app.update.pause`: stops the download and keeps its part.
pub const UPDATE_PAUSE: CommandId = CommandId::new("app.update.pause");
/// `app.update.cancel`: stops the check, or ends the download and deletes its part.
pub const UPDATE_CANCEL: CommandId = CommandId::new("app.update.cancel");
/// `app.update.install`: checks the package once more, hands it to the system and ends the
/// program, the same files opened again at its next start.
pub const UPDATE_INSTALL: CommandId = CommandId::new("app.update.install");
/// Chooses whether the program checks by itself.
pub const UPDATE_CHECKS: CommandId = CommandId::new("app.update.checks");

/// The least time between two checks the program makes by itself: a day.
const DAY: u64 = 24 * 60 * 60;
/// How long the source's line is waited for at the press of the installation.
const LINE: Duration = Duration::from_secs(10);

/// What the system did with the package of an update, or with another file of the program's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Handed {
    Opened,
    /// The person said no to the system's own question.
    Canceled,
    /// The system opened it in no program: none here opens such a file, or the person
    /// canceled its choice (`platform::package`).
    NoProgram,
    /// The system's own words.
    Refused(String),
}

/// Opens the checked package at the path with the system, the file held open as it was checked;
/// called on a job's thread, which it may keep until the person has answered.
pub type Opener = Arc<dyn Fn(&Path, File) -> Handed + Send + Sync>;

/// How the program replaces itself, asked on a job's thread. A program's own is [`Itself`].
pub trait Replaces: Send + Sync {
    /// The way of this copy to the version `of`.
    fn way(&self, own: &Own<'_>, of: &Signed) -> Way;
    /// Makes everything ready but the program's end.
    fn prepare(
        &self,
        own: &Own<'_>,
        of: &Signed,
        uninstall: Option<replace::Uninstall>,
        stop: &Stop,
    ) -> Result<Box<dyn Prepared>, Fault>;
}

/// An installation that waits for the program's end; dropped, it is given up.
pub trait Prepared: Send {
    /// From here on the end of this process, whatever ends it, begins the exchange.
    fn go(self: Box<Self>) -> Result<(), Fault>;
}

/// The installation of `ifpdf_view_updates::replace` in this system's way.
pub struct Itself(pub Arc<dyn replace::Os>);

impl Replaces for Itself {
    fn way(&self, own: &Own<'_>, of: &Signed) -> Way {
        replace::way(own, of, &*self.0)
    }

    fn prepare(
        &self,
        own: &Own<'_>,
        of: &Signed,
        uninstall: Option<replace::Uninstall>,
        stop: &Stop,
    ) -> Result<Box<dyn Prepared>, Fault> {
        let limits = replace::Limits::default();
        Ok(Box::new(replace::prepare(
            own, of, uninstall, &limits, stop,
        )?))
    }
}

/// How the system installs an update when the program asks it to: the portal of a Flatpak's
/// desktop, called on a job's thread.
pub trait Portal: Send + Sync {
    /// The commit of this copy, and the one the next start runs.
    fn installed(&self) -> Result<Commits, Refusal>;
    /// Asks for the update and waits for its end, whatever the system asks the person meanwhile;
    /// `part`, 0 to 1, is how much is done. Its end is no proof that this program is another now.
    fn update(&self, stop: &Stop, part: &mut dyn FnMut(f64)) -> Result<(), Refusal>;
    /// Starts the version that is installed.
    fn start(&self) -> Result<(), Refusal>;
}

/// The two commits [`Portal::installed`] tells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commits {
    pub running: String,
    pub installed: String,
}

/// What the program's own desktop gives it for its updates.
#[derive(Clone)]
pub struct Desktop {
    pub portal: Arc<dyn Portal>,
    /// The id the system knows the program by.
    pub id: String,
}

/// Why the system does not install.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The program's window was not in front, so nobody was asked.
    NotInFront,
    /// The question of an earlier press still stands.
    Asked,
    /// The person said no, now or once.
    Denied,
    /// The new version needs permissions the installed one does not have.
    Permissions,
    /// No portal here, or one that installs nothing.
    Absent,
    /// The system's own words.
    Words(String),
    Stopped,
}

/// What an answer of the portal means: its `status`, the name and the words of its error, and
/// whether the count of operations came with it. None while it works. The names and the count are
/// of https://raw.githubusercontent.com/flatpak/flatpak/1.16.6/portal/flatpak-portal.c: a refusal
/// after the operations are counted carries the count, one before that leaves it out, and that
/// alone tells a person's no from the system's.
pub fn answer(
    status: u32,
    (name, words): (&str, &str),
    counted: bool,
) -> Option<Result<(), Refusal>> {
    const NAMES: &str = "org.freedesktop.DBus.Error.";
    match status {
        0 => return None,
        1 | 2 => return Some(Ok(())),
        _ => {}
    }
    Some(Err(match name.strip_prefix(NAMES) {
        // A literal of GNOME, not translated, with the name of the error before it.
        //
        Some("AccessDenied") if !counted && words.contains("Only the focused app") => {
            Refusal::NotInFront
        }
        Some("AccessDenied") if !counted => Refusal::Denied,
        Some("LimitsExceeded") => Refusal::Asked,
        Some("NotSupported") if counted => Refusal::Permissions,
        Some("NotSupported") => Refusal::Absent,
        _ => Refusal::Words(match words {
            "" => name.to_string(),
            words => words.to_string(),
        }),
    }))
}

impl Prepared for Pressed {
    fn go(self: Box<Self>) -> Result<(), Fault> {
        // The end of the pipe is the end of this process: nothing here may close it before.
        (*self).go().map(std::mem::forget)
    }
}

/// The waits before the next try of a download whose connection broke.
const WAITS: [Duration; 5] = [
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
    Duration::from_secs(16),
    Duration::from_secs(30),
];

/// The pause between two looks for the mark of the new version.
const MARK_PAUSE: Duration = Duration::from_millis(20);

/// The months by their words in the texts (`about-time`, `update-day`).
pub const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// Whether the program looks for updates by itself: the arrangement's `checks`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Checks {
    /// Not answered yet: nothing by itself.
    Ask,
    /// Once a day; a new version is downloaded too.
    Auto,
    /// Only when the person asks.
    #[default]
    Manual,
}

impl Checks {
    /// The stored word; another one is [`Checks::Ask`].
    pub(crate) fn of(word: &str) -> Checks {
        let known = [Checks::Auto, Checks::Manual];
        let known = known.into_iter().find(|checks| checks.name() == word);
        known.unwrap_or(Checks::Ask)
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Checks::Ask => "ask",
            Checks::Auto => "auto",
            Checks::Manual => "manual",
        }
    }
}

/// The program and where its updates come from, given by the application at its start.
#[derive(Clone)]
pub struct Setup {
    pub source: Arc<dyn Source>,
    /// Small letters, digits and hyphens alone.
    pub channel: &'static str,
    pub keys: &'static [[u8; 32]],
    /// The program's name, as its texts tell it.
    pub name: String,
    /// The program's id, which the signed text must name.
    pub product: String,
    pub version: String,
    /// The count of commits; 0 for a development build.
    pub number: u32,
    /// The package this copy came in; none: any other way.
    pub system: Option<System>,
    /// The running system's version, numbers with dots; none where it is not known.
    pub system_version: Option<String>,
    /// A time, in seconds since 1970, on the clock of the person's place: `2026-12-22T10:42`.
    pub clock: fn(u64) -> Option<String>,
    /// The folder of [`order::FILE`]; none: nothing is kept.
    pub state: Option<PathBuf>,
    /// The folder the updates folder stands in; none: nothing can be downloaded.
    pub cache: Option<PathBuf>,
    pub opener: Opener,
    /// The program's running file; none: it is not known, and the person installs by hand.
    pub file: Option<PathBuf>,
    pub replaces: Arc<dyn Replaces>,
    /// For a Flatpak with a repository of its own; none: any other copy.
    pub portal: Option<Desktop>,
}

/// What a download broke off by that may pass by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrokenBy {
    /// No answer, or a break.
    Connection,
    /// The source answered that it cannot serve now.
    Server,
    /// The network's proxy answered that it cannot make the connection now.
    Proxy,
}

/// Where the updates stand: one state, whatever window shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdateState {
    /// Nothing was asked yet.
    #[default]
    Idle,
    /// Whether to check by itself: asked once.
    Question,
    Checking,
    Current,
    /// No update for this kind of copy.
    Unfit,
    /// The new build needs a newer system.
    Needs,
    Available,
    /// The source's line to the new build could not be read (`update.line`).
    Unread,
    /// The source wants something of the person first: its own words.
    Asks {
        text: String,
        command: Option<String>,
        step: UpdateStep,
    },
    Downloading,
    Paused,
    /// The download broke off by `by`; the next try begins by itself at `at`.
    Broken {
        at: Instant,
        by: BrokenBy,
    },
    /// Another copy of the program is at this update (`update.busy`).
    Busy,
    /// The system downloads and installs the new version.
    Installing,
    /// The system has installed it: the next start runs it.
    Installed,
    /// It was started, and its mark is waited for.
    Starting,
    /// The checked package lies ready. `why`: the reason a later check failed for.
    Downloaded {
        why: Option<Error>,
        way: Way,
    },
    /// The package is checked once more, then the new version is made ready or the package opened.
    Opening,
    /// Work a person started still runs: `work` is its text. `only_close`: the press was the one
    /// that opens nothing.
    Working {
        work: &'static str,
        only_close: bool,
    },
    /// Another copy of the program is open.
    Copies,
    /// Nothing here opens the package.
    NoOpener,
    Failed {
        step: UpdateStep,
        why: Error,
    },
}

/// A step of the way, by the method of the source it asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateStep {
    Check,
    /// The source's line before the installation.
    Line,
    Download,
    /// The opening of the package.
    Open,
    /// The program's own installation.
    Install,
}

/// A download shared with its jobs. Whoever gives it up keeps it by a weak mark: a job left
/// behind may hold it, and with it the folder's lock, a while longer, and a new press goes on
/// with that very one instead of being told that the folder is taken.
#[derive(Default)]
struct Slot {
    held: Option<Arc<Download>>,
    former: Weak<Download>,
}

impl Slot {
    fn take(&mut self, cache: &std::path::Path, of: &Signed) -> Result<Arc<Download>, Fault> {
        let known = self.held.take().or_else(|| self.former.upgrade());
        let download = match known {
            Some(download) if download.is_of(of) => download,
            Some(download) => Arc::new(download.next(of)),
            None => Arc::new(Download::begin(cache, of)?),
        };
        self.held = Some(download.clone());
        Ok(download)
    }

    fn give_up(&mut self) -> Option<Arc<Download>> {
        let held = self.held.take()?;
        self.former = Arc::downgrade(&held);
        Some(held)
    }
}

/// What a job brought.
enum End {
    /// With what is kept of the channel after it.
    Check(Box<Checked>, Kept),
    Line(Result<Option<String>, Fault>),
    /// Whether the try brought at least one byte stands beside it.
    File(Result<(PathBuf, Way), Fault>, bool),
    /// The line at the press of the installation and, when it is the one shown, the package held
    /// open: none when it is not whole any more, the system's words when it is not read.
    Held(Result<Option<String>, Fault>, Result<Option<Whole>, String>),
    Handed(Handed),
    /// What a press of Update came to.
    System(BySystem),
    /// The installed version was started, and has answered.
    Started(Result<(), Fault>),
}

/// The end of a press of Update.
enum BySystem {
    /// Another line than the one shown, or none.
    Line(Result<Option<String>, Fault>),
    /// The folder's lock is not to be had.
    Folder(Fault),
    /// The signed version is installed.
    Installed(Arc<Signed>),
    /// The running one still is, and the system has nothing newer.
    Nothing,
    /// One that no signed text names.
    Another,
    Refused(Refusal),
}

/// The package, whole at the press and held open.
enum Whole {
    /// For the system.
    Open(File),
    /// The new version stands ready.
    Ready(Box<dyn Prepared>, File),
    /// The program's own way is closed meanwhile.
    ByHand(Way),
    NotReady(Fault),
}

enum Checked {
    Unfit,
    Current(Signed),
    Needs(Signed),
    /// With the source's line, and whether the system installs it.
    Offered(Signed, Result<Option<String>, Fault>, bool),
    Failed(Fault),
}

/// A checked package on the disk.
struct Ready {
    offer: Arc<Signed>,
    package: PathBuf,
    /// Found once the package was whole.
    way: Way,
}

/// The program as the source is told of it.
#[derive(Clone)]
struct Who {
    setup: Setup,
    system: System,
    language: String,
}

impl Who {
    fn asked(&self) -> Asked<'_> {
        Asked {
            product: &self.setup.product,
            channel: self.setup.channel,
            system: self.system,
            version: &self.setup.version,
            number: self.setup.number,
            language: &self.language,
        }
    }

    /// The program as its installation knows it.
    fn own(&self) -> Option<Own<'_>> {
        Some(Own {
            asked: self.asked(),
            keys: self.setup.keys,
            file: self.setup.file.as_deref()?,
            state: self.setup.state.as_deref()?,
            cache: self.setup.cache.as_deref()?,
        })
    }

    fn way(&self, of: &Signed) -> Way {
        let way = |own: Own<'_>| self.setup.replaces.way(&own, of);
        match self.own().map_or(Way::ByHand(None), way) {
            Way::Portal if self.setup.portal.is_none() => Way::ByHand(None),
            way => way,
        }
    }

    /// The press of Update: what is installed is looked at first, for another copy may have
    /// brought the new version already, and again after every end of the update, for that tells
    /// only that the whole of it ended.
    fn install(
        &self,
        offer: &Arc<Signed>,
        now: u64,
        stop: &Stop,
        part: &mut dyn FnMut(f64),
    ) -> BySystem {
        let Some(Desktop { portal, .. }) = &self.setup.portal else {
            return BySystem::Refused(Refusal::Absent);
        };
        let is = |commits: &Commits, of: &Signed| of.ostree.as_ref() == Some(&commits.installed);
        let before = match portal.installed() {
            Ok(commits) if is(&commits, offer) => return BySystem::Installed(offer.clone()),
            Ok(commits) => commits.installed,
            Err(refusal) => return BySystem::Refused(refusal),
        };
        let ended = portal.update(stop, part);
        tracing::info!(?ended, "the system's update ended");
        if let Some(folder) = &self.setup.state
            && matches!(ended, Ok(()) | Err(Refusal::Denied))
        {
            order::answered(folder);
        }
        let after = portal.installed();
        if let Ok(commits) = &after {
            if is(commits, offer) {
                return BySystem::Installed(offer.clone());
            }
            // A newer release may have come between.
            if commits.installed != commits.running
                && let Ok(Some((newer, Standing::Newer))) = self.newest(now, stop)
                && is(commits, &newer)
            {
                return BySystem::Installed(Arc::new(newer));
            }
            // A version between the two may have been there before the press: it says nothing of
            // this one.
            if commits.installed != before {
                return BySystem::Another;
            }
        }
        match (after, ended) {
            (_, Err(refusal)) | (Err(refusal), Ok(())) => BySystem::Refused(refusal),
            (Ok(_), Ok(())) => BySystem::Nothing,
        }
    }

    /// Starts the version `of` that is installed, and waits for its mark; no mark is left.
    fn start_again(&self, of: &Signed, stop: &Stop) -> Result<(), Fault> {
        let (Some(Desktop { portal, .. }), Some(state)) = (&self.setup.portal, &self.setup.state)
        else {
            return Err(Fault::Start("no folder for its mark".to_string()));
        };
        let start = || {
            let mark = Mark::want(state, of).map_err(|error| Fault::Folder(error.to_string()))?;
            let words = |refusal: Refusal| Fault::Start(format!("{refusal:?}"));
            portal.start().map_err(words)?;
            let until = Instant::now() + replace::Limits::default().mark;
            while !mark.is_answered(state) {
                if stop.is_stopped() {
                    return Err(Fault::Stopped);
                }
                if Instant::now() >= until {
                    return Err(Fault::Start("it gave no mark".to_string()));
                }
                std::thread::sleep(MARK_PAUSE);
            }
            Ok(())
        };
        let started = start();
        Mark::forget(state);
        started
    }

    /// The new version `offer` made ready beside this one.
    fn prepare(&self, offer: &Signed, held: File, stop: &Stop) -> Whole {
        let (Some(own), way) = (self.own(), self.way(offer)) else {
            return Whole::ByHand(Way::ByHand(None));
        };
        let Way::Itself(uninstall) = way else {
            return Whole::ByHand(way);
        };
        match self.setup.replaces.prepare(&own, offer, uninstall, stop) {
            Ok(prepared) => Whole::Ready(prepared, held),
            Err(fault) => Whole::NotReady(fault),
        }
    }

    /// The newest build of the source and its place in the order; none for this kind of copy.
    fn newest(&self, now: u64, stop: &Stop) -> Result<Option<(Signed, Standing)>, Fault> {
        let newest = self.setup.source.newest(&self.asked(), stop)?;
        // A check that was given up raises no mark.
        if stop.is_stopped() {
            return Err(Fault::Stopped);
        }
        let Some(Newest { text, row }) = newest else {
            return Ok(None);
        };
        let offer = signed::read(&text, self.setup.keys, &self.asked())?;
        let state = self.setup.state.as_deref();
        let seen = state.and_then(|folder| order::see(folder, &offer, row, now));
        let running = Build::new(&self.setup.version, self.setup.number)
            .ok_or_else(|| Fault::Answer("this program has no version".to_string()))?;
        let standing = order::standing(&running, seen.as_ref(), offer.build())?;
        Ok(Some((offer, standing)))
    }

    /// The newest build of the source, its place in the order, its line and its way.
    fn check(&self, now: u64, stop: &Stop) -> Checked {
        let (offer, standing) = match self.newest(now, stop) {
            Ok(Some(read)) => read,
            Ok(None) => return Checked::Unfit,
            Err(fault) => return Checked::Failed(fault),
        };
        if standing != Standing::Newer {
            return Checked::Current(offer);
        }
        let ours = self.setup.system_version.as_deref();
        let old = |ours: &str| {
            offer
                .needs
                .as_deref()
                .is_some_and(|least| below(ours, least))
        };
        if ours.is_some_and(old) {
            return Checked::Needs(offer);
        }
        let line = self.line(&offer, stop);
        let portal = self.setup.portal.is_some() && self.way(&offer) == Way::Portal;
        Checked::Offered(offer, line, portal)
    }

    fn line(&self, offer: &Signed, stop: &Stop) -> Result<Option<String>, Fault> {
        Ok(self.setup.source.before(&self.asked(), offer, stop)?)
    }
}

/// Whether the version `ours` of a system is below `least`: numbers with dots, a missing one 0.
fn below(ours: &str, least: &str) -> bool {
    let numbers = |text: &str| {
        let mut numbers: Vec<u32> = text.split('.').map(|n| n.parse().unwrap_or(0)).collect();
        while numbers.last() == Some(&0) {
            numbers.pop();
        }
        numbers
    };
    numbers(ours) < numbers(least)
}

/// "MB" as 10^6 bytes, never less than the file has.
pub fn megabytes(bytes: u64) -> u64 {
    bytes.div_ceil(1_000_000)
}

/// The error a person reads of `fault`.
fn told(fault: &Fault) -> Error {
    tracing::warn!(%fault, "an update stopped");
    let error = Error::new(fault.code().unwrap_or("update.answer"));
    match fault {
        Fault::Space(size) => error.arg("size", megabytes(*size)),
        Fault::Exchange(words) | Fault::Refused(words) => error.arg("words", words),
        _ => error,
    }
}

/// The error a person reads of the installation kept as `failed`.
fn kept_error(failed: &Failed) -> Error {
    const CODES: [&str; 9] = [
        "update.package",
        "update.exchange",
        "update.installed",
        "update.start",
        "update.refused",
        "update.still-open",
        "update.space",
        "update.folder",
        "update.changed",
    ];
    let code = CODES.into_iter().find(|code| *code == failed.code);
    let error = Error::new(code.unwrap_or("update.interrupted"));
    let error = match failed.size {
        Some(size) => error.arg("size", megabytes(size)),
        None => error,
    };
    match &failed.words {
        Some(words) => error.arg("words", words),
        None => error,
    }
}

/// What this start owes to the installation that brought it.
#[derive(Default)]
struct Start {
    wanted: Option<Mark>,
    rest: Option<Rest>,
    /// Its first frame is drawn, and its files were asked for.
    drawn: bool,
    asked: bool,
}

/// The updates in the session; without a source nothing of it moves.
#[derive(Default)]
pub(crate) struct Updates {
    setup: Option<Setup>,
    pool: Option<Jobs>,
    state: UpdateState,
    offer: Option<Arc<Signed>>,
    /// The source's line to the offer, and the language it was read in.
    line: Option<String>,
    language: String,
    ready: Option<Ready>,
    /// The system installs the offer when asked.
    portal: bool,
    /// The build that is installed by hand all the same, and why.
    by_hand: Option<(Build, Option<Reason>)>,
    /// What the last press of Update came to, by the id of its text: it is to be pressed again.
    hint: Option<&'static str>,
    /// What the source asked of the person at the last check: its words and the id of its command.
    asked: Option<(String, Option<String>)>,
    /// The build the system has installed while this one runs.
    installed: Option<Build>,
    job: Option<JobHandle>,
    slot: Arc<Mutex<Slot>>,
    /// The bytes the disk holds of the package, told by the running try; while the system
    /// installs, its part of the work as the same part of the package.
    held: Arc<AtomicU64>,
    /// The last of them a poll has seen, in hundredths of the package.
    shown: u64,
    /// How many waits this row of broken tries has used.
    waits: usize,
    last: Option<LastCheck>,
    /// Its time as the person's clock has it, read once it is shown.
    last_at: OnceLock<Option<String>>,
    /// This copy's hold of `running.lock`.
    running: Running,
    /// Until when the source's line is waited for at the press, and whether it came.
    line_until: Option<(Instant, Arc<AtomicBool>)>,
    /// The checked package, to be handed over once the windows are written down.
    checked: Option<File>,
    /// The new version made ready, and the package held meanwhile.
    prepared: Option<(Box<dyn Prepared>, File)>,
    /// The work the person let end with the program at the press.
    stops: Option<&'static str>,
    /// The draft's `changes` at the last press that had the list of what is lost before it, where
    /// the list had a line on the report ([`Session::report_named`]).
    named: Option<u64>,
    /// The documents with unsaved work at that press.
    unsaved: Vec<DocumentId>,
    /// The last installation that failed.
    failed: Option<Failed>,
    /// The person has not seen it.
    tells: bool,
    /// They pressed Try Again in its window: the program tries by itself once more.
    again: bool,
    at_start: Start,
    /// The package is handed over: the program ends.
    over: bool,
    /// A start of the program was noted before this one ([`order::started`]).
    second: bool,
    /// It checks by itself, and when it last began a check of any kind.
    auto: bool,
    begun: Option<u64>,
    /// The running check or download, a broken one too, is its own: nobody has pressed for it.
    own: bool,
    /// How far the clock of a test runs ahead.
    ahead: Duration,
}

impl Updates {
    fn now(&self) -> Instant {
        Instant::now() + self.ahead
    }

    /// Seconds since 1970.
    fn time(&self) -> u64 {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        now.map_or(0, |now| (now + self.ahead).as_secs())
    }

    fn slot(&self) -> std::sync::MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// When the next try begins by itself.
    pub(crate) fn wake(&self) -> Option<Instant> {
        match self.state {
            UpdateState::Broken { at, .. } => at.checked_sub(self.ahead),
            UpdateState::Opening | UpdateState::Installing => {
                (self.line_waited()?).checked_sub(self.ahead)
            }
            _ => Some(Instant::now() + Duration::from_secs(self.due()?)),
        }
    }

    /// In how many seconds the program's own check is due; none while it makes none or while
    /// something runs or waits for the person. A check in the future is none: the clock was set
    /// back.
    fn due(&self) -> Option<u64> {
        let rests = matches!(
            self.state,
            UpdateState::Idle
                | UpdateState::Current
                | UpdateState::Unfit
                | UpdateState::Needs
                | UpdateState::Available
                | UpdateState::Unread
                | UpdateState::Asks { .. }
                | UpdateState::Busy
                | UpdateState::Installed
                | UpdateState::Downloaded { .. }
                | UpdateState::Copies
                | UpdateState::NoOpener
                | UpdateState::Failed { .. }
        );
        if !self.auto || !rests || self.tells || self.who().is_none() {
            return None;
        }
        let now = self.time();
        let last = [self.last.as_ref().map(|last| last.at), self.begun];
        let last = last.into_iter().flatten().filter(|at| *at <= now).max();
        Some(last.map_or(0, |last| (last + DAY).saturating_sub(now)))
    }

    /// Begins the check that is due, unless another copy of the program has made it.
    fn check_due(&mut self, jobs: &Jobs) -> bool {
        if self.due() != Some(0) {
            return false;
        }
        let setup = self.setup.as_ref();
        if let Some((folder, setup)) = setup.and_then(|s| Some((s.state.as_ref()?, s))) {
            self.last = order::kept(folder, setup.channel, self.time()).last;
            self.last_at = OnceLock::new();
            if self.due() != Some(0) {
                return true;
            }
        }
        tracing::info!("the day's check for updates");
        self.check(jobs);
        self.own = true;
        true
    }

    /// The build found by the program's own check is downloaded, unless the source has a line to
    /// it: that one a person reads first. So is the one of a new try, and one that failed here is
    /// left to the person.
    fn take_own(&mut self, jobs: &Jobs) {
        let failed = !self.again
            && self
                .offer
                .as_ref()
                .is_some_and(|offer| self.failed_at(offer));
        if !(self.own || self.again) || failed {
            return;
        }
        match &self.state {
            // An installation is a press in every mode.
            UpdateState::Available if self.by_portal() => {}
            UpdateState::Available if self.line.is_none() => {
                self.waits = 0;
                self.try_file(jobs);
            }
            UpdateState::Available => tracing::info!("the source has a line: not downloaded"),
            UpdateState::Asks { text, .. } => tracing::info!(text, "the source asks the person"),
            _ => {}
        }
    }

    /// Gives up the running check, or the download with what it brought.
    fn cancel(&mut self) {
        if self.state == UpdateState::Installing {
            // Its end is still taken: it may have been too late.
            if let Some(job) = &self.job {
                job.stop();
            }
            self.line_until = None;
            self.state = UpdateState::Available;
            return;
        }
        self.leave();
        self.own = false;
        if self.state == UpdateState::Checking {
            self.state = match self.back() {
                true => self.downloaded(None),
                false => UpdateState::Idle,
            };
            return;
        }
        let download = self.slot().give_up();
        if let Some(Err(fault)) = download.map(|download| download.cancel()) {
            tracing::warn!(%fault, "the part of the update is not deleted");
        }
        self.held.store(0, Ordering::Relaxed);
        self.state = UpdateState::Available;
    }

    /// Until when the line is waited for, while it has not come.
    fn line_waited(&self) -> Option<Instant> {
        let (until, came) = self.line_until.as_ref()?;
        (!came.load(Ordering::Relaxed)).then_some(*until)
    }

    /// Asks for the line once more and checks the package once more.
    fn hold(&mut self, jobs: &Jobs) {
        let (Some(who), Some(ready)) = (self.who(), self.ready.as_ref()) else {
            return;
        };
        let (offer, package) = (ready.offer.clone(), ready.package.clone());
        let itself = matches!(self.way(), Some(Way::Itself(_)));
        let (shown, came) = (self.line.clone(), Arc::new(AtomicBool::new(false)));
        self.line_until = Some((self.now() + LINE, came.clone()));
        self.state = UpdateState::Opening;
        self.start(jobs, move |stop| {
            let line = who.line(&offer, stop);
            came.store(true, Ordering::Relaxed);
            if !line.as_ref().is_ok_and(|line| *line == shown) {
                return End::Held(line, Ok(None));
            }
            let held = fetch::hold(&package, &offer.file, stop);
            if matches!(held, Ok(None))
                && !stop.is_stopped()
                && let Err(error) = std::fs::remove_file(&package)
            {
                tracing::warn!(%error, "the changed package is not deleted");
            }
            let whole = |file| match itself {
                true => who.prepare(&offer, file, stop),
                false => Whole::Open(file),
            };
            let held = held.map(|file| file.map(whole));
            End::Held(line, held.map_err(|error| error.to_string()))
        });
    }

    /// Whether the system installs the offer, and nothing has closed that way.
    fn by_portal(&self) -> bool {
        let of = self.offer.as_ref().map(|offer| offer.build());
        let closed = self.by_hand.as_ref().is_some_and(|(by, _)| Some(by) == of);
        self.portal && !closed && self.ready.is_none()
    }

    fn is_installed(&self) -> bool {
        let offer = self.offer.as_ref();
        self.installed.is_some() && offer.map(|offer| offer.build()) == self.installed.as_ref()
    }

    /// The press of Update: the source's line once more, the folder's lock for as long as the
    /// installation lasts, then the system.
    fn ask_system(&mut self, jobs: &Jobs) {
        let (Some(who), Some(offer)) = (self.who(), self.offer.clone()) else {
            return;
        };
        let (shown, came) = (self.line.clone(), Arc::new(AtomicBool::new(false)));
        (self.hint, self.own) = (None, false);
        self.line_until = Some((self.now() + LINE, came.clone()));
        self.held.store(0, Ordering::Relaxed);
        self.state = UpdateState::Installing;
        let (slot, held, wake) = (self.slot.clone(), self.held.clone(), jobs.waker());
        let now = self.time();
        self.start(jobs, move |stop| {
            let line = who.line(&offer, stop);
            came.store(true, Ordering::Relaxed);
            if !line.as_ref().is_ok_and(|line| *line == shown) {
                return End::System(BySystem::Line(line));
            }
            let taken = || {
                let cache = (who.setup.cache.as_deref())
                    .ok_or_else(|| Fault::Folder("the system names no folder".to_string()))?;
                let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
                match stop.is_stopped() {
                    true => Err(Fault::Stopped),
                    false => slot.take(cache, &offer),
                }
            };
            // Held to the end of this job, and by the slot until that end is taken.
            let _taken = match taken() {
                Ok(taken) => taken,
                Err(fault) => return End::System(BySystem::Folder(fault)),
            };
            let size = offer.file.size;
            End::System(who.install(&offer, now, stop, &mut |part| {
                held.store((part * size as f64) as u64, Ordering::Relaxed);
                wake();
            }))
        });
    }

    /// Takes what a press of Update came to.
    fn system_ended(&mut self, end: BySystem, jobs: &Jobs) {
        self.line_until = None;
        self.slot().give_up();
        if let BySystem::Installed(of) = end {
            self.installed = Some(of.build().clone());
            self.offer = Some(of);
            self.state = UpdateState::Installed;
            return;
        }
        // Canceled meanwhile.
        if self.state != UpdateState::Installing {
            return;
        }
        let again = |updates: &mut Updates, hint: Option<&'static str>| {
            (updates.hint, updates.state) = (hint, UpdateState::Available);
        };
        match end {
            BySystem::Installed(_) => {}
            BySystem::Line(line) => self.take_line(line),
            BySystem::Folder(Fault::Stopped) | BySystem::Refused(Refusal::Stopped) => {
                again(self, None);
            }
            BySystem::Folder(Fault::Busy) => self.state = UpdateState::Busy,
            BySystem::Folder(fault) => self.system_failed(told(&fault)),
            BySystem::Nothing => again(self, Some("update-not-yet")),
            BySystem::Refused(Refusal::NotInFront) => again(self, Some("update-in-front")),
            BySystem::Refused(Refusal::Asked) => again(self, Some("update-answer-first")),
            BySystem::Another => self.go_by_hand(Some(Reason::Another), jobs),
            BySystem::Refused(Refusal::Permissions) => {
                self.go_by_hand(Some(Reason::Permissions), jobs);
            }
            BySystem::Refused(Refusal::Absent) => self.go_by_hand(None, jobs),
            BySystem::Refused(Refusal::Denied) => {
                let desktop = self.setup.as_ref().and_then(|s| s.portal.as_ref());
                let id = desktop.map_or("", |desktop| &desktop.id);
                let command = format!("flatpak permission-remove flatpak updates {id}");
                self.system_failed(Error::new("update.denied").arg("command", command));
            }
            BySystem::Refused(Refusal::Words(words)) => {
                self.system_failed(told(&Fault::Exchange(words)));
            }
        }
    }

    fn system_failed(&mut self, why: Error) {
        self.state = UpdateState::Failed {
            step: UpdateStep::Install,
            why,
        };
    }

    /// The signed package is downloaded, and the person installs it, for `reason`.
    fn go_by_hand(&mut self, reason: Option<Reason>, jobs: &Jobs) {
        let Some(offer) = &self.offer else { return };
        tracing::info!(?reason, "the version is installed by hand");
        self.by_hand = Some((offer.build().clone(), reason));
        (self.waits, self.own) = (0, false);
        self.held.store(0, Ordering::Relaxed);
        self.try_file(jobs);
    }

    /// Starts the installed version, which opens the files written down before.
    fn start_again(&mut self, jobs: &Jobs) {
        let (Some(who), Some(offer)) = (self.who(), self.offer.clone()) else {
            return;
        };
        self.state = UpdateState::Starting;
        self.start(jobs, move |stop| {
            End::Started(who.start_again(&offer, stop))
        });
    }

    /// Hands the checked package to the system.
    fn open(&mut self, jobs: &Jobs, file: File) {
        let (Some(setup), Some(ready)) = (&self.setup, &self.ready) else {
            return;
        };
        let (opener, package) = (setup.opener.clone(), ready.package.clone());
        self.start(jobs, move |stop| {
            End::Handed(match stop.is_stopped() {
                true => Handed::Canceled,
                false => opener(&package, file),
            })
        });
    }

    /// The program goes on after a press: the other copies may see it again, and nothing is
    /// opened at the next start.
    fn stay(&mut self, state: UpdateState) {
        self.leave();
        (self.line_until, self.checked) = (None, None);
        if let Some(prepared) = self.prepared.take() {
            // The helper is waited for, and what was made ready is deleted.
            std::thread::spawn(move || drop(prepared));
        }
        self.running.share();
        self.forget_list();
        self.state = state;
    }

    /// Nothing is opened at the next start.
    fn forget_list(&self) {
        if let Some(folder) = self.setup.as_ref().and_then(|setup| setup.state.as_deref()) {
            Reopen::delete(folder);
        }
    }

    /// The way ends before the package is opened or because the system did not open it.
    fn not_opened(&mut self, why: Error) {
        self.stay(UpdateState::Failed {
            step: UpdateStep::Open,
            why,
        });
    }

    /// The program's own installation ends before the program does. A failure that would come again
    /// closes this way to the build.
    fn not_installed(&mut self, fault: &Fault) {
        if *fault == Fault::Stopped {
            let state = self.downloaded(None);
            return self.stay(state);
        }
        self.stay(UpdateState::Failed {
            step: UpdateStep::Install,
            why: told(fault),
        });
        let state = self.setup.as_ref().and_then(|setup| setup.state.as_ref());
        if let Some((state, ready)) = state.zip(self.ready.as_ref()) {
            let failed = Failed::now(state, &ready.offer, fault);
            self.failed = Some(failed);
        }
        self.again = false;
    }

    /// Whether the installation of `offer` failed for a fault of its own.
    fn failed_at(&self, offer: &Signed) -> bool {
        let failed = self.failed.as_ref().filter(|failed| failed.of_the_build());
        failed.is_some_and(|failed| failed.build().as_ref() == Some(offer.build()))
    }

    /// The way of the package that lies ready: by hand after its own failed, but for a new try.
    fn way(&self) -> Option<Way> {
        let ready = self.ready.as_ref()?;
        let closed = !self.again && self.failed_at(&ready.offer);
        Some(match (&ready.way, closed) {
            (Way::Itself(_), true) => Way::ByHand(None),
            (way, _) => way.clone(),
        })
    }

    fn downloaded(&self, why: Option<Error>) -> UpdateState {
        let way = self.way().unwrap_or(Way::ByHand(None));
        UpdateState::Downloaded { why, way }
    }

    /// The marks of this start, once its window is drawn and its files are being opened; then,
    /// what an installation left is deleted, after the end of a helper that is still at work. The
    /// thread is nobody's to wait for: a program that ends meanwhile leaves it to its next start.
    fn started(&mut self) {
        let start = &mut self.at_start;
        if !(start.drawn && start.asked) {
            return;
        }
        let (wanted, rest) = (start.wanted.take(), start.rest.take());
        let state = self.setup.as_ref().and_then(|setup| setup.state.clone());
        if let Some(state) = state.filter(|_| wanted.is_some() || rest.is_some()) {
            std::thread::spawn(move || {
                if let Some(wanted) = wanted {
                    wanted.answer(&state);
                }
                if let Some(rest) = rest {
                    rest.clear(&replace::Limits::default());
                }
            });
        }
    }

    /// The failure of the last installation, to be told now: once, after the files.
    fn tell(&mut self) -> bool {
        if !(self.tells && self.at_start.drawn && self.at_start.asked) {
            return false;
        }
        self.tells = false;
        // The day's check waits a day: it would take the window's words away.
        self.begun = Some(self.time());
        let state = self.setup.as_ref().and_then(|setup| setup.state.as_ref());
        if let Some((state, failed)) = state.zip(self.failed.as_mut()) {
            failed.show(state);
        }
        true
    }

    /// Stops the running job and leaves it.
    fn leave(&mut self) {
        if let Some(job) = self.job.take() {
            job.stop();
        }
    }

    fn start(&mut self, jobs: &Jobs, work: impl FnOnce(&Stop) -> End + Send + 'static) {
        self.leave();
        let pool = self
            .pool
            .get_or_insert_with(|| Jobs::with_hooks(2, Some(jobs.waker()), None, None));
        self.job = Some(pool.spawn(Job::new(move |job| {
            let stop = Stop::new();
            let hook = stop.clone();
            job.on_stop(move || hook.stop());
            Ok(Box::new(work(&stop)))
        })));
    }

    fn who(&self) -> Option<Who> {
        let setup = self.setup.clone()?;
        Some(Who {
            system: setup.system?,
            setup,
            language: self.language.clone(),
        })
    }

    fn check(&mut self, jobs: &Jobs) {
        let Some(setup) = self.setup.clone() else {
            return;
        };
        let (who, now) = (self.who(), self.time());
        (self.begun, self.own, self.asked) = (Some(now), false, None);
        self.state = UpdateState::Checking;
        self.start(jobs, move |stop| {
            let checked = who.map_or(Checked::Unfit, |who| who.check(now, stop));
            let outcome = match &checked {
                Checked::Unfit => Outcome::Unfit,
                Checked::Current(_) => Outcome::Current,
                Checked::Needs(offer) => {
                    let least = offer.needs.clone().unwrap_or_default();
                    Outcome::Needs(offer.build().clone(), least)
                }
                Checked::Offered(offer, ..) => Outcome::Available(offer.build().clone()),
                Checked::Failed(Fault::Person { .. }) => Outcome::Person,
                Checked::Failed(fault) => {
                    Outcome::Failed(fault.code().unwrap_or("update.answer").to_string())
                }
            };
            let last = LastCheck { at: now, outcome };
            let kept = match &setup.state {
                // A check that was given up is none.
                Some(folder) if !stop.is_stopped() => {
                    order::checked(folder, setup.channel, &last, now)
                }
                _ => Kept {
                    seen: None,
                    last: Some(last),
                },
            };
            End::Check(Box::new(checked), kept)
        });
    }

    fn ask_line(&mut self, jobs: &Jobs) {
        let (Some(who), Some(offer)) = (self.who(), self.offer.clone()) else {
            return;
        };
        (self.state, self.asked) = (UpdateState::Checking, None);
        self.start(jobs, move |stop| End::Line(who.line(&offer, stop)));
    }

    /// One try of the download.
    fn try_file(&mut self, jobs: &Jobs) {
        let (Some(who), Some(offer)) = (self.who(), self.offer.clone()) else {
            return;
        };
        (self.ready, self.asked) = (None, None);
        self.state = UpdateState::Downloading;
        let (slot, held, wake) = (self.slot.clone(), self.held.clone(), jobs.waker());
        let brought = Arc::new(AtomicBool::new(false));
        self.start(jobs, move |stop| {
            let run = || {
                let cache = (who.setup.cache.as_deref())
                    .ok_or_else(|| Fault::Folder("the system names no folder".to_string()))?;
                let download = {
                    let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
                    if stop.is_stopped() {
                        return Err(Fault::Stopped);
                    }
                    slot.take(cache, &offer)?
                };
                let step = (offer.file.size / 100).max(1);
                let (mut first, mut told) = (None, 0);
                let package =
                    download.run(&*who.setup.source, &who.asked(), stop, &mut |bytes| {
                        held.store(bytes, Ordering::Relaxed);
                        let from = *first.get_or_insert(bytes);
                        if bytes > from {
                            brought.store(true, Ordering::Relaxed);
                        }
                        if bytes / step != told {
                            told = bytes / step;
                            wake();
                        }
                    })?;
                Ok((package, who.way(&offer)))
            };
            let end = run();
            End::File(end, brought.load(Ordering::Relaxed))
        });
    }

    /// The state after a failure: the package that lies ready stays, with the reason above it, and
    /// so does the version that the system has installed.
    fn fail(&mut self, step: UpdateStep, fault: Fault) {
        if let Fault::Person { text, command } = fault {
            self.asked = Some((text.clone(), command.clone()));
            self.state = match self.is_installed() {
                true => UpdateState::Installed,
                false if self.back() => self.downloaded(None),
                false => UpdateState::Asks {
                    text,
                    command,
                    step,
                },
            };
            return;
        }
        if self.is_installed() {
            tracing::warn!(%fault, "the version stays installed");
            self.state = UpdateState::Installed;
            return;
        }
        let mut why = told(&fault);
        if let (Fault::Blocked(_), Some(setup)) = (&fault, &self.setup) {
            why = why.arg("app", &setup.name);
        }
        self.state = match self.back() {
            true => self.downloaded(Some(why)),
            false => UpdateState::Failed { step, why },
        };
    }

    /// Takes the package that lies ready as the offer again; none is there: false.
    fn back(&mut self) -> bool {
        let there = (self.ready.as_ref()).filter(|ready| ready.package.is_file());
        let Some(offer) = there.map(|ready| ready.offer.clone()) else {
            self.ready = None;
            return false;
        };
        self.offer = Some(offer);
        true
    }

    fn take_line(&mut self, line: Result<Option<String>, Fault>) {
        let same = self.ready.as_ref().zip(self.offer.as_ref());
        let same = same.is_some_and(|(ready, offer)| ready.offer.file == offer.file);
        (self.line, self.hint) = (None, None);
        self.state = match line {
            Ok(line) => {
                self.line = line;
                match same && self.back() {
                    true => self.downloaded(None),
                    false if self.is_installed() => UpdateState::Installed,
                    false => UpdateState::Available,
                }
            }
            Err(Fault::Person { text, command }) => {
                self.asked = Some((text.clone(), command.clone()));
                match same && self.back() {
                    true => self.downloaded(None),
                    false if self.is_installed() => UpdateState::Installed,
                    false => UpdateState::Asks {
                        text,
                        command,
                        step: UpdateStep::Line,
                    },
                }
            }
            Err(fault) => {
                tracing::warn!(%fault, "the source's line is not read");
                UpdateState::Unread
            }
        };
    }

    fn apply(&mut self, end: End, jobs: &Jobs) {
        match end {
            End::Check(checked, kept) => {
                self.last = kept.last;
                self.last_at = OnceLock::new();
                // The package lies ready as long as a check finds its build, or one above it.
                let holds = |ready: &Ready| match &*checked {
                    Checked::Failed(_) => true,
                    Checked::Offered(offer, ..) => offer.build() >= ready.offer.build(),
                    Checked::Unfit | Checked::Current(_) | Checked::Needs(_) => false,
                };
                self.ready = self.ready.take().filter(holds);
                let (offer, state) = match *checked {
                    Checked::Unfit => (None, UpdateState::Unfit),
                    Checked::Current(offer) => (Some(offer), UpdateState::Current),
                    Checked::Needs(offer) => (Some(offer), UpdateState::Needs),
                    Checked::Offered(offer, line, portal) => {
                        // The two reasons of the version itself hold; any other is asked anew.
                        let holds = |(by, reason): &(Build, Option<Reason>)| {
                            by == offer.build() && reason.is_some()
                        };
                        self.by_hand = self.by_hand.take().filter(holds);
                        self.portal = portal;
                        self.offer = Some(Arc::new(offer));
                        self.take_line(line);
                        return;
                    }
                    Checked::Failed(fault) => {
                        if !self.is_installed() {
                            (self.offer, self.portal) = (None, false);
                        }
                        self.fail(UpdateStep::Check, fault);
                        return;
                    }
                };
                (self.offer, self.line) = (offer.map(Arc::new), None);
                self.portal = false;
                self.state = state;
            }
            End::Line(line) => self.take_line(line),
            End::File(Ok((package, way)), _) => {
                self.slot().give_up();
                let offer = self.offer.clone();
                let way = match way {
                    Way::Portal => {
                        Way::ByHand(self.by_hand.as_ref().and_then(|(_, reason)| *reason))
                    }
                    way => way,
                };
                tracing::info!(?way, "the package is whole");
                self.ready = offer.map(|offer| Ready {
                    offer,
                    package,
                    way,
                });
                self.state = self.downloaded(None);
            }
            End::Held(Ok(line), held) if line == self.line => match held {
                Ok(Some(Whole::Open(file))) => self.checked = Some(file),
                Ok(Some(Whole::Ready(prepared, file))) => self.prepared = Some((prepared, file)),
                Ok(Some(Whole::ByHand(way))) => {
                    tracing::info!(?way, "the program cannot replace itself any more");
                    if let Some(ready) = &mut self.ready {
                        ready.way = way;
                    }
                    let state = self.downloaded(None);
                    self.stay(state);
                }
                Ok(Some(Whole::NotReady(fault))) => self.not_installed(&fault),
                Ok(None) => {
                    self.ready = None;
                    self.not_opened(Error::new("update.changed"));
                }
                Err(words) => {
                    tracing::warn!(words, "the package is not read");
                    self.not_opened(Error::new("update.open").arg("words", words));
                }
            },
            // Another line than the one read, or none: it is shown, and the person presses again.
            End::Held(line, _) => {
                self.stay(UpdateState::Opening);
                self.take_line(line);
            }
            End::System(end) => self.system_ended(end, jobs),
            End::Started(Ok(())) => self.over = true,
            End::Started(Err(fault)) => {
                self.forget_list();
                self.system_failed(told(&fault));
            }
            End::Handed(Handed::Opened) => self.over = true,
            End::Handed(Handed::Canceled) => {
                let state = self.downloaded(None);
                self.stay(state);
            }
            End::Handed(Handed::NoProgram) => self.stay(UpdateState::NoOpener),
            End::Handed(Handed::Refused(words)) => {
                tracing::warn!(words, "the system did not open the package");
                self.not_opened(Error::new("update.open").arg("words", words));
            }
            End::File(Err(Fault::Busy), _) => {
                tracing::info!("another copy of the program downloads");
                self.state = UpdateState::Busy;
            }
            End::File(Err(fault), brought) => {
                if brought {
                    self.waits = 0;
                }
                let by = match fault {
                    Fault::Network(_) => Some(BrokenBy::Connection),
                    Fault::Unavailable(_) => Some(BrokenBy::Server),
                    Fault::Blocked(Blocked::ProxyLater) => Some(BrokenBy::Proxy),
                    _ => None,
                };
                match (by, WAITS.get(self.waits)) {
                    (Some(by), Some(wait)) => {
                        tracing::info!(%fault, ?wait, "the download broke off");
                        self.waits += 1;
                        let at = self.now() + *wait;
                        self.state = UpdateState::Broken { at, by };
                    }
                    _ => {
                        self.slot().give_up();
                        self.fail(UpdateStep::Download, fault);
                    }
                }
            }
        }
    }

    /// Takes the ended job, begins the try that is due, and asks for the line again when the
    /// language has changed while it is shown.
    pub(crate) fn poll(&mut self, jobs: &Jobs, language: &str) -> bool {
        if self.setup.is_none() {
            return false;
        }
        let mut changed = false;
        if let Some(result) = self.job.as_ref().and_then(JobHandle::try_result) {
            self.job = None;
            changed = true;
            let checking = self.state == UpdateState::Checking;
            match result.map(|end| end.downcast::<End>()) {
                Ok(Ok(end)) => self.apply(*end, jobs),
                // An installation canceled before it began.
                Err(JobError::Stopped) => {}
                // A panic of the source's code.
                _ if self.state == UpdateState::Opening => {
                    self.stay(UpdateState::Unread);
                }
                _ if matches!(self.state, UpdateState::Installing | UpdateState::Starting) => {
                    self.slot().give_up();
                    self.forget_list();
                    self.system_failed(Error::new("update.interrupted"));
                }
                _ => self.fail(
                    UpdateStep::Check,
                    Fault::Answer("the source broke down".to_string()),
                ),
            }
            if checking {
                self.take_own(jobs);
            }
            self.own &= matches!(
                self.state,
                UpdateState::Downloading | UpdateState::Broken { .. }
            );
        }
        if matches!(self.state, UpdateState::Broken { at, .. } if at <= self.now()) {
            self.try_file(jobs);
            changed = true;
        }
        if matches!(self.state, UpdateState::Opening | UpdateState::Installing)
            && self.line_waited().is_some_and(|until| until <= self.now())
        {
            tracing::warn!("the source's line did not come in time");
            self.stay(UpdateState::Unread);
            changed = true;
        }
        if self.language != language {
            self.language = language.to_string();
            let shown = matches!(
                self.state,
                UpdateState::Available | UpdateState::Downloaded { .. }
            );
            if shown && self.line.is_some() {
                self.ask_line(jobs);
                changed = true;
            }
        }
        let size = self
            .offer
            .as_ref()
            .map_or(1, |offer| offer.file.size.max(1));
        let shown = self.held.load(Ordering::Relaxed).saturating_mul(100) / size;
        let comes = matches!(
            self.state,
            UpdateState::Downloading | UpdateState::Installing
        );
        changed |= comes && shown != self.shown;
        self.shown = shown;
        changed
    }
}

impl Session {
    /// Where the program's updates come from, given by the application at its start; with no key
    /// the program looks for none.
    pub fn set_updates(&mut self, setup: Setup) {
        if setup.keys.is_empty() {
            tracing::info!("a source of updates without a key: the program looks for none");
            return;
        }
        let language = self.language().tag().to_string();
        let updates = self.updates_mut();
        updates.language = language;
        updates.setup = Some(setup);
        let Some(setup) = updates.setup.clone() else {
            return;
        };
        if let Some(folder) = &setup.state {
            updates.running = Running::begin(folder);
            updates.second = order::started(folder);
            // The package of a newer build, of whatever row, is kept for the press to come; any
            // other has done.
            let seen = order::highest(folder, setup.channel);
            let running = Build::new(&setup.version, setup.number);
            if let Some(cache) = &setup.cache
                && seen.is_none_or(|seen| running.is_some_and(|running| running >= seen))
            {
                fetch::empty(cache);
            }
        }
        updates.last = (setup.state.as_deref())
            .and_then(|folder| order::kept(folder, setup.channel, updates.time()).last);
        let who = updates.who();
        if let Some(own) = who.as_ref().and_then(Who::own) {
            updates.at_start.rest = replace::look(&own, &updates.running);
            updates.at_start.wanted = Mark::wanted(&own);
            let build = Build::new(own.asked.version, own.asked.number);
            updates.failed = build.and_then(|build| Failed::kept(own.state, &build));
            if let Some(failed) = updates.failed.as_ref().filter(|failed| !failed.shown) {
                (updates.tells, updates.state) = (
                    true,
                    UpdateState::Failed {
                        step: UpdateStep::Install,
                        why: kept_error(failed),
                    },
                );
            }
        }
    }

    /// Whether another copy of the program was about to end when this one started: the files to
    /// open again are not for this one.
    pub fn started_late(&self) -> bool {
        self.updates_ref().running.late()
    }

    /// The first frame of a window is on the screen.
    pub fn first_frame_drawn(&mut self) {
        let updates = self.updates_mut();
        updates.at_start.drawn = true;
        updates.started();
    }

    /// The files to open again, if there are any, were asked for.
    pub fn reopened_asked(&mut self) {
        let updates = self.updates_mut();
        updates.at_start.asked = true;
        updates.started();
    }

    /// The question, once and at the second start alone, when a page is on the screen; else the
    /// day's check. The answer "only when I ask" is stored with the question: a window closed
    /// without an answer, or the program ended under it, is that.
    pub(crate) fn check_by_itself(&mut self, jobs: &Jobs) -> bool {
        if self.updates_mut().tell() {
            self.ask_window([WindowRequest::Show(AppWindow::Update)]);
            return true;
        }
        let checks = self.update_checks();
        let updates = self.updates_mut();
        updates.auto = checks == Checks::Auto;
        if checks != Checks::Ask {
            return updates.check_due(jobs);
        }
        let asks = updates.second && updates.state == UpdateState::Idle && updates.who().is_some();
        if !asks || !self.shows_a_page() {
            return false;
        }
        self.choose_checks(Checks::Manual);
        self.updates_mut().state = UpdateState::Question;
        self.ask_window([WindowRequest::Show(AppWindow::Update)]);
        true
    }

    /// The setting "Check for Updates".
    pub(crate) fn update_checks(&self) -> Checks {
        Checks::of(&self.start_arrangement().checks)
    }

    fn choose_checks(&mut self, checks: Checks) {
        self.set_application(|arrangement| arrangement.checks = checks.name().to_string());
    }

    /// The setting's row: until the question is answered it stands at "Only When I Ask".
    pub(crate) fn checks_row(&self) -> Content {
        let key = |id: &str| Text::Key(TextKey::message(id));
        let option = |label: &str, checks: Checks| {
            let run = Invocation {
                id: UPDATE_CHECKS.as_str().to_string(),
                settings: serde_json::json!({ "checks": checks }),
            };
            (key(label), run)
        };
        let auto = self.update_checks() == Checks::Auto;
        Content::Setting {
            label: key("update-checks"),
            control: Box::new(Content::Choice {
                label: key("update-checks"),
                options: vec![
                    option("update-checks-auto", Checks::Auto),
                    option("update-checks-manual", Checks::Manual),
                ],
                chosen: Some(usize::from(!auto)),
            }),
            // By how View is installed, not by a state: an explanation.
            note: Some(SettingNote::About(key(self.update_checks_note()))),
        }
    }

    /// What Automatically does here, by the id of its text: where the system installs, nothing is
    /// downloaded before the press.
    pub fn update_checks_note(&self) -> &'static str {
        let setup = self.updates_ref().setup.as_ref();
        match setup.is_some_and(|setup| setup.portal.is_some()) {
            true => "update-checks-note-system",
            false => "update-checks-note",
        }
    }

    /// What the question says of the requests to the source: the source's own sentence.
    pub fn update_sends(&self) -> String {
        let updates = self.updates_ref();
        let sends = |who: Who| who.setup.source.sends(&who.asked());
        updates.who().map(sends).unwrap_or_default()
    }

    /// The status line's text of the build that waits for the person's word, and what the texts
    /// say of it: its package lies ready, or the system installs it when asked.
    pub fn update_ready(&self) -> Option<(&'static str, Vec<(&'static str, String)>)> {
        if !self.update_by_system() {
            return Some(("status-update", self.update_ready_args()?));
        }
        let read = !matches!(
            self.update_state(),
            UpdateState::Unread | UpdateState::Asks { .. }
        );
        let id = match self.update_is_installed() {
            true => "update-installed",
            false => "update-available",
        };
        read.then(|| (id, self.update_args()))
    }

    /// Whether the system installs the build offered, at a press of Update.
    pub fn update_by_system(&self) -> bool {
        self.updates_ref().by_portal()
    }

    /// Whether the system has installed the build offered.
    pub fn update_is_installed(&self) -> bool {
        self.updates_ref().is_installed()
    }

    /// What the source asked of the person at the last check, whatever the state: its words and the id
    /// of its command.
    pub fn update_asked(&self) -> Option<(&str, Option<&str>)> {
        let (text, command) = self.updates_ref().asked.as_ref()?;
        Some((text, command.as_deref()))
    }

    /// Why Update is to be pressed again, by the id of its text.
    pub fn update_hint(&self) -> Option<&'static str> {
        self.updates_ref().hint
    }

    /// Whether the system may ask the person first: it has not been answered yet.
    pub fn update_may_ask(&self) -> bool {
        let setup = self.updates_ref().setup.as_ref();
        let state = setup.and_then(|setup| setup.state.as_deref());
        !state.is_some_and(order::is_answered)
    }

    /// What the texts say of the build whose package lies ready.
    fn update_ready_args(&self) -> Option<Vec<(&'static str, String)>> {
        let updates = self.updates_ref();
        let ready = updates.ready.as_ref();
        let ready = ready.filter(|ready| !updates.failed_at(&ready.offer))?;
        Some(self.build_args(Some(ready.offer.build())))
    }

    /// The package's own way: whether the program that has it ready replaces itself.
    pub fn update_replaces(&self) -> bool {
        matches!(self.updates_ref().way(), Some(Way::Itself(_)))
    }

    /// Why the last installation failed, when that closes the program's own way.
    pub fn update_failure(&self) -> Option<Error> {
        let updates = self.updates_ref();
        let closed = updates.failed_at(updates.offer.as_ref()?);
        updates.failed.as_ref().filter(|_| closed).map(kept_error)
    }

    /// The old version the last installation could not put back.
    pub fn update_not_back(&self) -> Option<&OldVersion> {
        self.updates_ref().failed.as_ref()?.kept.as_ref()
    }

    /// The way goes back to the state that shows the list of what is lost, where the list would now
    /// name a report it did not name at the press, or unsaved work on a document that had none then;
    /// whether it went. The person presses again.
    fn lists_again(&mut self) -> bool {
        let named = self.report_named();
        let listed = &self.updates_ref().unsaved;
        let new = |document: &DocumentId| {
            // One made anew since is the document it was.
            !listed.contains(document)
                && !self.anew_of(*document).iter().any(|of| listed.contains(of))
        };
        let work = self.unsaved_documents().iter().any(new);
        let updates = self.updates_mut();
        if !work && (named.is_none() || named == updates.named) {
            return false;
        }
        let state = match updates.is_installed() {
            true => UpdateState::Installed,
            false => updates.downloaded(None),
        };
        updates.stay(state);
        true
    }

    /// Before a step that cannot be taken back, for the program stayed usable since the press:
    /// whether work begun meanwhile, or a report no list has named, holds it. What is typed after
    /// that step, while the system's own window stands or the new version starts, is not asked
    /// about: a limit.
    fn held_back(&mut self) -> bool {
        let stops = self.updates_ref().stops;
        let work = self.running_work().filter(|work| Some(*work) != stops);
        if let Some(work) = work {
            let only_close = false;
            let state = UpdateState::Working { work, only_close };
            self.updates_mut().stay(state);
            return true;
        }
        self.lists_again()
    }

    /// Asks everything once more, for the new version was made ready while the program stayed
    /// usable; then writes the windows down and lets the helper go.
    fn go(&mut self) {
        if self.updates_ref().prepared.is_none() || self.held_back() {
            return;
        }
        if !self.updates_ref().running.alone() {
            return self.updates_mut().stay(UpdateState::Copies);
        }
        if let Err(error) = self.write_reopen() {
            tracing::warn!(%error, "the windows are not written down");
            let why = Fault::Folder(error.to_string());
            return self.updates_mut().not_installed(&why);
        }
        let updates = self.updates_mut();
        let gone = updates.prepared.take().map(|(prepared, _)| prepared.go());
        match gone {
            Some(Err(fault)) => updates.not_installed(&fault),
            _ => updates.over = true,
        }
    }

    /// Writes the windows down and hands the checked package over; ends the program once the
    /// system, or the helper, has it.
    pub(crate) fn hand_over(&mut self, jobs: &Jobs) {
        self.go();
        if self.updates_ref().checked.is_some()
            && !self.held_back()
            && let Some(file) = self.updates_mut().checked.take()
        {
            match self.write_reopen() {
                Ok(()) => self.updates_mut().open(jobs, file),
                Err(error) => {
                    tracing::warn!(%error, "the windows are not written down");
                    let why = Error::new("update.folder").arg("app", self.program_name());
                    self.updates_mut().not_opened(why);
                }
            }
        }
        if std::mem::take(&mut self.updates_mut().over) {
            self.end_closed();
            self.ask_window([WindowRequest::End]);
        }
    }

    /// Restart, once the system has installed the new version: the files and the mark lie there
    /// before it starts.
    fn restart(&mut self, jobs: &Jobs) {
        match self.write_reopen() {
            Ok(()) => self.updates_mut().start_again(jobs),
            Err(error) => {
                tracing::warn!(%error, "the windows are not written down");
                self.updates_mut()
                    .system_failed(told(&Fault::Folder(error.to_string())));
            }
        }
    }

    fn program_name(&self) -> String {
        let setup = self.updates_ref().setup.as_ref();
        setup.map(|setup| setup.name.clone()).unwrap_or_default()
    }

    fn write_reopen(&self) -> std::io::Result<()> {
        let updates = self.updates_ref();
        match updates
            .setup
            .as_ref()
            .and_then(|setup| setup.state.as_ref())
        {
            Some(folder) => self.windows_to_reopen(updates.time()).write(folder),
            None => Ok(()),
        }
    }

    /// The person has the command of [`Session::update_command`] now: from here on any end of the
    /// program is the one before the installation.
    pub fn update_command_copied(&mut self) {
        self.begin_closed();
    }

    /// The windows written down by a button of the update window are not written once more.
    fn end_closed(&mut self) {
        self.take_closed(0);
    }

    /// The program has ended, its windows are closed: writes down those closed since the command
    /// was copied. A failure is a line in the log.
    pub fn write_closed(&mut self) {
        let at = self.updates_ref().time();
        let Some(closed) = self.take_closed(at) else {
            return;
        };
        let setup = self.updates_ref().setup.as_ref();
        if let Some(folder) = setup.and_then(|setup| setup.state.as_ref())
            && let Err(error) = closed.write(folder)
        {
            tracing::warn!(%error, "the windows are not written down");
        }
    }

    /// The command that installs the package that lies ready by hand, where the system may have
    /// no program for it: the Flatpak's, into the installation this copy is of, for in another it
    /// would be a second one. None where that has a name of its own.
    pub fn update_command(&self) -> Option<String> {
        let system = self.updates_ref().setup.as_ref()?.system?;
        let package = self.update_package()?.to_str()?;
        let into = (self.installation()).filter(|_| system == System::LinuxX64Flatpak)?;
        Some(format!("flatpak install {into} {}", quoted(package)))
    }

    /// Whether the program has a source of updates.
    pub fn has_updates(&self) -> bool {
        self.updates_ref().setup.is_some()
    }

    pub fn update_state(&self) -> &UpdateState {
        &self.updates_ref().state
    }

    /// The signed description of the build the state is of.
    pub fn update_offer(&self) -> Option<&Signed> {
        self.updates_ref().offer.as_deref()
    }

    /// The source's line to the build offered.
    pub fn update_line(&self) -> Option<&str> {
        self.updates_ref().line.as_deref()
    }

    /// What the texts of the updates say of the program and of the build offered.
    pub fn update_args(&self) -> Vec<(&'static str, String)> {
        let mut args = self.build_args(self.update_offer().map(|offer| offer.build()));
        args.push(("kind", self.package_kind().to_string()));
        if let Some(offer) = self.update_offer() {
            args.extend(day_args(&offer.day));
            args.push(("size", megabytes(offer.file.size).to_string()));
            args.push(("held", (self.update_held() / 1_000_000).to_string()));
            args.extend(self.needs_args(offer.needs.as_deref().unwrap_or_default()));
        }
        args
    }

    /// The system the package is for, as the texts tell the steps apart.
    fn package_kind(&self) -> &'static str {
        match self.updates_ref().setup.as_ref().and_then(|s| s.system) {
            Some(System::MacosUniversal) => "macos",
            Some(System::WindowsX64) => "windows",
            Some(System::LinuxX64Archive) => "archive",
            _ => "linux",
        }
    }

    /// The running build and `found`: both by their numbers too while the versions are equal.
    fn build_args(&self, found: Option<&Build>) -> Vec<(&'static str, String)> {
        let Some(setup) = &self.updates_ref().setup else {
            return Vec::new();
        };
        let mut args = vec![
            ("app", setup.name.clone()),
            ("have", setup.version.clone()),
            ("running", setup.number.to_string()),
        ];
        if let Some(found) = found {
            let same = found.version() == setup.version;
            args.push(("version", found.version()));
            args.push(("build", found.number().to_string()));
            args.push(("same", if same { "yes" } else { "no" }.to_string()));
        }
        args
    }

    /// The system a build needs, and the running one.
    fn needs_args(&self, least: &str) -> [(&'static str, String); 2] {
        let setup = self.updates_ref().setup.as_ref();
        let system = match setup.and_then(|setup| setup.system) {
            Some(System::MacosUniversal) => "macOS ",
            Some(System::WindowsX64) => "Windows ",
            _ => "",
        };
        let ours = setup.and_then(|setup| setup.system_version.clone());
        [
            ("needs", format!("{system}{least}")),
            ("system", ours.unwrap_or_default()),
        ]
    }

    /// The settings' line of the last check. A build found that is no longer above the running
    /// one reads as "Up to date".
    pub(crate) fn last_check_text(&self) -> Text {
        let message = |id: &str| Text::Key(TextKey::message(id));
        let (Some(last), Some(setup)) = (self.last_update_check(), &self.updates_ref().setup)
        else {
            return message("update-last-never");
        };
        let told = |id: &str, args| Text::Message {
            key: TextKey::message(id),
            args,
        };
        let above = |found: &Build| {
            let running = Build::new(&setup.version, setup.number);
            running.is_some_and(|running| {
                order::standing(&running, None, found) == Ok(Standing::Newer)
            })
        };
        let outcome = match &last.outcome {
            Outcome::Available(found) if above(found) => {
                told("update-last-available", self.build_args(Some(found)))
            }
            Outcome::Needs(found, least) if above(found) => {
                let mut args = self.build_args(Some(found));
                args.extend(self.needs_args(least));
                told("update-last-needs", args)
            }
            Outcome::Current | Outcome::Available(_) | Outcome::Needs(..) => {
                message("update-last-current")
            }
            Outcome::Unfit => message("update-last-unfit"),
            // The file of the last check keeps no words.
            Outcome::Person => match self.update_asked() {
                Some((text, _)) => Text::Plain(text.to_string()),
                None => message("update-last-person"),
            },
            Outcome::Failed(code) => Text::Join(vec![
                message("update-last-failed"),
                Text::Plain(" ".to_string()),
                Text::Message {
                    key: TextKey::error(code),
                    args: self.build_args(None),
                },
            ]),
        };
        let at = (self.updates_ref().last_at).get_or_init(|| (setup.clock)(last.at));
        let Some(at) = at else {
            return outcome;
        };
        let (day, time) = at.split_once('T').unwrap_or((at, ""));
        let mut args = day_args(day);
        args.push(("time", time.to_string()));
        let at = told("update-last-at", args);
        Text::Join(vec![at, Text::Plain(" ".to_string()), outcome])
    }

    /// The bytes the disk holds of the package that comes.
    pub fn update_held(&self) -> u64 {
        self.updates_ref().held.load(Ordering::Relaxed)
    }

    /// The checked package that lies ready.
    pub fn update_package(&self) -> Option<&std::path::Path> {
        let updates = self.updates_ref();
        let ready = updates.ready.as_ref().map(|ready| ready.package.as_path());
        let failed = updates.failed.as_ref();
        ready.or_else(|| failed?.package.as_deref())
    }

    /// The channel's last check.
    pub fn last_update_check(&self) -> Option<&LastCheck> {
        self.updates_ref().last.as_ref()
    }

    /// Lets the clock of the updates run ahead by `time`: a test's way past a wait.
    #[cfg(test)]
    pub fn updates_ahead(&mut self, time: Duration) {
        self.updates_mut().ahead += time;
    }
}

/// The parts of `2026-12-22` for `update-day`: the day with no leading zero.
fn day_args(day: &str) -> Vec<(&'static str, String)> {
    let mut parts = day.splitn(3, '-');
    let mut part = || parts.next().unwrap_or_default();
    let (year, month, day) = (part(), part(), part());
    let month = (month.parse::<usize>().ok()).and_then(|month| MONTHS.get(month.checked_sub(1)?));
    vec![
        ("year", year.to_string()),
        ("month", month.copied().unwrap_or_default().to_string()),
        ("day", day.trim_start_matches('0').to_string()),
    ]
}

/// `text` as one word of a shell: as it is while every character is a plain one.
fn quoted(text: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+".contains(c);
    match text.chars().all(plain) {
        true => text.to_string(),
        false => format!("'{}'", text.replace('\'', "'\\''")),
    }
}

/// The refusal of a command that has nothing to do in the state.
fn refused(id: CommandId) -> Error {
    Error::new("update.state").arg("id", id.as_str())
}

/// The commands of the updates, registered only for a program with a source and a key, so that
/// any other has no menu item for them.
pub struct UpdateCommands;

impl Extension for UpdateCommands {
    fn name(&self) -> &'static str {
        "view.updates"
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        r.command(Check)?;
        r.command(Begin)?;
        r.command(Pause)?;
        r.command(Cancel)?;
        r.command(Install)?;
        r.command(ChooseChecks)
    }
}

/// The settings of `app.update.check`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckSettings {
    /// Only the source's line to the new version is read again, the button Try Again beside it;
    /// else the whole check is made.
    #[serde(default)]
    pub line: bool,
}

/// `app.update.check`: shows the window as it stands while something runs or waits.
struct Check;

impl Command for Check {
    type Settings = CheckSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        // Under About on macOS; elsewhere the Window puts it over About, in Help.
        Spec::new(UPDATE_CHECK).menu(MenuPlace::new(MenuId::Application, 0, 2))
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: CheckSettings) -> Result<NoOutput, Error> {
        let (session, jobs) = cx.session_and_jobs();
        let updates = session.updates_mut();
        match &updates.state {
            // The person looks at it now: what it finds waits for their word.
            UpdateState::Checking => (updates.own, updates.again) = (false, false),
            UpdateState::Downloading
            | UpdateState::Paused
            | UpdateState::Broken { .. }
            | UpdateState::Installing
            | UpdateState::Starting
            | UpdateState::Opening => {}
            UpdateState::Unread
            | UpdateState::Asks {
                step: UpdateStep::Line,
                ..
            } if settings.line => updates.ask_line(jobs),
            _ => {
                updates.again = false;
                updates.check(jobs);
            }
        }
        cx.request(WindowRequest::Show(AppWindow::Update));
        Ok(NoOutput {})
    }
}

/// The settings of `app.update.download`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DownloadSettings {
    /// Where the system installs the update, its package is downloaded all the same, for the
    /// person to install.
    #[serde(default)]
    pub by_hand: bool,
}

/// `app.update.download`: refused while the source's line is not read. Where the system installs
/// the update, it is asked to.
struct Begin;

impl Command for Begin {
    type Settings = DownloadSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(UPDATE_DOWNLOAD)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: DownloadSettings) -> Result<NoOutput, Error> {
        let (session, jobs) = cx.session_and_jobs();
        let updates = session.updates_mut();
        match &updates.state {
            UpdateState::Installing => {}
            UpdateState::Available
            | UpdateState::Busy
            | UpdateState::Failed {
                step: UpdateStep::Install,
                ..
            } if updates.by_portal() => match settings.by_hand {
                true => updates.go_by_hand(None, jobs),
                false => updates.ask_system(jobs),
            },
            UpdateState::Downloading => updates.own = false,
            UpdateState::Available
            | UpdateState::Paused
            | UpdateState::Broken { .. }
            | UpdateState::Busy
            | UpdateState::Asks {
                step: UpdateStep::Download,
                ..
            } => {
                (updates.waits, updates.own) = (0, false);
                updates.try_file(jobs);
            }
            _ => return Err(refused(UPDATE_DOWNLOAD)),
        }
        Ok(NoOutput {})
    }
}

/// `app.update.pause`.
struct Pause;

impl Command for Pause {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(UPDATE_PAUSE)
    }

    fn run(&self, cx: &mut RunContext<'_>, _settings: NoSettings) -> Result<NoOutput, Error> {
        let updates = cx.session().updates_mut();
        if updates.state != UpdateState::Downloading {
            return Err(refused(UPDATE_PAUSE));
        }
        updates.leave();
        (updates.state, updates.own) = (UpdateState::Paused, false);
        Ok(NoOutput {})
    }
}

/// `app.update.cancel`: Stop of a check or of the last check of the file, Cancel of a download,
/// Wait while work runs.
struct Cancel;

impl Command for Cancel {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(UPDATE_CANCEL)
    }

    fn run(&self, cx: &mut RunContext<'_>, _settings: NoSettings) -> Result<NoOutput, Error> {
        let updates = cx.session().updates_mut();
        match updates.state {
            UpdateState::Checking
            | UpdateState::Downloading
            | UpdateState::Paused
            | UpdateState::Installing
            | UpdateState::Broken { .. } => updates.cancel(),
            UpdateState::Working { .. } if updates.is_installed() => {
                updates.state = UpdateState::Installed;
            }
            UpdateState::Opening | UpdateState::Working { .. } => {
                let state = updates.downloaded(None);
                updates.stay(state);
            }
            _ => return Err(refused(UPDATE_CANCEL)),
        }
        Ok(NoOutput {})
    }
}

/// The settings of `app.update.checks`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChecksSettings {
    pub checks: Checks,
}

/// `app.update.checks`: the setting "Check for Updates", and the answer to the question.
struct ChooseChecks;

impl Command for ChooseChecks {
    type Settings = ChecksSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(UPDATE_CHECKS)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: ChecksSettings) -> Result<NoOutput, Error> {
        let session = cx.session();
        session.choose_checks(settings.checks);
        let updates = session.updates_mut();
        if updates.state == UpdateState::Question {
            updates.state = UpdateState::Idle;
        }
        // The program's own way ends with its permission; what a person pressed goes on.
        if settings.checks != Checks::Auto && updates.own {
            updates.cancel();
        }
        Ok(NoOutput {})
    }
}

/// The settings of `app.update.install`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InstallSettings {
    /// Work that still runs, a report being sent or a file being written, ends with the program; not
    /// an addition to the open file, which nothing cuts.
    #[serde(default)]
    pub stop_work: bool,
    /// The program ends and opens nothing: the person runs the command shown.
    #[serde(default)]
    pub only_close: bool,
}

/// `app.update.install`: each refusal leaves the program open and nothing written.
struct Install;

impl Command for Install {
    type Settings = InstallSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(UPDATE_INSTALL)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: InstallSettings) -> Result<NoOutput, Error> {
        let (session, jobs) = cx.session_and_jobs();
        let (runs, named) = (session.running_work(), session.report_named());
        let unsaved = session.unsaved_documents();
        let work = runs.filter(|work| !settings.stop_work || *work == WRITING);
        let updates = session.updates_mut();
        let only_close = settings.only_close;
        match &updates.state {
            UpdateState::Opening | UpdateState::Starting => return Ok(NoOutput {}),
            UpdateState::NoOpener => {}
            UpdateState::Installed if !only_close => {}
            // Try Again by itself. At a start nothing of the build is known yet: it is asked for
            // once more, and the package on the disk is taken again.
            UpdateState::Failed {
                step: UpdateStep::Install,
                ..
            } if !only_close && !updates.by_portal() => {
                updates.again = true;
                if updates.ready.is_none() {
                    updates.check(jobs);
                    return Ok(NoOutput {});
                }
            }
            UpdateState::Working {
                only_close: true, ..
            } => {}
            UpdateState::Downloaded { .. } | UpdateState::Working { .. } | UpdateState::Copies
                if !only_close => {}
            _ => return Err(refused(UPDATE_INSTALL)),
        }
        // These two show the list of what is lost.
        if let UpdateState::Downloaded { .. } | UpdateState::Installed = updates.state {
            updates.named = named;
            updates.unsaved = unsaved;
        }
        let ends = updates.is_installed() || only_close;
        if let Some(work) = work {
            updates.state = UpdateState::Working { work, only_close };
        } else if ends && session.lists_again() {
            return Ok(NoOutput {});
        } else if session.updates_ref().is_installed() {
            session.restart(jobs);
        } else if only_close {
            if let Err(error) = session.write_reopen() {
                tracing::warn!(%error, "the windows are not written down");
                return Err(Error::new("update.folder").arg("app", session.program_name()));
            }
            session.end_closed();
            cx.request(WindowRequest::End);
        } else {
            let updates = session.updates_mut();
            if !updates.running.alone() {
                updates.state = UpdateState::Copies;
            } else {
                updates.stops = runs;
                updates.hold(jobs);
            }
        }
        Ok(NoOutput {})
    }
}

#[cfg(test)]
#[path = "updates_tests.rs"]
mod tests;
