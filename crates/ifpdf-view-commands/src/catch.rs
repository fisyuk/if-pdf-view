//! Whose work a question of the Size Gauge's catch or of a measure's end takes, and what becomes of
//! one that does not fit in the frame.
//!
//! A tool asks [`Session::gauge_edge`] and [`Session::snap_place`] in its pointer events. The shell
//! says before each event whose work the questions take ([`CatchWork`]): a move whose round follows has
//! none, and the newest one is given once more in that round, on a purse that a frame fills. What is
//! still open goes to a job of its own kind, one a window, and the move is given a last time with every
//! answer it has. So the pointer never waits, and only the newest move asks.

use std::collections::HashMap;
use std::sync::{Arc, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use ifpdf_host::Cancel;
use ifpdf_view_drawing::Painted;
use ifpdf_view_qc::snap::{LEAD, Place, PlaceKind};
use ifpdf_view_qc::{BUDGET, LATE_BUDGET, MOVE_BUDGET, REACH};

use super::geometry::{Basis, Work};
use super::{Kind, Running, Session, WindowId};
use crate::PointerEvent;
use crate::gauge::along;
use crate::jobs::{Job, JobError, JobResult, Jobs};

/// The most questions of one move that are kept: the built-in tools ask two.
const MOST: usize = 8;

/// The purse is full again this long after it was filled, where no redraw fills it.
const FILL: Duration = Duration::from_millis(16);

/// Whose work the questions of an event given to a tool take. An event the session is told nothing
/// of (a press, a release, an arrow, a command) has [`BUDGET`] for each of its questions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatchWork {
    /// A move whose round follows: none, and what it asks is open.
    Later,
    /// The newest move in its round, or a move with no round to follow: the frame's purse.
    Frame,
    /// That move once more, after its job: the answers it has, and no work.
    Kept,
    /// That move once more, before a press or a release at its place: the answers it has, and
    /// [`BUDGET`] for a question still open.
    Press,
}

/// What is asked of the artwork: in shown points and degrees, equal to the last bit.
#[derive(Clone, Copy, Debug)]
pub(super) enum Ask {
    /// The edge across a line at `angle` through `at`.
    Edge { at: [f64; 2], angle: f64 },
    /// The place an end near `at` snaps to, on the line at `along` through it alone where given.
    Snap { at: [f64; 2], along: Option<f64> },
}

impl Ask {
    /// The kind and the direction.
    fn way(&self) -> (bool, Option<u64>) {
        match self {
            Ask::Edge { angle, .. } => (true, Some(angle.to_bits())),
            Ask::Snap { along, .. } => (false, along.map(f64::to_bits)),
        }
    }

    fn at(&self) -> [f64; 2] {
        match self {
            Ask::Edge { at, .. } | Ask::Snap { at, .. } => *at,
        }
    }

    fn same(&self, other: &Ask) -> bool {
        self.way() == other.way() && self.at().map(f64::to_bits) == other.at().map(f64::to_bits)
    }

    /// How far the place `found` for a question of this kind and direction is from this one's point:
    /// an edge's across the line.
    fn from(&self, found: Found) -> f64 {
        match (*self, found) {
            (Ask::Edge { at, angle }, Found::Edge(place)) => (place - along(at, angle)).abs(),
            (Ask::Snap { at, .. }, Found::Place(place)) => {
                (place.at[0] - at[0]).hypot(place.at[1] - at[1])
            }
            _ => f64::INFINITY,
        }
    }
}

/// A place found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Found {
    Edge(f64),
    /// Where an end snaps, and what is there.
    Place(Place),
}

/// A question with the answer that work gave it, which may be none, and whether it gave up.
#[derive(Clone, Copy, Debug)]
struct Question {
    ask: Ask,
    found: Option<Found>,
    open: bool,
}

/// How far the newest move with an open question has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// It had no work: it is given once more in its round.
    Unasked,
    /// It asked on the purse: the job takes what is open.
    Asked,
    /// The job ended: it is given once more with its answers.
    Ended,
}

/// The questions of a move, and the view they are of.
#[derive(Clone, Debug)]
struct Asked {
    number: u64,
    basis: Arc<Basis>,
    questions: Vec<Question>,
}

/// The newest move with an open question.
#[derive(Debug)]
struct Newest {
    event: PointerEvent,
    /// The tool it was given to, and the shown point under it: another of either is a change.
    tool: Option<String>,
    stands: Option<[f64; 2]>,
    stage: Stage,
    asked: Asked,
}

/// What a window keeps of its questions.
#[derive(Debug, Default)]
struct Catching {
    newest: Option<Newest>,
    /// The questions the job in flight takes, those answered before it too; its generation is their
    /// number.
    flying: Option<Asked>,
    /// The last move all of whose questions have their answers: its places hold an open question.
    answered: Option<Asked>,
}

/// The event a tool has in hand.
struct Given {
    window: WindowId,
    work: CatchWork,
    now: Instant,
    event: PointerEvent,
    /// The answers it had already.
    kept: Vec<Question>,
    /// The view, made of it at the first question.
    basis: Option<Arc<Basis>>,
    questions: Vec<Question>,
}

/// The questions of every window, and the one purse they draw on.
pub(super) struct Catches {
    given: Option<Given>,
    windows: HashMap<WindowId, Catching>,
    next: u64,
    purse: u64,
    filled: Option<Instant>,
    /// What fills the purse, and what a question of the job may take: other than [`MOVE_BUDGET`] and
    /// [`LATE_BUDGET`] in tests alone.
    fills: u64,
    late: u64,
    counts: CatchCounts,
}

/// What the tests read of the questions: the events whose questions had work given, and the jobs started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CatchCounts {
    pub worked: usize,
    pub jobs: usize,
}

impl Default for Catches {
    fn default() -> Catches {
        Catches {
            given: None,
            windows: HashMap::new(),
            next: 0,
            purse: MOVE_BUDGET,
            filled: None,
            fills: MOVE_BUDGET,
            late: LATE_BUDGET,
            counts: CatchCounts::default(),
        }
    }
}

impl Catches {
    fn fill(&mut self, now: Instant) {
        self.purse = self.fills;
        self.filled = Some(now);
    }
}

/// One question asked of the view with `budget` as the work left.
fn answer(
    basis: &Basis,
    ask: Ask,
    budget: &mut u64,
    cancel: Option<&Cancel>,
) -> (Option<Found>, bool) {
    let mut work = Work {
        budget,
        cancel,
        gave_up: false,
    };
    let found = match ask {
        Ask::Edge { at, angle } => basis.edge(at, angle, &mut work).map(Found::Edge),
        Ask::Snap { at, along } => basis.snap(at, along, &mut work).map(Found::Place),
    };
    (found, work.gave_up)
}

/// The place that holds the open question `ask`: the nearest of `answered`'s of its kind and direction
/// within the tools' reach of its point, so that a line does not leave its edge while the pointer moves
/// along it.
fn holds(answered: Option<&Asked>, basis: &Basis, ask: Ask) -> Option<Found> {
    let answered = answered.filter(|answered| *answered.basis == *basis)?;
    let places = answered.questions.iter();
    let near = places
        .filter(|question| question.ask.way() == ask.way())
        .filter_map(|question| question.found)
        .map(|found| (ask.from(found), found));
    near.filter(|(far, _)| *far <= REACH * basis.pixel)
        .min_by(|(one, _), (other, _)| one.total_cmp(other))
        .map(|(_, found)| found)
}

impl Session {
    fn catches(&self) -> MutexGuard<'_, Catches> {
        self.catches.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The tool of `window` is given `event` next: `work` says whose work its questions take. Every
    /// move is told here, one that reaches no tool too, for a newer move closes the questions of the one
    /// before it. [`Session::catch_told`] ends it.
    pub fn catch_tells(
        &self,
        window: WindowId,
        work: CatchWork,
        event: &PointerEvent,
        now: Instant,
    ) {
        let mut catches = self.catches();
        let newest = (catches.windows.get_mut(&window)).and_then(|of| of.newest.take());
        let once_more = matches!(work, CatchWork::Kept | CatchWork::Press);
        catches.given = Some(Given {
            window,
            work,
            now,
            event: *event,
            kept: newest
                .filter(|_| once_more)
                .map_or_else(Vec::new, |newest| newest.asked.questions),
            basis: None,
            questions: Vec::new(),
        });
    }

    /// The tool has had the event of [`Session::catch_tells`]: whether a question of it is open, so
    /// that a round is owed.
    pub fn catch_told(&self) -> bool {
        let mut catches = self.catches();
        let Some(given) = catches.given.take() else {
            return false;
        };
        let works = matches!(given.work, CatchWork::Frame | CatchWork::Press);
        catches.counts.worked += usize::from(works && !given.questions.is_empty());
        let Some(basis) = given.basis else {
            return false;
        };
        catches.next += 1;
        let asked = Asked {
            number: catches.next,
            basis,
            questions: given.questions,
        };
        let open = asked.questions.iter().any(|question| question.open);
        let of = catches.windows.entry(given.window).or_default();
        if !open {
            of.answered = Some(asked);
            return false;
        }
        let view = self.views.get(&given.window);
        let at = [given.event.surface.x, given.event.surface.y];
        of.newest = Some(Newest {
            event: given.event,
            tool: self.tool(given.window).map(str::to_string),
            stands: view.and_then(|view| view.page_point(at)),
            stage: match given.work {
                CatchWork::Later => Stage::Unasked,
                _ => Stage::Asked,
            },
            asked,
        });
        true
    }

    /// The answer to a question of the tool of `window`, by the work of the event it has in hand.
    pub(super) fn catch_asks(&self, window: WindowId, ask: Ask) -> Option<Found> {
        let view = self.views.get(&window)?;
        let mut catches = self.catches();
        let catches = &mut *catches;
        let Some(given) = (catches.given.as_mut()).filter(|given| given.window == window) else {
            return answer(&self.basis(view), ask, &mut { BUDGET }, None).0;
        };
        let basis = Arc::clone(
            given
                .basis
                .get_or_insert_with(|| Arc::new(self.basis(view))),
        );
        let kept = given.kept.iter().find(|kept| kept.ask.same(&ask)).copied();
        let (found, open) = match given.work {
            CatchWork::Kept => (kept.and_then(|kept| kept.found), false),
            CatchWork::Press => match kept.filter(|kept| !kept.open) {
                Some(kept) => (kept.found, false),
                None => (answer(&basis, ask, &mut { BUDGET }, None).0, false),
            },
            CatchWork::Later => answer(&basis, ask, &mut 0, None),
            CatchWork::Frame => {
                let since = |at: Instant| given.now.saturating_duration_since(at);
                if catches.filled.is_none_or(|at| since(at) >= FILL) {
                    (catches.purse, catches.filled) = (catches.fills, Some(given.now));
                }
                answer(&basis, ask, &mut catches.purse, None)
            }
        };
        if given.questions.len() == MOST {
            // One more than are kept has no job to wait for.
            return found;
        }
        given.questions.push(Question { ask, found, open });
        // A side of the page or of a box is found with no work, so the place held is weighed with it, by
        // the full answer's order: the nearer, but a free end takes a point before a line that is up to
        // LEAD pixels nearer (`snap::snapped`).
        if open {
            let of = catches.windows.get(&window);
            let held = holds(of.and_then(|of| of.answered.as_ref()), &basis, ask);
            let free = matches!(ask, Ask::Snap { along: None, .. });
            let far = |found: Found| {
                let line = matches!(found, Found::Place(place) if place.kind == PlaceKind::Line);
                let lead = if free && line { LEAD } else { 0.0 };
                ask.from(found) + lead * basis.pixel
            };
            let both = held.into_iter().chain(found);
            return both.min_by(|one, other| far(*one).total_cmp(&far(*other)));
        }
        found
    }

    /// The frame of the window the moves come in was drawn at `now`: the purse is full.
    pub fn fill_purse(&self, now: Instant) {
        self.catches().fill(now);
    }

    /// The newest move of `window` with an open question and the work it waits to be given once more
    /// with; none where there is none, it waits for its job, or it is of another view or tool.
    pub fn catch_waits(&mut self, window: WindowId) -> Option<(PointerEvent, CatchWork)> {
        self.catch_changed(window);
        let catches = self.catches();
        let newest = catches.windows.get(&window)?.newest.as_ref()?;
        let work = match newest.stage {
            Stage::Unasked => CatchWork::Frame,
            Stage::Asked => return None,
            Stage::Ended => CatchWork::Kept,
        };
        Some((newest.event, work))
    }

    /// A press or a release comes in `window`: the newest move with an open question if it was at the
    /// very place, to be given once more with [`CatchWork::Press`]; one of another place is dropped.
    pub fn catch_pressed(
        &mut self,
        window: WindowId,
        event: &PointerEvent,
    ) -> Option<PointerEvent> {
        self.catch_changed(window);
        let newest = {
            let catches = self.catches();
            catches.windows.get(&window)?.newest.as_ref()?.event
        };
        if newest.surface == event.surface {
            return Some(newest);
        }
        self.catch_dropped(window);
        None
    }

    /// Drops the newest move of `window` with an open question, with the answers it keeps, and stops
    /// the job: the pointer is gone or elsewhere, an arrow has stepped, a press has settled it, the
    /// tool or the view is another.
    pub fn catch_dropped(&mut self, window: WindowId) {
        let mut catches = self.catches();
        let Some(of) = catches.windows.get_mut(&window) else {
            return;
        };
        of.newest = None;
        let flew = of.flying.take().is_some();
        drop(catches);
        if flew {
            self.stop_jobs(window, Some(Kind::Catch));
        }
    }

    /// Drops what `window` keeps where its view or its tool is another than it was asked of.
    fn catch_changed(&mut self, window: WindowId) {
        let keeps =
            |of: &Catching| of.newest.is_some() || of.flying.is_some() || of.answered.is_some();
        if !self.catches().windows.get(&window).is_some_and(keeps) {
            return;
        }
        let Some(view) = self.views.get(&window) else {
            self.catch_dropped(window);
            self.catches().windows.remove(&window);
            return;
        };
        let basis = self.basis(view);
        let tool = self.tool(window);
        let changed = {
            let mut catches = self.catches();
            let Some(of) = catches.windows.get_mut(&window) else {
                return;
            };
            if (of.answered.as_ref()).is_some_and(|answered| *answered.basis != basis) {
                of.answered = None;
            }
            let newest = of.newest.as_ref().is_some_and(|newest| {
                let at = [newest.event.surface.x, newest.event.surface.y];
                *newest.asked.basis != basis
                    || newest.tool.as_deref() != tool
                    || newest.stands != view.page_point(at)
            });
            newest || (of.flying.as_ref()).is_some_and(|flying| *flying.basis != basis)
        };
        if changed {
            self.catch_dropped(window);
        }
    }

    /// The open questions of each window's newest move that has asked go to its one job. A newer move
    /// does not stop that job, for on a dense page none would end while the pointer moves; what is
    /// newest when it ends goes next.
    pub(super) fn schedule_catch(&mut self, jobs: &Jobs) {
        for window in self.windows.clone() {
            self.catch_changed(window);
            let mut catches = self.catches();
            let late = catches.late;
            let Some(of) = catches.windows.get_mut(&window) else {
                continue;
            };
            let newest = (of.newest.as_ref()).filter(|newest| newest.stage == Stage::Asked);
            let Some(asked) = newest.filter(|_| of.flying.is_none()) else {
                continue;
            };
            let asked = asked.asked.clone();
            let (generation, basis) = (asked.number, Arc::clone(&asked.basis));
            let open = asked.questions.iter().filter(|question| question.open);
            let open: Vec<Ask> = open.map(|question| question.ask).collect();
            of.flying = Some(asked);
            catches.counts.jobs += 1;
            drop(catches);
            // Held by the job, for the questions keep the walk by a weak hold alone.
            let walked: Option<Arc<Painted>> = basis.walked();
            let handle = jobs.spawn_alone(Job::new(move |stop| {
                let _walked = walked;
                let cancel = Cancel::new();
                let flag = cancel.clone();
                stop.on_stop(move || flag.cancel());
                let answers: Vec<Option<Found>> = (open.into_iter())
                    .map(|ask| answer(&basis, ask, &mut { late }, Some(&cancel)).0)
                    .collect();
                if stop.is_stopped() {
                    return Err(JobError::Stopped);
                }
                Ok(Box::new(answers))
            }));
            let log = self.job_spawned(Some(window), "catch", Vec::new());
            self.running.push(Running {
                window,
                kind: Kind::Catch,
                generation,
                trial: 0,
                handle,
                log,
            });
        }
    }

    /// The answers of a window's job: the newest move's own wait to be given with it, those of an older
    /// move hold the questions after it. A job that ended without any, by a panic or the user's stop,
    /// closes the newest question with what the frame answered, and no other job starts for it.
    pub(super) fn apply_catch(&mut self, window: WindowId, generation: u64, result: JobResult) {
        let mut catches = self.catches();
        let Some(of) = catches.windows.get_mut(&window) else {
            return;
        };
        let flew = of.flying.take_if(|flying| flying.number == generation);
        let Some(mut flew) = flew else {
            return;
        };
        let answers = (result.ok()).and_then(|value| value.downcast::<Vec<Option<Found>>>().ok());
        let answered = answers.is_some();
        let mut answers = answers.into_iter().flat_map(|answers| *answers);
        for question in flew.questions.iter_mut().filter(|question| question.open) {
            question.found = answers.next().unwrap_or(question.found);
            question.open = false;
        }
        match &mut of.newest {
            Some(newest) if newest.asked.number == generation => {
                newest.asked = flew;
                newest.stage = Stage::Ended;
            }
            newest if !answered => {
                let asked = newest
                    .as_mut()
                    .filter(|newest| newest.stage == Stage::Asked);
                if let Some(newest) = asked {
                    for question in &mut newest.asked.questions {
                        question.open = false;
                    }
                    newest.stage = Stage::Ended;
                }
            }
            // A newer move may have been answered on the purse while this one flew.
            _ if (of.answered.as_ref()).is_some_and(|answered| answered.number > generation) => {}
            _ => of.answered = Some(flew),
        }
    }

    /// Forgets a window closed.
    pub(super) fn forget_catch(&mut self, window: WindowId) {
        self.catches().windows.remove(&window);
    }

    /// Sets what fills the purse, and fills it, and what a question of the job may take: a test's way.
    pub fn set_catch_work(&mut self, fills: u64, late: u64) {
        let mut catches = self.catches();
        (catches.fills, catches.late) = (fills, late);
        catches.fill(Instant::now());
    }

    pub fn catch_counts(&self) -> CatchCounts {
        self.catches().counts
    }
}
