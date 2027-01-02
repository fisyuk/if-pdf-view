//! The page's painted geometry for the Size Gauge's catch
//! and for the places an end of a measure snaps to:
//! walked once for all who read it,
//! taken by each window in a job of its own kind,
//! started at a poll where a tool that reads it is in hand, held for its key (the document's bytes, the page, the
//! layers drawn), read by the engine's notes on layers too,
//! and asked by [`Session::gauge_edge`] and [`Session::snap_place`] at the tool's
//! pointer events alone. Both gather their lines by one function. The box asked goes to the engine through the inverse of the page's device matrix, the edges come back through
//! it, each where its ink's plate stands in the picture shown and in each copy of a repeat
//! that reaches the strip, none under a staggered cut. For the Tape Measure a second job
//! gives the widths of the strokes.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::{Arc, Weak};

use ifpdf_host::Cancel;
use ifpdf_view_drawing::{
    Areas, DrawError, LayerChoice, PageBoxes, PageNote, PageWalk, Painted, PaintsOut, Strokes,
    Widths, wire_mask,
};
use ifpdf_view_extension::{AreaShapes, FillRule};
use ifpdf_view_qc::snap::{FINE, Near, Of, Place, Spot, middle_box, side_box, snapped};
use ifpdf_view_qc::{Strip, TOLERANCE, caught, normal, strip_box};

use super::catch::{Ask, Found};
use super::meter::{meter_inks, shift_unknown, shown_shift};
use super::modes::Mode;
use super::{Kind, Running, Session, WindowId, draw_error, guarded};
use crate::Error;
use crate::gauge::along;
use crate::jobs::{Job, JobError, JobResult, Jobs};
use crate::view::{Askew, DrawState, View, apply, invert};

/// What a page's geometry is of: the document's bytes, the page, the layers drawn, what is left
/// out.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GeometryKey {
    document: [u8; 32],
    page: usize,
    layers: LayerChoice,
    paints_out: PaintsOut,
}

/// A view's painted geometry: the key of the walk held or in flight, the walk's
/// answer, and the generation its job is of.
#[derive(Clone, Debug, Default)]
pub(crate) struct Geometry {
    pub(crate) generation: u64,
    key: Option<GeometryKey>,
    /// The walk of `key`, held with its geometry so that every other taker of the page finds it, or
    /// its refusal; `None` in flight.
    held: Option<Result<PageWalk, Error>>,
    /// The widths of its strokes, asked once a walk: an inner none where they are not known, their
    /// job stopped or failed too; none before the job and in it.
    widths: Option<Option<Arc<Widths>>>,
    /// The user stopped the walk: none starts while the view stands stopped
    /// ([`Session::hold_geometry`]).
    pub(crate) stopped: bool,
}

impl Geometry {
    /// One with nothing in it, whose number goes on from `old`'s: a job of that one is dropped.
    pub(crate) fn after(old: &Geometry) -> Geometry {
        Geometry {
            generation: old.generation + 1,
            ..Geometry::default()
        }
    }

    /// Forgets the walk, its job's answer with it; what was held is given back.
    fn reset(&mut self) -> Geometry {
        let next = Geometry::after(self);
        std::mem::replace(self, next)
    }
}

/// Lets go of a walk and the widths of its strokes. The last hold of what was walked is freed on a
/// thread of its own, not on the caller's, which draws the window: a page's paths took 43 ms beside
/// other work, more than two frames. The thread has no
/// [`PageWalk`], so the walk is found and counted no more. The workers' heaps are left alone, unlike
/// [`Session::drop_and_reclaim`]: a page turned is being drawn by them.
fn let_go(walk: PageWalk, widths: Option<Arc<Widths>>) {
    let Some(painted) = Arc::into_inner(walk.into_painted()) else {
        return;
    };
    let thread = std::thread::Builder::new().name("walk freed".to_string());
    // With no thread to be had they are freed here.
    let freed = thread.spawn(move || drop((painted, widths)));
    #[cfg(test)]
    FREED.set(freed.ok());
    #[cfg(not(test))]
    drop(freed);
}

#[cfg(test)]
thread_local! {
    /// The thread of the last walk that this one let go of ([`let_go`]).
    pub(super) static FREED: std::cell::Cell<Option<std::thread::JoinHandle<()>>> =
        const { std::cell::Cell::new(None) };
}

impl Session {
    /// The key of the page `view` shows, with its document open.
    fn geometry_key(&self, view: &View) -> Option<GeometryKey> {
        let open = self.documents.get(&view.document?)?;
        Some(GeometryKey {
            document: open.document.hash(),
            page: view.page,
            layers: view.drawn().layers,
            paints_out: view.paints_out(),
        })
    }

    /// The walk of what `view` shows, or its refusal; `None` while it is not in.
    pub(super) fn walk_held<'a>(&self, view: &'a View) -> Option<&'a Result<PageWalk, Error>> {
        let key = self.geometry_key(view)?;
        (view.geometry.held.as_ref()).filter(|_| view.geometry.key == Some(key))
    }

    /// Whether Messages reads the walk of the page `window` shows: it is the open drawer, "Engine
    /// notes" is unfolded, and a note of the page is on a layer or on a rule over layers.
    fn notes_read_walk(&self, window: WindowId) -> bool {
        let Some(view) = self.views.get(&window) else {
            return false;
        };
        !view.means
            && view.omitted.others
            && self.messages_open(window)
            && (self.page_notes(window, view.page))
                .is_some_and(|notes| notes.notes().iter().any(PageNote::of_optional_content))
    }

    /// Whether the walk of `view`'s generation is in flight in `window`.
    fn walks(&self, window: WindowId, view: &View) -> bool {
        self.running.iter().any(|job| {
            job.window == window
                && job.kind == Kind::Geometry
                && job.generation == view.geometry.generation
        })
    }

    /// Whether anything reads the walk of the page `window` shows: a tool in hand that asks for the
    /// geometry with its switch on, a mode or the engine's notes
    /// ([`Session::notes_read_walk`]). A document that is not a PDF has none.
    fn geometry_wanted(&self, window: WindowId, view: &View) -> bool {
        !view.means
            && (self.reads_in_hand(window, crate::extension::ToolRead::Geometry)
                || view.mode != Mode::Preview
                || self.notes_read_walk(window))
    }

    /// Takes the walk of the page `window` shows out of its view where nothing reads it, its job
    /// stopped. What was walked is given back, for
    /// its memory to be freed elsewhere.
    pub(super) fn take_unread_geometry(&mut self, window: WindowId) -> Option<Arc<Painted>> {
        let view = self.views.get(&window)?;
        if view.geometry.key.is_none() || self.geometry_wanted(window, view) {
            return None;
        }
        self.stop_jobs(window, Some(Kind::Geometry));
        self.stop_jobs(window, Some(Kind::Widths));
        let held = self.views.get_mut(&window)?.geometry.reset().held?;
        held.ok().map(PageWalk::into_painted)
    }

    /// The tab of `window` is hidden: the walk in flight stops, to be asked again when it is shown,
    /// and that for the widths with the walk held, which would else be taken for a failed one.
    pub(super) fn leave_geometry(&mut self, window: WindowId) {
        let flies = |job: &Running| {
            job.window == window && matches!(job.kind, Kind::Geometry | Kind::Widths)
        };
        if !self.running.iter().any(flies) {
            return;
        }
        self.stop_jobs(window, Some(Kind::Geometry));
        self.stop_jobs(window, Some(Kind::Widths));
        let old = (self.views.get_mut(&window)).map(|view| view.geometry.reset());
        if let Some(Geometry {
            held: Some(Ok(walk)),
            widths,
            ..
        }) = old
        {
            let_go(walk, widths.flatten());
        }
    }

    /// The user's stop holds the walk in flight; with none in flight it holds nothing.
    pub(super) fn hold_geometry(&mut self, window: WindowId) {
        let walks = (self.views.get(&window)).is_some_and(|view| self.walks(window, view));
        if walks && let Some(view) = self.views.get_mut(&window) {
            view.geometry.stopped = true;
        }
    }







    pub(crate) fn schedule_geometry(&mut self, jobs: &Jobs) {
        for window in self.windows.clone() {
            let Some(view) = self.views.get(&window) else {
                continue;
            };
            let now = self.geometry_key(view);
            if view.geometry.key.is_some() && view.geometry.key != now {
                self.stop_jobs(window, Some(Kind::Geometry));
                self.stop_jobs(window, Some(Kind::Widths));
                let old = (self.views.get_mut(&window)).map(|view| view.geometry.reset());
                if let Some(Geometry {
                    held: Some(Ok(walk)),
                    widths,
                    ..
                }) = old
                {
                    let_go(walk, widths.flatten());
                }
            }
            let (Some(view), Some(key)) = (self.views.get(&window), now) else {
                continue;
            };
            let walks = self.walks(window, view);
            let wanted = self.geometry_wanted(window, view);
            let waits = view.geometry.stopped
                && matches!(view.state, DrawState::Stopped)
                && !self.notes_read_walk(window);
            if wanted && !view.asks_nothing() && view.geometry.held.is_none() && !walks && !waits {
                self.start_geometry(window, key, jobs);
            } else if wanted && self.snaps_in_hand(window) && !view.asks_nothing() {
                self.start_widths(window, jobs);
            } else if !wanted && let Some(view) = self.views.get_mut(&window) {
                view.geometry.stopped = false;
            }
        }
    }

    /// The walk of the page of `key` in the window's view, taken from the document's holder: the job
    /// waits for one that another started. A stop lets go of it alone.
    fn start_geometry(&mut self, window: WindowId, key: GeometryKey, jobs: &Jobs) {
        let Some(view) = self.views.get(&window) else {
            return;
        };
        let Some(open) = view.document.and_then(|id| self.documents.get(&id)) else {
            return;
        };
        let (document, kept) = (open.document.clone(), open.kept.clone());
        let (page, layers) = (key.page, key.layers.clone());
        let paints_out = key.paints_out.clone();
        let generation = view.geometry.generation;
        let handle = jobs.spawn(Job::new(move |stop| {
            let cancel = Cancel::new();
            let flag = cancel.clone();
            stop.on_stop(move || flag.cancel());
            match guarded(|| kept.walk(&document, page, &layers, &paints_out, &cancel)) {
                Ok(painted) => Ok(Box::new(painted)),
                Err(DrawError::Canceled) => Err(JobError::Stopped),
                Err(error) => Err(JobError::Failed(draw_error(&error))),
            }
        }));
        let log = self.job_spawned(Some(window), "geometry", Vec::new());
        self.running.push(Running {
            window,
            kind: Kind::Geometry,
            generation,
            trial: 0,
            handle,
            log,
        });
        if let Some(view) = self.views.get_mut(&window) {
            view.geometry.key = Some(key);
            view.geometry.stopped = false;
        }
    }

    /// Whether the tool in hand of `window` snaps to the page's lines.
    fn snaps_in_hand(&self, window: WindowId) -> bool {
        self.reads_in_hand(window, crate::extension::ToolRead::Geometry)
            && [crate::TAPE, crate::LINK_POINTS.as_str()]
                .map(Some)
                .contains(&self.tool(window))
    }

    /// The widths of the strokes of the walk held, asked once: a stroke's sides count by its width
    /// ([`Session::snap_place`]), and until it is known by the lines near them. No read a tool
    /// declares says so: the one that snaps is known by its name.
    fn start_widths(&mut self, window: WindowId, jobs: &Jobs) {
        let Some(view) = self.views.get(&window) else {
            return;
        };
        let geometry = &view.geometry;
        let (Some(Ok(walk)), None, Some(key)) = (&geometry.held, &geometry.widths, &geometry.key)
        else {
            return;
        };
        let flies = |job: &Running| {
            job.window == window
                && job.kind == Kind::Widths
                && job.generation == geometry.generation
        };
        let Some(open) = view.document.and_then(|id| self.documents.get(&id)) else {
            return;
        };
        if self.running.iter().any(flies) {
            return;
        }
        let (document, walk, page) = (open.document.clone(), walk.clone(), key.page);
        let generation = geometry.generation;
        let handle = jobs.spawn(Job::new(move |stop| {
            let cancel = Cancel::new();
            let flag = cancel.clone();
            stop.on_stop(move || flag.cancel());
            match guarded(|| walk.widths(&document, page, &cancel)) {
                Ok(widths) => Ok(Box::new(widths)),
                Err(DrawError::Canceled) => Err(JobError::Stopped),
                Err(error) => Err(JobError::Failed(draw_error(&error))),
            }
        }));
        let log = self.job_spawned(Some(window), "widths", Vec::new());
        self.running.push(Running {
            window,
            kind: Kind::Widths,
            generation,
            trial: 0,
            handle,
            log,
        });
    }

    /// The widths of the view's geometry generation: nothing shown changes by them, the next move
    /// asks.
    pub(crate) fn apply_widths(
        &mut self,
        window: WindowId,
        generation: u64,
        result: JobResult,
    ) -> bool {
        let view = self.views.get_mut(&window);
        if let Some(view) = view.filter(|view| view.geometry.generation == generation) {
            let widths = result.ok().and_then(|value| value.downcast().ok());
            let widths = widths.and_then(|widths: Box<Option<Widths>>| *widths);
            view.geometry.widths = Some(widths.map(Arc::new));
        }
        false
    }

    /// A walk's answer of the view's geometry generation, held for its key: the geometry, or a
    /// refusal (told in a mode alone: Preview shows no outlines); a stopped one or an older one is
    /// dropped. Of what is shown only the engine's notes change by it, whoever asked for the walk:
    /// `true` where they read it.
    pub(crate) fn apply_geometry(
        &mut self,
        window: WindowId,
        generation: u64,
        result: JobResult,
    ) -> bool {
        let view = self.views.get_mut(&window);
        let Some(view) = view.filter(|view| view.geometry.generation == generation) else {
            // A walk that came late, which nothing else may hold.
            if let Ok(walk) = result.map(|value| value.downcast::<PageWalk>())
                && let Ok(walk) = walk
            {
                let_go(*walk, None);
            }
            return false;
        };
        match result {
            Ok(value) => {
                if let Ok(walk) = value.downcast::<PageWalk>() {
                    view.geometry.held = Some(Ok(*walk));
                }
            }
            Err(JobError::Stopped) => return false,
            Err(error) => {
                let error = error.to_error();
                // a mode's outlines refused are told, never a white page alone.
                if view.mode != Mode::Preview && !matches!(view.state, DrawState::Refused(_)) {
                    view.message = Some(no_outlines(error.clone()));
                }
                view.geometry.held = Some(Err(error));
            }
        }
        self.notes_read_walk(window)
    }

    /// What a window's composites lay over them in a mode:
    /// `None` while its geometry of the view's key is neither held nor refused,
    /// so its composites wait; `Some(None)` in Preview; else the outlines' work, a refused walk's
    /// without geometry (the fading alone), as a page's whose boxes are refused. The walk's, the
    /// boxes' and the crosses' refusals are told in the window's message, as what is missing of the
    /// outlines; a page that is refused itself keeps its own.
    pub(crate) fn wire_of(&mut self, window: WindowId) -> Option<Option<Arc<Wire>>> {
        let outlines = self.outlines_asked(window);
        let view = self.views.get(&window)?;
        let Some(outlines) = outlines else {
            return Some(None);
        };
        let key = self.geometry_key(view);
        if view.geometry.key.is_none() || view.geometry.key != key {
            return None;
        }
        // A refused walk, or boxes refused, by which the walk would lie, keeps the fading without
        // geometry, told on every return to a mode, the refusal held from Preview too.
        let (place, painted, refused) = match (view.boxes.as_ref()?, view.geometry.held.as_ref()?) {
            (Ok(boxes), Ok(painted)) => (Placement::of(view, boxes), Some(painted.clone()), None),
            (Ok(boxes), Err(error)) => (Placement::of(view, boxes), None, Some(error)),
            (Err(error), _) => (Placement::NOWHERE, None, Some(error)),
        };
        let refused = refused.cloned().map(no_outlines);
        let shown = view.shown_inks().inks;
        let wire = Wire {
            inks: shown.iter().map(|ink| ink.name.clone()).collect(),
            place,
            width: view.area.scale.max(1.0),
            artwork: outlines.artwork,
            images: outlines.images,
            painted,
        };
        let crosses = || wire.painted.as_ref()?.crosses_refused();
        let refused = refused.or_else(|| crosses().map(no_crosses));
        if let (Some(refused), Some(view)) = (refused, self.views.get_mut(&window))
            && !matches!(view.state, DrawState::Refused(_))
            && view.message.as_ref() != Some(&refused)
        {
            view.message = Some(refused);
        }
        Some(Some(Arc::new(wire)))
    }

    /// The caught place across a line at `angle` (on the shown page) through `at` (shown
    /// points), as `gauge::along` measures it; `None` with no catch. The page's own edge and its
    /// declared boxes count as for [`Session::snap_place`]; the painted edges join them but with no
    /// geometry of the view's key, a refusal, the shift not known, or a staggered cut.
    /// In a move the answer may be none or the last place, and come with the move given once
    /// more ([`super::catch`]).
    pub fn gauge_edge(&self, window: WindowId, at: [f64; 2], angle: f64) -> Option<f64> {
        match self.catch_asks(window, Ask::Edge { at, angle })? {
            Found::Edge(place) => Some(place),
            Found::Place(_) => None,
        }
    }

    /// The place an end of a measure snaps to near `at` (shown points), with `along` on the line
    /// through `at` at that many degrees alone, and what is there; `None` where nothing is near.
    /// The page's own edge, while the window shows the
    /// page alone, and its declared boxes, while they are shown, need no geometry; the painted
    /// lines join where they are known. In a move as [`Session::gauge_edge`].
    pub fn snap_place(&self, window: WindowId, at: [f64; 2], along: Option<f64>) -> Option<Place> {
        match self.catch_asks(window, Ask::Snap { at, along })? {
            Found::Place(place) => Some(place),
            Found::Edge(_) => None,
        }
    }

    /// [`Session::gauge_edge`] with the work left in `budget`, lessened by the strip's queries, and no
    /// move in hand: the tests read a strip's work by it.
    pub fn edge_within(
        &self,
        window: WindowId,
        at: [f64; 2],
        angle: f64,
        budget: &mut u64,
    ) -> Option<f64> {
        let mut work = Work {
            budget,
            cancel: None,
            gave_up: false,
        };
        let view = self.views.get(&window)?;
        self.basis(view).edge(at, angle, &mut work)
    }

    /// All that a question reads of `view`, as it is now.
    pub(super) fn basis(&self, view: &View) -> Basis {
        let geometry = &view.geometry;
        let repeat = view.repetition();
        // With a staggered cut the die, not the frame, decides which copy a place shows:
        // nothing painted is caught, as while the shift is not known; the frame's grid would
        // catch an edge the die hides and miss the one it shows.
        let cut = repeat.as_ref().is_some_and(|repeat| repeat.cut.is_some());
        let known = geometry.key.is_some()
            && geometry.key == self.geometry_key(view)
            && !shift_unknown(view)
            && !cut;
        let walk = geometry.held.as_ref().filter(|_| known);
        let painted = walk.and_then(|walk| walk.as_ref().ok());
        let shown = view.shown_inks().inks;
        let inks: Vec<String> = shown.iter().map(|ink| ink.name.clone()).collect();
        let stage = view.upright_stage();
        let boxes = view.boxes.as_ref().and_then(|boxes| boxes.as_ref().ok());
        let boxes = boxes.map_or_else(Vec::new, |boxes| {
            let alone = repeat.is_none().then_some(boxes.shown);
            let declared = boxes.declared().filter(|_| view.boxes_shown());
            // The crop box's frame is drawn alone where it is not the area shown.
            let framed = boxes.cropped().filter(|_| !view.boxes_shown());
            (alone.into_iter().chain(framed))
                .chain(declared.map(|(_, rect)| rect))
                .map(|rect| [rect.left, rect.top, rect.right, rect.bottom])
                .map(|rect| stage.map_or(rect, |stage| on_the_stage(rect, stage)))
                .collect()
        });
        Basis {
            painted: painted.map(|walk| Arc::downgrade(walk.painted())),
            widths: (geometry.widths.as_ref().filter(|_| known))
                .and_then(Option::as_ref)
                .map(Arc::downgrade),
            askew: view.askew(),
            device: view.page_device(),
            pixel: pixel(view),
            shifts: shifts(view, &inks),
            inks,
            repeat: repeat.map(|repeat| (repeat.span(), repeat.offsets())),
            stage,
            boxes,
        }
    }
}

/// A mode's outlines refused by `error`: the page itself is drawn, so the text of `draw.page` says
/// by `what` that they are missing. Any other error keeps its own sentence.
pub(super) fn no_outlines(error: Error) -> Error {
    match error.code {
        "draw.page" => error.arg("what", "outlines"),
        _ => error,
    }
}

/// The images' frames outlined without their crosses, refused by the engine's `code`, which no
/// sentence shows.
pub(super) fn no_crosses(code: &'static str) -> Error {
    Error::new("draw.page")
        .arg("code", code)
        .arg("why", crate::error::why(code))
        .arg("what", "crosses")
}

/// All that a question at a place reads of the view, for the interface thread and the job alike:
/// an answer is of the view it is equal to. All of it
/// is of the upright page, whatever angle it is shown at: the lines are caught there, and what is
/// asked and answered, shown points, goes in and out by the angle ([`Basis::turned_in`]).
#[derive(Clone, Debug)]
pub(super) struct Basis {
    /// The angle the page is shown at, with its sides; none of an upright one.
    askew: Option<Askew>,
    /// The walk held, by a weak hold, so that no question kept holds a page left behind; none with no
    /// geometry of the view's key, a refused walk, the shift not known or a staggered cut.
    painted: Option<Weak<Painted>>,
    /// The widths of its strokes, by a weak hold too; none where they are not known or not in yet.
    widths: Option<Weak<Widths>>,
    device: Option<[f64; 6]>,
    /// A logical pixel in shown points.
    pub pixel: f64,
    /// The inks shown, and where the plate of each stands.
    inks: Vec<String>,
    shifts: Vec<[f64; 2]>,
    /// The span of a copy and the copies' offsets, where the window repeats its page.
    repeat: Option<([f64; 4], Vec<[f64; 2]>)>,
    stage: Option<[f64; 4]>,
    /// The page's own edge, while the window shows the page alone, and its declared boxes shown, each
    /// [`on_the_stage`].
    boxes: Vec<[f64; 4]>,
}

impl PartialEq for Basis {
    /// The walk itself by its pointer. The widths are left out: they come once a walk, and what was
    /// answered before them stands until the next move.
    fn eq(&self, other: &Basis) -> bool {
        let walk = match (&self.painted, &other.painted) {
            (Some(one), Some(other)) => one.ptr_eq(other),
            (None, None) => true,
            _ => false,
        };
        walk && self.askew == other.askew
            && self.device == other.device
            && self.pixel == other.pixel
            && self.inks == other.inks
            && self.shifts == other.shifts
            && self.repeat == other.repeat
            && self.stage == other.stage
            && self.boxes == other.boxes
    }
}

/// The work a question may take: what is left (the engine's work, shared by its queries), the flag
/// that ends it, and whether it gave up at its budget.
pub(super) struct Work<'a> {
    pub budget: &'a mut u64,
    pub cancel: Option<&'a Cancel>,
    pub gave_up: bool,
}

impl Basis {
    /// The walk, for a job that is to hold it while it asks.
    pub(super) fn walked(&self) -> Option<Arc<Painted>> {
        self.painted.as_ref()?.upgrade()
    }

    /// A shown point and the angle of a line through it, counterclockwise, on the upright page; `None`
    /// where the page cannot be turned back.
    fn turned_in(&self, at: [f64; 2], angle: f64) -> Option<([f64; 2], f64)> {
        let Some(Askew { tilt, sides }) = self.askew else {
            return Some((at, angle));
        };
        let angle = (angle + tilt.degrees()).rem_euclid(180.0);
        Some((apply(invert(tilt.affine(sides))?, at), angle))
    }

    /// The answer of [`Session::gauge_edge`]; a give-up ends the painted lines alone.
    pub(super) fn edge(&self, at: [f64; 2], angle: f64, work: &mut Work<'_>) -> Option<f64> {
        let (foot, turned) = self.turned_in(at, angle)?;
        let strip = Strip {
            foot,
            angle: turned,
            pixel: self.pixel,
        };
        let tolerance = TOLERANCE * strip.pixel;
        let asked = (strip_box(&strip), tolerance, Strokes::Outline);
        let painted = self.painted_lines(asked, work).unwrap_or_default();
        let lines: Vec<_> = (painted.into_iter().map(|line| line.points))
            .chain(sides(&self.boxes, self.stage))
            .collect();
        let u = caught(&lines, &strip)?;
        let Some(Askew { tilt, sides }) = self.askew else {
            return Some(along(at, angle) + u);
        };
        // By its point: on the two pages the places across a line are counted from corners of their own.
        let ([x, y], [across, down]) = (foot, normal(turned));
        let place = apply(tilt.affine(sides), [x + u * across, y + u * down]);
        Some(along(place, angle))
    }

    /// The answer of [`Session::snap_place`]; a give-up ends the painted lines alone.
    pub(super) fn snap(
        &self,
        at: [f64; 2],
        along: Option<f64>,
        work: &mut Work<'_>,
    ) -> Option<Place> {
        let stage = self.stage?;
        let (at, angle) = self.turned_in(at, along.unwrap_or_default())?;
        let spot = Spot {
            at,
            along: along.map(|_| angle),
            pixel: self.pixel,
        };
        let mut lines: Vec<Near> = Vec::new();
        // A stroke's number: one for each object, copy and shift.
        let mut numbers: BTreeMap<(u32, usize, usize), usize> = BTreeMap::new();
        let widths = self.widths.as_ref().and_then(Weak::upgrade);
        let scale = (self.device).map(|[a, b, c, d, ..]| (a * d - b * c).abs().sqrt());
        for (area, strokes) in [
            (middle_box(&spot), Strokes::Middle),
            (side_box(&spot), Strokes::Outline),
        ] {
            let asked = (area, FINE * spot.pixel, strokes);
            let Some(found) = self.painted_lines(asked, work) else {
                break;
            };
            for line in found {
                let next = numbers.len();
                let mut number = || *numbers.entry(line.of).or_insert(next);
                let of = match strokes {
                    Strokes::Middle if line.stroke => Of::Middle(number()),
                    Strokes::Middle => Of::Edge,
                    Strokes::Outline if line.stroke => Of::Side(number()),
                    // The fills came with the middles.
                    Strokes::Outline => continue,
                };
                let width = (widths.as_ref()).and_then(|widths| widths.of(line.of.0));
                lines.push(Near {
                    points: line.points,
                    of,
                    width: width.zip(scale).map(|(width, scale)| width * scale),
                    asked: Some(line.asked),
                });
            }
        }
        lines.extend(self.boxes.iter().map(|[l, t, r, b]| Near {
            points: vec![[*l, *t], [*r, *t], [*r, *b], [*l, *b], [*l, *t]],
            of: Of::Edge,
            width: None,
            asked: None,
        }));
        let place = snapped(&lines, &spot, stage)?;
        let Some(Askew { tilt, sides }) = self.askew else {
            return Some(place);
        };
        let at = apply(tilt.affine(sides), place.at);
        Some(Place { at, ..place })
    }

    /// The painted lines within `area` (shown points) of the parts that count for the inks shown,
    /// within `tolerance` points, the strokes as asked: each in shown points where its ink's plate
    /// stands and in each copy of a repeat that reaches the area. `None` with no walk held, or where a
    /// query gave up at its budget, which `work` tells: the engine is not asked with none left.
    fn painted_lines(
        &self,
        (area, tolerance, strokes): ([f64; 4], f64, Strokes),
        work: &mut Work<'_>,
    ) -> Option<Vec<Line>> {
        let painted = self.walked()?;
        let device = self.device?;
        let back = invert(device)?;
        let names: Vec<&str> = self.inks.iter().map(String::as_str).collect();
        let shifts = &self.shifts;
        let reach = (shifts.iter()).fold(0.0_f64, |most, [x, y]| most.max(x.abs()).max(y.abs()));
        let [left, top, right, bottom] = area;
        let grown = [left - reach, top - reach, right + reach, bottom + reach];
        let mut lines = Vec::new();
        for (copy, [dx, dy], area) in self.copies(grown)? {
            let user = user_box(back, area);
            if *work.budget == 0 {
                work.gave_up = true;
                return None;
            }
            let edges = painted.edges(user, tolerance, strokes, &names, work.budget, work.cancel);
            let Some(edges) = edges.ok()? else {
                work.gave_up = true;
                return None;
            };
            for edge in edges {
                let mut placed: Vec<[f64; 2]> = Vec::new();
                for ink in edge.inks {
                    let Some([sx, sy]) = shifts.get(ink).copied() else {
                        continue;
                    };
                    if placed.contains(&[sx, sy]) {
                        continue;
                    }
                    placed.push([sx, sy]);
                    let line = edge.points.iter().map(|point| {
                        let [x, y] = apply(device, *point);
                        [x + dx + sx, y + dy + sy]
                    });
                    let [x0, y0, x1, y1] = area;
                    lines.push(Line {
                        points: line.collect(),
                        stroke: edge.stroke,
                        of: (edge.object, copy, ink),
                        asked: [x0 + dx + sx, y0 + dy + sy, x1 + dx + sx, y1 + dy + sy],
                    });
                }
            }
        }
        Some(lines)
    }

    /// each copy of the lattice (`Repeat::offsets`) whose span (`Repeat::span`, the
    /// frame) meets `grown` (shown points), as its place in the lattice, its offset and the area of
    /// the home page asked for it: that span met with `grown` and with the stage, both less the
    /// offset, so the engine makes the frame's cut. Without the repeat the page is the one copy, uncut.
    fn copies(&self, grown: [f64; 4]) -> Option<Vec<PageCopy>> {
        let Some((span, offsets)) = &self.repeat else {
            return Some(vec![(0, [0.0, 0.0], grown)]);
        };
        let stage = self.stage?;
        let mut out = Vec::new();
        for (copy, [dx, dy]) in offsets.iter().copied().enumerate() {
            let less = |[x0, y0, x1, y1]: [f64; 4]| [x0 - dx, y0 - dy, x1 - dx, y1 - dy];
            let area = meet(meet(*span, less(grown)), less(stage));
            if area[0] < area[2] && area[1] < area[3] {
                out.push((copy, [dx, dy], area));
            }
        }
        Some(out)
    }
}

/// Points: on a sheet over 2.9 m two roundings to `f32`, of up to 4.88e-4 each, put a side past it.
const STAGE_SLACK: f64 = 2e-3;

/// `rect` with each side that lies past the `stage` by no more than [`STAGE_SLACK`] taken as the
/// stage's own: past it no tool catches a side or a corner.
fn on_the_stage([x0, y0, x1, y1]: [f64; 4], [left, top, right, bottom]: [f64; 4]) -> [f64; 4] {
    let on = |at: f64, from: f64, to: f64| {
        let within = (from - STAGE_SLACK..=to + STAGE_SLACK).contains(&at);
        if within { at.max(from).min(to) } else { at }
    };
    [
        on(x0, left, right),
        on(y0, top, bottom),
        on(x1, left, right),
        on(y1, top, bottom),
    ]
}

/// The sides of `boxes`, each a line of two points cut to the `stage`; none past it, for a line
/// clamped to the stage would stand elsewhere than its side.
fn sides(boxes: &[[f64; 4]], stage: Option<[f64; 4]>) -> Vec<Vec<[f64; 2]>> {
    let Some([left, top, right, bottom]) = stage else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for &[x0, y0, x1, y1] in boxes {
        let (from, to) = (x0.max(left), x1.min(right));
        let levels = [y0, y1].into_iter().filter(|y| (top..=bottom).contains(y));
        if from < to {
            out.extend(levels.map(|y| vec![[from, y], [to, y]]));
        }
        let (from, to) = (y0.max(top), y1.min(bottom));
        let uprights = [x0, x1].into_iter().filter(|x| (left..=right).contains(x));
        if from < to {
            out.extend(uprights.map(|x| vec![[x, from], [x, to]]));
        }
    }
    out
}

/// A painted line near what is asked, in shown points.
struct Line {
    points: Vec<[f64; 2]>,
    /// Of its object's stroke.
    stroke: bool,
    /// Its object, its copy of the repeat and the ink whose plate's shift it stands at.
    of: (u32, usize, usize),
    /// The area the engine was asked for, moved with the line.
    asked: [f64; 4],
}

/// a logical pixel in shown points, by the device's ppi and the display scale.
fn pixel(view: &View) -> f64 {
    72.0 * view.area.scale / f64::from(view.window_ppi())
}

/// Where default user space lies on a page's raster: the page's device matrix (points at 72 ppi,
/// exact) and shown height, both turned by the angle the page is shown at.
#[derive(Clone, Copy)]
pub(crate) struct Placement {
    device: [f64; 6],
    height: f64,
}

impl Placement {
    /// Of a page whose boxes are refused: no matrix of it is turned back, so nothing is laid.
    const NOWHERE: Placement = Placement {
        device: [0.0; 6],
        height: 0.0,
    };

    fn of(view: &View, boxes: &PageBoxes) -> Placement {
        let (mut device, mut height) = (boxes.device, boxes.shown.bottom);
        if let Some(Askew { tilt, sides }) = view.askew() {
            device = tilt.after(device, sides);
            [_, height] = tilt.size(sides);
        }
        Placement { device, height }
    }

    /// The raster's matrix at `ppi`: the device matrix scaled by `ppi / 72`, its
    /// `f` moved by the raster's own whole-pixel rounding (`rows`, its height in whole pixels, less
    /// the page's height at `ppi`), less `origin`, the cell's top left in the raster.
    pub(crate) fn matrix(&self, ppi: u32, rows: u32, origin: [f64; 2]) -> [f64; 6] {
        let scale = f64::from(ppi) / 72.0;
        let [a, b, c, d, e, f] = self.device.map(|value| value * scale);
        let rounding = f64::from(rows) - self.height * scale;
        [a, b, c, d, e - origin[0], f + rounding - origin[1]]
    }
}

/// What an extension's areas lay over a window's composites, for its
/// jobs: the fading, over any page, and the shapes where they can be laid.
pub(crate) struct AreaWork {
    pub artwork: u8,
    pub laid: Option<AreasLaid>,
}

/// The shapes of areas over their own page, whose boxes are read.
pub(crate) struct AreasLaid {
    shapes: AreaShapes,
    /// The shapes' groups as the filler takes them.
    groups: Vec<(bool, Range<u32>)>,
    pub place: Placement,
    pub looks: Vec<([u8; 3], u32)>,
    /// The width of a stripe where groups overlap, pixels of the picture.
    pub stripe: u32,
}

/// The width of a stripe, logical pixels.
const STRIPE: f64 = 4.0;

impl AreaWork {
    /// The one place that makes it, for the window's composites and the loupe's; `None` with no
    /// areas.
    pub(crate) fn of(view: &View) -> Option<AreaWork> {
        let areas = view.treatment.as_deref()?.areas.as_ref()?;
        let laid = view.laid_areas().map(|(areas, boxes)| AreasLaid {
            shapes: areas.shapes.clone(),
            groups: (areas.shapes.groups().iter())
                .map(|(rule, objects)| (*rule == FillRule::EvenOdd, objects.clone()))
                .collect(),
            place: Placement::of(view, boxes),
            looks: areas.looks.clone(),
            stripe: (STRIPE * view.area.scale).round().max(1.0) as u32,
        });
        Some(AreaWork {
            artwork: areas.artwork,
            laid,
        })
    }
}

impl AreasLaid {
    /// The shapes as the filler takes them.
    pub(crate) fn areas(&self) -> Areas<'_> {
        Areas {
            groups: &self.groups,
            objects: self.shapes.objects(),
            runs: self.shapes.runs(),
            points: self.shapes.points(),
        }
    }
}

/// The outlines of a window in a mode, for its composite jobs:
/// the page's geometry, the inks shown, where the page lies on its raster, the line's
/// width in device pixels, and the look.
pub(crate) struct Wire {
    painted: Option<PageWalk>,
    inks: Vec<String>,
    pub place: Placement,
    width: f64,
    pub artwork: u8,
    images: bool,
}

impl Wire {
    /// Whether the page's geometry is held: a refused walk's outlines are none, its fading stays.
    pub(crate) fn walked(&self) -> bool {
        self.painted.is_some()
    }

    /// The mask of the outlines over a cell of `size` pixels through `matrix` at `ppi`: the
    /// cell's box in default user space, grown by the line's half width and a pixel, asked at
    /// half a device pixel; a stop by `cancel` is [`DrawError::Canceled`].
    pub(crate) fn mask(
        &self,
        matrix: [f64; 6],
        ppi: u32,
        [columns, rows]: [u32; 2],
        cancel: &Cancel,
    ) -> Result<Vec<u8>, DrawError> {
        let size = [columns as usize, rows as usize];
        let Some(back) = invert(matrix) else {
            return Ok(vec![0; size[0] * size[1]]);
        };
        let [x0, y0, x1, y1] = user_box(back, [0.0, 0.0, f64::from(columns), f64::from(rows)]);
        let grow = (self.width / 2.0 + 1.0) * 72.0 / f64::from(ppi);
        let area = [x0 - grow, y0 - grow, x1 + grow, y1 + grow];
        let inks: Vec<&str> = self.inks.iter().map(String::as_str).collect();
        let tolerance = 36.0 / f64::from(ppi);
        let Some(painted) = &self.painted else {
            return Ok(vec![0; size[0] * size[1]]);
        };
        let lines = painted.outlines(area, tolerance, &inks, self.images, cancel)?;
        Ok(wire_mask(&lines, matrix, size, self.width))
    }
}

/// where each of `names` stands in the picture shown, points of the upright page: its
/// plate's offset, turned back by the angle it was made at,
/// under Simulate Misregistration at the picture's ppi, a Technical ink not moved (as `origins`
/// has it); none without a shift.
fn shifts(view: &View, names: &[String]) -> Vec<[f64; 2]> {
    let Some((apart, ppi)) = shown_shift(view) else {
        return vec![[0.0, 0.0]; names.len()];
    };
    let inks = meter_inks(view);
    let point = 72.0 / f64::from(ppi);
    let moved = |name: &str| inks.iter().any(|ink| ink.name == name && ink.counted);
    (names.iter())
        .map(|name| {
            if !moved(name) {
                return [0.0, 0.0];
            }
            let [dx, dy] = apart.offset(name, ppi);
            (apart.tilt.back()).turn([f64::from(dx) * point, f64::from(dy) * point])
        })
        .collect()
}

/// A copy of the lattice, by [`Basis::copies`]: its place there, its offset, the area asked of the page.
type PageCopy = (usize, [f64; 2], [f64; 4]);

/// Two boxes `[left, top, right, bottom]` met.
fn meet(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

/// A box of shown points in default user space, `[x0, y0, x1, y1]`: the box of its four corners
/// through `back`, the inverse of the device matrix (axis-aligned under `/Rotate` and a mirror).
fn user_box(back: [f64; 6], [left, top, right, bottom]: [f64; 4]) -> [f64; 4] {
    let corners = [[left, top], [right, top], [left, bottom], [right, bottom]];
    corners.iter().map(|corner| apply(back, *corner)).fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |[x0, y0, x1, y1], [x, y]| [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
    )
}
