//! The thread of one path: it alone touches the
//! file, so a look or a reading that hangs at a share that is gone holds only itself. It sleeps
//! between the looks, wakes the event loop only when it has something to say, and nobody joins it:
//! its last window tells it to end and goes on.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use ifpdf_view_host::disk::DiskHost;
use ifpdf_view_host::watch::{self, Look, Mark, Periods, Rest, Step};
use ifpdf_view_host::{Digest, DocumentInfo, Handle, HostError, Stop, VersionTag};

use super::super::{FileRead, Source, Unread, read_file};
use super::Taken;
use crate::Error;
use crate::guest::Format;
use crate::jobs::Wake;

type Looks = dyn Fn(&Path) -> Option<Look> + Send + Sync;
type Marks = dyn Fn(&Path, u64) -> Result<Mark, HostError> + Send + Sync;
type Reads =
    dyn Fn(&Path, &VersionTag, Range<u64>, &Stop) -> Result<Vec<u8>, HostError> + Send + Sync;
type Digests = dyn Fn(&Path, &VersionTag, u64, &Stop) -> Result<Digest, HostError> + Send + Sync;

/// How the disk is touched: [`watch`], or a test's own way.
pub(in crate::session) struct Ops {
    pub look: Box<Looks>,
    pub mark: Box<Marks>,
    pub digest: Box<Digests>,
    pub read: Box<Reads>,
}

impl Default for Ops {
    fn default() -> Ops {
        Ops {
            look: Box::new(watch::look),
            mark: Box::new(watch::mark),
            digest: Box::new(watch::digest),
            read: Box::new(watch::read),
        }
    }
}

impl Ops {
    /// Reads the file of `source` whole, with what an opening does before it, but without its lock.
    pub(in crate::session) fn read_file(
        &self,
        disk: &DiskHost,
        formats: &[Format],
        source: Source,
        stop: &Stop,
    ) -> Result<FileRead, Unread> {
        let path = |handle: &Handle| disk.path(handle).ok_or(HostError::NotFound);
        let describe = |handle: &Handle| {
            let path = path(handle)?;
            let look = (self.look)(&path).ok_or(HostError::NotFound)?;
            let name = path.file_name().unwrap_or_default();
            Ok(DocumentInfo {
                length: look.length,
                version: look.version,
                display_name: name.to_string_lossy().into_owned(),
                digest: None,
                base: None,
            })
        };
        let read = |handle: &Handle, info: &DocumentInfo, to| {
            (self.read)(&path(handle)?, &info.version, 0..to, stop)
        };
        read_file(disk, formats, source, &describe, &read)
    }
}

/// What the looks are for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::session) struct Asked {
    /// How often to look; none where only a reading is asked for.
    pub looks: Option<Periods>,
    /// A window that shows the file is seen.
    pub seen: bool,
    /// A whole file that changed is reloaded by itself: that reads it, and finds equal bytes.
    pub at_once: bool,
    /// The versions the windows show.
    pub shown: Vec<Look>,
}

/// The one that looks at a path, with no thread and no clock of its own.
pub(in crate::session) struct Looker {
    path: PathBuf,
    ops: Arc<Ops>,
    rest: Option<Rest>,
}

impl Looker {
    pub(in crate::session) fn new(path: PathBuf, ops: Arc<Ops>) -> Looker {
        Looker {
            path,
            ops,
            rest: None,
        }
    }

    /// A version shown that is not the last one taken came: whatever stands there is taken again.
    fn shows(&mut self, look: &Look) {
        if let Some(rest) = &mut self.rest
            && rest.known() != Some(&look.version)
        {
            rest.disturbed();
        }
    }

    fn disturbed(&mut self) {
        if let Some(rest) = &mut self.rest {
            rest.disturbed();
        }
    }

    /// One look at `now`: how long to sleep after it, and the version it found at rest.
    pub(in crate::session) fn turn(
        &mut self,
        asked: &Asked,
        now: Instant,
        stop: &Stop,
    ) -> (Duration, Option<Taken>) {
        let periods = asked.looks.unwrap_or_default();
        let Some(first) = asked.shown.first() else {
            return (periods.idle, None);
        };
        let rest = (self.rest).get_or_insert_with(|| Rest::new(first.version.clone(), periods));
        let found = (self.ops.look)(&self.path);
        let length = found.as_ref().map_or(0, |look| look.length);
        let mut step = rest.look(found, now, |length| {
            asked.shown.iter().any(|shown| shown.length == length)
        });
        if step == Step::Mark {
            step = rest.marked((self.ops.mark)(&self.path, length), now);
        }
        let (look, mark) = match step {
            Step::Sleep(slept) => return (slept, None),
            Step::Mark => return (periods.close, None),
            Step::Taken(look, mark) => (look, mark),
        };
        let compares = |shown: &Look| shown.length == look.length && shown.version != look.version;
        let skips = asked.at_once && mark != Mark::Unfinished;
        let digest = if !skips && asked.shown.iter().any(compares) {
            match (self.ops.digest)(&self.path, &look.version, look.length, stop) {
                Ok(digest) => Some(digest),
                Err(HostError::Changed) => {
                    rest.disturbed();
                    return (periods.close, None);
                }
                // Told without: another version all the same.
                Err(_) => None,
            }
        } else {
            None
        };
        (periods.idle, Some(Taken { look, mark, digest }))
    }
}

/// What a reading does.
type Work = Box<dyn FnOnce(&Stop) -> Result<FileRead, Unread> + Send>;

/// What a thread tells.
pub(in crate::session) enum Told {
    Taken(Taken),
    /// The reading of this number ended.
    Read(u64, Result<FileRead, Unread>),
}

#[derive(Default)]
struct State {
    asked: Asked,
    /// The versions that came to be shown since the last look.
    came: Vec<Look>,
    now: bool,
    disturbed: bool,
    reads: Option<(u64, Work, Stop)>,
    ended: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A path's thread, as the session holds it; dropped, it ends the thread and waits for nothing.
pub(in crate::session) struct Thread {
    shared: Arc<Shared>,
    told: Receiver<Told>,
    /// Stops a comparison as the thread ends.
    stop: Stop,
    reading: Option<(u64, Stop)>,
    next: u64,
}

impl Thread {
    pub(in crate::session) fn start(
        path: PathBuf,
        asked: Asked,
        ops: Arc<Ops>,
        wake: Wake,
    ) -> Thread {
        let shared = Arc::new(Shared::default());
        shared.lock().asked = asked;
        let (tell, told) = mpsc::channel();
        let stop = Stop::new();
        let (own, stops) = (Arc::clone(&shared), stop.clone());
        // Where the system gives no thread, a reading is answered by the channel's end.
        let started = std::thread::Builder::new()
            .name("file".into())
            .spawn(move || work(&own, Looker::new(path, ops), &tell, &wake, &stops));
        if let Err(error) = started {
            tracing::warn!(%error, "no thread for a file");
        }
        Thread {
            shared,
            told,
            stop,
            reading: None,
            next: 0,
        }
    }

    /// What the looks are for now.
    pub(in crate::session) fn sync(&self, asked: Asked) {
        let mut state = self.shared.lock();
        if state.asked == asked {
            return;
        }
        let came = |look: &&Look| !state.asked.shown.contains(look);
        let came: Vec<Look> = asked.shown.iter().filter(came).cloned().collect();
        state.came.extend(came);
        state.asked = asked;
        self.shared.wake.notify_one();
    }

    /// Whether any window that shows the file is seen.
    pub(in crate::session) fn see(&self, seen: bool) {
        self.shared.lock().asked.seen = seen;
        self.shared.wake.notify_one();
    }

    /// Looks at once.
    pub(in crate::session) fn look(&self) {
        self.shared.lock().now = true;
        self.shared.wake.notify_one();
    }

    /// The version last found was still being written, or could not be read: whatever stands there is
    /// told again once at rest.
    pub(in crate::session) fn disturb(&self) {
        self.shared.lock().disturbed = true;
        self.shared.wake.notify_one();
    }

    /// Reads the file by `work`, or joins the reading that runs: one for all who wait for it. Its
    /// number.
    pub(in crate::session) fn read(&mut self, work: Work) -> u64 {
        if let Some((number, _)) = &self.reading {
            return *number;
        }
        self.next += 1;
        let stop = Stop::new();
        self.reading = Some((self.next, stop.clone()));
        self.shared.lock().reads = Some((self.next, work, stop));
        self.shared.wake.notify_one();
        self.next
    }

    /// Nobody waits for the reading any more.
    pub(in crate::session) fn stop_reading(&mut self) {
        if let Some((_, stop)) = self.reading.take() {
            stop.stop();
        }
    }

    /// The next thing told.
    pub(in crate::session) fn told(&mut self) -> Option<Told> {
        match self.told.try_recv() {
            Ok(told) => {
                if let Told::Read(number, _) = &told {
                    self.reading = self.reading.take().filter(|(own, _)| own != number);
                }
                Some(told)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                let (number, _) = self.reading.take()?;
                let ended = Error::new("job.panicked").arg("message", "the file's thread ended");
                Some(Told::Read(number, Err(Unread::Refused(ended))))
            }
        }
    }
}

impl Drop for Thread {
    fn drop(&mut self) {
        self.stop_reading();
        self.stop.stop();
        self.shared.lock().ended = true;
        self.shared.wake.notify_one();
    }
}

enum Next {
    Read(u64, Work, Stop),
    Look(Asked, Vec<Look>, bool),
}

fn work(shared: &Shared, mut looker: Looker, tell: &Sender<Told>, wake: &Wake, stop: &Stop) {
    let idle = |state: &State| state.asked.looks.unwrap_or_default().idle;
    let mut due = Instant::now() + idle(&shared.lock());
    loop {
        let next = {
            let mut state = shared.lock();
            loop {
                if state.ended {
                    return;
                }
                if let Some((number, work, stop)) = state.reads.take() {
                    break Next::Read(number, work, stop);
                }
                if state.asked.looks.is_none() || !state.asked.seen {
                    state = shared
                        .wake
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner);
                    continue;
                }
                let now = Instant::now();
                if std::mem::take(&mut state.now) || now >= due {
                    let came = std::mem::take(&mut state.came);
                    let disturbed = std::mem::take(&mut state.disturbed);
                    break Next::Look(state.asked.clone(), came, disturbed);
                }
                state = (shared.wake.wait_timeout(state, due - now))
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
        };
        let told = match next {
            Next::Read(number, work, stop) => Some(Told::Read(number, work(&stop))),
            Next::Look(asked, came, disturbed) => {
                for look in &came {
                    looker.shows(look);
                }
                if disturbed {
                    looker.disturbed();
                }
                let (slept, taken) = looker.turn(&asked, Instant::now(), stop);
                due = Instant::now() + slept;
                taken.map(Told::Taken)
            }
        };
        if let Some(told) = told {
            if tell.send(told).is_err() {
                return;
            }
            wake();
        }
    }
}
