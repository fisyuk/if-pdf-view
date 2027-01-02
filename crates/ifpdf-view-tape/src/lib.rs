//! The Tape Measure's geometry: the readings of a
//! line held between two points of a page, in the shown page's points, and the checks of an end;
//! pure, over the interface's types; and the Tape Measure itself, a guest of the interface
//! (`guest.rs`).

#![forbid(unsafe_code)]

mod guest;
mod snap;

pub use guest::{
    MEASURE_GROUP, NoOutput, NoSettings, SetOutput, SetSettings, ShowSettings, TAPE, TAPE_CLEAR,
    TAPE_ICON, TAPE_SET, TAPE_SHOW, TAPE_SNAP, Tape, TapeLine, label_lines,
};
pub use snap::SnapSettings;

use ifpdf_view_extension::{PagePoint, Shows, Unit, apply, invert, length};
use schemars::JsonSchema;
use serde::Serialize;

/// How far past the shown box an end `tape.set` takes may lie, points:
/// the `f32` rounding of the engine's side, which also covers the rounding of a clamped end
/// through `device`⁻¹ and back. View holds it equal to its own shown box's epsilon.
pub const EPSILON: f64 = 5e-4;
/// The steps in a point of the grid the readings are taken on: 2^32, about 2.3e-10 pt each. Far
/// finer than any reading shows and far coarser than the rounding of a point through `device`⁻¹
/// and back, so a line moved whole by steps of it keeps its readings to the last bit.
pub const GRID: f64 = 4_294_967_296.0;

/// The readings of a line, in shown points: `from` and `to` clamped to the stage, what the
/// window shows (View's stage), on the grid of [`GRID`]; the angle counterclockwise, degrees,
/// (−180, 180], never −0.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Measure {
    /// The line's start, in shown points: from the crop box's top left, y down, negative above it and
    /// left of it, clamped to what the window shows, the page or its copies.
    pub from: [f64; 2],
    /// The line's end, in shown points, as `from`.
    pub to: [f64; 2],
    /// The length, in shown points.
    pub distance: f64,
    /// Degrees counterclockwise from the shown page's horizontal, (−180, 180], never −0.
    pub angle: f64,
    /// The horizontal and vertical extents, in shown points, unsigned.
    pub width: f64,
    pub height: f64,
}

/// `s` within `stage` (left, top, right, bottom), −0 made 0.
fn clamp([x, y]: [f64; 2], [left, top, right, bottom]: [f64; 4]) -> [f64; 2] {
    [x.max(left).min(right) + 0.0, y.max(top).min(bottom) + 0.0]
}

/// `v` at the nearest step of [`GRID`].
pub fn on_grid(v: f64) -> f64 {
    (v * GRID).round() / GRID
}

/// The readings of `m` as they are told: its ends from the top left of the crop box, which stands at
/// `crop` in shown points; past it they are negative. A side of `crop` within [`EPSILON`] is the
/// shown box's own, moved by the `f32` rounding of the engine's sides: the readings stay as they are.
pub fn told(m: Measure, crop: [f64; 2]) -> Measure {
    let end = |at: [f64; 2]| {
        let [x, y] = [0, 1].map(|axis: usize| {
            let (v, corner) = (at[axis], crop[axis]);
            match corner.abs() <= EPSILON {
                true => v,
                false => on_grid(v - corner) + 0.0,
            }
        });
        [x, y]
    };
    Measure {
        from: end(m.from),
        to: end(m.to),
        ..m
    }
}

/// A coordinate of a told point as [`ifpdf_view_extension::length`] writes it, never "−0.00".
pub fn coordinate(points: f64, unit: Unit) -> String {
    let text = length(points, unit);
    match text.strip_prefix('-') {
        Some(rest) if rest.chars().all(|c| matches!(c, '0' | '.')) => rest.to_string(),
        _ => text,
    }
}

/// The readings of the line `from`–`to` of a page whose default user space shows by `device` on
/// `stage` (shown points: left, top, right, bottom), the page or its copies.
pub fn measure(device: [f64; 6], stage: [f64; 4], from: PagePoint, to: PagePoint) -> Measure {
    let shown = |p: PagePoint| clamp(apply(device, [p.x, p.y]), stage).map(on_grid);
    read(shown(from), shown(to))
}

/// [`measure`] of the page `shows` tells, turned by its angle: the ends clamped to the page itself,
/// the readings those of the line as it is seen. `None` while the page's boxes are not read.
pub(crate) fn measured(shows: &Shows, from: PagePoint, to: PagePoint) -> Option<Measure> {
    let (device, sheet) = (shows.page_device()?, shows.sheet());
    let held = |p: PagePoint| clamp(apply(device, [p.x, p.y]), sheet);
    let shown = |p: PagePoint| shows.tilted(held(p)).map(on_grid);
    Some(read(shown(from), shown(to)))
}

/// The readings of the line between two shown points.
fn read(a: [f64; 2], b: [f64; 2]) -> Measure {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    Measure {
        from: a,
        to: b,
        distance: dx.hypot(dy),
        angle: angle_of([dx, dy]),
        width: dx.abs(),
        height: dy.abs(),
    }
}

/// The angle of a direction `d` of shown points, y down: degrees counterclockwise from the level,
/// over −180 up to 180, never −0. The gauge takes its rest by 180.
///
pub fn angle_of(d: [f64; 2]) -> f64 {
    let [dx, dy] = d;
    let angle = (-dy).atan2(dx).to_degrees() + 0.0;
    if angle <= -180.0 { 180.0 } else { angle }
}

/// A shown point `s` clamped to the stage, then `device`⁻¹; `None` for a singular `device`.
pub fn end_point(device: [f64; 6], stage: [f64; 4], s: [f64; 2]) -> Option<[f64; 2]> {
    Some(apply(invert(device)?, clamp(s, stage)))
}

/// Whether `tape.set` takes an end `u` (default user space): `device`(u) within ε of the stage.
pub fn inside(device: [f64; 6], stage: [f64; 4], u: [f64; 2]) -> bool {
    let [left, top, right, bottom] = stage;
    let [x, y] = apply(device, u);
    x.is_finite()
        && y.is_finite()
        && (left - EPSILON..=right + EPSILON).contains(&x)
        && (top - EPSILON..=bottom + EPSILON).contains(&y)
}

/// The angle's text, two decimals: "32.96", "0.00", "180.00", a negative one with "−", as the number
/// fields write it: "−32.96"; negated when `clockwise`, keeping 180.00; never "−0.00" or "−180.00".
pub fn angle_text(angle: f64, clockwise: bool) -> String {
    let angle = if clockwise { -angle } else { angle };
    let text = format!("{angle:.2}");
    match text.strip_prefix('-') {
        None => text,
        Some(size @ ("0.00" | "180.00")) => size.to_string(),
        Some(size) => format!("−{size}"),
    }
}
