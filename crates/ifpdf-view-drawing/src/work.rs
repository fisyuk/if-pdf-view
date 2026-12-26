//! The process's budget of work threads. B = the machine's threads less
//! one (at least 1), the interface thread keeping about a core. Every engine plates call and
//! every composite or apply job takes a grant at its start; the grant returns when it drops (an
//! end, a stop, a failure or a panic). A grant never waits: a wait would hold a worker, and its
//! need, behind a long call.
//!
//! The two kinds count apart. A call's threads are fixed for its whole run and a call lasts
//! seconds, where a job lasts milliseconds, so a call counts only the other calls' grants:
//! `max(2, min(want, B − calls held))`, at least 2, since a kept page record serves only a
//! render with more than one thread. A job takes what all grants leave, at a floor:
//! `max(⌈B/4⌉, min(want, B − all held))`, so under a long call it still moves.
//!
//! A stopped call's grant: a call grant holds the call's cancel flag, and from
//! the moment the flag is set it counts in neither sum, though the engine runs the call until it
//! sees the cancel. The new screen's call, the one the user waits for, so gets the budget, not the
//! least 2. The budget keeps the held grants as entries and sums the live ones at each grant; a
//! drop removes its own entry.
//!
//! The budget keeps the smallest call grant since its last reading (`tile_time`'s
//! `drag_threads`). The job pool's size keeps its own read of the machine's threads (`shell.rs`).

use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use ifpdf_host::Cancel;

/// A budget of work threads; the process has one ([`Budget::process`]), a test its own.
#[derive(Debug)]
pub struct Budget {
    threads: usize,
    held: Mutex<Held>,
}

/// The grants held, and the smallest call grant since the last reading.
#[derive(Debug, Default)]
struct Held {
    entries: Vec<Entry>,
    /// The next entry's identity.
    next: u64,
    smallest: Option<usize>,
}

/// A held grant: its threads, its kind, and for a call its cancel flag.
#[derive(Debug)]
struct Entry {
    id: u64,
    kind: Kind,
    threads: usize,
    cancel: Option<Cancel>,
}

impl Entry {
    /// Whether the grant still counts: a call whose flag is set does not.
    fn live(&self) -> bool {
        self.cancel
            .as_ref()
            .is_none_or(|cancel| !crate::canceled(cancel))
    }
}

impl Held {
    /// The live grants' threads, of `kind` alone or of every kind.
    fn sum(&self, kind: Option<Kind>) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.live() && kind.is_none_or(|kind| entry.kind == kind))
            .map(|entry| entry.threads)
            .sum()
    }

    /// Keeps a grant's entry; its identity is the one its drop removes.
    fn hold(&mut self, kind: Kind, threads: usize, cancel: Option<Cancel>) -> u64 {
        let id = self.next;
        self.next += 1;
        self.entries.push(Entry {
            id,
            kind,
            threads,
            cancel,
        });
        id
    }
}

thread_local! {
    /// The calling thread's last grant: its threads and the threads every other live grant
    /// held when it was taken.
    static LAST: std::cell::Cell<Option<(usize, usize)>> = const { std::cell::Cell::new(None) };
}

/// The calling thread's last grant, read once: its threads and the threads the other live
/// grants held when it was taken. A job reads its engine call's grant after the call.
pub fn last_grant() -> Option<(usize, usize)> {
    LAST.take()
}

/// Runs `run`, whose own grants [`last_grant`] does not tell: its caller reads its engine call's.
pub(crate) fn beside_last_grant<R>(run: impl FnOnce() -> R) -> R {
    let last = LAST.get();
    let out = run();
    LAST.set(last);
    out
}

thread_local! {
    /// The most threads an engine call of the calling thread asks ([`with_call_want`]).
    static WANT: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// Runs `run` with every engine call it makes on the calling thread asking at most `want`
/// threads of its budget.
/// The grant's least of 2 stands.
pub fn with_call_want<R>(want: usize, run: impl FnOnce() -> R) -> R {
    /// Gives the thread its former want back, after a panic of `run` too.
    struct Restore(Option<usize>);
    impl Drop for Restore {
        fn drop(&mut self) {
            WANT.set(self.0);
        }
    }
    let _restore = Restore(WANT.replace(Some(want)));
    run()
}

/// The most strips a k 1 plates call of a view's own pass is cut into, asked at once.
/// The one switch: 1 turns strips off everywhere. With the
/// engine's own call on all its threads strips still brought the screen sooner, on a
/// Mac at a load of 27 to 45.
pub const STRIPS: usize = 4;

/// A plates call that went in strips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strips {
    /// How many, at least 2.
    pub count: usize,
    /// The mean of the strips' own times.
    pub each: Duration,
}

thread_local! {
    /// The most strips an engine call of the calling thread may go in, and what the last one
    /// made ([`with_strips`]).
    static STRIP: std::cell::Cell<(usize, Option<Strips>)> =
        const { std::cell::Cell::new((1, None)) };
}

/// Runs `run`, where an engine call made on the calling thread may go in at most `most` strips,
/// and gives the strips it went in, `None` for one call.
pub fn with_strips<R>(most: usize, run: impl FnOnce() -> R) -> (R, Option<Strips>) {
    /// Gives the thread its former value back, after a panic of `run` too.
    struct Restore((usize, Option<Strips>));
    impl Drop for Restore {
        fn drop(&mut self) {
            STRIP.set(self.0);
        }
    }
    let _restore = Restore(STRIP.replace((most, None)));
    let out = run();
    (out, STRIP.get().1)
}

/// The most strips an engine call of the calling thread may go in: 1 outside [`with_strips`].
pub fn strips_most() -> usize {
    STRIP.get().0
}

/// Notes for [`with_strips`] what the calling thread's engine call went in.
pub(crate) fn went_in(strips: Option<Strips>) {
    STRIP.set((strips_most(), strips));
}

/// What a grant is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Call,
    Job,
}

/// Threads granted, returned to their budget when dropped.
#[derive(Debug)]
pub struct Grant<'a> {
    budget: &'a Budget,
    id: u64,
    threads: usize,
}

/// The process's budget, set at its first read or by [`Budget::force_process`].
static PROCESS: OnceLock<Budget> = OnceLock::new();

impl Budget {
    /// A budget of `threads` (at least 1).
    pub fn new(threads: usize) -> Budget {
        Budget {
            threads: threads.max(1),
            held: Mutex::new(Held::default()),
        }
    }

    /// The process's budget: the machine's threads less one, at least 1.
    pub fn process() -> &'static Budget {
        PROCESS.get_or_init(|| {
            let threads = std::thread::available_parallelism().map_or(1, usize::from);
            Budget::new(threads.saturating_sub(1))
        })
    }

    /// Forces the process's budget to `threads` (at least 1) before anything reads it:
    /// an error when
    /// [`Budget::process`] already gave one.
    pub fn force_process(threads: usize) -> Result<(), String> {
        PROCESS
            .set(Budget::new(threads))
            .map_err(|_| "the process's budget is already set".to_string())
    }

    /// The budget's threads, B.
    pub fn threads(&self) -> usize {
        self.threads
    }

    /// An engine call's grant: `want` (at most B) less the other live calls' grants, at least 2.
    /// The grant stops counting once `cancel` is set.
    pub fn call(&self, want: usize, cancel: &Cancel) -> Grant<'_> {
        let mut held = self.lock();
        let want = WANT.get().map_or(want, |most| want.min(most));
        let threads = want
            .min(self.threads.saturating_sub(held.sum(Some(Kind::Call))))
            .max(2);
        LAST.set(Some((threads, held.sum(None))));
        let id = held.hold(Kind::Call, threads, Some(cancel.clone()));
        held.smallest = Some(held.smallest.map_or(threads, |least| least.min(threads)));
        Grant {
            budget: self,
            id,
            threads,
        }
    }

    /// A composite or apply job's grant: `want` less every live grant held, at least ⌈B/4⌉.
    pub fn job(&self, want: usize) -> Grant<'_> {
        let mut held = self.lock();
        let threads = want
            .min(self.threads.saturating_sub(held.sum(None)))
            .max(self.threads.div_ceil(4));
        LAST.set(Some((threads, held.sum(None))));
        let id = held.hold(Kind::Job, threads, None);
        Grant {
            budget: self,
            id,
            threads,
        }
    }

    /// The smallest call grant since the last reading, if any call took one; the reading starts
    /// the next span.
    pub fn smallest_call(&self) -> Option<usize> {
        self.lock().smallest.take()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Held> {
        // No code panics while holding the lock; a poisoned lock still holds true counts.
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Grant<'_> {
    /// The threads granted.
    pub fn threads(&self) -> usize {
        self.threads
    }
}

impl Drop for Grant<'_> {
    fn drop(&mut self) {
        let mut held = self.budget.lock();
        if let Some(at) = held.entries.iter().position(|entry| entry.id == self.id) {
            held.entries.swap_remove(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use ifpdf_host::Cancel;

    use super::Budget;

    /// the thread budget, on a budget of its own (parallel tests share the process's).
    #[test]
    fn the_thread_budget() {
        let budget = Budget::new(7);
        let first = budget.call(7, &Cancel::new());
        assert_eq!(first.threads(), 7, "a call takes the budget");
        let second = budget.call(7, &Cancel::new());
        assert_eq!(second.threads(), 2, "a call under a call: its least");
        let job = budget.job(7);
        assert_eq!(job.threads(), 2, "a job under the calls: its floor, ⌈7/4⌉");
        drop(first);
        let third = budget.call(7, &Cancel::new());
        assert_eq!(third.threads(), 5, "a call counts the calls alone: 7 − 2");
        drop((second, job, third));
        let job = budget.job(7);
        assert_eq!(job.threads(), 7, "a job alone takes the budget");
        let call = budget.call(7, &Cancel::new());
        assert_eq!(call.threads(), 7, "a call does not count the jobs");
        drop((job, call));
        std::thread::scope(|scope| {
            let panicked = scope
                .spawn(|| {
                    let _grant = budget.call(7, &Cancel::new());
                    panic!("a call fails");
                })
                .join();
            assert!(panicked.is_err());
        });
        assert_eq!(
            budget.call(7, &Cancel::new()).threads(),
            7,
            "a panic returns its grant"
        );
    }

    /// a stopped call's grant. Defects: a stopped call's grant still counted, so the new
    /// screen's call starts at 2 threads; a drop that removes another grant's entry or takes
    /// another's count.
    #[test]
    fn a_stopped_calls_grant() {
        let budget = Budget::new(7);
        let (a, b, c) = (Cancel::new(), Cancel::new(), Cancel::new());
        let first = budget.call(7, &a);
        assert_eq!(first.threads(), 7, "1: a call takes the budget");
        a.cancel();
        let job = budget.job(7);
        assert_eq!(
            job.threads(),
            7,
            "1: a job under a stopped call: the budget"
        );
        drop(job);
        let second = budget.call(7, &b);
        assert_eq!(
            second.threads(),
            7,
            "2: a call under a stopped call: the budget"
        );
        drop(second);
        let third = budget.call(7, &c);
        assert_eq!(third.threads(), 7, "3: b's drop took b's entry, not a's");
        drop(first);
        let fourth = budget.call(7, &Cancel::new());
        assert_eq!(fourth.threads(), 2, "4: a's drop left c's entry: its least");
        drop((third, fourth));
        assert_eq!(
            budget.call(7, &Cancel::new()).threads(),
            7,
            "5: all dropped"
        );
    }

    /// The call want's cap. Defects:
    /// the cap dropped, so the first level call takes all of B; the cap left on the worker after
    /// its closure, or after a panic in it, so the later screen calls there ask less.
    #[test]
    fn a_call_wants_at_most_its_cap() {
        let budget = Budget::new(12);
        let capped = super::with_call_want(4, || budget.call(12, &Cancel::new()).threads());
        assert_eq!(capped, 4, "a call under the cap: the cap");
        assert_eq!(
            budget.call(12, &Cancel::new()).threads(),
            12,
            "after the closure: the budget"
        );
        let panicked = std::panic::catch_unwind(|| {
            super::with_call_want(4, || panic!("a level call fails"));
        });
        assert!(panicked.is_err());
        assert_eq!(
            budget.call(12, &Cancel::new()).threads(),
            12,
            "after a panic in the closure: the budget"
        );
    }
}
