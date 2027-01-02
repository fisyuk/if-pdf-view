//! The live text under the Size Gauge's pointer:
//! the page's runs read once a window in a job of their own kind, started at
//! a poll where the gauge is in hand, whatever its snap switch, held for their key (the document's
//! bytes, the page, the layers drawn, what is left out), and asked by [`Session::gauge_letter`] at the tool's
//! pop-up alone, in default user space: the pointer's shown point taken to its home and through
//! the inverse of the page's device matrix once, the runs' boxes left as held.

use std::sync::Arc;

use ifpdf_host::Cancel;
use ifpdf_view_drawing::{DrawError, LayerChoice, LetterFont, LetterRun, Letters, PaintsOut};

use super::{Kind, Running, Session, WindowId, draw_error, guarded};
use crate::gauge::CLICK;
use crate::inks::Inks;
use crate::jobs::{Job, JobError, JobResult, Jobs};
use crate::view::{DrawState, View, apply, invert};

/// What a page's runs are of: the document's bytes, the page, the layers drawn, what is left
/// out.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LettersKey {
    document: [u8; 32],
    page: usize,
    layers: LayerChoice,
    paints_out: PaintsOut,
}

/// A view's runs: the key of the list held or in flight, the list, and the
/// generation its job is of.
#[derive(Clone, Debug, Default)]
pub(crate) struct HeldLetters {
    pub(crate) generation: u64,
    key: Option<LettersKey>,
    /// The list of `key`, or the code of its refusal; `None` in flight.
    held: Option<Result<Arc<Letters>, &'static str>>,
    /// The user stopped the job: none starts while the view stands stopped
    /// ([`Session::hold_letters`]).
    pub(crate) stopped: bool,
}

impl HeldLetters {
    /// One with nothing in it, whose number goes on from `old`'s: a job of that one is dropped.
    pub(crate) fn after(old: &HeldLetters) -> HeldLetters {
        HeldLetters {
            generation: old.generation + 1,
            ..HeldLetters::default()
        }
    }

    /// The bytes of the list held.
    pub(super) fn bytes(&self) -> u64 {
        match &self.held {
            Some(Ok(letters)) => letters.bytes(),
            _ => 0,
        }
    }

    /// Forgets the list, its job's answer with it; what was held is given back.
    fn reset(&mut self) -> HeldLetters {
        let next = HeldLetters::after(self);
        std::mem::replace(self, next)
    }
}

impl Session {
    /// The key of the page `view` shows, with its document open.
    fn letters_key(&self, view: &View) -> Option<LettersKey> {
        let open = self.documents.get(&view.document?)?;
        Some(LettersKey {
            document: open.document.hash(),
            page: view.page,
            layers: view.drawn().layers,
            paints_out: view.paints_out(),
        })
    }

    /// Whether the job of `view`'s generation is in flight in `window`.
    fn reads(&self, window: WindowId, view: &View) -> bool {
        self.running.iter().any(|job| {
            job.window == window
                && job.kind == Kind::Letters
                && job.generation == view.letters.generation
        })
    }

    /// Whether anything reads the runs of the page `window` shows: the gauge in hand, whatever its
    /// snap switch. A document that is not a PDF has none.
    fn letters_wanted(&self, window: WindowId, view: &View) -> bool {
        !view.means && self.reads_in_hand(window, crate::extension::ToolRead::Letters)
    }

    /// Takes the list of the page `window` shows out of its view where nothing reads it, its job
    /// stopped, and gives it back, for its memory to
    /// be freed elsewhere.
    pub(super) fn take_unread_letters(&mut self, window: WindowId) -> Option<Arc<Letters>> {
        let view = self.views.get(&window)?;
        if view.letters.key.is_none() || self.letters_wanted(window, view) {
            return None;
        }
        self.stop_jobs(window, Some(Kind::Letters));
        let held = self.views.get_mut(&window)?.letters.reset().held?;
        held.ok()
    }

    /// The tab of `window` is hidden: the job in flight stops, to be asked again when it is shown. What is
    /// held stays.
    pub(super) fn leave_letters(&mut self, window: WindowId) {
        let reads = (self.views.get(&window)).is_some_and(|view| self.reads(window, view));
        if reads && let Some(view) = self.views.get_mut(&window) {
            view.letters.reset();
            self.stop_jobs(window, Some(Kind::Letters));
        }
    }

    /// The user's stop holds the job in flight; with none in flight it holds nothing.
    pub(super) fn hold_letters(&mut self, window: WindowId) {
        let reads = (self.views.get(&window)).is_some_and(|view| self.reads(window, view));
        if reads && let Some(view) = self.views.get_mut(&window) {
            view.letters.stopped = true;
        }
    }





    pub(crate) fn schedule_letters(&mut self, jobs: &Jobs) {
        for window in self.windows.clone() {
            let Some(view) = self.views.get(&window) else {
                continue;
            };
            let now = self.letters_key(view);
            if view.letters.key.is_some() && view.letters.key != now {
                self.stop_jobs(window, Some(Kind::Letters));
                if let Some(view) = self.views.get_mut(&window) {
                    view.letters.reset();
                }
            }
            let (Some(view), Some(key)) = (self.views.get(&window), now) else {
                continue;
            };
            let reads = self.reads(window, view);
            let wanted = self.letters_wanted(window, view);
            let waits = view.letters.stopped && matches!(view.state, DrawState::Stopped);
            if wanted && !view.asks_nothing() && view.letters.held.is_none() && !reads && !waits {
                self.start_letters(window, key, jobs);
            } else if !wanted && let Some(view) = self.views.get_mut(&window) {
                view.letters.stopped = false;
            }
        }
    }

    /// The job reading the runs of the page of `key` in the window's view.
    fn start_letters(&mut self, window: WindowId, key: LettersKey, jobs: &Jobs) {
        let Some(view) = self.views.get(&window) else {
            return;
        };
        let Some(open) = view.document.and_then(|id| self.documents.get(&id)) else {
            return;
        };
        let document = open.document.clone();
        let (page, layers) = (key.page, key.layers.clone());
        let paints_out = key.paints_out.clone();
        let generation = view.letters.generation;
        let handle = jobs.spawn(Job::new(move |stop| {
            let cancel = Cancel::new();
            let flag = cancel.clone();
            stop.on_stop(move || flag.cancel());
            match guarded(|| Letters::without(&document, page, &layers, &paints_out, &cancel)) {
                Ok(letters) => Ok(Box::new(letters)),
                Err(DrawError::Canceled) => Err(JobError::Stopped),
                Err(error) => Err(JobError::Failed(draw_error(&error))),
            }
        }));
        let log = self.job_spawned(Some(window), "letters", Vec::new());
        self.running.push(Running {
            window,
            kind: Kind::Letters,
            generation,
            trial: 0,
            handle,
            log,
        });
        if let Some(view) = self.views.get_mut(&window) {
            view.letters.key = Some(key);
            view.letters.stopped = false;
        }
    }

    /// A job's answer of the view's letters generation, held for its key: the list, or a
    /// refusal's code (no message; the code is in the job's log line); a stopped one or an older
    /// one is dropped. A list held reports a change where the gauge is in hand, so its box shows
    /// with no other pointer move.
    pub(crate) fn apply_letters(
        &mut self,
        window: WindowId,
        generation: u64,
        result: JobResult,
    ) -> bool {
        let gauge = self.reads_in_hand(window, crate::extension::ToolRead::Letters);
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        if generation != view.letters.generation {
            return false;
        }
        match result {
            Ok(value) => match value.downcast::<Letters>() {
                Ok(letters) => {
                    view.letters.held = Some(Ok(Arc::from(letters)));
                    gauge
                }
                Err(_) => false,
            },
            Err(JobError::Stopped) => false,
            Err(error) => {
                view.letters.held = Some(Err(error.to_error().code));
                false
            }
        }
    }

    /// The run under the shown point `at`, its font, and its box on the surface where
    /// the copy `at` lies in shows it (left, top, right, bottom, logical pixels); `None` off the
    /// stage, under a staggered cut, with no list of the view's key held, a refusal, or no run
    /// within reach. A run whose inks are all switched off in the window is passed over before the
    /// choice ([`reads`]).
    pub fn gauge_letter(
        &self,
        window: WindowId,
        at: [f64; 2],
    ) -> Option<(LetterRun, LetterFont, [f64; 4])> {
        let view = self.views.get(&window)?;
        let letters = &view.letters;
        if letters.key.is_none() || letters.key != self.letters_key(view) {
            return None;
        }
        let held = letters.held.as_ref()?.as_ref().ok()?;
        let [left, top, right, bottom] = view.upright_stage()?;
        let [x, y] = view.upright_point(at)?;
        if !((left..=right).contains(&x) && (top..=bottom).contains(&y)) {
            return None;
        }
        // As the catch: under a staggered cut the die decides which copy a place shows.
        if view.repetition().is_some_and(|repeat| repeat.cut.is_some()) {
            return None;
        }
        let home = view.home(at);
        let device = view.device()?;
        let scale = (device[0] * device[3] - device[1] * device[2]).abs().sqrt();
        // A logical pixel in shown points, then in user units.
        let reach = CLICK * 72.0 * view.area.scale / f64::from(view.window_ppi()) / scale;
        let shown = |run: &LetterRun| {
            let set = run.inks.and_then(|index| held.inks.get(index as usize));
            set.is_none_or(|set| reads(set, &view.inks))
        };
        let found = under(&held.runs, apply(invert(device)?, home), reach, shown)?;
        let run = *held.runs.get(found)?;
        let font = held.fonts.get(run.font)?.clone();
        let [dx, dy] = [at[0] - home[0], at[1] - home[1]];
        let mut bounds = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for corner in run.corners {
            let [x, y] = apply(device, corner);
            let [x, y] = view.area_point([x + dx, y + dy])?;
            bounds = [
                bounds[0].min(x),
                bounds[1].min(y),
                bounds[2].max(x),
                bounds[3].max(y),
            ];
        }
        Some((run, font, bounds))
    }
}

/// Whether the type-size box reads a run that paints in the inks of `set`, in a window showing
/// `inks`: one of them is shown. An ink the window's list does not hold counts as shown; `All`
/// prints on every plate, so it counts while any listed ink is shown.
fn reads(set: &[String], inks: &Inks) -> bool {
    let list = inks.list();
    set.iter().any(|name| {
        if name == "All" {
            list.is_empty() || list.iter().any(|ink| inks.is_shown(&ink.name))
        } else {
            list.iter().all(|ink| ink.name != *name) || inks.is_shown(name)
        }
    })
}

/// the run of `runs` under `at` (default user space) of those `shown` lets through:
/// of the boxes holding it, by either winding, the last in drawing order; else the nearest within
/// `reach`, the last at equal distance; else none.
pub(crate) fn under(
    runs: &[LetterRun],
    at: [f64; 2],
    reach: f64,
    shown: impl Fn(&LetterRun) -> bool,
) -> Option<usize> {
    let mut inside = None;
    let mut nearest: Option<(usize, f64)> = None;
    for (index, run) in runs.iter().enumerate() {
        let far = distance(&run.corners, at);
        // `shown` is asked of a run within reach alone.
        if far > reach || !shown(run) {
            continue;
        }
        if far == 0.0 {
            inside = Some(index);
        } else if nearest.is_none_or(|(_, best)| far <= best) {
            nearest = Some((index, far));
        }
    }
    inside.or(nearest.map(|(index, _)| index))
}

/// How far `at` is from the box `corners`: 0 inside it, whichever way its corners wind, else the
/// distance to its nearest side.
fn distance(corners: &[[f64; 2]; 4], at: [f64; 2]) -> f64 {
    let sides = || (0..4).filter_map(|k| Some((*corners.get(k)?, *corners.get((k + 1) % 4)?)));
    let turns =
        sides().map(|(a, b)| (b[0] - a[0]) * (at[1] - a[1]) - (b[1] - a[1]) * (at[0] - a[0]));
    let (left, right) = turns.fold((true, true), |(left, right), turn| {
        (left && turn >= 0.0, right && turn <= 0.0)
    });
    if left || right {
        return 0.0;
    }
    sides()
        .map(|(a, b)| {
            let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
            let length = dx * dx + dy * dy;
            let t = if length > 0.0 {
                (((at[0] - a[0]) * dx + (at[1] - a[1]) * dy) / length).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (at[0] - a[0] - t * dx).hypot(at[1] - a[1] - t * dy)
        })
        .fold(f64::INFINITY, f64::min)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box of `font` 0, size 1, from its corners.
    fn run(corners: [[f64; 2]; 4]) -> LetterRun {
        LetterRun {
            font: 0,
            size: 1.0,
            x_height: None,
            cap_height: None,
            corners,
            inks: None,
        }
    }

    /// A level box `[x0, y0, x1, y1]`, wound counterclockwise as a run reads.
    fn level([x0, y0, x1, y1]: [f64; 4]) -> LetterRun {
        run([[x0, y0], [x1, y0], [x1, y1], [x0, y1]])
    }

    fn every(_: &LetterRun) -> bool {
        true
    }

    /// the run under a point, by boxes made here, a reach of 3.
    #[test]
    fn the_run_under() {
        let reach = 3.0;
        // Inside two boxes that overlap: the later, drawn on top.
        let two = [level([0.0, 0.0, 10.0, 10.0]), level([5.0, 0.0, 15.0, 10.0])];
        assert_eq!(under(&two, [7.0, 5.0], reach, every), Some(1));
        // 2 outside one box: it; 4 outside: none.
        let one = [level([0.0, 0.0, 10.0, 10.0])];
        assert_eq!(under(&one, [12.0, 5.0], reach, every), Some(0));
        assert_eq!(under(&one, [14.0, 5.0], reach, every), None);
        // Between two boxes 1 apart, at equal distance: the later.
        let apart = [
            level([0.0, 0.0, 10.0, 10.0]),
            level([11.0, 0.0, 21.0, 10.0]),
        ];
        assert_eq!(under(&apart, [10.5, 5.0], reach, every), Some(1));
        // A box at 30°: a point inside its level bounds but 5 from the box itself, none.
        let (sin, cos) = 30f64.to_radians().sin_cos();
        let at = |s: f64, t: f64| [s * cos - t * sin, s * sin + t * cos];
        let turned = run([at(0.0, 0.0), at(40.0, 0.0), at(40.0, 10.0), at(0.0, 10.0)]);
        let [low, high] = turned.corners.iter().fold(
            [[f64::INFINITY; 2], [f64::NEG_INFINITY; 2]],
            |[low, high], [x, y]| {
                [
                    [low[0].min(*x), low[1].min(*y)],
                    [high[0].max(*x), high[1].max(*y)],
                ]
            },
        );
        let off = at(30.0, 15.0);
        assert!((low[0]..=high[0]).contains(&off[0]) && (low[1]..=high[1]).contains(&off[1]));
        assert_eq!(under(&[turned], off, reach, every), None);
        // Its corners reversed, as a mirrored run winds: hit alike, inside (5 from its long sides,
        // past the reach) and 2 outside.
        let mut mirrored = turned;
        mirrored.corners.reverse();
        for (box_, point) in [(turned, at(20.0, 5.0)), (turned, at(20.0, 12.0))] {
            assert_eq!(under(&[box_], point, reach, every), Some(0));
            assert_eq!(under(&[mirrored], point, reach, every), Some(0));
        }
    }
}
