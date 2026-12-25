//! The walk that gives the exact paths of a page of lines alone, made once for the calls that draw
//! it: on a thread of its own, held by its document's
//! store and by each call from its start to its end, and stopped once nobody holds it.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ifpdf_host::Cancel;

use crate::{DrawError, LayerChoice, canceled};

/// How often a call that waits looks at its own flag.
const LOOK: Duration = Duration::from_millis(5);

/// What a walk is of: the page, from 1, and its layers.
pub(crate) type Key = (usize, LayerChoice);

/// The holder of a document's last walk.
pub(crate) struct Walks<T>(Mutex<Option<(Key, Arc<Walk<T>>)>>);

/// A walk as the holder and the calls hold it; its thread does not. The last of them to let go
/// stops it.
pub(crate) struct Walk<T>(Arc<Shared<T>>);

struct Shared<T> {
    stop: Cancel,
    state: Mutex<State<T>>,
    ended: Condvar,
}

enum State<T> {
    Walking,
    Walked(Arc<T>),
    Refused,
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
        let thread = std::thread::Builder::new().name("lines walked".to_string());
        let started = thread.spawn(move || {
            of.end(match catch_unwind(AssertUnwindSafe(|| walk(&of.stop))) {
                Ok(Ok(walked)) => State::Walked(Arc::new(walked)),
                Ok(Err(DrawError::Canceled)) => State::Stopped,
                Ok(Err(_)) => State::Refused,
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

    /// What was walked, once it is; `None` where it was refused. A call whose own flag `cancel` is
    /// set ends as canceled, the walk going on for whoever holds it. A panic of the walk goes on in
    /// the calling thread.
    pub(crate) fn wait(&self, cancel: &Cancel) -> Result<Option<Arc<T>>, DrawError> {
        let mut state = self.0.lock();
        loop {
            match &*state {
                State::Walked(walked) => return Ok(Some(Arc::clone(walked))),
                State::Refused => return Ok(None),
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

impl<T: Send + Sync + 'static> Walks<T> {
    pub(crate) fn new() -> Walks<T> {
        Walks(Mutex::new(None))
    }

    fn lock(&self) -> MutexGuard<'_, Option<(Key, Arc<Walk<T>>)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The walk of `key`: the one held, else `walk` started and held in its place. One that
    /// panicked is held no more.
    pub(crate) fn take(
        &self,
        key: Key,
        walk: impl FnOnce(&Cancel) -> Result<T, DrawError> + Send + 'static,
    ) -> Arc<Walk<T>> {
        let mut held = self.lock();
        if let Some((of, walk)) = &*held
            && *of == key
            && !walk.panicked()
        {
            return Arc::clone(walk);
        }
        let started = Arc::new(Walk::start(walk));
        let before = held.replace((key, Arc::clone(&started)));
        drop(held);
        drop(before);
        started
    }

    /// Takes the walk out: a call that holds it still gets it.
    pub(crate) fn clear(&self) {
        let before = self.lock().take();
        drop(before);
    }

    /// `of` what the walk held gave; 0 while there is none.
    pub(crate) fn held(&self, of: impl Fn(&T) -> u64) -> u64 {
        match self.lock().as_ref().map(|(_, walk)| walk.0.lock()) {
            Some(state) => match &*state {
                State::Walked(walked) => of(walked),
                _ => 0,
            },
            None => 0,
        }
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

    /// The walk of `layers`; its closure fails as one more than the `most` of a row.
    fn take(
        walks: &Walks<LayerChoice>,
        told: &Arc<Told>,
        most: usize,
        layers: &LayerChoice,
    ) -> Arc<Walk<LayerChoice>> {
        let (told, of) = (Arc::clone(told), layers.clone());
        walks.take((1, layers.clone()), move |flag| {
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
        })
    }




    #[test]
    fn a_walk_is_shared() {
        let new = || (Walks::new(), Arc::new(Told::default()));
        let count = |of: &AtomicUsize| of.load(Ordering::SeqCst);
        let got = |of: Result<Option<Arc<LayerChoice>>, DrawError>| {
            of.expect("the walk").as_deref().cloned()
        };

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

        // The holder emptied under a waiting call.
        let (walks, told) = new();
        let one = take(&walks, &told, 2, &ONE);
        std::thread::scope(|scope| {
            let first = scope.spawn(move || one.wait(&Cancel::new()));
            until("the first walk's start", || count(&told.started) == 1);
            walks.clear();
            let next = take(&walks, &told, 2, &ONE);
            until("the next call's walk", || count(&told.started) == 2);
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
    }
}
