//! The job layer: long work (opening, rendering, measuring) runs on worker threads,
//! never on the interface thread. A job runs under `catch_unwind`: a panic is
//! [`JobError::Panicked`], and the worker takes the next job. The layer owns stopping: a job
//! registers with [`JobStop::on_stop`] what stopping must set (the engine's cancel flag of a
//! render, the host's stop flag of a read), so one stop reaches every flag, and this crate
//! depends on neither.
//!
//! Beside the workers that draw stand two lanes for work that would hold them long: one apart
//! ([`Jobs::spawn_apart`]) for the makings of PDFs, and one
//! for the readings of the files being opened ([`Jobs::spawn_reading`]), which would else wait behind
//! two makings of a minute. A short job that the pointer waits for, or every opening, the reading of
//! a profile given for the files opened, runs on a thread of its own at once ([`Jobs::spawn_alone`]).

use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use crate::Error;

/// What a job gives: any value, or an error.
pub type JobResult = Result<Box<dyn Any + Send>, JobError>;

/// A refusal of a job.
#[non_exhaustive]
#[derive(Debug)]
pub enum JobError {
    /// The job panicked; the panic's message.
    Panicked(String),
    /// The job saw its stop and ended.
    Stopped,
    /// The job failed.
    Failed(Error),
}

impl JobError {
    /// The error a person reads: `job.panicked` with the message, `job.stopped`, or the job's own.
    pub fn to_error(&self) -> Error {
        match self {
            JobError::Panicked(message) => Error::new("job.panicked").arg("message", message),
            JobError::Stopped => Error::new("job.stopped"),
            JobError::Failed(error) => error.clone(),
        }
    }
}

/// Long work: a closure run once on a worker thread with its stop.
pub struct Job(Box<dyn FnOnce(&JobStop) -> JobResult + Send>);

impl Job {
    pub fn new(work: impl FnOnce(&JobStop) -> JobResult + Send + 'static) -> Job {
        Job(Box::new(work))
    }

    /// Does the work within another job, by the stop of that one: what follows it stays one job.
    pub fn run(self, stop: &JobStop) -> JobResult {
        (self.0)(stop)
    }
}

type Hook = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct StopState {
    stopped: bool,
    hooks: Vec<Hook>,
}

/// The stop of a job: clones share it. Stopping sets the flag and calls every hook registered,
/// once; a hook registered after the stop is called at once.
#[derive(Clone, Default)]
pub struct JobStop(Arc<Mutex<StopState>>);

impl JobStop {
    pub fn new() -> JobStop {
        JobStop::default()
    }

    /// Registers what stopping must set.
    pub fn on_stop(&self, hook: impl FnOnce() + Send + 'static) {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if state.stopped {
            drop(state);
            hook();
        } else {
            state.hooks.push(Box::new(hook));
        }
    }

    /// Stops the job: sets the flag and calls the hooks.
    pub fn stop(&self) {
        let hooks = {
            let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            state.stopped = true;
            std::mem::take(&mut state.hooks)
        };
        for hook in hooks {
            hook();
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .stopped
    }
}

/// A job given to the pool: its stop and its result once done.
pub struct JobHandle {
    stop: JobStop,
    result: Receiver<JobResult>,
    ran: Ran,
}

/// When a job began and ended on its thread, written before its result is sent.
type Ran = Arc<OnceLock<(Instant, Instant)>>;

impl JobHandle {
    /// Stops the job.
    pub fn stop(&self) {
        self.stop.stop();
    }

    /// The job's stop, to stop it from elsewhere.
    pub fn stopper(&self) -> JobStop {
        self.stop.clone()
    }

    /// When the job began and ended on its thread, once its result is there; `None` for one that
    /// never ran.
    pub fn ran(&self) -> Option<(Instant, Instant)> {
        self.ran.get().copied()
    }

    /// The result, if the job is done; never waits.
    pub fn try_result(&self) -> Option<JobResult> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(JobError::Panicked(
                "the worker ended without a result".to_string(),
            ))),
        }
    }

    /// Waits for the result: for a headless runner, never on the interface thread.
    pub fn wait(self) -> JobResult {
        self.result.recv().unwrap_or_else(|_| {
            Err(JobError::Panicked(
                "the worker ended without a result".to_string(),
            ))
        })
    }
}

/// How long before its deadline [`finish`] tells the jobs to stop: the time for one piece of a file
/// and the removal of the temporary one.
const STOP_BEFORE: Duration = Duration::from_millis(300);

/// Lets `saves` end by themselves until 300 ms before `deadline`, then tells the rest to stop and
/// waits for them until `deadline`. A save that fails or does not end is told in the
/// program's log alone, for no window is left.
pub(crate) fn finish(mut saves: Vec<JobHandle>, deadline: Instant) {
    let ended = |save: &JobHandle, by: Instant| {
        let left = by.saturating_duration_since(Instant::now());
        let error = match save.result.recv_timeout(left) {
            Ok(Ok(_)) => return true,
            Ok(Err(error)) => error.to_error(),
            Err(RecvTimeoutError::Timeout) => return false,
            Err(RecvTimeoutError::Disconnected) => Error::new("job.stopped"),
        };
        tracing::warn!(
            code = error.code,
            "a file is not saved at the program's end"
        );
        true
    };
    let by = deadline.checked_sub(STOP_BEFORE).unwrap_or(deadline);
    saves.retain(|save| !ended(save, by));
    for save in &saves {
        save.stop();
    }
    saves.retain(|save| !ended(save, deadline));
    if !saves.is_empty() {
        let files = saves.len();
        tracing::warn!(files, "files are still being saved at the program's end");
    }
}

/// What a worker is given: the job, its stop, where its result and its time go and its key among
/// the live jobs of the pool.
type Task = (Job, JobStop, Sender<JobResult>, Ran, u64);

/// Called after each result is sent: the Window's event loop wakes by it, with no timer.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// The stops of the jobs given and not yet done, by key, so dropping the pool reaches them.
#[derive(Default)]
struct Live {
    next: u64,
    stops: HashMap<u64, JobStop>,
    /// Set by dropping the pool under the same lock that takes the stops, before any stop is
    /// set. The stops are set one by one: a running job may see its stop and end before a queued
    /// job's stop is set, so the worker checks this flag, not only the job's stop, before it
    /// runs a job it takes.
    closed: bool,
}

/// The most threads of the lane apart: one heavy file does not hold up the rest, and the memory of a
/// making counts twice at most.
const APART: usize = 2;

/// The stack of a thread of a lane, which calls an extension's maker of PDFs: an overflow is no panic, but ends
/// the program, and the default is 2 MiB (<https://doc.rust-lang.org/std/thread/#stack-size>).
pub(crate) const STACK: usize = 8 << 20;

/// A lane beside the pool: its queue, and the threads that run it, which end when nothing is queued.
struct Lane {
    /// What its jobs are, for the log.
    of: &'static str,
    /// The most threads at once.
    most: usize,
    tasks: VecDeque<Task>,
    /// The threads that have not decided to end.
    threads: usize,
    /// The stops of the jobs that run.
    running: Vec<JobStop>,
    closed: bool,
}

impl Lane {
    fn new(of: &'static str, most: usize) -> Arc<Mutex<Lane>> {
        Arc::new(Mutex::new(Lane {
            of,
            most,
            tasks: VecDeque::new(),
            threads: 0,
            running: Vec::new(),
            closed: false,
        }))
    }
}

struct Queue {
    tasks: VecDeque<Task>,
    closed: bool,
    /// The collect round's number: a worker that has not seen it collects once.
    collect_gen: u64,
    /// The workers whose collect of this round has not ended.
    collecting: usize,
}

struct Shared {
    queue: Mutex<Queue>,
    wake_workers: Condvar,
    workers: usize,
}

impl Shared {
    /// Begins a collect round of every worker, in place of one not ended; its number, or `None`
    /// for a closed pool.
    fn begin_collects(&self) -> Option<u64> {
        let mut q = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        if q.closed {
            return None;
        }
        q.collect_gen = q.collect_gen.wrapping_add(1);
        q.collecting = self.workers;
        self.wake_workers.notify_all();
        Some(q.collect_gen)
    }

    /// Notes a worker's collect of `round` ended; whether it was the round's last.
    fn end_collect(&self, round: u64) -> bool {
        let mut q = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        if q.collect_gen != round {
            return false;
        }
        q.collecting = q.collecting.saturating_sub(1);
        q.collecting == 0
    }
}

/// Handle for requesting every idle worker of a [`Jobs`] pool to run its reclaim hook.
#[derive(Clone)]
pub struct ReclaimHandle(Arc<Shared>);

impl ReclaimHandle {
    /// Wakes every idle worker to run the pool's `collect` hook once, the last of them to end it
    /// once more ([`Jobs::with_hooks`]).
    pub fn reclaim(&self) {
        self.0.begin_collects();
    }
}

/// A pool of worker threads. Dropping it stops every queued and running job and never waits for
/// a worker: a queued one never runs and is answered [`JobError::Stopped`], a running one sees
/// its stop.
pub struct Jobs {
    shared: Arc<Shared>,
    apart: Arc<Mutex<Lane>>,
    readings: Arc<Mutex<Lane>>,
    live: Arc<Mutex<Live>>,
    wake: Option<Wake>,
    collect: Option<Wake>,
}

impl Jobs {
    /// A pool of `threads` workers, at least one; `wake`, if given, is called after each result
    /// is sent.
    pub fn new(threads: usize, wake: Option<Wake>) -> Jobs {
        Jobs::with_hooks(threads, wake, None, None)
    }

    /// A pool as [`Jobs::new`] makes it whose workers each run `start` once as they start.
    ///
    pub fn with_start(threads: usize, wake: Option<Wake>, start: Option<Wake>) -> Jobs {
        Jobs::with_hooks(threads, wake, start, None)
    }

    /// A pool as [`Jobs::with_start`] makes it whose workers also run `collect` when asked via
    /// [`Jobs::reclaim`], [`ReclaimHandle::reclaim`], or after an abandoned job finishes.
    /// The last worker of such a round collects once more: mimalloc lets one thread
    /// purge at a time (`mi_arenas_try_purge`, `c_src/mimalloc/v3/src/arena.c` of
    /// `libmimalloc-sys` 0.1.49), so what the others freed after it had passed waits for this one.
    pub fn with_hooks(
        threads: usize,
        wake: Option<Wake>,
        start: Option<Wake>,
        collect: Option<Wake>,
    ) -> Jobs {
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue {
                tasks: VecDeque::new(),
                closed: false,
                collect_gen: 0,
                collecting: 0,
            }),
            wake_workers: Condvar::new(),
            workers: threads.max(1),
        });
        let live = Arc::new(Mutex::new(Live::default()));
        for _ in 0..shared.workers {
            let shared = Arc::clone(&shared);
            let live = Arc::clone(&live);
            let wake = wake.clone();
            let start = start.clone();
            let collect = collect.clone();
            // The handle is dropped: the worker is detached and ends when the pool closes.
            std::thread::spawn(move || {
                if let Some(start) = start {
                    // A panicking reader must not end the worker.
                    let _ = catch_unwind(AssertUnwindSafe(&*start));
                }
                work(&shared, &live, wake.as_deref(), collect.as_deref());
            });
        }
        Jobs {
            apart: Lane::new("making", APART),
            readings: Lane::new("reading", shared.workers),
            shared,
            live,
            wake,
            collect,
        }
    }

    /// The pool's workers, the threads of the lanes not among them: they draw nothing.
    pub fn workers(&self) -> usize {
        self.shared.workers
    }

    /// What the pool calls after each result, to wake the loop from elsewhere; nothing where it
    /// was given none.
    pub fn waker(&self) -> Wake {
        self.wake.clone().unwrap_or_else(|| Arc::new(|| {}))
    }

    /// Wakes every idle worker to collect, as [`ReclaimHandle::reclaim`].
    pub fn reclaim(&self) {
        self.reclaim_handle().reclaim();
    }

    /// A handle that requests worker reclaim without borrowing the pool.
    pub fn reclaim_handle(&self) -> ReclaimHandle {
        ReclaimHandle(Arc::clone(&self.shared))
    }

    /// A job's stop, its key among the live ones.
    fn enter(&self) -> (JobStop, u64) {
        let stop = JobStop::new();
        let mut live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
        let key = live.next;
        live.next += 1;
        live.stops.insert(key, stop.clone());
        (stop, key)
    }

    /// The jobs given so far, those of the lanes among them.
    #[cfg(test)]
    pub(crate) fn given(&self) -> u64 {
        let live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
        live.next
    }

    /// Gives a job to the lane apart: at most [`APART`] of them run at once, on threads of its own
    /// with a stack of [`STACK`], and none keeps a worker of the pool from drawing. A thread is made as
    /// a job comes and ends when nothing is queued: what a job made on it is not left with a thread
    /// that sleeps, whose memory no [`ReclaimHandle`] asks for. Where the system gives no thread and
    /// none runs, the handle answers as for a worker that ended.
    pub fn spawn_apart(&self, job: Job) -> JobHandle {
        self.spawn_in(&self.apart, job)
    }

    /// Gives the reading of a file to a lane of its own, as [`Jobs::spawn_apart`] gives a making: at
    /// most as many run at once as the pool has workers, for each may take gigabytes, and none waits
    /// for a making.
    pub fn spawn_reading(&self, job: Job) -> JobHandle {
        self.spawn_in(&self.readings, job)
    }

    fn spawn_in(&self, to: &Arc<Mutex<Lane>>, job: Job) -> JobHandle {
        let (stop, key) = self.enter();
        let (sender, result) = mpsc::channel();
        let ran = Ran::default();
        let handle = JobHandle {
            stop: stop.clone(),
            result,
            ran: Arc::clone(&ran),
        };
        let mut lane = to.lock().unwrap_or_else(PoisonError::into_inner);
        if lane.closed {
            return handle;
        }
        lane.tasks.push_back((job, stop, sender, ran, key));
        if lane.threads >= lane.most {
            if lane.running.iter().filter(|stop| stop.is_stopped()).count() >= lane.most {
                tracing::warn!(
                    of = lane.of,
                    "a job waits: those stopped before it have not returned"
                );
            }
            return handle;
        }
        let (own, live) = (Arc::clone(to), Arc::clone(&self.live));
        let (wake, collect) = (self.wake.clone(), self.collect.clone());
        // The handle is dropped: the thread is detached and ends when nothing is queued.
        let started = std::thread::Builder::new()
            .stack_size(STACK)
            .spawn(move || work_lane(&own, &live, wake.as_deref(), collect.as_deref()));
        match started {
            Ok(_) => lane.threads += 1,
            Err(error) => {
                tracing::warn!(%error, of = lane.of, "no thread for a job");
                if lane.threads == 0 {
                    let tasks = std::mem::take(&mut lane.tasks);
                    drop(lane);
                    self.unrun(tasks);
                }
            }
        }
        handle
    }

    /// Runs a job at once on a thread of its own, without a queue and without a collect after it: for
    /// work of some milliseconds that is to stand behind neither the tiles nor a making.
    ///
    /// It wakes the loop, and closing the pool stops it.
    /// Where the system gives no thread, the handle answers as for a worker that ended.
    pub fn spawn_alone(&self, job: Job) -> JobHandle {
        let (stop, key) = self.enter();
        let (sender, result) = mpsc::channel();
        let ran = Ran::default();
        let handle = JobHandle {
            stop: stop.clone(),
            result,
            ran: Arc::clone(&ran),
        };
        let (live, wake) = (Arc::clone(&self.live), self.wake.clone());
        let task = (job, stop, sender, ran, key);
        // The handle is dropped: the thread is detached and ends with its job.
        let started = std::thread::Builder::new()
            .name("asked alone".to_string())
            .spawn(move || {
                run(task, &live);
                call(wake.as_deref());
            });
        if let Err(error) = started {
            tracing::warn!(%error, "no thread for a question");
            let mut live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
            live.stops.remove(&key);
            drop(live);
            call(self.wake.as_deref());
        }
        handle
    }

    /// Drops jobs no thread will run. The loop is woken, for no worker is there to do it.
    fn unrun(&self, tasks: VecDeque<Task>) {
        for (.., key) in &tasks {
            let mut live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
            live.stops.remove(key);
        }
        drop(tasks);
        call(self.wake.as_deref());
    }

    /// Gives a job to the pool.
    pub fn spawn(&self, job: Job) -> JobHandle {
        let (stop, key) = self.enter();
        let (sender, result) = mpsc::channel();
        let ran = Ran::default();
        let mut q = self
            .shared
            .queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !q.closed {
            q.tasks
                .push_back((job, stop.clone(), sender, Arc::clone(&ran), key));
            self.shared.wake_workers.notify_one();
        }
        JobHandle { stop, result, ran }
    }
}

impl Drop for Jobs {
    fn drop(&mut self) {
        let mut tasks = {
            let mut q = self
                .shared
                .queue
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            q.closed = true;
            self.shared.wake_workers.notify_all();
            std::mem::take(&mut q.tasks)
        };
        for lane in [&self.apart, &self.readings] {
            let mut lane = lane.lock().unwrap_or_else(PoisonError::into_inner);
            lane.closed = true;
            tasks.append(&mut lane.tasks);
        }
        let stops: Vec<JobStop> = {
            let mut live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
            live.closed = true;
            live.stops.drain().map(|(_, stop)| stop).collect()
        };
        for stop in stops {
            stop.stop();
        }
        for (job, _, result, ..) in tasks {
            drop(job);
            let _ = result.send(Err(JobError::Stopped));
            call(self.wake.as_deref());
        }
    }
}

enum Action {
    Exit,
    Run(Task),
    Collect(u64),
}

/// Runs the pool's `collect` hook on a worker, once more for the last one of `round`.
fn run_collect(shared: &Shared, collect: &(dyn Fn() + Send + Sync), round: Option<u64>) {
    // A panicking hook must not end the worker.
    let _ = catch_unwind(AssertUnwindSafe(collect));
    if round.is_some_and(|round| shared.end_collect(round)) {
        let _ = catch_unwind(AssertUnwindSafe(collect));
    }
}

fn work(
    shared: &Shared,
    live: &Mutex<Live>,
    wake: Option<&(dyn Fn() + Send + Sync)>,
    collect: Option<&(dyn Fn() + Send + Sync)>,
) {
    let mut seen_collect = 0u64;
    loop {
        let action = {
            let mut q = shared.queue.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                if q.closed {
                    break Action::Exit;
                }
                if let Some(task) = q.tasks.pop_front() {
                    break Action::Run(task);
                }
                if seen_collect != q.collect_gen {
                    seen_collect = q.collect_gen;
                    break Action::Collect(seen_collect);
                }
                q = shared
                    .wake_workers
                    .wait(q)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        };
        match action {
            Action::Exit => return,
            Action::Collect(round) => {
                if let Some(collect) = collect {
                    run_collect(shared, collect, Some(round));
                }
            }
            Action::Run(task) => {
                let abandoned = !run(task, live);
                if abandoned && let Some(collect) = collect {
                    let round = shared.begin_collects();
                    seen_collect = round.unwrap_or(seen_collect);
                    run_collect(shared, collect, round);
                }
                call(wake);
            }
        }
    }
}


fn run((Job(run), stop, result, ran, key): Task, live: &Mutex<Live>) -> bool {
    let closed = live.lock().unwrap_or_else(PoisonError::into_inner).closed;
    let outcome = if closed || stop.is_stopped() {
        drop(run);
        Err(JobError::Stopped)
    } else {
        let began = Instant::now();
        let outcome = catch_unwind(AssertUnwindSafe(|| run(&stop)))
            .unwrap_or_else(|payload| Err(JobError::Panicked(panic_message(payload.as_ref()))));
        let _ = ran.set((began, Instant::now()));
        outcome
    };
    drop(stop);
    live.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .stops
        .remove(&key);
    result.send(outcome).is_ok()
}

/// Calls a hook of the pool, if it has one: one that panics ends neither a thread nor the drop.
fn call(hook: Option<&(dyn Fn() + Send + Sync)>) {
    if let Some(hook) = hook {
        let _ = catch_unwind(AssertUnwindSafe(hook));
    }
}

/// A thread of a lane. After each job it wakes the loop and only then collects: on a heap of
/// a gigabyte that takes a quarter of a second, which nobody should wait for. It decides to end under
/// the queue's lock, so no job stays behind it.
fn work_lane(
    lane: &Mutex<Lane>,
    live: &Mutex<Live>,
    wake: Option<&(dyn Fn() + Send + Sync)>,
    collect: Option<&(dyn Fn() + Send + Sync)>,
) {
    loop {
        let task = {
            let mut lane = lane.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(task) = lane.tasks.pop_front() else {
                lane.threads = lane.threads.saturating_sub(1);
                return;
            };
            lane.running.push(task.1.clone());
            task
        };
        let stop = task.1.clone();
        run(task, live);
        (lane.lock().unwrap_or_else(PoisonError::into_inner).running)
            .retain(|running| !Arc::ptr_eq(&running.0, &stop.0));
        drop(stop);
        call(wake);
        call(collect);
    }
}

/// The message of a panic's payload.
pub(crate) fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_string()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "a panic without a message".to_string()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Condvar, Mutex, Weak, mpsc};
    use std::thread::ThreadId;
    use std::time::{Duration, Instant};

    use super::{Job, JobError, Jobs};

    const TIMEOUT: Duration = Duration::from_secs(5);

    /// The collects of one round of `count` workers: each worker's own, then the last worker's
    /// second one. The threads and what each collect saw.
    fn wait_round(
        rx: &mpsc::Receiver<(ThreadId, Option<usize>)>,
        count: usize,
    ) -> (HashSet<ThreadId>, Vec<Option<usize>>) {
        let deadline = Instant::now() + TIMEOUT;
        let next = || {
            let left = deadline.saturating_duration_since(Instant::now());
            rx.recv_timeout(left)
        };
        let mut threads = HashSet::new();
        let mut counts = Vec::new();
        for _ in 0..count {
            let (id, strong) = next().expect("every worker should run collect within timeout");
            threads.insert(id);
            counts.push(strong);
        }
        assert_eq!(threads.len(), count, "each worker once before any twice");
        let (id, strong) = next().expect("the last worker should run collect once more");
        assert!(threads.contains(&id));
        counts.push(strong);
        (threads, counts)
    }

    /// a round runs `collect` on every worker, the last of them once more,
    /// both when asked and after an abandoned job, what the job held dropped first; a pool
    /// dropped is not held by its handle.
    #[test]
    fn reclaim_runs_on_every_worker_and_after_abandoned_job() {
        let (collect_tx, collect_rx) = mpsc::channel::<(ThreadId, Option<usize>)>();
        let watched: Arc<Mutex<Option<Weak<u8>>>> = Arc::new(Mutex::new(None));
        let watched_hook = Arc::clone(&watched);
        let collect: super::Wake = Arc::new(move || {
            let strong = watched_hook
                .lock()
                .expect("watched lock")
                .as_ref()
                .map(Weak::strong_count);
            let _ = collect_tx.send((std::thread::current().id(), strong));
        });

        let jobs = Jobs::with_hooks(3, None, None, Some(collect));

        // Axis 1: idle broadcast wakes all 3 distinct workers.
        jobs.reclaim();
        let (idle_threads, _) = wait_round(&collect_rx, 3);

        // Axis 2: stopped queued abandoned job drops `run` before collect and broadcasts to all 3 workers.
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let (busy_tx, busy_rx) = mpsc::channel::<()>();
        let mut holders = Vec::new();
        for _ in 0..3 {
            let gate = Arc::clone(&gate);
            let busy_tx = busy_tx.clone();
            holders.push(jobs.spawn(Job::new(move |_| {
                let _ = busy_tx.send(());
                let (lock, cvar) = &*gate;
                let mut open = lock.lock().expect("gate lock");
                while !*open {
                    open = cvar.wait(open).expect("gate wait");
                }
                Ok(Box::new(()))
            })));
        }
        for _ in 0..3 {
            busy_rx
                .recv_timeout(TIMEOUT)
                .expect("all 3 workers should become busy");
        }

        let payload = Arc::new(42u8);
        let weak = Arc::downgrade(&payload);
        *watched.lock().expect("watched lock") = Some(weak);
        let abandoned = jobs.spawn(Job::new(move |_| {
            let _held = &payload;
            Ok(Box::new(()))
        }));
        abandoned.stop();
        drop(abandoned);

        // Release the 3 holder jobs so one worker pops the stopped abandoned job.
        {
            let (lock, cvar) = &*gate;
            *lock.lock().expect("gate lock") = true;
            cvar.notify_all();
        }
        for h in holders {
            assert!(h.wait().is_ok());
        }

        let (abandoned_threads, strong_counts) = wait_round(&collect_rx, 3);
        assert_eq!(abandoned_threads, idle_threads);
        assert!(
            strong_counts.iter().all(|c| *c == Some(0)),
            "captured payload must be dropped before collect runs: {strong_counts:?}"
        );

        // Axis 3: dropping Jobs with a live ReclaimHandle does not hang; late reclaim is a no-op.
        let handle = jobs.reclaim_handle();
        drop(jobs);
        handle.reclaim();
        assert!(collect_rx.recv_timeout(Duration::from_millis(50)).is_err());
    }

    /// Told on a channel as the thread that set it ends.
    struct Ends(mpsc::Sender<ThreadId>);

    impl Drop for Ends {
        fn drop(&mut self) {
            let _ = self.0.send(std::thread::current().id());
        }
    }

    thread_local! {
        static ENDS: RefCell<Option<Ends>> = const { RefCell::new(None) };
    }

    /// of three jobs apart two run and the third waits for
    /// one to end; with nothing queued the threads end, and a job given then still runs. Each result
    /// wakes the loop before the thread collects.
    #[test]
    fn two_run_apart_and_the_next_waits() {
        let (wakes, collects) = (Arc::new(AtomicUsize::new(0)), AtomicUsize::new(0));
        let early = Arc::new(AtomicUsize::new(0));
        let wake: super::Wake = {
            let wakes = Arc::clone(&wakes);
            Arc::new(move || {
                wakes.fetch_add(1, Ordering::SeqCst);
            })
        };
        let collect: super::Wake = {
            let early = Arc::clone(&early);
            Arc::new(move || {
                let nth = collects.fetch_add(1, Ordering::SeqCst) + 1;
                if wakes.load(Ordering::SeqCst) < nth {
                    early.fetch_add(1, Ordering::SeqCst);
                }
            })
        };
        let jobs = Jobs::with_hooks(1, Some(wake), None, Some(collect));
        let (started, starts) = mpsc::channel::<usize>();
        let (ended, ends) = mpsc::channel::<ThreadId>();
        let job = |at: usize| {
            let (started, ended) = (started.clone(), ended.clone());
            let (go, wait) = mpsc::channel::<()>();
            let handle = jobs.spawn_apart(Job::new(move |_| {
                ENDS.with(|own| _ = own.borrow_mut().get_or_insert_with(|| Ends(ended)));
                let _ = started.send(at);
                let _ = wait.recv_timeout(TIMEOUT);
                Ok(Box::new(at))
            }));
            (handle, go)
        };
        let ((first, go_first), (second, go_second), (third, go_third)) = (job(1), job(2), job(3));
        let run: HashSet<usize> = (0..2)
            .map(|_| starts.recv_timeout(TIMEOUT).expect("two run"))
            .collect();
        assert_eq!(run, HashSet::from([1, 2]));
        assert!(
            starts.recv_timeout(Duration::from_millis(50)).is_err(),
            "a third runs beside two"
        );
        go_first.send(()).expect("the first waits");
        assert_eq!(starts.recv_timeout(TIMEOUT), Ok(3), "the third runs");
        for go in [go_second, go_third] {
            go.send(()).expect("it waits");
        }
        for handle in [first, second, third] {
            assert!(handle.wait().is_ok());
        }
        let threads: HashSet<ThreadId> = (0..2)
            .map(|_| ends.recv_timeout(TIMEOUT).expect("a thread ends"))
            .collect();
        assert_eq!(threads.len(), 2);

        let (late, go) = job(4);
        go.send(()).expect("it waits");
        assert!(late.wait().is_ok(), "a job after the last thread ended");
        ends.recv_timeout(TIMEOUT).expect("its thread ends");
        assert_eq!(early.load(Ordering::SeqCst), 0, "a collect before the wake");
    }

    /// dropping the pool stops what runs apart and answers
    /// what is queued there, which never runs, and waits for neither.
    #[test]
    fn a_dropped_pool_ends_the_lane_apart() {
        let jobs = Jobs::new(1, None);
        let (told, tells) = mpsc::channel::<&str>();
        let mut held = Vec::new();
        for _ in 0..2 {
            let told = told.clone();
            let (go, wait) = mpsc::channel::<()>();
            let handle = jobs.spawn_apart(Job::new(move |stop| {
                let _ = told.send("runs");
                let start = Instant::now();
                while !stop.is_stopped() && start.elapsed() < TIMEOUT {
                    std::thread::sleep(Duration::from_millis(1));
                }
                let _ = told.send(if stop.is_stopped() { "stopped" } else { "late" });
                let _ = wait.recv_timeout(TIMEOUT);
                Ok(Box::new(()))
            }));
            held.push((handle, go));
        }
        for _ in 0..2 {
            assert_eq!(tells.recv_timeout(TIMEOUT), Ok("runs"));
        }
        let third = jobs.spawn_apart(Job::new(move |_| {
            let _ = told.send("the third runs");
            Ok(Box::new(()))
        }));
        drop(jobs);
        assert!(
            matches!(third.try_result(), Some(Err(JobError::Stopped))),
            "the queued one is answered by the drop"
        );
        for _ in 0..2 {
            assert_eq!(tells.recv_timeout(TIMEOUT), Ok("stopped"));
        }
        for (handle, go) in held {
            go.send(()).expect("it still holds");
            assert!(handle.wait().is_ok());
        }
        assert_eq!(
            tells.recv_timeout(TIMEOUT),
            Err(mpsc::RecvTimeoutError::Disconnected),
            "the third never runs"
        );
    }

    /// a reading keeps no worker from its jobs and waits for no making; past as many as the
    /// pool has workers the next one waits.
    #[test]
    fn a_reading_waits_for_neither_the_pool_nor_a_making() {
        let jobs = Jobs::new(1, None);
        let (told, tells) = mpsc::channel::<&str>();
        let held = |name: &'static str| {
            let told = told.clone();
            let (go, wait) = mpsc::channel::<()>();
            let job = Job::new(move |_| {
                let _ = told.send(name);
                let _ = wait.recv_timeout(TIMEOUT);
                Ok(Box::new(()))
            });
            (job, go)
        };
        let mut goes = Vec::new();
        for _ in 0..2 {
            let (job, go) = held("a making");
            goes.push((jobs.spawn_apart(job), go));
            assert_eq!(tells.recv_timeout(TIMEOUT), Ok("a making"));
        }
        let (job, go) = held("a reading");
        let reading = jobs.spawn_reading(job);
        assert_eq!(tells.recv_timeout(TIMEOUT), Ok("a reading"));
        let (job, go_next) = held("the next reading");
        goes.push((jobs.spawn_reading(job), go_next));
        let (job, go_drawn) = held("the pool");
        goes.push((jobs.spawn(job), go_drawn));
        assert_eq!(tells.recv_timeout(TIMEOUT), Ok("the pool"));
        assert!(
            tells.recv_timeout(Duration::from_millis(50)).is_err(),
            "one reading more than the workers"
        );
        go.send(()).expect("it waits");
        assert!(reading.wait().is_ok());
        assert_eq!(tells.recv_timeout(TIMEOUT), Ok("the next reading"));
        for (handle, go) in goes {
            go.send(()).expect("it waits");
            assert!(handle.wait().is_ok());
        }
    }

    /// a job alone waits for no worker, and wakes the loop;
    /// closing the pool stops one that runs.
    #[test]
    fn a_job_alone_waits_for_no_worker() {
        let (woken, wakes) = mpsc::channel::<()>();
        let jobs = Jobs::new(1, Some(Arc::new(move || _ = woken.send(()))));
        let (told, tells) = mpsc::channel::<&str>();
        let (go, wait) = mpsc::channel::<()>();
        let begun = told.clone();
        let blocked = jobs.spawn(Job::new(move |_| {
            let _ = begun.send("the worker is taken");
            let _ = wait.recv_timeout(TIMEOUT);
            Ok(Box::new(()))
        }));
        assert_eq!(tells.recv_timeout(TIMEOUT), Ok("the worker is taken"));
        let alone = jobs.spawn_alone(Job::new(|_| Ok(Box::new(7_usize))));
        assert_eq!(wakes.recv_timeout(TIMEOUT), Ok(()), "it wakes the loop");
        let answer = alone.try_result().expect("ended before the wake");
        let answer = answer.map(|value| value.downcast::<usize>().ok());
        assert_eq!(answer.ok().flatten().as_deref(), Some(&7));
        assert!(blocked.try_result().is_none(), "the worker is taken still");

        let runs = jobs.spawn_alone(Job::new(move |stop| {
            let _ = told.send("runs");
            let start = Instant::now();
            while !stop.is_stopped() && start.elapsed() < TIMEOUT {
                std::thread::sleep(Duration::from_millis(1));
            }
            let _ = told.send(if stop.is_stopped() { "stopped" } else { "late" });
            Ok(Box::new(()))
        }));
        assert_eq!(tells.recv_timeout(TIMEOUT), Ok("runs"));
        go.send(()).expect("the worker waits");
        drop(jobs);
        assert_eq!(tells.recv_timeout(TIMEOUT), Ok("stopped"));
        assert!(runs.wait().is_ok());
    }
}
