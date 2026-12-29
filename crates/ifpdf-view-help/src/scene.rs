//! The parser of a scene file: the script of a picture.
//! The Window crate runs it.

use serde_json::Value;

use crate::page::{ParseError, is_code_id, lines};
use crate::{SAMPLES, sample};

/// How a text of a `run`'s settings begins that stands for the path of the sample file it names.
pub const SAMPLE_PATH: &str = "sample:";
/// The command that opens the Settings window, whose tab `crop settings` shows.
const SETTINGS: &str = "app.settings";
/// Its tab whose numbers are this computer's: no picture.
const NO_PICTURE: &str = "memory";
/// The least and the most pictures of a scene with a `state`.
const STATES: (usize, usize) = (2, 4);
/// The least and the most inner width of a scene's window, logical pixels.
pub const WIDTHS: (u32, u32) = (640, 1600);
/// The least and the most inner height.
pub const HEIGHTS: (u32, u32) = (400, 1000);

/// What a picture shows of the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Crop {
    Window,
    Document,
    Toolbar,
    Options,
    Section(String),
    Drawer(String),
    /// The Settings window, whole.
    Settings,
    /// The window that asks about the opened file, whole.
    Question,
}

impl Crop {
    /// A window of its own beside the document's: no callout and no state goes with it.
    pub fn own_window(&self) -> bool {
        matches!(self, Crop::Settings | Crop::Question)
    }
}

/// The place a callout points at.
#[derive(Clone, Debug, PartialEq)]
pub enum Anchor {
    /// The toolbar button of a tool or a command.
    Button(String),
    /// A side panel section's header.
    Section(String),
    /// A drawer's title line.
    Drawer(String),
    /// A check's icon in the Quality Control section, or a switch's beside them, by its command.
    Check(String),
    /// The first control in the crop that runs the command.
    Control(String),
    /// The tool options bar.
    Options,
    /// The status line.
    Status,
    /// A point of the current page in points, PDF user space.
    Page(f64, f64),
}

/// The side of its target a callout's badge stands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Above,
    Below,
    Left,
    Right,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::Above, Side::Below, Side::Left, Side::Right];

    /// The word of a scene file.
    pub fn word(self) -> &'static str {
        match self {
            Side::Above => "above",
            Side::Below => "below",
            Side::Left => "left",
            Side::Right => "right",
        }
    }

    /// The side `word` names.
    pub fn of(word: &str) -> Option<Side> {
        Side::ALL.into_iter().find(|side| side.word() == word)
    }
}

/// A callout: what it points at, and the side its badge stands on; none: the program's choice.
#[derive(Clone, Debug, PartialEq)]
pub struct Callout {
    pub anchor: Anchor,
    pub side: Option<Side>,
}

/// A scene as written.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    /// The file of `samples/` it opens.
    pub sample: String,
    /// The inner size in logical pixels.
    pub window: (u32, u32),
    /// The commands in order, with their settings (an empty object when none is written).
    pub runs: Vec<(String, Value)>,
    /// Where the pointer rests after the runs: a point of the current page in points, PDF user space.
    pub pointer: Option<(f64, f64)>,
    /// For each `state` the number of runs before it; empty for a scene of one picture.
    pub states: Vec<usize>,
    pub crop: Crop,
    /// The callouts, numbered from 1 in this order.
    pub callouts: Vec<Callout>,
    /// What the picture shows, in English and in Russian, for someone who does not see it.
    pub alt_en: Option<String>,
    pub alt_ru: Option<String>,
}

/// Parses a scene file.
pub fn parse_scene(text: &str) -> Result<Scene, ParseError> {
    let fail = |line: usize, text: String| ParseError { line, text };
    let mut opened = None;
    let mut window = None;
    let mut runs = Vec::new();
    let mut crop = None;
    let mut callouts = Vec::new();
    let mut states = Vec::new();
    let mut pointer = None;
    // The lines of the last run, the last state, the last callout, the crop and the pointer.
    let (mut run_at, mut state_at, mut callout_at, mut crop_at) = (0, 0, 0, 0);
    let mut pointer_at = 0;
    let (mut alt_en, mut alt_ru) = (None, None);
    for (i, line) in lines(text)?.into_iter().enumerate() {
        let number = i + 1;
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        if opened.is_none() && word != "sample" {
            return Err(fail(number, "`sample <name>` comes first".into()));
        }
        if word != "alt" && (alt_en.is_some() || alt_ru.is_some()) {
            return Err(fail(number, "the `alt` lines come last".into()));
        }
        match word {
            "sample" if opened.is_some() => {
                return Err(fail(number, "`sample` twice".into()));
            }
            "sample" => {
                let file = if rest.contains('.') {
                    rest.to_string()
                } else {
                    format!("{rest}.pdf")
                };
                known_sample(&file).map_err(|text| fail(number, text))?;
                opened = Some(file);
            }
            "window" if window.is_some() => return Err(fail(number, "`window` twice".into())),
            "window" => {
                let size: Vec<u32> = rest.split(' ').filter_map(|n| n.parse().ok()).collect();
                match size[..] {
                    [w, h]
                        if (WIDTHS.0..=WIDTHS.1).contains(&w)
                            && (HEIGHTS.0..=HEIGHTS.1).contains(&h)
                            && rest.split(' ').count() == 2 =>
                    {
                        window = Some((w, h));
                    }
                    _ => {
                        return Err(fail(
                            number,
                            format!(
                                "`window <width> <height>`, {} to {} by {} to {}",
                                WIDTHS.0, WIDTHS.1, HEIGHTS.0, HEIGHTS.1
                            ),
                        ));
                    }
                }
            }
            "run" => {
                let (id, settings) = rest.split_once(' ').unwrap_or((rest, ""));
                if !is_code_id(id) {
                    return Err(fail(number, format!("`run {id}`: no command id")));
                }
                let settings = if settings.is_empty() {
                    Value::Object(serde_json::Map::new())
                } else {
                    match serde_json::from_str::<Value>(settings) {
                        Ok(value @ Value::Object(_)) => value,
                        _ => {
                            return Err(fail(
                                number,
                                format!("`run {id}`: the settings are one JSON object"),
                            ));
                        }
                    }
                };
                for text in settings
                    .as_object()
                    .into_iter()
                    .flat_map(|map| map.values())
                {
                    if let Some(file) = text.as_str().and_then(|t| t.strip_prefix(SAMPLE_PATH)) {
                        known_sample(file).map_err(|text| fail(number, text))?;
                    }
                }
                run_at = number;
                runs.push((id.to_string(), settings));
            }
            "state" if rest.is_empty() => {
                state_at = number;
                states.push(runs.len());
            }
            "pointer" if pointer.is_some() => return Err(fail(number, "`pointer` twice".into())),
            "pointer" => {
                pointer_at = number;
                let point = point_of(rest)
                    .ok_or_else(|| fail(number, "`pointer <x> <y>`: a point of the page".into()))?;
                pointer = Some(point);
            }
            "crop" if crop.is_some() => return Err(fail(number, "one `crop`".into())),
            "crop" => {
                let (kind, id) = rest.split_once(' ').unwrap_or((rest, ""));
                crop_at = number;
                crop = Some(match (kind, is_code_id(id)) {
                    ("window", _) if id.is_empty() => Crop::Window,
                    ("document", _) if id.is_empty() => Crop::Document,
                    ("toolbar", _) if id.is_empty() => Crop::Toolbar,
                    ("options", _) if id.is_empty() => Crop::Options,
                    ("settings", _) if id.is_empty() => Crop::Settings,
                    ("question", _) if id.is_empty() => Crop::Question,
                    ("section", true) => Crop::Section(id.to_string()),
                    ("drawer", true) => Crop::Drawer(id.to_string()),
                    _ => {
                        return Err(fail(
                            number,
                            "`crop` is `window`, `document`, `toolbar`, `options`, \
                             `section <panel id>`, `drawer <panel id>`, `settings` or `question`"
                                .into(),
                        ));
                    }
                });
            }
            "callout" => {
                let (n, anchor) = rest.split_once(' ').unwrap_or((rest, ""));
                if n.parse::<usize>().ok() != Some(callouts.len() + 1) {
                    return Err(fail(
                        number,
                        format!("callout {}: numbered from 1 in order", callouts.len() + 1),
                    ));
                }
                callout_at = number;
                callouts.push(callout_of(anchor).ok_or_else(|| {
                    fail(
                        number,
                        "an anchor is `button <id>`, `section <panel id>`, `drawer <panel id>`, \
                         `check <check or command id>`, `control <command id>`, `options`, \
                         `status` or `page <x> <y>`; after it at most a side, `above`, `below`, `left` or `right`"
                            .into(),
                    )
                })?);
            }
            "alt" => {
                add_alt(rest, &mut alt_en, &mut alt_ru).map_err(|text| fail(number, text))?;
            }
            _ => {
                return Err(fail(
                    number,
                    format!(
                        "unknown statement `{line}`: `sample`, `window`, `run`, `state`, \
                         `pointer`, `crop`, `callout`, `alt`"
                    ),
                ));
            }
        }
    }
    let last = text.lines().count().max(1);
    let crop = crop.ok_or_else(|| fail(last, "no `crop`".into()))?;
    if !states.is_empty() && !(STATES.0..=STATES.1).contains(&states.len()) {
        return Err(fail(
            state_at,
            format!("{} to {} `state`, or none", STATES.0, STATES.1),
        ));
    }
    if states.last().is_some_and(|before| *before < runs.len()) {
        return Err(fail(run_at, "no `run` after the last `state`".into()));
    }
    if pointer.is_some() && run_at > pointer_at {
        return Err(fail(run_at, "no `run` after the `pointer`".into()));
    }
    if pointer.is_some() && (crop.own_window() || !states.is_empty()) {
        return Err(fail(
            pointer_at,
            format!("no `pointer` with a `state`, {OWN_WINDOWS}"),
        ));
    }
    if !states.is_empty() && crop.own_window() {
        return Err(fail(state_at, format!("no `state` with {OWN_WINDOWS}")));
    }
    if !callouts.is_empty() && (crop.own_window() || !states.is_empty()) {
        return Err(fail(
            callout_at,
            format!("no callout with a `state`, {OWN_WINDOWS}"),
        ));
    }
    if crop == Crop::Settings {
        let tabs = || {
            runs.iter()
                .filter(|(id, _)| id == SETTINGS)
                .map(|(_, settings)| &settings["tab"])
        };
        if !tabs().any(Value::is_string) || tabs().any(|tab| tab == NO_PICTURE) {
            return Err(fail(
                crop_at,
                format!(
                    "`crop settings` needs `run {SETTINGS} {{\"tab\":\"<id>\"}}`, not the tab \
                     `{NO_PICTURE}`"
                ),
            ));
        }
    }
    Ok(Scene {
        sample: opened.ok_or_else(|| fail(1, "no `sample <name>`".into()))?,
        window: window.ok_or_else(|| fail(last, "no `window <width> <height>`".into()))?,
        runs,
        pointer,
        states,
        crop,
        callouts,
        alt_en,
        alt_ru,
    })
}

/// The crops of a window of its own, as an error names them.
const OWN_WINDOWS: &str = "`crop settings` or `crop question`";

/// Refuses a file that is not one of `samples/`.
fn known_sample(file: &str) -> Result<(), String> {
    if sample(file).is_some() {
        return Ok(());
    }
    let files: Vec<&str> = SAMPLES.iter().map(|(file, _)| *file).collect();
    Err(format!("no sample `{file}`: {}", files.join(", ")))
}

/// Takes what follows the word of an `alt` statement; else what is wrong with it.
fn add_alt(rest: &str, en: &mut Option<String>, ru: &mut Option<String>) -> Result<(), String> {
    let (language, sentence) = rest.split_once(' ').unwrap_or((rest, ""));
    let alt = match language {
        "en" if en.is_none() && ru.is_none() => en,
        "ru" if ru.is_none() => ru,
        _ => return Err("`alt en <sentence>`, then `alt ru <sentence>`, each once".into()),
    };
    if sentence.trim().is_empty() || sentence.trim() != sentence {
        return Err(format!(
            "`alt {language}`: one sentence, one blank before it"
        ));
    }
    *alt = Some(sentence.to_string());
    Ok(())
}

/// The file of a diagram's words: its two `alt` statements, English and Russian, and no other.
pub(crate) fn parse_alts(text: &str) -> Result<(String, String), ParseError> {
    let (mut en, mut ru) = (None, None);
    let lines = lines(text)?;
    for (at, line) in lines.iter().enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let told = match line.strip_prefix("alt ") {
            Some(rest) => add_alt(rest, &mut en, &mut ru),
            None => Err("a diagram has `alt en` and `alt ru` alone".to_string()),
        };
        told.map_err(|text| ParseError { line: at + 1, text })?;
    }
    match (en, ru) {
        (Some(en), Some(ru)) => Ok((en, ru)),
        (en, _) => Err(ParseError {
            line: lines.len(),
            text: format!(
                "no `alt {} <sentence>`",
                if en.is_none() { "en" } else { "ru" }
            ),
        }),
    }
}

/// An anchor with the side after it, if one is.
fn callout_of(text: &str) -> Option<Callout> {
    let sided = (text.rsplit_once(' ')).and_then(|(anchor, word)| Some((anchor, Side::of(word)?)));
    let (anchor, side) = sided.map_or((text, None), |(anchor, side)| (anchor, Some(side)));
    let anchor = anchor_of(anchor)?;
    Some(Callout { anchor, side })
}

fn anchor_of(text: &str) -> Option<Anchor> {
    let (kind, rest) = text.split_once(' ').unwrap_or((text, ""));
    let id = || is_code_id(rest).then(|| rest.to_string());
    match kind {
        "button" => id().map(Anchor::Button),
        "section" => id().map(Anchor::Section),
        "drawer" => id().map(Anchor::Drawer),
        "check" => id().map(Anchor::Check),
        "control" => id().map(Anchor::Control),
        "options" if rest.is_empty() => Some(Anchor::Options),
        "status" if rest.is_empty() => Some(Anchor::Status),
        "page" => point_of(rest).map(|(x, y)| Anchor::Page(x, y)),
        _ => None,
    }
}

/// `<x> <y>`: a point of the page, two finite numbers.
fn point_of(text: &str) -> Option<(f64, f64)> {
    let (x, y) = text.split_once(' ')?;
    let (x, y) = (x.parse::<f64>().ok()?, y.parse::<f64>().ok()?);
    (x.is_finite() && y.is_finite()).then_some((x, y))
}
