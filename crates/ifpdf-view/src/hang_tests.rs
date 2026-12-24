//! The hang guard of this test binary's waits: a wait ends when its state comes,
//! and keeps the clock only so that a real hang still ends the run. The first wait that reaches
//! the guard marks the binary; every later wait then fails at once, so a deadlocked job costs one
//! guard per binary, not one per waiting test.

use std::fmt::Display;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The hang guard of every wait in this binary, not a speed check.
pub(crate) const HANG: Duration = Duration::from_secs(15 * 60);

/// Set by the first wait that reached [`HANG`].
static HUNG: AtomicBool = AtomicBool::new(false);

/// A wait's start.
pub(crate) struct Wait(Instant);

/// Starts a wait.
pub(crate) fn start() -> Wait {
    Wait(Instant::now())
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
        if self.0.elapsed() >= HANG {
            HUNG.store(true, Ordering::SeqCst);
            panic!("{what}: no end within the hang guard of {HANG:?}");
        }
    }
}
