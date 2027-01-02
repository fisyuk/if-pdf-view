//! The Tape Measure as a guest of View's interface:
//! a line held between two points of the shown page, its
//! readings, the commands `tape.*` and the tool that draws and moves the line. Its state lives
//! here, by window number; View tells it of a window's new document, page, frame and closing.

use std::collections::BTreeMap;

use ifpdf_view_extension::{
    About, Aim, Answer, CommandDecl, Content, Declaration, Failure, Guest, Icon, Invocation,
    KeyEvent, Mark, Mods, PagePoint, PointerButton, PointerEvent, PointerKind, PointerShape, Query,
    Reach, Read, Reply, Request, Response, Shape, Shows, SnapPlace, Space, Style, Text, ToolDecl,
    ToolbarPlace, Unit, apply, invert, kinds, length,
};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::snap::{self, Asked, Places, SnapKey, SnapSettings, Snapped};
use crate::{Measure, angle_text, clamp, coordinate, end_point, inside, measured, on_grid, told};

/// The tool's id, and the extension's.
pub const TAPE: &str = "view.tape";
pub const TAPE_SET: &str = "tape.set";
pub const TAPE_CLEAR: &str = "tape.clear";
pub const TAPE_SHOW: &str = "tape.show";
pub const TAPE_SNAP: &str = "tape.snap";
/// The toolbar's group Measure, View's own number of it (held equal in View).
pub const MEASURE_GROUP: u16 = ToolbarPlace::measure().group;

/// The tool's icon: a ruler laid at 45° with three ticks on its upper edge, the middle one the
/// longest.
pub const TAPE_ICON: &str = "M2 17L17 2L22 7L7 22ZM6 13L8 15M9.5 9.5L12.5 12.5M13 6L15 8";
/// A press and release at most this far apart (logical pixels) are a click.
const CLICK: f64 = 3.0;
/// A press at most this far (logical pixels) from a held end's place grabs that end.
const GRAB: f64 = 6.0;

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
    /// Whether an end snaps as last read, with the stored settings it was read from: read again
    /// only when they change.
    snaps: Option<(Value, bool)>,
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
pub(crate) fn out_of_place(query: &str) -> Failure {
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

/// Where the crop box's top left corner stands on the page `window` shows, in shown points; 0, 0 while
/// the boxes are not read. The boxes are told of the upright page.
fn crop(reach: &mut dyn Reach, window: u64, shows: &Shows) -> Result<[f64; 2], Failure> {
    match reach.ask(Query::Boxes { window })? {
        Answer::Boxes(boxes) => Ok(boxes.map_or([0.0, 0.0], |boxes| {
            let [left, top, ..] = boxes.crop.rect;
            shows.tilted([left, top])
        })),
        _ => Err(out_of_place("boxes")),
    }
}

fn unit(reach: &mut dyn Reach) -> Result<Unit, Failure> {
    match reach.ask(Query::Unit)? {
        Answer::Unit(unit) => Ok(unit),
        _ => Err(out_of_place("unit")),
    }
}

/// Whether an end snaps, read again where the stored settings changed since.
fn snaps(kept: &mut Option<(Value, bool)>, reach: &mut dyn Reach) -> Result<bool, Failure> {
    let value = match reach.ask(Query::Settings)? {
        Answer::Settings(value) => value,
        _ => return Err(out_of_place("settings")),
    };
    match kept {
        Some((read, on)) if *read == value => Ok(*on),
        _ => {
            let on = snap::switch(&value);
            *kept = Some((value, on));
            Ok(on)
        }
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

use ifpdf_view_guests::signs;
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
            lines.push(in_unit(
                id,
                unit,
                vec![("x", coordinate(x, unit)), ("y", coordinate(y, unit))],
            ));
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

    /// A shown point held on what the window shows of the page ([`Shows::sheet`]).
    fn on_sheet(&self, s: [f64; 2]) -> [f64; 2] {
        let held = clamp(self.shows.upright(s), self.shows.sheet());
        self.shows.tilted(held)
    }

    /// The page point of a shown point `s`, clamped to the page ([`end_point`]).
    fn end_of(&self, s: [f64; 2]) -> Option<PagePoint> {
        let (device, sheet) = (self.shows.page_device()?, self.shows.sheet());
        let [x, y] = end_point(device, sheet, self.shows.upright(s))?;
        Some(PagePoint {
            page: self.page(),
            x,
            y,
        })
    }

    /// The point of the page's default user space under a point of the surface, `None` off the
    /// page.
    fn user_point(&self, at: [f64; 2]) -> Option<PagePoint> {
        let [left, top, right, bottom] = self.shows.sheet();
        let [x, y] = self.shows.upright(self.page_point(at)?);
        if !(left..=right).contains(&x) || !(top..=bottom).contains(&y) {
            return None;
        }
        let [ux, uy] = apply(invert(self.shows.page_device()?)?, [x, y]);
        Some(PagePoint {
            page: self.page(),
            x: ux,
            y: uy,
        })
    }

    /// A logical pixel in shown points at the view's zoom.
    fn pixel(&self) -> f64 {
        72.0 * self.shows.display / f64::from(self.shows.ppi)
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
        let outside = || Failure::new("tape.outside");
        let (device, stage) = (shows.page_device().ok_or_else(outside)?, shows.sheet());
        let (from, to) = ([s.from_x, s.from_y], [s.to_x, s.to_y]);
        if !inside(device, stage, from) || !inside(device, stage, to) {
            return Err(outside());
        }
        let point = |[x, y]: [f64; 2]| PagePoint { page: s.page, x, y };
        let line = TapeLine {
            from: point(from),
            to: point(to),
        };
        self.windows.entry(window).or_default().tape.held = Some(line);
        let measure = measured(&shows, line.from, line.to).ok_or_else(outside)?;
        Ok(Some(told(measure, crop(reach, window, &shows)?)))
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
            TAPE_SNAP => {
                let s: SnapSettings = settings(id, value)?;
                let value = snap::stored(s.on);
                match reach.ask(Query::Save {
                    settings: value.clone(),
                })? {
                    Answer::Done => {}
                    _ => return Err(out_of_place("save")),
                }
                self.snaps = Some((value, s.on));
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

    /// A new frame of the repeat, or another angle: a line with an end off what is shown now measures
    /// nothing, and a line in progress ends.
    fn restaged(&mut self, reach: &mut dyn Reach, window: u64) -> Result<(), Failure> {
        let Some(Window { tape, .. }) = self.windows.get_mut(&window) else {
            return Ok(());
        };
        let shows = shows(reach, window)?;
        if let Some((device, stage)) = shows.and_then(|it| Some((it.page_device()?, it.sheet()))) {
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
                command::<SnapSettings, NoOutput>(TAPE_SNAP),
            ],
            tools: vec![ToolDecl {
                id: TAPE.to_string(),
                chord: None,
                icon: Icon(TAPE_ICON.to_string()),
                toolbar: Some(ToolbarPlace::measure()),
                shape: PointerShape::Cross,
                aim: true,
                twice: None,
                reads: vec![Read::Geometry],
                claims: true,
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
                let on = snaps(&mut self.snaps, reach)?;
                let Window { tape, tool } = self.windows.entry(window).or_default();
                let view = shows.map(|shows| Sight { shows, tape });
                let mut places = Places {
                    reach,
                    window,
                    on,
                    failed: None,
                };
                let reply = tool.pointer(&mut places, view.as_ref(), &event);
                match places.failed {
                    Some(failure) => Err(failure),
                    None => Ok(Response::Reply(reply)),
                }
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
            Request::Claims { window, .. } => {
                let shows = shows(reach, window)?;
                let Window { tape, tool } = self.windows.entry(window).or_default();
                let view = shows.map(|shows| Sight { shows, tape });
                Ok(Response::Claims(tool.claims(view.as_ref())))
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
                let ends = self.windows.get(&window).is_some_and(|of| of.tape.ends);
                // The ends' lines alone are told from the crop box.
                let crop = match ends {
                    true => crop(reach, window, &shows)?,
                    false => [0.0, 0.0],
                };
                let Window { tape, tool } = self.windows.entry(window).or_default();
                let view = Sight { shows, tape };
                Ok(Response::Marks(tool.overlay(&view, in_hand, (unit, crop))))
            }
            Request::Options { window, .. } => {
                let hint = match reach.ask(Query::Hint {
                    tool: TAPE.to_string(),
                    key: "tape-hint".to_string(),
                })? {
                    Answer::Text(text) => text,
                    _ => return Err(out_of_place("hint")),
                };
                let on = snaps(&mut self.snaps, reach)?;
                let tape = self.windows.entry(window).or_default().tape;
                let snap = Content::Toggle {
                    label: Text::Key("tape-snap".to_string()),
                    on,
                    run: run(TAPE_SNAP, json!({ "on": !on })),
                    enabled: true,
                };
                let toggle = |label: &str, on: bool, setting: &str| Content::Toggle {
                    label: Text::Key(label.to_string()),
                    on,
                    run: run(TAPE_SHOW, json!({ setting: !on })),
                    enabled: true,
                };
                let bar = kinds::Bar {
                    needed: vec![
                        snap,
                        toggle("tape-sizes", tape.sizes, "sizes"),
                        toggle("tape-ends", tape.ends, "ends"),
                        toggle("tape-clockwise", tape.clockwise, "clockwise"),
                    ],
                    more: vec![Content::Label(hint)],
                    ..Default::default()
                };
                Ok(Response::Content(Some(bar.into())))
            }
            // The same page made anew: the line still measures it.
            Request::Opened { again: true, .. } => Ok(Response::Done),
            Request::Opened { window, .. } | Request::Page { window } => {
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
            // The painted lines only while an end snaps: off, no page is walked for nothing.
            Request::Reads { .. } => {
                let on = snaps(&mut self.snaps, reach)?;
                Ok(Response::Reads(if on {
                    vec![Read::Geometry]
                } else {
                    Vec::new()
                }))
            }
            // The Window asks the tool in hand for the box and the tags at every frame and for the menu
            // at its key; the tape has none, and a `Done` there would stop it.
            Request::Popup { .. } => Ok(Response::Popup(None)),
            Request::Menu { .. } => Ok(Response::Menu(None)),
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

/// The arrows' place: where they put the pointer, surface points, and the step; `alone`
/// where they began with nothing in progress and moved the aim alone, which the shell cannot tell
/// from an end moved: they take no end that stands until a button.
#[derive(Clone, Copy, Debug)]
struct Nudged {
    at: [f64; 2],
    step: f64,
    alone: bool,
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
    /// The last arrow's place; an event of the pointer elsewhere forgets it.
    nudged: Option<Nudged>,
    /// What the moving end, or the line carried whole, snapped to at the last event that asked.
    ///
    snapped: Option<Snapped>,
}

/// The way `way` of the page as `shows` shows it, in the frame of the upright page; with `back` from
/// that frame to the page as shown. Of an upright page the way itself.
fn way_turned(shows: &Shows, way: [f64; 2], back: bool) -> [f64; 2] {
    let Some(tilt) = shows.tilt else {
        return way;
    };
    let (sin, cos) = tilt.degrees.to_radians().sin_cos();
    let sin = if back { sin } else { -sin };
    [way[0] * cos - way[1] * sin, way[0] * sin + way[1] * cos]
}

/// The nearest of the eight rays of k · 45° from `f` to `p`, in shown points, y down: the end
/// `f + t · u`, `t = (p − f) · u`, cut to keep the end on the page; and the
/// degrees of the ray's line, from 0 up to 180. The rays are those of the page as it is seen; they
/// are cut in the frame of the upright one.
fn on_ray(f: [f64; 2], p: [f64; 2], shows: &Shows) -> ([f64; 2], f64) {
    let [left, top, right, bottom] = shows.sheet();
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
    let (mut best, mut degrees) = (rays[0], 0.0);
    for (u, line) in rays.into_iter().zip([0.0, 45.0, 90.0, 135.0].repeat(2)) {
        if along(u) > along(best) {
            (best, degrees) = (u, line);
        }
    }
    let mut t = along(best);
    let sides = [(left, right), (top, bottom)];
    let way = way_turned(shows, best, false);
    for ((u, f), (low, high)) in way.into_iter().zip(shows.upright(f)).zip(sides) {
        if u > 0.0 {
            t = t.min((high - f) / u);
        } else if u < 0.0 {
            t = t.min((f - low) / -u);
        }
    }
    let t = t.max(0.0);
    ([f[0] + t * best[0], f[1] + t * best[1]], degrees)
}

/// The ends of a line carried whole and how it may move, shown points.
struct Carried {
    /// Its ends as it stood at the press.
    ends: [[f64; 2]; 2],
    shows: Shows,
}

impl Carried {
    fn of(view: &Sight, line: TapeLine) -> Option<Carried> {
        let Measure { from, to, .. } = measured(&view.shows, line.from, line.to)?;
        let (ends, shows) = ([from, to], view.shows);
        Some(Carried { ends, shows })
    }

    /// The move `by` stopped where an end meets the page's edge, in whole steps of
    /// [`crate::GRID`]; one that `keeps` its way, a level or an upright one as seen, stays on it.
    fn cut(&self, by: [f64; 2], keeps: bool) -> [f64; 2] {
        let [left, top, right, bottom] = self.shows.sheet();
        let [a, b] = self.ends.map(|end| self.shows.upright(end));
        let way = way_turned(&self.shows, by, false);
        let cut = |i: usize, least: f64, most: f64| {
            way[i]
                .min(most - a[i].max(b[i]))
                .max(least - a[i].min(b[i]))
        };
        let cut = [cut(0, left, right), cut(1, top, bottom)];
        // Over a slanted edge a way cut along one side would turn: it is made shorter instead.
        if keeps && self.shows.tilt.is_some() {
            let part = |i: usize| if way[i] == 0.0 { 1.0 } else { cut[i] / way[i] };
            let part = part(0).min(part(1)).clamp(0.0, 1.0);
            return by.map(|v| on_grid(v * part));
        }
        way_turned(&self.shows, cut, true).map(on_grid)
    }

    /// The move by the pointer's way from `taken` to `at`, with Shift by the larger of its two
    /// parts alone, cut; and with Shift the degrees of the way it goes.
    fn free(&self, at: [f64; 2], taken: [f64; 2], shift: bool) -> ([f64; 2], Option<f64>) {
        let (dx, dy) = (at[0] - taken[0], at[1] - taken[1]);
        let level = dx.abs() >= dy.abs();
        let (by, along) = match (shift, level) {
            (false, _) => ([dx, dy], None),
            (true, true) => ([dx, 0.0], Some(0.0)),
            (true, false) => ([0.0, dy], Some(90.0)),
        };
        (self.cut(by, shift), along)
    }

    /// The move that brings an end to what it is near after the move `free`, its place and what is
    /// there: each
    /// end asks where it stands so, the one whose catch is nearer leads, `to` at a tie. None where
    /// the line so moved would leave the stage.
    fn caught(
        &self,
        places: &mut Places<'_>,
        (free, along): ([f64; 2], Option<f64>),
    ) -> Option<([f64; 2], SnapPlace)> {
        let mut best: Option<(f64, [f64; 2], SnapPlace)> = None;
        for end in self.ends {
            let stands = [end[0] + free[0], end[1] + free[1]];
            let Some(place) = places.near(stands, along) else {
                continue;
            };
            let mut by = [place.at[0] - end[0], place.at[1] - end[1]];
            // With Shift the other part stays none at all.
            match along {
                Some(0.0) => by[1] = 0.0,
                Some(_) => by[0] = 0.0,
                None => {}
            }
            let way = (by[0] - free[0]).hypot(by[1] - free[1]);
            if best.is_none_or(|(least, ..)| way <= least) {
                best = Some((way, by, SnapPlace { at: end, ..place }));
            }
        }
        let (_, by, end) = best?;
        let cut = self.cut(by, along.is_some());
        // Under what rounding makes of a place on the stage's edge itself.
        let whole = (0..2).all(|i| (cut[i] - by[i]).abs() <= 1e-6);
        whole.then(|| {
            let at = [end.at[0] + cut[0], end.at[1] + cut[1]];
            (cut, SnapPlace { at, ..end })
        })
    }
}

/// What the first end asks: the pointer's place, with no other end to keep to.
const FIRST: Asked = Asked::End {
    fixed: None,
    shift: false,
};

impl TapeMeasure {
    fn idle(&mut self) {
        self.doing = None;
        self.fixed = None;
        self.moving = None;
        self.swapped = false;
        self.snapped = None;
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
        // The first end, being moved, has no other end to keep to.
        let fixed = self.fixed.filter(|_| !self.moving_first());
        self.end_at(view, fixed, self.moving?)
    }

    /// The end the pointer at `at` gives: what it snapped to there, else its free place.
    fn end_at(
        &self,
        view: &Sight,
        fixed: Option<PagePoint>,
        now: ([f64; 2], bool),
    ) -> Option<PagePoint> {
        let asked = Asked::End {
            fixed,
            shift: now.1,
        };
        match self.caught(view, now.0, asked) {
            Some((place, _)) => view.end_of(place),
            None => view.end_of(TapeMeasure::free(view, fixed, now)?.0),
        }
    }

    /// Where the end the pointer at `at` gives stands with nothing caught, on the stage (shown
    /// points); with Shift on its ray from `fixed`, and the degrees of the ray's line.
    fn free(
        view: &Sight,
        fixed: Option<PagePoint>,
        (at, shift): ([f64; 2], bool),
    ) -> Option<([f64; 2], Option<f64>)> {
        let p = view.page_point(at)?;
        if shift {
            let fixed = fixed?;
            let (end, along) = on_ray(view.shown_point(fixed.x, fixed.y)?, p, &view.shows);
            Some((view.on_sheet(end), Some(along)))
        } else {
            Some((view.on_sheet(p), None))
        }
    }

    /// The key an answer for `asked` with the pointer at `at` is kept by.
    fn snap_key(view: &Sight, at: [f64; 2], asked: Asked) -> Option<SnapKey> {
        let free = match asked {
            Asked::End { fixed, shift } => TapeMeasure::free(view, fixed, (at, shift))?.0,
            Asked::Whole { .. } => view.page_point(at)?,
        };
        Some(SnapKey {
            surface: at,
            free,
            pixel: view.pixel(),
            epoch: view.tape.epoch,
            asked,
        })
    }

    /// The kept answer where it is `asked`'s, with the pointer at `at`, through the view as it is
    /// now: [`Snapped::answer`].
    fn caught(&self, view: &Sight, at: [f64; 2], asked: Asked) -> Option<([f64; 2], SnapPlace)> {
        let kept = self.snapped?;
        kept.answer
            .filter(|_| TapeMeasure::snap_key(view, at, asked) == Some(kept.key))
    }

    /// What snaps now with the pointer at `at`: with nothing begun the first end a press on the
    /// page would put, none in reach of a held end, which the press takes; what is moved, while its
    /// release would not be a click alone.
    fn asked(&self, view: &Sight, at: [f64; 2]) -> Option<Asked> {
        let Some(doing) = self.doing else {
            view.user_point(at)?;
            let taken = TapeMeasure::held(view).and_then(|held| grabbed(view, held, at));
            return taken.is_none().then_some(FIRST);
        };
        let (_, shift) = self.moving?;
        let end = |fixed| Some(Asked::End { fixed, shift });
        match doing {
            Doing::Pressed {
                press,
                how: How::Grab | How::First | How::Whole { .. },
                ..
            } if self.click(press, at) => None,
            Doing::Pressed {
                how: How::Whole { taken, .. },
                ..
            } => Some(Asked::Whole { taken, shift }),
            _ if self.moving_first() => Some(FIRST),
            _ => end(self.fixed),
        }
    }

    /// Asks what snaps now at the pointer's place `at` and keeps the answer, a catch or none; a
    /// press or a release at the kept answer's place for the same thing asks nothing. With Primary
    /// held, the switch off, or at the place an arrow brought, all is free.
    fn ask(&mut self, places: &mut Places<'_>, view: &Sight, e: &PointerEvent) {
        let at = e.surface;
        let key = (self.asked(view, at)).and_then(|asked| TapeMeasure::snap_key(view, at, asked));
        let Some(key) = key else {
            self.snapped = None;
            return;
        };
        let nudged = self.nudged.is_some_and(|kept| kept.at == at);
        if e.mods.primary || !places.on || nudged {
            self.snapped = Some(Snapped { key, answer: None });
            return;
        }
        if e.kind != PointerKind::Move && self.snapped.is_some_and(|kept| kept.key == key) {
            return;
        }
        let answer = match (key.asked, self.doing) {
            (Asked::End { fixed, shift }, _) => TapeMeasure::free(view, fixed, (at, shift))
                .and_then(|(free, along)| {
                    let place = places.near(free, along)?;
                    // On the ray to the last bit, so that the angle reads a whole 45°.
                    let at = if shift {
                        let fixed = fixed?;
                        on_ray(view.shown_point(fixed.x, fixed.y)?, place.at, &view.shows).0
                    } else {
                        place.at
                    };
                    Some((at, SnapPlace { at, ..place }))
                }),
            (
                Asked::Whole { taken, shift },
                Some(Doing::Pressed {
                    how: How::Whole { line, .. },
                    ..
                }),
            ) => Carried::of(view, line)
                .and_then(|carried| carried.caught(places, carried.free(key.free, taken, shift))),
            _ => None,
        };
        self.snapped = Some(Snapped { key, answer });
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

    /// `line` carried whole by the pointer's way in the page since `taken`, or by the move that
    /// brings an end to what it snapped to; with Shift by the larger of its two parts alone. It
    /// stops where an end meets the stage's edge. Both ends move by one vector of whole steps of
    /// [`crate::GRID`], so every reading of the length and the angle stays the same to the last bit.
    fn carried(
        &self,
        view: &Sight,
        (at, shift): ([f64; 2], bool),
        line: TapeLine,
        taken: [f64; 2],
    ) -> Option<TapeLine> {
        let carried = Carried::of(view, line)?;
        let by = match self.caught(view, at, Asked::Whole { taken, shift }) {
            Some((by, _)) => by,
            None => carried.free(view.page_point(at)?, taken, shift).0,
        };
        let [from, to] = (carried.ends).map(|[x, y]| view.end_of([x + by[0], y + by[1]]));
        Some(TapeLine {
            from: from?,
            to: to?,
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
            return self.carried(view, self.moving?, line, taken);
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
                // The place the overlay's sign and the aim showed.
                let caught = self.caught(view, at, FIRST);
                let first = caught.and_then(|(place, _)| view.end_of(place));
                self.fixed = Some(first.unwrap_or(page));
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

    /// Whether a release at `at` of what was pressed at `press` is a click.
    fn click(&self, press: [f64; 2], at: [f64; 2]) -> bool {
        let way = (at[0] - press[0]).hypot(at[1] - press[1]);
        // At the place an arrow brought a release is meant: no click's shake.
        match self.nudged {
            Some(kept) if kept.at == at => way < kept.step / 2.0,
            _ => way <= CLICK,
        }
    }

    /// The release of the button that made Pressed.
    fn release(&mut self, view: &Sight, press: [f64; 2], how: How, at: [f64; 2]) -> Reply {
        let click = self.click(press, at);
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
    /// end a press at the pointer takes goes by (dx, dy) from its own place, unless the arrows began
    /// with the aim alone; an end that is caught goes from there, as the Size Gauge's line; else the
    /// pointer goes alone.
    fn nudge(
        &mut self,
        view: Option<&Sight>,
        e: &PointerEvent,
        (dx, dy, takes): (f64, f64, bool),
    ) -> Reply {
        let step = dx.abs().max(dy.abs());
        let alone = (self.nudged).is_some_and(|kept| kept.alone && kept.at == e.surface);
        let taken = view
            .filter(|_| takes && !alone && self.doing.is_none())
            .and_then(|view| {
                let held = TapeMeasure::held(view)?;
                let (other, swapped) = grabbed(view, held, e.surface)?;
                let end = if swapped { held.from } else { held.to };
                Some((view, end, other, swapped))
            });
        let Some((view, end, other, swapped)) = taken else {
            // The place an arrow brings is free: a step under a pixel would never leave the catch.
            let from = view.and_then(|view| self.end_caught(view, e.surface));
            let [x, y] = from.unwrap_or(e.surface);
            let to = [x + dx, y + dy];
            // The step View checks is the pointer's: a caught end's off the page moves nothing.
            if from.is_some() && view.is_some_and(|view| view.user_point(to).is_none()) {
                return Reply::Handled;
            }
            self.snapped = None;
            self.nudged = Some(Nudged {
                at: to,
                step,
                alone: self.doing.is_none(),
            });
            return match from {
                Some(_) => Reply::Nudged { at: to, run: None },
                None => Reply::Ignored,
            };
        };
        let moved = end_place(view, end)
            .map(|[x, y]| [x + dx, y + dy])
            .filter(|&place| view.user_point(place).is_some())
            .and_then(|place| TapeMeasure::free(view, Some(other), (place, e.mods.shift)))
            .and_then(|(place, _)| view.end_of(place))
            .and_then(|end| Some((end, end_place(view, end)?)))
            .filter(|(_, at)| (0..2).all(|i| (0.0..=view.shows.area[i]).contains(&at[i])));
        let Some((end, at)) = moved else {
            return Reply::Handled;
        };
        self.nudged = Some(Nudged {
            at,
            step,
            alone: false,
        });
        let (from, to) = if swapped { (end, other) } else { (other, end) };
        Reply::Nudged {
            at,
            run: Some(set(TapeLine { from, to })),
        }
    }

    /// Where the end that is caught with the pointer at `at` stands on the surface; none of a line
    /// carried whole.
    fn end_caught(&self, view: &Sight, at: [f64; 2]) -> Option<[f64; 2]> {
        match self.asked(view, at)? {
            Asked::Whole { .. } => None,
            asked => view.area_point(self.caught(view, at, asked)?.0),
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
                let carried = self.carried(view, now, line, taken)?;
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
                let fixed = self.fixed.filter(|_| !self.moving_first());
                self.end_at(view, fixed, (at, shift))
            }
            None => {
                let first = view.user_point(at)?;
                match TapeMeasure::held(view).and_then(|held| grabbed(view, held, at)) {
                    Some((other, _)) => self.end_at(view, Some(other), now),
                    None => (self.caught(view, at, FIRST))
                        .map_or(Some(first), |(place, _)| view.end_of(place)),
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
        if (self.goes_on(view) && self.carrying()) || self.by_end(view) {
            PointerShape::Move
        } else {
            PointerShape::Cross
        }
    }

    /// Whether a press at the pointer is the line's, whatever else lies there: over an end it would
    /// drag, and at every place while a line is in progress. A held line taken by its middle yields.
    fn claims(&self, view: Option<&Sight>) -> bool {
        view.is_some_and(|view| self.goes_on(view) || self.by_end(view))
    }

    /// Whether a line is in progress, no page or tape having changed since.
    fn goes_on(&self, view: &Sight) -> bool {
        self.doing.is_some() && view.tape.epoch == self.epoch
    }

    /// Whether the pointer is over an end a press there would drag.
    fn by_end(&self, view: &Sight) -> bool {
        let Some(at) = view
            .pointer()
            .and_then(|p| view.shown_point(p.x, p.y))
            .and_then(|shown| view.area_point(shown))
        else {
            return false;
        };
        let ends: Vec<PagePoint> = match self.doing {
            None => TapeMeasure::held(view)
                .map(|held| vec![held.from, held.to])
                .unwrap_or_default(),
            Some(Doing::Following) if self.goes_on(view) && !self.swapped => {
                self.fixed.into_iter().collect()
            }
            _ => Vec::new(),
        };
        ends.into_iter()
            .any(|end| end_distance(view, end, at).is_some_and(|d| d <= GRAB))
    }

    /// A pointer event; a wheel is View's (it scrolls).
    fn pointer(
        &mut self,
        places: &mut Places<'_>,
        view: Option<&Sight>,
        e: &PointerEvent,
    ) -> Reply {
        self.check_epoch(view);
        let at = e.surface;
        // An event of the pointer elsewhere forgets the arrows' place.
        if self.nudged.is_some_and(|kept| kept.at != at) {
            self.nudged = None;
        }
        // A button ends the arrows' hold on the aim alone.
        if let Some(kept) = &mut self.nudged
            && matches!(e.kind, PointerKind::Down | PointerKind::Up)
        {
            kept.alone = false;
        }
        let primary = e.button == Some(PointerButton::Primary);
        let secondary = e.button == Some(PointerButton::Secondary);
        // A press puts the first end where it is caught, asked now where no move came before it.
        if self.doing.is_none()
            && primary
            && e.kind == PointerKind::Down
            && let Some(view) = view
        {
            self.ask(places, view, e);
        }
        let reply = match e.kind {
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
                    self.ask(places, view, e);
                    self.release(view, press, how, at)
                }
                _ => Reply::Ignored,
            },
            _ => Reply::Ignored,
        };
        // What follows the pointer now, after the event.
        if let Some(view) = view
            && matches!(
                e.kind,
                PointerKind::Move | PointerKind::Down | PointerKind::Up
            )
        {
            self.ask(places, view, e);
        }
        reply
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
    fn overlay(&self, view: &Sight, in_hand: bool, (unit, crop): (Unit, [f64; 2])) -> Vec<Mark> {
        let mut out = Vec::new();
        let current = self.doing.is_some() && view.tape.epoch == self.epoch;
        if !in_hand {
            if let Some(fixed) = self.fixed.filter(|_| current) {
                handle(view, fixed, &mut out);
            }
            return out;
        }
        // An end that follows the pointer has the sign of what it caught while it is caught: the
        // first end, before the press that puts it too, is the sign alone, no line yet.
        let sign = self.sign(view);
        if !current || self.moving_first() {
            out.extend(sign.iter().flatten().cloned());
        }
        if current && self.moving_first() {
            return out;
        }
        let line = if current {
            self.in_progress(view)
        } else {
            TapeMeasure::held(view)
        };
        let Some(line) = line else {
            return out;
        };
        let moves = |end: PagePoint| current && (self.carrying() || Some(end) != self.fixed);
        let handles = [line.from, line.to]
            .into_iter()
            .filter(|end| !moves(*end))
            .filter_map(|end| end_place(view, end))
            .map(|at| signs::square(at, Style::Measure))
            .chain(sign.filter(|_| current).into_iter().flatten());
        line_marks(view, line, (unit, crop), handles.collect(), &mut out);
        out
    }

    /// The sign at the caught place of what follows the pointer.
    fn sign(&self, view: &Sight) -> Option<Vec<Mark>> {
        let at = match (self.doing, self.moving) {
            (Some(_), Some((at, _))) => at,
            _ => view.pointer_at()?.0,
        };
        let (_, place) = self.caught(view, at, self.asked(view, at)?)?;
        let at = view.area_point(place.at)?;
        Some(signs::sign(place.kind, at, Style::Measure))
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

/// The handle of an end that stands: the square on its place.
fn handle(view: &Sight, end: PagePoint, out: &mut Vec<Mark>) {
    out.extend(end_place(view, end).map(|at| signs::square(at, Style::Measure)));
}

/// The marks of a line: the line in the page's space, its `ends`' handles and
/// sign on the surface, the label at `to`.
fn line_marks(
    view: &Sight,
    line: TapeLine,
    (unit, crop): (Unit, [f64; 2]),
    ends: Vec<Mark>,
    out: &mut Vec<Mark>,
) {
    let Some(measure) = measured(&view.shows, line.from, line.to) else {
        return;
    };
    let page = line.from.page;
    out.push(Mark {
        space: Space::Page(page),
        shape: Shape::Line([line.from.x, line.from.y], [line.to.x, line.to.y]),
        style: Style::Measure,
    });
    out.extend(ends);
    let m = told(measure, crop);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// View asked for nothing: the news of a document needs no word of it.
    struct Unasked;

    impl Reach for Unasked {
        fn ask(&mut self, query: Query) -> Result<Answer, Failure> {
            panic!("asked {query:?}");
        }
    }

    /// The held line stays on the same page made anew and goes with another document.
    #[test]
    fn a_page_made_anew_keeps_the_line() {
        let point = |x, y| PagePoint { page: 1, x, y };
        let held = TapeLine {
            from: point(1.0, 2.0),
            to: point(3.0, 5.0),
        };
        let mut tape = Tape::default();
        tape.windows.entry(7).or_default().tape.held = Some(held);
        for (again, left) in [(true, Some(held)), (false, None)] {
            let told = tape.handle(&mut Unasked, Request::Opened { window: 7, again });
            assert_eq!(told, Ok(Response::Done));
            assert_eq!(tape.windows[&7].tape.held, left, "again: {again}");
        }
    }

    const SIDE: f64 = 400.0;
    const WINDOW: u64 = 7;

    /// A page of 400 points, a point a pixel, with the pointer at `at`; nothing snaps.
    struct Page {
        at: [f64; 2],
    }

    impl Reach for Page {
        fn ask(&mut self, query: Query) -> Result<Answer, Failure> {
            const AS_IT_LIES: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
            Ok(match query {
                Query::Shows { .. } => Answer::Shows(Some(Shows {
                    document: 1,
                    percent: 100.0,
                    page: 1,
                    pages: 1,
                    device: Some([1.0, 0.0, 0.0, -1.0, 0.0, SIDE]),
                    stage: [0.0, 0.0, SIDE, SIDE],
                    turn: AS_IT_LIES,
                    turn_back: AS_IT_LIES,
                    scale: 1.0,
                    origin: [0.0, 0.0],
                    pointer: Some((self.at, Mods::default())),
                    area: [SIDE, SIDE],
                    display: 1.0,
                    ppi: 72,
                    fit: Some(1.0),
                    limit: 64.0,
                    tilt: None,
                })),
                Query::Settings => Answer::Settings(json!({ "snap": false })),
                Query::Unit => Answer::Unit(Unit::default()),
                query => panic!("asked {query:?}"),
            })
        }
    }

    /// The point of the page at a place of the surface.
    fn on_page([x, y]: [f64; 2]) -> PagePoint {
        PagePoint {
            page: 1,
            x,
            y: SIDE - y,
        }
    }

    fn pointer(guest: &mut dyn Guest, kind: PointerKind, button: PointerButton, at: [f64; 2]) {
        let request = Request::Pointer {
            window: WINDOW,
            tool: String::new(),
            event: PointerEvent {
                kind,
                button: Some(button),
                mods: Mods::default(),
                surface: at,
                page: Some(on_page(at)),
            },
        };
        let replied = guest.handle(&mut Page { at }, request);
        assert!(matches!(replied, Ok(Response::Reply(_))), "{replied:?}");
    }

    fn click(guest: &mut dyn Guest, down: [f64; 2], up: [f64; 2]) {
        pointer(guest, PointerKind::Down, PointerButton::Primary, down);
        pointer(guest, PointerKind::Up, PointerButton::Primary, up);
    }

    /// The pointer over the page at `at`, and whether a press there is the tool's whatever lies there.
    fn says(guest: &mut dyn Guest, at: [f64; 2]) -> (PointerShape, bool) {
        let (window, tool) = (WINDOW, String::new());
        let shape = Request::Shape {
            window,
            tool: tool.clone(),
        };
        let mut ask = |request| guest.handle(&mut Page { at }, request);
        match (ask(shape), ask(Request::Claims { window, tool })) {
            (Ok(Response::Shape(shape)), Ok(Response::Claims(claims))) => (shape, claims),
            other => panic!("{other:?}"),
        }
    }

    /// An end in reach and a line in progress are the ruler's, whatever lies there; the held line
    /// itself yields, and the shape alone tells none of it.
    #[test]
    fn the_ruler_claims_its_ends_and_the_line_it_began() {
        use PointerShape::{Cross, Move};
        let [left, middle, right] = [[100.0, 200.0], [200.0, 200.0], [300.0, 200.0]];
        let away = [200.0, 320.0];
        let mut tape = Tape::default();
        assert_eq!(says(&mut tape, left), (Cross, false), "nothing measured");
        click(&mut tape, left, left);
        assert_eq!(says(&mut tape, away), (Cross, true), "between the clicks");
        assert_eq!(says(&mut tape, left), (Move, true), "at the first end");

        let mut tape = Tape::default();
        tape.windows.entry(WINDOW).or_default().tape.held = Some(TapeLine {
            from: on_page(left),
            to: on_page(right),
        });
        assert_eq!(says(&mut tape, right), (Move, true), "an end");
        assert_eq!(says(&mut tape, middle), (Cross, false), "the line");
        let (down, secondary) = (PointerKind::Down, PointerButton::Secondary);
        pointer(&mut tape, down, secondary, middle);
        assert_eq!(says(&mut tape, away), (Move, true), "carried whole");
    }
}
