//! The ink meter:
//! the held points or the held area, each place read in its own job at the measurement
//! resolution; the point a held button carries, read from the tiles the window holds; the
//! commands `meter.*`; the marking of the places over a total coverage limit, asked by
//! the quality control tool Total ink coverage with its limit (`ifpdf-view-marks`). The Ink Meter
//! tool, shown to the user as Inkspector, with its overlay and pop-up, is the built-in extension
//! `view.meter`, which reads this state by the interface's
//! queries and changes it by these commands. Nothing is read on a mere move.
//! Values are of the 8-bit plates (`ifpdf-view-qc`), never of the screen's composite. While the
//! picture shown has its inks shifted, a point gives each ink at
//! the place it came from, at the picture's own ppi: what stands on the screen there, the white of
//! a gap too; an area gives the file's values.

use std::sync::Arc;

use ifpdf_host::Cancel;
use ifpdf_view_document::Tilt;
use ifpdf_view_drawing::{
    Cut, DrawError, Drawn, Field, ImageFilter, InkKind, LayerChoice, LineWeight, Look, Region,
    Repeat, TILE_SIDE, Tile, fetch, printed, printed_cells, tile_cells,
};
pub use ifpdf_view_qc::Reading;
use ifpdf_view_qc::{
    Apart, Canceled, Ink, METER_PPI, Marks, Over, PageSums, area_region, held_ppi, pixel_region,
    read,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::originals::Original;
use super::schedule::{census_spots, plates_request, raise_composite};
use super::{Kind, RunContext, Running, Session, WindowId, guarded};
use crate::extension::{PagePoint, PageRect, TreatField};
use crate::info::InfoState;
use crate::jobs::{Job, JobError, JobResult, Jobs};
use crate::registry::{Command, CommandId, Icon, NoOutput, NoSettings, Spec, ToolbarPlace};
use crate::view::{DrawState, Marking, Treatment, View, apply, contains};
use crate::{Error, Registrar};

pub const METER_POINT: CommandId = CommandId::new(ifpdf_view_meter::METER_POINT);
pub const METER_AREA: CommandId = CommandId::new(ifpdf_view_meter::METER_AREA);
pub const METER_CLEAR: CommandId = CommandId::new(ifpdf_view_meter::METER_CLEAR);
/// `meter.live`: the point a held button carries.
pub const METER_LIVE: CommandId = CommandId::new(ifpdf_view_meter::METER_LIVE);
/// `meter.mode`: what a press measures.
pub const METER_MODE: CommandId = CommandId::new(ifpdf_view_meter::METER_MODE);
pub const METER_PPI_SET: CommandId = CommandId::new("meter.ppi");
/// The Ink Meter tool's id, its extension's (`ifpdf-view-meter`).
pub const METER: &str = ifpdf_view_meter::METER;

/// The Ink Meter's icon, and its pointer's picture, its extension's.
pub const METER_ICON: Icon = Icon(ifpdf_view_meter::METER_ICON);
/// The most points held at once, the tool's.
pub const METER_POINTS: usize = ifpdf_view_meter::METER_POINTS;
/// A press and release at most this far apart (logical pixels) are a click: no area; the
/// Magnifier's click and a frame's too. The tool's.
pub(crate) const CLICK: f64 = ifpdf_view_meter::CLICK;
/// The tool's toolbar group is View's Measure.
const _: () = assert!(ifpdf_view_meter::MEASURE_GROUP == ToolbarPlace::MEASURE);

/// What the Ink Meter holds, in the page's default user space: one mark at a time.
#[derive(Clone, Debug, PartialEq)]
pub enum MeterMark {
    /// The points in the order of their numbers, never empty.
    Points(Vec<PagePoint>),
    Area(PageRect),
}

/// What a press of the Ink Meter measures.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum MeterMode {
    #[default]
    Points,
    Area,
}

/// The point a held button carries: `add`, it joins the held ones at the release, else it takes
/// their place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Carried {
    pub point: PagePoint,
    pub add: bool,
}

/// A window's meter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeterState {
    pub mark: Option<MeterMark>,
    /// Of the held points in their order, or of the area; shorter while the last ones are not
    /// read.
    pub readings: Vec<Reading>,
    /// The k of the tile each reading is of; none of one read at several places.
    pub ks: Vec<Option<u8>>,
    /// What the points have in the file (`originals.rs`), in the order of their readings; shorter
    /// while the last ones are not compared.
    pub originals: Vec<Original>,
    pub carried: Option<Carried>,
    pub mode: MeterMode,
    /// Raised wherever a press is cut from outside the tool: another tool, page or file.
    pub epoch: u64,
}

impl MeterState {
    /// The held points; none while an area or nothing is held.
    pub fn points(&self) -> &[PagePoint] {
        match &self.mark {
            Some(MeterMark::Points(points)) => points,
            _ => &[],
        }
    }

    /// Keeps the first `n` readings with what goes with them.
    fn keep(&mut self, n: usize) {
        self.readings.truncate(n);
        self.ks.truncate(n);
        self.originals.truncate(n);
    }

    /// No point can be added.
    fn full(&self) -> bool {
        self.points().len() >= METER_POINTS
    }

    /// A held point or the held area has no reading.
    fn lacks(&self) -> bool {
        let places = match &self.mark {
            None => 0,
            Some(MeterMark::Points(points)) => points.len(),
            Some(MeterMark::Area(_)) => 1,
        };
        self.readings.len() < places
    }
}

/// A point's reading from the tiles on the screen.
#[derive(Clone, Debug, PartialEq)]
pub enum Live {
    /// No such point on the page shown, or no document.
    None,
    /// No full tile of the view's ppi holds the pixel yet.
    Wait,
    Ready(Reading),
}

/// The inks a view's readings count: every ink, listed or not, keyed by name, counted unless its kind is
/// Technical, shown or hidden.
pub(crate) fn meter_inks(view: &View) -> Vec<Ink> {
    (view.inks.every().iter())
        .map(|ink| Ink {
            name: ink.name.clone(),
            counted: view.inks.kind(&ink.name) != InkKind::Technical,
        })
        .collect()
}

/// What marks a view's places over `limit`: the counted inks' names, sorted, the page's sums
/// in use where the measurement resolution marks, and the look of the marks.
pub(crate) fn over_of(view: &View, limit: u32, look: Look, sums: Option<PageSums>) -> Marking {
    let mut counted: Vec<String> = meter_inks(view)
        .into_iter()
        .filter(|ink| ink.counted)
        .map(|ink| ink.name)
        .collect();
    counted.sort();
    Marking {
        marks: Marks::Over(Over {
            counted,
            limit,
            sums,
        }),
        look,
    }
}

/// What a held reading depends on besides its place (a changed layer set raises the generation
/// itself, `Session::relayer`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MeterBasis {
    /// The listed names and whether each counts, sorted.
    inks: Vec<(String, bool)>,
    /// Of points alone: the shift and the ppi of the picture shown ([`shown_shift`]).
    shift: Option<(Apart, u32)>,
    /// Of points alone: the Overhang or the staggered cut of the picture shown ([`shown_lends`]).
    lends: Option<Lends>,
    /// Of points on a page of lines alone: the ppi they are read at ([`lines_shown`]) and the weight of
    /// the lines, by which a place shows a line or the ground.
    ///
    lines: Option<(u32, LineWeight)>,
}

/// What the readings of `mark` depend on now.
fn basis(view: &View, mark: &MeterMark) -> MeterBasis {
    let mut inks: Vec<(String, bool)> = meter_inks(view)
        .into_iter()
        .map(|ink| (ink.name, ink.counted))
        .collect();
    inks.sort();
    let points = matches!(mark, MeterMark::Points(_));
    MeterBasis {
        inks,
        shift: points.then(|| shown_shift(view)).flatten(),
        lends: points.then(|| shown_lends(view)).flatten(),
        lines: points.then(|| lines_shown(view)).flatten(),
    }
}

/// On a page of lines alone the ppi and the weight of lines of the picture shown, for the reason of
/// [`shown_shift`], the view's own while none is shown: a point there is read as it is seen, not at
/// the setting's ppi.
fn lines_shown(view: &View) -> Option<(u32, LineWeight)> {
    let shown = view.shown_key.as_ref().map(|key| (key.ppi, key.weight));
    let own = || (view.ppi(), view.picture_drawn().lines);
    (view.lines).then(|| shown.unwrap_or_else(own))
}

/// The shift of the picture shown and its ppi, while it moves an ink there by a pixel at least:
/// not the view's ppi, for until a zoom's new picture comes the former one is on the screen.
pub(crate) fn shown_shift(view: &View) -> Option<(Apart, u32)> {
    let shift = view.shown_treatment.as_deref()?.shift.as_ref()?;
    let ppi = view.shown_key.as_ref()?.ppi;
    (shift.apart.reach(ppi) > 0).then_some((shift.apart, ppi))
}

/// The step as bits, the staggered cut's id, and the ppi of a picture shown.
pub(crate) type Lends = ([u64; 2], Option<u64>, u32);

/// The step of the picture shown, as bits, the id of its staggered cut, and its ppi, while the
/// copies overlap there or a cut decides: a point is then read as the print has
/// it, through the drawing's [`printed`], and read again when the step or the cut changes.
pub(crate) fn shown_lends(view: &View) -> Option<Lends> {
    let repeat = view.shown_treatment.as_deref()?.repeat.clone()?;
    let ppi = view.shown_key.as_ref()?.ppi;
    let cut = repeat.cut.as_ref().map(|cut| cut.id());
    let lends = cut.is_some() || super::repeat::overlaps(&repeat);
    lends.then(|| (repeat.step.map(f64::to_bits), cut, ppi))
}

/// Whether a treatment's copies overlap (Overhang), or a cut decides.
fn lends(treatment: &Treatment) -> bool {
    let Some(repeat) = treatment.repeat.as_ref() else {
        return false;
    };
    repeat.cut.is_some() || super::repeat::overlaps(repeat)
}

/// Whether the window's tool shifts the inks, or its neighbors lend, and the picture on the screen
/// does not say how: none yet, or of other layers or another smoothing. No point is read until it
/// does.
pub(crate) fn shift_unknown(view: &View) -> bool {
    let treatment = view.treatment.as_deref();
    let shifts = treatment.is_some_and(|treatment| treatment.shift.is_some() || lends(treatment));
    shifts && view.shown_treatment.is_none()
}

/// The pixel of the file each ink over the pixel `x`, `y` of a shifted picture on `field` came from,
/// through the repeat where it repeats, `None` off the sheet; a Technical ink is not shifted.
fn origins(
    (apart, ppi): (Apart, u32),
    (field, [x, y]): (Field, [i64; 2]),
    inks: Vec<Ink>,
) -> Vec<(Ink, Option<Region>)> {
    let on_sheet = |axis: usize, at: i64| {
        let run = field
            .runs(axis, at, at.saturating_add(1))
            .into_iter()
            .next();
        run.map(|run| run.from)
    };
    let from = |ink: &Ink| {
        let [dx, dy] = if ink.counted {
            apart.offset(&ink.name, ppi)
        } else {
            [0, 0]
        };
        Some(Region {
            x: on_sheet(0, x - i64::from(dx))?,
            y: on_sheet(1, y - i64::from(dy))?,
            width: 1,
            height: 1,
        })
    };
    let inks = inks.into_iter();
    inks.map(|ink| {
        let at = from(&ink);
        (ink, at)
    })
    .collect()
}

/// Where each ink of a point at the place `at` of the field stands unshifted: less its offset by
/// `apart`, where that shifts it; a Technical ink is not shifted.
fn printed_places(apart: Option<Apart>, ppi: u32, [x, y]: [i64; 2], inks: &[Ink]) -> Vec<[i64; 2]> {
    let place = |ink: &Ink| {
        let [dx, dy] = match apart {
            Some(apart) if ink.counted => apart.offset(&ink.name, ppi),
            _ => [0, 0],
        };
        [x - i64::from(dx), y - i64::from(dy)]
    };
    inks.iter().map(place).collect()
}

/// The cells of the sheet a point of a picture whose neighbors lend reads ([`printed_cells`]).
fn printed_reads(places: &[[i64; 2]], field: &Field) -> Vec<(u32, u32)> {
    let mut cells: Vec<(u32, u32)> = Vec::new();
    for cell in places
        .iter()
        .flat_map(|at| printed_cells(*at, (1, 1), field))
    {
        if !cells.contains(&cell) {
            cells.push(cell);
        }
    }
    cells
}

/// The reading at `pixel` of a picture whose neighbors lend: each ink as the
/// print has it at its place of `field` ([`printed_places`]), through the drawing's [`printed`],
/// the one function the composite reads Overhang through; empty is judged by the counted inks.
/// `tiles` hold every cell of [`printed_reads`].
fn read_printed(
    (page, ppi): (usize, u32),
    tiles: &[Arc<Tile>],
    pixel: Region,
    (field, cut, places): (&Field, Option<&Cut>, &[[i64; 2]]),
    inks: &[Ink],
) -> Reading {
    let mut reading = Reading {
        page,
        ppi,
        region: pixel,
        pixels: 1,
        sums: std::collections::BTreeMap::new(),
        total_sum: 0,
        total_max: 0,
    };
    let tile = |cell: (u32, u32)| {
        tiles.iter().map(Arc::as_ref).find(|tile| {
            let key = &tile.key;
            key.page == page && key.ppi == ppi && (key.column, key.row) == cell
        })
    };
    for (ink, at) in inks.iter().zip(places) {
        let names = std::slice::from_ref(&ink.name);
        let read = printed(*at, (1, 1), names, (field, cut), &tile);
        let value = u64::from(
            read.first()
                .and_then(|plate| plate.first())
                .copied()
                .unwrap_or(0),
        );
        // An ink with no plate on the page has no value there either.
        if tiles.iter().any(|tile| tile.plate(&ink.name).is_some()) {
            reading.sums.insert(ink.name.clone(), value);
        }
        if ink.counted {
            reading.total_sum += value;
        }
    }
    reading.total_max = u32::try_from(reading.total_sum).unwrap_or(u32::MAX);
    reading
}

/// The reading at `pixel` of a shifted picture: each ink's value at its own origin, 0 off the
/// sheet, and the total of these values. `tiles` hold every origin and `pixel`.
fn read_origins(
    (page, ppi): (usize, u32),
    tiles: &[Arc<Tile>],
    pixel: Region,
    origins: &[(Ink, Option<Region>)],
    cancel: &Cancel,
) -> Result<Reading, Canceled> {
    let mut reading = Reading {
        page,
        ppi,
        region: pixel,
        pixels: 1,
        sums: std::collections::BTreeMap::new(),
        total_sum: 0,
        total_max: 0,
    };
    for (ink, at) in origins {
        let Some(at) = at else {
            // An ink with no plate on the page has no value there either.
            if tiles.iter().any(|tile| tile.plate(&ink.name).is_some()) {
                reading.sums.insert(ink.name.clone(), 0);
            }
            continue;
        };
        let one = read(page, ppi, tiles, *at, std::slice::from_ref(ink), cancel)?;
        reading.sums.extend(one.sums);
        reading.total_sum += one.total_sum;
        reading.total_max += one.total_max;
    }
    Ok(reading)
}

/// The shown rectangle (points from the shown box's top left, y down: left, top, right, bottom)
/// of an area; `None` while the page's boxes are not read.
pub(crate) fn shown_rect(view: &View, r: PageRect) -> Option<[f64; 4]> {
    Some(rect_by(view.device()?, r))
}

/// [`shown_rect`] on the upright page, whatever angle it is shown at: what an area is cut and held by.
pub(crate) fn upright_rect(view: &View, r: PageRect) -> Option<[f64; 4]> {
    Some(rect_by(view.page_device()?, r))
}

/// The bounds of an area by a map of the page's default user space.
fn rect_by(device: [f64; 6], r: PageRect) -> [f64; 4] {
    let corners = [
        [r.left, r.bottom],
        [r.right, r.bottom],
        [r.right, r.top],
        [r.left, r.top],
    ];
    bounds(&corners.map(|corner| apply(device, corner)))
}

/// `rect` cut to `ends`, both left, top, right, bottom: their closed intersection, so a line or a point
/// inside stays one; `None` where they have no point in common. What only rounding keeps apart, within
/// a millionth of a point, meets.
pub(crate) fn cut(rect: [f64; 4], ends: [f64; 4]) -> Option<[f64; 4]> {
    let [left, top] = [rect[0].max(ends[0]), rect[1].max(ends[1])];
    let [right, bottom] = [rect[2].min(ends[2]), rect[3].min(ends[3])];
    let meet = |from: f64, to: f64| from <= to + 1e-6;
    (meet(left, right) && meet(top, bottom)).then(|| [left, top, right.max(left), bottom.max(top)])
}

/// The least rectangle (left, top, right, bottom) around `points`.
pub(crate) fn bounds(points: &[[f64; 2]]) -> [f64; 4] {
    let start = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    points.iter().fold(start, |[l, t, r, b], [x, y]| {
        [l.min(*x), t.min(*y), r.max(*x), b.max(*y)]
    })
}

fn settings_error(id: CommandId, reason: String) -> Error {
    Error::new("command.settings")
        .arg("id", id.as_str())
        .arg("reason", reason)
}

impl Session {
    /// The measurement resolution of a window: its frame's, else the start arrangement's.
    pub(crate) fn meter_ppi(&self, window: WindowId) -> u32 {
        self.frame(window)
            .map_or(self.start.meter_ppi, |frame| frame.arrangement.meter_ppi)
    }

    /// Raises a window's meter generation: every reading is dropped, the job canceled, and what
    /// is held is read again.
    pub(crate) fn raise_meter(&mut self, window: WindowId) {
        if let Some(view) = self.views.get_mut(&window) {
            view.meter_generation += 1;
            view.meter.keep(0);
            view.meter_halted = false;
        }
        self.stop_meter(window);
    }

    /// Stops the jobs of a window's meter.
    pub(super) fn stop_meter(&mut self, window: WindowId) {
        self.stop_jobs(window, Some(Kind::Meter));
        self.stop_jobs(window, Some(Kind::Original));
    }

    /// Stop Drawing and a failed reading, when something held lacks its reading: nothing
    /// more is read until a `meter.point` or a change that raises the generation. The points
    /// that never had a reading under this mark go, the others stay with the view's values; an
    /// area goes. The generation is raised, for a job that ended just before still delivers its
    /// result; the readings there stay.
    pub(crate) fn halt_meter(&mut self, window: WindowId) {
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        if !view.meter.lacks() {
            // A comparison of a point read stops too; its reading stays.
            view.meter_halted |= view.meter.originals.len() < view.meter.readings.len();
            return;
        }
        view.meter_generation += 1;
        view.meter_halted = true;
        let gone = match &mut view.meter.mark {
            Some(MeterMark::Points(points)) => {
                points.truncate(view.meter_read);
                points.is_empty()
            }
            _ => true,
        };
        if gone {
            view.meter.mark = None;
            view.meter_read = 0;
        }
        self.stop_meter(window);
    }

    /// Cuts a press of the meter from outside its tool: a carried point goes, and an area's
    /// press of an older epoch counts as none.
    pub(crate) fn cut_press(&mut self, window: WindowId) {
        self.with_view(window, |view| {
            view.meter.carried = None;
            view.meter.epoch += 1;
        });
    }

    /// The range check of a page a command takes (`view.page.go`, [`Session::check_page`]): a page
    /// out of range is refused (`command.settings`, "page is 1–n"); `false` for a window with no
    /// view or no document, where the command changes nothing.
    pub(crate) fn check_range(
        &self,
        window: WindowId,
        id: CommandId,
        page: usize,
    ) -> Result<bool, Error> {
        let Some(view) = self.views.get(&window) else {
            return Ok(false);
        };
        if view.document.is_none() {
            return Ok(false);
        }
        if page == 0 || page > view.pages {
            return Err(settings_error(id, format!("page is 1–{}", view.pages)));
        }
        Ok(true)
    }

    /// The page check of a command on the shown page (`meter.*`, `tape.set`):
    /// [`Session::check_range`], and a page not shown is refused too.
    pub(crate) fn check_page(
        &self,
        window: WindowId,
        id: CommandId,
        page: usize,
    ) -> Result<bool, Error> {
        if !self.check_range(window, id, page)? {
            return Ok(false);
        }
        let Some(view) = self.views.get(&window) else {
            return Ok(false);
        };
        if page != view.page {
            return Err(settings_error(
                id,
                format!("page is the page shown, {}", view.page),
            ));
        }
        Ok(true)
    }

    /// The checks of a point of the page: [`Session::check_page`], `false` where it is; a point
    /// off the stage ([`View::stage`]) is `meter.outside`, one more than [`METER_POINTS`]
    /// `meter.full`.
    fn check_point(
        &self,
        window: WindowId,
        id: CommandId,
        point: PagePoint,
        add: bool,
    ) -> Result<bool, Error> {
        if !self.check_page(window, id, point.page)? {
            return Ok(false);
        }
        let Some(view) = self.views.get(&window) else {
            return Ok(false);
        };
        // The tape measure's test: within the `f32` rounding of the engine's side of the box.
        let inside = crate::tape::frame(view)
            .is_some_and(|(device, stage)| crate::tape::inside(device, stage, [point.x, point.y]));
        if !inside {
            return Err(Error::new("meter.outside"));
        }
        if add && view.meter.full() {
            return Err(Error::new("meter.full").arg("n", METER_POINTS.to_string()));
        }
        Ok(true)
    }

    /// `meter.point`: ends what is carried, refused or not; holds the point after the held ones
    /// with `add`, their readings kept, in the place of the held one of number `place`,
    /// else alone. Its reading starts at a poll.
    pub(crate) fn hold_point(
        &mut self,
        window: WindowId,
        point: PagePoint,
        add: bool,
        place: Option<usize>,
    ) -> Result<(), Error> {
        self.with_view(window, |view| view.meter.carried = None);
        if let Some(n) = place {
            let held = match self.views.get(&window).map(|view| &view.meter.mark) {
                Some(Some(MeterMark::Points(points))) => points.len(),
                _ => 0,
            };
            if add || !(1..=held).contains(&n) {
                let reason = if add {
                    "`place` with `add`".to_string()
                } else {
                    format!("no held point {n}")
                };
                return Err(settings_error(METER_POINT, reason));
            }
        }
        if !self.check_point(window, METER_POINT, point, add)? {
            return Ok(());
        }
        if let Some(n) = place {
            if let Some(view) = self.views.get_mut(&window)
                && let Some(MeterMark::Points(points)) = &mut view.meter.mark
            {
                // The readings before it stand; those from it on are read again, and a stop
                // keeps the points (`meter_read`).
                if let Some(held) = points.get_mut(n - 1) {
                    *held = point;
                }
                view.meter.keep(n - 1);
                view.meter_generation += 1;
                view.meter_halted = false;
            }
            self.stop_meter(window);
            return Ok(());
        }
        if add
            && let Some(view) = self.views.get_mut(&window)
            && let Some(MeterMark::Points(points)) = &mut view.meter.mark
        {
            points.push(point);
            view.meter_halted = false;
        } else {
            self.hold(window, MeterMark::Points(vec![point]));
        }
        Ok(())
    }

    /// `meter.area`: ends what is carried, refused or not, and holds the area, with a repeat cut to
    /// the copy its middle is in; one that misses the stage is `meter.outside`. Its reading starts
    /// at a poll.
    pub(crate) fn hold_area(&mut self, window: WindowId, rect: PageRect) -> Result<(), Error> {
        self.with_view(window, |view| view.meter.carried = None);
        if !self.check_page(window, METER_AREA, rect.page)? {
            return Ok(());
        }
        let Some(view) = self.views.get(&window) else {
            return Ok(());
        };
        let inside = view.meets_stage(rect);
        let Some(rect) = view.cut_to_copy(rect).filter(|_| inside) else {
            return Err(Error::new("meter.outside"));
        };
        self.hold(window, MeterMark::Area(rect));
        Ok(())
    }

    /// Holds a new mark in place of what is held.
    fn hold(&mut self, window: WindowId, mark: MeterMark) {
        self.raise_meter(window);
        if let Some(view) = self.views.get_mut(&window) {
            view.meter_basis = basis(view, &mark);
            view.meter_read = 0;
            view.meter.mark = Some(mark);
        }
    }

    /// `meter.live`: the point a held button carries, or none. No job reads it
    /// ([`Session::meter_at`]).
    pub(crate) fn carry(
        &mut self,
        window: WindowId,
        carried: Option<Carried>,
    ) -> Result<(), Error> {
        if let Some(Carried { point, add }) = carried
            && !self.check_point(window, METER_LIVE, point, add)?
        {
            return Ok(());
        }
        self.with_view(window, |view| view.meter.carried = carried);
        Ok(())
    }

    /// `meter.clear` and a page change: nothing is held or carried.
    pub(crate) fn clear_mark(&mut self, window: WindowId) {
        self.raise_meter(window);
        self.with_view(window, |view| {
            view.meter.mark = None;
            view.meter.carried = None;
            view.meter_read = 0;
        });
    }

    /// `meter.ppi`: the measurement resolution of every window and of the start arrangement,
    /// clamped to 72–1200, marked for the store; every held reading is read again.
    pub(crate) fn set_meter_ppi(&mut self, ppi: i64) {
        let [_, least, most] = METER_PPI;
        let ppi = ppi.clamp(i64::from(least), i64::from(most)) as u32;
        let mut changed = self.start.meter_ppi != ppi;
        self.start.meter_ppi = ppi;
        for frame in self.frames.values_mut() {
            changed |= frame.arrangement.meter_ppi != ppi;
            frame.arrangement.meter_ppi = ppi;
        }
        if changed {
            self.changed = true;
            for window in self.windows.clone() {
                self.raise_meter(window);
            }
        }
    }

    /// What a window's quality control tool asks of its composites: the marks by Total
    /// ink coverage's counted inks, the limit and its look, by Highlight Break's
    /// shown inks, the minimum dot and its look, or by Highlight Overprints' shown inks and
    /// its look, or the print of Simulate Flexo's numbers, or the shift of Simulate
    /// Misregistration's try, or, with no marks of a tool, those of a comparison;
    /// with any, or with none, the frame that is repeated.
    /// A tool that reads samples takes its filter of images, or waits ([`Session::by_samples`]).
    fn treatment_asked(&self, window: WindowId) -> Option<Treatment> {
        let view = self.views.get(&window)?;
        // The window's check in use by its id, whatever its extension's switch, as the arms by id
        // were.
        let check =
            (view.check).and_then(|id| (self.checks.iter()).find(|check| check.spec().id == id));
        let tool = check.map_or_else(Treatment::default, |check| check.treatment(self, window).0);
        let field = |field| self.field_part(field, window).unwrap_or_default();
        // The marks of a comparison where no tool marks.
        let none = tool.marking.is_none() && tool.areas.is_none();
        let differences = || self.differences_marking(window).filter(|_| none);
        // A page at an angle repeats nothing, whoever owns the field.
        //
        let repeats = view.tilt == Tilt::NONE;
        let treatment = Treatment {
            repeat: field(TreatField::Repeat).repeat.filter(|_| repeats),
            outlines: field(TreatField::Outlines).outlines,
            marking: tool.marking.clone().or_else(differences),
            ..tool
        };
        let treatment = self.by_samples(view, treatment);
        (treatment != Treatment::default()).then_some(treatment)
    }

    /// A treatment that reads samples: the
    /// waiting one, with neither print nor marks, while the census of the view's document is being
    /// read; else without the filter of images where the census says it may change the view's
    /// page with its layers, or it failed; else with it. A view with no document draws nothing:
    /// its tool's treatment stands as asked.
    fn by_samples(&self, view: &View, treatment: Treatment) -> Treatment {
        let Some(id) = view.document.filter(|_| treatment.reads_samples()) else {
            return treatment;
        };
        let filters = match self.info.get(&id) {
            None | Some(InfoState::Reading) => {
                return Treatment {
                    waits: true,
                    print: None,
                    marking: None,
                    ..treatment
                };
            }
            Some(InfoState::Failed(_)) => true,
            Some(InfoState::Ready(info)) => {
                info.filters_images(view.page, view.layers.choice == LayerChoice::Document)
            }
        };
        Treatment {
            images: if filters {
                ImageFilter::Off
            } else {
                ImageFilter::Document
            },
            ..treatment
        }
    }

    /// Whether new numbers of the print, another fading of a comparison, or a new frame of a
    /// side in the hand, wait for a picture on its way:
    /// a mark dragged gives new ones at every move,
    /// and a picture dropped at each would leave the page still until the hand rests.
    pub(crate) fn numbers_wait(&self, window: WindowId) -> bool {
        let view = self.views.get(&window);
        let now = view.and_then(|view| view.treatment.as_deref());
        let held = view.is_some_and(|view| view.sides.is_some());
        now.zip(self.treatment_asked(window))
            .is_some_and(|(now, asked)| {
                now.new_numbers(&asked) || now.new_look(&asked) || (held && now.new_frame(&asked))
            })
            && self.picture_comes(window)
    }

    /// The one place that compares what a window's composites are made with to what its quality
    /// control tool asks ([`Session::treatment_asked`]), and takes the new but for numbers that
    /// wait. The tools' commands call it, and each poll before any composite job: a kind from the
    /// file or the host, or a list grown with a tile, changes the inks asked with no command.
    pub(crate) fn sync_over(&mut self, window: WindowId) {
        if !self.numbers_wait(window) {
            self.treat_and_lead(window);
        }
    }

    /// Takes what the window's tool asks. A change raises the composite generation, as an ink
    /// command does, so no plate is drawn; a new filter of images ([`View::images`]) draws again
    /// and reads the meter again, as a change of layers does; else a new ceiling
    /// ([`View::ceiling`]), as Highlight Break, Highlight Overprints or Simulate Flexo goes on or
    /// off, draws again as the smoothing switch does. A new frame is another stage
    /// ([`View::restage`]).
    pub(crate) fn treat(&mut self, window: WindowId) {
        let treatment = self.treatment_asked(window);
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        if treatment.as_ref() == view.treatment.as_deref() {
            return;
        }
        let (before, images) = (view.ceiling(), view.images());
        // A new frame, step or axes are another stage; the faults' color alone is not.
        let stage = |repeat: Option<Repeat>| repeat.map(|of| (of.frame, of.step, of.repeats));
        let staged =
            stage(view.repetition()) != stage(treatment.as_ref().and_then(|of| of.repeat.clone()));
        if staged {
            view.go_home();
        }
        view.treatment = treatment.map(Arc::new);
        raise_composite(view);
        if staged {
            view.restage();
        }
        if matches!(view.state, DrawState::Stopped) {
            view.state = DrawState::Idle;
        }
        let filtered = view.images() != images;
        // Marks go by no rough tile: the window draws again from exact ones.
        let drawn = view.ceiling() != before || (view.exact_only() && view.rough_pass());
        if staged {
            // The guests hear of the new stage right after it is taken (the Tape Measure's line).
            self.tell_guests(window, |window| ifpdf_view_extension::Request::Frame {
                window,
            });
            self.stop_jobs(window, Some(Kind::Ground));
        }
        if filtered {
            // Not `restart_smoothing`: the ground's tiles would stay, of the former filter.
            self.restart_picture(window, |_| ());
        } else if drawn {
            self.restart_smoothing(window);
        }
        if staged || filtered {
            self.raise_meter(window);
        }
    }

    /// The reading at a point of the page from the window's held tiles, when they are
    /// full ones of the view's page and ppi and hold the pixel, synchronously; computed when
    /// asked, never stored. A point of a repeat reads the pixel the picture draws there.
    pub fn meter_at(&self, window: WindowId, point: PagePoint) -> Live {
        let Some(view) = self.views.get(&window) else {
            return Live::None;
        };
        if point.page != view.page {
            return Live::None;
        }
        if view.document.is_none() {
            return Live::None;
        }
        let Some(at) = view.shown_point(point.x, point.y) else {
            return Live::None;
        };
        if shift_unknown(view) {
            return Live::Wait;
        }
        let (shift, lent) = (shown_shift(view), shown_lends(view));
        let shown_ppi = shift.map(|(_, ppi)| ppi).or(lent.map(|(_, _, ppi)| ppi));
        let ppi = shown_ppi.unwrap_or_else(|| view.ppi());
        // Of the picture shown at that ppi, not of the zoom: their weights of lines may differ.
        let mut drawn = view.picture_drawn();
        if let Some(key) = view.shown_key.as_ref().filter(|key| key.ppi == ppi) {
            drawn.lines = key.weight;
        }
        let Some(held) = view.held.as_ref().filter(|held| {
            !held.quick
                && held.need.page == view.page
                && held.need.ppi == ppi
                && held.need.drawn == drawn
        }) else {
            return Live::Wait;
        };
        let (sheet, repeats) = (held.need.field.sheet, held.need.field.repeats());
        let Some(region) = pixel_region(view.home(at), ppi, sheet) else {
            return Live::None;
        };
        // Every tile under the region must be held: a pass gives its tiles call by call,
        // and `read` leaves a missing tile to its caller.
        let there = |region: Region| {
            // A repeat's need is of its field, not of the sheet: its tiles tell.
            (repeats || contains(held.need.region, region))
                && tile_cells(region, sheet).is_ok_and(|cells| {
                    cells.iter().all(|cell| {
                        let mut tiles = held.tiles.iter();
                        tiles.any(|tile| (tile.key.column, tile.key.row) == *cell)
                    })
                })
        };
        let (inks, cancel) = (meter_inks(view), Cancel::new());
        if lent.is_some() {
            let under = (view.size).and_then(|size| {
                super::repeat::pixel_under((size, view.repetition()), sheet, at, ppi)
            });
            let Some((field, under)) = under else {
                return Live::None;
            };
            let apart = shift.map(|(apart, _)| apart);
            let places = printed_places(apart, ppi, under, &inks);
            let held_cell = |cell: &(u32, u32)| {
                let mut tiles = held.tiles.iter();
                tiles.any(|tile| (tile.key.column, tile.key.row) == *cell)
            };
            if !printed_reads(&places, &field).iter().all(held_cell) {
                return Live::Wait;
            }
            let tiles = &held.tiles;
            let cut = view.repetition().and_then(|repeat| repeat.cut);
            let pair = (&field, cut.as_deref(), places.as_slice());
            return Live::Ready(read_printed((view.page, ppi), tiles, region, pair, &inks));
        }
        let read = match shift {
            Some(shift) => {
                let under = (view.size).and_then(|size| {
                    super::repeat::pixel_under((size, view.repetition()), sheet, at, ppi)
                });
                let Some(under) = under else {
                    return Live::None;
                };
                let origins = origins(shift, under, inks);
                if !origins.iter().filter_map(|(_, at)| *at).all(there) {
                    return Live::Wait;
                }
                read_origins((view.page, ppi), &held.tiles, region, &origins, &cancel)
            }
            None => {
                let drawn = (view.size).and_then(|size| {
                    super::repeat::pixel_drawn((size, view.repetition()), sheet, at, ppi)
                });
                let Some(drawn) = drawn else {
                    return Live::None;
                };
                if !there(drawn) {
                    return Live::Wait;
                }
                read(view.page, ppi, &held.tiles, drawn, &inks, &cancel)
            }
        };
        match read {
            Ok(reading) => Live::Ready(reading),
            Err(_) => Live::Wait,
        }
    }

    /// For each window with a held mark: a changed counted set or ink list, and for points another
    /// shift or ppi of the picture shown, or on a page of lines another weight, drops its readings (a
    /// new generation); points wait while that shift is not known, their readings kept.
    /// With a place not read, no job on it, no stop since and no opening in flight, its job starts.
    /// Whether anything shown changed.
    pub(crate) fn schedule_meter(&mut self, jobs: &Jobs) -> bool {
        let mut changed = false;
        for window in self.windows.clone() {
            let Some(view) = self.views.get(&window) else {
                continue;
            };
            let Some(mark) = &view.meter.mark else {
                continue;
            };
            if matches!(mark, MeterMark::Points(_)) && shift_unknown(view) {
                continue;
            }
            let now = basis(view, mark);
            if now != view.meter_basis {
                self.raise_meter(window);
                if let Some(view) = self.views.get_mut(&window) {
                    view.meter_basis = now;
                }
                changed = true;
            }
            let asks = self.views.get(&window).is_some_and(|view| {
                let reads = |job: &Running| {
                    job.window == window
                        && job.kind == Kind::Meter
                        && job.generation == view.meter_generation
                };
                view.meter.lacks()
                    && !view.meter_halted
                    && !view.asks_nothing()
                    && !self.running.iter().any(reads)
            });
            if asks {
                self.stop_jobs(window, Some(Kind::Original));
                self.start_meter(window, jobs);
            } else {
                self.schedule_original(window, jobs);
            }
        }
        changed
    }

    /// The meter job of one place, the first point without a reading or the area: its
    /// region at `held_ppi` of the setting, its plates by the plates job's own request builder
    /// with `max_k` 1, then `read`. A point of a shifted picture is read at the picture's ppi, each
    /// ink at its own origin, from the tiles the sharp picture is made of, mostly held already; one on
    /// a page of lines alone from them too, while an area there is read by the thinnest lines.
    fn start_meter(&mut self, window: WindowId, jobs: &Jobs) {
        let setting = self.meter_ppi(window);
        let Some(view) = self.views.get(&window) else {
            return;
        };
        let Some(open) = view.document.and_then(|id| self.documents.get(&id)) else {
            return;
        };
        let (rect, point) = match &view.meter.mark {
            Some(MeterMark::Points(points)) => {
                let next = points.get(view.meter.readings.len());
                let shown = next.and_then(|p| view.shown_point(p.x, p.y));
                (shown.map(|[x, y]| [x, y, x, y]), true)
            }
            // On the upright page, whatever angle it is shown at.
            Some(MeterMark::Area(rect)) => {
                let device = view.page_device();
                (device.map(|device| rect_by(device, *rect)), false)
            }
            None => return,
        };
        let (Some(at), Some(size)) = (rect, view.size) else {
            return;
        };
        // A place in a copy is read at its home, but where the picture is shifted: there each ink
        // comes through the repeat from its own place.
        let (rect, stage) = (view.home_rect(at), (size, view.repetition()));
        let page = view.page;
        let inks = meter_inks(view);
        let plates = inks.len().max(1);
        let document = match point {
            true => view.picture_document(&open.document).clone(),
            false => open.document.clone(),
        };
        let kept = open.kept.clone();
        let shown = lines_shown(view).filter(|_| point);
        let drawn = match point {
            true => Drawn {
                lines: shown.map(|(_, lines)| lines).unwrap_or_default(),
                ..view.drawn()
            },
            false => Drawn {
                images: view.images(),
                ..view.measured_as()
            },
        };
        let spots = census_spots(view.document.and_then(|id| self.info.get(&id)), page);
        let render = Arc::clone(&self.render);
        let cache = self.cache.clone();
        let generation = view.meter_generation;
        let shift = shown_shift(view).filter(|_| point);
        let lent = shown_lends(view).filter(|_| point);
        let ceiling = view.ceiling();
        // One reading for one click goes before a tool's search.
        self.stop_searches();
        let handle = jobs.spawn(Job::new(move |stop| {
            let cancel = Cancel::new();
            let flag = cancel.clone();
            stop.on_stop(move || flag.cancel());
            let failed = |error: DrawError| match error {
                DrawError::Canceled => JobError::Stopped,
                error => JobError::Failed(super::draw_error(&error)),
            };
            let raster_at = |ppi: u32| {
                guarded(|| render.raster(&document, page, ppi)).unwrap_or((u32::MAX, u32::MAX))
            };
            let ppi = match (shift, lent) {
                (Some((_, ppi)), _) | (None, Some((_, _, ppi))) => ppi,
                (None, None) => (shown.map(|(ppi, _)| ppi))
                    .unwrap_or_else(|| held_ppi(rect, setting, plates, raster_at)),
            };
            let raster = guarded(|| render.raster(&document, page, ppi)).map_err(failed)?;
            let region = if point {
                pixel_region([rect[0], rect[1]], ppi, raster)
            } else {
                area_region(rect, ppi, raster)
            };
            let region = region.ok_or_else(|| JobError::Failed(Error::new("meter.outside")))?;
            if lent.is_some() {
                let cut = stage.1.as_ref().and_then(|repeat| repeat.cut.clone());
                let (field, under) = super::repeat::pixel_under(stage, raster, [at[0], at[1]], ppi)
                    .ok_or_else(|| JobError::Failed(Error::new("meter.outside")))?;
                let places = printed_places(shift.map(|(apart, _)| apart), ppi, under, &inks);
                let mut tiles: Vec<Arc<Tile>> = Vec::new();
                for (column, row) in printed_reads(&places, &field) {
                    let at = Region {
                        x: column * TILE_SIDE,
                        y: row * TILE_SIDE,
                        width: 1,
                        height: 1,
                    };
                    if tiles.iter().any(|tile| contains(tile.region, at)) {
                        continue;
                    }
                    let ks = (ceiling, ceiling);
                    let mut request =
                        plates_request(page, ppi, at, ks, &kept, drawn.clone(), cancel.clone());
                    request.spots = spots;
                    let found = fetch(&cache, render.as_ref(), &document, &request);
                    tiles.extend(found.map_err(failed)?);
                }
                let pair = (&field, cut.as_deref(), places.as_slice());
                let reading = read_printed((page, ppi), &tiles, region, pair, &inks);
                return Ok(Box::new((reading, None::<u8>)));
            }
            if let Some(shift) = shift {
                let under = super::repeat::pixel_under(stage, raster, [at[0], at[1]], ppi)
                    .ok_or_else(|| JobError::Failed(Error::new("meter.outside")))?;
                let origins = origins(shift, under, inks);
                let mut tiles: Vec<Arc<Tile>> = Vec::new();
                for at in origins.iter().filter_map(|(_, at)| *at).chain([region]) {
                    if tiles.iter().any(|tile| contains(tile.region, at)) {
                        continue;
                    }
                    let ks = (ceiling, ceiling);
                    let mut request =
                        plates_request(page, ppi, at, ks, &kept, drawn.clone(), cancel.clone());
                    request.spots = spots;
                    let found = fetch(&cache, render.as_ref(), &document, &request);
                    tiles.extend(found.map_err(failed)?);
                }
                let reading = read_origins((page, ppi), &tiles, region, &origins, &cancel);
                let reading = reading.map_err(|_| JobError::Stopped)?;
                return Ok(Box::new((reading, None::<u8>)));
            }
            let mut request =
                plates_request(page, ppi, region, (1, 4), &kept, drawn, cancel.clone());
            request.spots = spots;
            let tiles = fetch(&cache, render.as_ref(), &document, &request).map_err(failed)?;
            let reading =
                read(page, ppi, &tiles, region, &inks, &cancel).map_err(|_| JobError::Stopped)?;
            let k = tiles.first().map(|tile| tile.key.k).filter(|_| point);
            Ok(Box::new((reading, k)))
        }));
        let log = self.job_spawned(Some(window), "meter", Vec::new());
        self.running.push(Running {
            window,
            kind: Kind::Meter,
            generation,
            trial: 0,
            handle,
            log,
        });
    }

    /// Applies a meter job's result of the window's current meter generation, the reading of the
    /// first place without one; an older one is dropped. A failed reading shows its error and
    /// does what a stop does ([`Session::halt_meter`]).
    pub(crate) fn apply_meter(
        &mut self,
        window: WindowId,
        generation: u64,
        result: JobResult,
    ) -> bool {
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        if generation != view.meter_generation {
            return false;
        }
        match result {
            Ok(value) => match value.downcast::<(Reading, Option<u8>)>() {
                Ok(read) => {
                    let (reading, k) = *read;
                    view.meter.readings.push(reading);
                    view.meter.ks.push(k);
                    view.meter_read = view.meter_read.max(view.meter.readings.len());
                    true
                }
                Err(_) => false,
            },
            Err(JobError::Stopped) => false,
            Err(error) => {
                view.message = Some(error.to_error());
                self.halt_meter(window);
                true
            }
        }
    }
}

/// The settings of `meter.point`: a point of the page's default user space; `add` holds it after
/// the held ones.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PointSettings {
    /// The page, from 1.
    pub page: usize,
    pub x: f64,
    pub y: f64,
    #[serde(default)]
    pub add: bool,
    /// The number of the held point that goes there, from 1; never with `add`.
    #[serde(default)]
    pub place: Option<usize>,
}

/// A point of a page in settings.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct At {
    /// The page, from 1.
    pub page: usize,
    pub x: f64,
    pub y: f64,
}

/// The settings of `meter.live`: the carried point and whether it joins the held ones; with no
/// point nothing is carried.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveSettings {
    #[serde(default)]
    pub at: Option<At>,
    #[serde(default)]
    pub add: bool,
}

/// The settings of `meter.area`: a rectangle of the page's default user space, any order.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AreaSettings {
    /// The page, from 1.
    pub page: usize,
    pub left: f64,
    pub bottom: f64,
    pub right: f64,
    pub top: f64,
}

/// The settings of `meter.mode`: what a press measures; left out, the other one.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModeSettings {
    #[serde(default)]
    pub mode: Option<MeterMode>,
}

/// The settings of `meter.ppi`: the measurement resolution in ppi, clamped to 72–1200.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MeterPpiSettings {
    pub ppi: i64,
}

/// A meter command: `act` on the session and the window, when there is one; done, the window's
/// message of an earlier one goes.
struct OnMeter<S> {
    spec: Spec,
    act: fn(&mut Session, WindowId, S) -> Result<(), Error>,
}

impl<S> Command for OnMeter<S>
where
    S: Serialize + serde::de::DeserializeOwned + JsonSchema + Default + Send + Sync + 'static,
{
    type Settings = S;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        self.spec.clone()
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: S) -> Result<NoOutput, Error> {
        if let Some(window) = cx.window() {
            (self.act)(cx.session(), window, settings)?;
            cx.session().with_view(window, |view| {
                let of_meter = |error: &mut Error| error.code.starts_with("meter.");
                view.message.take_if(of_meter);
            });
        }
        Ok(NoOutput {})
    }
}

/// Registers the meter's commands; its tool is the extension `view.meter` ([`guest`]).
pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(OnMeter::<PointSettings> {
        spec: Spec::new(METER_POINT),
        act: |s, w, p| {
            let point = PagePoint {
                page: p.page,
                x: p.x,
                y: p.y,
            };
            s.hold_point(w, point, p.add, p.place)
        },
    })?;
    r.command(OnMeter::<LiveSettings> {
        spec: Spec::new(METER_LIVE),
        act: |s, w, live| {
            let carried = live.at.map(|at| Carried {
                point: PagePoint {
                    page: at.page,
                    x: at.x,
                    y: at.y,
                },
                add: live.add,
            });
            s.carry(w, carried)
        },
    })?;
    r.command(OnMeter::<AreaSettings> {
        spec: Spec::new(METER_AREA),
        act: |s, w, a| {
            let rect = PageRect {
                page: a.page,
                left: a.left.min(a.right),
                bottom: a.bottom.min(a.top),
                right: a.left.max(a.right),
                top: a.bottom.max(a.top),
            };
            s.hold_area(w, rect)
        },
    })?;
    r.command(OnMeter::<NoSettings> {
        spec: Spec::new(METER_CLEAR),
        act: |s, w, _| {
            s.clear_mark(w);
            Ok(())
        },
    })?;
    r.command(OnMeter::<ModeSettings> {
        spec: Spec::new(METER_MODE),
        act: |s, w, m| {
            s.with_view(w, |view| {
                view.meter.mode = m.mode.unwrap_or(match view.meter.mode {
                    MeterMode::Points => MeterMode::Area,
                    MeterMode::Area => MeterMode::Points,
                });
            });
            Ok(())
        },
    })?;
    r.command(OnMeter::<MeterPpiSettings> {
        spec: Spec::new(METER_PPI_SET),
        act: |s, _, d| {
            s.set_meter_ppi(d.ppi);
            Ok(())
        },
    })
}

/// The Inkspector's tool, a guest of the interface registered as the built-in extension
/// `view.meter`: the marks, readings and commands it reads
/// and runs are View's, registered above under its id, so its switch off refuses them too.
pub(crate) fn guest() -> Box<dyn ifpdf_view_extension::Guest> {
    Box::new(ifpdf_view_meter::Inkspector::new())
}

/// An area's press: its surface point and its page point, the drag's last page point, the
/// meter's epoch it began under. A frame tool's frame is dragged by it, as the
/// Inkspector drags its area (its extension's own, by the same rule).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AreaPress {
    pub(crate) from: [f64; 2],
    pub(crate) start: PagePoint,
    pub(crate) last: PagePoint,
    pub(crate) epoch: u64,
}

impl AreaPress {
    /// A press at the surface point `from` on the page point `start`, under the meter's epoch.
    pub(crate) fn new(from: [f64; 2], start: PagePoint, meter: &MeterState) -> AreaPress {
        AreaPress {
            from,
            start,
            last: start,
            epoch: meter.epoch,
        }
    }

    /// A move: the corner follows the pointer, kept in the copy of the first one; off the page it
    /// stays.
    pub(crate) fn moved(&mut self, view: &View, page: Option<PagePoint>) {
        let page = page.map(|page| view.in_copy_of(self.start, page));
        self.last = page.unwrap_or(self.last);
    }

    /// The release at the surface point `at`: none within [`CLICK`], else the rectangle of the two
    /// corners as `meter.area` and `barcodes.frame` take it.
    pub(crate) fn released(
        &self,
        view: &View,
        at: [f64; 2],
        page: Option<PagePoint>,
    ) -> Option<serde_json::Value> {
        if (at[0] - self.from[0]).hypot(at[1] - self.from[1]) <= CLICK {
            return None;
        }
        let (start, last) = (self.start, self.last);
        let end = page.map_or(last, |page| view.in_copy_of(start, page));
        Some(json!({
            "page": start.page,
            "left": start.x,
            "bottom": start.y,
            "right": end.x,
            "top": end.y,
        }))
    }
}

impl Session {
    /// Takes what each tool reads while it is in hand, given with the tools.
    pub(crate) fn set_reads(&mut self, reads: Vec<crate::extension::ReadEntry>) {
        self.reads = reads;
    }

    /// Whether the tool in hand in `window` reads `read` now: View
    /// keeps it ready by what the tool declared, never by its id.
    pub(crate) fn reads_in_hand(&self, window: WindowId, read: crate::extension::ToolRead) -> bool {
        let Some(tool) = self.tool(window) else {
            return false;
        };
        (self.reads.iter()).any(|entry| {
            entry.tool == tool
                && entry.read == read
                && (entry.when.as_ref()).is_none_or(|when| when.wants(self, window, read))
        })
    }
}
