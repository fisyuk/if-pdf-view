//! The disk store of tiles: files in the system's cache
//! folder, bounded, read on the plates job's worker, written on the store's own thread; a broken
//! or foreign file is a miss, removed, and the tile rendered again. Beside it the places next to the
//! open files, of the same layout.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet};
use std::fs;
use std::hash::{BuildHasher as _, RandomState};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, TrySendError, sync_channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use ifpdf_host::Cancel;

use crate::Region;
use crate::colors::OwnColor;
use crate::lines::Lines;
use crate::notes::{CmykProfile, Kind, PageNote, PageNotes, Record, Told};
use crate::tiles::{Plate, Ring, Samples, Tile, TileKey, tile_region};
use crate::work::{Budget, beside_last_grant};

pub(crate) use beside::Reading;
#[cfg(test)]
pub(crate) use beside::tests as beside_tests;
use beside::{Beside, Making, Places, Routes, is_folder, make_folders, read_first};
use deletion::{
    After, Asked, Deletion, Ppis, SLICE, after_message, hash_of, is_ours, mark, marker,
};

use lock::Lock;
use rights::Rights;

pub use beside::{DiskPlace, Found};
pub use rights::AccessLists;

mod beside;
mod deletion;
mod lock;
mod rights;

/// The bound of the disk store in bytes.
pub const TILE_DISK_BYTES: u64 = 4 << 30;

/// The disk's block a file is counted by, whole ([`whole_blocks`]): the default of NTFS and APFS, what
/// ext4 typically has.
const BLOCK: u64 = 4096;
/// The store holds a file for each so many bytes of its bound, and [`MOST_FILES`] at most
/// ([`most_files`]): a compressed file is often a block long, and the sweep at the opening and the
/// index grow with the number of files.
const BOUND_PER_FILE: u64 = 64 << 10;
const MOST_FILES: u64 = 262_144;




































pub const TILE_FORMAT: u32 = 26;

/// The engine's rev the build read from `Cargo.lock` (`build.rs`).
pub const ENGINE_REV: &str = env!("IFPDF_ENGINE_REV");

const MAGIC: &[u8; 8] = b"IFPDFVT1";
/// Writes queued at most; a full queue drops the write. 256 tiles of 256 hold the bytes 64 of
/// 512 held.
const QUEUE: usize = 256;
/// The tiles whose files the work at rest makes at once before it queues them.
const BATCH: usize = 64;
/// How often the ring's waiting write reads its stop flag.
const WAIT_STEP: Duration = Duration::from_millis(2);
/// Four process plates plus the most inks of a format's file, all of them spot inks;
/// the engine's spot limit is under it
/// (`ifpdf_color::MAX_SPOTS`, 60 at the rev). A bound of reading alone, no part of [`TILE_FORMAT`].
const MAX_PLANES: usize = 4 + 64;
/// An eviction of the files goes on past a bound by this part of it, in whole files: past the
/// bound on their number by 256 at 64 GiB. Each goes over the whole index and reads the folders it
/// touches, about 0.1 s there, so that a full store pays it once in 256 writes, not at
/// each.
const AHEAD: u64 = 1024;
/// The choice of a bound's files asks after so many of them whether the store ends: a cut
/// of 262,144 files to a sixteenth took 0.3 to 0.46 s on View's desktop, Linux and Windows.
const LOOK: usize = 4096;
/// A `.tmp` file older than this is a crashed writer's.
const STALE: Duration = Duration::from_secs(600);

enum Message {
    /// A tile, its page key's notes as known at the send, the ceiling of
    /// the request that rendered it (its record's name) and the clear generation it was sent
    /// under: a write of an older one is skipped.
    Write(Arc<Tile>, Arc<PageNotes>, u8, u64),
    /// A tile of the work at rest, its file made by the caller ([`TileStore::write_waiting`]); the
    /// ceiling and the generation as above.
    Packed(TileKey, Vec<u8>, u8, u64),
    Used(PathBuf, SystemTime),
    /// Wakes the thread to read the bound, the clear generation and the state asked by
    /// [`TileStore::keep`]: its loss to a full queue does not matter, the queued messages wake it.
    Wake,
}

impl Message {
    /// Whether it brings a tile's file: the test gate holds it, a full queue counts it dropped.
    fn writes(&self) -> bool {
        matches!(self, Message::Write(..) | Message::Packed(..))
    }
}

/// What the thread has still to do, for [`TileStore::settle`] and [`TileStore::finish`].
#[derive(Default)]
struct Pending {
    left: Mutex<Left>,
    done: Condvar,
}

#[derive(Default)]
struct Left {
    /// The messages not yet handled.
    messages: usize,
    /// The number of the last state whose deletion is worked off: it is not done while the state
    /// asked has another ([`Shared::asks`]).
    deleted: u64,
    /// The bound, a Clear or the other revisions' folders have files to go.
    removing: bool,
}

impl Pending {
    fn left(&self) -> MutexGuard<'_, Left> {
        self.left.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self) {
        self.left().messages += 1;
    }

    fn finish(&self) {
        let mut left = self.left();
        left.messages = left.messages.saturating_sub(1);
        if left.messages == 0 {
            self.done.notify_all();
        }
    }
}

/// A gate the writer passes before each message and waits at before each write and each slice of
/// removals: the tests hold it shut; closed, it ends the thread (the store's last handle dropped).
#[derive(Default)]
struct Gate {
    state: Mutex<GateState>,
    open: Condvar,
}

#[derive(Default)]
struct GateState {
    shut: bool,
    /// The store's last handle is dropped: the thread ends at its next message or at the gate.
    closed: bool,
    /// The thread waits at the gate shut (tests: a write held there).
    #[cfg(test)]
    waiting: bool,
    /// The thread ends at the gate (tests: a disconnected writer).
    #[cfg(test)]
    quit: bool,
    /// How many writes or slices the gate still lets through though shut.
    #[cfg(test)]
    steps: usize,
    /// When the thread last looked at the gate; `None` while it waits there or for a message.
    #[cfg(test)]
    looked: Option<Instant>,
    /// The longest time between two of its looks: what a quit may wait for.
    #[cfg(test)]
    longest: Duration,
}

#[cfg(test)]
impl GateState {
    /// Ends the stretch since the last look, and begins the next one unless the thread `waits`.
    fn look(&mut self, waits: bool) {
        let now = Instant::now();
        if let Some(looked) = self.looked {
            self.longest = self.longest.max(now - looked);
        }
        self.looked = (!waits).then_some(now);
    }
}

impl Gate {
    /// Waits, before a `write` or a slice of a deletion, while the gate is shut; `false`: the
    /// thread ends (the gate closed, or a test's quit).
    fn pass(&self, write: bool) -> bool {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        #[cfg(test)]
        state.look(true);
        while write && state.shut && !state.closed {
            #[cfg(test)]
            if state.quit {
                return false;
            }
            #[cfg(test)]
            {
                if state.steps > 0 {
                    state.steps -= 1;
                    break;
                }
                state.waiting = true;
                self.open.notify_all();
            }
            state = self
                .open
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        #[cfg(test)]
        {
            state.waiting = false;
            state.look(false);
        }
        !state.closed
    }

    /// Whether the last handle is dropped: the sweep ends at its next file.
    fn closed(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        #[cfg(test)]
        let state = {
            let mut state = state;
            state.look(false);
            state
        };
        state.closed
    }

    /// The thread waits for a message: no stretch between two looks holds that.
    #[cfg(test)]
    fn idle(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.look(true);
    }

    /// The longest stretch between two looks of the thread since the last call.
    #[cfg(test)]
    fn longest(&self) -> Duration {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut state.longest)
    }

    /// Ends the thread at its next message, or at the gate where it waits.
    fn close(&self) {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .closed = true;
        self.open.notify_all();
    }

    #[cfg(test)]
    fn set(&self, shut: bool) {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .shut = shut;
        self.open.notify_all();
    }

    /// Lets the thread that waits at the gate shut through once: [`Gate::held`] waits for the next
    /// time.
    #[cfg(test)]
    fn step(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.steps += 1;
        state.waiting = false;
        self.open.notify_all();
    }

    /// Ends the thread at the gate (it must be shut).
    #[cfg(test)]
    fn quit(&self) {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .quit = true;
        self.open.notify_all();
    }

    /// Waits until the thread waits at the gate shut.
    #[cfg(test)]
    fn held(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        while !state.waiting {
            state = self
                .open
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

struct Shared {
    root: PathBuf,
    /// The tiles served from disk.
    reads: std::sync::atomic::AtomicU64,
    sender: SyncSender<Message>,
    pending: Pending,
    gate: Gate,
    /// The bound in bytes, read by the thread before each message.
    bound: AtomicU64,
    /// Raised by each Clear, read by the thread before each message and each slice; at the start 1
    /// where a quit left a Clear undone ([`marker`]), else 0.
    generation: AtomicU64,
    /// The number of the last Clear worked off, 0 at the start ([`Shared::clearing`]).
    cleared: AtomicU64,
    /// The quit's helper has left the marker of a Clear, or is about to ([`Shared::mark_clear`]).
    marked: AtomicBool,
    /// The state [`TileStore::keep`] asked last; the lock is held for its swap and its reading alone.
    asked: Mutex<Asked>,
    /// The number of that state, raised with it, read by the thread before each message and each
    /// slice of a deletion; the start's is 1.
    asks: AtomicU64,
    /// The bytes of the files on the disk, as the thread's running total publishes them.
    used: AtomicU64,
    /// The `Write` messages a full queue refused (no other message counts).
    dropped: AtomicU64,
    /// Another copy of the program has the folder ([`Own`]): the store answers nothing, takes no tile
    /// and touches no file, until its thread has the lock ([`Lock::wait`]).
    shut: AtomicBool,
    /// The thread runs: cleared when it ends, so that a waiting write does not wait for it.
    alive: AtomicBool,
    /// What is known of the files: filled by the thread's sweep, kept at each write, eviction and
    /// clear, and at a read that finds a file gone. A place next to a file shares it with its thread.
    names: Arc<Names>,
    /// How long a slice of removals goes on ([`SLICE`]; the tests: a name or a file).
    slice: Duration,
    /// A test holds the thread inside a removal, where no gate frees it.
    #[cfg(test)]
    stall: Stall,
    /// Next to a file: what its writing place has beyond the system's store.
    beside: Option<Beside>,
}

/// A slow removal of the tests.
#[cfg(test)]
#[derive(Default)]
struct Stall {
    on: AtomicBool,
    /// The thread stands there.
    there: AtomicBool,
}

#[cfg(test)]
impl Stall {
    fn pass(&self) {
        while self.on.load(Ordering::SeqCst) {
            self.there.store(true, Ordering::SeqCst);
            std::thread::sleep(WAIT_STEP);
        }
        self.there.store(false, Ordering::SeqCst);
    }
}

/// What is known of a store's files without the disk.
#[derive(Default)]
struct Names(Mutex<Held>);

#[derive(Default)]
struct Held {
    /// The cells held at k 1.
    cells: Cells,
    /// In the system's store the cells held at k 2 and 4 too ([`TileStore::known`]).
    finer: HashMap<(StoredLevel, u8), LevelCells>,
    /// The names of all tiles and records next to a file, by document; `None` for the system's store,
    /// which knows its tiles by their cells and asks the disk for a record.
    files: Option<HashMap<[u8; 32], HashSet<String>>>,
    /// The k's of those records that were read or written, by document and name: each goes with its
    /// name.
    ks: HashMap<([u8; 32], String), u8>,
    /// The documents whose names are still to come, each until when.
    coming: HashMap<[u8; 32], Instant>,
}

impl Names {
    /// Those of a place next to a file.
    fn listed() -> Names {
        Names(Mutex::new(Held::new(true)))
    }

    fn lock(&self) -> MutexGuard<'_, Held> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes in the file `path`.
    fn put(&self, path: &Path) {
        self.lock().put(path);
    }

    /// Drops the file `path`.
    fn forget(&self, path: &Path) {
        let Some((hash, name)) = document_of(path) else {
            return;
        };
        let mut held = self.lock();
        if let Some(names) = held.files.as_mut().and_then(|files| files.get_mut(&hash)) {
            names.remove(name);
            held.ks.remove(&(hash, name.to_owned()));
        }
        let Some((level, k, cell)) = cell_of(hash, name) else {
            return;
        };
        if k == 1 {
            take(&mut held.cells, &level, cell);
        } else {
            take(&mut held.finer, &(level, k), cell);
        }
    }

    /// The names of `paths` alone from now on. Made and dropped outside the lock: the interface
    /// thread reads them.
    fn fill<'a>(&self, paths: impl Iterator<Item = &'a PathBuf>) {
        let mut held = Held::new(self.lock().files.is_some());
        for path in paths {
            held.put(path);
        }
        let old = std::mem::replace(&mut *self.lock(), held);
        drop(old);
    }

    fn clear(&self) {
        self.fill(std::iter::empty());
    }

    /// No names are known of the document `hash` any more; where `until` is given they are to come, by
    /// then ([`Names::join`]).
    fn anew(&self, hash: [u8; 32], until: Option<Instant>) {
        let mut held = self.lock();
        held.cells.retain(|level, _| level.hash != hash);
        held.ks.retain(|(of, _), _| *of != hash);
        held.coming.remove(&hash);
        if let Some(until) = until {
            held.coming.insert(hash, until);
        }
        if let Some(files) = &mut held.files {
            files.insert(hash, HashSet::new());
        }
    }

    /// The names of the document `hash` that were to come `until` then have come, with their index
    /// ([`cells_of`]), made before: this may be the interface thread's call. They join those written
    /// since. Dropped where they are not waited for any more: a Clear or the place's own sweep came
    /// first, the document was opened anew, or it is too late.
    fn join(&self, hash: [u8; 32], until: Instant, (names, cells): (HashSet<String>, Cells)) {
        let mut held = self.lock();
        if held.coming.get(&hash) != Some(&until) {
            return;
        }
        held.coming.remove(&hash);
        for (level, cells) in cells {
            held.cells.entry(level).or_default().extend(cells);
        }
        if let Some(files) = &mut held.files {
            let known = files.entry(hash).or_default();
            let since = std::mem::replace(known, names);
            known.extend(since);
        }
    }

    /// Whether names did not come in time; told once.
    fn overdue(&self) -> bool {
        let mut held = self.lock();
        let (now, before) = (Instant::now(), held.coming.len());
        held.coming.retain(|_, until| *until > now);
        held.coming.len() < before
    }

    /// Whether a place next to a file has the file `name`.
    fn has(&self, hash: &[u8; 32], name: &str) -> bool {
        let held = self.lock();
        let names = held.files.as_ref().and_then(|files| files.get(hash));
        names.is_some_and(|names| names.contains(name))
    }

    /// The k of the record `name`, where the names have it and it was read or written.
    fn k(&self, hash: &[u8; 32], name: &str) -> Option<u8> {
        self.lock().ks.get(&(*hash, name.to_owned())).copied()
    }

    /// The record `name` says `k`; nothing where the names have it no more.
    fn note_k(&self, hash: &[u8; 32], name: &str, k: u8) {
        let mut held = self.lock();
        let names = held.files.as_ref().and_then(|files| files.get(hash));
        if names.is_some_and(|names| names.contains(name)) {
            held.ks.insert((*hash, name.to_owned()), k);
        }
    }

    /// Whether the names of the document `hash` are still to come.
    fn coming(&self, hash: &[u8; 32]) -> bool {
        self.lock().coming.contains_key(hash)
    }

    /// Whether the system's store holds the tile of `key`.
    fn holds(&self, key: &TileKey) -> bool {
        let (level, cell) = (StoredLevel::of(key), (key.column, key.row));
        let held = self.lock();
        let cells = match key.k {
            1 => held.cells.get(&level),
            k => held.finer.get(&(level, k)),
        };
        cells.is_some_and(|cells| cells.contains(&cell))
    }

    /// The levels of a page held at k 1, with their cells.
    fn levels(&self, of: ([u8; 32], u64, usize)) -> Vec<(u32, LevelCells)> {
        (self.lock().cells.iter())
            .filter(|(level, _)| (level.hash, level.options, level.page) == of)
            .map(|(level, cells)| (level.ppi, cells.clone()))
            .collect()
    }

    /// The greatest ppi of a page held at k 1.
    fn finest(&self, of: ([u8; 32], u64, usize)) -> Option<u32> {
        (self.lock().cells.keys())
            .filter(|level| (level.hash, level.options, level.page) == of)
            .map(|level| level.ppi)
            .max()
    }

    /// The cells of `level` held at k 1.
    fn cells(&self, level: &StoredLevel) -> LevelCells {
        self.lock().cells.get(level).cloned().unwrap_or_default()
    }
}

impl Held {
    fn new(listed: bool) -> Held {
        Held {
            cells: Cells::new(),
            finer: HashMap::new(),
            files: listed.then(HashMap::new),
            ks: HashMap::new(),
            coming: HashMap::new(),
        }
    }

    fn put(&mut self, path: &Path) {
        let Some((hash, name)) = document_of(path) else {
            return;
        };
        match cell_of(hash, name) {
            Some((level, 1, cell)) => {
                self.cells.entry(level).or_default().insert(cell);
            }
            Some((level, k, cell)) if self.files.is_none() => {
                self.finer.entry((level, k)).or_default().insert(cell);
            }
            _ => {}
        }
        if let Some(files) = &mut self.files {
            files.entry(hash).or_default().insert(name.to_owned());
        }
    }
}

/// Takes `cell` out of the cells of `level`, which goes with its last one.
fn take<K: Eq + std::hash::Hash>(levels: &mut HashMap<K, LevelCells>, level: &K, cell: (u32, u32)) {
    if let Some(cells) = levels.get_mut(level) {
        cells.remove(&cell);
        if cells.is_empty() {
            levels.remove(level);
        }
    }
}

/// The index of the cells held at k 1, by level.
type Cells = HashMap<StoredLevel, LevelCells>;

/// A level's cells held at k 1.
pub type LevelCells = HashSet<(u32, u32)>;

/// A level of the disk store's index of k 1 cells: a
/// document's hash, its drawing options, a page and a ppi.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StoredLevel {
    pub hash: [u8; 32],
    pub options: u64,
    /// The page, from 1.
    pub page: usize,
    pub ppi: u32,
}

impl StoredLevel {
    /// The level of `key`.
    pub fn of(key: &TileKey) -> StoredLevel {
        StoredLevel {
            hash: key.hash,
            options: key.options,
            page: key.page,
            ppi: key.ppi,
        }
    }
}

/// The disk store; a clone shares it: the system's folder, and the places next to the open files,
/// written to by the setting ([`DiskPlace`]) and read by the readers alone. The drop of the last clone ends the thread and waits for
/// it: the message or the slice of removals in hand is finished, the queued ones are dropped, as the
/// process's end drops them, and no file is written after the drop but the marker of a Clear that
/// is not worked off. The program's own waits for a bounded time and lets the thread go
/// ([`Own::lets_go`]). The files still to go are the next start's. Nobody waits for the threads next
/// to files.
#[derive(Clone)]
pub struct TileStore(Arc<Front>);

/// What the program's own store has beyond that of a test or a host ([`TileStore::open_own`]).
#[derive(Clone)]
pub struct Own {
    /// How long the last handle's drop waits for the thread, which may stand in a slow removal; then
    /// the end of the process cuts it.
    pub lets_go: Duration,
    /// How long between two tries for the folder while another copy of the program has it.
    pub again: Duration,
    /// Called once, on the store's thread, when the folder became this copy's after a wait: the work
    /// at rest has somewhere to go.
    pub wake: Arc<dyn Fn() + Send + Sync>,
}

struct Front {
    system: Owner,
    places: beside::Lock,
    /// How long whatever is asked next to a file may take ([`beside::LIMIT`]).
    limit: Duration,
    /// What a test changes of a writing place before its thread starts.
    #[cfg(test)]
    set: Option<fn(&mut Shared)>,
}

/// A store as the readers next to files hold it: it does not keep the store.
pub(crate) struct FarStore(std::sync::Weak<Front>);

impl FarStore {
    pub fn near(&self) -> Option<TileStore> {
        self.0.upgrade().map(TileStore)
    }
}

impl std::ops::Deref for Front {
    type Target = Owner;

    fn deref(&self) -> &Owner {
        &self.system
    }
}

impl Drop for Front {
    fn drop(&mut self) {
        let places = self
            .places
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        for writer in places.all() {
            writer.gate.close();
            let _ = writer.sender.try_send(Message::Wake);
        }
    }
}

/// The handles' share: the thread holds [`Shared`] alone, so that the last handle's drop is
/// this one's.
struct Owner {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// [`Own::lets_go`]; `None` waits for the thread's end.
    lets_go: Option<Duration>,
}

impl Shared {
    /// A store's own part in the folder `root`, not begun, and the end of its queue for the thread.
    fn new(root: PathBuf, bound: u64, names: Arc<Names>) -> (Shared, Receiver<Message>) {
        let (sender, receiver) = sync_channel(QUEUE);
        let shared = Shared {
            root,
            reads: std::sync::atomic::AtomicU64::new(0),
            sender,
            pending: Pending::default(),
            gate: Gate::default(),
            bound: AtomicU64::new(bound),
            generation: AtomicU64::new(0),
            cleared: AtomicU64::new(0),
            marked: AtomicBool::new(false),
            asked: Mutex::default(),
            asks: AtomicU64::new(1),
            used: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
            shut: AtomicBool::new(false),
            alive: AtomicBool::new(true),
            names,
            slice: SLICE,
            #[cfg(test)]
            stall: Stall::default(),
            beside: None,
        };
        (shared, receiver)
    }

    /// Starts the thread over `folder`, the one that holds the store's own; it has the `lock` until
    /// its end.
    fn start(
        self: &Arc<Self>,
        folder: PathBuf,
        receiver: Receiver<Message>,
        lock: Option<Lock>,
    ) -> io::Result<std::thread::JoinHandle<()>> {
        self.pending.add();
        let writer = Arc::clone(self);
        std::thread::Builder::new()
            .name("tile store".to_string())
            .spawn(move || {
                let _alive = Alive(&writer);
                run(&writer, &folder, &receiver, lock);
            })
    }

    /// Whether a deletion is asked and not done, `left` being what the thread has still to do; one
    /// that ended does no more.
    fn deleting(&self, left: &Left) -> bool {
        left.deleted != self.asks.load(Ordering::SeqCst) && self.alive.load(Ordering::SeqCst)
    }

    /// Whether a Clear is asked and not worked off, from the call of [`TileStore::clear`] on: old
    /// files may be there, and none of them answers.
    fn clearing(&self) -> bool {
        self.generation.load(Ordering::SeqCst) != self.cleared.load(Ordering::SeqCst)
    }

    fn shut(&self) -> bool {
        self.shut.load(Ordering::SeqCst)
    }

    /// Whether the store answers no question: another copy has its folder, or a Clear is not worked
    /// off.
    fn mute(&self) -> bool {
        self.shut() || self.clearing()
    }

    /// Whether files are to go, whoever asked; a thread that ended removes no more.
    fn removing(&self, left: &Left) -> bool {
        let rest = left.removing || self.clearing();
        self.deleting(left) || rest && self.alive.load(Ordering::SeqCst)
    }

    /// Tells what the thread holds and has still to remove: the bytes before the end of a Clear, for
    /// a wait ends with it.
    fn publish(&self, index: &Index, deletion: &Deletion) {
        let used = index.total.saturating_add(deletion.going().0);
        self.used.store(used, Ordering::SeqCst);
        let mut left = self.pending.left();
        if deletion.documents_gone() {
            left.deleted = deletion.count;
        }
        left.removing = !deletion.is_empty();
        let before = self.cleared.swap(deletion.cleared, Ordering::SeqCst);
        drop(left);
        // The quit's helper may have marked the Clear between the marker's removal and here.
        if before != deletion.cleared && !self.clearing() && self.marked.load(Ordering::SeqCst) {
            fs::remove_file(marker(&self.root)).ok();
        }
        self.pending.done.notify_all();
    }

    /// Leaves the marker of a Clear that is not worked off, for its thread may stand in a removal and
    /// never take it up; and takes it away where the Clear was done meanwhile, as [`Shared::publish`]
    /// does.
    fn mark_clear(&self) {
        if !self.at_hand() {
            return;
        }
        self.marked.store(true, Ordering::SeqCst);
        mark(&self.root);
        if !self.clearing() {
            fs::remove_file(marker(&self.root)).ok();
        }
    }

    /// Waits until `deadline` at most for the thread's end; whether it has ended.
    fn ended(&self, deadline: Instant) -> bool {
        let mut left = self.pending.left();
        while self.alive.load(Ordering::SeqCst) {
            let wait = deadline.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                return false;
            }
            let waited = self.pending.done.wait_timeout(left, wait);
            left = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
        true
    }
}

impl std::ops::Deref for Owner {
    type Target = Shared;

    fn deref(&self) -> &Shared {
        &self.shared
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        self.shared.gate.close();
        // Wakes a thread waiting for a message; with the queue full it does not wait and reads
        // the gate before its next one.
        let _ = self.shared.sender.try_send(Message::Wake);
        if let Some(thread) = self.thread.take() {
            if (self.lets_go).is_some_and(|most| !self.shared.ended(Instant::now() + most)) {
                tracing::info!("the tile store's thread is let go: a file's removal takes long");
                return;
            }
            // A thread that panicked has ended as well.
            let _ = thread.join();
        }
    }
}

impl std::fmt::Debug for TileStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("TileStore").field(&self.0.root).finish()
    }
}

impl TileStore {
    /// The store in `folder`, holding at most `bound` bytes of files, counted by whole blocks, and
    /// a file for each 64 KiB of it: `None`, with one log line, when the folder cannot be made or
    /// the thread not started.
    pub fn open(folder: &Path, bound: u64) -> Option<TileStore> {
        TileStore::open_as(folder, bound, ENGINE_REV)
    }

    /// [`TileStore::open`] as the engine `rev` (its first 12 hex digits name the folder).
    fn open_as(folder: &Path, bound: u64, rev: &str) -> Option<TileStore> {
        TileStore::open_with(folder, bound, (rev, None), |_| {})
    }

    /// [`TileStore::open`] for the program, whose quit waits for no slow disk: the thread may outlive
    /// the store, so nobody may remove the folder after it.
    pub fn open_own(folder: &Path, bound: u64, own: Own) -> Option<TileStore> {
        TileStore::open_with(folder, bound, (ENGINE_REV, Some(own)), |_| {})
    }

    /// [`TileStore::open_as`] or [`TileStore::open_own`], with what `set` changes before the thread
    /// starts (tests).
    fn open_with(
        folder: &Path,
        bound: u64,
        (rev, own): (&str, Option<Own>),
        set: impl FnOnce(&mut Shared),
    ) -> Option<TileStore> {
        let root = folder.join(revision(rev));
        let refused = |error: io::Error| {
            tracing::warn!(folder = %folder.display(), %error, "no tile store");
        };
        make_folder(folder).map_err(refused).ok()?;
        let lock = (own.as_ref()).map(|own| Lock::of(folder, own.again, Arc::clone(&own.wake)));
        let shut = lock.as_ref().is_some_and(|lock| lock.theirs);
        if !shut {
            make_folder(&root).map_err(refused).ok()?;
        }
        let left_undone = !shut && marker(&root).exists();
        let (mut shared, receiver) = Shared::new(root, bound, Arc::default());
        shared.generation = AtomicU64::new(u64::from(left_undone));
        shared.shut = AtomicBool::new(shut);
        set(&mut shared);
        let shared = Arc::new(shared);
        match shared.start(folder.to_path_buf(), receiver, lock) {
            Ok(thread) => Some(TileStore(Arc::new(Front {
                system: Owner {
                    shared,
                    thread: Some(thread),
                    lets_go: own.map(|own| own.lets_go),
                },
                places: Mutex::default(),
                limit: beside::LIMIT,
                #[cfg(test)]
                set: None,
            }))),
            Err(error) => {
                tracing::warn!(%error, "no tile store: its thread did not start");
                None
            }
        }
    }

    fn places(&self) -> MutexGuard<'_, Places> {
        self.0.places.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The places next to files that answer for the document `hash`.
    pub(crate) fn beside(&self, hash: &[u8; 32]) -> Vec<Reading> {
        self.places().reading(hash)
    }

    pub(crate) fn far(&self) -> FarStore {
        FarStore(Arc::downgrade(&self.0))
    }

    pub(crate) fn count_read(&self) {
        self.0.reads.fetch_add(1, Ordering::Relaxed);
    }

    /// The k of a ppi's record next to the file, as far as it was read or written: no file is read.
    pub(crate) fn k_beside(
        &self,
        (hash, options, page, ppi, ceiling): ([u8; 32], u64, usize, u32, u8),
    ) -> Option<u8> {
        let record = k_name(options, page, ppi, ceiling)?;
        (self.beside(&hash).iter()).find_map(|place| place.known_k(&hash, &record))
    }

    /// Whether a ppi's record lies next to the file by the names, or they are still coming.
    pub(crate) fn may_have_k(
        &self,
        (hash, options, page, ppi, ceiling): ([u8; 32], u64, usize, u32, u8),
    ) -> bool {
        k_name(options, page, ppi, ceiling).is_some_and(|record| {
            let places = self.beside(&hash);
            (places.iter()).any(|place| place.has_name(&hash, &record) || place.coming(&hash))
        })
    }

    fn routes(&self, hash: &[u8; 32]) -> Routes {
        self.places().routes(hash)
    }

    /// The stores the tiles of the document `hash` go to; none where only the system's folder is left,
    /// and another copy of the program has it.
    fn stores_of(&self, hash: &[u8; 32]) -> Vec<Arc<Shared>> {
        let Routes { mut beside, system } = self.routes(hash);
        if system && !self.0.shut() {
            beside.push(Arc::clone(&self.0.shared));
        }
        beside
    }

    /// Whether the tiles of the document `hash` have somewhere to go: what is drawn ahead for
    /// the disk alone is drawn in vain without.
    pub fn takes(&self, hash: &[u8; 32]) -> bool {
        !self.stores_of(hash).is_empty()
    }

    /// Whether another copy of the program has the system's folder: this one keeps its tiles in memory
    /// and next to files until it is free.
    pub fn shut(&self) -> bool {
        self.0.shut()
    }

    /// [`TileStore::used`] where the store keeps anything on the disk: `None` while another copy of the
    /// program has the system's folder and no place next to a file is written.
    pub fn in_use(&self) -> Option<u64> {
        let written = || self.places().writers().iter().any(|place| !place.refused());
        (!self.shut() || written()).then(|| self.used())
    }

    /// Whether View looks next to a file under System Folder too: on macOS the system would ask the
    /// person. The application says it once, before the first file.
    pub fn look_beside(&self, always: bool) {
        self.places().looks = always;
    }

    /// Reads and writes the access lists next to a file by `lists` from now on: the
    /// application's calls of its system. It says so once, before the first file. Without, the crate's
    /// own on Linux; on another system nothing is written next to a file then.
    pub fn set_access_lists(&self, lists: Arc<dyn AccessLists>) {
        self.places().lists = Some(lists);
    }

    /// Looks next to `file`, whose contents are `hash`, for a folder of tiles: an opening job's call,
    /// two seconds at most, for the file's path and rights: the names of its folder come later, and
    /// nobody waits for them. `None` when the path did not come, or the job is `stopped`.
    pub fn look(&self, file: &Path, hash: [u8; 32], stopped: impl Fn() -> bool) -> Option<Found> {
        let (looks, clears, lists) = {
            let places = self.places();
            (places.looks(), places.clears(), places.lists.clone())
        };
        beside::look(file, hash, lists, (looks, clears, self.0.limit), stopped)
    }

    /// Takes in what an opening found next to its file, once, before anything asks for a tile of it
    /// and before [`TileStore::keep`].
    pub fn found(&self, hash: [u8; 32], found: Found) {
        self.places().found(hash, found, self.0.limit);
    }

    /// The tile of `key` in the system's folder on a raster of `raster` pixels with its page's notes as
    /// known at its
    /// write, or `None` (a miss: absent, broken or foreign, or its region not the key's on that
    /// raster; such a file is removed). A hit refreshes the file's modified time. A miss while a
    /// Clear is not worked off, which removes nothing: the file may be a new one. What lies next to
    /// the file is for the readers alone. A tile it does not have goes there where the setting
    /// writes there, with the ppi's record of `ceiling`: the one whose record gave the tile's k, 1 where none
    /// did.
    pub fn read(
        &self,
        key: &TileKey,
        raster: (u32, u32),
        ceiling: u8,
    ) -> Option<(Tile, PageNotes)> {
        // The generations before the reading: no tile of old gets past a Clear.
        let writers = (self.routes(&key.hash).beside.into_iter())
            .map(|writer| (writer.generation.load(Ordering::SeqCst), writer));
        let writers: Vec<_> = writers.collect();
        let (tile, bytes) = self.0.shared.read(key, raster)?;
        for (generation, writer) in writers {
            let room = writer.pending.left().messages <= QUEUE / 2;
            if room && !writer.names.has(&key.hash, &tile_name(key)) {
                writer.send(Message::Packed(*key, bytes.clone(), ceiling, generation));
            }
        }
        Some(tile)
    }
}

/// How often a wait for the threads looks whether a place next to a file still answers.
const LOOK_STEP: Duration = Duration::from_millis(50);

impl Shared {
    /// Passes the gate ([`Gate::pass`]): a wait there is no operation in hand.
    fn pass(&self, write: bool) -> bool {
        self.rests();
        let goes = self.gate.pass(write);
        self.goes();
        goes
    }

    /// Waits until `deadline` at most for the queue of a place next to a file, and for its thread's end
    /// where it is to end; whether that is done. A silent place holds nobody.
    fn finished(&self, deadline: Instant) -> bool {
        let speaks = || (self.beside.as_ref()).is_none_or(|beside| beside.voice.speaks());
        let ends = (self.asked.lock())
            .unwrap_or_else(PoisonError::into_inner)
            .ends;
        let mut left = self.pending.left();
        while self.alive.load(Ordering::SeqCst) && (left.messages > 0 || ends) && speaks() {
            let wait = deadline.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                return false;
            }
            let waited = self.pending.done.wait_timeout(left, wait.min(LOOK_STEP));
            left = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
        true
    }

    /// Waits until `deadline` at most for the deletion of the closed documents; whether it is done.
    fn gone(&self, deadline: Instant) -> bool {
        let asked = self.asked.lock();
        if !asked.unwrap_or_else(PoisonError::into_inner).delete || self.shut() {
            return true;
        }
        let mut left = self.pending.left();
        while self.deleting(&left) {
            let wait = deadline.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                return false;
            }
            let waited = self.pending.done.wait_timeout(left, wait);
            left = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
        left.deleted == self.asks.load(Ordering::SeqCst)
    }

    /// [`TileStore::read`] of the system's folder, with the file's bytes.
    fn read(&self, key: &TileKey, raster: (u32, u32)) -> Option<((Tile, PageNotes), Vec<u8>)> {
        if self.mute() {
            return None;
        }
        let path = self.path(key);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.names.forget(&path);
                return None;
            }
            Err(_) => {
                fs::remove_file(&path).ok();
                self.names.forget(&path);
                return None;
            }
        };
        match decode(&bytes, key, raster) {
            Some(tile) => {
                let now = SystemTime::now();
                if let Ok(file) = fs::File::options().write(true).open(&path) {
                    file.set_modified(now).ok();
                }
                self.send(Message::Used(path, now));
                self.reads.fetch_add(1, Ordering::Relaxed);
                Some((tile, bytes))
            }
            None => {
                fs::remove_file(&path).ok();
                self.names.forget(&path);
                None
            }
        }
    }

    /// Sends a message; `false` when it was not queued (a full queue or no thread).
    fn send(&self, message: Message) -> bool {
        self.pending.add();
        match self.sender.try_send(message) {
            Ok(()) => true,
            Err(TrySendError::Full(message)) => {
                if message.writes() {
                    tracing::debug!("the tile store's queue is full: a write dropped");
                    self.dropped.fetch_add(1, Ordering::Relaxed);
                }
                self.pending.finish();
                false
            }
            Err(TrySendError::Disconnected(_)) => {
                self.pending.finish();
                false
            }
        }
    }

    fn path(&self, key: &TileKey) -> PathBuf {
        self.root.join(hex(&key.hash)).join(tile_name(key))
    }
}

impl TileStore {
    /// The cells of `level` held at k 1, from the index in memory: no file is read or
    /// checked; a file removed behind the index is a miss at its read. During a Clear those written
    /// since, or the level drawn ahead would draw again what it has just written.
    pub fn cells_k1(&self, level: &StoredLevel) -> LevelCells {
        let mut cells = self.0.names.cells(level);
        for place in self.beside(&level.hash) {
            cells.extend(place.names().cells(level));
        }
        cells
    }

    /// The greatest ppi of a page held at k 1 in the system's folder, from the index in memory;
    /// none while a Clear is not worked off, for no tile is read then.
    pub fn finest_k1(&self, of: ([u8; 32], u64, usize)) -> Option<u32> {
        (!self.0.mute()).then(|| self.0.names.finest(of)).flatten()
    }

    /// The levels of a page held at k 1 in the system's folder at a ppi above `ppi` and at most `last`, each with
    /// its cells, from the index in memory: no file is read or checked. None while a Clear is not
    /// worked off, as above.
    pub fn levels_k1(
        &self,
        of: ([u8; 32], u64, usize),
        ppi: u32,
        last: u64,
    ) -> Vec<(u32, LevelCells)> {
        if self.0.mute() {
            return Vec::new();
        }
        let mut levels = self.0.names.levels(of);
        levels.retain(|(level, _)| *level > ppi && u64::from(*level) <= last);
        levels.sort_unstable_by_key(|(level, _)| *level);
        levels
    }

    /// The tiles served from disk since the store opened.
    pub fn reads(&self) -> u64 {
        self.0.reads.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The k of a ppi under a smoothing ceiling, from its record beside its tiles.
    /// A k above the ceiling is
    /// no record. None while a Clear is not worked off. Of the system's folder: a job's call.
    pub fn ppi_k(
        &self,
        hash: &[u8; 32],
        options: u64,
        page: usize,
        ppi: u32,
        ceiling: u8,
    ) -> Option<u8> {
        if self.0.mute() {
            return None;
        }
        let path = self
            .0
            .root
            .join(hex(hash))
            .join(k_name(options, page, ppi, ceiling)?);
        k_of(&fs::read(path).ok()?, ceiling)
    }

    /// Queues a write of a tile a full request under `ceiling` rendered, with its page's `notes`
    /// in the same file, and with the ppi's record
    /// of that ceiling when absent; never blocks the caller. A full queue drops it (a `debug`
    /// line).
    pub fn write(&self, tile: Arc<Tile>, notes: Arc<PageNotes>, ceiling: u8) {
        for store in self.stores_of(&tile.key.hash) {
            let generation = store.generation.load(Ordering::SeqCst);
            let (tile, notes) = (Arc::clone(&tile), Arc::clone(&notes));
            store.send(Message::Write(tile, notes, ceiling, generation));
        }
    }

    /// Sets the bound of the files; the thread, woken by an empty message, chooses what goes before
    /// its next one and removes it in slices. It holds
    /// for the system's folder and for each one written next to a file by itself, a silent one too.
    pub fn set_bound(&self, bytes: u64) {
        let places = self.places();
        for store in places.all().chain([&self.0.shared]) {
            store.bound.store(bytes, Ordering::SeqCst);
            store.send(Message::Wake);
        }
    }

    /// The places next to files that are written, or were until now, then the system's store.
    fn stores(&self) -> Vec<Arc<Shared>> {
        let mut stores = self.places().writers();
        stores.push(Arc::clone(&self.0.shared));
        stores
    }

    /// Removes every tile and record file: the thread takes it up before its next message, removes
    /// them in slices, and skips every write sent before this call.
    /// From here on no tile is read until all are gone; what a quit leaves the next
    /// start removes. A place next to a file that is only read forgets its names until the
    /// file is opened anew: Clear is what a person presses when a picture looks wrong.
    pub fn clear(&self) {
        self.places().clear();
        // The system's last ([`Shared::hand_over`]).
        self.0.shared.clear();
    }

    /// Tells which documents are `open`, each with its file by the path [`Found::file`] gave, none for
    /// a host's; where tiles are written; and whether those of the others are deleted: with
    /// `delete`, the thread removes them file by file between its messages and writes no tile of
    /// theirs, and the folder next to a closed file goes. It says what is so, not what happened: a
    /// call that changes nothing does nothing. It waits for no deletion; [`TileStore::finish`] does.
    pub fn keep(&self, open: HashSet<([u8; 32], Option<PathBuf>)>, place: DiskPlace, delete: bool) {
        let mut files: BTreeMap<PathBuf, HashSet<[u8; 32]>> = BTreeMap::new();
        let mut hashes = HashSet::new();
        for (hash, file) in open {
            hashes.insert(hash);
            if let Some(file) = file {
                files.entry(file).or_default().insert(hash);
            }
        }
        let start = |making: Making| self.start_beside(making);
        (self.places()).keep(files, place, (delete, self.0.limit), start);
        let new = Asked {
            open: hashes,
            delete,
            ends: false,
        };
        {
            let mut asked = (self.0.asked.lock()).unwrap_or_else(PoisonError::into_inner);
            if *asked == new {
                return;
            }
            *asked = new;
            self.0.asks.fetch_add(1, Ordering::SeqCst);
        }
        self.0.send(Message::Wake);
    }

    /// Starts the writing place `making`: nothing of it touches the disk on this thread.
    fn start_beside(&self, making: Making) -> Option<Arc<Shared>> {
        let Making {
            file,
            root,
            names,
            voice,
            asked,
            both,
            rights,
        } = making;
        let folder = beside::folder_of(&file);
        let (mut shared, receiver) = Shared::new(root, self.bound(), names);
        shared.asked = Mutex::new(asked);
        shared.asks = AtomicU64::new(2);
        shared.beside = Some(Beside {
            folder: folder.clone(),
            voice,
            system: Arc::clone(&self.0.shared),
            both: AtomicBool::new(both),
            refused: AtomicBool::new(false),
            swept: AtomicBool::new(false),
            over: AtomicBool::new(false),
            age: beside::OTHERS_AGE,
            rights,
        });
        #[cfg(test)]
        if let Some(set) = self.0.set {
            set(&mut shared);
        }
        let shared = Arc::new(shared);
        match shared.start(folder, receiver, None) {
            Ok(_) => Some(shared),
            Err(error) => {
                tracing::warn!(%error, "no tiles next to the file: the thread did not start");
                None
            }
        }
    }

    /// The bytes the files take on the disk, as the threads last counted them: of the system's folder
    /// and of those written next to open files. View does not know the ones next to closed files.
    pub fn used(&self) -> u64 {
        let stores = self.stores();
        let used = stores.iter().map(|store| store.used.load(Ordering::SeqCst));
        used.fold(0, u64::saturating_add)
    }

    /// The bound of the store's files.
    pub fn bound(&self) -> u64 {
        self.0.bound.load(Ordering::SeqCst)
    }

    /// Whether the thread has work in hand (its sweep, a write, files to go for a Clear, a bound, a
    /// closed document or another revision): [`used`] may still change.
    /// Not while another copy of the program has the folder.
    ///
    /// [`used`]: TileStore::used
    pub fn busy(&self) -> bool {
        self.stores().iter().any(|store| {
            if store.shut() {
                return false;
            }
            let left = store.pending.left();
            left.messages > 0 || store.removing(&left)
        })
    }

    /// The messages queued and not yet handled, the one in hand included; a deletion is none.
    /// Of the stores the document `hash` is written to, the most of any: the work ahead of one file does
    /// not wait for the share of another.
    pub fn pending(&self, hash: &[u8; 32]) -> usize {
        let stores = self.stores_of(hash);
        let unhandled = stores.iter().map(|store| store.pending.left().messages);
        unhandled.max().unwrap_or(0)
    }

    /// The `Write` messages a full queue refused since the store opened, the screen's and the
    /// ring's: only those, no other message counts.
    pub fn dropped(&self) -> u64 {
        let stores = self.stores();
        stores
            .iter()
            .map(|store| store.dropped.load(Ordering::Relaxed))
            .sum()
    }

    /// The work at rest's write:
    /// queues each tile under `ceiling`, waiting before each send, reading `stop` every
    /// 2 ms, while more than half the queue is unhandled, so that the screen's writes keep the
    /// other half. The ring writes as smoothing Off does (ceiling 1, no k record); the map at the
    /// window's ceiling, with the ppi's k record. The files are made here, [`BATCH`] tiles at once
    /// on a job's threads, not on the store's one thread, which would make the work ahead wait. A
    /// set `stop` ends the work after the batch in hand at the latest, a writer gone the wait; the
    /// tiles not queued are `unwritten`. The tiles are of one document.
    pub fn write_waiting(
        &self,
        tiles: impl IntoIterator<Item = Arc<Tile>>,
        notes: &Arc<PageNotes>,
        ceiling: u8,
        stop: &Cancel,
    ) -> Queued {
        let mut queued = Queued::default();
        let tiles: Vec<Arc<Tile>> = tiles.into_iter().collect();
        for (n, batch) in tiles.chunks(BATCH).enumerate() {
            // A call that came back after its stop keeps its first batch, as far as there is room.
            let over = n > 0 && crate::canceled(stop);
            let first = batch.first().filter(|_| !over);
            let room = first.is_some_and(|tile| self.wait_until(&tile.key.hash, QUEUE / 2, stop));
            let sent = if room {
                self.write_batch(batch, ceiling, stop, || encode_all(batch, notes))
            } else {
                0
            };
            queued.written += sent;
            queued.unwritten += batch.len() - sent;
        }
        queued
    }

    /// Queues the files `make` gives of `batch`, waiting for room; the number queued. The clear
    /// generation is read before they are made: a Clear meanwhile leaves none of them.
    fn write_batch(
        &self,
        batch: &[Arc<Tile>],
        ceiling: u8,
        stop: &Cancel,
        make: impl FnOnce() -> Vec<Vec<u8>>,
    ) -> usize {
        let Some(hash) = batch.first().map(|tile| tile.key.hash) else {
            return 0;
        };
        let stores = (self.stores_of(&hash).into_iter())
            .map(|store| (store.generation.load(Ordering::SeqCst), store));
        let stores: Vec<_> = stores.collect();
        (batch.iter().zip(make()))
            .filter(|_| self.wait_until(&hash, QUEUE / 2, stop))
            .filter(|(tile, file)| {
                let sent = stores.iter().map(|(generation, store)| {
                    let file = file.clone();
                    store.send(Message::Packed(tile.key, file, ceiling, *generation))
                });
                // To every one, whatever the first says.
                sent.fold(false, |any, sent| any | sent)
            })
            .count()
    }

    /// Waits, reading `stop` every 2 ms, until at most `level` messages are unhandled (the ring's
    /// job: its level at its start, so that the next rest and a pan find its files): `false`
    /// when `stop` or a writer gone ended the wait. Of the document `hash`, as [`TileStore::pending`].
    pub fn wait_until(&self, hash: &[u8; 32], level: usize, stop: &Cancel) -> bool {
        loop {
            if self.pending(hash) <= level {
                return true;
            }
            if crate::canceled(stop) || !self.0.alive.load(Ordering::SeqCst) {
                return false;
            }
            std::thread::sleep(WAIT_STEP);
        }
    }

    /// Waits until every queued message is handled and every file asked to go is gone (tests and
    /// `tile_time`); first for the folder, where another copy of the program has it.
    pub fn settle(&self) {
        // The system's last: a place that cannot be written gives it its tiles.
        for store in self.stores() {
            let speaks = || (store.beside.as_ref()).is_none_or(|beside| beside.voice.speaks());
            let mut left = store.pending.left();
            while (left.messages > 0 || store.removing(&left)) && speaks() {
                let waited = store.pending.done.wait_timeout(left, LOOK_STEP);
                left = waited.unwrap_or_else(PoisonError::into_inner).0;
            }
        }
    }

    /// The application's end: waits for the deletion asked by [`TileStore::keep`]; whether it
    /// is done. Two ends. Until `places` at most for what lies next to files: the queued
    /// writes, or one file seen and closed would leave nothing there, a Clear, and the end of a closed
    /// file's place, for no start removes what is left there. Until `system` at most for the system's
    /// folder, whose rest the next start removes: at once when nothing is asked to go or the thread has
    /// ended, for no bound or other revision. A Clear not worked off leaves its marker there and in the
    /// written places, by a thread of its own begun before any wait; a disk that hangs altogether loses
    /// it, as a crash does.
    pub fn finish(&self, places: Instant, system: Instant) -> bool {
        let marked = self.mark_clears();
        let writers = self.places().writers();
        // Every one, whatever the first says.
        let all = |finished, place: &Arc<Shared>| place.finished(places) && finished;
        let finished = writers.iter().fold(true, all);
        let gone = self.0.gone(system);
        if let Some(marked) = marked {
            let wait = system.saturating_duration_since(Instant::now());
            marked.recv_timeout(wait).ok();
        }
        finished && gone
    }

    /// Starts the helper that leaves the markers of the Clears not worked off, the system's first; it
    /// answers once they are written. `None` where there is no such Clear.
    fn mark_clears(&self) -> Option<Receiver<()>> {
        let mut stores = self.stores();
        stores.reverse();
        // Another copy's folder is not this one's to clear.
        stores.retain(|store| store.clearing() && !store.shut());
        if stores.is_empty() {
            return None;
        }
        let (sender, receiver) = sync_channel(1);
        std::thread::Builder::new()
            .name("tile marker".to_string())
            .spawn(move || {
                for store in stores {
                    store.mark_clear();
                }
                sender.send(()).ok();
            })
            .ok()?;
        Some(receiver)
    }

    /// Whether the file of `key` is on disk (not read: [`TileStore::read`] checks it), next to the file by
    /// the names known alone; `false` while a Clear is not worked off. A worker's call: it asks the
    /// disk, for the names are empty while the start's sweep runs.
    pub fn has(&self, key: &TileKey) -> bool {
        self.beside(&key.hash).iter().any(|place| place.has(key)) || self.has_here(key)
    }

    /// [`TileStore::has`] of the system's folder alone, for what a page waits for.
    pub(crate) fn has_here(&self, key: &TileKey) -> bool {
        !self.0.mute() && self.0.path(key).is_file()
    }

    /// [`TileStore::has_here`] for the interface thread, by the names in memory alone: a file
    /// that went behind them is still told, one the start's sweep has not come to is not. None while a
    /// Clear is not worked off: the names go only when the thread takes it up.
    pub fn known(&self, key: &TileKey) -> bool {
        !self.0.mute() && self.0.names.holds(key)
    }

    /// Whether the tile of `key` in the system's folder is free ([`Tile::free`]), by the first bytes of its file: read
    /// where [`TileStore::read`] reads, but nothing is unpacked, stamped, sent or removed.
    pub(crate) fn free(&self, key: &TileKey) -> bool {
        !self.0.mute() && is_free(&self.0.path(key), key).unwrap_or(false)
    }
}

/// What [`TileStore::write_waiting`] did with its tiles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Queued {
    /// The tiles queued for the writer.
    pub written: usize,
    /// The tiles not queued: the wait stopped, or the writer gone.
    pub unwritten: usize,
}

/// Clears the store's `alive` flag when its thread ends, however it ends, and ends the waits for
/// it.
struct Alive<'a>(&'a Shared);

impl Drop for Alive<'_> {
    fn drop(&mut self) {
        self.0.alive.store(false, Ordering::SeqCst);
        // Under the lock: no wait begins between its look at the flag and this.
        let _left = self.0.pending.left();
        self.0.pending.done.notify_all();
    }
}

/// The name of the folder of [`TILE_FORMAT`] and the engine `rev`.
fn revision(rev: &str) -> String {
    format!("{TILE_FORMAT}-{}", rev.get(..12).unwrap_or(rev))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn tile_name(key: &TileKey) -> String {
    format!(
        "{:016x}-{}-{}-{}-{}-{}.tile",
        key.options, key.page, key.ppi, key.k, key.column, key.row
    )
}

/// The suffixes of the k records: ceiling 4 keeps the name of every store written
/// before ceilings, ceiling 2 has its own.
const K_SUFFIXES: [&str; 2] = [".k", ".k2"];

/// The name of a ppi's k record under a ceiling: `None` for ceiling 1, which has none.
pub(crate) fn k_name(options: u64, page: usize, ppi: u32, ceiling: u8) -> Option<String> {
    let suffix = match ceiling {
        4 => K_SUFFIXES[0],
        2 => K_SUFFIXES[1],
        _ => return None,
    };
    Some(format!("{options:016x}-{page}-{ppi}{suffix}"))
}

/// The k a record's `bytes` tell under `ceiling`; a k above it is no record.
fn k_of(bytes: &[u8], ceiling: u8) -> Option<u8> {
    match bytes {
        [k @ (1 | 2 | 4)] if *k <= ceiling => Some(*k),
        _ => None,
    }
}

/// Makes `folder` and its parents; mode 0700 on Unix: it holds rasters of the user's files.
fn make_folder(folder: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(folder)
}

/// The store's thread ([`work`]), once the folder is this copy's; wherever that ends, a Clear not
/// worked off leaves its marker for the next start. One asked of a store that never had the folder is
/// forgotten: its marker would throw away the other copy's tiles. The `lock` goes last.
fn run(shared: &Shared, folder: &Path, receiver: &Receiver<Message>, lock: Option<Lock>) {
    let mut wake = None;
    if let Some(lock) = lock.as_ref().filter(|_| shared.shut()) {
        if !lock.wait(shared, receiver) {
            return;
        }
        wake = Some(&*lock.wake);
    }
    work(shared, folder, receiver, wake);
    if shared.clearing() && shared.at_hand() {
        mark(&shared.root);
    }
    shared.rests();
}

/// The sweep at opening, then the queue's messages, until the gate is closed. Before each (for a
/// write, after the test gate) it takes up a raised clear generation and the state asked by
/// [`TileStore::keep`] ([`Deletion::look`]), and skips a write of an older generation or of a closed
/// document whose tiles go; after it, it chooses what goes for the bound. Whatever goes,
/// for whoever asked, goes in slices ([`Deletion::slice`]), the gate asked before each: one after
/// another while the queue is empty, one after a message only while at most half the queue is
/// unhandled, so that it never fills up behind them; the work ahead keeps to that half
/// ([`TileStore::write_waiting`]). Behind more messages than that only as much goes as was written,
/// while the disk is over its bound ([`after_message`]). `wake` is called once the sweep is over
/// ([`Own::wake`]).
fn work(
    shared: &Shared,
    folder: &Path,
    receiver: &Receiver<Message>,
    wake: Option<&(dyn Fn() + Send + Sync)>,
) {
    shared.goes();
    let at_hand = shared.at_hand();
    if shared.beside.is_some() && at_hand && fs::symlink_metadata(marker(&shared.root)).is_ok() {
        shared.generation.fetch_add(1, Ordering::SeqCst);
    }
    // The files a Clear is about to remove are not worth an index.
    let ended = || shared.gate.closed() || shared.clearing();
    let swept = at_hand
        .then(|| sweep(&shared.root, shared.beside.as_ref(), ended))
        .flatten();
    let (files, records) = swept.unwrap_or_default();
    let mut index = Index { files, total: 0 };
    index.total = index.files.values().map(|(bytes, _)| *bytes).sum();
    shared.names.fill(index.files.keys().chain(&records));
    if let Some(beside) = &shared.beside {
        beside.swept.store(true, Ordering::SeqCst);
    }
    // Asked between the two long goes of a start over the bound.
    if shared.gate.closed() {
        return;
    }
    let name = shared.root.file_name().and_then(|name| name.to_str());
    let mut deletion = Deletion::at_start(shared, folder, name.unwrap_or_default());
    deletion.look(shared, &mut index);
    deletion.choose(&index, shared.bound.load(Ordering::SeqCst), &shared.gate);
    shared.publish(&index, &deletion);
    shared.pending.finish();
    if let Some(wake) = wake {
        wake();
    }
    loop {
        if deletion.is_empty() && shared.ends(deletion.count) {
            return;
        }
        let message = if deletion.is_empty() {
            shared.rests();
            #[cfg(test)]
            shared.gate.idle();
            receiver.recv().map_err(|_| TryRecvError::Disconnected)
        } else {
            receiver.try_recv()
        };
        let message = match message {
            Ok(message) => Some(message),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => return,
        };
        if let Some(message) = message {
            if !shared.pass(message.writes()) {
                return;
            }
            deletion.look(shared, &mut index);
            let wrote = handle(shared, message, &mut index, &mut deletion);
            let bound = shared.bound.load(Ordering::SeqCst);
            deletion.choose(&index, bound, &shared.gate);
            shared.publish(&index, &deletion);
            shared.pending.finish();
            let ((bytes, files), going) = (index.held(), deletion.going());
            let held = (bytes.saturating_add(going.0), files.saturating_add(going.1));
            // Read before the `match`, which would hold its lock through the arms.
            let unhandled = shared.pending.left().messages;
            match after_message(unhandled, held, wrote, bound) {
                After::Slice => {}
                After::Nothing => continue,
                After::Remove(bytes, files) => {
                    if !shared.pass(true) {
                        return;
                    }
                    deletion.remove(bytes, files, &mut index, shared);
                    shared.publish(&index, &deletion);
                    continue;
                }
            }
        }
        if deletion.is_empty() {
            continue;
        }
        if !shared.pass(true) {
            return;
        }
        // A Clear taken up here comes to the gate with its marker written.
        if deletion.look(shared, &mut index) {
            continue;
        }
        deletion.slice(shared, &mut index);
        deletion.choose(&index, shared.bound.load(Ordering::SeqCst), &shared.gate);
        shared.publish(&index, &deletion);
    }
}

/// Handles one message of the queue ([`work`]); the bytes and the files it wrote.
fn handle(
    shared: &Shared,
    message: Message,
    index: &mut Index,
    deletion: &mut Deletion,
) -> (u64, u64) {
    deletion.keep = None;
    let wanted =
        |key: &TileKey, sent: u64| sent >= deletion.generation && !deletion.skips(&key.hash);
    let write = match message {
        Message::Write(tile, notes, ceiling, sent) if wanted(&tile.key, sent) => {
            Some((tile.key, encode(&tile, &notes), ceiling))
        }
        Message::Packed(key, file, ceiling, sent) if wanted(&key, sent) => {
            Some((key, file, ceiling))
        }
        Message::Write(..) | Message::Packed(..) | Message::Wake => None,
        Message::Used(path, when) => {
            if let Some(entry) = index.files.get_mut(&path) {
                entry.1 = when;
            }
            None
        }
    };
    let Some((key, file, ceiling)) = write else {
        return (0, 0);
    };
    if shared.refused() {
        shared.hand_over(key, file, ceiling, deletion.generation);
        return (0, 0);
    }
    shared.goes();
    if shared.beside.is_some() && !beside::wants(shared, &key, ceiling) {
        let path = shared.path(&key);
        if let Some(entry) = index.files.get_mut(&path) {
            entry.1 = SystemTime::now();
            // Its record may have gone without it.
            let record = k_name(key.options, key.page, key.ppi, ceiling);
            if record.is_some_and(|record| !shared.names.has(&key.hash, &record))
                && let Err(error) = tile_folder(shared, &key).map(|(folder, rights)| {
                    note_record(
                        shared,
                        &key,
                        ceiling,
                        deletion.noted.as_mut(),
                        (&folder, rights),
                    );
                })
            {
                shared.refuse(&error);
            }
        }
        return (0, 0);
    }
    let noted = deletion.noted.as_mut();
    let (path, bytes) = match store(shared, &key, &file, ceiling, noted) {
        Ok(Some(stored)) => stored,
        Ok(None) => return (0, 0),
        Err(error) => {
            shared.refuse(&error);
            shared.hand_over(key, file, ceiling, deletion.generation);
            return (0, 0);
        }
    };
    deletion.written(&path);
    index.take(&path);
    index.files.insert(path.clone(), (bytes, SystemTime::now()));
    index.total = index.total.saturating_add(bytes);
    shared.names.put(&path);
    deletion.keep = Some(path);
    (bytes, 1)
}

/// The bytes a file of `length` takes on the disk, by whole blocks: the writer's count and the
/// sweep's, so that the bound stands where it was after a restart.
fn whole_blocks(length: u64) -> u64 {
    length.div_ceil(BLOCK).saturating_mul(BLOCK)
}

/// The most files of a store of `bound` bytes.
fn most_files(bound: u64) -> u64 {
    (bound / BOUND_PER_FILE).min(MOST_FILES)
}

/// The tile files the thread knows, with their bytes on the disk and last use, and the running
/// total of the bytes.
#[derive(Default)]
struct Index {
    files: HashMap<PathBuf, (u64, SystemTime)>,
    total: u64,
}

impl Index {
    /// The bytes and the number of the files.
    fn held(&self) -> (u64, u64) {
        let files = u64::try_from(self.files.len()).unwrap_or(u64::MAX);
        (self.total, files)
    }

    /// Takes the file `path` out; its bytes.
    fn take(&mut self, path: &Path) -> Option<u64> {
        let (bytes, _) = self.files.remove(path)?;
        self.total = self.total.saturating_sub(bytes);
        Some(bytes)
    }

    /// Takes in the files of `other`, none of which is here.
    fn join(&mut self, mut other: Index) {
        if other.files.len() > self.files.len() {
            std::mem::swap(self, &mut other);
        }
        self.files.extend(other.files);
        self.total = self.total.saturating_add(other.total);
    }
}

/// The document of the file `path` by its folder's name, and its own.
fn document_of(path: &Path) -> Option<([u8; 32], &str)> {
    let hash = hash_of(path.parent()?.file_name()?.to_str()?)?;
    Some((hash, path.file_name()?.to_str()?))
}

/// The level, the k and the cell of the tile file `name` of the document `hash` ([`tile_name`]);
/// `None` for a k no tile has or a name not of a tile.
fn cell_of(hash: [u8; 32], name: &str) -> Option<(StoredLevel, u8, (u32, u32))> {
    let mut parts = name.strip_suffix(".tile")?.split('-');
    let options = u64::from_str_radix(parts.next()?, 16).ok()?;
    let page = parts.next()?.parse().ok()?;
    let ppi = parts.next()?.parse().ok()?;
    let k: u8 = parts.next()?.parse().ok()?;
    let column = parts.next()?.parse().ok()?;
    let row = parts.next()?.parse().ok()?;
    if !matches!(k, 1 | 2 | 4) || parts.next().is_some() {
        return None;
    }
    let level = StoredLevel {
        hash,
        options,
        page,
        ppi,
    };
    Some((level, k, (column, row)))
}

/// The index of the cells held at k 1 among the `names` of the document `hash`.
fn cells_of(hash: [u8; 32], names: &HashSet<String>) -> Cells {
    let mut cells = Cells::new();
    for (level, k, cell) in names.iter().filter_map(|name| cell_of(hash, name)) {
        if k == 1 {
            cells.entry(level).or_default().insert(cell);
        }
    }
    cells
}

/// The tiles of a store with their bytes and times, and its records.
type Swept = (HashMap<PathBuf, (u64, SystemTime)>, Vec<PathBuf>);

/// At opening: removes stale `.tmp` files, the k records with no tile left and emptied document
/// folders, and indexes the tiles; `None` once `ended`, asked before each file, so that the last
/// handle's drop does not wait for many and a Clear is not held up. The folders of other formats
/// and engine revs go after it ([`Deletion::at_start`]). Next to a file only documents' folders and
/// plain files of our names are looked at: the others may be a person's.
fn sweep(root: &Path, beside: Option<&Beside>, ended: impl Fn() -> bool) -> Option<Swept> {
    let (mut index, mut records) = (HashMap::new(), Vec::new());
    let now = SystemTime::now();
    let careful = beside.is_some();
    let goes = || {
        if let Some(beside) = beside {
            beside.voice.goes();
        }
    };
    for document in fs::read_dir(root).into_iter().flatten().flatten() {
        let name = document.file_name();
        if careful && !(name.to_str().and_then(hash_of).is_some() && is_folder(&document.path())) {
            continue;
        }
        let mut ppis = Ppis::default();
        for file in fs::read_dir(document.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            if ended() {
                return None;
            }
            goes();
            if careful && !is_ours(&file) {
                continue;
            }
            ppis.take(&file);
            let path = file.path();
            let Ok(meta) = file.metadata() else { continue };
            let modified = meta.modified().unwrap_or(now);
            match path.extension().and_then(|e| e.to_str()) {
                Some("tile") => {
                    index.insert(path, (whole_blocks(meta.len()), modified));
                }
                Some("tmp") if now.duration_since(modified).unwrap_or_default() > STALE => {
                    fs::remove_file(&path).ok();
                }
                _ => {}
            }
        }
        let (kept, without) = ppis.records();
        for record in without {
            if ended() {
                return None;
            }
            goes();
            fs::remove_file(record).ok();
        }
        records.extend(kept);
        fs::remove_dir(document.path()).ok();
    }
    Some((index, records))
}

/// A file chosen to go for the bound ([`victims`]), with its bytes and the time of use it was chosen
/// by: an entry of another time was written or read since.
struct Victim {
    path: PathBuf,
    bytes: u64,
    used: SystemTime,
}

impl std::ops::Deref for Victim {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.path
    }
}

/// The least recently used files whose removal brings the index within `bound` bytes and within
/// its [`most_files`], sparing `keep`, and as many more as fit in [`AHEAD`] of a bound
/// that was passed: the candidates of one pass become a heap in linear time and only the victims
/// are taken from it, the oldest first, never a sort of every candidate or a rescan per victim.
/// None once the store has `ended`, asked every [`LOOK`] files.
fn victims(
    index: &Index,
    bound: u64,
    keep: Option<&Path>,
    ended: impl Fn() -> bool,
) -> Vec<Victim> {
    // Of the bytes and of the files: how many go, and with the part ahead.
    let of = |held: u64, bound: u64| {
        let over = held.saturating_sub(bound);
        let ahead = if over > 0 { bound / AHEAD } else { 0 };
        (over, over.saturating_add(ahead))
    };
    let (total, held) = index.held();
    let (bytes_over, bytes_most) = of(total, bound);
    let (files_over, files_most) = of(held, most_files(bound));
    if bytes_over == 0 && files_over == 0 {
        return Vec::new();
    }
    let candidates: Vec<Reverse<(SystemTime, u64, &PathBuf)>> = (index.files.iter())
        .filter(|(path, _)| Some(path.as_path()) != keep)
        .map(|(path, (bytes, used))| Reverse((*used, *bytes, path)))
        .collect();
    let mut heap = BinaryHeap::from(candidates);
    let (mut freed, mut gone) = (0u64, 0u64);
    let mut chosen = Vec::new();
    while let Some(Reverse((used, bytes, path))) = heap.pop() {
        let (freed_after, gone_after) = (freed.saturating_add(bytes), gone + 1);
        let within = freed >= bytes_over && gone >= files_over;
        if within && freed_after > bytes_most && gone_after > files_most {
            break;
        }
        (freed, gone) = (freed_after, gone_after);
        // A long list takes longer than a quit may wait.
        if chosen.len().is_multiple_of(LOOK) && ended() {
            return Vec::new();
        }
        chosen.push(Victim {
            path: path.clone(),
            bytes,
            used,
        });
    }
    chosen
}

/// Writes a tile to a `.tmp` file, then renames it, with the ppi's k record under `ceiling`
/// when absent (none under ceiling 1); its path and its bytes on the disk, none where the rename
/// failed: Windows refuses it while another program reads that very tile. An error where the folder
/// cannot be made or the temporary not written. While `noted` takes the records of new tiles, the one
/// that is there may be an old one about to go: the first write of a ppi makes it anew
/// ([`Deletion::noted`]).
fn store(
    shared: &Shared,
    key: &TileKey,
    file: &[u8],
    ceiling: u8,
    noted: Option<&mut HashSet<PathBuf>>,
) -> io::Result<Option<(PathBuf, u64)>> {
    let (folder, rights) = tile_folder(shared, key)?;
    note_record(shared, key, ceiling, noted, (&folder, rights.clone()));
    let path = folder.join(tile_name(key));
    let length = u64::try_from(file.len()).unwrap_or(u64::MAX);
    let replaced = replace(rights.as_ref(), &path, file)?;
    Ok(replaced.then(|| (path, whole_blocks(length))))
}

/// The folder of the tile of `key`, made where it is not there, and next to a file the rights of what is
/// written into it.
fn tile_folder(shared: &Shared, key: &TileKey) -> io::Result<(PathBuf, Option<Rights>)> {
    let folder = shared.root.join(hex(&key.hash));
    // One reading for all: the document's own, whatever was opened from its path since.
    let rights = (shared.beside.as_ref()).map(|beside| beside.rights(&key.hash));
    match shared.beside.as_ref().zip(rights.as_ref()) {
        Some(beside) => make_folders(shared, beside, &folder)?,
        None => make_folder(&folder)?,
    }
    Ok((folder, rights))
}

/// Writes the k record of the tile of `key` under `ceiling` into `folder`, as [`store`] says.
fn note_record(
    shared: &Shared,
    key: &TileKey,
    ceiling: u8,
    noted: Option<&mut HashSet<PathBuf>>,
    (folder, rights): (&Path, Option<Rights>),
) {
    if let Some(record) = k_name(key.options, key.page, key.ppi, ceiling) {
        let k_path = folder.join(&record);
        let old = noted.as_ref().is_some_and(|noted| !noted.contains(&k_path));
        if (old || !k_path.exists())
            && replace(rights.as_ref(), &k_path, &[key.k]).is_ok_and(|done| done)
        {
            shared.names.put(&k_path);
            shared.names.note_k(&key.hash, &record, key.k);
            if let Some(noted) = noted {
                noted.insert(k_path);
            }
        }
    }
}

/// Writes `bytes` to a new `<name>.<number>.tmp` beside `path`, then renames it over that; whether the
/// rename went. The number is drawn at random and nothing of that name may be there: two computers
/// may have one process id, and a name that can be guessed may be a stranger's link. Next to a file
/// it has the `rights` of the PDF before the first byte ([`Rights::create`]).
fn replace(rights: Option<&Rights>, path: &Path, bytes: &[u8]) -> io::Result<bool> {
    let number = RandomState::new().hash_one(path);
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{number}.tmp"));
    let tmp = path.with_file_name(name);
    let mut file = match rights {
        Some(rights) => rights.create(&tmp)?,
        None => fs::File::create_new(&tmp)?,
    };
    let written = file.write_all(bytes);
    drop(file);
    let renamed = written.map(|()| fs::rename(&tmp, path).is_ok());
    if !renamed.as_ref().is_ok_and(|renamed| *renamed) {
        fs::remove_file(&tmp).ok();
    }
    renamed
}

/// The files of `tiles`, in their order, made over a job's grant.
fn encode_all(tiles: &[Arc<Tile>], notes: &PageNotes) -> Vec<Vec<u8>> {
    let budget = Budget::process();
    let grant = beside_last_grant(|| budget.job(tiles.len().min(budget.threads())));
    let per = tiles.len().div_ceil(grant.threads().max(1)).max(1);
    std::thread::scope(|scope| {
        let parts: Vec<_> = (tiles.chunks(per))
            .map(|tiles| {
                scope.spawn(move || -> Vec<_> {
                    tiles.iter().map(|tile| encode(tile, notes)).collect()
                })
            })
            .collect();
        let ended = parts.into_iter().map(|part| part.join());
        ended
            .flat_map(|part| part.unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
            .collect()
    })
}



fn encode(tile: &Tile, notes: &PageNotes) -> Vec<u8> {
    let key = &tile.key;
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&TILE_FORMAT.to_le_bytes());
    out.extend_from_slice(&key.hash);
    out.extend_from_slice(&key.options.to_le_bytes());
    out.extend_from_slice(&u64::try_from(key.page).unwrap_or(u64::MAX).to_le_bytes());
    out.extend_from_slice(&key.ppi.to_le_bytes());
    out.push(key.k);
    for value in [
        key.column,
        key.row,
        tile.region.x,
        tile.region.y,
        tile.region.width,
        tile.region.height,
    ] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.push(u8::from(tile.free));
    let count = u32::try_from(tile.plates.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&count.to_le_bytes());
    for plate in &tile.plates {
        let name = plate.name.as_bytes();
        out.extend_from_slice(&u32::try_from(name.len()).unwrap_or(u32::MAX).to_le_bytes());
        out.extend_from_slice(name);
        match plate.equivalent {
            Some(equivalent) => {
                out.push(1);
                for value in equivalent {
                    out.extend_from_slice(&value.to_le_bytes());
                }
            }
            None => out.extend_from_slice(&[0; 9]),
        }
        out.push(u8::from(plate.own().is_some()));
        if let Some(own) = plate.own() {
            encode_own(&mut out, own);
        }
    }
    let count = u32::try_from(notes.notes().len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&count.to_le_bytes());
    for note in notes.notes() {
        for text in [note.code(), note.text()] {
            out.extend_from_slice(&u32::try_from(text.len()).unwrap_or(u32::MAX).to_le_bytes());
            out.extend_from_slice(text.as_bytes());
        }
        let (flag, [number, generation]) = match note.object() {
            Some(object) => (1, object),
            None => (0, [0, 0]),
        };
        out.push(flag);
        out.extend_from_slice(&number.to_le_bytes());
        out.extend_from_slice(&generation.to_le_bytes());
        let layer = note.layer().unwrap_or_default();
        out.extend_from_slice(&u32::try_from(layer.len()).unwrap_or(u32::MAX).to_le_bytes());
        out.extend_from_slice(layer.as_bytes());
    }
    encode_records(&mut out, notes.omissions(), notes.more());
    encode_records(&mut out, notes.repairs(), notes.more_repairs());
    // Without a note nothing leads to them.
    if !notes.notes().is_empty() {
        encode_records(&mut out, notes.noted(), notes.more_noted());
    }
    let count = u32::try_from(notes.profiles().len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&count.to_le_bytes());
    for profile in notes.profiles() {
        out.extend_from_slice(&profile.sha256);
        out.push(u8::from(profile.replaced));
        out.push(u8::from(profile.description.is_some()));
        let text = profile.description.as_deref().unwrap_or_default();
        out.extend_from_slice(&u32::try_from(text.len()).unwrap_or(u32::MAX).to_le_bytes());
        out.extend_from_slice(text.as_bytes());
    }
    out.push(u8::from(tile.lines.is_some()));
    if let Some(lines) = &tile.lines {
        out.extend_from_slice(&lines.ground);
    }
    out.push(u8::from(tile.ring.is_some()));
    for plate in &tile.plates {
        encode_samples(&mut out, &plate.samples);
    }
    if let Some(lines) = &tile.lines {
        encode_samples(&mut out, &lines.share);
    }
    for samples in tile.ring.iter().flat_map(|ring| &ring.samples) {
        encode_samples(&mut out, samples);
    }
    let crc = crc32fast::hash(&out);
    out.extend_from_slice(&crc.to_le_bytes());
    out
}

/// One byte for each pixel as an LZ4 block of its own, its length before it: the reader decodes a
/// plate straight into its samples.
fn encode_samples(out: &mut Vec<u8>, samples: &[u8]) {
    let block = lz4_flex::block::compress(samples);
    out.extend_from_slice(&u32::try_from(block.len()).unwrap_or(u32::MAX).to_le_bytes());
    out.extend_from_slice(&block);
}

/// The `pixels` samples of the block at `at`; `None` for one that gives fewer or more. The file's
/// length of the block only takes its slice, `pixels` alone sizes the output.
fn decode_samples(at: &mut Cursor, pixels: usize) -> Option<Vec<u8>> {
    let length = at.u32()? as usize;
    let block = at.take(length)?;
    let mut samples = vec![0; pixels];
    let given = lz4_flex::block::decompress_into(block, &mut samples).ok()?;
    (given == pixels).then_some(samples)
}

/// The bytes of a table of 256 tones of three words.
const OWN_BYTES: usize = 256 * 3 * 2;

/// The table of an ink's own color, as a block of [`encode_samples`]: for each channel the
/// difference of each tone from the one before it, wrapping, the small ones of either sign made
/// small numbers (zigzag), the low bytes of all, then the high ones. LZ4 makes the words as they
/// stand no shorter.
fn encode_own(out: &mut Vec<u8>, own: &OwnColor) {
    let mut words = Vec::with_capacity(OWN_BYTES / 2);
    for channel in 0..3 {
        let mut before = 0;
        for tone in own.tints().iter().filter_map(|tone| tone.get(channel)) {
            let by = tone.wrapping_sub(before).cast_signed();
            words.push(((by << 1) ^ (by >> 15)).cast_unsigned());
            before = *tone;
        }
    }
    let bytes: Vec<[u8; 2]> = words.into_iter().map(u16::to_le_bytes).collect();
    let low = bytes.iter().map(|[low, _]| *low);
    let high = bytes.iter().map(|[_, high]| *high);
    encode_samples(out, &low.chain(high).collect::<Vec<u8>>());
}

/// The color of [`encode_own`]; `None` for a block of another length than a table's.
fn decode_own(at: &mut Cursor) -> Option<OwnColor> {
    let bytes = decode_samples(at, OWN_BYTES)?;
    let (low, high) = bytes.split_at(OWN_BYTES / 2);
    let mut words = low.iter().zip(high).map(|(low, high)| {
        let word = u16::from_le_bytes([*low, *high]);
        (word >> 1) ^ (word & 1).wrapping_neg()
    });
    let mut tints = [[0; 3]; 256];
    for channel in 0..3 {
        let mut tone = 0u16;
        for to in tints.iter_mut().filter_map(|to| to.get_mut(channel)) {
            tone = tone.wrapping_add(words.next()?);
            *to = tone;
        }
    }
    Some(OwnColor::of_tints(tints))
}

/// The bit of a record's flag: it has bounds.
const BOUNDS: u8 = 1;
/// The bit of a record's flag: it has an object.
const OBJECT: u8 = 2;
/// The bit of an omission's flag: it is left out wholly.
const WHOLE: u8 = 4;
/// The bits of a record's flag: the stream and the offset of its painting operator are known.
const STREAM: u8 = 8;
const OFFSET: u8 = 16;
/// The bits of a repair's flag: the stream and the offset of its cause are known.
const CAUSE_STREAM: u8 = 32;
const CAUSE_OFFSET: u8 = 64;
/// The index of a clause a record lacks.
const NO_CLAUSE: u32 = u32::MAX;

/// The bits the flag of a record `T` may have.
const fn bits<T: Record>() -> u8 {
    let own = if T::CAUSED {
        CAUSE_STREAM | CAUSE_OFFSET
    } else {
        WHOLE
    };
    BOUNDS | OBJECT | STREAM | OFFSET | own
}

/// One of the page's three sets, its records and `more`: their two counts, and
/// where either is not zero a table of the distinct strings (a count, then a length and the UTF-8
/// bytes of each), then per record the indices into the table of its kind's name, its reason id,
/// its clause ([`NO_CLAUSE`] for none), its code and its text, a flag ([`bits`]), and what the flag
/// says it has, in this order: the bounds as the bits of their four `f64`, the object as two
/// numbers, the stream as two numbers and the offset of its operator, then the same of its cause;
/// then per reason of `more` the index of its id and its count. A set with nothing costs the two
/// counts; the bounds' bits make a record read from disk equal the engine's next one.
fn encode_records<T: Record>(out: &mut Vec<u8>, records: &[T], more: &[(String, u64)]) {
    for count in [records.len(), more.len()] {
        out.extend_from_slice(&u32::try_from(count).unwrap_or(u32::MAX).to_le_bytes());
    }
    if records.is_empty() && more.is_empty() {
        return;
    }
    let mut table: Vec<&str> = Vec::new();
    let mut indices: HashMap<&str, u32> = HashMap::new();
    let mut index = |text| {
        *indices.entry(text).or_insert_with(|| {
            table.push(text);
            u32::try_from(table.len() - 1).unwrap_or(u32::MAX)
        })
    };
    let rows: Vec<[u32; 5]> = (records.iter())
        .map(|record| {
            let told = record.told();
            [
                index(told.kind.name()),
                index(&told.reason),
                told.clause.as_deref().map_or(NO_CLAUSE, &mut index),
                index(&told.code),
                index(&told.text),
            ]
        })
        .collect();
    let reasons: Vec<u32> = more.iter().map(|(reason, _)| index(reason)).collect();
    out.extend_from_slice(&u32::try_from(table.len()).unwrap_or(u32::MAX).to_le_bytes());
    for text in &table {
        out.extend_from_slice(&u32::try_from(text.len()).unwrap_or(u32::MAX).to_le_bytes());
        out.extend_from_slice(text.as_bytes());
    }
    for (record, row) in records.iter().zip(rows) {
        for value in row {
            out.extend_from_slice(&value.to_le_bytes());
        }
        let told = record.told();
        let places = [
            (told.place, STREAM, OFFSET),
            (record.cause(), CAUSE_STREAM, CAUSE_OFFSET),
        ];
        let mut flag = told.bounds.map_or(0, |_| BOUNDS)
            | told.object.map_or(0, |_| OBJECT)
            | if record.whole() { WHOLE } else { 0 };
        for ((stream, offset), with_stream, with_offset) in places {
            flag |= stream.map_or(0, |_| with_stream) | offset.map_or(0, |_| with_offset);
        }
        out.push(flag);
        for value in told.bounds.into_iter().flatten() {
            out.extend_from_slice(&value.to_bits().to_le_bytes());
        }
        for value in told.object.into_iter().flatten() {
            out.extend_from_slice(&value.to_le_bytes());
        }
        for ((stream, offset), _, _) in places {
            for value in stream.into_iter().flatten() {
                out.extend_from_slice(&value.to_le_bytes());
            }
            if let Some(value) = offset {
                out.extend_from_slice(&value.to_le_bytes());
            }
        }
    }
    for ((_, count), reason) in more.iter().zip(reasons) {
        out.extend_from_slice(&reason.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
    }
}

/// A set's records and its counts by reason id past them.
type Set<T> = (Vec<T>, Vec<(String, u64)>);

/// A set as [`encode_records`] writes it; `None` for a short read, a string that is not UTF-8, an
/// index past the table, or a flag with a bit the record has not.
fn decode_records<T: Record>(at: &mut Cursor) -> Option<Set<T>> {
    let (count, more) = (at.u32()?, at.u32()?);
    if count == 0 && more == 0 {
        return Some((Vec::new(), Vec::new()));
    }
    let mut table: Vec<Arc<str>> = Vec::new();
    for _ in 0..at.u32()? {
        let length = at.u32()? as usize;
        table.push(std::str::from_utf8(at.take(length)?).ok()?.into());
    }
    let string = |at: &mut Cursor| table.get(at.u32()? as usize).cloned();
    let mut records = Vec::new();
    for _ in 0..count {
        let kind = Kind::of_name(&string(at)?);
        let reason = string(at)?;
        let clause = match at.u32()? {
            NO_CLAUSE => None,
            index => Some(table.get(index as usize)?.clone()),
        };
        let (code, text) = (string(at)?, string(at)?);
        let flag = at.array::<1>()?[0];
        if flag & !bits::<T>() != 0 {
            return None;
        }
        let has = |bit: u8| flag & bit != 0;
        let mut bounds = None;
        if has(BOUNDS) {
            let mut sides = [0.0; 4];
            for side in &mut sides {
                *side = f64::from_bits(at.u64()?);
            }
            bounds = Some(sides);
        }
        let pair = |at: &mut Cursor, bit| match has(bit) {
            true => Some(Some([at.u32()?, at.u32()?])),
            false => Some(None),
        };
        let object = pair(at, OBJECT)?;
        let place = |at: &mut Cursor, stream, offset| {
            let stream = pair(at, stream)?;
            let offset = match has(offset) {
                true => Some(at.u64()?),
                false => None,
            };
            Some((stream, offset))
        };
        let told = Told {
            kind,
            reason,
            clause,
            code,
            text,
            bounds,
            object,
            place: place(at, STREAM, OFFSET)?,
        };
        let cause = place(at, CAUSE_STREAM, CAUSE_OFFSET)?;
        records.push(T::of(told, has(WHOLE), cause));
    }
    let mut counts = Vec::new();
    for _ in 0..more {
        counts.push((string(at)?.to_string(), at.u64()?));
    }
    Some((records, counts))
}

/// A reader of the file's fields; any short read is `None`.
struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(head)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.array().map(u64::from_le_bytes)
    }
}

/// How long the head of a tile's file is ([`head`]).
const HEAD: usize = 90;

/// The head of a tile's file, when it is of this format and of `key`: the tile's region, and whether
/// it is free ([`Tile::free`]).
fn head(at: &mut Cursor, key: &TileKey) -> Option<(Region, bool)> {
    if at.take(8)? != MAGIC || at.u32()? != TILE_FORMAT {
        return None;
    }
    let read = TileKey {
        hash: at.array()?,
        options: u64::from_le_bytes(at.array()?),
        page: usize::try_from(u64::from_le_bytes(at.array()?)).ok()?,
        ppi: at.u32()?,
        k: at.array::<1>()?[0],
        column: at.u32()?,
        row: at.u32()?,
    };
    if read != *key {
        return None;
    }
    let region = Region {
        x: at.u32()?,
        y: at.u32()?,
        width: at.u32()?,
        height: at.u32()?,
    };
    match at.array::<1>()?[0] {
        0 => Some((region, false)),
        1 => Some((region, true)),
        _ => None,
    }
}

/// Whether the tile of the file `path` is free, by the head alone; `None` where it is no file of
/// `key`.
fn is_free(path: &Path, key: &TileKey) -> Option<bool> {
    let bytes = read_first(path, HEAD)?;
    head(&mut Cursor(&bytes), key).map(|(_, free)| free)
}

/// The tile of a file when it is whole, of this format, of `key` and of its region on a raster of
/// `raster` pixels (a crafted region would overflow the composites' sums).
fn decode(bytes: &[u8], key: &TileKey, raster: (u32, u32)) -> Option<(Tile, PageNotes)> {
    let (body, crc) = bytes.split_last_chunk::<4>()?;
    if crc32fast::hash(body) != u32::from_le_bytes(*crc) {
        return None;
    }
    let mut at = Cursor(body);
    let (region, free) = head(&mut at, key)?;
    if region != tile_region(key.column, key.row, raster) {
        return None;
    }
    let pixels = (region.width * region.height) as usize;
    let count = at.u32()? as usize;
    if count > MAX_PLANES {
        return None;
    }
    let mut heads = Vec::with_capacity(count);
    for _ in 0..count {
        let length = at.u32()? as usize;
        let name = String::from_utf8(at.take(length)?.to_vec()).ok()?;
        let flag = at.array::<1>()?[0];
        let words: [u8; 8] = at.array()?;
        let equivalent = match flag {
            0 => None,
            1 => {
                let pairs = words.as_chunks::<2>().0;
                Some(std::array::from_fn(|index| {
                    pairs.get(index).map_or(0, |pair| u16::from_le_bytes(*pair))
                }))
            }
            _ => return None,
        };
        let own = match at.array::<1>()?[0] {
            0 => None,
            1 => Some(decode_own(&mut at)?),
            _ => return None,
        };
        heads.push((name, equivalent, own));
    }
    let mut notes = Vec::new();
    for _ in 0..at.u32()? {
        let mut text = || {
            let length = at.u32()? as usize;
            String::from_utf8(at.take(length)?.to_vec()).ok()
        };
        let (code, text) = (text()?, text()?);
        let flag = at.array::<1>()?[0];
        let object = [at.u32()?, at.u32()?];
        let object = match flag {
            0 => None,
            1 => Some(object),
            _ => return None,
        };
        let length = at.u32()? as usize;
        let layer = String::from_utf8(at.take(length)?.to_vec()).ok()?;
        notes.push(PageNote::new(code, text, object).with_layer(layer));
    }
    let (omissions, more) = decode_records(&mut at)?;
    let (repairs, more_repairs) = decode_records(&mut at)?;
    let (noted, more_noted) = match notes.is_empty() {
        true => (Vec::new(), Vec::new()),
        false => decode_records(&mut at)?,
    };
    let mut profiles = Vec::new();
    for _ in 0..at.u32()? {
        let sha256 = at.array()?;
        let [replaced, described] = at.array()?;
        if replaced > 1 || described > 1 {
            return None;
        }
        let length = at.u32()? as usize;
        let text = String::from_utf8(at.take(length)?.to_vec()).ok()?;
        profiles.push(CmykProfile {
            sha256,
            description: (described == 1).then_some(text),
            replaced: replaced == 1,
        });
    }
    let notes = PageNotes::new(notes)
        .with_omissions(omissions, more)
        .with_repairs(repairs, more_repairs)
        .with_noted(noted, more_noted)
        .with_profiles(profiles);
    let ground = match at.array::<1>()?[0] {
        0 => None,
        1 => Some(at.take(count)?.to_vec()),
        _ => return None,
    };
    let ringed = match at.array::<1>()?[0] {
        0 => false,
        1 => true,
        _ => return None,
    };
    let plates = heads
        .into_iter()
        .map(|(name, equivalent, own)| {
            let mut plate = Plate::new(name, equivalent, decode_samples(&mut at, pixels)?);
            plate.set_own(own);
            Some(plate)
        })
        .collect::<Option<Vec<_>>>()?;
    let lines = match ground {
        Some(ground) => Some(Lines {
            share: decode_samples(&mut at, pixels)?,
            ground,
        }),
        None => None,
    };
    let ring = if ringed {
        let block = |pixels| decode_samples(&mut at, pixels).map(Samples::from);
        Some(Ring::read(region, raster, count, block)?)
    } else {
        None
    };
    if !at.0.is_empty() {
        return None;
    }
    let tile = Tile {
        key: *key,
        region,
        plates,
        lines,
        ring,
        free,
    };
    Some((tile, notes))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::tiles::tests::{Counting, document, need, noise};
    use crate::tiles::{PlatesRequest, TileCache, fetch, quick_first};
    use crate::{Render, TILE_SIDE};
    use ifpdf_view_document::Document;

    const ONE_FILE: u64 = (TILE_SIDE * TILE_SIDE) as u64 + 200;

    pub(crate) fn folder(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("ifpdf-view-tiles-{name}-{}", std::process::id()));
        fs::remove_dir_all(&path).ok();
        path
    }

    fn files(store: &TileStore) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = fs::read_dir(&store.0.root)
            .into_iter()
            .flatten()
            .flatten()
            .flat_map(|document| {
                fs::read_dir(document.path())
                    .into_iter()
                    .flatten()
                    .flatten()
            })
            .map(|file| file.path())
            .filter(|path| path.extension().is_some_and(|e| e == "tile"))
            .collect();
        out.sort();
        out
    }





    #[test]
    fn the_store_serves_and_repairs() {
        let folder = folder("serve");
        let render = Counting::new(2);
        let one = document(1);
        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        let first = fetch(
            &TileCache::new(1 << 30, Some(store.clone())),
            &render,
            &one,
            &need(0, 0, 3, 2),
        )
        .unwrap();
        store.settle();
        assert_eq!(files(&store).len(), 6);

        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        let second = fetch(
            &TileCache::new(1 << 30, Some(store.clone())),
            &render,
            &one,
            &need(0, 0, 3, 2),
        )
        .unwrap();
        assert_eq!(render.calls(), 1, "the second launch reads the disk");
        let mut a: Vec<Tile> = first.iter().map(|t| (**t).clone()).collect();
        let mut b: Vec<Tile> = second.iter().map(|t| (**t).clone()).collect();
        a.sort_by_key(|t| (t.key.row, t.key.column));
        b.sort_by_key(|t| (t.key.row, t.key.column));
        assert_eq!(a, b);
        store.settle();

        let paths = files(&store);
        let bytes = fs::read(&paths[0]).unwrap();
        fs::write(&paths[0], &bytes[..bytes.len() / 2]).unwrap();
        let mut flipped = fs::read(&paths[1]).unwrap();
        let middle = flipped.len() / 2;
        flipped[middle] ^= 0x40;
        fs::write(&paths[1], flipped).unwrap();
        fs::copy(&paths[3], &paths[2]).unwrap();
        fs::write(&paths[4], b"").unwrap();
        fs::write(paths[5].with_file_name("stray.tile"), [7u8; 333]).unwrap();
        let craft = |path: &Path, region: fn(Region) -> Region| {
            let mut tile = a
                .iter()
                .find(|tile| store.0.path(&tile.key) == path)
                .unwrap()
                .clone();
            tile.region = region(tile.region);
            let pixels = (tile.region.width * tile.region.height) as usize;
            for plate in &mut tile.plates {
                plate.samples = vec![7; pixels].into();
            }
            fs::write(path, encode(&tile, &PageNotes::default())).unwrap();
        };
        craft(&paths[3], |region| Region {
            x: u32::MAX - 100,
            ..region
        });
        craft(&paths[5], |region| Region {
            width: TILE_SIDE / 2,
            ..region
        });

        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        let cache = TileCache::new(1 << 30, Some(store.clone()));
        let third = fetch(&cache, &render, &one, &need(0, 0, 3, 2)).unwrap();
        assert_eq!(render.calls(), 2, "the broken files rendered in one call");
        let cells: std::collections::BTreeSet<(u32, u32)> =
            third.iter().map(|t| (t.key.column, t.key.row)).collect();
        assert_eq!(cells.len(), 6, "each tile is the one asked");
        for tile in &third {
            assert_eq!(
                tile.region,
                tile_region(tile.key.column, tile.key.row, (2048, 2048)),
                "a crafted region is a miss"
            );
            assert!(
                tile.plates
                    .iter()
                    .all(|p| p.samples.iter().all(|v| *v == 7))
            );
        }
        store.settle();
        let again = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        fetch(
            &TileCache::new(1 << 30, Some(again)),
            &render,
            &one,
            &need(0, 0, 3, 2),
        )
        .unwrap();
        assert_eq!(render.calls(), 2, "the files were rewritten");

        // Files of a right CRC whose last block is not the plate's. The ink of one plate has a color
        // of its own, whose channels go apart, one of them not one way.
        let mut tile = a[0].clone();
        tile.plates[0].set_own(Some(OwnColor::of_tints(std::array::from_fn(|tone| {
            let tone = tone as u16;
            [
                u16::MAX - 5 * tone,
                u16::MAX - 257 * tone,
                40_000 ^ (tone * tone),
            ]
        }))));
        tile.plates[0].samples = noise(1, tile.plates[0].samples.len()).into();
        let path = store.0.path(&tile.key);
        store.write(Arc::new(tile.clone()), Arc::default(), 4);
        store.settle();
        let read = || store.read(&tile.key, (2048, 2048), 4).map(|(tile, _)| tile);
        assert_eq!(read(), Some(tile.clone()), "noise beside a single value");
        let samples = &tile.plates[1].samples;
        let block = |samples: &[u8]| lz4_flex::block::compress(samples);
        let whole = block(samples);
        let bytes = fs::read(&path).unwrap();
        let head = &bytes[..bytes.len() - 4 - whole.len() - 4];
        let craft = |length: usize, block: &[u8]| {
            let mut file = head.to_vec();
            file.extend_from_slice(&u32::try_from(length).unwrap().to_le_bytes());
            file.extend_from_slice(block);
            let crc = crc32fast::hash(&file);
            file.extend_from_slice(&crc.to_le_bytes());
            fs::write(&path, file).unwrap();
        };
        craft(whole.len(), &whole);
        assert_eq!(fs::read(&path).unwrap(), bytes, "the crafted file's layout");
        let (short, long) = (block(&samples[1..]), block(&[samples, &[7][..]].concat()));
        let random = noise(2, 300);
        for (what, length, block) in [
            ("a length past the end", whole.len() + 1, whole.clone()),
            ("fewer samples", short.len(), short),
            ("more samples", long.len(), long),
            ("an empty block", 0, Vec::new()),
            ("a block of noise", random.len(), random),
            ("a byte left over", whole.len(), [&whole[..], &[0]].concat()),
        ] {
            craft(length, &block);
            assert_eq!(read(), None, "{what}: a miss");
            assert!(!path.exists(), "{what}: the file is gone");
        }
        fs::remove_dir_all(&folder).ok();
    }



    #[test]
    fn a_free_tile_is_taken_over_from_the_disk() {
        use crate::ObjectProfiles::Used;
        use crate::colors::tests::{
            ALL, Asked, TWO_SPOTS, asked_of, given_of, page_for, request_of, wide,
        };
        use ifpdf_view_document::testing::{cmyk_profile, pale_cmyk_profile};
        let folder = folder("free");
        let own = cmyk_profile("Free, the file's");
        let page = page_for(&own, &own, TWO_SPOTS);
        let under = page.under(Some(given_of(&pale_cmyk_profile("Free, the given"))));
        let render = Asked::default();
        let open = || TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        let store = open();
        let cache = TileCache::new(1 << 30, Some(store.clone()));
        asked_of(&cache, &render, &page, Used, ALL);
        store.settle();
        assert_eq!(render.cells(), 6);

        let cache = TileCache::new(1 << 30, Some(open()));
        let taken = asked_of(&cache, &render, &under, Used, ALL);
        assert_eq!(render.cells(), 1, "the cell for the colors of the inks");
        let anew = TileCache::new(1 << 30, None);
        assert!(taken == asked_of(&anew, &render, &under, Used, ALL));



        let page = page_for(
            &own,
            &own,
            &format!("{TWO_SPOTS} 0.2 0.5 0.8 rg 176 5 15 90 re f"),
        );
        let under = page.under(Some(given_of(&wide("Free, six inks"))));
        let store = open();
        let cache = TileCache::new(1 << 30, Some(store.clone()));
        for columns in [0..512, 512..600] {
            asked_of(&cache, &render, &page, Used, columns);
        }
        store.settle();
        render.cells();
        let cache = TileCache::new(1 << 30, Some(open()));
        let request = request_of(&under, Used, 512..600);
        assert!(!quick_first(
            &cache,
            &under,
            &request,
            &[(2, 0), (2, 1)],
            None
        ));
        asked_of(&cache, &render, &under, Used, ALL);
        assert_eq!(
            render.cells(),
            1,
            "six inks: the cell for the colors of the inks"
        );
        fs::remove_dir_all(&folder).ok();
    }



    #[test]
    fn the_store_forgets_evicted_tiles() {
        let folder = folder("forget");
        let render = Counting::new(1);
        let (one, two) = (document(1), document(2));
        let wanted = need(0, 0, 1, 1);
        let quick = |store: &TileStore| {
            let cache = TileCache::new(0, Some(store.clone()));
            quick_first(&cache, &one, &wanted, &[(0, 0)], None)
        };
        let store = TileStore::open(&folder, ONE_FILE).unwrap();
        fetch(
            &TileCache::new(0, Some(store.clone())),
            &render,
            &one,
            &wanted,
        )
        .unwrap();
        store.settle();
        assert!(!quick(&store), "drawn before: from disk at once");
        for path in files(&store) {
            fs::remove_file(path).unwrap();
        }
        assert!(quick(&store), "its tiles gone: the quick tiles first");

        let place = store.0.root.join(hex(&one.hash()));
        assert!(place.exists());
        let store = TileStore::open(&folder, ONE_FILE).unwrap();
        store.settle();
        assert!(
            !place.exists(),
            "the sweep removes the record and the folder"
        );

        fetch(
            &TileCache::new(0, Some(store.clone())),
            &render,
            &one,
            &wanted,
        )
        .unwrap();
        store.settle();
        assert!(place.exists());
        fetch(
            &TileCache::new(0, Some(store.clone())),
            &render,
            &two,
            &wanted,
        )
        .unwrap();
        store.settle();
        assert_eq!(files(&store).len(), 1);
        assert!(
            !place.exists(),
            "the eviction removes the record and the folder"
        );
        assert!(quick(&store));
        fs::remove_dir_all(&folder).ok();
    }

    /// a cell written at k 1 is in the index once its write is handled;
    /// gone after its eviction and after a clear; a store opened again on the same folder builds
    /// the same index from the files' names; a file removed behind the index is a miss, not an
    /// error, and leaves the index.
    #[test]
    fn the_index_of_k1_cells_follows_the_files() {
        let folder = folder("index");
        let render = Counting::new(1);
        let one = document(1);
        let tile = (*fetch(
            &TileCache::new(1 << 30, None),
            &render,
            &one,
            &need(0, 0, 1, 1),
        )
        .unwrap()[0])
            .clone();
        let at = |column: u32, k: u8| {
            Arc::new(Tile {
                key: TileKey {
                    column,
                    row: 0,
                    k,
                    ..tile.key
                },
                ..tile.clone()
            })
        };
        let level = StoredLevel::of(&tile.key);
        let held = |store: &TileStore| {
            let mut cells: Vec<(u32, u32)> = store.cells_k1(&level).into_iter().collect();
            cells.sort_unstable();
            cells
        };
        let write = |store: &TileStore, tile: Arc<Tile>, ceiling: u8| {
            store.write(tile, Arc::default(), ceiling);
            store.settle();
        };

        let store = TileStore::open(&folder, 2 * ONE_FILE).unwrap();
        store.settle();
        write(&store, at(0, 1), 1);
        assert_eq!(held(&store), [(0, 0)], "written at k 1: in the index");
        write(&store, at(1, 1), 1);
        write(&store, at(2, 2), 2);
        assert_eq!(files(&store).len(), 2, "the bound holds two files");
        assert_eq!(
            held(&store),
            [(1, 0)],
            "the oldest evicted, the k 2 cell not indexed"
        );

        drop(store);
        let store = TileStore::open(&folder, 2 * ONE_FILE).unwrap();
        store.settle();
        assert_eq!(held(&store), [(1, 0)], "the same index from the names");

        let gone = at(1, 1).key;
        fs::remove_file(store.0.path(&gone)).unwrap();
        assert!(store.read(&gone, (256, 256), 4).is_none(), "a miss");
        assert_eq!(held(&store), [], "the missing file leaves the index");

        write(&store, at(3, 1), 1);
        assert_eq!(held(&store), [(3, 0)]);
        store.clear();
        store.settle();
        assert_eq!(held(&store), [], "a clear empties the index");
        fs::remove_dir_all(&folder).ok();
    }

    /// (a) ceiling 4 keeps the record name of every store written before
    /// ceilings (`….k`) and reads it back; ceiling 2 writes `….k2` beside it, read back after
    /// reopening; the sweep removes a `.k2` whose tiles are gone and keeps records with tiles.
    /// (b) Off's ceiling-1 full tiles are written with no record and read back after
    /// reopening; a quick request writes nothing.
    #[test]
    fn the_store_keeps_a_record_per_ceiling() {
        let folder = folder("ceiling");
        let render = Counting::new(1);
        let one = document(1);
        let four = need(0, 0, 2, 1);
        let two = PlatesRequest {
            max_k: 2,
            ceiling: 2,
            ..four.clone()
        };
        let two_96 = PlatesRequest {
            ppi: 96,
            ..two.clone()
        };
        let fetch_in = |store: &TileStore, request: &PlatesRequest| {
            let tiles = fetch(
                &TileCache::new(1 << 30, Some(store.clone())),
                &render,
                &one,
                request,
            )
            .unwrap();
            store.settle();
            tiles
        };
        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        for request in [&four, &two, &two_96] {
            fetch_in(&store, request);
        }
        assert_eq!(render.calls(), 3);
        let place = store.0.root.join(hex(&one.hash()));
        let options = four.drawn.options();
        let record = |name: String| fs::read(place.join(name)).ok();
        assert_eq!(
            record(format!("{options:016x}-1-72.k")),
            Some(vec![4]),
            "ceiling 4: the name and meaning of every earlier store"
        );
        assert_eq!(record(format!("{options:016x}-1-72.k2")), Some(vec![2]));
        assert_eq!(record(format!("{options:016x}-1-96.k2")), Some(vec![2]));

        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        for (request, k) in [(&four, 4), (&two, 2), (&two_96, 2)] {
            let tiles = fetch_in(&store, request);
            assert!(tiles.iter().all(|tile| tile.key.k == k));
        }
        assert_eq!(render.calls(), 3, "every ceiling's tiles read back");
        for path in files(&store) {
            if path.to_string_lossy().contains("-1-96-") {
                fs::remove_file(path).unwrap();
            }
        }
        TileStore::open(&folder, TILE_DISK_BYTES).unwrap().settle();
        assert_eq!(
            record(format!("{options:016x}-1-96.k2")),
            None,
            "a .k2 with no tile left goes"
        );
        assert_eq!(record(format!("{options:016x}-1-72.k")), Some(vec![4]));
        assert_eq!(record(format!("{options:016x}-1-72.k2")), Some(vec![2]));

        let (off_document, quick_document) = (document(2), document(3));
        let off = PlatesRequest {
            max_k: 1,
            ceiling: 1,
            ..four.clone()
        };
        let quick = PlatesRequest {
            max_k: 1,
            ..four.clone()
        };
        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        let in_folder = |document: &Document| -> Vec<String> {
            fs::read_dir(store.0.root.join(hex(&document.hash())))
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        };
        let calls = render.calls();
        fetch(
            &TileCache::new(1 << 30, Some(store.clone())),
            &render,
            &off_document,
            &off,
        )
        .unwrap();
        fetch(
            &TileCache::new(1 << 30, Some(store.clone())),
            &render,
            &quick_document,
            &quick,
        )
        .unwrap();
        store.settle();
        assert_eq!(render.calls(), calls + 2);
        let written = in_folder(&off_document);
        assert_eq!(written.len(), 2, "Off's two tiles, no record: {written:?}");
        assert!(
            written
                .iter()
                .all(|name| name.ends_with("-1-0.tile") || name.ends_with("-0-0.tile"))
        );
        assert!(
            in_folder(&quick_document).is_empty(),
            "quick tiles stay in memory"
        );
        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        let tiles = fetch(
            &TileCache::new(1 << 30, Some(store.clone())),
            &render,
            &off_document,
            &off,
        )
        .unwrap();
        assert_eq!(render.calls(), calls + 2, "Off's tiles read back");
        assert!(tiles.iter().all(|tile| tile.key.k == 1));
        fs::remove_dir_all(&folder).ok();
    }




    #[test]
    fn the_store_is_bounded_and_per_engine() {
        let folder = folder("bound");
        let render = Counting::new(1);
        let one = document(1);
        let pixels = (TILE_SIDE * TILE_SIDE) as usize;
        let request = need(0, 0, 1, 1);
        // Smoothed, so with its ring.
        let tile = |column: u32, row: u32, samples: &[u8]| {
            let region = tile_region(column, row, (2048, 2048));
            let about = |pixels: usize| samples.get(..pixels).map(|of| of.to_vec().into());
            Tile {
                key: TileKey {
                    hash: one.hash(),
                    options: request.drawn.options(),
                    page: 1,
                    ppi: 72,
                    k: 4,
                    column,
                    row,
                },
                region,
                plates: vec![Plate::new("P0", None, samples.to_vec())],
                lines: None,
                ring: Ring::read(region, (2048, 2048), 1, about),
                free: false,
            }
        };
        // Three files by their number; four by it and three by their bytes, 17 blocks each.
        for (what, samples, bound) in [
            ("the number", vec![7; pixels], 3 << 16),
            ("the bytes", noise(1, pixels), 4 << 16),
        ] {
            let write = |store: &TileStore, column: u32, row: u32| {
                store.write(Arc::new(tile(column, row, &samples)), Arc::default(), 4);
                store.settle();
                std::thread::sleep(Duration::from_millis(20));
            };
            let store = TileStore::open(&folder, bound).unwrap();
            for column in 0..4 {
                write(&store, column, 0);
            }
            drop(store);
            let store = TileStore::open(&folder, bound).unwrap();
            store.settle();
            let second = tile(1, 0, &samples);
            assert!(second.ring.is_some(), "a ring to read back");
            let read = store
                .read(&second.key, (2048, 2048), 4)
                .map(|(tile, _)| tile);
            assert_eq!(read, Some(second), "{what}: the second is on disk");
            store.settle();
            std::thread::sleep(Duration::from_millis(20));
            write(&store, 0, 1);
            let left: Vec<String> = (files(&store).iter())
                .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
                .collect();
            let ends = ["-0-1.tile", "-1-0.tile", "-3-0.tile"];
            assert!(
                left.len() == 3 && left.iter().zip(ends).all(|(name, end)| name.ends_with(end)),
                "{what}: {left:?}"
            );
            drop(store);
            fs::remove_dir_all(&folder).ok();
        }

        let a = "a".repeat(40);
        let b = "b".repeat(40);
        let store = TileStore::open_as(&folder, TILE_DISK_BYTES, &a).unwrap();
        fetch(
            &TileCache::new(1 << 30, Some(store.clone())),
            &render,
            &one,
            &need(0, 0, 1, 1),
        )
        .unwrap();
        store.settle();
        let calls = render.calls();
        let store = TileStore::open_as(&folder, TILE_DISK_BYTES, &b).unwrap();
        fetch(
            &TileCache::new(1 << 30, Some(store.clone())),
            &render,
            &one,
            &need(0, 0, 1, 1),
        )
        .unwrap();
        store.settle();
        assert_eq!(
            render.calls(),
            calls + 1,
            "another engine's tiles are not served"
        );
        assert!(!folder.join(format!("{TILE_FORMAT}-{}", &a[..12])).exists());
        fs::remove_dir_all(&folder).ok();
    }

    /// the files count by whole blocks at the write, and the same after the
    /// store is opened anew.
    #[test]
    fn a_file_counts_by_blocks() {
        let folder = folder("blocks");
        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        let request = need(0, 0, 3, 2);
        let mut tiles = Counting::new(1).plates(&document(1), &request).unwrap();
        for (seed, tile) in (1..).zip(&mut tiles) {
            // Of a length of its own each: the more noise, the longer.
            let mut samples = tile.plates[0].samples.to_vec();
            let count = samples.len() / 7 * seed as usize;
            samples[..count].copy_from_slice(&noise(seed, count));
            tile.plates[0].samples = samples.into();
        }
        for tile in tiles {
            store.write(Arc::new(tile), Arc::default(), 1);
        }
        store.settle();
        let (bytes, _) = on_disk(&store);
        assert!(bytes > 0);
        assert_eq!(store.used(), bytes, "at the writes");
        drop(store);
        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        store.settle();
        assert_eq!(store.used(), bytes, "after the sweep");
        fs::remove_dir_all(&folder).ok();
    }

    /// Holds the store's thread at the shut gate with a write of `tile`, then fills its queue
    /// with `QUEUE` writes of other keys: the next message is dropped.
    fn pin_full(store: &TileStore, tile: &Tile) {
        store.0.gate.set(true);
        store.write(Arc::new(tile.clone()), Arc::default(), 4);
        store.0.gate.held();
        for column in 1..=QUEUE {
            let key = TileKey {
                column: u32::try_from(column).unwrap(),
                ..tile.key
            };
            store.write(
                Arc::new(Tile {
                    key,
                    ..tile.clone()
                }),
                Arc::default(),
                4,
            );
        }
        assert!(
            matches!(
                store.0.sender.try_send(Message::Wake),
                Err(TrySendError::Full(_))
            ),
            "the queue is full"
        );
    }

    /// The bytes of the store's tile files in whole blocks of 4 KiB, and whether a tile or record
    /// file is left.
    fn on_disk(store: &TileStore) -> (u64, bool) {
        let mut bytes = 0;
        let mut left = false;
        for document in fs::read_dir(&store.0.root).into_iter().flatten().flatten() {
            for file in fs::read_dir(document.path())
                .into_iter()
                .flatten()
                .flatten()
            {
                let name = file.file_name().to_string_lossy().into_owned();
                if name.ends_with(".tile") {
                    bytes += file.metadata().unwrap().len().div_ceil(4096) * 4096;
                }
                left |= name.ends_with(".tile") || name.ends_with(".k") || name.ends_with(".k2");
            }
        }
        (bytes, left)
    }

    /// The last handle's drop ends the thread and returns after it: an idle thread, and one
    /// held at the gate with a write in hand and the queue full, whose writes stay off the disk.
    #[test]
    fn the_last_handle_s_drop_ends_the_thread() {
        let folder = folder("drop");
        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        store.settle();
        let shared = Arc::clone(&store.0.shared);
        drop(store);
        assert!(!shared.alive.load(Ordering::SeqCst), "an idle thread ends");

        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        store.settle();
        let tile = (*fetch(
            &TileCache::new(1 << 30, None),
            &Counting::new(1),
            &document(1),
            &need(0, 0, 1, 1),
        )
        .unwrap()[0])
            .clone();
        pin_full(&store, &tile);
        let shared = Arc::clone(&store.0.shared);
        drop(store);
        assert!(!shared.alive.load(Ordering::SeqCst), "a held thread ends");
        let written = fs::read_dir(&shared.root).unwrap().count();
        assert_eq!(written, 0, "no write after the drop");
        fs::remove_dir_all(&folder).ok();
    }







    #[test]
    fn the_bound_and_the_clear_bypass_the_queue() {
        let folder = folder("controls");
        let render = Counting::new(1);
        let one = document(1);
        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        store.settle();
        let mut tile = (*fetch(
            &TileCache::new(1 << 30, None),
            &render,
            &one,
            &need(0, 0, 1, 1),
        )
        .unwrap()[0])
            .clone();
        // Noise: the bytes stop the files, not their number.
        tile.plates[0].samples = noise(1, tile.plates[0].samples.len()).into();

        pin_full(&store, &tile);
        let bound = 10 * ONE_FILE;
        store.set_bound(bound);
        assert!(store.busy(), "work in hand");
        store.0.gate.set(false);
        store.settle();
        assert!(!store.busy(), "idle once settled");
        let (bytes, _) = on_disk(&store);
        assert!(bytes > 0 && bytes <= bound, "{bytes} within {bound}");
        assert_eq!(store.bound(), bound);
        assert_eq!(store.used(), bytes);

        store.set_bound(TILE_DISK_BYTES);
        let cache = TileCache::new(1 << 30, Some(store.clone()));
        fetch(&cache, &render, &one, &need(0, 0, 2, 2)).unwrap();
        store.settle();
        store.clear();
        store.settle();
        assert_eq!(on_disk(&store), (0, false), "no tile or record left");
        assert_eq!(store.used(), 0);
        let wanted = need(1, 1, 1, 1);
        fetch(
            &TileCache::new(1 << 30, Some(store.clone())),
            &render,
            &one,
            &wanted,
        )
        .unwrap();
        store.settle();
        let key = TileKey {
            column: 1,
            row: 1,
            ..tile.key
        };
        assert!(
            store.read(&key, (2048, 2048), 4).is_some(),
            "written after the Clear"
        );
        let (bytes, _) = on_disk(&store);
        assert!(bytes > 0);
        assert_eq!(store.used(), bytes);

        pin_full(&store, &tile);
        store.clear();
        store.0.gate.set(false);
        store.settle();
        assert_eq!(on_disk(&store), (0, false), "the held write too");
        assert_eq!(store.used(), 0);

        let batch = [Arc::new(tile)];
        let sent = store.write_batch(&batch, 4, &Cancel::new(), || {
            store.clear();
            encode_all(&batch, &PageNotes::default())
        });
        store.settle();
        assert_eq!(sent, 1);
        assert_eq!(on_disk(&store), (0, false), "a file made during the Clear");
        assert_eq!(store.used(), 0);
        fs::remove_dir_all(&folder).ok();
    }

    /// the ring's waiting write with the writer's gate shut. A ring write of
    /// `QUEUE` + 64 tiles drops none: all are on disk once the gate opens and the job's final
    /// wait ends; a screen write sent while the ring waits is not dropped. A stopped wait and a
    /// disconnected writer return their unwritten counts; with room in the queue a stop is obeyed
    /// after the batch in hand.
    #[test]
    fn the_ring_waits_for_room() {
        let folder = folder("ring");
        let render = Counting::new(1);
        let one = document(1);
        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        store.settle();
        let tile = (*fetch(
            &TileCache::new(1 << 30, None),
            &render,
            &one,
            &need(0, 0, 1, 1),
        )
        .unwrap()[0])
            .clone();
        let ring = |row: u32, count: usize| -> Vec<Arc<Tile>> {
            (0..count)
                .map(|column| {
                    let key = TileKey {
                        column: u32::try_from(column).unwrap(),
                        row,
                        k: 1,
                        ..tile.key
                    };
                    Arc::new(Tile {
                        key,
                        ..tile.clone()
                    })
                })
                .collect()
        };
        let waits = |store: &TileStore| {
            store.0.gate.held();
            while store.pending(&[0; 32]) <= QUEUE / 2 {
                std::thread::sleep(Duration::from_millis(1));
            }
        };

        let stop = Cancel::new();
        stop.cancel();
        assert_eq!(
            store.write_waiting(ring(9, 2 * BATCH), &Arc::default(), 1, &stop),
            Queued {
                written: BATCH,
                unwritten: BATCH
            },
            "a stop with room in the queue"
        );
        store.settle();

        store.0.gate.set(true);
        let level = store.pending(&[0; 32]);
        let tiles = ring(10, QUEUE + 64);
        let keys: Vec<TileKey> = tiles.iter().map(|tile| tile.key).collect();
        let job = {
            let store = store.clone();
            std::thread::spawn(move || {
                let stop = Cancel::new();
                let queued = store.write_waiting(tiles, &Arc::default(), 1, &stop);
                (queued, store.wait_until(&[0; 32], level, &stop))
            })
        };
        waits(&store);
        let screen = Arc::new(Tile {
            key: TileKey {
                row: 11,
                ..tile.key
            },
            ..tile.clone()
        });
        store.write(Arc::clone(&screen), Arc::default(), 4);
        store.0.gate.set(false);
        let (queued, back) = job.join().unwrap();
        assert_eq!(
            queued,
            Queued {
                written: QUEUE + 64,
                unwritten: 0
            }
        );
        assert!(back, "the final wait ends at the start's level");
        assert_eq!(store.dropped(), 0, "no write dropped");
        assert!(
            keys.iter().all(|key| store.has(key)),
            "every ring tile on disk"
        );
        store.settle();
        assert!(store.has(&screen.key), "the screen's write kept its room");

        store.0.gate.set(true);
        let stop = Cancel::new();
        let job = {
            let store = store.clone();
            let stop = stop.clone();
            let tiles = ring(12, QUEUE);
            std::thread::spawn(move || store.write_waiting(tiles, &Arc::default(), 1, &stop))
        };
        waits(&store);
        stop.cancel();
        assert_eq!(
            job.join().unwrap(),
            Queued {
                written: QUEUE / 2 + 1,
                unwritten: QUEUE - QUEUE / 2 - 1
            },
            "a stopped wait"
        );
        assert!(
            !store.wait_until(&[0; 32], 0, &stop),
            "a stopped final wait"
        );

        store.0.gate.quit();
        let stop = Cancel::new();
        assert_eq!(
            store.write_waiting(ring(13, 3), &Arc::default(), 1, &stop),
            Queued {
                written: 0,
                unwritten: 3
            },
            "a disconnected writer"
        );
        assert!(!store.wait_until(&[0; 32], 0, &stop));
        assert_eq!(store.dropped(), 0);
        fs::remove_dir_all(&folder).ok();
    }

    /// an eviction goes past a large bound by at most 1/1024 of it, in whole files, the
    /// oldest ones, and past a small one by none, the bound on their number as the one on their
    /// bytes; a sweep whose store is closed ends at a file.
    #[test]
    fn an_eviction_goes_a_little_ahead() {
        // Twice what the bound on their number gives a file: the bytes alone are passed.
        const FILE: u64 = 2 * BOUND_PER_FILE;
        let now = SystemTime::now();
        let index = |count: u64, file: u64| Index {
            files: (0..count)
                .map(|i| {
                    let used = now + Duration::from_millis(i);
                    (PathBuf::from(i.to_string()), (file, used))
                })
                .collect(),
            total: count * file,
        };
        let rows = [
            (4097, FILE, 4096 * FILE, 4),
            (100, FILE, 99 * FILE, 0),
            // Files of a block: their number alone is passed.
            (2049, BLOCK, 2048 * BOUND_PER_FILE, 2),
        ];
        for (count, file, bound, ahead) in rows {
            let mut chosen: Vec<u64> = victims(&index(count, file), bound, None, || false)
                .iter()
                .map(|path| path.to_str().unwrap().parse().unwrap())
                .collect();
            chosen.sort_unstable();
            assert_eq!(chosen, (0..=ahead).collect::<Vec<u64>>(), "of {count}");
        }

        let folder = folder("closed");
        fs::create_dir_all(folder.join("a/b")).unwrap();
        fs::write(folder.join("a/b/c.tile"), [0]).unwrap();
        let root = folder.join("a");
        assert!(sweep(&root, None, || true).is_none());
        assert_eq!(sweep(&root, None, || false).unwrap().0.len(), 1);
        fs::remove_dir_all(&folder).ok();
    }

    /// the victim choice over 65,536 entries for
    /// a cut to an eighth, the removals untimed (the store's thread does them).
    #[test]
    #[ignore = "a probe, run by hand with --release"]
    fn e1_the_disk_victims_of_a_cut() {
        const FILE: u64 = 2 * BOUND_PER_FILE;
        let now = SystemTime::now();
        let files: HashMap<PathBuf, (u64, SystemTime)> = (0..65_536u64)
            .map(|i| {
                let used = now - Duration::from_millis(i * 7 % 65_536);
                (PathBuf::from(format!("/nowhere/{i}.tile")), (FILE, used))
            })
            .collect();
        let index = Index {
            files,
            total: 65_536 * FILE,
        };
        let started = Instant::now();
        let chosen = victims(&index, index.total / 8, None, || false);
        let took = started.elapsed();
        println!("the disk cache: the victims of 65536 entries cut to an eighth in {took:?}");
        assert_eq!(chosen.len(), 65_536 - 8_192 + 8, "with the part ahead");
    }

    /// Fills the store's folder for the engine's rev in `folder` with `count` tiles of a block, one
    /// document's, the oldest first, 16 to a ppi, each ppi with its record.
    fn fill_blocks(folder: &Path, count: usize) {
        let root = folder.join(format!("{TILE_FORMAT}-{}", &ENGINE_REV[..12]));
        let document = root.join(hex(&[1; 32]));
        fs::create_dir_all(&document).unwrap();
        for i in 0..count {
            let ppi = u32::try_from(i / 16 + 1).unwrap();
            let column = u32::try_from(i % 16).unwrap();
            let key = TileKey {
                ppi,
                ..tile_of(1, column).key
            };
            fs::write(document.join(tile_name(&key)), [7; 64]).unwrap();
            if column == 0 {
                let record = k_name(key.options, key.page, ppi, 4).unwrap();
                fs::write(document.join(record), [1]).unwrap();
            }
        }
    }





    #[test]
    #[ignore = "a probe, run by hand with --release"]
    fn quit_while_files_go() {
        let files = std::env::var("FILES").map_or(20_000, |files| files.parse().unwrap());
        let count = u64::try_from(files).unwrap();
        let bound = count * BOUND_PER_FILE;
        let load = std::process::Command::new("uptime").output();
        let load = load.map_or_else(
            |_| "unknown".to_owned(),
            |out| String::from_utf8_lossy(&out.stdout).trim().to_owned(),
        );
        println!("{files} files; the load: {load}");
        let folder = folder("quit");
        fill_blocks(&folder, files);
        let timed = |what: &str, act: &mut dyn FnMut() -> TileStore| {
            let started = Instant::now();
            let store = act();
            store.settle();
            let took = started.elapsed();
            println!("{what}: longest {:?} of {took:?}", store.0.gate.longest());
            (store, took)
        };
        let open = || TileStore::open(&folder, bound).unwrap();

        let (store, _) = timed("the opening", &mut || open());
        assert_eq!(store.used(), count * BLOCK);
        let started = Instant::now();
        drop(store);
        println!("the drop of the settled store: {:?}", started.elapsed());

        let store = open();
        store.settle();
        store.0.gate.longest();
        let (store, took) = timed("the bound to a sixteenth", &mut || {
            store.set_bound(bound / 16);
            store.clone()
        });
        let gone = count - store.used() / BLOCK;
        println!("a removal: {:?}", took / u32::try_from(gone).unwrap());
        drop(store);

        fs::remove_dir_all(&folder).unwrap();
        fill_blocks(&folder, files);
        let store = open();
        store.settle();
        store.0.gate.longest();
        let (store, _) = timed("a Clear", &mut || {
            store.clear();
            store.clone()
        });
        assert_eq!(on_disk(&store), (0, false));
        drop(store);

        // the quit itself, with the setting that deletes the closed documents' tiles: the end's
        // wait and the drop of the program's store.
        for clearing in ["the opening", "the bound to a sixteenth", "a Clear"] {
            let mut longest = Duration::ZERO;
            for _ in 0..20 {
                // The marker of a Clear cut short would empty the next round's folder.
                fs::remove_dir_all(&folder).unwrap();
                fill_blocks(&folder, files);
                let own = Own {
                    lets_go: Duration::from_millis(20),
                    again: WAIT_STEP,
                    wake: Arc::new(|| {}),
                };
                let first = if clearing == "the opening" { 16 } else { 1 };
                let store = TileStore::open_own(&folder, bound / first, own).unwrap();
                if clearing != "the opening" {
                    store.settle();
                    assert_eq!(store.used(), count * BLOCK, "the files of this round");
                }
                match clearing {
                    "a Clear" => store.clear(),
                    "the opening" => {}
                    _ => store.set_bound(bound / 16),
                }
                store.keep(HashSet::new(), DiskPlace::System, true);
                let shared = Arc::clone(&store.0.shared);
                let started = Instant::now();
                store.finish(
                    started + Duration::from_secs(2),
                    started + Duration::from_millis(80),
                );
                drop(store);
                longest = longest.max(started.elapsed());
                shared.ended(Instant::now() + Duration::from_secs(600));
            }
            println!("{clearing}: the longest quit of 20 {longest:?}");
        }
        fs::remove_dir_all(&folder).ok();
    }



    #[test]
    fn the_store_never_blocks_or_breaks() {
        let folder = folder("gate");
        let render = Counting::new(1);
        let one = document(1);
        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        store.settle();
        store.0.gate.set(true);
        // The disk is held until after the fetch: a fetch that waited for it would
        // never return, so the claim needs no clock.
        fetch(
            &TileCache::new(1 << 30, Some(store.clone())),
            &render,
            &one,
            &need(0, 0, 2, 2),
        )
        .unwrap();
        assert!(files(&store).is_empty());
        store.0.gate.set(false);
        store.settle();
        assert_eq!(files(&store).len(), 4);
        fs::remove_dir_all(&folder).ok();

        let file =
            std::env::temp_dir().join(format!("ifpdf-view-tiles-file-{}", std::process::id()));
        fs::write(&file, b"not a folder").unwrap();
        assert!(TileStore::open(&file, TILE_DISK_BYTES).is_none());
        let cache = TileCache::new(1 << 30, None);
        assert_eq!(
            fetch(&cache, &render, &one, &need(0, 0, 1, 1))
                .unwrap()
                .len(),
            1
        );
        fs::remove_file(&file).ok();
    }

    /// The tile `column` of page 1 of the document whose hash is `hash` 32 times, at k 1.
    pub(super) fn tile_of(hash: u8, column: u32) -> Arc<Tile> {
        Arc::new(Tile {
            key: TileKey {
                hash: [hash; 32],
                options: 0xab,
                page: 1,
                ppi: 72,
                k: 1,
                column,
                row: 0,
            },
            region: tile_region(column, 0, (2048, 2048)),
            plates: vec![Plate::new(
                "P0",
                None,
                vec![7; (TILE_SIDE * TILE_SIDE) as usize],
            )],
            lines: None,
            ring: None,
            free: false,
        })
    }

    /// Writes three tiles of a document with the records of both ceilings and leaves a crashed
    /// writer's temporaries beside them; its folder's seven files.
    fn fill(store: &TileStore, hash: u8) -> Vec<PathBuf> {
        for (column, ceiling) in [(0, 4), (1, 2), (2, 1)] {
            store.write(tile_of(hash, column), Arc::default(), ceiling);
        }
        store.settle();
        let document = document_folder(store, hash);
        for name in [tile_name(&tile_of(hash, 0).key), record_name()] {
            fs::write(document.join(format!("{name}.1.tmp")), [1]).unwrap();
        }
        let files = names(&document);
        assert_eq!(files.len(), 7, "{files:?}");
        files
    }

    fn record_name() -> String {
        k_name(0xab, 1, 72, 4).unwrap()
    }

    fn document_folder(store: &TileStore, hash: u8) -> PathBuf {
        store.0.root.join(hex(&[hash; 32]))
    }

    /// What `folder` holds, in order; nothing when it is not there.
    pub(crate) fn names(folder: &Path) -> Vec<PathBuf> {
        let entries = fs::read_dir(folder).into_iter().flatten().flatten();
        let mut names: Vec<PathBuf> = entries.map(|entry| entry.path()).collect();
        names.sort();
        names
    }

    /// The documents whose hashes are these bytes 32 times.
    fn open(hashes: &[u8]) -> HashSet<([u8; 32], Option<PathBuf>)> {
        hashes.iter().map(|hash| ([*hash; 32], None)).collect()
    }

    /// a document that is no longer open leaves the disk whole, another one stays whole,
    /// and the counts follow; its tile sent late leaves nothing. Without the setting all stays.
    #[test]
    fn a_closed_document_leaves_the_disk() {
        let folder = folder("closed-document");
        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        store.keep(open(&[1, 2]), DiskPlace::System, true);
        let (one, two) = (fill(&store, 1), fill(&store, 2));
        let cells = |hash: u8| {
            let level = StoredLevel::of(&tile_of(hash, 0).key);
            store.cells_k1(&level).len()
        };
        let agrees = || {
            assert_eq!(store.used(), on_disk(&store).0, "the count is the disk's");
            for hash in [1, 2] {
                let tiles = (names(&document_folder(&store, hash)).iter())
                    .filter(|path| path.extension().is_some_and(|e| e == "tile"))
                    .count();
                assert_eq!(cells(hash), tiles, "the cells of {hash}");
            }
        };

        store.keep(open(&[2]), DiskPlace::System, false);
        store.write(tile_of(1, 0), Arc::default(), 4);
        store.settle();
        assert_eq!(names(&document_folder(&store, 1)), one, "not asked to go");
        agrees();

        store.keep(open(&[2]), DiskPlace::System, true);
        store.settle();
        assert!(!document_folder(&store, 1).exists());
        assert_eq!(names(&document_folder(&store, 2)), two);
        assert_eq!((cells(1), cells(2)), (0, 3));
        agrees();

        store.write(tile_of(1, 3), Arc::default(), 4);
        let stop = Cancel::new();
        stop.cancel();
        let late = store.write_waiting([tile_of(1, 4)], &Arc::default(), 1, &stop);
        assert_eq!(late.written, 1, "queued though stopped");
        store.settle();
        assert!(!document_folder(&store, 1).exists(), "a late tile");
        agrees();
        fs::remove_dir_all(&folder).ok();
    }

    /// the deletion goes by our names of plain files and folders: what else lies in the
    /// folder of tiles stays, in another revision's folder too, and no link is followed out of it.
    #[test]
    fn the_deletion_takes_only_our_files() {
        let folder = folder("only-ours");
        let other = folder.join(format!("{TILE_FORMAT}-{}", "a".repeat(12)));
        let tile = tile_name(&tile_of(1, 0).key);
        let old = |hash: u8| other.join(hex(&[hash; 32]));
        for hash in [1, 2] {
            fs::create_dir_all(old(hash)).unwrap();
            for name in [tile.clone(), record_name()] {
                fs::write(old(hash).join(name), [1]).unwrap();
            }
        }
        fs::write(old(1).join("notes.k"), [1]).unwrap();
        // A Clear of that revision's was not worked off.
        mark(&other);
        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        store.settle();
        assert_eq!(names(&other), [old(1)], "a document whole of ours went");
        assert_eq!(names(&old(1)), [old(1).join("notes.k")]);

        fill(&store, 1);
        // The sweep at the opening takes any `.k`: put here after it.
        let document = document_folder(&store, 1);
        fs::write(document.join("notes.k"), [1]).unwrap();
        let foreign = store.0.root.join("notes");
        fs::create_dir(&foreign).unwrap();
        fs::write(foreign.join(&tile), [1]).unwrap();
        #[cfg(unix)]
        let outside = {
            let outside = folder.join("outside");
            fs::create_dir(&outside).unwrap();
            fs::write(outside.join(&tile), [1]).unwrap();
            std::os::unix::fs::symlink(&outside, document_folder(&store, 3)).unwrap();
            outside
        };
        store.keep(HashSet::new(), DiskPlace::System, true);
        store.settle();
        assert_eq!(names(&document), [document.join("notes.k")]);
        assert_eq!(names(&foreign), [foreign.join(&tile)]);
        #[cfg(unix)]
        {
            assert_eq!(names(&outside), [outside.join(&tile)], "the link's target");
            assert!(document_folder(&store, 3).is_symlink());
        }
        fs::remove_dir_all(&folder).ok();
    }

    /// a document opened again before its deletion began keeps every file.
    #[test]
    fn a_document_opened_again_keeps_its_tiles() {
        let folder = folder("opened-again");
        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        let files = fill(&store, 1);
        store.0.gate.set(true);
        store.keep(HashSet::new(), DiskPlace::System, true);
        store.0.gate.held();
        store.keep(open(&[1]), DiskPlace::System, true);
        store.0.gate.set(false);
        store.settle();
        assert_eq!(names(&document_folder(&store, 1)), files);
        for column in 0..3 {
            let tile = tile_of(1, column);
            let read = store.read(&tile.key, (2048, 2048), 4).map(|(tile, _)| tile);
            assert_eq!(read.as_ref(), Some(&*tile));
        }
        fs::remove_dir_all(&folder).ok();
    }

    /// `act`'s answer, which must come though the store's thread is held.
    pub(crate) fn returns<T: Send + 'static>(
        what: &str,
        act: impl FnOnce() -> T + Send + 'static,
    ) -> T {
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || sender.send(act()));
        let answer = receiver.recv_timeout(Duration::from_secs(5));
        answer.unwrap_or_else(|_| panic!("{what} does not return"))
    }

    /// with the store's thread held neither the closing of a document nor the end's wait
    /// holds the caller past its deadline, and the wait says that files are left; the next store
    /// deletes them.
    #[test]
    fn the_deletion_holds_nobody_and_leftovers_go_at_the_next_start() {
        let folder = folder("leftovers");
        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        let files = fill(&store, 1);
        store.0.gate.set(true);
        store.write(tile_of(2, 0), Arc::default(), 4);
        store.0.gate.held();
        let keep = |delete: bool| {
            let store = store.clone();
            returns("keep", move || {
                store.keep(HashSet::new(), DiskPlace::System, delete)
            });
        };
        let finish = |wait: Duration| {
            let store = store.clone();
            let end = Instant::now() + wait;
            returns("finish", move || store.finish(end, end))
        };
        let shut = || store.0.gate.state.lock().unwrap().shut;
        keep(true);
        assert!(!finish(Duration::from_millis(50)), "files are left");
        assert!(shut() && names(&document_folder(&store, 1)) == files);
        keep(false);
        assert!(finish(Duration::from_secs(60)), "nothing is to go");
        assert!(shut());

        // The thread waits at the gate with the write, then with a slice.
        store.0.gate.set(false);
        store.settle();
        store.0.gate.set(true);
        keep(true);
        store.0.gate.held();
        returns("the last handle's drop", move || drop(store));
        let left = folder.join(format!("{TILE_FORMAT}-{}", &ENGINE_REV[..12]));
        assert_eq!(names(&left.join(hex(&[1; 32]))), files);

        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        store.keep(HashSet::new(), DiskPlace::System, true);
        let far = Instant::now() + Duration::from_secs(60);
        assert!(store.finish(far, far));
        assert_eq!(names(&store.0.root), [] as [PathBuf; 0]);
        assert_eq!(store.used(), 0);
        fs::remove_dir_all(&folder).ok();
    }

    /// A store whose slices are of one name or file each, with what `set` changes before its thread
    /// starts.
    fn one_by_one(folder: &Path, bound: u64, set: impl FnOnce(&mut Shared)) -> TileStore {
        let set = |shared: &mut Shared| {
            shared.slice = Duration::ZERO;
            set(shared);
        };
        TileStore::open_with(folder, bound, (ENGINE_REV, None), set).unwrap()
    }

    /// Waits until the store's thread comes to the gate shut.
    fn held(store: &TileStore) {
        let shared = Arc::clone(&store.0.shared);
        returns("the way to the gate", move || shared.gate.held());
    }

    /// Lets the thread through the gate shut once, and waits until it is there again.
    fn step(store: &TileStore) {
        store.0.gate.step();
        held(store);
    }

    /// Four tiles of a document with their record, the oldest first, in a settled store.
    fn four(store: &TileStore) -> Vec<PathBuf> {
        for column in 0..4 {
            store.write(tile_of(1, column), Arc::default(), 4);
        }
        store.settle();
        let files = names(&document_folder(store, 1));
        assert_eq!(files.len(), 5, "{files:?}");
        files
    }

    /// a lowered bound removes nothing before the gate, so that neither the end's wait for
    /// closed documents nor the last handle's drop waits for its files; the next start goes on.
    #[test]
    fn a_lowered_bound_holds_no_quit() {
        let folder = folder("lowered-bound");
        let store = one_by_one(&folder, TILE_DISK_BYTES, |_| {});
        let files = four(&store);
        store.0.gate.set(true);
        store.set_bound(BOUND_PER_FILE);
        held(&store);
        let document = document_folder(&store, 1);
        assert_eq!(names(&document), files, "no file before the gate");

        // Asked, and done with nothing to do, while files of the bound are left.
        store.keep(open(&[1]), DiskPlace::System, true);
        step(&store);
        assert!(store.busy());
        let ended = store.clone();
        let done = returns("finish", move || {
            let end = Instant::now() + Duration::from_secs(2);
            ended.finish(end, end)
        });
        assert!(done, "the end waits for the closed documents alone");
        returns("the last handle's drop", move || drop(store));
        assert!(names(&document).len() > 2, "files are left");

        let store = TileStore::open(&folder, BOUND_PER_FILE).unwrap();
        store.settle();
        assert_eq!(names(&document).len(), 2, "a tile and its record");
        assert_eq!(store.used(), on_disk(&store).0);
        fs::remove_dir_all(&folder).ok();
    }

    /// Waits until `done`, 60 s at most.
    pub(crate) fn until(what: &str, done: impl Fn() -> bool) {
        let far = Instant::now() + Duration::from_secs(60);
        while !done() {
            assert!(Instant::now() < far, "{what}");
            std::thread::sleep(WAIT_STEP);
        }
    }

    /// The program's store, the folder asked for again every 2 ms.
    fn own(folder: &Path, lets_go: Duration, wake: impl Fn() + Send + Sync + 'static) -> TileStore {
        let own = Own {
            lets_go,
            again: WAIT_STEP,
            wake: Arc::new(wake),
        };
        TileStore::open_own(folder, TILE_DISK_BYTES, own).unwrap()
    }

    /// of two copies of the program on one folder the first alone has it. The second answers
    /// nothing, writes nothing, clears nothing and deletes nothing, holds nobody, and takes over once
    /// the first has ended.
    #[test]
    fn one_copy_has_the_folder() {
        const FAR: Duration = Duration::from_secs(60);
        let folder = folder("two-copies");
        let first = own(&folder, FAR, || {});
        first.keep(open(&[1]), DiskPlace::System, true);
        let files = four(&first);
        let document = document_folder(&first, 1);

        let woken = Arc::new(AtomicU64::new(0));
        let count = Arc::clone(&woken);
        let second = own(&folder, FAR, move || {
            count.fetch_add(1, Ordering::SeqCst);
        });
        let (old, new) = (tile_of(1, 0), tile_of(2, 0));
        second.keep(open(&[2]), DiskPlace::System, true);
        second.write(Arc::clone(&new), Arc::default(), 4);
        let batch = second.write_waiting([tile_of(2, 1)], &Arc::default(), 1, &Cancel::new());
        assert_eq!(batch.written, 0);
        // It has taken up all it was told: only its start is left.
        until("its messages", || second.0.pending.left().messages == 1);
        assert!(second.shut() && !second.takes(&[2; 32]));
        assert!(!second.busy() && second.used() == 0 && second.in_use().is_none());
        assert!(!second.has(&old.key) && !second.known(&old.key) && !second.free(&old.key));
        assert!(second.read(&old.key, (2048, 2048), 4).is_none());
        assert_eq!(second.ppi_k(&[1; 32], 0xab, 1, 72, 4), None);
        assert_eq!(second.cells_k1(&StoredLevel::of(&old.key)).len(), 0);
        assert!(second.finish(Instant::now(), Instant::now()), "at once");

        let third = own(&folder, FAR, || {});
        third.clear();
        let far = Instant::now() + FAR;
        assert!(third.finish(far, far));
        returns("the third's drop", move || drop(third));
        assert!(!marker(&first.0.root).exists(), "no marker");
        first.settle();
        assert_eq!(names(&document), files, "the first's");
        assert!(!document_folder(&first, 2).exists(), "nothing written");
        assert!(first.has(&old.key) && woken.load(Ordering::SeqCst) == 0);

        drop(first);
        second.settle();
        until("the wake", || woken.load(Ordering::SeqCst) == 1);
        assert!(!second.shut() && second.takes(&[2; 32]));
        assert!(!document.exists(), "the closed document's");
        second.write(Arc::clone(&new), Arc::default(), 4);
        second.settle();
        assert!(second.has(&new.key));
        assert_eq!(second.in_use(), Some(on_disk(&second).0));
        assert_eq!(woken.load(Ordering::SeqCst), 1);
        drop(second);
        fs::remove_dir_all(&folder).ok();
    }

    /// a quit waits for a removal that takes long neither at the end's wait, though the places
    /// next to files have a far end, nor at the drop of the program's store; a Clear asked meanwhile
    /// has its marker, and the next start removes the files.
    #[test]
    fn a_slow_removal_holds_no_quit() {
        let folder = folder("slow-removal");
        let store = own(&folder, Duration::from_millis(20), || {});
        store.keep(open(&[1]), DiskPlace::System, true);
        let files = four(&store);
        let (shared, document) = (Arc::clone(&store.0.shared), document_folder(&store, 1));
        shared.stall.on.store(true, Ordering::SeqCst);
        store.keep(HashSet::new(), DiskPlace::System, true);
        until("the removal", || shared.stall.there.load(Ordering::SeqCst));
        store.clear();
        let ends = store.clone();
        let done = returns("finish", move || {
            let now = Instant::now();
            ends.finish(
                now + Duration::from_secs(60),
                now + Duration::from_millis(20),
            )
        });
        assert!(!done, "files are left");
        until("the marker of the Clear", || marker(&shared.root).exists());
        returns("the last handle's drop", move || drop(store));
        assert!(shared.alive.load(Ordering::SeqCst), "the thread is let go");
        assert_eq!(names(&document), files);

        shared.stall.on.store(false, Ordering::SeqCst);
        until("the thread's end", || !shared.alive.load(Ordering::SeqCst));
        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        store.settle();
        assert_eq!(names(&store.0.root), [] as [PathBuf; 0]);
        fs::remove_dir_all(&folder).ok();
    }

    /// a start over the bound comes to the gate before its first file.
    #[test]
    fn the_start_s_eviction_holds_no_quit() {
        let folder = folder("start-eviction");
        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        let files = four(&store);
        let document = document_folder(&store, 1);
        drop(store);
        let store = one_by_one(&folder, BOUND_PER_FILE, |shared| shared.gate.set(true));
        held(&store);
        assert_eq!(names(&document), files, "no file before the gate");
        returns("the last handle's drop", move || drop(store));
        assert_eq!(names(&document), files);
        fs::remove_dir_all(&folder).ok();
    }

    /// a Clear cut short by a quit is the next start's, wherever the thread was; no old file
    /// answers meanwhile. One asked while the start's sweep runs is not lost.
    #[test]
    fn a_clear_outlives_a_quit() {
        let folder = folder("clear-quit");
        let tile = tile_of(1, 0);
        let k = |store: &TileStore| store.ppi_k(&[1; 32], 0xab, 1, 72, 4);
        let read = |store: &TileStore| store.read(&tile.key, (2048, 2048), 4).map(|(tile, _)| tile);
        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        let files = four(&store);
        let (root, document) = (store.0.root.clone(), document_folder(&store, 1));
        assert_eq!(read(&store).as_ref(), Some(&*tile));
        assert!(store.has(&tile.key) && k(&store) == Some(1));
        store.settle();

        store.0.gate.set(true);
        store.clear();
        held(&store);
        assert!(read(&store).is_none(), "an old tile is read");
        assert!(!store.has(&tile.key), "an old tile is told");
        assert_eq!(k(&store), None, "an old record is read");
        assert!(marker(&root).exists(), "the marker, at the taking up");
        returns("the last handle's drop", move || drop(store));
        assert_eq!(names(&document), files, "nothing went before the gate");

        let gone = |store: &TileStore| {
            let waited = store.clone();
            returns("settle", move || waited.settle());
            assert_eq!(names(&root), [] as [PathBuf; 0]);
            assert_eq!(store.used(), 0);
        };
        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        gone(&store);

        four(&store);
        store.0.gate.set(true);
        store.write(tile_of(2, 0), Arc::default(), 4);
        held(&store);
        store.clear();
        assert!(!marker(&root).exists());
        returns("the last handle's drop", move || drop(store));
        assert!(marker(&root).exists(), "the marker, on the way out");
        gone(&TileStore::open(&folder, TILE_DISK_BYTES).unwrap());

        let store = TileStore::open(&folder, TILE_DISK_BYTES).unwrap();
        four(&store);
        drop(store);
        let store = one_by_one(&folder, TILE_DISK_BYTES, |shared| {
            *shared.generation.get_mut() += 1;
        });
        gone(&store);
        store.write(Arc::clone(&tile), Arc::default(), 4);
        store.settle();
        assert_eq!(read(&store).as_ref(), Some(&*tile), "written after it");
        fs::remove_dir_all(&folder).ok();
    }

    /// a tile written while files go stays, with a record of its own, though its path is
    /// among those to go: for a bound, for a Clear, and while the folder's records are looked at.
    #[test]
    fn a_tile_written_while_files_go_stays() {
        let at = |ppi: u32, k: u8, column: u32| {
            let tile = (*tile_of(1, column)).clone();
            let key = TileKey { ppi, k, ..tile.key };
            Arc::new(Tile { key, ..tile })
        };
        let write = |store: &TileStore, tile: &Arc<Tile>| {
            store.write(Arc::clone(tile), Arc::default(), 4);
        };
        let alone = |store: &TileStore, tile: &Arc<Tile>| {
            store.0.gate.set(false);
            store.settle();
            let read = store.read(&tile.key, (2048, 2048), 4).map(|(tile, _)| tile);
            assert_eq!(read.as_ref(), Some(&**tile), "the new tile");
            assert_eq!(files(store), [store.0.path(&tile.key)], "the others went");
            assert_eq!(store.used(), on_disk(store).0);
            store.settle();
        };

        // The tile's old file goes last by the bound's list.
        let folder = folder("written-meanwhile");
        let store = one_by_one(&folder, TILE_DISK_BYTES, |_| {});
        four(&store);
        store.0.gate.set(true);
        store.set_bound(BOUND_PER_FILE);
        held(&store);
        let tile = tile_of(1, 2);
        write(&store, &tile);
        step(&store);
        step(&store);
        alone(&store, &tile);

        // The first slices of a Clear take names alone.
        store.set_bound(TILE_DISK_BYTES);
        four(&store);
        write(&store, &at(144, 1, 0));
        store.settle();
        let record = document_folder(&store, 1).join(record_name());
        fs::write(&record, [2]).unwrap();
        store.0.gate.set(true);
        store.clear();
        held(&store);
        let tile = tile_of(1, 0);
        write(&store, &tile);
        store.keep(open(&[1, 2]), DiskPlace::System, false);
        step(&store);
        step(&store);
        assert_eq!(store.used(), on_disk(&store).0);
        let page = ([1; 32], 0xab, 1);
        assert_eq!(store.finest_k1(page), None);
        assert_eq!(store.levels_k1(page, 1, 4800), []);
        let cells = store.cells_k1(&StoredLevel::of(&tile.key));
        assert_eq!(cells, HashSet::from([(0, 0)]), "written since");
        alone(&store, &tile);
        let k = || store.ppi_k(&[1; 32], 0xab, 1, 72, 4);
        assert_eq!(k(), Some(1), "the old record is not kept");
        assert_eq!(names(&document_folder(&store, 1)).len(), 2);

        // Its ppi has no tile left when the pass over the folder begins.
        for column in 0..2 {
            write(&store, &at(144, 1, column));
        }
        store.settle();
        store.0.gate.set(true);
        store.set_bound(2 * BOUND_PER_FILE);
        held(&store);
        step(&store);
        assert!(!store.has(&tile.key) && record.exists());
        step(&store);
        write(&store, &at(72, 4, 5));
        store.0.gate.set(false);
        store.settle();
        assert_eq!(k(), Some(4), "the new tile's record");
        assert_eq!(store.used(), on_disk(&store).0);
        fs::remove_dir_all(&folder).ok();
    }

    /// what follows a message, from the unhandled ones and what the disk holds.
    #[test]
    fn what_goes_after_a_message() {
        let bound = 4 * BOUND_PER_FILE;
        let wrote = (2 * BLOCK, 1);
        let rows = [
            (QUEUE / 2, (bound + 1, 5), wrote, After::Slice),
            (0, (0, 0), (0, 0), After::Slice),
            (QUEUE / 2 + 1, (bound, 4), wrote, After::Nothing),
            (
                QUEUE / 2 + 1,
                (bound + 1, 4),
                wrote,
                After::Remove(2 * BLOCK, 0),
            ),
            (QUEUE / 2 + 1, (bound, 5), wrote, After::Remove(0, 1)),
            (QUEUE, (bound + 1, 5), wrote, After::Remove(2 * BLOCK, 1)),
            (QUEUE, (bound + 1, 5), (0, 0), After::Nothing),
        ];
        for (unhandled, held, wrote, after) in rows {
            let told = after_message(unhandled, held, wrote, bound);
            assert_eq!(told, after, "{unhandled} unhandled, {held:?} held");
        }
    }
}
