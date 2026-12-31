//! The updates of a program made of View: where a
//! build's updates come from ([`Source`]), the signed text that describes the newest build
//! ([`signed`]), which of two builds is the newer one ([`order`]), the download of its package
//! ([`fetch`]), its installation in the place of the running program ([`replace`]) and one ready
//! source, a folder of files over HTTPS ([`https`]).
//!
//! It depends on no engine crate and on one crate of View, the client of the network
//! (`ifpdf-view-net`), whose types only [`https`] touches, and has no user interface: what a person reads is told by the crates above, by [`Error::code`].
//!
//! Rules of the workspace, G4: no `unsafe`; outside tests no
//! `unwrap`, `expect`, `panic!` or indexing that can panic.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

pub mod built;
pub mod fetch;
pub mod https;
pub mod order;
pub mod replace;
pub mod running;
pub mod signed;

use https::Blocked;

pub use fetch::Download;
pub use https::Https;
pub use order::{Build, Kept, LastCheck, Outcome, Standing};
pub use signed::{Description, News, Package, Program, Signed};

/// The public halves of the keys View's own builds trust; a signature by any of them passes.
/// Empty: no key is made yet. The keys are made outside the repository, by the owner alone, and
/// only their public halves go here. With no key a program looks for no updates.
pub const KEYS: &[[u8; 32]] = &[];

/// Where a build's updates come from. Every method may block: View calls it on threads of its
/// own (its jobs), never on the window's. The contract has no call into View.
pub trait Source: Send + Sync {
    /// 1. The newest build for `asked.system`: the signed text whole ([`signed`]) with the row it
    ///    is of, or none.
    fn newest(&self, asked: &Asked<'_>, stop: &Stop) -> Result<Option<Newest>, SourceError>;

    /// 2. The bytes of the file `of` describes, from byte `from` on, handed to `take` in order,
    ///    piece by piece. A source that cannot begin at `from` answers
    ///    [`SourceError::FromStart`]. An error of `take` ends the file and is returned as it is.
    fn file(
        &self,
        asked: &Asked<'_>,
        of: &Description,
        from: u64,
        stop: &Stop,
        take: &mut Take<'_>,
    ) -> Result<(), SourceError>;

    /// 3. A line the person reads before the installation; none by default. While there is one,
    ///    nothing is downloaded or installed by itself.
    fn before(
        &self,
        _asked: &Asked<'_>,
        _of: &Description,
        _stop: &Stop,
    ) -> Result<Option<String>, SourceError> {
        Ok(None)
    }

    /// 4. One sentence of the question about checking by itself: what a request to this source
    ///    tells about the person and the files, in `asked.language`. From the program's own
    ///    texts, at once: the one method View calls without a job. No default: View can vouch
    ///    for no source but its own.
    fn sends(&self, asked: &Asked<'_>) -> String;

    /// Where it looks, for the line `updates:` of the program's `--version`, by which a script
    /// that packs the program sees that it looks where it should; none: the line names the
    /// channel alone. Never what a person reads.
    fn address(&self) -> Option<&str> {
        None
    }
}

/// What a [`Source`] gives of its newest build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Newest {
    /// The signed text whole ([`signed`]).
    pub text: Vec<u8>,
    /// The row the build is of. A source may offer several rows of builds on one channel, the
    /// person choosing between them; the highest build seen is kept for each apart ([`order`]),
    /// so a change of the row is not taken for an old text served again. None: the one mark of
    /// the channel, for a source without rows.
    ///
    /// A source names a row by a word of its own code, never by what a server sent: whoever
    /// could name a new row would get past the mark of the old one.
    ///
    /// Rows may share builds and their texts, so the signed text names no row: the row is the
    /// source's word alone. Whoever serves the answers without the key can therefore give one row
    /// the text of another, or an old one this row's mark does not know yet. The person is then
    /// offered a build of ours above the running one, never one below it; a build too high for the
    /// row raises its mark, and the row's own builds are refused until they are above it.
    pub row: Option<&'static str>,
}

impl From<Vec<u8>> for Newest {
    /// Of a source without rows.
    fn from(text: Vec<u8>) -> Newest {
        Newest { text, row: None }
    }
}

/// What takes a file's bytes from a [`Source`]. It refuses every byte after the stop.
pub type Take<'a> = dyn FnMut(&[u8]) -> Result<(), SourceError> + 'a;

/// What a source is told: the running program, and nothing about the person, the files or the
/// machine.
#[derive(Clone, Copy, Debug)]
pub struct Asked<'a> {
    /// The program's id; the signed text must name the same.
    pub product: &'a str,
    /// The row of builds the program moves with; the signed text must name the same.
    pub channel: &'a str,
    pub system: System,
    pub version: &'a str,
    pub number: u32,
    /// The language of what the source says to the person.
    pub language: &'a str,
}

/// The package this copy came in, as View finds it at the run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum System {
    MacosUniversal,
    WindowsX64,
    LinuxX64Flatpak,
    /// The folder of the plain archive, by its marker file.
    LinuxX64Archive,
}

impl System {
    /// Every system there is a package for.
    pub const ALL: [System; 4] = [
        System::MacosUniversal,
        System::WindowsX64,
        System::LinuxX64Flatpak,
        System::LinuxX64Archive,
    ];

    /// Its name in the signed text and in the address of the ready source.
    pub fn name(self) -> &'static str {
        match self {
            System::MacosUniversal => "macos-universal",
            System::WindowsX64 => "windows-x64",
            System::LinuxX64Flatpak => "linux-x64-flatpak",
            System::LinuxX64Archive => "linux-x64-archive",
        }
    }

    /// The system of that name.
    pub fn named(name: &str) -> Option<System> {
        System::ALL.into_iter().find(|system| system.name() == name)
    }
}

/// Why a source gave nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SourceError {
    /// No answer, or a break: tried again by View.
    Network(String),
    /// An answer of no use; the text goes to the log.
    Answer(String),
    /// The source is there and cannot answer now: a download is tried again, as after a break.
    Unavailable(String),
    /// Something on the way refused, and will again until a person does something; but
    /// [`Blocked::ProxyLater`] passes by itself, and a download is tried again.
    Blocked(Blocked),
    /// The source wants something of the person first: its own words in `asked.language`, shown
    /// as they stand, and the id of the command whose button stands beside them, if it has one.
    Person {
        text: String,
        command: Option<String>,
    },
    /// The file cannot be given from the byte asked.
    FromStart,
    Stopped,
}

/// Why a check or a download ended without its result. The text a person reads comes from
/// [`Error::code`]; what the variants hold goes to the log.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// No answer, or a break.
    Network(String),
    /// An answer of no use: not the form, or another product, channel or system.
    Answer(String),
    /// The source is there and cannot answer now ([`SourceError::Unavailable`]).
    Unavailable(String),
    /// Something on the way refused ([`SourceError::Blocked`]).
    Blocked(Blocked),
    /// No key of the program signed the text.
    Signature,
    /// An older build than one already seen under a valid signature.
    Older {
        seen: Build,
        offered: Build,
    },
    /// Described in a newer form than this program reads.
    Format(u64),
    /// The package came wrong twice.
    Checksum,
    /// The disk is full; the bytes the package needs.
    Space(u64),
    /// The updates folder cannot be made, read or written.
    Folder(String),
    /// Another copy of the program downloads.
    Busy,
    /// The source's words to the person ([`SourceError::Person`]).
    Person {
        text: String,
        command: Option<String>,
    },
    Stopped,
    /// The package holds another program than the signed one, or one that does not start here.
    Package(String),
    /// The system refused the exchange, in its own words.
    Exchange(String),
    /// Windows: the setup ended, and the program that stands is not the signed one.
    Installed,
    /// The new version ended, or gave no mark.
    Start(String),
    /// Windows refused the start of the new version, in its own words.
    Refused(String),
    /// A copy of the program still runs.
    StillOpen,
    /// The helper died, or the program while it staged the new version.
    Interrupted,
}

impl Error {
    /// The code of its text; none for what is no failure: the source's words and a stop.
    pub fn code(&self) -> Option<&'static str> {
        match self {
            Error::Network(_) => Some("update.network"),
            Error::Answer(_) | Error::Unavailable(_) => Some("update.answer"),
            Error::Blocked(Blocked::ProxyPassword) => Some("update.proxy-password"),
            Error::Blocked(Blocked::Proxy) => Some("update.proxy"),
            Error::Blocked(Blocked::ProxyLater) => Some("update.proxy-later"),
            Error::Blocked(Blocked::Certificate) => Some("update.certificate"),
            Error::Signature => Some("update.signature"),
            Error::Older { .. } => Some("update.older"),
            Error::Format(_) => Some("update.format"),
            Error::Checksum => Some("update.checksum"),
            Error::Space(_) => Some("update.space"),
            Error::Folder(_) => Some("update.folder"),
            Error::Busy => Some("update.busy"),
            Error::Package(_) => Some("update.package"),
            Error::Exchange(_) => Some("update.exchange"),
            Error::Installed => Some("update.installed"),
            Error::Start(_) => Some("update.start"),
            Error::Refused(_) => Some("update.refused"),
            Error::StillOpen => Some("update.still-open"),
            Error::Interrupted => Some("update.interrupted"),
            Error::Person { .. } | Error::Stopped => None,
        }
    }
}

impl From<SourceError> for Error {
    fn from(error: SourceError) -> Error {
        match error {
            SourceError::Network(text) => Error::Network(text),
            SourceError::Answer(text) => Error::Answer(text),
            SourceError::Unavailable(text) => Error::Unavailable(text),
            SourceError::Blocked(blocked) => Error::Blocked(blocked),
            SourceError::Person { text, command } => Error::Person { text, command },
            SourceError::FromStart => {
                Error::Answer("the source gives the file from no byte".to_string())
            }
            SourceError::Stopped => Error::Stopped,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Network(text) => write!(f, "no answer: {text}"),
            Error::Answer(text) => write!(f, "an answer of no use: {text}"),
            Error::Unavailable(text) => write!(f, "no answer now: {text}"),
            Error::Blocked(blocked) => write!(f, "refused on the way: {blocked:?}"),
            Error::Signature => f.write_str("no trusted key signed the text"),
            Error::Older { seen, offered } => {
                write!(f, "{offered} is offered, {seen} was seen before")
            }
            Error::Format(format) => write!(f, "the text has the form {format}"),
            Error::Checksum => f.write_str("the package came wrong twice"),
            Error::Space(size) => write!(f, "the disk is full, the package has {size} bytes"),
            Error::Folder(text) => write!(f, "the updates folder: {text}"),
            Error::Busy => f.write_str("another copy downloads"),
            Error::Person { .. } => f.write_str("the source needs something of the person first"),
            Error::Stopped => f.write_str("stopped"),
            Error::Package(text) => write!(f, "the package holds another program: {text}"),
            Error::Exchange(text) => write!(f, "the program is not replaced: {text}"),
            Error::Installed => f.write_str("the setup ended without the new version in place"),
            Error::Start(text) => write!(f, "the new version did not start: {text}"),
            Error::Refused(text) => write!(f, "the start of the new version is refused: {text}"),
            Error::StillOpen => f.write_str("a copy of the program still runs"),
            Error::Interrupted => f.write_str("the installation was interrupted"),
        }
    }
}

impl std::error::Error for Error {}

type Hook = Box<dyn FnOnce() + Send>;

/// The stop of one call of a [`Source`]; clones share it.
#[derive(Clone, Default)]
pub struct Stop(Arc<Mutex<StopState>>);

#[derive(Default)]
struct StopState {
    stopped: bool,
    hooks: Vec<Hook>,
}

impl Stop {
    pub fn new() -> Stop {
        Stop::default()
    }

    /// Registers what breaks a call that is blocked; called at once when already stopped.
    pub fn on_stop(&self, hook: impl FnOnce() + Send + 'static) {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if state.stopped {
            drop(state);
            hook();
        } else {
            state.hooks.push(Box::new(hook));
        }
    }

    /// Stops the call: sets the flag, then calls the hooks.
    pub fn stop(&self) {
        let hooks = {
            let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            state.stopped = true;
            std::mem::take(&mut state.hooks)
        };
        for hook in hooks {
            hook();
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .stopped
    }
}

impl fmt::Debug for Stop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Stop").field(&self.is_stopped()).finish()
    }
}

/// `bytes` as lowercase hex digits.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The `N` bytes that `text` writes as exactly `2 N` lowercase hex digits.
pub fn from_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    };
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    if pairs.len() != N || !rest.is_empty() {
        return None;
    }
    let mut out = [0; N];
    for (to, [high, low]) in out.iter_mut().zip(pairs) {
        *to = digit(*high)? << 4 | digit(*low)?;
    }
    Some(out)
}
