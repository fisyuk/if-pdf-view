//! What the session's files take of the machine's memory.
//! A file is held whole from its reading until its document goes, so how long a PDF may be
//! goes by the memory and by what the other files take of it.
//!
//! A file's bytes are one share, however many owners have them: each has a [`Hold`] on it of its own,
//! and the share is in the sum, once, while one of them stands. A hold ends with its owner, and
//! before that where nobody waits for the owner any more: once the job that has it is stopped, and
//! where the session lets the owner go to be freed on another thread ([`Hold::end`]).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ifpdf_view_document::LONGEST_PDF;
use ifpdf_view_host::Stop;

use crate::jobs::JobStop;

/// The longest PDF that opens on a machine of `memory` bytes, `None` where that is unknown, beside
/// `others` bytes of other files: a third of the memory, for a file stands twice while it is
/// reloaded, but never less than `least`.
fn longest_pdf(memory: Option<u64>, others: u64, least: u64) -> u64 {
    let third = memory.map_or(0, |memory| memory / 3);
    third.saturating_sub(others).max(least)
}

/// How long a PDF may be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bound {
    pub longest: u64,
    /// Why a longer one is not opened: the texts' `pdf-why-<why>`.
    pub why: &'static str,
}

/// What ends the work that has a file's bytes.
#[derive(Clone)]
pub(crate) enum Stopper {
    Job(JobStop),
    /// Of a reading on a file's own thread.
    Reading(Stop),
}

impl Stopper {
    fn is_stopped(&self) -> bool {
        match self {
            Stopper::Job(stop) => stop.is_stopped(),
            Stopper::Reading(stop) => stop.is_stopped(),
        }
    }
}

/// One owner's hold, as the sum knows it.
struct Held {
    share: u64,
    bytes: u64,
    /// The work that has it; none of a document's.
    stop: Option<Stopper>,
}

struct Sum {
    /// By the hold's number.
    held: BTreeMap<u64, Held>,
    next: u64,
    /// The length every machine opens, and over which a file is a long one: [`LONGEST_PDF`],
    /// another in tests.
    least: u64,
}

impl Sum {
    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// The bytes of each share that stands but for the hold `but`.
    fn shares(&self, but: Option<u64>) -> BTreeMap<u64, u64> {
        (self.held.iter())
            .filter(|(hold, _)| Some(**hold) != but)
            .filter(|(_, held)| !held.stop.as_ref().is_some_and(Stopper::is_stopped))
            .map(|(_, held)| (held.share, held.bytes))
            .collect()
    }
}

/// The shares of a session's files.
#[derive(Clone)]
pub(crate) struct FileShares(Arc<Mutex<Sum>>);

impl Default for FileShares {
    fn default() -> FileShares {
        FileShares(Arc::new(Mutex::new(Sum {
            held: BTreeMap::new(),
            next: 0,
            least: LONGEST_PDF as u64,
        })))
    }
}

impl FileShares {
    fn lock(&self) -> MutexGuard<'_, Sum> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn put(&self, sum: &mut Sum, bytes: u64, stop: Option<Stopper>) -> Hold {
        let (share, hold) = (sum.number(), sum.number());
        sum.held.insert(hold, Held { share, bytes, stop });
        Hold {
            of: self.clone(),
            number: hold,
        }
    }

    /// Weighs a file of `length` bytes about to be read by the work of `stop`: how long it may be,
    /// and its share where it is no longer.
    pub(crate) fn take(
        &self,
        length: u64,
        by: &Weighs,
        stop: Option<Stopper>,
    ) -> (Bound, Option<Hold>) {
        let mut sum = self.lock();
        let others = match by.beside {
            true => sum.shares(by.own).values().sum(),
            false => 0,
        };
        let longest = longest_pdf(by.memory, others, sum.least);
        let why = if length <= longest_pdf(by.memory, 0, sum.least) {
            "memory-beside"
        } else {
            "memory"
        };
        let hold = (length <= longest).then(|| self.put(&mut sum, length, stop));
        (Bound { longest, why }, hold)
    }

    /// The share of `bytes` that are held whatever the others take: a PDF an extension made, a long
    /// file of a format.
    pub(crate) fn take_unweighed(&self, bytes: u64, stop: Option<Stopper>) -> Hold {
        let mut sum = self.lock();
        self.put(&mut sum, bytes, stop)
    }

    /// The hold of this number is of the work of `stop` from now on.
    pub(crate) fn goes_with(&self, hold: u64, stop: JobStop) {
        if let Some(held) = self.lock().held.get_mut(&hold) {
            held.stop = Some(Stopper::Job(stop));
        }
    }

    /// The bytes of the files but for the one of the hold `but`, while one of them is a long one;
    /// else 0: beside files of a usual length the stores and the tiles share the memory as if none
    /// of it were taken.
    pub(crate) fn long_bytes(&self, but: Option<u64>) -> u64 {
        let sum = self.lock();
        let shares = sum.shares(but);
        match shares.values().any(|bytes| *bytes > sum.least) {
            true => shares.values().sum(),
            false => 0,
        }
    }

    /// Sets the length every machine opens: with a small one a test needs no long file.
    #[cfg(test)]
    pub(crate) fn set_least(&self, bytes: u64) {
        self.lock().least = bytes;
    }
}

/// An owner's hold on the share of a file's bytes; dropped, it ends.
pub(crate) struct Hold {
    of: FileShares,
    number: u64,
}

impl Hold {
    pub(crate) fn number(&self) -> u64 {
        self.number
    }

    /// The owner is let go: its bytes count no more, though they may stand for a while.
    pub(crate) fn end(&self) {
        self.of.lock().held.remove(&self.number);
    }

    /// The owner is no work any more but a document shown: no stop ends the hold.
    pub(crate) fn stays(&self) {
        if let Some(held) = self.of.lock().held.get_mut(&self.number) {
            held.stop = None;
        }
    }
}

impl Clone for Hold {
    /// Another hold on the same share; of one that ended, an ended one.
    fn clone(&self) -> Hold {
        let mut sum = self.of.lock();
        let number = sum.number();
        let same = (sum.held.get(&self.number)).map(|held| Held {
            stop: held.stop.clone(),
            ..*held
        });
        if let Some(held) = same {
            sum.held.insert(number, held);
        }
        Hold {
            of: self.of.clone(),
            number,
        }
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.end();
    }
}

/// By what a file about to come into a window is weighed.
#[derive(Clone)]
pub(crate) struct Weighs {
    pub shares: FileShares,
    /// The machine's memory.
    pub memory: Option<u64>,
    /// The hold of the window's own document, which goes when the new one is shown; none where
    /// another window shows it too.
    pub own: Option<u64>,
    /// Whether the other files count: not at a reload, whose version stands in for one let in.
    pub beside: bool,
}

#[cfg(test)]
mod tests {
    use super::{Bound, FileShares, Stopper, Weighs};
    use crate::jobs::JobStop;

    /// a file is weighed by the third of the memory less what the other files
    /// take, each once, whose work is not stopped and whose owner is not let go.
    #[test]
    fn a_file_is_weighed_beside_the_others() {
        let shares = FileShares::default();
        shares.set_least(10);
        let weighed = |length, own| {
            let by = Weighs {
                shares: shares.clone(),
                memory: Some(300),
                own,
                beside: true,
            };
            let (bound, hold) = shares.take(length, &by, None);
            hold.ok_or(bound)
        };
        let beside = |longest| {
            Some(Bound {
                longest,
                why: "memory-beside",
            })
        };

        let first = weighed(60, None).expect("nothing else is open");
        assert_eq!(weighed(60, None).err(), beside(40));
        assert!(weighed(40, None).is_ok(), "both fit");
        assert!(weighed(60, Some(first.number())).is_ok(), "it goes");

        let second = first.clone();
        first.end();
        assert_eq!(weighed(60, None).err(), beside(40), "another has it");
        let stop = JobStop::new();
        shares.goes_with(second.number(), stop.clone());
        assert_eq!(weighed(60, None).err(), beside(40), "it is at work");
        stop.stop();
        assert!(weighed(60, None).is_ok(), "stopped, it holds nothing");
        drop((first, second));

        let long = shares.take_unweighed(500, Some(Stopper::Job(JobStop::new())));
        assert!(weighed(10, None).is_ok(), "the least opens beside any");
        assert_eq!(weighed(11, None).err(), beside(10));
        drop(long);
        let alone = Bound {
            longest: 100,
            why: "memory",
        };
        assert_eq!(weighed(101, None).err(), Some(alone));
        assert!(weighed(100, None).is_ok());
    }
}
