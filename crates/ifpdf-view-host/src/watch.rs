//! A file on a disk that another program may write while View shows it: one look at it, the rule
//! that tells when a writing has ended, and a reading that never stands in the writer's way.
//! There is no thread here: who watches gives the looks and their times, and does what [`Rest`]
//! answers.
//!
//! Looks by [`look`] alone, on every disk: the systems' notifications do not tell what another
//! machine does to a file of a network share (<https://man7.org/linux/man-pages/man7/inotify.7.html>).
//!
//! Stated limits:
//! - a change that keeps both the length and the modification time is not noticed, as in
//!   [`crate::disk`];
//! - a pause in a writing longer than the rest asked for ([`Periods`]) is taken for its end: a mix of
//!   two versions may be taken, until the next stroke, which is a new change;
//! - on Windows a program that moves its file over this one by `MoveFileExW` is refused while a look
//!   is at it: some 14 µs of the 2 s between two looks on a local disk, 0.2 ms on a share;
//!   a program that tries again gets through.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;
use std::time::{Duration, Instant};

use sha2::{Digest as _, Sha256};

use crate::disk::{CHUNK, io, tag_of};
use crate::{Digest, HostError, Stop, VersionTag};

/// Bytes read between two looks at the version.
const PIECE: u64 = 16 << 20;

/// How long the file is let go between two pieces on Windows: while View holds it open, another
/// program can neither move its own file over it by `MoveFileExW` nor open it for itself alone;
/// one that tries again gets through here.
const LET_GO: Duration = Duration::from_millis(2);

/// `%PDF-` starts within the first this many bytes of a PDF, as the engine looks for it, and
/// `%%EOF` stands within the last this many: on the last line (ISO 32000-1:2008, 7.5.5), with a
/// margin of our own for files with bytes after it.
const ENDS: u64 = 1024;

/// `ERROR_SHARING_VIOLATION` of Windows: another program holds the file.
const HELD: i32 = 32;

/// What a look at a file found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    pub length: u64,
    pub version: VersionTag,
}

/// Looks at the file at `path` without opening it for reading: its version, the one
/// [`DiskHost`](crate::disk::DiskHost) gives; `None` where no file is there to be seen, whatever the
/// reason: deleted, moved, its disk or share gone.
pub fn look(path: &Path) -> Option<Look> {
    let found = std::fs::metadata(path).ok().filter(|of| of.is_file())?;
    Some(Look {
        length: found.len(),
        version: tag_of(&found).ok()?,
    })
}

/// What the two ends of a file say of whether it is whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// A PDF with its end.
    Whole,
    /// A PDF without its end: cut, or still being written.
    Unfinished,
    /// A file of another format, which has no mark to look for.
    Other,
}

/// Reads the mark of the file at `path`, whose length a look found; an error where it cannot be
/// read now.
pub fn mark(path: &Path, length: u64) -> Result<Mark, HostError> {
    let mut file = File::open(path).map_err(held)?;
    let mut end = |from: u64| {
        let mut bytes = Vec::new();
        file.seek(SeekFrom::Start(from))
            .and_then(|_| Read::by_ref(&mut file).take(ENDS).read_to_end(&mut bytes))
            .map_err(held)?;
        Ok(bytes)
    };
    // `%PDF-` may start at the last of the bytes looked at.
    let holds = |bytes: &[u8], word: &[u8]| bytes.windows(word.len()).any(|at| at == word);
    if !holds(&end(0)?, b"%PDF-") {
        return Ok(Mark::Other);
    }
    match holds(&end(length.saturating_sub(ENDS))?, b"%%EOF") {
        true => Ok(Mark::Whole),
        false => Ok(Mark::Unfinished),
    }
}

/// How often the file is looked at, and how long it is to rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Periods {
    /// Between two looks while nothing has changed.
    pub idle: Duration,
    /// Between two looks from the first difference to the rest.
    pub close: Duration,
    /// The rest of a PDF with its end whose length is not that of a version shown.
    pub short: Duration,
    /// The rest of any other file: one with no end or no mark to look for, and one as long as a
    /// version shown, for a writing over the old bytes has the old version's end until its last
    /// stroke.
    pub long: Duration,
}

impl Default for Periods {
    fn default() -> Periods {
        Periods {
            idle: Duration::from_secs(2),
            close: Duration::from_millis(500),
            short: Duration::from_secs(1),
            long: Duration::from_secs(5),
        }
    }
}

/// What to do after a look or a mark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Look again after this long.
    Sleep(Duration),
    /// Read the [`mark`] and give it to [`Rest::marked`].
    Mark,
    /// The file is another version than the last one taken, and at rest.
    Taken(Look, Mark),
}

/// A difference seen and not yet at rest.
#[derive(Debug)]
struct Begun {
    look: Look,
    since: Instant,
    /// The mark was asked after the short rest, and there was none.
    asked: bool,
}

/// When a changed file is at rest: the same version at every look, for as long as [`Periods`] asks
/// of such a file. The looks and their times come from outside.
#[derive(Debug)]
pub struct Rest {
    periods: Periods,
    /// The last version taken, or the one the watch began with; none once that one has to be found
    /// again.
    known: Option<VersionTag>,
    begun: Option<Begun>,
}

impl Rest {
    pub fn new(known: VersionTag, periods: Periods) -> Rest {
        Rest {
            periods,
            known: Some(known),
            begun: None,
        }
    }

    /// What follows a look at `now`; `shown` tells whether a version shown has this length.
    pub fn look(&mut self, look: Option<Look>, now: Instant, shown: impl Fn(u64) -> bool) -> Step {
        let periods = self.periods;
        // Gone, or back as it was: a difference begun is forgotten, and nothing is said.
        let Some(look) = look.filter(|look| Some(&look.version) != self.known.as_ref()) else {
            self.begun = None;
            return Step::Sleep(periods.idle);
        };
        let Some(begun) = self.begun.as_mut().filter(|begun| begun.look == look) else {
            self.begun = Some(Begun {
                look,
                since: now,
                asked: false,
            });
            return Step::Sleep(periods.close);
        };
        let rested = now.saturating_duration_since(begun.since);
        let short = !begun.asked && !shown(look.length) && rested >= periods.short;
        if short || rested >= periods.long {
            return Step::Mark;
        }
        Step::Sleep(periods.close)
    }

    /// What follows the mark asked for, read at `now`. A file another program holds is looked at
    /// again; one that cannot be read for another reason is taken after its long rest as a PDF with
    /// no end is, for it is another version all the same.
    pub fn marked(&mut self, mark: Result<Mark, HostError>, now: Instant) -> Step {
        let close = Step::Sleep(self.periods.close);
        let Some(begun) = self.begun.as_mut() else {
            return close;
        };
        let mark = match mark {
            Ok(mark) => mark,
            Err(HostError::Changed) => return close,
            Err(_) => Mark::Unfinished,
        };
        let rested = now.saturating_duration_since(begun.since);
        // Asked for before the long rest only of a length that is not shown.
        if mark != Mark::Whole && rested < self.periods.long {
            begun.asked = true;
            return close;
        }
        let look = begun.look.clone();
        self.begun = None;
        self.known = Some(look.version.clone());
        Step::Taken(look, mark)
    }

    /// The version just taken was still being written, or is to be told again: whatever stands there
    /// is a difference, not at rest yet.
    pub fn disturbed(&mut self) {
        self.known = None;
        self.begun = None;
    }

    /// The version last taken, or the one the watch began with.
    pub fn known(&self) -> Option<&VersionTag> {
        self.known.as_ref()
    }
}

/// The bytes of `range` of the version `version` of the file at `path`. Without the file's lock: on
/// Windows a shared lock "denies all processes write access"
/// (<https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-lockfileex>), and a
/// reading nobody asked for would break another program's save. The version is looked at before,
/// between the pieces and after, and another one is [`HostError::Changed`]; so is a file another
/// program holds.
pub fn read(
    path: &Path,
    version: &VersionTag,
    range: Range<u64>,
    stop: &Stop,
) -> Result<Vec<u8>, HostError> {
    let mut out = Vec::new();
    let length = usize::try_from(range.end.saturating_sub(range.start)).unwrap_or(usize::MAX);
    // Once, by the known length: a `Vec` grown by doubling holds its old and new copy at once.
    out.try_reserve_exact(length)
        .map_err(|error| io(std::io::Error::new(std::io::ErrorKind::OutOfMemory, error)))?;
    in_pieces(path, version, range, stop, PIECE, |file, most| {
        file.take(most).read_to_end(&mut out)
    })?;
    Ok(out)
}

/// The digest of the version `version` of the file at `path`, `length` bytes long, read as [`read`]
/// reads and never held whole.
pub fn digest(
    path: &Path,
    version: &VersionTag,
    length: u64,
    stop: &Stop,
) -> Result<Digest, HostError> {
    let mut hash = Sha256::new();
    let mut buffer = Vec::new();
    in_pieces(path, version, 0..length, stop, PIECE, |file, most| {
        buffer.clear();
        let got = file.take(most).read_to_end(&mut buffer)?;
        hash.update(&buffer);
        Ok(got)
    })?;
    Ok(Digest(hash.finalize().into()))
}

/// Reads `range` by steps of at most [`CHUNK`], each given to `take` with the most it may read,
/// which gives how much it did; the file let go and the version looked at every `piece` bytes.
fn in_pieces(
    path: &Path,
    version: &VersionTag,
    range: Range<u64>,
    stop: &Stop,
    piece: u64,
    mut take: impl FnMut(&mut File, u64) -> std::io::Result<usize>,
) -> Result<(), HostError> {
    let same = || match look(path) {
        Some(look) if look.version == *version => Ok(look),
        Some(_) => Err(HostError::Changed),
        None => Err(HostError::NotFound),
    };
    if range.start > range.end || range.end > same()?.length {
        return Err(HostError::Range);
    }
    let open = |at: u64| {
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(at))?;
        Ok(file)
    };
    let mut file = open(range.start).map_err(held)?;
    let (mut left, mut looked) = (range.end - range.start, 0);
    while left > 0 {
        if stop.is_stopped() {
            return Err(HostError::Stopped);
        }
        if looked >= piece {
            drop(file);
            if cfg!(windows) {
                std::thread::sleep(LET_GO);
            }
            same()?;
            file = open(range.end - left).map_err(held)?;
            looked = 0;
        }
        let most = left.min(CHUNK).min(piece - looked);
        let got = take(&mut file, most).map_err(held)? as u64;
        if got == 0 {
            return Err(HostError::Changed);
        }
        left = left.saturating_sub(got);
        looked += got;
    }
    same().map(|_| ())
}

/// The error of a file not read: one that another program holds is still being written.
fn held(error: std::io::Error) -> HostError {
    match error.raw_os_error() {
        Some(HELD) if cfg!(windows) => HostError::Changed,
        _ => io(error),
    }
}

#[cfg(test)]
mod tests {
    use std::fs::FileTimes;
    use std::io::Write;
    use std::path::PathBuf;
    use std::time::UNIX_EPOCH;

    use super::*;

    /// A file of the test, removed when dropped.
    struct Temporary(PathBuf);

    impl Temporary {
        fn new(name: &str, bytes: &[u8]) -> Temporary {
            let name = format!("ifpdf-view-watch-{name}-{}.pdf", std::process::id());
            let path = std::env::temp_dir().join(name);
            std::fs::write(&path, bytes).expect("the test file is written");
            Temporary(path)
        }
    }

    impl Drop for Temporary {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    /// The version shown, 100 bytes long, and another of a letter and a length.
    const SHOWN: (char, u64) = ('a', 100);

    fn seen((letter, length): (char, u64)) -> Look {
        Look {
            length,
            version: VersionTag::new(format!("{length}@{letter}")),
        }
    }

    /// A program's way of writing: from each time, in milliseconds, what stands at the path, and the
    /// mark it has.
    type Way<'a> = &'a [(u64, Option<(char, u64)>, Mark)];

    /// When a version is taken, its letter and its mark.
    type Taken<'a> = &'a [(u64, char, Mark)];

    /// The times at which a version is taken, with its letter and its mark, over 30 s of `way`: the
    /// looks and the marks as a thread would ask for them.
    fn taken(way: Way) -> Vec<(u64, char, Mark)> {
        let start = Instant::now();
        let mut rest = Rest::new(seen(SHOWN).version, Periods::default());
        let (mut at, mut told) = (0, Vec::new());
        while at < 30_000 {
            let now = start + Duration::from_millis(at);
            let (_, file, mark) = way.iter().rfind(|(from, ..)| *from <= at).expect("a file");
            let mut step = rest.look(file.map(seen), now, |length| length == SHOWN.1);
            if step == Step::Mark {
                step = rest.marked(Ok(*mark), now);
            }
            let slept = match step {
                Step::Sleep(slept) => slept,
                Step::Taken(look, mark) => {
                    let letter = look.version.as_str().chars().last().expect("a letter");
                    told.push((at, letter, mark));
                    Periods::default().idle
                }
                Step::Mark => panic!("the mark is asked twice at one time"),
            };
            at += u64::try_from(slept.as_millis()).expect("a short sleep");
        }
        told
    }



    #[test]
    fn a_version_is_taken_at_rest() {
        use Mark::{Other, Unfinished, Whole};
        let shown = (0, Some(SHOWN), Whole);
        let ways: [(&str, Way, Taken); 11] = [
            ("nothing", &[shown], &[]),
            (
                "a rename over it",
                &[shown, (1_000, Some(('b', 90)), Whole)],
                &[(3_000, 'b', Whole)],
            ),
            (
                "in place, cut first, in strokes",
                &[
                    shown,
                    (1_900, Some(('b', 0)), Other),
                    (2_400, Some(('c', 40)), Unfinished),
                    (2_900, Some(('d', 80)), Unfinished),
                    (3_400, Some(('e', 120)), Whole),
                ],
                &[(4_500, 'e', Whole)],
            ),
            (
                "over the old bytes, not cut: the old end stands, a stroke pauses for 3 s",
                &[
                    shown,
                    (1_900, Some(('b', SHOWN.1)), Whole),
                    (4_900, Some(('c', SHOWN.1)), Whole),
                ],
                &[(10_000, 'c', Whole)],
            ),
            (
                "deleted, then written",
                &[shown, (1_900, None, Other), (3_900, Some(('b', 90)), Whole)],
                &[(5_000, 'b', Whole)],
            ),
            ("gone", &[shown, (1_900, None, Other)], &[]),
            (
                "a difference begun, gone, and there again: it rests anew",
                &[
                    shown,
                    (1_900, Some(('b', 90)), Whole),
                    (2_400, None, Other),
                    (4_400, Some(('b', 90)), Whole),
                ],
                &[(5_500, 'b', Whole)],
            ),
            (
                "back with the known tag",
                &[
                    shown,
                    (1_900, Some(('b', 90)), Whole),
                    (2_900, Some(SHOWN), Whole),
                ],
                &[],
            ),
            (
                "a PDF with no end",
                &[shown, (1_900, Some(('b', 90)), Unfinished)],
                &[(7_000, 'b', Unfinished)],
            ),
            (
                "a PDF whose end comes under the same tag",
                &[
                    shown,
                    (1_900, Some(('b', 90)), Unfinished),
                    (5_000, Some(('b', 90)), Whole),
                ],
                &[(7_000, 'b', Whole)],
            ),
            (
                "a file of another format",
                &[shown, (1_900, Some(('b', 90)), Other)],
                &[(7_000, 'b', Other)],
            ),
        ];
        for (name, way, expected) in ways {
            assert_eq!(taken(way), expected, "{name}");
        }
    }



    #[test]
    fn the_mark_of_a_whole_file() {
        let body = [b"%PDF-1.7\n".to_vec(), vec![b'x'; 3000]].concat();
        let with = |end: &[u8]| [&body[..], end].concat();
        let files = [
            ("at its end", with(b"\n%%EOF\n"), Mark::Whole),
            (
                "bytes after it",
                with(&[&b"%%EOF"[..], &[b'y'; 900]].concat()),
                Mark::Whole,
            ),
            (
                "zeros reserved after an earlier one",
                with(&[&b"%%EOF"[..], &[0; 2000]].concat()),
                Mark::Unfinished,
            ),
            ("none", body.clone(), Mark::Unfinished),
            ("short", b"%PDF-1.7\n%%EOF".to_vec(), Mark::Whole),
            ("short, none", b"%PDF-1.7\n".to_vec(), Mark::Unfinished),
            ("another format", b"a sheet %%EOF".to_vec(), Mark::Other),
        ];
        for (name, bytes, expected) in files {
            let file = Temporary::new("mark", &bytes);
            assert_eq!(mark(&file.0, bytes.len() as u64), Ok(expected), "{name}");
        }
    }




    #[test]
    fn a_file_written_during_its_reading_is_changed() {
        let bytes: Vec<u8> = (0..40).collect();
        let file = Temporary::new("read", &bytes);
        let look = look(&file.0).expect("the file is there");
        let stop = Stop::new();
        let all = 0..look.length;
        assert_eq!(
            read(&file.0, &look.version, all.clone(), &stop),
            Ok(bytes.clone())
        );
        let digested = digest(&file.0, &look.version, look.length, &stop);
        assert_eq!(digested, Ok(Digest::of(&bytes)));
        let mut pieces = Vec::new();
        let result = in_pieces(&file.0, &look.version, 5..35, &stop, 10, |open, most| {
            open.take(most).read_to_end(&mut pieces)
        });
        assert_eq!((result, &pieces[..]), (Ok(()), &bytes[5..35]));

        let mut steps = 0;
        let result = in_pieces(&file.0, &look.version, all, &stop, 10, |open, most| {
            steps += 1;
            if steps == 2 {
                let mut other = File::options().write(true).open(&file.0)?;
                other.write_all(b"b")?;
                // By a time of its own: the clock of a file may tell two writings by nothing.
                let time = UNIX_EPOCH + Duration::from_secs(1);
                other.set_times(FileTimes::new().set_modified(time))?;
            }
            open.take(most).read_to_end(&mut Vec::new())
        });
        assert_eq!((result, steps), (Err(HostError::Changed), 2));
    }
}
