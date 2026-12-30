//! Custom Ink Opacity, the extension `view.opacity`: the user's own opacity, 1 to 99 percent, of an
//! ink and of a printing method. View makes the fields, in the ink's window and in the list of
//! printing methods in Settings, shows the page with each number and takes the percents back; the
//! guest gives each field its command and says which numbers are taken. While the guest is on, View
//! also lets methods be added to that list and their kinds chosen.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

use ifpdf_view_extension::{
    About, CommandDecl, Content, Declaration, Effect, Failure, Guest, Invocation, Reach, Request,
    Response, Text,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The extension's id.
pub const OPACITY: &str = "view.opacity";
/// The command that sets the percent of an ink.
pub const INK_OPACITY: &str = "ink.opacity";
/// The command that sets the percent of a printing method.
pub const METHOD_OPACITY: &str = "method.opacity";

/// The settings of `ink.opacity`.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OpacitySettings {
    /// The ink's name, as the Inks panel has it.
    pub ink: String,
    /// How much it covers the inks under it, in percent: 1 to 99.
    pub percent: u8,
}

/// The settings of `method.opacity`.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MethodOpacitySettings {
    /// The printing method: the id of a built-in one, `flexo`, or the name of another.
    pub method: String,
    /// How much its spot inks cover the inks under them, in percent: 1 to 99.
    pub percent: u8,
}

/// The output of a command that gives none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct NoOutput {}

/// The guest, as the program registers it.
pub fn guest() -> Box<dyn Guest> {
    Box::new(Opacity)
}

struct Opacity;

/// View stops an extension that gives another number than 1 to 99: it is refused here.
fn run(id: &str, value: Value) -> Result<Response, Failure> {
    let refused = |reason: String| {
        Failure::new("command.settings")
            .arg("id", id)
            .arg("reason", reason)
    };
    let unread = |error: serde_json::Error| refused(error.to_string());
    let (percent, effect) = match id {
        INK_OPACITY => {
            let OpacitySettings { ink, percent } = serde_json::from_value(value).map_err(unread)?;
            let effect = Effect::Opacity {
                ink,
                percent: Some(percent),
            };
            (percent, effect)
        }
        METHOD_OPACITY => {
            let MethodOpacitySettings { method, percent } =
                serde_json::from_value(value).map_err(unread)?;
            (percent, Effect::MethodOpacity { method, percent })
        }
        _ => {
            return Err(Failure::new("extension.failed")
                .arg("id", OPACITY)
                .arg("reason", format!("no command `{id}`")));
        }
    };
    if !(1..=99).contains(&percent) {
        return Err(refused(format!("`percent` is {percent}, not 1 to 99")));
    }
    Ok(Response::Ran {
        output: json!({}),
        effects: vec![effect],
    })
}

/// The field of a number that is `percent` now and that `run` sets. View takes the command, the key
/// and the steps, and in the ink's window the tip.
fn field(run: Invocation, percent: u8) -> Content {
    let nothing = || Text::Plain(String::new());
    let amount = Content::Amount {
        label: nothing(),
        value: f64::from(percent),
        decimals: 0,
        unit: nothing(),
        tip: Some(Text::Key("ink-opacity-range".to_string())),
        run,
        key: "percent".to_string(),
        enabled: true,
        length: None,
        check: None,
        range: None,
    };
    Content::Stepped {
        amount: Box::new(amount),
        step: [1.0, 10.0],
    }
}

/// `command` with what it sets the percent of; the field adds the percent.
fn sets(command: &str, settings: Value) -> Invocation {
    Invocation {
        id: command.to_string(),
        settings,
    }
}

fn command<S: JsonSchema>(id: &str) -> CommandDecl {
    CommandDecl {
        id: id.to_string(),
        settings: schemars::schema_for!(S).to_value(),
        output: schemars::schema_for!(NoOutput).to_value(),
        mcp: false,
        refused_waiting: false,
        ..Default::default()
    }
}

impl Guest for Opacity {
    fn declare(&self) -> Declaration {
        Declaration {
            about: About {
                id: OPACITY.to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                author: "ifPDF View".to_string(),
                name: "extension-view-opacity".to_string(),
                about: "extension-view-opacity-about".to_string(),
            },
            commands: vec![
                command::<OpacitySettings>(INK_OPACITY),
                command::<MethodOpacitySettings>(METHOD_OPACITY),
            ],
            opacity: true,
            ..Default::default()
        }
    }

    fn handle(&mut self, _: &mut dyn Reach, request: Request) -> Result<Response, Failure> {
        Ok(match request {
            Request::Run {
                command, settings, ..
            } => return run(&command, settings),
            // Any ink takes a percent, a process ink too.
            Request::InkOpacity { ink, percent, .. } => {
                let run = sets(INK_OPACITY, json!({ "ink": ink }));
                Response::Content(Some(field(run, percent)))
            }
            Request::MethodOpacity { method, percent } => {
                let run = sets(METHOD_OPACITY, json!({ "method": method }));
                Response::Content(Some(field(run, percent)))
            }
            // The requests of what it does not hold: nothing to do.
            _ => Response::Done,
        })
    }
}
