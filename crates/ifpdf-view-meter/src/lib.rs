//! The Inkspector (`view.meter`), a built-in extension on View's interface:
//! its tool,
//! that is its pointer, keys, aim, shape, overlay, options and pop-up.
//! What it holds, the held places'
//! readings at the measurement resolution and the commands `meter.*` are View's: the tool reads
//! them by [`Query::Meter`] and changes them by running those commands. A carried point is read
//! live by [`Query::Reading`]; the inks come by [`Query::Inks`], what the window shows by
//! [`Query::Shows`] and [`Query::Stage`]. Nothing is read on a mere move.

#![forbid(unsafe_code)]

mod ask;
mod popup;

use std::collections::BTreeMap;

use ifpdf_view_extension::{
    About, Aim, Answer, Content, Declaration, Failure, Guest, Icon, Invocation, KeyEvent, Mark,
    Meter, MeterMark, MeterMode, PagePoint, PointerButton, PointerEvent, PointerKind, PointerShape,
    Query, Reach, Reply, Request, Response, Shape, Shows, Space, Stage, Style, Text, ToolDecl,
    ToolbarPlace, Values, apply, invert,
};
use serde_json::{Value, json};

pub use ask::{By, OriginalsAsk, Outcome};
pub use popup::{OnPrint, POPUP_ORIGINAL, Rect, area_block, percent, points_block, tenths};

/// The tool's id, and the extension's.
pub const METER: &str = "view.meter";
/// View's commands the tool runs.
pub const METER_POINT: &str = "meter.point";
pub const METER_AREA: &str = "meter.area";
pub const METER_CLEAR: &str = "meter.clear";
/// The point a held button carries.
pub const METER_LIVE: &str = "meter.live";
/// What a press measures.
pub const METER_MODE: &str = "meter.mode";
/// The toolbar's group Measure, View's own number of it (held equal in View).
pub const MEASURE_GROUP: u16 = 2;

/// The Inkspector's icon, and its pointer's picture: an eyedropper, its tip at the
/// bottom left (3, 21), a tube, a collar, a bulb at the top right.
pub const METER_ICON: &str = "M3 21L4 17L13 8M3 21L7 20L16 11M11 6L18 13M14.5 7.5L17 5C18 4 19 4 20 5C21 6 21 7 20 8L16.5 11.5";
/// The most points held at once; View refuses one more (held equal in View).
pub const METER_POINTS: usize = 8;
/// A press and release at most this far apart (logical pixels) are a click: no area (held equal
/// in View, whose Magnifier and frame tools take it too).
pub const CLICK: f64 = 3.0;
/// A held point or an area's corner at most this far (logical pixels) from the pointer is taken by
/// an arrow.
const TAKE: f64 = 6.0;
/// A point's cross, logical pixels.
const CROSS: f64 = 11.0;
/// From a point to the center of its number's disk along each axis, logical pixels.
const DISK: f64 = 13.0;
/// Half the side of the square about a point that its cross and its disk lie in, on any side.
const NEAR: f64 = 22.0;

/// An area's press: its surface point and its page point, the drag's last page point, the
/// meter's epoch it began under.
#[derive(Clone, Copy, Debug, PartialEq)]
struct AreaPress {
    from: [f64; 2],
    start: PagePoint,
    last: PagePoint,
    epoch: u64,
}

/// What keeps a corner in the copy of the first one: the page's device matrix and the repeat's
/// stage, each none while there is none.
struct Copies {
    device: Option<[f64; 6]>,
    stage: Option<Stage>,
}

impl Copies {
    /// `to` kept in the copy `from` lies in: an area stops at the seam as it stops at a page's
    /// edge. Itself where nothing repeats. View's own rule (`View::in_copy_of`), on the copy's
    /// edges by the stage's frame, step and axes.
    fn in_copy_of(&self, from: PagePoint, to: PagePoint) -> PagePoint {
        let kept = || {
            let (device, stage) = (self.device?, self.stage.as_ref()?);
            let [left, top, right, bottom] = copy_edges(stage, apply(device, [from.x, from.y]));
            let [x, y] = apply(device, [to.x, to.y]);
            let [x, y] = apply(
                invert(device)?,
                [x.clamp(left, right), y.clamp(top, bottom)],
            );
            Some(PagePoint {
                page: to.page,
                x,
                y,
            })
        };
        kept().unwrap_or(to)
    }
}

/// The edges of the shown copy the point `at` lies in or next to: the frame moved by at most one
/// step on each axis that repeats.
fn copy_edges(stage: &Stage, at: [f64; 2]) -> [f64; 4] {
    let one = |v: f64, low: f64, step: f64, repeats: bool| {
        let copy = if repeats && step.is_finite() && step > 0.0 {
            ((v - low) / step).floor() as i64
        } else {
            0
        };
        (copy as f64).clamp(-1.0, 1.0) * step
    };
    let ([left, top, right, bottom], [across, down]) = (stage.frame, stage.step);
    let x = one(at[0], left, across, stage.repeats[0]);
    let y = one(at[1], top, down, stage.repeats[1]);
    [left + x, top + y, right + x, bottom + y]
}

impl AreaPress {
    /// A move: the corner follows the pointer, kept in the copy of the first one; off the page it
    /// stays.
    fn moved(&mut self, copies: &Copies, page: Option<PagePoint>) {
        let page = page.map(|page| copies.in_copy_of(self.start, page));
        self.last = page.unwrap_or(self.last);
    }

    /// The release at the surface point `at`: none within [`CLICK`],
    /// else the rectangle of the two
    /// corners as `meter.area` takes it.
    fn released(
        &self,
        copies: &Copies,
        at: [f64; 2],
        page: Option<PagePoint>,
        nudged: Option<([f64; 2], f64)>,
    ) -> Option<Value> {
        let way = (at[0] - self.from[0]).hypot(at[1] - self.from[1]);
        let click = match nudged {
            Some((place, step)) if place == at => way < step / 2.0,
            _ => way <= CLICK,
        };
        if click {
            return None;
        }
        let (start, last) = (self.start, self.last);
        let end = page.map_or(last, |page| copies.in_copy_of(start, page));
        Some(json!({
            "page": start.page,
            "left": start.x,
            "bottom": start.y,
            "right": end.x,
            "top": end.y,
        }))
    }
}

/// The Inkspector, View's built-in extension `view.meter`: in Points a press carries a
/// point, read live, and its release holds it, Shift at the press adding it to the held ones; in
/// Area a drag holds an area. Escape, the right button and a lost focus end a press; with none,
/// Escape or the right button clears what is held. The wheel is View's, as the Hand's. A point's
/// press is View's carried point alone; an area's is here, by window number, none under another
/// epoch of View's meter.
#[derive(Default)]
pub struct Inkspector {
    presses: BTreeMap<u64, AreaPress>,
    /// The last arrow's place, surface points, and its step, by window.
    nudged: BTreeMap<u64, ([f64; 2], f64)>,
}

/// View's answer was not the one its query takes.
fn out_of_place(query: &str) -> Failure {
    Failure::new("extension.failed")
        .arg("id", METER)
        .arg("reason", format!("an answer out of place to `{query}`"))
}

/// The window's meter as View holds it; none with no such window.
fn meter(reach: &mut dyn Reach, window: u64) -> Result<Option<Meter>, Failure> {
    match reach.ask(Query::Meter { window })? {
        Answer::Meter(meter) => Ok(meter),
        _ => Err(out_of_place("meter")),
    }
}

/// What the window shows, none with no document.
fn shows(reach: &mut dyn Reach, window: u64) -> Result<Option<Shows>, Failure> {
    match reach.ask(Query::Shows { window })? {
        Answer::Shows(shows) => Ok(shows),
        _ => Err(out_of_place("shows")),
    }
}

/// The repeat the window's picture carries, none where it repeats nothing.
fn stage(reach: &mut dyn Reach, window: u64) -> Result<Option<Stage>, Failure> {
    match reach.ask(Query::Stage { window })? {
        Answer::Stage(stage) => Ok(stage),
        _ => Err(out_of_place("stage")),
    }
}

/// What keeps a corner in its copy, read now.
fn copies(reach: &mut dyn Reach, window: u64) -> Result<Copies, Failure> {
    Ok(Copies {
        device: shows(reach, window)?.and_then(|shows| shows.device),
        stage: stage(reach, window)?,
    })
}

fn run(id: &str, settings: Value) -> Invocation {
    Invocation {
        id: id.to_string(),
        settings,
    }
}

/// `meter.live` of a carried point.
fn live_run(p: PagePoint, add: bool) -> Reply {
    let at = json!({ "page": p.page, "x": p.x, "y": p.y });
    Reply::Run(run(METER_LIVE, json!({ "at": at, "add": add })))
}

/// `meter.live` of nothing: the carried point goes.
fn drop_run() -> Reply {
    Reply::Run(run(METER_LIVE, json!({})))
}

fn point_run(p: PagePoint, add: bool) -> Reply {
    let settings = json!({ "page": p.page, "x": p.x, "y": p.y, "add": add });
    Reply::Run(run(METER_POINT, settings))
}

/// The held points; none while an area or nothing is held.
fn held_points(meter: &Meter) -> &[PagePoint] {
    match &meter.mark {
        Some(MeterMark::Points(points)) => points,
        _ => &[],
    }
}

/// No point can be added.
fn full(meter: &Meter) -> bool {
    held_points(meter).len() >= METER_POINTS
}

/// The points shown, each with its reading once read: the held ones, then the carried one,
/// which stands alone when it takes their place.
fn shown(meter: &Meter) -> Vec<(PagePoint, Option<&Values>)> {
    let held = match meter.carried {
        Some(carried) if !carried.add => &[],
        _ => held_points(meter),
    };
    let held = held.iter().enumerate();
    held.map(|(index, point)| (*point, meter.readings.get(index)))
        .chain(meter.carried.map(|carried| (carried.point, None)))
        .collect()
}

/// The area shown: the held one while no point is carried.
fn shown_area(meter: &Meter) -> Option<Rect> {
    match meter.mark {
        Some(MeterMark::Area {
            page,
            left,
            bottom,
            right,
            top,
        }) if meter.carried.is_none() => Some(Rect {
            page,
            left,
            bottom,
            right,
            top,
        }),
        _ => None,
    }
}

/// The point of the page's default user space under a point of the surface, none off the stage
/// (`View::user_point`).
fn user_point(shows: &Shows, at: [f64; 2]) -> Option<PagePoint> {
    let [left, top, right, bottom] = shows.stage;
    let [x, y] = shows.shown(at);
    if !(left..=right).contains(&x) || !(top..=bottom).contains(&y) {
        return None;
    }
    let [x, y] = apply(invert(shows.device?)?, [x, y]);
    Some(PagePoint {
        page: shows.page,
        x,
        y,
    })
}

/// Whether the surface point `at` is of the area.
fn in_area(shows: &Shows, at: [f64; 2]) -> bool {
    (at.iter().zip(shows.area)).all(|(at, end)| (0.0..=end).contains(at))
}

/// Where a point of the page shows on the surface, logical pixels.
fn on_surface(shows: &Shows, point: PagePoint) -> Option<[f64; 2]> {
    if point.page != shows.page {
        return None;
    }
    Some(shows.surface(apply(shows.device?, [point.x, point.y])))
}

/// A point's cross at `at` of the surface and its number's disk beside it: right of and
/// above it, or left or below where the surface, `width` wide, ends within [`NEAR`].
fn cross_and_number(width: f64, at: [f64; 2], n: u16, out: &mut Vec<Mark>) {
    let [x, y] = at;
    let half = CROSS / 2.0;
    let mut push = |shape: Shape| {
        out.push(Mark {
            space: Space::Surface,
            shape,
            style: Style::Measure,
        });
    };
    push(Shape::Line([x - half, y], [x + half, y]));
    push(Shape::Line([x, y - half], [x, y + half]));
    let right = x + NEAR <= width;
    let above = y - NEAR >= 0.0;
    push(Shape::Number {
        at: [
            if right { x + DISK } else { x - DISK },
            if above { y - DISK } else { y + DISK },
        ],
        n,
    });
}

/// A rectangle mark of the page by two corners.
fn rectangle(page: usize, a: [f64; 2], b: [f64; 2]) -> Mark {
    Mark {
        space: Space::Page(page),
        shape: Shape::Rectangle {
            left: a[0].min(b[0]),
            bottom: a[1].min(b[1]),
            right: a[0].max(b[0]),
            top: a[1].max(b[1]),
        },
        style: Style::Measure,
    }
}

impl Inkspector {
    pub fn new() -> Inkspector {
        Inkspector::default()
    }

    /// The area's press in progress in `window`.
    fn area(&self, window: u64, meter: &Meter) -> Option<AreaPress> {
        let press = self.presses.get(&window).copied();
        press.filter(|press| press.epoch == meter.epoch)
    }

    /// Keeps `press` as the window's, or none.
    fn keep(&mut self, window: u64, press: Option<AreaPress>) {
        match press {
            Some(press) => self.presses.insert(window, press),
            None => self.presses.remove(&window),
        };
    }

    fn pointer(
        &mut self,
        reach: &mut dyn Reach,
        window: u64,
        e: &PointerEvent,
    ) -> Result<Reply, Failure> {
        // View's wheel, as the Hand's.
        if matches!(e.kind, PointerKind::Wheel { .. }) {
            return Ok(Reply::Ignored);
        }
        // An event of the pointer elsewhere forgets the arrows' place.
        if self
            .nudged
            .get(&window)
            .is_some_and(|(at, _)| *at != e.surface)
        {
            self.nudged.remove(&window);
        }
        let Some(meter) = meter(reach, window)? else {
            return Ok(Reply::Ignored);
        };
        let mut press = self.area(window, &meter);
        let primary = e.button == Some(PointerButton::Primary);
        let secondary = e.button == Some(PointerButton::Secondary);
        let reply = match e.kind {
            // The right button takes back what Escape does, whatever the modifiers.
            PointerKind::Down if secondary => back(&meter, &mut press, true),
            PointerKind::Down if primary => match e.page {
                None => Reply::Ignored,
                Some(page) => match meter.mode {
                    // Refused, and the refusal tells why.
                    MeterMode::Points if e.mods.shift && full(&meter) => point_run(page, true),
                    MeterMode::Points => live_run(page, e.mods.shift),
                    MeterMode::Area => {
                        press = Some(AreaPress {
                            from: e.surface,
                            start: page,
                            last: page,
                            epoch: meter.epoch,
                        });
                        Reply::Handled
                    }
                },
            },
            PointerKind::Move => match (meter.carried, &mut press) {
                (Some(carried), _) => match e.page {
                    Some(page) => live_run(page, carried.add),
                    None => Reply::Handled,
                },
                (None, Some(press)) => {
                    press.moved(&copies(reach, window)?, e.page);
                    Reply::Handled
                }
                (None, None) => Reply::Ignored,
            },
            PointerKind::Up if primary => match (meter.carried, press.take()) {
                (Some(carried), _) => point_run(e.page.unwrap_or(carried.point), carried.add),
                (None, Some(press)) => {
                    let nudged = self.nudged.get(&window).copied();
                    match press.released(&copies(reach, window)?, e.surface, e.page, nudged) {
                        Some(settings) => Reply::Run(run(METER_AREA, settings)),
                        None => Reply::Handled,
                    }
                }
                (None, None) => Reply::Ignored,
            },
            PointerKind::Nudge { dx, dy, takes } => {
                let shift = meter.mode == MeterMode::Points && e.mods.shift;
                let taking = takes && meter.carried.is_none() && press.is_none() && !shift;
                self.nudge(reach, window, e, &meter, taking, (dx, dy))?
            }
            PointerKind::Leave => match (meter.carried, press.take()) {
                (Some(_), _) => drop_run(),
                (None, Some(_)) => Reply::Handled,
                (None, None) => Reply::Ignored,
            },
            _ => Reply::Ignored,
        };
        self.keep(window, press);
        Ok(reply)
    }

    /// An arrow's step while the deeper zoom shows the point: with `taking`, the held
    /// point within [`TAKE`] of the pointer, else the held area's corner within it, goes by
    /// (dx, dy) from its own place; else the pointer goes alone.
    fn nudge(
        &mut self,
        reach: &mut dyn Reach,
        window: u64,
        e: &PointerEvent,
        meter: &Meter,
        taking: bool,
        (dx, dy): (f64, f64),
    ) -> Result<Reply, Failure> {
        let step = dx.abs().max(dy.abs());
        let shows = if taking { shows(reach, window)? } else { None };
        let near = |at: [f64; 2]| (at[0] - e.surface[0]).hypot(at[1] - e.surface[1]);
        // The held point within reach, the nearest, of equals the later.
        let point = shows.as_ref().and_then(|shows| {
            let held = held_points(meter).iter().enumerate().rev();
            held.filter_map(|(n, &point)| Some((n + 1, on_surface(shows, point)?)))
                .filter(|&(_, at)| near(at) <= TAKE)
                .min_by(|a, b| near(a.1).total_cmp(&near(b.1)))
        });
        if let (Some(shows), Some((place, [x, y]))) = (&shows, point) {
            let at = [x + dx, y + dy];
            let Some(to) = user_point(shows, at).filter(|_| in_area(shows, at)) else {
                return Ok(Reply::Handled);
            };
            self.nudged.insert(window, (at, step));
            let settings = json!({ "page": to.page, "x": to.x, "y": to.y, "place": place });
            return Ok(Reply::Nudged {
                at,
                run: Some(run(METER_POINT, settings)),
            });
        }
        // Else the held area's corner within reach, with the opposite one.
        let corner = shows.as_ref().and_then(|shows| {
            let Some(MeterMark::Area {
                page,
                left,
                bottom,
                right,
                top,
            }) = meter.mark
            else {
                return None;
            };
            let corners = [
                (left, bottom, right, top),
                (right, bottom, left, top),
                (left, top, right, bottom),
                (right, top, left, bottom),
            ];
            corners
                .into_iter()
                .rev()
                .filter_map(|(x, y, ox, oy)| {
                    let at = on_surface(shows, PagePoint { page, x, y })?;
                    Some((PagePoint { page, x: ox, y: oy }, at))
                })
                .filter(|&(_, at)| near(at) <= TAKE)
                .min_by(|a, b| near(a.1).total_cmp(&near(b.1)))
        });
        let (Some(shows), Some((opposite, [x, y]))) = (&shows, corner) else {
            let at = [e.surface[0] + dx, e.surface[1] + dy];
            self.nudged.insert(window, (at, step));
            return Ok(Reply::Ignored);
        };
        let place = [x + dx, y + dy];
        let Some(to) = user_point(shows, place) else {
            return Ok(Reply::Handled);
        };
        // Kept in the copy of the opposite corner: an area stops at the seam.
        let kept = copies(reach, window)?.in_copy_of(opposite, to);
        let at = if kept == to {
            Some(place)
        } else {
            on_surface(shows, kept)
        };
        let Some(at) = at.filter(|&at| in_area(shows, at)) else {
            return Ok(Reply::Handled);
        };
        self.nudged.insert(window, (at, step));
        let settings = json!({
            "page": opposite.page,
            "left": opposite.x,
            "bottom": opposite.y,
            "right": kept.x,
            "top": kept.y,
        });
        Ok(Reply::Nudged {
            at,
            run: Some(run(METER_AREA, settings)),
        })
    }

    fn key(&mut self, reach: &mut dyn Reach, window: u64, e: &KeyEvent) -> Result<Reply, Failure> {
        if e.key != "Escape" {
            return Ok(Reply::Ignored);
        }
        let Some(meter) = meter(reach, window)? else {
            return Ok(Reply::Ignored);
        };
        let mut press = self.area(window, &meter);
        let plain = !(e.mods.primary || e.mods.alt || e.mods.shift || e.mods.control);
        let reply = back(&meter, &mut press, plain);
        self.keep(window, press);
        Ok(reply)
    }

    /// The carried point and an area's moving corner stay where they are while the pointer is off
    /// the page; a press that would be refused puts nothing.
    fn aim(&self, reach: &mut dyn Reach, window: u64) -> Result<Aim, Failure> {
        let Some(shows) = shows(reach, window)? else {
            return Ok(Aim::Away);
        };
        let (Some((at, mods)), Some(meter)) = (shows.pointer, meter(reach, window)?) else {
            return Ok(Aim::Away);
        };
        let under = user_point(&shows, at);
        let point = if let Some(carried) = meter.carried {
            Some(under.unwrap_or(carried.point))
        } else if let Some(press) = self.area(window, &meter) {
            let copies = Copies {
                device: shows.device,
                stage: stage(reach, window)?,
            };
            let corner = under.map(|point| copies.in_copy_of(press.start, point));
            Some(corner.unwrap_or(press.last))
        } else {
            let refused = meter.mode == MeterMode::Points && mods.shift && full(&meter);
            under.filter(|_| !refused)
        };
        Ok(point.map_or(Aim::Away, |point| Aim::At { point, line: None }))
    }

    fn overlay(&self, reach: &mut dyn Reach, window: u64) -> Result<Vec<Mark>, Failure> {
        let mut out = Vec::new();
        let Some(meter) = meter(reach, window)? else {
            return Ok(out);
        };
        let shows = shows(reach, window)?;
        if let Some(r) = shown_area(&meter) {
            out.push(rectangle(r.page, [r.left, r.bottom], [r.right, r.top]));
        }
        if let Some(shows) = &shows {
            for (n, (point, _)) in (1..).zip(shown(&meter)) {
                if let Some(at) = on_surface(shows, point) {
                    cross_and_number(shows.area[0], at, n, &mut out);
                }
            }
        }
        if let Some(AreaPress { start, last, .. }) = self.area(window, &meter)
            && (start.x, start.y) != (last.x, last.y)
        {
            out.push(rectangle(start.page, [start.x, start.y], [last.x, last.y]));
        }
        Ok(out)
    }

    fn options(&self, reach: &mut dyn Reach, window: u64) -> Result<Content, Failure> {
        let mode = meter(reach, window)?.map_or(MeterMode::Points, |meter| meter.mode);
        let option = |mode: &str, label: &str| {
            (
                Text::Key(label.to_string()),
                run(METER_MODE, json!({ "mode": mode })),
            )
        };
        let (chosen, hint) = match mode {
            MeterMode::Points => (0, "meter-hint"),
            MeterMode::Area => (1, "meter-hint-area"),
        };
        let hint = match reach.ask(Query::Hint {
            tool: METER.to_string(),
            key: hint.to_string(),
        })? {
            Answer::Text(text) => text,
            _ => return Err(out_of_place("hint")),
        };
        Ok(Content::List(vec![
            Content::Choice {
                label: Text::Key("meter-mode".to_string()),
                options: vec![
                    option("points", "meter-mode-points"),
                    option("area", "meter-mode-area"),
                ],
                chosen: Some(chosen),
            },
            Content::Label(hint),
        ]))
    }
}

/// Takes back one thing: a point carried, else an area's press, else, `clears`, all that is
/// held.
fn back(meter: &Meter, press: &mut Option<AreaPress>, clears: bool) -> Reply {
    if meter.carried.is_some() {
        return drop_run();
    }
    if press.take().is_some() {
        return Reply::Handled;
    }
    if clears && meter.mark.is_some() {
        Reply::Run(run(METER_CLEAR, json!({})))
    } else {
        Reply::Ignored
    }
}

impl Guest for Inkspector {
    fn declare(&self) -> Declaration {
        Declaration {
            about: About {
                id: METER.to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                author: "ifPDF View".to_string(),
                name: "tool-view-meter".to_string(),
                about: "extension-view-meter-about".to_string(),
            },
            tools: vec![ToolDecl {
                id: METER.to_string(),
                chord: None,
                icon: Icon(METER_ICON.to_string()),
                toolbar: Some(ToolbarPlace {
                    group: MEASURE_GROUP,
                    order: 0,
                    apart: false,
                    yields: 0,
                }),
                shape: PointerShape::Eyedropper,
                aim: true,
                twice: None,
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn handle(&mut self, reach: &mut dyn Reach, request: Request) -> Result<Response, Failure> {
        match request {
            Request::Run { command, .. } => Err(Failure::new("extension.failed")
                .arg("id", METER)
                .arg("reason", format!("no command `{command}`"))),
            Request::Pointer { window, event, .. } => {
                Ok(Response::Reply(self.pointer(reach, window, &event)?))
            }
            Request::Key { window, event, .. } => {
                Ok(Response::Reply(self.key(reach, window, &event)?))
            }
            Request::Shape { window, .. } => Ok(Response::Shape(
                match meter(reach, window)?.map(|meter| meter.mode) {
                    Some(MeterMode::Area) => PointerShape::EyedropperArea,
                    _ => PointerShape::Eyedropper,
                },
            )),
            Request::Aim { window, .. } => Ok(Response::Aim(self.aim(reach, window)?)),
            Request::Overlay { window, .. } => Ok(Response::Marks(self.overlay(reach, window)?)),
            Request::Options { window, .. } => {
                Ok(Response::Content(Some(self.options(reach, window)?)))
            }
            Request::Popup { window, .. } => Ok(Response::Popup(popup::popup(reach, window)?)),
            Request::Menu { .. } => Ok(Response::Menu(None)),
            Request::Tags { .. } => Ok(Response::Tags(Vec::new())),
            Request::Closed { window } => {
                self.presses.remove(&window);
                Ok(Response::Done)
            }
            // A new document, page or frame raises View's meter epoch, which ends a press; an
            // area read is shown at the next draw. Nothing else is the Inkspector's.
            _ => Ok(Response::Done),
        }
    }
}
