//! `running.lock` in the program's state folder: every
//! running copy holds it shared from its start, and the one that hands its package over, or whose
//! program is replaced, holds it alone, so no other copy keeps the program's file meanwhile.
//! A copy that starts then is refused it and holds `running-late.lock` instead: it is seen, and
//! leaves the files to open again to the start they are for ([`Running::late`]).

use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The file's name in the state folder.
pub const FILE: &str = "running.lock";
/// The file of the copies refused the first one.
pub const LATE: &str = "running-late.lock";

/// This copy's hold of the locks, until it is dropped: at the latest the end of the process.
#[derive(Debug, Default)]
pub struct Running {
    /// None in a folder that cannot be written or has no locks: this copy goes on as if alone.
    lock: Option<File>,
    late_lock: Option<File>,
    late: AtomicBool,
}

impl Running {
    /// Takes the lock in `folder` shared. While another copy holds it alone this one takes the
    /// late one: that copy is about to end.
    pub fn begin(folder: &Path) -> Running {
        let open = |name: &str| {
            std::fs::create_dir_all(folder)?;
            OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(folder.join(name))
        };
        let open = |name: &str| {
            open(name).inspect_err(
                |error| tracing::warn!(%error, name, "the running copies cannot see one another"),
            )
        };
        let running = Running {
            lock: open(FILE).ok(),
            late_lock: open(LATE).ok(),
            late: AtomicBool::new(false),
        };
        running.share();
        running
    }

    /// Whether another copy held the lock alone when this one asked for it. A folder without
    /// locks is no such refusal.
    pub fn late(&self) -> bool {
        self.late.load(Ordering::Relaxed)
    }

    /// Asks for both locks alone, without waiting, and keeps the first; whether this is the only
    /// copy that runs. Refused, it holds what it held before.
    pub fn alone(&self) -> bool {
        self.unlock();
        let alone = alone(self.lock.as_ref()) && alone(self.late_lock.as_ref());
        // The late one was asked for alone: whoever starts now takes it.
        if let Some(late) = &self.late_lock {
            let _ = late.unlock();
        }
        if alone {
            self.late.store(false, Ordering::Relaxed);
        } else {
            self.share();
        }
        alone
    }

    /// Takes the lock shared again, after [`Running::alone`] or at the start.
    pub fn share(&self) {
        self.unlock();
        let Some(lock) = &self.lock else { return };
        let refused = match lock.try_lock_shared() {
            Ok(()) => false,
            Err(TryLockError::WouldBlock) => true,
            Err(TryLockError::Error(error)) => {
                tracing::warn!(%error, "the lock of the running copies is not held");
                false
            }
        };
        self.late.store(refused, Ordering::Relaxed);
        let Some(late) = self.late_lock.as_ref().filter(|_| refused) else {
            return;
        };
        // Whoever asks for it alone gives it up at once.
        for _ in 0..20 {
            match late.try_lock_shared() {
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(5)),
                Ok(()) => return,
                Err(TryLockError::Error(error)) => {
                    tracing::warn!(%error, "the lock of the late copies is not held");
                    return;
                }
            }
        }
        tracing::warn!("the lock of the late copies is not held");
    }

    /// Gives both up. Windows calls the unlock of a file without a lock an error, and a second
    /// lock over a held one is not specified (`File::try_lock`).
    fn unlock(&self) {
        for lock in [&self.lock, &self.late_lock].into_iter().flatten() {
            let _ = lock.unlock();
        }
    }
}

/// By name, not by the closing alone: a process that is being started has a copy of the open files.
impl Drop for Running {
    fn drop(&mut self) {
        self.unlock();
    }
}

/// Takes `lock` alone; true too where there are no locks.
fn alone(lock: Option<&File>) -> bool {
    match lock.map(File::try_lock) {
        None | Some(Ok(())) => true,
        Some(Err(TryLockError::WouldBlock)) => false,
        Some(Err(TryLockError::Error(error))) => {
            tracing::warn!(%error, "the state folder has no locks: gone on as if alone");
            true
        }
    }
}
