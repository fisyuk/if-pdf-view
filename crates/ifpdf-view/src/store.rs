//! The store of the arrangement: `arrangement.json` in View's
//! settings folder, read once at start and written on the interface thread when an arrangement
//! changed. Only `app.rs` makes a store for the system's folder; tests make one in a temporary
//! folder, so no test touches the system's settings. Beside it, [`cache_folder`]: where the
//! tiles are kept on disk, and [`log_folder`]: where the
//! timing logs of files are kept, and [`recent_file`]:
//! `recent.json`, the files of File › Open Recent,
//! `{"version": 1, "files": [<absolute path>, …]}`, the newest first, in the folder that holds
//! the logs' folder. Every running copy reads it again before each write, applies its own
//! changes to what it holds and writes it by a temporary file and a rename, all under an
//! exclusive lock of `recent.lock` beside it ([`merge_recent`]), so two copies lose nothing.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use ifpdf_view_commands::{Arrangement, Recent, RecentChange};

use crate::menu::Platform;

/// The file's name in the settings folder.
const FILE: &str = "arrangement.json";
/// The build the last opening was, beside the arrangement.
const BUILD_FILE: &str = "opened-build.txt";
/// The recent files, beside the logs' folder.
const RECENT_FILE: &str = "recent.json";
/// The file whose lock guards `recent.json`'s read, change and write, beside it.
const RECENT_LOCK: &str = "recent.lock";

/// Where the arrangement is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Store {
    folder: PathBuf,
}

impl Store {
    /// A store in `folder`.
    pub(crate) fn at(folder: &Path) -> Store {
        Store {
            folder: folder.to_path_buf(),
        }
    }

    /// The folder of the settings files; it may not exist yet.
    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    /// The store of the application `id` in the system's settings folder:
    /// `<config>/<id>/arrangement.json`; `None`, with a log line, when the system names no
    /// folder.
    pub(crate) fn of_application(id: &str, platform: Platform) -> Option<Store> {
        let variable = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
        let config = match platform {
            Platform::MacOs => {
                variable("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
            }
            Platform::Windows => variable("APPDATA").map(PathBuf::from),
            Platform::Linux => variable("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                // Absolute as Linux reads it: from its root (`is_absolute` on the test's own system
                // would ask a Windows drive too).
                .filter(|path| path.has_root())
                .or_else(|| variable("HOME").map(|home| PathBuf::from(home).join(".config"))),
        };
        match config {
            Some(config) => Some(Store::at(&config.join(id))),
            None => {
                tracing::info!("no settings folder: the arrangement is not kept");
                None
            }
        }
    }

    pub(crate) fn path(&self) -> PathBuf {
        self.folder.join(FILE)
    }

    /// The stored arrangement: `None` silently when there is no file, `None` with a warning
    /// when it cannot be read or parsed; never a panic (principle 8).
    pub(crate) fn read(&self) -> Option<Arrangement> {
        let path = self.path();
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "the arrangement is not read");
                return None;
            }
        };
        match Arrangement::from_json(&text) {
            Ok(arrangement) => Some(arrangement),
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "the arrangement is not read");
                None
            }
        }
    }

    /// What's New's `since` for this opening of `this` build: the build the
    /// previous opening kept, read before this one keeps its own. A development build (`None`)
    /// keeps nothing.
    pub(crate) fn opened(&self, this: Option<u32>) -> Option<u32> {
        let path = self.folder.join(BUILD_FILE);
        let read = std::fs::read_to_string(&path).ok();
        let mut kept = read.and_then(|text| text.trim().parse().ok());
        let since = ifpdf_view_help::opened(&mut kept, this);
        if let (Some(_), Some(kept)) = (this, kept) {
            let written = std::fs::create_dir_all(&self.folder)
                .and_then(|()| std::fs::write(&path, format!("{kept}\n")));
            if let Err(error) = written {
                tracing::info!(%error, "the opened build is not kept");
            }
        }
        since
    }

    /// Writes the arrangement: the text to `arrangement.json.<pid>.tmp` beside the file, then a
    /// rename over it, so a reader never sees half a file.
    pub(crate) fn write(&self, arrangement: &Arrangement) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.folder)?;
        let temporary = self
            .folder
            .join(format!("{FILE}.{}.tmp", std::process::id()));
        std::fs::write(&temporary, arrangement.to_json())?;
        std::fs::rename(&temporary, self.path())
    }
}

/// The folder of the application `id`'s tiles in the system's cache folder, by the
/// environment's `variable`: macOS `$HOME/Library/Caches/<id>/tiles`; Windows
/// `%LOCALAPPDATA%\<id>\cache\tiles` (the local profile, not the roaming one); Linux
/// `$XDG_CACHE_HOME/<id>/tiles` when that is absolute, else `$HOME/.cache/<id>/tiles`. `None` when
/// the system names no folder: the memory cache works alone.
pub(crate) fn cache_folder(
    id: &str,
    platform: Platform,
    variable: impl Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    let variable = |name: &str| variable(name).filter(|value| !value.is_empty());
    let folder = match platform {
        Platform::MacOs => {
            variable("HOME").map(|home| PathBuf::from(home).join("Library/Caches").join(id))
        }
        Platform::Windows => {
            variable("LOCALAPPDATA").map(|local| PathBuf::from(local).join(id).join("cache"))
        }
        Platform::Linux => variable("XDG_CACHE_HOME")
            .map(PathBuf::from)
            // Absolute as Linux reads it: from its root (`is_absolute` on the test's own system
            // would ask a Windows drive too).
            .filter(|path| path.has_root())
            .or_else(|| variable("HOME").map(|home| PathBuf::from(home).join(".cache")))
            .map(|cache| cache.join(id)),
    };
    folder.map(|folder| folder.join("tiles"))
}

/// The folder of the application `id`'s outside extensions,
/// by the environment's `variable`: macOS `$HOME/Library/Application Support/<id>/extensions`;
/// Windows `%LOCALAPPDATA%\<id>\extensions` (code belongs to the machine, as the logs); Linux
/// `$XDG_DATA_HOME/<id>/extensions` when that is absolute, else
/// `$HOME/.local/share/<id>/extensions`. `None` when the system names no folder: no extension
/// loads. Nothing is ever written there.
pub(crate) fn extensions_folder(
    id: &str,
    platform: Platform,
    variable: impl Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    let variable = |name: &str| variable(name).filter(|value| !value.is_empty());
    let folder = match platform {
        Platform::MacOs => variable("HOME").map(|home| {
            PathBuf::from(home)
                .join("Library/Application Support")
                .join(id)
        }),
        Platform::Windows => variable("LOCALAPPDATA").map(|local| PathBuf::from(local).join(id)),
        Platform::Linux => variable("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|path| path.has_root())
            .or_else(|| variable("HOME").map(|home| PathBuf::from(home).join(".local/share")))
            .map(|data| data.join(id)),
    };
    folder.map(|folder| folder.join("extensions"))
}

/// The folder of the application `id`'s timing logs of files,
/// by the environment's `variable`: macOS `$HOME/Library/Application Support/<id>/logs`
/// (beside the arrangement); Windows `%LOCALAPPDATA%\<id>\logs` (the local profile: a log does
/// not roam); Linux `$XDG_STATE_HOME/<id>/logs` when that is absolute, else
/// `$HOME/.local/state/<id>/logs`. `None` when the system names no folder: the log stays in
/// memory.
pub(crate) fn log_folder(
    id: &str,
    platform: Platform,
    variable: impl Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    let variable = |name: &str| variable(name).filter(|value| !value.is_empty());
    let folder = match platform {
        Platform::MacOs => variable("HOME").map(|home| {
            PathBuf::from(home)
                .join("Library/Application Support")
                .join(id)
        }),
        Platform::Windows => variable("LOCALAPPDATA").map(|local| PathBuf::from(local).join(id)),
        Platform::Linux => variable("XDG_STATE_HOME")
            .map(PathBuf::from)
            // Absolute as Linux reads it, as `cache_folder` does.
            .filter(|path| path.has_root())
            .or_else(|| variable("HOME").map(|home| PathBuf::from(home).join(".local/state")))
            .map(|state| state.join(id)),
    };
    folder.map(|folder| folder.join("logs"))
}

/// The application `id`'s `recent.json`: in the folder that holds the timing logs' folder,
/// macOS `$HOME/Library/Application Support/<id>/`, Windows `%LOCALAPPDATA%\<id>\` (the local
/// profile), Linux `$XDG_STATE_HOME/<id>/`; `None` when the system names no folder: the list
/// lives for the run.
pub(crate) fn recent_file(
    id: &str,
    platform: Platform,
    variable: impl Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    let logs = log_folder(id, platform, variable)?;
    Some(logs.parent()?.join(RECENT_FILE))
}

/// The list of `file` read again with `changes` applied in order, written back by a temporary
/// file and a rename, all under the exclusive lock of `recent.lock` beside it: the lock waits
/// for another copy's write (Windows starts one copy per file chosen together), and the system
/// releases it when a copy ends. `None`, with a warning, when the folder, the lock, the read
/// (but no file) or the write fails: the caller keeps its changes for its next write, for a
/// passing error must not empty the list. Never a panic.
pub(crate) fn merge_recent(file: &Path, changes: &[RecentChange]) -> Option<Recent> {
    let folder = file.parent()?;
    let lock = std::fs::create_dir_all(folder).and_then(|()| {
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(folder.join(RECENT_LOCK))?;
        lock.lock()?;
        Ok(lock)
    });
    let lock = match lock {
        Ok(lock) => lock,
        Err(error) => {
            tracing::warn!(path = %file.display(), %error, "the recent files are not locked");
            return None;
        }
    };
    let read = std::fs::read_to_string(file);
    match &read {
        Ok(text) if !text.trim().is_empty() && Recent::from_json(text).is_none() => {
            tracing::warn!(path = %file.display(), "the recent files are not of the form; written anew");
        }
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            tracing::warn!(path = %file.display(), %error, "the recent files are not read");
        }
        _ => {}
    }
    let recent = ifpdf_view_commands::recent::merged(read, changes)?;
    let temporary = folder.join(format!("{RECENT_FILE}.{}.tmp", std::process::id()));
    let written = std::fs::write(&temporary, recent.to_json())
        .and_then(|()| std::fs::rename(&temporary, file));
    drop(lock);
    match written {
        Ok(()) => Some(recent),
        Err(error) => {
            tracing::warn!(path = %file.display(), %error, "the recent files are not written");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::PathBuf;
    use std::sync::Arc;

    use ifpdf_view_commands::{Registrar, ViewExtension};
    use ifpdf_view_drawing::EngineRender;

    use super::{Store, cache_folder, log_folder};
    use crate::menu::Platform;
    use crate::shell::Shell;

    /// the tile folder per platform from the given variables; a relative
    /// `XDG_CACHE_HOME` falls back to `$HOME/.cache`; no variable: `None`.
    #[test]
    fn the_cache_folder() {
        let with = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| OsString::from(value))
            }
        };
        let all: &[(&str, &str)] = &[
            ("HOME", "/home/u"),
            ("APPDATA", "C:/Users/u/AppData/Roaming"),
            ("LOCALAPPDATA", "C:/Users/u/AppData/Local"),
            ("XDG_CACHE_HOME", "/var/cache/u"),
            ("XDG_CONFIG_HOME", "/etc/u"),
        ];
        let id = "org.ifpdf.view";
        let path = |text: &str| Some(PathBuf::from(text));
        assert_eq!(
            cache_folder(id, Platform::MacOs, with(all)),
            path("/home/u/Library/Caches/org.ifpdf.view/tiles")
        );
        assert_eq!(
            cache_folder(id, Platform::Windows, with(all)),
            Some(
                PathBuf::from("C:/Users/u/AppData/Local")
                    .join(id)
                    .join("cache")
                    .join("tiles")
            )
        );
        assert_eq!(
            cache_folder(id, Platform::Linux, with(all)),
            path("/var/cache/u/org.ifpdf.view/tiles")
        );
        let relative: &[(&str, &str)] = &[("HOME", "/home/u"), ("XDG_CACHE_HOME", "cache")];
        assert_eq!(
            cache_folder(id, Platform::Linux, with(relative)),
            path("/home/u/.cache/org.ifpdf.view/tiles")
        );
        let empty: &[(&str, &str)] = &[("HOME", ""), ("LOCALAPPDATA", "")];
        for platform in [Platform::MacOs, Platform::Windows, Platform::Linux] {
            assert_eq!(cache_folder(id, platform, with(&[])), None, "{platform:?}");
            assert_eq!(
                cache_folder(id, platform, with(empty)),
                None,
                "{platform:?}"
            );
        }
    }

    /// the timing logs' folder per platform from the given variables: never the
    /// roaming `APPDATA`; a relative `XDG_STATE_HOME` falls back to `$HOME/.local/state`; no
    /// variable: `None`.
    #[test]
    fn the_log_folder() {
        let with = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| OsString::from(value))
            }
        };
        let all: &[(&str, &str)] = &[
            ("HOME", "/home/u"),
            ("APPDATA", "C:/Users/u/AppData/Roaming"),
            ("LOCALAPPDATA", "C:/Users/u/AppData/Local"),
            ("XDG_STATE_HOME", "/var/state/u"),
            ("XDG_CONFIG_HOME", "/etc/u"),
            ("XDG_CACHE_HOME", "/var/cache/u"),
        ];
        let id = "org.ifpdf.view";
        let path = |text: &str| Some(PathBuf::from(text));
        assert_eq!(
            log_folder(id, Platform::MacOs, with(all)),
            path("/home/u/Library/Application Support/org.ifpdf.view/logs")
        );
        assert_eq!(
            log_folder(id, Platform::Windows, with(all)),
            Some(
                PathBuf::from("C:/Users/u/AppData/Local")
                    .join(id)
                    .join("logs")
            )
        );
        let roaming: &[(&str, &str)] = &[("APPDATA", "C:/Users/u/AppData/Roaming")];
        assert_eq!(log_folder(id, Platform::Windows, with(roaming)), None);
        assert_eq!(
            log_folder(id, Platform::Linux, with(all)),
            path("/var/state/u/org.ifpdf.view/logs")
        );
        let relative: &[(&str, &str)] = &[("HOME", "/home/u"), ("XDG_STATE_HOME", "state")];
        assert_eq!(
            log_folder(id, Platform::Linux, with(relative)),
            path("/home/u/.local/state/org.ifpdf.view/logs")
        );
        let empty: &[(&str, &str)] = &[("HOME", ""), ("LOCALAPPDATA", ""), ("XDG_STATE_HOME", "")];
        for platform in [Platform::MacOs, Platform::Windows, Platform::Linux] {
            assert_eq!(log_folder(id, platform, with(&[])), None, "{platform:?}");
            assert_eq!(log_folder(id, platform, with(empty)), None, "{platform:?}");
        }
    }

    /// A shell over View's extension with `store`.
    fn shell(store: &Store) -> Shell {
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        Shell::new(
            "ifPDF View",
            registrar,
            Arc::new(EngineRender),
            None,
            Some(store.clone()),
        )
        .expect("the shell starts")
    }



    #[test]
    fn the_opened_build_is_kept() {
        let folder = std::env::temp_dir().join(format!("ifpdf-view-h6-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let store = Store::at(&folder);
        assert_eq!(store.opened(Some(11)), None);
        assert_eq!(store.opened(Some(12)), Some(11));
        assert_eq!(store.opened(Some(12)), Some(12));
        let kept = std::fs::read(folder.join(crate::store::BUILD_FILE)).expect("the build is kept");
        assert_eq!(store.opened(None), None);
        assert_eq!(
            std::fs::read(folder.join(crate::store::BUILD_FILE)).ok(),
            Some(kept)
        );
        std::fs::remove_dir_all(&folder).expect("the folder is removed");
    }

    /// an arrangement written is read back equal; a truncated file starts the shell with
    /// the defaults, no panic.
    #[test]
    fn a_broken_settings_file_gives_the_defaults() {
        let folder = std::env::temp_dir().join(format!("ifpdf-view-f7-{}", std::process::id()));
        let store = Store::at(&folder);
        let defaults = shell(&store).session().start_arrangement().clone();
        let mut changed = defaults.clone();
        changed.toolbar = false;
        changed.side_width = 333.0;
        store.write(&changed).expect("the arrangement is written");
        assert_eq!(store.read(), Some(changed));
        let text = std::fs::read_to_string(store.path()).expect("the file is read");
        let half = text.get(..text.len() / 2).expect("ASCII text");
        std::fs::write(store.path(), half).expect("the file is truncated");
        assert_eq!(shell(&store).session().start_arrangement(), &defaults);
        std::fs::remove_dir_all(&folder).expect("the folder is removed");
    }
}
