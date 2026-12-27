//! The hang guard of this test binary's waits: a wait ends when its state comes,
//! and keeps the clock only so that a real hang still ends the run. The first wait that reaches
//! the guard marks the binary; every later wait then fails at once, so a deadlocked job costs one
//! guard per binary, not one per waiting test.

use std::fmt::Display;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::shell::Shell;

/// The hang guard of every wait in this binary, not a speed check.
pub(crate) const HANG: Duration = Duration::from_secs(15 * 60);

/// Set by the first wait that reached [`HANG`].
static HUNG: AtomicBool = AtomicBool::new(false);

/// A wait's start.
pub(crate) struct Wait {
    start: Instant,
    /// The wake the rounds hold, as the window's loop does.
    held: Option<Instant>,
    /// The rounds in a row that showed no work.
    idle: u32,
}

/// Starts a wait.
pub(crate) fn start() -> Wait {
    Wait {
        start: Instant::now(),
        held: None,
        idle: 0,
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

    /// Whether nothing can bring the state any more: the round begun at `began`,
    /// whose poll and look did not bring it, and the one before `acted` on nothing, and no job ran
    /// and no wake was armed. The wake is the shell's, taken and held as the window's loop holds
    /// it: the session's and the Timing Log drawer's.
    pub(crate) fn stalled(&mut self, shell: &mut Shell, began: Instant, acted: bool) -> bool {
        self.held = [self.held, shell.take_wake()].into_iter().flatten().max();
        let armed = self.held.is_some_and(|at| at > began);
        let works = acted || shell.session().busy() || armed;
        self.idle = if works { 0 } else { self.idle + 1 };
        self.idle >= 2
    }
}
