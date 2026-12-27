//! A start that failed is told on the screen, where nobody reads the program's standard error:
//! a message box on macOS and Windows, a
//! notification of the desktop on Linux.

use std::io::IsTerminal as _;
use std::path::Path;

use ifpdf_view_commands::{Language, TextKey, Texts};
use ifpdf_view_updates::{Build, replace};

use crate::menu::Platform;
use crate::{Identity, RunError};

/// What standard error is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stderr {
    Terminal,
    Pipe,
    File,
    /// The null device, no handle, or on Linux the socket of the journal.
    Unread,
}

/// The texts of a message, in a language.
struct Words<'a> {
    texts: &'a Texts,
    language: Language,
    program: &'a str,
}

impl Words<'_> {
    fn get(&self, key: &'static str, name: &'static str, value: &str) -> String {
        let args = [
            ("program", self.program.to_string()),
            (name, value.to_string()),
        ];
        (self
            .texts
            .get(&self.language, &TextKey::message(key), &args))
        .unwrap_or_default()
    }
}

/// Tells the person that the program `identity` did not start and why, with the place of its `log`,
/// if [`message`] has something to tell.
pub(crate) fn show(identity: &Identity, error: &RunError, log: Option<&Path>) {
    let platform = Platform::current();
    let words = Words {
        texts: crate::own_texts(),
        language: crate::content::language(),
        program: &identity.name,
    };
    let waits = helper_waits(identity, platform);
    let Some(mut text) = message(error, stderr(), platform, waits, &words) else {
        return;
    };
    if let Some(path) = log {
        text.push_str("\n\n");
        text.push_str(&words.get("start-log", "path", &path.to_string_lossy()));
    }
    let title = words.get("start-failed", "error", "");
    #[cfg(target_os = "linux")]
    crate::platform::notification::show(identity, &title, &text);
    // No parent window: with one, macOS would run its main loop again, and it has ended.
    #[cfg(not(target_os = "linux"))]
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title(title)
        .set_description(text)
        .show();
}

/// What the screen says of the `error`; none where somebody reads standard error, for a message would
/// hold a script, and none where the helper of an update `waits` for this start: it puts the old
/// version back at once, and that one tells of it.
fn message(
    error: &RunError,
    stderr: Stderr,
    platform: Platform,
    waits: bool,
    words: &Words<'_>,
) -> Option<String> {
    let read = match stderr {
        Stderr::Terminal | Stderr::Pipe => true,
        // A session of Linux may keep the errors of its programs in a file; elsewhere a script does.
        Stderr::File => platform != Platform::Linux,
        Stderr::Unread => false,
    };
    if read || waits {
        return None;
    }
    match error {
        RunError::Scene(_) | RunError::Option { .. } => None,
        RunError::Graphics { driver: false, .. } => {
            let system = match platform {
                Platform::Linux => "linux",
                Platform::MacOs | Platform::Windows => "other",
            };
            Some(words.get("start-no-driver", "system", system))
        }
        RunError::Graphics { detail, .. } => Some(words.get("start-graphics", "detail", detail)),
        RunError::Start(_) | RunError::Windowing(_) => Some(error.to_string()),
    }
}

/// Whether the helper of an update waits for this very build to start.
fn helper_waits(identity: &Identity, platform: Platform) -> bool {
    let logs = crate::store::log_folder(&identity.id, platform, |name| std::env::var_os(name));
    let number = identity.build.as_ref().map_or(0, |build| build.number);
    (logs.as_deref().and_then(Path::parent))
        .zip(Build::new(&identity.version, number))
        .is_some_and(|(state, build)| replace::helper_waits(state, &build))
}

fn stderr() -> Stderr {
    match std::io::stderr().is_terminal() {
        true => Stderr::Terminal,
        false => redirected(),
    }
}

#[cfg(unix)]
fn redirected() -> Stderr {
    use rustix::fs::{FileType, fstat};
    let kind = fstat(std::io::stderr()).map(|stat| FileType::from_raw_mode(stat.st_mode));
    match kind {
        Ok(FileType::RegularFile) => Stderr::File,
        Ok(FileType::Fifo) => Stderr::Pipe,
        // A start from macOS' own menus gives none, but a program that starts others may.
        Ok(FileType::Socket) if cfg!(target_os = "macos") => Stderr::Pipe,
        _ => Stderr::Unread,
    }
}

#[cfg(target_os = "windows")]
fn redirected() -> Stderr {
    use std::os::windows::io::AsRawHandle as _;
    use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_DISK, FILE_TYPE_PIPE, GetFileType};
    // SAFETY: the handle is the process's own or null, and a call on either only reads.
    #[allow(unsafe_code)]
    let kind = unsafe { GetFileType(std::io::stderr().as_raw_handle()) };
    match kind {
        FILE_TYPE_DISK => Stderr::File,
        FILE_TYPE_PIPE => Stderr::Pipe,
        _ => Stderr::Unread,
    }
}

#[cfg(test)]
mod tests {
    use ifpdf_view_commands::{Error, Language};

    use super::{Stderr, Words, message};
    use crate::RunError;
    use crate::menu::Platform;

    /// which failed start is told on the screen, and in which words.
    #[test]
    fn what_a_failed_start_says() {
        let words = Words {
            texts: crate::own_texts(),
            language: Language::ENGLISH,
            program: "ifPDF View",
        };
        let graphics = |driver| RunError::Graphics {
            driver,
            detail: "limits".to_string(),
        };
        let option = || RunError::Option {
            given: "--foo".to_string(),
            options: String::new(),
        };
        let refused = || RunError::Start(Error::new("extension.taken"));
        let (linux, mac, windows) = (Platform::Linux, Platform::MacOs, Platform::Windows);
        let no_driver = "No graphics driver was found that ifPDF View can use. \
                         Install or update the driver of your graphics card.";
        let on_linux = "No graphics driver was found. Install the Vulkan driver of your graphics \
                        card, then start ifPDF View again.";
        let started = "The graphics could not be started: limits";
        let own = "the application did not start: extension.taken";
        let unread = Stderr::Unread;
        let table = [
            (graphics(false), unread, linux, false, Some(on_linux)),
            (graphics(false), unread, mac, false, Some(no_driver)),
            (graphics(false), unread, windows, false, Some(no_driver)),
            (graphics(true), unread, linux, false, Some(started)),
            (refused(), unread, windows, false, Some(own)),
            (option(), unread, windows, false, None),
            (RunError::Scene("no".to_string()), unread, mac, false, None),
            (refused(), Stderr::Terminal, linux, false, None),
            (refused(), Stderr::Pipe, linux, false, None),
            (refused(), Stderr::File, windows, false, None),
            (refused(), Stderr::File, mac, false, None),
            (refused(), Stderr::File, linux, false, Some(own)),
            (graphics(false), unread, windows, true, None),
        ];
        for (error, stderr, platform, waits, says) in table {
            let got = message(&error, stderr, platform, waits, &words);
            // The isolating marks around an argument are no part of the words.
            let got = got.map(|text| text.replace(['\u{2068}', '\u{2069}'], ""));
            assert_eq!(
                got.as_deref(),
                says,
                "{error:?}, {stderr:?}, {platform:?}, {waits}"
            );
        }
    }
}
