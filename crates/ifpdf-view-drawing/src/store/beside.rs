//! The places next to files: the folder `<PDF>.ifpdf-cache`, laid out as the system's.
//! A reading place is the names its opening found; a writing place has the
//! store's machine behind it too, on a thread of its own. A share may hang and a folder may be a
//! stranger's: every operation there has a limit, and no link is followed.

use std::collections::{BTreeMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use super::deletion::{Asked, is_ours, marker};
use super::rights::{AccessLists, OfDocuments, Rights};
use super::{
    Cells, ENGINE_REV, MOST_FILES, Message, Names, PageNotes, QUEUE, Shared, Tile, TileKey,
    WAIT_STEP, cells_of, decode, hex, is_free, k_name, k_of, revision, tile_name,
};

/// How long an operation next to a file may take; over it the place is silent until the file is
/// opened anew.
pub(super) const LIMIT: Duration = Duration::from_secs(2);
/// A folder of another format or engine revision next to a file goes once nothing was written in it
/// for so long: a colleague's View of another version may use it.
pub(super) const OTHERS_AGE: Duration = Duration::from_secs(7 * 24 * 3600);
/// The most bytes of a tile's file next to a PDF: the largest, 68 plates of 65,536 samples, takes 4.5
/// MB and the page's notes.
const MOST_BYTES: u64 = 16 << 20;
/// How often the wait for a listing reads its stop.
const LOOK_STEP: Duration = Duration::from_millis(10);

/// Where the tiles are written (`app.cache.disk.location`); they are looked up in the
/// system's folder first, then next to the file, by the readers (`readers.rs`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DiskPlace {
    #[default]
    System,
    Beside,
    Both,
}

/// What an opening found next to its file ([`super::TileStore::look`]), for
/// [`super::TileStore::found`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    file: PathBuf,
    /// The file's own; `None` when they did not come in time.
    rights: Option<Rights>,
    /// The names of the document's tiles and records, which nobody waits for; `None` with the rights.
    names: Option<Coming>,
}

/// The names of a look, on their way from its thread to the place.
#[derive(Clone)]
struct Coming(Arc<Late>);

impl std::fmt::Debug for Coming {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Coming")
    }
}

impl PartialEq for Coming {
    fn eq(&self, other: &Coming) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Coming {}

struct Late {
    /// The Clears before the look: a list begun before another one is of old.
    clears: u64,
    /// Until when they are waited for; it tells one look's names from another's.
    until: Instant,
    slot: Mutex<Slot>,
}

/// Whichever of the two is there first waits for the other.
#[derive(Default)]
struct Slot {
    list: Option<(HashSet<String>, Cells)>,
    place: Option<(Arc<Names>, [u8; 32])>,
}

impl Late {
    fn new(clears: u64, until: Instant) -> Late {
        Late {
            clears,
            until,
            slot: Mutex::default(),
        }
    }

    fn slot(&self) -> std::sync::MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The look's thread has listed the folder: `names`, and `cells` their index.
    fn came(&self, names: HashSet<String>, cells: Cells) {
        let mut slot = self.slot();
        match slot.place.take() {
            Some((place, hash)) => {
                drop(slot);
                place.join(hash, self.until, (names, cells));
            }
            None => slot.list = Some((names, cells)),
        }
    }

    /// The opened document's place waits for them.
    fn goes_to(&self, place: &Arc<Names>, hash: [u8; 32]) {
        let mut slot = self.slot();
        match slot.list.take() {
            Some(list) => {
                drop(slot);
                place.join(hash, self.until, list);
            }
            None => slot.place = Some((Arc::clone(place), hash)),
        }
    }
}

impl Found {
    /// The file's canonical path, by which [`super::TileStore::keep`] names it.
    pub fn file(&self) -> &Path {
        &self.file
    }
}

/// Whether `path` is a folder and no link.
pub(super) fn is_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
}

/// The folder next to `file`.
pub(super) fn folder_of(file: &Path) -> PathBuf {
    let mut name = OsString::from(file);
    name.push(".ifpdf-cache");
    PathBuf::from(name)
}

/// The names of the document `hash` next to `file`: of plain files, tiles and records alone, none of
/// them opened. No names where the revision's folder has the marker of a Clear cut short; `None` once
/// `ended`.
fn list(file: &Path, hash: &[u8; 32], ended: impl Fn() -> bool) -> Option<HashSet<String>> {
    let folder = folder_of(file);
    let root = folder.join(revision(ENGINE_REV));
    let document = root.join(hex(hash));
    let mut names = HashSet::new();
    if !is_folder(&folder)
        || !is_folder(&root)
        || fs::symlink_metadata(marker(&root)).is_ok()
        || !is_folder(&document)
    {
        return Some(names);
    }
    for entry in fs::read_dir(&document).into_iter().flatten().flatten() {
        if ended() {
            return None;
        }
        if u64::try_from(names.len()).unwrap_or(u64::MAX) >= MOST_FILES {
            break;
        }
        if is_ours(&entry)
            && let Ok(name) = entry.file_name().into_string()
            && !name.ends_with(".tmp")
        {
            names.insert(name);
        }
    }
    Some(names)
}

/// What is next to `file`, by its canonical path, asked for `limit` at most, on a thread that a
/// `stopped` job and the limit leave behind: `None` when the file's own path did not come. The path and
/// the rights alone are waited for: the names come later from that thread, by the same limit, and
/// `clears` says how many Clears were before. Without `looks` no folder is asked. The file's rights are
/// read right after its path, and never again until it is opened anew ([`Rights`]), its access list by
/// `lists`.
pub(super) fn look(
    file: &Path,
    hash: [u8; 32],
    lists: Option<Arc<dyn AccessLists>>,
    (looks, clears, limit): (bool, u64, Duration),
    stopped: impl Fn() -> bool,
) -> Option<Found> {
    let (file, until) = (file.to_path_buf(), Instant::now() + limit);
    look_with(limit, stopped, move |ended, tell| {
        let Ok(file) = fs::canonicalize(file) else {
            return;
        };
        tell(Found {
            file: file.clone(),
            rights: None,
            names: None,
        });
        let rights = Rights::of(&file, lists);
        let late = Arc::new(Late::new(clears, until));
        if !looks {
            late.came(HashSet::new(), Cells::new());
        }
        tell(Found {
            file: file.clone(),
            rights: Some(rights),
            names: Some(Coming(Arc::clone(&late))),
        });
        let ended = || ended.load(Ordering::Relaxed) || Instant::now() >= until;
        if looks && let Some(names) = list(&file, &hash, ended) {
            let cells = cells_of(hash, &names);
            late.came(names, cells);
        }
    })
}

/// [`look`], what it asks given: `ask` tells first the path alone, then the rights too.
pub(super) fn look_with(
    limit: Duration,
    stopped: impl Fn() -> bool,
    ask: impl FnOnce(&AtomicBool, &dyn Fn(Found)) + Send + 'static,
) -> Option<Found> {
    let ended = Arc::new(AtomicBool::new(false));
    let (sender, receiver) = channel();
    let flag = Arc::clone(&ended);
    std::thread::Builder::new()
        .name("tile place".to_string())
        .spawn(move || {
            ask(&flag, &|found| {
                sender.send(found).ok();
            });
        })
        .ok()?;
    let deadline = Instant::now() + limit;
    let mut found: Option<Found> = None;
    while found.as_ref().is_none_or(|found| found.rights.is_none()) {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || stopped() {
            ended.store(true, Ordering::Relaxed);
            break;
        }
        match receiver.recv_timeout(left.min(LOOK_STEP)) {
            Ok(next) => found = Some(next),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    found
}

/// Whether a place answers: silent once an operation there took over its limit, one asked of a
/// helper thread or the one its own thread has in hand.
#[derive(Debug)]
pub(super) struct Voice {
    limit: Duration,
    silent: AtomicBool,
    born: Instant,
    /// When the operation in hand began, in milliseconds since `born` and 1; 0 for none.
    since: AtomicU64,
    /// A test holds every operation while it is set.
    #[cfg(test)]
    pub stalled: AtomicBool,
}

impl Voice {
    fn new(limit: Duration) -> Voice {
        Voice {
            limit,
            silent: AtomicBool::new(false),
            born: Instant::now(),
            since: AtomicU64::new(0),
            #[cfg(test)]
            stalled: AtomicBool::new(false),
        }
    }

    fn now(&self) -> u64 {
        u64::try_from(self.born.elapsed().as_millis()).unwrap_or(u64::MAX - 1) + 1
    }

    /// The place's thread goes to a file or a name.
    pub fn goes(&self) {
        self.since.store(self.now(), Ordering::SeqCst);
        #[cfg(test)]
        self.stall();
    }

    /// It waits for a message or at the gate, or has ended.
    pub fn rests(&self) {
        self.since.store(0, Ordering::SeqCst);
    }

    /// Whether the thread hangs in an operation.
    fn hangs(&self) -> bool {
        let since = self.since.load(Ordering::SeqCst);
        let limit = u64::try_from(self.limit.as_millis()).unwrap_or(u64::MAX);
        since != 0 && self.now().saturating_sub(since) > limit
    }

    pub fn speaks(&self) -> bool {
        if !self.silent.load(Ordering::SeqCst) && self.hangs() {
            self.hush();
        }
        !self.silent.load(Ordering::SeqCst)
    }

    fn hush(&self) {
        if !self.silent.swap(true, Ordering::SeqCst) {
            tracing::warn!("a cache folder next to a file does not answer: it is let be");
        }
    }

    /// The file is opened anew: the place speaks again, unless its thread still hangs.
    fn anew(&self) {
        let hangs = self.hangs();
        self.silent.store(hangs, Ordering::SeqCst);
    }

    /// What `act` gives within the limit, on a thread of its own; else the place is silent.
    fn limited<T: Send + 'static>(
        self: &Arc<Self>,
        act: impl FnOnce() -> T + Send + 'static,
    ) -> Option<T> {
        let (sender, receiver) = channel();
        #[cfg(test)]
        let voice = Arc::clone(self);
        std::thread::Builder::new()
            .name("tile place".to_string())
            .spawn(move || {
                #[cfg(test)]
                voice.stall();
                sender.send(act()).ok();
            })
            .ok()?;
        match receiver.recv_timeout(self.limit) {
            Ok(value) => Some(value),
            Err(RecvTimeoutError::Timeout) => {
                self.hush();
                None
            }
            Err(RecvTimeoutError::Disconnected) => None,
        }
    }

    #[cfg(test)]
    fn stall(&self) {
        while self.stalled.load(Ordering::SeqCst) {
            std::thread::sleep(WAIT_STEP);
        }
    }
}

/// What the store's machine has beside its own where it writes next to a file.
pub(super) struct Beside {
    /// `<PDF>.ifpdf-cache`.
    pub folder: PathBuf,
    pub voice: Arc<Voice>,
    /// The system's store: it gets what cannot be written here.
    pub system: Arc<Shared>,
    /// The system's store gets every tile anyway.
    pub both: AtomicBool,
    /// The folder cannot be made or written: the place only reads until the file's last window
    /// closes.
    pub refused: AtomicBool,
    /// The folder was gone over: the names are the thread's own.
    pub swept: AtomicBool,
    /// The thread ended by itself, or is about to; set under the lock of what is asked of it.
    pub over: AtomicBool,
    /// [`OTHERS_AGE`] (the tests: none).
    pub age: Duration,
    /// The rights the folders and the files of each document get: the place's, added to by an opening.
    pub rights: OfDocuments,
}

impl Beside {
    /// The rights of the document `hash`, as its last opening read them; without one, those under which
    /// nothing is written ([`Rights::allow`]).
    pub(super) fn rights(&self, hash: &[u8; 32]) -> Rights {
        let rights = self.rights.lock().unwrap_or_else(PoisonError::into_inner);
        rights.get(hash).cloned().unwrap_or_default()
    }
}

impl Shared {
    /// The thread goes to a file or a name of its folder ([`Voice::goes`]).
    pub(super) fn goes(&self) {
        if let Some(beside) = &self.beside {
            beside.voice.goes();
        }
    }

    pub(super) fn rests(&self) {
        if let Some(beside) = &self.beside {
            beside.voice.rests();
        }
    }

    /// Whether the store's folder may be gone into: next to a file, no link leads there.
    pub(super) fn at_hand(&self) -> bool {
        (self.beside.as_ref())
            .is_none_or(|beside| is_folder(&beside.folder) && is_folder(&self.root))
    }

    pub(super) fn refused(&self) -> bool {
        (self.beside.as_ref()).is_some_and(|beside| beside.refused.load(Ordering::SeqCst))
    }

    /// Whether the thread has gone over the folder next to the file.
    fn swept(&self) -> bool {
        (self.beside.as_ref()).is_some_and(|beside| beside.swept.load(Ordering::SeqCst))
    }

    /// Whether the thread next to a file has ended by itself.
    fn is_over(&self) -> bool {
        (self.beside.as_ref()).is_some_and(|beside| beside.over.load(Ordering::SeqCst))
    }

    /// A write failed: next to a file none is tried again.
    pub(super) fn refuse(&self, error: &io::Error) {
        if let Some(beside) = &self.beside
            && !beside.refused.swap(true, Ordering::SeqCst)
        {
            let folder = beside.folder.display();
            tracing::warn!(%folder, %error, "no tiles next to the file: they go to the system's folder");
        }
    }

    /// Gives the system's store a tile this place, whose thread has taken up the Clear `generation`,
    /// cannot write; it waits for room there, for nobody waits for this thread.
    pub(super) fn hand_over(&self, key: TileKey, file: Vec<u8>, ceiling: u8, generation: u64) {
        let Some(beside) = &self.beside else { return };
        let system = &beside.system;
        if beside.both.load(Ordering::SeqCst) || system.shut() {
            return;
        }
        // A Clear raises this place's number before the system's.
        let there = system.generation.load(Ordering::SeqCst);
        if self.generation.load(Ordering::SeqCst) != generation {
            return;
        }
        self.rests();
        while system.pending.left().messages > QUEUE / 2 {
            if !system.alive.load(Ordering::SeqCst) || self.gate.closed() {
                return;
            }
            std::thread::sleep(WAIT_STEP);
        }
        system.send(Message::Packed(key, file, ceiling, there));
    }

    /// Asks this writing place for `new`; `false` when its thread has ended.
    fn asks(&self, new: Asked, both: bool) -> bool {
        let Some(beside) = &self.beside else {
            return false;
        };
        {
            let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
            if beside.over.load(Ordering::SeqCst) || !self.alive.load(Ordering::SeqCst) {
                return false;
            }
            beside.both.store(both, Ordering::SeqCst);
            if *asked == new {
                return true;
            }
            if asked.ends && !new.ends {
                beside.refused.store(false, Ordering::SeqCst);
            }
            *asked = new;
            self.asks.fetch_add(1, Ordering::SeqCst);
        }
        self.send(Message::Wake);
        true
    }

    /// Asks the thread for a Clear; `false` when it has ended by itself. Under the lock by which it
    /// ends ([`Shared::ends`]): it takes up the Clear, or its place forgets.
    pub(super) fn clear(&self) -> bool {
        {
            let _asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
            if self.is_over() {
                return false;
            }
            self.generation.fetch_add(1, Ordering::SeqCst);
        }
        self.send(Message::Wake);
        true
    }

    /// Whether the thread ends, the state `taken_up` being the last it knows: its file is closed, or
    /// the setting writes elsewhere, and nothing is left to do. The folders go first, each only if
    /// empty. Decided under one lock with [`Shared::asks`]: the same place goes on, or a new one
    /// begins.
    pub(super) fn ends(&self, taken_up: u64) -> bool {
        let Some(beside) = &self.beside else {
            return false;
        };
        let done = || {
            let asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
            let ends = asked.ends && self.asks.load(Ordering::SeqCst) == taken_up;
            let ends = ends && !self.clearing() && self.pending.left().messages == 0;
            (ends, asked)
        };
        if !done().0 {
            return false;
        }
        self.goes();
        if is_folder(&beside.folder) {
            if is_folder(&self.root) {
                fs::remove_dir(&self.root).ok();
            }
            fs::remove_dir(&beside.folder).ok();
        }
        let (ends, _asked) = done();
        if ends {
            beside.over.store(true, Ordering::SeqCst);
        }
        ends
    }
}

/// Whether the tile of `key` is written next to the file by its thread, whose names are its own: not
/// one that lies there, nor one of another k than the ppi's record under `ceiling` says, for no opening
/// would find it; k 1 is asked for whatever the record says. A record not known yet is read.
pub(super) fn wants(shared: &Shared, key: &TileKey, ceiling: u8) -> bool {
    let names = &shared.names;
    if names.has(&key.hash, &tile_name(key)) {
        return false;
    }
    let record = k_name(key.options, key.page, key.ppi, ceiling);
    let record = record.filter(|record| key.k != 1 && names.has(&key.hash, record));
    let Some(record) = record else { return true };
    let known = names.k(&key.hash, &record).or_else(|| {
        let path = shared.root.join(hex(&key.hash)).join(&record);
        let k = k_of(&read_plain(&path, 1)?, ceiling)?;
        names.note_k(&key.hash, &record, k);
        Some(k)
    });
    known.is_none_or(|k| k == key.k)
}

/// The folders of a document next to its file, `<PDF>.ifpdf-cache` first.
fn three<'a>(shared: &'a Shared, beside: &'a Beside, document: &'a Path) -> [&'a Path; 3] {
    [&beside.folder, &shared.root, document]
}

/// Makes the folder `document` next to the PDF of these `rights`, each of the three by itself: one
/// renamed or removed meanwhile, or the PDF's own, does not come back. None where the PDF's access list
/// is not known.
pub(super) fn make_folders(
    shared: &Shared,
    (beside, rights): (&Beside, &Rights),
    document: &Path,
) -> io::Result<()> {
    rights.allow()?;
    for folder in three(shared, beside, document) {
        let made = match fs::symlink_metadata(folder) {
            Ok(_) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => rights.make_folder(folder),
            Err(error) => Err(error),
        };
        match made {
            // Another computer may have made it just now.
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
            _ if !is_folder(folder) => {
                return Err(io::Error::other("a link or a file has the folder's name"));
            }
            _ => {}
        }
    }
    Ok(())
}

/// The bytes of the plain file `path`, `most` at most; the handle is asked, not the path, and the
/// reading is bounded too: a device has the length 0 and no end.
fn read_plain(path: &Path, most: u64) -> Option<Vec<u8>> {
    let file = fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > most {
        return None;
    }
    let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0));
    file.take(most + 1).read_to_end(&mut bytes).ok()?;
    (u64::try_from(bytes.len()).unwrap_or(u64::MAX) <= most).then_some(bytes)
}

/// The first `count` bytes of the plain file `path`, or all of a shorter one.
pub(super) fn read_first(path: &Path, count: usize) -> Option<Vec<u8>> {
    let file = fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::with_capacity(count);
    let most = u64::try_from(count).ok()?;
    file.take(most).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// The place next to one file.
pub(super) struct Place {
    root: PathBuf,
    /// The contents of the file open now, or, of a closed one, those of the last.
    hashes: HashSet<[u8; 32]>,
    open: bool,
    names: Arc<Names>,
    pub voice: Arc<Voice>,
    pub writer: Option<Arc<Shared>>,
    /// Those of each document opened from the file.
    rights: OfDocuments,
}

/// A place asked for a tile, taken out of the lock: by the readers alone, for whatever is asked of it
/// may take its limit.
#[derive(Clone)]
pub(crate) struct Reading {
    root: PathBuf,
    names: Arc<Names>,
    voice: Arc<Voice>,
    writer: Option<Arc<Shared>>,
}

impl Reading {
    /// Whether a Clear is not worked off here: what lies there is of old.
    fn clearing(&self) -> bool {
        (self.writer.as_ref()).is_some_and(|writer| writer.clearing())
    }

    pub fn has(&self, key: &TileKey) -> bool {
        self.has_name(&key.hash, &tile_name(key))
    }

    pub fn has_name(&self, hash: &[u8; 32], name: &str) -> bool {
        self.names.has(hash, name) && !self.clearing()
    }

    /// Whether the names of the document `hash` are still to come.
    pub fn coming(&self, hash: &[u8; 32]) -> bool {
        self.names.coming(hash)
    }

    /// The k of a ppi's record here, where it was read or written.
    pub fn known_k(&self, hash: &[u8; 32], record: &str) -> Option<u8> {
        self.names.k(hash, record)
    }

    pub(super) fn names(&self) -> &Names {
        &self.names
    }

    /// The tile of `key`; a broken file leaves the names, and only the writing place's leaves the
    /// disk. The file's time stays: a stamp would cost a share two requests more a tile, and it is not
    /// kept there.
    pub fn read(&self, key: &TileKey, raster: (u32, u32)) -> Option<(Tile, PageNotes)> {
        if !self.has(key) || !self.voice.speaks() {
            return None;
        }
        let path = self.root.join(hex(&key.hash)).join(tile_name(key));
        let (key, writes, file) = (*key, self.writer.is_some(), path.clone());
        let given = self.voice.limited(move || {
            let tile = read_plain(&file, MOST_BYTES).and_then(|bytes| decode(&bytes, &key, raster));
            if tile.is_none() && writes {
                fs::remove_file(&file).ok();
            }
            tile
        })?;
        match &given {
            Some(_) => {
                if let Some(writer) = &self.writer {
                    writer.send(Message::Used(path, SystemTime::now()));
                }
            }
            None => self.names.forget(&path),
        }
        given
    }

    /// Gives `tile` to the place's thread, where it writes: its file was broken, and may have been passed
    /// by while the name stood.
    pub fn write_again(&self, tile: Arc<Tile>, notes: Arc<PageNotes>, ceiling: u8) {
        if let Some(writer) = &self.writer {
            let generation = writer.generation.load(Ordering::SeqCst);
            writer.send(Message::Write(tile, notes, ceiling, generation));
        }
    }

    /// Whether the tile of `key` here is free ([`super::TileStore::free`]); `None` where there is none.
    pub fn free(&self, key: &TileKey) -> Option<bool> {
        if !self.has(key) || !self.voice.speaks() {
            return None;
        }
        let (key, path) = (*key, self.root.join(hex(&key.hash)).join(tile_name(key)));
        self.voice.limited(move || is_free(&path, &key))?
    }

    /// Reads the k of a ppi's record; one that says none leaves the names.
    pub fn read_k(&self, hash: &[u8; 32], record: &str, ceiling: u8) -> Option<u8> {
        if !self.has_name(hash, record) || !self.voice.speaks() {
            return None;
        }
        let path = self.root.join(hex(hash)).join(record);
        let file = path.clone();
        let bytes = self.voice.limited(move || read_plain(&file, 1));
        let k = bytes.flatten().and_then(|bytes| k_of(&bytes, ceiling));
        match k {
            Some(k) => self.names.note_k(hash, record, k),
            None if self.voice.speaks() => self.names.forget(&path),
            None => {}
        }
        k.filter(|_| self.has_name(hash, record))
    }
}

/// Where the tiles of a document go.
pub(super) struct Routes {
    pub beside: Vec<Arc<Shared>>,
    pub system: bool,
}

/// The places next to the open files, by their paths, and what the settings say of them.
#[derive(Default)]
pub(super) struct Places {
    /// Whether View looks next to a file under System Folder too.
    pub looks: bool,
    /// The application's calls for access lists, where it gives them.
    pub lists: Option<Arc<dyn AccessLists>>,
    place: DiskPlace,
    files: BTreeMap<PathBuf, Place>,
    /// The Clears so far ([`Late`]).
    clears: AtomicU64,
}

/// What a new writing place is made of.
pub(super) struct Making {
    pub file: PathBuf,
    pub root: PathBuf,
    pub names: Arc<Names>,
    pub voice: Arc<Voice>,
    pub asked: Asked,
    pub both: bool,
    pub rights: OfDocuments,
}

impl Places {
    /// Whether an opening looks next to its file.
    pub fn looks(&self) -> bool {
        self.looks || self.place != DiskPlace::System
    }

    pub fn clears(&self) -> u64 {
        self.clears.load(Ordering::SeqCst)
    }

    #[cfg(test)]
    pub fn of(&self, file: &Path) -> Option<&Place> {
        self.files.get(file)
    }

    /// The writing places whose threads run, but the silent ones.
    pub fn writers(&self) -> Vec<Arc<Shared>> {
        (self.files.values())
            .filter(|place| place.speaks())
            .filter_map(|place| place.writer.clone())
            .filter(|writer| writer.alive.load(Ordering::SeqCst))
            .collect()
    }

    /// All writing places, for the store's end.
    pub fn all(&self) -> impl Iterator<Item = &Arc<Shared>> {
        self.files
            .values()
            .filter_map(|place| place.writer.as_ref())
    }

    /// The places that answer for the document `hash`.
    pub fn reading(&self, hash: &[u8; 32]) -> Vec<Reading> {
        if !self.looks() {
            return Vec::new();
        }
        (self.files.values())
            .filter(|place| place.open && place.hashes.contains(hash) && place.speaks())
            .filter(|place| !(place.writer.as_ref()).is_some_and(|writer| writer.clearing()))
            .map(|place| Reading {
                root: place.root.clone(),
                names: Arc::clone(&place.names),
                voice: Arc::clone(&place.voice),
                writer: (place.writer.clone())
                    .filter(|writer| self.place != DiskPlace::System && !writer.is_over()),
            })
            .collect()
    }

    pub fn routes(&self, hash: &[u8; 32]) -> Routes {
        let mut beside = Vec::new();
        if self.place != DiskPlace::System {
            let of = (self.files.values())
                .filter(|place| place.hashes.contains(hash) && place.speaks())
                .filter_map(|place| place.writer.as_ref())
                .filter(|writer| !writer.is_over() && !writer.refused())
                .filter(|writer| writer.alive.load(Ordering::SeqCst));
            beside.extend(of.cloned());
        }
        Routes {
            system: self.place != DiskPlace::Beside || beside.is_empty(),
            beside,
        }
    }

    /// Takes in what an opening found. The document's names come later, by the look's limit, else the
    /// place is silent; they take the place of a reading place's, or of those of a writing place that has
    /// not gone over its folder, and join what is written until then. None come where a Clear was since
    /// the look began. The file's rights go to the place as those of `hash`
    /// alone: what waits there of another document keeps its own.
    pub fn found(&mut self, hash: [u8; 32], found: Found, limit: Duration) {
        let Found {
            file,
            rights,
            names,
        } = found;
        let place = (self.files.entry(file)).or_insert_with_key(|file| Place::new(file, limit));
        place.hashes.insert(hash);
        if let Some(rights) = rights {
            let mut of = place.rights.lock().unwrap_or_else(PoisonError::into_inner);
            of.insert(hash, rights);
        }
        let Some(Coming(late)) = names else {
            place.voice.hush();
            return;
        };
        place.voice.anew();
        let own = (place.writer.as_ref()).is_some_and(|writer| writer.swept() && !writer.is_over());
        if own {
            return;
        }
        if late.clears == self.clears.load(Ordering::SeqCst) {
            place.names.anew(hash, Some(late.until));
            late.goes_to(&place.names, hash);
        } else {
            place.names.anew(hash, None);
        }
    }

    /// Goes over to the files `open`, each with the contents its windows show, under `place`:
    /// `delete` says whether a closed file's folder goes; `start` starts a writing place.
    pub fn keep(
        &mut self,
        open: BTreeMap<PathBuf, HashSet<[u8; 32]>>,
        place: DiskPlace,
        (delete, limit): (bool, Duration),
        start: impl Fn(Making) -> Option<Arc<Shared>>,
    ) {
        self.place = place;
        let both = place == DiskPlace::Both;
        for one in self.files.values_mut() {
            one.open = false;
        }
        for (file, hashes) in open {
            let one = (self.files.entry(file)).or_insert_with_key(|file| Place::new(file, limit));
            (one.open, one.hashes) = (true, hashes);
        }
        for (file, one) in &mut self.files {
            let writes = one.open && place != DiskPlace::System;
            // The setting turned back leaves the tiles, whatever the checkbox says.
            let goes = !one.open && delete && place != DiskPlace::System;
            let asked = Asked {
                open: if goes {
                    HashSet::new()
                } else {
                    one.hashes.clone()
                },
                delete: true,
                ends: !writes,
            };
            let goes_on =
                (one.writer.as_ref()).is_some_and(|writer| writer.asks(asked.clone(), both));
            if goes_on {
                continue;
            }
            one.writer = None;
            if writes {
                one.writer = start(Making {
                    file: file.clone(),
                    root: one.root.clone(),
                    names: Arc::clone(&one.names),
                    voice: Arc::clone(&one.voice),
                    asked,
                    both,
                    rights: Arc::clone(&one.rights),
                });
            }
        }
        // An open file's place stays whatever the setting: it has the rights read at the opening.
        (self.files).retain(|_, one| one.writer.is_some() || one.open);
    }

    /// A Clear: every writing place is told, a silent one too, for it may speak again; every other
    /// forgets its names until its file is opened anew.
    pub fn clear(&self) {
        self.clears.fetch_add(1, Ordering::SeqCst);
        for place in self.files.values() {
            if !(place.writer.as_ref()).is_some_and(|writer| writer.clear()) {
                place.names.clear();
            }
        }
    }
}

impl Place {
    fn new(file: &Path, limit: Duration) -> Place {
        Place {
            root: folder_of(file).join(revision(ENGINE_REV)),
            hashes: HashSet::new(),
            open: false,
            names: Arc::new(Names::listed()),
            voice: Arc::new(Voice::new(limit)),
            writer: None,
            rights: Arc::default(),
        }
    }

    /// Whether the place answers: silent too once the names of a look did not come in time.
    fn speaks(&self) -> bool {
        if self.names.overdue() {
            self.voice.hush();
        }
        self.voice.speaks()
    }
}

/// The lock of the places, held for looks and swaps alone, never over a file.
pub(super) type Lock = Mutex<Places>;

#[cfg(test)]
pub(crate) mod tests {
    use super::super::tests::tile_of;
    pub(crate) use super::super::tests::{folder, names, returns, until};
    use super::*;
    #[cfg(unix)]
    use crate::store::rights::{file_mode, folder_mode};
    use crate::store::{StoredLevel, TILE_DISK_BYTES, TileStore};
    use ifpdf_host::Cancel;

    const RASTER: (u32, u32) = (2048, 2048);
    type Set = fn(&mut Shared);

    pub(crate) const FAR: Duration = Duration::from_secs(60);

    /// A job's folder with a PDF in a new temporary one of the test's `name`; the PDF's canonical path.
    pub(crate) fn job(name: &str) -> (PathBuf, PathBuf) {
        let folder = folder(name);
        fs::create_dir_all(folder.join("job")).unwrap();
        let pdf = folder.join("job").join("a.pdf");
        fs::write(&pdf, "%PDF").unwrap();
        (folder, fs::canonicalize(pdf).unwrap())
    }

    /// Plain files next to a PDF: the calls for the system's lists are the application's.
    #[cfg(not(target_os = "linux"))]
    #[derive(Debug)]
    struct Plain;

    #[cfg(not(target_os = "linux"))]
    impl AccessLists for Plain {
        fn of(&self, _: &Path) -> io::Result<Option<String>> {
            Ok(None)
        }

        fn create(&self, _: &Path, _: &str) -> io::Result<fs::File> {
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    /// A store over the system folder `folder`, with what `set` changes in each writing place.
    fn store(folder: &Path, limit: Duration, set: Set) -> TileStore {
        let mut store = TileStore::open(folder, TILE_DISK_BYTES).unwrap();
        let front = Arc::get_mut(&mut store.0).unwrap();
        (front.limit, front.set) = (limit, Some(set));
        store.look_beside(true);
        #[cfg(not(target_os = "linux"))]
        store.set_access_lists(Arc::new(Plain));
        store
    }

    pub(crate) fn plain(folder: &Path) -> TileStore {
        store(folder, FAR, |_| {})
    }

    /// The document `hash`, open from `pdf`.
    fn open(pdf: &Path, hash: u8) -> HashSet<([u8; 32], Option<PathBuf>)> {
        HashSet::from([([hash; 32], Some(pdf.to_path_buf()))])
    }

    /// The opening job's look, and its names handed over. Looks again, 60 s at most, where a busy machine
    /// told not even the path within the store's limit.
    fn look_and_hand(store: &TileStore, pdf: &Path, hash: u8) {
        look_for(store, pdf, [hash; 32]);
    }

    fn look_for(store: &TileStore, pdf: &Path, hash: [u8; 32]) {
        let far = Instant::now() + FAR;
        let found = loop {
            if let Some(found) = store.look(pdf, hash, || false) {
                break found;
            }
            assert!(Instant::now() < far, "the path");
        };
        store.found(hash, found);
        until("the names", || {
            let places = store.0.places.lock().unwrap();
            let place = places.of(pdf).unwrap();
            !place.speaks() || !place.names.coming(&hash)
        });
    }

    /// A look at `pdf` whose names are held until what it gives is called; the names are of now.
    pub(crate) fn look_held(
        store: &TileStore,
        pdf: &Path,
        hash: [u8; 32],
    ) -> (Found, impl FnOnce() + use<>) {
        let late = Arc::new(Late::new(store.places().clears(), Instant::now() + FAR));
        let names = list(pdf, &hash, || false).unwrap();
        let found = Found {
            file: pdf.to_path_buf(),
            rights: Some(Rights::of(pdf, store.places().lists.clone())),
            names: Some(Coming(Arc::clone(&late))),
        };
        let cells = cells_of(hash, &names);
        (found, move || late.came(names, cells))
    }

    /// The document `hash` opened from `pdf`, as the program opens one.
    pub(crate) fn opened_as(store: &TileStore, pdf: &Path, hash: [u8; 32], place: DiskPlace) {
        look_for(store, pdf, hash);
        store.keep(
            HashSet::from([(hash, Some(pdf.to_path_buf()))]),
            place,
            false,
        );
    }

    /// Holds every operation next to `pdf`, or lets them go.
    pub(crate) fn stall(store: &TileStore, pdf: &Path, held: bool) {
        voice(store, pdf).stalled.store(held, Ordering::SeqCst);
    }

    /// The file of the tile of `key` next to `pdf`.
    pub(crate) fn file_of(pdf: &Path, key: &TileKey) -> PathBuf {
        (folder_of(pdf).join(revision(ENGINE_REV)))
            .join(hex(&key.hash))
            .join(tile_name(key))
    }

    fn opened(store: &TileStore, pdf: &Path, hash: u8, place: DiskPlace) {
        look_and_hand(store, pdf, hash);
        store.keep(open(pdf, hash), place, false);
    }

    fn writer(store: &TileStore, pdf: &Path) -> Arc<Shared> {
        let places = store.0.places.lock().unwrap();
        places.of(pdf).unwrap().writer.clone().expect("it writes")
    }

    fn voice(store: &TileStore, pdf: &Path) -> Arc<Voice> {
        Arc::clone(&store.0.places.lock().unwrap().of(pdf).unwrap().voice)
    }

    /// The document's folder next to its file, and in the system's.
    fn next_to(pdf: &Path, hash: u8) -> PathBuf {
        folder_of(pdf)
            .join(revision(ENGINE_REV))
            .join(hex(&[hash; 32]))
    }

    fn in_system(store: &TileStore, hash: u8) -> PathBuf {
        store.0.root.join(hex(&[hash; 32]))
    }

    fn holds(folder: &Path, tile: &Tile) -> bool {
        folder.join(tile_name(&tile.key)).is_file()
    }

    /// The tile of the system's folder, else the one next to the file, as a reader reads it.
    fn reads(store: &TileStore, tile: &Tile) -> Option<Tile> {
        let system = store.read(&tile.key, RASTER, 4);
        system
            .or_else(|| reads_beside(store, tile))
            .map(|(tile, _)| tile)
    }

    fn reads_beside(store: &TileStore, tile: &Tile) -> Option<(Tile, PageNotes)> {
        let places = store.beside(&tile.key.hash);
        places
            .iter()
            .find_map(|place| place.read(&tile.key, RASTER))
    }

    /// Everything under `folder` with its length and time.
    fn snapshot(folder: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
        let mut all = Vec::new();
        for path in names(folder) {
            let meta = fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                all.extend(snapshot(&path));
            }
            all.push((path, meta.len(), meta.modified().unwrap()));
        }
        all
    }

    /// The setting says where a tile is written; it is found next to the file whatever the setting, but
    /// where View does not look there under System Folder. The store itself reads the system's folder
    /// alone: what lies next to the file is for the readers.
    #[test]
    fn a_cache_beside_is_found_whatever_the_setting() {
        let tile = tile_of(1, 0);
        for (place, beside, system) in [
            (DiskPlace::System, false, true),
            (DiskPlace::Beside, true, false),
            (DiskPlace::Both, true, true),
        ] {
            let (folder, pdf) = job(&format!("place-{place:?}"));
            let first = plain(&folder.join("system"));
            opened(&first, &pdf, 1, place);
            first.write(Arc::clone(&tile), Arc::default(), 4);
            first.settle();
            assert_eq!(holds(&next_to(&pdf, 1), &tile), beside, "{place:?}");
            assert_eq!(holds(&in_system(&first, 1), &tile), system, "{place:?}");
            assert_eq!(folder_of(&pdf).exists(), beside, "{place:?}");
            assert_eq!(reads(&first, &tile).as_ref(), Some(&*tile), "{place:?}");
            drop(first);

            for looks in [true, false] {
                let second = plain(&folder.join(format!("other-{looks}")));
                second.look_beside(looks);
                opened(&second, &pdf, 1, DiskPlace::System);
                let there = beside && looks;
                let level = StoredLevel::of(&tile.key);
                let record = super::super::k_name(0xab, 1, 72, 4).unwrap();
                let k = (second.beside(&[1; 32]).iter())
                    .find_map(|place| place.read_k(&[1; 32], &record, 4));
                assert_eq!(second.has(&tile.key), there, "{place:?} {looks}");
                assert_eq!(k, there.then_some(1), "{place:?} {looks}");
                assert_eq!(second.ppi_k(&[1; 32], 0xab, 1, 72, 4), None);
                assert_eq!(second.read(&tile.key, RASTER, 4), None);
                assert_eq!(second.cells_k1(&level).len(), usize::from(there));
                assert_eq!(reads(&second, &tile).is_some(), there, "{place:?} {looks}");

                let mut other = Tile::clone(&tile);
                other.plates[0].samples = vec![9; other.plates[0].samples.len()].into();
                second.write(Arc::new(other.clone()), Arc::default(), 4);
                second.settle();
                let read = second.read(&tile.key, RASTER, 4).map(|(tile, _)| tile);
                assert_eq!(read.as_ref(), Some(&other), "{place:?} {looks}");
                let read = reads_beside(&second, &tile).map(|(tile, _)| tile);
                assert_eq!(read.as_ref(), there.then_some(&*tile), "{place:?} {looks}");
            }
            fs::remove_dir_all(&folder).ok();
        }
    }

    /// A place that is only read stays as it was, name by name, whatever is read, closed and cleared
    /// with the checkbox on; broken and long files are misses, and after a Clear all are, until the
    /// file is opened anew. The look takes no names behind the marker of a Clear, no link and no pipe.
    #[test]
    fn a_reader_changes_nothing() {
        let (folder, pdf) = job("reader");
        let first = plain(&folder.join("system"));
        opened(&first, &pdf, 1, DiskPlace::Beside);
        let [whole, broken, long] = [0, 1, 2].map(|column| tile_of(1, column));
        for tile in [&whole, &broken, &long] {
            first.write(Arc::clone(tile), Arc::default(), 4);
        }
        first.settle();
        drop(first);
        let place = next_to(&pdf, 1);
        fs::write(place.join(tile_name(&broken.key)), [1; 100]).unwrap();
        let file = fs::File::options()
            .write(true)
            .open(place.join(tile_name(&long.key)));
        file.unwrap().set_len(17 << 20).unwrap();
        let old = place.join(format!("{}.1.tmp", tile_name(&whole.key)));
        fs::write(&old, [1]).unwrap();
        let hour = SystemTime::now() - Duration::from_secs(3600);
        let file = fs::File::options().write(true).open(&old).unwrap();
        file.set_modified(hour).unwrap();
        let other = folder_of(&pdf).join("1-0123456789ab").join(hex(&[1; 32]));
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join(tile_name(&whole.key)), [1]).unwrap();
        let before = snapshot(&folder_of(&pdf));

        let reader = plain(&folder.join("reader"));
        let keep = |open| {
            reader.keep(open, DiskPlace::System, true);
            reader.settle();
        };
        look_and_hand(&reader, &pdf, 1);
        keep(open(&pdf, 1));
        assert!(
            reader.has(&broken.key) && reader.has(&long.key),
            "by the names"
        );
        assert!(reads(&reader, &whole).is_some());
        assert!(reads(&reader, &broken).is_none() && reads(&reader, &long).is_none());
        assert!(!reader.has(&broken.key) && !reader.has(&long.key));
        let long = place.join(tile_name(&long.key));
        assert!(
            read_plain(&long, MOST_BYTES).is_none(),
            "its length asked first"
        );
        keep(HashSet::new());
        look_and_hand(&reader, &pdf, 1);
        keep(open(&pdf, 1));
        assert!(reads(&reader, &whole).is_some(), "opened again");
        reader.clear();
        reader.settle();
        assert!(reads(&reader, &whole).is_none(), "after a Clear");
        let mut two = open(&pdf, 1);
        two.insert(([2; 32], None));
        keep(two);
        assert!(reads(&reader, &whole).is_none(), "a second document opened");
        look_and_hand(&reader, &pdf, 1);
        assert!(reads(&reader, &whole).is_some(), "its names given anew");
        assert_eq!(snapshot(&folder_of(&pdf)), before);

        let looked = || {
            let found = reader.look(&pdf, [1; 32], || false).unwrap();
            let Coming(late) = found.names.unwrap();
            until("the names", || late.slot().list.is_some());
            late.slot().list.take().unwrap().0
        };
        let count = looked().len();
        assert_eq!(count, 4, "three tiles and the record");
        #[cfg(unix)]
        {
            let name = |column| place.join(tile_name(&tile_of(1, column).key));
            std::os::unix::fs::symlink(name(0), name(5)).unwrap();
            let pipe = std::process::Command::new("mkfifo").arg(name(6)).status();
            assert!(pipe.unwrap().success());
            assert_eq!(looked().len(), count, "a link and a pipe");
        }
        fs::write(marker(place.parent().unwrap()), []).unwrap();
        assert_eq!(looked().len(), 0, "behind the marker of a Clear");
        fs::remove_dir_all(&folder).ok();
    }

    /// Where nothing can be written next to the file, a file or a link with the folder's name, or the
    /// PDF's folder renamed, every tile goes to the system's folder and nothing where the name leads.
    #[test]
    fn a_folder_that_refuses_gives_to_the_system() {
        let cases: &[&str] = if cfg!(unix) {
            &["file", "renamed", "link"]
        } else {
            &["file", "renamed"]
        };
        for case in cases {
            let (folder, pdf) = job(&format!("refuses-{case}"));
            let store = store(&folder.join("system"), FAR, |shared| shared.gate.set(true));
            opened(&store, &pdf, 1, DiskPlace::Beside);
            let elsewhere = folder.join("elsewhere");
            fs::create_dir(&elsewhere).unwrap();
            for column in 0..3 {
                store.write(tile_of(1, column), Arc::default(), 4);
            }
            match *case {
                "file" => fs::write(folder_of(&pdf), [1]).unwrap(),
                "renamed" => fs::rename(folder.join("job"), folder.join("done")).unwrap(),
                #[cfg(unix)]
                _ => std::os::unix::fs::symlink(&elsewhere, folder_of(&pdf)).unwrap(),
                #[cfg(not(unix))]
                _ => {}
            }
            writer(&store, &pdf).gate.set(false);
            store.settle();
            assert!(
                store.routes(&[1; 32]).beside.is_empty(),
                "{case}: later ones at once"
            );
            store.write(tile_of(1, 3), Arc::default(), 4);
            let waits = store.clone();
            let waited = returns("the wait", move || {
                waits.wait_until(&[1; 32], 0, &Cancel::new())
            });
            assert!(waited, "{case}");
            store.settle();
            let held = names(&in_system(&store, 1));
            assert_eq!(held.len(), 5, "{case}: four tiles and the record: {held:?}");
            assert_eq!(names(&elsewhere), [] as [PathBuf; 0], "{case}");
            assert_eq!(folder.join("job").exists(), *case != "renamed", "{case}");
            fs::remove_dir_all(&folder).ok();
        }
    }

    /// The last window's close waits for nobody; the quit's wait does, for the queue without the
    /// checkbox, for the folder's end with it; the same file opened meanwhile has the same place; a
    /// foreign file stays, with its folders alone.
    #[test]
    fn a_closed_file_s_place() {
        let (folder, pdf) = job("closed-place");
        let store = store(&folder.join("system"), FAR, |shared| shared.gate.set(true));
        let close = |delete| {
            let store = store.clone();
            returns("keep", move || {
                store.keep(HashSet::new(), DiskPlace::Beside, delete);
            });
        };
        let finish = |wait| {
            let end = Instant::now() + wait;
            store.finish(end, end)
        };
        let tiles = [0, 2].map(|column| tile_of(1, column));
        opened(&store, &pdf, 1, DiskPlace::Beside);
        for tile in &tiles {
            store.write(Arc::clone(tile), Arc::default(), 4);
        }
        let place = writer(&store, &pdf);
        close(false);
        assert!(!finish(Duration::from_millis(50)), "the tiles are queued");
        opened(&store, &pdf, 1, DiskPlace::Beside);
        assert!(Arc::ptr_eq(&place, &writer(&store, &pdf)), "the same place");
        close(false);
        place.gate.set(false);
        assert!(finish(FAR));
        assert!(tiles.iter().all(|tile| holds(&next_to(&pdf, 1), tile)));
        assert!(!place.alive.load(Ordering::SeqCst), "its thread has ended");

        for foreign in [true, false] {
            opened(&store, &pdf, 1, DiskPlace::Beside);
            writer(&store, &pdf).gate.set(false);
            store.write(tile_of(1, 1), Arc::default(), 4);
            store.settle();
            let stranger = next_to(&pdf, 1).join("foreign.tmp");
            if foreign {
                fs::write(&stranger, [1]).unwrap();
                let file = fs::File::options().write(true).open(&stranger).unwrap();
                let hour = SystemTime::now() - Duration::from_secs(3600);
                file.set_modified(hour).unwrap();
            }
            close(true);
            assert!(finish(FAR));
            if foreign {
                assert_eq!(names(&next_to(&pdf, 1)), std::slice::from_ref(&stranger));
                opened(&store, &pdf, 1, DiskPlace::Beside);
                writer(&store, &pdf).gate.set(false);
                store.settle();
                assert!(stranger.exists(), "after the sweep");
                fs::remove_file(stranger).unwrap();
            } else {
                assert!(!folder_of(&pdf).exists());
            }
        }

        // Back at System Folder nothing next to a file goes, whatever the checkbox says.
        opened(&store, &pdf, 1, DiskPlace::Beside);
        store.write(Arc::clone(&tiles[0]), Arc::default(), 4);
        let place = writer(&store, &pdf);
        store.keep(open(&pdf, 1), DiskPlace::System, true);
        store.keep(HashSet::new(), DiskPlace::System, true);
        place.gate.set(false);
        assert!(finish(FAR));
        assert!(holds(&next_to(&pdf, 1), &tiles[0]), "under System Folder");

        // The end of the system's folder is past: what lies next to the file has its own.
        for delete in [false, true] {
            opened(&store, &pdf, 1, DiskPlace::Beside);
            store.write(tile_of(1, 3), Arc::default(), 4);
            let place = writer(&store, &pdf);
            close(delete);
            let release = std::thread::spawn(move || {
                place.gate.held();
                place.gate.set(false);
            });
            store.finish(Instant::now() + FAR, Instant::now());
            assert_eq!(holds(&next_to(&pdf, 1), &tile_of(1, 3)), !delete);
            assert_eq!(folder_of(&pdf).exists(), !delete);
            release.join().unwrap();
        }
        fs::remove_dir_all(&folder).ok();
    }

    /// Without the checkbox a new version's tiles take the place of the old one's, and stay at the
    /// close; the folder of another revision goes by its age alone.
    #[test]
    fn another_version_takes_the_old_one_s_place() {
        let (folder, pdf) = job("another-version");
        let other = folder_of(&pdf).join("1-0123456789ab").join(hex(&[1; 32]));
        let sets: [(Set, bool); 2] = [
            (|_| {}, true),
            (
                |shared| shared.beside.as_mut().unwrap().age = Duration::ZERO,
                false,
            ),
        ];
        for (set, stays) in sets {
            fs::create_dir_all(&other).unwrap();
            fs::write(other.join(tile_name(&tile_of(1, 0).key)), [1]).unwrap();
            let store = store(&folder.join("system"), FAR, set);
            for hash in [1, 2] {
                opened(&store, &pdf, hash, DiskPlace::Beside);
                store.write(tile_of(hash, 0), Arc::default(), 4);
                store.settle();
            }
            assert!(!next_to(&pdf, 1).exists(), "the old version's");
            store.keep(HashSet::new(), DiskPlace::Beside, false);
            let far = Instant::now() + FAR;
            assert!(store.finish(far, far));
            assert!(holds(&next_to(&pdf, 2), &tile_of(2, 0)), "the last one's");
            assert_eq!(other.exists(), stays);
        }
        fs::remove_dir_all(&folder).ok();
    }

    /// What lies next to the file is not written again, nor stamped, whether it is drawn anew, read, or
    /// found in the system's folder before the names came; a record that went without its tile is. A
    /// tile of another k than the record's is not written, but for k 1, and after a Clear it is.
    #[test]
    fn a_tile_that_is_there_is_not_written_again() {
        let (folder, pdf) = job("not-again");
        let of = |k, column| {
            let mut tile = Tile::clone(&tile_of(1, column));
            tile.key.k = k;
            Arc::new(tile)
        };
        let two = of(2, 0);
        let store = plain(&folder.join("system"));
        opened(&store, &pdf, 1, DiskPlace::Both);
        let write = |store: &TileStore, tile: &Arc<Tile>| {
            store.write(Arc::clone(tile), Arc::default(), 4);
            store.settle();
        };
        write(&store, &two);
        let place = next_to(&pdf, 1);
        let before = snapshot(&place);
        assert_eq!(before.len(), 2, "the tile and its record");
        write(&store, &two);
        assert!(reads_beside(&store, &two).is_some());
        store.settle();
        assert_eq!(snapshot(&place), before, "drawn again and read");
        drop(store);

        let store = plain(&folder.join("system"));
        let (found, come) = look_held(&store, &pdf, [1; 32]);
        store.found([1; 32], found);
        store.keep(open(&pdf, 1), DiskPlace::Both, false);
        assert!(store.read(&two.key, RASTER, 4).is_some(), "the system's");
        store.settle();
        come();
        assert_eq!(snapshot(&place), before, "found in the system's folder");
        drop(store);

        let record = place.join(super::super::k_name(0xab, 1, 72, 4).unwrap());
        fs::remove_file(&record).unwrap();
        let store = plain(&folder.join("other"));
        opened(&store, &pdf, 1, DiskPlace::Beside);
        write(&store, &two);
        assert_eq!(fs::read(&record).unwrap(), [2], "the record alone");
        let tile = |all: Vec<(PathBuf, u64, SystemTime)>| {
            all.into_iter().find(|(path, ..)| *path != record)
        };
        assert_eq!(tile(snapshot(&place)), tile(before));
        drop(store);

        let store = plain(&folder.join("other"));
        opened(&store, &pdf, 1, DiskPlace::Beside);
        let (four, one) = (of(4, 1), of(1, 1));
        write(&store, &four);
        write(&store, &one);
        assert!(!holds(&place, &four) && holds(&place, &one));
        store.clear();
        store.settle();
        write(&store, &four);
        assert!(holds(&place, &four));
        assert_eq!(fs::read(&record).unwrap(), [4]);
        fs::remove_dir_all(&folder).ok();
    }

    /// A tile the system's folder has comes next to the file as it is read, with the ppi's record
    /// where a record gave its k.
    #[test]
    fn a_tile_the_system_had_comes_beside() {
        let (folder, pdf) = job("comes-beside");
        let store = plain(&folder.join("system"));
        let of = |ppi, k| {
            let mut tile = Tile::clone(&tile_of(1, 0));
            (tile.key.ppi, tile.key.k) = (ppi, k);
            tile
        };
        let (full, quick) = (of(72, 2), of(144, 1));
        opened(&store, &pdf, 1, DiskPlace::System);
        store.write(Arc::new(full.clone()), Arc::default(), 4);
        store.write(Arc::new(quick.clone()), Arc::default(), 1);
        store.settle();
        store.keep(open(&pdf, 1), DiskPlace::Beside, false);
        assert!(store.read(&full.key, RASTER, 4).is_some());
        assert!(store.read(&quick.key, RASTER, 1).is_some());
        store.settle();
        let place = next_to(&pdf, 1);
        let record = super::super::k_name(0xab, 1, 72, 4).unwrap();
        let mut want = [record, tile_name(&full.key), tile_name(&quick.key)];
        want.sort();
        assert_eq!(names(&place), want.map(|name| place.join(name)));
        fs::remove_dir_all(&folder).ok();
    }

    /// A share that does not answer holds nobody past the limit: a listing, a read, a write in hand;
    /// the place is silent then, until the file is opened with its thread free. Another document's
    /// wait does not see its queue.
    #[test]
    fn a_hung_place_holds_nothing() {
        const LIMIT: Duration = Duration::from_millis(20);
        let (folder, pdf) = job("hung");
        let hash = [1; 32];
        let [tile, second, third] = [0, 1, 2].map(|column| tile_of(1, column));
        let far = Instant::now() + FAR;
        let (_hold, found) = loop {
            let (hold, held) = channel::<()>();
            let file = pdf.clone();
            let found = look_with(
                LIMIT,
                || false,
                move |_, tell| {
                    tell(Found {
                        file,
                        rights: None,
                        names: None,
                    });
                    held.recv().ok();
                },
            );
            if let Some(found) = found {
                break (hold, found);
            }
            assert!(Instant::now() < far, "the path came");
        };
        assert_eq!(found.rights, None);

        let store = store(&folder.join("system"), LIMIT, |_| {});
        store.found(hash, found);
        store.keep(open(&pdf, 1), DiskPlace::Both, false);
        assert!(!voice(&store, &pdf).speaks(), "the rights did not come");
        store.write(Arc::clone(&tile), Arc::default(), 4);
        store.settle();
        assert!(holds(&in_system(&store, 1), &tile));
        assert!(reads(&store, &tile).is_some(), "the system's");
        // Speaks again once opened: on a busy machine 20 ms may pass by themselves.
        let speaks = |tile: &Tile| {
            until("it answers", || {
                look_and_hand(&store, &pdf, 1);
                let places = store.beside(&hash);
                places
                    .iter()
                    .any(|place| place.read(&tile.key, RASTER).is_some())
            });
        };
        until("it is written", || {
            look_and_hand(&store, &pdf, 1);
            store.write(Arc::clone(&tile), Arc::default(), 4);
            store.settle();
            holds(&next_to(&pdf, 1), &tile)
        });
        speaks(&tile);

        store.keep(open(&pdf, 1), DiskPlace::Beside, false);
        let hung = voice(&store, &pdf);
        let place = writer(&store, &pdf);
        until("its thread rests", || {
            !hung.hangs() && place.pending.left().messages == 0
        });
        hung.stalled.store(true, Ordering::SeqCst);
        assert!(
            store.read(&tile.key, RASTER, 4).is_some() && hung.speaks(),
            "the system's, the place not asked"
        );
        assert!(reads_beside(&store, &tile).is_none(), "the limit passes");
        assert!(
            !hung.speaks() && store.beside(&hash).is_empty(),
            "no second wait"
        );
        store.write(Arc::clone(&second), Arc::default(), 4);
        store.settle();
        assert!(holds(&in_system(&store, 1), &second));

        // The names of a look that never come: the place is silent once the limit is past.
        let (never, _held) = look_held(&store, &pdf, hash);
        let late = Late::new(store.places().clears(), Instant::now() + LIMIT);
        let other = pdf.with_file_name("b.pdf");
        let never = Found {
            file: other.clone(),
            names: Some(Coming(Arc::new(late))),
            ..never
        };
        store.found([3; 32], never);
        let silent = || !store.places().of(&other).unwrap().speaks();
        until("the names' limit", silent);

        // The thread itself hangs: with the place just opened, its write is in hand.
        hung.anew();
        store.write(Arc::clone(&third), Arc::default(), 4);
        let waits = store.clone();
        let waited = move || waits.wait_until(&[1; 32], 0, &Cancel::new());
        assert!(returns("the wait for a held writer", waited));
        until("the limit passes", || hung.hangs());
        let next = tile_of(1, 3);
        store.write(Arc::clone(&next), Arc::default(), 4);
        store.settle();
        assert!(holds(&in_system(&store, 1), &next));
        store.keep(HashSet::new(), DiskPlace::Beside, false);
        look_and_hand(&store, &pdf, 1);
        store.keep(open(&pdf, 1), DiskPlace::Beside, false);
        assert!(!hung.speaks(), "its thread hangs still");
        assert!(
            Arc::ptr_eq(&place, &writer(&store, &pdf)),
            "no second thread"
        );
        hung.stalled.store(false, Ordering::SeqCst);
        until("the thread is free", || !hung.hangs());
        speaks(&tile);
        drop(store);

        // Silent, a place takes up a Clear and a new bound all the same.
        let store = plain(&folder.join("system"));
        opened(&store, &pdf, 1, DiskPlace::Beside);
        store.write(Arc::clone(&tile), Arc::default(), 4);
        store.settle();
        assert!(!store.beside(&hash).is_empty() && holds(&next_to(&pdf, 1), &tile));
        voice(&store, &pdf).hush();
        store.set_bound(TILE_DISK_BYTES / 4);
        store.clear();
        look_and_hand(&store, &pdf, 1);
        assert!(reads(&store, &tile).is_none(), "opened anew after a Clear");
        store.settle();
        assert!(reads(&store, &tile).is_none() && !holds(&next_to(&pdf, 1), &tile));
        let bound = writer(&store, &pdf).bound.load(Ordering::SeqCst);
        assert_eq!(bound, store.bound());
        drop(store);

        let store = super::tests::store(&folder.join("system"), FAR, |shared| {
            shared.gate.set(true);
        });
        look_and_hand(&store, &pdf, 1);
        let mut two = open(&pdf, 1);
        two.insert(([2; 32], None));
        store.keep(two, DiskPlace::Beside, false);
        for _ in 0..=QUEUE / 2 {
            store.write(Arc::clone(&tile), Arc::default(), 4);
        }
        assert!(store.pending(&hash) > QUEUE / 2);
        let waited = move || store.wait_until(&[2; 32], 0, &Cancel::new());
        assert!(returns("another document's wait", waited));
        fs::remove_dir_all(&folder).ok();
    }

    /// Who reads the PDF reads its tiles, and nobody else: by the PDF's rights, and on the disk
    /// whatever the process's umask.
    #[cfg(unix)]
    #[test]
    fn the_folder_has_the_rights_of_its_file() {
        use std::os::unix::fs::PermissionsExt as _;
        for (file, same, want) in [
            (0o600, true, 0o700),
            (0o640, true, 0o750),
            (0o644, true, 0o755),
            (0o664, true, 0o775),
            (0o640, false, 0o700),
            (0o664, false, 0o755),
            (0o604, false, 0o700),
        ] {
            let mode = folder_mode(0o100_000 | file, same);
            assert_eq!(mode, want, "{file:o} {same}: {mode:o}");
        }
        let (folder, pdf) = job("rights");
        fs::set_permissions(&pdf, fs::Permissions::from_mode(0o664)).unwrap();
        let store = plain(&folder.join("system"));
        opened(&store, &pdf, 1, DiskPlace::Beside);
        let tile = tile_of(1, 0);
        store.write(Arc::clone(&tile), Arc::default(), 4);
        store.settle();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let document = next_to(&pdf, 1);
        let root = document.parent().unwrap();
        for path in [&folder_of(&pdf), root, &document] {
            assert_eq!(mode(path), 0o775, "{}", path.display());
        }
        assert_eq!(mode(&document.join(tile_name(&tile.key))), 0o644);
        fs::remove_dir_all(&folder).ok();

        for (file, same, want) in [
            (0o600, true, 0o600),
            (0o640, true, 0o640),
            (0o660, true, 0o640),
            (0o640, false, 0o600),
            (0o644, true, 0o644),
            (0o664, true, 0o644),
            (0o604, false, 0o600),
        ] {
            let mode = file_mode(0o100_000 | file, same);
            assert_eq!(mode, want, "{file:o} {same}: {mode:o}");
        }
        // A folder made before, open to all: the files guard themselves.
        let (folder, pdf) = job("rights-open");
        fs::set_permissions(&pdf, fs::Permissions::from_mode(0o600)).unwrap();
        fs::create_dir(folder_of(&pdf)).unwrap();
        fs::set_permissions(folder_of(&pdf), fs::Permissions::from_mode(0o777)).unwrap();
        let store = plain(&folder.join("system"));
        opened(&store, &pdf, 1, DiskPlace::Beside);
        store.write(tile, Arc::default(), 4);
        store.settle();
        let files = names(&next_to(&pdf, 1));
        assert_eq!(files.len(), 2, "the tile and the record: {files:?}");
        for path in &files {
            assert_eq!(mode(path), 0o600, "{}", path.display());
        }
        fs::remove_dir_all(&folder).ok();
    }

    /// a tile has the rights its PDF had when it was opened: not those of a file put at its
    /// path since, and those of a PDF opened while the tiles went to the system's folder and nobody
    /// looked next to it.
    #[cfg(unix)]
    #[test]
    fn the_rights_are_those_of_the_opening() {
        use std::os::unix::fs::PermissionsExt as _;
        let set = |path: &Path, mode| {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        };
        let mode_of = |store: &TileStore, pdf: &Path| {
            let tile = tile_of(1, 0);
            store.write(Arc::clone(&tile), Arc::default(), 4);
            store.settle();
            let file = next_to(pdf, 1).join(tile_name(&tile.key));
            fs::metadata(file).unwrap().permissions().mode() & 0o777
        };
        let (folder, pdf) = job("rights-replaced");
        set(&pdf, 0o600);
        let store = plain(&folder.join("system"));
        opened(&store, &pdf, 1, DiskPlace::Beside);
        let other = folder.join("other.pdf");
        fs::write(&other, "%PDF").unwrap();
        set(&other, 0o666);
        fs::rename(&other, &pdf).unwrap();
        assert_eq!(mode_of(&store, &pdf), 0o600);
        fs::remove_dir_all(&folder).ok();

        let (folder, pdf) = job("rights-kept");
        set(&pdf, 0o644);
        let store = plain(&folder.join("system"));
        store.look_beside(false);
        opened(&store, &pdf, 1, DiskPlace::System);
        store.keep(open(&pdf, 1), DiskPlace::Beside, false);
        assert_eq!(mode_of(&store, &pdf), 0o644);
        fs::remove_dir_all(&folder).ok();
    }

    /// a tile that waits keeps the rights of its own document, though another file was put at
    /// the path and opened since; that one's tiles have its own.
    #[cfg(unix)]
    #[test]
    fn each_document_has_its_own_rights() {
        use std::os::unix::fs::PermissionsExt as _;
        let (folder, pdf) = job("rights-two");
        fs::set_permissions(&pdf, fs::Permissions::from_mode(0o600)).unwrap();
        let store = store(&folder.join("system"), FAR, |shared| shared.gate.set(true));
        opened(&store, &pdf, 1, DiskPlace::Beside);
        store.write(tile_of(1, 0), Arc::default(), 4);
        let other = folder.join("other.pdf");
        fs::write(&other, "%PDF").unwrap();
        fs::set_permissions(&other, fs::Permissions::from_mode(0o666)).unwrap();
        fs::rename(&other, &pdf).unwrap();
        look_and_hand(&store, &pdf, 2);
        let mut two = open(&pdf, 1);
        two.extend(open(&pdf, 2));
        store.keep(two, DiskPlace::Beside, false);
        store.write(tile_of(2, 0), Arc::default(), 4);
        writer(&store, &pdf).gate.set(false);
        store.settle();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        for (hash, of_folder, of_file) in [(1, 0o700, 0o600), (2, 0o777, 0o644)] {
            let document = next_to(&pdf, hash);
            assert_eq!(mode(&document), of_folder, "{hash}");
            let files = names(&document);
            assert_eq!(files.len(), 2, "the tile and the record: {files:?}");
            for path in &files {
                assert_eq!(mode(path), of_file, "{}", path.display());
            }
        }
        fs::remove_dir_all(&folder).ok();
    }

    /// what was put in the place of a folder just made is an error and stays as it is: a link to
    /// a folder of the user's, a file, a folder with something in it, one of another owner.
    #[cfg(unix)]
    #[test]
    fn a_new_folder_is_known_by_its_handle() {
        use std::os::unix::fs::PermissionsExt as _;
        let (folder, pdf) = job("rights-handle");
        let set = |path: &Path, mode| {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        };
        set(&pdf, 0o666);
        let rights = Rights::of(&pdf, None);
        let [private, full, link, file] =
            ["private", "full", "link", "file"].map(|name| folder.join(name));
        for made in [&private, &full] {
            fs::create_dir(made).unwrap();
            set(made, 0o700);
        }
        for file in [&file, &full.join("a")] {
            fs::write(file, [1]).unwrap();
            set(file, 0o600);
        }
        std::os::unix::fs::symlink(&private, &link).unwrap();
        for (path, seen, mode) in [
            (&link, &private, 0o700),
            (&full, &full, 0o700),
            (&file, &file, 0o600),
        ] {
            assert!(rights.give_folder(path).is_err(), "{}", path.display());
            let now = fs::metadata(seen).unwrap().permissions().mode() & 0o777;
            assert_eq!(now, mode, "{}", seen.display());
        }
        // An empty folder of the administrator's on every Mac.
        #[cfg(target_os = "macos")]
        assert!(rights.give_folder(Path::new("/var/empty")).is_err());
        assert!(rights.give_folder(&private).is_ok(), "the new one itself");
        let now = fs::metadata(&private).unwrap().permissions().mode() & 0o777;
        assert_eq!(now, 0o777);
        fs::remove_dir_all(&folder).ok();
    }

    /// where the application gives no calls for the system's lists, nothing is written next to
    /// a file: the tiles go to the system's folder.
    #[cfg(not(target_os = "linux"))]
    #[test]
    fn without_the_system_s_lists_nothing_is_beside() {
        let (folder, pdf) = job("no-lists");
        let store = TileStore::open(&folder.join("system"), TILE_DISK_BYTES).unwrap();
        store.look_beside(true);
        opened(&store, &pdf, 1, DiskPlace::Beside);
        let tile = tile_of(1, 0);
        store.write(Arc::clone(&tile), Arc::default(), 4);
        store.settle();
        assert!(!folder_of(&pdf).exists());
        assert!(holds(&in_system(&store, 1), &tile));
        fs::remove_dir_all(&folder).ok();
    }

    /// An access list as the attribute has it: acl(5) as `linux/posix_acl_xattr.h` lays it out, the
    /// version 2, then of each entry its tag, its rights and its id. The user, a user named, the group,
    /// the mask, the others.
    #[cfg(target_os = "linux")]
    fn posix_list([user, named, group, mask, others]: [u16; 5]) -> Vec<u8> {
        const NOBODY: u32 = u32::MAX;
        let mut bytes = 2_u32.to_le_bytes().to_vec();
        for (tag, rights, id) in [
            (0x01_u16, user, NOBODY),
            (0x02, named, 65_534),
            (0x04, group, NOBODY),
            (0x10, mask, NOBODY),
            (0x20, others, NOBODY),
        ] {
            bytes.extend(tag.to_le_bytes());
            bytes.extend(rights.to_le_bytes());
            bytes.extend(id.to_le_bytes());
        }
        bytes
    }

    /// the group's bits of a PDF with a list are the list's mask: `group::---` under `mask::rw-`
    /// opens no folder to the group.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_list_s_mask_opens_no_folder() {
        use rustix::fs::{XattrFlags, setxattr};
        use std::os::unix::fs::PermissionsExt as _;
        let (folder, pdf) = job("list-folder");
        let list = posix_list([6, 6, 0, 6, 0]);
        setxattr(&pdf, "system.posix_acl_access", &list, XattrFlags::empty())
            .expect("a file system with access lists");
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&pdf), 0o660, "the mask for the group");
        let store = plain(&folder.join("system"));
        opened(&store, &pdf, 1, DiskPlace::Beside);
        let tile = tile_of(1, 0);
        store.write(Arc::clone(&tile), Arc::default(), 4);
        store.settle();
        let document = next_to(&pdf, 1);
        assert!(holds(&document, &tile));
        for path in [&folder_of(&pdf), document.parent().unwrap(), &document] {
            assert_eq!(mode(path), 0o700, "{}", path.display());
        }
        fs::remove_dir_all(&folder).ok();
    }

    /// in a folder made before, whose default list names another user, a tile has its PDF's own
    /// list: none, or the same entries with the mask for reading alone, though the list gives the group
    /// less than that mask.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_tile_has_the_list_of_its_file() {
        use rustix::fs::{XattrFlags, getxattr, setxattr};
        use std::os::unix::fs::PermissionsExt as _;
        const ACCESS: &str = "system.posix_acl_access";
        for (name, own, want) in [
            ("list-none", None, None),
            ("list-own", Some([6, 6, 0, 6, 0]), Some([6, 6, 0, 4, 0])),
        ] {
            let (folder, pdf) = job(name);
            fs::set_permissions(&pdf, fs::Permissions::from_mode(0o640)).unwrap();
            let set = |path: &Path, name, rights| {
                setxattr(path, name, &posix_list(rights), XattrFlags::empty())
            };
            if let Some(own) = own {
                set(&pdf, ACCESS, own).expect("a file system with access lists");
            }
            let before = folder_of(&pdf);
            fs::create_dir(&before).unwrap();
            set(&before, "system.posix_acl_default", [7, 7, 7, 7, 7])
                .expect("a file system with access lists");
            let store = plain(&folder.join("system"));
            opened(&store, &pdf, 1, DiskPlace::Beside);
            let tile = tile_of(1, 0);
            store.write(Arc::clone(&tile), Arc::default(), 4);
            store.settle();
            let mut bytes = [0; 256];
            let file = next_to(&pdf, 1).join(tile_name(&tile.key));
            assert!(file.is_file(), "{name}");
            let length = getxattr(&file, ACCESS, &mut bytes[..]).ok();
            let got = length.map(|length| bytes[..length].to_vec());
            assert_eq!(got, want.map(posix_list), "{name}");
            fs::remove_dir_all(&folder).ok();
        }
    }
}
