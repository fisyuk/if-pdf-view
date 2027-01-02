//! The system's file dialog by `rfd` (MIT; default features, no GTK): asynchronous, so the
//! interface thread never waits for it. The dialog starts on the interface thread (on macOS a
//! sheet of the window) and is awaited on a thread of its own, which sends the chosen path back
//! through the event loop.
//!
//! On Linux and Windows a dialog is told the window it stands over, which the desktop then keeps under
//! it and blocks: the one the person asks from, not
//! always the document window that gets the answer. On macOS it is not: `rfd` makes a sheet of the
//! front window there by itself.

use std::path::{Path, PathBuf};

use ifpdf_view_commands::{Error, Invocation, Source, WindowId as SessionId};
use masonry_winit::app::{EventLoopProxy, WindowId};
use masonry_winit::winit::window::Window;

use crate::app::{Signal, send};
use crate::shell::OpenFrom;
use crate::shell::groups::Came;

/// A dialog over the window `over`.
#[cfg_attr(target_os = "macos", allow(unused_variables))]
fn over_window(over: &Window) -> rfd::AsyncFileDialog {
    let dialog = rfd::AsyncFileDialog::new();
    #[cfg(not(target_os = "macos"))]
    let dialog = dialog.set_parent(over);
    dialog
}

/// Asks where to save for `window` by the system's save dialog, `name` suggested, in `folder` where it is
/// given and the system finds it; a chosen path
/// runs `invocation` again with it as the setting `key`, over `document` alone where it is given
/// (`Signal::Run`). A path that is not Unicode is dropped with a warning: a command's settings are
/// JSON. On macOS and Windows the name's extension is the dialog's type of file, by which the system
/// completes a name typed without one; on Linux that is the desktop's affair.
pub(crate) fn save(
    proxy: EventLoopProxy,
    to: (WindowId, SessionId),
    over: &Window,
    (invocation, document): (Invocation, Option<Source>),
    key: &'static str,
    (name, folder): (String, Option<PathBuf>),
) {
    let dialog = over_window(over);
    let dialog = match folder {
        Some(folder) => dialog.set_directory(folder),
        None => dialog,
    };
    let extension = Path::new(&name).extension();
    let dialog = match extension.and_then(|extension| extension.to_str()) {
        Some(extension) if !cfg!(target_os = "linux") => {
            let (kind, patterns) = filter(&[extension], &[extension], false);
            dialog.add_filter(kind, &patterns)
        }
        _ => dialog,
    };
    let dialog = dialog.set_file_name(name).save_file();
    let dialog = async move { dialog.await.map(|file| vec![file]) };
    answer(dialog, proxy, to, (invocation, document), (key, false));
}

/// Asks for a file to open for `window` by the system's dialog, of the `extensions` given, in
/// capitals too; a chosen path runs `invocation` again with it as the setting `key`, as
/// [`save`]'s does. With `several` the person may pick more than one, and
/// the setting is the array of them.
pub(crate) fn open(
    proxy: EventLoopProxy,
    to: (WindowId, SessionId),
    over: &Window,
    (invocation, document): (Invocation, Option<Source>),
    key: &'static str,
    (extensions, several): (&'static [&'static str], bool),
) {
    let (name, patterns) = filter(extensions, extensions, cfg!(target_os = "linux"));
    let dialog = over_window(over).add_filter(name, &patterns);
    let run = (invocation, document);
    if several {
        return answer(dialog.pick_files(), proxy, to, run, (key, true));
    }
    let dialog = dialog.pick_file();
    let dialog = async move { dialog.await.map(|file| vec![file]) };
    answer(dialog, proxy, to, run, (key, false));
}

/// Asks for one more file for `document`, which `asked` shows, of the `format` named with its
/// extensions; the path picked comes back as [`Signal::AddFile`], for the session alone.
pub(crate) fn add(
    proxy: EventLoopProxy,
    (window, asked): (WindowId, SessionId),
    over: &Window,
    document: Source,
    (format, extensions): (&str, &[String]),
) {
    let (name, patterns) = openable_alone(format, extensions, cfg!(target_os = "linux"));
    let dialog = over_window(over).add_filter(name, &patterns).pick_file();
    let unnamed = proxy.clone();
    let spawned = std::thread::Builder::new()
        .name("file dialog".to_string())
        .spawn(move || {
            let signal = match pollster::block_on(dialog) {
                Some(file) => Signal::AddFile {
                    asked,
                    document,
                    path: file.path().to_path_buf(),
                },
                None => Signal::Unnamed(asked),
            };
            send(&proxy, window, signal);
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "the file dialog's thread did not start");
        send(&unnamed, window, Signal::Unnamed(asked));
    }
}

/// The filter of a format's own files.
fn openable_alone(name: &str, extensions: &[String], linux: bool) -> (String, Vec<String>) {
    let extensions: Vec<_> = extensions.iter().map(String::as_str).collect();
    filter(&[name], &extensions, linux)
}

/// A dialog's filter: its name of `names`, and a pattern of each extension, for `linux` or not. The
/// filter is case-sensitive on Linux alone: a pattern of both cases there, the
/// plain extension elsewhere. Every dialog that opens a file takes its filter here, and on macOS and
/// Windows the one that saves.
fn filter(names: &[&str], extensions: &[&str], linux: bool) -> (String, Vec<String>) {
    let patterns = extensions.iter().map(|extension| match linux {
        true => both_cases(extension),
        false => extension.to_string(),
    });
    (names.join(", "), patterns.collect())
}

/// The filter of File > Open: PDF, then each of the `formats` that has an extension.
fn openable(formats: &[(&str, &[String])], linux: bool) -> (String, Vec<String>) {
    let mut names = vec!["PDF"];
    let mut extensions = vec!["pdf"];
    for (name, own) in formats.iter().filter(|(_, own)| !own.is_empty()) {
        names.push(name);
        extensions.extend(own.iter().map(String::as_str));
    }
    filter(&names, &extensions, linux)
}

/// An extension with each letter in both cases, `[dD][gG][cC]`.
fn both_cases(extension: &str) -> String {
    let letter = |c: char| match c.is_ascii_alphabetic() {
        true => format!("[{}{}]", c.to_ascii_lowercase(), c.to_ascii_uppercase()),
        false => c.to_string(),
    };
    extension.chars().map(letter).collect()
}

/// `invocation` with the `paths` a dialog gave as its setting `key`: the array of them with
/// `several`, else the one path. None where none was given, and where one is not Unicode, for a
/// command's settings are JSON: nothing runs with a part of what the person picked, and the log says
/// how many are not.
pub(crate) fn chosen(
    mut invocation: Invocation,
    (key, several): (&str, bool),
    paths: &[PathBuf],
) -> Option<Invocation> {
    let texts: Vec<&str> = paths.iter().filter_map(|path| path.to_str()).collect();
    let lost = paths.len() - texts.len();
    if lost > 0 {
        tracing::warn!(lost, chosen = paths.len(), "a chosen path is not Unicode");
        return None;
    }
    let first = *texts.first()?;
    let value = match several {
        true => serde_json::Value::from(texts),
        false => serde_json::Value::from(first),
    };
    if !invocation.settings.is_object() {
        invocation.settings = serde_json::json!({});
    }
    if let Some(settings) = invocation.settings.as_object_mut() {
        settings.insert(key.to_string(), value);
    }
    Some(invocation)
}

/// What a window says of a dialog's answer that does not run: `one` with the name of the file chosen,
/// the setting `key`, or `several` with their number where it is an array of more than one.
pub(crate) fn not_run(
    one: &'static str,
    several: &'static str,
    invocation: &Invocation,
    key: &str,
) -> Error {
    let given = invocation.settings.get(key);
    let path = match given.and_then(|given| given.as_array()) {
        Some(paths) if paths.len() > 1 => return Error::new(several).arg("number", paths.len()),
        Some(paths) => paths.first(),
        None => given,
    };
    let path = path.and_then(|path| path.as_str());
    let name = path.and_then(|path| Path::new(path).file_name());
    Error::new(one).arg("name", name.unwrap_or_default().to_string_lossy())
}

/// Awaits a dialog on a thread of its own; what was chosen runs `invocation` with it at `key`
/// ([`chosen`]). Closed without a file, it says so ([`Signal::Unnamed`]): something may wait for the
/// file.
fn answer(
    dialog: impl std::future::Future<Output = Option<Vec<rfd::FileHandle>>> + Send + 'static,
    proxy: EventLoopProxy,
    (window, asked): (WindowId, SessionId),
    (invocation, document): (Invocation, Option<Source>),
    (key, several): (&'static str, bool),
) {
    let unnamed = proxy.clone();
    let spawned = std::thread::Builder::new()
        .name("file dialog".to_string())
        .spawn(move || {
            let files = pollster::block_on(dialog).unwrap_or_default();
            let paths: Vec<_> = files.iter().map(|file| file.path().to_path_buf()).collect();
            let signal = match chosen(invocation, (key, several), &paths) {
                Some(invocation) => Signal::Run {
                    invocation,
                    key,
                    asked,
                    document,
                },
                None => Signal::Unnamed(asked),
            };
            send(&proxy, window, signal);
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "the file dialog's thread did not start");
        send(&unnamed, window, Signal::Unnamed(asked));
    }
}

/// Asks for PDFs for `window`, or files of the `formats` extensions read, each a name and its file
/// extensions, in capitals too; the chosen paths come back together as `Signal::Paths`, in the
/// order the system gives them.
pub(crate) fn choose(
    proxy: EventLoopProxy,
    window: WindowId,
    over: &Window,
    formats: &[(&str, &[String])],
) {
    let (name, patterns) = openable(formats, cfg!(target_os = "linux"));
    let dialog = over_window(over).add_filter(name, &patterns).pick_files();
    let spawned = std::thread::Builder::new()
        .name("file dialog".to_string())
        .spawn(move || {
            if let Some(files) = pollster::block_on(dialog) {
                let paths = files.iter().map(|file| file.path().to_path_buf()).collect();
                let came = Came::new(paths, OpenFrom::Dialog);
                send(&proxy, window, Signal::Paths(came));
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "the file dialog's thread did not start");
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use ifpdf_view_commands::Invocation;
    use serde_json::json;

    /// what a dialog's answer runs. One file is a string, of a dialog for several an array in
    /// the order given, one file too; the command's own settings stay. None picked, or one of them no
    /// Unicode: nothing runs.
    #[test]
    fn the_settings_of_the_chosen_files() {
        let asks = Invocation {
            id: "stock.load".to_string(),
            settings: json!({ "sheet": 2 }),
        };
        let of = |several: bool, paths: &[PathBuf]| {
            super::chosen(asks.clone(), ("path", several), paths).map(|run| run.settings)
        };
        let files = ["/b.csv", "/a.csv"].map(PathBuf::from);
        let given = json!({ "sheet": 2, "path": ["/b.csv", "/a.csv"] });
        assert_eq!(of(true, &files), Some(given));
        let one = json!({ "sheet": 2, "path": ["/b.csv"] });
        assert_eq!(of(true, &files[..1]), Some(one));
        let one = json!({ "sheet": 2, "path": "/b.csv" });
        assert_eq!(of(false, &files[..1]), Some(one));
        assert_eq!([of(true, &[]), of(false, &[])], [None, None]);
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            let foreign = PathBuf::from(std::ffi::OsString::from_vec(b"/\xff.csv".to_vec()));
            let some = [files[0].clone(), foreign.clone()];
            assert_eq!([of(true, &some), of(false, &[foreign])], [None, None]);
        }
    }

    /// on Linux, whose filter compares the letters as they are, File > Open takes
    /// each extension in both cases, a format's too; elsewhere as given. The name lists PDF, then
    /// the formats that have an extension.
    #[test]
    fn the_open_dialog_takes_capitals() {
        let own = [vec!["Cf2".to_string()], Vec::new(), vec!["dae".to_string()]];
        let formats = [
            ("CFF2", &own[0][..]),
            ("None", &own[1]),
            ("COLLADA", &own[2]),
        ];
        let of = |linux| super::openable(&formats, linux);
        let name = "PDF, CFF2, COLLADA".to_string();
        let both = ["[pP][dD][fF]", "[cC][fF]2", "[dD][aA][eE]"].map(String::from);
        assert_eq!(of(true), (name.clone(), both.to_vec()));
        let given = ["pdf", "Cf2", "dae"].map(String::from);
        assert_eq!(of(false), (name, given.to_vec()));
    }
}
