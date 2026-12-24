//! The hang guard of this test binary's waits: a wait ends when its state comes,
//! fails at once when a poll shows that nothing can bring it, and keeps the clock only so that a
//! real hang still ends the run. The first wait that reaches the guard marks the binary; every
//! later wait then fails at once, so a deadlocked job costs one guard per binary, not one per
//! waiting test.

use std::fmt::Display;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::Session;

/// The hang guard of every wait in this binary, not a speed check.
pub(crate) const HANG: Duration = Duration::from_secs(15 * 60);

/// Set by the first wait that reached [`HANG`].
static HUNG: AtomicBool = AtomicBool::new(false);

/// A wait's start.
pub(crate) struct Wait {
    start: Instant,
    /// The polls in a row that showed no work.
    idle: u32,
}

/// Starts a wait.
pub(crate) fn start() -> Wait {
    Wait {
        start: Instant::now(),
        idle: 0,
    }
}

/// Waits for a message on `receiver`, under the binary's hang guard.
#[track_caller]
pub(crate) fn recv<T>(receiver: &std::sync::mpsc::Receiver<T>, what: impl Display) -> T {
    start().check(&what);
    match receiver.recv_timeout(HANG) {
        Ok(message) => message,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            HUNG.store(true, Ordering::SeqCst);
            panic!("{what}: no end within the hang guard of {HANG:?}");
        }
        Err(error) => panic!("{what}: {error}"),
    }
}

impl Wait {
    /// Fails with `what` once the wait reached [`HANG`] (and marks the binary), or at once when
    /// another wait of the binary already did.
    #[track_caller]
    pub(crate) fn check(&self, what: impl Display) {
        assert!(
            !HUNG.load(Ordering::SeqCst),
            "{what}: a hang already seen in this test binary"
        );
        if self.start.elapsed() >= HANG {
            HUNG.store(true, Ordering::SeqCst);
            panic!("{what}: no end within the hang guard of {HANG:?}");
        }
    }

    /// After a poll of `session` that did not bring the state: [`Wait::check`], and a failure
    /// at once when this poll and the one before showed no job running and no wake armed.
    /// Two polls, because `Session::wake_at` drops a wake that came due after the poll's
    /// scheduling; the next poll starts that work.
    #[track_caller]
    pub(crate) fn polled(&mut self, session: &Session, what: impl Display) {
        self.check(&what);
        if !session.busy() && session.wake_at().is_none() {
            self.idle += 1;
        } else {
            self.idle = 0;
        }
        assert!(
            self.idle < 2,
            "{what}: no job runs and no wake is armed, and the state has not come"
        );
    }
}
