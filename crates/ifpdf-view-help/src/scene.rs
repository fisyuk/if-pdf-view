//! The parser of a scene file: the script of a picture.
//! The Window crate runs it.

use serde_json::Value;

use crate::page::{ParseError, is_code_id, lines};

/// The samples a scene may open.
pub const SAMPLE_NAMES: [&str; 5] = ["label", "carton", "barcodes", "seamless", "flexo"];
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
    pub sample: String,
    /// The inner size in logical pixels.
    pub window: (u32, u32),
    /// The commands in order, with their settings (an empty object when none is written).
    pub runs: Vec<(String, Value)>,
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
    let mut sample = None;
    let mut window = None;
    let mut runs = Vec::new();
    let mut crop = None;
    let mut callouts = Vec::new();
    let (mut alt_en, mut alt_ru) = (None, None);
    for (i, line) in lines(text)?.into_iter().enumerate() {
        let number = i + 1;
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        if sample.is_none() && word != "sample" {
            return Err(fail(number, "`sample <name>` comes first".into()));
        }
        if word != "alt" && (alt_en.is_some() || alt_ru.is_some()) {
            return Err(fail(number, "the `alt` lines come last".into()));
        }
        match word {
            "sample" if sample.is_some() => {
                return Err(fail(number, "`sample` twice".into()));
            }
            "sample" if SAMPLE_NAMES.contains(&rest) => sample = Some(rest.to_string()),
            "sample" => {
                return Err(fail(
                    number,
                    format!("no sample `{rest}`: {}", SAMPLE_NAMES.join(", ")),
                ));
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
                runs.push((id.to_string(), settings));
            }
            "crop" if crop.is_some() => return Err(fail(number, "one `crop`".into())),
            "crop" => {
                let (kind, id) = rest.split_once(' ').unwrap_or((rest, ""));
                crop = Some(match (kind, is_code_id(id)) {
                    ("window", _) if id.is_empty() => Crop::Window,
                    ("document", _) if id.is_empty() => Crop::Document,
                    ("toolbar", _) if id.is_empty() => Crop::Toolbar,
                    ("options", _) if id.is_empty() => Crop::Options,
                    ("section", true) => Crop::Section(id.to_string()),
                    ("drawer", true) => Crop::Drawer(id.to_string()),
                    _ => {
                        return Err(fail(
                            number,
                            "`crop` is `window`, `document`, `toolbar`, `options`, \
                             `section <panel id>` or `drawer <panel id>`"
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
                callouts.push(callout_of(anchor).ok_or_else(|| {
                    fail(
                        number,
                        "an anchor is `button <id>`, `section <panel id>`, `drawer <panel id>`, \
                         `check <check or command id>`, `options`, `status` or `page <x> <y>`; \
                         after it at most a side, `above`, `below`, `left` or `right`"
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
                        "unknown statement `{word}`: `sample`, `window`, `run`, `crop`, \
                         `callout`, `alt`"
                    ),
                ));
            }
        }
    }
    let last = text.lines().count().max(1);
    Ok(Scene {
        sample: sample.ok_or_else(|| fail(1, "no `sample <name>`".into()))?,
        window: window.ok_or_else(|| fail(last, "no `window <width> <height>`".into()))?,
        runs,
        crop: crop.ok_or_else(|| fail(last, "no `crop`".into()))?,
        callouts,
        alt_en,
        alt_ru,
    })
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
        "options" if rest.is_empty() => Some(Anchor::Options),
        "status" if rest.is_empty() => Some(Anchor::Status),
        "page" => {
            let (x, y) = rest.split_once(' ')?;
            let (x, y) = (x.parse::<f64>().ok()?, y.parse::<f64>().ok()?);
            (x.is_finite() && y.is_finite()).then_some(Anchor::Page(x, y))
        }
        _ => None,
    }
}
