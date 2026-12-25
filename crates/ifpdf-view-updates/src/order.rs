//! Which of two builds is the newer one, and what a copy of View remembers of its checks.
//!
//!
//! [`FILE`] in the program's state folder keeps, for each channel, the highest build ever seen
//! under a valid signature and the last check. One for each channel, because all builds of a
//! program share the folder: a person who leaves the testers' builds for the public ones must
//! not be refused for ever. Every running copy reads the file again before each write and writes
//! the higher build and the later check, under a short exclusive lock of its own, so two copies
//! lose nothing.
//!
//! A source may offer several rows of builds on one channel ([`crate::Newest::row`]). The highest
//! build is then kept for each row, in an entry of its own beside the channel's; the last check
//! stays one for the channel.
//!
//! Beside the channels it notes that the program was started, whatever the channel
//! ([`started`]): the question about the daily check waits for the second start; and that the
//! system's question about its updates was answered ([`is_answered`]).
//!
//! A check that lies ahead of the clock was written while the clock was wrong. It counts as no
//! check: else none would come by itself until that time.

use std::cmp::Ordering;
use std::fmt;
use std::fs::File;
use std::io;
use std::path::Path;

use semver::Version;
use serde_json::{Map, Value, json};

use crate::{Error, signed::Signed};

/// The file's name in the state folder.
pub const FILE: &str = "updates.json";
/// The file whose lock guards its read, change and write, beside it: never the download's.
const LOCK: &str = "updates.json.lock";
/// Stands between the channel and the row in the name of a row's entry: `testers/early`. No
/// channel can have that name, for a channel's has small letters, digits and hyphens alone
/// ([`crate::built::built`]). The entry stands beside the channel's and not in it: an earlier
/// version of the program, which shares the file, writes its channel's entry anew with the two
/// fields it knows and keeps every other entry as it is.
const ROW: char = '/';

/// A build's place in the order: its version by the precedence of Semantic Versioning (item 11,
/// https://semver.org/#spec-item-11), then its number, the count of commits.
#[derive(Clone, Debug)]
pub struct Build {
    version: Version,
    number: u32,
}

impl Build {
    /// None when `version` is no version of Semantic Versioning.
    pub fn new(version: &str, number: u32) -> Option<Build> {
        Some(Build {
            version: Version::parse(version).ok()?,
            number,
        })
    }

    pub fn version(&self) -> String {
        self.version.to_string()
    }

    pub fn number(&self) -> u32 {
        self.number
    }
}

impl Ord for Build {
    fn cmp(&self, other: &Build) -> Ordering {
        self.version
            .cmp_precedence(&other.version)
            .then(self.number.cmp(&other.number))
    }
}

impl PartialOrd for Build {
    fn partial_cmp(&self, other: &Build) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Build {
    fn eq(&self, other: &Build) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Build {}

impl fmt::Display for Build {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (build {})", self.version, self.number)
    }
}

/// What an offered build is to the running one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Above the running one: offered.
    Newer,
    /// The running one itself.
    Same,
    /// Below the running one: "up to date" for the person.
    Lower,
}

/// What `offered` is to the program `running`; refused when it is below the highest build `seen`
/// in its row of its channel: somebody serves an old signed text again.
pub fn standing(running: &Build, seen: Option<&Build>, offered: &Build) -> Result<Standing, Error> {
    if let Some(seen) = seen.filter(|seen| offered < seen) {
        return Err(Error::Older {
            seen: seen.clone(),
            offered: offered.clone(),
        });
    }
    Ok(match offered.cmp(running) {
        Ordering::Greater => Standing::Newer,
        Ordering::Equal => Standing::Same,
        Ordering::Less => {
            tracing::info!(%running, %offered, "the build offered is below the running one");
            Standing::Lower
        }
    })
}

/// A check that ended: when, in seconds since 1970, and how.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastCheck {
    pub at: u64,
    pub outcome: Outcome,
}

/// How a check ended: a kind, not a text, so it reads in the language of the day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing above the running build.
    Current,
    Available(Build),
    /// A build that needs a newer system: the least version of it.
    Needs(Build, String),
    /// No update for this kind of copy.
    Unfit,
    /// The source wants something of the person first.
    Person,
    /// It failed, by [`Error::code`].
    Failed(String),
}

/// What is kept of one channel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// The highest build ever seen under a valid signature, of a source without rows.
    pub seen: Option<Build>,
    pub last: Option<LastCheck>,
}

/// What [`FILE`] of the state folder `folder` keeps of `channel` at the time `now`, in seconds
/// since 1970. A file, or a part of it, that
/// cannot be read counts as empty, with a line in the log.
pub fn kept(folder: &Path, channel: &str, now: u64) -> Kept {
    match read(folder) {
        Ok(stored) => entry(&stored.channels, channel, now),
        Err(error) => {
            tracing::warn!(%error, "what the checks for updates keep is not read");
            Kept::default()
        }
    }
}

/// The highest build ever seen on `channel`, in any of its rows and without one. A file that
/// cannot be read counts as empty, with a line in the log.
pub fn highest(folder: &Path, channel: &str) -> Option<Build> {
    let stored = read(folder).unwrap_or_else(|error| {
        tracing::warn!(%error, "the builds seen are not read");
        Stored::default()
    });
    let ours = |name: &str| {
        let rest = name.strip_prefix(channel);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(ROW))
    };
    (stored.channels.iter())
        .filter(|(name, _)| ours(name))
        .filter_map(|(_, entry)| build_of(entry.get("seen")?))
        .max()
}

/// Whether a start of the program is noted in `folder`; notes this one when none is. A file that
/// cannot be read or written counts as a first start, with a line in the log.
pub fn started(folder: &Path) -> bool {
    let noted = lock(folder).and_then(|_lock| {
        let mut stored = read(folder)?;
        let before = std::mem::replace(&mut stored.started, true);
        if !before {
            write(folder, stored)?;
        }
        Ok(before)
    });
    noted.unwrap_or_else(|error| {
        tracing::warn!(%error, "the start is not noted: it counts as the first");
        false
    })
}

/// Whether the system's question, whether the program may update itself, was answered once.
pub fn is_answered(folder: &Path) -> bool {
    read(folder).is_ok_and(|stored| stored.answered)
}

/// Notes in `folder` that it was. A failure is a line in the log: the program says once more that
/// the question may come.
pub fn answered(folder: &Path) {
    let noted = lock(folder).and_then(|_lock| {
        let mut stored = read(folder)?;
        if !std::mem::replace(&mut stored.answered, true) {
            write(folder, stored)?;
        }
        Ok(())
    });
    if let Err(error) = noted {
        tracing::warn!(%error, "the answer to the system's question is not noted");
    }
}

/// Keeps `text`'s build as seen in `row` of its channel, when it is the highest there, and gives
/// the highest after it. Only a [`Signed`] text can raise the mark: whoever could raise it without
/// a signature would shut the program off from its updates.
pub fn see(folder: &Path, text: &Signed, row: Option<&str>, now: u64) -> Option<Build> {
    let entry = match row {
        Some(row) => format!("{}{ROW}{row}", text.channel),
        None => text.channel.clone(),
    };
    merge(folder, &entry, Some(text.build()), None, now).seen
}

/// Keeps `check` as the channel's last one, when no later one is kept, and gives what is kept
/// after it.
pub fn checked(folder: &Path, channel: &str, check: &LastCheck, now: u64) -> Kept {
    merge(folder, channel, None, Some(check), now)
}

/// The file's entry `name` with the higher build and the later check, written by a temporary file
/// and a rename, all under the lock. A failure is a line in the log: the result still counts what
/// was read and what is new. A file that is there and cannot be read now is not written over, for
/// a passing error must not lose the mark.
fn merge(
    folder: &Path,
    name: &str,
    seen: Option<&Build>,
    last: Option<&LastCheck>,
    now: u64,
) -> Kept {
    let lock = lock(folder);
    let read = read(folder);
    let mut kept = match &read {
        Ok(stored) => entry(&stored.channels, name, now),
        Err(_) => Kept::default(),
    };
    if let Some(seen) = seen.filter(|new| kept.seen.as_ref().is_none_or(|old| old < *new)) {
        kept.seen = Some(seen.clone());
    }
    if let Some(last) = last.filter(|new| kept.last.as_ref().is_none_or(|old| old.at <= new.at)) {
        kept.last = Some(last.clone());
    }
    let written = lock.and_then(|_lock| {
        let mut stored = read?;
        (stored.channels).insert(name.to_string(), to_json(&kept));
        write(folder, stored)
    });
    if let Err(error) = written {
        tracing::warn!(%error, "what the checks for updates keep is not written");
    }
    kept
}

/// What the file holds.
#[derive(Default)]
struct Stored {
    /// The program was started.
    started: bool,
    /// The system's question about the updates was answered.
    answered: bool,
    /// An entry of each channel, and of each row of one ([`ROW`]).
    channels: Map<String, Value>,
}

/// The lock of the file in `folder`, held until it is dropped.
fn lock(folder: &Path) -> io::Result<File> {
    std::fs::create_dir_all(folder)?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(folder.join(LOCK))?;
    lock.lock()?;
    Ok(lock)
}

/// The file; empty without one or in one of another form.
fn read(folder: &Path) -> io::Result<Stored> {
    let text = match std::fs::read(folder.join(FILE)) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Stored::default()),
        Err(error) => return Err(error),
    };
    let stored = serde_json::from_slice::<Value>(&text)
        .ok()
        .and_then(|mut value| {
            let [started, answered] =
                ["started", "answered"].map(|name| value.get(name) == Some(&Value::Bool(true)));
            match value.get_mut("channels")?.take() {
                Value::Object(channels) => Some(Stored {
                    started,
                    answered,
                    channels,
                }),
                _ => None,
            }
        });
    Ok(stored.unwrap_or_else(|| {
        tracing::warn!("what the checks for updates keep is not of the form; begun anew");
        Stored::default()
    }))
}

/// Writes the file anew by a temporary one and a rename; the caller holds the lock.
fn write(folder: &Path, stored: Stored) -> io::Result<()> {
    let Stored {
        started,
        answered,
        channels,
    } = stored;
    let text = json!({
        "version": 1, "started": started, "answered": answered, "channels": channels,
    });
    let text = text.to_string();
    let temporary = folder.join(format!("{FILE}.{}.tmp", std::process::id()));
    std::fs::write(&temporary, text)?;
    std::fs::rename(&temporary, folder.join(FILE))
}

/// One entry: the build and the check apart, so that a check of a kind this version does not
/// know loses nothing of the build.
fn entry(channels: &Map<String, Value>, name: &str, now: u64) -> Kept {
    let Some(value) = channels.get(name) else {
        return Kept::default();
    };
    Kept {
        seen: value.get("seen").and_then(build_of),
        last: value
            .get("last")
            .and_then(check_of)
            .filter(|last| last.at <= now),
    }
}

fn build_of(value: &Value) -> Option<Build> {
    let number = value.get("number")?.as_u64()?;
    Build::new(value.get("version")?.as_str()?, number.try_into().ok()?)
}

fn check_of(value: &Value) -> Option<LastCheck> {
    let text = |name: &str| Some(value.get(name)?.as_str()?.to_string());
    Some(LastCheck {
        at: value.get("at")?.as_u64()?,
        outcome: match value.get("outcome")?.as_str()? {
            "current" => Outcome::Current,
            "available" => Outcome::Available(build_of(value)?),
            "needs" => Outcome::Needs(build_of(value)?, text("needs")?),
            "unfit" => Outcome::Unfit,
            "person" => Outcome::Person,
            "failed" => Outcome::Failed(text("code")?),
            _ => return None,
        },
    })
}

fn to_json(kept: &Kept) -> Value {
    json!({
        "seen": kept.seen.as_ref().map(|build| Value::Object(of_build(build))),
        "last": kept.last.as_ref().map(of_check),
    })
}

fn of_build(build: &Build) -> Map<String, Value> {
    Map::from_iter([
        ("version".to_string(), json!(build.version())),
        ("number".to_string(), json!(build.number())),
    ])
}

fn of_check(check: &LastCheck) -> Value {
    let (name, mut value) = match &check.outcome {
        Outcome::Current => ("current", Map::new()),
        Outcome::Available(new) => ("available", of_build(new)),
        Outcome::Needs(new, system) => {
            let mut value = of_build(new);
            value.insert("needs".to_string(), json!(system));
            ("needs", value)
        }
        Outcome::Unfit => ("unfit", Map::new()),
        Outcome::Person => ("person", Map::new()),
        Outcome::Failed(code) => (
            "failed",
            Map::from_iter([("code".to_string(), json!(code))]),
        ),
    };
    value.insert("at".to_string(), json!(check.at));
    value.insert("outcome".to_string(), json!(name));
    Value::Object(value)
}
