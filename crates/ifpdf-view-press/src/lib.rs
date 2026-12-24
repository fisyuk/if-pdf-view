//! Simulate Flexo and Simulate Misregistration (`view.flexo`, `view.misregistration`): built-in
//! extensions on View's interface. Each is a
//! guest with its section, status, settings and commands; the passes stay View's: the guest
//! answers its part of the window's treatment and View prints or shifts the plates by it.

#![forbid(unsafe_code)]

mod flexo;
mod misregistration;

use ifpdf_view_extension::{
    Answer, CommandDecl, Failure, Guest, Invocation, Query, Reach, Response, Text, Unit,
};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use flexo::Flexo;
pub use misregistration::Misregistration;

/// Simulate Flexo, made for its registration as a built-in extension.
pub fn flexo() -> Box<dyn Guest> {
    Box::new(Flexo)
}

/// Simulate Misregistration, made for its registration as a built-in extension.
pub fn misregistration() -> Box<dyn Guest> {
    Box::new(Misregistration)
}

/// A command's output when it has nothing to say.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoOutput {}

/// The unit of a length a command's settings carry: `mm`, `in`, `pt`, millimeters when left out,
/// as View's own settings name them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
enum Units {
    #[default]
    #[serde(rename = "mm")]
    Millimeters,
    #[serde(rename = "in")]
    Inches,
    #[serde(rename = "pt")]
    Points,
}

impl Units {
    /// The interface's unit of the same name.
    fn unit(self) -> Unit {
        match self {
            Units::Millimeters => Unit::Millimeters,
            Units::Inches => Unit::Inches,
            Units::Points => Unit::Points,
        }
    }

    /// The settings' unit of an interface's unit.
    fn of(unit: Unit) -> Units {
        match unit {
            Unit::Millimeters => Units::Millimeters,
            Unit::Inches => Units::Inches,
            Unit::Points => Units::Points,
        }
    }
}

fn schema<T: JsonSchema>() -> Value {
    schemars::schema_for!(T).to_value()
}

/// A command as View declares its own: no menu place, chord or button, not offered to MCP.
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
    serde_json::from_value(value).map_err(|error| {
        Failure::new("command.settings")
            .arg("id", id)
            .arg("reason", error)
    })
}

/// View's answer was not the one its query takes.
fn out_of_place(id: &str, query: &str) -> Failure {
    Failure::new("extension.failed")
        .arg("id", id)
        .arg("reason", format!("an answer out of place to `{query}`"))
}

/// The guest's own settings as kept, `T`'s defaults where none are kept or they do not read.
fn kept<T: DeserializeOwned + Default>(id: &str, reach: &mut dyn Reach) -> Result<T, Failure> {
    match reach.ask(Query::Settings)? {
        Answer::Settings(value) => Ok(serde_json::from_value(value).unwrap_or_default()),
        _ => Err(out_of_place(id, "settings")),
    }
}

/// Keeps the guest's own settings; only during a command's run.
fn save(id: &str, reach: &mut dyn Reach, settings: &impl Serialize) -> Result<(), Failure> {
    let settings = serde_json::to_value(settings).map_err(|error| {
        Failure::new("extension.failed")
            .arg("id", id)
            .arg("reason", error)
    })?;
    match reach.ask(Query::Save { settings })? {
        Answer::Done => Ok(()),
        _ => Err(out_of_place(id, "save")),
    }
}

/// The application's unit of lengths.
fn unit(id: &str, reach: &mut dyn Reach) -> Result<Unit, Failure> {
    match reach.ask(Query::Unit)? {
        Answer::Unit(unit) => Ok(unit),
        _ => Err(out_of_place(id, "unit")),
    }
}

/// A command's output with nothing to say.
fn done() -> Response {
    Response::Output(serde_json::json!({}))
}

fn run(id: &str, settings: Value) -> Invocation {
    Invocation {
        id: id.to_string(),
        settings,
    }
}

/// The message `id` of View's texts.
fn key(id: &str) -> Text {
    Text::Key(id.to_string())
}
