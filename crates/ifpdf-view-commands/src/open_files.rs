//! The files View has open, which no save replaces: taken when the command is given,
//! compared before its first write.

use std::fs::File;
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use same_file::Handle;

use super::{Session, Source};
use crate::Error;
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

/// Writes `bytes` whole to `target`, as [`write_streamed`] does.
pub(crate) fn write_whole(
    open: &OpenFiles,
    target: &Path,
    bytes: &[u8],
    code: &'static str,
) -> Result<(), Error> {
    write_streamed(open, target, code, |file| {
        file.write_all(bytes)
            .map_err(|error| failed(code, error.kind()))
    })
}

/// Writes to `target` what `write` puts into the empty file it is given, by a new file beside it
/// renamed over it once `write` is done: a file of `open` is refused before anything is written,
/// an error of `write` is given as it is, another failure is `code`. Of the files that are there
/// it touches `target` alone.
pub(crate) fn write_streamed(
    open: &OpenFiles,
    target: &Path,
    code: &'static str,
    write: impl FnOnce(&mut File) -> Result<(), Error>,
) -> Result<(), Error> {
    open.refuse(target)?;
    let told = |error: std::io::Error| failed(code, error.kind());
    let (mut file, temporary) = new_beside(target).map_err(told)?;
    let written = write(&mut file);
    // Closed before it is renamed or removed: Windows does neither to an open file.
    drop(file);
    let written = written.and_then(|()| std::fs::rename(&temporary, target).map_err(told));
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written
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
            if self.views.get(window).is_some_and(|view| view.opening) {
                files.extend(match source {
                    Source::Path(path) => Some(path.clone()),
                    Source::Handle(handle) => self.disk.path(handle),
                });
            }
        }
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
