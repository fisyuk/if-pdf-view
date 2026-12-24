//! The job layer: long work (opening, rendering, measuring) runs on worker threads,
//! never on the interface thread. A job runs under `catch_unwind`: a panic is
//! [`JobError::Panicked`], and the worker takes the next job. The layer owns stopping: a job
//! registers with [`JobStop::on_stop`] what stopping must set (the engine's cancel flag of a
//! render, the host's stop flag of a read), so one stop reaches every flag, and this crate
//! depends on neither.

use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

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
}

impl JobHandle {
    /// Stops the job.
    pub fn stop(&self) {
        self.stop.stop();
    }

    /// The job's stop, to stop it from elsewhere.
    pub fn stopper(&self) -> JobStop {
        self.stop.clone()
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

/// What a worker is given: the job, its stop, where its result goes and its key among the live
/// jobs of the pool.
type Task = (Job, JobStop, Sender<JobResult>, u64);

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
    live: Arc<Mutex<Live>>,
    wake: Option<Wake>,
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
        Jobs { shared, live, wake }
    }

    /// The pool's workers.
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

    /// Gives a job to the pool.
    pub fn spawn(&self, job: Job) -> JobHandle {
        let stop = JobStop::new();
        let (sender, result) = mpsc::channel();
        let key = {
            let mut live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
            let key = live.next;
            live.next += 1;
            live.stops.insert(key, stop.clone());
            key
        };
        let mut q = self
            .shared
            .queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !q.closed {
            q.tasks.push_back((job, stop.clone(), sender, key));
            self.shared.wake_workers.notify_one();
        }
        JobHandle { stop, result }
    }
}

impl Drop for Jobs {
    fn drop(&mut self) {
        let tasks = {
            let mut q = self
                .shared
                .queue
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            q.closed = true;
            self.shared.wake_workers.notify_all();
            std::mem::take(&mut q.tasks)
        };
        let stops: Vec<JobStop> = {
            let mut live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
            live.closed = true;
            live.stops.drain().map(|(_, stop)| stop).collect()
        };
        for stop in stops {
            stop.stop();
        }
        for (job, _, result, _) in tasks {
            drop(job);
            let _ = result.send(Err(JobError::Stopped));
            if let Some(wake) = &self.wake {
                // A panicking hook must not end the drop.
                let _ = catch_unwind(AssertUnwindSafe(&**wake));
            }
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
            Action::Run((Job(run), stop, result, key)) => {
                let closed = live.lock().unwrap_or_else(PoisonError::into_inner).closed;
                let outcome = if closed || stop.is_stopped() {
                    drop(run);
                    Err(JobError::Stopped)
                } else {
                    catch_unwind(AssertUnwindSafe(|| run(&stop))).unwrap_or_else(|payload| {
                        Err(JobError::Panicked(panic_message(payload.as_ref())))
                    })
                };
                drop(stop);
                live.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .stops
                    .remove(&key);
                let abandoned = result.send(outcome).is_err();
                if abandoned && let Some(collect) = collect {
                    let round = shared.begin_collects();
                    seen_collect = round.unwrap_or(seen_collect);
                    run_collect(shared, collect, round);
                }
                if let Some(wake) = wake {
                    // A panicking hook must not end the worker.
                    let _ = catch_unwind(AssertUnwindSafe(wake));
                }
            }
        }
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
    use std::collections::HashSet;
    use std::sync::{Arc, Condvar, Mutex, Weak, mpsc};
    use std::thread::ThreadId;
    use std::time::{Duration, Instant};

    use super::{Job, Jobs};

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
}
