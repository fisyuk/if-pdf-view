//! The list of what the program is built with and its licenses,
//! which each package carries: where it lies, and `help.licenses`, which
//! opens it with the system. No test opens it: that would start
//! a program on the machine.

use std::fs::File;
use std::path::{Path, PathBuf};

use ifpdf_view_commands::updates::Handed;

const NAME: &str = "THIRD-PARTY-LICENSES.txt";

/// The list of this copy of the program.
#[derive(Clone)]
pub(crate) struct List {
    file: PathBuf,
    /// A copy is opened in place of the file: on macOS an editor that saved into the bundle would
    /// break its seal, and a path inside a Flatpak leads nowhere outside it.
    copied: bool,
    /// The program's cache folder, for the copy; `None`: the system names none.
    cache: Option<PathBuf>,
}

impl List {
    /// The list the package of `program` carries, by the package's own layout; `None`: there is
    /// none, as in a build from the sources. `app_id` is [`crate::Identity::app_id`].
    pub(crate) fn of(program: &Path, app_id: Option<&str>, cache: Option<PathBuf>) -> Option<List> {
        let folder = program.parent()?;
        let list = |file: PathBuf, copied| {
            file.is_file().then(|| List {
                file,
                copied,
                cache: cache.clone(),
            })
        };
        if cfg!(target_os = "macos") {
            return list(folder.parent()?.join("Resources").join(NAME), true);
        }
        // Windows and the archive of Linux; then a Flatpak.
        list(folder.join(NAME), false).or_else(|| {
            let share = folder.parent()?.join("share/licenses");
            list(share.join(app_id?).join(NAME), true)
        })
    }

    /// Opens the list with the system on a thread of its own, for on Linux the answer comes only
    /// once the person has chosen a program; `failed` gets the path of what did not open.
    pub(crate) fn open(&self, failed: impl Fn(PathBuf) + Clone + Send + 'static) {
        let (list, told) = (self.clone(), failed.clone());
        let spawned = std::thread::Builder::new()
            .name("licenses".to_string())
            .spawn(move || {
                if let Err(path) = list.hand_over() {
                    told(path);
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "the list of licenses: no thread to open it on");
            failed(self.file.clone());
        }
    }

    fn hand_over(&self) -> Result<(), PathBuf> {
        let unread = |path: &Path, error: std::io::Error| {
            tracing::warn!(path = %path.display(), %error, "the list of licenses");
            path.to_path_buf()
        };
        let path = match self.copied {
            true => self.copy().map_err(|error| unread(&self.file, error))?,
            false => self.file.clone(),
        };
        let held = File::open(&path).map_err(|error| unread(&path, error))?;
        match crate::platform::package::open(&path, held) {
            Handed::Opened | Handed::Canceled => Ok(()),
            Handed::NoProgram => Err(path),
            Handed::Refused(words) => {
                tracing::warn!(words, "the system did not open the list of licenses");
                Err(path)
            }
        }
    }

    /// A new copy in the cache folder, over what an editor left of the last one. Of the bytes alone:
    /// `fs::copy` brings the file's mode along, and a read-only copy would stop the next opening.
    fn copy(&self) -> std::io::Result<PathBuf> {
        let cache = self.cache.as_ref().ok_or(std::io::ErrorKind::NotFound)?;
        let text = std::fs::read(&self.file)?;
        std::fs::create_dir_all(cache)?;
        let copy = cache.join(NAME);
        std::fs::write(&copy, text)?;
        Ok(copy)
    }
}
