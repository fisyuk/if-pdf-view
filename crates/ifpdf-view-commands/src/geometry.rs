//! The page's painted geometry for the Size Gauge's catch
//! and for the places an end of a measure snaps to:
//! walked once a window in a job of its own kind, started at a
//! poll where a tool that reads it is in hand, held for its key (the document's bytes, the page, the
//! layers drawn), read by the engine's notes on layers too,
//! and asked by [`Session::gauge_edge`] and [`Session::snap_place`] at the tool's
//! pointer events alone. Both gather their lines by one function. The box asked goes to the engine through the inverse of the page's device matrix, the edges come back through
//! it, each where its ink's plate stands in the picture shown and in each copy of a repeat
//! that reaches the strip, none under a staggered cut.

use std::collections::BTreeMap;
use std::sync::Arc;

use ifpdf_host::Cancel;
use ifpdf_view_drawing::{DrawError, LayerChoice, PageNote, Painted, Strokes, wire_mask};
use ifpdf_view_qc::snap::{FINE, Near, Of, Spot, middle_box, side_box, snapped};
use ifpdf_view_qc::{BUDGET, Strip, TOLERANCE, caught, strip_box};

use super::meter::{meter_inks, shift_unknown, shown_shift};
use super::modes::Mode;
use super::{Kind, Running, Session, WindowId, draw_error, guarded};
use crate::gauge::along;
use crate::jobs::{Job, JobError, JobResult, Jobs};
use crate::view::{DrawState, View, apply, invert};

/// What a page's geometry is of: the document's bytes, the page, the layers drawn.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GeometryKey {
    document: [u8; 32],
    page: usize,
    layers: LayerChoice,
}

/// A view's painted geometry: the key of the walk held or in flight, the walk's
/// answer, and the generation its job is of.
#[derive(Clone, Debug, Default)]
pub(crate) struct Geometry {
    pub(crate) generation: u64,
    key: Option<GeometryKey>,
    /// The walk of `key`: the page's geometry, or the code of its refusal; `None` in flight.
    held: Option<Result<Arc<Painted>, &'static str>>,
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
}

impl Session {
    /// The key of the page `view` shows, with its document open.
    fn geometry_key(&self, view: &View) -> Option<GeometryKey> {
        let open = self.documents.get(&view.document?)?;
        Some(GeometryKey {
            document: open.document.hash(),
            page: view.page,
            layers: view.drawn().layers,
        })
    }

    /// The walk of what `view` shows, or the code of its refusal; `None` while it is not in.
    pub(super) fn walk_held<'a>(
        &self,
        view: &'a View,
    ) -> Option<&'a Result<Arc<Painted>, &'static str>> {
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
                if let Some(view) = self.views.get_mut(&window) {
                    let generation = view.geometry.generation + 1;
                    view.geometry = Geometry {
                        generation,
                        ..Geometry::default()
                    };
                }
            }
            let (Some(view), Some(key)) = (self.views.get(&window), now) else {
                continue;
            };
            let walks = self.walks(window, view);
            let gauge = self.reads_in_hand(window, crate::extension::ToolRead::Geometry);
            // a window in a mode walks its page too.
            // A document that is not a PDF has none.
            let notes = self.notes_read_walk(window);
            let wanted = !view.means && (gauge || view.mode != Mode::Preview || notes);
            let waits = view.geometry.stopped && matches!(view.state, DrawState::Stopped) && !notes;
            if wanted && !view.stands_still() && view.geometry.held.is_none() && !walks && !waits {
                self.start_geometry(window, key, jobs);
            } else if !wanted && let Some(view) = self.views.get_mut(&window) {
                view.geometry.stopped = false;
            }
        }
    }

    /// The walk of the page of `key` in the window's view.
    fn start_geometry(&mut self, window: WindowId, key: GeometryKey, jobs: &Jobs) {
        let Some(view) = self.views.get(&window) else {
            return;
        };
        let Some(open) = view.document.and_then(|id| self.documents.get(&id)) else {
            return;
        };
        let document = open.document.clone();
        let (page, layers) = (key.page, key.layers.clone());
        let generation = view.geometry.generation;
        let handle = jobs.spawn(Job::new(move |stop| {
            let cancel = Cancel::new();
            let flag = cancel.clone();
            stop.on_stop(move || flag.cancel());
            match guarded(|| Painted::new(&document, page, &layers, &cancel)) {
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

    /// A walk's answer of the view's geometry generation, held for its key: the geometry, or a
    /// refusal's code (no message: the picture has its own); a stopped one or an older one is
    /// dropped. Of what is shown only the engine's notes change by it, whoever asked for the walk:
    /// `true` where they read it.
    pub(crate) fn apply_geometry(
        &mut self,
        window: WindowId,
        generation: u64,
        result: JobResult,
    ) -> bool {
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        if generation != view.geometry.generation {
            return false;
        }
        match result {
            Ok(value) => {
                if let Ok(painted) = value.downcast::<Painted>() {
                    view.geometry.held = Some(Ok(Arc::from(painted)));
                }
            }
            Err(JobError::Stopped) => return false,
            Err(error) => {
                let error = error.to_error();
                view.geometry.held = Some(Err(error.code));
                // a mode's outlines refused are told, never a white page alone.
                if view.mode != Mode::Preview {
                    view.message = Some(error);
                }
            }
        }
        self.notes_read_walk(window)
    }

    /// What a window's composites lay over them in a mode:
    /// `None` while its geometry of the view's key is neither held nor refused,
    /// so its composites wait; `Some(None)` in Preview; else the outlines' work, a refused walk's
    /// without geometry (the fading alone). The walk's and the crosses' refusals are told in the
    /// window's message.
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
        // A refused walk keeps the fading without geometry, told on every return
        // to a mode, the refusal held from Preview too.
        let (painted, refused) = match view.geometry.held.as_ref()? {
            Ok(painted) => (Some(Arc::clone(painted)), None),
            Err(code) => (None, Some(*code)),
        };
        let boxes = match view.boxes.as_ref()? {
            Ok(boxes) => boxes,
            Err(_) => return Some(None),
        };
        let shown = view.shown_inks().inks;
        let wire = Wire {
            inks: shown.iter().map(|ink| ink.name.clone()).collect(),
            device: boxes.device,
            height: boxes.crop.rect.bottom,
            width: view.area.scale.max(1.0),
            artwork: outlines.artwork,
            images: outlines.images,
            painted,
        };
        let refused = refused.or_else(|| wire.painted.as_ref()?.crosses_refused());
        if let (Some(code), Some(view)) = (refused, self.views.get_mut(&window))
            && view.message.as_ref().is_none_or(|error| error.code != code)
        {
            view.message = Some(crate::Error::new(code));
        }
        Some(Some(Arc::new(wire)))
    }

    /// The caught place across a line at `angle` (on the shown page) through `at` (shown
    /// points), as `gauge::along` measures it; `None` with no catch, no geometry of the view's
    /// key, a refusal, a give-up, the shift not known, or a staggered cut.
    pub fn gauge_edge(&self, window: WindowId, at: [f64; 2], angle: f64) -> Option<f64> {
        let mut left = BUDGET;
        self.edge_within(window, at, angle, &mut left)
    }

    /// [`Session::gauge_edge`] with the strip's work bounded by `budget`, the work left (the
    /// engine's work, shared by the copies), lessened by the strip's queries: a query that reaches
    /// it gives up, and the line goes freely for that move; nothing is held, so the next move asks
    /// again.
    pub(crate) fn edge_within(
        &self,
        window: WindowId,
        at: [f64; 2],
        angle: f64,
        budget: &mut u64,
    ) -> Option<f64> {
        let view = self.views.get(&window)?;
        let strip = Strip {
            foot: at,
            angle,
            pixel: pixel(view),
        };
        let tolerance = TOLERANCE * strip.pixel;
        let asked = (strip_box(&strip), tolerance, Strokes::Outline);
        let lines: Vec<_> = (self.painted_lines(view, asked, budget)?)
            .into_iter()
            .map(|line| line.points)
            .collect();
        let u = caught(&lines, &strip)?;
        Some(along(at, angle) + u)
    }

    /// The place an end of a measure snaps to near `at` (shown points), with `along` on the line
    /// through `at` at that many degrees alone; `None` where nothing is near.
    /// The page's own edge, while the window shows the
    /// page alone, and its declared boxes, while they are shown, need no geometry; the painted
    /// lines join where they are known.
    pub fn snap_place(
        &self,
        window: WindowId,
        at: [f64; 2],
        along: Option<f64>,
    ) -> Option<[f64; 2]> {
        let view = self.views.get(&window)?;
        let stage = view.stage()?;
        let spot = Spot {
            at,
            along,
            pixel: pixel(view),
        };
        let mut lines: Vec<Near> = Vec::new();
        // A stroke's number: one for each object, copy and shift.
        let mut numbers: BTreeMap<(u32, usize, usize), usize> = BTreeMap::new();
        let mut budget = BUDGET;
        for (area, strokes) in [
            (middle_box(&spot), Strokes::Middle),
            (side_box(&spot), Strokes::Outline),
        ] {
            let asked = (area, FINE * spot.pixel, strokes);
            let Some(found) = self.painted_lines(view, asked, &mut budget) else {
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
                lines.push(Near {
                    points: line.points,
                    of,
                    asked: Some(line.asked),
                });
            }
        }
        if let Some(Ok(boxes)) = view.boxes.as_ref() {
            let alone = view.repetition().is_none().then_some(boxes.crop.rect);
            let declared = boxes.declared().filter(|_| view.boxes_shown());
            for rect in alone.into_iter().chain(declared.map(|(_, rect)| rect)) {
                let (l, t, r, b) = (rect.left, rect.top, rect.right, rect.bottom);
                lines.push(Near {
                    points: vec![[l, t], [r, t], [r, b], [l, b], [l, t]],
                    of: Of::Edge,
                    asked: None,
                });
            }
        }
        snapped(&lines, &spot, stage)
    }

    /// The painted lines within `area` (shown points) of the parts that count for the inks shown,
    /// within `tolerance` points, the strokes as asked: each in shown points where its ink's plate
    /// stands and in each copy of a repeat that reaches the area. `budget` is the work left,
    /// lessened by the queries. `None` with no geometry of the view's key, a refused walk, the shift
    /// not known, a staggered cut, or a query that gave up at its budget.
    fn painted_lines(
        &self,
        view: &View,
        (area, tolerance, strokes): ([f64; 4], f64, Strokes),
        budget: &mut u64,
    ) -> Option<Vec<Line>> {
        let geometry = &view.geometry;
        if geometry.key.is_none() || geometry.key != self.geometry_key(view) || shift_unknown(view)
        {
            return None;
        }
        let painted = geometry.held.as_ref()?.as_ref().ok()?;
        let device = view.device()?;
        let back = invert(device)?;
        let shown = view.shown_inks().inks;
        let names: Vec<&str> = shown.iter().map(|ink| ink.name.as_str()).collect();
        let shifts = shifts(view, &names);
        let reach = (shifts.iter()).fold(0.0_f64, |most, [x, y]| most.max(x.abs()).max(y.abs()));
        let [left, top, right, bottom] = area;
        let grown = [left - reach, top - reach, right + reach, bottom + reach];
        let mut lines = Vec::new();
        for (copy, [dx, dy], area) in copies(view, grown)? {
            let user = user_box(back, area);
            let edges = (painted.edges(user, tolerance, strokes, &names, budget)).ok()??;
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
    72.0 * view.area.scale / f64::from(view.ppi())
}

/// The outlines of a window in a mode, for its composite jobs:
/// the page's geometry, the inks shown, the page's device matrix (points at 72 ppi,
/// exact) and shown height, the line's width in device pixels, and the look.
pub(crate) struct Wire {
    painted: Option<Arc<Painted>>,
    inks: Vec<String>,
    device: [f64; 6],
    height: f64,
    width: f64,
    pub artwork: u8,
    images: bool,
}

impl Wire {
    /// Whether the page's geometry is held: a refused walk's outlines are none, its fading stays.
    pub(crate) fn walked(&self) -> bool {
        self.painted.is_some()
    }

    /// The raster's matrix at `ppi`: the device matrix scaled by `ppi / 72`, its `f`
    /// moved by the raster's own whole-pixel rounding (`rows`, its height in whole pixels, less
    /// the page's height at `ppi`), less `origin`, the cell's top left in the raster.
    pub(crate) fn matrix(&self, ppi: u32, rows: u32, origin: [f64; 2]) -> [f64; 6] {
        let scale = f64::from(ppi) / 72.0;
        let [a, b, c, d, e, f] = self.device.map(|value| value * scale);
        let rounding = f64::from(rows) - self.height * scale;
        [a, b, c, d, e - origin[0], f + rounding - origin[1]]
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
        let Some(painted) = self.painted.as_deref() else {
            return Ok(vec![0; size[0] * size[1]]);
        };
        let lines = painted.outlines(area, tolerance, &inks, self.images, cancel)?;
        Ok(wire_mask(&lines, matrix, size, self.width))
    }
}

/// where each of `names` stands in the picture shown, shown points: its plate's offset
/// under Simulate Misregistration at the picture's ppi, a Technical ink not moved (as `origins`
/// has it); none without a shift.
fn shifts(view: &View, names: &[&str]) -> Vec<[f64; 2]> {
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
            [f64::from(dx) * point, f64::from(dy) * point]
        })
        .collect()
}

/// A copy of the lattice, by [`copies`]: its place there, its offset, the area asked of the page.
type PageCopy = (usize, [f64; 2], [f64; 4]);

/// each copy of the lattice (`Repeat::offsets`) whose span (`Repeat::span`, the
/// frame) meets `grown` (shown points), as its place in the lattice, its offset and the area of
/// the home page asked for it: that span met with `grown` and with the stage, both less the
/// offset, so the engine makes the frame's cut.
/// Without the repeat the page is the one copy, uncut. With a staggered cut the die, not the frame,
/// decides which copy a place shows: none, so nothing is caught, as while the shift
/// is not known; the frame's grid would catch an edge the die hides and miss the one it shows.
fn copies(view: &View, grown: [f64; 4]) -> Option<Vec<PageCopy>> {
    let Some(repeat) = view.repetition() else {
        return Some(vec![(0, [0.0, 0.0], grown)]);
    };
    if repeat.cut.is_some() {
        return None;
    }
    let stage = view.stage()?;
    let span = repeat.span();
    let mut out = Vec::new();
    for (copy, [dx, dy]) in repeat.offsets().into_iter().enumerate() {
        let less = |[x0, y0, x1, y1]: [f64; 4]| [x0 - dx, y0 - dy, x1 - dx, y1 - dy];
        let area = meet(meet(span, less(grown)), less(stage));
        if area[0] < area[2] && area[1] < area[3] {
            out.push((copy, [dx, dy], area));
        }
    }
    Some(out)
}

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
