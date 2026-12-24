//! The look at a start: what a helper
//! that died, or a program that died while it staged a new version, left behind.

use std::fs::File;
use std::path::PathBuf;

use super::{
    Error, FAILED, Failed, Left, Mark, Own, PLAN, Plan, REOPEN, STARTED, WANTED, clear, delete,
    hold, place, read, write, write_bytes,
};
use crate::running::Running;
use crate::{System, fetch, signed};

/// What is left to be deleted, a job's work; the folder's lock is held until it is done.
#[derive(Debug)]
pub struct Rest {
    _lock: File,
    folder: PathBuf,
    system: System,
    left: Option<Left>,
    /// This is the new version: the old one stays until this one has drawn its window.
    pub waits: bool,
}

/// Looks, before the files to open again are taken. None: nothing is there, a helper is at work,
/// or this copy is not the one to look: `running` was refused, or it stands at another place.
pub fn look(own: &Own<'_>, running: &Running) -> Option<Rest> {
    let folder = own.folder();
    if running.late() || !folder.is_dir() {
        return None;
    }
    let lock = hold(&folder).ok()?;
    let mut rest = Rest {
        _lock: lock,
        system: own.asked.system,
        left: Left::read(&folder),
        folder,
        waits: false,
    };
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
    /// Deletes it. What cannot be deleted yet stays, with the plan, for the next start.
    pub fn clear(self) {
        clear(&self.folder, self.system, self.left.as_ref());
    }
}
