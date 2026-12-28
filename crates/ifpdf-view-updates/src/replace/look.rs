//! The look at a start: what a helper
//! that died, or a program that died while it staged a new version, left behind; and in the new
//! version, what the helper that waits for it cannot delete: itself.

use std::fs::File;
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::press::{LEAVES, hold_soon};
use super::{
    Error, FAILED, Failed, Left, Limits, Mark, Own, PLAN, Plan, REOPEN, STARTED, WANTED, clear,
    delete, hold, is_there, place, read, write, write_bytes,
};
use crate::running::Running;
use crate::{Stop, System, fetch, signed};

/// The pause between two tries to delete a helper's file that is still in use.
const AGAIN: Duration = Duration::from_millis(500);

/// What is left to be deleted, a job's work.
#[derive(Debug)]
pub struct Rest {
    /// The folder's lock, held until it is done; none while a helper is at work, which has it.
    lock: Option<File>,
    folder: PathBuf,
    state: PathBuf,
    system: System,
    left: Option<Left>,
    /// This is the new version: the old one stays until this one has drawn its window.
    pub waits: bool,
}

/// Looks, before the files to open again are taken. None: nothing is there, a helper is at work
/// for another version than this one, or this copy is not the one to look: `running` was refused,
/// or it stands at another place.
pub fn look(own: &Own<'_>, running: &Running) -> Option<Rest> {
    let folder = own.folder();
    if running.late() || !folder.is_dir() {
        return None;
    }
    let lock = match hold(&folder) {
        Ok(lock) => Some(lock),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => None,
        Err(_) => return None,
    };
    let mut rest = Rest {
        lock,
        system: own.asked.system,
        left: Left::read(&folder),
        folder,
        state: own.state.to_path_buf(),
        waits: false,
    };
    if rest.lock.is_none() {
        // All that lies there is the helper's: nothing of it is touched now.
        let left = rest.left.as_ref()?;
        let ours = place(rest.system, own.file).as_ref() == Some(&left.place)
            && own
                .build()
                .is_some_and(|ours| left.mark.build() == Some(ours));
        rest.waits = true;
        return ours.then_some(rest);
    }
    let Some(left) = &rest.left else {
        // A plan that does not read is none.
        delete(&rest.folder.join(PLAN));
        return Some(rest);
    };
    if place(rest.system, own.file).as_ref() != Some(&left.place) {
        return None;
    }
    let copy = rest.folder.join(REOPEN);
    if let Ok(list) = std::fs::read(&copy) {
        let started: Option<Mark> = read(&own.state.join(STARTED));
        let opened = started.is_some_and(|mark| mark.attempt == left.mark.attempt);
        let lies = std::fs::metadata(own.state.join(REOPEN)).is_ok_and(|list| list.len() > 0);
        if !opened
            && !lies
            && let Err(error) = write_bytes(own.state, REOPEN, &list)
        {
            tracing::warn!(%error, "the files to open again are lost");
        }
        delete(&copy);
    }
    let older = own.build().zip(left.mark.build());
    let older = older.is_some_and(|(ours, new)| ours < new);
    let failed: Option<Failed> = read(&own.state.join(FAILED));
    if older && failed.is_none_or(|failed| failed.mark.attempt != left.mark.attempt) {
        let mut failed = Failed::new(&left.mark, &Error::Interrupted);
        let plan: Option<Plan> = read(&rest.folder.join(PLAN));
        let of =
            plan.and_then(|plan| signed::read(plan.text.as_bytes(), own.keys, &own.asked).ok());
        let package = of.map(|of| fetch::package(&own.cache.join(fetch::FOLDER), &of.file));
        failed.package = package.filter(|package| package.is_file());
        if let Err(error) = write(own.state, FAILED, &failed) {
            tracing::warn!(%error, "the reason is not written");
        }
    }
    delete(&own.state.join(WANTED));
    delete(&own.state.join(STARTED));
    rest.waits = !older;
    Some(rest)
}

impl Rest {
    /// Deletes it, once the window is drawn. What cannot be deleted yet stays, with the plan, for
    /// the next start. Where the helper that started this version is still at work this waits for
    /// its end, up to `limits.helper`: never on the thread of the window.
    pub fn clear(self, limits: &Limits) {
        if self.lock.is_some() {
            clear(&self.folder, self.system, self.left.as_ref());
            return;
        }
        let _lock = match hold_soon(&self.folder, limits.helper, &Stop::new()) {
            Ok(lock) => lock,
            Err(error) => {
                tracing::warn!(%error, "what the update left is there until the next start");
                return;
            }
        };
        let left = Left::read(&self.folder);
        match &left {
            // The helper died after the mark: the old version is needed no more. The copy of the
            // list goes first, as the helper has it: a quit may end this thread at any moment.
            Some(left) if left.mark.is_answered(&self.state) => {
                delete(&self.folder.join(REOPEN));
                Mark::forget(&self.state);
            }
            None if !is_there(&self.folder.join(PLAN)) => {}
            // A helper that died on its way back, or one more press, whose helper is about to take
            // the lock: the next start sees to it.
            _ => return,
        }
        // Windows deletes no file of a program that runs, and the helper gives its lock up a
        // moment before its end.
        let until = Instant::now() + LEAVES;
        while !clear(&self.folder, self.system, left.as_ref()) && Instant::now() < until {
            std::thread::sleep(AGAIN);
        }
    }
}
