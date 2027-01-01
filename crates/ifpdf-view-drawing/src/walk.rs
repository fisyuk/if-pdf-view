//! The walks of a document's pages, each made once for all who read it:
//! the windows, the staggered cut, and the tiles of
//! a page of lines alone. A walk goes on a thread of its
//! own, is found by its page, layers, output and what is left out while anybody holds it, and stops once nobody does. The
//! holder itself keeps the last one that the tiles asked for; every other is its takers' alone.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use ifpdf_host::Cancel;

use crate::{DrawError, LayerChoice, PaintsOut, canceled};

/// How often a call that waits looks at its own flag.
const LOOK: Duration = Duration::from_millis(5);

/// What a walk is of: the page, from 1, its layers, the SHA-256 of the given profile its plates are
/// made by ([`crate::plates_key`]) where the walk depends on it: that of a page of lines alone, whose
/// colors it turns into samples of the inks, and whether the page is
/// shown by its media box (`Document::by_media`), by which the places of its layers go, and what is
/// left out of the page. Any other than a page of lines
/// holds shapes alone, and one serves under every profile.
pub(crate) type Key = (usize, LayerChoice, Option<[u8; 32]>, bool, PaintsOut);

/// The one place where the walks of a document's pages start.
pub(crate) struct Walks<T>(Mutex<Held<T>>);

struct Held<T> {
    /// Every walk somebody holds; a dead one falls out at the next look.
    listed: Vec<(Key, Weak<Walk<T>>)>,
    /// The last walk the tiles asked for, which nobody else may hold between two calls.
    kept: Option<Arc<Walk<T>>>,
    /// The walks started here.
    started: u64,
}

/// A walk as its takers hold it; its thread does not. The last of them to let go stops it.
pub(crate) struct Walk<T>(Arc<Shared<T>>);

struct Shared<T> {
    stop: Cancel,
    state: Mutex<State<T>>,
    ended: Condvar,
}

enum State<T> {
    Walking,
    Walked(Arc<T>),
    Refused(DrawError),
    /// Stopped by its own flag, which nobody waits to see.
    Stopped,
    Panicked(String),
}

impl<T> Shared<T> {
    fn lock(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn end(&self, state: State<T>) {
        *self.lock() = state;
        self.ended.notify_all();
    }
}

impl<T> Drop for Walk<T> {
    fn drop(&mut self) {
        self.0.stop.cancel();
    }
}

impl<T: Send + Sync + 'static> Walk<T> {
    /// Starts `walk` on a thread of its own, given the walk's flag.
    fn start(walk: impl FnOnce(&Cancel) -> Result<T, DrawError> + Send + 'static) -> Walk<T> {
        let shared = Arc::new(Shared {
            stop: Cancel::new(),
            state: Mutex::new(State::Walking),
            ended: Condvar::new(),
        });
        let of = Arc::clone(&shared);
        let thread = std::thread::Builder::new().name("page walked".to_string());
        let started = thread.spawn(move || {
            of.end(match catch_unwind(AssertUnwindSafe(|| walk(&of.stop))) {
                Ok(Ok(walked)) => State::Walked(Arc::new(walked)),
                Ok(Err(DrawError::Canceled)) => State::Stopped,
                Ok(Err(error)) => State::Refused(error),
                Err(payload) => {
                    let text = (payload.downcast_ref::<&str>().map(|text| text.to_string()))
                        .or_else(|| payload.downcast_ref::<String>().cloned());
                    State::Panicked(text.unwrap_or_else(|| "the walk panicked".to_string()))
                }
            });
        });
        if let Err(error) = started {
            shared.end(State::Panicked(format!("no thread for the walk: {error}")));
        }
        Walk(shared)
    }

    /// What was walked, once it is, or its refusal. A call whose own flag `cancel` is set ends as
    /// canceled, the walk going on for whoever holds it. A panic of the walk goes on in the calling
    /// thread.
    pub(crate) fn wait(&self, cancel: &Cancel) -> Result<Arc<T>, DrawError> {
        let mut state = self.0.lock();
        loop {
            match &*state {
                State::Walked(walked) => return Ok(Arc::clone(walked)),
                State::Refused(error) => return Err(error.clone()),
                State::Stopped => return Err(DrawError::Canceled),
                State::Panicked(text) => {
                    let text = text.clone();
                    drop(state);
                    resume_unwind(Box::new(text));
                }
                State::Walking if canceled(cancel) => return Err(DrawError::Canceled),
                State::Walking => {}
            }
            let waited = self.0.ended.wait_timeout(state, LOOK);
            state = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    fn panicked(&self) -> bool {
        matches!(*self.0.lock(), State::Panicked(_))
    }
}

impl<T: Send + Sync + 'static> Held<T> {
    /// A walk whose key `of` takes, one that panicked aside; the dead ones fall out.
    fn find(&mut self, of: impl Fn(&Key) -> bool) -> Option<Arc<Walk<T>>> {
        self.listed.retain(|(_, walk)| walk.strong_count() > 0);
        (self.listed.iter())
            .filter(|(key, _)| of(key))
            .filter_map(|(_, walk)| walk.upgrade())
            .find(|walk| !walk.panicked())
    }

    fn start(&mut self, key: Key, walk: Walk<T>) -> Arc<Walk<T>> {
        let started = Arc::new(walk);
        self.listed.push((key, Arc::downgrade(&started)));
        self.started += 1;
        started
    }
}

impl<T: Send + Sync + 'static> Walks<T> {
    pub(crate) fn new() -> Walks<T> {
        Walks(Mutex::new(Held {
            listed: Vec::new(),
            kept: None,
            started: 0,
        }))
    }

    fn lock(&self) -> MutexGuard<'_, Held<T>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The walk of `key` for a taker that holds it itself: one that anybody holds, walking or
    /// walked, else `walk` started. With `any_layers` a walk of the same page under other layers does
    /// too, where there is none of `key`; none with something left out, whose objects it has not.
    pub(crate) fn join(
        &self,
        key: Key,
        any_layers: bool,
        walk: impl FnOnce(&Cancel) -> Result<T, DrawError> + Send + 'static,
    ) -> Arc<Walk<T>> {
        let mut held = self.lock();
        let mut found = held.find(|of| *of == key);
        if found.is_none() && any_layers {
            found = held.find(|of| (of.0, of.2, of.3) == (key.0, key.2, key.3) && of.4.is_empty());
        }
        found.unwrap_or_else(|| held.start(key, Walk::start(walk)))
    }

    /// [`Walks::join`] for the tiles: the walk is kept here too, in place of the last one kept.
    pub(crate) fn take(
        &self,
        key: Key,
        walk: impl FnOnce(&Cancel) -> Result<T, DrawError> + Send + 'static,
    ) -> Arc<Walk<T>> {
        let mut held = self.lock();
        let found = held.find(|of| *of == key);
        let taken = found.unwrap_or_else(|| held.start(key, Walk::start(walk)));
        let before = held.kept.replace(Arc::clone(&taken));
        drop(held);
        drop(before);
        taken
    }

    /// Lets go of the walk kept for the tiles: one that somebody else holds stays found and counted.
    pub(crate) fn clear(&self) {
        let before = self.lock().kept.take();
        drop(before);
    }

    /// The sum of `of` over what the walks gave, each once however many hold it; one still walking
    /// counts nothing.
    pub(crate) fn held(&self, of: impl Fn(&T) -> u64) -> u64 {
        // Upgraded under the lock and let go after it: the last hold of a walk frees its page.
        let alive: Vec<_> = {
            let held = self.lock();
            let walks = held.listed.iter();
            walks.filter_map(|(_, walk)| walk.upgrade()).collect()
        };
        (alive.iter())
            .map(|walk| match &*walk.0.lock() {
                State::Walked(walked) => of(walked),
                _ => 0,
            })
            .sum()
    }

    /// The walks started here since the document was opened.
    pub(crate) fn started(&self) -> u64 {
        self.lock().started
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Instant;

    use super::*;

    /// More than any wait of the test takes: a fault is red and no hang.
    const LONG: Duration = Duration::from_secs(20);

    fn until(what: &str, done: impl Fn() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(started.elapsed() < LONG, "no end: {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    const ONE: LayerChoice = LayerChoice::Document;
    const OTHER: LayerChoice = LayerChoice::Absent;

    /// What the walks of a row tell and wait for.
    #[derive(Default)]
    struct Told {
        started: AtomicUsize,
        stopped: AtomicUsize,
        /// How often the walks found their flags not set.
        looked: AtomicUsize,
        word: AtomicBool,
    }

    /// The walk of `layers` for the tiles; its closure fails as one more than the `most` of a row.
    fn take(
        walks: &Walks<LayerChoice>,
        told: &Arc<Told>,
        most: usize,
        layers: &LayerChoice,
    ) -> Arc<Walk<LayerChoice>> {
        walks.take(
            (1, layers.clone(), None, false, PaintsOut::default()),
            walk(told, most, layers),
        )
    }

    /// [`take`] for a taker that holds the walk itself.
    fn join(
        walks: &Walks<LayerChoice>,
        told: &Arc<Told>,
        most: usize,
        layers: &LayerChoice,
        any_layers: bool,
    ) -> Arc<Walk<LayerChoice>> {
        walks.join(
            (1, layers.clone(), None, false, PaintsOut::default()),
            any_layers,
            walk(told, most, layers),
        )
    }

    fn walk(
        told: &Arc<Told>,
        most: usize,
        layers: &LayerChoice,
    ) -> impl FnOnce(&Cancel) -> Result<LayerChoice, DrawError> + Send + 'static {
        let (told, of) = (Arc::clone(told), layers.clone());
        move |flag| {
            let count = told.started.fetch_add(1, Ordering::SeqCst) + 1;
            assert!(count <= most, "{count} walks");
            let started = Instant::now();
            while !told.word.load(Ordering::SeqCst) {
                if canceled(flag) || started.elapsed() > LONG {
                    told.stopped.fetch_add(1, Ordering::SeqCst);
                    return Err(DrawError::Canceled);
                }
                told.looked.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(1));
            }
            Ok(of)
        }
    }






    #[test]
    fn a_walk_is_shared() {
        let new = || (Walks::new(), Arc::new(Told::default()));
        let count = |of: &AtomicUsize| of.load(Ordering::SeqCst);
        let got = |of: Result<Arc<LayerChoice>, DrawError>| Some((*of.expect("the walk")).clone());

        // Two calls for one key, the first canceled before the word.
        let (walks, told) = new();
        let [one, two] = [0, 1].map(|_| take(&walks, &told, 1, &ONE));
        std::thread::scope(|scope| {
            let cancel = Cancel::new();
            let first = scope.spawn({
                let cancel = cancel.clone();
                move || one.wait(&cancel)
            });
            let second = scope.spawn(move || two.wait(&Cancel::new()));
            cancel.cancel();
            assert_eq!(first.join().unwrap(), Err(DrawError::Canceled));
            // The walk has looked at its flag since.
            let looked = count(&told.looked);
            until("the walk's look", || {
                count(&told.looked) > looked + 1 || count(&told.stopped) > 0
            });
            assert_eq!(count(&told.stopped), 0, "the walk goes on");
            told.word.store(true, Ordering::SeqCst);
            assert_eq!(got(second.join().unwrap()), Some(ONE));
        });
        assert_eq!(count(&told.started), 1);

        // The holder emptied under a waiting call: the next call finds the walk it waits for.
        let (walks, told) = new();
        let one = take(&walks, &told, 1, &ONE);
        std::thread::scope(|scope| {
            let first = scope.spawn(move || one.wait(&Cancel::new()));
            until("the first walk's start", || count(&told.started) == 1);
            walks.clear();
            let next = take(&walks, &told, 1, &ONE);
            told.word.store(true, Ordering::SeqCst);
            assert_eq!(got(first.join().unwrap()), Some(ONE));
            assert_eq!(got(next.wait(&Cancel::new())), Some(ONE));
        });

        // Two calls of different layers at once.
        let (walks, told) = new();
        let calls = [ONE, OTHER].map(|layers| (take(&walks, &told, 2, &layers), layers));
        std::thread::scope(|scope| {
            let waiting = calls
                .map(|(walk, layers)| scope.spawn(move || (walk.wait(&Cancel::new()), layers)));
            until("both walks' start", || count(&told.started) == 2);
            told.word.store(true, Ordering::SeqCst);
            for call in waiting {
                let (walked, layers) = call.join().unwrap();
                assert_eq!(got(walked), Some(layers));
            }
        });

        // Other layers asked for while no call holds the first walk.
        let (walks, told) = new();
        drop(take(&walks, &told, 2, &ONE));
        until("the first walk's start", || count(&told.started) == 1);
        let other = take(&walks, &told, 2, &OTHER);
        until("the first walk's stop", || count(&told.stopped) == 1);
        told.word.store(true, Ordering::SeqCst);
        assert_eq!(got(other.wait(&Cancel::new())), Some(OTHER));

        // A walk that only its first taker holds: found by its key and by the page alone.
        let (walks, told) = new();
        let first = join(&walks, &told, 2, &ONE, false);
        let again = join(&walks, &told, 2, &ONE, false);
        let by_page = join(&walks, &told, 2, &OTHER, true);
        assert!(
            [&again, &by_page]
                .iter()
                .all(|walk| Arc::ptr_eq(walk, &first))
        );
        assert_eq!(walks.held(|_| 1), 0, "still walking");
        told.word.store(true, Ordering::SeqCst);
        assert_eq!(got(first.wait(&Cancel::new())), Some(ONE));
        // The store emptied, the tiles' own place with it: the walk stays, counted once.
        drop(take(&walks, &told, 2, &ONE));
        walks.clear();
        assert_eq!(walks.held(|_| 1), 1, "three hold one walk");
        assert_eq!(walks.started(), 1);
        drop((first, again, by_page));
        assert_eq!(walks.held(|_| 1), 0, "nobody holds it");

        // The last hold let go stops it, and the next taker starts another.
        let (walks, told) = new();
        let first = join(&walks, &told, 2, &ONE, false);
        until("the first walk's start", || count(&told.started) == 1);
        drop(first);
        until("the first walk's stop", || count(&told.stopped) == 1);
        told.word.store(true, Ordering::SeqCst);
        let next = join(&walks, &told, 2, &ONE, true);
        assert_eq!(got(next.wait(&Cancel::new())), Some(ONE));
        assert_eq!(walks.started(), 2, "one that is stopped is not found");
    }
}
