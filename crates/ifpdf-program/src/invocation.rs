//! A command to run, by its id and its settings, and the command every program of files has.

use serde_json::Value;

use crate::CommandId;

pub const OPEN: CommandId = CommandId::new("file.open");

/// A command to run: its id and its settings as a JSON object. A tool or a panel changes
/// nothing itself: it returns an invocation, so every change goes through the registry and can
/// be a step of an action.
#[derive(Clone, Debug, PartialEq)]
pub struct Invocation {
    pub id: String,
    pub settings: Value,
}

impl Invocation {
    /// The command `id` with no settings: a chord's or a button's way to run a command.
    pub fn bare(id: impl Into<String>) -> Invocation {
        Invocation {
            id: id.into(),
            settings: Value::Object(serde_json::Map::new()),
        }
    }

    /// `file.open` of a local path: the Window's way for a path from the file dialog, a drop,
    /// "open with" or the command line, so the Window never builds settings itself.
    pub fn open_path(path: &str) -> Invocation {
        Invocation {
            id: crate::OPEN.as_str().to_string(),
            settings: serde_json::json!({ "path": path }),
        }
    }

    /// [`Invocation::open_path`] of a file brought to the window's document: the Window gives it for
    /// one that both a command takes and a format opens.
    pub fn open_onto_document(path: &str) -> Invocation {
        Invocation {
            id: crate::OPEN.as_str().to_string(),
            settings: serde_json::json!({ "path": path, "onto_document": true }),
        }
    }
}
