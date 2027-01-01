//! The files beside a file opened from a disk: which names
//! are plain, the list of a folder by endings, and the look at one file and the reading of it by one
//! handle each. What a format may ask of them, and by which call, is the session's to say.
//!
//! Every link is refused, one that stays in the folder too: what it leads to is listed by its own
//! name. What is checked is what is open, never a path looked at before. No handle outlives a call,
//! and a call never changes a file (principle 3).
//!
//! Every call may stand for as long as the system does not answer: a question to the person, a server
//! that is down. It is made on a thread the caller can leave behind.

use std::cmp::Ordering;
use std::fs::{File, Metadata};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::disk::tag_of;
use crate::{Stop, VersionTag};

/// The most names a list has, the opened file's among them.
pub const NAMES_MOST: usize = 1024;
/// The most bytes that come through one handle.
pub const PIECE_MOST: u32 = 16 << 20;
/// How much is read between two looks at the stop.
const STEP: usize = 1 << 20;
/// The longest plain name, in bytes.
const NAME_MOST: usize = 255;
/// How long a file is let go between two readings of it, as the opened one is
/// ([`crate::watch`]): another program puts its file there meanwhile.
#[cfg(windows)]
const LET_GO: std::time::Duration = std::time::Duration::from_millis(2);

/// Whether `name` is the bare name of a file on every system: no path, no stream and no device of
/// Windows (<https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file>), nothing that
/// disturbs the text around it. The same everywhere, so that an extension behaves alike everywhere.
pub fn plain_name(name: &str) -> bool {
    let wrong = |c: char| {
        c.is_control()
            || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            || matches!(c, '\u{200E}' | '\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
    };
    let ends = name.trim() == name && !name.ends_with('.');
    (1..=NAME_MOST).contains(&name.len()) && ends && !name.chars().any(wrong) && !device(name)
}

/// Whether Windows takes `name` for a device, whatever its ending.
fn device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let stem = stem.to_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return true;
    }
    let number = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    let mut rest = number.unwrap_or_default().chars();
    matches!(
        (rest.next(), rest.next()),
        (Some('1'..='9' | '¹' | '²' | '³'), None)
    )
}

/// Whether `folder` is one of the document portal, which holds the files handed over and no other:
/// what else lies beside them nobody can tell there.
pub fn portal(folder: &Path) -> bool {
    let mut parts = folder.components().skip(1).map(|part| part.as_os_str());
    let mut next = || {
        parts
            .next()
            .and_then(|part| part.to_str())
            .unwrap_or_default()
    };
    match (next(), next(), next(), next()) {
        ("run", "flatpak", "doc", _) => true,
        ("run", "user", user, "doc") => user.chars().all(|c| c.is_ascii_digit()),
        _ => false,
    }
}

/// The files of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    /// Their names as the system writes them, in order, the opened one among them.
    pub names: Vec<String>,
    /// The place of the opened one.
    pub opened: usize,
    /// There are more than are listed.
    pub more: bool,
}

/// The plain files of the folder of `opened` whose extension is one of `extensions`, in any case, and
/// the opened one, whatever it is: once, at its place by name. Of more than `most` those nearest to
/// it. Left out are names that begin with a dot, links, folders, and names that are no Unicode.
pub fn list(opened: &Path, extensions: &[String], most: usize) -> io::Result<Listed> {
    let folder = opened.parent().unwrap_or(Path::new("."));
    let own = opened.file_name().unwrap_or_default();
    let mut names = Vec::new();
    let mut told = own.to_string_lossy().into_owned();
    let mut exact = false;
    let mut alike = None;
    let number = number_of(opened);
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        exact |= name == own;
        let Some(name) = name.to_str() else {
            continue;
        };
        if alike.is_none() && same(&entry, name, &told, number) {
            alike = Some(name.to_string());
        }
        let named = Path::new(name).extension().is_some_and(|ending| {
            (extensions.iter()).any(|extension| ending.eq_ignore_ascii_case(extension))
        });
        if named && !name.starts_with('.') && entry.file_type().is_ok_and(|kind| kind.is_file()) {
            names.push(name.to_string());
        }
    }
    if let Some(alike) = alike.filter(|_| !exact) {
        told = alike;
    }
    names.retain(|name| *name != told);
    names.sort_by(|one, other| in_order(one, other));
    let place = names.partition_point(|name| in_order(name, &told).is_lt());
    let others = most.saturating_sub(1);
    let after = (names.len() - place).min(others - place.min(others / 2));
    let before = place.min(others - after);
    let more = names.len() > before + after;
    names.insert(place, told);
    names.truncate(place + 1 + after);
    names.drain(..place - before);
    Ok(Listed {
        names,
        opened: before,
        more,
    })
}

/// By the letters' lower case first, so that `Job_C.tif` stands by `job_M.tif`.
pub fn in_order(one: &str, other: &str) -> Ordering {
    (one.to_lowercase().cmp(&other.to_lowercase())).then_with(|| one.cmp(other))
}

/// The number of the file a listing of its folder tells; none where the system tells none there.
#[cfg(unix)]
fn number_of(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(path).ok().map(|meta| meta.ino())
}

#[cfg(not(unix))]
fn number_of(_: &Path) -> Option<u64> {
    None
}

/// Whether `entry` is the opened file by another writing of its name: the disks of macOS find a file
/// by any normalization of it
/// (<https://developer.apple.com/library/archive/documentation/FileManagement/Conceptual/APFS_Guide/FAQ/FAQ.html>).
#[cfg(unix)]
fn same(entry: &std::fs::DirEntry, _: &str, _: &str, number: Option<u64>) -> bool {
    use std::os::unix::fs::DirEntryExt;
    number == Some(entry.ino())
}

#[cfg(not(unix))]
fn same(_: &std::fs::DirEntry, name: &str, opened: &str, _: Option<u64>) -> bool {
    name.to_lowercase() == opened.to_lowercase()
}

/// A version of a file that was looked at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub length: u64,
    /// When it was last changed, nanoseconds since 1970; none where the system tells none or an
    /// earlier time.
    pub modified: Option<u64>,
    /// Its length and time as [`crate::disk`] tells versions apart.
    pub version: VersionTag,
}

impl Seen {
    fn of(meta: &Metadata) -> Seen {
        let since = (meta.modified().ok()).and_then(|at| at.duration_since(UNIX_EPOCH).ok());
        Seen {
            length: meta.len(),
            modified: since.and_then(|since| u64::try_from(since.as_nanos()).ok()),
            version: tag_of(meta).unwrap_or_else(|_| VersionTag::new(format!("{}@", meta.len()))),
        }
    }
}

/// The time a tag of [`crate::disk`] tells, as [`Seen::modified`] has it.
pub fn modified_of(tag: &VersionTag) -> Option<u64> {
    let (seconds, nanos) = tag.as_str().split_once('@')?.1.split_once('.')?;
    let (seconds, nanos): (u64, u64) = (seconds.parse().ok()?, nanos.parse().ok()?);
    seconds.checked_mul(1_000_000_000)?.checked_add(nanos)
}

/// Why a file is not there to be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shut {
    Absent,
    /// It is there and is no plain file, or cannot be read, with the reason.
    Refused(String),
}

/// Why a file looked at before was not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lost {
    Gone,
    /// It is another version.
    Changed,
    Refused(String),
    Stopped,
}

/// The path of a file a person named, with the letters the disk has for it: on a disk that takes small
/// letters for capitals the same file can be typed in other ones. Its folder as the system resolves
/// it. As given where the folder cannot be listed.
pub fn on_disk(path: &Path) -> PathBuf {
    let named = || -> io::Result<Option<PathBuf>> {
        let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
            return Ok(None);
        };
        let folder = folder.canonicalize()?;
        let small = name.to_string_lossy().to_lowercase();
        let mut other = None;
        for entry in std::fs::read_dir(&folder)? {
            let own = entry?.file_name();
            if own == name {
                return Ok(Some(folder.join(own)));
            }
            if own.to_string_lossy().to_lowercase() == small {
                other = Some(own);
            }
        }
        Ok(Some(folder.join(other.as_deref().unwrap_or(name))))
    };
    named().ok().flatten().unwrap_or_else(|| path.to_path_buf())
}

/// The file at `path` as it is now, by a handle let go again.
pub fn look(path: &Path) -> Result<Seen, Shut> {
    open(path).map(|(_, seen)| seen)
}

/// `length` bytes at `at` of the version `seen` of the file at `path`, at most [`PIECE_MOST`], through
/// one handle; of another version none.
pub fn read(path: &Path, seen: &Seen, at: u64, length: u32, stop: &Stop) -> Result<Vec<u8>, Lost> {
    let refused = |error: io::Error| Lost::Refused(error.to_string());
    let (mut file, now) = open(path).map_err(|shut| match shut {
        Shut::Absent => Lost::Gone,
        Shut::Refused(reason) => Lost::Refused(reason),
    })?;
    if now.version != seen.version {
        return Err(Lost::Changed);
    }
    let length = length.min(PIECE_MOST) as usize;
    let mut bytes = Vec::new();
    if bytes.try_reserve_exact(length).is_err() {
        return Err(Lost::Refused(format!("no memory for {length} bytes")));
    }
    file.seek(SeekFrom::Start(at)).map_err(refused)?;
    while bytes.len() < length {
        if stop.is_stopped() {
            return Err(Lost::Stopped);
        }
        let step = STEP.min(length - bytes.len());
        let came = (&mut file).take(step as u64).read_to_end(&mut bytes);
        if came.map_err(refused)? < step {
            return Err(Lost::Changed);
        }
    }
    // Written in its place meanwhile, its bytes may be of two versions.
    let after = Seen::of(&file.metadata().map_err(refused)?);
    drop(file);
    #[cfg(windows)]
    std::thread::sleep(LET_GO);
    match after.version == seen.version {
        true => Ok(bytes),
        false => Err(Lost::Changed),
    }
}

/// Opens the plain file at `path`: what is open is what is checked. A link fails, and a pipe does not
/// wait for who writes into it.
#[cfg(unix)]
fn open(path: &Path) -> Result<(File, Seen), Shut> {
    use rustix::fs::{Mode, OFlags};
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let opened = rustix::io::retry_on_intr(|| rustix::fs::open(path, flags, Mode::empty()));
    let file = File::from(opened.map_err(|error| shut(&io::Error::from(error)))?);
    plain(&file).map(|seen| (file, seen))
}

/// Opens the plain file at `path`. The first handle, which follows no link and lets nobody put
/// another file there, says what it is; the second, opened under it, reads: a file that lies in a
/// cloud is a reparse point too, and is to be fetched
/// (<https://learn.microsoft.com/en-us/windows/win32/fileio/reparse-point-tags>).
#[cfg(windows)]
fn open(path: &Path) -> Result<(File, Seen), Shut> {
    use std::os::windows::fs::OpenOptionsExt;
    // FILE_FLAG_OPEN_REPARSE_POINT; FILE_SHARE_READ and FILE_SHARE_WRITE
    // (https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew).
    const REPARSE_POINT: u32 = 0x0020_0000;
    const SHARED: u32 = 0x1 | 0x2;
    let first = (std::fs::OpenOptions::new().read(true))
        .share_mode(SHARED)
        .custom_flags(REPARSE_POINT)
        .open(path)
        .map_err(|error| shut(&error))?;
    plain(&first)?;
    let file = File::open(path).map_err(|error| shut(&error))?;
    plain(&file).map(|seen| (file, seen))
}

/// What `file` is, where it is a plain one.
fn plain(file: &File) -> Result<Seen, Shut> {
    let meta = file.metadata().map_err(|error| shut(&error))?;
    match meta.is_file() {
        true => Ok(Seen::of(&meta)),
        false => Err(Shut::Refused("it is no plain file".to_string())),
    }
}

fn shut(error: &io::Error) -> Shut {
    match error.kind() {
        io::ErrorKind::NotFound => Shut::Absent,
        _ => Shut::Refused(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// no stream and no device of Windows gets through on a system the test does not run
    /// on, nor a path.
    #[test]
    fn a_plain_name_is_one_everywhere() {
        for name in ["a.tif", "é.tif", "NULL.tif", "com10.tif"] {
            assert!(plain_name(name), "{name}");
        }
        let long = "a".repeat(256);
        let none = [
            "",
            ".",
            "..",
            "a/b",
            "a\\b",
            "C:a",
            "a.tif:x",
            "NUL",
            "nul.tif",
            "COM¹.tif",
            "a.tif.",
            "a.tif ",
            " a.tif",
            "a\u{202E}fit.exe",
            &long,
        ];
        for name in none {
            assert!(!plain_name(name), "{name:?}");
        }
    }

    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// a plain file alone is opened; a link, a folder and a pipe are refused, the pipe
    /// without a wait for who writes into it.
    #[test]
    fn a_plain_file_alone_is_opened() {
        let name = format!("ifpdf-view-host-neighbors-{}", std::process::id());
        let folder = Folder(std::env::temp_dir().join(name));
        let at = |name: &str| folder.0.join(name);
        std::fs::create_dir_all(at("in/sub")).unwrap();
        std::fs::write(at("out.tif"), b"out").unwrap();
        std::fs::write(at("in/a.tif"), b"inside").unwrap();
        let refused = |name: &str| matches!(look(&at(name)), Err(Shut::Refused(_)));

        let seen = look(&at("in/a.tif")).expect("it opens");
        assert_eq!(seen.length, 6);
        let stop = Stop::new();
        assert_eq!(
            read(&at("in/a.tif"), &seen, 2, 3, &stop),
            Ok(b"sid".to_vec())
        );
        assert_eq!(look(&at("in/none.tif")), Err(Shut::Absent));
        assert!(refused("in/sub"));

        #[cfg(unix)]
        use std::os::unix::fs::symlink;
        #[cfg(windows)]
        use std::os::windows::fs::symlink_file as symlink;
        for (name, to) in [("in/out.tif", "out.tif"), ("in/b.tif", "in/a.tif")] {
            match symlink(at(to), at(name)) {
                Ok(()) => assert!(refused(name), "{name}"),
                Err(error) => eprintln!("the system makes no link here: {error}"),
            }
        }

        #[cfg(unix)]
        {
            let made = std::process::Command::new("mkfifo")
                .arg(at("in/p.tif"))
                .status();
            assert!(made.expect("mkfifo runs").success());
            let (tell, told) = std::sync::mpsc::channel();
            let pipe = at("in/p.tif");
            std::thread::spawn(move || tell.send(look(&pipe)));
            let answer = told.recv_timeout(std::time::Duration::from_secs(60));
            assert!(matches!(answer, Ok(Err(Shut::Refused(_)))), "{answer:?}");
        }
    }
}
