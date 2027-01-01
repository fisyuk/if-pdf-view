//! Pages with an image over the engine's limits. A
//! page the engine refused by a limit on one image is marked in its document's store, and from
//! then on its calls are asked under limits raised to what the store holds.
//!
//! Such an image is decoded by one call at a time in the whole program: a JPEG of 11 m takes 2.5 GB
//! beside the store, and calls at once do not wait for each other's decode. So a call of a marked
//! page goes alone, with the program's one turn and in one piece, unless an earlier one showed that
//! the store holds what it draws. The engine does not tell whether its store holds an image; what
//! a call shows is read from the counters of the store.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ifpdf_host::Cancel;

use crate::{DrawError, Drawn, Region, canceled};

/// How often a call that waits looks at its own flag.
const LOOK: Duration = Duration::from_millis(5);

/// The program's turn.
pub(crate) static TURN: Turn = Turn::new();

/// A turn that one call at a time has.
pub(crate) struct Turn {
    taken: Mutex<bool>,
    given: Condvar,
}

/// The turn, given back once dropped.
struct Taken<'a>(&'a Turn);

impl Turn {
    pub(crate) const fn new() -> Turn {
        Turn {
            taken: Mutex::new(false),
            given: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, bool> {
        self.taken.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for the turn until `cancel` is set.
    fn take(&self, cancel: &Cancel) -> Result<Taken<'_>, DrawError> {
        let mut taken = self.lock();
        loop {
            if canceled(cancel) {
                return Err(DrawError::Canceled);
            }
            if !*taken {
                *taken = true;
                return Ok(Taken(self));
            }
            let waited = self.given.wait_timeout(taken, LOOK);
            taken = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

impl Drop for Taken<'_> {
    fn drop(&mut self) {
        *self.0.lock() = false;
        self.0.given.notify_all();
    }
}

/// What a store's counters say at one moment: the engine's (`KeptStats`) and its clearings.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Counts {
    pub(crate) held: u64,
    pub(crate) evicted: u64,
    pub(crate) resumed: u64,
    pub(crate) page_hits: u64,
    pub(crate) cleared: u64,
}

impl Counts {
    /// What only grows when a record leaves the store: while it stays, what was held is held.
    fn lost(self) -> (u64, u64) {
        (self.evicted, self.cleared)
    }
}

/// What a call draws of its page: `region` of the page's `raster`.
#[derive(Clone, Copy)]
pub(crate) struct Call<'a> {
    pub(crate) page: usize,
    pub(crate) drawn: &'a Drawn,
    pub(crate) region: Region,
    pub(crate) raster: (u32, u32),
}

/// A window of a page, drawn in one way.
struct Window {
    drawn: Drawn,
    region: Region,
    raster: (u32, u32),
}

impl Window {
    fn of(call: &Call<'_>) -> Window {
        Window {
            drawn: call.drawn.clone(),
            region: call.region,
            raster: call.raster,
        }
    }

    /// Whether `call` draws in the same way no more of the page than this window has, each a share
    /// of its own raster.
    fn has(&self, call: &Call<'_>) -> bool {
        // Of the sides of both: where the window and the call begin and end.
        let along = |[from, length, whole]: [u32; 3], [begin, long, all]: [u32; 3]| {
            let [from, length, whole] = [from, length, whole].map(u64::from);
            let [begin, long, all] = [begin, long, all].map(u64::from);
            from * all <= begin * whole && (begin + long) * whole <= (from + length) * all
        };
        let (own, other) = (self.region, call.region);
        self.drawn == *call.drawn
            && along(
                [own.x, own.width, self.raster.0],
                [other.x, other.width, call.raster.0],
            )
            && along(
                [own.y, own.height, self.raster.1],
                [other.y, other.height, call.raster.1],
            )
    }
}

/// What a store knows of its marked pages, shared by the store's clones.
#[derive(Default)]
pub(crate) struct Large {
    pages: Mutex<Vec<Page>>,
    /// The clearings of the store.
    cleared: AtomicU64,
    /// The calls that went alone.
    alone: AtomicU64,
}

/// A marked page.
struct Page {
    /// Its number, from 1.
    page: usize,
    /// The least bytes the image takes decoded, by the engine's refusal.
    size: u64,
    /// Whether a call of it has the turn.
    turn: bool,
    /// What the store had lost when the finished calls showed what follows; worth nothing once it
    /// lost more.
    lost: (u64, u64),
    /// The image came into the store: every window is drawn from it, in any way, for the key of an
    /// image's record has neither.
    came: bool,
    /// The windows drawn from the store.
    windows: Vec<Window>,
}

/// A call that goes alone: it has the turn until it is dropped.
pub(crate) struct Alone<'a> {
    large: &'a Large,
    page: usize,
    _taken: Taken<'a>,
}

impl Drop for Alone<'_> {
    fn drop(&mut self) {
        self.large.of(self.page, |page| page.turn = false);
    }
}

impl Large {
    fn pages(&self) -> MutexGuard<'_, Vec<Page>> {
        self.pages.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What `tell` says of `page`; none for one not marked.
    fn of<T>(&self, page: usize, tell: impl FnOnce(&mut Page) -> T) -> Option<T> {
        let mut pages = self.pages();
        pages.iter_mut().find(|one| one.page == page).map(tell)
    }

    /// Marks `page`, refused for an image of `size` bytes; whether it is the first refusal, whose
    /// size stays.
    pub(crate) fn mark(&self, page: usize, size: u64) -> bool {
        let mut pages = self.pages();
        let first = !pages.iter().any(|one| one.page == page);
        if first {
            pages.push(Page {
                page,
                size,
                turn: false,
                lost: (0, 0),
                came: false,
                windows: Vec::new(),
            });
        }
        first
    }

    /// Whether `page` is marked.
    pub(crate) fn marked(&self, page: usize) -> bool {
        self.of(page, |_| ()).is_some()
    }

    /// Whether a call of `page` has the turn.
    pub(crate) fn has_turn(&self, page: usize) -> bool {
        self.of(page, |page| page.turn).unwrap_or(false)
    }

    /// The clearings of the store so far.
    pub(crate) fn cleared(&self) -> u64 {
        self.cleared.load(Ordering::SeqCst)
    }

    /// Counts a clearing, done by `clear`: on both sides of it, so that no look beside it takes what
    /// goes for held.
    pub(crate) fn clears(&self, clear: impl FnOnce()) {
        self.cleared.fetch_add(1, Ordering::SeqCst);
        clear();
        self.cleared.fetch_add(1, Ordering::SeqCst);
    }

    /// The calls that went alone so far.
    pub(crate) fn alone(&self) -> u64 {
        self.alone.load(Ordering::Relaxed)
    }

    /// Whether the store, whose counters are `now`, is known to hold what `call` draws.
    fn holds(&self, call: &Call<'_>, now: Counts) -> bool {
        let known = |page: &mut Page| {
            page.lost == now.lost()
                && (page.came || page.windows.iter().any(|window| window.has(call)))
        };
        self.of(call.page, known).unwrap_or(false)
    }

    /// Waits until `call` of a marked page may go: alone with the `turn`, or with `None` beside
    /// others, for the store holds what it draws. `now` reads the store's counters.
    pub(crate) fn wait<'a>(
        &'a self,
        call: &Call<'_>,
        turn: &'a Turn,
        now: impl Fn() -> Counts,
        cancel: &Cancel,
    ) -> Result<Option<Alone<'a>>, DrawError> {
        if self.holds(call, now()) {
            return Ok(None);
        }
        let taken = turn.take(cancel)?;
        // The one that had the turn may have brought the image in.
        if self.holds(call, now()) {
            return Ok(None);
        }
        self.alone.fetch_add(1, Ordering::Relaxed);
        self.of(call.page, |page| page.turn = true);
        Ok(Some(Alone {
            large: self,
            page: call.page,
            _taken: taken,
        }))
    }

    /// Notes what `call` of a marked page shows, from the store's counters at its `begun` and its
    /// end: that the image came in, however the call ended, or that one `finished` was drawn from the
    /// store. Nothing where the store lost a record meanwhile. A call served from a page's record
    /// (`page_hits`) looks up no image, and the store may hold as much of others.
    pub(crate) fn tell(&self, call: &Call<'_>, begun: Counts, ended: Counts, finished: bool) {
        if begun.lost() != ended.lost() {
            return;
        }
        self.of(call.page, |page| {
            if page.lost > ended.lost() {
                return; // told late
            }
            if page.lost < ended.lost() {
                page.lost = ended.lost();
                page.came = false;
                page.windows.clear();
            }
            let drew = ended.held >= page.size || ended.resumed > begun.resumed;
            if ended.held.saturating_sub(begun.held) >= page.size {
                page.came = true;
                page.windows.clear();
            } else if finished && drew && ended.page_hits == begun.page_hits && !page.came {
                let window = Window::of(call);
                page.windows.retain(|one| {
                    !window.has(&Call {
                        page: call.page,
                        drawn: &one.drawn,
                        region: one.region,
                        raster: one.raster,
                    })
                });
                page.windows.push(window);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{RecvTimeoutError, channel};

    use super::*;
    use crate::ImageFilter;

    /// The size the refusal named.
    const SIZE: u64 = 1000;
    const PAGE: usize = 3;

    /// The square `side` pixels wide from (`from`, `from`) of a raster of 100 pixels times `scale`.
    fn call(drawn: &Drawn, from: u32, side: u32, scale: u32) -> Call<'_> {
        Call {
            page: PAGE,
            drawn,
            region: Region {
                x: from * scale,
                y: from * scale,
                width: side * scale,
                height: side * scale,
            },
            raster: (100 * scale, 100 * scale),
        }
    }

    /// The store of a marked page after a call of its window from 20 to 70, `begun` and `ended` by
    /// those counters.
    fn after(begun: Counts, ended: Counts, finished: bool) -> Large {
        let large = Large::default();
        large.mark(PAGE, SIZE);
        let drawn = Drawn::default();
        large.tell(&call(&drawn, 20, 50, 1), begun, ended, finished);
        large
    }

    /// when a page goes alone. Defects: several decodes of gigabytes at once,
    /// where the first window missed the image or was served from a page's record, or the store lost
    /// the image; the ink coverage of a roll one block at a time to its end; a page drawn by a Flate
    /// index that goes alone for good. The pictures are right in every case.
    #[test]
    fn when_a_page_goes_alone() {
        let (drawn, other) = (
            Drawn::default(),
            Drawn {
                images: ImageFilter::Off,
                ..Drawn::default()
            },
        );
        let inside = [call(&drawn, 20, 50, 1), call(&drawn, 30, 20, 3)];
        let outside = [call(&drawn, 19, 50, 1), call(&drawn, 60, 20, 3)];
        let another = call(&other, 30, 20, 1);
        let all = |large: &Large, calls: &[Call<'_>], now| {
            let held: Vec<_> = calls.iter().map(|call| large.holds(call, now)).collect();
            assert!(held.iter().all(|one| *one == held[0]), "{held:?}");
            held[0]
        };

        let begun = Counts {
            held: 5000,
            evicted: 7,
            resumed: 2,
            page_hits: 4,
            cleared: 2,
        };
        let large = Large::default();
        large.mark(PAGE, SIZE);
        assert!(!all(&large, &inside, begun), "at first");

        // The store grew by the image: a stopped call too, for any window and any way.
        let came = Counts {
            held: begun.held + SIZE,
            ..begun
        };
        for finished in [false, true] {
            let large = after(begun, came, finished);
            assert!(all(&large, &inside, came) && all(&large, &outside, came));
            assert!(large.holds(&another, came), "drawn in another way");
        }

        // Drawn from the store: what it held already, or a Flate index.
        let resumed = |of: Counts| Counts {
            resumed: of.resumed + 1,
            ..of
        };
        let small = Counts { held: 10, ..begun };
        for (begun, ended) in [(begun, begun), (small, resumed(small))] {
            let large = after(begun, ended, true);
            assert!(all(&large, &inside, ended), "{ended:?}: inside its window");
            assert!(!all(&large, &outside, ended), "{ended:?}: outside it");
            assert!(!large.holds(&another, ended), "{ended:?}: another way");
            let hit = Counts {
                page_hits: ended.page_hits + 1,
                ..ended
            };
            let large = after(begun, hit, true);
            assert!(!all(&large, &inside, hit), "{hit:?}: by a page's record");
            let large = after(begun, ended, false);
            assert!(!all(&large, &inside, ended), "{ended:?}: stopped");
        }

        let less = Counts {
            held: SIZE - 1,
            ..begun
        };
        let large = after(small, less, true);
        assert!(!all(&large, &inside, less), "less than the image");

        // Something left the store: after the call, or while it was in flight.
        let evicted = |of: Counts| Counts {
            evicted: of.evicted + 1,
            ..of
        };
        let cleared = |of: Counts| Counts {
            cleared: of.cleared + 1,
            ..of
        };
        for (begun, ended) in [(begun, came), (begun, begun), (small, resumed(small))] {
            let large = after(begun, ended, true);
            for now in [evicted(ended), cleared(ended)] {
                assert!(!all(&large, &inside, now), "{now:?}: after it");
                let large = after(begun, now, true);
                assert!(!all(&large, &inside, now), "{now:?}: in flight");
            }
        }
    }

    /// one call has the turn until it ends. Defects: two decodes together,
    /// also once the first is stopped, whose memory stands until the engine returns; a closed tab
    /// that waits.
    #[test]
    fn one_call_has_the_turn() {
        let (large, turn) = (Large::default(), Turn::new());
        large.mark(PAGE, SIZE);
        let drawn = Drawn::default();
        let wait = |cancel: &Cancel| {
            let alone = large.wait(&call(&drawn, 0, 50, 1), &turn, Counts::default, cancel);
            alone.map(|alone| alone.is_some())
        };
        let stopped = Cancel::new();
        let first = large.wait(&call(&drawn, 50, 50, 1), &turn, Counts::default, &stopped);
        assert!(first.as_ref().is_ok_and(Option::is_some) && large.has_turn(PAGE));
        std::thread::scope(|scope| {
            let (went, goes) = channel();
            let own = Cancel::new();
            let (wait, second) = (&wait, own.clone());
            let sent = went.clone();
            scope.spawn(move || sent.send(wait(&second)));
            let waits = |at| {
                let gone = goes.recv_timeout(Duration::from_millis(50));
                assert_eq!(gone, Err(RecvTimeoutError::Timeout), "{at}");
            };
            waits("the first has the turn");
            stopped.cancel();
            waits("stopped, and not ended");
            own.cancel();
            let gone = goes.recv().expect("its end");
            assert_eq!(gone, Err(DrawError::Canceled), "its own flag");
            scope.spawn(move || went.send(wait(&Cancel::new())));
            waits("the third");
            drop(first);
            assert_eq!(goes.recv().expect("its end"), Ok(true), "the turn is free");
        });
        assert!(!large.has_turn(PAGE), "given back");
        assert_eq!(large.alone(), 2);
    }
}
