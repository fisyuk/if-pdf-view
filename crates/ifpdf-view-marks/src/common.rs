//! What the three guests share: their queries of View, their settings' load and save, their
//! commands' declarations and the percent line of their sections. The look line every tool with
//! marks takes is `ifpdf_view_guests::look`'s.

use ifpdf_view_extension::{
    Answer, CheckDecl, CheckGroup, CommandDecl, Content, Failure, Icon, InkKind, Inks, Invocation,
    Native, Press, Query, Reach, Reply, Response, Shows, Text,
};
use ifpdf_view_guests::look::{self, ColorSettings, FadingSettings};
use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::ask::{CoverageAsk, PageCheck};

/// The output of every command of the three: nothing.
#[derive(Serialize, JsonSchema)]
pub(crate) struct NoOutput {}

/// A command of the application, in no menu, with no chord, not offered by the MCP server, as each
/// of them was before it moved.
pub(crate) fn command<S: JsonSchema>(id: &str) -> CommandDecl {
    CommandDecl {
        id: id.to_string(),
        settings: schemars::schema_for!(S).to_value(),
        output: schemars::schema_for!(NoOutput).to_value(),
        menu: None,
        chord: None,
        toolbar: None,
        mcp: false,
        ..Default::default()
    }
}

/// A quality control tool of the group Find, with no tool of its own.
pub(crate) fn check(id: &str, icon: &str) -> CheckDecl {
    CheckDecl {
        id: id.to_string(),
        group: CheckGroup::Find,
        icon: Icon(icon.to_string()),
        tool: None,
    }
}

/// The settings of a command, refused as View refuses a command's settings.
pub(crate) fn settings<S: DeserializeOwned>(id: &str, value: Value) -> Result<S, Failure> {
    serde_json::from_value(value).map_err(|error| settings_error(id, error))
}

pub(crate) fn settings_error(id: &str, reason: impl std::fmt::Display) -> Failure {
    Failure::new("command.settings")
        .arg("id", id)
        .arg("reason", reason)
}

/// The color a command's settings ask, refused as its settings are.
pub(crate) fn color_of(id: &str, value: Value) -> Result<[u8; 3], Failure> {
    let asked: ColorSettings = settings(id, value)?;
    asked.rgb().map_err(|reason| settings_error(id, reason))
}

/// The Fading a command's settings ask, clamped to 0 to 100.
pub(crate) fn fading_of(id: &str, value: Value) -> Result<u32, Failure> {
    let asked: FadingSettings = settings(id, value)?;
    Ok(look::clamp_fading(asked.percent))
}

/// A request of no command of the extension `of`.
pub(crate) fn no_command(of: &str, command: &str) -> Failure {
    Failure::new("extension.failed")
        .arg("id", of)
        .arg("reason", format!("no command `{command}`"))
}

/// View's answer was not the one its query takes.
fn out_of_place(of: &str, query: &str) -> Failure {
    Failure::new("extension.failed")
        .arg("id", of)
        .arg("reason", format!("an answer out of place to `{query}`"))
}

/// The extension's settings as View keeps them: `null` while it has none.
pub(crate) fn stored(reach: &mut dyn Reach, of: &str) -> Result<Value, Failure> {
    match reach.ask(Query::Settings)? {
        Answer::Settings(settings) => Ok(settings),
        _ => Err(out_of_place(of, "settings")),
    }
}

/// Keeps the extension's settings, during a command's run.
pub(crate) fn save(
    reach: &mut dyn Reach,
    of: &str,
    settings: Map<String, Value>,
) -> Result<(), Failure> {
    match reach.ask(Query::Save {
        settings: Value::Object(settings),
    })? {
        Answer::Done => Ok(()),
        _ => Err(out_of_place(of, "save")),
    }
}

/// What the window shows; `None` with no document.
pub(crate) fn shows(
    reach: &mut dyn Reach,
    of: &str,
    window: u64,
) -> Result<Option<Shows>, Failure> {
    match reach.ask(Query::Shows { window })? {
        Answer::Shows(shows) => Ok(shows),
        _ => Err(out_of_place(of, "shows")),
    }
}

/// The measurement resolution in ppi, the Inkspector's, with no document too.
pub(crate) fn measured_ppi(reach: &mut dyn Reach, of: &str, window: u64) -> Result<u32, Failure> {
    match reach.ask(Query::Meter { window })? {
        Answer::Meter(Some(meter)) => Ok(meter.ppi),
        _ => Err(out_of_place(of, "meter")),
    }
}

/// How far the check of the window's page is; `None` where the view's tiles alone mark.
pub(crate) fn page_check(
    reach: &mut dyn Reach,
    of: &str,
    window: u64,
) -> Result<Option<PageCheck>, Failure> {
    let answer = reach.ask(Query::Native(Native::new(CoverageAsk(window))))?;
    let check = match &answer {
        Answer::Native(native) => native.of::<Option<PageCheck>>(),
        _ => None,
    };
    check.copied().ok_or_else(|| out_of_place(of, "native"))
}

/// Whether the picture the window shows carries its present marking.
pub(crate) fn checked(reach: &mut dyn Reach, of: &str, window: u64) -> Result<bool, Failure> {
    match reach.ask(Query::Checked { window })? {
        Answer::Checked(checked) => Ok(checked),
        _ => Err(out_of_place(of, "checked")),
    }
}

/// The window's inks; `None` with no document.
pub(crate) fn inks(reach: &mut dyn Reach, of: &str, window: u64) -> Result<Option<Inks>, Failure> {
    match reach.ask(Query::Inks { window })? {
        Answer::Inks(inks) => Ok(inks),
        _ => Err(out_of_place(of, "inks")),
    }
}

/// The number of the printing inks shown, those that View's passes of Highlight Break and
/// Highlight Overprints ask: every ink shown but the Technical ones.
pub(crate) fn printing(inks: &Inks) -> usize {
    let shown = inks.inks.iter();
    shown.filter(|ink| ink.kind != InkKind::Technical).count()
}

/// The press: the minimum dot and the curve, the core's.
pub(crate) fn press(reach: &mut dyn Reach, of: &str) -> Result<Press, Failure> {
    match reach.ask(Query::Press)? {
        Answer::Press(press) => Ok(press),
        _ => Err(out_of_place(of, "press")),
    }
}

/// A message of View's tables.
pub(crate) fn key(id: &str) -> Text {
    Text::Key(id.to_string())
}

pub(crate) fn run(id: &str, settings: Value) -> Invocation {
    Invocation {
        id: id.to_string(),
        settings,
    }
}

/// The answer to View's picker of a mark's color: titled `title`, at
/// `color`, its run the color's command with the settings asked but the color.
pub(crate) fn pick(title: Text, color: [u8; 3], command: &str, mut settings: Value) -> Response {
    if let Some(settings) = settings.as_object_mut() {
        for name in ["color", "r", "g", "b"] {
            settings.remove(name);
        }
    }
    Response::Reply(Reply::Pick {
        title,
        color,
        run: run(command, settings),
    })
}

/// A number in percent among a tool's settings, set by `set`'s setting `percent`.
pub(crate) fn percent_line(label: &str, value: f64, decimals: u8, set: &str) -> Content {
    Content::Amount {
        label: key(label),
        value,
        decimals,
        unit: Text::Plain("%".to_string()),
        tip: None,
        run: run(set, json!({ "percent": value })),
        key: "percent".to_string(),
        enabled: true,
        length: None,
        range: None,
        check: None,
    }
}

/// The settings written, `None` where nothing differs from the defaults: the keys before kept
/// nothing of the extension.
pub(crate) fn written(settings: Map<String, Value>) -> Option<Value> {
    (!settings.is_empty()).then_some(Value::Object(settings))
}
