//! The removal of the store's files on its thread, in place, file by file, in slices between its
//! messages: closed documents' folders and other formats' and engine revisions', a Clear's
//! and the victims of a bound.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::PoisonError;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime};

use super::beside::is_folder;
use super::{Gate, Index, K_SUFFIXES, Names, QUEUE, Shared, Victim, most_files, victims};

/// A slice removes files, or reads names, for about so long, one at least: about 80 files.
///
pub(super) const SLICE: Duration = Duration::from_millis(2);

/// The empty file in the store's own folder while a Clear is not worked off: the next start goes on
/// with it.
const CLEAR: &str = "clear";

/// The marker of a Clear in the store's folder `root`.
pub(super) fn marker(root: &Path) -> PathBuf {
    root.join(CLEAR)
}

/// Leaves the marker, never through a link of its name; without it the Clear goes on, and ends with the
/// process.
pub(super) fn mark(root: &Path) {
    fs::File::create_new(marker(root)).ok();
}

/// What [`super::TileStore::keep`] asked last.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Asked {
    /// The documents open now.
    pub open: HashSet<[u8; 32]>,
    /// Whether the others' tiles go.
    pub delete: bool,
    /// Whether the thread ends once all is done: next to a file whose last window closed.
    pub ends: bool,
}

/// What follows a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum After {
    /// A slice of the lists.
    Slice,
    /// The removal of so many bytes and so many files.
    Remove(u64, u64),
    Nothing,
}

/// What follows a message that `wrote` so many bytes and files, with `unhandled` ones in the queue
/// and so many `held` on the disk: a slice after each would drain a long queue too
/// slowly and lose the screen's writes, and a disk over its bound is not to grow meanwhile.
pub(super) fn after_message(
    unhandled: usize,
    held: (u64, u64),
    wrote: (u64, u64),
    bound: u64,
) -> After {
    if unhandled <= QUEUE / 2 {
        return After::Slice;
    }
    let bytes = if held.0 > bound { wrote.0 } else { 0 };
    let files = if held.1 > most_files(bound) {
        wrote.1
    } else {
        0
    };
    if bytes == 0 && files == 0 {
        After::Nothing
    } else {
        After::Remove(bytes, files)
    }
}

/// A folder to empty of our files and to remove. Its names are read in slices too, and the removal
/// begins after the last of them.
struct Folder {
    path: PathBuf,
    /// The names left to read; `None` before the first and after the last.
    names: Option<fs::ReadDir>,
    read: bool,
    /// The files left to remove: the tiles and the temporaries, then the records.
    tiles: Vec<PathBuf>,
    records: Vec<PathBuf>,
}

/// What a folder gives next.
enum Next {
    /// A name was read.
    Name,
    /// This file is to go.
    File(PathBuf),
    /// All is done, and the folder removed unless it holds anything else.
    End,
}

impl Folder {
    fn new(path: PathBuf) -> Folder {
        Folder {
            path,
            names: None,
            read: false,
            tiles: Vec::new(),
            records: Vec::new(),
        }
    }

    /// The own folder of a revision: its documents' folders are entries of their own.
    fn of_revision(path: PathBuf) -> Folder {
        Folder {
            read: true,
            tiles: vec![marker(&path)],
            ..Folder::new(path)
        }
    }

    fn next(&mut self) -> Next {
        if !self.read {
            if self.names.is_none() {
                self.names = fs::read_dir(&self.path).ok();
            }
            if let Some(Ok(entry)) = self.names.as_mut().and_then(Iterator::next) {
                self.take(&entry);
            } else {
                (self.names, self.read) = (None, true);
            }
            return Next::Name;
        }
        match self.tiles.pop().or_else(|| self.records.pop()) {
            Some(path) => Next::File(path),
            None => {
                fs::remove_dir(&self.path).ok();
                Next::End
            }
        }
    }

    /// Takes a plain file whose name is ours.
    fn take(&mut self, entry: &fs::DirEntry) {
        match kind_of(entry) {
            Some(Ours::TileOrTemporary) => self.tiles.push(entry.path()),
            Some(Ours::Record) => self.records.push(entry.path()),
            None => {}
        }
    }
}

/// The ppis of a document's folder, by its names: those that have a tile, and the k records.
#[derive(Default)]
pub(super) struct Ppis {
    drawn: HashSet<String>,
    records: Vec<(String, PathBuf)>,
}

impl Ppis {
    pub fn take(&mut self, entry: &fs::DirEntry) {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { return };
        if let Some(tile) = name.strip_suffix(".tile") {
            // Before the k, the column and the row.
            let ppi = tile.rsplitn(4, '-').nth(3);
            if let Some(ppi) = ppi.filter(|ppi| !self.drawn.contains(*ppi)) {
                self.drawn.insert(ppi.to_owned());
            }
        } else if let Some(ppi) = (K_SUFFIXES.iter()).find_map(|suffix| name.strip_suffix(suffix)) {
            self.records.push((ppi.to_owned(), entry.path()));
        }
    }

    /// The records of the ppis with a tile, and of those with none left: one of these would skip the
    /// quick first tiles.
    pub fn records(self) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let (mut with, mut without) = (Vec::new(), Vec::new());
        for (ppi, path) in self.records {
            let drawn = self.drawn.contains(&ppi);
            if drawn { &mut with } else { &mut without }.push(path);
        }
        (with, without)
    }
}

/// The pass over a folder some of whose tiles went: its names, then the records left without a tile.
struct Pass {
    folder: PathBuf,
    names: Option<fs::ReadDir>,
    ppis: Ppis,
    records: Vec<PathBuf>,
}

impl Pass {
    fn new(folder: PathBuf) -> Pass {
        Pass {
            names: fs::read_dir(&folder).ok(),
            folder,
            ppis: Ppis::default(),
            records: Vec::new(),
        }
    }

    /// Reads a name or removes a record, sparing those `noted`; whether the pass goes on.
    fn step(&mut self, noted: &HashSet<PathBuf>, known: &Names) -> bool {
        if let Some(names) = &mut self.names {
            if let Some(Ok(entry)) = names.next() {
                self.ppis.take(&entry);
            } else {
                self.names = None;
                self.records = std::mem::take(&mut self.ppis).records().1;
            }
            return true;
        }
        let Some(record) = self.records.pop() else {
            fs::remove_dir(&self.folder).ok();
            return false;
        };
        if !noted.contains(&record) {
            fs::remove_file(&record).ok();
            known.forget(&record);
        }
        true
    }
}

/// The files that go for the bound. They stay in the index until their turn, so that it holds what
/// the disk does.
#[derive(Default)]
struct Bound {
    victims: std::vec::IntoIter<Victim>,
    /// The bytes of those left.
    bytes: u64,
    /// The folders some went from, each to be passed over once after the last victim.
    touched: BTreeSet<PathBuf>,
    pass: Option<Pass>,
}

impl Bound {
    fn is_empty(&self) -> bool {
        self.victims.len() == 0 && self.touched.is_empty() && self.pass.is_none()
    }

    /// Removes the next victim; its bytes. One used, written or removed since it was chosen is
    /// passed over.
    fn victim(&mut self, index: &mut Index, names: &Names) -> Option<u64> {
        loop {
            let victim = self.victims.next()?;
            self.bytes = self.bytes.saturating_sub(victim.bytes);
            let entry = index.files.get(&victim.path);
            if entry.is_none_or(|(_, used)| *used != victim.used) {
                continue;
            }
            // One that will not go leaves the index too: the next sweep finds it.
            fs::remove_file(&victim.path).ok();
            index.take(&victim.path);
            names.forget(&victim.path);
            if let Some(folder) = victim.path.parent()
                && !self.touched.contains(folder)
            {
                self.touched.insert(folder.to_path_buf());
            }
            return Some(victim.bytes);
        }
    }

    /// Removes a victim, or goes on with the pass over a folder, which begins `noted` anew.
    fn step(&mut self, index: &mut Index, names: &Names, noted: &mut Option<HashSet<PathBuf>>) {
        if self.victims.len() > 0 {
            self.victim(index, names);
            return;
        }
        if self.pass.is_none() {
            self.pass = self.touched.pop_first().map(Pass::new);
            *noted = Some(HashSet::new());
        }
        let noted_now = noted.get_or_insert_default();
        if !(self.pass.as_mut()).is_some_and(|pass| pass.step(noted_now, names)) {
            (self.pass, *noted) = (None, None);
        }
    }
}

/// A Clear taken up and not worked off.
struct Clear {
    /// What the store held then and still has: the index of old, in which nothing is looked up.
    going: Index,
    /// Every document's folder, the last one first.
    folders: Vec<Folder>,
}

impl Clear {
    /// Removes a file of those known, whatever its folder; its bytes.
    fn known(&mut self) -> Option<u64> {
        let path = self.going.files.keys().next()?.clone();
        fs::remove_file(&path).ok();
        self.going.take(&path)
    }
}

/// What the thread has still to remove, in the order of its lists: the closed documents, a Clear,
/// the bound, the other revisions; of a list of folders the last one first.
pub(super) struct Deletion {
    asked: Asked,
    /// The number of the state `asked` ([`Shared::asks`]).
    pub count: u64,
    /// The number of the last Clear taken up ([`Shared::generation`]), and of the last worked off.
    pub generation: u64,
    pub cleared: u64,
    /// The store's own documents that are not open.
    documents: Vec<Folder>,
    clear: Option<Clear>,
    bound: Bound,
    /// The folders of other formats and engine revisions.
    others: Vec<Folder>,
    /// The k records written since a Clear was taken up, or since the pass over a folder began: they
    /// are spared. `None` while neither goes.
    pub noted: Option<HashSet<PathBuf>>,
    /// The file the last message wrote, spared by the bound.
    pub keep: Option<PathBuf>,
    /// How long a slice goes on.
    slice: Duration,
}

impl Deletion {
    /// The start's list, the state 1: what other formats and engine revisions left in `folder`
    /// beside the store's own folder `name`. No Clear is taken up yet: one asked before, or left by
    /// a quit, has another number. Next to a file one written lately stays.
    pub fn at_start(shared: &Shared, folder: &Path, name: &str) -> Deletion {
        let mut others = Vec::new();
        let age = shared.beside.as_ref().map(|beside| beside.age);
        // The first opening by a new version has no folder of its own yet.
        let there = (shared.beside.as_ref()).is_none_or(|beside| is_folder(&beside.folder));
        let of = there.then(|| folders(folder));
        for (path, other) in of.into_iter().flatten() {
            shared.goes();
            if other != name && is_revision(&other) && age.is_none_or(|age| is_older(&path, age)) {
                others.push(Folder::of_revision(path.clone()));
                others.extend(documents(&path).map(|(path, _)| Folder::new(path)));
            }
        }
        Deletion {
            asked: Asked::default(),
            count: 1,
            generation: 0,
            cleared: 0,
            documents: Vec::new(),
            clear: None,
            bound: Bound::default(),
            others,
            noted: None,
            keep: None,
            slice: shared.slice,
        }
    }

    /// Takes up the Clear and the state asked last, when they are new ones; whether a Clear was.
    /// The state's list is read from the disk, for another copy may have written there.
    pub fn look(&mut self, shared: &Shared, index: &mut Index) -> bool {
        let generation = shared.generation.load(Ordering::SeqCst);
        let clear = generation != self.generation;
        if clear {
            self.generation = generation;
            self.take_up(shared, index);
        }
        if shared.asks.load(Ordering::SeqCst) == self.count {
            return clear;
        }
        {
            let asked = shared.asked.lock().unwrap_or_else(PoisonError::into_inner);
            self.asked = asked.clone();
            self.count = shared.asks.load(Ordering::SeqCst);
        }
        self.documents.clear();
        if self.asked.delete && shared.at_hand() {
            let closed = documents(&shared.root)
                .filter(|(_, hash)| self.skips(hash))
                .map(|(path, _)| Folder::new(path));
            self.documents = closed.collect();
        }
        clear
    }

    /// Begins a Clear: its marker first, for a quit may come before the first slice; the index moves
    /// whole into what is to go, to what an earlier Clear has left.
    fn take_up(&mut self, shared: &Shared, index: &mut Index) {
        let at_hand = shared.at_hand();
        if at_hand {
            mark(&shared.root);
        }
        let mut going = std::mem::take(index);
        if let Some(before) = self.clear.take() {
            going.join(before.going);
        }
        shared.names.clear();
        self.bound = Bound::default();
        self.noted = Some(HashSet::new());
        let folders = at_hand.then(|| documents(&shared.root));
        let folders = (folders.into_iter().flatten()).map(|(path, _)| Folder::new(path));
        self.clear = Some(Clear {
            going,
            folders: folders.collect(),
        });
    }

    /// Whether a tile of the document `hash` is not to be written.
    pub fn skips(&self, hash: &[u8; 32]) -> bool {
        self.asked.delete && !self.asked.open.contains(hash)
    }

    /// Whether no closed document's folder is left.
    pub fn documents_gone(&self) -> bool {
        self.documents.is_empty()
    }

    /// Whether nothing of the lists is left.
    pub fn is_empty(&self) -> bool {
        self.documents.is_empty()
            && self.clear.is_none()
            && self.bound.is_empty()
            && self.others.is_empty()
    }

    /// What a Clear has still to remove of the files that were known: their bytes and their number.
    pub fn going(&self) -> (u64, u64) {
        self.clear
            .as_ref()
            .map_or((0, 0), |clear| clear.going.held())
    }

    /// The file `path` was written: a Clear has it no more.
    pub fn written(&mut self, path: &Path) {
        if let Some(clear) = &mut self.clear {
            clear.going.take(path);
        }
    }

    /// Chooses what goes for `bound`, anew from the whole index, where it is passed by what the index
    /// holds less what the list still has.
    pub fn choose(&mut self, index: &Index, bound: u64, gate: &Gate) {
        let (bytes, files) = index.held();
        let left = u64::try_from(self.bound.victims.len()).unwrap_or(u64::MAX);
        if bytes.saturating_sub(self.bound.bytes) <= bound
            && files.saturating_sub(left) <= most_files(bound)
        {
            return;
        }
        let victims = victims(index, bound, self.keep.as_deref(), || gate.closed());
        self.bound.bytes = victims.iter().map(|victim| victim.bytes).sum();
        self.bound.victims = victims.into_iter();
    }

    /// Removes files whose paths are known already until so many `bytes` and `files` are gone
    /// ([`After::Remove`]).
    pub fn remove(&mut self, bytes: u64, files: u64, index: &mut Index, shared: &Shared) {
        let (mut freed, mut gone) = (0u64, 0);
        while freed < bytes || gone < files {
            shared.goes();
            let cleared = self.clear.as_mut().and_then(Clear::known);
            let Some(one) = cleared.or_else(|| self.bound.victim(index, &shared.names)) else {
                return;
            };
            freed = freed.saturating_add(one);
            gone += 1;
        }
    }

    /// Goes on with the lists for a slice, one name or file at least.
    pub fn slice(&mut self, shared: &Shared, index: &mut Index) {
        #[cfg(test)]
        shared.stall.pass();
        let started = Instant::now();
        while !self.is_empty() {
            shared.goes();
            self.step(&shared.root, index, &shared.names);
            if started.elapsed() >= self.slice {
                return;
            }
        }
    }

    fn step(&mut self, root: &Path, index: &mut Index, names: &Names) {
        if let Some(folder) = self.documents.last_mut() {
            match folder.next() {
                Next::Name => {}
                // A file that will not go stays in the index, and its folder with it.
                Next::File(path) => {
                    if removed(&path) {
                        index.take(&path);
                        self.written(&path);
                        names.forget(&path);
                    }
                }
                Next::End => {
                    self.documents.pop();
                }
            }
        } else if let Some(clear) = &mut self.clear {
            let Some(folder) = clear.folders.last_mut() else {
                fs::remove_file(marker(root)).ok();
                (self.clear, self.noted) = (None, None);
                self.cleared = self.generation;
                return;
            };
            match folder.next() {
                Next::Name => {}
                Next::File(path) => {
                    let noted = self.noted.as_ref();
                    let since = index.files.contains_key(&path)
                        || noted.is_some_and(|noted| noted.contains(&path));
                    if !since {
                        fs::remove_file(&path).ok();
                        clear.going.take(&path);
                    }
                }
                Next::End => {
                    clear.folders.pop();
                }
            }
        } else if !self.bound.is_empty() {
            self.bound.step(index, names, &mut self.noted);
        } else if let Some(folder) = self.others.last_mut() {
            // In no index, though their names are those of ours.
            match folder.next() {
                Next::Name => {}
                Next::File(path) => {
                    fs::remove_file(&path).ok();
                }
                Next::End => {
                    self.others.pop();
                }
            }
        }
    }
}

/// Removes the file `path`; whether it is not there now.
fn removed(path: &Path) -> bool {
    match fs::remove_file(path) {
        Ok(()) => true,
        Err(error) => error.kind() == io::ErrorKind::NotFound,
    }
}

/// Whether nothing was written for `age` in a revision's folder `path`, by its own time and those of its
/// documents' folders. One whose time does not come, or is still to come, is not.
fn is_older(path: &Path, age: Duration) -> bool {
    let now = SystemTime::now();
    let old = |path: &Path| {
        let written = fs::metadata(path).and_then(|meta| meta.modified());
        written.is_ok_and(|at| now.duration_since(at).is_ok_and(|since| since >= age))
    };
    old(path) && documents(path).all(|(path, _)| old(&path))
}

/// The documents' folders in the store's folder `root`, with their hashes.
pub(super) fn documents(root: &Path) -> impl Iterator<Item = (PathBuf, [u8; 32])> {
    folders(root).filter_map(|(path, name)| Some((path, hash_of(&name)?)))
}

/// The plain folders in `folder` with their names; no link is followed.
fn folders(folder: &Path) -> impl Iterator<Item = (PathBuf, String)> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| Some((entry.path(), entry.file_name().into_string().ok()?)))
}

/// A file of a document's folder by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    let (of, number) = temporary.rsplit_once('.')?;
    (is_number(number) && whole(of).is_some()).then_some(Ours::TileOrTemporary)
}

/// What the plain file `entry` of a document's folder is; `None` for a link too.
fn kind_of(entry: &fs::DirEntry) -> Option<Ours> {
    let plain = entry.file_type().is_ok_and(|kind| kind.is_file());
    entry.file_name().to_str().filter(|_| plain).and_then(ours)
}

/// Whether `entry` is a plain file of a name of ours.
pub(super) fn is_ours(entry: &fs::DirEntry) -> bool {
    kind_of(entry).is_some()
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
pub(super) fn hash_of(name: &str) -> Option<[u8; 32]> {
    if !is_hex(name, 64) {
        return None;
    }
    let mut hash = [0u8; 32];
    for (at, byte) in hash.iter_mut().enumerate() {
        *byte = u8::from_str_radix(name.get(2 * at..2 * at + 2)?, 16).ok()?;
    }
    Some(hash)
}
