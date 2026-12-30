//! One owner of the system's folder of tiles: the first copy of the program writes it, and
//! another works from memory until the folder is free. So the bound holds for both, and no copy
//! deletes the tiles another counts on. No places next to files here: several computers share those.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use super::deletion::marker;
use super::{Message, Shared, make_folder};

/// The file in the folder above the revisions', for a copy removes other revisions' folders too. It is
/// never removed: another copy may have it open.
const LOCK: &str = "lock";

/// The lock of the folder, held or waited for; it goes with its last handle, so also with a process
/// that crashed.
pub(super) struct Lock {
    /// `None` on a file system without locks: the store works without one.
    file: Option<File>,
    /// Whether another copy had it at the first try.
    pub theirs: bool,
    /// How long between two tries.
    again: Duration,
    /// Called once the folder is this copy's.
    pub wake: Arc<dyn Fn() + Send + Sync>,
}

impl Lock {
    /// Tries the lock of `folder` once.
    pub fn of(folder: &Path, again: Duration, wake: Arc<dyn Fn() + Send + Sync>) -> Lock {
        let (file, theirs) = match open(&folder.join(LOCK)) {
            Ok(file) => {
                let theirs = !free(&file);
                (Some(file), theirs)
            }
            Err(error) => {
                tracing::debug!(%error, "the tile store works without a lock");
                (None, false)
            }
        };
        if theirs {
            tracing::info!(
                "another copy of the program has the tile cache on the disk: this one keeps its tiles \
                 in memory until the cache is free"
            );
        }
        Lock {
            file,
            theirs,
            again,
            wake,
        }
    }

    /// Waits on the store's thread until the folder is this copy's, then opens the store; `false`: the
    /// store ends before. Until then no message has anything to do, for the store takes no tile: the
    /// bound, a Clear and the state asked last stand in [`Shared`].
    pub fn wait(&self, shared: &Shared, receiver: &Receiver<Message>) -> bool {
        let mut next = Instant::now() + self.again;
        loop {
            match receiver.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(_) => shared.pending.finish(),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return false,
            }
            if shared.gate.closed() {
                return false;
            }
            if Instant::now() < next {
                continue;
            }
            if self.file.as_ref().is_none_or(free) {
                break;
            }
            next = Instant::now() + self.again;
        }
        make_folder(&shared.root).ok();
        // The other copy's Clear that its quit cut short.
        if marker(&shared.root).exists() {
            shared.generation.fetch_add(1, Ordering::SeqCst);
        }
        shared.shut.store(false, Ordering::SeqCst);
        tracing::info!("the tile cache on the disk is free: this copy has it now");
        true
    }
}

fn open(path: &Path) -> io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// Whether the folder may be used: its lock is this copy's now, or its file system has none.
fn free(file: &File) -> bool {
    match file.try_lock() {
        Ok(()) => true,
        Err(TryLockError::WouldBlock) => false,
        Err(TryLockError::Error(error)) => {
            tracing::debug!(%error, "the tile store works without a lock");
            true
        }
    }
}
