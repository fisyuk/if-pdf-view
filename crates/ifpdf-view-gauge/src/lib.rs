//! The Size Gauge: a band held between two parallel lines
//! over the whole view, its height or width read in the shown page's points (after `/Rotate` and
//! `/UserUnit`, never of the view), the commands `gauge.*`, the list of sizes the user kept, and
//! the tool that puts and moves the band.

#![forbid(unsafe_code)]

use std::sync::Arc;

use ifpdf_view_extension::{
    EntryRow, EntryTab, EntryTabs, Failure, GivenSize, Invocation, PagePoint, SizeTab, SizeTable,
    SizeValue, Text, Unit, apply, length,
};
use ifpdf_view_guests::units::in_unit;
use ifpdf_view_tape::{angle_text, end_point};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::json;

use crate::given::message;
use crate::tool::Sight;

mod given;
mod guest;
#[cfg(feature = "testing")]
pub mod testing;
mod tool;

pub use guest::{Gauge, StateOutput, stored};
pub use tool::{ANGLE_ICON, GAUGE_ICON, WIDTH_ICON};

/// The tool's id.
pub const GAUGE: &str = "view.gauge";
pub const GAUGE_SET: &str = "gauge.set";
pub const GAUGE_CLEAR: &str = "gauge.clear";
pub const GAUGE_SHOW: &str = "gauge.show";
pub const GAUGE_KEEP: &str = "gauge.keep";
pub const GAUGE_NAME: &str = "gauge.name";
pub const GAUGE_DROP: &str = "gauge.drop";
pub const GAUGE_COLOR: &str = "gauge.color";
pub const GAUGE_FADING: &str = "gauge.fading";
/// Whether a line catches the artwork's edge.
pub const GAUGE_SNAP: &str = "gauge.snap";
/// Whether a band's label ends with the type size it stands for.
pub const GAUGE_ESTIMATE: &str = "gauge.estimate";
/// The gauge's options back to their defaults.
pub const GAUGE_RESET: &str = "gauge.reset";
pub const GAUGE_NOTE: &str = "gauge.note";
/// The window's gauge as the guest holds it, for the tests of View's side alone (the feature
/// `testing`): answered, never declared, so no registry, menu or MCP tool holds it; the tests hand
/// it to the guest by View's test call.
#[cfg(feature = "testing")]
pub const GAUGE_STATE: &str = "gauge.state";

/// The unit a command's settings give a size in, in View's settings' form (`mm`, `in`, `pt`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Units {
    #[default]
    #[serde(rename = "mm")]
    Millimeters,
    #[serde(rename = "in")]
    Inches,
    #[serde(rename = "pt")]
    Points,
}

impl From<Units> for Unit {
    fn from(units: Units) -> Unit {
        match units {
            Units::Millimeters => Unit::Millimeters,
            Units::Inches => Unit::Inches,
            Units::Points => Unit::Points,
        }
    }
}

impl From<Unit> for Units {
    fn from(unit: Unit) -> Units {
        match unit {
            Unit::Millimeters => Units::Millimeters,
            Unit::Inches => Units::Inches,
            Unit::Points => Units::Points,
        }
    }
}

/// How much the page outside the band is faded at first, percent.
pub const FADING_DEFAULT: u32 = 50;
/// The color of the lines at first.
pub const COLOR_DEFAULT: [u8; 3] = ifpdf_view_guests::look::READY[2];
/// A size in effect or kept, millimeters: its least and most.
const SIZES: [f64; 2] = [0.01, 10_000.0];
/// The most sizes the user's list holds, and the most characters of a name and of a note.
///
const KEPT: usize = 20;
const NAME: usize = 40;
const NOTE: usize = 120;
/// Two sizes this near, millimeters, are one size.
const SAME: f64 = 1e-6;
/// Millimeters to a point, as `units::length` has it.
const MM_PER_POINT: f64 = 25.4 / 72.0;
/// A capital's height in a common sans serif, in shares of the type size: other
/// fonts differ, so a type size from it is an estimate. The Deeper zoom's sight draws its curve of
/// type sizes by it.
pub const CAPITAL_SHARE: f64 = 0.716;
/// The small x's height in a common sans serif, in shares of the type size.
pub const X_SHARE: f64 = 0.519;
/// A band shorter than this, shown points, gives a type size: an
/// inch, twice the largest letter height a size by regulation asks.
const TYPE_BELOW: f64 = 72.0 - 1e-6;

/// A line of a band: a point it goes through, and how near its place is known, points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GaugeLine {
    pub at: PagePoint,
    pub near: f64,
}

/// Two parallel lines at `angle` on the shown page, after `/Rotate`, before the view's turn:
/// degrees counterclockwise from the level, by [`rest`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub from: GaugeLine,
    pub to: GaugeLine,
    pub angle: f64,
}

/// A window's gauge: the held band; `angle` (as seen, by [`rest`]; `None`: the next clicks take
/// it from the artwork) and `size` (mm, `None` free) are those of the next band; `rule` the given
/// size in effect ([`GivenSize`]), `size` then its; `epoch` is raised wherever `held` is cleared
/// and wherever the three change, so a band in progress ends there.
#[derive(Clone, Debug, PartialEq)]
pub struct GaugeState {
    pub held: Option<Band>,
    pub angle: Option<f64>,
    pub size: Option<f64>,
    pub rule: Option<Arc<GivenSize>>,
    pub epoch: u64,
}

/// A new window's gauge: level, free.
impl Default for GaugeState {
    fn default() -> GaugeState {
        GaugeState {
            held: None,
            angle: Some(0.0),
            size: None,
            rule: None,
            epoch: 0,
        }
    }
}

impl GaugeState {
    /// The held band goes and one in progress ends: an opening, a page change, `gauge.clear`.
    pub(crate) fn cleared(&self) -> GaugeState {
        GaugeState {
            held: None,
            epoch: self.epoch + 1,
            ..self.clone()
        }
    }
}

/// A size of the user's list; stored; `upright` as seen; `angle`, as seen, only of a slanted one,
/// `upright` then false, so that an older program reads it as a height of the same size; `note`
/// where it is from, stored only where there is one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeptSize {
    #[serde(default)]
    pub name: String,
    pub mm: f64,
    #[serde(default)]
    pub upright: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle: Option<f64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

impl KeptSize {
    /// Its angle as seen.
    pub fn angle_seen(&self) -> f64 {
        self.angle.unwrap_or(if self.upright { 90.0 } else { 0.0 })
    }
}

/// How a [`KeptSize`] stores an angle as seen: `upright`, and `angle` where it is slanted.
fn stored_angle(angle: f64) -> (bool, Option<f64>) {
    match angle {
        0.0 => (false, None),
        90.0 => (true, None),
        _ => (false, Some(angle)),
    }
}

/// An angle a command or the store gives: in degrees, −180 to 180.
fn angle_in_range(angle: f64) -> bool {
    angle.is_finite() && (-180.0..=180.0).contains(&angle)
}

/// An angle by the rest of 180 in hundredths of a degree: from 0 up to
/// 180, never −0, never 180.
pub fn rest(angle: f64) -> f64 {
    (angle * 100.0).round().rem_euclid(18000.0) / 100.0 + 0.0
}

/// The angle on the page of a line on a page shown at an angle, by the rest of 180 in thousandths of a
/// degree, those of the page's own angle: [`rest`] would leave a level line a hundredth off the level.
pub(crate) fn finer(angle: f64) -> f64 {
    (angle * 1000.0).round().rem_euclid(180_000.0) / 1000.0 + 0.0
}

/// The stored list, each entry read alone: one that is no size, or is out of range, is dropped and
/// the rest of the arrangement stays.
pub fn read_kept<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<KeptSize>, D::Error> {
    let stored = serde_json::Value::deserialize(from)?;
    let sizes = stored.as_array().into_iter().flatten().filter_map(|entry| {
        let kept: KeptSize = serde_json::from_value(entry.clone()).ok()?;
        let angle = match kept.angle {
            Some(angle) => angle_in_range(angle).then(|| rest(angle))?,
            None => kept.angle_seen(),
        };
        let (upright, angle) = stored_angle(angle);
        in_range(kept.mm).then(|| KeptSize {
            name: clean(&kept.name, NAME),
            note: clean(&kept.note, NOTE),
            upright,
            angle,
            ..kept
        })
    });
    Ok(sizes.take(KEPT).collect())
}

/// A name or a note as the list keeps it: no more than `most` characters, none of them a control
/// one.
fn clean(text: &str, most: usize) -> String {
    let shown: String = text.chars().filter(|c| !c.is_control()).collect();
    let cut: String = shown.trim().chars().take(most).collect();
    cut.trim_end().to_string()
}

fn in_range(mm: f64) -> bool {
    let [least, most] = SIZES;
    (least..=most).contains(&mm)
}

/// The readings of a band, in shown points: its size and how near it is known, the sum of its two
/// lines'; `upright` and `angle` are the band's.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Gauged {
    /// The distance between the two lines, in shown points.
    pub size: f64,
    /// How near the size is known, in shown points: 0 for one given by number.
    pub near: f64,
    /// Whether the lines are upright on the shown page, after its rotation, before the view's turn:
    /// at 90 degrees exactly.
    pub upright: bool,
    /// The lines' angle on the shown page: degrees counterclockwise from the level, 0 up to 180.
    pub angle: f64,
}

/// The size of a band in shown points, and its ±.
pub fn gauged(device: [f64; 6], band: &Band) -> Gauged {
    let [from, to] = places(device, band);
    Gauged {
        size: (to - from).abs(),
        near: band.from.near + band.to.near,
        upright: band.angle == 90.0,
        angle: band.angle,
    }
}

/// The normal of lines at `angle` degrees, y down: (sin a, cos a), exact at 0 and 90; the one
/// normal of the catch too: the core's catch writes the same.
fn normal(angle: f64) -> [f64; 2] {
    match angle {
        0.0 => [0.0, 1.0],
        90.0 => [1.0, 0.0],
        _ => {
            let (sin, cos) = angle.to_radians().sin_cos();
            [sin, cos]
        }
    }
}

/// The place of a point across lines at `angle`, along their normal: at 0 and 90 its y and its x
/// as they are, to the last bit.
pub fn along(at: [f64; 2], angle: f64) -> f64 {
    let [x, y] = at;
    match angle {
        0.0 => y,
        90.0 => x,
        _ => {
            let [sin, cos] = normal(angle);
            x * sin + y * cos
        }
    }
}

/// The point `at` moved along the normal of lines at `angle` to the place `v` across them; at 0 and
/// 90 the one coordinate set.
fn put(at: [f64; 2], angle: f64, v: f64) -> [f64; 2] {
    let [x, y] = at;
    match angle {
        0.0 => [x, v],
        90.0 => [v, y],
        _ => {
            let [sin, cos] = normal(angle);
            let by = v - along(at, angle);
            [x + by * sin, y + by * cos]
        }
    }
}

/// The point of the line through `at` at `angle` nearest to it inside `rect` (left, top, right,
/// bottom): the line cut to the rectangle; `None` where it misses it. A level or an upright one
/// clamped, as [`end_point`] does.
fn cut_line(rect: [f64; 4], at: [f64; 2], angle: f64) -> Option<[f64; 2]> {
    let [left, top, right, bottom] = rect;
    if angle == 0.0 || angle == 90.0 {
        return Some([at[0].clamp(left, right), at[1].clamp(top, bottom)]);
    }
    let (sin, cos) = angle.to_radians().sin_cos();
    let way = [cos, -sin];
    let mut share = [f64::NEG_INFINITY, f64::INFINITY];
    for (v, w, [low, high]) in [
        (at[0], way[0], [left, right]),
        (at[1], way[1], [top, bottom]),
    ] {
        let [a, b] = [(low - v) / w, (high - v) / w];
        share = [share[0].max(a.min(b)), share[1].min(a.max(b))];
    }
    // A line through a corner alone may miss it by the rounding.
    if share[0].is_nan() || share[1].is_nan() || share[0] > share[1] + 1e-6 {
        return None;
    }
    let t = 0.0_f64.max(share[0]).min(share[1]);
    Some([at[0] + t * way[0], at[1] + t * way[1]])
}

/// [`cut_line`] on the stage, of shown points, then on the page.
fn on_stage_line(device: [f64; 6], stage: [f64; 4], at: [f64; 2], angle: f64) -> Option<[f64; 2]> {
    end_point(device, stage, cut_line(stage, at, angle)?)
}

/// The extent of a rectangle (left, top, right, bottom) across lines at `angle`, by its four corners.
fn extent(rect: [f64; 4], angle: f64) -> [f64; 2] {
    let [left, top, right, bottom] = rect;
    let corners = [[left, top], [right, top], [left, bottom], [right, bottom]];
    let places = corners.map(|corner| along(corner, angle));
    let low = places.iter().copied().fold(f64::INFINITY, f64::min);
    let high = places.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    [low, high]
}

/// The places of a band's lines across them, shown points.
fn places(device: [f64; 6], band: &Band) -> [f64; 2] {
    [band.from, band.to].map(|line| along(apply(device, [line.at.x, line.at.y]), band.angle))
}

/// The two places of a size about `at` on a side of the page, whole on it; `None` when it is larger,
/// by more than the rounding of the engine's side ([`ifpdf_view_tape::EPSILON`]).
pub fn around(size: f64, side: f64, at: f64) -> Option<[f64; 2]> {
    if !(size <= side + ifpdf_view_tape::EPSILON && at.is_finite()) {
        return None;
    }
    let start = (at - size / 2.0).min(side - size).max(0.0);
    Some([start, start + size])
}

/// A number in `unit`, millimeters.
fn to_mm(number: f64, unit: Unit) -> f64 {
    match unit {
        Unit::Millimeters => number,
        Unit::Inches => number * 25.4,
        Unit::Points => number * MM_PER_POINT,
    }
}

/// A size of `mm` as it is shown in `unit`: the number alone.
fn shown(mm: f64, unit: Unit) -> String {
    length(mm / MM_PER_POINT, unit)
}

/// A size of `points` as shown in `unit`, taken by that number, millimeters.
fn as_shown(points: f64, unit: Unit) -> Option<f64> {
    let number: f64 = length(points, unit).parse().ok()?;
    Some(to_mm(number, unit))
}

/// The same size: the same direction, and the same number.
fn same(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => (a - b).abs() < SAME,
        (None, None) => true,
        _ => false,
    }
}

fn settings_error(id: &str, reason: impl std::fmt::Display) -> Failure {
    Failure::new("command.settings")
        .arg("id", id)
        .arg("reason", reason)
}

/// The angle a command was given by `upright` or `angle`, by [`rest`]; refused with both, or out of
/// range.
pub fn given_angle(
    id: &str,
    upright: Option<bool>,
    angle: Option<f64>,
) -> Result<Option<f64>, Failure> {
    match (upright, angle) {
        (Some(_), Some(_)) => Err(settings_error(id, "upright or angle")),
        (Some(upright), None) => Ok(Some(if upright { 90.0 } else { 0.0 })),
        (None, Some(angle)) if angle_in_range(angle) => Ok(Some(rest(angle))),
        (None, Some(_)) => Err(settings_error(id, "angle is -180 to 180")),
        (None, None) => Ok(None),
    }
}

/// A size a command was given, millimeters: `None` for 0, free; refused out of range.
fn asked(id: &str, size: f64, unit: Unit) -> Result<Option<f64>, Failure> {
    if size == 0.0 {
        return Ok(None);
    }
    let mm = to_mm(size, unit);
    if in_range(mm) {
        return Ok(Some(mm));
    }
    let [least, most] = SIZES;
    Err(settings_error(id, format!("size is {least} to {most} mm")))
}

/// A size "Height 1.23 mm" or "Width …" of `mm` at `angle` as seen; "1.23 mm at 24.00°" at a slant.
fn sized(angle: f64, mm: f64, unit: Unit) -> Text {
    let id = match angle {
        0.0 => "gauge-height",
        90.0 => "gauge-width",
        _ => {
            let a = angle_text(angle, false);
            return in_unit("gauge-at", unit, vec![("d", shown(mm, unit)), ("a", a)]);
        }
    };
    in_unit(id, unit, vec![("d", shown(mm, unit))])
}

/// A given size as the field shows it: "1/16 in" in every unit, else a length in `unit`.
fn rule_value(size: SizeValue, unit: Unit) -> Text {
    match given::fraction(size) {
        Some(d) => message("gauge-fraction", vec![("d", d)]),
        None => in_unit(
            "gauge-size",
            unit,
            vec![("d", shown(given::mm(size), unit))],
        ),
    }
}

/// A given size as the list gives it, without "Height": "1/16 in · 1.59 mm" in every unit.
fn rule_note(size: SizeValue, unit: Unit) -> Text {
    match (given::fraction(size), given::hundredths(size)) {
        (Some(d), Some(m)) => message("gauge-fraction-mm", vec![("d", d), ("m", m)]),
        _ => rule_value(size, unit),
    }
}

/// The label's size of a given one: "Height 1/16 in", joined, for sixteenths; as any size else.
fn rule_sized(upright: bool, size: SizeValue, unit: Unit) -> Text {
    let Some(d) = given::fraction(size) else {
        return sized(if upright { 90.0 } else { 0.0 }, given::mm(size), unit);
    };
    let way = key(if upright {
        "gauge-width"
    } else {
        "gauge-height"
    });
    let fraction = message("gauge-fraction", vec![("d", d)]);
    Text::Join(vec![way, Text::Plain(" ".to_string()), fraction])
}

/// The same given size: by its id.
fn same_rule(a: Option<&GivenSize>, b: Option<&GivenSize>) -> bool {
    a.map(|rule| &rule.id) == b.map(|rule| &rule.id)
}

/// The size `mm` in the user's list, by its place from 1: his sizes alone;
/// asked where no rule is in effect. The same size at the same `angle` as seen, else the same
/// size.
fn known(kept: &[KeptSize], angle: f64, mm: f64) -> Option<(usize, &KeptSize)> {
    let size = |one: &KeptSize| same(Some(one.mm), Some(mm));
    let at = (kept
        .iter()
        .position(|one| one.angle_seen() == angle && size(one)))
    .or_else(|| kept.iter().position(size))?;
    Some((at + 1, kept.get(at)?))
}

/// Whether the list has the size `mm` at `angle` as seen: then `gauge.keep` adds none.
fn kept_at(kept: &[KeptSize], angle: f64, mm: f64) -> bool {
    (kept.iter()).any(|one| one.angle_seen() == angle && same(Some(one.mm), Some(mm)))
}

/// The rows of the size's list, by groups with no empty one: Free, the user's sizes; the one in
/// effect is chosen, where no rule is ([`rule_rows`]).
fn rows(kept: &[KeptSize], state: &GaugeState, unit: Unit) -> Vec<Vec<EntryRow>> {
    let current = match &state.rule {
        Some(_) => None,
        None => (state.size).and_then(|mm| known(kept, state.angle.unwrap_or_default(), mm)),
    };
    let free = EntryRow {
        label: key("gauge-free"),
        note: None,
        chosen: state.size.is_none(),
        run: run(GAUGE_SHOW, json!({ "size": 0 })),
    };
    let own = kept.iter().enumerate().map(|(index, one)| {
        let size = sized(one.angle_seen(), one.mm, unit);
        let (label, note) = if one.name.is_empty() {
            (size, None)
        } else {
            (Text::Plain(one.name.clone()), Some(size))
        };
        EntryRow {
            label,
            note,
            chosen: matches!(current, Some((place, _)) if place == index + 1),
            run: run(
                GAUGE_SHOW,
                json!({ "angle": one.angle_seen(), "size": one.mm, "unit": Units::Millimeters }),
            ),
        }
    });
    [vec![free], own.collect()]
        .into_iter()
        .filter(|group: &Vec<EntryRow>| !group.is_empty())
        .collect()
}

/// The rows of `given`, the one in effect chosen.
fn rule_rows(given: &[GivenSize], state: &GaugeState, unit: Unit) -> Vec<EntryRow> {
    let row = |one: &GivenSize| EntryRow {
        label: one.name.clone(),
        note: Some(rule_note(one.size, unit)),
        chosen: same_rule(state.rule.as_deref(), Some(one)),
        run: run(GAUGE_SHOW, json!({ "rule": one.id })),
    };
    given.iter().map(row).collect()
}

/// The tabs under the user's sizes, each with its rows, those of every
/// table given; chosen is the one its table shows, of several tables the one with the size in
/// effect, else the first. None with no size given.
fn given_tabs(tables: &[SizeTable], state: &GaugeState, unit: Unit) -> Option<EntryTabs> {
    let tab = |one: &SizeTab| EntryTab {
        label: one.name.clone(),
        run: one.choose.clone(),
        rows: rule_rows(&one.rows, state, unit),
    };
    let holds = |table: &SizeTable| {
        let rule = state.rule.as_deref();
        rule.is_some_and(|rule| given::given(std::slice::from_ref(table), &rule.id).is_some())
    };
    let shown = tables.iter().position(holds).unwrap_or_default();
    let before = tables.iter().take(shown).map(|table| table.tabs.len());
    let chosen = before.sum::<usize>() + tables.get(shown)?.chosen;
    let tabs: Vec<_> = tables
        .iter()
        .flat_map(|table| &table.tabs)
        .map(tab)
        .collect();
    (!tabs.is_empty()).then_some(EntryTabs { tabs, chosen })
}

/// The places of `points` about `at` across lines at `angle` on the stage, whole on it
/// ([`around`]): its side is its extent across them, by its four corners.
fn on_stage(view: &Sight, points: f64, at: f64, angle: f64) -> Option<[f64; 2]> {
    whole_on(view.stage()?, points, at, angle)
}

/// [`on_stage`] on the stage `stage`.
fn whole_on(stage: [f64; 4], points: f64, at: f64, angle: f64) -> Option<[f64; 2]> {
    let [low, high] = extent(stage, angle);
    Some(around(points, high - low, at - low)?.map(|place| place + low))
}

/// `band` turned about its middle to `angle` on the page, its size and its lines' ± kept, whole on
/// the stage; `None` where it is larger than the stage at that angle.
fn turned(view: &Sight, band: &Band, angle: f64) -> Option<Band> {
    let (device, stage) = view.frame()?;
    let [a, b] = [band.from, band.to].map(|line| apply(device, [line.at.x, line.at.y]));
    let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let [from, to] = places(device, band);
    let [least, most] = on_stage(view, (to - from).abs(), along(middle, angle), angle)?;
    let line = |line: &GaugeLine, v: f64| {
        let [x, y] = on_stage_line(device, stage, put(middle, angle, v), angle)?;
        let at = PagePoint { x, y, ..line.at };
        Some(GaugeLine { at, ..*line })
    };
    let [from, to] = if from <= to {
        [least, most]
    } else {
        [most, least]
    };
    Some(Band {
        from: line(&band.from, from)?,
        to: line(&band.to, to)?,
        angle,
    })
}

/// A band of `points` about the middle of `band` moved by `by`, shown points, whole on the stage;
/// `None` where it is larger. Each line keeps its ±.
fn remade(view: &Sight, band: &Band, points: f64, by: [f64; 2]) -> Option<Band> {
    let (device, stage) = view.frame()?;
    remade_on((device, stage), band, points, by)
}

/// [`remade`] on the page shown by `device` on `stage`.
fn remade_on(
    (device, stage): ([f64; 6], [f64; 4]),
    band: &Band,
    points: f64,
    by: [f64; 2],
) -> Option<Band> {
    let [from, to] = places(device, band);
    let middle = (from + to) / 2.0 + along(by, band.angle);
    let [least, most] = whole_on(stage, points, middle, band.angle)?;
    let line = |line: &GaugeLine, v: f64| {
        let [x, y] = apply(device, [line.at.x, line.at.y]);
        let at = put([x + by[0], y + by[1]], band.angle, v);
        let [x, y] = on_stage_line(device, stage, at, band.angle)?;
        let at = PagePoint { x, y, ..line.at };
        Some(GaugeLine { at, ..*line })
    };
    let [from, to] = if from <= to {
        [least, most]
    } else {
        [most, least]
    };
    Some(Band {
        from: line(&band.from, from)?,
        to: line(&band.to, to)?,
        angle: band.angle,
    })
}

/// The message `id`, as View's own texts hold it.
pub(crate) fn key(id: &str) -> Text {
    Text::Key(id.to_string())
}

/// A command to run: `id` with `settings`.
pub(crate) fn run(id: &str, settings: serde_json::Value) -> Invocation {
    Invocation {
        id: id.to_string(),
        settings,
    }
}

/// A command's title: the message `command-<id, '.' as '-'>`, as View names its commands.
pub(crate) fn command_title(id: &str) -> Text {
    key(&format!("command-{}", id.replace('.', "-")))
}

/// the readings and the list, no session; the matrices are the tape's.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool::Orientation;
    use ifpdf_view_extension::invert;

    const PLAIN: ([f64; 6], [f64; 2]) = ([1.0, 0.0, 0.0, -1.0, 0.0, 198.43], [283.46, 198.43]);
    /// x' = 2y − 60, y' = 2x − 40: `/Rotate 90` with `/UserUnit 2`.
    const TURNED: ([f64; 6], [f64; 2]) = ([0.0, 2.0, 2.0, 0.0, -60.0, -40.0], [200.0, 300.0]);

    /// The line through a point of the page as seen, `near` its ±.
    fn line((device, size): ([f64; 6], [f64; 2]), o: Orientation, at: [f64; 2]) -> GaugeLine {
        let shown = apply(invert(o.affine(size)).unwrap(), at);
        let [x, y] = apply(invert(device).unwrap(), shown);
        let at = PagePoint { page: 1, x, y };
        GaugeLine { at, near: 0.25 }
    }

    #[test]
    fn a_band_as_seen() {
        for (name, page) in [("plain", PLAIN), ("turned file", TURNED)] {
            for turns in 0..4_i8 {
                let o = Orientation::default().turned(turns);
                let (a, b) = ([30.0, 40.0], [90.0, 70.0]);
                for seen in [false, true] {
                    let band = Band {
                        from: line(page, o, a),
                        to: line(page, o, b),
                        angle: o.angle_on_page(if seen { 90.0 } else { 0.0 }),
                    };
                    let it = gauged(page.0, &band);
                    let size = if seen { b[0] - a[0] } else { b[1] - a[1] };
                    let at = format!("{name}, {turns} turns, upright as seen: {seen}");
                    assert!((it.size - size).abs() < 1e-9, "{at}: {it:?}");
                    assert_eq!(it.near, 0.5, "the sum of the halves");
                    assert_eq!(it.upright, seen != (turns % 2 == 1), "{at}");
                }
            }
        }
    }

    /// at 24 and 156 a band's size is the distance across its lines; a size near
    /// a corner of the stage is whole on it by its extent across them, by all four corners, and a
    /// larger one is none; a band made again has its points on its lines, inside the stage; at 0
    /// and 90 `put` sets the one coordinate exactly.
    #[test]
    fn a_band_at_an_angle() {
        for (name, page) in [("plain", PLAIN), ("turned file", TURNED)] {
            let (device, size) = page;
            let [w, h] = Orientation::default().sides(size);
            let shown = |line: &GaugeLine| apply(device, [line.at.x, line.at.y]);
            let stage = [0.0, 0.0, w, h];
            for angle in [24.0, 156.0] {
                let at = format!("{name}, {angle}");
                let o = Orientation::default();
                let band = Band {
                    from: line(page, o, [30.0, 40.0]),
                    to: line(page, o, [90.0, 70.0]),
                    angle,
                };
                // The distance of the second point from the line through the first, by its own
                // direction.
                let (sin, cos) = f64::to_radians(angle).sin_cos();
                let [a, b] = [shown(&band.from), shown(&band.to)];
                let across = ((b[0] - a[0]) * sin + (b[1] - a[1]) * cos).abs();
                let it = gauged(device, &band);
                assert!((it.size - across).abs() < 1e-9, "{at}: {it:?}");
                assert_eq!((it.upright, it.angle), (false, angle), "{at}");
                // Near the corner the size is whole across, by the four corners' extent.
                let corners = [[0.0, 0.0], [w, 0.0], [0.0, h], [w, h]];
                let ends = corners.map(|[x, y]| x * sin + y * cos);
                let low = ends.iter().copied().fold(f64::INFINITY, f64::min);
                let high = ends.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                let [least, most] = whole_on(stage, 20.0, low + 3.0, angle).expect("whole");
                assert!(
                    least >= low - 1e-9 && most <= high + 1e-9,
                    "{at}: {least} {most}"
                );
                assert!((most - least - 20.0).abs() < 1e-9, "{at}");
                assert!(
                    whole_on(stage, high - low - 0.01, 0.0, angle).is_some(),
                    "{at}"
                );
                assert_eq!(whole_on(stage, high - low + 0.01, 0.0, angle), None, "{at}");
                // Made again at 10 points, moved: each point on its line, inside the stage.
                for by in [[0.0, 0.0], [400.0, -300.0], [-50.0, 25.0]] {
                    let made = remade_on((device, stage), &band, 10.0, by).expect("made");
                    let [from, to] = places(device, &made);
                    assert!(((to - from).abs() - 10.0).abs() < 1e-9, "{at}, {by:?}");
                    for (line, place) in [(&made.from, from), (&made.to, to)] {
                        let [x, y] = shown(line);
                        assert!(
                            (x * sin + y * cos - place).abs() < 1e-9,
                            "{at}: off its line"
                        );
                        let inside =
                            (-1e-9..=w + 1e-9).contains(&x) && (-1e-9..=h + 1e-9).contains(&y);
                        assert!(inside, "{at}, {by:?}: {x} {y} off the stage");
                    }
                }
            }
        }
        assert_eq!(put([0.4, 0.4], 0.0, 0.1), [0.4, 0.1]);
        assert_eq!(put([0.4, 0.4], 90.0, 0.1), [0.1, 0.4]);
        assert_eq!(along([0.4, 0.3], 0.0), 0.3);
        assert_eq!(along([0.4, 0.3], 90.0), 0.4);
    }

    #[test]
    fn a_size_is_whole_on_its_side() {
        let (size, side) = (30.0, 100.0);
        for at in [-50.0, 0.0, 14.0, 15.0, 50.0, 85.0, 99.0, 400.0] {
            let [from, to] = around(size, side, at).unwrap();
            assert!(from >= 0.0 && to <= side, "{at}: {from} {to}");
            assert!((to - from - size).abs() < 1e-9, "{at}: {from} {to}");
            if (15.0..=85.0).contains(&at) {
                assert!(((from + to) / 2.0 - at).abs() < 1e-9, "{at}: the middle");
            }
        }
        assert_eq!(around(side, side, 3.0), Some([0.0, side]));
        assert_eq!(around(side + 0.1, side, 50.0), None);
    }

    /// A number kept in a unit is shown in it as it was typed.
    #[test]
    fn a_kept_number_comes_back() {
        for n in 1..2000_u32 {
            for (unit, text) in [
                (Unit::Inches, format!("{}.{:03}", n / 1000, n % 1000)),
                (Unit::Points, format!("{}.{:02}", n / 100, n % 100)),
                (Unit::Millimeters, format!("{}.{:02}", n / 100, n % 100)),
            ] {
                let mm = to_mm(text.parse().unwrap(), unit);
                assert_eq!(shown(mm, unit), text);
                assert_eq!(as_shown(mm / MM_PER_POINT, unit), Some(mm), "{text}");
            }
        }
    }

    /// the list works without the sizes by regulation and without the user's.
    #[test]
    fn the_rows_of_the_list() {
        let kept = [KeptSize {
            name: "Cap".to_string(),
            mm: 1.5,
            upright: false,
            angle: None,
            note: String::new(),
        }];
        let given = |id: &str, mm| GivenSize {
            id: id.to_string(),
            name: key(id),
            size: SizeValue::Mm(mm),
            estimate: ifpdf_view_extension::Estimate::Both,
            measured: key("figures"),
            about: Vec::new(),
        };
        let eu = [
            given("food", 1.2),
            given("small", 0.9),
            given("quantity", 2.0),
        ];
        let eu = eu.as_slice();
        let state = |size: Option<f64>| GaugeState {
            size,
            rule: size.and_then(|mm| {
                let one = eu
                    .iter()
                    .find(|one| same(Some(given::mm(one.size)), Some(mm)));
                one.cloned().map(Arc::new)
            }),
            ..GaugeState::default()
        };
        let chosen = |kept: &[KeptSize], law: &[GivenSize], size| -> (Vec<usize>, Vec<Text>) {
            let state = state(size);
            let mut rows = rows(kept, &state, Unit::Millimeters);
            rows.extend(Some(rule_rows(law, &state, Unit::Millimeters)).filter(|r| !r.is_empty()));
            let names = rows.iter().flatten().filter(|row| row.chosen);
            let names = names.map(|row| row.label.clone()).collect();
            (rows.iter().map(Vec::len).collect(), names)
        };
        let free = vec![key("gauge-free")];
        let cap = vec![Text::Plain("Cap".to_string())];
        assert_eq!(
            chosen(&kept, eu, Some(1.5)),
            (vec![1, 1, eu.len()], cap.clone())
        );
        assert_eq!(
            chosen(&[], eu, Some(1.2)),
            (vec![1, eu.len()], vec![key("food")])
        );
        assert_eq!(chosen(&kept, &[], Some(1.5)), (vec![1, 1], cap));
        assert_eq!(chosen(&[], &[], None), (vec![1], free));
        assert_eq!(
            chosen(&[], &[], Some(1.5)),
            (vec![1], vec![]),
            "a typed size"
        );
    }
}
