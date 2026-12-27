//! The download of an update's package: the folder
//! `updates` in the program's cache folder, its lock, the part that is kept over a break, and the
//! check of the file on the disk.
//!
//! In the folder stand, by the first 16 hex digits of the package's SHA-256,
//! `<the 16 digits>.part` while it comes and `<the 16 digits>/<its own name>` once it is whole.
//! Nothing here reaches the network: the bytes come from a [`Source`].

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read as _, Seek as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use sha2::{Digest as _, Sha256};

use crate::signed::{Package, Signed};
use crate::{Asked, Error, Source, SourceError, Stop, hex};

/// The folder's name in the program's cache folder.
pub const FOLDER: &str = "updates";
/// The file in it whose lock one download at a time holds.
pub const LOCK: &str = "updates.lock";
/// The end of a part's name.
const PART: &str = ".part";
/// How many digits of the checksum name a package.
const DIGITS: usize = 16;

/// The download of one package. It holds the folder's lock from its beginning until it is
/// dropped, over every try, pause and stop, so a new press goes on at once where the last one
/// stopped, while another copy of the program is told that the folder is taken.
///
/// A job left behind in a blocked call may still run when the next one begins: once its [`Stop`]
/// is set it writes, deletes and renames nothing more. The part it was writing stays open in the
/// download after a pause, a break or a stop, until the next try, [`Download::next`],
/// [`Download::cancel`] or the drop; whoever touches the files next closes it first, for on
/// Windows an open part could not be checked.
#[derive(Debug)]
pub struct Download {
    folder: PathBuf,
    of: Signed,
    /// Held while the files are touched.
    files: Mutex<Files>,
    /// None in a folder without locks. Shared with the download [`Download::next`] makes of it.
    lock: Option<Arc<Held>>,
}

/// The folder's lock, given up by name at the drop. Closing the file alone would leave it to a
/// process that is being started at that moment, which has a copy of the open file until it runs
/// its own program.
#[derive(Debug)]
struct Held(File);

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// What the tries of one download share.
#[derive(Debug, Default)]
struct Files {
    /// Whether a whole file has come wrong once already.
    wrong: bool,
    /// The part, open at its end. It outlives the try that wrote it, also one that was paused,
    /// broken off or stopped, until the next try, `next`, `cancel` or the drop: whoever touches
    /// the files next closes it first.
    part: Option<File>,
}

impl Download {
    /// Takes the folder in the program's cache folder `cache` for the package of `of`, and
    /// deletes in it the parts and packages of any other. [`Error::Busy`] when another download
    /// holds it.
    pub fn begin(cache: &Path, of: &Signed) -> Result<Download, Error> {
        let folder = cache.join(FOLDER);
        make(&folder).map_err(disk(of))?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(folder.join(LOCK))
            .map_err(disk(of))?;
        let lock = match lock.try_lock() {
            Ok(()) => Some(Arc::new(Held(lock))),
            Err(TryLockError::WouldBlock) => return Err(Error::Busy),
            Err(TryLockError::Error(error)) => {
                tracing::warn!(%error, "the updates folder has no locks: gone on as if alone");
                None
            }
        };
        let download = Download {
            folder,
            of: of.clone(),
            files: Mutex::default(),
            lock,
        };
        download.delete_others();
        Ok(download)
    }

    /// The download of another package in the same folder, under the lock this one holds. Every
    /// try of this one must be stopped before.
    pub fn next(&self, of: &Signed) -> Download {
        let download = Download {
            folder: self.folder.clone(),
            of: of.clone(),
            files: Mutex::default(),
            lock: self.lock.clone(),
        };
        let mut files = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        files.part = None;
        download.delete_others();
        download
    }

    /// Whether it is the download of the package `of` describes.
    pub fn is_of(&self, of: &Signed) -> bool {
        self.of.file == of.file
    }

    /// How many bytes of the package the disk holds.
    pub fn held(&self) -> u64 {
        std::fs::metadata(self.part()).map_or(0, |part| part.len())
    }

    /// One try: the rest of the package from `source`, `progress` told of the bytes held after
    /// each piece, then the file checked on the disk and put in its place, which is given. A
    /// package already there whole is given at once.
    ///
    /// A file that came wrong is deleted and asked for once more from its start; wrong twice, in
    /// this try or a later one of this download, is [`Error::Checksum`]. After any other error the
    /// part stays for the next try. The one who stops a try stops it before the next begins.
    pub fn run(
        &self,
        source: &dyn Source,
        asked: &Asked<'_>,
        stop: &Stop,
        progress: &mut dyn FnMut(u64),
    ) -> Result<PathBuf, Error> {
        loop {
            let from = {
                let mut files = self.files(stop)?;
                files.part = None;
                if let Some(package) = self.ready(stop)? {
                    return Ok(package);
                }
                let (part, from) = self.open().map_err(disk(&self.of))?;
                files.part = Some(part);
                from
            };
            progress(from);
            let size = self.of.file.size;
            let mut held = from;
            let mut long = from > size;
            if from < size {
                let mut broken = None;
                let mut take = |piece: &[u8]| {
                    let mut files = self.files(stop).map_err(|_| SourceError::Stopped)?;
                    let part = files.part.as_mut().ok_or(SourceError::Stopped)?;
                    let next = held.saturating_add(piece.len() as u64);
                    if next > size {
                        long = true;
                        return Err(SourceError::Stopped);
                    }
                    if let Err(error) = part.write_all(piece) {
                        broken = Some(disk(&self.of)(error));
                        return Err(SourceError::Stopped);
                    }
                    held = next;
                    progress(held);
                    Ok(())
                };
                let answer = source.file(asked, &self.of, from, stop, &mut take);
                if stop.is_stopped() {
                    return Err(Error::Stopped);
                }
                if let Some(error) = broken {
                    return Err(error);
                }
                match answer {
                    // More bytes than the size: the source was stopped, whatever it answers.
                    _ if long => {}
                    Ok(()) => {}
                    Err(SourceError::FromStart) if from > 0 => {
                        let mut files = self.files(stop)?;
                        files.part = None;
                        self.delete_part().map_err(disk(&self.of))?;
                        continue;
                    }
                    Err(error) => return Err(error.into()),
                }
            }

            let mut files = self.files(stop)?;
            files.part = None;
            if !long && whole(&self.part(), &self.of.file, stop).map_err(disk_or_stop(&self.of))? {
                let package = self.package();
                if let Some(folder) = package.parent() {
                    std::fs::create_dir_all(folder).map_err(disk(&self.of))?;
                }
                std::fs::rename(self.part(), &package).map_err(disk(&self.of))?;
                return Ok(package);
            }
            tracing::warn!(held, size, long, "the package came wrong");
            self.delete_part().map_err(disk(&self.of))?;
            if std::mem::replace(&mut files.wrong, true) {
                files.wrong = false;
                return Err(Error::Checksum);
            }
        }
    }

    /// Deletes the part. Every try must be stopped before.
    pub fn cancel(&self) -> Result<(), Error> {
        let mut files = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        files.part = None;
        self.delete_part().map_err(disk(&self.of))
    }

    /// The right to touch the files, refused after the stop: whoever holds it knows that a job
    /// left behind waits, and will be refused.
    fn files(&self, stop: &Stop) -> Result<MutexGuard<'_, Files>, Error> {
        let files = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        if stop.is_stopped() {
            return Err(Error::Stopped);
        }
        Ok(files)
    }

    fn digits(&self) -> &str {
        self.of.file.sha256.get(..DIGITS).unwrap_or_default()
    }

    fn part(&self) -> PathBuf {
        self.folder.join(format!("{}{PART}", self.digits()))
    }

    fn package(&self) -> PathBuf {
        package(&self.folder, &self.of.file)
    }

    /// The package, when it is there whole; a wrong one is deleted.
    fn ready(&self, stop: &Stop) -> Result<Option<PathBuf>, Error> {
        let package = self.package();
        if !package.exists() {
            return Ok(None);
        }
        if whole(&package, &self.of.file, stop).map_err(disk_or_stop(&self.of))? {
            return Ok(Some(package));
        }
        tracing::warn!("the package kept is not whole any more: deleted");
        std::fs::remove_file(&package).map_err(disk(&self.of))?;
        Ok(None)
    }

    /// The part, to be written on from its end, and its length.
    fn open(&self) -> io::Result<(File, u64)> {
        let part = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.part())?;
        let length = part.metadata()?.len();
        Ok((part, length))
    }

    fn delete_part(&self) -> io::Result<()> {
        match std::fs::remove_file(self.part()) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// Deletes what other downloads left.
    fn delete_others(&self) {
        delete_but(&self.folder, self.digits());
    }
}

/// Where the whole package `file` lies in the updates folder `folder`.
pub(crate) fn package(folder: &Path, file: &Package) -> PathBuf {
    let digits = file.sha256.get(..DIGITS).unwrap_or_default();
    folder.join(digits).join(file.name())
}

/// Whether the file at `path` has the size and the SHA-256 of `package`, read from the disk.
/// An error of the kind [`io::ErrorKind::Interrupted`] is the stop.
pub fn whole(path: &Path, package: &Package, stop: &Stop) -> io::Result<bool> {
    Ok(hold(path, package, stop)?.is_some())
}

/// The file at `path`, open for reading from its start, when it is [`whole`]; none when it is
/// not. On Windows nobody writes, renames or deletes it while it is held; elsewhere no lock binds
/// another program, and the folder is the person's alone.
pub fn hold(path: &Path, package: &Package, stop: &Stop) -> io::Result<Option<File>> {
    hold_as(path, package.size, &package.sha256, stop)
}

/// [`hold`] by the size and the SHA-256 themselves.
pub(crate) fn hold_as(
    path: &Path,
    size: u64,
    sha256: &str,
    stop: &Stop,
) -> io::Result<Option<File>> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        // FILE_SHARE_READ alone
        // (https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew).
        options.share_mode(1);
    }
    let mut file = options.open(path)?;
    if file.metadata()?.len() != size {
        return Ok(None);
    }
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        if stop.is_stopped() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let read = match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        hash.update(buffer.get(..read).unwrap_or_default());
    }
    file.rewind()?;
    Ok((hex(&hash.finalize()) == sha256).then_some(file))
}

/// Deletes the parts and packages in `folder` but those named by the digits `kept`: names of the
/// module's two forms alone. What cannot be deleted is a line in the log.
fn delete_but(folder: &Path, kept: &str) {
    let Ok(list) = std::fs::read_dir(folder) else {
        return;
    };
    for item in list.flatten() {
        let name = item.file_name();
        let Some(name) = name.to_str() else { continue };
        let digits = name.strip_suffix(PART).unwrap_or(name);
        let ours = digits.len() == DIGITS
            && (digits.bytes()).all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if !ours || digits == kept {
            continue;
        }
        let deleted = if name.ends_with(PART) {
            std::fs::remove_file(item.path())
        } else {
            std::fs::remove_dir_all(item.path())
        };
        if let Err(error) = deleted {
            tracing::warn!(name, %error, "an older update is not deleted");
        }
    }
}

/// Empties the updates folder in the program's cache folder `cache`: the parts and packages of
/// the module's two forms alone, unless another copy downloads. What cannot be deleted is a line
/// in the log, tried again at the next start.
pub fn empty(cache: &Path) {
    let folder = cache.join(FOLDER);
    let Ok(lock) = OpenOptions::new().write(true).open(folder.join(LOCK)) else {
        // No download has ever begun here.
        return;
    };
    if matches!(lock.try_lock(), Err(TryLockError::WouldBlock)) {
        return;
    }
    let _held = Held(lock);
    delete_but(&folder, "");
}

/// The updates folder, the person's alone.
pub(crate) fn make(folder: &Path) -> io::Result<()> {
    std::fs::create_dir_all(folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// An error of the disk while `of`'s package is kept.
pub(crate) fn disk(of: &Signed) -> impl Fn(io::Error) -> Error {
    let size = of.file.size;
    move |error| match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Error::Space(size),
        _ => Error::Folder(error.to_string()),
    }
}

/// The same after [`whole`], which a stop can end.
fn disk_or_stop(of: &Signed) -> impl Fn(io::Error) -> Error {
    let disk = disk(of);
    move |error| match error.kind() {
        io::ErrorKind::Interrupted => Error::Stopped,
        _ => disk(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lock_is_given_up_while_a_copy_of_the_file_is_open() {
        let name = format!("ifpdf-view-updates-held-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let open = || {
            let mut options = OpenOptions::new();
            options.create(true).truncate(false).write(true);
            options.open(&path).unwrap()
        };
        let lock = open();
        lock.try_lock().unwrap();
        let copy = lock.try_clone().unwrap();
        let held = Held(lock);
        assert!(open().try_lock().is_err());
        drop(held);
        assert!(open().try_lock().is_ok());
        drop(copy);
        std::fs::remove_file(&path).unwrap();
    }
}
