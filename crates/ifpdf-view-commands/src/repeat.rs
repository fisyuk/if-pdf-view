//! Simulate Seamless Print: the page among eight copies of
//! itself, cut to a frame, as it prints round a cylinder or edge to edge. It is a switch beside the
//! quality control tools, on together with any of them. `Session::sync_over` takes the frame in
//! effect into the window's treatment, and the window's pictures stand on three frames by three
//! (`ifpdf_view_drawing::Field`); no plate is another for it. Whether it is on is the window's and
//! never stored; the box the frame is taken from and the seam lines are the application's.

use std::sync::Arc;
use std::time::Instant;

use ifpdf_host::Cancel;
use ifpdf_view_drawing::{Cut, CutFace, DrawError, Field, InkKind, Region, Repeat};
use ifpdf_view_qc::{DieCut, DieError, die_cut, pixel_region};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::meter::{MeterMark, shown_rect, upright_rect};
use super::quality::{self, MarkColor, MarkColorSettings, key};
use super::timing::{CallLog, JobLog};
use super::{RunContext, Session, WindowId, stop_ground};
use crate::arrangement::{InkStep, OwnFrame};
use crate::history::Spot;
use crate::jobs::{Job, JobError, JobHandle, JobResult, Jobs};
use crate::keys::{Chord, Key, Mods};
use crate::registry::{Command, CommandId, MenuId, MenuPlace, NoOutput, Spec};
use crate::view::{DocumentId, Keep, View, Zoom, apply, invert};
use crate::{Error, Icon, PagePoint, PageRect, Registrar, Text, units};

/// `repeat.on`: Simulate Seamless Print on or off in the window.
pub const REPEAT_ON: CommandId = CommandId::new("repeat.on");
/// `repeat.by`: the box of the page the frame is taken from.
pub const REPEAT_BY: CommandId = CommandId::new("repeat.by");
/// `repeat.lines`: the seam lines shown or hidden.
pub const REPEAT_LINES: CommandId = CommandId::new("repeat.lines");
/// `repeat.faults`: the layout's faults shown or hidden, apart from the seam lines.
pub const REPEAT_FAULTS: CommandId = CommandId::new("repeat.faults");
/// `repeat.color`: the color of the seam lines.
pub const REPEAT_COLOR: CommandId = CommandId::new("repeat.color");
/// `repeat.own`: the own frame of the window's artwork and page, Custom chosen.
pub const REPEAT_OWN: CommandId = CommandId::new("repeat.own");
/// `repeat.copies`: the axes that repeat.
pub const REPEAT_COPIES: CommandId = CommandId::new("repeat.copies");
/// `repeat.trim`: the plate trim.
pub const REPEAT_TRIM: CommandId = CommandId::new("repeat.trim");
/// `repeat.overhang`: Overhang.
pub const REPEAT_OVERHANG: CommandId = CommandId::new("repeat.overhang");
/// `repeat.stagger`: Staggered cut on or off, by a technical ink.
///
pub const REPEAT_STAGGER: CommandId = CommandId::new("repeat.stagger");
/// `repeat.size`: Custom's width or height about the frame's middle.
pub const REPEAT_SIZE: CommandId = CommandId::new("repeat.size");
/// `repeat.ink`: the frame by an ink, its box or its shape, By ink… chosen.
pub const REPEAT_INK: CommandId = CommandId::new("repeat.ink");
/// `repeat.step`: the step of an ink's shape for the window's artwork and page.
pub const REPEAT_STEP: CommandId = CommandId::new("repeat.step");

/// The plate trim's amounts in micrometers: the least but 0, the default, the most.
pub const PLATE_TRIM: [u32; 3] = [1_000, 2_000, 50_000];
/// Overhang's amounts in micrometers: the least but 0, the default, the most.
///
pub const OVERHANG: [u32; 3] = [1_000, 2_000, 50_000];
/// The own frames kept, one for each artwork and page, the oldest dropped first.
pub const OWN_FRAMES: usize = 20;
/// The steps of an ink's shape kept, one for each artwork and page, as the own frames.
pub const INK_STEPS: usize = 20;

/// Points in a millimeter.
const MM: f64 = 72.0 / 25.4;
/// How far a box may reach past the area shown and still be the frame, cut to it, and the least side
/// of one: the window draws nothing outside it.
const PAST: f64 = 0.1 * MM;
const LEAST: f64 = MM;
/// The least side of an own frame.
const OWN_LEAST: f64 = 5.0 * MM;

/// The box of the page whose edges are the frame's, or `Custom`, the own frame of the artwork,
/// which no file gives and the application keeps apart (`repeat_own`), or `Ink`, the box or
/// the shape of an ink's paths.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum RepeatBox {
    #[default]
    Trim,
    Bleed,
    Crop,
    Media,
    Custom,
    Ink,
}

impl RepeatBox {
    /// The boxes in the order of the list.
    pub const ALL: [RepeatBox; 4] = [
        RepeatBox::Trim,
        RepeatBox::Bleed,
        RepeatBox::Crop,
        RepeatBox::Media,
    ];

    /// The stored and the settings' name.
    pub fn name(self) -> &'static str {
        match self {
            RepeatBox::Trim => "trim",
            RepeatBox::Bleed => "bleed",
            RepeatBox::Crop => "crop",
            RepeatBox::Media => "media",
            RepeatBox::Custom => "custom",
            RepeatBox::Ink => "ink",
        }
    }

    /// The box of a stored name, a file's; any other is the default.
    pub fn of(name: &str) -> RepeatBox {
        let named = |one: &RepeatBox| one.name() == name;
        RepeatBox::ALL.into_iter().find(named).unwrap_or_default()
    }
}

/// Why a box cannot be the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unfit {
    /// The file gives none, or one under 1 mm.
    Absent,
    /// It reaches past the area shown: the rest of it would be blank.
    Outside,
}

impl Unfit {
    /// The argument of the refusal's message.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Unfit::Absent => "absent",
            Unfit::Outside => "outside",
        }
    }
}

/// The axes the copies meet on, as the page is shown before the view is turned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum RepeatCopies {
    /// All around.
    #[default]
    All,
    /// Above and below: the repeat runs down the page.
    Vertical,
    /// Left and right.
    Horizontal,
}

impl RepeatCopies {
    /// The choices in the order of the list.
    pub const ALL: [RepeatCopies; 3] = [
        RepeatCopies::All,
        RepeatCopies::Vertical,
        RepeatCopies::Horizontal,
    ];

    /// The stored and the settings' name.
    pub fn name(self) -> &'static str {
        match self {
            RepeatCopies::All => "all",
            RepeatCopies::Vertical => "vertical",
            RepeatCopies::Horizontal => "horizontal",
        }
    }

    /// The choice of a stored name; any other is the default.
    pub fn of(name: &str) -> RepeatCopies {
        let named = |one: &RepeatCopies| one.name() == name;
        RepeatCopies::ALL
            .into_iter()
            .find(named)
            .unwrap_or_default()
    }

    /// Which axes repeat, columns first.
    pub fn repeats(self) -> [bool; 2] {
        match self {
            RepeatCopies::All => [true, true],
            RepeatCopies::Vertical => [false, true],
            RepeatCopies::Horizontal => [true, false],
        }
    }
}

/// What the repeat's settings make of a window's page.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InEffect {
    /// The box the frame is taken from; `Custom` where it is the artwork's own frame.
    pub by: RepeatBox,
    pub repeat: Repeat,
    /// On each axis, columns first: whether the plate trim cuts it on this page.
    pub trimmed: [bool; 2],
    /// On each axis why the plate trim, on and not 0, cuts nothing here: `repeat-too-large`.
    pub trim_why: [Option<&'static str>; 2],
    /// On each axis why Overhang, on, lends nothing: `repeat-one-way`, `repeat-trimmed`.
    pub overhang_why: [Option<&'static str>; 2],
    /// While Staggered cut is on: the die line's ink, and whether its cut is in effect.
    pub die: Option<(String, DieState)>,
    /// While By ink… is chosen: the ink, and whether its box or its shape is in effect.
    pub ink: Option<(String, InkState)>,
}

/// How many die lines a document keeps read, by page and ink.
pub(crate) const DIES: usize = 8;

/// What reading an ink, a die line's or the frame's, gave.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DieRead {
    /// The box of its paths in the view's points, `None` where it paints none; its cut in the
    /// view's points, `None` with no face or where it was read for the box alone.
    Read {
        bounds: Option<[f64; 4]>,
        cut: Option<Arc<Cut>>,
    },
    /// It cannot be read: why.
    Failed(String),
}

/// An ink read, kept with its document; `shape`: with its shape, so for a cut too.
#[derive(Clone, Debug)]
pub(crate) struct KeptDie {
    pub page: usize,
    pub ink: String,
    pub shape: bool,
    pub read: DieRead,
}

/// What an ink is read for: a document's page (from 1) and ink, and whether for its shape or
/// its box alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DieKey {
    pub document: DocumentId,
    pub page: usize,
    pub ink: String,
    pub shape: bool,
}

/// A die line being read for a window, under the view's die generation.
pub(crate) struct DieJob {
    window: WindowId,
    generation: u64,
    handle: JobHandle,
    log: JobLog,
}

impl DieJob {
    /// Stops it, the first stop noted for its log.
    fn stop(&mut self, now: Instant) {
        self.handle.stop();
        self.log.stop.get_or_insert(now);
    }

    /// How it ended, for the timing log, as the session's other
    /// jobs, and what it measured on its worker.
    fn end<'a>(
        &self,
        result: &'a JobResult,
    ) -> ((&'static str, Option<&'static str>), Option<&'a CallLog>) {
        let done = (result.as_ref().ok()).and_then(|value| value.downcast_ref::<DieDone>());
        let outcome = match result {
            Ok(_) if self.log.stop.is_some() => ("stopped", None),
            Ok(_) if done.is_some_and(|done| matches!(done.read, DieRead::Failed(_))) => {
                ("failed", None)
            }
            Ok(_) => ("finished", None),
            Err(JobError::Stopped) => ("stopped", None),
            Err(error) => ("failed", Some(error.to_error().code)),
        };
        (outcome, done.map(|done| &done.call))
    }
}

/// What a die line job gives: the key it was read for, what it gave and its times.
pub(crate) struct DieDone {
    pub key: DieKey,
    pub read: DieRead,
    pub call: CallLog,
}

/// Where Staggered cut stands on a window's page while it is on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DieState {
    /// The cut is in effect.
    Cut,
    /// The die line is being read: the repeat goes by the frame.
    Reading,
    /// It has no face, or its outlines hold under half the frame's area: `repeat-die-open`.
    Open,
    /// It cannot be read: why.
    Failed(String),
}

/// Where By ink… stands on a window's page.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum InkState {
    /// The ink's box is the frame.
    Frame,
    /// Its shape's cut is in effect, the frame its box.
    Shape,
    /// It is being read: the frame is the box chosen last's, `repeat-ink-reading`.
    Reading,
    /// It paints no frame of 1 mm or more on the page, `repeat-ink-empty`.
    Empty,
    /// Its box reaches outside the area shown, `repeat-ink-outside`.
    Outside,
    /// Its shape is not closed: the repeat goes by its box, `repeat-ink-open`.
    Open,
    /// It cannot be read: why, `repeat-ink-failed`.
    Failed(String),
}

/// The box in the view's points of a box `[x0, y0, x1, y1]` of default user space, through the
/// page's device map: left, top, right and bottom.
fn box_of([x0, y0, x1, y1]: [f64; 4], device: [f64; 6]) -> [f64; 4] {
    let corners = [[x0, y0], [x1, y0], [x0, y1], [x1, y1]].map(|at| apply(device, at));
    let [xs, ys] = [corners.map(|[x, _]| x), corners.map(|[_, y]| y)];
    let low = |all: [f64; 4]| all.into_iter().fold(f64::INFINITY, f64::min);
    let high = |all: [f64; 4]| all.into_iter().fold(f64::NEG_INFINITY, f64::max);
    [low(xs), low(ys), high(xs), high(ys)]
}

/// The inks a frame may be taken from: every ink of the window's document in the inks
/// panel's order, the technical ones first.
pub(crate) fn frame_inks(view: &View) -> Vec<String> {
    let inks = view.inks();
    let (mut technical, rest): (Vec<String>, Vec<String>) = (inks.list().iter())
        .map(|ink| ink.name.clone())
        .partition(|name| inks.kind(name) == InkKind::Technical);
    technical.extend(rest);
    technical
}

/// The cut of a die's faces in the view's points, through the page's device map: `None` with no
/// edge left; an error at the stop of `cancel` alone.
fn cut_of(die: &DieCut, device: [f64; 6], cancel: &Cancel) -> Result<Option<Cut>, DrawError> {
    let faces: Vec<CutFace> = (die.faces.iter())
        .map(|face| CutFace {
            outline: (face.outline.0.iter())
                .map(|point| apply(device, [point.x, point.y]))
                .collect(),
            holes: (face.holes.iter())
                .map(|hole| {
                    (hole.0.iter())
                        .map(|point| apply(device, [point.x, point.y]))
                        .collect()
                })
                .collect(),
        })
        .collect();
    Cut::new(&faces, cancel)
}

/// The window's technical inks, in the inks panel's order.
pub(crate) fn die_inks(view: &View) -> Vec<String> {
    let inks = view.inks();
    (inks.list().iter())
        .filter(|ink| inks.kind(&ink.name) == InkKind::Technical)
        .map(|ink| ink.name.clone())
        .collect()
}

/// Micrometers in a unit's one.
fn microns_in(unit: units::Units) -> f64 {
    match unit {
        units::Units::Millimeters => 1000.0,
        units::Units::Inches => 25_400.0,
        units::Units::Points => 25_400.0 / 72.0,
    }
}

/// Whether a step of a shape whose side is `side` points may be `step`: from half the side to twice
/// it, so the shape reaches past its step cell by a step at most.
fn within(step: f64, side: f64) -> bool {
    step.is_finite() && step >= side / 2.0 - 1e-9 && step <= side * 2.0 + 1e-9
}

/// Points of `microns`.
fn points(microns: u32) -> f64 {
    f64::from(microns) * 72.0 / 25_400.0
}

/// The decimals of an amount in `unit`.
fn amount_decimals(unit: units::Units) -> u8 {
    match unit {
        units::Units::Inches => 2,
        units::Units::Millimeters | units::Units::Points => 1,
    }
}

/// The decimals of a frame's side in `unit`, as `units::size` shows a frame.
fn size_decimals(unit: units::Units) -> u8 {
    match unit {
        units::Units::Inches => 3,
        units::Units::Millimeters | units::Units::Points => 2,
    }
}

/// A side of a frame less `amount` at each end, where at least [`LEAST`] is left: the edges, and
/// whether it was cut or why not.
fn trim_side(low: f64, high: f64, amount: f64) -> (f64, f64, bool, Option<&'static str>) {
    if amount <= 0.0 {
        (low, high, false, None)
    } else if high - low - 2.0 * amount >= LEAST {
        (low + amount, high - amount, true, None)
    } else {
        (low, high, false, Some("repeat-too-large"))
    }
}

/// The pixel under a shown point `at` of a page of `page` points on the raster its pictures stand
/// on at `ppi`, and that raster, the field of `repeat` or the sheet. `None` off the sheet, where
/// nothing repeats.
pub(crate) fn pixel_under(
    (page, repeat): ([f64; 2], Option<Repeat>),
    sheet: (u32, u32),
    at: [f64; 2],
    ppi: u32,
) -> Option<(Field, [i64; 2])> {
    let repeated = repeat.and_then(|repeat| {
        let field = Field::repeat(sheet, page, &repeat, ppi)?;
        Some((repeat, field))
    });
    let Some((repeat, field)) = repeated else {
        let one = pixel_region(at, ppi, sheet)?;
        return Some((Field::page(sheet), [i64::from(one.x), i64::from(one.y)]));
    };
    let per = f64::from(ppi) / 72.0;
    // The rows from where the page's top stands, as the field's.
    let [x, y] = [
        at[0] * per,
        at[1] * per + repeat.down(sheet.1, page[1], per),
    ];
    let [left, top] = field.corner;
    Some((field, [x.floor() as i64 - left, y.floor() as i64 - top]))
}

/// The sheet's pixel a picture without a shift, an overhang or a cut draws at the place
/// [`pixel_under`] gives: at a seam that cuts a pixel, not the pixel of the point's home.
/// `None` off the sheet, where nothing repeats.
pub(crate) fn pixel_drawn(
    page: ([f64; 2], Option<Repeat>),
    sheet: (u32, u32),
    at: [f64; 2],
    ppi: u32,
) -> Option<Region> {
    let (field, [x, y]) = pixel_under(page, sheet, at, ppi)?;
    let on = |axis: usize, at: i64| field.runs(axis, at, at + 1).first().map(|run| run.from);
    Some(Region {
        x: on(0, x)?,
        y: on(1, y)?,
        width: 1,
        height: 1,
    })
}

/// The copies: a point off the own frame, on the page or past its edge, is a point of a copy, the
/// numbers the page would have there, and its home is the same place of the artwork.
impl View {
    /// How far the copy a shown point lies in stands from the own frame, points, by the lattice
    /// ([`Repeat::copy_of`]); `None` where nothing repeats. `bound`: of the copies shown, the
    /// nearest.
    fn copy_at(&self, at: [f64; 2], bound: bool) -> Option<[f64; 2]> {
        let repeat = self.repetition()?;
        let far = |copy: i64, step: f64| {
            let copy = copy as f64;
            (if bound { copy.clamp(-1.0, 1.0) } else { copy }) * step
        };
        let ([x, y], [across, down]) = (repeat.copy_of(at), repeat.step);
        Some([far(x, across), far(y, down)])
    }

    /// The home of a shown point: itself where nothing repeats.
    pub(crate) fn home(&self, at: [f64; 2]) -> [f64; 2] {
        let [x, y] = self.copy_at(at, false).unwrap_or_default();
        [at[0] - x, at[1] - y]
    }

    /// The box the page is shown by, as the refusal of an own frame names it: `media` or `crop`.
    fn area_name(&self) -> &'static str {
        let boxes = self.page_boxes().and_then(|boxes| boxes.as_ref().ok());
        match boxes.and_then(|boxes| boxes.cropped()) {
            Some(_) => "media",
            None => "crop",
        }
    }

    /// Whether `rect` has some of its inside on the stage, of a page at an angle on the page.
    pub(crate) fn meets_stage(&self, rect: PageRect) -> bool {
        (self.upright_stage().zip(upright_rect(self, rect))).is_some_and(
            |([left, top, right, bottom], [l, t, r, b])| {
                [l, t, r, b].into_iter().all(f64::is_finite)
                    && l < right
                    && r > left
                    && t < bottom
                    && b > top
            },
        )
    }

    /// The home of a shown rectangle, by its middle.
    pub(crate) fn home_rect(&self, [left, top, right, bottom]: [f64; 4]) -> [f64; 4] {
        let middle = [f64::midpoint(left, right), f64::midpoint(top, bottom)];
        let [x, y] = self.copy_at(middle, false).unwrap_or_default();
        [left - x, top - y, right - x, bottom - y]
    }

    /// A shown point in the page's default user space.
    fn user(&self, page: usize, at: [f64; 2]) -> Option<PagePoint> {
        let [x, y] = apply(invert(self.device()?)?, at);
        Some(PagePoint { page, x, y })
    }

    fn user_rect(&self, page: usize, [left, top, right, bottom]: [f64; 4]) -> Option<PageRect> {
        let (a, b) = (
            self.user(page, [left, top])?,
            self.user(page, [right, bottom])?,
        );
        Some(PageRect {
            page,
            left: a.x.min(b.x),
            bottom: a.y.min(b.y),
            right: a.x.max(b.x),
            top: a.y.max(b.y),
        })
    }

    /// The edges of the shown copy the point `at` lies in or next to; `None` where nothing repeats.
    fn copy_edges(&self, at: [f64; 2]) -> Option<[f64; 4]> {
        let ([x, y], [left, top, right, bottom]) = (self.copy_at(at, true)?, self.frame()?);
        Some([left + x, top + y, right + x, bottom + y])
    }

    /// `to` kept in the copy `from` lies in: an area stops at the seam as it stops at a page's
    /// edge. Itself where nothing repeats.
    pub(crate) fn in_copy_of(&self, from: PagePoint, to: PagePoint) -> PagePoint {
        let kept = || {
            let from = self.shown_point(from.x, from.y)?;
            let [left, top, right, bottom] = self.copy_edges(from)?;
            let [x, y] = self.shown_point(to.x, to.y)?;
            self.user(to.page, [x.clamp(left, right), y.clamp(top, bottom)])
        };
        kept().unwrap_or(to)
    }

    /// An area cut to the copy its middle is in, itself where nothing repeats; `None` where nothing
    /// of it is left.
    pub(crate) fn cut_to_copy(&self, rect: PageRect) -> Option<PageRect> {
        let Some(shown) = shown_rect(self, rect).filter(|_| self.frame().is_some()) else {
            return Some(rect);
        };
        let [left, top, right, bottom] = shown;
        let edges = self.copy_edges([f64::midpoint(left, right), f64::midpoint(top, bottom)])?;
        let cut = [
            left.max(edges[0]),
            top.max(edges[1]),
            right.min(edges[2]),
            bottom.min(edges[3]),
        ];
        let some = cut[0] <= cut[2] && cut[1] <= cut[3];
        some.then(|| self.user_rect(rect.page, cut)).flatten()
    }

    /// What the meter holds goes to its home, and what is in a hand goes: before the frame is set
    /// or goes. What was held before the repeat is kept for [`View::restage`] as long as nothing
    /// else has been held since.
    pub(crate) fn go_home(&mut self) {
        self.meter.carried = None;
        self.meter.epoch += 1;
        let held = self.meter.mark.as_ref();
        self.marked = if self.frame().is_none() {
            held.map(|mark| [mark.clone(), mark.clone()])
        } else {
            (self.marked.take()).filter(|[_, now]| Some(now) == held)
        };
        let mark = match self.meter.mark.clone() {
            Some(MeterMark::Points(mut points)) => {
                for point in &mut points {
                    let shown = self.shown_point(point.x, point.y);
                    let home = shown.and_then(|at| self.user(point.page, self.home(at)));
                    // As it was typed where it is at home: no rounding there and back.
                    let moves = shown.is_some_and(|at| self.home(at) != at);
                    *point = home.filter(|_| moves).unwrap_or(*point);
                }
                Some(MeterMark::Points(points))
            }
            Some(MeterMark::Area(rect)) => {
                let shown = shown_rect(self, rect);
                let moved = shown.filter(|at| self.home_rect(*at) != *at);
                let home = moved.and_then(|at| self.user_rect(rect.page, self.home_rect(at)));
                Some(MeterMark::Area(home.unwrap_or(rect)))
            }
            None => None,
        };
        self.meter.mark = mark;
        // The frame held goes home too; what it reads is at home already.
        if let Some(rect) = self.held_frame.frame_rect() {
            let shown = shown_rect(self, rect);
            let moved = shown.filter(|at| self.home_rect(*at) != *at);
            if let Some(home) = moved.and_then(|at| self.user_rect(rect.page, self.home_rect(at))) {
                self.held_frame.set_frame_rect(home);
            }
        }
    }

    /// The box `by` of the page as the frame: left, top, right and bottom in points from the page's
    /// top left, y down. `None` where the boxes cannot be read.
    pub(crate) fn frame_of(&self, by: RepeatBox) -> Option<Result<[f64; 4], Unfit>> {
        let boxes = self.boxes.as_ref()?.as_ref().ok()?;
        let one = match by {
            RepeatBox::Trim => boxes.trim,
            RepeatBox::Bleed => boxes.bleed,
            RepeatBox::Crop => boxes.crop,
            RepeatBox::Media => boxes.media,
            RepeatBox::Custom | RepeatBox::Ink => return None,
        };
        if !one.declared {
            return Some(Err(Unfit::Absent));
        }
        let at = one.rect;
        self.fitted([at.left, at.top, at.right, at.bottom])
    }



    pub(crate) fn fitted(
        &self,
        [left, top, right, bottom]: [f64; 4],
    ) -> Option<Result<[f64; 4], Unfit>> {
        let [width, height] = self.size?;
        let shown = self.boxes.as_ref()?.as_ref().ok()?.shown;
        let inside = left >= shown.left - PAST
            && top >= shown.top - PAST
            && right <= shown.right + PAST
            && bottom <= shown.bottom + PAST;
        if !inside {
            return Some(Err(Unfit::Outside));
        }
        let frame = [
            left.max(0.0),
            top.max(0.0),
            right.min(width),
            bottom.min(height),
        ];
        let [left, top, right, bottom] = frame;
        let large = right - left >= LEAST && bottom - top >= LEAST;
        Some(if large { Ok(frame) } else { Err(Unfit::Absent) })
    }

    /// The frame in effect, where `by` is the box chosen: that box, else the trim box, else the crop
    /// box, else the media box, the first that can be used; the page where none can. With the box it
    /// is; `None` before a page is shown.
    pub(crate) fn frame_by(&self, by: RepeatBox) -> Option<(RepeatBox, [f64; 4])> {
        let [width, height] = self.size?;
        let usable = |one| Some((one, self.frame_of(one)?.ok()?));
        [by, RepeatBox::Trim, RepeatBox::Crop, RepeatBox::Media]
            .into_iter()
            .find_map(usable)
            .or(Some((RepeatBox::Media, [0.0, 0.0, width, height])))
    }

    /// Simulate Seamless Print is on in the window.
    pub fn repeats(&self) -> bool {
        self.repeat
    }

    /// The page's frame with its copies, three each way, where the window repeats it
    /// ([`View::stage`]): the frame itself is the middle one.
    pub fn copies(&self) -> Option<[f64; 4]> {
        self.frame().and_then(|_| self.stage())
    }

    /// Takes a new frame, set or gone: what stands on the former stage goes, but the image shown,
    /// which stays in its place until the new one comes; what the meter held before the repeat
    /// comes back as it goes; the page is laid out again about the kept place, but while a side is
    /// in the hand.
    pub(crate) fn restage(&mut self) {
        self.partial = None;
        self.overview = None;
        self.ground.held = None;
        self.ground.composites.clear();
        self.ground.image = None;
        self.ground.bridged = false;
        self.ground.made = None;
        stop_ground(self);
        if let Some(MeterMark::Area(rect)) = self.meter.mark {
            self.meter.mark = self.cut_to_copy(rect).map(MeterMark::Area);
        }
        if let Some([before, _]) = self.marked.take() {
            if self.frame().is_none() {
                self.meter.mark = Some(before);
            } else {
                self.marked = self.meter.mark.clone().map(|now| [before, now]);
            }
        }
        // A side in the hand moves the neighbors, not the page: no new fit till it is let go.
        if self.sides.is_none() {
            self.relayout(Keep::Place);
        }
    }
}

/// The corner an own frame is kept from, in the page's default user space: its origin, but of a page
/// that a reader describes the one its anchor names, which stays on the artwork as the page grows.
fn frame_corner(view: &View) -> [f64; 2] {
    let of = view.anchor().zip(view.size);
    of.map_or([0.0; 2], |([x, y], [_, height])| [x, height - y])
}

impl Session {
    /// The box the frame is taken from where the page has it, one for the application.
    pub fn repeat_by(&self) -> RepeatBox {
        RepeatBox::of(&self.start.repeat_by)
    }

    /// Whether the seam lines are shown, one for the application.
    pub fn seam_lines(&self) -> bool {
        self.start.seam_lines
    }

    /// Whether the layout's faults are shown, one for the application, apart from the seam lines.
    ///
    pub fn layout_faults(&self) -> bool {
        self.start.layout_faults
    }

    /// The color of the seam lines, one for the application.
    pub fn seam_color(&self) -> MarkColor {
        MarkColor::of(&self.start.seam_color)
    }

    /// Their color on the display, sRGB: the bytes of a mark's color.
    pub fn seam_rgb(&self) -> [u8; 3] {
        self.seam_color().rgb()
    }

    /// Custom is chosen: the artwork's own frame, one for the application.
    pub fn repeat_own(&self) -> bool {
        self.start.repeat_own
    }

    /// The axes the copies meet on, one for the application.
    pub fn repeat_copies(&self) -> RepeatCopies {
        RepeatCopies::of(&self.start.repeat_copies)
    }

    /// The plate trim's amounts in micrometers, left and right then top and bottom, while it is
    /// on.
    pub fn plate_trim(&self) -> Option<[u32; 2]> {
        (self.start.plate_trim).then_some(self.start.plate_trim_amounts)
    }

    /// Overhang's amounts in micrometers while it is on.
    pub fn overhang(&self) -> Option<[u32; 2]> {
        (self.start.overhang).then_some(self.start.overhang_amounts)
    }

    /// Staggered cut is on, one for the application.
    pub fn staggered_cut(&self) -> bool {
        self.start.staggered_cut
    }

    /// The die line's ink for the window: the one last picked where its document has it technical,
    /// else its first technical ink; `None` with none.
    pub(crate) fn die_ink(&self, view: &View) -> Option<String> {
        let inks = die_inks(view);
        let stored = inks.iter().find(|ink| **ink == self.start.die_ink);
        stored.or(inks.first()).cloned()
    }

    /// By ink… is chosen, one for the application.
    pub fn repeat_ink(&self) -> bool {
        self.start.repeat_ink
    }

    /// By ink… takes the ink's shape, not its box, one for the application.
    pub fn ink_shape(&self) -> bool {
        self.start.ink_shape
    }

    /// The ink the frame is taken from for the window: the one last picked where its document has
    /// it, else the list's first; `None` with no ink.
    pub(crate) fn frame_ink(&self, view: &View) -> Option<String> {
        let inks = frame_inks(view);
        let stored = inks.iter().find(|ink| **ink == self.start.frame_ink);
        stored.or(inks.first()).cloned()
    }

    /// The reading kept for the window's document, `page` and `ink`. For a `shape` ask, a shape or
    /// a staggered cut, only one read with its shape serves; one read with it serves a box ask
    /// too.
    pub(crate) fn kept_die(
        &self,
        view: &View,
        page: usize,
        ink: &str,
        shape: bool,
    ) -> Option<&DieRead> {
        let open = self.documents.get(&view.document?)?;
        let mut kept = open.dies.iter().rev();
        let serves = |one: &&KeptDie| one.page == page && one.ink == ink && (one.shape || !shape);
        Some(&kept.find(serves)?.read)
    }

    /// The cut kept for the window's document, page and `ink`, read with its shape;
    /// none while it is read or where it gives none.
    pub(crate) fn kept_cut(&self, view: &View, ink: &str) -> Option<Arc<Cut>> {
        match self.kept_die(view, view.page, ink, true)? {
            DieRead::Read { cut, .. } => cut.clone(),
            DieRead::Failed(_) => None,
        }
    }

    /// The step of the shape kept for the window's artwork and page, points across and down.
    fn ink_step(&self, view: &View) -> Option<[f64; 2]> {
        let artwork = self.artwork(view)?;
        let kept = (self.start.ink_steps.iter().rev())
            .find(|one| one.document == artwork && one.page + 1 == view.page)?;
        Some([kept.width, kept.height])
    }

    /// The SHA-256 in hex of the window's file: the artwork an own frame is kept for.
    fn artwork(&self, view: &View) -> Option<String> {
        let open = self.documents.get(&view.document?)?;
        Some(
            open.document
                .file_hash()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
        )
    }

    /// The own frame kept for the window's artwork and page, in the view's points, cut to the page.
    pub(crate) fn own_frame(&self, view: &View) -> Option<[f64; 4]> {
        let artwork = self.artwork(view)?;
        let kept = (self.start.own_frames.iter().rev())
            .find(|one| one.document == artwork && one.page + 1 == view.page)?;
        let [width, height] = view.size?;
        let [x, y] = frame_corner(view);
        let a = view.shown_point(kept.left + x, kept.top + y)?;
        let b = view.shown_point(kept.right + x, kept.bottom + y)?;
        Some([
            a[0].min(b[0]).max(0.0),
            a[1].min(b[1]).max(0.0),
            a[0].max(b[0]).min(width),
            a[1].max(b[1]).min(height),
        ])
    }

    /// What the settings make of the window's page: the frame, Custom's, the ink's or the box's
    /// less the plate trim, the axes, the step: the side less Overhang's amount, at most half the
    /// side, none on an axis that does not repeat or that the trim cuts. While Staggered cut
    /// is on, by a technical ink, no trim, and the die's cut where its outlines hold at least half
    /// the area of the lesser of the frame's side and the step on each axis. By ink…, no
    /// trim; the ink's box as the frame where it gives one, else the box chosen last's; by its
    /// shape, its cut closed by the same rule at the step kept where in its bounds, else the
    /// box's sides, and neither Overhang nor Staggered cut. `None` before a page is shown.
    pub(crate) fn repeat_effect(&self, view: &View) -> Option<InEffect> {
        let (boxed, frame) = view.frame_by(self.repeat_by())?;
        // The sides in the hand first: the moves set the frame in the window's treatment.
        let held = view.sides.as_ref().map(|hold| hold.frame);
        let own = held.or_else(|| self.repeat_own().then(|| self.own_frame(view)).flatten());
        let by_ink = own.is_none() && !self.repeat_own() && self.repeat_ink();
        let shape = by_ink && self.ink_shape();
        // By ink…: the ink's box as the frame where it gives one, and its shape's cut.
        let mut inked: Option<([f64; 4], Option<Arc<Cut>>)> = None;
        let mut ink = (by_ink.then(|| self.frame_ink(view)).flatten()).map(|ink| {
            let state = match self.kept_die(view, view.page, &ink, shape) {
                None => InkState::Reading,
                Some(DieRead::Failed(why)) => InkState::Failed(why.clone()),
                Some(DieRead::Read { bounds, cut }) => {
                    match bounds.and_then(|bounds| view.fitted(bounds)) {
                        Some(Ok(frame)) => {
                            inked = Some((frame, cut.clone()));
                            InkState::Frame
                        }
                        Some(Err(Unfit::Outside)) => InkState::Outside,
                        _ => InkState::Empty,
                    }
                }
            };
            (ink, state)
        });
        let die = (self.staggered_cut() && !shape)
            .then(|| self.die_ink(view))
            .flatten();
        let repeats = self.repeat_copies().repeats();
        let ([left, top, right, bottom], by, trim) = match (own, &inked) {
            (Some(own), _) => (own, RepeatBox::Custom, [0; 2]),
            (None, Some((frame, _))) => (*frame, RepeatBox::Ink, [0; 2]),
            (None, None) => {
                let by = if self.repeat_own() {
                    RepeatBox::Custom
                } else {
                    boxed
                };
                // It trims a file's box: not under the cut, nor By ink….
                let trim = self.plate_trim().filter(|_| die.is_none() && !by_ink);
                (frame, by, trim.unwrap_or_default())
            }
        };
        let [sides, ends] = trim.map(points);
        let (left, right, across, across_why) = trim_side(left, right, sides);
        let (top, bottom, down, down_why) = trim_side(top, bottom, ends);
        let trimmed = [across, down];
        let lend = |amount: u32, repeats: bool, trimmed: bool, side: f64| {
            if !repeats {
                (0.0, Some("repeat-one-way"))
            } else if trimmed {
                (0.0, Some("repeat-trimmed"))
            } else {
                (points(amount).min(side / 2.0), None)
            }
        };
        // Under the shape the step is set apart: Overhang is not applied.
        let ([x, y], overhang_why) = match self.overhang().filter(|_| !shape) {
            Some([sideways, upright]) => {
                let (x, x_why) = lend(sideways, repeats[0], across, right - left);
                let (y, y_why) = lend(upright, repeats[1], down, bottom - top);
                ([x, y], [x_why, y_why])
            }
            None => ([0.0; 2], [None; 2]),
        };
        let sides = [right - left, bottom - top];
        let mut step = [sides[0] - x, sides[1] - y];
        // A step past the side cannot open a shape.
        let least = |step: [f64; 2]| sides[0].min(step[0]) * sides[1].min(step[1]);
        let mut cut = None;
        if let (Some((_, state)), Some((_, shaped))) = (ink.as_mut(), inked.filter(|_| shape)) {
            // The step kept where it is in the shape's bounds on each axis that repeats, else the
            // box's sides.
            let fits = |kept: &[f64; 2]| {
                (repeats.iter().zip(kept).zip(&sides))
                    .all(|((repeats, kept), side)| !repeats || within(*kept, *side))
            };
            if let Some(kept) = self.ink_step(view).filter(fits) {
                for ((step, kept), repeats) in step.iter_mut().zip(kept).zip(repeats) {
                    if repeats {
                        *step = kept;
                    }
                }
            }
            match shaped.filter(|shaped| shaped.area() >= least(step) / 2.0) {
                Some(shaped) => {
                    cut = Some(shaped);
                    *state = InkState::Shape;
                }
                None => {
                    step = sides;
                    *state = InkState::Open;
                }
            }
        }
        let die = die.map(|ink| {
            let state = match self.kept_die(view, view.page, &ink, true) {
                None => DieState::Reading,
                Some(DieRead::Failed(why)) => DieState::Failed(why.clone()),
                Some(DieRead::Read { cut: None, .. }) => DieState::Open,
                Some(DieRead::Read {
                    cut: Some(kept), ..
                }) => {
                    if kept.area() >= least(step) / 2.0 {
                        cut = Some(Arc::clone(kept));
                        DieState::Cut
                    } else {
                        DieState::Open
                    }
                }
            };
            (ink, state)
        });
        Some(InEffect {
            by,
            repeat: Repeat {
                cut,
                frame: [left, top, right, bottom],
                step,
                repeats,
                faults: self.layout_faults().then(|| self.seam_rgb()),
                bottom: self.on_bottom_row(view),
            },
            trimmed,
            trim_why: [across_why, down_why],
            overhang_why,
            die,
            ink,
        })
    }

    /// `repeat.stagger`: Staggered cut on, off or switched, by `ink` where given; refused by an
    /// ink not technical in the window's document (`repeat.die`), or on with none
    /// (`repeat.die-none`), the former state kept.
    fn set_stagger(
        &mut self,
        window: Option<WindowId>,
        on: Option<bool>,
        ink: Option<String>,
    ) -> Result<(), Error> {
        let inks =
            (window.and_then(|window| self.views.get(&window))).map_or_else(Vec::new, die_inks);
        if let Some(ink) = ink.as_ref().filter(|ink| !inks.contains(ink)) {
            return Err(Error::new("repeat.die").arg("ink", ink));
        }
        let on = on.unwrap_or(!self.staggered_cut());
        if on && inks.is_empty() {
            return Err(Error::new("repeat.die-none"));
        }
        self.set_marks(|a| {
            a.staggered_cut = on;
            if let Some(ink) = &ink {
                a.die_ink.clone_from(ink);
            }
        });
        Ok(())
    }

    /// Starts the reading each repeating window waits for, the frame's ink first, then the die
    /// line's, one at a time, and stops one no longer asked there: another page, ink or document,
    /// or the shape asked of a read for the box. Where both wait on one ink, one read
    /// with its shape serves both.
    pub(super) fn schedule_dies(&mut self, jobs: &Jobs) -> bool {
        let now = Instant::now();
        for job in &mut self.die_jobs {
            if !self.views.contains_key(&job.window) {
                job.stop(now);
            }
        }
        let windows: Vec<WindowId> = self.views.keys().copied().collect();
        let mut changed = false;
        for window in windows {
            let Some(view) = self.views.get(&window) else {
                continue;
            };
            let asks = view.repeat && !view.hidden;
            let effect = asks.then(|| self.repeat_effect(view)).flatten();
            let asked = effect.and_then(|effect| {
                let frame = (effect.ink)
                    .filter(|(_, state)| *state == InkState::Reading)
                    .map(|(ink, _)| (ink, self.ink_shape()));
                let die = (effect.die)
                    .filter(|(_, state)| *state == DieState::Reading)
                    .map(|(ink, _)| (ink, true));
                let (ink, shape) = match (frame, die) {
                    (Some((ink, _)), Some((cut, _))) if ink == cut => (ink, true),
                    (Some(one), _) | (None, Some(one)) => one,
                    (None, None) => return None,
                };
                Some(DieKey {
                    document: view.document?,
                    page: view.page,
                    ink,
                    shape,
                })
            });
            let reading = view.die.as_ref().map(|(key, _)| key.clone());
            if reading.is_some() && reading != asked {
                for job in (self.die_jobs.iter_mut()).filter(|job| job.window == window) {
                    job.stop(now);
                }
                if let Some(view) = self.views.get_mut(&window) {
                    view.die = None;
                }
            }
            if let Some(key) = asked.filter(|key| reading.as_ref() != Some(key)) {
                changed |= self.start_die(window, key, jobs);
            }
        }
        changed
    }

    /// Spawns the reading of `key`'s ink for the window: the engine's geometry, the box of its
    /// paths and, for the shape, its faces, then both by the page's device map; stopped
    /// through the engine's cancel flag.
    fn start_die(&mut self, window: WindowId, key: DieKey, jobs: &Jobs) -> bool {
        let Some(device) = self.views.get(&window).and_then(View::device) else {
            return false;
        };
        let Some(open) = self.documents.get(&key.document) else {
            return false;
        };
        if open.document.engine().is_none() {
            // A file that is not a PDF has no die line: no job.
            let read = DieRead::Read {
                bounds: None,
                cut: None,
            };
            let call = CallLog::default();
            return self.keep_die(DieDone { key, read, call });
        }
        let (document, kept) = (open.document.clone(), open.kept.clone());
        let Some(layers) = self.views.get(&window).map(|view| view.drawn().layers) else {
            return false;
        };
        let asked = key.clone();
        let handle = jobs.spawn(Job::new(move |stop| {
            let start = Instant::now();
            let cancel = Cancel::new();
            let flag = cancel.clone();
            stop.on_stop(move || flag.cancel());
            // Any walk of the page tells the die; one started for it is the window's to find.
            let walk = kept.walk_of_any_layers(&document, asked.page, &layers, &cancel);
            let die = walk
                .map_err(|error| DieError::of_walk(error, asked.page))
                .and_then(|painted| die_cut(&painted, &asked.ink, asked.shape, &cancel));
            let read = match die {
                Ok(die) => DieRead::Read {
                    bounds: die.bounds.map(|bounds| box_of(bounds, device)),
                    cut: cut_of(&die, device, &cancel)
                        .map_err(|_| JobError::Stopped)?
                        .map(Arc::new),
                },
                Err(DieError::Canceled) => return Err(JobError::Stopped),
                Err(error) => DieRead::Failed(error.to_string()),
            };
            let call = CallLog {
                start: Some(start),
                end: Some(Instant::now()),
                ..CallLog::default()
            };
            Ok(Box::new(DieDone {
                key: asked,
                read,
                call,
            }))
        }));
        let Some(view) = self.views.get_mut(&window) else {
            handle.stop();
            return false;
        };
        view.die_generation += 1;
        let generation = view.die_generation;
        view.die = Some((key, generation));
        let log = self.job_spawned(Some(window), "die", Vec::new());
        self.die_jobs.push(DieJob {
            window,
            generation,
            handle,
            log,
        });
        true
    }

    /// Applies every die line job that ended, once the log has the end of each, of one no longer
    /// asked too.
    pub(super) fn apply_dies(&mut self) -> bool {
        let mut ended = Vec::new();
        for job in std::mem::take(&mut self.die_jobs) {
            match job.handle.try_result() {
                Some(result) => ended.push((job, result)),
                None => self.die_jobs.push(job),
            }
        }
        let at = Instant::now();
        for (job, result) in &ended {
            let (outcome, call) = job.end(result);
            self.job_ended(Some(job.window), "die", &job.log, outcome, call, at);
        }
        let mut changed = false;
        for (job, result) in ended {
            changed |= self.apply_die(job.window, job.generation, result);
        }
        changed
    }

    /// Keeps an ink read with its document by the page and ink it was read for, the last [`DIES`],
    /// and treats the document's windows again; a read for the box alone does not take the place
    /// of one with its shape. A stopped reading is begun again by the next poll where it is
    /// still asked.
    pub(super) fn apply_die(
        &mut self,
        window: WindowId,
        generation: u64,
        result: JobResult,
    ) -> bool {
        let asked = self.views.get_mut(&window).and_then(|view| {
            let ours = view.die.as_ref().is_some_and(|(_, of)| *of == generation);
            if ours { view.die.take() } else { None }
        });
        let done = match result {
            Ok(value) => match value.downcast::<DieDone>() {
                Ok(done) => *done,
                Err(_) => return false,
            },
            Err(JobError::Stopped) => return false,
            Err(error) => {
                let Some((key, _)) = asked else {
                    return false;
                };
                let why = match &error {
                    JobError::Panicked(message) => message.clone(),
                    other => other.to_error().code.to_string(),
                };
                DieDone {
                    key,
                    read: DieRead::Failed(why),
                    call: CallLog::default(),
                }
            }
        };
        self.keep_die(done)
    }

    /// Keeps what an ink was read as with its document and treats the document's windows again.
    fn keep_die(&mut self, DieDone { key, read, .. }: DieDone) -> bool {
        let Some(open) = self.documents.get_mut(&key.document) else {
            return false;
        };
        let same = |one: &KeptDie| one.page == key.page && one.ink == key.ink;
        if key.shape || !open.dies.iter().any(|one| same(one) && one.shape) {
            open.dies.retain(|one| !same(one));
            open.dies.push(KeptDie {
                page: key.page,
                ink: key.ink.clone(),
                shape: key.shape,
                read,
            });
            let over = open.dies.len().saturating_sub(DIES);
            open.dies.drain(..over);
        }
        // In the windows' order: of two linked ones at Fit the first leads.
        for window in self.windows.clone() {
            if self.shown_document(window) == Some(key.document) {
                self.treat_and_lead(window);
            }
        }
        true
    }

    /// What the window repeats, none while it repeats nothing.
    pub(crate) fn repeat_asked(&self, view: &View) -> Option<Repeat> {
        let on = view.repeat.then(|| self.repeat_effect(view));
        on.flatten().map(|effect| effect.repeat)
    }

    /// `repeat.on`: on, the window fits 1.5 frames and keeps the zoom and the place of before; off,
    /// they come back, or on another page the page fits.
    pub(crate) fn set_repeat(&mut self, window: WindowId, on: Option<bool>) {
        let from = self.spot(window);
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        let on = on.unwrap_or(!view.repeat);
        if view.repeat == on {
            return;
        }
        view.repeat = on;
        let back: Option<Spot> = if on {
            view.before = from;
            None
        } else {
            (view.before.take()).filter(|spot| spot.page == view.page)
        };
        view.zoom = back.map_or(Zoom::Fit, |spot| spot.zoom);
        self.treat(window);
        if let Some(view) = self.views.get_mut(&window)
            && let Some(at) = back.and_then(|spot| view.spot_at(&spot))
        {
            let middle = view.center();
            view.pan(middle[0] - at[0], middle[1] - at[1]);
        }
        self.moved_from(window, from);
    }

    /// `repeat.by`: the box for every window, or Custom. One the window's page cannot be repeated
    /// by is refused with the reason, and the former stays.
    fn set_repeat_by(&mut self, window: Option<WindowId>, by: RepeatBox) -> Result<(), Error> {
        // Custom and By ink… exclude each other; `repeat_by` keeps the box chosen last.
        if by == RepeatBox::Custom || by == RepeatBox::Ink {
            self.set_marks(|a| {
                a.repeat_own = by == RepeatBox::Custom;
                a.repeat_ink = by == RepeatBox::Ink;
            });
            return Ok(());
        }
        let view = window.and_then(|window| self.views.get(&window));
        if let Some(Err(unfit)) = view.and_then(|view| view.frame_of(by)) {
            return Err(Error::new("repeat.frame").arg("reason", unfit.name()));
        }
        self.set_marks(|a| {
            a.repeat_by = by.name().to_string();
            a.repeat_own = false;
            a.repeat_ink = false;
        });
        Ok(())
    }

    /// `repeat.own`: the own frame of the window's artwork and page, Custom chosen; the newest
    /// last, the oldest dropped past [`OWN_FRAMES`]. One under 5 mm a side or past the area shown
    /// by more than 0.1 mm is refused, and the former stays.
    fn set_repeat_own(&mut self, window: Option<WindowId>, rect: PageRect) -> Result<(), Error> {
        let view = window.and_then(|window| self.views.get(&window));
        let unit = view.map(View::units).unwrap_or_default();
        let area = view.map_or("crop", View::area_name);
        let refused = || {
            Error::new("repeat.own")
                .arg("area", area)
                .arg("least", units::length(OWN_LEAST, unit))
                .arg("unit", unit.short())
        };
        let Some(view) = view.filter(|view| view.page == rect.page) else {
            return Err(refused());
        };
        let artwork = self.artwork(view).ok_or_else(refused)?;
        let [width, height] = view.size.ok_or_else(refused)?;
        let corners = view
            .shown_point(rect.left, rect.top)
            .zip(view.shown_point(rect.right, rect.bottom));
        let (a, b) = corners.ok_or_else(refused)?;
        let [left, top, right, bottom] = [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[0].max(b[0]),
            a[1].max(b[1]),
        ];
        let inside =
            left >= -PAST && top >= -PAST && right <= width + PAST && bottom <= height + PAST;
        let [left, top, right, bottom] = [
            left.max(0.0),
            top.max(0.0),
            right.min(width),
            bottom.min(height),
        ];
        let large = right - left >= OWN_LEAST - 1e-9 && bottom - top >= OWN_LEAST - 1e-9;
        if !(inside && large && [left, top, right, bottom].iter().all(|v| v.is_finite())) {
            return Err(refused());
        }
        let [x, y] = frame_corner(view);
        let kept = OwnFrame {
            document: artwork,
            page: rect.page.saturating_sub(1),
            left: rect.left.min(rect.right) - x,
            bottom: rect.bottom.min(rect.top) - y,
            right: rect.left.max(rect.right) - x,
            top: rect.bottom.max(rect.top) - y,
        };
        self.set_marks(|a| {
            let same = |one: &OwnFrame| one.document == kept.document && one.page == kept.page;
            a.own_frames.retain(|one| !same(one));
            a.own_frames.push(kept.clone());
            let over = a.own_frames.len().saturating_sub(OWN_FRAMES);
            a.own_frames.drain(..over);
            a.repeat_own = true;
            a.repeat_ink = false;
        });
        Ok(())
    }

    /// `repeat.size`: Custom's frame with the width or the height given in its units about the
    /// frame's middle, Custom chosen, refused as `repeat.own` is. It sizes the frame Custom
    /// shows: the artwork's own, else the frame in effect.
    fn set_repeat_size(
        &mut self,
        window: Option<WindowId>,
        settings: &SizeSettings,
    ) -> Result<(), Error> {
        let view = window.and_then(|window| self.views.get(&window));
        let unit = view.map(View::units).unwrap_or_default();
        let area = view.map_or("crop", View::area_name);
        let refused = || {
            Error::new("repeat.own")
                .arg("area", area)
                .arg("least", units::length(OWN_LEAST, unit))
                .arg("unit", unit.short())
        };
        // A side not over 0 is refused, not taken as its size the other way.
        let sides = [settings.width, settings.height];
        if sides
            .into_iter()
            .flatten()
            .any(|side| side.is_nan() || side <= 0.0)
        {
            return Err(refused());
        }
        let view = view.ok_or_else(refused)?;
        let frame = (self.own_frame(view))
            .or_else(|| self.repeat_effect(view).map(|effect| effect.repeat.frame));
        let [left, top, right, bottom] = frame.ok_or_else(refused)?;
        let per = microns_in(settings.units) * 72.0 / 25_400.0;
        let about = |low: f64, high: f64, side: Option<f64>| match side {
            Some(side) => {
                let middle = f64::midpoint(low, high);
                [middle - side * per / 2.0, middle + side * per / 2.0]
            }
            None => [low, high],
        };
        let [left, right] = about(left, right, settings.width);
        let [top, bottom] = about(top, bottom, settings.height);
        let rect = view.user_rect(view.page, [left, top, right, bottom]);
        self.set_repeat_own(window, rect.ok_or_else(refused)?)
    }

    /// `repeat.ink`: By ink… chosen, by `ink` and as its box or its shape where given; refused by
    /// an ink the window's document lacks (`repeat.ink`), the former kept.
    fn set_repeat_ink(
        &mut self,
        window: Option<WindowId>,
        settings: &InkSettings,
    ) -> Result<(), Error> {
        let inks =
            (window.and_then(|window| self.views.get(&window))).map_or_else(Vec::new, frame_inks);
        if let Some(ink) = settings.ink.as_ref().filter(|ink| !inks.contains(ink)) {
            return Err(Error::new("repeat.ink").arg("ink", ink));
        }
        self.set_marks(|a| {
            a.repeat_ink = true;
            a.repeat_own = false;
            if let Some(ink) = &settings.ink {
                a.frame_ink.clone_from(ink);
            }
            if let Some(shape) = settings.shape {
                a.ink_shape = shape;
            }
        });
        Ok(())
    }

    /// `repeat.step`: the shape's step for the window's artwork and page in `units`, an axis not
    /// given as in effect, the newest last, the oldest dropped past [`INK_STEPS`]; refused while
    /// the shape is not in effect (`repeat.no-shape`), or out of half the shape's side to twice it
    /// (`repeat.step`), the former kept.
    fn set_repeat_step(
        &mut self,
        window: Option<WindowId>,
        settings: &SizeSettings,
    ) -> Result<(), Error> {
        let view = window.and_then(|window| self.views.get(&window));
        let effect = view.and_then(|view| self.repeat_effect(view));
        let (Some(view), Some(effect)) = (view, effect) else {
            return Err(Error::new("repeat.no-shape").arg("ink", ""));
        };
        let (ink, shaped) = match effect.ink {
            Some((ink, state)) => (Some(ink), state == InkState::Shape),
            None => (None, false),
        };
        let Some(artwork) = self.artwork(view).filter(|_| shaped) else {
            let ink = ink.or_else(|| self.frame_ink(view)).unwrap_or_default();
            return Err(Error::new("repeat.no-shape").arg("ink", ink));
        };
        let unit = settings.units;
        let per = microns_in(unit) * 72.0 / 25_400.0;
        let [left, top, right, bottom] = effect.repeat.frame;
        let sides = [right - left, bottom - top];
        let mut step = effect.repeat.step;
        let typed = [(settings.width, "width"), (settings.height, "height")];
        for (((typed, what), side), step) in typed.into_iter().zip(sides).zip(&mut step) {
            let Some(typed) = typed else {
                continue;
            };
            let points = typed * per;
            if !within(points, side) {
                let scale = 10f64.powi(i32::from(size_decimals(unit)));
                let shown =
                    |points: f64, round: fn(f64) -> f64| round(points / per * scale) / scale;
                return Err(Error::new("repeat.step")
                    .arg("what", what)
                    .arg("least", shown(side / 2.0, f64::ceil))
                    .arg("most", shown(side * 2.0, f64::floor))
                    .arg("unit", unit.short()));
            }
            *step = points;
        }
        let [width, height] = step;
        let kept = InkStep {
            document: artwork,
            page: view.page.saturating_sub(1),
            width,
            height,
        };
        self.set_marks(|a| {
            let same = |one: &InkStep| one.document == kept.document && one.page == kept.page;
            a.ink_steps.retain(|one| !same(one));
            a.ink_steps.push(kept.clone());
            let over = a.ink_steps.len().saturating_sub(INK_STEPS);
            a.ink_steps.drain(..over);
        });
        Ok(())
    }

    /// The micrometers of an amount typed in `unit`, 0 or within `bounds`, at most `most` where
    /// the window's page allows less; else refused, `repeat.amount`, the bounds named as the field
    /// shows them.
    fn amount(
        what: &str,
        typed: f64,
        unit: units::Units,
        bounds: [u32; 3],
        most: u32,
    ) -> Result<u32, Error> {
        let microns = (typed * microns_in(unit)).round();
        let most = most.min(bounds[2]);
        if microns == 0.0 || (f64::from(bounds[0])..=f64::from(most)).contains(&microns) {
            return Ok(microns as u32);
        }
        let scale = 10f64.powi(i32::from(amount_decimals(unit)));
        let shown = |microns: u32, round: fn(f64) -> f64| {
            round(f64::from(microns) / microns_in(unit) * scale) / scale
        };
        Err(Error::new("repeat.amount")
            .arg("what", what)
            .arg("least", shown(bounds[0], f64::ceil))
            .arg("most", shown(most, f64::floor))
            .arg("unit", unit.short()))
    }

    /// `repeat.trim` and `repeat.overhang`: the amounts given, each 0 or within its bounds, the
    /// plate trim's leaving the window's page's frame at least 1 mm; `on` left out switches with
    /// no amount given and leaves the switch with one.
    fn set_repeat_amounts(
        &mut self,
        window: Option<WindowId>,
        trim: bool,
        settings: &AmountSettings,
    ) -> Result<(), Error> {
        let (what, bounds) = if trim {
            ("trim", PLATE_TRIM)
        } else {
            ("overhang", OVERHANG)
        };
        // The most the plate trim may take on the window's page, each axis: its box's frame less
        // 1 mm, halved.
        let view = window.and_then(|window| self.views.get(&window));
        let frame = view
            .and_then(|view| view.frame_by(self.repeat_by()))
            .map(|(_, frame)| frame);
        let most = |low: f64, high: f64| {
            let left = ((high - low - LEAST) / 2.0 * 25_400.0 / 72.0).floor();
            if trim && left.is_finite() {
                left.max(0.0) as u32
            } else {
                u32::MAX
            }
        };
        let [sides_most, ends_most] = frame.map_or([u32::MAX; 2], |[left, top, right, bottom]| {
            [most(left, right), most(top, bottom)]
        });
        let unit = settings.units;
        let mut amounts = if trim {
            self.start.plate_trim_amounts
        } else {
            self.start.overhang_amounts
        };
        if let Some(typed) = settings.horizontal {
            amounts[0] = Self::amount(what, typed, unit, bounds, sides_most)?;
        }
        if let Some(typed) = settings.vertical {
            amounts[1] = Self::amount(what, typed, unit, bounds, ends_most)?;
        }
        let now = if trim {
            self.start.plate_trim
        } else {
            self.start.overhang
        };
        let typed = settings.horizontal.is_some() || settings.vertical.is_some();
        let on = settings.on.unwrap_or(if typed { now } else { !now });
        self.set_marks(|a| {
            if trim {
                a.plate_trim = on;
                a.plate_trim_amounts = amounts;
            } else {
                a.overhang = on;
                a.overhang_amounts = amounts;
            }
        });
        Ok(())
    }

    /// `repeat.lines`, refused with the repeat off: a setting must not change unseen.
    fn set_seam_lines(&mut self, window: WindowId, on: Option<bool>) -> Result<(), Error> {
        if !self.views.get(&window).is_some_and(View::repeats) {
            return Err(Error::new("repeat.off"));
        }
        let on = on.unwrap_or(!self.seam_lines());
        self.set_application(|a| a.seam_lines = on);
        Ok(())
    }

    /// `repeat.faults`, refused with the repeat off, as `repeat.lines` is.
    fn set_layout_faults(&mut self, window: WindowId, on: Option<bool>) -> Result<(), Error> {
        if !self.views.get(&window).is_some_and(View::repeats) {
            return Err(Error::new("repeat.off"));
        }
        let on = on.unwrap_or(!self.layout_faults());
        self.set_application(|a| a.layout_faults = on);
        Ok(())
    }
}

/// How near a side, in logical pixels, a press takes it.
const SIDE_REACH: f64 = 4.0;

/// The own frame's sides in the hand: those taken, of the area's rectangle left, top, right
/// and bottom; that rectangle and the pointer at the press, logical pixels of the area; the frame
/// now, points from the page's top left.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SideHold {
    taken: [bool; 4],
    from: [f64; 4],
    at: [f64; 2],
    pub(crate) frame: [f64; 4],
}

impl View {
    /// The frame in the area: the box its corners show as, logical pixels.
    fn area_rect(&self, [left, top, right, bottom]: [f64; 4]) -> Option<[f64; 4]> {
        let a = self.area_point([left, top])?;
        let b = self.area_point([right, bottom])?;
        Some([
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[0].max(b[0]),
            a[1].max(b[1]),
        ])
    }

    /// The frame under an area's rectangle, points from the page's top left.
    fn page_rect(&self, [left, top, right, bottom]: [f64; 4]) -> Option<[f64; 4]> {
        let a = self.page_point([left, top])?;
        let b = self.page_point([right, bottom])?;
        Some([
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[0].max(b[0]),
            a[1].max(b[1]),
        ])
    }
}

impl Session {
    /// The own frame's sides a press at the area's point `at` takes, left, top, right and bottom
    /// as the window shows them: within [`SIDE_REACH`] of a side along its length, of two at a
    /// corner; only while Custom is chosen and the seam lines are shown, else none.
    pub fn side_at(&self, window: WindowId, [x, y]: [f64; 2]) -> Option<[bool; 4]> {
        let view = self.views.get(&window)?;
        if !(view.repeats() && self.repeat_own() && self.seam_lines()) {
            return None;
        }
        // With the cut in effect the frame's sides are not seen, so not taken.
        let effect = self.repeat_effect(view)?;
        if effect.repeat.cut.is_some() {
            return None;
        }
        let frame = effect.repeat.frame;
        let [left, top, right, bottom] = view.area_rect(frame)?;
        let along =
            |at: f64, low: f64, high: f64| (low - SIDE_REACH..=high + SIDE_REACH).contains(&at);
        let near = |at: f64, side: f64| (at - side).abs() <= SIDE_REACH;
        let across = along(y, top, bottom);
        let down = along(x, left, right);
        let taken = [
            across && near(x, left),
            down && near(y, top),
            across && near(x, right) && !near(x, left),
            down && near(y, bottom) && !near(y, top),
        ];
        taken.contains(&true).then_some(taken)
    }

    /// The pointer over the sides: while they are in the hand, theirs; with no press, those under
    /// the pointer's last place. A left or a right side is dragged left and right, a top or a
    /// bottom one up and down, a corner both ways.
    pub fn side_shape(&self, window: WindowId) -> Option<crate::PointerShape> {
        let view = self.views.get(&window)?;
        let taken = match &view.sides {
            Some(hold) => hold.taken,
            None => self.side_at(window, view.pointer_at()?.0)?,
        };
        let upright = taken[0] || taken[2];
        let level = taken[1] || taken[3];
        Some(match (upright, level) {
            (true, true) => crate::PointerShape::Move,
            (true, false) => crate::PointerShape::EdgeUpright,
            _ => crate::PointerShape::EdgeLevel,
        })
    }

    /// A primary press at `at`: the sides there go into the hand, the frame in effect as it was.
    /// Whether any did.
    pub fn side_press(&mut self, window: WindowId, at: [f64; 2]) -> bool {
        let Some(taken) = self.side_at(window, at) else {
            return false;
        };
        let Some(view) = self.views.get(&window) else {
            return false;
        };
        let Some(frame) = self.repeat_effect(view).map(|effect| effect.repeat.frame) else {
            return false;
        };
        let Some(from) = view.area_rect(frame) else {
            return false;
        };
        if let Some(view) = self.views.get_mut(&window) {
            view.sides = Some(SideHold {
                taken,
                from,
                at,
                frame,
            });
        }
        true
    }

    /// The pointer moved to `at` with the sides in the hand: they move by as much, held within
    /// the area shown and 5 mm from the sides across; the treatment takes the frame as the other
    /// numbers of a print, when no picture is on its way.
    pub fn side_move(&mut self, window: WindowId, [x, y]: [f64; 2]) {
        let Some(view) = self.views.get(&window) else {
            return;
        };
        let Some(hold) = view.sides.as_ref() else {
            return;
        };
        let bounds = (view.boxes.as_ref())
            .and_then(|boxes| boxes.as_ref().ok())
            .map(|boxes| boxes.shown)
            .zip(view.size)
            .map(|(shown, [width, height])| {
                [
                    shown.left.max(0.0),
                    shown.top.max(0.0),
                    shown.right.min(width),
                    shown.bottom.min(height),
                ]
            });
        let Some(bounds) = bounds.and_then(|bounds| view.area_rect(bounds)) else {
            return;
        };
        let least = OWN_LEAST * view.scale();
        let [dx, dy] = [x - hold.at[0], y - hold.at[1]];
        let [mut left, mut top, mut right, mut bottom] = hold.from;
        let taken = hold.taken;
        if taken[0] {
            left = (left + dx).clamp(bounds[0], (right - least).max(bounds[0]));
        }
        if taken[2] {
            right = (right + dx).clamp((left + least).min(bounds[2]), bounds[2]);
        }
        if taken[1] {
            top = (top + dy).clamp(bounds[1], (bottom - least).max(bounds[1]));
        }
        if taken[3] {
            bottom = (bottom + dy).clamp((top + least).min(bounds[3]), bounds[3]);
        }
        let Some(frame) = view.page_rect([left, top, right, bottom]) else {
            return;
        };
        if let Some(hold) = self
            .views
            .get_mut(&window)
            .and_then(|view| view.sides.as_mut())
        {
            hold.frame = frame;
        }
        self.sync_over(window);
    }

    /// The press ended with the sides in the hand: `repeat.own` of the frame they leave, to be
    /// run once; none where they did not move.
    pub fn side_release(&mut self, window: WindowId) -> Option<crate::Invocation> {
        let view = self.views.get_mut(&window)?;
        let hold = view.sides.take()?;
        let moved = view
            .page_rect(hold.from)
            .is_some_and(|from| from != hold.frame);
        let rect = view.user_rect(view.page, hold.frame).filter(|_| moved);
        self.sync_over(window);
        let rect = rect?;
        let rect = json!({
            "page": rect.page,
            "left": rect.left,
            "bottom": rect.bottom,
            "right": rect.right,
            "top": rect.top,
        });
        Some(crate::Invocation {
            id: REPEAT_OWN.as_str().to_string(),
            settings: json!({ "rect": rect }),
        })
    }

    /// Escape with the sides in the hand: the frame as at the press, nothing run. Whether they
    /// were.
    pub fn side_escape(&mut self, window: WindowId) -> bool {
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        let held = view.sides.take().is_some();
        if held {
            self.sync_over(window);
        }
        held
    }

    /// The side in the hand as the window draws it at once, under the pointer: the frame, points
    /// from the page's top left, and the sides taken, as in [`Session::side_at`].
    pub fn side_held(&self, window: WindowId) -> Option<([f64; 4], [bool; 4])> {
        let hold = self.views.get(&window)?.sides.as_ref()?;
        Some((hold.frame, hold.taken))
    }

    /// The sides a press at the pointer's last place would take, with none in the hand, lit
    /// in the window: the frame, points from the page's top left, and those sides, left, top, right
    /// and bottom as the window shows them.
    pub fn side_lit(&self, window: WindowId) -> Option<([f64; 4], [bool; 4])> {
        let view = self.views.get(&window)?;
        if view.sides.is_some() {
            return None;
        }
        let taken = self.side_at(window, view.pointer_at()?.0)?;
        let frame = self.repeat_effect(view)?.repeat.frame;
        Some((frame, taken))
    }
}

impl Session {
    /// The color of the seam lines the window shows over its picture and in the navigator; `None`
    /// while it repeats nothing or they are hidden. They stand at [`Session::seam_places`].
    pub fn seams(&self, window: WindowId) -> Option<[u8; 3]> {
        self.views.get(&window)?.copies()?;
        self.seam_lines().then(|| self.seam_rgb())
    }

    /// Where the window's seam lines stand, upright then level, in the view's points: the own
    /// frame's edges and, where the copies overlap, its neighbors' edges within it
    /// ([`Repeat::seams`]); `None` while it shows none.
    pub fn seam_places(&self, window: WindowId) -> Option<[Vec<f64>; 2]> {
        self.seams(window)?;
        Some(self.views.get(&window)?.repetition()?.seams())
    }

    /// The staggered cut whose outline the seam lines follow while it is in effect and they are
    /// shown: its outline edges in the own copy, not its holes nor the frame's edges.
    pub fn seam_cut(&self, window: WindowId) -> Option<Arc<Cut>> {
        self.seams(window)?;
        self.views.get(&window)?.repetition()?.cut
    }

    /// The status line's part of the switches beside any quality control tool:
    /// its guest's, while its extension is on;
    /// none while the window repeats nothing.
    pub fn repeat_status(&self, window: WindowId) -> Option<Text> {
        self.switches()
            .find_map(|switch| switch.status(self, window))
    }

    /// Whether the picture the window shows carries `repeat`, the repeat it shows, and covers what
    /// the window shows: the status line tells the picture shown.
    pub(crate) fn repeat_drawn(&self, view: &View, repeat: &Repeat) -> bool {
        let shown = view
            .shown_treatment
            .as_deref()
            .and_then(|of| of.repeat.as_ref());
        shown == Some(repeat) && self.shows_visible(view)
    }
}

/// Whether the copies overlap on an axis that repeats: the step shorter than the frame's side.
pub(crate) fn overlaps(repeat: &Repeat) -> bool {
    let ([left, top, right, bottom], [x, y]) = (repeat.frame, repeat.step);
    let [across, down] = repeat.repeats;
    (across && x < right - left) || (down && y < bottom - top)
}

/// The settings of `repeat.on` and `repeat.lines`: left out, switched.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OnSettings {
    #[serde(default)]
    pub on: Option<bool>,
}

struct On;

impl Command for On {
    type Settings = OnSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        // The palette has the same icon.
        Spec::new(REPEAT_ON)
            .menu(MenuPlace::new(MenuId::Tools, 2, 0))
            .for_toolbar(Icon(ifpdf_view_seamless::REPEAT_ICON))
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: OnSettings) -> Result<NoOutput, Error> {
        if let Some(window) = cx.window() {
            let session = cx.session();
            // The frame it repeats is an upright one.
            let askew = |view: &View| view.askew().is_some() && !view.repeats();
            if settings.on != Some(false) && session.view(window).is_some_and(askew) {
                return Err(Error::new("view.turn.repeat"));
            }
            session.set_repeat(window, settings.on);
        }
        quality::done(cx, "repeat.");
        Ok(NoOutput {})
    }

    fn checked(&self, session: &Session, window: WindowId) -> Option<bool> {
        session.view(window).map(View::repeats)
    }
}

/// The settings of `repeat.by`: the box of the page.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BySettings {
    pub frame: RepeatBox,
}

struct By;

impl Command for By {
    type Settings = BySettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(REPEAT_BY)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: BySettings) -> Result<NoOutput, Error> {
        let window = cx.window();
        cx.session().set_repeat_by(window, settings.frame)?;
        quality::done(cx, "repeat.");
        Ok(NoOutput {})
    }
}

struct Lines;

impl Command for Lines {
    type Settings = OnSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(REPEAT_LINES)
            .menu(MenuPlace::new(MenuId::Tools, 2, 1))
            .chord(Chord::new(Mods::PRIMARY, Key::G))
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: OnSettings) -> Result<NoOutput, Error> {
        if let Some(window) = cx.window() {
            cx.session().set_seam_lines(window, settings.on)?;
        }
        quality::done(cx, "repeat.");
        Ok(NoOutput {})
    }

    fn checked(&self, session: &Session, window: WindowId) -> Option<bool> {
        let on = session.view(window)?.repeats();
        Some(on && session.seam_lines())
    }
}

struct Faults;

impl Command for Faults {
    type Settings = OnSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(REPEAT_FAULTS)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: OnSettings) -> Result<NoOutput, Error> {
        if let Some(window) = cx.window() {
            cx.session().set_layout_faults(window, settings.on)?;
        }
        quality::done(cx, "repeat.");
        Ok(NoOutput {})
    }

    fn checked(&self, session: &Session, window: WindowId) -> Option<bool> {
        let on = session.view(window)?.repeats();
        Some(on && session.layout_faults())
    }
}

struct LineColor;

impl Command for LineColor {
    type Settings = MarkColorSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(REPEAT_COLOR)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: MarkColorSettings) -> Result<NoOutput, Error> {
        let name = settings.color.name();
        cx.session()
            .set_application(|a| a.seam_color = name.clone());
        quality::done(cx, "repeat.");
        Ok(NoOutput {})
    }
}

/// The settings of `repeat.own`: the frame, a rectangle of the page's default user space as
/// `meter.area` takes one (`PageRect` has no settings' form).
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OwnSettings {
    pub rect: OwnRect,
}

/// A rectangle of a page's default user space, any order.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OwnRect {
    /// The page, from 1.
    pub page: usize,
    pub left: f64,
    pub bottom: f64,
    pub right: f64,
    pub top: f64,
}

struct Own;

impl Command for Own {
    type Settings = OwnSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(REPEAT_OWN)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: OwnSettings) -> Result<NoOutput, Error> {
        let (window, rect) = (cx.window(), settings.rect);
        let rect = PageRect {
            page: rect.page,
            left: rect.left,
            bottom: rect.bottom,
            right: rect.right,
            top: rect.top,
        };
        cx.session().set_repeat_own(window, rect)?;
        quality::done(cx, "repeat.");
        Ok(NoOutput {})
    }
}

/// The settings of `repeat.copies`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CopiesSettings {
    pub copies: RepeatCopies,
}

struct Copies;

impl Command for Copies {
    type Settings = CopiesSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(REPEAT_COPIES)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: CopiesSettings) -> Result<NoOutput, Error> {
        let name = settings.copies.name();
        cx.session()
            .set_marks(|a| a.repeat_copies = name.to_string());
        quality::done(cx, "repeat.");
        Ok(NoOutput {})
    }
}

/// The settings of `repeat.trim` and `repeat.overhang`: `on` left out switches with no amount
/// given and leaves the switch with one; the amounts left and right (`horizontal`) and top and
/// bottom (`vertical`) in `units`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AmountSettings {
    #[serde(default)]
    pub on: Option<bool>,
    #[serde(default)]
    pub horizontal: Option<f64>,
    #[serde(default)]
    pub vertical: Option<f64>,
    #[serde(default)]
    pub units: units::Units,
}

/// `repeat.trim` (`true`) or `repeat.overhang`.
struct Amounts(bool);

impl Command for Amounts {
    type Settings = AmountSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(if self.0 { REPEAT_TRIM } else { REPEAT_OVERHANG })
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: AmountSettings) -> Result<NoOutput, Error> {
        let window = cx.window();
        cx.session().set_repeat_amounts(window, self.0, &settings)?;
        quality::done(cx, "repeat.");
        Ok(NoOutput {})
    }
}

/// The settings of `repeat.stagger`: `on` left out, switched; `ink`, a technical ink of the
/// window's document, left out, the one stored or the first.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StaggerSettings {
    #[serde(default)]
    pub on: Option<bool>,
    #[serde(default)]
    pub ink: Option<String>,
}

struct Stagger;

/// The settings of `repeat.size`: Custom's width, its height, or both, in `units`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SizeSettings {
    #[serde(default)]
    pub width: Option<f64>,
    #[serde(default)]
    pub height: Option<f64>,
    #[serde(default)]
    pub units: units::Units,
}

struct Size;

impl Command for Size {
    type Settings = SizeSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(REPEAT_SIZE)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: SizeSettings) -> Result<NoOutput, Error> {
        let window = cx.window();
        cx.session().set_repeat_size(window, &settings)?;
        quality::done(cx, "repeat.");
        Ok(NoOutput {})
    }
}

impl Command for Stagger {
    type Settings = StaggerSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(REPEAT_STAGGER)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: StaggerSettings) -> Result<NoOutput, Error> {
        let window = cx.window();
        (cx.session()).set_stagger(window, settings.on, settings.ink)?;
        quality::done(cx, "repeat.");
        Ok(NoOutput {})
    }
}

/// The settings of `repeat.ink`: `ink`, an ink of the window's document, left out the one stored
/// or the list's first; `shape`, the frame as the ink's shape, left out as it is.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InkSettings {
    #[serde(default)]
    pub ink: Option<String>,
    #[serde(default)]
    pub shape: Option<bool>,
}

struct Ink;

impl Command for Ink {
    type Settings = InkSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(REPEAT_INK)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: InkSettings) -> Result<NoOutput, Error> {
        let window = cx.window();
        cx.session().set_repeat_ink(window, &settings)?;
        quality::done(cx, "repeat.");
        Ok(NoOutput {})
    }
}

/// `repeat.step`: the settings of `repeat.size`, the shape's step width and height.
struct Step;

impl Command for Step {
    type Settings = SizeSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(REPEAT_STEP)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: SizeSettings) -> Result<NoOutput, Error> {
        let window = cx.window();
        cx.session().set_repeat_step(window, &settings)?;
        quality::done(cx, "repeat.");
        Ok(NoOutput {})
    }
}

/// Registers the commands of the repeat.
/// The switch's owner of the composite's field `Repeat`: the frame repeated while the
/// window's Simulate Seamless Print is on.
pub(crate) struct RepeatField;

impl crate::extension::FieldOwner for RepeatField {
    fn treatment(&self, session: &Session, window: WindowId) -> crate::view::Treatment {
        crate::view::Treatment {
            repeat: (session.view(window)).and_then(|view| session.repeat_asked(view)),
            ..crate::view::Treatment::default()
        }
    }
}

/// The picker of the seam lines' color, the application's, always there.
pub(crate) fn repeat_pick(
    session: &Session,
    command: &crate::Invocation,
) -> Option<crate::MarkPick> {
    Some(crate::MarkPick::new(
        key("repeat-picker"),
        session.seam_color(),
        command,
    ))
}

pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.pick(REPEAT_COLOR.as_str(), std::sync::Arc::new(repeat_pick))?;
    r.treats(
        crate::extension::TreatField::Repeat,
        std::sync::Arc::new(RepeatField),
    )?;
    r.command(On)?;
    r.command(By)?;
    r.command(Lines)?;
    r.command(Faults)?;
    r.command(LineColor)?;
    r.command(Own)?;
    r.command(Copies)?;
    r.command(Amounts(true))?;
    r.command(Amounts(false))?;
    r.command(Stagger)?;
    r.command(Size)?;
    r.command(Ink)?;
    r.command(Step)
}
