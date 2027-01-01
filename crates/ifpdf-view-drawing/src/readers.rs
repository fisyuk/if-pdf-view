//! The readers of the tiles next to a file: threads that
//! read there while the engine draws, so that no job a page waits for waits for a slow share. A
//! [`crate::lookup`] hands them the cells it lacks; what they read goes to the memory cache, and a
//! call of the engine that has nothing left to draw ends ([`crate::render_awaiting`]).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::store::{Reading, k_name};
use crate::tiles::{FarCache, PpiKey, Tile, TileCache, TileKey};
use crate::work::Budget;

/// The cells that wait, at most; the oldest questions lose theirs first.
const MOST_WAITING: usize = 2048;
/// How long a wait for the readers, or for the names of a place, goes on without a look at its stop.
pub(crate) const STEP: Duration = Duration::from_millis(2);

type Cell = (u32, u32);

/// Whose tiles a question is after: a ppi of a page under options and a ceiling, for a quick
/// request or a full one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Of {
    pub ppi: PpiKey,
    pub quick: bool,
}

/// What a question asks of each of its cells.
#[derive(Debug)]
pub(crate) struct Shape {
    pub of: Of,
    /// The options its notes are kept under.
    pub noted: u64,
    pub raster: (u32, u32),
    /// The document under other profiles.
    pub others: Vec<Under>,
}

/// A document under another profile than a question's.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Under {
    /// The options of its tiles, and those of its notes.
    pub options: u64,
    pub noted: u64,
    /// Its plates are made by the same profile as the question's: each tile serves both, not the free
    /// ones alone.
    pub same_plates: bool,
}

impl Shape {
    fn key(&self, options: u64, k: u8, (column, row): Cell) -> TileKey {
        let (hash, _, page, ppi, _) = self.of.ppi;
        TileKey {
            hash,
            options,
            page,
            ppi,
            k,
            column,
            row,
        }
    }

    /// The key of the ppi's k under `options`.
    fn ppi_of(&self, options: u64) -> PpiKey {
        let (hash, _, page, ppi, ceiling) = self.of.ppi;
        (hash, options, page, ppi, ceiling)
    }
}

/// One look-up's cells, or a ppi's record alone, without cells.
struct Question {
    shape: Arc<Shape>,
    cells: VecDeque<Cell>,
}

/// What a call waits for ([`Readers::watch`]).
struct Watch {
    id: u64,
    of: Of,
    wanted: HashSet<Cell>,
    /// Held from their arrival, so that no eviction takes one.
    came: HashMap<Cell, Arc<Tile>>,
}

#[derive(Default)]
struct State {
    /// The last question last: it goes first.
    asked: Vec<Question>,
    /// The cells and the records in a reader's hands.
    cells: HashSet<(Of, Cell)>,
    records: HashSet<PpiKey>,
    watches: Vec<Watch>,
    /// The number of the last watch.
    last: u64,
    threads: usize,
    /// One of the threads waits for the names of a place.
    waits: bool,
}

#[derive(Default)]
struct Desk {
    state: Mutex<State>,
    /// A tile came, or a question ended.
    came: Condvar,
}

impl Desk {
    /// The lock under which nothing of a place is touched. The cache's locks and the names' are taken
    /// inside it, never the other way.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The readers of a cache's store; a clone shares them.
#[derive(Clone, Default)]
pub(crate) struct Readers(Arc<Desk>);

/// One operation on a place.
enum Job {
    Record {
        place: Reading,
        ppi: PpiKey,
        name: String,
    },
    Tile {
        place: Reading,
        key: TileKey,
        cell: Cell,
        shape: Arc<Shape>,
    },
    /// The tiles of a cell under other profiles: the first that serves the question's too is read.
    Free {
        tiles: Vec<(Reading, TileKey, Under)>,
        cell: Cell,
        shape: Arc<Shape>,
    },
}

/// What a reader does next.
enum Next {
    Do(Box<Job>),
    /// Names are still coming.
    Wait,
    End,
}

/// What the names and memory say of a cell.
enum Plan {
    Read(Box<Job>),
    Came(Arc<Tile>),
    /// Another reader has its record in hand, or its names are coming.
    Later {
        names: bool,
    },
    /// It lies nowhere.
    None,
}

impl Readers {
    /// Asks for `cells` of `shape`, or, without cells, for the record of its ppi alone; those the places
    /// next to the file do not have by the names known are let be.
    pub fn ask(&self, cache: &TileCache, shape: Shape, cells: &[Cell]) {
        let Some(store) = cache.store() else { return };
        let places = store.beside(&shape.of.ppi.0);
        if places.is_empty() {
            return;
        }
        let coming = places.iter().any(|place| place.coming(&shape.of.ppi.0));
        let mut there: VecDeque<Cell> = if coming {
            cells.iter().copied().collect()
        } else {
            let candidates = candidates(cache, &shape);
            (cells.iter().copied())
                .filter(|cell| {
                    candidates.iter().any(|&(options, k)| {
                        let key = shape.key(options, k, *cell);
                        places.iter().any(|place| place.has(&key))
                    })
                })
                .collect()
        };
        if there.is_empty() && !cells.is_empty() {
            return;
        }
        let shape = Arc::new(shape);
        let mut state = self.0.lock();
        there.retain(|cell| !state.cells.contains(&(shape.of, *cell)));
        let mut same = state.asked.iter().position(|one| one.shape.of == shape.of);
        if cells.is_empty() && same.is_some() {
            return;
        }
        // The same cells asked anew go to the front with their question.
        if let Some(at) = same.take() {
            let asked: HashSet<Cell> = there.iter().copied().collect();
            let old = state.asked.remove(at);
            there.extend(old.cells.into_iter().filter(|cell| !asked.contains(cell)));
        }
        state.asked.push(Question {
            shape,
            cells: there,
        });
        let mut over = (state.asked.iter().map(|one| one.cells.len()).sum::<usize>())
            .saturating_sub(MOST_WAITING);
        while over > 0
            && let Some(oldest) = state.asked.first_mut()
        {
            let left = oldest.cells.len().saturating_sub(over);
            over -= oldest.cells.len() - left;
            oldest.cells.truncate(left);
            if left == 0 {
                state.asked.remove(0);
            }
        }
        self.0.came.notify_all();
        self.hire(&mut state, cache);
    }

    /// Whether the record of `ppi` may still come.
    pub fn seeks(&self, ppi: PpiKey) -> bool {
        let state = self.0.lock();
        let of = Of { ppi, quick: false };
        state.records.contains(&ppi) || state.asked.iter().any(|one| one.shape.of == of)
    }

    /// Drops what was asked of the document `hash`.
    pub fn forget(&self, hash: &[u8; 32]) {
        let mut state = self.0.lock();
        state.asked.retain(|one| one.shape.of.ppi.0 != *hash);
        self.0.came.notify_all();
    }

    /// One reader more, where there is room for one. Outside the engine's budget: mostly it waits.
    fn hire(&self, state: &mut State, cache: &TileCache) {
        if state.threads >= Budget::process().threads().div_ceil(2) {
            return;
        }
        let (readers, far) = (self.clone(), cache.far());
        let started = std::thread::Builder::new()
            .name("tile reader".to_string())
            .spawn(move || readers.run(&far));
        match started {
            Ok(_) => state.threads += 1,
            Err(error) if state.threads == 0 => {
                tracing::warn!(%error, "no tiles are read next to a file: no thread started");
                state.asked.clear();
                self.0.came.notify_all();
            }
            Err(_) => {}
        }
    }

    /// A reader's life. It holds the cache for moments, never while it reads: the last handle's drop
    /// stays with whoever owns the cache.
    fn run(&self, far: &FarCache) {
        let mut waited = false;
        loop {
            let next = far.near().map_or(Next::End, |cache| {
                let mut state = self.0.lock();
                if std::mem::take(&mut waited) {
                    state.waits = false;
                }
                let next = self.next(&mut state, &cache);
                match &next {
                    Next::Do(_) if !state.asked.is_empty() => self.hire(&mut state, &cache),
                    Next::Do(_) => {}
                    Next::Wait if !state.waits => (state.waits, waited) = (true, true),
                    Next::Wait | Next::End => {
                        state.threads -= 1;
                        return Next::End;
                    }
                }
                next
            });
            match next {
                Next::Do(job) => self.read(*job, far),
                Next::Wait => std::thread::sleep(STEP),
                Next::End => return,
            }
        }
    }

    /// The next operation, of the last question first, by memory and the names alone.
    fn next(&self, state: &mut State, cache: &TileCache) -> Next {
        let Some(store) = cache.store() else {
            return Next::End;
        };
        let mut asked = std::mem::take(&mut state.asked);
        let (mut left, mut job, mut waits) = (VecDeque::new(), None, false);
        while let Some(mut question) = asked.pop() {
            if job.is_some() {
                left.push_front(question);
                continue;
            }
            let shape = Arc::clone(&question.shape);
            let places = store.beside(&shape.of.ppi.0);
            if places.is_empty() {
                continue;
            }
            if question.cells.is_empty() {
                // A record alone.
                match k_beside(state, cache, &places, shape.of.ppi) {
                    Err(Plan::Read(read)) => job = Some(read),
                    Err(Plan::Later { names }) => waits |= names,
                    _ => continue,
                }
                left.push_front(question);
                continue;
            }
            let mut later = VecDeque::new();
            while job.is_none()
                && let Some(cell) = question.cells.pop_front()
            {
                match plan(state, cache, &places, &shape, cell) {
                    Plan::Read(read) => {
                        // The cell of a record waits for its answer.
                        if matches!(*read, Job::Record { .. }) {
                            question.cells.push_front(cell);
                        } else {
                            state.cells.insert((shape.of, cell));
                        }
                        job = Some(read);
                    }
                    Plan::Came(tile) => deliver(state, shape.of, cell, &tile),
                    Plan::Later { names } => {
                        waits |= names;
                        later.push_back(cell);
                    }
                    Plan::None => {}
                }
            }
            later.append(&mut question.cells);
            question.cells = later;
            if !question.cells.is_empty() {
                left.push_front(question);
            }
        }
        state.asked = left.into();
        self.0.came.notify_all();
        if let Some(job) = job {
            if let Job::Record { ppi, .. } = &*job {
                state.records.insert(*ppi);
            }
            return Next::Do(job);
        }
        if waits { Next::Wait } else { Next::End }
    }

    /// Does `job` and takes in what it gave.
    fn read(&self, job: Job, far: &FarCache) {
        match job {
            Job::Record { place, ppi, name } => {
                let k = place.read_k(&ppi.0, &name, ppi.4);
                if let (Some(k), Some(cache)) = (k, far.near()) {
                    cache.keep_k(ppi, k);
                }
                self.0.lock().records.remove(&ppi);
                self.0.came.notify_all();
            }
            Job::Tile {
                place,
                key,
                cell,
                shape,
            } => {
                let read = place.read(&key, shape.raster);
                let good = place.has(&key);
                let Some(cache) = far.near() else { return };
                let tile = read.filter(|_| good).map(|(tile, notes)| {
                    cache.counts_beside();
                    let (hash, _, page, ..) = shape.of.ppi;
                    // No picture without its notes.
                    cache.merge_notes((hash, shape.noted, page), &notes);
                    cache.put(tile)
                });
                // A file that was broken left the names: another place or profile may have the cell.
                let again = tile.is_none() && !good;
                if again && let Some(tile) = cache.peek(&key) {
                    let page = (shape.of.ppi.0, shape.noted, shape.of.ppi.2);
                    let notes = cache.merge_notes(page, &Default::default());
                    place.write_again(tile, notes, shape.of.ppi.4);
                }
                self.end(&shape, cell, tile.as_ref(), again);
            }
            Job::Free { tiles, cell, shape } => {
                let read = tiles.into_iter().find_map(|(place, key, under)| {
                    let serves = under.same_plates || place.free(&key) == Some(true);
                    let read = serves.then(|| place.read(&key, shape.raster)).flatten()?;
                    let serves = under.same_plates || read.0.free;
                    (serves && place.has(&key)).then_some((read, under.noted))
                });
                let Some(cache) = far.near() else { return };
                let tile = read.and_then(|((tile, notes), noted)| {
                    cache.counts_beside();
                    cache.take_beside(&shape, tile, (&notes, noted))
                });
                self.end(&shape, cell, tile.as_ref(), false);
            }
        }
    }

    /// The cell a reader had in hand has `tile`, or goes back to its question, or is given up.
    fn end(&self, shape: &Arc<Shape>, cell: Cell, tile: Option<&Arc<Tile>>, again: bool) {
        let mut state = self.0.lock();
        state.cells.remove(&(shape.of, cell));
        if let Some(tile) = tile {
            deliver(&mut state, shape.of, cell, tile);
        } else if again {
            match (state.asked.iter_mut()).find(|one| one.shape.of == shape.of) {
                Some(same) => same.cells.push_front(cell),
                None => state.asked.push(Question {
                    shape: Arc::clone(shape),
                    cells: VecDeque::from([cell]),
                }),
            }
        }
        self.0.came.notify_all();
    }

    /// Waits for `cells` of `of` on behalf of one call.
    pub fn watch(&self, of: Of, cells: impl Iterator<Item = Cell>) -> Waiting {
        let mut state = self.0.lock();
        state.last += 1;
        let id = state.last;
        state.watches.push(Watch {
            id,
            of,
            wanted: cells.collect(),
            came: HashMap::new(),
        });
        Waiting {
            desk: Arc::clone(&self.0),
            id,
        }
    }
}

/// A call's wait for its cells; its drop ends it.
pub(crate) struct Waiting {
    desk: Arc<Desk>,
    id: u64,
}

impl Waiting {
    /// `tile` of `cell` was in memory already.
    pub fn has(&self, cell: Cell, tile: Arc<Tile>) {
        let mut state = self.desk.lock();
        if let Some(watch) = state.watches.iter_mut().find(|one| one.id == self.id) {
            watch.came.insert(cell, tile);
        }
    }

    /// Whether each cell that has not come may still come.
    pub fn may_come(&self) -> bool {
        let state = self.desk.lock();
        let Some(watch) = state.watches.iter().find(|one| one.id == self.id) else {
            return false;
        };
        let mut hands: HashSet<Cell> = (state.cells.iter())
            .filter(|(of, _)| *of == watch.of)
            .map(|(_, cell)| *cell)
            .collect();
        if let Some(asked) = state.asked.iter().find(|one| one.shape.of == watch.of) {
            hands.extend(&asked.cells);
        }
        (watch.wanted.iter()).all(|cell| watch.came.contains_key(cell) || hands.contains(cell))
    }

    /// The tiles that have come.
    pub fn tiles(&self) -> HashMap<Cell, Arc<Tile>> {
        let state = self.desk.lock();
        let watch = state.watches.iter().find(|one| one.id == self.id);
        watch.map(|watch| watch.came.clone()).unwrap_or_default()
    }

    /// Whether every cell has come.
    pub fn all_came(&self) -> bool {
        all_came(&self.desk.lock(), self.id)
    }

    /// Calls `ends` once every cell has come or `stopped` says so, looking every [`STEP`]; returns as
    /// soon as `over` says so, too ([`Waiting::wake`]).
    pub fn until(&self, stopped: impl Fn() -> bool, over: impl Fn() -> bool, ends: impl Fn()) {
        let mut state = self.desk.lock();
        while !over() {
            if stopped() || all_came(&state, self.id) {
                ends();
                return;
            }
            let waited = self.desk.came.wait_timeout(state, STEP);
            state = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// Wakes [`Waiting::until`].
    pub fn wake(&self) {
        let _state = self.desk.lock();
        self.desk.came.notify_all();
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let mut state = self.desk.lock();
        let at = state.watches.iter().position(|one| one.id == self.id);
        let watch = at.map(|at| state.watches.swap_remove(at));
        drop(state);
        // Its tiles may be the last handles of evicted ones.
        drop(watch);
    }
}

fn all_came(state: &State, id: u64) -> bool {
    let watch = state.watches.iter().find(|one| one.id == id);
    watch.is_some_and(|watch| (watch.wanted.iter()).all(|cell| watch.came.contains_key(cell)))
}

/// Gives `tile` to the calls that wait for `cell`.
fn deliver(state: &mut State, of: Of, cell: Cell, tile: &Arc<Tile>) {
    for watch in &mut state.watches {
        if watch.of == of && watch.wanted.contains(&cell) {
            watch.came.insert(cell, Arc::clone(tile));
        }
    }
}

/// The options and the k's under which a tile of `shape` may lie, as far as memory knows.
fn candidates(cache: &TileCache, shape: &Shape) -> Vec<(u64, u8)> {
    let (_, own, _, _, ceiling) = shape.of.ppi;
    let full = |options: u64| match cache.memory_k(shape.ppi_of(options)) {
        Some(k) => vec![k],
        None => [1, 2, 4].into_iter().filter(|k| *k <= ceiling).collect(),
    };
    let mut all: Vec<(u64, u8)> = full(own).into_iter().map(|k| (own, k)).collect();
    if shape.of.quick {
        all.push((own, 1));
    }
    for &Under { options, .. } in &shape.others {
        match shape.of.quick {
            true => all.push((options, 1)),
            false => all.extend(full(options).into_iter().map(|k| (options, k))),
        }
    }
    all
}

/// The k of `ppi`: memory's, else that of a record next to the file. A record the names hold is read
/// once, though memory knows a k, for what is written there goes by it; while it is not known the
/// answer is what comes first.
fn k_beside(
    state: &State,
    cache: &TileCache,
    places: &[Reading],
    ppi: PpiKey,
) -> Result<Option<u8>, Plan> {
    let (hash, options, page, of, ceiling) = ppi;
    let Some(name) = k_name(options, page, of, ceiling) else {
        return Ok(Some(1));
    };
    let mut k = cache.memory_k(ppi);
    let mut names = false;
    for place in places {
        match place.known_k(&hash, &name) {
            Some(known) => k = Some(cache.keep_k(ppi, known)),
            None if !place.has_name(&hash, &name) => names |= place.coming(&hash),
            None if state.records.contains(&ppi) => return Err(Plan::Later { names: false }),
            None => {
                return Err(Plan::Read(Box::new(Job::Record {
                    place: place.clone(),
                    ppi,
                    name,
                })));
            }
        }
    }
    match k {
        None if names => Err(Plan::Later { names }),
        k => Ok(k),
    }
}

/// What to do for `cell`.
fn plan(
    state: &State,
    cache: &TileCache,
    places: &[Reading],
    shape: &Arc<Shape>,
    cell: Cell,
) -> Plan {
    let (quick, own) = (shape.of.quick, shape.of.ppi.1);
    let k = match k_beside(state, cache, places, shape.of.ppi) {
        Ok(k) => k,
        // A quick request is well served by k 1.
        Err(Plan::Later { names: true }) if quick => None,
        Err(plan) => return plan,
    };
    let mut keys: Vec<TileKey> = k.map(|k| shape.key(own, k, cell)).into_iter().collect();
    if quick && k != Some(1) {
        keys.push(shape.key(own, 1, cell));
    }
    if let Some(tile) = keys.iter().find_map(|key| cache.peek(key)) {
        return Plan::Came(tile);
    }
    for key in &keys {
        if let Some(place) = places.iter().find(|place| place.has(key)) {
            return Plan::Read(Box::new(Job::Tile {
                place: place.clone(),
                key: *key,
                cell,
                shape: Arc::clone(shape),
            }));
        }
    }
    let mut tiles = Vec::new();
    for under in &shape.others {
        let of = match quick {
            true => Some(1),
            false => match k_beside(state, cache, places, shape.ppi_of(under.options)) {
                Ok(of) => of.filter(|of| k.is_none_or(|k| k == *of)),
                Err(plan) => return plan,
            },
        };
        let Some(key) = of.map(|of| shape.key(under.options, of, cell)) else {
            continue;
        };
        let there = places.iter().filter(|place| place.has(&key));
        tiles.extend(there.map(|place| (place.clone(), key, *under)));
    }
    let hash = &shape.of.ppi.0;
    if !tiles.is_empty() {
        Plan::Read(Box::new(Job::Free {
            tiles,
            cell,
            shape: Arc::clone(shape),
        }))
    } else if places.iter().any(|place| place.coming(hash)) {
        Plan::Later { names: true }
    } else {
        Plan::None
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use ifpdf_host::Cancel;
    use ifpdf_view_document::Document;

    use super::*;
    use crate::store::beside_tests::{
        file_of, job, look_held, opened_as, plain, returns, stall, until,
    };
    use crate::store::{DiskPlace, TileStore};
    use crate::tiles::tests::{Counting, document, need};
    use crate::tiles::{Drawn, Drew, PlatesRequest, render_awaiting};
    use crate::{
        Composite, DrawError, OwnColor, PageNotes, Render, ShownInks, WideColor, fetch, finer,
        lookup, quick_first, render_around, render_map, render_missing,
    };

    const ROW: [Cell; 3] = [(0, 0), (1, 0), (2, 0)];

    /// [`Counting`] whose call asks `goes` first, with its own stop: `false` ends it as canceled.
    struct Gated<G: Fn(&Cancel) -> bool + Send + Sync> {
        inner: Counting,
        goes: G,
    }

    impl<G: Fn(&Cancel) -> bool + Send + Sync> Gated<G> {
        fn new(goes: G) -> Gated<G> {
            Gated {
                inner: Counting::new(1),
                goes,
            }
        }
    }

    impl<G: Fn(&Cancel) -> bool + Send + Sync> Render for Gated<G> {
        fn plates_noted(
            &self,
            document: &Document,
            request: &PlatesRequest,
        ) -> Result<(Vec<Tile>, PageNotes), DrawError> {
            Ok((self.plates(document, request)?, PageNotes::default()))
        }

        fn plates(
            &self,
            document: &Document,
            request: &PlatesRequest,
        ) -> Result<Vec<Tile>, DrawError> {
            match (self.goes)(&request.cancel) {
                true => self.inner.plates(document, request),
                false => Err(DrawError::Canceled),
            }
        }

        fn composite(
            &self,
            document: &Document,
            tile: &Tile,
            shown: &ShownInks,
        ) -> Result<Composite<u16>, DrawError> {
            self.inner.composite(document, tile, shown)
        }

        fn tints(&self, document: &Document, of: [u16; 4]) -> Result<OwnColor, DrawError> {
            self.inner.tints(document, of)
        }

        fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
            self.inner.from_lab(lab)
        }

        fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
            self.inner.to_lab(color)
        }

        fn size(&self, document: &Document, page: usize) -> Result<[f64; 2], DrawError> {
            self.inner.size(document, page)
        }

        fn raster(
            &self,
            document: &Document,
            page: usize,
            ppi: u32,
        ) -> Result<(u32, u32), DrawError> {
            self.inner.raster(document, page, ppi)
        }
    }

    fn key(document: &Document, column: u32) -> TileKey {
        TileKey {
            hash: document.hash(),
            options: Drawn::default().options(),
            page: 1,
            ppi: 72,
            k: 4,
            column,
            row: 0,
        }
    }

    /// Waits for the stop of a call, which must come.
    fn stopped(stop: &Cancel) -> bool {
        until("the call's stop", || crate::canceled(stop));
        false
    }

    /// The three tiles of [`ROW`] next to a PDF, drawn by another View, and a cache that opened the PDF
    /// after `change` of what lies there, its place held.
    struct Bench {
        folder: PathBuf,
        pdf: PathBuf,
        document: Document,
        cache: TileCache,
    }

    impl Bench {
        fn new(
            name: &str,
            place: DiskPlace,
            change: impl FnOnce(&Path, &TileCache, &Document),
        ) -> Bench {
            let (folder, pdf) = job(name);
            let document = document(1);
            let first = plain(&folder.join("first"));
            opened_as(&first, &pdf, document.hash(), DiskPlace::Beside);
            let cache = TileCache::new(1 << 30, Some(first.clone()));
            fetch(&cache, &Counting::new(1), &document, &need(0, 0, 3, 1)).unwrap();
            first.settle();
            change(&pdf, &cache, &document);
            first.settle();
            drop((cache, first));
            let store = plain(&folder.join("system"));
            opened_as(&store, &pdf, document.hash(), place);
            store.settle();
            stall(&store, &pdf, true);
            Bench {
                folder,
                pdf,
                document,
                cache: TileCache::new(1 << 30, Some(store)),
            }
        }

        fn store(&self) -> &TileStore {
            self.cache.store().expect("a store")
        }

        fn let_go(&self) {
            stall(self.store(), &self.pdf, false);
        }

        /// A look-up of `row`, which finds nothing and asks the readers, then one call for it all.
        fn draw(
            &self,
            render: &dyn Render,
            request: &PlatesRequest,
            row: &[Cell],
        ) -> Result<Drew, DrawError> {
            let found = lookup(&self.cache, render, &self.document, request, row, None).unwrap();
            assert_eq!(found.1, row, "nobody waits for the place");
            render_awaiting(&self.cache, render, &self.document, request, row, row)
        }

        fn end(self) {
            self.let_go();
            std::fs::remove_dir_all(&self.folder).ok();
        }
    }

    /// Nothing a page waits for asks a place that never answers, its limit a minute away; the map, for
    /// which no page waits, ends at its stop.
    #[test]
    fn a_place_that_never_answers_holds_nobody() {
        let bench = Bench::new("never-answers", DiskPlace::System, |_, _, _| {});
        let (cache, file) = (bench.cache.clone(), bench.document.clone());
        returns("a job", move || {
            let render = Counting::new(1);
            let map = need(0, 0, 3, 1);
            let stop = map.cancel.clone();
            let canceler = std::thread::spawn(move || {
                std::thread::sleep(STEP * 5);
                stop.cancel();
            });
            let map = render_map(&cache, &render, &file, &map, &ROW, (1, 0, 1 << 30));
            assert!(matches!(map, Err(DrawError::Canceled)), "the map");
            canceler.join().unwrap();
            assert_eq!(render.calls(), 0, "no call while the record may come");

            let full = need(0, 0, 3, 1);
            let quick = PlatesRequest {
                max_k: 1,
                ..full.clone()
            };
            let mut other = full.clone();
            other.drawn.output = Some([9; 32]);
            for request in [&full, &quick, &other] {
                let (found, missing) = lookup(&cache, &render, &file, request, &ROW, None).unwrap();
                assert!(found.is_empty() && missing == ROW);
                assert!(quick_first(&cache, &file, request, &ROW, None));
            }
            let around = render_around(&cache, &render, &file, &full, &ROW, (1, 1 << 30));
            around.unwrap();
            let drawn = full.drawn.clone();
            finer(
                &cache,
                &render,
                &file,
                (1, 36),
                &drawn,
                (4, false),
                (&ROW, 3),
            )
            .unwrap();
            for request in [&full, &quick, &other] {
                let (tiles, _) = render_missing(&cache, &render, &file, request, &ROW).unwrap();
                assert_eq!(tiles.len(), 3, "the engine's");
            }
        });
        bench.end();
    }

    /// A call ends by the tiles that come while it runs, and is none for the counts; its request can be
    /// drawn with again. The job's own stop ends it too, whatever the place does.
    #[test]
    fn a_call_ends_by_the_tiles_that_come_or_by_the_job() {
        let bench = Bench::new("call-ends", DiskPlace::System, |_, _, _| {});
        let request = need(0, 0, 3, 1);
        let job = request.cancel.clone();
        let render = Gated::new(|stop: &Cancel| {
            assert!(!crate::canceled(stop));
            job.cancel();
            stopped(stop)
        });
        let drew = bench.draw(&render, &request, &ROW);
        assert!(matches!(drew, Err(DrawError::Canceled)), "the job's stop");

        let request = need(0, 0, 3, 1);
        let render = Gated::new(|stop: &Cancel| {
            bench.let_go();
            stopped(stop)
        });
        let drew = bench.draw(&render, &request, &ROW).unwrap();
        assert!(drew.ended && drew.call.is_none());
        assert_eq!((drew.tiles.len(), drew.came), (3, 3));
        assert_eq!(bench.store().reads(), 3);
        assert!(!crate::canceled(&request.cancel));
        let render = Counting::new(1);
        let all = render_awaiting(&bench.cache, &render, &bench.document, &request, &ROW, &ROW);
        let all = all.unwrap();
        assert!(all.came == 3 && all.call.is_none() && !all.ended, "no call");
        let other = [(3, 0)];
        let drew = render_awaiting(
            &bench.cache,
            &render,
            &bench.document,
            &request,
            &other,
            &other,
        );
        assert_eq!(drew.unwrap().call.as_deref(), Some(&other[..]));
        assert_eq!(render.calls(), 1);
        bench.end();
    }

    /// Where one awaited cell does not come the call goes on and its tile is the engine's: the file is
    /// not there, or is broken, and then it is written again whole, or it is a free tile of another
    /// profile with a spot ink whose colors are not known under this one.
    #[test]
    fn a_call_goes_on_for_a_tile_that_does_not_come() {
        for case in ["absent", "broken", "passed by", "spot"] {
            let mut request = need(0, 0, 3, 1);
            let mut row = ROW.to_vec();
            let mut whole = Vec::new();
            let change = |pdf: &Path, cache: &TileCache, file: &Document| {
                let last = file_of(pdf, &key(file, 2));
                whole = std::fs::read(&last).unwrap();
                match case {
                    "absent" => std::fs::remove_file(last).unwrap(),
                    "broken" | "passed by" => std::fs::write(last, [1; 100]).unwrap(),
                    _ => {
                        row = ROW.map(|(column, _)| (column, 1)).to_vec();
                        request = need(0, 1, 3, 1);
                        let mut render = Counting::new(1);
                        render.free = true;
                        fetch(cache, &render, file, &request).unwrap();
                        request.drawn.output = Some([9; 32]);
                    }
                }
            };
            let bench = Bench::new(&format!("goes-on-{case}"), DiskPlace::Beside, change);
            if case == "passed by" {
                // The record is known, so the broken tile is the next a reader takes.
                row = vec![(2, 0), (0, 0)];
                bench.let_go();
                let known = [(1, 0)];
                let render = Counting::new(1);
                lookup(
                    &bench.cache,
                    &render,
                    &bench.document,
                    &request,
                    &known,
                    None,
                )
                .unwrap();
                until("the tile comes", || {
                    bench.cache.peek(&key(&bench.document, 1)).is_some()
                });
                stall(bench.store(), &bench.pdf, true);
            }
            let readers_done = || {
                bench.let_go();
                until("the readers are done", || {
                    let state = bench.cache.readers.0.lock();
                    state.asked.is_empty() && state.cells.is_empty()
                });
            };
            let render = Gated::new(|stop: &Cancel| {
                if case == "passed by" {
                    // Its tile is handed over while the name of the broken file stands.
                    until("the broken one is in hand", || {
                        let state = bench.cache.readers.0.lock();
                        state.cells.iter().any(|(_, cell)| *cell == (2, 0))
                    });
                } else {
                    readers_done();
                }
                !crate::canceled(stop)
            });
            let drew = bench.draw(&render, &request, &row).unwrap();
            readers_done();
            if case != "passed by" {
                assert_eq!(bench.store().reads(), if case == "spot" { 3 } else { 2 });
            }
            assert!(!drew.ended, "{case}");
            assert_eq!(drew.call.as_deref(), Some(&row[..]), "{case}");
            assert_eq!(drew.tiles.len(), row.len(), "{case}");
            assert_eq!(render.inner.calls(), 1, "{case}");
            for tile in &drew.tiles {
                assert_eq!(tile.key.options, request.drawn.options(), "{case}");
            }
            bench.store().settle();
            if matches!(case, "broken" | "passed by") {
                assert_eq!(
                    std::fs::read(file_of(&bench.pdf, &key(&bench.document, 2))).unwrap(),
                    whole
                );
            }
            bench.end();
        }
    }

    /// Next to the file as in the system's folder: under a
    /// profile of the picture alone the file's own tiles are read, free or not; under one the plates are
    /// made by, those that are not free are not. Their ink is a spot one, so they are kept under the
    /// file's own options, as the spot case above.
    #[test]
    fn a_tile_of_the_same_plates_is_read_under_another_profile() {
        use crate::colors::tests::{given_of, wide};
        let six = wide("Beside, six inks");
        let four = ifpdf_view_document::testing::pale_cmyk_profile("Beside, four inks");
        for (name, profile, reads) in [("six", six, 3), ("four", four, 0)] {
            let mut bench = Bench::new(&format!("same-{name}"), DiskPlace::Beside, |_, _, _| {});
            bench.document = bench.document.under(Some(given_of(&profile)));
            let mut request = need(0, 0, 3, 1);
            request.drawn.output = crate::output_key(&bench.document);
            assert!(request.drawn.output.is_some());
            let render = Gated::new(|stop: &Cancel| {
                bench.let_go();
                until("the readers are done", || {
                    let state = bench.cache.readers.0.lock();
                    state.asked.is_empty() && state.cells.is_empty()
                });
                !crate::canceled(stop)
            });
            let drew = bench.draw(&render, &request, &ROW).unwrap();
            assert_eq!(drew.tiles.len(), 3, "{name}");
            assert_eq!(bench.store().reads(), reads, "{name}");
            for column in 0..3 {
                let own = bench.cache.peek(&key(&bench.document, column));
                assert_eq!(own.is_some(), reads > 0, "{name}");
            }
            bench.end();
        }
    }

    /// The names of a look come after the opening: a question waits for them and brings the tile; a tile
    /// written in between stays known; after a Clear, before the opening is taken in or after, they bring
    /// nothing.
    #[test]
    fn the_names_come_after_the_opening() {
        let bench = Bench::new("late-names", DiskPlace::System, |_, _, _| {});
        bench.let_go();
        let (hash, pdf) = (bench.document.hash(), bench.pdf.clone());
        let open = |store: &TileStore, place| {
            store.keep(HashSet::from([(hash, Some(pdf.clone()))]), place, false);
        };
        let again = |name: &str, place, before: bool| {
            let store = plain(&bench.folder.join(name));
            let (found, come) = look_held(&store, &pdf, hash);
            if before {
                store.clear();
            }
            store.found(hash, found);
            open(&store, place);
            (store, come)
        };

        let (store, come) = again("waits", DiskPlace::System, false);
        let cache = TileCache::new(1 << 30, Some(store));
        let (render, request) = (Counting::new(1), need(0, 0, 3, 1));
        let found = lookup(&cache, &render, &bench.document, &request, &ROW, None).unwrap();
        assert_eq!(found.1, ROW);
        let first = key(&bench.document, 0);
        assert!(cache.peek(&first).is_none() && !cache.store().unwrap().has(&first));
        come();
        until("the tile comes", || cache.peek(&first).is_some());

        let (store, come) = again("written", DiskPlace::Beside, false);
        let new = TileKey { column: 5, ..first };
        let tile = Tile {
            key: new,
            ..Tile::clone(&cache.peek(&first).unwrap())
        };
        store.write(Arc::new(tile), Arc::default(), 4);
        store.settle();
        come();
        assert!(store.has(&new) && store.has(&first));
        std::fs::remove_file(file_of(&pdf, &new)).unwrap();
        drop(store);

        for before in [true, false] {
            let (store, come) = again(&format!("clear-{before}"), DiskPlace::System, before);
            if !before {
                store.clear();
            }
            come();
            assert!(!store.has(&first), "a Clear, before the opening: {before}");
        }
        drop(cache);
        bench.end();
    }
}
