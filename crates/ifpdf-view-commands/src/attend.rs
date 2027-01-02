//! What acts by itself for a module: the attendant of an extension,
//! or of the whole program, is told what happened in the windows and has its turn at each poll. The
//! jobs it starts run behind the drawing's, in half of the workers at most. What it asks of the
//! Window is carried out once the poll is over.

use std::collections::{BTreeSet, HashSet};
use std::fmt;
use std::mem::ManuallyDrop;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ifpdf_view_document::Document;
use ifpdf_view_drawing::ShownInks;

use super::picture::PictureAct;
use super::timing::{CallLog, JobLog};
use super::{Kind, Pressure, RunContext, Session, WindowId, WindowRequest};
use crate::guest::Border;
use crate::jobs::{Job, JobError, JobHandle, JobResult, Jobs, Wake, panic_message};
use crate::tabs::RowId;
use crate::view::DocumentId;
use crate::view::View;
use crate::{Error, Invocation, Registry, Text};

/// The soonest next turn of an attendant whose `wake_at` has passed: one that forgets to move it
/// costs a hundred turns a second and no busy loop.
const SOONEST: Duration = Duration::from_millis(10);

/// What acts by itself beside a module's guest ([`crate::Registrar::attendant`]) or for the whole
/// program ([`crate::Registrar::program_attendant`]). Called on the session's thread alone, never
/// while another call of it runs, at one place of each poll: the ends of its jobs, the news, then its
/// turn. One of an extension is not called while that is off or stopped.
///
/// **The rule of a state it shares** with its guest, commands and tools: no call into the session
/// while the state's lock is held. A method of [`Session`] may ask the guest, whose answer takes the
/// same lock: a deadlock, which nothing catches. So read the session, then lock, change, unlock. A
/// job takes what it needs by value and holds no lock while it computes. The exceptions, which ask no
/// guest and may be called with the lock held: [`Session::open_files`], [`Session::hold_files`] and
/// [`Attending::hold_files`].
///
/// It reads the session and changes nothing in it but the list of the files it holds: a change is a
/// command it asks for ([`WindowRequest::Run`]), run once the poll is over.
///
/// A panic in a call stops the extension for the session, or the attendant of the program alone.
///
/// **A save into the open file.** View itself writes no document; an extension that does goes this way
/// (`examples/writer.rs` of the program is one):
///
/// 2. [`Session::base`] gives the version shown, [`Session::disk`] the host.
/// 3. [`Attending::start`] a job of the window ([`JobOf::Window`]: one of the document ends as the new
///    version is shown), which calls `ifpdf_view_host::append_rebuilt` with the base.
/// 4. The job puts the outcome into the extension's own shared state and wakes the loop
///    ([`Attending::waker`]). [`JobError::Stopped`] in [`Attendant::ended`] means "look there", never
///    "nothing written": a stop of the drawing ends the job, not an append that writes, and a save
///    repeated on that word writes the work twice. No outcome there yet: the append still writes.
/// 5. [`Attending::save_ended`] tells the person.
/// 6. Where the append failed: a copy written whole, then [`Attending::go_over`]. The copy holds the
///    additions already written too, those the window does not show yet
///    (`ifpdf_view_host::disk::DiskHost::grown`).
///
/// Asked to save before the document goes ([`Answer::Save`]) it goes the same way; where no save takes
/// place, a dialog for the file closed without a name, it says [`Attending::stay`].
///
/// The new version comes by itself, in every window with the file, without a word to the person:
/// [`News::Opened`] with `again`, where places on a page hold and what was read from the content of a
/// page is read again. That last is all there is to do for an extension that writes nothing.
pub trait Attendant: Send {
    /// What happened since its last call, one at a time: [`News::On`] first, then the documents and
    /// windows gone, then what is new window by window, then what was noted as it came.
    fn news(&mut self, _cx: &mut Attending<'_>, _news: News) {}

    /// The program was started with parameters of its own: this very start, or one that gave what it
    /// had to this running copy. Once for each start, before the [`News::Opened`] of its files: what
    /// asks the person for a file over a document of the start asks at that news, for here the window
    /// may still show another document, and the answer would be refused.
    fn started(&mut self, _cx: &mut Attending<'_>, _start: &Start) {}

    /// The end of a job it started: each comes once, in the order they were started, before the
    /// news that its document or window is gone. One stopped, by whatever way, ends
    /// [`JobError::Stopped`], though its value had come.
    fn ended(&mut self, _cx: &mut Attending<'_>, _job: JobId, _result: JobResult) {}

    /// What of its work on `document` in `window` is not in a file yet, in a few words that end a
    /// sentence ("1 note"); none with nothing. Work that is being written is unsaved until the append
    /// has answered.
    ///
    /// Before the document goes the person is asked: at the close of its window, at the end of the
    /// program, before another file in the window and before a reload asked for by hand. The answer comes
    /// as [`News::Unsaved`]. The update's window lists the work among what does not come back, and a file
    /// that changed is not reloaded over it by itself.
    ///
    /// Work shown in several windows is named in exactly one of them at any time, as in the one opened
    /// last, and never in none: at the program's end each window is asked while all of them are open.
    /// When that window goes, another one names it. The close of the naming window then asks though the
    /// work stands in another, and nothing is lost.
    ///
    /// Asked often, so it answers from what is known. An extension that is off is not asked. One that
    /// panics has nothing unsaved. Called from [`Session`], so the rule of the shared state holds: no
    /// lock of it while the session is asked. Nothing to do for an extension that keeps no work of its
    /// own.
    fn unsaved(&self, _window: WindowId, _document: DocumentId) -> Option<Text> {
        None
    }

    /// Whether its work in `window`, a window made of parts ([`crate::Registrar::middle`]), is put away
    /// and the window may go. Asked when the window is to close, the program to end or an update to take its
    /// place, after the questions there are; a window of View's own, with a document or without, is not
    /// asked about.
    ///
    /// While it answers [`Closing::Wait`] nothing goes on, with no limit of time, and it hears
    /// [`News::Closing`] once at each try of the person's. It puts its draft away then, says meanwhile
    /// in the window what it waits for, and answers [`Closing::Go`] from then on: what was asked for
    /// goes on by itself. So `Wait` is right only while something is really not put away: a log-out of
    /// macOS is called off by it and does not resume, and only the program itself ends after its `Go`.
    ///
    /// A draft that cannot be put away, as on a full disk: say why in the window, call
    /// [`Attending::stay`], and answer `Go` until the draft changes again. This try leaves the window
    /// open with the reason in it, and the next one closes it, the draft given up. What only goes on
    /// with `Wait` locks the person in.
    ///
    /// Asked often, as [`Attendant::unsaved`] is, and by the same rules: it answers from what is known,
    /// and one that is off, stopped or panics holds nothing.
    fn closing(&self, _window: WindowId) -> Closing {
        Closing::Go
    }

    /// What the person did with a picture of its extension ([`crate::Content::Picture`]), at once,
    /// between two polls. The command answered runs in that window as a pressed button's does.
    fn picture(&mut self, _cx: &mut Attending<'_>, _act: PictureAct<'_>) -> Option<Invocation> {
        None
    }

    /// Its turn: once a poll, after the ends and the news.
    fn turn(&mut self, cx: &mut Attending<'_>) -> Turn;
}

/// What a turn answers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Turn {
    /// Something it shows has changed. What answers from its state as [`crate::Availability`] is
    /// asked anew in the same poll.
    pub changed: bool,
    /// When it wants its next turn, with nothing else to cause one.
    pub wake_at: Option<Instant>,
    /// Work of its own goes on that no job of View's shows: a thread, something due next turn.
    pub busy: bool,
    /// The bytes its state holds, as far as it counts them.
    pub held: u64,
}

/// Whether a window made of parts may go ([`Attendant::closing`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Closing {
    #[default]
    Go,
    /// Something is not put away yet.
    Wait,
}

/// What an attendant is told: what happened. The session tells what is: the document of an
/// [`News::Opened`] may be gone already, that of a [`News::Closed`] always is.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum News {
    /// It is asked from now on: the first call it ever gets, and the first after an [`News::Off`].
    On,
    /// Its extension was switched off or cannot be used: the last call until [`News::On`]. Never
    /// told to an attendant of the program, nor to that of an extension stopped for the session, which
    /// is called no more: the others ask [`Session::extension_stopped`].
    Off,
    /// A document is shown and readable, in place of `before` where the window had one. `again`:
    /// it is `before` made anew by its extension's other settings
    /// ([`Effect::Remake`](ifpdf_view_extension::Effect::Remake)), from the same file, with as many
    /// pages and the page shown of the same size; or it is the same file with the other area of its
    /// pages shown, the whole media box or the crop box; or it is a version of the file that this
    /// program wrote itself, whose bytes differ, under the same condition: places on a page hold, and
    /// what was read from the content of a page is read again. What is held for `before` moves to
    /// `document` then: the [`News::Closed`] of `before` comes right after. A document made anew twice
    /// since the last news is told once, from the first to the last.
    Opened {
        window: WindowId,
        document: DocumentId,
        before: Option<DocumentId>,
        again: bool,
    },
    /// A document is gone: once for each [`News::Opened`], after the one that replaced it.
    Closed {
        window: WindowId,
        document: DocumentId,
    },
    WindowClosed {
        window: WindowId,
    },
    /// Another page of a document told before.
    Page {
        window: WindowId,
    },
    /// Another scale of a document told before.
    Zoom {
        window: WindowId,
    },
    /// Other shown inks ([`Session::shown_inks`]) of a document told before: another choice, or the
    /// list of its inks once that is read.
    Inks {
        window: WindowId,
    },
    /// Another given profile stands for a document told before, or none any more
    /// ([`Effect::SimulationProfile`](ifpdf_view_extension::Effect::SimulationProfile)); one carried
    /// over to the document that took its place is no news, nor is one laid on as a file opens
    /// ([`Effect::SimulationOnOpen`](ifpdf_view_extension::Effect::SimulationOnOpen)).
    Simulation {
        window: WindowId,
    },
    /// A document window gained the system's focus: told at each gain, the same window's too.
    Focused {
        window: WindowId,
    },
    /// The user stopped the drawing of a window (`view.draw.stop`), and with it the jobs of the
    /// window and of its document: none of them is to be started again before he asks or goes to
    /// another page.
    Stopped {
        window: WindowId,
    },
    /// What the person answered about its unsaved work on a document that is to go
    /// ([`Attendant::unsaved`]). Told at once, between two polls too, and to the extensions with such
    /// work alone.
    Unsaved {
        window: WindowId,
        document: DocumentId,
        answer: Answer,
    },
    /// The person closes the window, or ends the program, and it is waited for what this attendant has
    /// not put away ([`Attendant::closing`]). Told at once, between two polls too, and at each try anew.
    Closing {
        window: WindowId,
    },
    /// A panel of its extension opened its own window, or closed it, whoever asked: a close comes before
    /// the [`News::Closed`] of the same window and before [`News::Off`].
    PanelWindow {
        window: WindowId,
        panel: &'static str,
        on: bool,
    },
    /// A tab of its extension is the one the Settings window shows, or is no more: another tab was
    /// picked, the window closed, or the extension went off, and then before [`News::Off`]. A tab
    /// opened and left between two polls is no news. A page it has on the Color tab
    /// ([`ifpdf_view_extension::SettingsPlace::Color`]) is the one shown while that tab shows, also
    /// while the extension gives no rows.
    SettingsTab {
        tab: &'static str,
        on: bool,
    },
    /// The system's memory pressure changed.
    Pressure(Pressure),
}

/// What becomes of unsaved work ([`News::Unsaved`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Save now, and tell the end by [`Attending::save_ended`], a failure too; or tell by
    /// [`Attending::stay`] that no save takes place. The document waits for it. Work left after the
    /// save is asked about again.
    Save,
    /// Not to be saved. Told last, when the document really goes, before its [`News::Closed`].
    Drop,
    /// The document stays after all, with its work: the person canceled, a save failed, or the other
    /// file did not come. After a [`Answer::Save`], or where the person had said not to save.
    Stay,
}

/// The values a start of the program gave for its parameters: names and foreign texts. Its `Debug`
/// tells the names and how long each value is, so that no log can have one.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Values(Vec<(String, String)>);

impl Values {
    pub fn new(values: Vec<(String, String)>) -> Values {
        Values(values)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Each name with its value, in the order they were given.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &str)> {
        (self.0.iter()).map(|(name, value)| (name.as_str(), value.as_str()))
    }

    /// The value given for `name`.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.iter()
            .find(|(own, _)| *own == name)
            .map(|(_, value)| value)
    }
}

impl fmt::Debug for Values {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let lengths = self.iter().map(|(name, value)| (name, value.len()));
        f.debug_map().entries(lengths).finish()
    }
}

/// A start of the program with parameters of its own ([`Attendant::started`]).
#[non_exhaustive]
#[derive(Clone, Debug)]
pub struct Start {
    values: Values,
    files: Vec<PathBuf>,
    window: Option<WindowId>,
}

impl Start {
    /// The application's: what a start gave, and the window that took it.
    pub fn new(values: Values, files: Vec<PathBuf>, window: Option<WindowId>) -> Start {
        Start {
            values,
            files,
            window,
        }
    }

    /// The value given for the parameter `name`: foreign text, at most 4096 bytes.
    pub fn value(&self, name: &str) -> Option<&str> {
        self.values.get(name)
    }

    /// The files of the same start, absolute, in its order; some may not open.
    pub fn files(&self) -> &[PathBuf] {
        &self.files
    }

    /// The document window that took it: its first file's, or with no file the one shown for it.
    /// None where it could not be made, or a question about many files stands first.
    pub fn window(&self) -> Option<WindowId> {
        self.window
    }
}

impl News {
    /// The window it is of.
    fn window(&self) -> Option<WindowId> {
        match self {
            News::On | News::Off | News::SettingsTab { .. } | News::Pressure(_) => None,
            News::Opened { window, .. }
            | News::Closed { window, .. }
            | News::WindowClosed { window }
            | News::Page { window }
            | News::Zoom { window }
            | News::Inks { window }
            | News::Simulation { window }
            | News::Unsaved { window, .. }
            | News::Closing { window }
            | News::PanelWindow { window, .. }
            | News::Focused { window }
            | News::Stopped { window } => Some(*window),
        }
    }
}

/// A job an attendant started ([`Attending::start`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct JobId(u64);

/// Whose a job is: it is stopped when that is gone, and by `view.draw.stop` there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobOf {
    Window(WindowId),
    Document(DocumentId),
}

/// When a job may start; once started it runs to its end or its stop. The jobs of all attendants
/// together, but those of a picture, hold half of the workers at most, so long work is better cut in
/// pieces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobWhen {
    /// As soon as the attendants' half of the workers has a place, beside the drawing.
    Beside,
    /// Once the windows rest and nothing of a page is drawn or due.
    AtRest,
    /// After that, once no search over a page runs or is due either, and the memory is not short.
    Last,
    /// The next frame of a picture ([`crate::Content::Picture`]): at once, on the worker its window
    /// has for its pictures alone, one after another there. Keep one frame going and the newest one
    /// wanted beside it: what is started waits its turn and is drawn. A job of a document is as
    /// [`JobWhen::Beside`].
    Picture,
}

/// What an attendant reads and may ask in a call. What it asks is done once the call returns; that
/// of a call that panicked is dropped.
pub struct Attending<'a> {
    session: &'a Session,
    border: &'a Border,
    /// Its extension is on: a job started in the last calls before it is off ends at once.
    on: bool,
    jobs: &'a mut Vec<Task>,
    waker: &'a Wake,
    asked: Vec<WindowRequest>,
    said: Vec<(WindowId, Said)>,
    held: Vec<(DocumentId, Vec<PathBuf>)>,
    over: Vec<(WindowId, DocumentId, PathBuf)>,
    opened: Vec<PathBuf>,
}

/// What an attendant does with a window's message, in the order it does.
enum Said {
    Refuse(Error),
    /// The end of a save of its own.
    Saved(Result<String, Error>),
    /// Its own of this code.
    TakeBack(String),
    /// The save it was asked for does not take place.
    Stay,
    /// The arrangement of its own the window has from now on, or the usual one.
    Arrange(Option<String>),
}

impl Attending<'_> {
    /// The session, to read. Never while the lock of the attendant's own state is held (the rule of
    /// [`Attendant`]).
    pub fn session(&self) -> &Session {
        self.session
    }

    /// Asks the Window, as a command does.
    pub fn request(&mut self, request: WindowRequest) {
        self.asked.push(request);
    }

    /// Tells a failure to the user as the end of a built-in job does: the window's message and the
    /// timing log's `document` line with the error's code. Nothing for a window that is gone.
    pub fn refuse(&mut self, window: WindowId, error: Error) {
        self.said.push((window, Said::Refuse(error)));
    }

    /// Tells the end of a save of its own, as the end of View's own saves is told: the name of the
    /// file written, never its path, or the error. The last end of a window's save wins, whoever
    /// saved: a success goes to the status bar and takes the message of the save that failed before
    /// it; a failure does all that [`Attending::refuse`] does. Nothing for a window that is gone.
    pub fn save_ended(&mut self, window: WindowId, end: Result<String, Error>) {
        self.said.push((window, Said::Saved(end)));
    }

    /// The save it was asked for ([`Answer::Save`]) does not take place, as where the person closed the
    /// dialog for its file: the document stays, and so does all that was to go with it. Nothing for a
    /// window that no save was asked for in.
    ///
    /// Or its draft cannot be put away: after [`News::Closing`] of `window`, and as long as that leaving
    /// stands, the window stays, and so does the program, whatever [`Attendant::closing`] answers by
    /// then. Say why in the window.
    pub fn stay(&mut self, window: WindowId) {
        self.said.push((window, Said::Stay));
    }

    /// Takes back what it told by [`Attending::refuse`] or [`Attending::save_ended`] with the error's `code`, while that still is
    /// the window's message; another's message and a later one stay, and so does the timing log's
    /// line, for the failure was.
    pub fn take_back(&mut self, window: WindowId, code: &str) {
        self.said.push((window, Said::TakeBack(code.to_string())));
    }

    /// `window` has this arrangement of the extension's from now on, `None`: the usual one. Done as the
    /// call returns. Say it when it changes and when a person asks for it, not at each round: said again
    /// of the tab shown, it brings its panels, which a turn to another pane, X and blinking leave those
    /// of the tab they were of.
    ///
    /// The word is of the tab: it goes with it to another window and stays over a reload and with
    /// another document there. View keeps it no longer than the tab, and no longer than the extension is
    /// on: it is said anew after a start, after [`News::On`] and for a new tab. The word said last
    /// stands, whoever said it; `None` takes back only a word of the same extension. An arrangement the
    /// extension has not declared is passed by with a line in the log; so is, without one, a word of an
    /// extension that is off, of a window gone and of the tab Differences, which has the usual one.
    pub fn arrange(&mut self, window: WindowId, arrangement: Option<&str>) {
        let arrangement = arrangement.map(str::to_string);
        self.said.push((window, Said::Arrange(arrangement)));
    }

    /// Keeps the files its extension holds open with `document`, which no save replaces from then on:
    /// the whole list, in the place of the last one, an empty one to let go. As
    /// [`Session::hold_files`], which says what belongs in it and when to give it: again at each
    /// [`News::Opened`], and no letting go at [`News::Off`], for no `Opened` follows [`News::On`] for
    /// a document told before. Done as the call returns; it may be called while the state is locked.
    pub fn hold_files(&mut self, document: DocumentId, files: Vec<PathBuf>) {
        self.held.push((document, files));
    }

    /// `window` goes over from `document` to the file at `path`, which holds it written anew: a copy the
    /// extension saved where the file itself could not be written. It is shown as a version this
    /// program wrote ([`News::Opened`]), with no word to the person, and is the window's file from then
    /// on, in Open Recent too. Nothing where the window shows another document by then, or opens one. A
    /// file that does not open leaves the old one, with the message of an opening that failed. Give it
    /// once the copy is written whole.
    pub fn go_over(&mut self, window: WindowId, document: DocumentId, path: PathBuf) {
        self.over.push((window, document, path));
    }

    /// The file at `path` is open in the program, or was saved there by it: it goes first in
    /// File › Open Recent. Say it once for each opening, when the file has really opened; one that
    /// failed is not said. Its row gives the command of `Window::files` this one path, as a drop of
    /// the file does, so say only a file that this opens anew: one added to an open job or document
    /// is not said, for its row would add it to whichever is open by then. Only a file that the
    /// window takes is listed; another is passed by with a line in the log. A program that shows
    /// documents has them listed without it.
    pub fn file_opened(&mut self, path: PathBuf) {
        self.opened.push(path);
    }

    /// Gives a job to View; it runs when `when` allows it, and its end comes to
    /// [`Attendant::ended`]. `name` is a constant of the code, one word of letters, digits, `-` and
    /// `_`: the logs show it.
    pub fn start(&mut self, name: &'static str, of: JobOf, when: JobWhen, job: Job) -> JobId {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = JobId(NEXT.fetch_add(1, Ordering::Relaxed));
        let mut task = Task {
            id,
            kind: kind(self.border.id, name),
            of,
            when,
            waits: Some(job),
            runs: None,
            end: None,
            told: false,
        };
        if !self.on || self.session.owner_gone(of) {
            task.stop(self.border, Instant::now());
        }
        self.jobs.push(task);
        id
    }

    /// Stops a job of its own: its end is [`JobError::Stopped`]. Nothing for one that has ended.
    pub fn stop(&mut self, job: JobId) {
        if let Some(task) = self.jobs.iter_mut().find(|task| task.id == job) {
            task.stop(self.border, Instant::now());
        }
    }

    /// Wakes the loop from any thread: a poll follows, and with it a turn.
    pub fn waker(&self) -> Wake {
        self.waker.clone()
    }
}

/// A job's kind in the logs, `<extension>.<name>`: kept for the process once for each pair.
fn kind(id: &str, name: &str) -> &'static str {
    static KINDS: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    let kind = format!("{id}.{name}");
    let mut kinds = KINDS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(kept) = kinds.get(kind.as_str()) {
        return kept;
    }
    let kept: &'static str = Box::leak(kind.into_boxed_str());
    kinds.insert(kept);
    kept
}

/// A job of an attendant, until its end is told and its worker is free.
struct Task {
    id: JobId,
    kind: &'static str,
    of: JobOf,
    when: JobWhen,
    /// The work, until the pool has it.
    waits: Option<Job>,
    /// In the pool: its result has not come, though it may be stopped.
    runs: Option<Runs>,
    /// Its end, until it is told.
    end: Option<JobResult>,
    told: bool,
}

/// A job in the pool.
struct Runs {
    handle: JobHandle,
    /// The window its lines in the timing log are of.
    window: Option<WindowId>,
    log: JobLog,
    took: Took,
}

/// When the work of a job began and ended on its worker.
#[derive(Clone, Default)]
struct Took(Arc<Mutex<CallLog>>);

impl Took {
    fn log(&self) -> std::sync::MutexGuard<'_, CallLog> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `job` with its times noted, those of one that panics too.
    fn around(&self, job: Job) -> Job {
        let took = self.clone();
        Job::new(move |stop| {
            took.log().start = Some(Instant::now());
            let ran = catch_unwind(AssertUnwindSafe(|| job.run(stop)));
            took.log().end = Some(Instant::now());
            ran.unwrap_or_else(|payload| resume_unwind(payload))
        })
    }
}

impl Task {
    /// The window whose picture worker it runs on.
    fn picture_of(&self) -> Option<WindowId> {
        match (self.when, self.of) {
            (JobWhen::Picture, JobOf::Window(window)) => Some(window),
            _ => None,
        }
    }

    /// Decides its end, [`JobError::Stopped`]: what it gives later is dropped. One in the pool sees
    /// its stop, and counts there until its result comes.
    fn stop(&mut self, border: &Border, now: Instant) {
        if self.told || matches!(self.end, Some(Err(JobError::Stopped))) {
            return;
        }
        if let Some(job) = self.waits.take() {
            border.discard("job.drop", ManuallyDrop::new(job));
        }
        if let Some(runs) = &mut self.runs {
            runs.log.stop.get_or_insert(now);
            // What the job registered to be stopped by is the module's; the stop is set before it.
            if let Err(payload) = catch_unwind(AssertUnwindSafe(|| runs.handle.stop())) {
                let reason = panic_message(payload.as_ref());
                border.stop.set(border.id, "job.stop", reason);
            }
        }
        if let Some(end) = self.end.replace(Err(JobError::Stopped)) {
            border.discard("job.drop", ManuallyDrop::new(end));
        }
    }
}

/// Whose an attendant is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Whose {
    /// Of an extension: called while it is on.
    Extension,
    /// Of the whole program: always on, stopped alone.
    Program,
}

/// An attendant and the border its calls pass.
pub(crate) struct Entry {
    border: Border,
    whose: Whose,
    /// Never dropped once stopped: its `Drop` may use the state.
    attendant: Option<ManuallyDrop<Box<dyn Attendant>>>,
    /// Its jobs, in the order they were started.
    jobs: Vec<Task>,
    told: Told,
    /// What has no state to compare, noted where it happens.
    noted: Vec<News>,
    /// The starts of the program it was not told of yet.
    starts: Vec<Arc<Start>>,
    /// What its last turn answered.
    turn: Turn,
}

/// What an attendant was last told.
#[derive(Default)]
struct Told {
    on: bool,
    windows: Vec<(WindowId, Option<Seen>)>,
    /// Its panels in their own windows.
    panels: Vec<(WindowId, &'static str)>,
    /// Its tab the Settings window shows.
    tab: Option<&'static str>,
}

/// What a window shows, as far as its changes are news.
#[derive(Clone, PartialEq)]
struct Seen {
    document: DocumentId,
    /// The documents it was made anew from.
    anew_of: Vec<DocumentId>,
    page: usize,
    scale: f64,
    inks: ShownInks,
    given: Option<super::simulation::Gift>,
}

/// What an attendant's part of a step did: its turn answered `changed`; a failure or a file opened was
/// told.
#[derive(Clone, Copy, Default)]
struct Did {
    changed: bool,
    told: bool,
}

impl Entry {
    /// The attendant called within `border`: an extension's, or its own for one of the program.
    pub(crate) fn new(border: Border, whose: Whose, attendant: Box<dyn Attendant>) -> Entry {
        Entry {
            border,
            whose,
            attendant: Some(ManuallyDrop::new(attendant)),
            jobs: Vec::new(),
            told: Told::default(),
            noted: Vec::new(),
            starts: Vec::new(),
            turn: Turn::default(),
        }
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        for task in self.jobs.drain(..) {
            let made = ManuallyDrop::new((task.waits, task.end));
            self.border.discard("job.drop", made);
        }
        if let Some(attendant) = self.attendant.take() {
            self.border.discard("attendant.drop", attendant);
        }
    }
}

/// What the session keeps of the modules' own parts.
#[derive(Default)]
pub(super) struct Attendance {
    /// What was asked of the Window since [`Registry::run_asked`] last took it.
    asked: Vec<WindowRequest>,
    /// Those stopped whose work was ended ([`Session::end_stopped`]).
    pub(super) ended: HashSet<&'static str>,
    /// The attendants, in the order they registered.
    entries: Vec<Entry>,
    /// The session's rest that a waiting job waits for, as the last poll left it.
    rest: Option<Instant>,
    /// What wakes the loop, as the last poll gave it: an act comes between two.
    waker: Option<Wake>,
    /// What was answered about unsaved work, until the document goes or stays.
    answers: Vec<Answered>,
    /// An extension said [`Attending::stay`] since [`Session::take_stay`].
    stays: Vec<WindowId>,
    /// Another drawer stands since the attendants were called last ([`Session::settle_drawers`]).
    owed: bool,
    /// The windows whose [`News::Closing`] an extension has heard, while that leaving stands.
    closings: Vec<(WindowId, &'static str)>,
}

/// What the person answered about the unsaved work on the document of a window, one for a window.
struct Answered {
    window: WindowId,
    document: DocumentId,
    /// Whose work it is: these hear that the document stays.
    whose: Vec<&'static str>,
    /// Those of them whose save has not ended.
    saves: Vec<&'static str>,
    /// Not to be saved: it is asked about no more.
    given_up: bool,
    /// What takes the document's place is on its way ([`Session::goes_after`]).
    goes: bool,
}

/// A document with unsaved work ([`Session::unsaved`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Unsaved {
    pub window: WindowId,
    /// The document's name.
    pub name: String,
    /// The words of each extension that has some.
    pub what: Vec<Text>,
}

impl Attendance {
    /// The borders of the attendants of extensions, View's own among them.
    pub(super) fn of_extensions(&self) -> impl Iterator<Item = &Border> {
        (self.entries.iter())
            .filter(|entry| entry.whose != Whose::Program)
            .map(|entry| &entry.border)
    }

    /// The borders of the attendants of the program.
    pub(super) fn of_program(&self) -> impl Iterator<Item = &Border> {
        (self.entries.iter())
            .filter(|entry| entry.whose == Whose::Program)
            .map(|entry| &entry.border)
    }
}

/// The news of what a window shows now and showed when it was last `told`: the windows and documents
/// gone, then window by window.
fn differences(told: &[(WindowId, Option<Seen>)], now: &[(WindowId, Option<Seen>)]) -> Vec<News> {
    let of = |list: &[(WindowId, Option<Seen>)], window: WindowId| {
        (list.iter().find(|(id, _)| *id == window)).map(|(_, seen)| seen.clone())
    };
    let mut news = Vec::new();
    for (window, before) in told {
        let window = *window;
        let now = of(now, window);
        if let (Some(before), None | Some(None)) = (before, &now) {
            let document = before.document;
            news.push(News::Closed { window, document });
        }
        if now.is_none() {
            news.push(News::WindowClosed { window });
        }
    }
    for (window, now) in now {
        let window = *window;
        let Some(now) = now else {
            continue;
        };
        match of(told, window).flatten() {
            Some(before) if before.document == now.document => {
                if before.page != now.page {
                    news.push(News::Page { window });
                }
                if before.scale != now.scale {
                    news.push(News::Zoom { window });
                }
                if before.inks != now.inks {
                    news.push(News::Inks { window });
                }
                if before.given != now.given {
                    news.push(News::Simulation { window });
                }
            }
            before => {
                let before = before.map(|before| before.document);
                news.push(News::Opened {
                    window,
                    document: now.document,
                    before,
                    again: before.is_some_and(|before| now.anew_of.contains(&before)),
                });
                news.extend(before.map(|document| News::Closed { window, document }));
            }
        }
    }
    news
}

impl Session {
    /// The document `id`, while a window shows it.
    pub fn document(&self, id: DocumentId) -> Option<&Document> {
        self.documents.get(&id).map(|open| &open.document)
    }

    /// The file of the document `id`: a place its bytes were read from, where a changed PDF may be
    /// written back. None for one a host gave, and none for a PDF an extension made
    /// ([`Document::made`]): no file holds it, and [`Session::source_path`] is another file, never a
    /// place for a PDF.
    pub fn document_path(&self, id: DocumentId) -> Option<&Path> {
        let open = self.documents.get(&id)?;
        (open.document.made().is_none()).then_some(open.path())?
    }

    /// The file the person opened as the document `id`, of a PDF an extension made too; none for one
    /// a host gave. For a name, a folder, a file of the caller's own beside it: no PDF is written there,
    /// for of a made document it holds something else ([`Session::document_path`]).
    pub fn source_path(&self, id: DocumentId) -> Option<&Path> {
        self.documents.get(&id)?.path()
    }

    /// `window` gained the system's focus: news for the attendants.
    pub fn attendants_focus(&mut self, window: WindowId) {
        self.note(News::Focused { window });
    }

    /// Keeps what is asked of the Window until [`Registry::run_asked`] hands it on.
    pub(crate) fn ask_window(&mut self, requests: impl IntoIterator<Item = WindowRequest>) {
        for request in requests {
            self.note_asked_over(&request);
            if self.window_asked(&request) {
                self.attendance.asked.push(request);
            }
        }
    }

    /// How many requests wait for [`Registry::run_asked`].
    pub(super) fn asked(&self) -> usize {
        self.attendance.asked.len()
    }

    /// The registrar's way: adds attendants behind those the session has.
    pub(crate) fn add_attendants(&mut self, entries: Vec<Entry>) {
        self.attendance.entries.extend(entries);
    }

    /// Notes news that no state shows, for the attendants that are on now.
    pub(super) fn note(&mut self, news: News) {
        let mut entries = std::mem::take(&mut self.attendance.entries);
        for entry in &mut entries {
            if self.attends(entry) {
                entry.noted.push(news);
            }
        }
        self.attendance.entries = entries;
    }

    /// The program was started with parameters of its own: told to the attendants that are on now, at
    /// their next poll.
    pub fn started(&mut self, start: Start) {
        let start = Arc::new(start);
        let mut entries = std::mem::take(&mut self.attendance.entries);
        for entry in &mut entries {
            if self.attends(entry) {
                entry.starts.push(Arc::clone(&start));
            }
        }
        self.attendance.entries = entries;
    }

    /// The attendant is on and not stopped.
    fn attends(&self, entry: &Entry) -> bool {
        !entry.border.stop.is()
            && (entry.whose == Whose::Program || self.extension_on(entry.border.id))
    }

    /// The unsaved work on what `window` shows, by each extension that has some
    /// ([`Attendant::unsaved`]); none where the person has given it up.
    pub(crate) fn unsaved_work(&self, window: WindowId) -> Vec<Text> {
        if self.answered(window).is_some_and(|answer| answer.given_up) {
            return Vec::new();
        }
        let work = self.work_of(window).into_iter();
        work.map(|(_, what)| what).collect()
    }

    /// The unsaved work on what `window` shows, given up or not, with the ids of the attendants.
    fn work_of(&self, window: WindowId) -> Vec<(&'static str, Text)> {
        let Some(document) = self.shown_document(window) else {
            return Vec::new();
        };
        let entries = self.attendance.entries.iter();
        (entries.filter(|entry| self.attends(entry)))
            .filter_map(|entry| {
                let attendant = entry.attendant.as_ref()?;
                let asked = || attendant.unsaved(window, document);
                let what = (entry.border).call("attendant.unsaved", asked).ok()??;
                Some((entry.border.id, what))
            })
            .collect()
    }

    /// What was answered about the document `window` shows.
    fn answered(&self, window: WindowId) -> Option<&Answered> {
        let shown = self.shown_document(window)?;
        let of = |answer: &&Answered| {
            answer.window == window
                && (answer.document == shown || self.anew_of(shown).contains(&answer.document))
        };
        self.attendance.answers.iter().find(of)
    }

    /// The documents with unsaved work that is not given up: of `window`, or of every one, the front
    /// one first.
    pub fn unsaved(&self, window: Option<WindowId>) -> Vec<Unsaved> {
        let windows = window.map_or_else(|| self.windows_by_front(), |window| vec![window]);
        let of = |window: WindowId| {
            let what = self.unsaved_work(window);
            let name = self.view(window)?.document_name()?.to_string();
            (!what.is_empty()).then_some(Unsaved { window, name, what })
        };
        windows.into_iter().rev().filter_map(of).collect()
    }

    /// The person's answer about the unsaved work of `window`, or of every one: it is saved
    /// ([`Answer::Save`]), or given up, which its extensions hear only as the document goes.
    pub fn answer_unsaved(&mut self, window: Option<WindowId>, save: bool) {
        for unsaved in self.unsaved(window) {
            let window = unsaved.window;
            let Some(document) = self.shown_document(window) else {
                continue;
            };
            let whose: Vec<_> = (self.work_of(window).iter()).map(|(id, _)| *id).collect();
            let answers = &mut self.attendance.answers;
            answers.retain(|answer| answer.window != window);
            answers.push(Answered {
                window,
                document,
                saves: if save { whose.clone() } else { Vec::new() },
                whose: whose.clone(),
                given_up: !save,
                goes: false,
            });
            if save {
                self.tell_unsaved(window, document, Answer::Save, &whose);
            }
        }
    }

    /// Whether a save the person asked for in `window`, or in any, has not ended: by
    /// [`Attending::save_ended`], or once its extension has nothing unsaved.
    pub fn saves_unsaved(&self, window: Option<WindowId>) -> bool {
        let of = |answer: &&Answered| window.is_none_or(|window| window == answer.window);
        let runs = |answer: &Answered| {
            let work = self.work_of(answer.window);
            work.iter().any(|(id, _)| answer.saves.contains(id))
        };
        (self.attendance.answers.iter().filter(of))
            .filter(|answer| !answer.saves.is_empty())
            .any(runs)
    }

    /// Whether an append of this program writes the file `window` shows, or any file: it hears no
    /// stop.
    pub fn append_writes(&self, window: Option<WindowId>) -> bool {
        match window {
            Some(window) => self.own_writes(window),
            None => self.disk().appends(None),
        }
    }

    /// The person waits no longer for the saves asked for in `window`, or in any: their jobs are
    /// stopped, and the work is given up.
    pub fn give_up_saves(&mut self, window: Option<WindowId>) {
        let mut stopped = Vec::new();
        for answer in &mut self.attendance.answers {
            let of = window.is_none_or(|window| window == answer.window);
            if of && !answer.saves.is_empty() {
                answer.given_up = true;
                let of = [
                    JobOf::Window(answer.window),
                    JobOf::Document(answer.document),
                ];
                stopped.push((std::mem::take(&mut answer.saves), of));
            }
        }
        for (saves, jobs) in stopped {
            self.stop_attended(|id, of| saves.contains(&id) && jobs.contains(&of));
        }
    }

    /// Nothing is left after all: each document answered about stays, and its extensions hear so. Not
    /// one whose place another file is taking already.
    pub fn called_off(&mut self) {
        self.attendance.stays.clear();
        self.end_answers(|_, answer| !answer.goes);
    }

    /// Another file, or another version, is on its way into `window`, whose document was answered
    /// about: that stays only if none comes.
    pub fn goes_after(&mut self, window: WindowId) {
        let of = |answer: &&mut Answered| answer.window == window;
        if let Some(answer) = self.attendance.answers.iter_mut().find(of) {
            answer.goes = true;
        }
    }

    /// Whether an extension said since the last call that its save in `window`, or in any, does not
    /// take place ([`Attending::stay`]).
    pub fn take_stay(&mut self, window: Option<WindowId>) -> bool {
        let of = |said: &mut WindowId| window.is_none_or(|window| window == *said);
        self.attendance.stays.extract_if(.., of).count() > 0
    }

    /// Whether an attendant has something not put away in `window`, or in any ([`Attendant::closing`]);
    /// never in a window of View's own.
    pub fn closing_held(&self, window: Option<WindowId>) -> bool {
        let held = |entry: &Entry| {
            (self.windows.iter())
                .filter(|of| window.is_none_or(|window| window == **of))
                .any(|window| self.holds(entry, *window))
        };
        self.middle().is_some() && self.attendance.entries.iter().any(held)
    }

    fn holds(&self, entry: &Entry, window: WindowId) -> bool {
        let asked = entry.attendant.as_ref();
        let asked = asked.filter(|_| entry.told.on && self.attends(entry));
        asked.is_some_and(|attendant| {
            let closing = || attendant.closing(window);
            entry.border.call("attendant.closing", closing).ok() == Some(Closing::Wait)
        })
    }

    /// The person leaves `window`, or all of them: [`News::Closing`] to those who hold it, at once.
    pub fn tell_closing(&mut self, window: Option<WindowId>) {
        let Some(waker) = self.attendance.waker.clone() else {
            return;
        };
        let windows = window.map_or_else(|| self.windows.clone(), |window| vec![window]);
        // Out of the session while they read it.
        let mut entries = std::mem::take(&mut self.attendance.entries);
        for entry in &mut entries {
            for window in &windows {
                if !self.holds(entry, *window) {
                    continue;
                }
                let heard = (*window, entry.border.id);
                if !self.attendance.closings.contains(&heard) {
                    self.attendance.closings.push(heard);
                }
                let news = News::Closing { window: *window };
                let call = |attendant: &mut dyn Attendant, cx: &mut Attending<'_>| {
                    attendant.news(cx, news);
                };
                self.attendant_call(entry, "attendant.news", &waker, &mut Did::default(), call);
            }
        }
        self.attendance.entries = entries;
        waker();
    }

    /// Nothing is being left any more: a [`Attending::stay`] said from now on is of no leaving.
    pub fn closing_over(&mut self) {
        self.attendance.closings.clear();
    }

    /// The documents that were to go and whose place nothing takes any more stay.
    pub(super) fn end_goings(&mut self) {
        self.end_answers(|session, answer| {
            let comes = session.view(answer.window).is_some_and(View::comes);
            answer.goes && !comes && !session.reload_comes(answer.window)
        });
    }

    /// The answers that `which` picks end, and their documents stay.
    fn end_answers(&mut self, which: impl Fn(&Session, &Answered) -> bool) {
        let answers = std::mem::take(&mut self.attendance.answers);
        let (ended, kept) = (answers.into_iter()).partition(|answer| which(self, answer));
        self.attendance.answers = kept;
        for answer in ended {
            // By the number its extensions know it by.
            let shown = self.shown_document(answer.window);
            let document = shown.unwrap_or(answer.document);
            self.tell_unsaved(answer.window, document, Answer::Stay, &answer.whose);
        }
    }

    /// The document of `window` goes: work that was given up goes with it, and its extensions hear so
    /// while it is still there.
    pub(super) fn work_goes(&mut self, window: WindowId) {
        let given_up = self.answered(window).is_some_and(|answer| answer.given_up);
        if given_up && let Some(document) = self.shown_document(window) {
            let whose: Vec<_> = (self.work_of(window).iter()).map(|(id, _)| *id).collect();
            self.tell_unsaved(window, document, Answer::Drop, &whose);
        }
        (self.attendance.answers).retain(|answer| answer.window != window);
    }

    /// What was answered about the document of `window` is of `document` from now on, the same one
    /// written anew.
    pub(super) fn work_moves(&mut self, window: WindowId, document: DocumentId) {
        let of = |answer: &&mut Answered| answer.window == window;
        if let Some(answer) = self.attendance.answers.iter_mut().find(of) {
            answer.document = document;
        }
    }

    /// The save asked of the attendant `id` in `window` has ended.
    fn save_over(&mut self, window: WindowId, id: &str) {
        let of = |answer: &&mut Answered| answer.window == window;
        if let Some(answer) = self.attendance.answers.iter_mut().find(of) {
            answer.saves.retain(|save| *save != id);
        }
    }

    /// Tells `answer` to the attendants `whose`, at once.
    fn tell_unsaved(
        &mut self,
        window: WindowId,
        document: DocumentId,
        answer: Answer,
        whose: &[&'static str],
    ) {
        let Some(waker) = self.attendance.waker.clone() else {
            return;
        };
        let news = News::Unsaved {
            window,
            document,
            answer,
        };
        // Out of the session while they read it.
        let mut entries = std::mem::take(&mut self.attendance.entries);
        for entry in &mut entries {
            if whose.contains(&entry.border.id) && entry.told.on && self.attends(entry) {
                let call = |attendant: &mut dyn Attendant, cx: &mut Attending<'_>| {
                    attendant.news(cx, news);
                };
                self.attendant_call(entry, "attendant.news", &waker, &mut Did::default(), call);
            }
        }
        self.attendance.entries = entries;
        waker();
    }

    /// The documents shown with unsaved work.
    pub(crate) fn unsaved_documents(&self) -> Vec<DocumentId> {
        (self.windows().iter())
            .filter(|window| !self.unsaved_work(**window).is_empty())
            .filter_map(|window| self.view(*window)?.document())
            .collect()
    }

    /// The attendant is called at the next step: it is on, or was when last told.
    fn is_called(&self, entry: &Entry) -> bool {
        !entry.border.stop.is() && (entry.told.on || self.attends(entry))
    }

    /// An extension's attendant is on and was not told [`News::On`] yet: it may give a profile for
    /// the files opened in answer to it.
    pub(super) fn on_to_be_told(&self) -> bool {
        (self.attendance.entries.iter())
            .any(|entry| entry.whose == Whose::Extension && !entry.told.on && self.attends(entry))
    }

    /// What every window shows now.
    fn seen(&self) -> Vec<(WindowId, Option<Seen>)> {
        let seen = |window: &WindowId| {
            let view = self.views.get(window)?;
            let document = view.document?;
            Some(Seen {
                document,
                anew_of: self.documents.get(&document)?.anew_of.clone(),
                page: view.page(),
                scale: view.scale(),
                inks: view.shown_inks(),
                given: view.given().cloned(),
            })
        };
        (self.windows.iter())
            .map(|window| (*window, seen(window)))
            .collect()
    }

    /// The panels of an attendant's extension that are open in their own windows, or stand in the middle
    /// of one.
    fn own_windows(&self, entry: &Entry) -> Vec<(WindowId, &'static str)> {
        let own =
            |(_, panel): &&(RowId, &'static str)| self.panel_source(panel) == Some(entry.border.id);
        let of = |(row, panel): &(RowId, &'static str)| Some((self.row_shown(*row)?, *panel));
        (self.panel_windows.iter().filter(own))
            .filter_map(of)
            .chain(self.middles_of(entry.border.id))
            .collect()
    }

    /// The tab of an attendant's extension, which is on, that the Settings window shows; never one
    /// for an attendant of the program.
    fn own_tab(&self, entry: &Entry) -> Option<&'static str> {
        let of_extension = entry.whose == Whose::Extension && self.attends(entry);
        (self.shown_tab_of(entry.border.id)).filter(|_| of_extension)
    }

    /// Something waits for the next poll with nothing else to bring it.
    pub(super) fn attendance_waits(&self) -> bool {
        self.asked() > 0 || self.stopped_to_end().next().is_some() || self.news_wait()
    }

    /// The attendants are to be called once more.
    pub(super) fn owe_attendants(&mut self) {
        self.attendance.owed = true;
    }

    /// The end of a job or news that some attendant was not told yet, or another drawer that stands.
    fn news_wait(&self) -> bool {
        let mut called = (self.attendance.entries.iter())
            .filter(|entry| self.is_called(entry))
            .peekable();
        if called.peek().is_none() {
            return false;
        }
        if self.attendance.owed {
            return true;
        }
        let now = self.seen();
        called.any(|entry| {
            entry.told.on != self.attends(entry)
                || entry.jobs.iter().any(|task| task.end.is_some())
                || !entry.noted.is_empty()
                || !entry.starts.is_empty()
                || entry.told.panels != self.own_windows(entry)
                || entry.told.tab != self.own_tab(entry)
                || !differences(&entry.told.windows, &now).is_empty()
        })
    }

    /// Whether an attendant has something to do that [`Session::settle`] waits for: a job, which
    /// counts while it runs also once stopped, an end or news to be told, work of its own.
    pub(super) fn attendance_busy(&self) -> bool {
        (self.attendance.entries.iter()).any(|entry| {
            let work = entry.turn.busy || !entry.jobs.is_empty();
            (work && self.attends(entry)) || entry.jobs.iter().any(|task| task.runs.is_some())
        }) || self.news_wait()
    }

    /// When an attendant wants its next turn, or a job of one may start.
    pub(super) fn attendance_wakes(&self) -> Option<Instant> {
        (self.attendance.entries.iter())
            .filter(|entry| self.attends(entry))
            .filter_map(|entry| entry.turn.wake_at)
            .chain(self.attendance.rest)
            .min()
    }

    /// What a job is of is gone.
    fn owner_gone(&self, of: JobOf) -> bool {
        match of {
            JobOf::Window(window) => !self.views.contains_key(&window),
            JobOf::Document(document) => !self.documents.contains_key(&document),
        }
    }

    /// Stops the attendants' jobs that `which` picks by the attendant's id and what they are of.
    pub(super) fn stop_attended(&mut self, which: impl Fn(&str, JobOf) -> bool) {
        let now = Instant::now();
        for entry in &mut self.attendance.entries {
            for task in &mut entry.jobs {
                if which(entry.border.id, task.of) {
                    task.stop(&entry.border, now);
                }
            }
        }
    }

    /// Takes the results that have come: each frees its worker and is its job's end, unless that
    /// was stopped before.
    fn take_results(&mut self, entry: &mut Entry) {
        let at = Instant::now();
        for task in &mut entry.jobs {
            let Some(runs) = &task.runs else {
                continue;
            };
            let Some(result) = runs.handle.try_result() else {
                continue;
            };
            let outcome = match &result {
                Ok(_) if runs.log.stop.is_some() => ("stopped", None),
                Ok(_) => ("finished", None),
                Err(JobError::Stopped) => ("stopped", None),
                Err(error) => ("failed", Some(error.to_error().code)),
            };
            let took = runs.took.log().clone();
            self.job_ended(runs.window, task.kind, &runs.log, outcome, Some(&took), at);
            task.runs = None;
            if task.end.is_none() && !task.told {
                task.end = Some(result);
            } else {
                (entry.border).discard("job.drop", ManuallyDrop::new(result));
            }
        }
    }

    /// Gives the pool the waiting jobs whose time has come, the
    /// first started first, behind the drawing's of this poll. All attendants together hold half of
    /// the workers at most, one that is stopped but still runs counted, so the drawing has the other
    /// half whatever they do; View's own jobs are not counted, or none would start while a level is
    /// prepared. In a pool of one worker they wait until the session has no work. The jobs of a
    /// window's picture are out of all this: they go to its picture worker at once.
    ///
    pub(super) fn start_attended(&mut self, jobs: &Jobs) {
        self.attendance.rest = None;
        let tasks = || self.attendance.entries.iter().flat_map(|entry| &entry.jobs);
        let (pictures, others): (Vec<_>, Vec<_>) = tasks()
            .filter(|task| task.waits.is_some())
            .partition(|task| task.picture_of().is_some());
        let mut start: Vec<u64> = pictures.iter().map(|task| task.id.0).collect();
        let mut waiting: Vec<_> = (others.iter()).map(|task| (task.id.0, task.when)).collect();
        if start.is_empty() && waiting.is_empty() {
            return;
        }
        waiting.sort_by_key(|(id, _)| *id);
        // A picture's jobs alone wait for no rest, and no window's need is worked out for them.
        let none = waiting.is_empty();
        let rests = none || self.search_rests();
        let rest = (waiting.iter())
            .any(|(_, when)| matches!(when, JobWhen::AtRest | JobWhen::Last) && !rests)
            .then(|| self.session_rest())
            .flatten();
        let needs = |window: &WindowId| matches!(self.need(*window), Ok(Some(_)));
        let asks = !none && self.windows.iter().any(needs);
        let draws = |kind: Kind| {
            use Kind::{Apply, Composite, Deeper, Ground, Opening, Plates};
            matches!(kind, Plates | Composite | Apply | Ground | Deeper | Opening)
        };
        let drawn = !asks && !self.running.iter().any(|job| draws(job.kind));
        let free = (jobs.workers() / 2).max(1);
        let holds = |task: &&Task| task.runs.is_some() && task.picture_of().is_none();
        let free = free.saturating_sub(tasks().filter(holds).count());
        let kept = jobs.workers() == 1 && (asks || self.works());
        let begun = (waiting.iter())
            .filter(|(_, when)| match when {
                JobWhen::Beside | JobWhen::Picture => true,
                JobWhen::AtRest => rests && drawn,
                JobWhen::Last => {
                    let due = |window: &WindowId| self.search_due(*window);
                    self.search_ready() && !self.windows.iter().any(due)
                }
            })
            .map(|(id, _)| *id)
            .take(if kept { 0 } else { free });
        start.extend(begun);
        self.attendance.rest = rest;
        if start.is_empty() {
            return;
        }
        let mut entries = std::mem::take(&mut self.attendance.entries);
        for task in entries.iter_mut().flat_map(|entry| &mut entry.jobs) {
            let Some(job) = (task.waits).take_if(|_| start.contains(&task.id.0)) else {
                continue;
            };
            let took = Took::default();
            let worker = match task.picture_of() {
                Some(window) => self.pictures.worker(window),
                None => jobs,
            };
            let handle = worker.spawn(took.around(job));
            let window = match task.of {
                JobOf::Window(window) => Some(window),
                JobOf::Document(id) => (self.windows.iter().copied())
                    .find(|window| self.shown_document(*window) == Some(id)),
            };
            let log = self.job_spawned(window, task.kind, Vec::new());
            task.runs = Some(Runs {
                handle,
                window,
                log,
                took,
            });
        }
        self.attendance.entries = entries;
    }

    /// The attendants' step of a poll: each in the order of
    /// registration is told the ends of its jobs and its news and has its turn. Where one answered
    /// that it changed, the availability is asked anew, for what it found counts in the same round.
    /// Those stopped in the step are ended at its end. Whether anything shown changed.
    pub(super) fn attend(&mut self, jobs: &Jobs) -> bool {
        self.attendance.owed = false;
        if self.attendance.entries.is_empty() {
            return false;
        }
        let waker = jobs.waker();
        self.attendance.waker = Some(waker.clone());
        // With none to call, nothing the windows show is copied.
        let called = (self.attendance.entries.iter()).any(|entry| self.is_called(entry));
        let now = if called { self.seen() } else { Vec::new() };
        let mut did = Did::default();
        // Out of the session while they read it.
        let mut entries = std::mem::take(&mut self.attendance.entries);
        for entry in &mut entries {
            let its = self.attend_one(entry, &now, &waker);
            did.changed |= its.changed;
            did.told |= its.told;
        }
        self.attendance.entries = entries;
        let mut shown = did.changed || did.told;
        if did.changed {
            shown |= self.poll_availability();
        }
        shown | self.end_stopped(Instant::now())
    }

    /// An act on a picture given to the attendant of the extension `id`; dropped where it has none,
    /// is off or stopped, or was not told yet that it is on.
    pub(super) fn picture_attended(
        &mut self,
        id: &'static str,
        act: PictureAct<'_>,
    ) -> Option<Invocation> {
        let waker = self.attendance.waker.clone()?;
        // Out of the session while it reads it.
        let mut entries = std::mem::take(&mut self.attendance.entries);
        let entry = (entries.iter_mut())
            .find(|entry| entry.whose != Whose::Program && entry.border.id == id)
            .filter(|entry| entry.told.on && self.attends(entry));
        let run = entry.and_then(|entry| {
            let call =
                |attendant: &mut dyn Attendant, cx: &mut Attending<'_>| attendant.picture(cx, act);
            self.attendant_call(
                entry,
                "attendant.picture",
                &waker,
                &mut Did::default(),
                call,
            )
        });
        self.attendance.entries = entries;
        run.flatten()
    }

    /// The step of one attendant; nothing more of it once a call of it panicked.
    fn attend_one(
        &mut self,
        entry: &mut Entry,
        now: &[(WindowId, Option<Seen>)],
        waker: &Wake,
    ) -> Did {
        let mut did = Did::default();
        let head = Instant::now();
        for task in &mut entry.jobs {
            if self.owner_gone(task.of) {
                task.stop(&entry.border, head);
            }
        }
        self.take_results(entry);
        let starts = std::mem::take(&mut entry.starts);
        if !self.is_called(entry) {
            if entry.border.stop.is() {
                // Its ends are told no more.
                for task in &mut entry.jobs {
                    task.stop(&entry.border, head);
                }
                entry.jobs.retain(|task| task.runs.is_some());
            }
            return did;
        }
        let on = self.attends(entry);
        let tell = |news| {
            move |attendant: &mut dyn Attendant, cx: &mut Attending<'_>| attendant.news(cx, news)
        };
        if on && !entry.told.on {
            entry.told.on = true;
            let call = tell(News::On);
            if (self.attendant_call(entry, "attendant.news", waker, &mut did, call)).is_none() {
                return did;
            }
        }
        let ended: Vec<_> = (entry.jobs.iter())
            .filter(|task| task.end.is_some())
            .map(|task| task.id)
            .collect();
        for id in ended {
            let Some(task) = entry.jobs.iter_mut().find(|task| task.id == id) else {
                continue;
            };
            let Some(end) = task.end.take().map(ManuallyDrop::new) else {
                continue;
            };
            task.told = true;
            let call = |attendant: &mut dyn Attendant, cx: &mut Attending<'_>| {
                attendant.ended(cx, id, ManuallyDrop::into_inner(end));
            };
            if (self.attendant_call(entry, "attendant.ended", waker, &mut did, call)).is_none() {
                return did;
            }
        }
        (entry.jobs).retain(|task| !task.told || task.runs.is_some());
        // One that was turned off meanwhile is not told, and not later either.
        for start in starts.iter().filter(|_| on) {
            let call = |attendant: &mut dyn Attendant, cx: &mut Attending<'_>| {
                attendant.started(cx, start);
            };
            if (self.attendant_call(entry, "attendant.started", waker, &mut did, call)).is_none() {
                return did;
            }
        }
        let panels = self.own_windows(entry);
        let change = |(window, panel): &(WindowId, &'static str), on| {
            let (window, panel) = (*window, *panel);
            News::PanelWindow { window, panel, on }
        };
        let (closed, opened): (Vec<_>, Vec<_>) = (
            (entry
                .told
                .panels
                .iter()
                .filter(|open| !panels.contains(open)))
            .map(|open| change(open, false))
            .collect(),
            (panels
                .iter()
                .filter(|open| !entry.told.panels.contains(open)))
            .map(|open| change(open, true))
            .collect(),
        );
        entry.told.panels = panels;
        let mut news = closed;
        let tab = self.own_tab(entry);
        if entry.told.tab != tab {
            let left = std::mem::replace(&mut entry.told.tab, tab).map(|tab| (tab, false));
            let shown = tab.map(|tab| (tab, true));
            let turned = left.into_iter().chain(shown);
            news.extend(turned.map(|(tab, on)| News::SettingsTab { tab, on }));
        }
        if on {
            news.extend(differences(&entry.told.windows, now));
            entry.told.windows = now.to_vec();
            news.extend(opened);
            let gone = |window: WindowId| !self.views.contains_key(&window);
            let noted = std::mem::take(&mut entry.noted).into_iter();
            news.extend(noted.filter(|news| !news.window().is_some_and(gone)));
        } else {
            // What happened while it is off comes as the difference once it is on again.
            entry.noted.clear();
            entry.turn = Turn::default();
            news.push(News::Off);
        }
        entry.told.on = on;
        let pressed = (news.iter()).any(|news| matches!(news, News::Pressure(_)));
        for news in news {
            let call = tell(news);
            if (self.attendant_call(entry, "attendant.news", waker, &mut did, call)).is_none() {
                return did;
            }
        }
        if !on {
            return did;
        }
        let call = |attendant: &mut dyn Attendant, cx: &mut Attending<'_>| attendant.turn(cx);
        let Some(mut turn) = self.attendant_call(entry, "attendant.turn", waker, &mut did, call)
        else {
            return did;
        };
        let after = Instant::now();
        turn.wake_at = (turn.wake_at).map(|at| if at > after { at } else { after + SOONEST });
        if pressed {
            self.timing_held(entry.border.id, turn.held);
        }
        entry.turn = turn;
        did.changed = turn.changed;
        did
    }

    /// The window's message gone where it is the one the attendant `id` told with this code; whether
    /// it is.
    fn take_back(&mut self, window: WindowId, id: &str, code: &str) -> bool {
        let own = |(by, error): &(&'static str, Error)| *by == id && error.code == code;
        let Some((_, error)) = self.told_by.get(&window).filter(|told| own(told)) else {
            return false;
        };
        let stands = (self.views.get(&window)).is_some_and(|view| view.message() == Some(error));
        if stands && let Some(view) = self.views.get_mut(&window) {
            view.message = None;
        }
        self.told_by.remove(&window);
        stands
    }

    /// One call of an attendant within its border; what it asks is done as it returns, so the next
    /// call sees a message it told. None where it panicked: then what it asked is dropped.
    fn attendant_call<T>(
        &mut self,
        entry: &mut Entry,
        name: &str,
        waker: &Wake,
        did: &mut Did,
        call: impl FnOnce(&mut dyn Attendant, &mut Attending<'_>) -> T,
    ) -> Option<T> {
        let on = self.attends(entry);
        let attendant = entry.attendant.as_mut()?;
        let mut cx = Attending {
            session: self,
            border: &entry.border,
            on,
            jobs: &mut entry.jobs,
            waker,
            asked: Vec::new(),
            said: Vec::new(),
            held: Vec::new(),
            over: Vec::new(),
            opened: Vec::new(),
        };
        let answer = (entry.border).call(name, || call(attendant.as_mut(), &mut cx));
        let Attending {
            asked,
            said,
            held,
            over,
            opened,
            ..
        } = cx;
        let answer = answer.ok()?;
        for (document, files) in held {
            self.hold_files(entry.border.id, document, files);
        }
        for (window, said) in said {
            if !self.views.contains_key(&window) {
                continue;
            }
            did.told |= match said {
                Said::Refuse(error) => {
                    self.refusal_line(window, &error);
                    self.refuse(window, error.clone());
                    self.told_by.insert(window, (entry.border.id, error));
                    true
                }
                Said::Saved(end) => {
                    let error = end.as_ref().err().cloned();
                    if let Some(error) = &error {
                        self.refusal_line(window, error);
                    }
                    self.end_save(window, end);
                    self.save_over(window, entry.border.id);
                    if let Some(error) = error {
                        // One the person gave up fails by that.
                        if self.answered(window).is_none_or(|answer| !answer.given_up) {
                            self.save_failed(window);
                        }
                        self.told_by.insert(window, (entry.border.id, error));
                    }
                    true
                }
                Said::TakeBack(code) => self.take_back(window, entry.border.id, &code),
                Said::Stay => {
                    let asked = |answer: &Answered| {
                        answer.window == window && answer.whose.contains(&entry.border.id)
                    };
                    let heard = self
                        .attendance
                        .closings
                        .contains(&(window, entry.border.id));
                    if heard || self.attendance.answers.iter().any(asked) {
                        self.attendance.stays.push(window);
                    }
                    false
                }
                Said::Arrange(arrangement) => {
                    // The poll answers that something shown changed, whatever call it came from.
                    if self.arrange_as(window, entry.border.id, arrangement.as_deref()) {
                        waker();
                    }
                    false
                }
            };
        }
        self.ask_window(asked);
        for (window, document, path) in over {
            self.go_over(window, document, path);
            waker();
        }
        for path in opened {
            let files = self.edges().files.as_ref();
            if files.is_some_and(|files| files.takes(&path)) {
                self.opened_recent(Some(&path));
                did.told = true;
            } else {
                // Never the path: no log has one of the list.
                let extension = path.extension().unwrap_or_default();
                tracing::info!(?extension, "a file the window does not take is not listed");
            }
        }
        Some(answer)
    }
}

impl Registry {
    /// Runs what waited for the session's poll: the files whose document shows, each by the command
    /// it goes to ([`crate::Session::goes_to_command`] for one brought to a document,
    /// [`crate::Session::opens`] for one that came by itself), then the commands asked for by
    /// [`WindowRequest::Run`] since the last call, in order; whether it ran any. What else was
    /// asked of the Window, and what these commands ask and start, goes to `cx`; a `Run` they ask
    /// for waits for the next call. Whoever polls the session calls it after the poll, with a
    /// window or without, and polls once more where it ran any.
    ///
    /// A command asked for runs as by a key: in a window, nothing where the menus gray it, and a
    /// refusal is the window's message; in no window, a refusal goes to the log alone. One for a
    /// window gone is dropped.
    pub fn run_asked(&self, cx: &mut RunContext<'_>) -> bool {
        let asked = std::mem::take(&mut cx.session.attendance.asked);
        let mut ran = self.run_ready(cx);
        for request in asked {
            let WindowRequest::Run { window, run } = request else {
                cx.hand_on(request);
                continue;
            };
            if let Some(window) = window
                && !(cx.session.views.contains_key(&window)
                    && cx.session.command_available(window, &run.id))
            {
                tracing::debug!(command = %run.id, "nothing to act on");
                continue;
            }
            let of = std::mem::replace(&mut cx.window, window);
            let result = self.run_json(cx, &run.id, run.settings);
            cx.window = of;
            ran = true;
            if let Err(error) = result {
                tracing::warn!(command = %run.id, %error, "command refused");
                if let Some(window) = window {
                    cx.session.refuse_command(window, error);
                }
            }
        }
        ran
    }
}
