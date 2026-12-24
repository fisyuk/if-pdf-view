//! Highlight Break: the places where a printing ink is
//! weaker than the minimum dot, so it would not reach the print, by View's pass `Weak`. The
//! minimum dot is the press's, the core's, set by its `check.dot`.
//! The window draws without edge smoothing while it is on (`View::ceiling`): a smoothed edge is a
//! mean, weaker than the ink itself. Until the picture shown carries the present marking, it says
//! it is not checked.

use ifpdf_view_extension::{
    About, Declaration, Failure, Field, Guest, MarkPass, Marking, Reach, Reply, Request, Response,
    Text, Treatment,
};
use ifpdf_view_guests::look::{ColorSettings, FadingSettings, Look, READY, look_line};
use serde_json::{Map, Value, json};

use crate::common::{
    check, checked, color_of, command, fading_of, key, no_command, percent_line, pick, press, save,
    shows, stored, written,
};

/// The tool Highlight Break.
pub const BREAK: &str = "view.break";
/// `break.color`: the color of its marks.
const COLOR: &str = "break.color";
/// `break.fading`: how much it fades the artwork around its marks.
const FADING: &str = "break.fading";
/// `check.dot`: the press's minimum dot, the core's command.
const CHECK_DOT: &str = "check.dot";

/// Its look at first: red, a quarter of the
/// artwork's color stays.
pub const DEFAULT: Look = Look {
    color: READY[0],
    fading: 75,
};

/// Highlight Break: a tone's bars falling away, then the dashed line where it breaks off.
const ICON: &str =
    "M4 19V5.5M8 19V9M12 19V12M16 19V15.5M19.5 4V6.5M19.5 9V11.5M19.5 14V16.5M3 20H21";

/// The sample the engine's plate holds for a tint of `tenths` of a percent:
/// ⌊⌊65535 · tenths / 1000⌋ / 256⌋. A copy of
/// `ifpdf_view_qc::dot`, which an extension's crate cannot reach.
///
fn dot(tenths: u32) -> u8 {
    u8::try_from(65535 * u64::from(tenths) / 1000 / 256).unwrap_or(u8::MAX)
}

/// Tenths of a percent as text: "2", "1.5".
fn percent(tenths: u32) -> String {
    match tenths % 10 {
        0 => format!("{}", tenths / 10),
        rest => format!("{}.{rest}", tenths / 10),
    }
}

/// Its settings, one for the application: the look of its marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BreakSettings {
    pub look: Look,
}

impl BreakSettings {
    /// The settings kept, each value read alone, clamped; what is not there the default.
    pub fn read(stored: &Value) -> BreakSettings {
        BreakSettings {
            look: Look::read(stored, DEFAULT),
        }
    }

    /// What differs from the defaults.
    fn write(self) -> Map<String, Value> {
        let mut settings = Map::new();
        self.look.write(DEFAULT, &mut settings);
        settings
    }
}

/// Its settings from the keys it kept before it became an extension (`break_color`,
/// `break_fading`); `None` where they hold only the defaults. The minimum dot stays the core's.
pub fn before(color: &str, fading: u32) -> Option<Value> {
    let stored = json!({ "color": color, "fading": fading });
    written(BreakSettings::read(&stored).write())
}

/// The guest: it holds nothing, its settings are View's.
struct Break;

/// Made by its row of the built-in extensions, for registration.
pub fn guest() -> Box<dyn Guest> {
    Box::new(Break)
}

impl Break {
    fn settings(reach: &mut dyn Reach) -> Result<BreakSettings, Failure> {
        Ok(BreakSettings::read(&stored(reach, BREAK)?))
    }

    fn command(reach: &mut dyn Reach, id: &str, asked: Value) -> Result<Response, Failure> {
        let mut now = Break::settings(reach)?;
        match id {
            COLOR => now.look.color = color_of(id, asked)?,
            FADING => now.look.fading = fading_of(id, asked)?,
            _ => return Err(no_command(BREAK, id)),
        }
        save(reach, BREAK, now.write())?;
        Ok(Response::Output(json!({})))
    }

    /// With a document, what was checked and what the check cannot see, or that the view is not
    /// checked yet; and that the minimum dot goes by the press's curve where it is in effect.
    ///
    fn note(reach: &mut dyn Reach, window: u64) -> Result<Option<Text>, Failure> {
        let Some(shows) = shows(reach, BREAK, window)? else {
            return Ok(None);
        };
        let note = if checked(reach, BREAK, window)? {
            Text::message("break-note", vec![("ppi", shows.ppi.to_string())])
        } else {
            key("break-wait")
        };
        let press = press(reach, BREAK)?;
        Ok(Some(match press.curve.filter(|_| press.in_effect) {
            Some(curve) => Text::Join(vec![
                note,
                Text::Plain(" ".to_string()),
                Text::message("break-curve", vec![("file", curve.name.clone())]),
                // Each ink under its own number too.
                match curve.inks.is_empty() {
                    true => Text::Plain(String::new()),
                    false => {
                        Text::Join(vec![Text::Plain(" ".to_string()), key("break-curve-inks")])
                    }
                },
            ]),
            None => note,
        }))
    }

    fn status(reach: &mut dyn Reach, window: u64) -> Result<Text, Failure> {
        if !checked(reach, BREAK, window)? {
            return Ok(key("status-break-wait"));
        }
        let press = press(reach, BREAK)?;
        let tenths = press.dot;
        // By a curve per ink one may print only from a higher percent, or never.
        let curve = press.curve.filter(|_| press.in_effect);
        let later = curve.is_some_and(|curve| {
            let mut firsts = curve.inks.iter().map(|ink| ink.first);
            firsts.any(|first| first.is_none_or(|first| dot(first) > 1))
        });
        // No sample lies under it: a clean page must not read as "nothing found".
        if dot(tenths) <= 1 && !later {
            return Ok(key("status-break-nothing"));
        }
        Ok(Text::message(
            "status-break",
            vec![("dot", percent(tenths))],
        ))
    }
}

impl Guest for Break {
    fn declare(&self) -> Declaration {
        Declaration {
            about: About {
                id: BREAK.to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                author: "ifPDF View".to_string(),
                name: "check-view-break".to_string(),
                about: "extension-view-break-about".to_string(),
            },
            commands: vec![
                command::<ColorSettings>(COLOR),
                command::<FadingSettings>(FADING),
            ],
            checks: vec![check(BREAK, ICON)],
            treats: vec![Field::Marking],
            ..Default::default()
        }
    }

    fn handle(&mut self, reach: &mut dyn Reach, request: Request) -> Result<Response, Failure> {
        match request {
            Request::Run {
                command, settings, ..
            } => Break::command(reach, &command, settings),
            // The minimum dot; the marks' color and Fading.
            Request::CheckSettings { .. } => {
                let dot = f64::from(press(reach, BREAK)?.dot) / 10.0;
                let now = Break::settings(reach)?;
                Ok(Response::Contents(vec![
                    percent_line("break-dot", dot, 1, CHECK_DOT),
                    look_line(now.look, COLOR, FADING),
                ]))
            }
            Request::CheckNote { window, .. } => Ok(Response::Note(Break::note(reach, window)?)),
            Request::CheckStatus { window, .. } => {
                Ok(Response::Text(Break::status(reach, window)?))
            }
            Request::Treatment {
                field: Field::Marking,
                ..
            } => {
                let dot = press(reach, BREAK)?.dot;
                let now = Break::settings(reach)?;
                Ok(Response::Treatment(Some(Treatment::Marking(Marking {
                    pass: MarkPass::Weak { dot },
                    look: now.look.marking(),
                }))))
            }
            Request::Treatment { .. } => Ok(Response::Treatment(None)),
            // The picker of its color, the application's, always there.
            Request::Pick { command, settings } if command == COLOR => {
                let color = Break::settings(reach)?.look.color;
                Ok(pick(key("break-picker"), color, COLOR, settings))
            }
            Request::Pick { .. } => Ok(Response::Reply(Reply::Ignored)),
            Request::CheckOverlay { .. } => Ok(Response::Marks(Vec::new())),
            Request::Takes { .. } => Ok(Response::Takes(None)),
            // The requests of what it does not hold: nothing to do.
            _ => Ok(Response::Done),
        }
    }
}
