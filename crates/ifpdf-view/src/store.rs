//! The store of the arrangement: `arrangement.json` in View's
//! settings folder, read once at start and written when an arrangement changed, on a thread of its
//! own ([`Writer`]): a slow profile must not hold the window. Only `app.rs` makes a store for the
//! system's folder; tests make one in a temporary folder, so no test touches the system's settings. Beside it, [`cache_folder`]: where the
//! tiles are kept on disk, and [`log_folder`]: where the
//! timing logs of files are kept, and [`recent_file`]:
//! `recent.json`, the files of File › Open Recent,
//! `{"version": 1, "files": [<absolute path>, …]}`, the newest first, in the folder that holds
//! the logs' folder. Every running copy reads it again before each write, applies its own
//! changes to what it holds and writes it by a temporary file and a rename, all under an
//! exclusive lock of `recent.lock` beside it ([`merge_recent`]), so two copies lose nothing.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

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

/// How often a settings file the system does not open is tried again at the start, and how long
/// apart: a scanner or a backup holds it for a moment.
const TRIES: usize = 3;
const APART: Duration = Duration::from_millis(50);

/// What a look at the settings file finds.
#[derive(Debug, PartialEq)]
enum Read {
    /// No such file: the first start.
    Nothing,
    Kept(Box<Arrangement>),
    /// Of a newer View ([`Arrangement::is_newer`]).
    Newer,
    /// Read, and no settings: not UTF-8, or not of the form.
    Damaged,
    /// The system did not give it: it says nothing of what is in the file.
    NotOpened,
}

/// The settings file the start did not take, of which the person is told once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Unread {
    /// It is of a newer View; else it could not be read.
    pub(crate) newer: bool,
    /// It was renamed and this run keeps its settings; else nothing of this run is kept, so that
    /// the file stays as it is.
    pub(crate) aside: bool,
    /// Where the file is now.
    pub(crate) path: PathBuf,
}

/// What a start has of the store.
#[derive(Default)]
pub(crate) struct Start {
    /// The stored arrangement; none: as at the first start.
    pub(crate) arrangement: Option<Arrangement>,
    /// Keeps this run's changes; none where the file found must not be written over.
    pub(crate) writer: Option<Writer>,
    pub(crate) unread: Option<Unread>,
}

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

    /// The store of the application `id` in the system's settings folder, by the environment's
    /// `variable`: `<config>/<id>/arrangement.json`; `None`, with a log line, when the system
    /// names no folder.
    pub(crate) fn of_application(
        id: &str,
        platform: Platform,
        variable: impl Fn(&str) -> Option<OsString>,
    ) -> Option<Store> {
        let variable = |name: &str| variable(name).filter(|value| !value.is_empty());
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

    /// The settings file as it is, with a warning when it gives no arrangement; never a panic
    /// (principle 8).
    fn read(&self) -> Read {
        let path = self.path();
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Read::Nothing,
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "the arrangement is not read");
                return match error.kind() {
                    std::io::ErrorKind::InvalidData => Read::Damaged,
                    _ => Read::NotOpened,
                };
            }
        };
        match Arrangement::from_json(&text) {
            Ok(arrangement) => Read::Kept(Box::new(arrangement)),
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "the arrangement is not read");
                match Arrangement::is_newer(&text) {
                    true => Read::Newer,
                    false => Read::Damaged,
                }
            }
        }
    }

    /// The start of a run: the stored arrangement and the writer of the next ones. A file that is
    /// damaged or of a newer View goes aside before anything is written; one that cannot be opened
    /// or renamed stays, and this run writes nothing.
    pub(crate) fn start(self) -> Start {
        self.start_by(|from, to| std::fs::rename(from, to))
    }

    fn start_by(self, rename: impl FnOnce(&Path, &Path) -> std::io::Result<()>) -> Start {
        let mut read = self.read();
        for _ in 0..TRIES {
            if read != Read::NotOpened {
                break;
            }
            std::thread::sleep(APART);
            read = self.read();
        }
        let path = self.path();
        let newer = read == Read::Newer;
        let stuck = |path| Start {
            unread: Some(Unread {
                newer,
                aside: false,
                path,
            }),
            ..Start::default()
        };
        let (arrangement, unread) = match read {
            Read::Nothing => (None, None),
            Read::Kept(arrangement) => (Some(*arrangement), None),
            // Never moved: a momentary error would cost the settings for good.
            Read::NotOpened => return stuck(path),
            Read::Newer | Read::Damaged => {
                // The process id as in the temporary files, so that the name is free.
                let stamp = ifpdf_view_commands::timing::stamp(SystemTime::now());
                let name = format!("arrangement-{stamp}-{}.json", std::process::id());
                let aside = self.folder.join(name);
                match rename(&path, &aside) {
                    Ok(()) => {
                        tracing::warn!(path = %aside.display(), "the old settings file is kept");
                        let unread = Unread {
                            newer,
                            aside: true,
                            path: aside,
                        };
                        (None, Some(unread))
                    }
                    // Another copy of View was first.
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => (None, None),
                    Err(error) => {
                        tracing::warn!(path = %path.display(), %error, "the old settings file stays");
                        return stuck(path);
                    }
                }
            }
        };
        Start {
            arrangement,
            writer: Some(Writer::of(self)),
            unread,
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

    /// Writes the arrangement ([`replace`]).
    pub(crate) fn write(&self, arrangement: &Arrangement) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.folder)?;
        replace(&self.folder, FILE, &self.path(), &arrangement.to_json())
    }
}

/// Writes `text` to `<name>.<pid>.tmp` in `folder`, then renames it over `path`, so that a reader
/// never sees half a file; no temporary stays after a failure.
fn replace(folder: &Path, name: &str, path: &Path, text: &str) -> std::io::Result<()> {
    let temporary = folder.join(format!("{name}.{}.tmp", std::process::id()));
    let written = std::fs::write(&temporary, text).and_then(|()| std::fs::rename(&temporary, path));
    if written.is_err() {
        std::fs::remove_file(&temporary).ok();
    }
    written
}

/// Writes the arrangements off the interface thread, the last one given last; one not begun gives
/// way to the next. Its thread lives while there is one to write.
pub(crate) struct Writer(Arc<Written>);

struct Written {
    write: Box<dyn Fn(&Arrangement) + Send + Sync>,
    forms: Mutex<Forms>,
    done: Condvar,
}

#[derive(Default)]
struct Forms {
    next: Option<Arrangement>,
    /// The thread runs: it looks for `next` once more before it ends.
    runs: bool,
}

impl Writer {
    /// The writer into `store`; a failure is a log line.
    pub(crate) fn of(store: Store) -> Writer {
        Writer::by(move |arrangement| {
            if let Err(error) = store.write(arrangement) {
                tracing::warn!(path = %store.path().display(), %error, "the arrangement is not written");
            }
        })
    }

    pub(crate) fn by(write: impl Fn(&Arrangement) + Send + Sync + 'static) -> Writer {
        Writer(Arc::new(Written {
            write: Box::new(write),
            forms: Mutex::default(),
            done: Condvar::new(),
        }))
    }

    /// Hands over `arrangement` and returns.
    pub(crate) fn write(&self, arrangement: Arrangement) {
        {
            let mut forms = self.0.forms();
            forms.next = Some(arrangement);
            if std::mem::replace(&mut forms.runs, true) {
                return;
            }
        }
        let written = Arc::clone(&self.0);
        let started = std::thread::Builder::new()
            .name("settings".to_string())
            .spawn(move || written.run());
        if let Err(error) = started {
            tracing::warn!(%error, "the settings' thread did not start");
            self.0.run();
        }
    }

    /// Waits until `deadline` at most for what was handed over; whether it is written.
    pub(crate) fn finish(&self, deadline: Instant) -> bool {
        let mut forms = self.0.forms();
        while forms.runs {
            let wait = deadline.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                return false;
            }
            let waited = self.0.done.wait_timeout(forms, wait);
            forms = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
        true
    }
}

impl Written {
    fn forms(&self) -> MutexGuard<'_, Forms> {
        self.forms.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn run(&self) {
        loop {
            let next = {
                let mut forms = self.forms();
                let next = forms.next.take();
                forms.runs = next.is_some();
                next
            };
            let Some(arrangement) = next else {
                self.done.notify_all();
                return;
            };
            (self.write)(&arrangement);
        }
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

/// The list of `file` read again with `changes` applied in order, written back ([`replace`]), all
/// under the exclusive lock of `recent.lock` beside it: the lock waits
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
    let written = replace(folder, RECENT_FILE, file, &recent.to_json());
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

    use super::{Read, Store, cache_folder, log_folder, merge_recent};
    use crate::menu::Platform;
    use crate::shell::Shell;

    /// An environment of `pairs`.
    fn with(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<OsString> {
        move |name| {
            let pair = pairs.iter().find(|(key, _)| *key == name);
            pair.map(|(_, value)| OsString::from(value))
        }
    }

    /// The settings' folder per platform from the given variables; a relative `XDG_CONFIG_HOME`
    /// falls back to `$HOME/.config`; no variable, or an empty one: none.
    #[test]
    fn the_settings_folder() {
        let all: &[(&str, &str)] = &[
            ("HOME", "/home/u"),
            ("APPDATA", "C:/Users/u/AppData/Roaming"),
            ("LOCALAPPDATA", "C:/Users/u/AppData/Local"),
            ("XDG_CONFIG_HOME", "/etc/u"),
        ];
        let relative: &[(&str, &str)] = &[("HOME", "/home/u"), ("XDG_CONFIG_HOME", "config")];
        let homeless: &[(&str, &str)] = &[("XDG_CONFIG_HOME", "/etc/u")];
        let empty: &[(&str, &str)] = &[("HOME", ""), ("APPDATA", ""), ("XDG_CONFIG_HOME", "")];
        let none: &[(&str, &str)] = &[];
        let [mac, windows, linux] = [Platform::MacOs, Platform::Windows, Platform::Linux];
        for (platform, variables, config) in [
            (mac, all, Some("/home/u/Library/Application Support")),
            (windows, all, Some("C:/Users/u/AppData/Roaming")),
            (linux, all, Some("/etc/u")),
            (linux, relative, Some("/home/u/.config")),
            (linux, homeless, Some("/etc/u")),
            (mac, homeless, None),
            (windows, homeless, None),
            (mac, empty, None),
            (windows, empty, None),
            (linux, empty, None),
            (linux, none, None),
        ] {
            let id = "org.ifpdf.view";
            let want = config.map(|config| Store::at(&PathBuf::from(config).join(id)));
            let store = Store::of_application(id, platform, with(variables));
            assert_eq!(store, want, "{platform:?} {variables:?}");
        }
    }

    /// The rename that fails leaves no temporary: the arrangement's name is taken by a folder; the
    /// recent files', which are read first, end in a separator, so that there is no such file and
    /// none can get the name.
    #[test]
    fn a_failed_write_leaves_no_temporary() {
        let name = format!("ifpdf-view-failed-write-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&folder);
        let store = Store::at(&folder);
        std::fs::create_dir_all(store.path()).expect("a folder of the file's name");
        let arrangement = ifpdf_view_commands::Arrangement::defaults(&[]);
        store.write(&arrangement).expect_err("no rename");
        let held = || {
            let names = std::fs::read_dir(&folder).expect("the folder");
            let mut names: Vec<_> = names.map(|entry| entry.unwrap().file_name()).collect();
            names.sort();
            names
        };
        assert_eq!(held(), [super::FILE]);
        if cfg!(unix) {
            let recent = folder.join(super::RECENT_FILE).join("");
            assert_eq!(merge_recent(&recent, &[]), None);
            assert_eq!(held(), [super::FILE, super::RECENT_LOCK]);
        }
        std::fs::remove_dir_all(&folder).expect("the folder is removed");
    }

    /// the tile folder per platform from the given variables; a relative
    /// `XDG_CACHE_HOME` falls back to `$HOME/.cache`; no variable: `None`.
    #[test]
    fn the_cache_folder() {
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
        changed.layout.side_width = 333.0;
        store.write(&changed).expect("the arrangement is written");
        assert_eq!(store.read(), Read::Kept(Box::new(changed)));
        let text = std::fs::read_to_string(store.path()).expect("the file is read");
        let half = text.get(..text.len() / 2).expect("ASCII text");
        std::fs::write(store.path(), half).expect("the file is truncated");
        assert_eq!(shell(&store).session().start_arrangement(), &defaults);
        std::fs::remove_dir_all(&folder).expect("the folder is removed");
    }

    /// a settings file the start does not take is there after the run's own is written.
    /// Defects: the old settings written over; "damaged" said of a newer View's; a healthy file
    /// moved aside for an error of the moment.
    #[test]
    fn a_settings_file_not_taken_is_kept() {
        let folder =
            std::env::temp_dir().join(format!("ifpdf-view-settings-kept-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("the folder is made");
        let store = Store::at(&folder);
        let next = ifpdf_view_commands::Arrangement::defaults(&[]);
        let whole = next.to_json();
        let half = whole.get(..whole.len() / 2).expect("ASCII text");
        let far = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let rows: [(&str, &[u8], bool); 5] = [
            ("damaged", b"{\"version\": 1, \"toolbar\": 7}", false),
            ("cut", half.as_bytes(), false),
            (
                "not UTF-8",
                b"{\"version\": 1, \"language\": \"\xff\"}",
                false,
            ),
            ("no version", b"{}", false),
            (
                "newer",
                b"{\"version\": 2, \"toolbar\": {\"rows\": 2}}",
                true,
            ),
        ];
        for (row, bytes, newer) in rows {
            std::fs::write(store.path(), bytes).expect("the file is written");
            // The rename that fails: nothing of the run is kept.
            let refused = |_: &std::path::Path, _: &std::path::Path| {
                Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
            };
            let start = store.clone().start_by(refused);
            assert!(
                start.arrangement.is_none() && start.writer.is_none(),
                "{row}"
            );
            let unread = start.unread.expect("told");
            assert_eq!(
                (unread.newer, unread.aside, &unread.path),
                (newer, false, &store.path()),
                "{row}"
            );
            assert_eq!(std::fs::read(store.path()).expect("it stays"), bytes);

            let start = store.clone().start();
            assert!(start.arrangement.is_none(), "{row}");
            let writer = start.writer.expect("this run is kept");
            writer.write(next.clone());
            assert!(writer.finish(far), "{row}");
            let unread = start.unread.expect("told");
            assert_eq!((unread.newer, unread.aside), (newer, true), "{row}");
            assert_eq!(
                std::fs::read(&unread.path).expect("kept"),
                bytes,
                "{row}: the old bytes"
            );
            assert_eq!(store.read(), Read::Kept(Box::new(next.clone())), "{row}");
            std::fs::remove_file(&unread.path).expect("it is removed");
        }

        // What the system does not give is never moved.
        std::fs::remove_file(store.path()).expect("it is removed");
        std::fs::create_dir(store.path()).expect("a folder of the file's name");
        let start = store.clone().start();
        assert!(start.arrangement.is_none() && start.writer.is_none());
        let unread = start.unread.expect("told");
        assert_eq!((unread.newer, unread.aside), (false, false));
        assert!(store.path().is_dir());
        std::fs::remove_dir_all(&folder).expect("the folder is removed");
    }
}
