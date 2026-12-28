//! A program that replaces itself: the new
//! version staged beside the installed one while the program is still open ([`press`]), the helper
//! that exchanges the two once it has ended and brings the old one back when the new one does not
//! start ([`helper`]), and the start after a helper that died ([`look`]).
//!
//! The helper is a copy of the running program's own file, on macOS of its whole bundle, without
//! which the system ends a signed program at its start; it is started with [`ARGUMENT`]. What is
//! trusted comes from the signed text, which it verifies again. At every moment the program at its
//! place is whole, the old one or the new one: every staged byte is on the disk before it takes
//! the place.
//!
//! Two versions of the program share, in the state folder, [`REOPEN`], [`WANTED`] and
//! [`STARTED`], and in the exchange folder what [`look`] reads of [`PLAN`]: fields are added to
//! them, none is ever changed or dropped.

use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::hash::{BuildHasher as _, Hasher as _, RandomState};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::signed::Signed;
use crate::{Asked, Build, Error, Stop, System, fetch};

#[cfg(unix)]
pub mod archive;
mod exchange;
pub mod helper;
pub mod look;
pub mod press;
pub mod way;

pub use helper::finish;
pub use look::look;
pub use press::{Pressed, prepare};
pub use way::{Reason, Way, way};

/// The program's first argument that makes it the helper; the plan's path follows it.
pub const ARGUMENT: &str = "--finish-update";
/// The folder of one installation, in the updates folder ([`fetch::FOLDER`]).
pub const FOLDER: &str = "exchange";
/// The plan's name in it.
pub const PLAN: &str = "plan.json";
/// The files to open again: in the state folder, and the helper's copy in the exchange folder.
pub const REOPEN: &str = "reopen.json";
/// In the state folder: the version the helper starts and waits for.
pub const WANTED: &str = "update-wanted.json";
/// In the state folder: the answer of that version, once its window is drawn.
pub const STARTED: &str = "update-started.json";
/// In the state folder: why the last installation failed.
pub const FAILED: &str = "update-failed.json";
/// In the exchange folder: held by the helper, and by whoever clears the folder.
const LOCK: &str = "helper.lock";
/// In the exchange folder: what the helper and the system's tools said.
const LOG: &str = "helper.log";
/// The start of the name of a folder an image is attached at.
const MOUNT: &str = "mount-";
/// The form of the files written here.
const FORMAT: u64 = 1;
/// The pause between two looks at what is waited for.
const PAUSE: Duration = Duration::from_millis(20);

/// The program that replaces itself, as it knows itself.
#[derive(Clone, Copy, Debug)]
pub struct Own<'a> {
    pub asked: Asked<'a>,
    /// The public halves it trusts.
    pub keys: &'a [[u8; 32]],
    /// Its running file.
    pub file: &'a Path,
    /// Its state folder.
    pub state: &'a Path,
    /// The folder the updates folder stands in.
    pub cache: &'a Path,
}

impl Own<'_> {
    fn build(&self) -> Option<Build> {
        Build::new(self.asked.version, self.asked.number)
    }

    fn folder(&self) -> PathBuf {
        self.cache.join(fetch::FOLDER).join(FOLDER)
    }
}

/// What a system does its own way. A program names its own; [`Direct`] is ready.
pub trait Os: Send + Sync {
    /// Starts the program `program` that stands at `place`, as a new instance.
    fn start(&self, place: &Path, program: &Path) -> io::Result<Box<dyn Started>>;

    /// Whether `place` lies on a drive of the network.
    fn is_remote(&self, place: &Path) -> bool {
        #[cfg(unix)]
        {
            way::is_remote(place)
        }
        #[cfg(not(unix))]
        {
            let _ = place;
            false
        }
    }

    /// macOS: whether the bundle at `place` is signed with a Developer ID. Asked only of a copy
    /// that carries the label of a download, on the thread that asks for the way.
    fn has_developer_id(&self, place: &Path) -> bool {
        way::has_developer_id(place)
    }

    /// Windows: the person's uninstall keys whose `InstallLocation` is `folder`.
    fn uninstall(&self, _folder: &Path) -> Vec<Uninstall> {
        Vec::new()
    }

    /// Windows: writes `version` into the uninstall key `key` as its `DisplayVersion`.
    fn set_version(&self, _key: &str, _version: &str) -> io::Result<()> {
        Ok(())
    }
}

/// A program the helper started.
pub trait Started {
    fn ended(&mut self) -> bool;
    /// Ends it, and returns once it has ended.
    fn end(&mut self);
    /// Whether the system has said what became of the start. Until then it may need the process
    /// that asked.
    fn answered(&mut self) -> bool {
        true
    }
    /// Why it never began, in the system's words.
    fn why(&self) -> Option<String> {
        None
    }
}

/// The start as a process of its own, in a process group of its own.
#[derive(Clone, Copy, Debug, Default)]
pub struct Direct;

impl Os for Direct {
    fn start(&self, _place: &Path, program: &Path) -> io::Result<Box<dyn Started>> {
        let mut command = Command::new(program);
        if let Some(folder) = program.parent() {
            command.current_dir(folder);
        }
        Ok(Box::new(apart(quiet(&mut command)).spawn()?))
    }
}

impl Started for Child {
    fn ended(&mut self) -> bool {
        matches!(self.try_wait(), Ok(Some(_)))
    }

    fn end(&mut self) {
        let _ = self.kill();
        let _ = self.wait();
    }
}

/// How long each step is waited for.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The helper's `ready`.
    pub ready: Duration,
    /// The answer of the staged program to `--version`.
    pub version: Duration,
    /// A tool of the system that attaches, copies or checks.
    pub tool: Duration,
    /// The end of the program after its `go`.
    pub end: Duration,
    /// The lock of the running copies, held alone.
    pub alone: Duration,
    /// Windows: the program's file free for writing, and the old one put back.
    pub free: Duration,
    /// Windows: the setup.
    pub setup: Duration,
    /// The mark of the new version.
    pub mark: Duration,
    /// The end of the helper after that mark, waited for by the new version.
    pub helper: Duration,
}

impl Default for Limits {
    fn default() -> Limits {
        let seconds = Duration::from_secs;
        Limits {
            ready: seconds(10),
            version: seconds(10),
            tool: seconds(120),
            end: seconds(30),
            alone: seconds(5),
            free: seconds(5),
            setup: seconds(120),
            mark: seconds(60),
            // It deletes the old version and the package meanwhile, seconds on a disk at rest; a
            // second copy of the new version waits through the time of the mark too.
            helper: seconds(300),
        }
    }
}

/// Windows: the uninstall key that names the program's folder, and its `DisplayVersion`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Uninstall {
    pub key: String,
    pub version: String,
}

/// What an exchange replaces when the program's file is `file`: the bundle on macOS, the setup's
/// program on Windows, the archive's folder. None where nothing here can be exchanged.
pub fn place(system: System, file: &Path) -> Option<PathBuf> {
    match system {
        System::MacosUniversal => {
            let folder = file.parent()?;
            let bundle = folder.parent()?.parent()?;
            let inside = folder.ends_with("Contents/MacOS");
            (inside && bundle.extension() == Some(OsStr::new("app"))).then(|| bundle.to_path_buf())
        }
        System::WindowsX64 => Some(file.to_path_buf()),
        System::LinuxX64Archive => Some(file.parent()?.to_path_buf()),
        System::LinuxX64Flatpak => None,
    }
}

/// The program's file, of the name `name`, in what stands at `place`.
fn program_in(system: System, place: &Path, name: &OsStr) -> PathBuf {
    match system {
        System::MacosUniversal => place.join("Contents/MacOS").join(name),
        System::WindowsX64 => place.to_path_buf(),
        System::LinuxX64Archive | System::LinuxX64Flatpak => place.join(name),
    }
}

/// The names an installation makes beside the program.
#[derive(Clone, Debug)]
struct Beside {
    /// Unix: the new version, and after the exchange the old one. Windows: the copy of the old one
    /// that goes back.
    staged: PathBuf,
    /// Where the program at its place goes for a moment: a volume without an exchange, and on
    /// Windows a program that still runs.
    aside: PathBuf,
    /// Windows: what a setup cut short leaves.
    fresh: Option<PathBuf>,
}

impl Beside {
    fn of(system: System, place: &Path, attempt: &str) -> Beside {
        let name = place.file_name().unwrap_or_default();
        let named = |head: &str, tail: &str| {
            let mut whole = OsString::from(head);
            whole.push(name);
            whole.push(tail);
            place.with_file_name(whole)
        };
        match system {
            System::WindowsX64 => Beside {
                staged: named("", ".update"),
                aside: named("", ".old"),
                fresh: Some(named("", ".new")),
            },
            _ => Beside {
                staged: named(".", &format!(".{attempt}.update")),
                aside: named(".", &format!(".{attempt}.old")),
                fresh: None,
            },
        }
    }

    /// Deletes all that stands there; whether nothing is left.
    fn delete(&self) -> bool {
        let names = [Some(&self.staged), Some(&self.aside), self.fresh.as_ref()];
        let gone = names.into_iter().flatten().map(|path| delete(path));
        gone.fold(true, |all, gone| all & gone)
    }
}

/// [`PLAN`]: what one press means to do, written before anything it stands for is made and deleted
/// last. Every other path follows from the place and from `try`.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Plan {
    #[serde(flatten)]
    left: Left,
    /// The signed text.
    text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    uninstall: Option<Uninstall>,
}

/// What a later start reads of a plan, whatever version wrote it.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Left {
    #[serde(flatten)]
    mark: Mark,
    place: PathBuf,
}

impl Left {
    /// The plan in `folder`; one that does not read, or of a `try` of another form, is none.
    fn read(folder: &Path) -> Option<Left> {
        let left: Left = read(&folder.join(PLAN))?;
        left.mark.is_whole().then_some(left)
    }
}

/// One press and the build it is for: [`WANTED`] and [`STARTED`] hold it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    format: u64,
    /// 32 hex digits made at the press: nothing an earlier one left is taken for this one's.
    #[serde(rename = "try")]
    attempt: String,
    version: String,
    number: u32,
}

impl Mark {
    fn new(build: &Build) -> Mark {
        // Each state is keyed by the system's random bytes (`RandomState::new`).
        let half = |salt: u32| {
            let mut hasher = RandomState::new().build_hasher();
            hasher.write_u32(salt);
            hasher.write_u32(std::process::id());
            hasher.write_u128(since(UNIX_EPOCH).as_nanos());
            hasher.finish()
        };
        Mark {
            format: FORMAT,
            attempt: format!("{:016x}{:016x}", half(0), half(1)),
            version: build.version(),
            number: build.number(),
        }
    }

    fn is_whole(&self) -> bool {
        crate::from_hex::<16>(&self.attempt).is_some()
    }

    fn build(&self) -> Option<Build> {
        Build::new(&self.version, self.number)
    }

    /// The mark a helper that waits for this very program has left in its state folder.
    pub fn wanted(own: &Own<'_>) -> Option<Mark> {
        Mark::for_build(own.state, own.build()?)
    }

    /// The mark a helper that waits for `build` has left in `state`.
    fn for_build(state: &Path, build: Build) -> Option<Mark> {
        let mark: Mark = read(&state.join(WANTED))?;
        (mark.build() == Some(build) && mark.is_whole()).then_some(mark)
    }

    /// Written in the state folder `state` for the start of the version `of`, in place of whatever
    /// an earlier press left there.
    pub fn want(state: &Path, of: &Signed) -> io::Result<Mark> {
        let mark = Mark::new(of.build());
        mark.wait(state)?;
        Ok(mark)
    }

    /// [`WANTED`] is this one from now on, and nothing has answered it.
    fn wait(&self, state: &Path) -> io::Result<()> {
        Mark::forget(state);
        write(state, WANTED, self)
    }

    /// Whether the version it is for has answered it in the state folder `state`.
    pub fn is_answered(&self, state: &Path) -> bool {
        read(&state.join(STARTED)).as_ref() == Some(self)
    }

    /// Deletes [`WANTED`] and [`STARTED`] in the state folder `state`.
    pub fn forget(state: &Path) {
        delete(&state.join(WANTED));
        delete(&state.join(STARTED));
    }

    /// Answers it in the state folder `state`: the program's window is drawn, and its files are
    /// being opened.
    pub fn answer(&self, state: &Path) {
        if let Err(error) = write(state, STARTED, self) {
            tracing::warn!(%error, "the start of the new version is not told");
        }
    }
}

/// Whether an update is under way in the state folder `state` of a program of the build `build`:
/// files lie there to be opened again, or a helper waits for this very build, which has not
/// answered yet. Such a start keeps to itself, and a copy that runs takes no files of another: the
/// one that ends after the update would have them, or the new version would end before its mark.
pub fn under_way(state: &Path, build: Option<&Build>) -> bool {
    let listed = std::fs::metadata(state.join(REOPEN)).is_ok_and(|list| list.len() > 0);
    listed || build.is_some_and(|build| helper_waits(state, build))
}

/// Whether a helper waits, by the state folder `state`, for a start of the build `build`, which has
/// not answered yet.
pub fn helper_waits(state: &Path, build: &Build) -> bool {
    Mark::for_build(state, build.clone()).is_some_and(|mark| !mark.is_answered(state))
}

/// Whether the last installation failed and nobody has been told: only a program's own start tells
/// it, so such a start gives its files to no other copy.
pub fn failure_untold(state: &Path, running: &Build) -> bool {
    Failed::kept(state, running).is_some_and(|failed| !failed.shown)
}

/// [`FAILED`]: the last installation that failed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failed {
    #[serde(flatten)]
    mark: Mark,
    /// [`Error::code`].
    pub code: String,
    /// The system's own words, where the code has some.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    /// The bytes a full disk has no room for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// The old version that could not be put back, and where it lies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<OldVersion>,
    /// The package, checked and on the disk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<PathBuf>,
    /// The person has seen it.
    #[serde(default)]
    pub shown: bool,
}

/// The old version that stands at its place no more.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OldVersion {
    pub version: String,
    pub path: PathBuf,
}

impl Failed {
    /// The installation of `of` failed before the program ended; the person sees it now, and the
    /// state folder `state` keeps it.
    pub fn now(state: &Path, of: &Signed, why: &Error) -> Failed {
        let mut failed = Failed::new(&Mark::new(of.build()), why);
        failed.show(state);
        failed
    }

    fn new(mark: &Mark, why: &Error) -> Failed {
        let words = match why {
            Error::Exchange(words) | Error::Refused(words) => Some(words.clone()),
            _ => None,
        };
        Failed {
            mark: mark.clone(),
            code: why.code().unwrap_or("update.interrupted").to_string(),
            words,
            size: match why {
                Error::Space(size) => Some(*size),
                _ => None,
            },
            kept: None,
            package: None,
            shown: false,
        }
    }

    /// The one kept in the state folder of the program `running`. Once that is no older than the
    /// build that failed, the file is deleted; but a person who has not read yet that their old
    /// version lies elsewhere reads it first.
    pub fn kept(state: &Path, running: &Build) -> Option<Failed> {
        let failed: Failed = read(&state.join(FAILED))?;
        let past = failed.build().is_none_or(|failed| *running >= failed);
        if past && (failed.kept.is_none() || failed.shown) {
            delete(&state.join(FAILED));
            return None;
        }
        Some(failed)
    }

    /// The build that failed.
    pub fn build(&self) -> Option<Build> {
        self.mark.build()
    }

    /// Whether another try of the same build would most likely fail again. The other failures are
    /// no fault of the build: a second window, a sign-out, a full disk.
    pub fn of_the_build(&self) -> bool {
        const BUILD: [&str; 5] = [
            "update.package",
            "update.exchange",
            "update.installed",
            "update.start",
            "update.refused",
        ];
        BUILD.contains(&self.code.as_str())
    }

    /// Keeps in `state` that the person has seen it.
    pub fn show(&mut self, state: &Path) {
        self.shown = true;
        if let Err(error) = write(state, FAILED, self) {
            tracing::warn!(%error, "the failure of the update is not kept as seen");
        }
    }
}

/// The lines of the helper, and of the system's tools in between; the next start repeats them
/// into its own log.
struct Log(Option<File>);

impl Log {
    fn open(folder: &Path) -> Log {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(folder.join(LOG));
        Log(file.ok())
    }

    fn line(&self, text: &str) {
        if let Some(mut file) = self.0.as_ref() {
            let _ = writeln!(file, "{} {text}", since(UNIX_EPOCH).as_secs());
        }
    }

    /// Where a tool writes.
    #[cfg(unix)]
    fn output(&self) -> Stdio {
        let file = self.0.as_ref().and_then(|file| file.try_clone().ok());
        file.map_or_else(Stdio::null, Stdio::from)
    }
}

fn since(time: SystemTime) -> Duration {
    time.elapsed().unwrap_or_default()
}

/// The lock of the exchange folder `folder`, alone; none for whatever cause.
fn hold(folder: &Path) -> io::Result<File> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(folder.join(LOCK))?;
    lock.try_lock()?;
    Ok(lock)
}

/// The JSON of the file at `path`; one that is there and does not read is a line in the log.
fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = std::fs::read(path).ok().filter(|bytes| !bytes.is_empty())?;
    serde_json::from_slice(&bytes)
        .inspect_err(|error| tracing::warn!(%error, path = %path.display(), "it does not read"))
        .ok()
}

/// Writes `value` as the file `name` of `folder`: whole or not at all, and on the disk.
fn write(folder: &Path, name: &str, value: &impl Serialize) -> io::Result<()> {
    write_bytes(folder, name, &serde_json::to_vec(value)?)
}

fn write_bytes(folder: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let temporary = folder.join(format!("{name}.{}.tmp", std::process::id()));
    let mut file = File::create(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temporary, folder.join(name))?;
    sync_folder(folder)
}

/// Puts the names in `folder` on the disk: a file's own flush does not cover its name
/// (https://man7.org/linux/man-pages/man2/fsync.2.html). Windows has no such call for a folder.
fn sync_folder(folder: &Path) -> io::Result<()> {
    if cfg!(unix) {
        File::open(folder)?.sync_all()?;
    }
    Ok(())
}

/// Puts the file or the folder at `path` on the disk with all it holds.
#[cfg(unix)]
fn sync(path: &Path) -> io::Result<()> {
    let kind = std::fs::symlink_metadata(path)?.file_type();
    if kind.is_dir() {
        for item in std::fs::read_dir(path)? {
            sync(&item?.path())?;
        }
    }
    if !kind.is_symlink() {
        File::open(path)?.sync_all()?;
    }
    Ok(())
}

/// Copies the file `from` to `to` and puts it on the disk.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::copy(from, to)?;
    // Windows flushes a file opened for writing alone
    // (https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-flushfilebuffers).
    OpenOptions::new().append(true).open(to)?.sync_all()
}

/// Whether anything stands at `path`, a link that leads nowhere too.
fn is_there(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// Deletes the file or the folder at `path`; whether nothing stands there any more.
fn delete(path: &Path) -> bool {
    let deleted = match std::fs::symlink_metadata(path) {
        Ok(what) if what.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(error) => Err(error),
    };
    match deleted {
        Ok(()) => true,
        Err(error) if error.kind() == io::ErrorKind::NotFound => true,
        Err(error) => {
            tracing::warn!(%error, path = %path.display(), "it is not deleted yet");
            false
        }
    }
}

/// Empties the exchange folder `folder`, whose lock the caller holds: first what is attached and
/// what stands beside the program by the plan `left`, the plan last. What cannot be deleted stays
/// with the plan for the next start. Whether nothing stayed.
fn clear(folder: &Path, system: System, left: Option<&Left>) -> bool {
    if let Ok(lines) = std::fs::read_to_string(folder.join(LOG)) {
        for line in lines.lines() {
            tracing::info!(line, "the helper of the update");
        }
    }
    let items: Vec<PathBuf> = (std::fs::read_dir(folder).into_iter().flatten().flatten())
        .map(|item| item.path())
        .collect();
    let mut gone = true;
    for item in &items {
        let name = item.file_name().and_then(OsStr::to_str).unwrap_or_default();
        gone &= match name {
            LOCK | PLAN => true,
            // The helper's bundle has the name the person gave the program.
            name if name.starts_with(MOUNT) && !name.ends_with(".app") => {
                exchange::detach(item);
                // Never what is inside: an image that is still there.
                std::fs::remove_dir(item).is_ok()
            }
            _ => delete(item),
        };
    }
    if let Some(left) = left {
        gone &= Beside::of(system, &left.place, &left.mark.attempt).delete();
    }
    gone && delete(&folder.join(PLAN))
}

/// `command` without input and output.
fn quiet(command: &mut Command) -> &mut Command {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
}

/// `command` in a process group of its own, so that a signal to the program's does not reach it.
fn apart(command: &mut Command) -> &mut Command {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    command
}

/// Runs `command` to its end; after `limit`, or at the stop, it is ended and there is no answer.
fn run(command: &mut Command, limit: Duration, stop: &Stop) -> io::Result<Option<ExitStatus>> {
    let mut child = command.spawn()?;
    let until = Instant::now() + limit;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if stop.is_stopped() || Instant::now() >= until {
            child.end();
            return Ok(None);
        }
        std::thread::sleep(PAUSE);
    }
}

/// Tries `step` until it succeeds or `limit` is over; then its last error.
#[cfg(windows)]
fn retry<T>(limit: Duration, mut step: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let until = Instant::now() + limit;
    loop {
        match step() {
            Err(_) if Instant::now() < until => std::thread::sleep(PAUSE),
            ended => return ended,
        }
    }
}
