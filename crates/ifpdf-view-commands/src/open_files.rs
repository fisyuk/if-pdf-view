//! The files View has open, which no save replaces: taken when the command is given,
//! compared before its first write.

use std::fs::File;
use std::io::{ErrorKind, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use same_file::Handle;

use super::{Session, Source};
use crate::Error;
use crate::jobs::JobStop;
use crate::view::DocumentId;

/// The files open in View when a command was given, for every writer to a path of its caller's,
/// a program's that takes View as a library too: no save may replace one of them.
///
/// Take the set by [`Session::open_files`] as the command is given, and ask
/// [`refuse`](OpenFiles::refuse) before the first write, a temporary file's included; where the
/// writing is a job, on the job, which takes the set with it. The set tells no path it holds.
pub struct OpenFiles(Vec<PathBuf>);

impl OpenFiles {
    /// Refuses `target` with `save.open` where it is one of the open files, by the file and not by
    /// the spelling of its path. It opens files: on a job where the writing is one. A target that
    /// does not exist, or is no regular file (a pipe would hold its opening), is none of them.
    pub fn refuse(&self, target: &Path) -> Result<(), Error> {
        match std::fs::metadata(target) {
            Ok(found) if !found.is_file() => return Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            _ => {}
        }
        let handle = Handle::from_path(target).ok();
        let Some(open) = (self.0.iter()).find(|open| same(open, target, handle.as_ref())) else {
            return Ok(());
        };
        // The name alone: the message never tells a folder.
        let name = open.file_name().unwrap_or_default().to_string_lossy();
        Err(Error::new("save.open").arg("name", name))
    }
}

/// How many names a save tries for its temporary file.
const NAMES: usize = 16;

/// The most a save writes at once, bytes: its stop is looked at before each piece.
const PIECE: usize = 1024 * 1024;

/// A save's new file, written by pieces of [`PIECE`] at most; a stopped one takes no more.
pub(crate) struct Pieces<'a> {
    file: File,
    stop: &'a JobStop,
}

impl Write for Pieces<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.stop.is_stopped() {
            // Not `Interrupted`, after which `write_all` tries again.
            return Err(ErrorKind::Other.into());
        }
        let piece = bytes.get(..PIECE).unwrap_or(bytes);
        self.file.write(piece)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

impl Seek for Pieces<'_> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.file.seek(to)
    }
}

/// The steps of a save that a network folder may refuse, taken from the system; a test gives its
/// own.
pub(crate) struct Disk {
    /// Whether the bytes are known to be on the disk, which no save asks: a file system that knows no
    /// sync answers so on every file.
    pub(crate) sync: fn(&File) -> std::io::Result<bool>,
    pub(crate) rename: fn(&Path, &Path) -> std::io::Result<()>,
}

const SYSTEM: Disk = Disk {
    sync: ifpdf_view_host::disk::sync,
    rename: |from, to| std::fs::rename(from, to),
};

/// Writes `bytes` whole to `target`, as [`write_streamed`] does.
pub(crate) fn write_whole(
    open: &OpenFiles,
    target: &Path,
    bytes: &[u8],
    code: &'static str,
    stop: &JobStop,
) -> Result<(), Error> {
    write_streamed(open, target, code, stop, |file| {
        file.write_all(bytes)
            .map_err(|error| failed(code, error.kind()))
    })
}

/// Writes to `target` what `write` puts into the empty file it is given, by a new file beside it
/// renamed over it once `write` is done: a file of `open` is refused before anything is written,
/// an error of `write` is given as it is, another failure is `code`. Of the files that are there
/// it touches `target` alone. The job's `stop` is looked at before each piece, before the sync and
/// before the rename: a stopped save removes its new file, leaves `target` as it was and gives
/// `job.stopped`.
///
/// The new file is synced before the rename: a full or lost network folder may tell only then that
/// the bytes did not arrive. Where the rename fails and `target` is not seen to be there, the new
/// file stays, for it may be the only copy, and the error names it ([`not_renamed`]).
pub(crate) fn write_streamed(
    open: &OpenFiles,
    target: &Path,
    code: &'static str,
    stop: &JobStop,
    write: impl FnOnce(&mut Pieces<'_>) -> Result<(), Error>,
) -> Result<(), Error> {
    write_on(&SYSTEM, open, target, code, stop, write)
}

/// [`write_streamed`] on `disk`.
pub(crate) fn write_on(
    disk: &Disk,
    open: &OpenFiles,
    target: &Path,
    code: &'static str,
    stop: &JobStop,
    write: impl FnOnce(&mut Pieces<'_>) -> Result<(), Error>,
) -> Result<(), Error> {
    open.refuse(target)?;
    let told = |error: std::io::Error| failed(code, error.kind());
    let (file, temporary) = new_beside(target).map_err(told)?;
    let mut pieces = Pieces { file, stop };
    let written = write(&mut pieces).and_then(|()| match stop.is_stopped() {
        true => Ok(()),
        false => (disk.sync)(&pieces.file).map(drop).map_err(told),
    });
    // Closed before it is renamed or removed: Windows does neither to an open file.
    drop(pieces);
    let written = match stop.is_stopped() {
        true => Err(Error::new("job.stopped")),
        false => written,
    };
    if let Err(error) = written {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    (disk.rename)(&temporary, target)
        .map_err(|error| not_renamed(code, error.kind(), &temporary, target))
}

/// The error of a rename that failed for `kind`. The new file `temporary` is removed only where
/// something is seen at `target`: a rename over a file can be a removal and then a rename on a
/// network folder, and what fails between them leaves the new file alone. It then stays, and the
/// error's reason is `Kept`, with the name of each and the system's reason; no folder is told.
fn not_renamed(code: &'static str, kind: ErrorKind, temporary: &Path, target: &Path) -> Error {
    // The entry itself, not what a link at it leads to: a rename replaces the link.
    if std::fs::symlink_metadata(target).is_ok() {
        let _ = std::fs::remove_file(temporary);
        return failed(code, kind);
    }
    let gone = std::fs::symlink_metadata(temporary)
        .is_err_and(|error| error.kind() == ErrorKind::NotFound);
    if gone {
        return failed(code, kind);
    }
    let name = |path: &Path| {
        let name = path.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    };
    Error::new(code)
        .arg("reason", "Kept")
        .arg("name", name(target))
        .arg("file", name(temporary))
        .arg("kind", format!("{kind:?}"))
}

/// A failed write as `code`, its reason by its kind alone: the system's text may name the path.
pub(crate) fn failed(code: &'static str, kind: ErrorKind) -> Error {
    Error::new(code).arg("reason", format!("{kind:?}"))
}

/// A new file in the folder of `target`, under a name nothing there has.
fn new_beside(target: &Path) -> std::io::Result<(File, PathBuf)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let folder = target.parent().ok_or(ErrorKind::InvalidInput)?;
    let mut last = ErrorKind::AlreadyExists.into();
    for _ in 0..NAMES {
        let count = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = folder.join(format!(
            "ifpdf-view-save-{}-{count}.tmp",
            std::process::id()
        ));
        match File::options().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => last = error,
            Err(error) => return Err(error),
        }
    }
    Err(last)
}

/// Whether `open` is the file at `target`, whose handle is `handle`: where either cannot be read,
/// by their canonical paths, else by the paths as given.
fn same(open: &Path, target: &Path, handle: Option<&Handle>) -> bool {
    if std::fs::metadata(open).is_ok_and(|found| !found.is_file()) {
        return false;
    }
    if let (Some(handle), Ok(open)) = (handle, Handle::from_path(open)) {
        return *handle == open;
    }
    match (std::fs::canonicalize(open), std::fs::canonicalize(target)) {
        (Ok(open), Ok(target)) => open == target,
        _ => open == target,
    }
}

impl Session {
    /// The files open now, whatever window has them: each document's, what an extension holds with
    /// it ([`Session::hold_files`]), those on their way in, the curve of Simulate Flexo, the PDF a
    /// report sends. Taken as a command that writes is given; [`OpenFiles`] says when to ask it.
    pub fn open_files(&self) -> OpenFiles {
        let mut files: Vec<PathBuf> = Vec::new();
        for open in self.documents.values() {
            files.extend(open.file.clone());
            files.extend(open.held.values().flatten().cloned());
        }
        for (window, (_, source)) in &self.opening_sources {
            if self.views.get(window).is_some_and(|view| view.comes()) {
                files.extend(match source {
                    Source::Path(path) => Some(path.clone()),
                    Source::Handle(handle) => self.disk.path(handle),
                });
            }
        }
        files.extend(self.files_over().cloned());
        files.extend(self.given.iter().map(|file| file.path()));
        files.extend(self.curve_files());
        files.extend(self.report.files());
        files.sort();
        files.dedup();
        OpenFiles(files)
    }

    /// Keeps the files the extension `by` holds open with `document`, those View does not know by
    /// itself: the file a format gave its command, a linked file, its view file, its images. No save
    /// replaces them from now on ([`Session::open_files`]). For a command of the extension's own part;
    /// its attendant has [`Attending::hold_files`](crate::Attending::hold_files).
    ///
    /// `files` is the whole list for that document: it takes the place of the last one, and an empty
    /// one lets go. A file belongs in it from the moment it is asked for, before it is read. Nothing
    /// for a document that is gone.
    ///
    /// The list goes with the document. A reload makes a new one: give the list again at
    /// [`News::Opened`](crate::News::Opened). It stays while the extension is switched off or cannot
    /// be used, and once it is stopped. Do not let go at [`News::Off`](crate::News::Off): no
    /// `Opened` follows [`News::On`](crate::News::On) for a document told before, and a save would
    /// replace its files.
    ///
    /// A view file held here refuses the extension's own save to it too: such a save asks
    /// [`Session::open_files`] only where its target is not the path it named as its view file.
    ///
    /// Neither this nor `open_files` calls an extension: both may be called while its state is
    /// locked.
    pub fn hold_files(&mut self, by: &'static str, document: DocumentId, files: Vec<PathBuf>) {
        let Some(open) = self.documents.get_mut(&document) else {
            return;
        };
        if files.is_empty() {
            open.held.remove(by);
        } else {
            open.held.insert(by, files);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// An open file that cannot be read now is told by its canonical path, and one that is gone
    /// refuses no save. Catches a failed comparison taken for "not the same" or for "the same".
    #[test]
    fn a_file_that_cannot_be_read_is_told_by_its_path() {
        let folder = std::env::temp_dir().join(format!("ifpdf-view-guard-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("sub")).expect("the folder is made");
        let file = |name: &str| {
            let path = folder.join(name);
            std::fs::write(&path, name).expect("the file is written");
            path
        };
        let (locked, gone, other) = (file("locked.pdf"), folder.join("gone.pdf"), file("other"));
        std::fs::set_permissions(&locked, PermissionsExt::from_mode(0o000)).expect("locked");
        let open = OpenFiles(vec![gone.clone(), locked]);
        let told = |target: &Path| open.refuse(target).map_err(|error| error.code);
        let answers = [
            told(&folder.join("sub/../locked.pdf")),
            told(&gone),
            told(&other),
        ];
        let _ = std::fs::remove_dir_all(&folder);
        assert_eq!(answers, [Err("save.open"), Ok(()), Ok(())]);
    }
}
