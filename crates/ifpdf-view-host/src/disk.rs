//! The host "files on a disk": what View uses when it stands alone. A local file is registered
//! by [`DiskHost::handle`] and named by an opaque handle afterwards; the path stays inside, but for
//! View's own guard of the open files ([`DiskHost::path`]).
//!
//! The version tag of a file is its length and modification time; an edit by another program
//! that keeps both is not detected (a stated limit); [`crate::watch`] looks at files by the same tag. [`Documents::append`] takes an in-process
//! mutex for the path, opens the file for reading and writing (`std::fs::File::lock` fails on
//! Windows on a handle opened append-only), takes its exclusive lock, re-reads the tag under
//! both, seeks to the end, appends, syncs, and on a failed write truncates back to the base
//! length; so two windows or two processes appending to one base give one new version and one
//! [`HostError::Changed`]. [`Documents::read`] reads under the file's shared lock and checks the
//! tag before and after; on a file system without file locks (the document portal that passes
//! files into a Flatpak sandbox fails `flock` with `ENOSYS`) it reads without the lock, and the
//! tag check still catches a change during the read. An append there fails: no remark is written
//! without the lock.
//!
//! Only the current version is served: [`Documents::describe_at`] of another tag, and a read of
//! it, is [`HostError::Changed`]. No digest is given. The version an append of this host made
//! names its base, kept in memory for the process, so a describe of it names the same base; a
//! version another process or program made names none. So [`crate::append_rebuilt`] over this
//! host rebuilds over at most one addition of this process and gives up otherwise.

use std::collections::HashMap;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::UNIX_EPOCH;

use crate::{At, DocumentInfo, Documents, Handle, HostError, Resources, Stop, VersionTag};

/// Bytes read between two looks at the stop flag.
pub(crate) const CHUNK: u64 = 1 << 20;

/// The host "files on a disk".
#[derive(Debug, Default)]
pub struct DiskHost {
    files: Mutex<Files>,
}

#[derive(Debug, Default)]
struct Files {
    by_handle: HashMap<String, Arc<Entry>>,
    by_path: HashMap<PathBuf, String>,
    next: u64,
}

/// A registered file: its canonical path, the in-process mutex of its appends and the last
/// version they made with its base.
#[derive(Debug)]
struct Entry {
    path: PathBuf,
    append: Mutex<()>,
    made: Mutex<Option<Made>>,
}

/// A version an append of this host made, and its base.
#[derive(Debug)]
struct Made {
    version: VersionTag,
    base: VersionTag,
}

impl Entry {
    /// `info` with the base this host's append gave its version, if it made it.
    fn with_base(&self, mut info: DocumentInfo) -> DocumentInfo {
        let made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        info.base = made
            .as_ref()
            .filter(|made| made.version == info.version)
            .map(|made| made.base.clone());
        info
    }

    /// Keeps `new`, made by an append on `base`, as this host's last version, and gives it with
    /// its base.
    fn record(&self, new: DocumentInfo, base: &VersionTag) -> DocumentInfo {
        if new.version == *base {
            // An empty addition made no version.
            return self.with_base(new);
        }
        let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        *made = Some(Made {
            version: new.version.clone(),
            base: base.clone(),
        });
        DocumentInfo {
            base: Some(base.clone()),
            ..new
        }
    }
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
            made: Mutex::new(None),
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

    /// [`Documents::read`] with the shared lock taken by `lock_shared`: the seam where a test
    /// puts a file system without file locks.
    fn read_with(
        &self,
        doc: &Handle,
        version: &VersionTag,
        range: Range<u64>,
        stop: &Stop,
        lock_shared: fn(&File) -> std::io::Result<()>,
    ) -> Result<Vec<u8>, HostError> {
        if stop.is_stopped() {
            return Err(HostError::Stopped);
        }
        let entry = self.entry(doc)?;
        let mut file = File::open(&entry.path).map_err(io)?;
        let locked = match lock_shared(&file) {
            Ok(()) => true,
            // The file system has no file locks (`ENOSYS`): read without one; the tag check
            // before and after the read stays.
            Err(error) if error.kind() == ErrorKind::Unsupported => false,
            Err(error) => return Err(io(error)),
        };
        let result = read_locked(&entry.path, &mut file, version, range, stop);
        if locked {
            // Closing the file releases the lock too.
            let _ = file.unlock();
        }
        result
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
        let current = entry.with_base(info(&entry.path, &file)?);
        match at {
            At::Version(tag) if *tag != current.version => Err(HostError::Changed),
            _ => Ok(current),
        }
    }

    fn read(
        &self,
        doc: &Handle,
        version: &VersionTag,
        range: Range<u64>,
        stop: &Stop,
    ) -> Result<Vec<u8>, HostError> {
        self.read_with(doc, version, range, stop, File::lock_shared)
    }

    fn append(
        &self,
        doc: &Handle,
        base: &VersionTag,
        addition: &[u8],
    ) -> Result<DocumentInfo, HostError> {
        let entry = self.entry(doc)?;
        let _guard = entry.append.lock().unwrap_or_else(PoisonError::into_inner);
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&entry.path)
            .map_err(io)?;
        file.lock().map_err(io)?;
        let result = append_locked(&entry.path, &mut file, base, addition)
            .map(|new| entry.record(new, base));
        let _ = file.unlock();
        result
    }
}

fn read_locked(
    path: &Path,
    file: &mut File,
    version: &VersionTag,
    range: Range<u64>,
    stop: &Stop,
) -> Result<Vec<u8>, HostError> {
    let before = info(path, file)?;
    if before.version != *version {
        return Err(HostError::Changed);
    }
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
    if info(path, file)?.version != *version {
        return Err(HostError::Changed);
    }
    Ok(out)
}

fn append_locked(
    path: &Path,
    file: &mut File,
    base: &VersionTag,
    addition: &[u8],
) -> Result<DocumentInfo, HostError> {
    let current = info(path, file)?;
    if current.version != *base {
        return Err(HostError::Changed);
    }
    if addition.is_empty() {
        return Ok(current);
    }
    let end = file.seek(SeekFrom::End(0)).map_err(io)?;
    if end != current.length {
        return Err(HostError::Changed);
    }
    let written = file.write_all(addition).and_then(|()| file.sync_all());
    if let Err(error) = written {
        // Every other byte stays: the file goes back to the base's length.
        let _ = file.set_len(current.length).and_then(|()| file.sync_all());
        return Err(io(error));
    }
    info(path, file)
}

/// The current version of the open `file` at `path`.
fn info(path: &Path, file: &File) -> Result<DocumentInfo, HostError> {
    let meta = file.metadata().map_err(io)?;
    Ok(DocumentInfo {
        length: meta.len(),
        version: tag_of(&meta)?,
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

pub(crate) fn io(error: std::io::Error) -> HostError {
    match error.kind() {
        ErrorKind::NotFound => HostError::NotFound,
        _ => HostError::Io(error.to_string()),
    }
}

/// The host "files on a disk" offers no resources: a file on a disk has no host's ink
/// definitions.
impl Resources for DiskHost {}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests {
    use super::*;

    /// The error `flock` gives on a file system without file locks: `ENOSYS`, 38 on Linux,
    /// 78 on macOS (the SDK's
    /// `<sys/errno.h>`).
    fn no_locks(_: &File) -> std::io::Result<()> {
        let enosys = if cfg!(target_os = "linux") { 38 } else { 78 };
        Err(std::io::Error::from_raw_os_error(enosys))
    }

    /// Any other failure of the lock.
    fn denied(_: &File) -> std::io::Result<()> {
        Err(ErrorKind::PermissionDenied.into())
    }

    /// A file without file locks is read without one; another failure of the lock still fails
    /// the read.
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
}
