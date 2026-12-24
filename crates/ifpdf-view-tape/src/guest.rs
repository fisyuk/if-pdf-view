//! The Tape Measure as a guest of View's interface:
//! a line held between two points of the shown page, its
//! readings, the commands `tape.*` and the tool that draws and moves the line. Its state lives
//! here, by window number; View tells it of a window's new document, page, frame and closing.

use std::collections::BTreeMap;

use ifpdf_view_extension::{
    About, Aim, Answer, CommandDecl, Content, Declaration, Failure, Guest, Icon, Invocation,
    KeyEvent, Mark, Mods, PagePoint, PointerButton, PointerEvent, PointerKind, PointerShape, Query,
    Reach, Reply, Request, Response, Shape, Shows, Space, Style, Text, ToolDecl, ToolbarPlace,
    Unit, apply, invert, length,
};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Measure, angle_text, end_point, inside, measure, on_grid};

/// The tool's id, and the extension's.
pub const TAPE: &str = "view.tape";
pub const TAPE_SET: &str = "tape.set";
pub const TAPE_CLEAR: &str = "tape.clear";
pub const TAPE_SHOW: &str = "tape.show";
/// The toolbar's group Measure, View's own number of it (held equal in View).
pub const MEASURE_GROUP: u16 = 2;

/// The tool's icon: a ruler laid at 45° with three ticks on its upper edge, the middle one the
/// longest.
pub const TAPE_ICON: &str = "M2 17L17 2L22 7L7 22ZM6 13L8 15M9.5 9.5L12.5 12.5M13 6L15 8";
/// A press and release at most this far apart (logical pixels) are a click.
const CLICK: f64 = 3.0;
/// A press at most this far (logical pixels) from a held end's place grabs that end.
const GRAB: f64 = 6.0;
/// The side of an end's handle, logical pixels.
const HANDLE: f64 = 7.0;

/// A held line, its ends in the default user space of one page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TapeLine {
    pub from: PagePoint,
    pub to: PagePoint,
}

/// A window's tape measure: the held line, the label's three flags (kept while the window
/// lives) and `epoch`, raised wherever `held` is cleared: an opening, a page change, a new frame,
/// `tape.clear`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct TapeState {
    held: Option<TapeLine>,
    sizes: bool,
    ends: bool,
    clockwise: bool,
    epoch: u64,
}

/// A window's state: the tape's and its tool's.
#[derive(Default)]
struct Window {
    tape: TapeState,
    tool: TapeMeasure,
}

/// The Tape Measure, View's built-in extension `view.tape`.
#[derive(Default)]
pub struct Tape {
    windows: BTreeMap<u64, Window>,
}

/// The settings of a command that takes none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoSettings {}

/// The output of a command that gives none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct NoOutput {}

/// The settings of `tape.set`: a page and the line's two ends in its default user space.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetSettings {
    /// The page, from 1.
    pub page: usize,
    pub from_x: f64,
    pub from_y: f64,
    pub to_x: f64,
    pub to_y: f64,
}

/// The settings of `tape.show`: the flags given are set, the others kept.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShowSettings {
    /// The width and height line.
    pub sizes: Option<bool>,
    /// The From and To lines.
    pub ends: Option<bool>,
    /// The angle counted clockwise.
    pub clockwise: Option<bool>,
}

/// The output of `tape.set`: the line's [`Measure`]; an empty object where it changed nothing
/// (no window or no document).
#[derive(Serialize, JsonSchema)]
pub struct SetOutput {
    #[serde(flatten)]
    pub measure: Option<Measure>,
}

fn schema<T: JsonSchema>() -> Value {
    schemars::schema_for!(T).to_value()
}

fn command<S: JsonSchema, O: JsonSchema>(id: &str) -> CommandDecl {
    CommandDecl {
        id: id.to_string(),
        settings: schema::<S>(),
        output: schema::<O>(),
        menu: None,
        chord: None,
        toolbar: None,
        mcp: false,
        ..Default::default()
    }
}

/// The settings of `id`, refused as View refuses a command's settings.
fn settings<S: DeserializeOwned>(id: &str, value: Value) -> Result<S, Failure> {
    serde_json::from_value(value).map_err(|error| settings_error(id, error))
}

fn settings_error(id: &str, reason: impl std::fmt::Display) -> Failure {
    Failure::new("command.settings")
        .arg("id", id)
        .arg("reason", reason)
}

/// View's answer was not the one its query takes.
fn out_of_place(query: &str) -> Failure {
    Failure::new("extension.failed")
        .arg("id", TAPE)
        .arg("reason", format!("an answer out of place to `{query}`"))
}

/// What the window shows, `None` with no document.
fn shows(reach: &mut dyn Reach, window: u64) -> Result<Option<Shows>, Failure> {
    match reach.ask(Query::Shows { window })? {
        Answer::Shows(shows) => Ok(shows),
        _ => Err(out_of_place("shows")),
    }
}

fn unit(reach: &mut dyn Reach) -> Result<Unit, Failure> {
    match reach.ask(Query::Unit)? {
        Answer::Unit(unit) => Ok(unit),
        _ => Err(out_of_place("unit")),
    }
}

fn output(value: impl Serialize) -> Result<Response, Failure> {
    let value = serde_json::to_value(value).map_err(|error| {
        Failure::new("command.output")
            .arg("id", TAPE)
            .arg("reason", error)
    })?;
    Ok(Response::Output(value))
}

fn run(id: &str, settings: Value) -> Invocation {
    Invocation {
        id: id.to_string(),
        settings,
    }
}

use ifpdf_view_guests::units::in_unit;

/// The label's lines: the distance and the angle, then the width and height and the ends
/// as the flags ask, in `unit`; the angle counted clockwise when `clockwise`.
pub fn label_lines(m: &Measure, unit: Unit, [sizes, ends, clockwise]: [bool; 3]) -> Vec<Text> {
    let length = |v: f64| length(v, unit);
    let mut lines = vec![
        in_unit("tape-distance", unit, vec![("d", length(m.distance))]),
        Text::message("tape-angle", vec![("a", angle_text(m.angle, clockwise))]),
    ];
    if sizes {
        lines.push(in_unit(
            "tape-size",
            unit,
            vec![("w", length(m.width)), ("h", length(m.height))],
        ));
    }
    if ends {
        for (id, [x, y]) in [("tape-from", m.from), ("tape-to", m.to)] {
            lines.push(in_unit(id, unit, vec![("x", length(x)), ("y", length(y))]));
        }
    }
    lines
}

/// What a window shows, read as View's own maps read it (by the matrices of [`Shows`]), with the
/// window's tape.
struct Sight<'a> {
    shows: Shows,
    tape: &'a TapeState,
}

impl Sight<'_> {
    fn page(&self) -> usize {
        self.shows.page
    }

    /// The shown point under a point of the surface.
    fn page_point(&self, at: [f64; 2]) -> Option<[f64; 2]> {
        Some(self.shows.shown(at))
    }

    /// The point of the surface a shown point stands at.
    fn area_point(&self, s: [f64; 2]) -> Option<[f64; 2]> {
        Some(self.shows.surface(s))
    }

    /// A point of the page's default user space as shown; `None` while the boxes are not read.
    fn shown_point(&self, x: f64, y: f64) -> Option<[f64; 2]> {
        Some(apply(self.shows.device?, [x, y]))
    }

    fn stage(&self) -> Option<[f64; 4]> {
        Some(self.shows.stage)
    }

    /// The page's device matrix and the stage: the line's readings' frame.
    fn frame(&self) -> Option<([f64; 6], [f64; 4])> {
        Some((self.shows.device?, self.shows.stage))
    }

    /// The page point of a shown point `s`, clamped to the stage ([`end_point`]).
    fn end_of(&self, s: [f64; 2]) -> Option<PagePoint> {
        let [x, y] = end_point(self.shows.device?, self.shows.stage, s)?;
        Some(PagePoint {
            page: self.page(),
            x,
            y,
        })
    }

    /// The point of the page's default user space under a point of the surface, `None` off the
    /// stage.
    fn user_point(&self, at: [f64; 2]) -> Option<PagePoint> {
        let [left, top, right, bottom] = self.shows.stage;
        let [x, y] = self.page_point(at)?;
        if !(left..=right).contains(&x) || !(top..=bottom).contains(&y) {
            return None;
        }
        let [ux, uy] = apply(invert(self.shows.device?)?, [x, y]);
        Some(PagePoint {
            page: self.page(),
            x: ux,
            y: uy,
        })
    }

    /// The pointer's last place on the surface and its modifiers.
    fn pointer_at(&self) -> Option<([f64; 2], Mods)> {
        self.shows.pointer
    }

    /// The pointer's point over the shown page.
    fn pointer(&self) -> Option<PagePoint> {
        self.user_point(self.shows.pointer?.0)
    }
}

impl Tape {
    pub fn new() -> Tape {
        Tape::default()
    }

    /// `tape.set`: holds the line and gives its readings. The page is the shown one; an end the
    /// stage does not hold is `tape.outside`; a window with no document changes nothing.
    fn set(
        &mut self,
        reach: &mut dyn Reach,
        window: u64,
        s: SetSettings,
    ) -> Result<Option<Measure>, Failure> {
        let Some(shows) = shows(reach, window)? else {
            return Ok(None);
        };
        if s.page == 0 || s.page > shows.pages {
            return Err(settings_error(
                TAPE_SET,
                format!("page is 1–{}", shows.pages),
            ));
        }
        if s.page != shows.page {
            return Err(settings_error(
                TAPE_SET,
                format!("page is the page shown, {}", shows.page),
            ));
        }
        // Until the shown page's boxes are read there is no box to hold an end, so every end is
        // outside it: `tape.outside`, not a separate error, as `inside` would give for any end.
        let Some(device) = shows.device else {
            return Err(Failure::new("tape.outside"));
        };
        let stage = shows.stage;
        let (from, to) = ([s.from_x, s.from_y], [s.to_x, s.to_y]);
        if !inside(device, stage, from) || !inside(device, stage, to) {
            return Err(Failure::new("tape.outside"));
        }
        let point = |[x, y]: [f64; 2]| PagePoint { page: s.page, x, y };
        let line = TapeLine {
            from: point(from),
            to: point(to),
        };
        self.windows.entry(window).or_default().tape.held = Some(line);
        Ok(Some(measure(device, stage, line.from, line.to)))
    }

    fn command(
        &mut self,
        reach: &mut dyn Reach,
        window: Option<u64>,
        id: &str,
        value: Value,
    ) -> Result<Response, Failure> {
        match id {
            TAPE_SET => {
                let s: SetSettings = settings(id, value)?;
                let measure = match window {
                    Some(window) => self.set(reach, window, s)?,
                    None => None,
                };
                output(SetOutput { measure })
            }
            TAPE_CLEAR => {
                let NoSettings {} = settings(id, value)?;
                if let Some(window) = window
                    && shows(reach, window)?.is_some()
                {
                    let tape = &mut self.windows.entry(window).or_default().tape;
                    tape.held = None;
                    tape.epoch += 1;
                }
                output(NoOutput {})
            }
            TAPE_SHOW => {
                let s: ShowSettings = settings(id, value)?;
                if let Some(window) = window {
                    let tape = &mut self.windows.entry(window).or_default().tape;
                    tape.sizes = s.sizes.unwrap_or(tape.sizes);
                    tape.ends = s.ends.unwrap_or(tape.ends);
                    tape.clockwise = s.clockwise.unwrap_or(tape.clockwise);
                }
                output(NoOutput {})
            }
            _ => Err(Failure::new("extension.failed")
                .arg("id", TAPE)
                .arg("reason", format!("no command `{id}`"))),
        }
    }

    /// The held line goes and a line in progress ends: a new document or page.
    fn cleared(&mut self, window: u64) {
        if let Some(Window { tape, .. }) = self.windows.get_mut(&window) {
            tape.held = None;
            tape.epoch += 1;
        }
    }

    /// A new frame of the repeat: a line with an end off what is shown now measures nothing, and
    /// a line in progress ends.
    fn restaged(&mut self, reach: &mut dyn Reach, window: u64) -> Result<(), Failure> {
        let Some(Window { tape, .. }) = self.windows.get_mut(&window) else {
            return Ok(());
        };
        if let Some(Shows {
            device: Some(device),
            stage,
            ..
        }) = shows(reach, window)?
        {
            let off = |end: PagePoint| !inside(device, stage, [end.x, end.y]);
            if tape.held.is_some_and(|line| off(line.from) || off(line.to)) {
                tape.held = None;
            }
        }
        tape.epoch += 1;
        Ok(())
    }
}

impl Guest for Tape {
    fn declare(&self) -> Declaration {
        Declaration {
            about: About {
                id: TAPE.to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                author: "ifPDF View".to_string(),
                name: "tool-view-tape".to_string(),
                about: "extension-view-tape-about".to_string(),
            },
            commands: vec![
                CommandDecl {
                    refused_waiting: true,
                    ..command::<SetSettings, SetOutput>(TAPE_SET)
                },
                command::<NoSettings, NoOutput>(TAPE_CLEAR),
                command::<ShowSettings, NoOutput>(TAPE_SHOW),
            ],
            tools: vec![ToolDecl {
                id: TAPE.to_string(),
                chord: None,
                icon: Icon(TAPE_ICON.to_string()),
                toolbar: Some(ToolbarPlace {
                    group: MEASURE_GROUP,
                    order: 1,
                    apart: false,
                    yields: 0,
                }),
                shape: PointerShape::Cross,
                aim: true,
                twice: None,
                ..Default::default()
            }],
            texts: Vec::new(),
            ..Default::default()
        }
    }

    fn handle(&mut self, reach: &mut dyn Reach, request: Request) -> Result<Response, Failure> {
        match request {
            Request::Run {
                window,
                command,
                settings,
            } => self.command(reach, window, &command, settings),
            Request::Pointer { window, event, .. } => {
                let shows = shows(reach, window)?;
                let Window { tape, tool } = self.windows.entry(window).or_default();
                let view = shows.map(|shows| Sight { shows, tape });
                Ok(Response::Reply(tool.pointer(view.as_ref(), &event)))
            }
            Request::Key { window, event, .. } => {
                let shows = shows(reach, window)?;
                let Window { tape, tool } = self.windows.entry(window).or_default();
                let view = shows.map(|shows| Sight { shows, tape });
                Ok(Response::Reply(tool.key(view.as_ref(), &event)))
            }
            Request::Shape { window, .. } => {
                let shows = shows(reach, window)?;
                let Window { tape, tool } = self.windows.entry(window).or_default();
                let view = shows.map(|shows| Sight { shows, tape });
                Ok(Response::Shape(tool.shape(view.as_ref())))
            }
            Request::Aim { window, .. } => {
                let shows = shows(reach, window)?;
                let Window { tape, tool } = self.windows.entry(window).or_default();
                let view = shows.map(|shows| Sight { shows, tape });
                let aim = (view.and_then(|view| tool.aimed(&view)))
                    .map_or(Aim::Away, |point| Aim::At { point, line: None });
                Ok(Response::Aim(aim))
            }
            Request::Overlay { window, .. } => {
                let Some(shows) = shows(reach, window)? else {
                    return Ok(Response::Marks(Vec::new()));
                };
                let in_hand = match reach.ask(Query::Tool { window })? {
                    Answer::Tool(tool) => tool.is_none_or(|id| id == TAPE),
                    _ => return Err(out_of_place("tool")),
                };
                let unit = unit(reach)?;
                let Window { tape, tool } = self.windows.entry(window).or_default();
                let view = Sight { shows, tape };
                Ok(Response::Marks(tool.overlay(&view, in_hand, unit)))
            }
            Request::Options { window, .. } => {
                let hint = match reach.ask(Query::Hint {
                    tool: TAPE.to_string(),
                    key: "tape-hint".to_string(),
                })? {
                    Answer::Text(text) => text,
                    _ => return Err(out_of_place("hint")),
                };
                let tape = self.windows.entry(window).or_default().tape;
                let toggle = |label: &str, on: bool, setting: &str| Content::Toggle {
                    label: Text::Key(label.to_string()),
                    on,
                    run: run(TAPE_SHOW, json!({ setting: !on })),
                    enabled: true,
                };
                Ok(Response::Content(Some(Content::List(vec![
                    Content::Label(hint),
                    toggle("tape-sizes", tape.sizes, "sizes"),
                    toggle("tape-ends", tape.ends, "ends"),
                    toggle("tape-clockwise", tape.clockwise, "clockwise"),
                ]))))
            }
            Request::Opened { window } | Request::Page { window } => {
                self.cleared(window);
                Ok(Response::Done)
            }
            Request::Frame { window } => {
                self.restaged(reach, window)?;
                Ok(Response::Done)
            }
            Request::Closed { window } => {
                self.windows.remove(&window);
                Ok(Response::Done)
            }
            // The Window asks the tool in hand for both at every frame; the tape has neither,
            // and a `Done` there would stop it.
            Request::Popup { .. } => Ok(Response::Popup(None)),
            Request::Tags { .. } => Ok(Response::Tags(Vec::new())),
            // The requests of what the tape does not hold: nothing to do.
            _ => Ok(Response::Done),
        }
    }
}

/// What a press does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    /// A new line from the press.
    New,
    /// Moves an end of the held line.
    Grab,
    /// The second click of a line begun by a click.
    Second,
    /// Moves the first end of a line in progress: the end follows the
    /// pointer, Shift has no other end to keep to, and the release goes back to Following.
    First,
    /// Carries the held line whole, by the right button: `line` as it stood at the press, `taken`
    /// the shown point it was taken at.
    Whole { line: TapeLine, taken: [f64; 2] },
}

/// The tool's state besides Idle.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Doing {
    /// A button is down, the secondary one when `right`; `press` its surface point, for the
    /// click test only.
    Pressed {
        press: [f64; 2],
        how: How,
        right: bool,
    },
    /// A first click made; the end follows the pointer.
    Following,
}

/// The Tape Measure: drag, or click both ends; a held end is moved by dragging it, the held
/// line whole by dragging it with the right button; Shift keeps steps of 45°; Escape cancels the
/// line in progress, else clears the held one.
#[derive(Default)]
struct TapeMeasure {
    doing: Option<Doing>,
    /// The tape's epoch at the press.
    epoch: u64,
    /// The fixed end, a page point.
    fixed: Option<PagePoint>,
    /// The moving end: the pointer's last surface point and whether Shift was held at it.
    moving: Option<([f64; 2], bool)>,
    /// The moving end is the line's start (a grabbed `from`).
    swapped: bool,
    /// The last arrow's place, surface points, and its step.
    nudged: Option<([f64; 2], f64)>,
}

/// The nearest of the eight rays of k · 45° from `f` to `p`, in shown points, y down: the end
/// `f + t · u`, `t = (p − f) · u`, cut to keep the end inside the stage.
fn on_ray(f: [f64; 2], p: [f64; 2], [left, top, right, bottom]: [f64; 4]) -> [f64; 2] {
    let r = std::f64::consts::FRAC_1_SQRT_2;
    let rays = [
        [1.0, 0.0],
        [r, -r],
        [0.0, -1.0],
        [-r, -r],
        [-1.0, 0.0],
        [-r, r],
        [0.0, 1.0],
        [r, r],
    ];
    let d = [p[0] - f[0], p[1] - f[1]];
    let along = |u: [f64; 2]| d[0] * u[0] + d[1] * u[1];
    let mut best = rays[0];
    for u in rays {
        if along(u) > along(best) {
            best = u;
        }
    }
    let mut t = along(best);
    let sides = [(left, right), (top, bottom)];
    for ((u, f), (low, high)) in best.into_iter().zip(f).zip(sides) {
        if u > 0.0 {
            t = t.min((high - f) / u);
        } else if u < 0.0 {
            t = t.min((f - low) / -u);
        }
    }
    let t = t.max(0.0);
    [f[0] + t * best[0], f[1] + t * best[1]]
}

impl TapeMeasure {
    fn idle(&mut self) {
        self.doing = None;
        self.fixed = None;
        self.moving = None;
        self.swapped = false;
    }

    /// A line in progress whose epoch is not the tape's (an opening, a page change or a new frame
    /// since) ends.
    fn check_epoch(&mut self, view: Option<&Sight>) {
        if self.doing.is_some() && view.is_none_or(|view| view.tape.epoch != self.epoch) {
            self.idle();
        }
    }

    /// The moving end through the current view.
    fn moving_end(&self, view: &Sight) -> Option<PagePoint> {
        TapeMeasure::end_at(view, self.fixed, self.moving?)
    }

    /// The end the pointer at `at` gives, with Shift by its ray from `fixed`.
    fn end_at(
        view: &Sight,
        fixed: Option<PagePoint>,
        (at, shift): ([f64; 2], bool),
    ) -> Option<PagePoint> {
        let p = view.page_point(at)?;
        let s = if shift {
            let fixed = fixed?;
            let f = view.shown_point(fixed.x, fixed.y)?;
            on_ray(f, p, view.stage()?)
        } else {
            p
        };
        view.end_of(s)
    }

    /// The first end of a line in progress is being moved (`How::First`).
    fn moving_first(&self) -> bool {
        matches!(
            self.doing,
            Some(Doing::Pressed {
                how: How::First,
                ..
            })
        )
    }

    /// The held line is being carried whole (`How::Whole`).
    fn carrying(&self) -> bool {
        matches!(
            self.doing,
            Some(Doing::Pressed {
                how: How::Whole { .. },
                ..
            })
        )
    }

    /// `line` carried whole by the pointer's way in the page since `taken`; with Shift by the
    /// larger of its two parts alone. It stops where an end meets the stage's edge. Both ends move
    /// by one vector of whole steps of [`crate::GRID`], so every reading of the length and the
    /// angle stays the same to the last bit.
    fn carried(
        view: &Sight,
        (at, shift): ([f64; 2], bool),
        line: TapeLine,
        taken: [f64; 2],
    ) -> Option<TapeLine> {
        let [x, y] = view.page_point(at)?;
        let (device, stage) = view.frame()?;
        let [left, top, right, bottom] = stage;
        let (mut dx, mut dy) = (x - taken[0], y - taken[1]);
        if shift && dx.abs() >= dy.abs() {
            dy = 0.0;
        } else if shift {
            dx = 0.0;
        }
        let Measure { from, to, .. } = measure(device, stage, line.from, line.to);
        let cut = |by: f64, a: f64, b: f64, least: f64, most: f64| {
            on_grid(by.min(most - a.max(b)).max(least - a.min(b)))
        };
        let dx = cut(dx, from[0], to[0], left, right);
        let dy = cut(dy, from[1], to[1], top, bottom);
        let moved = |[x, y]: [f64; 2]| view.end_of([x + dx, y + dy]);
        Some(TapeLine {
            from: moved(from)?,
            to: moved(to)?,
        })
    }

    /// The line in progress, in order, when there is one of the view's epoch, the held one carried
    /// whole included; none while its first end is being moved.
    fn in_progress(&self, view: &Sight) -> Option<TapeLine> {
        if self.doing.is_none() || view.tape.epoch != self.epoch || self.moving_first() {
            return None;
        }
        if let Some(Doing::Pressed {
            how: How::Whole { line, taken },
            ..
        }) = self.doing
        {
            return TapeMeasure::carried(view, self.moving?, line, taken);
        }
        let fixed = self.fixed?;
        let moving = self.moving_end(view)?;
        Some(if self.swapped {
            TapeLine {
                from: moving,
                to: fixed,
            }
        } else {
            TapeLine {
                from: fixed,
                to: moving,
            }
        })
    }

    /// The held line of the shown page.
    fn held(view: &Sight) -> Option<TapeLine> {
        view.tape.held.filter(|held| held.from.page == view.page())
    }

    /// A press while Idle: a grab of the nearer held end within `GRAB`, else a new line from
    /// the press; off the page nothing. A right press takes an end or the whole
    /// held line ([`takes_whole`]), and never begins one.
    fn press(&mut self, view: &Sight, e: &PointerEvent, at: [f64; 2], right: bool) -> Reply {
        let Some(page) = e.page else {
            return Reply::Ignored;
        };
        let held = TapeMeasure::held(view);
        let grab = held.and_then(|held| grabbed(view, held, at));
        let whole = held
            .filter(|held| right && takes_whole(view, *held, at, grab.is_some()))
            .zip(view.page_point(at));
        if right && grab.is_none() && whole.is_none() {
            return Reply::Ignored;
        }
        self.epoch = view.tape.epoch;
        self.moving = Some((at, e.mods.shift));
        let how = match (whole, grab) {
            (Some((line, taken)), _) => How::Whole { line, taken },
            (None, Some((other, swapped))) => {
                self.fixed = Some(other);
                self.swapped = swapped;
                How::Grab
            }
            (None, None) => {
                self.fixed = Some(page);
                self.swapped = false;
                How::New
            }
        };
        self.doing = Some(Doing::Pressed {
            press: at,
            how,
            right,
        });
        Reply::Handled
    }

    /// The release of the button that made Pressed.
    fn release(&mut self, view: &Sight, press: [f64; 2], how: How, at: [f64; 2]) -> Reply {
        let way = (at[0] - press[0]).hypot(at[1] - press[1]);
        // At the place an arrow brought a release is meant: no click's shake.
        let click = match self.nudged {
            Some((place, step)) if place == at => way < step / 2.0,
            _ => way <= CLICK,
        };
        match how {
            How::First => {
                // A right click on the first end changes nothing; a drag puts it at the
                // pointer. The line goes on following the pointer.
                if !click && let Some(first) = self.moving_end(view) {
                    self.fixed = Some(first);
                }
                self.doing = Some(Doing::Following);
                Reply::Handled
            }
            How::Grab | How::Whole { .. } if click => {
                self.idle();
                Reply::Handled
            }
            How::New if click => {
                self.doing = Some(Doing::Following);
                Reply::Handled
            }
            _ => {
                let line = self.in_progress(view);
                self.idle();
                match line {
                    Some(line) => Reply::Run(set(line)),
                    None => Reply::Handled,
                }
            }
        }
    }

    /// An arrow's step while the deeper zoom shows the point: idle and `takes`, the
    /// end a press at the pointer takes goes by (dx, dy) from its own place; else the pointer
    /// goes alone.
    fn nudge(
        &mut self,
        view: Option<&Sight>,
        e: &PointerEvent,
        (dx, dy, takes): (f64, f64, bool),
    ) -> Reply {
        let step = dx.abs().max(dy.abs());
        let taken = view
            .filter(|_| takes && self.doing.is_none())
            .and_then(|view| {
                let held = TapeMeasure::held(view)?;
                let (other, swapped) = grabbed(view, held, e.surface)?;
                let end = if swapped { held.from } else { held.to };
                Some((view, end, other, swapped))
            });
        let Some((view, end, other, swapped)) = taken else {
            self.nudged = Some(([e.surface[0] + dx, e.surface[1] + dy], step));
            return Reply::Ignored;
        };
        let moved = end_place(view, end)
            .map(|[x, y]| [x + dx, y + dy])
            .filter(|&place| view.user_point(place).is_some())
            .and_then(|place| TapeMeasure::end_at(view, Some(other), (place, e.mods.shift)))
            .and_then(|end| Some((end, end_place(view, end)?)))
            .filter(|(_, at)| (0..2).all(|i| (0.0..=view.shows.area[i]).contains(&at[i])));
        let Some((end, at)) = moved else {
            return Reply::Handled;
        };
        self.nudged = Some((at, step));
        let (from, to) = if swapped { (end, other) } else { (other, end) };
        Reply::Nudged {
            at,
            run: Some(set(TapeLine { from, to })),
        }
    }

    /// The point a press or the release here would put: the
    /// moving end; of a line carried whole the end nearer to where it was taken; with nothing in
    /// progress a held end in reach as the press would move it, else a new line's first end.
    fn aimed(&self, view: &Sight) -> Option<PagePoint> {
        let (at, mods) = view.pointer_at()?;
        let now = (at, mods.shift);
        match self.doing.filter(|_| view.tape.epoch == self.epoch) {
            Some(Doing::Pressed {
                how: How::Whole { line, taken },
                ..
            }) => {
                let carried = TapeMeasure::carried(view, now, line, taken)?;
                let off = |end: PagePoint| {
                    let [x, y] = view.shown_point(end.x, end.y)?;
                    Some((x - taken[0]).hypot(y - taken[1]))
                };
                Some(if off(line.from)? < off(line.to)? {
                    carried.from
                } else {
                    carried.to
                })
            }
            Some(_) => {
                let shift = mods.shift && !self.moving_first();
                TapeMeasure::end_at(view, self.fixed, (at, shift))
            }
            None => {
                let first = view.user_point(at)?;
                match TapeMeasure::held(view).and_then(|held| grabbed(view, held, at)) {
                    Some((other, _)) => TapeMeasure::end_at(view, Some(other), now),
                    None => Some(first),
                }
            }
        }
    }

    /// The move pointer while the held line is carried whole, and over an end a press there would
    /// drag: a held line's end with the tool idle, or the first end while the line in progress
    /// follows the pointer; else the cross, over the held line too.
    fn shape(&self, view: Option<&Sight>) -> PointerShape {
        let Some(view) = view else {
            return PointerShape::Cross;
        };
        let current = self.doing.is_some() && view.tape.epoch == self.epoch;
        if current && self.carrying() {
            return PointerShape::Move;
        }
        let Some(at) = view
            .pointer()
            .and_then(|p| view.shown_point(p.x, p.y))
            .and_then(|shown| view.area_point(shown))
        else {
            return PointerShape::Cross;
        };
        let ends: Vec<PagePoint> = match self.doing {
            None => TapeMeasure::held(view)
                .map(|held| vec![held.from, held.to])
                .unwrap_or_default(),
            Some(Doing::Following) if current && !self.swapped => self.fixed.into_iter().collect(),
            _ => Vec::new(),
        };
        let near = ends
            .into_iter()
            .any(|end| end_distance(view, end, at).is_some_and(|d| d <= GRAB));
        if near {
            PointerShape::Move
        } else {
            PointerShape::Cross
        }
    }

    /// A pointer event; a wheel is View's (it scrolls).
    fn pointer(&mut self, view: Option<&Sight>, e: &PointerEvent) -> Reply {
        self.check_epoch(view);
        let at = e.surface;
        // An event of the pointer elsewhere forgets the arrows' place.
        if self.nudged.is_some_and(|(place, _)| place != at) {
            self.nudged = None;
        }
        let primary = e.button == Some(PointerButton::Primary);
        let secondary = e.button == Some(PointerButton::Secondary);
        match e.kind {
            PointerKind::Wheel { .. } => Reply::Ignored,
            PointerKind::Nudge { dx, dy, takes } => self.nudge(view, e, (dx, dy, takes)),
            PointerKind::Down if primary => match (self.doing, view) {
                (Some(Doing::Following), _) => {
                    self.moving = Some((at, e.mods.shift));
                    self.doing = Some(Doing::Pressed {
                        press: at,
                        how: How::Second,
                        right: false,
                    });
                    Reply::Handled
                }
                (None, Some(view)) => self.press(view, e, at, false),
                // The left button while the right one carries the line puts it back.
                _ if self.carrying() => {
                    self.idle();
                    Reply::Handled
                }
                _ => Reply::Ignored,
            },




            PointerKind::Down if secondary => match (self.doing, view) {
                (Some(Doing::Following), Some(view))
                    if !self.swapped
                        && self.fixed.is_some_and(|first| {
                            end_distance(view, first, at).is_some_and(|d| d <= GRAB)
                        }) =>
                {
                    self.moving = Some((at, false));
                    self.doing = Some(Doing::Pressed {
                        press: at,
                        how: How::First,
                        right: true,
                    });
                    Reply::Handled
                }
                (Some(_), _) => {
                    self.idle();
                    Reply::Handled
                }
                (None, Some(view)) => self.press(view, e, at, true),
                (None, None) => Reply::Ignored,
            },
            PointerKind::Move if self.doing.is_some() => {
                self.moving = Some((at, e.mods.shift && !self.moving_first()));
                Reply::Handled
            }
            // A press left by the pointer (the focus lost, a release lost) ends as Escape ends
            // it, with no command.
            PointerKind::Leave if matches!(self.doing, Some(Doing::Pressed { .. })) => {
                self.idle();
                Reply::Handled
            }
            PointerKind::Up if primary || secondary => match (self.doing, view) {
                (Some(Doing::Pressed { press, how, right }), Some(view)) if right == secondary => {
                    self.moving = Some((at, e.mods.shift && how != How::First));
                    self.release(view, press, how, at)
                }
                _ => Reply::Ignored,
            },
            _ => Reply::Ignored,
        }
    }

    fn key(&mut self, view: Option<&Sight>, e: &KeyEvent) -> Reply {
        if e.key != "Escape" {
            return Reply::Ignored;
        }
        self.check_epoch(view);
        if self.doing.is_some() {
            self.idle();
            return Reply::Handled;
        }
        let plain = !(e.mods.primary || e.mods.alt || e.mods.shift || e.mods.control);
        if plain && view.is_some_and(|view| view.tape.held.is_some()) {
            Reply::Run(run(TAPE_CLEAR, json!({})))
        } else {
            Reply::Ignored
        }
    }

    /// Picked: the line in progress, else the held line of the shown page. Set aside under
    /// another tool: only a line in progress's fixed end, as its handle.
    fn overlay(&self, view: &Sight, in_hand: bool, unit: Unit) -> Vec<Mark> {
        let mut out = Vec::new();
        let current = self.doing.is_some() && view.tape.epoch == self.epoch;
        if !in_hand {
            if let Some(fixed) = self.fixed.filter(|_| current) {
                handle(view, fixed, &mut out);
            }
            return out;
        }
        let line = if current && self.moving_first() {
            // The first end moved by a right drag: its handle at the pointer, no line yet.
            if let Some(first) = self.moving_end(view) {
                handle(view, first, &mut out);
            }
            return out;
        } else if current {
            self.in_progress(view)
        } else {
            TapeMeasure::held(view)
        };
        if let Some(line) = line {
            line_marks(view, line, unit, &mut out);
        }
        out
    }
}

/// The command that puts `line`.
fn set(line: TapeLine) -> Invocation {
    run(
        TAPE_SET,
        json!({
            "page": line.from.page,
            "from_x": line.from.x,
            "from_y": line.from.y,
            "to_x": line.to.x,
            "to_y": line.to.y,
        }),
    )
}

/// An end's place on the surface.
fn end_place(view: &Sight, end: PagePoint) -> Option<[f64; 2]> {
    view.area_point(view.shown_point(end.x, end.y)?)
}

/// What a press at `at` takes of `held` by an end, the nearer within [`GRAB`]: the other end, which
/// stays, and whether the one taken is the line's start.
fn grabbed(view: &Sight, held: TapeLine, at: [f64; 2]) -> Option<(PagePoint, bool)> {
    [(held.from, held.to, true), (held.to, held.from, false)]
        .into_iter()
        .filter_map(|(end, other, swapped)| {
            end_distance(view, end, at)
                .filter(|d| *d <= GRAB)
                .map(|d| (d, other, swapped))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, other, swapped)| (other, swapped))
}

/// The distance on the surface from `at` to an end's place.
fn end_distance(view: &Sight, end: PagePoint, at: [f64; 2]) -> Option<f64> {
    end_place(view, end).map(|[x, y]| (x - at[0]).hypot(y - at[1]))
}

/// Whether a right press at `at` takes `line` whole: within `GRAB` of it on the surface, and not
/// of an end (`by_end`) unless on the line's middle third, so that a short line can be taken at
/// all. A line so short that the two ends' reaches meet has only its ends.
fn takes_whole(view: &Sight, line: TapeLine, at: [f64; 2], by_end: bool) -> bool {
    let (Some(a), Some(b)) = (end_place(view, line.from), end_place(view, line.to)) else {
        return false;
    };
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length = dx.hypot(dy);
    if length < 2.0 * GRAB {
        return false;
    }
    let along = ((at[0] - a[0]) * dx + (at[1] - a[1]) * dy) / (length * length);
    let along = along.clamp(0.0, 1.0);
    let off = (a[0] + along * dx - at[0]).hypot(a[1] + along * dy - at[1]);
    off <= GRAB && (!by_end || (1.0 / 3.0..=2.0 / 3.0).contains(&along))
}

/// An end's handle: a `HANDLE` square on the surface, centered on the end's place.
fn handle(view: &Sight, end: PagePoint, out: &mut Vec<Mark>) {
    if let Some([x, y]) = end_place(view, end) {
        let half = HANDLE / 2.0;
        out.push(Mark {
            space: Space::Surface,
            shape: Shape::Rectangle {
                left: x - half,
                bottom: y + half,
                right: x + half,
                top: y - half,
            },
            style: Style::Measure,
        });
    }
}

/// The marks of a line: the line in the page's space, two handles on the
/// surface, the label at `to`.
fn line_marks(view: &Sight, line: TapeLine, unit: Unit, out: &mut Vec<Mark>) {
    let Some((device, stage)) = view.frame() else {
        return;
    };
    let page = line.from.page;
    out.push(Mark {
        space: Space::Page(page),
        shape: Shape::Line([line.from.x, line.from.y], [line.to.x, line.to.y]),
        style: Style::Measure,
    });
    for end in [line.from, line.to] {
        handle(view, end, out);
    }
    let m = measure(device, stage, line.from, line.to);
    out.push(Mark {
        space: Space::Page(page),
        shape: Shape::Label {
            at: [line.to.x, line.to.y],
            from: [line.from.x, line.from.y],
            lines: label_lines(
                &m,
                unit,
                [view.tape.sizes, view.tape.ends, view.tape.clockwise],
            ),
        },
        style: Style::Measure,
    });
}
