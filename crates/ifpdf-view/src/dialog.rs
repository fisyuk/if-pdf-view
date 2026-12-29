//! The system's file dialog by `rfd` (MIT; default features, no GTK): asynchronous, so the
//! interface thread never waits for it. The dialog starts on the interface thread (on macOS a
//! sheet of the window) and is awaited on a thread of its own, which sends the chosen path back
//! through the event loop.
//!
//! On Linux and Windows a dialog is told the window it stands over, which the desktop then keeps under
//! it and blocks: the one the person asks from, not
//! always the document window that gets the answer. On macOS it is not: `rfd` makes a sheet of the
//! front window there by itself.

use ifpdf_view_commands::Source;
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

/// Asks where to save for `window` by the system's save dialog, `name` suggested; a chosen path
/// runs `invocation` again with it as the setting `key`, over `document` alone where it is given
/// (`Signal::Run`). A path that is not Unicode is dropped with a warning: a command's settings are
/// JSON. On macOS and Windows the name's extension is the dialog's type of file, by which the system
/// completes a name typed without one; on Linux that is the desktop's affair.
pub(crate) fn save(
    proxy: EventLoopProxy,
    window: WindowId,
    over: &Window,
    (invocation, document): (ifpdf_view_commands::Invocation, Option<Source>),
    key: &'static str,
    name: String,
) {
    let dialog = over_window(over);
    let extension = std::path::Path::new(&name).extension();
    let dialog = match extension.and_then(|extension| extension.to_str()) {
        Some(extension) if !cfg!(target_os = "linux") => {
            let (kind, patterns) = filter(&[extension], &[extension], false);
            dialog.add_filter(kind, &patterns)
        }
        _ => dialog,
    };
    let dialog = dialog.set_file_name(name).save_file();
    answer(dialog, proxy, window, (invocation, document), key);
}

/// Asks for a file to open for `window` by the system's dialog, of the `extensions` given, in
/// capitals too; a chosen path runs `invocation` again with it as the setting `key`, as
/// [`save`]'s does.
pub(crate) fn open(
    proxy: EventLoopProxy,
    window: WindowId,
    over: &Window,
    (invocation, document): (ifpdf_view_commands::Invocation, Option<Source>),
    key: &'static str,
    extensions: &'static [&'static str],
) {
    let (name, patterns) = filter(extensions, extensions, cfg!(target_os = "linux"));
    let dialog = over_window(over).add_filter(name, &patterns).pick_file();
    answer(dialog, proxy, window, (invocation, document), key);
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

/// Awaits a dialog on a thread of its own; a chosen path runs `invocation` with it at `key`.
fn answer(
    dialog: impl std::future::Future<Output = Option<rfd::FileHandle>> + Send + 'static,
    proxy: EventLoopProxy,
    window: WindowId,
    (invocation, document): (ifpdf_view_commands::Invocation, Option<Source>),
    key: &'static str,
) {
    let spawned = std::thread::Builder::new()
        .name("file dialog".to_string())
        .spawn(move || {
            let Some(file) = pollster::block_on(dialog) else {
                return;
            };
            let Some(path) = file.path().to_str() else {
                tracing::warn!("the chosen path is not Unicode");
                return;
            };
            let mut invocation = invocation;
            if !invocation.settings.is_object() {
                invocation.settings = serde_json::json!({});
            }
            if let Some(settings) = invocation.settings.as_object_mut() {
                settings.insert(key.to_string(), serde_json::Value::from(path));
            }
            let asked = window;
            let signal = Signal::Run {
                invocation,
                key,
                asked,
                document,
            };
            send(&proxy, window, signal);
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "the file dialog's thread did not start");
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
