//! Barcodes (`view.barcodes`): a built-in extension on View's interface,
//! and what any finder of codes builds its commands, rows and
//! pop-ups with ([`common`]).

#![forbid(unsafe_code)]

pub mod barcodes;
pub mod common;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How far a page's search is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum CodeState {
    /// For the picture of the window to be whole.
    Waiting,
    Looking,
    Done,
    /// Ended before its end, or never begun.
    Stopped,
    Failed,
}

/// The settings of a command of a page, as `barcodes.list`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CodesPageSettings {
    /// The page, from 1; the window's by default.
    #[serde(default)]
    pub page: Option<usize>,
}

/// The settings of `barcodes.show`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CodeShowSettings {
    /// The row, from 1; none closes the open one.
    #[serde(default)]
    pub row: Option<usize>,
    /// The page of the row, from 1; the window's by default.
    #[serde(default)]
    pub page: Option<usize>,
    /// Of the open row, the code to go on to from the current one, round; left out, the current
    /// one. A row not open leads to its first code.
    #[serde(default)]
    pub go: Option<CodeGo>,
}

/// Which of the equal codes of the open row `barcodes.show` goes on to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum CodeGo {
    Next,
    Previous,
}

/// The settings of `barcodes.rows`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CodeRowsSettings {
    /// Every row, not the first ones alone.
    pub all: bool,
}

/// The settings of a command that turns one thing on or off, as `barcodes.popups`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SwitchSettings {
    /// On or off; left out, the other.
    pub on: Option<bool>,
}
