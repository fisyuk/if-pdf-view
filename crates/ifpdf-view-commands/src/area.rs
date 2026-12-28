//! The area of the page a window shows: the crop box, or with "Show
//! Whole Media Box" (`view.media`) the whole media box, through a drawing copy of the document
//! ([`ifpdf_view_document::Document::whole`]). The wish is the window's, never stored. The copy is
//! made in a job, in the opening's own where the window wishes it already, and shown by
//! [`Way::Area`], which keeps what the person has there and what is known of the file.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use ifpdf_view_document::{Document, GivenProfile};

use super::meter::MeterMark;
use super::{
    DocumentId, InfoState, Job, JobError, JobHandle, JobResult, JobStop, Jobs, MadeBeside, Opened,
    Session, Source, View, Way, WindowId, opened, panic_message,
};
use crate::extension::{PagePoint, Text};
use crate::history::Spot;
use crate::texts::TextKey;
use crate::timing::{CallLog, JobLog};
use crate::view::Coming;

/// What an opening's end needs of its window: how much a kept store may hold, whether the window
/// wishes the whole media box, and the profile given for its document, which the first picture of
/// that document made anew, read again or by its other area is drawn by.
#[derive(Clone)]
pub(crate) struct Shows {
    pub limit: u64,
    pub whole: bool,
    pub given: Option<Arc<GivenProfile>>,
}

/// A change of the area shown, in flight, the window's one.
pub(super) struct AreaJob {
    /// The document shown it was started for.
    of: DocumentId,
    whole: bool,
    handle: JobHandle,
    log: JobLog,
}

/// `document` as the window is to show it, and whether the whole media box was asked for in vain: a
/// document with no larger media box, and one whose copy the engine refuses. That is told in the log
/// and fails no opening: the document stands by its crop boxes then.
pub(super) fn drawn(document: Document, whole: bool) -> (Document, bool) {
    if !whole {
        return (document.file().clone(), false);
    }
    let copy = catch_unwind(AssertUnwindSafe(|| document.whole()));
    let reason = match copy {
        Ok(Ok(Some(copy))) => return (copy, false),
        Ok(Ok(None)) => return (document, true),
        Ok(Err(error)) => error.to_string(),
        Err(payload) => format!("panicked: {}", panic_message(payload.as_ref())),
    };
    tracing::warn!(reason, "the media box cannot be shown: the crop box stays");
    (document, true)
}

/// `view.media`'s act: the whole media box wished in the window as `shown` says, or the other way
/// where it is left out. The next poll begins the change ([`Session::poll_areas`]).
pub(crate) fn show_media(session: &mut Session, window: WindowId, shown: Option<bool>) {
    session.with_view(window, |view| {
        view.whole_media = shown.unwrap_or(!view.whole_media);
    });
}

impl View {
    /// The window wishes the page's whole media box.
    pub fn whole_media(&self) -> bool {
        self.whole_media
    }

    /// The crop box's top left corner in the page's points; 0, 0 while the crop box is the area
    /// shown, and with no page read.
    pub(crate) fn corner(&self) -> [f64; 2] {
        let boxes = self.page_boxes().and_then(|boxes| boxes.as_ref().ok());
        boxes.map_or([0.0, 0.0], |boxes| boxes.corner())
    }

    /// A page point as it is kept and told: from the crop box's top left, so that it is the same
    /// place whichever area is shown.
    pub(crate) fn told(&self, at: [f64; 2]) -> [f64; 2] {
        let [x, y] = self.corner();
        [at[0] - x, at[1] - y]
    }

    /// The page point of one told ([`View::told`]) of the page shown.
    pub(crate) fn untold(&self, at: [f64; 2]) -> [f64; 2] {
        let [x, y] = self.corner();
        [at[0] + x, at[1] + y]
    }

    /// The area's point where the middle of `spot`, a place of the page shown, lies now.
    pub(crate) fn spot_at(&self, spot: &Spot) -> Option<[f64; 2]> {
        self.area_point(self.untold(spot.center?))
    }

    /// This view of the document `old` shows by its other area, with what the person has there. What
    /// is kept in the page's points moves by the crop box's corner.
    pub(super) fn of_other_area(self, old: &View) -> View {
        let ([x, y], [was_x, was_y]) = (self.corner(), old.corner());
        let by = [x - was_x, y - was_y];
        let mut view = self.made_anew(old);
        view.kept = view.kept.of_other_area(by);
        // The frame in the points of this area, for what the meter holds to have its home; the
        // session asks for the treatment itself anew.
        if let Some(treatment) = &mut view.treatment
            && let Some(repeat) = &mut std::sync::Arc::make_mut(treatment).repeat
        {
            let [left, top, right, bottom] = repeat.frame;
            repeat.frame = [left + by[0], top + by[1], right + by[0], bottom + by[1]];
            repeat.cut = None;
        }
        view
    }

    /// Whether `point` lies in the area of the page shown, its copies left out.
    fn in_area(&self, point: PagePoint) -> bool {
        let frame = self.device().zip(self.page_size());
        frame.is_some_and(|(device, [width, height])| {
            let area = [0.0, 0.0, width, height];
            crate::tape::inside(device, area, [point.x, point.y])
        })
    }

    /// Whether the whole of `mark` lies in the area of the page shown.
    fn holds(&self, mark: &MeterMark) -> bool {
        match mark {
            MeterMark::Points(points) => points.iter().all(|point| self.in_area(*point)),
            MeterMark::Area(rect) => {
                let corner = |x, y| {
                    let page = rect.page;
                    self.in_area(PagePoint { page, x, y })
                };
                corner(rect.left, rect.top) && corner(rect.right, rect.bottom)
            }
        }
    }
}

impl Session {
    /// What an opening's end needs of `window`.
    pub(super) fn shows(&self, window: WindowId) -> Shows {
        let view = self.views.get(&window);
        Shows {
            limit: self.kept_limit,
            whole: view.is_some_and(|view| view.whole_media),
            given: (view.and_then(View::given)).map(|gift| Arc::clone(&gift.profile)),
        }
    }

    /// The change of the area due in `window`: the document shown, and the area wished, which is not
    /// the one it is shown by. None while a document comes into the window, for the job that brings
    /// it asks the wish itself, and none where there is no copy to show.
    fn area_due(&self, window: WindowId) -> Option<(DocumentId, bool)> {
        let view = self.views.get(&window)?;
        let id = view.document.filter(|_| view.coming == Coming::Nothing)?;
        let (open, whole) = (self.documents.get(&id)?, view.whole_media);
        let other = whole != open.document.is_whole() && !(whole && open.no_whole);
        other.then_some((id, whole))
    }

    /// Takes the changes of the area that are done, and starts those due; whether anything shown
    /// changed. The window shows the old area, and works, until its job has ended.
    pub(super) fn poll_areas(&mut self, jobs: &Jobs) -> bool {
        let mut changed = false;
        for window in self.windows.clone() {
            let due = self.area_due(window);
            if let Some(job) = self.area_jobs.get(&window) {
                let comes = (self.views.get(&window)).is_some_and(|v| v.coming != Coming::Nothing);
                if comes && self.still_wished(window, job) {
                    continue;
                }
                if due != Some((job.of, job.whole)) {
                    self.end_area(window);
                } else if let Some(result) = job.handle.try_result()
                    && let Some(job) = self.area_jobs.remove(&window)
                {
                    changed |= self.apply_area(window, &job, result);
                }
            }
            if !self.area_jobs.contains_key(&window)
                && let Some((id, whole)) = self.area_due(window)
            {
                self.start_area(window, id, whole, jobs);
            }
        }
        changed
    }

    /// Whether the window shows the document of `job` and wishes the area it makes.
    fn still_wished(&self, window: WindowId, job: &AreaJob) -> bool {
        (self.views.get(&window))
            .is_some_and(|view| view.document == Some(job.of) && view.whole_media == job.whole)
    }

    /// Starts the job of the change of `window` to the area `whole` tells: the document of it, with
    /// all an opening gives, by what the opening of the one shown learned of the file. The disk is
    /// asked for no file.
    fn start_area(&mut self, window: WindowId, id: DocumentId, whole: bool, jobs: &Jobs) {
        let (shows, beside) = (self.shows(window), self.looks_beside());
        let name = (self.views.get(&window)).and_then(|view| view.name.clone());
        let Some(open) = self.documents.get(&id) else {
            return;
        };
        let of = (
            name.unwrap_or_default(),
            open.handle.clone(),
            open.version.clone(),
        );
        let document = open.document.clone();
        let handle = jobs.spawn_apart(Job::new(move |stop: &JobStop| {
            opened(of, document, MadeBeside::default(), shows, &beside, stop)
        }));
        let log = self.job_spawned(Some(window), "area", Vec::new());
        self.area_jobs.insert(
            window,
            AreaJob {
                of: id,
                whole,
                handle,
                log,
            },
        );
        self.stages.spawned = true;
    }

    /// Shows the document a change of the area gave, or marks the one shown as having no copy.
    fn apply_area(&mut self, window: WindowId, job: &AreaJob, result: JobResult) -> bool {
        let outcome = match &result {
            Ok(_) => "finished",
            Err(JobError::Stopped) => "stopped",
            Err(_) => "failed",
        };
        self.area_ended(window, job, outcome);
        let opened = match result {
            Ok(value) => value.downcast::<Opened>().ok(),
            // Nobody but a new wish stops it: it begins again.
            Err(JobError::Stopped) => return false,
            Err(error) => {
                tracing::warn!(reason = %error.to_error(), "the other area cannot be shown");
                None
            }
        };
        let Some(open) = self.documents.get_mut(&job.of) else {
            return false;
        };
        let Some(opened) = opened.filter(|opened| !opened.no_whole) else {
            open.no_whole = true;
            return true;
        };
        let source = match &open.source {
            Source::Path(path) => Source::Path(path.clone()),
            Source::Handle(handle) => Source::Handle(handle.clone()),
        };
        self.install(window, *opened, source, Way::Area)
    }

    /// Ends the change of the area in flight of `window`; its result is dropped.
    pub(super) fn end_area(&mut self, window: WindowId) {
        if let Some(job) = self.area_jobs.remove(&window) {
            job.handle.stop();
            self.area_ended(window, &job, "stopped");
        }
    }

    fn area_ended(&mut self, window: WindowId, job: &AreaJob, outcome: &'static str) {
        let call = CallLog::ran(&job.handle, outcome);
        let now = std::time::Instant::now();
        let ended = (outcome, None);
        self.job_ended(Some(window), "area", &job.log, ended, call.as_ref(), now);
    }

    /// Moves what is known of the file from the document `old` to `new`, the same one by its other
    /// area: nothing of it is asked, gathered or walked again, but by another simulation profile
    /// than it was read by ([`Session::ask_information`]). The walk in flight goes on for `new`, for
    /// it is made once.
    pub(super) fn carry_area(&mut self, old: DocumentId, new: DocumentId) {
        let Some(from) = self.documents.get_mut(&old) else {
            return;
        };
        let (profiles, walking) = (std::mem::take(&mut from.profiles), from.walking.take());
        let (walk_made, walked) = (from.walk_made, from.walked.take());
        let (version, beside) = (from.version.clone(), from.beside.clone());
        let remarks = std::mem::take(&mut from.remarks);
        let (answer, about) = (from.answer.take(), from.about.take());
        let Some(to) = self.documents.get_mut(&new) else {
            return;
        };
        to.profiles = profiles;
        to.profiles.under(&to.document);
        (to.walk_made, to.walked) = (walk_made, walked);
        to.walking = walking.map(|mut walking| {
            walking.document = to.document.clone();
            walking
        });
        to.version = version;
        to.beside = to.beside.take().or(beside);
        to.remarks = remarks;
        (to.answer, to.about) = (answer, about);
        let known = self.info.get(&old).filter(|of| **of != InfoState::Reading);
        if let Some(known) = known.cloned() {
            self.info.insert(new, known);
        }
        if let Some(job) = self.walk_job.as_mut().filter(|job| job.document == old) {
            job.document = new;
        }
        for id in self.walk_queue.iter_mut().filter(|id| **id == old) {
            *id = new;
        }
    }

    /// What the meter holds outside the area `window` shows now goes, as `meter.point` and
    /// `meter.area` would refuse it; so does the mark kept from before the repeat, whole, where any
    /// of it lies outside the page shown, or it would come back as the repeat ends.
    pub(super) fn drop_outside(&mut self, window: WindowId) {
        self.with_view(window, |view| {
            let kept = view.marked.take();
            view.marked = kept.filter(|[before, _]| view.holds(before));
            let frame = crate::tape::frame(view);
            let read = view.meter_read;
            let mark = match view.meter.mark.take() {
                Some(MeterMark::Points(points)) => {
                    let inside = |point: &PagePoint| {
                        frame.is_some_and(|(device, stage)| {
                            crate::tape::inside(device, stage, [point.x, point.y])
                        })
                    };
                    view.meter_read = points.iter().take(read).filter(|at| inside(at)).count();
                    let points: Vec<_> = points.into_iter().filter(inside).collect();
                    (!points.is_empty()).then_some(MeterMark::Points(points))
                }
                Some(MeterMark::Area(rect)) => (view.meets_stage(rect))
                    .then_some(MeterMark::Area(rect))
                    .filter(|_| view.cut_to_copy(rect).is_some()),
                None => None,
            };
            view.meter.mark = mark;
        });
    }

    /// The status line's part on a page shown by its crop box though the window wishes the whole
    /// media box: the engine does not edit that page, or made no copy of the document. None while the
    /// change is on its way.
    pub fn media_status(&self, window: WindowId) -> Option<Text> {
        let view = self.views.get(&window).filter(|view| view.whole_media)?;
        if self.area_jobs.contains_key(&window) || self.area_due(window).is_some() {
            return None;
        }
        let boxes = view.page_boxes()?.as_ref().ok()?;
        let cut = boxes.media.rect != boxes.crop.rect && boxes.shown == boxes.crop.rect;
        cut.then(|| Text::Key(TextKey::message("status-media-crop")))
    }
}
