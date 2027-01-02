//! The formats extensions read: which
//! format a file is ([`claims`]), and a file open by its reader ([`ReaderFile`]): the instances of
//! the guest made for this file alone, a share of the session's ([`Readers`]), each told `Describe`
//! once for each description, their answers checked, their calls cancelable. What they ask of the files
//! beside the opened one is [`super::neighbors`]'s. What a reader does wrong breaks the file, never the extension: the file
//! may be the cause. A format whose files go to a command reads nothing.
//! One that gives a PDF is asked to make it once at each opening,
//! by an instance of its own.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak, mpsc};
use std::time::{Duration, Instant};

use ifpdf_host::Cancel;
use ifpdf_view_document::{
    Document, FormatError, FormatFile, FormatInk, FormatPage, Guard, LONGEST_PDF, MadeOf,
    NotOpened, Tilt, format_hash, length_refused, pages_hash, sha256,
};
use ifpdf_view_drawing::{Render, canceled};
use ifpdf_view_extension as wire;
use ifpdf_view_extension::{Gives, Guest, INKS_MAX, NAME_MAX, PAGES_MAX, Reach};
use serde_json::Value;

use super::neighbors::{Calls, Ends, FILES_MOST, Folders, Opened, Picked, Roll, Snapshot};
use super::readers::{Place, Readers, Share};
use super::{GuestMaker, Hosted, Origin};
use crate::Error;
use crate::jobs::{JobError, JobStop, STACK, panic_message};
use crate::remarks::{self, Remark};
use crate::session::file_shares::Bound;
use crate::session::{MadeBeside, guarded};

/// The most bytes a call of `read` gives the reader of a document, and a call of `give` takes.
const READ_MAX: u32 = 16 << 20;
/// The shortest and the longest side of a page, points.
const SIDE_MIN: f64 = 0.01;
const SIDE_MAX: f64 = 200_000.0;
/// Where the engine looks for a PDF's header: `%PDF-` starts within the first this many bytes.
const HEADER_WINDOW: usize = 1024;

/// The most bytes read of the beginning of a file longer than a PDF may be, to tell its format: a
/// declared [`wire::Start::at`] has no bound of its own.
const HEAD_MOST: u64 = 1 << 20;

/// How long an opening waits for a format's word on a PDF's file ([`Format::takes_pdf`]): the answer
/// needs a setting and a little of a file in memory, some milliseconds; the rest is room for a loaded
/// machine, and the most a broken extension holds back a PDF.
pub(crate) const QUESTION_MOST: Duration = Duration::from_secs(2);

/// A format as registered: its extension's guest, its declaration and what makes an instance.
#[derive(Clone)]
pub(crate) struct Format {
    pub(super) hosted: Arc<Hosted>,
    pub(super) decl: wire::FormatDecl,
    pub(super) make: GuestMaker,
    /// The calls of [`Format::takes_pdf`] nobody waits for any more, each as long as its thread runs:
    /// while one does, the format is asked about no file. The clones share them.
    pub(super) late: Arc<Mutex<Vec<Weak<()>>>>,
}

/// What an opening that asks a format of a PDF's file hears first.
enum Told {
    /// Its answer, or why there is none.
    Answer(Result<bool, String>),
    Stopped,
}

/// Whether the bytes have a PDF's header where the engine takes one ([`HEADER_WINDOW`]).
fn has_header(bytes: &[u8]) -> bool {
    let header = b"%PDF-";
    let mut heads = bytes.windows(header.len()).take(HEADER_WINDOW);
    heads.any(|head| head == header)
}

/// The extension of the file `name`, lowercased, as a format declares it.
fn extension_of(name: &str) -> Option<String> {
    (std::path::Path::new(name).extension())
        .map(|extension| extension.to_string_lossy().to_lowercase())
}

/// The one of `formats` a file is, by its name and its bytes: none where nothing is
/// registered, with no byte looked at, or where the bytes have a PDF's header ([`has_header`]),
/// whatever the name ([`asked`] is the way of such a file to a format); else the first whose leading
/// bytes the file has; else the first that declares none and names the file's extension.
pub(crate) fn claims<'f>(
    formats: impl Iterator<Item = &'f wire::FormatDecl> + Clone,
    name: &str,
    bytes: &[u8],
) -> Option<usize> {
    formats.clone().next()?;
    if has_header(bytes) {
        return None;
    }
    let begins = |start: &wire::Start| {
        let at = usize::try_from(start.at).unwrap_or(usize::MAX);
        (bytes.get(at..)).is_some_and(|rest| rest.starts_with(&start.bytes))
    };
    let named = extension_of(name);
    let by_bytes = (formats.clone()).position(|format| format.starts.iter().any(begins));
    by_bytes.or_else(|| {
        let named = named?;
        (formats.clone())
            .position(|format| format.starts.is_empty() && format.extensions.contains(&named))
    })
}

/// Whether a file of this name has no way but a command among `formats`: one gives it to a command
/// and none opens it, on or off.
pub(crate) fn command_alone<'f>(
    formats: impl Iterator<Item = &'f Format> + Clone,
    name: &str,
) -> bool {
    (formats.clone()).any(|format| format.takes(name))
        && !(formats.clone()).any(|format| format.opens_named(name))
}

/// The one of `formats` to ask whether it makes the document of a file with a PDF's header:
/// the first asked about PDFs at all that names the file's
/// extension and whose own extension is on, and it alone; none while a late call of it runs. With no
/// format asked about PDFs neither the name nor a byte is looked at.
pub(crate) fn asked<'f>(formats: &[&'f Format], name: &str, bytes: &[u8]) -> Option<&'f Format> {
    let from_pdf = |format: &Format| matches!(format.decl.gives, Gives::Pdf { from_pdf: true, .. });
    if !formats.iter().any(|format| from_pdf(format)) || !has_header(bytes) {
        return None;
    }
    let named = extension_of(name)?;
    (formats.iter().copied())
        .filter(|format| from_pdf(format) && format.decl.extensions.contains(&named))
        .find(|format| !format.hosted.refuses())
        .filter(|format| !format.silent())
}

/// Why a declaration of a format is refused, its id apart: a name that is no name, neither an
/// extension nor a leading byte, the extension `pdf`; where its files go to a command, an
/// outside guest, which could do nothing with a path and would learn the user's folders by it, or
/// a leading byte, since none of such a file is read; and, where it gives a PDF, an outside guest,
/// whose limits no making fits, or one asked about PDFs by
/// no extension.
pub(super) fn refused(decl: &wire::FormatDecl, origin: Origin) -> Option<String> {
    let command = matches!(decl.gives, Gives::Command { .. });
    let pdf = matches!(decl.gives, Gives::Pdf { .. });
    let word = |extension: &String| {
        let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
        !extension.is_empty() && extension.chars().all(plain)
    };
    let id = &decl.id;
    if !is_name(&decl.name) {
        Some(format!("the format `{id}` has no name to show"))
    } else if decl.extensions.is_empty() && decl.starts.is_empty() {
        let reason = "names neither an extension nor a leading byte";
        Some(format!("the format `{id}` {reason}"))
    } else if decl.starts.iter().any(|start| start.bytes.is_empty()) {
        Some(format!("the format `{id}` has an empty leading byte"))
    } else if command && !origin.native() {
        let reason = "gives its files to a command, which no outside extension may";
        Some(format!("the format `{id}` {reason}"))
    } else if command && !decl.starts.is_empty() {
        let reason = "gives its files to a command and names a leading byte";
        Some(format!("the format `{id}` {reason}"))
    } else if pdf && !origin.native() {
        let reason = "gives a PDF, which no outside extension may";
        Some(format!("the format `{id}` {reason}"))
    } else if matches!(decl.gives, Gives::Pdf { from_pdf: true, .. }) && decl.extensions.is_empty()
    {
        let reason = "is asked about PDFs and names no extension";
        Some(format!("the format `{id}` {reason}"))
    } else {
        (decl.extensions.iter())
            .find(|e| !word(e) || *e == "pdf")
            .map(|e| format!("the format `{id}` names the extension `{e}`"))
    }
}

/// Why `decl` cannot stand beside `other`: both give the files of one extension to a command, so a
/// file brought to a document would have two answers. One that opens them stands beside either.
pub(super) fn disputed(decl: &wire::FormatDecl, other: &wire::FormatDecl) -> Option<String> {
    let command = |decl: &wire::FormatDecl| matches!(decl.gives, Gives::Command { .. });
    let both = (decl.extensions.iter())
        .find(|extension| other.extensions.contains(extension))
        .filter(|_| command(decl) && command(other))?;
    let (id, first) = (&decl.id, &other.id);
    Some(format!(
        "the format `{id}` names the extension `{both}` of the format `{first}`"
    ))
}

/// A name to show: 1 to 255 bytes, none of the characters that disturb the text around it
/// ([`wire::disturbs`]).
fn is_name(name: &str) -> bool {
    (1..=NAME_MAX).contains(&name.len()) && !name.chars().any(wire::disturbs)
}

impl Format {
    /// How much of the beginning of a file of `length` bytes [`Format::length_refused`] is given:
    /// none of one of at most `longest`, nor where no format is registered; else as far as [`claims`]
    /// looks, at most [`HEAD_MOST`].
    pub(crate) fn head_length<'f>(
        formats: impl Iterator<Item = &'f wire::FormatDecl>,
        length: u64,
        longest: u64,
    ) -> u64 {
        if length_refused(length, longest).is_none() {
            return 0;
        }
        // The window's last header, whole.
        let header = HEADER_WINDOW as u64 + 4;
        let end =
            |start: &wire::Start| u64::from(start.at).saturating_add(start.bytes.len() as u64);
        let furthest = formats.map(|format| format.starts.iter().map(end).fold(header, u64::max));
        furthest.max().unwrap_or(0).min(HEAD_MOST).min(length)
    }

    /// Why a file of `length` bytes named `name` is not read whole: longer than `bound` lets a PDF
    /// be, and none of `formats` claims it by its name and its `head` ([`Format::head_length`]).
    pub(crate) fn length_refused<'f>(
        formats: impl Iterator<Item = &'f wire::FormatDecl> + Clone,
        name: &str,
        length: u64,
        head: &[u8],
        bound: Bound,
    ) -> Option<NotOpened> {
        length_refused(length, bound.longest)
            .filter(|_| claims(formats, name, head).is_none())
            .map(|error| NotOpened {
                why: bound.why,
                ..ifpdf_view_document::refused(&error, Guard::Off)
            })
    }

    /// The extension whose format it is.
    pub(crate) fn extension(&self) -> &'static str {
        self.hosted.id
    }

    pub(crate) fn decl(&self) -> &wire::FormatDecl {
        &self.decl
    }

    /// Whether its files open as a document: their pages, or the PDF made of them.
    pub(crate) fn opens(&self) -> bool {
        self.command().is_none()
    }

    /// Whether a PDF is made of its files.
    pub(crate) fn gives_pdf(&self) -> bool {
        matches!(self.decl.gives, Gives::Pdf { .. })
    }

    /// The command its files go to, if they go to one.
    pub(crate) fn command(&self) -> Option<&str> {
        match &self.decl.gives {
            Gives::Command { id, .. } => Some(id),
            Gives::Pages | Gives::Pdf { .. } => None,
        }
    }

    /// Whether its command takes all the files that come together in one run.
    pub(crate) fn several(&self) -> bool {
        matches!(self.decl.gives, Gives::Command { several: true, .. })
    }

    /// Whether it names the extension of the file `name`, in any case.
    fn names(&self, name: &str) -> bool {
        let extension = std::path::Path::new(name).extension();
        extension.is_some_and(|extension| {
            (self.decl.extensions.iter()).any(|own| extension.eq_ignore_ascii_case(own))
        })
    }

    /// Whether it gives files of this name to a command: by its extension, any case. Where such a
    /// file goes, [`crate::Session::goes_to_command`] and [`crate::Session::opens`] say.
    pub(crate) fn takes(&self, name: &str) -> bool {
        self.command().is_some() && self.names(name)
    }

    /// Whether it opens files of this name: by its extension, any case, whatever leading bytes it
    /// declares.
    pub(crate) fn opens_named(&self, name: &str) -> bool {
        self.opens() && self.names(name)
    }

    /// Why nothing may be asked of its extension now: off, or stopped.
    pub(crate) fn refusal(&self) -> Option<Error> {
        self.hosted.refusal()
    }

    /// Opens the file `bytes` by the format's reader: the first instance is told
    /// `Describe` and its answer, checked, is the document. It is one of the session's `readers`,
    /// and waits for its place among them. `before`: the document the file had in its window, whose
    /// answer and files' numbers the new one has. Refused with the extension off or stopped; a
    /// reader that fails or goes over a limit is `format.failed`.
    pub(crate) fn open(
        &self,
        bytes: Arc<Vec<u8>>,
        opened: Opened,
        (readers, folders): (&Arc<Readers>, &Arc<Folders>),
        before: Option<&ReaderFile>,
        stop: &JobStop,
    ) -> Result<(Document, MadeBeside), JobError> {
        if let Some(error) = self.hosted.refusal() {
            return Err(JobError::Failed(error));
        }
        let started = Instant::now();
        let file_hash = sha256(&bytes);
        let by_reader = format_hash(
            file_hash,
            self.hosted.component,
            &self.decl.id,
            &self.hosted.about.version,
        );
        let before = before.filter(|before| before.format.decl.id == self.decl.id);
        let share = Arc::new(readers.share(&self.hosted));
        let roll = before.map_or_else(Arc::default, |before| Arc::clone(&before.roll));
        let file = ReaderFile {
            format: self.clone(),
            bytes,
            opened,
            hashes: [file_hash, by_reader],
            hash_time: started.elapsed(),
            pages: Vec::new(),
            inks: Vec::new(),
            about: None,
            answer: before.and_then(|before| before.answer.clone()),
            added: before.map_or_else(Vec::new, |before| before.added.clone()),
            roll,
            folders: Arc::clone(folders),
            snapshot: Snapshot::default(),
            number: share.describes(),
            share,
            outdated: AtomicBool::new(false),
        };
        file.describe(true, stop)
    }

    /// The error of a call that ended canceled. [`JobError::Stopped`], of which the window says
    /// nothing, only where the job itself was stopped; else the extension went off, and where it is on
    /// again by now the words say so.
    fn canceled(&self, stop: &JobStop) -> JobError {
        if stop.is_stopped() {
            return JobError::Stopped;
        }
        let again = || self.failed("the extension was switched off meanwhile");
        JobError::Failed(self.hosted.refusal().unwrap_or_else(again))
    }

    /// Whether a call nobody waits for still runs.
    fn silent(&self) -> bool {
        let mut late = self.late.lock().unwrap_or_else(PoisonError::into_inner);
        late.retain(|call| call.strong_count() > 0);
        !late.is_empty()
    }

    /// Whether the extension makes the document of the file `bytes`, which is a PDF itself.
    /// It is asked on a thread of its own, for a native
    /// call cannot be ended from outside, and waited for `limit` at most. A failure, a panic, another
    /// answer, silence and no thread to be had are a no, the reason in the log: no extension keeps a
    /// PDF from opening. The one error is [`JobError::Stopped`], at once as the job is stopped.
    pub(crate) fn takes_pdf(
        &self,
        bytes: &Arc<Vec<u8>>,
        settings: &Value,
        limit: Duration,
        stop: &JobStop,
    ) -> Result<bool, JobError> {
        let (tell, told) = mpsc::channel();
        let cancel = Cancel::new();
        stop.on_stop({
            let (tell, cancel) = (tell.clone(), cancel.clone());
            move || {
                cancel.cancel();
                let _ = tell.send(Told::Stopped);
            }
        });
        let running = Arc::new(());
        let late = Arc::downgrade(&running);
        // The thread may outlive the job, so all it uses is its own.
        let body = {
            let (format, bytes, settings) = (self.clone(), Arc::clone(bytes), settings.clone());
            let cancel = cancel.clone();
            move || {
                let _running = running;
                let answer = catch_unwind(AssertUnwindSafe(|| {
                    format.asks_pdf(&bytes, &settings, &cancel)
                }));
                let answer = answer.unwrap_or_else(|payload| Err(panic_message(payload.as_ref())));
                let _ = tell.send(Told::Answer(answer));
            }
        };
        let thread = std::thread::Builder::new()
            .name("format-question".to_string())
            .stack_size(STACK);
        let told = match thread.spawn(body) {
            Ok(_) => told.recv_timeout(limit),
            Err(error) => Ok(Told::Answer(Err(error.to_string()))),
        };
        let reason = match told {
            Ok(Told::Answer(Ok(takes))) => return Ok(takes),
            Ok(Told::Stopped) => return Err(JobError::Stopped),
            Ok(Told::Answer(Err(reason))) => reason,
            Err(_) => {
                (self.late.lock())
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(late);
                cancel.cancel();
                format!("no answer in {limit:?}")
            }
        };
        tracing::warn!(format = %self.decl.id, %reason, "asked about a PDF, no answer: it opens as it is");
        Ok(false)
    }

    /// The call of [`Format::takes_pdf`], by an instance of its own.
    fn asks_pdf(&self, bytes: &[u8], settings: &Value, cancel: &Cancel) -> Result<bool, String> {
        let mut guest = (self.make)();
        let request = wire::Request::TakesPdf {
            format: self.decl.id.clone(),
            length: bytes.len() as u64,
        };
        let mut reach = FileReach::new(&self.hosted, bytes, cancel);
        reach.settings = Some(settings);
        match reach.call(guest.as_mut(), request) {
            Ok(wire::Response::TakesPdf(takes)) => Ok(takes),
            Ok(_) => Err("an answer out of place to `takes_pdf`".to_string()),
            Err(End::Broken(reason)) => Err(reason),
            Err(End::Canceled) => Err("it was canceled, or its extension switched off".to_string()),
        }
    }

    /// The PDF the extension makes of the file `name` of `bytes`, opened, with its remarks in the
    /// order every reader has them ([`remarks::kept`]):
    /// an instance of its own, told `Make`, `settings` its
    /// extension's as the opening began and `answer` the person's about the document. Refused with the extension off or stopped. The remarks' places
    /// that no page shows are dropped here, the pages' boxes read by `render`.
    pub(crate) fn make(
        &self,
        name: &str,
        bytes: Arc<Vec<u8>>,
        (opened, folders): (&Opened, &Arc<Folders>),
        (settings, answer, guard): (&Value, Option<Value>, Guard),
        render: &dyn Render,
        stop: &JobStop,
    ) -> Result<(Document, MadeBeside), JobError> {
        if let Some(error) = self.hosted.refusal() {
            return Err(JobError::Failed(error));
        }
        let cancel = Cancel::new();
        let flag = cancel.clone();
        stop.on_stop(move || flag.cancel());
        let failed = |reason: &str| JobError::Failed(self.failed(&wire::cut_reason(reason)));
        let started = Instant::now();
        let mut guest = catch_unwind(AssertUnwindSafe(|| (self.make)()))
            .map_err(|payload| failed(&panic_message(payload.as_ref())))?;
        let request = wire::Request::Make {
            format: self.decl.id.clone(),
            length: bytes.len() as u64,
            answer: answer.clone(),
        };
        let mut reach = FileReach::new(&self.hosted, &bytes, &cancel);
        reach.settings = Some(settings);
        reach.given = Some(Given::within(LONGEST_PDF));
        reach.beside = Some(Calls::make((opened, &self.decl.extensions), folders));
        let outcome = reach.answer(guest.as_mut(), request);
        let given = reach.given.take().unwrap_or_default();
        // The stop is set before the instance goes: its threads may be waited for there.
        drop(reach);
        let gone = catch_unwind(AssertUnwindSafe(move || drop(guest)));
        let (remarks, about) = match outcome {
            Err(end) => return Err(self.unmade(name, end, given.over, stop)),
            Ok(Err(failure)) => {
                let own = self.hosted.own_error(&failure).map(JobError::Failed);
                return Err(own.unwrap_or_else(|| failed(&reason_of(&failure))));
            }
            Ok(Ok(wire::Response::Made { remarks, about })) => {
                // After a failure the first reason stays.
                gone.map_err(|payload| failed(&panic_message(payload.as_ref())))?;
                let long = |about: &Value| about.to_string().len() > wire::ABOUT_MAX;
                if about.as_ref().is_some_and(long) {
                    return Err(failed("what it asks about the file is over 4 KiB"));
                }
                (remarks, about)
            }
            Ok(Ok(_)) => return Err(failed("an answer out of place to `make`")),
        };
        let (remarks, dropped) = remarks::kept(remarks);
        if dropped > 0 {
            tracing::warn!(format = %self.decl.id, dropped, "more remarks than are shown");
        }
        let mut unshown = 0;
        let mut remarks = (remarks.into_iter())
            .map(|remark| {
                let text = self.hosted.text(remarks::clean(remark.text))?;
                let (places, more, dropped) = remarks::placed(remark.level, remark.places);
                unshown += dropped;
                Ok(Remark {
                    level: remark.level,
                    text,
                    places,
                    more,
                    asks: remark.asks && about.is_some(),
                    layers: false,
                })
            })
            .collect::<Result<Vec<_>, String>>()
            .map_err(|reason| failed(&reason))?;
        let time = started.elapsed();
        let started = Instant::now();
        let made = MadeOf {
            id: self.decl.id.clone(),
            format: self.decl.name.clone(),
            bytes: bytes.len() as u64,
            hash: sha256(&bytes),
            hash_time: started.elapsed(),
            time,
            lines: matches!(self.decl.gives, Gives::Pdf { lines: true, .. }),
        };
        // The source goes before the PDF is read, which takes memory of its own.
        drop(bytes);
        let document = Document::open_made_guarded(given.whole(), made, guard)
            .map_err(|error| ifpdf_view_document::refused(&error, guard))
            .map_err(|refused| JobError::Failed(self.no_pdf(name, &refused)))?;
        let boxes = |page| guarded(|| render.boxes(&document, page)).ok();
        let pages = document.page_count();
        unshown += remarks::drop_unshown(&mut remarks, pages, boxes, || stop.is_stopped())
            .ok_or(JobError::Stopped)?;
        if unshown > 0 {
            tracing::warn!(format = %self.decl.id, dropped = unshown, "places of remarks no page shows");
        }
        let beside = MadeBeside {
            remarks,
            answer,
            about,
            reader: None,
        };
        Ok((document, beside))
    }

    /// The error of a making of the file `name` that `end` ended, `over` where the guest would have
    /// given more than a PDF may have ([`Given::over`]).
    fn unmade(&self, name: &str, end: End, over: bool, stop: &JobStop) -> JobError {
        match end {
            End::Canceled => self.canceled(stop),
            End::Broken(reason) if over => {
                let longest = u64::try_from(LONGEST_PDF).unwrap_or(u64::MAX);
                let refused = length_refused(longest.saturating_add(1), longest)
                    .map(|error| ifpdf_view_document::refused(&error, Guard::Off));
                JobError::Failed(match refused {
                    Some(refused) => self.no_pdf(name, &refused),
                    None => self.failed(&reason),
                })
            }
            End::Broken(reason) => JobError::Failed(self.failed(&reason)),
        }
    }

    /// The question about a file it made a PDF of, `about` as the making gave it, for the `draft`;
    /// none where nothing is asked, its extension off, stopped or failing.
    pub(crate) fn question(
        &self,
        session: &crate::Session,
        about: Value,
        draft: Option<wire::Draft>,
    ) -> Option<crate::FileQuestion> {
        self.hosted.file_question(session, about, draft)
    }

    /// The error of the file `name` whose PDF cannot be opened.
    fn no_pdf(&self, name: &str, refused: &NotOpened) -> Error {
        Error::new("format.pdf")
            .arg("name", name)
            .arg("format", &self.decl.name)
            .arg("reason", &refused.reason)
            .arg("code", refused.code)
            .arg("why", refused.why)
    }

    /// The error of a file the reader failed on.
    fn failed(&self, reason: &str) -> Error {
        Error::new("format.failed")
            .arg("format", &self.decl.name)
            .arg("reason", reason)
    }
}

/// How a call of a reader ended without its answer: canceled, the file not at fault, or the file
/// broken, with the reason ([`End::broken`]).
enum End {
    Canceled,
    Broken(String),
}

impl End {
    /// The file broken for `reason`, which may be the reader's own words ([`wire::cut_reason`]).
    fn broken(reason: impl AsRef<str>) -> End {
        End::Broken(wire::cut_reason(reason.as_ref()))
    }
}

/// Why a reader failed, in its own words: the failure's argument `reason`, else the whole failure.
fn reason_of(failure: &wire::Failure) -> String {
    (failure.args.iter())
        .find(|(name, _)| name == "reason")
        .map_or_else(|| failure.to_string(), |(_, value)| value.clone())
}

/// A draw refused for `error`.
fn refused_draw(error: Error) -> FormatError {
    FormatError::Refused {
        code: error.code,
        args: error.args,
    }
}

/// The error of a file beside the opened one that is not the one the document was described with.
fn lost_error((code, name, reason): (&'static str, String, String)) -> Error {
    match code {
        wire::REFUSED => Error::new("beside.refused")
            .arg("name", name)
            .arg("reason", reason),
        _ => Error::new("beside.changed").arg("name", name),
    }
}

/// What a document of pages is described anew with.
#[derive(Clone, Default)]
pub(crate) struct Again {
    pub answer: Option<Value>,
    /// The numbers of the files added, and the paths of those picked since, which have none yet.
    pub added: Vec<u32>,
    pub picked: Vec<PathBuf>,
}

/// A file open by its format's reader, as one description of it has it.
pub(crate) struct ReaderFile {
    format: Format,
    bytes: Arc<Vec<u8>>,
    opened: Opened,
    /// The SHA-256 of the file, and that with its reader ([`format_hash`]).
    hashes: [[u8; 32]; 2],
    hash_time: Duration,
    pages: Vec<FormatPage>,
    inks: Vec<FormatInk>,
    /// What the reader put into [`wire::Sheets::about`].
    about: Option<Value>,
    /// The person's answer it was described by ([`wire::Effect::RemakeFile`]).
    answer: Option<Value>,
    /// The files of the document, over its reloads and openings again.
    roll: Arc<Roll>,
    /// The numbers of those the person added, as they were added.
    added: Vec<u32>,
    folders: Arc<Folders>,
    /// What the first `Describe` asked of the files beside, and was told.
    snapshot: Snapshot,
    /// The number of this description.
    number: u64,
    /// Its instances, of the session's.
    share: Arc<Share>,
    /// A drawing was refused for a file beside that is another now, or because an instance described
    /// another document: the words send the person to the reload, so it finds the document changed,
    /// whatever the disk says by then. Never taken back: another window may stand refused still.
    outdated: AtomicBool,
}

/// What an instance told of the file.
struct Described {
    pages: Vec<FormatPage>,
    inks: Vec<FormatInk>,
    about: Option<Value>,
}

impl ReaderFile {
    /// The extension whose reader described it.
    pub(crate) fn extension(&self) -> &str {
        self.format.extension()
    }

    /// The name of its format ([`wire::FormatDecl::id`]).
    pub(crate) fn format_id(&self) -> &str {
        &self.format.decl.id
    }

    pub(crate) fn answer(&self) -> Option<&Value> {
        self.answer.as_ref()
    }

    /// Whether `other` is of the same opening as this one: described by another answer, or with other
    /// files added.
    pub(crate) fn is_of(&self, other: &ReaderFile) -> bool {
        Arc::ptr_eq(&self.share, &other.share)
    }

    /// The numbers of the files the person added, as they were added.
    pub(crate) fn added(&self) -> &[u32] {
        &self.added
    }

    /// The endings and the name of its format.
    pub(crate) fn of_format(&self) -> (&[String], &str) {
        (&self.format.decl.extensions, &self.format.decl.name)
    }

    /// Why no file named `name` is added to it, by its ending.
    pub(crate) fn refuses_ending(&self, name: &str) -> Option<Error> {
        let refused = || {
            Error::new("beside.kind")
                .arg("name", name)
                .arg("format", &self.format.decl.name)
        };
        (!self.format.names(name)).then(refused)
    }

    /// The same file described anew as `again` has it, its instances asked and nothing of it read: the
    /// light way of an opening. Where files were added or taken away those beside are looked at anew.
    pub(crate) fn again(
        &self,
        again: Again,
        stop: &JobStop,
    ) -> Result<(Document, MadeBeside), JobError> {
        if let Some(error) = self.format.hosted.refusal() {
            return Err(JobError::Failed(error));
        }
        let Again {
            answer,
            mut added,
            picked,
        } = again;
        for path in &picked {
            if added.len() + 2 > FILES_MOST {
                let error = Error::new("beside.many").arg("number", FILES_MOST);
                return Err(JobError::Failed(error));
            }
            let mut calls = Calls::first(self.files(), (&self.roll, &added), &self.folders);
            let number = calls.picked(path, &|| stop.is_stopped());
            drop(calls);
            added.push(number.map_err(|refused| match refused {
                Picked::Stopped => self.format.canceled(stop),
                Picked::No(error) => JobError::Failed(error),
            })?);
        }
        let looks = added != self.added;
        let file = ReaderFile {
            format: self.format.clone(),
            bytes: Arc::clone(&self.bytes),
            opened: self.opened.clone(),
            hashes: self.hashes,
            hash_time: Duration::ZERO,
            pages: Vec::new(),
            inks: Vec::new(),
            about: None,
            answer,
            roll: Arc::clone(&self.roll),
            added,
            folders: Arc::clone(&self.folders),
            snapshot: self.snapshot.clone(),
            number: self.share.describes(),
            share: Arc::clone(&self.share),
            outdated: AtomicBool::new(!looks && self.outdated.load(Ordering::Acquire)),
        };
        file.describe(looks, stop)
    }

    fn files(&self) -> (&Opened, &[String]) {
        (&self.opened, &self.format.decl.extensions)
    }

    /// The questions of a call by what was described.
    fn first(&self) -> Calls<'_> {
        Calls::first(self.files(), (&self.roll, &self.added), &self.folders)
    }

    fn later(&self) -> Calls<'_> {
        Calls::later(self.files(), &self.roll, &self.folders, &self.snapshot)
    }

    /// The document of this file, described by one instance. `anew`: the files beside are looked at, in
    /// place of what an earlier description was told.
    fn describe(mut self, anew: bool, stop: &JobStop) -> Result<(Document, MadeBeside), JobError> {
        let cancel = Cancel::new();
        let flag = cancel.clone();
        stop.on_stop(move || flag.cancel());
        let share = Arc::clone(&self.share);
        let first = || {
            // No drawing by this description has been yet that could have broken it.
            let ends = |_: Option<&str>| {
                let refused = self.format.hosted.refusal().is_some();
                (canceled(&cancel) || refused).then_some((End::Canceled, None))
            };
            let mut place = share.take(self.number, true, ends)?;
            let mut calls = match anew {
                true => self.first(),
                false => self.later(),
            };
            let guest = place.guest.take();
            let (guest, told) = self.tell(guest, &mut calls, &cancel)?;
            (place.guest, place.told) = (Some(guest), self.number);
            Ok((told, anew.then(|| calls.taken())))
        };
        let (told, snapshot) = match first() {
            Ok(told) => told,
            Err((End::Canceled, _)) => return Err(self.format.canceled(stop)),
            Err((_, Some(lost))) => return Err(JobError::Failed(lost_error(lost))),
            Err((End::Broken(reason), None)) => {
                return Err(JobError::Failed(self.format.failed(&reason)));
            }
        };
        (self.pages, self.inks, self.about) = (told.pages, told.inks, told.about);
        self.snapshot = snapshot.unwrap_or(self.snapshot);
        let length = self.bytes.len() as u64;
        let ([file_hash, by_reader], hash_time) = (self.hashes, self.hash_time);
        let hash = pages_hash(by_reader, &self.key());
        let file = Arc::new(self);
        let beside = MadeBeside {
            reader: Some(Arc::clone(&file)),
            about: file.about.clone(),
            ..MadeBeside::default()
        };
        let document = Document::of_format(file, length, file_hash, hash, hash_time);
        Ok((document, beside))
    }

    /// What the pictures are kept by beside the opened file and its reader.
    fn key(&self) -> String {
        let pages = self.pages.iter().map(|page| {
            serde_json::json!([
                page.name,
                page.size,
                page.bleed,
                page.trim,
                page.inks,
                page.anchor
            ])
        });
        let inks = self
            .inks
            .iter()
            .map(|ink| serde_json::json!([ink.name, ink.cmyk]));
        serde_json::json!({
            "pages": pages.collect::<Vec<_>>(),
            "inks": inks.collect::<Vec<_>>(),
            "answer": self.answer,
            "files": self.snapshot.key(),
        })
        .to_string()
    }

    /// Tells `guest`, or a new instance, `Describe`, and checks its answer. A file lost since the
    /// document was described ends it, whatever the reader makes of it.
    #[allow(clippy::type_complexity)]
    fn tell<'c>(
        &'c self,
        guest: Option<Box<dyn Guest>>,
        calls: &mut Calls<'c>,
        cancel: &Cancel,
    ) -> Result<(Box<dyn Guest>, Described), (End, Option<(&'static str, String, String)>)> {
        let broken = |reason: String| (End::broken(reason), None);
        let mut guest = match guest {
            Some(guest) => guest,
            None => catch_unwind(AssertUnwindSafe(|| (self.format.make)()))
                .map_err(|payload| broken(panic_message(payload.as_ref())))?,
        };
        let request = wire::Request::Describe {
            format: self.format.decl.id.clone(),
            length: self.bytes.len() as u64,
            answer: self.answer.clone(),
        };
        let mut reach = FileReach::new(&self.format.hosted, &self.bytes, cancel);
        let empty = self.first();
        reach.beside = Some(std::mem::replace(calls, empty));
        let response = reach.call(guest.as_mut(), request);
        if let Some(asked) = reach.beside.take() {
            *calls = asked;
        }
        let lost = calls.lost.take();
        match response {
            Err(End::Canceled) => Err((End::Canceled, None)),
            _ if lost.is_some() => {
                self.outdated.store(true, Ordering::Release);
                Err((End::broken("a file beside is another"), lost))
            }
            Err(end) => Err((end, None)),
            Ok(response) => Ok((guest, described(response).map_err(broken)?)),
        }
    }

    /// Why nothing is asked of the file's reader now: its extension off or stopped, the file
    /// broken.
    fn refusal(&self, broken: Option<&str>) -> Option<FormatError> {
        let failed = || Some(self.format.failed(broken?));
        (self.format.hosted.refusal())
            .or_else(failed)
            .map(refused_draw)
    }

    /// An instance told `Describe`: one of the file's at rest, else a new one, else the next one
    /// free ([`Share::take`]). A new one that does not start is no fault of a file described once,
    /// but of what is around it, its memory first: another instance of the file draws, and with
    /// none this draw alone fails.
    fn take(&self, cancel: &Cancel) -> Result<Place<'_>, FormatError> {
        let ends = |broken: Option<&str>| {
            let canceled = || canceled(cancel).then_some(FormatError::Canceled);
            self.refusal(broken).or_else(canceled)
        };
        loop {
            let mut place =
                (self.share.take(self.number, false, ends)).inspect_err(|_| self.release())?;
            if place.guest.is_some() && place.told == self.number {
                return Ok(place);
            }
            let guest = place.guest.take();
            match self.tell(guest, &mut self.later(), cancel) {
                Ok((guest, told)) if told.pages == self.pages && told.inks == self.inks => {
                    (place.guest, place.told) = (Some(guest), self.number);
                    return Ok(place);
                }
                // Its plates would not fit what the pictures are kept by. The next one may describe
                // all again.
                Ok(_) => {
                    tracing::info!("another instance described other pages or inks");
                    self.outdated.store(true, Ordering::Release);
                    return Err(refused_draw(Error::new("format.differs")));
                }
                Err((_, Some(lost))) => return Err(refused_draw(lost_error(lost))),
                Err((End::Broken(reason), None)) => {
                    let format = &self.format.decl.id;
                    tracing::warn!(%format, %reason, "another instance of a reader did not start");
                    if !place.unstarted() {
                        return Err(refused_draw(self.format.failed(&reason)));
                    }
                }
                Err((End::Canceled, None)) => return Err(self.end(End::Canceled)),
            }
        }
    }

    /// Why the file is broken as this description has it.
    fn broken(&self) -> Option<String> {
        self.share.broken(self.number)
    }

    /// The error of a call that ended so; a broken file is marked, the first reason kept. A call
    /// ended because the extension went off is refused for that, not canceled.
    fn end(&self, end: End) -> FormatError {
        if let End::Broken(reason) = end
            && self.share.breaks(self.number, &reason)
        {
            let format = &self.format.decl.id;
            tracing::warn!(%format, %reason, "a format's reader failed");
        }
        self.release();
        (self.refusal(self.broken().as_deref())).unwrap_or(FormatError::Canceled)
    }
}

impl FormatFile for ReaderFile {
    fn format(&self) -> &str {
        &self.format.decl.name
    }

    fn extension(&self) -> &str {
        self.format.extension()
    }

    fn pages(&self) -> &[FormatPage] {
        &self.pages
    }

    fn inks(&self) -> &[FormatInk] {
        &self.inks
    }

    fn at_once(&self) -> usize {
        self.share.most()
    }

    fn turns(&self) -> bool {
        self.format.decl.turns
    }

    fn stands(&self, stop: &Cancel) -> bool {
        let mut calls = self.first();
        // A reload of a broken one is a new try, though nothing on the disk changed.
        let outdated = self.outdated.load(Ordering::Acquire) || self.broken().is_some();
        !outdated && calls.stands(&self.snapshot, &|| canceled(stop))
    }

    fn release(&self) {
        if self.format.refusal().is_some() {
            self.share.rest(None);
        } else if self.broken().is_some() {
            // A late failure of a former description leaves the next one's.
            self.share.rest(Some(self.number));
        }
    }

    fn draw(
        &self,
        page: usize,
        ppi: u32,
        tilt: Tilt,
        region: [u32; 4],
        cancel: &Cancel,
    ) -> Result<Vec<Vec<u8>>, FormatError> {
        let inks = (page.checked_sub(1))
            .and_then(|index| self.pages.get(index))
            .map_or(&[][..], |page| &page.inks);
        let mut place = self.take(cancel)?;
        let Some(guest) = &mut place.guest else {
            return Err(FormatError::Canceled);
        };
        let [left, top, right, bottom] = region.map(|v| usize::try_from(v).unwrap_or(usize::MAX));
        let samples = right.saturating_sub(left) * bottom.saturating_sub(top);
        let mut reach = FileReach::new(&self.format.hosted, &self.bytes, cancel);
        (reach.inks, reach.samples) = (inks, samples);
        reach.beside = Some(self.later());
        reach.plates = vec![None; inks.len()];
        let request = wire::Request::Draw {
            format: self.format.decl.id.clone(),
            page,
            ppi,
            region,
            inks: self.inks.len(),
            turn: tilt.degrees(),
        };
        let drawn = (reach.call(guest.as_mut(), request)).and_then(|response| {
            match (response, reach.plates()) {
                (wire::Response::Done, Some(plates)) => Ok(plates),
                (wire::Response::Done, None) => Err(End::broken("a plate is missing")),
                _ => Err(End::broken("an answer out of place to `draw`")),
            }
        });
        let lost = reach.beside.take().and_then(|calls| calls.lost);
        if let Some(lost) = lost.filter(|_| !matches!(drawn, Err(End::Canceled))) {
            self.outdated.store(true, Ordering::Release);
            return Err(refused_draw(lost_error(lost)));
        }
        drawn.map_err(|end| {
            // A trapped instance answers no more, and a canceled one was stopped halfway.
            place.guest = None;
            self.end(end)
        })
    }
}

/// Whether a call is to end, for any thread of the extension ([`wire::Stopped`]): a look sets the
/// flag where the job's cancel is set, or the extension is off or stopped. Once set it stays, so an
/// answer of an extension switched off and on again meanwhile, its work perhaps ended halfway, is not
/// taken. Set too as the call ends, for the threads that still compute: not the cancel, by which every
/// failure would read as canceled.
struct CallStop {
    set: AtomicBool,
    cancel: Cancel,
    hosted: Arc<Hosted>,
}

impl CallStop {
    fn look(&self) -> bool {
        if self.is() {
            return true;
        }
        let ends = canceled(&self.cancel) || self.hosted.refuses();
        if ends {
            self.set();
        }
        ends
    }

    /// Whether a look has set it, with no new look.
    fn is(&self) -> bool {
        self.set.load(Ordering::Acquire)
    }

    fn set(&self) {
        self.set.store(true, Ordering::Release);
    }
}

/// The PDF as it is given, part after part.
#[derive(Default)]
struct Given {
    bytes: Vec<u8>,
    /// The most bytes it may have.
    most: usize,
    /// The guest would have gone over it.
    over: bool,
}

impl Given {
    fn within(most: usize) -> Given {
        Given {
            most,
            ..Given::default()
        }
    }

    /// Takes a part, or says why the call ends here.
    fn take(&mut self, part: &[u8]) -> Result<(), String> {
        if part.len() > READ_MAX as usize {
            return Err(format!("a part of {} bytes, over {READ_MAX}", part.len()));
        }
        let whole = self.bytes.len().saturating_add(part.len());
        if whole > self.most {
            self.over = true;
            return Err(format!("a PDF of over {} bytes", self.most));
        }
        if self.bytes.try_reserve(part.len()).is_err() {
            return Err(format!("no memory for a PDF of {whole} bytes"));
        }
        self.bytes.extend_from_slice(part);
        Ok(())
    }

    /// Its bytes, slack over an eighth of them given back: by a copy, for the allocator may keep a
    /// block it is asked to shrink as it is. Where
    /// there is no memory for the copy the slack stays.
    fn whole(self) -> Vec<u8> {
        let given = self.bytes;
        let mut exact = Vec::new();
        let slack = given.capacity() - given.len() > given.len() / 8;
        if !slack || exact.try_reserve_exact(given.len()).is_err() {
            return given;
        }
        exact.extend_from_slice(&given);
        exact
    }
}

/// What a reader reaches during a call: the file's bytes, the plates or the PDF it hands over, its
/// extension's settings, and the call's stop, looked at in every call.
struct FileReach<'c> {
    stop: Arc<CallStop>,
    bytes: &'c [u8],
    /// The inks of the page drawn, the bytes of a plate, and the plates handed over; none while it
    /// describes.
    inks: &'c [usize],
    samples: usize,
    plates: Vec<Option<Vec<u8>>>,
    /// The extension's settings as the opening began, while it is asked for a PDF or about one: such a
    /// call alone may ask for them, and look at the stop from any thread.
    settings: Option<&'c Value>,
    /// The PDF, while it is made.
    given: Option<Given>,
    /// The files beside the opened one, where the call may ask of them.
    beside: Option<Calls<'c>>,
    /// Why the call ends here: a limit gone over.
    broken: Option<String>,
}

impl Drop for FileReach<'_> {
    fn drop(&mut self) {
        self.stop.set();
    }
}

impl<'c> FileReach<'c> {
    fn new(hosted: &Arc<Hosted>, bytes: &'c [u8], cancel: &Cancel) -> Self {
        FileReach {
            stop: Arc::new(CallStop {
                set: AtomicBool::new(false),
                cancel: cancel.clone(),
                hosted: Arc::clone(hosted),
            }),
            bytes,
            inks: &[],
            samples: 0,
            plates: Vec::new(),
            settings: None,
            given: None,
            beside: None,
            broken: None,
        }
    }

    /// One request to `guest` ([`FileReach::answer`]), its failure a fault of the file.
    fn call(
        &mut self,
        guest: &mut dyn Guest,
        request: wire::Request,
    ) -> Result<wire::Response, End> {
        self.answer(guest, request)?
            .map_err(|failure| End::broken(reason_of(&failure)))
    }

    /// One request to `guest`: its answer or its failure, or how the call ended. A cancel is no fault
    /// of the file, whatever the guest made of it; one that comes too late changes no answer.
    fn answer(
        &mut self,
        guest: &mut dyn Guest,
        request: wire::Request,
    ) -> Result<Result<wire::Response, wire::Failure>, End> {
        let cancel = self.stop.cancel.clone();
        if canceled(&cancel) {
            return Err(End::Canceled);
        }
        let outcome = catch_unwind(AssertUnwindSafe(|| guest.handle(self, request)));
        if let Some(reason) = self.broken.take() {
            return Err(End::broken(reason));
        }
        match outcome {
            _ if self.stop.is() => Err(End::Canceled),
            Ok(Ok(response)) => Ok(Ok(response)),
            _ if canceled(&cancel) => Err(End::Canceled),
            Ok(Err(failure)) => Ok(Err(failure)),
            Err(payload) => Err(End::broken(panic_message(payload.as_ref()))),
        }
    }

    /// The plates handed over, in the order of the page's inks; none where one is missing.
    fn plates(&mut self) -> Option<Vec<Vec<u8>>> {
        std::mem::take(&mut self.plates).into_iter().collect()
    }

    /// The failure that ends the call.
    fn ended(&self) -> wire::Failure {
        let reason = self.broken.as_deref().unwrap_or("canceled");
        wire::Failure::new(wire::ENDED).arg("reason", reason)
    }

    /// Refuses a call that has ended.
    fn goes_on(&mut self) -> Result<(), wire::Failure> {
        let ends = self.stop.look();
        match self.broken.is_some() || ends {
            true => Err(self.ended()),
            false => Ok(()),
        }
    }
}

impl FileReach<'_> {
    /// The failure of a question or a reading of the files beside.
    fn ends(&self, ends: Ends) -> wire::Failure {
        match ends {
            Ends::Stopped => self.ended(),
            Ends::No(reason) => no(reason),
            Ends::Lost(code, reason) => wire::Failure::new(code).arg("reason", reason),
        }
    }
}

/// A failure of the reader's own call, which goes on.
fn no(reason: impl std::fmt::Display) -> wire::Failure {
    wire::Failure::new("extension.failed").arg("reason", reason)
}

impl Reach for FileReach<'_> {
    fn ask(&mut self, query: wire::Query) -> Result<wire::Answer, wire::Failure> {
        self.goes_on()?;
        match (query, self.settings) {
            (wire::Query::Canceled, _) => Ok(wire::Answer::Canceled(false)),
            (wire::Query::Settings, Some(settings)) => Ok(wire::Answer::Settings(settings.clone())),
            (
                query @ (wire::Query::FilesBeside
                | wire::Query::FileOf { .. }
                | wire::Query::FileNamed { .. }),
                _,
            ) if let Some(calls) = &mut self.beside => {
                let stop = Arc::clone(&self.stop);
                (calls.ask(query, &|| stop.look())).map_err(|ends| self.ends(ends))
            }
            _ => Err(no("a format's reader asks for no window")),
        }
    }

    fn read(&mut self, file: u32, at: u64, length: u32) -> Result<Vec<u8>, wire::Failure> {
        self.goes_on()?;
        if length > READ_MAX {
            return Err(no(format!("a read of {length} bytes, over {READ_MAX}")));
        }
        if file != 0 {
            let Some(calls) = &mut self.beside else {
                return Err(no(format!("no file {file}")));
            };
            let stop = Arc::clone(&self.stop);
            let read = calls.read(file, at, length, &|| stop.look());
            return read.map_err(|ends| self.ends(ends));
        }
        let part = usize::try_from(at).ok().and_then(|from| {
            let to = from.checked_add(usize::try_from(length).ok()?)?;
            self.bytes.get(from..to)
        });
        part.map(<[u8]>::to_vec).ok_or_else(|| {
            let whole = self.bytes.len();
            no(format!("{length} bytes at {at} of a file of {whole}"))
        })
    }

    fn plate(&mut self, ink: u32, samples: Vec<u8>) -> Result<(), wire::Failure> {
        self.goes_on()?;
        let place = usize::try_from(ink)
            .ok()
            .and_then(|ink| self.inks.iter().position(|own| *own == ink));
        let wrong = match place.and_then(|place| self.plates.get_mut(place)) {
            None => format!("a plate of the ink {ink}, which the page has not"),
            Some(Some(_)) => format!("a second plate of the ink {ink}"),
            Some(None) if samples.len() != self.samples => {
                format!("a plate of {} samples of {}", samples.len(), self.samples)
            }
            Some(held) => {
                *held = Some(samples);
                return Ok(());
            }
        };
        self.broken = Some(wrong);
        Err(self.ended())
    }

    fn give(&mut self, bytes: &[u8]) -> Result<(), wire::Failure> {
        self.goes_on()?;
        let Some(given) = &mut self.given else {
            return Err(no("no PDF in this call"));
        };
        given.take(bytes).map_err(|reason| {
            self.broken = Some(reason);
            self.ended()
        })
    }

    fn stopped(&self) -> wire::Stopped {
        if self.settings.is_none() {
            return wire::Stopped::never();
        }
        let stop = Arc::clone(&self.stop);
        wire::Stopped::new(Arc::new(move || stop.look()))
    }
}

/// The pages and inks a reader described, under the limits, or what is over them.
fn described(response: wire::Response) -> Result<Described, String> {
    let wire::Response::Described(wire::Described::Pages(sheets)) = response else {
        return Err("an answer out of place to `describe`".to_string());
    };
    let wire::Sheets { pages, inks, about } = sheets;
    let long = |about: &Value| about.to_string().len() > wire::SHEETS_ABOUT_MAX;
    if about.as_ref().is_some_and(long) {
        return Err("what it tells about the file is over 64 KiB".to_string());
    }
    if !(1..=PAGES_MAX).contains(&pages.len()) {
        return Err(format!("{} pages, not 1 to {PAGES_MAX}", pages.len()));
    }
    if !(1..=INKS_MAX).contains(&inks.len()) {
        return Err(format!("{} inks, not 1 to {INKS_MAX}", inks.len()));
    }
    for (index, ink) in inks.iter().enumerate() {
        // `All` and `None` are no colorants of their own (ISO 32000-2:2020, 8.6.6.4).
        if !is_name(&ink.name) || matches!(ink.name.as_str(), "All" | "None") {
            return Err(format!("the ink {index} has no name an ink may have"));
        }
        if inks.iter().take(index).any(|other| other.name == ink.name) {
            return Err(format!("two inks named “{}”", ink.name));
        }
    }
    let pages = (pages.into_iter().enumerate())
        .map(|(index, sheet)| {
            page_of(sheet, inks.len()).map_err(|e| format!("page {}: {e}", index + 1))
        })
        .collect::<Result<_, _>>()?;
    let inks = (inks.into_iter())
        .map(|ink| FormatInk {
            name: ink.name,
            cmyk: ink.cmyk,
        })
        .collect();
    Ok(Described { pages, inks, about })
}

/// A page described, of a file of `inks` inks.
fn page_of(sheet: wire::Sheet, inks: usize) -> Result<FormatPage, String> {
    if !(sheet.name.as_deref()).is_none_or(is_name) {
        return Err("a name that is none".to_string());
    }
    let side = |side: &f64| side.is_finite() && (SIDE_MIN..=SIDE_MAX).contains(side);
    if !sheet.size.iter().all(side) {
        return Err(format!("its size is {:?} pt", sheet.size));
    }
    let whole = |rect: &[f64; 4]| {
        let [left, top, right, bottom] = rect;
        let near = |v: &f64| v.is_finite() && v.abs() <= SIDE_MAX;
        rect.iter().all(near) && left <= right && top <= bottom
    };
    if let Some(rect) = [&sheet.bleed, &sheet.trim]
        .into_iter()
        .flatten()
        .find(|rect| !whole(rect))
    {
        return Err(format!("a box of {rect:?} pt"));
    }
    let near = |at: &f64| at.is_finite() && at.abs() <= SIDE_MAX;
    if !sheet.anchor.iter().all(near) {
        return Err(format!("its anchor is {:?} pt", sheet.anchor));
    }
    let mut places = Vec::with_capacity(sheet.inks.len().min(inks));
    for ink in sheet.inks {
        let place = usize::try_from(ink).unwrap_or(usize::MAX);
        if place >= inks || places.contains(&place) {
            return Err(format!("the ink {ink} twice, or no ink of the file"));
        }
        places.push(place);
    }
    Ok(FormatPage {
        name: sheet.name,
        size: sheet.size,
        bleed: sheet.bleed,
        trim: sheet.trim,
        inks: places,
        anchor: sheet.anchor,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guest::{built_in_hosted, formats_of};
    use ifpdf_view_drawing::EngineRender;

    type Answer = Result<wire::Response, wire::Failure>;
    type Says = Arc<dyn Fn(&mut dyn Reach) -> Answer + Send + Sync>;

    /// A guest with one format that is asked about PDFs, and what it answers.
    struct Asked(Says);

    impl Guest for Asked {
        fn declare(&self) -> wire::Declaration {
            let mut one = format("test.one", &["one"], &[]);
            one.gives = Gives::Pdf {
                from_pdf: true,
                lines: false,
            };
            wire::Declaration {
                about: wire::About {
                    id: "test".to_string(),
                    ..Default::default()
                },
                formats: vec![one],
                ..Default::default()
            }
        }

        fn handle(&mut self, reach: &mut dyn Reach, _: wire::Request) -> Answer {
            (self.0)(reach)
        }
    }

    fn says(answer: impl Fn(&mut dyn Reach) -> Answer + Send + Sync + 'static) -> Format {
        let answer: Says = Arc::new(answer);
        let make: GuestMaker = Arc::new(move || Box::new(Asked(Arc::clone(&answer))));
        let (hosted, declaration) = built_in_hosted(make());
        (formats_of(&hosted, &declaration, &make).next()).expect("its format")
    }

    /// the PDF an extension makes is opened with the protection against PDF
    /// bombs the opening began with.
    #[test]
    fn a_made_pdf_takes_the_protection_of_its_opening() {
        let format = says(|reach| {
            reach.give(&ifpdf_view_document::testing::many_entries_pdf())?;
            Ok(wire::Response::Made {
                remarks: Vec::new(),
                about: None,
            })
        });
        let [on, off] = [Guard::On, Guard::Off].map(|guard| {
            let bytes = Arc::new(b"one".to_vec());
            let given = (&Value::Null, None, guard);
            let stop = JobStop::new();
            let opened = Opened {
                path: "a.one".into(),
                length: 3,
                modified: None,
            };
            let beside = (&opened, &Arc::default());
            (format.make("a.one", bytes, beside, given, &EngineRender, &stop))
                .map(|(document, _)| document.page_count())
                .map_err(|error| error.to_error().code)
        });
        assert_eq!((on, off), (Err("format.pdf"), Ok(1)));
    }

    /// the part that takes a PDF over its bound is refused as it comes, nothing of it kept, and
    /// the call ends there, whatever the guest answers.
    #[test]
    fn a_pdf_over_the_bound_ends_the_call() {
        let format = says(|reach| {
            assert_eq!(reach.give(&[1; 1024]), Ok(()));
            assert!(reach.give(&[2]).is_err());
            assert!(reach.read(0, 0, 1).is_err(), "the call is over");
            Ok(wire::Response::Made {
                remarks: Vec::new(),
                about: None,
            })
        });
        let mut reach = FileReach::new(&format.hosted, b"one", &Cancel::new());
        reach.given = Some(Given::within(1024));
        let request = wire::Request::Make {
            format: format.decl.id.clone(),
            length: 3,
            answer: None,
        };
        let outcome = reach.answer((format.make)().as_mut(), request);
        let given = reach.given.take().expect("the PDF");
        assert_eq!(given.bytes, [1; 1024]);
        let end = outcome.expect_err("the call ended");
        let error = (format.unmade("a.wrapped", end, given.over, &JobStop::new())).to_error();
        assert_eq!(error.code, "format.pdf");
        // The words for a file of that length, whoever made it.
        let words = length_refused(2, 1).expect("over the bound");
        assert_eq!(error.get("reason"), Some(&*words.to_string()));
        assert_eq!(error.get("why"), Some("large"), "no protection is at work");
    }

    /// a panic, an answer out of place and silence are a no. While the silent call runs the
    /// format is asked about no file, and once it is over it is again; a stop ends the wait.
    #[test]
    fn a_silent_format_is_not_asked_again() {
        // Long enough that no loaded machine comes near it: what ends such a call is its answer.
        const LONG: Duration = Duration::from_secs(60);
        let pdf = Arc::new(b"%PDF-1.7".to_vec());
        let takes = |format: &Format, limit, stop: &JobStop| {
            (format.takes_pdf(&pdf, &Value::Null, limit, stop)).map_err(|error| match error {
                JobError::Stopped => "stopped",
                _ => "failed",
            })
        };
        let never = JobStop::new();
        let yes = says(|_| Ok(wire::Response::TakesPdf(true)));
        assert_eq!(takes(&yes, LONG, &never), Ok(true));
        let panics = says(|_| panic!("the question breaks"));
        assert_eq!(takes(&panics, LONG, &never), Ok(false));
        let other = says(|_| Ok(wire::Response::Done));
        assert_eq!(takes(&other, LONG, &never), Ok(false));

        let holds = Arc::new(AtomicBool::new(true));
        let held = Arc::clone(&holds);
        let (began, begins) = mpsc::channel();
        let began = Mutex::new(began);
        let silent = says(move |_| {
            let _ = began.lock().unwrap().send(());
            while held.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(1));
            }
            Ok(wire::Response::TakesPdf(true))
        });
        let is_asked = |format: &Format| asked(&[format], "a.one", &pdf).is_some();
        // A stop ends the wait at once and leaves the format as it was.
        let stop = JobStop::new();
        std::thread::scope(|scope| {
            let stop = &stop;
            scope.spawn(move || {
                begins.recv().expect("the call begins");
                stop.stop();
            });
            assert_eq!(takes(&silent, LONG, stop), Err("stopped"));
        });
        assert!(is_asked(&silent));

        let started = Instant::now();
        let limit = Duration::from_millis(50);
        assert_eq!(takes(&silent, limit, &never), Ok(false));
        assert!(started.elapsed() < LONG);
        assert!(!is_asked(&silent), "while its late call runs");
        assert!(!is_asked(&silent.clone()), "a clone is the same format");
        holds.store(false, Ordering::SeqCst);
        while !is_asked(&silent) {
            assert!(started.elapsed() < LONG, "asked again once it is over");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(takes(&silent, LONG, &never), Ok(true));
    }

    fn format(id: &str, extensions: &[&str], starts: &[(u32, &[u8])]) -> wire::FormatDecl {
        wire::FormatDecl {
            id: id.to_string(),
            name: id.to_string(),
            extensions: extensions.iter().map(|e| (*e).to_string()).collect(),
            starts: (starts.iter())
                .map(|(at, bytes)| wire::Start {
                    at: *at,
                    bytes: bytes.to_vec(),
                })
                .collect(),
            gives: wire::Gives::Pages,
            turns: false,
        }
    }

    /// the file each row's format is, over two formats, one told by its
    /// leading bytes at an offset, one by its extension alone.
    #[test]
    fn a_file_is_the_first_format_that_claims_it() {
        let bytes = format("a.bytes", &["sheet"], &[(0, b"SHEET"), (2, b"II")]);
        let named = format("a.named", &["sheet", "raw"], &[]);
        let later = format("a.later", &["raw"], &[(0, b"SHE")]);
        let all = [&named, &bytes, &later];
        type Row<'a> = (
            &'a str,
            &'a str,
            &'a [u8],
            &'a [&'a wire::FormatDecl],
            Option<usize>,
        );
        let feed = b"\n%PDF-1.7";
        let far = |at: usize| [vec![b' '; at], b"%PDF-1.7".to_vec()].concat();
        let (last, past) = (far(1023), far(1024));
        let rows: [Row<'_>; 13] = [
            ("no format registered", "a.sheet", b"SHEET 1", &[], None),
            ("a PDF named as a sheet", "a.sheet", b"%PDF-1.7", &all, None),
            ("its header after a feed", "a.sheet", feed, &all, None),
            ("so named as a PDF", "a.pdf", feed, &all, None),
            ("a header at 1023", "a.sheet", &last, &all, None),
            ("bytes past the window", "a.sheet", &past, &all, Some(0)),
            ("a sheet named as a PDF", "a.pdf", b"SHEET 1", &all, Some(1)),
            ("bytes at an offset", "a", b"xxII", &all, Some(1)),
            (
                "the first of two by bytes",
                "a",
                b"SHEET",
                &[&later, &bytes],
                Some(0),
            ),
            ("the name alone", "b.RAW", b"none", &all, Some(0)),
            (
                "the name of one told by bytes",
                "a.sheet",
                b"none",
                &[&bytes],
                None,
            ),
            ("no match", "a.txt", b"none", &all, None),
            ("no extension", "raw", b"none", &all, None),
        ];
        for (what, name, file, formats, expected) in rows {
            assert_eq!(
                claims(formats.iter().copied(), name, file),
                expected,
                "{what}"
            );
        }
    }

    /// of the files longer than a PDF may be, one a format
    /// claims by its head goes on, any other is refused; a head is read of those alone, at most
    /// 1 MiB.
    #[test]
    fn a_long_file_of_a_format_goes_on() {
        let longest = 1 << 40;
        let bound = Bound {
            longest,
            why: "memory",
        };
        let mut sheet = format("a.sheet", &[], &[(0, b"SHEET")]);
        let refused = |formats: &[&wire::FormatDecl], length, head: &[u8]| {
            let formats = formats.iter().copied();
            Format::length_refused(formats, "a.sheet", length, head, bound).is_some()
        };
        assert!(!refused(&[&sheet], longest + 1, b"SHEET 1"));
        assert!(refused(&[&sheet], longest + 1, b"%PDF-1.7"));
        assert!(refused(&[], longest + 1, b"SHEET 1"));
        assert!(!refused(&[], longest, b"%PDF-1.7"));

        let head = |formats: &[&wire::FormatDecl], length| {
            Format::head_length(formats.iter().copied(), length, longest)
        };
        assert_eq!(head(&[&sheet], longest), 0);
        assert_eq!(head(&[], longest + 1), 0);
        assert_eq!(head(&[&sheet], longest + 1), 1028);
        sheet.starts[0].at = u32::MAX;
        assert_eq!(head(&[&sheet], longest + 1), 1 << 20);
    }
}
