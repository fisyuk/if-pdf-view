//! The host "files on a disk": what View uses when it stands alone. A local file is registered
//! by [`DiskHost::handle`] and named by an opaque handle afterwards; the path stays inside, but for
//! View's own guard of the open files ([`DiskHost::path`]).
//!
//! The version tag of a file is its length and modification time; an edit by another program
//! that keeps both is not detected (a stated limit); [`crate::watch`] looks at files by the same tag.
//!
//! [`Documents::append`] takes an in-process mutex for the path, opens the file for reading and
//! writing (`std::fs::File::lock` fails on Windows on a handle opened append-only), takes its
//! exclusive lock, re-reads the tag under both, looks whether the path still names this file, seeks
//! to the end, appends, syncs, and looks at the path again. So two windows or two processes appending
//! to one base give one new version and one [`HostError::Changed`], and nothing is added to a file
//! that another program has renamed away. A write that fails is cut back: the file has the base's
//! length and time again, so its tag is the base's. Where the length cannot be set, the file keeps a
//! rest of the addition: [`HostError::Torn`]. Both locks are tried every 50 ms with a look at the
//! caller's [`Stop`] before each try; from the first byte on no stop is heard, and
//! [`DiskHost::finish_appends`] keeps the end of the program from cutting an append.
//!
//! A file server may give a file another time after the append, for good or for a second.
//! So a version keeps the name it was first told by, and
//! another tag becomes one more name of it once the bytes under it were compared by digest: the time
//! alone proves nothing. The session tells what a window shows ([`DiskHost::hold`]); a tag nobody knows
//! on a file as long as the newest version made from there is described as that version, with no byte
//! read, and compared before a read or an append by the version's name is served. The comparison takes
//! no lock of the file, and the call begins anew after it. Bytes of somebody else's are
//! [`HostError::Changed`], and are not read for it again.
//!
//! What stands between two writers:
//! - two windows of one program: the in-process mutex, on every system;
//! - two programs that lock, on one machine or two: the file's lock, which a network folder passes on to
//!   its server. On a macOS share a second handle of the same process is given
//!   the lock too;
//! - a program that takes no lock: the tag, compared right before the write, and the length at the path
//!   after it.
//!
//! What cannot be had: to hold off a program that takes no lock, and to notice one that writes between
//! the comparison of the tag and our first byte, some microseconds on a disk and a round trip or two on
//! a network folder. Both additions then begin at the same offset.
//!
//! A write that fails because another program has renamed the file away is [`HostError::Changed`] where
//! the path tells it surely: a file of another length stands there, or none does and its folder is
//! there. One of the same length stays [`HostError::Io`], for a full disk must not be told as another
//! program's write.
//!
//! [`Documents::read`] reads under the file's shared lock, waited for in the same way, and checks the
//! tag before and after; on a file system without file locks (the document portal that passes
//! files into a Flatpak sandbox fails `flock` with `ENOSYS`) it reads without the lock, and the
//! tag check still catches a change during the read. An append there fails: no remark is written
//! without the lock.
//!
//! Only the current version's bytes are served: a read of another tag is [`HostError::Changed`]. No
//! digest is given. The last 16 versions this host's appends made one on another are kept in memory
//! for the process, each with its base and at most 16 names more: [`Documents::describe_at`] answers
//! for each of them, so [`crate::append_rebuilt`] over this host builds on any of them. A version
//! another process or program made names no base.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::fs::{File, Metadata, OpenOptions, TryLockError};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sha2::{Digest as _, Sha256};

use crate::watch::{Look, unread};
use crate::{
    Appended, At, Digest, DocumentInfo, Documents, Handle, HostError, LINKS, Resources, Stop,
    VersionTag,
};

/// Bytes read between two looks at the stop flag.
pub(crate) const CHUNK: u64 = 1 << 20;

/// The rest between two tries of a lock that is held.
const TRY: Duration = Duration::from_millis(50);

/// The host "files on a disk".
#[derive(Debug, Default)]
pub struct DiskHost {
    files: Mutex<Files>,
    under_way: Mutex<UnderWay>,
    /// Told at the end of every append.
    ended: Condvar,
    ends: Mutex<Ends>,
}

#[derive(Debug, Default)]
struct Files {
    by_handle: HashMap<String, Arc<Entry>>,
    by_path: HashMap<PathBuf, String>,
    next: u64,
}

/// The appends that write, and whether another may begin: under one mutex, so an append is either
/// counted before the door closes, or writes nothing.
#[derive(Debug, Default)]
struct UnderWay {
    /// The handles' texts; an entry's own mutex lets one append at a time write to it.
    files: HashSet<String>,
    closed: bool,
}

/// An append that is counted: from before its first byte until its file is closed, for a server sets
/// the file's time there.
struct Counted<'a> {
    host: &'a DiskHost,
    doc: &'a str,
}

impl Drop for Counted<'_> {
    fn drop(&mut self) {
        self.host.under_way().files.remove(self.doc);
        self.host.ended.notify_all();
    }
}

/// The steps at the end of a write that a disk may refuse, taken from the system; a test gives its
/// own.
#[derive(Clone)]
struct Ends {
    full: Arc<Step>,
    /// The sync that follows one the file system does not know.
    plain: Arc<Step>,
    /// Sets the file's length back.
    cut: Arc<Cut>,
}

type Step = dyn Fn(&File) -> std::io::Result<()> + Send + Sync;
type Cut = dyn Fn(&File, u64) -> std::io::Result<()> + Send + Sync;

impl Default for Ends {
    fn default() -> Ends {
        Ends {
            full: Arc::new(File::sync_all),
            plain: Arc::new(plain),
            cut: Arc::new(File::set_len),
        }
    }
}

impl fmt::Debug for Ends {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ends").finish_non_exhaustive()
    }
}

/// A registered file: its canonical path, the in-process mutex of its appends and the versions this
/// host keeps of it.
#[derive(Debug)]
struct Entry {
    path: PathBuf,
    append: Mutex<()>,
    /// Never held over a look at the file, a read or a digest: the window's thread asks it at every
    /// poll.
    kept: Mutex<Kept>,
}

/// What is known of the versions of a file.
#[derive(Debug, Default)]
struct Kept {
    /// Each made on the one before it, the newest last; at most [`LINKS`].
    made: VecDeque<Made>,
    /// The version a window shows.
    held: Option<Held>,
    /// The names found by their bytes, the newest last; of one version at most [`LINKS`].
    proven: Vec<Proven>,
    /// The last tag whose bytes were found to be somebody else's.
    other: Option<VersionTag>,
}

/// A version an append of this host made, and its base, each by the name it was told by.
#[derive(Debug)]
struct Made {
    base: VersionTag,
    grown: Grown,
}

/// A version a window shows.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Held {
    version: VersionTag,
    length: u64,
    digest: Digest,
}

/// Another name of the version told as `of`.
#[derive(Debug)]
struct Proven {
    of: VersionTag,
    name: VersionTag,
}

/// What the file is by its own tag, the first that fits.
#[derive(Debug)]
enum Stands {
    /// The version told as this: the tag is a name of it.
    Is(VersionTag),
    /// As long as the newest version, told as this, under a tag nobody has compared.
    Doubt(VersionTag),
    Itself,
}

/// How the file answers a call by a version.
enum Meets {
    /// It is that version, or its own tag was asked for; with what it stands for.
    Served(Option<VersionTag>),
    /// It is to be compared first.
    Doubt,
    Another,
}

/// A version this host made by an append ([`DiskHost::grown`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grown {
    pub version: VersionTag,
    /// The length of the whole version.
    pub length: u64,
    /// The digest of what was added: of the bytes from the length of the version before it on.
    pub added: Digest,
}

impl Kept {
    /// The name the version was first told by, if `tag` is a name of one kept.
    fn told(&self, tag: &VersionTag) -> Option<&VersionTag> {
        let held = self.held.iter().map(|held| &held.version);
        let made = self.made.iter().map(|made| &made.grown.version);
        let proven = self.proven.iter().filter(|of| of.name == *tag);
        (held.chain(made).find(|told| *told == tag)).or(proven.map(|of| &of.of).next())
    }

    fn told_or(&self, tag: &VersionTag) -> VersionTag {
        self.told(tag).unwrap_or(tag).clone()
    }

    fn made(&self, told: &VersionTag) -> Option<&Made> {
        self.made.iter().find(|made| made.grown.version == *told)
    }

    /// The versions made from the one told as `from`, the newest last.
    fn chain(&self, from: &VersionTag) -> impl Iterator<Item = &Made> {
        self.made.iter().skip_while(move |made| made.base != *from)
    }

    /// The newest version, by the chain from the one a window shows, and its length.
    fn newest(&self) -> Option<(&VersionTag, u64)> {
        let held = self.held.as_ref()?;
        let last = self.chain(&held.version).last();
        Some(last.map_or((&held.version, held.length), |made| {
            (&made.grown.version, made.grown.length)
        }))
    }

    fn stands(&self, tag: &VersionTag, length: u64) -> Stands {
        if let Some(told) = self.told(tag) {
            return Stands::Is(told.clone());
        }
        match self.newest() {
            Some((newest, long)) if long == length && self.other.as_ref() != Some(tag) => {
                Stands::Doubt(newest.clone())
            }
            _ => Stands::Itself,
        }
    }

    /// How the file, whose own tag and length `file` tells, answers a call by `version`.
    fn meets(&self, file: &DocumentInfo, version: &VersionTag) -> Meets {
        let asked = self.told_or(version);
        let own = file.version == *version;
        match self.stands(&file.version, file.length) {
            Stands::Is(told) if own || told == asked => Meets::Served(Some(told)),
            Stands::Doubt(told) if own => Meets::Served(Some(told)),
            Stands::Doubt(told) if told == asked => Meets::Doubt,
            Stands::Itself if own => Meets::Served(None),
            _ => Meets::Another,
        }
    }

    /// Whether a file that bore `start` and stood for `stood` is still that one under `end`: a server
    /// may give the told time back meanwhile.
    fn follows(&self, start: &VersionTag, stood: Option<&VersionTag>, end: &VersionTag) -> bool {
        start == end || stood.is_some() && self.told(end) == stood
    }

    /// `info`, of the file by its own tag, as the version it is or stands in doubt for, with the base
    /// this host's append gave that one.
    fn described(&self, mut info: DocumentInfo) -> DocumentInfo {
        if let Stands::Is(told) | Stands::Doubt(told) = self.stands(&info.version, info.length) {
            info.base = self.made(&told).map(|made| made.base.clone());
            info.version = told;
        }
        info
    }

    /// The bytes under `tag` were found to be those of the version told as `of`.
    fn name(&mut self, of: &VersionTag, tag: &VersionTag) {
        if self.told(of) != Some(of) || self.told(tag).is_some() {
            return;
        }
        self.proven.push(Proven {
            of: of.clone(),
            name: tag.clone(),
        });
        if self.proven.iter().filter(|one| one.of == *of).count() > LINKS
            && let Some(oldest) = self.proven.iter().position(|one| one.of == *of)
        {
            self.proven.remove(oldest);
        }
        if self.other.as_ref() == Some(tag) {
            self.other = None;
        }
    }

    /// Forgets the names of the versions that are kept no more.
    fn prune(&mut self) {
        let mut proven = std::mem::take(&mut self.proven);
        proven.retain(|one| self.told(&one.of).is_some());
        self.proven = proven;
    }
}

impl Entry {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps `new`, made by the append of `addition` on `base`, and gives it with its base. One that
    /// does not build on the last version kept starts the chain anew.
    fn record(&self, new: DocumentInfo, base: &VersionTag, addition: &[u8]) -> DocumentInfo {
        let added = Digest::of(addition);
        let mut kept = self.kept();
        let base = kept.told_or(base);
        let made = &mut kept.made;
        if made.back().is_none_or(|last| last.grown.version != base) {
            made.clear();
        }
        if made.len() == LINKS {
            made.pop_front();
        }
        made.push_back(Made {
            base: base.clone(),
            grown: Grown {
                version: new.version.clone(),
                length: new.length,
                added,
            },
        });
        kept.prune();
        DocumentInfo {
            base: Some(base),
            ..new
        }
    }

    /// Compares the file with the version it stands in doubt for: its tag is a name of that one then.
    /// Without the file's lock, which would keep every other program from it for the whole reading.
    fn prove(&self, stop: &Stop) -> Result<(), HostError> {
        let file = File::open(&self.path).map_err(unread)?;
        let mut look = || {
            let meta = file.metadata().map_err(io)?;
            Ok(Look {
                length: meta.len(),
                version: tag_of(&meta)?,
            })
        };
        let now = look()?;
        let held = {
            let kept = self.kept();
            match kept.stands(&now.version, now.length) {
                Stands::Is(_) => return Ok(()),
                Stands::Doubt(_) => kept.held.clone(),
                Stands::Itself => None,
            }
        };
        let held = held.ok_or(HostError::Changed)?;
        match self.own(&held, &mut &file, &mut look, stop)? {
            true => Ok(()),
            false => Err(HostError::Changed),
        }
    }

    /// Whether `bytes`, whole under the tag `look` tells before and after them, are the version `from`
    /// with nothing behind it but what this host's appends added: told by the content, for the length
    /// and the time of a version may be anybody's. The tag is a name of the version they are then;
    /// that of others as long as the newest version is not asked again. [`HostError::Changed`] where
    /// the tag did not last.
    fn own(
        &self,
        from: &Held,
        bytes: &mut dyn Read,
        look: &mut dyn FnMut() -> Result<Look, HostError>,
        stop: &Stop,
    ) -> Result<bool, HostError> {
        let start = look()?;
        let (parts, version) = {
            let kept = self.kept();
            let mut version = from.version.clone();
            let mut parts = vec![(from.length, from.digest)];
            let mut length = from.length;
            for made in kept.chain(&from.version) {
                if length >= start.length {
                    break;
                }
                parts.push((made.grown.length.saturating_sub(length), made.grown.added));
                length = made.grown.length;
                version = made.grown.version.clone();
            }
            let known = parts.len() > 1 || kept.told(&version).is_some();
            if !known || length != start.length {
                return Ok(false);
            }
            (parts, version)
        };
        let mut buffer = vec![0; usize::try_from(CHUNK.min(start.length)).unwrap_or_default()];
        let mut same = true;
        for (length, digest) in parts {
            same = same && digest_next(bytes, length, &mut buffer, stop)? == digest;
        }
        let end = look()?.version;
        let mut kept = self.kept();
        if !kept.follows(&start.version, Some(&version), &end) {
            return Err(HostError::Changed);
        }
        if same {
            kept.name(&version, &start.version);
        } else if start.version == end && kept.newest().is_some_and(|(of, _)| *of == version) {
            kept.other = Some(end);
        }
        Ok(same)
    }

    /// Whether another file, or none, surely stands at the path in the place of the version `base`: by
    /// the length alone, for a server may set another time.
    fn replaced(&self, base: &VersionTag) -> bool {
        match there(&self.path) {
            Ok(Some(at)) => at.is_file() && length_of(base).is_some_and(|base| base != at.len()),
            Ok(None) => self.path.parent().is_some_and(Path::is_dir),
            Err(_) => false,
        }
    }
}

/// The digest of the next `length` of `bytes`, by steps of `buffer` with a look at `stop` before each;
/// [`HostError::Changed`] where they end before.
fn digest_next(
    bytes: &mut dyn Read,
    length: u64,
    buffer: &mut [u8],
    stop: &Stop,
) -> Result<Digest, HostError> {
    let mut hash = Sha256::new();
    let mut left = length;
    while left > 0 {
        if stop.is_stopped() {
            return Err(HostError::Stopped);
        }
        let most = buffer
            .len()
            .min(usize::try_from(left).unwrap_or(usize::MAX));
        let got = match bytes.read(buffer.get_mut(..most).unwrap_or_default()) {
            Ok(0) => return Err(HostError::Changed),
            Ok(got) => got,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(unread(error)),
        };
        hash.update(buffer.get(..got).unwrap_or_default());
        left -= got as u64;
    }
    Ok(Digest(hash.finalize().into()))
}

/// What `attempt` gives; where the version it asks for stands in doubt, which it answers by none, once
/// more after the comparison.
fn compared<T>(
    entry: &Entry,
    stop: &Stop,
    mut attempt: impl FnMut() -> Result<Option<T>, HostError>,
) -> Result<T, HostError> {
    if let Some(got) = attempt()? {
        return Ok(got);
    }
    entry.prove(stop)?;
    attempt()?.ok_or(HostError::Changed)
}

impl DiskHost {
    pub fn new() -> DiskHost {
        DiskHost::default()
    }

    /// Registers the local file `path` and gives its handle; the same file gives the same
    /// handle.
    pub fn handle(&self, path: &Path) -> Result<Handle, HostError> {
        let path = std::fs::canonicalize(path).map_err(io)?;
        if !path.is_file() {
            return Err(HostError::NotFound);
        }
        let mut files = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(text) = files.by_path.get(&path) {
            return Ok(Handle::new(text.clone()));
        }
        files.next += 1;
        let text = files.next.to_string();
        files.by_path.insert(path.clone(), text.clone());
        let entry = Arc::new(Entry {
            path,
            append: Mutex::new(()),
            kept: Mutex::default(),
        });
        files.by_handle.insert(text.clone(), entry);
        Ok(Handle::new(text))
    }

    /// The path of the file registered as `doc`; none for a handle this host did not give. For
    /// View's own guard, which lets no save replace an open file: no command, message or outside
    /// client is given it.
    pub fn path(&self, doc: &Handle) -> Option<PathBuf> {
        self.entry(doc).ok().map(|entry| entry.path.clone())
    }

    /// The versions this host made from `from` by appends alone, the newest last: what the file is
    /// now, or was for a time, if nobody else has written. They tell when to read the file, never
    /// whose the bytes are.
    pub fn grown(&self, doc: &Handle, from: &VersionTag) -> Vec<Grown> {
        let Ok(entry) = self.entry(doc) else {
            return Vec::new();
        };
        let kept = entry.kept();
        (kept.chain(&kept.told_or(from)))
            .map(|made| made.grown.clone())
            .collect()
    }

    /// Tells what a window shows: the version `version` of `doc`, `length` bytes of the digest
    /// `digest`. The names the file is given later are proven from it on.
    pub fn hold(&self, doc: &Handle, version: &VersionTag, length: u64, digest: Digest) {
        let Ok(entry) = self.entry(doc) else {
            return;
        };
        let mut kept = entry.kept();
        let held = Held {
            version: kept.told_or(version),
            length,
            digest,
        };
        if kept.held.as_ref() != Some(&held) {
            kept.held = Some(held);
            kept.other = None;
            kept.prune();
        }
    }

    /// The name the version of `doc` that `version` names was first told by; a tag of no version kept
    /// as it is.
    pub fn told(&self, doc: &Handle, version: &VersionTag) -> VersionTag {
        match self.entry(doc) {
            Ok(entry) => entry.kept().told_or(version),
            Err(_) => version.clone(),
        }
    }

    /// The names of the version of `doc` this host made that is `length` bytes long, the one it was
    /// told by first; none where it made none.
    pub fn names(&self, doc: &Handle, length: u64) -> Vec<VersionTag> {
        let Ok(entry) = self.entry(doc) else {
            return Vec::new();
        };
        let kept = entry.kept();
        let Some(made) = kept.made.iter().rfind(|made| made.grown.length == length) else {
            return Vec::new();
        };
        let told = &made.grown.version;
        let proven = kept.proven.iter().filter(|one| one.of == *told);
        std::iter::once(told)
            .chain(proven.map(|one| &one.name))
            .cloned()
            .collect()
    }

    /// The bytes of `doc` under `tag` were found to be those of its version `version`: the name of it
    /// from now on. A version this host made keeps the one it was told by, any other goes by `tag`.
    pub fn named(&self, doc: &Handle, version: &VersionTag, tag: &VersionTag) -> VersionTag {
        let Ok(entry) = self.entry(doc) else {
            return tag.clone();
        };
        let mut kept = entry.kept();
        let told = kept.told_or(version);
        if kept.made(&told).is_none() {
            return tag.clone();
        }
        kept.name(&told, tag);
        told
    }

    /// Whether `bytes`, read of `doc` under `tag`, are the version a window shows, `length` bytes of
    /// the digest `shown`, with nothing behind them but what this host's appends added. `tag` is a name
    /// of the version they are then.
    pub fn own(
        &self,
        doc: &Handle,
        (version, length, shown): (&VersionTag, u64, Digest),
        tag: &VersionTag,
        bytes: &[u8],
    ) -> bool {
        let Ok(entry) = self.entry(doc) else {
            return false;
        };
        let from = Held {
            version: self.told(doc, version),
            length,
            digest: shown,
        };
        let look = Look {
            length: bytes.len() as u64,
            version: tag.clone(),
        };
        let own = entry.own(&from, &mut &*bytes, &mut || Ok(look.clone()), &Stop::new());
        own.unwrap_or(false)
    }

    /// The file `doc` by its own tag, with nothing told of whose version it is: for an opening, which
    /// reads it whole whatever its name.
    pub fn current(&self, doc: &Handle) -> Result<DocumentInfo, HostError> {
        let entry = self.entry(doc)?;
        let file = File::open(&entry.path).map_err(io)?;
        info(&entry.path, &file)
    }

    /// Whether an append writes, to the file `doc` or, with `None`, to any: from before its first byte
    /// until its file is closed. One that waits for a lock does not count: its stop is heard.
    pub fn appends(&self, doc: Option<&Handle>) -> bool {
        let under_way = self.under_way();
        match doc {
            Some(doc) => under_way.files.contains(doc.as_str()),
            None => !under_way.files.is_empty(),
        }
    }

    /// The program ends: no append begins from now on ([`HostError::Stopped`]), and those that write
    /// are waited for, however long the system takes. An append cut in the middle would leave a part
    /// of an addition in the person's own file.
    pub fn finish_appends(&self) {
        let mut under_way = self.under_way();
        under_way.closed = true;
        while !under_way.files.is_empty() {
            under_way = (self.ended.wait(under_way)).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Every append from now on syncs by `sync` alone: a test lets it stand there, or fail.
    #[cfg(any(test, feature = "testing"))]
    pub fn sync_by(&self, sync: impl Fn(&File) -> std::io::Result<()> + Send + Sync + 'static) {
        let mut ends = self.ends.lock().unwrap_or_else(PoisonError::into_inner);
        ends.full = Arc::new(sync);
    }

    fn under_way(&self) -> MutexGuard<'_, UnderWay> {
        (self.under_way.lock()).unwrap_or_else(PoisonError::into_inner)
    }

    /// Counts an append to `doc` whose first byte comes next; `Stopped` once the program ends.
    fn begin<'a>(&'a self, doc: &'a Handle) -> Result<Counted<'a>, HostError> {
        let mut under_way = self.under_way();
        if under_way.closed {
            return Err(HostError::Stopped);
        }
        under_way.files.insert(doc.as_str().to_owned());
        Ok(Counted {
            host: self,
            doc: doc.as_str(),
        })
    }

    /// The write of `addition` to `file`, whose lock is held, and its record; none where the file is to
    /// be compared with `base` first. From the first byte on `counted` counts it: for the caller to
    /// drop once the file is closed.
    #[expect(clippy::too_many_arguments, reason = "one step of an append")]
    fn append_locked<'a>(
        &'a self,
        doc: &'a Handle,
        entry: &Entry,
        file: &mut File,
        base: &VersionTag,
        addition: &[u8],
        stop: &Stop,
        counted: &mut Option<Counted<'a>>,
    ) -> Result<Option<Appended>, HostError> {
        let path = &entry.path;
        let meta = file.metadata().map_err(io)?;
        let modified = meta.modified().map_err(io)?;
        let current = info_of(path, &meta)?;
        let at = (there(path)?.map(|at| info_of(path, &at)))
            .transpose()?
            .ok_or(HostError::Changed)?;
        {
            let kept = entry.kept();
            let stood = match kept.meets(&current, base) {
                Meets::Served(stood) => stood,
                Meets::Doubt => return Ok(None),
                Meets::Another => return Err(HostError::Changed),
            };
            if !kept.follows(&current.version, stood.as_ref(), &at.version) {
                return match kept.meets(&at, base) {
                    Meets::Doubt => Ok(None),
                    _ => Err(HostError::Changed),
                };
            }
        }
        if addition.is_empty() {
            // No version is made, and nothing is known of the one there.
            return Ok(Some(Appended {
                info: entry.kept().described(current),
                synced: false,
            }));
        }
        let end = file.seek(SeekFrom::End(0)).map_err(io)?;
        if end != current.length {
            return Err(HostError::Changed);
        }
        if stop.is_stopped() {
            return Err(HostError::Stopped);
        }
        *counted = Some(self.begin(doc)?);
        let ends = (self.ends.lock())
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let written = (file.write_all(addition))
            .and_then(|()| synced(file, &*ends.full, &*ends.plain))
            .map_err(io)
            .and_then(|synced| {
                let new = info(path, file)?;
                // By the length alone: a server may set the time later.
                match there(path)? {
                    Some(at) if at.len() == new.length => Ok((new, synced)),
                    _ => Err(HostError::Changed),
                }
            });
        match written {
            Ok((new, synced)) => Ok(Some(Appended {
                info: entry.record(new, base, addition),
                synced,
            })),
            Err(error) => {
                cut_back(file, &ends, current.length, modified)?;
                Err(error)
            }
        }
    }

    /// [`Documents::read`] with the shared lock tried by `try_shared`: the seam where a test
    /// puts a file system without file locks.
    fn read_with(
        &self,
        doc: &Handle,
        version: &VersionTag,
        range: Range<u64>,
        stop: &Stop,
        try_shared: fn(&File) -> Result<(), TryLockError>,
    ) -> Result<Vec<u8>, HostError> {
        if stop.is_stopped() {
            return Err(HostError::Stopped);
        }
        let entry = self.entry(doc)?;
        compared(&entry, stop, || {
            let mut file = File::open(&entry.path).map_err(io)?;
            let locked = waited(stop, || match try_shared(&file) {
                Ok(()) => Ok(Some(true)),
                Err(TryLockError::WouldBlock) => Ok(None),
                Err(TryLockError::Error(error)) if locked_on_share(&error) => Ok(None),
                // The file system has no file locks (`ENOSYS`): read without one; the tag check
                // before and after the read stays.
                Err(TryLockError::Error(error)) if error.kind() == ErrorKind::Unsupported => {
                    Ok(Some(false))
                }
                Err(TryLockError::Error(error)) => Err(io(error)),
            })?;
            let result = read_locked(&entry, &mut file, version, range.clone(), stop);
            if locked {
                // Closing the file releases the lock too.
                let _ = file.unlock();
            }
            result
        })
    }

    fn entry(&self, doc: &Handle) -> Result<Arc<Entry>, HostError> {
        let files = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        files
            .by_handle
            .get(doc.as_str())
            .cloned()
            .ok_or(HostError::NotFound)
    }
}

impl Documents for DiskHost {
    fn describe_at(&self, doc: &Handle, at: &At) -> Result<DocumentInfo, HostError> {
        let entry = self.entry(doc)?;
        let file = File::open(&entry.path).map_err(io)?;
        let own = info(&entry.path, &file)?;
        let kept = entry.kept();
        let current = kept.described(own.clone());
        let At::Version(tag) = at else {
            return Ok(current);
        };
        let told = kept.told_or(tag);
        if told == current.version {
            return Ok(current);
        }
        if told == own.version {
            // It stands in doubt, and nothing is claimed of it.
            return Ok(own);
        }
        let made = kept.made(&told).ok_or(HostError::Changed)?;
        Ok(DocumentInfo {
            length: made.grown.length,
            version: told,
            base: Some(made.base.clone()),
            ..current
        })
    }

    fn read(
        &self,
        doc: &Handle,
        version: &VersionTag,
        range: Range<u64>,
        stop: &Stop,
    ) -> Result<Vec<u8>, HostError> {
        self.read_with(doc, version, range, stop, File::try_lock_shared)
    }

    fn append(
        &self,
        doc: &Handle,
        base: &VersionTag,
        addition: &[u8],
        stop: &Stop,
    ) -> Result<Appended, HostError> {
        let entry = self.entry(doc)?;
        let _guard = waited(stop, || match entry.append.try_lock() {
            Ok(guard) => Ok(Some(guard)),
            Err(std::sync::TryLockError::Poisoned(guard)) => Ok(Some(guard.into_inner())),
            Err(std::sync::TryLockError::WouldBlock) => Ok(None),
        })?;
        let mut opened = false;
        let result = compared(&entry, stop, || {
            let mut counted = None;
            let mut file = OpenOptions::new()
                .read(true)
                .write(true)
                .open(&entry.path)
                .map_err(io)?;
            opened = true;
            let locked = waited(stop, || match file.try_lock() {
                Ok(()) => Ok(Some(())),
                Err(TryLockError::WouldBlock) => Ok(None),
                Err(TryLockError::Error(error)) if locked_on_share(&error) => Ok(None),
                Err(TryLockError::Error(error)) => Err(io(error)),
            });
            let result = locked.and_then(|()| {
                let result =
                    self.append_locked(doc, &entry, &mut file, base, addition, stop, &mut counted);
                let _ = file.unlock();
                result
            });
            // In this order: a server sets the time at the close, and the next append of this file
            // begins once this one is counted no more.
            drop(file);
            drop(counted);
            result
        });
        match result {
            // A macOS share answers so for a file another program has renamed away.
            Err(HostError::Io(_)) if opened && entry.replaced(base) => Err(HostError::Changed),
            result => result,
        }
    }
}

/// Whether `error`, of a lock or a read of a file already open, tells of another's lock on a network
/// folder: Linux passes the lock of a file on to an SMB server and answers `EACCES` where it stands.
///
pub(crate) fn locked_on_share(error: &std::io::Error) -> bool {
    cfg!(target_os = "linux") && error.raw_os_error() == Some(13)
}

/// What `attempt` gives, tried every [`TRY`] until it gives something, with a look at `stop` before
/// each try.
fn waited<T>(
    stop: &Stop,
    mut attempt: impl FnMut() -> Result<Option<T>, HostError>,
) -> Result<T, HostError> {
    loop {
        if stop.is_stopped() {
            return Err(HostError::Stopped);
        }
        if let Some(got) = attempt()? {
            return Ok(got);
        }
        std::thread::sleep(TRY);
    }
}

/// The bytes of `range` of `version` of `file`; none where the file is to be compared with it first.
fn read_locked(
    entry: &Entry,
    file: &mut File,
    version: &VersionTag,
    range: Range<u64>,
    stop: &Stop,
) -> Result<Option<Vec<u8>>, HostError> {
    let before = info(&entry.path, file)?;
    let stood = match entry.kept().meets(&before, version) {
        Meets::Served(stood) => stood,
        Meets::Doubt => return Ok(None),
        Meets::Another => return Err(HostError::Changed),
    };
    if range.start > range.end || range.end > before.length {
        return Err(HostError::Range);
    }
    file.seek(SeekFrom::Start(range.start)).map_err(io)?;
    let mut left = range.end - range.start;
    // Once, by the known length: a `Vec` grown by doubling holds its old and new copy at once.
    let mut out = Vec::new();
    out.try_reserve_exact(usize::try_from(left).unwrap_or(usize::MAX))
        .map_err(|error| io(std::io::Error::new(ErrorKind::OutOfMemory, error)))?;
    while left > 0 {
        if stop.is_stopped() {
            return Err(HostError::Stopped);
        }
        let step = left.min(CHUNK);
        let got = Read::by_ref(file)
            .take(step)
            .read_to_end(&mut out)
            .map_err(io)?;
        if got == 0 {
            return Err(HostError::Changed);
        }
        left -= got as u64;
    }
    let after = info(&entry.path, file)?.version;
    if !(entry.kept()).follows(&before.version, stood.as_ref(), &after) {
        return Err(HostError::Changed);
    }
    Ok(Some(out))
}

/// What stands at `path`, to be compared with the file held; none where nothing does. Not told by
/// device and inode: whether a path and a handle give the same ones on a network folder is not known.
fn there(path: &Path) -> Result<Option<Metadata>, HostError> {
    match std::fs::metadata(path) {
        Ok(at) => Ok(Some(at)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io(error)),
    }
}

/// Sets `file` back to the base's `length` and time of change, so that its version is the base's
/// again; a length that cannot be set is [`HostError::Torn`]. Where only the time cannot be set, the
/// version is another one with the base's bytes.
fn cut_back(file: &File, ends: &Ends, length: u64, modified: SystemTime) -> Result<(), HostError> {
    (ends.cut)(file, length).map_err(|error| HostError::Torn(error.to_string()))?;
    let _ = file.set_modified(modified);
    let _ = synced(file, &*ends.full, &*ends.plain);
    Ok(())
}

/// Syncs `file` to its disk. `true`: the system says that the bytes outlast a loss of power; `false`:
/// they are written, and the file system does not know that sync. On macOS a plain `fsync` follows
/// then, for some network folders refuse the full sync that Rust asks and know the plain one;
/// it does not promise that the bytes are on the drive. Any other
/// error is a failed write: a full disk may be told only here.
pub fn sync(file: &File) -> std::io::Result<bool> {
    synced(file, &File::sync_all, &plain)
}

/// [`sync`] by the two syncs given.
fn synced(file: &File, full: &Step, plain: &Step) -> std::io::Result<bool> {
    match full(file) {
        Ok(()) => Ok(true),
        Err(error) if unknown(&error) => match plain(file) {
            Err(error) if !unknown(&error) => Err(error),
            _ => Ok(false),
        },
        Err(error) => Err(error),
    }
}

/// Whether a sync ended with `error` because the file system does not know it: it answers so on every
/// file, whole or not.
///
fn unknown(error: &std::io::Error) -> bool {
    // A WebDAV folder's answer to the full sync, a code Rust has no kind for.
    #[cfg(target_os = "macos")]
    if error.raw_os_error() == Some(rustix::io::Errno::NOTTY.raw_os_error()) {
        return true;
    }
    matches!(
        error.kind(),
        ErrorKind::Unsupported | ErrorKind::InvalidInput
    )
}

#[cfg(target_os = "macos")]
fn plain(file: &File) -> std::io::Result<()> {
    Ok(rustix::fs::fsync(file)?)
}

/// Elsewhere the first sync was the plain one.
#[cfg(not(target_os = "macos"))]
fn plain(_: &File) -> std::io::Result<()> {
    Err(ErrorKind::Unsupported.into())
}

/// The current version of the open `file` at `path`.
fn info(path: &Path, file: &File) -> Result<DocumentInfo, HostError> {
    info_of(path, &file.metadata().map_err(io)?)
}

/// The version of the file at `path` that `meta` tells.
fn info_of(path: &Path, meta: &Metadata) -> Result<DocumentInfo, HostError> {
    Ok(DocumentInfo {
        length: meta.len(),
        version: tag_of(meta)?,
        display_name: path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        digest: None,
        base: None,
    })
}

/// The version tag of a file: its length and modification time.
pub(crate) fn tag_of(meta: &Metadata) -> Result<VersionTag, HostError> {
    let modified = meta.modified().map_err(io)?;
    let time = match modified.duration_since(UNIX_EPOCH) {
        Ok(after) => format!("{}.{:09}", after.as_secs(), after.subsec_nanos()),
        Err(before) => {
            let before = before.duration();
            format!("-{}.{:09}", before.as_secs(), before.subsec_nanos())
        }
    };
    Ok(VersionTag::new(format!("{}@{time}", meta.len())))
}

/// The length a tag of this host tells.
fn length_of(tag: &VersionTag) -> Option<u64> {
    tag.as_str().split_once('@')?.0.parse().ok()
}

pub(crate) fn io(error: std::io::Error) -> HostError {
    match error.kind() {
        ErrorKind::NotFound => HostError::NotFound,
        _ => HostError::Io(error.to_string()),
    }
}

/// The host "files on a disk" offers no resources: a file on a disk has no host's ink
/// definitions.
impl Resources for DiskHost {}

#[cfg(test)]
mod tests {
    use super::*;

    /// The error `flock` gives on a file system without file locks: `ENOSYS`, 38 on Linux,
    /// 78 on macOS (the SDK's
    /// `<sys/errno.h>`).
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn no_locks(_: &File) -> Result<(), TryLockError> {
        let enosys = if cfg!(target_os = "linux") { 38 } else { 78 };
        Err(TryLockError::Error(std::io::Error::from_raw_os_error(
            enosys,
        )))
    }

    /// Any other failure of the lock.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn denied(_: &File) -> Result<(), TryLockError> {
        Err(TryLockError::Error(ErrorKind::PermissionDenied.into()))
    }

    /// A file without file locks is read without one; another failure of the lock still fails
    /// the read.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn read_without_file_locks() {
        let bytes = b"%PDF-1.7\nno file locks here\n".to_vec();
        let path =
            std::env::temp_dir().join(format!("ifpdf-view-host-nolock-{}.pdf", std::process::id()));
        std::fs::write(&path, &bytes).expect("the test file is written");
        let host = DiskHost::new();
        let doc = host.handle(&path).expect("the file registers");
        let version = host
            .describe_at(&doc, &At::Current)
            .expect("described")
            .version;
        let length = bytes.len() as u64;
        let stop = Stop::new();
        let read = host.read_with(&doc, &version, 0..length, &stop, no_locks);
        let failed = host.read_with(&doc, &version, 0..length, &stop, denied);
        let _ = std::fs::remove_file(&path);
        assert_eq!(read, Ok(bytes));
        assert!(matches!(failed, Err(HostError::Io(_))), "{failed:?}");
    }

    const BASE: &[u8] = b"%PDF-1.7\nbase\n";
    const ADDITION: &[u8] = b"% an addition\n";

    /// A file of a test with `host` and its version, removed when dropped.
    struct Bench {
        path: PathBuf,
        host: DiskHost,
        doc: Handle,
        base: VersionTag,
    }

    impl Bench {
        fn new(name: &str, ends: Ends) -> Bench {
            let name = format!("ifpdf-view-host-{name}-{}.pdf", std::process::id());
            let path = std::env::temp_dir().join(name);
            std::fs::write(&path, BASE).expect("the test file is written");
            let host = DiskHost {
                ends: Mutex::new(ends),
                ..DiskHost::default()
            };
            let doc = host.handle(&path).expect("the file registers");
            let base = host.describe(&doc).expect("described").version;
            host.hold(&doc, &base, BASE.len() as u64, Digest::of(BASE));
            Bench {
                path,
                host,
                doc,
                base,
            }
        }

        fn append(&self, stop: &Stop) -> Result<Appended, HostError> {
            self.host.append(&self.doc, &self.base, ADDITION, stop)
        }

        fn bytes(&self) -> Vec<u8> {
            std::fs::read(&self.path).expect("the file reads")
        }
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    fn added() -> Vec<u8> {
        [BASE, ADDITION].concat()
    }

    /// how the two syncs decide the end of an append. Catches an addition cut off on a
    /// network folder, a full disk told as "not synced", a torn file told as untouched and a written
    /// save told as stopped.
    #[test]
    fn the_syncs_decide_the_end_of_a_write() {
        let done = None;
        let unknown = Some(ErrorKind::Unsupported);
        let full = Some(ErrorKind::StorageFull);
        let failed = HostError::Io(std::io::Error::from(ErrorKind::StorageFull).to_string());
        for (case, first, plain, want) in [
            ("known", done, full, Ok(true)),
            ("the plain one", unknown, done, Ok(false)),
            (
                "neither known",
                unknown,
                Some(ErrorKind::InvalidInput),
                Ok(false),
            ),
            ("the plain one full", unknown, full, Err(failed.clone())),
            ("full", full, done, Err(failed.clone())),
        ] {
            let ends = |kind: Option<ErrorKind>| -> Arc<Step> {
                Arc::new(move |_| kind.map_or(Ok(()), |kind| Err(kind.into())))
            };
            let bench = Bench::new(
                "ends",
                Ends {
                    full: ends(first),
                    plain: ends(plain),
                    ..Ends::default()
                },
            );
            let got = bench.append(&Stop::new());
            assert_eq!(got.map(|made| made.synced), want, "{case}");
            let bytes = if want.is_ok() { added() } else { BASE.to_vec() };
            assert_eq!(bench.bytes(), bytes, "{case}");
        }

        // A length that cannot be set back.
        let bench = Bench::new(
            "torn",
            Ends {
                full: Arc::new(|_| Err(ErrorKind::StorageFull.into())),
                cut: Arc::new(|_, _| Err(ErrorKind::TimedOut.into())),
                ..Ends::default()
            },
        );
        let got = bench.append(&Stop::new());
        assert!(matches!(got, Err(HostError::Torn(_))), "{got:?}");

        // A stop that comes once the bytes are written.
        let stop = Stop::new();
        let late = stop.clone();
        let bench = Bench::new("late", Ends::default());
        bench.host.sync_by(move |_| {
            late.stop();
            Ok(())
        });
        assert!(bench.append(&stop).is_ok());
        assert_eq!(bench.bytes(), added());
    }

    /// after a write that was cut back the version is the base's again. Catches the next save
    /// refused as `Changed` though nobody wrote.
    #[test]
    fn a_write_cut_back_leaves_the_version() {
        let bench = Bench::new("cut", Ends::default());
        bench.host.sync_by(|_| {
            // Past the clock's step of any file system of the tests.
            std::thread::sleep(Duration::from_millis(20));
            Err(ErrorKind::StorageFull.into())
        });
        assert!(matches!(bench.append(&Stop::new()), Err(HostError::Io(_))));
        let now = bench.host.describe(&bench.doc).expect("described").version;
        assert_eq!(now, bench.base);
        bench.host.sync_by(|_| Ok(()));
        assert!(bench.append(&Stop::new()).is_ok());
        assert_eq!(bench.bytes(), added());
    }

    /// the end of the program waits for the append that writes and lets no other begin.
    /// Catches a person's file torn by an end in the middle of a save.
    #[test]
    fn the_end_waits_for_an_append() {
        let bench = Bench::new("end", Ends::default());
        let (stands, standing) = std::sync::mpsc::channel();
        let (go, gone) = std::sync::mpsc::channel::<()>();
        let gone = Mutex::new(gone);
        bench.host.sync_by(move |_| {
            let _ = stands.send(());
            let _ = gone.lock().expect("one at a time").recv();
            Ok(())
        });
        std::thread::scope(|scope| {
            let append = scope.spawn(|| bench.append(&Stop::new()));
            standing.recv().expect("the append stands at its sync");
            assert!(bench.host.appends(Some(&bench.doc)));
            let end = scope.spawn(|| {
                bench.host.finish_appends();
                bench.host.appends(None)
            });
            std::thread::sleep(Duration::from_millis(100));
            let waited = !end.is_finished();
            // Every sync goes through from now on, so nothing stands while a check fails.
            drop(go);
            assert!(waited, "it waits while the append writes");
            let made = append.join().expect("no panic").expect("appended");
            assert!(!end.join().expect("no panic"), "no append is left");
            let next = &made.info.version;
            let late = (bench.host).append(&bench.doc, next, ADDITION, &Stop::new());
            assert_eq!(late, Err(HostError::Stopped));
        });
        assert_eq!(bench.bytes(), added());
    }

    /// Gives at most five bytes at a step; at each it sees whether the entry's table is free.
    struct Steps<'a> {
        bytes: &'a [u8],
        entry: &'a Entry,
        steps: usize,
        stops: Option<&'a Stop>,
    }

    impl Read for Steps<'_> {
        fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
            assert!(self.entry.kept.try_lock().is_ok(), "a window's poll waits");
            self.steps += 1;
            if let Some(stop) = self.stops
                && self.steps == 2
            {
                stop.stop();
            }
            let most = to.len().min(5);
            self.bytes.read(&mut to[..most])
        }
    }

    /// the comparison with a version in doubt keeps no window waiting, hears its stop at the
    /// next step, and takes the told name at its end for the same file. Catches a window frozen for the
    /// time of a reading, a save nobody can stop on a slow folder and one refused where the reading
    /// outlasts the server's second.
    #[test]
    fn a_doubt_is_settled_beside_the_windows() {
        let bench = Bench::new("doubt", Ends::default());
        let made = bench.append(&Stop::new()).expect("appended").info;
        let entry = bench.host.entry(&bench.doc).expect("registered");
        let held = Held {
            version: bench.base.clone(),
            length: BASE.len() as u64,
            digest: Digest::of(BASE),
        };
        let bytes = added();
        let tag = |name: &str| VersionTag::new(format!("{}@{name}", made.length));
        // The bytes compared under `tags`, the first at the beginning and the last at the end.
        let compared = |tags: [VersionTag; 2], stops: bool| {
            let stop = Stop::new();
            let mut steps = Steps {
                bytes: &bytes,
                entry: &entry,
                steps: 0,
                stops: stops.then_some(&stop),
            };
            let mut looks = tags.into_iter();
            let mut look = || {
                Ok(Look {
                    length: made.length,
                    version: looks.next().expect("two looks"),
                })
            };
            let got = entry.own(&held, &mut steps, &mut look, &stop);
            (got, steps.steps)
        };
        let named = |tag: &VersionTag| bench.host.told(&bench.doc, tag) == made.version;

        let stopped = compared([tag("a"), tag("a")], true);
        assert_eq!(stopped, (Err(HostError::Stopped), 2));
        let (unknown, _) = compared([tag("b"), tag("c")], false);
        assert_eq!(unknown, Err(HostError::Changed));
        let stands = entry.kept().stands(&tag("b"), made.length);
        assert!(matches!(stands, Stands::Doubt(_)), "{stands:?}");
        let (back, _) = compared([tag("d"), made.version.clone()], false);
        assert_eq!(back, Ok(true));
        assert!(named(&tag("d")) && !named(&tag("b")) && !named(&tag("c")));
    }

    /// a write that fails since another program has renamed the file away is `Changed`, and the
    /// old file is as it was. Catches "Input/output error" told for another program's save.
    #[cfg(unix)]
    #[test]
    fn a_file_renamed_away_during_a_write_is_changed() {
        for new in [Some(&b"%PDF-1.7\nanother program's\n"[..]), None] {
            let bench = Bench::new("renamed", Ends::default());
            let (path, backup) = (bench.path.clone(), bench.path.with_extension("backup"));
            let away = backup.clone();
            bench.host.sync_by(move |_| {
                // The cut-back syncs too.
                if !away.exists() {
                    std::fs::rename(&path, &away)?;
                    if let Some(new) = new {
                        std::fs::write(&path, new)?;
                    }
                }
                Err(std::io::Error::from_raw_os_error(5))
            });
            let got = bench.append(&Stop::new());
            let left = std::fs::read(&backup);
            let _ = std::fs::remove_file(&backup);
            assert_eq!(
                got,
                Err(HostError::Changed),
                "a new file: {}",
                new.is_some()
            );
            assert_eq!(left.expect("the backup reads"), BASE);
            assert_eq!(std::fs::read(&bench.path).ok().as_deref(), new);
        }
    }
}
