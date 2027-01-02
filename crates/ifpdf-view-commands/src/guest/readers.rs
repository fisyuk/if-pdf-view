//! The instances of the formats' readers a session has: one
//! bound for all its open files together, each instance made for one file and told of it once.
//! One at rest is let go after a time ([`Readers::rest`]), or for a file that needs a place; a file
//! with no instance of its own comes before another file's next one. An instance goes before its
//! place does, so no moment has more of them than the bound.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use ifpdf_view_extension::Guest;

use super::Hosted;

/// The memory an instance may take ([`Hosted`]'s outside guests are capped at it).
const INSTANCE_BYTES: u64 = 256 << 20;
/// How long an instance stays at rest: the next page, or another tile of this one, asked by then
/// finds it, and the file is not described to a new one.
pub(crate) const IDLE: Duration = Duration::from_secs(10);
/// How often a call that waits for an instance looks whether it goes on.
const LOOK: Duration = Duration::from_millis(20);

/// The instances of a session's readers.
pub(crate) struct Readers {
    /// The most at once, of all files together.
    most: usize,
    /// How long one stays at rest.
    idle: Duration,
    pool: Mutex<Pool>,
    /// An instance is at rest, or a place is free.
    free: Condvar,
}

#[derive(Default)]
struct Pool {
    /// Those at rest, the longest first.
    idle: Vec<Idle>,
    /// The places taken: those at rest, at work and being made.
    made: usize,
    files: HashMap<u64, Held>,
    /// The number of the last file.
    last: u64,
}

/// An instance at rest.
struct Idle {
    file: u64,
    /// The description it was told last ([`Share::describes`]).
    told: u64,
    since: Instant,
    guest: Box<dyn Guest>,
}

/// What an open file has of them.
#[derive(Default)]
struct Held {
    made: usize,
    /// The calls that wait for one.
    waits: usize,
    /// Those of them that describe the file: they come before its drawings.
    describes: usize,
    /// The number of its last description.
    described: u64,
    /// Another one did not start: no more are made while the file has one.
    full: bool,
    /// The descriptions that are broken, by their numbers, and why: nothing more is asked of the reader
    /// by them. Another one, by another answer or other files, is none the worse for it.
    broken: BTreeMap<u64, String>,
}

impl Pool {
    /// A file but `file` waits and has no instance: `file` makes no more and keeps none at rest.
    fn starved(&self, file: u64) -> bool {
        (self.files.iter()).any(|(id, held)| *id != file && held.made == 0 && held.waits > 0)
    }

    /// An instance of `file` is gone.
    fn left(&mut self, file: u64) {
        self.made = self.made.saturating_sub(1);
        if let Some(held) = self.files.get_mut(&file) {
            held.made = held.made.saturating_sub(1);
            held.full &= held.made > 0;
        }
    }
}

impl Readers {
    /// At most as many as fit in `bytes`, one at least, each at rest for `idle` at most.
    pub(crate) fn new(bytes: u64, idle: Duration) -> Arc<Readers> {
        Arc::new(Readers {
            most: usize::try_from(bytes / INSTANCE_BYTES).map_or(usize::MAX, |most| most.max(1)),
            idle,
            pool: Mutex::default(),
            free: Condvar::new(),
        })
    }

    fn pool(&self) -> MutexGuard<'_, Pool> {
        self.pool.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// When the one longest at rest is to go.
    pub(crate) fn wake(&self) -> Option<Instant> {
        self.pool().idle.first().map(|one| one.since + self.idle)
    }

    /// Lets those at rest for their time by `now` go.
    pub(crate) fn rest(&self, now: Instant) {
        self.let_go(|one| one.since + self.idle <= now);
    }

    /// The calls that wait for an instance now.
    #[cfg(test)]
    pub(crate) fn waiting(&self) -> usize {
        self.pool().files.values().map(|held| held.waits).sum()
    }

    /// Lets all those at rest go: the memory runs short.
    pub(crate) fn rest_all(&self) {
        self.let_go(|_| true);
    }

    fn let_go(&self, goes: impl Fn(&Idle) -> bool) {
        let mut pool = self.pool();
        let gone: Vec<Idle> = pool.idle.extract_if(.., |one| goes(one)).collect();
        drop(pool);
        if gone.is_empty() {
            return;
        }
        // Each gone, then its place: what a guest does as it goes is its own, the pool unlocked.
        let files: Vec<u64> = gone.iter().map(|one| one.file).collect();
        drop(gone);
        let mut pool = self.pool();
        for file in files {
            pool.left(file);
        }
        drop(pool);
        self.free.notify_all();
    }

    /// The share of a file `hosted` reads.
    pub(super) fn share(self: &Arc<Self>, hosted: &Arc<Hosted>) -> Share {
        let mut pool = self.pool();
        pool.last += 1;
        let file = pool.last;
        pool.files.insert(file, Held::default());
        drop(pool);
        Share {
            readers: Arc::clone(self),
            hosted: Arc::clone(hosted),
            file,
        }
    }
}

/// An open file's share of the session's instances: its own go with it.
pub(super) struct Share {
    readers: Arc<Readers>,
    hosted: Arc<Hosted>,
    file: u64,
}

impl Drop for Share {
    fn drop(&mut self) {
        self.rest(None);
        self.readers.pool().files.remove(&self.file);
    }
}

impl Share {
    pub(super) fn most(&self) -> usize {
        self.readers.most
    }

    /// The number of a new description of the file: an instance told another one is told it before it
    /// draws.
    pub(super) fn describes(&self) -> u64 {
        let mut pool = self.readers.pool();
        let held = pool.files.entry(self.file).or_default();
        held.described += 1;
        held.described
    }

    /// Lets the file's instances at rest go: all, or those `told` the description of this number.
    pub(super) fn rest(&self, told: Option<u64>) {
        (self.readers)
            .let_go(|one| one.file == self.file && told.is_none_or(|told| one.told == told));
    }

    /// Why the file is broken by its description `number`.
    pub(super) fn broken(&self, number: u64) -> Option<String> {
        let pool = self.readers.pool();
        pool.files.get(&self.file)?.broken.get(&number).cloned()
    }

    /// Marks the file broken by its description `number`, the first reason kept: whether this is the
    /// first.
    pub(super) fn breaks(&self, number: u64, reason: &str) -> bool {
        let mut pool = self.readers.pool();
        let held = pool.files.entry(self.file).or_default();
        let first = !held.broken.contains_key(&number);
        (held.broken.entry(number)).or_insert_with(|| reason.to_string());
        first
    }

    /// An instance of the file's at rest, or an empty place to make one in: with every place
    /// taken, that of the one longest at rest, else the next one free. Given up for what `ends`
    /// says, asked with why the file is broken by its description `number`. A call that
    /// `describes` the file is served before its drawings: the document shown draws while its new
    /// settings wait, and would take the one place.
    pub(super) fn take<E>(
        &self,
        number: u64,
        describes: bool,
        ends: impl Fn(Option<&str>) -> Option<E>,
    ) -> Result<Place<'_>, E> {
        // Dropped after the pool is unlocked, before the instance made in its place.
        let mut gone = None;
        let mut pool = self.readers.pool();
        let held = pool.files.entry(self.file).or_default();
        held.waits += 1;
        held.describes += usize::from(describes);
        let taken = loop {
            let starved = pool.starved(self.file);
            let held = pool.files.entry(self.file).or_default();
            if let Some(end) = ends(held.broken.get(&number).map(String::as_str)) {
                break Err(end);
            }
            let goes = describes || held.describes == 0;
            let more = goes && (held.made == 0 || !(held.full || starved));
            let at = pool.idle.iter().position(|one| one.file == self.file);
            if let Some(at) = at.filter(|_| goes) {
                let one = pool.idle.remove(at);
                break Ok(Some((one.guest, one.told)));
            }
            if more && pool.made >= self.readers.most && !pool.idle.is_empty() {
                let longest = pool.idle.remove(0);
                pool.left(longest.file);
                gone = Some(longest.guest);
            }
            if more && pool.made < self.readers.most {
                pool.made += 1;
                pool.files.entry(self.file).or_default().made += 1;
                break Ok(None);
            }
            let waited = self.readers.free.wait_timeout(pool, LOOK);
            pool = waited.unwrap_or_else(PoisonError::into_inner).0;
        };
        let held = pool.files.entry(self.file).or_default();
        held.waits -= 1;
        held.describes -= usize::from(describes);
        drop(pool);
        drop(gone);
        if describes {
            self.readers.free.notify_all();
        }
        let (guest, told) = taken?.unzip();
        Ok(Place {
            share: self,
            guest,
            told: told.unwrap_or_default(),
        })
    }
}

/// The place of an instance in a call's hands, none in it while it is made or once the call
/// dropped it: given back when dropped, or free.
pub(super) struct Place<'s> {
    share: &'s Share,
    pub(super) guest: Option<Box<dyn Guest>>,
    /// The description the instance was told last.
    pub(super) told: u64,
}

impl Place<'_> {
    /// The instance made for it did not start: the place is free, and whether the file has
    /// another instance, which then draws alone.
    pub(super) fn unstarted(self) -> bool {
        let mut pool = self.share.readers.pool();
        let held = pool.files.entry(self.share.file).or_default();
        held.full = held.made > 1;
        held.full
    }
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        let Share {
            readers,
            hosted,
            file,
        } = self.share;
        let mut pool = readers.pool();
        let held = pool.files.get(file);
        let whole = held.is_some_and(|held| !held.broken.contains_key(&self.told));
        let asked = whole && hosted.refusal().is_none();
        let kept = asked && !pool.starved(*file);
        match self.guest.take() {
            Some(guest) if kept => pool.idle.push(Idle {
                file: *file,
                told: self.told,
                since: Instant::now(),
                guest,
            }),
            guest => {
                drop(pool);
                drop(guest);
                readers.pool().left(*file);
            }
        }
        readers.free.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::thread;

    use ifpdf_host::Cancel;
    use ifpdf_view_document::{Document, FormatError, Tilt};
    use ifpdf_view_extension as wire;

    use super::*;
    use crate::guest::{Format, GuestMaker, built_in_hosted, formats_of};
    use crate::jobs::JobStop;

    /// How long an instance takes to go.
    const GOES: Duration = Duration::from_millis(10);

    /// What the instances of a test's reader do and how many there are.
    #[derive(Default)]
    struct State {
        live: AtomicUsize,
        /// The most there were at once.
        most: AtomicUsize,
        /// None starts from now on.
        fails: AtomicBool,
        /// A draw waits while this holds; the draws that began.
        holds: AtomicBool,
        drawing: AtomicUsize,
    }

    /// A reader of files of one page and one ink.
    struct One(Arc<State>);

    impl One {
        fn new(state: &Arc<State>) -> One {
            let live = state.live.fetch_add(1, Ordering::SeqCst) + 1;
            state.most.fetch_max(live, Ordering::SeqCst);
            One(Arc::clone(state))
        }
    }

    impl Drop for One {
        fn drop(&mut self) {
            // It takes its time to go, and is there till then.
            thread::sleep(GOES);
            self.0.live.fetch_sub(1, Ordering::SeqCst);
        }
    }

    impl Guest for One {
        fn declare(&self) -> wire::Declaration {
            wire::Declaration {
                about: wire::About {
                    id: "test".to_string(),
                    ..Default::default()
                },
                formats: vec![wire::FormatDecl {
                    id: "test.one".to_string(),
                    name: "One".to_string(),
                    extensions: vec!["one".to_string()],
                    starts: Vec::new(),
                    gives: wire::Gives::Pages,
                    turns: false,
                }],
                ..Default::default()
            }
        }

        fn handle(
            &mut self,
            reach: &mut dyn wire::Reach,
            request: wire::Request,
        ) -> Result<wire::Response, wire::Failure> {
            match request {
                wire::Request::Describe { .. } if self.0.fails.load(Ordering::SeqCst) => {
                    Err(wire::Failure::new(wire::STOPPED).arg("reason", "no memory"))
                }
                wire::Request::Describe { .. } => Ok(wire::Response::Described(
                    wire::Described::Pages(wire::Sheets {
                        pages: vec![wire::Sheet {
                            name: None,
                            size: [10.0; 2],
                            bleed: None,
                            trim: None,
                            inks: vec![0],
                            anchor: [0.0; 2],
                        }],
                        inks: vec![wire::SheetInk {
                            name: "Black".to_string(),
                            cmyk: None,
                        }],
                        about: None,
                    }),
                )),
                _ => {
                    self.0.drawing.fetch_add(1, Ordering::SeqCst);
                    while self.0.holds.load(Ordering::SeqCst) {
                        thread::sleep(Duration::from_millis(1));
                    }
                    thread::sleep(Duration::from_millis(1));
                    reach.plate(0, vec![7])?;
                    Ok(wire::Response::Done)
                }
            }
        }
    }

    /// The format of [`One`] over `state`.
    fn format(state: &Arc<State>) -> Format {
        let state = Arc::clone(state);
        let make: GuestMaker = Arc::new(move || Box::new(One::new(&state)));
        let (hosted, declaration) = built_in_hosted(make());
        (formats_of(&hosted, &declaration, &make).next()).expect("its format")
    }

    fn opened(format: &Format, readers: &Arc<Readers>) -> Document {
        let opened = crate::guest::neighbors::Opened {
            path: "a.one".into(),
            length: 3,
            modified: None,
        };
        let around = (readers, &Arc::default());
        let bytes = Arc::new(b"one".to_vec());
        (format.open(bytes, opened, around, None, &JobStop::default()))
            .map(|(document, _)| document)
            .expect("it opens")
    }

    fn draw(document: &Document) -> Result<Vec<Vec<u8>>, FormatError> {
        let file = document.format().expect("no PDF");
        file.draw(1, 72, Tilt::NONE, [0, 0, 1, 1], &Cancel::new())
    }

    /// the draws of three files at once, five each, take no more instances than
    /// the session has for all of them, one alone among them, and every one comes to its end; one
    /// that goes, given back or let go as the memory runs short, is gone before another is made.
    #[test]
    fn the_files_share_one_bound() {
        for most in [1, 2] {
            let state = Arc::new(State::default());
            let format = format(&state);
            let readers = Readers::new(most * INSTANCE_BYTES, IDLE);
            let files: Vec<Document> = (0..3).map(|_| opened(&format, &readers)).collect();
            thread::scope(|scope| {
                for file in files.iter().cycle().take(15) {
                    scope.spawn(move || assert_eq!(draw(file), Ok(vec![vec![7]])));
                }
            });
            // One let go as the memory runs short, another file asking for its place meanwhile.
            for pair in files.windows(2) {
                assert!(draw(&pair[0]).is_ok());
                thread::scope(|scope| {
                    scope.spawn(|| readers.rest_all());
                    thread::sleep(GOES / 2);
                    assert!((0..most).all(|_| draw(&pair[1]).is_ok()));
                });
            }
            // One more is the guest registered, no instance of a file.
            let at_once = state.most.load(Ordering::SeqCst) - 1;
            assert!(at_once <= most as usize, "{at_once} of {most}");
            drop(files);
            let live = state.live.load(Ordering::SeqCst);
            assert_eq!(live, 1, "they go with their files");
        }
    }

    /// an instance that cannot start breaks no file described once. While another
    /// one of the file is there, the draw waits for that one; with none, the draw alone fails, with
    /// the reason, and the file draws again once one starts.
    #[test]
    fn an_instance_that_cannot_start_breaks_no_file() {
        let state = Arc::new(State::default());
        let format = format(&state);
        let readers = Readers::new(4 * INSTANCE_BYTES, IDLE);
        let file = opened(&format, &readers);
        state.fails.store(true, Ordering::SeqCst);
        state.holds.store(true, Ordering::SeqCst);
        thread::scope(|scope| {
            let draws: Vec<_> = (0..3).map(|_| scope.spawn(|| draw(&file))).collect();
            // The one that has the instance holds it while the others try to have theirs.
            thread::sleep(Duration::from_millis(100));
            assert_eq!(state.drawing.load(Ordering::SeqCst), 1);
            state.holds.store(false, Ordering::SeqCst);
            for draw in draws {
                assert_eq!(draw.join().expect("no panic"), Ok(vec![vec![7]]));
            }
        });
        readers.rest_all();
        let Err(FormatError::Refused { code, args }) = draw(&file) else {
            panic!("it cannot draw");
        };
        assert_eq!(code, "format.failed");
        let told = args.iter().any(|(_, value)| value == "no memory");
        assert!(told, "{args:?}");
        state.fails.store(false, Ordering::SeqCst);
        assert_eq!(draw(&file), Ok(vec![vec![7]]), "the file is whole");
    }

    /// a drawing of the former description that fails late breaks that one alone, not the
    /// one the file has by now.
    #[test]
    fn a_late_failure_breaks_its_own_description() {
        let guest = Box::new(One::new(&Arc::default()));
        let share = Readers::new(INSTANCE_BYTES, IDLE).share(&built_in_hosted(guest).0);
        let (former, shown) = (share.describes(), share.describes());
        assert!(share.breaks(former, "late"));
        assert_eq!(share.broken(former).as_deref(), Some("late"));
        assert_eq!(share.broken(shown), None);
    }
}
