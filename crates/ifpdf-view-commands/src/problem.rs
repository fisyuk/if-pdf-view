//! Help › Report a Problem…: the report of a problem, its draft, its commands, its zip and its
//! sending to the report service.

pub mod listener;
pub mod send;
pub mod zip;

use std::any::Any;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Error;
use crate::extension::{Invocation, Registrar};
use crate::jobs::{Job, JobError, JobHandle, Jobs, Wake};
use crate::registry::{Command, CommandId, MenuId, MenuPlace, NoOutput, NoSettings, Spec};
use crate::session::open_files::write_whole;
use crate::session::{AppWindow, RunContext, Session, WindowId, WindowRequest};
use crate::timing::{Event, Timing, Value};
use crate::view::DocumentId;
use listener::{Lines, Listener, Shown, Taken};
use zip::{Method, Zip, ZipError};

/// The report service's limits, its "MB" and "KB" read as 10^6 and 10^3
/// bytes, the smaller reading, so View's limits hold under either.
pub mod limits {
    /// The report file, the `log` part of a sending and the saved zip alike: "a zip of at most
    /// 20 MB in all" (the contract's text on the report file); its logs go whole within it.
    pub const ZIP: usize = 20_000_000;
    /// `report.json` alone: "that one entry is at most 256 KB".
    pub const REPORT_JSON: usize = 256_000;
    /// One picture: 10 MB.
    pub const PICTURE: usize = 10_000_000;
    /// The pictures of one report.
    pub const PICTURES: usize = 5;
    /// The pixels of a picture on the clipboard that View has to turn into a PNG, View's own bound:
    /// checked before a buffer is made of them.
    pub const PIXELS: usize = 64_000_000;
    /// `report.json`'s `version`, in characters.
    pub const VERSION: usize = 64;
    /// `report.json`'s `system`, in characters.
    pub const SYSTEM: usize = 200;
}

/// `report.json`'s `format`.
pub const FORMAT: &str = "ifpdf-report/1";
/// The contract's `product` of View, the one without a service.
pub const PRODUCT: &str = "view";

/// `help.report`: Help › Report a Problem….
pub const HELP_REPORT: CommandId = CommandId::new("help.report");
/// `report.edit`: sets the draft's fields.
pub const REPORT_EDIT: CommandId = CommandId::new("report.edit");

/// The refusal of a snapshot that was not taken.
const NOT_TAKEN: &str = "report.snapshot";

/// `report.retake`: a new snapshot of the reported window.
pub const REPORT_RETAKE: CommandId = CommandId::new("report.retake");
/// `report.picture`: one of the person's pictures joins the draft.
pub const REPORT_PICTURE: CommandId = CommandId::new("report.picture");
/// `report.paste`: the picture on the clipboard joins the draft.
pub const REPORT_PASTE: CommandId = CommandId::new("report.paste");
/// `report.save`: the saved zip, the file for the site's upload page.
pub const REPORT_SAVE: CommandId = CommandId::new("report.save");
/// `report.send`: sends the report, or resumes the PDF's interrupted upload.
pub const REPORT_SEND: CommandId = CommandId::new("report.send");
/// `report.stop`: ends a sending of the report, or cancels the PDF's upload.
pub const REPORT_STOP: CommandId = CommandId::new("report.stop");

/// The type of a report (the contract's `type`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ReportKind {
    #[default]
    Bug,
    Feature,
    Question,
}

impl ReportKind {
    /// The contract's `type`.
    pub fn as_str(self) -> &'static str {
        match self {
            ReportKind::Bug => "bug",
            ReportKind::Feature => "feature",
            ReportKind::Question => "question",
        }
    }
}

/// A picture's kind, by its first bytes, whatever its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureKind {
    Png,
    Jpeg,
}

impl PictureKind {
    /// PNG's signature `89 50 4E 47 0D 0A 1A 0A` (ISO/IEC 15948:2004, 5.2), or a JPEG's SOI
    /// marker followed by another marker, `FF D8 FF` (ITU-T T.81, B.1.1.3 and B.2.1).
    pub fn of(bytes: &[u8]) -> Option<PictureKind> {
        if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
            Some(PictureKind::Png)
        } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            Some(PictureKind::Jpeg)
        } else {
            None
        }
    }

    /// The extension of its entry in the saved zip.
    pub fn extension(self) -> &'static str {
        match self {
            PictureKind::Png => "png",
            PictureKind::Jpeg => "jpg",
        }
    }

    /// Its media type, of its part in a sending.
    pub fn media_type(self) -> &'static str {
        match self {
            PictureKind::Png => "image/png",
            PictureKind::Jpeg => "image/jpeg",
        }
    }
}

/// Why no picture came from the clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoPicture {
    /// The clipboard holds neither a picture nor a file.
    None,
    /// It holds a copied file.
    File,
    /// It holds a picture that could not be read.
    Unread,
    /// The picture has over [`limits::PIXELS`] pixels.
    Pixels,
}

/// A picture of the person's, as read at `report.picture` or pasted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// Its file's name, without its folder; a pasted one's is made ([`pasted_name`]).
    pub name: String,
    pub kind: PictureKind,
    pub bytes: Arc<Vec<u8>>,
}

/// Where the report stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Idle,
    Sending,
    /// Stop came once the whole report was out: its answer is awaited, for the service may have it.
    ///
    Stopping,
    /// The service's number and the report's private link; `opens` when the link's origin is
    /// the service's or the page's.
    Sent {
        number: u64,
        link: String,
        opens: bool,
    },
    Failed(Error),
}

/// A report the service had taken when Stop came: its number and private link, as
/// [`State::Sent`]'s.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Late {
    pub number: u64,
    pub link: String,
    pub opens: bool,
}

/// Where the PDF's own upload stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Pdf {
    #[default]
    None,
    Uploading {
        part: u32,
        parts: u32,
    },
    Interrupted {
        received: u32,
        parts: u32,
        error: Error,
    },
    Received,
    Canceled,
    Failed(Error),
}

/// What `report.json` says of the program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    /// The contract's `product`.
    pub product: &'static str,
    /// `<version> (<build>, <commit 12>)`, the absent ones left out.
    pub version: String,
    /// The system, its version and the architecture.
    pub system: String,
}

impl Default for Facts {
    /// What the build knows: the crate's version and commit, the system's name without its
    /// version; the application gives its own (`Session::set_report_facts`).
    fn default() -> Facts {
        let commit = option_env!("IFPDF_VIEW_COMMIT").map(|commit| commit.chars().take(12));
        let version = match commit {
            Some(commit) => format!(
                "{} ({})",
                env!("CARGO_PKG_VERSION"),
                commit.collect::<String>()
            ),
            None => env!("CARGO_PKG_VERSION").to_string(),
        };
        let system = match std::env::consts::OS {
            "macos" => "macOS",
            "windows" => "Windows",
            "linux" => "Linux",
            other => other,
        };
        let arch = match std::env::consts::ARCH {
            "aarch64" => "arm64",
            "x86_64" => "x64",
            other => other,
        };
        Facts {
            product: PRODUCT,
            version,
            system: format!("{system}, {arch}"),
        }
    }
}

/// A sending's key and what it was sent for: the draft's `changes`, and the attached PDF's path
/// and size. The same of both takes the same key, for the service does not compare the contents.
/// The log grows between two sendings; that alone makes no new key, nor does closing the reported
/// window, which is not sent.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Keyed {
    key: send::Key,
    changes: u64,
    pdf: Option<(PathBuf, u64)>,
}

/// The draft of a report, one per application: it lives until it is Sent with the PDF
/// settled, or the quit; closing the window keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub kind: ReportKind,
    pub title: String,
    pub description: String,
    /// Whether the reported window's file goes, by its own upload: off at first, and off again
    /// whenever the reported window or its document changes.
    pub attach: bool,
    /// Whether the snapshot goes: on at first.
    pub snapshot: bool,
    /// The snapshot's PNG, once taken.
    pub shot: Option<Arc<Vec<u8>>>,
    pub pictures: Vec<Picture>,
    pub state: State,
    pub pdf: Pdf,
    /// The report Stop came too late for: shown until the next sending starts.
    pub late: Option<Late>,
    /// The last save's outcome, the file's name or the error, until the draft changes or a sending
    /// starts; the report's state is another matter.
    pub saved: Option<Result<String, Error>>,
    /// The last refusal of a picture, of a file or of a paste, until the person does something with
    /// the draft: what the program does to it, a snapshot or the clearing after Sent, leaves it.
    pub refusal: Option<Error>,
    /// The sendings begun so far: a picture asked of the clipboard before one is not added after it.
    sends: u64,
    /// The draft's changes so far: a `report.edit`, a picture, a snapshot, another reported window.
    changes: u64,
    /// The key of the last sending and what it was sent for; none before one, and none once the
    /// draft is cleared for the next report.
    keyed: Option<Keyed>,
    /// `changes` when `late` came, and at the command of the save `saved` is of.
    late_at: u64,
    saved_at: u64,
    reported: Option<WindowId>,
    document: Option<DocumentId>,
    /// The document the window showed when `shot` was taken; none with it, or with no picture.
    /// Not `document`, which moves on with the window.
    shot_of: Option<DocumentId>,
    facts: Facts,
}

impl Default for Draft {
    fn default() -> Draft {
        Draft {
            kind: ReportKind::Bug,
            title: String::new(),
            description: String::new(),
            attach: false,
            snapshot: true,
            shot: None,
            pictures: Vec::new(),
            state: State::Idle,
            pdf: Pdf::None,
            late: None,
            saved: None,
            refusal: None,
            sends: 0,
            changes: 0,
            keyed: None,
            late_at: 0,
            saved_at: 0,
            reported: None,
            document: None,
            shot_of: None,
            facts: Facts::default(),
        }
    }
}

impl Draft {
    /// The reported window: the one `help.report` ran for.
    pub fn reported(&self) -> Option<WindowId> {
        self.reported
    }

    /// What `report.json` says of the program.
    pub fn facts(&self) -> &Facts {
        &self.facts
    }

    /// Whether the draft is closed to edits: a sending, or a PDF upload not ended.
    pub fn busy(&self) -> bool {
        self.sending() || matches!(self.pdf, Pdf::Uploading { .. } | Pdf::Interrupted { .. })
    }

    /// Whether the report itself is under way: going out, or its answer awaited after a Stop.
    pub fn sending(&self) -> bool {
        matches!(self.state, State::Sending | State::Stopping)
    }

    /// Whether the service has the draft as it is now, by an answer that came after Stop: sent
    /// again it would be a second report.
    pub fn taken(&self) -> bool {
        self.late.is_some() && self.late_at == self.changes
    }

    /// Whether the draft as it is now is in a file: the last save went well and nothing changed
    /// since its command.
    pub fn is_saved(&self) -> bool {
        matches!(self.saved, Some(Ok(_))) && self.saved_at == self.changes
    }

    /// How many times the draft has changed: the same number is the same draft.
    pub(crate) fn changes(&self) -> u64 {
        self.changes
    }

    /// A picture asked of the clipboard at the sending `sends`, now come.
    fn take_pasted(&mut self, sends: u64, came: Result<Vec<u8>, NoPicture>) -> Result<(), Error> {
        if sends != self.sends {
            return Err(refused("", "late"));
        }
        let bytes = came.map_err(|why| match why {
            NoPicture::None => refused("", "none"),
            NoPicture::File => refused("", "file"),
            NoPicture::Unread => refused("", "paste"),
            NoPicture::Pixels => refused("", "pixels"),
        })?;
        if self.pictures.len() >= limits::PICTURES {
            return Err(refused("", "count"));
        }
        let kind = PictureKind::of(&bytes).ok_or_else(|| refused("", "paste"))?;
        let name = pasted_name(&self.pictures, kind);
        if bytes.len() > limits::PICTURE {
            return Err(refused(&name, "size"));
        }
        self.add(Picture {
            name,
            kind,
            bytes: Arc::new(bytes),
        });
        Ok(())
    }

    fn add(&mut self, picture: Picture) {
        self.pictures.push(picture);
        self.changed();
        self.refusal = None;
    }

    /// The draft changed: what was saved is not it any more.
    fn changed(&mut self) {
        self.changes += 1;
        self.saved = None;
    }
}

/// The reported window's file, as the Report window names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReportFile {
    /// No reported window.
    NoWindow,
    /// A reported window with no document.
    NoDocument,
    /// A document from a host: no path on a disk.
    Host,
    /// The document's file.
    Path(PathBuf),
}

/// A report's entries: each name and its bytes, in their order.
pub type Entries = Vec<(&'static str, Vec<u8>)>;

/// The first `n` characters of `text`.
fn cut(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// `report.json`: UTF-8 JSON with the contract's four keys; with `words`, the saved zip's
/// form, also `type`, `title` and `description`, from which the contract's web form fills its
/// fields (a sending gives them as the request's fields alone).
pub fn report_json(facts: &Facts, words: Option<(ReportKind, &str, &str)>) -> Vec<u8> {
    #[derive(Serialize)]
    struct Json<'a> {
        format: &'a str,
        product: &'a str,
        version: String,
        system: String,
        #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
        kind: Option<ReportKind>,
        #[serde(skip_serializing_if = "Option::is_none")]
        title: Option<&'a str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        description: Option<&'a str>,
    }
    let json = Json {
        format: FORMAT,
        product: facts.product,
        version: cut(&facts.version, limits::VERSION),
        system: cut(&facts.system, limits::SYSTEM),
        kind: words.map(|(kind, _, _)| kind),
        title: words.map(|(_, title, _)| title),
        description: words.map(|(_, _, description)| description),
    };
    serde_json::to_vec(&json).unwrap_or_default()
}

/// The note that ends a description cut for `report.json`: the
/// editorial mark of an omission, the same in every language.
pub const CUT: &str = "\n[…]";

/// The description as the saved zip's `report.json` holds it with `kind` and `title`: whole
/// while `report.json` stays within [`limits::REPORT_JSON`]; else its longest beginning, cut at
/// a character's end, that fits with [`CUT`] after it. `title` as
/// [`send::saved_title`] makes it, so that it alone never comes near the bound.
pub fn fitted(facts: &Facts, kind: ReportKind, title: &str, description: &str) -> String {
    let size = |description: &str| report_json(facts, Some((kind, title, description))).len();
    if size(description) <= limits::REPORT_JSON {
        return description.to_string();
    }
    let ends: Vec<usize> = description.char_indices().map(|(at, _)| at).collect();
    // An empty description is never over the bound: the other fields, each cut to its limit, take
    // under 3 KB of its 256, so there is a character to cut here.
    let most = ends.len().saturating_sub(1);
    let cut = |n: usize| {
        let end = ends.get(n).copied().unwrap_or_default();
        format!("{}{CUT}", description.get(..end).unwrap_or_default())
    };
    // The most characters that fit: `low` fits (none, at the least), more than `high` do not.
    let (mut low, mut high) = (0, most);
    while low < high {
        let mid = (low + high).div_ceil(2);
        if size(&cut(mid)) <= limits::REPORT_JSON {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    cut(low)
}

/// `report.large`: a zip of `size` bytes over [`limits::ZIP`].
fn large(size: usize) -> Error {
    Error::new("report.large")
        .arg("size", size)
        .arg("limit", limits::ZIP)
}

/// A zip's error as a report's: it cannot happen with the report's names and sizes.
fn zip_error(error: ZipError) -> Error {
    Error::new("report.write").arg("reason", format!("{error:?}"))
}

/// The entries zipped, each by Deflate.
fn zipped(entries: &[(&'static str, Vec<u8>)], at: SystemTime) -> Result<Vec<u8>, Error> {
    let mut zip = Zip::new(at);
    for (name, bytes) in entries {
        zip.add(name, bytes, Method::Deflate).map_err(zip_error)?;
    }
    zip.finish().map_err(zip_error)
}

/// The log zip, the report file: `report.json`, then the report's `entries` (a
/// [`crate::timing::ReportJob`]'s), each whole; with them its entries, which the saved zip
/// begins with. The contract bounds the report file at 20 MB, not its logs: over
/// [`limits::ZIP`], `report.large` naming the size.
pub fn log_zip(
    facts: &Facts,
    mut entries: Entries,
    at: SystemTime,
) -> Result<(Entries, Vec<u8>), Error> {
    entries.insert(0, ("report.json", report_json(facts, None)));
    let zip = zipped(&entries, at)?;
    if zip.len() > limits::ZIP {
        return Err(large(zip.len()));
    }
    Ok((entries, zip))
}

/// What the saved zip takes of the draft, on the interface thread.
pub struct Saved {
    facts: Facts,
    kind: ReportKind,
    title: String,
    description: String,
    /// The snapshot's PNG, when the snapshot is on and taken.
    shot: Option<Arc<Vec<u8>>>,
    pictures: Vec<Picture>,
}

impl Saved {
    /// What `draft` gives the saved zip.
    pub fn of(draft: &Draft) -> Saved {
        let title = send::saved_title(&draft.title);
        Saved {
            facts: draft.facts.clone(),
            kind: draft.kind,
            description: fitted(&draft.facts, draft.kind, &title, &draft.description),
            title,
            shot: draft.shot.clone().filter(|_| draft.snapshot),
            pictures: draft.pictures.clone(),
        }
    }

    /// The saved zip: the log zip's entries, its `report.json` with the three fields, then
    /// `snapshot.png`, then `picture-<n>.<ext>`, these two stored as they are; over
    /// [`limits::ZIP`], `report.large` naming the size.
    pub fn zip(&self, entries: Entries, at: SystemTime) -> Result<Vec<u8>, Error> {
        let (mut entries, _) = log_zip(&self.facts, entries, at)?;
        let words = (self.kind, self.title.as_str(), self.description.as_str());
        if let Some((_, json)) = entries.first_mut() {
            *json = report_json(&self.facts, Some(words));
        }
        let mut zip = Zip::new(at);
        for (name, bytes) in &entries {
            zip.add(name, bytes, Method::Deflate).map_err(zip_error)?;
        }
        if let Some(shot) = &self.shot {
            zip.add("snapshot.png", shot, Method::Store)
                .map_err(zip_error)?;
        }
        for (n, picture) in self.pictures.iter().enumerate() {
            let name = format!("picture-{}.{}", n + 1, picture.kind.extension());
            zip.add(&name, &picture.bytes, Method::Store)
                .map_err(zip_error)?;
        }
        let zip = zip.finish().map_err(zip_error)?;
        if zip.len() > limits::ZIP {
            return Err(large(zip.len()));
        }
        Ok(zip)
    }
}

/// A call of the PDF's upload.
#[derive(Clone, Copy, Debug)]
enum Step {
    /// `GET <url>`: the parts the service holds, to resume.
    Held,
    Part(u32),
    Complete,
}

/// The PDF's upload in the session, from the report's answer until it settles.
struct PdfUpload {
    /// The client of the running calls; none while the upload is `Interrupted`, for the person may
    /// be in another network at the next one.
    client: Option<send::Client>,
    upload: send::Upload,
    /// The reported document's file and its size at Send.
    path: PathBuf,
    size: u64,
    /// The report's number, for the upload's line of the Timing Log.
    number: u64,
    /// The parts still to go, in order.
    missing: Vec<u32>,
    /// The running call; its result alone moves the upload on.
    step: Option<(Step, JobHandle)>,
}

/// The report's sending: its job, how far its body is out, and the PDF given at Send, its file and
/// size; `keyed` when it went with a key.
struct Sending {
    job: JobHandle,
    out: send::Out,
    keyed: bool,
    pdf: Option<(PathBuf, u64)>,
}

/// The report in the session: its draft and the jobs of its saved zips; where a report goes, its
/// sending and the PDF's upload, which the program's end asks about and does not wait for.
///
#[derive(Default)]
pub(crate) struct Report {
    pub(crate) draft: Draft,
    /// The report service; `None`: no Send.
    service: Option<send::Service>,
    /// The upload page; `None`: the application's site names it.
    page: Option<&'static str>,
    /// The application's name, of the `User-Agent`.
    name: String,
    /// The files of the program's own log, the older first.
    logs: Vec<PathBuf>,
    /// Each saved zip's job with its file's name and the draft's changes at the command. Held as
    /// the timing log's saves are: the program's end waits for them
    /// ([`Session::finish_saves`]), bounded, then tells them to stop, and a stopped one removes its
    /// temporary file. On a disk that hangs past the bound that file stays.
    saves: Vec<(String, u64, JobHandle)>,
    /// A saved zip failed, and the program's end has not asked yet ([`Session::take_failed_save`]).
    failed: bool,
    /// The report's sending. A Stop that wins drops it: a result that comes later has no one to
    /// take it.
    sending: Option<Sending>,
    upload: Option<PdfUpload>,
    /// The program that hears of the reports taken, if any.
    told: Option<Told>,
    /// What the program gives back for the report shown; none for one it was not told of.
    slot: Option<Shown>,
}

/// The program a report taken is told to, its site and the loop's waker.
struct Told {
    listener: Listener,
    site: Option<&'static str>,
    wake: Wake,
}

impl Report {
    /// The files of the program's own log, the older first.
    pub(crate) fn program_logs(&self) -> &[PathBuf] {
        &self.logs
    }

    /// Whether a saved zip is being written.
    pub(crate) fn saving(&self) -> bool {
        !self.saves.is_empty()
    }

    /// Whether a zip of the draft as it stands is being written.
    pub(crate) fn saves_it(&self) -> bool {
        self.saves
            .iter()
            .any(|(_, at, _)| *at == self.draft.changes)
    }

    /// The saved zips being written.
    pub(crate) fn saves(&self) -> impl Iterator<Item = &JobHandle> {
        self.saves.iter().map(|(_, _, handle)| handle)
    }

    /// The saved zips being written, taken out: the program ends.
    pub(crate) fn take_saves(&mut self) -> impl Iterator<Item = JobHandle> {
        let saves = std::mem::take(&mut self.saves);
        saves.into_iter().map(|(_, _, handle)| handle)
    }

    /// The PDF being sent or uploaded: read again at each part.
    pub(crate) fn files(&self) -> impl Iterator<Item = PathBuf> {
        let sending = (self.sending.as_ref()).and_then(|it| Some(it.pdf.as_ref()?.0.clone()));
        let upload = self.upload.as_ref().map(|pdf| pdf.path.clone());
        sending.into_iter().chain(upload)
    }

    /// Takes the ended jobs at a poll: the saves, the sending, the upload's call.
    pub(crate) fn poll(&mut self, jobs: &Jobs, log: &mut Timing) -> bool {
        let saved = self.poll_saves();
        let sent = self.poll_sending(jobs, log);
        let uploaded = self.poll_upload(jobs, log);
        saved | sent | uploaded | self.poll_slot()
    }

    /// The program's address into the link of the report shown; once no report is shown, the slot
    /// dropped, here alone.
    fn poll_slot(&mut self) -> bool {
        let Some(slot) = &self.slot else {
            return false;
        };
        let link = match (&mut self.draft.state, &mut self.draft.late) {
            (State::Sent { link, .. }, _) | (_, Some(Late { link, .. })) => link,
            _ => {
                self.slot = None;
                return false;
            }
        };
        match &slot.get().address {
            Some(address) if address != link => {
                link.clone_from(address);
                true
            }
            _ => false,
        }
    }

    /// Tells the program of a report just taken, and makes its slot; the last report's goes.
    fn tell(&mut self, number: u64, link: &str, opens: bool) {
        self.slot = (self.told.as_ref().filter(|_| opens)).map(|told| {
            let report = (number, link.to_string());
            let (taken, slot) = Taken::new(report, told.site, Arc::clone(&told.wake));
            told.listener.tell(taken);
            slot
        });
    }

    /// The ended saves: the draft's `saved`. The report's state stays: a save may end while the
    /// report goes.
    fn poll_saves(&mut self) -> bool {
        let mut changed = false;
        for (name, at, handle) in std::mem::take(&mut self.saves) {
            let Some(result) = handle.try_result() else {
                self.saves.push((name, at, handle));
                continue;
            };
            self.failed |= result.is_err();
            self.draft.saved = Some(result.map(|_| name).map_err(|error| error.to_error()));
            self.draft.saved_at = at;
            changed = true;
        }
        changed
    }

    /// The sending's end: `Sent`, then the PDF's upload when the answer gives one of the
    /// service's origin; or `Failed`, the draft kept. After a Stop that came too late the
    /// report the service has is the draft's `late`, and its PDF does not go.
    fn poll_sending(&mut self, jobs: &Jobs, log: &mut Timing) -> bool {
        let Some(result) = (self.sending.as_ref()).and_then(|sending| sending.job.try_result())
        else {
            return false;
        };
        let Some(Sending {
            out, pdf, keyed, ..
        }) = self.sending.take()
        else {
            return false;
        };
        let stopped = self.draft.state == State::Stopping;
        let answer = result.map_err(|error| error.to_error()).and_then(|answer| {
            answer
                .downcast::<(send::Client, send::Answer)>()
                .map(|answer| *answer)
                .map_err(|_| Error::new("job.panicked").arg("message", "no answer"))
        });
        let (client, answer) = match answer {
            Ok(answer) => answer,
            // Refused, so stopped as asked.
            Err(error) if stopped && error.code == "report.refused" => {
                self.stopped(log);
                return true;
            }
            Err(error) => {
                // A whole report whose sending ended in any other way may be with the service.
                let told = matches!(error.code, "report.refused" | "report.unanswered");
                let error = match out.is_whole() && !told {
                    true => send::unanswered(error.code, keyed),
                    false => error,
                };
                log.push(failed(Event::new("report.end"), &error));
                self.draft.state = State::Failed(error);
                return true;
            }
        };
        let number = answer.number;
        let line = Event::new("report.end").with("outcome", "sent");
        let line = line.with("number", number);
        log.push(line.maybe("stopped", stopped.then_some(true)));
        let origin = self.service.map(|service| service.origin).unwrap_or("");
        let opens = send::same_origin(&answer.status_url, origin)
            || self
                .page
                .is_some_and(|page| send::same_origin(&answer.status_url, page));
        let link = answer.status_url;
        self.tell(number, &link, opens);
        if stopped {
            // The words stay: the person may have stopped it to change them.
            self.draft.state = State::Idle;
            self.draft.late = Some(Late {
                number,
                link,
                opens,
            });
            self.draft.late_at = self.draft.changes;
            if let Some(upload) = answer.pdf_upload
                && send::same_origin(&upload.url, origin)
            {
                cancel(jobs, Some(client), upload);
            }
            if pdf.is_some() {
                log.push(pdf_ended(number).with("outcome", "canceled"));
                self.draft.pdf = Pdf::Canceled;
            }
            return true;
        }
        self.draft.state = State::Sent {
            number,
            link,
            opens,
        };
        // The error of a PDF that was to go and whose upload cannot begin.
        let given_up = match (pdf, answer.pdf_upload) {
            (None, _) => None,
            (Some(_), None) => Some(Error::new("report.room")),
            (Some(_), Some(upload)) if !send::same_origin(&upload.url, origin) => {
                Some(send::foreign_upload())
            }
            (Some((path, size)), Some(upload)) => {
                let parts = u64::from(upload.parts);
                let fits = upload.part_size > 0
                    && parts.saturating_mul(upload.part_size) >= size
                    && parts.saturating_sub(1).saturating_mul(upload.part_size) < size;
                if fits {
                    self.upload = Some(PdfUpload {
                        client: Some(client),
                        missing: (1..=upload.parts).collect(),
                        upload,
                        path,
                        size,
                        number,
                        step: None,
                    });
                    self.next_step(jobs);
                    None
                } else {
                    Some(send::unfit_upload())
                }
            }
        };
        if let Some(error) = given_up {
            // Not the service's refusal: the code alone.
            let line = pdf_ended(number).with("outcome", "failed");
            log.push(line.with("code", error.code).with("given_up", true));
            self.draft.pdf = Pdf::Failed(error);
        }
        self.settle();
        true
    }

    /// Starts the upload's next call: the first missing part, or `complete`.
    fn next_step(&mut self, jobs: &Jobs) {
        let step = match self.upload.as_ref().map(|up| up.missing.first()) {
            Some(Some(n)) => Step::Part(*n),
            Some(None) => Step::Complete,
            None => return,
        };
        self.start(step, jobs);
    }

    /// Starts one call of the upload on a job of its own; `pdf` `Uploading`.
    fn start(&mut self, step: Step, jobs: &Jobs) {
        let Some(up) = self.upload.as_mut() else {
            return;
        };
        let (client, upload, path, size) = (
            up.client.get_or_insert_with(send::client).clone(),
            up.upload.clone(),
            up.path.clone(),
            up.size,
        );
        let handle = jobs.spawn(Job::new(move |stop| {
            let done: Result<Box<dyn Any + Send>, Error> = match step {
                Step::Held => send::received(&client, &upload).map(|held| Box::new(held) as _),
                Step::Part(n) => send::put_part(&client, &upload, &path, size, n, stop)
                    .map(|()| Box::new(()) as _),
                Step::Complete => send::complete(&client, &upload).map(|()| Box::new(()) as _),
            };
            done.map_err(JobError::Failed)
        }));
        up.step = Some((step, handle));
        let parts = up.upload.parts;
        let done = parts.saturating_sub(u32::try_from(up.missing.len()).unwrap_or(parts));
        let part = match step {
            Step::Part(n) => n,
            Step::Held | Step::Complete => (done + 1).min(parts),
        };
        self.draft.pdf = Pdf::Uploading { part, parts };
    }

    /// The upload's call ended: the next one, `Received`, or `Interrupted`; `401`, `409`,
    /// `422` or the upload expired, `Failed`.
    fn poll_upload(&mut self, jobs: &Jobs, log: &mut Timing) -> bool {
        let Some(up) = self.upload.as_mut() else {
            return false;
        };
        let Some(result) = up.step.as_ref().and_then(|(_, job)| job.try_result()) else {
            return false;
        };
        let Some((step, _)) = up.step.take() else {
            return false;
        };
        match result {
            Ok(held) => match step {
                Step::Held => {
                    let held = held.downcast::<Vec<u32>>().map(|held| *held);
                    let held = held.unwrap_or_default();
                    up.missing = (1..=up.upload.parts)
                        .filter(|n| !held.contains(n))
                        .collect();
                    self.next_step(jobs);
                }
                Step::Part(n) => {
                    up.missing.retain(|m| *m != n);
                    self.next_step(jobs);
                }
                Step::Complete => {
                    log.push(pdf_ended(up.number).with("outcome", "complete"));
                    self.upload = None;
                    self.draft.pdf = Pdf::Received;
                    self.settle();
                }
            },
            Err(error) => {
                let error = error.to_error();
                let now = crate::timing::utc(SystemTime::now());
                let given_up = send::fatal(&error) || send::expired(&up.upload.expires, &now);
                let line = failed(pdf_ended(up.number), &error);
                log.push(line.with("given_up", given_up));
                if given_up {
                    self.upload = None;
                    self.draft.pdf = Pdf::Failed(error);
                    self.settle();
                } else {
                    let parts = up.upload.parts;
                    let missing = u32::try_from(up.missing.len()).unwrap_or(parts);
                    up.client = None;
                    self.draft.pdf = Pdf::Interrupted {
                        received: parts.saturating_sub(missing),
                        parts,
                        error,
                    };
                }
            }
        }
        true
    }

    /// Sent with the PDF settled clears the draft: the type, the words, the pictures and
    /// `attach` to their first values, the snapshot dropped for a new one; the state and `pdf`
    /// stay, so the number and the private link stay in view.
    fn settle(&mut self) {
        let draft = &mut self.draft;
        let settled = !matches!(draft.pdf, Pdf::Uploading { .. } | Pdf::Interrupted { .. });
        if matches!(draft.state, State::Sent { .. }) && settled {
            draft.kind = ReportKind::default();
            draft.title.clear();
            draft.description.clear();
            draft.pictures.clear();
            draft.attach = false;
            draft.shot = None;
            draft.shot_of = None;
            draft.keyed = None;
        }
    }

    /// The sending stopped: `Failed` "stopped", its line in the log.
    fn stopped(&mut self, log: &mut Timing) {
        log.push(Event::new("report.end").with("outcome", "stopped"));
        self.draft.state = State::Failed(Error::new("job.stopped"));
    }

    /// `report.stop`: a sending's job stopped, its body ending at its next read (bytes
    /// already handed to the socket still go), the state `Failed` "stopped" at once; once the whole
    /// body is out, `Stopping` until its answer, for the service may have the report. The PDF's
    /// upload, its running call stopped the same way, canceled by a `DELETE` of a job of its own,
    /// `Canceled` at once. Nothing waits.
    fn stop(&mut self, jobs: &Jobs, log: &mut Timing) {
        if let Some(sending) = self.sending.take() {
            if sending.out.stop() {
                sending.job.stop();
                self.stopped(log);
            } else {
                self.draft.state = State::Stopping;
                self.sending = Some(sending);
            }
        }
        if let Some(up) = self.upload.take() {
            if let Some((_, job)) = &up.step {
                job.stop();
            }
            log.push(pdf_ended(up.number).with("outcome", "canceled"));
            cancel(jobs, up.client, up.upload);
            self.draft.pdf = Pdf::Canceled;
            self.settle();
        }
    }
}

/// Cancels an upload on a job of its own, by its `client` or a new one. Its failure is ignored:
/// the service drops an expired upload.
fn cancel(jobs: &Jobs, client: Option<send::Client>, upload: send::Upload) {
    let _ = jobs.spawn(Job::new(move |_| {
        let client = client.unwrap_or_else(send::client);
        let _ = send::cancel(&client, &upload);
        Ok(Box::new(()))
    }));
}

/// The Timing Log's line of the end of the PDF's upload, a sending of its own, of the report
/// `number`.
fn pdf_ended(number: u64) -> Event {
    Event::new("report.pdf.end").with("number", number)
}

/// `line` of a sending that failed: `refused` with the HTTP status and the contract's `error`
/// word, `network` with the error's kind or the word of a refusal on the way, `unanswered` with
/// that kind or the status, else `failed` with its code alone. Nothing else of the error goes in:
/// its `field` and `message` are the service's words.
fn failed(line: Event, error: &Error) -> Event {
    let status = error.get("status").and_then(|s| s.parse::<u64>().ok());
    match (error.code, status) {
        ("report.refused" | "report.upload", Some(status)) => line
            .with("outcome", "refused")
            .with("status", status)
            .with("error", Value::Text(word(error.get("error")))),
        ("report.network" | "report.unanswered", _) => {
            let reason = error.get("reason").unwrap_or_default().to_string();
            let outcome = match error.code {
                "report.network" => "network",
                _ => "unanswered",
            };
            line.with("outcome", outcome)
                .with("reason", Value::Text(reason))
        }
        (code, _) => line.with("outcome", "failed").with("code", code),
    }
}

/// The contract's `error` word, which comes from outside: kept when it is 1 to 40 of `a`–`z`,
/// digits and `_`, else `other`.
fn word(error: Option<&str>) -> String {
    let fits = |word: &str| {
        (1..=40).contains(&word.len())
            && word
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    };
    error
        .filter(|word| fits(word))
        .unwrap_or("other")
        .to_string()
}

/// A `report.picture` refusal of the file `name` for `reason`.
fn refused(name: &str, reason: &str) -> Error {
    Error::new("report.picture")
        .arg("name", name)
        .arg("reason", reason)
        .arg(
            "limit",
            match reason {
                "count" => limits::PICTURES,
                "pixels" => limits::PIXELS,
                _ => limits::PICTURE,
            },
        )
}

/// One of the person's pictures, read from `path` and checked: a PNG or a JPEG by its
/// first bytes, at most [`limits::PICTURE`] bytes; the error names the file, never its folder.
fn read_picture(path: &Path) -> Result<Picture, Error> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| {
            let limit = u64::try_from(limits::PICTURE).unwrap_or(u64::MAX);
            file.take(limit + 1).read_to_end(&mut bytes)
        })
        .map_err(|_| refused(&name, "read"))?;
    if bytes.len() > limits::PICTURE {
        return Err(refused(&name, "size"));
    }
    let kind = PictureKind::of(&bytes).ok_or_else(|| refused(&name, "kind"))?;
    Ok(Picture {
        name,
        kind,
        bytes: Arc::new(bytes),
    })
}

/// The name of a picture pasted into a draft of `pictures`: `pasted-<n>` with its kind's extension,
/// `n` the least number none of them has.
fn pasted_name(pictures: &[Picture], kind: PictureKind) -> String {
    let taken = |stem: &str| {
        let mut stems = pictures.iter().map(|picture| Path::new(&picture.name));
        stems.any(|name| (name.file_stem()).is_some_and(|its| its.eq_ignore_ascii_case(stem)))
    };
    let stem = (1usize..).map(|n| format!("pasted-{n}"));
    let stem = stem.into_iter().find(|stem| !taken(stem));
    format!("{}.{}", stem.unwrap_or_default(), kind.extension())
}

impl Session {
    /// The picture asked by [`WindowRequest::PastePicture`] of `sends`, or why there is none: it
    /// joins the draft under a name of its own within the bounds of a file added. The refusal is the
    /// draft's too, for the Report window to tell.
    pub fn paste_report_picture(
        &mut self,
        sends: u64,
        came: Result<Vec<u8>, NoPicture>,
    ) -> Result<(), Error> {
        let draft = self.draft_mut();
        let added = draft.take_pasted(sends, came);
        draft.refusal = added.clone().err();
        added
    }

    /// The report's draft.
    pub fn report_draft(&self) -> &Draft {
        self.draft()
    }

    /// Where a report goes, given by the application at its start: the report service
    /// (`None`: no Send), the upload page (`None`: the application's site) and the
    /// application's name, of the `User-Agent`.
    pub fn set_reports(
        &mut self,
        service: Option<send::Service>,
        page: Option<&'static str>,
        name: &str,
    ) {
        let report = self.report_mut();
        // The service refuses a report whose `report.json` and field name two products.
        report.draft.facts.product = (service.as_ref()).map_or(PRODUCT, |service| service.product);
        report.service = service;
        report.page = page;
        report.name = name.to_string();
    }

    /// Who hears of the reports taken, given by the application at its start: its listener, its
    /// site, of which an address in a link's place must be, and the loop's waker, called at each
    /// change the program makes.
    pub fn set_report_listener(
        &mut self,
        listener: Option<Listener>,
        site: Option<&'static str>,
        wake: Wake,
    ) {
        self.report_mut().told = listener.map(|listener| {
            listener.wake_by(Arc::clone(&wake));
            Told {
                listener,
                site,
                wake,
            }
        });
    }

    /// The program's lines for the Report window, kept out of the draft and so out of the saved
    /// zip.
    pub fn report_lines(&self) -> Lines {
        let report = self.report_ref();
        Lines {
            before: report.told.as_ref().and_then(|told| told.listener.line()),
            after: (report.slot.as_ref()).and_then(|slot| slot.get().after.clone()),
        }
    }

    /// The report service, if any.
    pub fn report_service(&self) -> Option<send::Service> {
        self.report_ref().service
    }

    /// The upload page, if the application names one.
    pub fn report_page(&self) -> Option<&'static str> {
        self.report_ref().page
    }

    /// The saved zip of the draft into `path`, on a job the report holds.
    fn save_report(&mut self, path: PathBuf, jobs: &Jobs) -> Result<(), Error> {
        self.draft_mut().refusal = None;
        let job = self.report_job(self.draft().reported, false)?;
        let saved = Saved::of(self.draft());
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let at = SystemTime::now();
        let changes = self.draft().changes;
        let open = self.open_files();
        let handle = jobs.spawn(Job::new(move |stop| {
            let zip = job
                .entries()
                .and_then(|entries| saved.zip(entries, at))
                .map_err(JobError::Failed)?;
            // The save dialog has asked about replacing.
            write_whole(&open, &path, &zip, "report.write", stop).map_err(JobError::Failed)?;
            Ok(Box::new(()))
        }));
        self.report_mut().saves.push((name, changes, handle));
        Ok(())
    }

    /// Whether a saved zip failed since the last call.
    pub(crate) fn take_failed_zip(&mut self) -> bool {
        std::mem::take(&mut self.report_mut().failed)
    }

    /// `report.send`: nothing while the report or the PDF is sending, nor for a draft the
    /// service has already ([`Draft::taken`]); the PDF's interrupted upload resumed; else the checks before anything connects, then the sending
    /// on a job.
    fn send_report(&mut self, jobs: &Jobs) -> Result<(), Error> {
        self.report_settle();
        let report = self.report_mut();
        match report.draft.pdf {
            Pdf::Interrupted { .. } => {
                report.start(Step::Held, jobs);
                return Ok(());
            }
            Pdf::Uploading { .. } => return Ok(()),
            _ if report.draft.sending() || report.draft.taken() => return Ok(()),
            _ => {}
        }
        let service = report.service.ok_or_else(|| Error::new("report.service"))?;
        let draft = self.draft();
        let title = send::fields(&draft.title, &draft.description)?;
        let pdf = match draft.reported.filter(|_| draft.attach) {
            Some(window) => {
                let path = self.attach_path(window)?;
                let size = std::fs::metadata(&path)
                    .map_err(|_| Error::new("report.attach"))?
                    .len();
                if size == 0 || size > send::limits::PDF {
                    return Err(Error::new("report.large")
                        .arg("size", size)
                        .arg("limit", send::limits::PDF));
                }
                Some((path, size))
            }
            None => None,
        };
        let job = self.report_job(draft.reported, false)?;
        let facts = draft.facts.clone();
        let words = (draft.kind, title, draft.description.clone());
        let shot = draft.shot.clone().filter(|_| draft.snapshot);
        let pictures = draft.pictures.clone();
        let user_agent = send::user_agent(&self.report_ref().name, &facts.version, &facts.system);
        let pdf_fields = pdf.as_ref().map(|(path, size)| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            (size.to_string(), cut(&name, send::limits::PDF_NAME))
        });
        let changes = draft.changes;
        let key = match &draft.keyed {
            Some(last) if last.changes == changes && last.pdf == pdf => Some(last.key.clone()),
            // Without random bits the report goes without a key.
            _ => send::Key::new(),
        };
        let keyed = key.clone().map(|key| Keyed {
            key,
            changes,
            pdf: pdf.clone(),
        });
        let went_keyed = key.is_some();
        let at = SystemTime::now();
        let out = send::Out::default();
        let of_job = out.clone();
        let handle = jobs.spawn(Job::new(move |_| {
            let entries = job.entries().map_err(JobError::Failed)?;
            let (_, log) = log_zip(&facts, entries, at).map_err(JobError::Failed)?;
            let (kind, title, description) = words;
            let mut parts = vec![
                send::Part::field("product", service.product),
                send::Part::field("type", kind.as_str()),
                send::Part::field("title", title),
                send::Part::field("description", description),
                send::Part::field("version", cut(&facts.version, limits::VERSION)),
                send::Part::field("system", cut(&facts.system, limits::SYSTEM)),
                send::Part::file(
                    "log",
                    "report.zip".to_string(),
                    "application/zip",
                    send::Bytes::Owned(log),
                ),
            ];
            if let Some(shot) = shot {
                let bytes = send::Bytes::Shared(shot);
                parts.push(send::Part::file(
                    "snapshot",
                    "snapshot.png".to_string(),
                    "image/png",
                    bytes,
                ));
            }
            for picture in pictures {
                let kind = picture.kind.media_type();
                let bytes = send::Bytes::Shared(picture.bytes);
                parts.push(send::Part::file("picture", picture.name, kind, bytes));
            }
            if let Some((size, name)) = pdf_fields {
                parts.push(send::Part::field("pdf_size", size));
                parts.push(send::Part::field("pdf_name", name));
            }
            let client = send::client();
            let key = key.as_ref();
            let answer = send::post_report(&client, &service, &user_agent, key, parts, &of_job)
                .map_err(JobError::Failed)?;
            Ok(Box::new((client, answer)))
        }));
        let report = self.report_mut();
        report.sending = Some(Sending {
            job: handle,
            out,
            keyed: went_keyed,
            pdf,
        });
        report.draft.keyed = keyed;
        report.draft.state = State::Sending;
        report.draft.pdf = Pdf::None;
        report.draft.late = None;
        report.draft.saved = None;
        report.draft.refusal = None;
        report.draft.sends += 1;
        Ok(())
    }

    /// What `report.json` says of the program, as the application knows it: its version with
    /// the build and the commit, the system with its version and the architecture.
    pub fn set_report_facts(&mut self, version: String, system: String) {
        let facts = &mut self.draft_mut().facts;
        facts.version = version;
        facts.system = system;
    }

    /// The files of the program's own log, the older first, given by the application at its start:
    /// their end goes with a report as `program.log`.
    pub fn set_report_logs(&mut self, logs: Vec<PathBuf>) {
        self.report_mut().logs = logs;
    }

    /// A snapshot of `window` drawn for the report: kept when `window` is still the
    /// reported one, else dropped. Whether it was kept.
    pub fn set_report_snapshot(&mut self, window: WindowId, png: Vec<u8>) -> bool {
        let shot_of = self.shown_document(window);
        let draft = self.draft_mut();
        let kept = draft.reported == Some(window) && !draft.busy();
        if kept {
            draft.shot = Some(Arc::new(png));
            draft.shot_of = shot_of;
            // The picture that was asked for has come after all.
            draft.refusal.take_if(|error| error.code == NOT_TAKEN);
            draft.changed();
        }
        kept
    }

    /// The snapshot asked for was not taken: the old picture stays, and the Report window says so.
    pub fn refuse_report_snapshot(&mut self) {
        let draft = self.draft_mut();
        if !draft.busy() {
            draft.refusal = Some(Error::new(NOT_TAKEN));
        }
    }

    /// The reported window's file as the Report window names it, the window as it is now.
    pub fn report_file(&self) -> ReportFile {
        let reported = (self.draft().reported).filter(|window| self.windows().contains(window));
        let Some(window) = reported else {
            return ReportFile::NoWindow;
        };
        if self.shown_document(window).is_none() {
            return ReportFile::NoDocument;
        }
        match self.attach_path(window) {
            Ok(path) => ReportFile::Path(path),
            Err(_) => ReportFile::Host,
        }
    }

    /// Makes `reported` the draft's reported window: another window, or another document
    /// in it, turns `attach` off; another window drops the snapshot. The window whose new
    /// snapshot the draft needs, if any: where the snapshot goes and the draft is not busy,
    /// the window is another one, or the draft has no words and no pictures of the person's,
    /// or the window shows another document than the snapshot was taken of, none and some
    /// included. Else the snapshot stays, for the words are of it. In the same window it stays
    /// until the new one comes. Where no snapshot goes, one not to keep is dropped, so that
    /// turning it on again asks for a new one.
    fn report_to(&mut self, reported: Option<WindowId>) -> Option<WindowId> {
        let document = reported.and_then(|window| self.shown_document(window));
        let draft = self.draft_mut();
        if draft.busy() {
            return None;
        }
        let other = draft.reported != reported;
        if other {
            draft.changed();
            draft.shot = None;
            draft.shot_of = None;
        }
        if other || draft.document != document {
            draft.attach = false;
        }
        draft.reported = reported;
        draft.document = document;
        let blank = draft.title.trim().is_empty()
            && draft.description.trim().is_empty()
            && draft.pictures.is_empty();
        let stale = blank || draft.shot_of != document;
        if !draft.snapshot && stale {
            draft.shot = None;
            draft.shot_of = None;
        }
        reported.filter(|_| draft.snapshot && (other || stale))
    }

    /// The draft's reported window as it is now: closed, none; its document changed,
    /// `attach` off.
    fn report_settle(&mut self) {
        let reported = self
            .draft()
            .reported
            .filter(|window| self.windows().contains(window));
        let document = reported.and_then(|window| self.shown_document(window));
        let draft = self.draft_mut();
        if draft.busy() {
            return;
        }
        if draft.reported != reported || draft.document != document {
            draft.attach = false;
        }
        if draft.reported != reported {
            // The window is not sent: the report stays as the last key was taken for.
            let changes = draft.changes;
            draft.changed();
            if let Some(last) = draft.keyed.as_mut().filter(|last| last.changes == changes) {
                last.changes = draft.changes;
            }
        }
        draft.reported = reported;
        draft.document = document;
    }
}

/// `help.report`: shows the Report window for the window it ran in; from an application
/// window, for the document window last in front. Asks for a new snapshot of it where
/// the draft's is not one to keep: another window, a draft without the person's words and
/// pictures, or another document than the snapshot shows ([`Session::report_to`]).
struct ShowReport;

impl Command for ShowReport {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(HELP_REPORT).menu(MenuPlace::new(MenuId::Help, 2, 0))
    }

    fn run(&self, cx: &mut RunContext<'_>, _settings: NoSettings) -> Result<NoOutput, Error> {
        let ran_in = cx.window();
        let session = cx.session();
        let reported = session.reported_window(ran_in);
        if let Some(window) = session.report_to(reported) {
            cx.request(WindowRequest::Snapshot(window));
        }
        cx.request(WindowRequest::Show(AppWindow::Report));
        Ok(NoOutput {})
    }
}

/// The settings of `report.edit`: the fields to set; the others stay. The words are kept as
/// typed, their limits checked at Send; only a description that would take the saved
/// zip's `report.json` past its bound is cut, by [`fitted`], and the window shows the cut.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditSettings {
    #[serde(default)]
    pub kind: Option<ReportKind>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// Whether the reported window's file goes.
    #[serde(default)]
    pub attach: Option<bool>,
    /// Whether the snapshot goes.
    #[serde(default)]
    pub snapshot: Option<bool>,
    /// The picture to remove, from 1.
    #[serde(default)]
    pub drop: Option<usize>,
}

/// `report.edit`: closed while the report or its PDF is sending.
struct Edit;

impl Command for Edit {
    type Settings = EditSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(REPORT_EDIT)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: EditSettings) -> Result<NoOutput, Error> {
        let session = cx.session();
        session.report_settle();
        if session.draft().busy() {
            return Ok(NoOutput {});
        }
        let reported = session.draft().reported;
        if let Some(n) = settings.drop
            && (n == 0 || n > session.draft().pictures.len())
        {
            return Err(Error::new("command.settings")
                .arg("id", REPORT_EDIT.as_str())
                .arg("reason", format!("there is no picture {n}")));
        }
        if settings.attach == Some(true) {
            let window = reported.ok_or_else(crate::timing::nothing_to_attach)?;
            session.attach_path(window)?;
        }
        let draft = session.draft_mut();
        let shoot = settings.snapshot == Some(true) && !draft.snapshot && draft.shot.is_none();
        let fields = |draft: &Draft| {
            (
                draft.kind,
                draft.title.clone(),
                draft.description.clone(),
                draft.attach,
                draft.snapshot,
                draft.pictures.len(),
            )
        };
        let before = fields(draft);
        if let Some(kind) = settings.kind {
            draft.kind = kind;
        }
        if let Some(title) = settings.title {
            draft.title = title;
        }
        if let Some(description) = settings.description {
            draft.description = description;
        }
        let title = send::saved_title(&draft.title);
        draft.description = fitted(&draft.facts, draft.kind, &title, &draft.description);
        if let Some(attach) = settings.attach {
            draft.attach = attach;
        }
        if let Some(snapshot) = settings.snapshot {
            draft.snapshot = snapshot;
        }
        if let Some(n) = settings.drop {
            draft.pictures.remove(n - 1);
        }
        // The same value set again is no change: a new key would store the report twice.
        if fields(draft) != before {
            draft.changed();
            draft.refusal = None;
        }
        // A Sent state is shown until the next edit.
        if matches!(draft.state, State::Sent { .. }) {
            draft.state = State::Idle;
            draft.pdf = Pdf::None;
        }
        if let Some(window) = reported.filter(|_| shoot) {
            cx.request(WindowRequest::Snapshot(window));
        }
        Ok(NoOutput {})
    }
}

/// `report.retake`: a new snapshot of the reported window, by the Window.
struct Retake;

impl Command for Retake {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(REPORT_RETAKE)
    }

    fn run(&self, cx: &mut RunContext<'_>, _settings: NoSettings) -> Result<NoOutput, Error> {
        let session = cx.session();
        session.report_settle();
        let draft = session.draft();
        if let Some(window) = draft.reported.filter(|_| !draft.busy()) {
            cx.request(WindowRequest::Snapshot(window));
        }
        Ok(NoOutput {})
    }
}

/// The settings of `report.picture` and `report.save`: the file's path, or none (the Window
/// asks by the system's dialog).
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PathSettings {
    #[serde(default)]
    pub path: Option<String>,
}

/// The window a report's dialog belongs to: the one the command ran in, else the reported one.
fn dialog_window(cx: &mut RunContext<'_>, id: CommandId) -> Result<WindowId, Error> {
    let ran_in = cx.window();
    ran_in
        .or_else(|| cx.session().draft().reported)
        .ok_or_else(|| Error::new("command.window").arg("id", id.as_str()))
}

/// `report.picture`: closed while the report or its PDF is sending.
struct AddPicture;

impl Command for AddPicture {
    type Settings = PathSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(REPORT_PICTURE).application()
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: PathSettings) -> Result<NoOutput, Error> {
        let draft = cx.session().draft_mut();
        if !draft.busy() {
            draft.refusal = None;
        }
        let Some(path) = settings.path else {
            let window = dialog_window(cx, REPORT_PICTURE)?;
            cx.request(WindowRequest::OpenFile {
                window,
                invocation: Invocation::bare(REPORT_PICTURE.as_str()),
                key: "path",
                extensions: &["png", "jpg", "jpeg"],
                several: false,
            });
            return Ok(NoOutput {});
        };
        let draft = cx.session().draft_mut();
        if draft.busy() {
            return Ok(NoOutput {});
        }
        let path = PathBuf::from(path);
        let picture = if draft.pictures.len() >= limits::PICTURES {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            Err(refused(&name, "count"))
        } else {
            read_picture(&path)
        };
        match picture {
            Ok(picture) => draft.add(picture),
            Err(error) => {
                draft.refusal = Some(error.clone());
                return Err(error);
            }
        }
        Ok(NoOutput {})
    }
}

/// `report.paste`: closed while the report or its PDF is sending. The Window reads the clipboard and
/// gives what came to [`Session::paste_report_picture`].
struct PastePicture;

impl Command for PastePicture {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(REPORT_PASTE).application()
    }

    fn run(&self, cx: &mut RunContext<'_>, _settings: NoSettings) -> Result<NoOutput, Error> {
        let draft = cx.session().draft_mut();
        if draft.busy() {
            return Ok(NoOutput {});
        }
        draft.refusal = None;
        if draft.pictures.len() >= limits::PICTURES {
            let error = refused("", "count");
            draft.refusal = Some(error.clone());
            return Err(error);
        }
        let sends = draft.sends;
        cx.request(WindowRequest::PastePicture(sends));
        Ok(NoOutput {})
    }
}

/// `report.save`.
struct SaveReport;

impl Command for SaveReport {
    type Settings = PathSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(REPORT_SAVE).application()
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: PathSettings) -> Result<NoOutput, Error> {
        cx.session().report_settle();
        match settings.path {
            Some(path) => {
                let (session, jobs) = cx.session_and_jobs();
                session.save_report(PathBuf::from(path), jobs)?;
            }
            None => {
                let window = dialog_window(cx, REPORT_SAVE)?;
                let name = cx.session().file_name("report", "zip");
                cx.request(WindowRequest::SaveFile {
                    window,
                    invocation: Invocation::bare(REPORT_SAVE.as_str()),
                    key: "path",
                    name,
                });
            }
        }
        Ok(NoOutput {})
    }
}

/// `report.send`: its one caller in View is the Report window's Send (or Resume).
struct SendReport;

impl Command for SendReport {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(REPORT_SEND)
    }

    fn run(&self, cx: &mut RunContext<'_>, _settings: NoSettings) -> Result<NoOutput, Error> {
        let (session, jobs) = cx.session_and_jobs();
        session.send_report(jobs)?;
        Ok(NoOutput {})
    }
}

/// `report.stop`.
struct StopReport;

impl Command for StopReport {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(REPORT_STOP)
    }

    fn run(&self, cx: &mut RunContext<'_>, _settings: NoSettings) -> Result<NoOutput, Error> {
        let (session, jobs) = cx.session_and_jobs();
        let (report, log) = session.report_and_log();
        report.stop(jobs, log);
        Ok(NoOutput {})
    }
}

/// Registers the report's commands: none with an MCP tool or a chord.
pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(ShowReport)?;
    r.command(Edit)?;
    r.command(Retake)?;
    r.command(AddPicture)?;
    r.command(PastePicture)?;
    r.command(SaveReport)?;
    r.command(SendReport)?;
    r.command(StopReport)
}

#[cfg(test)]
#[path = "problem/zip_tests.rs"]
pub(crate) mod zip_tests;

#[cfg(test)]
#[path = "problem_tests.rs"]
pub(crate) mod tests;
