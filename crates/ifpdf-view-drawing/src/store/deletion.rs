//! The deletion of closed documents' folders, and of other formats' and engine revisions', on the
//! store's thread: in place, file by file, in slices between its messages.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::{Cells, Index, K_SUFFIXES, Shared, forget};

/// A slice deletes files for about so long, one file at least: about 80 files.
///
const SLICE: Duration = Duration::from_millis(2);

/// What [`super::TileStore::keep`] asked last.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Asked {
    /// The documents open now.
    pub open: HashSet<[u8; 32]>,
    /// Whether the others' tiles go.
    pub delete: bool,
}

/// A folder to empty of our files and to remove.
struct Folder {
    path: PathBuf,
    /// The files left to delete, the last one first; `None` until its names are read. A
    /// revision's own folder has none: its documents' folders are entries of their own.
    files: Option<Vec<PathBuf>>,
}

impl Folder {
    fn new(path: PathBuf) -> Folder {
        Folder { path, files: None }
    }
}

/// The folders the thread has still to delete, the last one of each list first.
pub(super) struct Deletion {
    asked: Asked,
    /// The number of the state `asked` ([`Shared::asks`]).
    pub count: u64,
    /// The store's own documents that are not open.
    documents: Vec<Folder>,
    /// The folders of other formats and engine revisions.
    others: Vec<Folder>,
}

impl Deletion {
    /// The start's list, the state 1: what other formats and engine revisions left in `folder`
    /// beside the store's own folder `name`.
    pub fn at_start(folder: &Path, name: &str) -> Deletion {
        let mut others = Vec::new();
        for (path, other) in folders(folder) {
            if other != name && is_revision(&other) {
                others.push(Folder {
                    path: path.clone(),
                    files: Some(Vec::new()),
                });
                let documents = folders(&path).filter(|(_, name)| hash_of(name).is_some());
                others.extend(documents.map(|(path, _)| Folder::new(path)));
            }
        }
        Deletion {
            asked: Asked::default(),
            count: 1,
            documents: Vec::new(),
            others,
        }
    }

    /// Takes the state asked last, when it is a new one: its list is read from the disk, for
    /// another copy may have written there.
    pub fn look(&mut self, shared: &Shared) {
        if shared.asks.load(Ordering::SeqCst) == self.count {
            return;
        }
        {
            let asked = shared.asked.lock().unwrap_or_else(PoisonError::into_inner);
            self.asked = asked.clone();
            self.count = shared.asks.load(Ordering::SeqCst);
        }
        self.documents.clear();
        if self.asked.delete {
            let closed = folders(&shared.root)
                .filter(|(_, name)| hash_of(name).is_some_and(|hash| self.skips(&hash)));
            let closed: Vec<Folder> = closed.map(|(path, _)| Folder::new(path)).collect();
            self.documents = closed;
        }
    }

    /// Whether a tile of the document `hash` is not to be written.
    pub fn skips(&self, hash: &[u8; 32]) -> bool {
        self.asked.delete && !self.asked.open.contains(hash)
    }

    /// Whether nothing of the list is left.
    pub fn is_empty(&self) -> bool {
        self.documents.is_empty() && self.others.is_empty()
    }

    /// Deletes files for [`SLICE`], one at least, the closed documents' first. A file that will
    /// not go stays in `index`, and its folder with it.
    pub fn slice(&mut self, index: &mut Index, cells: &Mutex<Cells>) {
        let started = Instant::now();
        loop {
            // The files of other revisions are in no index, and their names are those of ours.
            let own = !self.documents.is_empty();
            let list = if own {
                &mut self.documents
            } else {
                &mut self.others
            };
            let Some(folder) = list.last_mut() else {
                return;
            };
            let files = (folder.files).get_or_insert_with(|| our_files(&folder.path));
            if let Some(path) = files.pop() {
                let gone = match fs::remove_file(&path) {
                    Ok(()) => true,
                    Err(error) => error.kind() == io::ErrorKind::NotFound,
                };
                if own && gone {
                    if let Some((bytes, _)) = index.files.remove(&path) {
                        index.total = index.total.saturating_sub(bytes);
                    }
                    forget(cells, &path);
                }
            } else {
                // Leaves a folder that holds anything else.
                fs::remove_dir(&folder.path).ok();
                list.pop();
            }
            if started.elapsed() >= SLICE {
                return;
            }
        }
    }
}

/// The plain folders in `folder` with their names; no link is followed.
fn folders(folder: &Path) -> impl Iterator<Item = (PathBuf, String)> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| Some((entry.path(), entry.file_name().into_string().ok()?)))
}

/// The plain files of a document's folder whose names are ours, in the order [`Folder::files`]
/// has: the k records are deleted last.
fn our_files(document: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(document).into_iter().flatten().flatten();
    let mut files: Vec<(Ours, PathBuf)> = entries
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| Some((ours(entry.file_name().to_str()?)?, entry.path())))
        .collect();
    files.sort_unstable();
    files.into_iter().map(|(_, path)| path).collect()
}

/// A file of a document's folder by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Ours {
    Record,
    TileOrTemporary,
}

/// What the file `name` of a document's folder is, `None` when the name is not ours: a tile
/// ([`super::tile_name`]), a k record ([`super::k_name`]), or the temporary of either.
fn ours(name: &str) -> Option<Ours> {
    let whole = |name: &str| {
        if let Some(stem) = name.strip_suffix(".tile") {
            return is_stem(stem, 5).then_some(Ours::TileOrTemporary);
        }
        let stem = K_SUFFIXES
            .iter()
            .find_map(|suffix| name.strip_suffix(suffix))?;
        is_stem(stem, 2).then_some(Ours::Record)
    };
    let Some(temporary) = name.strip_suffix(".tmp") else {
        return whole(name);
    };
    let (of, pid) = temporary.rsplit_once('.')?;
    (is_number(pid) && whole(of).is_some()).then_some(Ours::TileOrTemporary)
}

/// Whether `stem` is the drawing options, 16 hex digits, and `numbers` numbers after them.
fn is_stem(stem: &str, numbers: usize) -> bool {
    let mut parts = stem.split('-');
    parts.next().is_some_and(|options| is_hex(options, 16))
        && parts.clone().count() == numbers
        && parts.all(is_number)
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// Whether `text` is `digits` hex digits as [`super::hex`] writes them.
fn is_hex(text: &str, digits: usize) -> bool {
    text.len() == digits && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whether `name` is of a format's and an engine revision's folder: `<digits>-<12 hex>`.
fn is_revision(name: &str) -> bool {
    name.split_once('-')
        .is_some_and(|(format, rev)| is_number(format) && is_hex(rev, 12))
}

/// The document's hash a folder is named by.
fn hash_of(name: &str) -> Option<[u8; 32]> {
    if !is_hex(name, 64) {
        return None;
    }
    let mut hash = [0u8; 32];
    for (at, byte) in hash.iter_mut().enumerate() {
        *byte = u8::from_str_radix(name.get(2 * at..2 * at + 2)?, 16).ok()?;
    }
    Some(hash)
}
