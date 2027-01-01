//! The files beside the opened one, as a format's reader and a maker of a PDF ask of them:
//! the numbers of a document's files ([`Roll`]), what an
//! opening asked and was told ([`Snapshot`]), by which every other instance is answered, and the calls
//! themselves ([`Calls`]), each with one helper thread for the disk.
//!
//! A call of the system may stand for as long as a person thinks before its question, or a server is
//! down, and cannot be ended from outside. So the thread is left behind by a stop, remembered by the
//! folder ([`Folders`]), and the next call there waits for it in place of beginning another.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak, mpsc};
use std::time::{Duration, Instant};

use ifpdf_view_extension as wire;
use ifpdf_view_host::Stop;
use ifpdf_view_host::neighbors::{self, Lost, NAMES_MOST, Seen, Shut};
use serde_json::{Value, json};

use crate::Error;

/// The most files looked at for one open document.
pub(crate) const FILES_MOST: usize = 128;
/// The most names a call may ask by [`wire::Query::FileNamed`]: no folder is searched by guessing.
const NAMED_MOST: usize = 16;
/// The most bytes of files beside the opened one a making reads, by their lengths: 2.4 times the
/// heaviest job measured.
const MADE_MOST: u64 = 4 << 30;
/// How often a call that waits for the disk looks at its stop.
const LOOK: Duration = Duration::from_millis(20);

/// What the session has for all folders: the threads left behind, and the bounds, others in tests.
pub(crate) struct Folders {
    /// Each with the folder it stands in, as long as it runs.
    left: Mutex<Vec<(PathBuf, Weak<()>)>>,
    names: AtomicUsize,
    bytes: AtomicU64,
    #[cfg(test)]
    hook: Mutex<Option<Hook>>,
}

/// What a test does on the helper thread before a folder is listed.
#[cfg(test)]
type Hook = Arc<dyn Fn() + Send + Sync>;

impl Default for Folders {
    fn default() -> Folders {
        Folders {
            left: Mutex::default(),
            names: AtomicUsize::new(NAMES_MOST),
            bytes: AtomicU64::new(MADE_MOST),
            #[cfg(test)]
            hook: Mutex::default(),
        }
    }
}

impl Folders {
    /// Lists `names` names at most, and gives a making `bytes` of other files.
    pub(crate) fn bound(&self, names: usize, bytes: u64) {
        self.names.store(names, Ordering::Relaxed);
        self.bytes.store(bytes, Ordering::Relaxed);
    }

    /// Does `hook` on the helper thread before each listing.
    #[cfg(test)]
    pub(crate) fn hooked(&self, hook: impl Fn() + Send + Sync + 'static) {
        *self.hook.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(hook));
    }

    /// Whether a thread left behind still stands in `folder`.
    fn stands(&self, folder: &Path) -> bool {
        let mut left = self.left.lock().unwrap_or_else(PoisonError::into_inner);
        left.retain(|(_, thread)| thread.strong_count() > 0);
        left.iter().any(|(other, _)| other == folder)
    }

    fn leave(&self, folder: &Path, thread: Weak<()>) {
        (self.left.lock())
            .unwrap_or_else(PoisonError::into_inner)
            .push((folder.to_path_buf(), thread));
    }

    /// The names beside `opened`, on the helper thread.
    fn list(&self, opened: &Path, extensions: &[String]) -> std::io::Result<neighbors::Listed> {
        #[cfg(test)]
        {
            let hook = (self.hook.lock().unwrap_or_else(PoisonError::into_inner)).clone();
            if let Some(hook) = hook {
                hook();
            }
        }
        neighbors::list(opened, extensions, self.names.load(Ordering::Relaxed))
    }
}

type Work = Box<dyn FnOnce() + Send>;

/// The helper thread of one call, begun at its first touch of the disk.
struct Helper {
    folders: Arc<Folders>,
    thread: Option<(mpsc::Sender<Work>, Weak<()>)>,
    stop: Stop,
    /// For the log: the files touched, the bytes read, the time on the disk.
    files: usize,
    bytes: u64,
    time: Duration,
}

impl Helper {
    fn new(folders: &Arc<Folders>) -> Helper {
        Helper {
            folders: Arc::clone(folders),
            thread: None,
            stop: Stop::new(),
            files: 0,
            bytes: 0,
            time: Duration::ZERO,
        }
    }

    /// What `work` gives of `folder`, made on the thread; none once `ends` says so, the thread left
    /// where it stands.
    fn run<T: Send + 'static>(
        &mut self,
        folder: &Path,
        ends: &dyn Fn() -> bool,
        work: impl FnOnce(&Stop) -> T + Send + 'static,
    ) -> Option<T> {
        let started = Instant::now();
        let mut waits = false;
        while self.folders.stands(folder) {
            if ends() {
                return None;
            }
            if !std::mem::replace(&mut waits, true) {
                tracing::info!("the folder has not answered an earlier call, which is waited for");
            }
            std::thread::sleep(LOOK);
        }
        let (tell, told) = mpsc::channel();
        let stop = self.stop.clone();
        let work: Work = Box::new(move || {
            let _ = tell.send(work(&stop));
        });
        let (sender, running) = self.thread()?;
        sender.send(work).ok()?;
        loop {
            match told.recv_timeout(LOOK) {
                Ok(answer) => {
                    self.time += started.elapsed();
                    return Some(answer);
                }
                Err(mpsc::RecvTimeoutError::Timeout) if !ends() => {}
                // Stopped; or it panicked, and its thread is gone.
                Err(_) => break,
            }
        }
        self.stop.stop();
        self.folders.leave(folder, running);
        self.thread = None;
        None
    }

    fn thread(&mut self) -> Option<(mpsc::Sender<Work>, Weak<()>)> {
        if self.thread.is_none() {
            let (give, given) = mpsc::channel::<Work>();
            let running = Arc::new(());
            let weak = Arc::downgrade(&running);
            let body = move || {
                let _running = running;
                while let Ok(work) = given.recv() {
                    work();
                }
            };
            let thread = std::thread::Builder::new().name("files-beside".to_string());
            thread.spawn(body).ok()?;
            self.thread = Some((give, weak));
        }
        self.thread.clone()
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        if self.time > Duration::ZERO {
            let ms = self.time.as_millis();
            tracing::info!(files = self.files, bytes = self.bytes, ms, "files beside");
        }
    }
}

/// A file of a document but the opened one.
#[derive(Clone, Debug)]
struct Entry {
    path: PathBuf,
    name: String,
}

/// The files of an open document by their numbers, from 1: over its reloads and openings again. A
/// number is given once.
#[derive(Default)]
pub(crate) struct Roll(Mutex<Vec<Entry>>);

impl Roll {
    fn with<T>(&self, call: impl FnOnce(&mut Vec<Entry>) -> T) -> T {
        call(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The number of the file `name` of `folder`.
    fn number(&self, folder: &Path, name: &str) -> u32 {
        let path = folder.join(name);
        self.with(|files| {
            let known = files.iter().position(|entry| entry.path == path);
            number(known.unwrap_or_else(|| {
                files.push(Entry {
                    path,
                    name: name.to_string(),
                });
                files.len() - 1
            }))
        })
    }

    fn entry(&self, file: u32) -> Option<Entry> {
        let at = usize::try_from(file).ok()?.checked_sub(1)?;
        self.with(|files| files.get(at).cloned())
    }
}

fn number(at: usize) -> u32 {
    u32::try_from(at + 1).unwrap_or(u32::MAX)
}

/// What came of a look at a file.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Looked {
    There(Seen),
    Shut(Shut),
}

/// A file a description looked at.
#[derive(Clone, Debug)]
struct Record {
    path: PathBuf,
    name: String,
    added: bool,
    looked: Looked,
    /// Its reading failed while the document was described: with this code, for this reason.
    failed: Option<(&'static str, String)>,
}

/// What the first `Describe` of an opening asked of the files beside, and what it was told: all other
/// instances are answered by it.
#[derive(Clone, Default, Debug)]
pub(crate) struct Snapshot {
    list: Option<wire::FilesBeside>,
    files: BTreeMap<u32, Record>,
}

impl Snapshot {
    /// What the pictures are kept by: each file looked at but the opened one, by its name.
    pub(super) fn key(&self) -> Value {
        let mut files: Vec<Value> = (self.files.values())
            .map(|record| {
                let state = match (&record.failed, &record.looked) {
                    (Some((code, _)), _) => json!(code),
                    (None, Looked::There(seen)) => json!(seen.version.as_str()),
                    (None, Looked::Shut(Shut::Absent)) => json!("absent"),
                    (None, Looked::Shut(Shut::Refused(_))) => json!("closed"),
                };
                json!([record.name, record.added, state])
            })
            .collect();
        files.sort_by_key(Value::to_string);
        Value::Array(files)
    }
}

/// The opened file, as the files beside it are found and told.
#[derive(Clone)]
pub(crate) struct Opened {
    /// The path it was opened by: its folder is the one looked into.
    pub path: PathBuf,
    pub length: u64,
    pub modified: Option<u64>,
}

/// What a call may ask.
enum Mode {
    /// The first `Describe` of an opening: what it asks is written down.
    First,
    /// Any other instance, and every draw: by what was written down alone.
    Later,
    Make {
        names: usize,
        bytes: u64,
    },
}

/// How a question or a reading ends without its answer.
pub(super) enum Ends {
    /// The call is stopped.
    Stopped,
    /// The reader's own fault; the call goes on.
    No(String),
    /// The file is lost, by a code of the interface; the call goes on.
    Lost(&'static str, String),
}

/// Why a file the person picked is not added.
pub(super) enum Picked {
    Stopped,
    No(Error),
}

/// The questions of one call about the files beside.
pub(super) struct Calls<'c> {
    mode: Mode,
    opened: &'c Opened,
    extensions: &'c [String],
    roll: Arc<Roll>,
    /// The numbers of those the person added, as they were added.
    added: &'c [u32],
    snapshot: Cow<'c, Snapshot>,
    helper: Helper,
    /// The first file lost since the document was described: its code, its name, the reason.
    pub(super) lost: Option<(&'static str, String, String)>,
    /// The files a making has read.
    read: Vec<u32>,
}

impl<'c> Calls<'c> {
    fn new(
        mode: Mode,
        (opened, extensions): (&'c Opened, &'c [String]),
        roll: Arc<Roll>,
        folders: &Arc<Folders>,
    ) -> Calls<'c> {
        Calls {
            mode,
            opened,
            extensions,
            roll,
            added: &[],
            snapshot: Cow::Owned(Snapshot::default()),
            helper: Helper::new(folders),
            lost: None,
            read: Vec::new(),
        }
    }

    pub(super) fn first(
        of: (&'c Opened, &'c [String]),
        (roll, added): (&Arc<Roll>, &'c [u32]),
        folders: &Arc<Folders>,
    ) -> Calls<'c> {
        Calls {
            added,
            ..Calls::new(Mode::First, of, Arc::clone(roll), folders)
        }
    }

    /// The number of the file at `path`, which the person picked for the document: none of those it
    /// has added, nor the opened one, and one that can be read.
    pub(super) fn picked(&mut self, path: &Path, ends: &dyn Fn() -> bool) -> Result<u32, Picked> {
        let typed = path.to_path_buf();
        let (folder, own) = (self.folder(), self.folder().to_path_buf());
        let from = path.parent().unwrap_or(Path::new("."));
        let opened = self.opened.path.clone();
        let found = self.helper.run(from, ends, move |_| {
            let path = neighbors::on_disk(&typed);
            let same = path.parent().map(Path::to_path_buf) == own.canonicalize().ok();
            // The opened one may have been asked for by other letters than the disk's too.
            let open = same && neighbors::on_disk(&opened) == path;
            (path, same, open)
        });
        let (path, same, open) = found.ok_or(Picked::Stopped)?;
        let name = (path.file_name().unwrap_or_default().to_string_lossy()).into_owned();
        let path = match same {
            true => folder.join(&name),
            false => path,
        };
        if open || path == self.opened.path {
            return Err(Picked::No(Error::new("beside.open").arg("name", name)));
        }
        let number = self.roll.number(path.parent().unwrap_or(folder), &name);
        if self.added.contains(&number) {
            return Err(Picked::No(Error::new("beside.open").arg("name", name)));
        }
        match self.look(&path, ends) {
            Ok(Looked::There(_)) => Ok(number),
            Ok(Looked::Shut(Shut::Absent)) => {
                Err(Picked::No(Error::new("beside.changed").arg("name", name)))
            }
            Ok(Looked::Shut(Shut::Refused(reason))) => Err(Picked::No(
                Error::new("beside.refused")
                    .arg("name", name)
                    .arg("reason", reason),
            )),
            Err(_) => Err(Picked::Stopped),
        }
    }

    pub(super) fn later(
        of: (&'c Opened, &'c [String]),
        roll: &Arc<Roll>,
        folders: &Arc<Folders>,
        snapshot: &'c Snapshot,
    ) -> Calls<'c> {
        Calls {
            snapshot: Cow::Borrowed(snapshot),
            ..Calls::new(Mode::Later, of, Arc::clone(roll), folders)
        }
    }

    pub(super) fn make(of: (&'c Opened, &'c [String]), folders: &Arc<Folders>) -> Calls<'c> {
        let mode = Mode::Make {
            names: 0,
            bytes: folders.bytes.load(Ordering::Relaxed),
        };
        Calls::new(mode, of, Arc::default(), folders)
    }

    /// What was asked and told.
    pub(super) fn taken(self) -> Snapshot {
        self.snapshot.clone().into_owned()
    }

    fn folder(&self) -> &'c Path {
        self.opened.path.parent().unwrap_or(Path::new("."))
    }

    /// The opened file as it was read.
    fn opened_there(&self) -> wire::FileBeside {
        wire::FileBeside::There {
            file: 0,
            length: self.opened.length,
            modified: self.opened.modified,
        }
    }

    /// The answer to a question about files; `ends` is the call's stop.
    pub(super) fn ask(
        &mut self,
        query: wire::Query,
        ends: &dyn Fn() -> bool,
    ) -> Result<wire::Answer, Ends> {
        let making = matches!(self.mode, Mode::Make { .. });
        match query {
            wire::Query::FilesBeside if !making => {
                self.files_beside(ends).map(wire::Answer::FilesBeside)
            }
            wire::Query::FileOf { file } if !making => {
                self.file_of(file, ends).map(wire::Answer::FileBeside)
            }
            wire::Query::FileNamed { name } if making => {
                self.named(&name, ends).map(wire::Answer::FileBeside)
            }
            _ => Err(Ends::No("no such question in this call".to_string())),
        }
    }

    fn files_beside(&mut self, ends: &dyn Fn() -> bool) -> Result<wire::FilesBeside, Ends> {
        if let Some(list) = &self.snapshot.list {
            return Ok(list.clone());
        }
        if !matches!(self.mode, Mode::First) {
            return Err(unasked());
        }
        let folder = self.folder();
        let listed = match neighbors::portal(folder) {
            true => Err(wire::Closed::Portal),
            false => {
                let (folders, opened) =
                    (Arc::clone(&self.helper.folders), self.opened.path.clone());
                let extensions = self.extensions.to_vec();
                let list = move |_: &Stop| folders.list(&opened, &extensions);
                let listed = (self.helper.run(folder, ends, list)).ok_or(Ends::Stopped)?;
                listed.map_err(|error| {
                    tracing::info!(%error, "the folder is not listed");
                    wire::Closed::Refused
                })
            }
        };
        let neighbor = |file, name, added| wire::Neighbor { file, name, added };
        let own = || {
            let name = self.opened.path.file_name().unwrap_or_default();
            neighbor(0, name.to_string_lossy().into_owned(), false)
        };
        let added = self.added;
        let mut list = match listed {
            Ok(listed) => wire::FilesBeside {
                // One added stands once, among those added.
                files: (listed.names.into_iter().enumerate())
                    .map(|(at, name)| match at == listed.opened {
                        true => neighbor(0, name, false),
                        false => neighbor(self.roll.number(folder, &name), name, false),
                    })
                    .filter(|one| !added.contains(&one.file))
                    .collect(),
                more: listed.more,
                closed: None,
            },
            Err(closed) => wire::FilesBeside {
                files: vec![own()],
                more: false,
                closed: Some(closed),
            },
        };
        let of = |file: &u32| Some(neighbor(*file, self.roll.entry(*file)?.name, true));
        list.files.extend(added.iter().filter_map(of));
        self.snapshot.to_mut().list = Some(list.clone());
        Ok(list)
    }

    fn file_of(&mut self, file: u32, ends: &dyn Fn() -> bool) -> Result<wire::FileBeside, Ends> {
        if file == 0 {
            return Ok(self.opened_there());
        }
        Ok(told(file, &self.looked(file, ends)?.looked))
    }

    /// What is written down of `file`, which the first description looks at where it has not.
    fn looked(&mut self, file: u32, ends: &dyn Fn() -> bool) -> Result<&Record, Ends> {
        if !self.snapshot.files.contains_key(&file) {
            if !matches!(self.mode, Mode::First) {
                return Err(unasked());
            }
            let listed = (self.snapshot.list.iter()).flat_map(|list| &list.files);
            let entry = self.roll.entry(file);
            let Some(entry) = entry.filter(|_| listed.clone().any(|one| one.file == file)) else {
                return Err(Ends::No(format!("no file {file}")));
            };
            if self.snapshot.files.len() >= FILES_MOST - 1 {
                return Err(Ends::No(format!("over {FILES_MOST} files of one document")));
            }
            let looked = self.look(&entry.path, ends)?;
            let record = Record {
                path: entry.path,
                name: entry.name,
                added: self.added.contains(&file),
                looked,
                failed: None,
            };
            self.snapshot.to_mut().files.insert(file, record);
        }
        (self.snapshot.files.get(&file)).ok_or_else(|| Ends::No(format!("no file {file}")))
    }

    fn look(&mut self, path: &Path, ends: &dyn Fn() -> bool) -> Result<Looked, Ends> {
        let (folder, of) = (path.parent().unwrap_or(Path::new(".")), path.to_path_buf());
        let looked = (self.helper).run(folder, ends, move |_| neighbors::look(&of));
        self.helper.files += 1;
        Ok(match looked.ok_or(Ends::Stopped)? {
            Ok(seen) => Looked::There(seen),
            Err(shut) => Looked::Shut(shut),
        })
    }

    fn named(&mut self, name: &str, ends: &dyn Fn() -> bool) -> Result<wire::FileBeside, Ends> {
        let Mode::Make { names, bytes } = &mut self.mode else {
            return Err(unasked());
        };
        let left = *bytes;
        *names += 1;
        if *names > NAMED_MOST {
            return Err(Ends::No(format!("over {NAMED_MOST} names in a call")));
        }
        if !neighbors::plain_name(name) {
            return Err(Ends::No(format!("{name:?} is no plain name")));
        }
        let folder = self.folder();
        let path = folder.join(name);
        if path == self.opened.path {
            return Ok(self.opened_there());
        }
        let looked = self.look(&path, ends)?;
        if let Looked::Shut(Shut::Absent) = looked
            && neighbors::portal(folder)
        {
            return Ok(wire::FileBeside::Closed(wire::Closed::Portal));
        }
        let Looked::There(seen) = &looked else {
            return Ok(told(0, &looked));
        };
        let file = self.roll.number(folder, name);
        if seen.length > left && !self.read.contains(&file) {
            return Ok(wire::FileBeside::Large {
                length: seen.length,
            });
        }
        let answer = told(file, &looked);
        let record = Record {
            path,
            name: name.to_string(),
            added: false,
            looked,
            failed: None,
        };
        self.snapshot.to_mut().files.insert(file, record);
        Ok(answer)
    }

    /// `length` bytes at `at` of the version of `file` that was looked at.
    pub(super) fn read(
        &mut self,
        file: u32,
        at: u64,
        length: u32,
        ends: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, Ends> {
        let record = self.looked(file, ends)?;
        if let Some((code, reason)) = &record.failed {
            return Err(Ends::Lost(code, reason.clone()));
        }
        let seen = match &record.looked {
            Looked::There(seen) => seen.clone(),
            Looked::Shut(_) => return Err(Ends::No(format!("the file {file} is not there"))),
        };
        if at
            .checked_add(u64::from(length))
            .is_none_or(|to| to > seen.length)
        {
            let whole = seen.length;
            return Err(Ends::No(format!(
                "{length} bytes at {at} of a file of {whole}"
            )));
        }
        let (path, name) = (record.path.clone(), record.name.clone());
        if let Mode::Make { bytes, .. } = &mut self.mode
            && !self.read.contains(&file)
        {
            let Some(left) = bytes.checked_sub(seen.length) else {
                return Err(Ends::No(
                    "over what a call reads of other files".to_string(),
                ));
            };
            *bytes = left;
            self.read.push(file);
        }
        let folder = path.parent().unwrap_or(Path::new(".")).to_path_buf();
        let read = (self.helper).run(&folder, ends, move |stop| {
            neighbors::read(&path, &seen, at, length, stop)
        });
        let (code, reason) = match read.ok_or(Ends::Stopped)? {
            Ok(bytes) => {
                self.helper.bytes += bytes.len() as u64;
                return Ok(bytes);
            }
            Err(Lost::Stopped) => return Err(Ends::Stopped),
            Err(Lost::Gone) => (wire::GONE, "it is no longer there".to_string()),
            Err(Lost::Changed) => (wire::CHANGED, "it has changed".to_string()),
            Err(Lost::Refused(reason)) => (wire::REFUSED, reason),
        };
        tracing::info!(code, %reason, "a file beside is not read");
        match self.mode {
            Mode::First => {
                if let Some(record) = self.snapshot.to_mut().files.get_mut(&file) {
                    record.failed = Some((code, reason.clone()));
                }
            }
            Mode::Later => {
                self.lost.get_or_insert((code, name, reason.clone()));
            }
            Mode::Make { .. } => {}
        }
        Err(Ends::Lost(code, reason))
    }

    /// Whether what `snapshot` holds is so on the disk now: the recorded questions asked anew. A file
    /// whose reading failed is another one.
    pub(super) fn stands(&mut self, snapshot: &Snapshot, ends: &dyn Fn() -> bool) -> bool {
        if snapshot.list.is_some() && self.files_beside(ends).ok() != snapshot.list {
            return false;
        }
        (snapshot.files.values()).all(|record| {
            record.failed.is_none()
                && self.look(&record.path, ends).ok().as_ref() == Some(&record.looked)
        })
    }
}

/// What the first description did not ask could not count in what the pictures are kept by.
fn unasked() -> Ends {
    Ends::No("not asked as the document was first described".to_string())
}

fn told(file: u32, looked: &Looked) -> wire::FileBeside {
    match looked {
        Looked::There(seen) => wire::FileBeside::There {
            file,
            length: seen.length,
            modified: seen.modified,
        },
        Looked::Shut(Shut::Absent) => wire::FileBeside::Absent,
        Looked::Shut(Shut::Refused(_)) => wire::FileBeside::Closed(wire::Closed::Refused),
    }
}
