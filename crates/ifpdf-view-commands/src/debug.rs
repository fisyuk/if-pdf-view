//! The debug panel: the setting Show Debug Panel
//! (`app.debug`) and the Debug drawer, a tool for testing and tuning, beside Timing Summary in
//! every document window while the setting is on. Its controls run commands of the registry in
//! the drawer's window; its readouts are that window's newest action row, then what draws the
//! windows.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use ifpdf_view_document::Guard;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::settings::PieceSize;
use super::{RunContext, Session, WindowId};
use crate::around::{Around, RestOrder};
use crate::registry::{Command, CommandId, NoOutput, NoSettings, Spec};
use crate::split::CallMark;
use crate::texts::TextKey;
use crate::timing::Summary;
use crate::{Content, Error, Icon, Invocation, Panel, PanelSpec, PanelView, Registrar, Text};

/// `app.debug`: the setting Show Debug Panel.
pub const APP_DEBUG: CommandId = CommandId::new("app.debug");
/// `app.around`: the ring around the view, all windows.
pub const APP_AROUND: CommandId = CommandId::new("app.around");
/// `app.around.order`: the order of the ring and the sharp pass at rest.
pub const APP_AROUND_ORDER: CommandId = CommandId::new("app.around.order");
/// `app.deeper.map`: the map for the lens, all windows.
pub const APP_DEEPER_MAP: CommandId = CommandId::new("app.deeper.map");
/// `app.guard`: the protection against PDF bombs, all windows.
pub const APP_GUARD: CommandId = CommandId::new("app.guard");
/// `app.debug.defaults`: Piece Size, the ring, the order at rest, the map for the lens and the
/// protection against PDF bombs to their defaults, all windows.
pub const APP_DEBUG_DEFAULTS: CommandId = CommandId::new("app.debug.defaults");
/// The Debug drawer.
pub const DEBUG: &str = "view.debug";
/// The Debug drawer's strip button: a beetle, its body, its legs and its feelers.
const DEBUG_ICON: Icon = Icon(
    "M9 8C9 6 10 5 12 5C14 5 15 6 15 8M8 10H16V15C16 18 14 20 12 20C10 20 8 18 8 15ZM12 10V20\
     M8 13H4M8 17H5M16 13H20M16 17H19M10 5L8 3M14 5L16 3",
);
/// The readouts are built again at most this often.
const EVERY: Duration = Duration::from_millis(250);
/// A value with no action, or a milestone the action did not meet.
const NONE: &str = "—";

/// The settings of `app.debug`: given, it sets; left out, it toggles.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DebugSettings {
    #[serde(default)]
    pub on: Option<bool>,
}

/// The settings of `app.around`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AroundSettings {
    pub size: Around,
}

/// The settings of `app.around.order`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RestOrderSettings {
    pub order: RestOrder,
}

/// The settings of `app.guard`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GuardSettings {
    pub on: bool,
}

/// The settings of `app.deeper.map`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MapSettings {
    pub on: bool,
}

impl Session {
    /// The setting Show Debug Panel.
    pub fn debug_panel(&self) -> bool {
        self.start.debug_panel
    }

    /// What an opening that starts now gets: the protection is off only
    /// while it is stored off and the Debug panel shows.
    pub(crate) fn opening_guard(&self) -> Guard {
        if self.debug_panel() && !self.start.guard {
            Guard::Off
        } else {
            Guard::On
        }
    }

    /// Whether Piece Size, the ring, the order at rest, the map and the protection are all the
    /// defaults.
    fn debug_at_defaults(&self) -> bool {
        self.piece() == PieceSize::default()
            && self.around() == (Around::default(), RestOrder::default())
            && self.map_on()
            && self.start.guard
    }

    /// The ring's size, stored and applied.
    fn choose_around(&mut self, size: Around) {
        self.set_application(|arrangement| arrangement.around = size.name().into());
        self.set_around(size);
    }

    /// The order at rest, stored and applied.
    fn choose_rest_order(&mut self, order: RestOrder) {
        self.set_application(|arrangement| arrangement.rest_order = order.name().into());
        self.set_rest_order(order);
    }

    /// The protection against PDF bombs, stored; read at the next opening or reload.
    fn choose_guard(&mut self, on: bool) {
        self.set_application(|arrangement| arrangement.guard = on);
    }

    /// The map for the lens, stored and applied.
    fn choose_map(&mut self, on: bool) {
        self.set_application(|arrangement| arrangement.deeper_map = on);
        self.set_map(on);
    }
}

/// `app.around`: no menu place, no chord, no MCP tool; stored, applied at
/// the next rest, Off at once.
struct SetAround;

impl Command for SetAround {
    type Settings = AroundSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_AROUND)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: AroundSettings) -> Result<NoOutput, Error> {
        cx.session().choose_around(settings.size);
        Ok(NoOutput {})
    }
}

/// `app.around.order`: as `app.around`.
struct SetRestOrder;

impl Command for SetRestOrder {
    type Settings = RestOrderSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_AROUND_ORDER)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: RestOrderSettings) -> Result<NoOutput, Error> {
        cx.session().choose_rest_order(settings.order);
        Ok(NoOutput {})
    }
}

/// `app.deeper.map`: as `app.around`; Off stops every map and releases its pins at once.
struct SetMap;

impl Command for SetMap {
    type Settings = MapSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_DEEPER_MAP)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: MapSettings) -> Result<NoOutput, Error> {
        cx.session().choose_map(settings.on);
        Ok(NoOutput {})
    }
}

/// `app.guard`: as `app.around`; documents already open do not change.
struct SetGuard;

impl Command for SetGuard {
    type Settings = GuardSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_GUARD)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: GuardSettings) -> Result<NoOutput, Error> {
        cx.session().choose_guard(settings.on);
        Ok(NoOutput {})
    }
}

/// `app.debug.defaults`: as `app.debug`, no menu place, no chord, no MCP tool. A fixed Piece Size
/// given up redraws the window it runs in, as `app.piece`; with Auto already nothing redraws.
struct Defaults;

impl Command for Defaults {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_DEBUG_DEFAULTS)
    }

    fn run(&self, cx: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
        let window = cx.window();
        let session = cx.session();
        if session.piece() != PieceSize::default() {
            session.set_piece(window, PieceSize::default());
        }
        session.choose_around(Around::default());
        session.choose_rest_order(RestOrder::default());
        session.choose_map(true);
        session.choose_guard(true);
        Ok(NoOutput {})
    }
}

/// `app.debug`: no menu place, no chord, no MCP tool.
struct ShowDebug;

impl Command for ShowDebug {
    type Settings = DebugSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_DEBUG)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: DebugSettings) -> Result<NoOutput, Error> {
        let session = cx.session();
        let on = settings.on.unwrap_or(!session.debug_panel());
        session.set_application(|arrangement| arrangement.debug_panel = on);
        Ok(NoOutput {})
    }

    fn checked(&self, session: &Session, _window: WindowId) -> Option<bool> {
        Some(session.debug_panel())
    }
}

/// Registers the commands of the Debug drawer.
pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(ShowDebug)?;
    r.command(SetAround)?;
    r.command(SetRestOrder)?;
    r.command(SetMap)?;
    r.command(SetGuard)?;
    r.command(Defaults)
}

/// The Debug drawer, registered right after Timing Summary.
pub(crate) fn panel() -> Box<dyn Panel> {
    Box::new(DebugPanel::default())
}

/// A window's readouts with the log's generation they were built at, and when.
type Kept = (u64, Instant, Vec<Content>);

/// The Debug drawer: its controls built from the session at every call, its readouts kept per
/// window.
#[derive(Default)]
struct DebugPanel {
    kept: Mutex<HashMap<WindowId, Kept>>,
}

impl Panel for DebugPanel {
    fn spec(&self) -> PanelSpec {
        PanelSpec::drawer(DEBUG, DEBUG_ICON).debug_only()
    }

    fn content(&self, cx: &PanelView<'_>) -> Content {
        let mut items = controls(cx);
        items.push(Content::Rule);
        items.push(Content::Label(key("debug-last")));
        items.extend(self.kept_readouts(cx));
        items.extend(drawing(cx.session()));
        Content::List(items)
    }
}

impl DebugPanel {
    /// The window's readouts, built again only when the window's log moved and 250 ms passed since
    /// the last build; readouts held while it moved ask the window's loop to wake when those
    /// 250 ms end.
    fn kept_readouts(&self, cx: &PanelView<'_>) -> Vec<Content> {
        let (session, window) = (cx.session(), cx.window());
        let generation = session.timing().generation(window);
        let now = Instant::now();
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((built, at, readouts)) = kept.get(&window) {
            let moved = *built != generation;
            if !moved || now.duration_since(*at) < EVERY {
                if moved {
                    session.timing().ask_wake(*at + EVERY);
                }
                return readouts.clone();
            }
        }
        let readouts = readouts(session, window);
        let open = session.windows();
        kept.retain(|kept, _| open.contains(kept));
        kept.insert(window, (generation, now, readouts.clone()));
        readouts
    }
}

fn message(id: &str, args: Vec<(&'static str, String)>) -> Text {
    Text::Message {
        key: TextKey::message(id),
        args,
    }
}

/// The eight readouts, always eight: the window's newest action row's line, its
/// first piece, screen and sharp, its calls and their engine time, the split rule's choice per
/// pass; seconds with two decimals, "—" for a value not met, "…" for one
/// the open action may still meet; with no row every value "—"; then the session's ring
/// readouts of the window, the last pan's served count and the last rest's ring.
pub(crate) fn readouts(session: &Session, window: WindowId) -> Vec<Content> {
    let row = session.timing().last(window);
    let open = row.is_some_and(|row| row.outcome.is_none());
    let seconds = |ms: Option<f64>| match ms {
        Some(ms) => message(
            "panel-timing-seconds",
            vec![("value", format!("{:.2}", ms / 1000.0))],
        ),
        None if open => Text::Plain("…".to_string()),
        None => Text::Plain(NONE.to_string()),
    };
    // A message whose last argument, `end`, is left empty, then `value` in its place.
    let note = |id: &str, mut args: Vec<(&'static str, String)>, end: &'static str, value: Text| {
        args.push((end, String::new()));
        Content::Note(Text::Join(vec![message(id, args), value]))
    };
    let met = |of: fn(&Summary) -> Option<f64>| seconds(row.and_then(of));
    let calls = row.map_or(NONE.to_string(), |row| row.calls.to_string());
    vec![
        Content::Note(row.map_or_else(|| key("panel-timing-none"), crate::panels::action_line)),
        note("debug-first", Vec::new(), "time", met(|row| row.first)),
        note("debug-screen", Vec::new(), "time", met(|row| row.screen)),
        note("debug-sharp", Vec::new(), "time", met(|row| row.sharp)),
        note(
            "debug-calls",
            vec![("calls", calls)],
            "time",
            met(|row| Some(row.engine_ms)),
        ),
        note("debug-pieces", Vec::new(), "pieces", pieces(row)),
        around_served(session, window),
        around_work(session, window, &seconds),
    ]
}

/// Line 7: the pans since the last rest, the visible cells their needs lacked and of
/// those the ones the ring's files served; "—" before any pan.
fn around_served(session: &Session, window: WindowId) -> Content {
    let (served, new) = session.around_readouts(window).0.map_or_else(
        || (NONE.to_string(), NONE.to_string()),
        |(served, new)| (served.to_string(), new.to_string()),
    );
    Content::Note(message(
        "debug-around-served",
        vec![("served", served), ("new", new)],
    ))
}

/// Line 8: the last rest's ring calls and their engine time; "—" before any ring.
fn around_work(
    session: &Session,
    window: WindowId,
    seconds: &dyn Fn(Option<f64>) -> Text,
) -> Content {
    let last = session.around_readouts(window).1;
    let calls = last.map_or(NONE.to_string(), |(calls, _)| calls.to_string());
    let time = match last {
        Some((_, engine)) => seconds(Some(engine.as_secs_f64() * 1000.0)),
        None => Text::Plain(NONE.to_string()),
    };
    Content::Note(Text::Join(vec![
        message(
            "debug-around-work",
            vec![("calls", calls), ("time", String::new())],
        ),
        time,
    ]))
}

/// The last two readouts: what draws the windows and the
/// adapter with its kind; "—" until the application knows them.
fn drawing(session: &Session) -> [Content; 2] {
    let graphics = session.timing().graphics();
    let by = match graphics.map(|graphics| graphics.renderer) {
        Some("processor") => key("debug-drawn-processor"),
        Some("window") => key("debug-drawn-window"),
        Some(_) => key("debug-drawn-card"),
        None => Text::Plain(NONE.to_string()),
    };
    let adapter = graphics.map_or(NONE.to_string(), |graphics| {
        format!("{} ({})", graphics.adapter, graphics.kind)
    });
    [
        Content::Note(Text::Join(vec![
            message("debug-drawn", vec![("by", String::new())]),
            by,
        ])),
        Content::Note(message("debug-adapter", vec![("adapter", adapter)])),
    ]
}

/// The split rule's choice per pass met: `screen <mark>` for the quick pass, `sharp
/// <mark>` for the full one, in that order; "—" with no need.
fn pieces(row: Option<&Summary>) -> Text {
    let passes = ["debug-pass-quick", "debug-pass-full"];
    let mut parts = Vec::new();
    for (id, mark) in passes
        .into_iter()
        .zip(row.map_or([None; 2], |row| row.marks))
    {
        let Some(mark) = mark else {
            continue;
        };
        if !parts.is_empty() {
            parts.push(Text::Plain(" · ".to_string()));
        }
        let mark = match mark {
            Some(CallMark::Blocks(side)) => Text::Plain(side.to_string()),
            Some(CallMark::Whole) => key("log-part-whole"),
            None => key("debug-probing"),
        };
        parts.push(message(id, vec![("mark", String::new())]));
        parts.push(mark);
    }
    if parts.is_empty() {
        Text::Plain(NONE.to_string())
    } else {
        Text::Join(parts)
    }
}

fn key(id: &str) -> Text {
    Text::Key(TextKey::message(id))
}

/// A choice's options: each name's text `<prefix>-<name>` and `command` with `field` set to it.
fn options(
    command: CommandId,
    field: &str,
    names: &[&'static str],
    prefix: &str,
) -> Vec<(Text, Invocation)> {
    names
        .iter()
        .map(|name| {
            let text = key(&format!("{prefix}-{name}"));
            (text, invocation(command, json!({ field: name })))
        })
        .collect()
}

fn invocation(id: CommandId, settings: serde_json::Value) -> Invocation {
    Invocation {
        id: id.as_str().to_string(),
        settings,
    }
}

/// The drawer's controls, from the session at every call: the window's smoothing, the
/// application's Piece Size, ring, order, map for the lens and protection against PDF bombs (a
/// line under it while off), Defaults for those five (disabled while they are the defaults), Stop Drawing, Clear Cache, Keep Timing Logs.
fn controls(cx: &PanelView<'_>) -> Vec<Content> {
    let session = cx.session();
    let mode = session
        .view(cx.window())
        .and_then(|view| super::settings::smoothing_chosen(view.smoothing().mode()));
    let button = |id: CommandId, enabled: bool| Content::Button {
        label: Text::Key(TextKey::command_title(id)),
        run: invocation(id, json!({})),
        enabled,
        tip: None,
    };
    let keep = session.timing().keep();
    let guard = session.start.guard;
    let mut rows = vec![
        Content::Label(key("debug-smoothing")),
        Content::Choice {
            label: key("debug-smoothing"),
            options: super::settings::smoothing_options(super::smoothing::SMOOTHING_SET),
            chosen: mode,
        },
        Content::Label(key("debug-piece")),
        Content::Choice {
            label: key("debug-piece"),
            options: super::settings::piece_options(),
            chosen: session.piece_chosen(),
        },
        Content::Whole(key("debug-around")),
        Content::Choice {
            label: key("debug-around"),
            options: options(
                APP_AROUND,
                "size",
                &Around::ALL.map(Around::name),
                "debug-around",
            ),
            chosen: Around::ALL
                .iter()
                .position(|each| *each == session.around().0),
        },
        Content::Whole(key("debug-rest-order")),
        Content::Choice {
            label: key("debug-rest-order"),
            options: options(
                APP_AROUND_ORDER,
                "order",
                &RestOrder::ALL.map(RestOrder::name),
                "debug-rest",
            ),
            chosen: RestOrder::ALL
                .iter()
                .position(|each| *each == session.around().1),
        },
        Content::Whole(key("debug-map")),
        Content::Choice {
            label: key("debug-map"),
            options: [false, true]
                .map(|on| {
                    let name = if on { "debug-map-on" } else { "debug-map-off" };
                    (key(name), invocation(APP_DEEPER_MAP, json!({ "on": on })))
                })
                .into(),
            chosen: Some(usize::from(session.map_on())),
        },
        Content::Whole(key("debug-guard")),
        Content::Choice {
            label: key("debug-guard"),
            options: [false, true]
                .map(|on| {
                    let name = if on {
                        "debug-guard-on"
                    } else {
                        "debug-guard-off"
                    };
                    (key(name), invocation(APP_GUARD, json!({ "on": on })))
                })
                .into(),
            chosen: Some(usize::from(guard)),
        },
    ];
    if !guard {
        rows.push(Content::Note(key("debug-guard-note")));
    }
    rows.extend([
        button(APP_DEBUG_DEFAULTS, !session.debug_at_defaults()),
        button(crate::DRAW_STOP, true),
        // a hairline between stopping and dropping the cache.
        Content::Rule,
        button(super::settings::APP_CACHE_CLEAR, true),
        Content::Toggle {
            label: key("debug-keep-logs"),
            on: keep,
            run: invocation(super::timing::LOG_KEEP, json!({ "on": !keep })),
            enabled: true,
            hint: None,
        },
    ]);
    rows
}
