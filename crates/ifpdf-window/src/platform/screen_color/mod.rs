//! The profile of each display and who converts to it: asked of
//! the system on a thread of its own, told to the interface's thread, and only when something changed.
//! The window's thread never waits for the system's answer about color.
//!
//! [`VARIABLE`] gives every display one profile and the state [`Converts::Nobody`], for trials: nothing
//! of the system is asked then.

use std::fmt;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use ifpdf_view_commands::display::{Converts, DisplayColor, DisplayProfile};
use ifpdf_view_drawing::ScreenTable;

#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(any(target_os = "macos", test))]
mod macos;
#[cfg(any(target_os = "windows", test))]
mod windows;

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(target_os = "macos")]
use macos as system;
#[cfg(target_os = "windows")]
use windows as system;
#[cfg(target_os = "windows")]
pub(crate) use windows::follow;

/// A profile's file in place of the system's answers, for trials.
const VARIABLE: &str = "IFPDF_VIEW_DISPLAY_PROFILE";

/// The [`ScreenColor::display`] of an answer that holds for every display.
const EVERY: &str = "";

/// The most bytes of a profile, the engine's own bound (`ifpdf_icc::Limits`).
const MOST: usize = 64 << 20;

/// The most characters of a profile's name.
const NAME: usize = 40;

/// A display's profile.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ScreenProfile {
    pub(crate) bytes: Arc<[u8]>,
    /// The SHA-256 of `bytes`.
    pub(crate) hash: [u8; 32],
    /// Its own name, else its file's; empty where neither is known.
    pub(crate) name: String,
    /// Nobody chose or measured it: the system or the display made it.
    pub(crate) made: bool,
}

/// The bytes are told by their number.
impl fmt::Debug for ScreenProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScreenProfile")
            .field("bytes", &self.bytes.len())
            .field("name", &self.name)
            .field("made", &self.made)
            .finish_non_exhaustive()
    }
}

/// What became of the profile of a display to which nobody but View converts.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Applied {
    /// The display's colors go through this table.
    Table(Arc<ScreenTable>),
    /// The profile changes nothing anyone could see: today's colors are right there.
    AsIs,
    /// The engine takes no such profile.
    Refused,
}

impl Applied {
    /// What becomes of `profile`: some milliseconds, on the reader's thread.
    fn new(profile: &ScreenProfile) -> Applied {
        match ScreenTable::new(&profile.bytes) {
            Ok(Some(table)) => Applied::Table(Arc::new(table)),
            Ok(None) => Applied::AsIs,
            Err(error) => {
                tracing::warn!(%error, profile = profile.name, "a display's profile is not applied");
                Applied::Refused
            }
        }
    }
}

/// What the system said of a display's colors.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ScreenColor {
    /// The display as `display::key` names it, or [`EVERY`].
    pub(crate) display: String,
    pub(crate) converts: Converts,
    pub(crate) profile: Option<ScreenProfile>,
    /// The system names a profile and its file does not open here, as from a sandbox.
    unread: Option<DisplayProfile>,
    /// Why a profile that is there is not taken, for the log.
    refused: Option<&'static str>,
    /// Told where [`Converts::Nobody`] comes with a profile that was read; the reader makes it last, so
    /// that a look compares only what the system said.
    pub(crate) applied: Option<Applied>,
}

impl ScreenColor {
    /// The answer of `converts` with the profile read, if there was one to read.
    fn new(
        display: String,
        converts: Converts,
        profile: Option<Result<ScreenProfile, &'static str>>,
    ) -> ScreenColor {
        let (profile, refused) = match profile {
            Some(Ok(profile)) => (Some(profile), None),
            Some(Err(why)) => (None, Some(why)),
            None => (None, None),
        };
        ScreenColor {
            display,
            converts,
            profile,
            unread: None,
            refused,
            applied: None,
        }
    }

    /// The display `key` the reader has not told: nobody knows who converts.
    pub(crate) fn unknown(key: &str) -> ScreenColor {
        ScreenColor::new(key.to_string(), Converts::Unknown, None)
    }

    /// The table of the display's colors; none where they stay today's.
    pub(crate) fn table(&self) -> Option<&Arc<ScreenTable>> {
        match &self.applied {
            Some(Applied::Table(table)) => Some(table),
            _ => None,
        }
    }

    /// How the status line tells it; `display` is the display's own name, for a profile without one.
    pub(crate) fn told(&self, display: &str) -> DisplayColor {
        let read = self.profile.as_ref().map(|profile| DisplayProfile {
            name: profile.name.clone(),
            made: profile.made,
        });
        let mut profile = read.or_else(|| self.unread.clone());
        if let Some(profile) = &mut profile
            && profile.name.is_empty()
        {
            profile.name = display.to_string();
        }
        DisplayColor {
            converts: self.converts,
            profile,
            applied: matches!(self.applied, Some(Applied::Table(_) | Applied::AsIs)),
            among: None,
            beside: Vec::new(),
        }
    }

    /// The log's line of a display that changed: never the path of the profile's file.
    fn log(&self) {
        let profile = self.profile.as_ref();
        let hash = profile.map(|profile| {
            let start = profile.hash.first_chunk::<8>();
            start.map_or(0, |start| u64::from_be_bytes(*start))
        });
        tracing::info!(
            display = self.display,
            converts = ?self.converts,
            profile = profile.map(|profile| profile.name.as_str()),
            unread = self.unread.as_ref().map(|profile| profile.name.as_str()),
            made = profile.map(|profile| profile.made),
            bytes = profile.map(|profile| profile.bytes.len()),
            sha256 = hash.map(|hash| format!("{hash:016x}")),
            refused = self.refused,
            "a display's color"
        );
    }
}

/// The color of the display `key` among `told`; none for one the reader has not told.
pub(crate) fn of<'a>(told: &'a [ScreenColor], key: &str) -> Option<&'a ScreenColor> {
    told.iter()
        .find(|color| color.display == key || color.display == EVERY)
}

/// What the reader's thread waits for.
struct Asked {
    /// A look is asked for and has not begun.
    look: bool,
    /// The tag of the interface's language, in which a profile gives its name.
    language: String,
}

/// The reader of the displays' colors.
#[derive(Clone)]
pub(crate) struct Reader(Arc<(Mutex<Asked>, Condvar)>);

impl Reader {
    /// A reader asked for its first look.
    fn new(language: &str) -> Reader {
        let asked = Asked {
            look: true,
            language: language.to_string(),
        };
        Reader(Arc::new((Mutex::new(asked), Condvar::new())))
    }

    fn asked(&self) -> MutexGuard<'_, Asked> {
        self.0.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks for a look; however many are asked during one, one more follows it.
    pub(crate) fn look(&self) {
        self.asked().look = true;
        self.0.1.notify_one();
    }

    /// The language of the interface: another one asks for a look, for the names.
    pub(crate) fn speak(&self, language: &str) {
        let mut asked = self.asked();
        if asked.language != language {
            asked.language = language.to_string();
            asked.look = true;
            self.0.1.notify_one();
        }
    }

    /// Waits until a look is asked for and takes it: its language.
    fn next(&self) -> String {
        let asked = self.asked();
        let mut asked = (self.0.1)
            .wait_while(asked, |asked| !asked.look)
            .unwrap_or_else(PoisonError::into_inner);
        asked.look = false;
        asked.language.clone()
    }

    /// The thread of the reader: at each look `ask` answers for all displays, and `tell` gets the
    /// answer where it is not the last one.
    fn run(
        &self,
        mut ask: impl FnMut(&str) -> Vec<ScreenColor>,
        tell: impl Fn(Vec<ScreenColor>),
    ) -> ! {
        let mut last: Option<Vec<ScreenColor>> = None;
        let mut made: Vec<([u8; 32], Applied)> = Vec::new();
        loop {
            let now = ask(&self.next());
            if last.as_ref() == Some(&now) {
                continue;
            }
            let before = last.unwrap_or_default();
            for color in now.iter().filter(|color| !before.contains(color)) {
                color.log();
            }
            tell(with_applied(now.clone(), &mut made));
            last = Some(now);
        }
    }
}

/// `colors` with what becomes of each profile View is to apply. `made`, by the profiles' hashes, holds
/// that of the last time and then of this one: a profile's table is made once.
fn with_applied(
    mut colors: Vec<ScreenColor>,
    made: &mut Vec<([u8; 32], Applied)>,
) -> Vec<ScreenColor> {
    let mut now: Vec<([u8; 32], Applied)> = Vec::new();
    for color in &mut colors {
        let Some(profile) = &color.profile else {
            continue;
        };
        if color.converts != Converts::Nobody {
            continue;
        }
        let of = |made: &[([u8; 32], Applied)]| {
            let found = made.iter().find(|(hash, _)| *hash == profile.hash);
            found.map(|(_, applied)| applied.clone())
        };
        let applied = of(&now).unwrap_or_else(|| {
            let applied = of(made).unwrap_or_else(|| Applied::new(profile));
            now.push((profile.hash, applied.clone()));
            applied
        });
        color.applied = Some(applied);
    }
    *made = now;
    colors
}

/// What answers a look, in a language, on the reader's thread.
type Ask = dyn FnMut(&str) -> Vec<ScreenColor> + Send;

/// Starts the reader, from the interface's thread: `tell` gets all displays, on the reader's thread, and
/// only when something differs from the last time. `language` is the interface's ([`Reader::speak`]).
pub(crate) fn start(language: &str, tell: impl Fn(Vec<ScreenColor>) + Send + 'static) -> Reader {
    let reader = Reader::new(language);
    let ask: Box<Ask> = match std::env::var_os(VARIABLE) {
        Some(path) => {
            let path = PathBuf::from(path);
            Box::new(move |language| vec![from_file(&path, language)])
        }
        None => Box::new(system::watch(&reader)),
    };
    let own = reader.clone();
    let spawned = std::thread::Builder::new()
        .name("display color".to_string())
        .spawn(move || own.run(ask, tell));
    if let Err(error) = spawned {
        tracing::info!(%error, "no thread for the displays' colors");
    }
    reader
}

/// The answer of [`VARIABLE`]: every display has the profile of the file `path`, and nobody converts.
fn from_file(path: &Path, language: &str) -> ScreenColor {
    let name = path.file_stem().map(|stem| stem.to_string_lossy());
    let read = file(path).and_then(|bytes| profile(bytes, language, name.as_deref(), false));
    ScreenColor::new(EVERY.to_string(), Converts::Nobody, Some(read))
}

/// The bytes of a profile's file, or why there are none.
fn file(path: &Path) -> Result<Vec<u8>, &'static str> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(MOST as u64 + 1).read_to_end(&mut bytes))
        .map_err(|_| "its file cannot be read")?;
    Ok(bytes)
}

/// The profile of `bytes`, or why it is not taken: the rules by which the profile of an output intent is
/// read (`intent_profile.rs` of the Document crate), for a display. `file` is the name of its file,
/// for a profile without a name of its own.
fn profile(
    bytes: Vec<u8>,
    language: &str,
    file: Option<&str>,
    made: bool,
) -> Result<ScreenProfile, &'static str> {
    use sha2::Digest as _;
    if bytes.len() > MOST {
        return Err("larger than 64 MiB");
    }
    let header = bytes.first_chunk::<128>().ok_or("no whole header")?;
    // ICC.1:2022, 7.2.2: the field is the exact size of the profile.
    if number(header, 0) != Some(bytes.len()) {
        return Err("its size field is wrong");
    }
    if header[12..16] != *b"mntr" {
        return Err("not a display's");
    }
    if header[16..20] != *b"RGB " {
        return Err("not RGB");
    }
    let name = description(&bytes, language)
        .or_else(|| file.and_then(clean))
        .unwrap_or_default();
    Ok(ScreenProfile {
        hash: sha2::Sha256::digest(&bytes).into(),
        bytes: Arc::from(bytes),
        name,
        made,
    })
}

/// The big-endian 32-bit number at `at`.
fn number(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = bytes.get(at..)?.first_chunk::<4>()?;
    usize::try_from(u32::from_be_bytes(*bytes)).ok()
}

/// The profile's own name: its tag `dscm`, which macOS writes beside a `desc` that says "Display" of
/// every display (`cmProfileDescriptionMLTag`, `ColorSyncDeprecated.h` of the macOS SDK), else `desc`.
fn description(bytes: &[u8], language: &str) -> Option<String> {
    [b"dscm", b"desc"]
        .into_iter()
        .find_map(|tag| name_in(bytes, tag, language))
}

/// The name in the tag `wanted`, of the form of `desc` (ICC.1:2022, 9.2.41): by `textDescriptionType` in version 2
/// (ICC.1:2001-04, Table 68), by `multiLocalizedUnicodeType` in version 4 (ICC.1:2022, 10.15), and
/// there in `language`, else in English, else the first.
fn name_in(bytes: &[u8], wanted: &[u8; 4], language: &str) -> Option<String> {
    // 128 bytes of the header, the number of tags, then 12 bytes for each (ICC.1:2022, 7.3).
    let tag = (0..number(bytes, 128)?)
        .map_while(|n| bytes.get(132 + 12 * n..)?.first_chunk::<12>())
        .find(|tag| tag.starts_with(wanted))?;
    let part = |of: &[u8], at: usize, size: usize| -> Option<Vec<u8>> {
        Some(of.get(at..at.checked_add(size)?)?.to_vec())
    };
    let data = part(bytes, number(tag, 4)?, number(tag, 8)?)?;
    if data.starts_with(b"desc") {
        let text = part(&data, 12, number(&data, 8)?)?;
        let text = text.split(|byte| *byte == 0).next()?;
        return clean(&String::from_utf8_lossy(text));
    }
    if !data.starts_with(b"mluc") {
        return None;
    }
    // Each record: the language and the country, two letters each, the length and the place of the text.
    let step = number(&data, 12)?.max(12);
    let records: Vec<_> = (0..number(&data, 8)?)
        .map_while(|n| {
            let at = n.checked_mul(step)?.checked_add(16)?;
            data.get(at..)?.first_chunk::<12>()
        })
        .collect();
    let speaks = |tag: &str| {
        let tag = tag.as_bytes().get(..2);
        records.iter().find(|record| tag == Some(&record[..2]))
    };
    let record = speaks(language)
        .or_else(|| speaks("en"))
        .or(records.first())?;
    let text = part(&data, number(*record, 8)?, number(*record, 4)?)?;
    let units = (text.as_chunks().0.iter()).map(|unit| u16::from_be_bytes(*unit));
    let text: String = char::decode_utf16(units)
        .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect();
    clean(&text)
}

/// `name` as it is shown: no control characters, at most [`NAME`] characters, the last an ellipsis
/// where it is cut; none if nothing is left.
fn clean(name: &str) -> Option<String> {
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let name = name.trim();
    if name.chars().count() > NAME {
        let start: String = name.chars().take(NAME - 1).collect();
        return Some(format!("{}…", start.trim_end()));
    }
    (!name.is_empty()).then(|| name.to_string())
}

#[cfg(test)]
mod tests;
