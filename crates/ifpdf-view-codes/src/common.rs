//! What a finder of codes builds its commands, rows and pop-ups with, owned by no one tool:
//! one thing looks and acts the same in each, an extension's
//! from outside this repository too.

use ifpdf_view_extension::{self as wire, Content, Failure, Invocation, Text};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The mark of a fault: a triangle with an exclamation mark (the core's `WRONG_ICON`).
pub const WRONG_ICON: &str = "M12 4L21 20H3ZM12 10V14.5M12 17V17.5";

/// The gray of a tag that marks no code: the frame held.
const GRAY: [u8; 3] = [128, 128, 128];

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

/// No settings.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoSettings {}

/// No output.
#[derive(Serialize, JsonSchema)]
pub struct NoOutput {}

fn schema<T: JsonSchema>() -> Value {
    schemars::schema_for!(T).to_value()
}

/// A command declared: its id, its schemas, whether the MCP server offers it.
pub fn command<S: JsonSchema, O: JsonSchema>(id: &str, mcp: bool) -> wire::CommandDecl {
    wire::CommandDecl {
        id: id.to_string(),
        settings: schema::<S>(),
        output: schema::<O>(),
        menu: None,
        chord: None,
        toolbar: None,
        mcp,
        ..Default::default()
    }
}

/// A command with its settings.
pub fn run(id: &str, settings: Value) -> Invocation {
    Invocation {
        id: id.to_string(),
        settings,
    }
}

/// A text by its message id.
pub fn key(id: &str) -> Text {
    Text::Key(id.to_string())
}

/// A text by its message id and its arguments.
pub fn message(id: &str, args: &[(&str, String)]) -> Text {
    Text::message(id, args.to_vec())
}

/// The part done in whole percent.
pub fn percent(part: f64) -> String {
    ((part * 100.0) as u32).to_string()
}

/// A text button alone on its line, `depth` steps in.
pub fn button(depth: u8, label: Text, run: Invocation) -> Content {
    Content::Buttons {
        depth,
        first: (label, run),
        second: None,
    }
}

/// View's error as it reads: `code: name = value, …` (the core's `Error`'s display).
pub fn error_line(error: &Failure) -> String {
    let mut out = error.key.clone();
    for (index, (name, value)) in error.args.iter().enumerate() {
        out.push_str(if index == 0 { ": " } else { ", " });
        out.push_str(&format!("{name} = {value}"));
    }
    out
}

/// The text of a failure, by its code.
pub fn error_text(error: &Failure) -> Text {
    Text::Message {
        key: format!("error-{}", error.key.replace('.', "-")),
        args: error.args.clone(),
    }
}

/// The words of a frame not read: waiting, reading late, failed; none for one read or just begun.
pub fn frame_words(held: &wire::Held, wait: &str, reading: &str) -> Option<Text> {
    match held.state {
        wire::HeldState::Waiting => Some(key(wait)),
        wire::HeldState::Reading if held.late => Some(key(reading)),
        wire::HeldState::Reading | wire::HeldState::Read => None,
        wire::HeldState::Failed => held.failed.as_ref().map(error_text),
    }
}

/// The corners of a thing of the page moved into the copy the frame was dragged in: the frame as
/// dragged against the same at home, in shown points.
pub fn moved_by_copy(
    shows: &wire::Shows,
    held: &wire::Held,
    corners: [[f64; 2]; 4],
) -> Option<[[f64; 2]; 4]> {
    let device = shows.device?;
    let back = wire::invert(device)?;
    let [left, bottom, right, top] = held.rect;
    let a = wire::apply(device, [left, top]);
    let b = wire::apply(device, [right, bottom]);
    let at = [a[0].min(b[0]), a[1].min(b[1])];
    let [dx, dy] = [at[0] - held.home[0], at[1] - held.home[1]];
    let mut out = corners;
    for corner in &mut out {
        let [x, y] = wire::apply(device, *corner);
        *corner = wire::apply(back, [x + dx, y + dy]);
    }
    Some(out)
}

/// A tag at the frame held, gray, with `rows`.
pub fn said(held: &wire::Held, rows: Vec<Content>) -> wire::Tag {
    let [left, bottom, right, top] = held.rect;
    wire::Tag {
        corners: [[left, bottom], [left, top], [right, top], [right, bottom]],
        page: held.page,
        rows: Content::List(rows),
        color: GRAY,
        wrong: false,
        first: false,
    }
}

/// The first line of a pop-up among several: the list's triangle, the type and the content; a
/// press on it runs `run`.
pub fn popup_line(text: Text, folded: bool, run: wire::Invocation) -> Content {
    Content::Row {
        items: vec![
            Content::Fold {
                depth: 0,
                folded: Some(folded),
                run: Some(run.clone()),
                label: key("command-barcodes-popup"),
            },
            Content::Middle(text),
        ],
        selected: false,
        dimmed: false,
        tooltip: None,
        run: Some(run),
        context: None,
        tree: None,
        hover: None,
    }
}
