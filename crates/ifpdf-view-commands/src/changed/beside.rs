//! The FDF and XFDF files beside a PDF:
//! the thread of the PDF's path looks at them and reads them ([`Neighbors`]), and the session
//! keeps for each document what is due of them ([`Besides`]) until a job on the lane apart has read
//! the bytes (`super::super::comments`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::slice::from_ref;
use std::sync::Arc;

use ifpdf_view_browse::COMMENTS;
use ifpdf_view_document::comments::{BESIDE_BYTES, BesideForm};
use ifpdf_view_host::watch::Look;
use ifpdf_view_host::{HostError, Stop};

use super::super::{Document, DocumentId, Session, WindowId};
use super::thread::{Asked, Ops, Thread};
use crate::jobs::Jobs;

/// A file beside the PDF, as it was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::session) struct BesideFile {
    pub form: BesideForm,
    /// As it was opened; none: not Unicode.
    pub path: Option<String>,
    pub name: String,
    pub length: u64,
    pub bytes: Result<Vec<u8>, Closed>,
}

/// Why a file beside the PDF gave no bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::session) enum Closed {
    /// Larger than [`BESIDE_BYTES`]: it was not opened.
    Large,
    /// Written meanwhile, or held by another program: the next look reads it again.
    Held,
    /// The system refused it.
    Refused,
}

/// What a reading of the files beside the PDF gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::session) struct BesideRead {
    /// Its number where it was asked for, 0 where a look found a change.
    pub number: u64,
    /// The files are not those read before.
    pub changed: bool,
    /// None where what was read before holds: the PDF itself is not seen now, nor is a file.
    pub files: Option<Arc<Vec<BesideFile>>>,
}

/// A file found under one of its names.
type Found = Option<(PathBuf, Look)>;

/// The place of a file of one form.
struct Slot {
    form: BesideForm,
    /// The name, and the same in capitals.
    names: [PathBuf; 2],
    /// What was read; none where that is not known.
    known: Option<Found>,
    /// What the last look found instead.
    differs: Option<Found>,
    /// The version whose reading ended in [`Closed::Held`].
    held: Option<Found>,
}

/// The files beside the PDF at a path, with no thread and no clock of their own.
pub(super) struct Neighbors {
    slots: [Slot; 2],
}

impl Neighbors {
    pub(super) fn new(path: &Path) -> Neighbors {
        let slot = |form, plain, capitals| Slot {
            form,
            names: [path.with_extension(plain), path.with_extension(capitals)],
            known: None,
            differs: None,
            held: None,
        };
        Neighbors {
            slots: [
                slot(BesideForm::Xfdf, "xfdf", "XFDF"),
                slot(BesideForm::Fdf, "fdf", "FDF"),
            ],
        }
    }

    /// One look, right after the one that found the PDF, or did not (`seen`): whether to look again
    /// soon, and the files read where one of them came to rest as another version.
    pub(super) fn turn(
        &mut self,
        ops: &Ops,
        seen: bool,
        stop: &Stop,
    ) -> (bool, Option<BesideRead>) {
        let (mut soon, mut rests) = (false, false);
        for slot in &mut self.slots {
            // A share that drops out takes the PDF along: nothing is known of the files then.
            if !seen {
                slot.differs = None;
                continue;
            }
            let found = slot.find(ops);
            // Nothing there where nothing was ever read is no news.
            let never = slot.known.is_none() && slot.held.is_none() && found.is_none();
            if never || slot.known.as_ref() == Some(&found) {
                slot.differs = None;
            } else if slot.differs.as_ref() == Some(&found) {
                rests = true;
            } else {
                slot.differs = Some(found);
                soon = true;
            }
        }
        if !rests || soon {
            return (soon, None);
        }
        let read = self.read(ops, 0, stop, |_| true).ok();
        (false, read.filter(|read| read.changed))
    }

    /// Reads the files that are there now, as the reading `number`; whether the PDF is `seen` is
    /// asked only where a file read before is gone.
    pub(super) fn read(
        &mut self,
        ops: &Ops,
        number: u64,
        stop: &Stop,
        seen: impl Fn(&Ops) -> bool,
    ) -> Result<BesideRead, HostError> {
        let found: Vec<Found> = self.slots.iter().map(|slot| slot.find(ops)).collect();
        let gone = (self.slots.iter().zip(&found))
            .any(|(slot, found)| found.is_none() && slot.known.iter().any(Option::is_some));
        if gone && !seen(ops) {
            return Ok(BesideRead {
                number,
                changed: false,
                files: None,
            });
        }
        let mut files = Vec::new();
        for (slot, found) in self.slots.iter().zip(&found) {
            let Some((path, look)) = found else {
                continue;
            };
            let bytes = if look.length > BESIDE_BYTES {
                Err(Closed::Large)
            } else {
                match (ops.read)(path, from_ref(&look.version), 0..look.length, stop) {
                    Ok(bytes) => Ok(bytes),
                    Err(HostError::Stopped) => return Err(HostError::Stopped),
                    Err(HostError::Changed | HostError::NotFound) => Err(Closed::Held),
                    Err(_) => Err(Closed::Refused),
                }
            };
            files.push(BesideFile {
                form: slot.form,
                path: path.to_str().map(str::to_owned),
                name: (path.file_name().unwrap_or_default())
                    .to_string_lossy()
                    .into_owned(),
                length: look.length,
                bytes,
            });
        }
        let mut changed = false;
        for (slot, found) in self.slots.iter_mut().zip(found) {
            let held = (files.iter())
                .any(|file| file.form == slot.form && file.bytes == Err(Closed::Held));
            if held {
                changed |= slot.held.as_ref() != Some(&found);
                slot.known = None;
                slot.differs = Some(found.clone());
                slot.held = Some(found);
            } else {
                changed |= slot.known.as_ref() != Some(&found);
                slot.known = Some(found);
                slot.differs = None;
                slot.held = None;
            }
        }
        Ok(BesideRead {
            number,
            changed,
            files: Some(Arc::new(files)),
        })
    }
}

impl Slot {
    /// The file under its name, else under the one in capitals: a disk that ignores case would give
    /// it twice.
    fn find(&self, ops: &Ops) -> Found {
        (self.names.iter()).find_map(|name| Some((name.clone(), (ops.look)(name)?)))
    }
}

/// What is due of the files beside one document's PDF.
#[derive(Default)]
struct Beside {
    /// The reading asked for that has not ended.
    reads: Option<u64>,
    /// The files read, until a job takes them.
    files: Option<Arc<Vec<BesideFile>>>,
    /// The reading due at once and the job after it have not ended.
    due: bool,
    /// The names of the files whose comments are listed.
    listed: Vec<String>,
}

impl Beside {
    /// A reading or a job ended.
    fn rest(&mut self) {
        self.due &= self.reads.is_some() || self.files.is_some();
    }
}

/// The files beside the PDFs of the documents shown; none of a document while the extension is off.
#[derive(Default)]
pub(in crate::session) struct Besides(HashMap<DocumentId, Beside>);

impl Besides {
    /// Whether a reading due at once has not ended, nor the job after it.
    pub(super) fn reading(&self) -> bool {
        self.0.values().any(|beside| beside.due)
    }

    /// [`Besides::reading`] of one document.
    pub(in crate::session) fn reads(&self, id: DocumentId) -> bool {
        self.0.get(&id).is_some_and(|beside| beside.due)
    }

    /// The first document whose files wait for a job, of those `ready` for it.
    pub(in crate::session) fn waits(
        &self,
        ready: impl Fn(DocumentId) -> bool,
    ) -> Option<DocumentId> {
        let waits = self.0.iter().filter(|(_, beside)| beside.files.is_some());
        waits.map(|(id, _)| *id).filter(|id| ready(*id)).min()
    }

    pub(in crate::session) fn take(&mut self, id: DocumentId) -> Option<Arc<Vec<BesideFile>>> {
        self.0.get_mut(&id)?.files.take()
    }

    /// The files of `id` taken are done with; `listed` the names of those now listed, none where
    /// nothing changed. False where the document is no longer among those shown.
    pub(in crate::session) fn done(&mut self, id: DocumentId, listed: Option<Vec<String>>) -> bool {
        let Some(beside) = self.0.get_mut(&id) else {
            return false;
        };
        if let Some(listed) = listed {
            beside.listed = listed;
        }
        beside.rest();
        true
    }
}

impl Session {
    /// Whether the files beside the PDF of `document` are read.
    pub(super) fn reads_beside(&self, document: &Document) -> bool {
        self.extension_on(COMMENTS) && document.made().is_none()
    }

    /// The documents shown whose files are read, by the path of each.
    fn beside_shown(&self) -> Vec<(PathBuf, DocumentId)> {
        let of = |window: &WindowId| {
            let id = self.views.get(window)?.document?;
            let reads = self.reads_beside(&self.documents.get(&id)?.document);
            reads.then_some((self.watched_path(*window)?, id))
        };
        self.windows.iter().filter_map(of).collect()
    }

    /// Asks for a reading at once for each document that has had none, and forgets those gone.
    pub(super) fn need_beside(&mut self, jobs: &Jobs) {
        let shown = self.beside_shown();
        let besides = &mut self.files.beside.0;
        besides.retain(|id, _| shown.iter().any(|(_, shown)| shown == id));
        let new: Vec<(PathBuf, DocumentId)> = (shown.into_iter())
            .filter(|(_, id)| !besides.contains_key(id))
            .collect();
        self.read_beside(&new, jobs);
    }

    /// The person reloads the PDF of `window`: the files beside it are read anew too, for a PDF that
    /// holds the bytes shown brings no new document.
    pub(super) fn beside_anew(&mut self, window: WindowId, jobs: &Jobs) {
        let path = self.watched_path(window);
        let mut of = self.beside_shown();
        of.retain(|(shown, _)| Some(shown) == path.as_ref());
        self.read_beside(&of, jobs);
    }

    fn read_beside(&mut self, of: &[(PathBuf, DocumentId)], jobs: &Jobs) {
        let mut asked: Vec<(&PathBuf, u64)> = Vec::new();
        for (path, id) in of {
            let before = asked.iter().find(|(other, _)| *other == path);
            let number = if let Some((_, number)) = before {
                *number
            } else {
                let ops = Arc::clone(&self.files.ops);
                let start = || {
                    let asked = Asked {
                        beside: true,
                        ..Asked::default()
                    };
                    Thread::start(path.clone(), asked, ops, jobs.waker())
                };
                let thread = self.files.threads.entry(path.clone());
                let number = thread.or_insert_with(start).read_beside();
                asked.push((path, number));
                number
            };
            let beside = self.files.beside.0.entry(*id).or_default();
            beside.reads = Some(number);
            beside.due = true;
        }
    }

    /// A reading of the files beside the PDF at `path` ended: the documents that asked for it, and all
    /// of the path where the files are others than before, have them read by a job.
    pub(super) fn beside_read(&mut self, path: &Path, read: &BesideRead) -> bool {
        let mut any = false;
        for (of, id) in self.beside_shown() {
            let Some(beside) = self.files.beside.0.get_mut(&id).filter(|_| of == path) else {
                continue;
            };
            let asked = beside.reads.is_some_and(|number| number <= read.number);
            if asked {
                beside.reads = None;
            }
            if !asked && !read.changed {
                continue;
            }
            // What was listed stays while its file is held.
            let held = |file: &BesideFile| {
                file.bytes == Err(Closed::Held) && beside.listed.contains(&file.name)
            };
            if let Some(files) = &read.files
                && !files.iter().any(held)
            {
                beside.files = Some(Arc::clone(files));
            }
            beside.rest();
            any = true;
        }
        any
    }
}
