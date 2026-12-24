//! Total ink coverage: the places whose total coverage is over
//! the limit, in the chosen color on the faded page, by View's pass `Over`. The limit is set here
//! alone, by `meter.limit`, its id kept. Until the picture
//! shown carries the present marking, its status and its note say it is not checked, as Highlight
//! Break's do. By its
//! setting the whole page is checked at the Inkspector's resolution, by View's core, which tells
//! how far it is.

use ifpdf_view_extension::{
    About, Content, Declaration, Failure, Field, Guest, MarkPass, Marking, Reach, Reply, Request,
    Response, Text, Treatment,
};
use ifpdf_view_guests::look::{ColorSettings, FadingSettings, Look, READY, look_line};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::ask::{PageCheck, PageState};
use crate::common::{
    check, checked, color_of, command, fading_of, key, measured_ppi, no_command, page_check,
    percent_line, pick, run, save, settings, shows, stored, written,
};

/// The tool Total ink coverage.
pub const COVERAGE: &str = "view.coverage";
/// `coverage.color`: the color of its marks.
const COLOR: &str = "coverage.color";
/// `coverage.fading`: how much it fades the artwork around its marks.
const FADING: &str = "coverage.fading";
/// `meter.limit`: the total coverage limit, its id as before it moved.
const LIMIT_SET: &str = "meter.limit";
/// `coverage.measured`: the whole page checked at the measurement resolution.
const MEASURED: &str = "coverage.measured";

/// The total coverage limit in percent: the default, the least, the most. A copy of
/// `ifpdf_view_qc::LIMIT`, which an extension's crate cannot reach.
///
pub const LIMIT: [u32; 3] = [300, 0, 500];

/// Its look at first: red, the half strength it always had.
pub const DEFAULT: Look = Look {
    color: READY[0],
    fading: 50,
};

/// Total ink coverage: a drop, its lower part filled with lines.
const ICON: &str = "M12 3.3C15.3 7.6 18 10.4 18 14.2A6 6 0 0 1 6 14.2C6 10.4 8.7 7.6 12 3.3ZM6.5 \
                    14.2H17.5M7.6 17.7H16.4";

/// A limit asked for, clamped to 0 to 500.
fn clamp_limit(percent: i64) -> u32 {
    let [_, least, most] = LIMIT;
    percent.clamp(i64::from(least), i64::from(most)) as u32
}

/// Its settings, one for the application: the look of its marks, the limit, and whether the whole
/// page is checked at the measurement resolution, off at first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoverageSettings {
    pub look: Look,
    pub limit: u32,
    pub measured: bool,
}

impl CoverageSettings {
    /// The settings kept, each value read alone, clamped; what is not there the default.
    pub fn read(stored: &Value) -> CoverageSettings {
        let limit = stored.get("limit").and_then(Value::as_i64);
        CoverageSettings {
            look: Look::read(stored, DEFAULT),
            limit: limit.map_or(LIMIT[0], clamp_limit),
            measured: stored.get("measured").and_then(Value::as_bool) == Some(true),
        }
    }

    /// What differs from the defaults.
    fn write(self) -> Map<String, Value> {
        let mut settings = Map::new();
        self.look.write(DEFAULT, &mut settings);
        if self.limit != LIMIT[0] {
            settings.insert("limit".to_string(), json!(self.limit));
        }
        if self.measured {
            settings.insert("measured".to_string(), json!(true));
        }
        settings
    }
}

/// Its settings from the keys it kept before it became an extension (`coverage_color`,
/// `coverage_fading`, `coverage_limit`); `None` where they hold only the defaults.
pub fn before(color: &str, fading: u32, limit: u32) -> Option<Value> {
    let stored = json!({ "color": color, "fading": fading, "limit": limit });
    written(CoverageSettings::read(&stored).write())
}

/// The settings of `meter.limit`: the total coverage limit in percent, clamped to 0 to 500.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LimitSettings {
    percent: i64,
}

/// The settings of `coverage.measured`: on or off, without `on` switched.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MeasuredSettings {
    #[serde(default)]
    on: Option<bool>,
}

/// The note of a check by its state, and its status; `view` is the view's resolution. A check that
/// waits for its picture is said by the words of any picture not checked yet, `None` here.
fn words(check: PageCheck, view: u32, limit: u32) -> Option<(Text, Text)> {
    let (note, status) = match check.state {
        PageState::Checking { .. } => ("coverage-note-checking", "status-coverage-checking"),
        PageState::Shown => ("coverage-note-shown", "status-coverage-shown"),
        PageState::Not => ("coverage-note-not", "status-coverage-view"),
        PageState::Repeat => ("coverage-note-repeat", "status-coverage-view"),
        PageState::Wait => return None,
    };
    let percent = match check.state {
        PageState::Checking { percent } => percent,
        _ => 0,
    };
    let args = |of: &'static str, value: u32| {
        vec![
            (of, value.to_string()),
            ("ppi", check.ppi.to_string()),
            ("n", percent.to_string()),
        ]
    };
    Some((
        Text::message(note, args("view", view)),
        Text::message(status, args("limit", limit)),
    ))
}

/// The guest: it holds nothing, its settings are View's.
struct Coverage;

/// Made by its row of the built-in extensions, for registration.
pub fn guest() -> Box<dyn Guest> {
    Box::new(Coverage)
}

impl Coverage {
    fn settings(reach: &mut dyn Reach) -> Result<CoverageSettings, Failure> {
        Ok(CoverageSettings::read(&stored(reach, COVERAGE)?))
    }

    fn command(reach: &mut dyn Reach, id: &str, asked: Value) -> Result<Response, Failure> {
        let mut now = Coverage::settings(reach)?;
        match id {
            COLOR => now.look.color = color_of(id, asked)?,
            FADING => now.look.fading = fading_of(id, asked)?,
            LIMIT_SET => {
                let asked: LimitSettings = settings(id, asked)?;
                now.limit = clamp_limit(asked.percent);
            }
            MEASURED => {
                let asked: MeasuredSettings = settings(id, asked)?;
                now.measured = asked.on.unwrap_or(!now.measured);
            }
            _ => return Err(no_command(COVERAGE, id)),
        }
        save(reach, COVERAGE, now.write())?;
        Ok(Response::Output(json!({})))
    }
}

impl Guest for Coverage {
    fn declare(&self) -> Declaration {
        Declaration {
            about: About {
                id: COVERAGE.to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                author: "ifPDF View".to_string(),
                name: "check-view-coverage".to_string(),
                about: "extension-view-coverage-about".to_string(),
            },
            commands: vec![
                command::<ColorSettings>(COLOR),
                command::<FadingSettings>(FADING),
                command::<LimitSettings>(LIMIT_SET),
                command::<MeasuredSettings>(MEASURED),
            ],
            checks: vec![check(COVERAGE, ICON)],
            treats: vec![Field::Marking],
            ..Default::default()
        }
    }

    fn handle(&mut self, reach: &mut dyn Reach, request: Request) -> Result<Response, Failure> {
        match request {
            Request::Run {
                command, settings, ..
            } => Coverage::command(reach, &command, settings),
            // The limit, the one place it is set; the resolution it is checked at; the color of the
            // marks and Fading.
            Request::CheckSettings { window, .. } => {
                let now = Coverage::settings(reach)?;
                let limit = f64::from(now.limit);
                let ppi = measured_ppi(reach, COVERAGE, window)?.to_string();
                Ok(Response::Contents(vec![
                    percent_line("coverage-over", limit, 0, LIMIT_SET),
                    Content::Toggle {
                        label: Text::message("coverage-measured", vec![("ppi", ppi)]),
                        on: now.measured,
                        run: run(MEASURED, json!({ "on": !now.measured })),
                        enabled: true,
                    },
                    look_line(now.look, COLOR, FADING),
                ]))
            }
            // With a document, how far the check of the page is, or what the view's resolution can
            // show; that it is not checked yet.
            Request::CheckNote { window, .. } => {
                let Some(shows) = shows(reach, COVERAGE, window)? else {
                    return Ok(Response::Note(None));
                };
                if let Some(check) = page_check(reach, COVERAGE, window)? {
                    let note = words(check, shows.ppi, 0).map_or(key("break-wait"), |of| of.0);
                    return Ok(Response::Note(Some(note)));
                }
                if !checked(reach, COVERAGE, window)? {
                    return Ok(Response::Note(Some(key("break-wait"))));
                }
                let ppi = vec![("ppi", shows.ppi.to_string())];
                Ok(Response::Note(Some(Text::message("over-note", ppi))))
            }
            Request::CheckStatus { window, .. } => {
                if let Some(check) = page_check(reach, COVERAGE, window)? {
                    let limit = Coverage::settings(reach)?.limit;
                    let status = words(check, 0, limit);
                    let wait = || key("status-coverage-wait");
                    return Ok(Response::Text(status.map_or_else(wait, |of| of.1)));
                }
                if !checked(reach, COVERAGE, window)? {
                    return Ok(Response::Text(key("status-coverage-wait")));
                }
                let limit = vec![("limit", Coverage::settings(reach)?.limit.to_string())];
                Ok(Response::Text(Text::message("status-coverage", limit)))
            }
            Request::Treatment {
                field: Field::Marking,
                ..
            } => {
                let now = Coverage::settings(reach)?;
                Ok(Response::Treatment(Some(Treatment::Marking(Marking {
                    pass: MarkPass::Over { limit: now.limit },
                    look: now.look.marking(),
                }))))
            }
            Request::Treatment { .. } => Ok(Response::Treatment(None)),
            // The picker of its color, the application's, always there.
            Request::Pick { command, settings } if command == COLOR => {
                let color = Coverage::settings(reach)?.look.color;
                Ok(pick(key("coverage-picker"), color, COLOR, settings))
            }
            Request::Pick { .. } => Ok(Response::Reply(Reply::Ignored)),
            Request::CheckOverlay { .. } => Ok(Response::Marks(Vec::new())),
            Request::Takes { .. } => Ok(Response::Takes(None)),
            // The requests of what it does not hold: nothing to do.
            _ => Ok(Response::Done),
        }
    }
}
