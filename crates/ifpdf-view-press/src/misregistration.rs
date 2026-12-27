//! Simulate Misregistration: the quality control tool that shows the
//! page as it prints when the inks do not meet. Every printing ink shown goes half of the distance
//! from its place, each its own way, so no two stand further apart than it. The guest keeps the
//! distance, one for the application, and answers `Treatment::Shift` with it; View draws the ways
//! from the document and shifts the composites (`Query::Ways` tells the guest what it draws).
//! Shift Again, the next ways of a document, is View's command (`misregistration.again`), as the
//! ways are the document's. The status line speaks of the picture shown, not of what was just
//! asked.

use ifpdf_view_extension::{
    Answer, CheckDecl, CheckGroup, Content, Declaration, Failure, Field, Guest, Icon, InkKind,
    LengthField, Query, Reach, Request, Response, Shift, Text, Treatment, Unit, Ways,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{NoOutput, Units, command, done, kept, key, out_of_place, run, save, settings, unit};

/// The tool Simulate Misregistration: the inks shifted, as when they do not meet on the press.
pub const MISREGISTRATION: &str = "view.misregistration";
/// `misregistration.apart`: the greatest distance between any two inks.
const APART: &str = "misregistration.apart";
/// `misregistration.again`, View's: the inks in new directions, or in those of a number.
const AGAIN: &str = "misregistration.again";
/// The greatest distance there is, in micrometers: 10 mm.
const MOST: u32 = 10_000;
/// The distance until one is set, in micrometers.
const DEFAULT: u32 = 200;

/// Simulate Misregistration: two register crosses apart.
const ICON: &str = "M8.7 2.2V15.3M2.2 8.7H15.3M4.9 8.7A3.8 3.8 0 0 1 12.5 8.7A3.8 3.8 0 0 1 4.9 \
                    8.7ZM15.3 8.7V21.8M8.7 15.3H21.8M11.5 15.3A3.8 3.8 0 0 1 19.1 15.3A3.8 3.8 0 0 \
                    1 11.5 15.3Z";

/// The settings it keeps: the distance in micrometers, stored only while not the default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    #[serde(default = "default_microns", skip_serializing_if = "is_default")]
    microns: u32,
}

impl Default for Kept {
    fn default() -> Kept {
        Kept { microns: DEFAULT }
    }
}

fn default_microns() -> u32 {
    DEFAULT
}

fn is_default(microns: &u32) -> bool {
    *microns == DEFAULT
}

/// The settings of `misregistration.apart`: the distance between any two inks, 0 to 10 mm, in
/// `units`, millimeters when left out.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ApartSettings {
    apart: f64,
    #[serde(default)]
    units: Units,
}

/// Micrometers in `unit`.
fn microns_in(unit: Unit) -> f64 {
    match unit {
        Unit::Millimeters => 1000.0,
        Unit::Inches => 25_400.0,
        Unit::Points => 25_400.0 / 72.0,
    }
}

/// The digits after the point a distance is shown with in `unit`: an inch's are as fine as a
/// hundredth of a millimeter.
fn decimals(unit: Unit) -> u8 {
    match unit {
        Unit::Millimeters | Unit::Points => 2,
        Unit::Inches => 4,
    }
}

/// A distance as it is shown in `unit`, its zeros kept: "0.20", "0.0079".
fn distance(microns: u32, unit: Unit) -> String {
    let value = f64::from(microns) / microns_in(unit);
    format!("{value:.*}", usize::from(decimals(unit)))
}

/// The message `id` about a distance in `unit`.
fn message(id: &str, microns: u32, unit: Unit) -> Text {
    Text::message(
        id,
        vec![
            ("d", distance(microns, unit)),
            ("unit", unit.short().to_string()),
        ],
    )
}

/// Simulate Misregistration as a guest: it holds nothing but what it keeps in its settings.
pub struct Misregistration;

impl Misregistration {
    /// The distance kept; one out of 0 to 10 mm is the default's.
    fn microns(reach: &mut dyn Reach) -> Result<u32, Failure> {
        let Kept { microns } = kept(MISREGISTRATION, reach)?;
        Ok(if microns > MOST { DEFAULT } else { microns })
    }

    /// The ways of a shift of `microns` on the window's document; none without one.
    fn ways(reach: &mut dyn Reach, window: u64, microns: u32) -> Result<Option<Ways>, Failure> {
        match reach.ask(Query::Ways { window, microns })? {
            Answer::Ways(ways) => Ok(ways),
            _ => Err(out_of_place(MISREGISTRATION, "ways")),
        }
    }

    /// `misregistration.apart`: the distance, rounded to a micrometer; out of 0 to 10 mm it is
    /// refused, with the most there is in the unit it was given in, and the former one stays.
    fn set(reach: &mut dyn Reach, settings: ApartSettings) -> Result<(), Failure> {
        let unit = settings.units.unit();
        let microns = (settings.apart * microns_in(unit)).round();
        if !(0.0..=f64::from(MOST)).contains(&microns) {
            // Rounded down to the decimals of the field: the number named is taken.
            let scale = 10f64.powi(i32::from(decimals(unit)));
            let most = (f64::from(MOST) / microns_in(unit) * scale).floor() / scale;
            return Err(Failure::new("misregistration.apart")
                .arg("most", most.to_string())
                .arg("unit", unit.short()));
        }
        let kept = Kept {
            microns: microns as u32,
        };
        save(MISREGISTRATION, reach, &kept)
    }

    /// What the tool says last: the first that holds.
    fn hint(reach: &mut dyn Reach, window: u64, microns: u32) -> Result<&'static str, Failure> {
        let inks = match reach.ask(Query::Inks { window })? {
            Answer::Inks(inks) => inks,
            _ => return Err(out_of_place(MISREGISTRATION, "inks")),
        };
        let printing = |ink: &&ifpdf_view_extension::ShownInk| ink.kind != InkKind::Technical;
        let one = inks.is_some_and(|inks| inks.inks.iter().filter(printing).count() == 1);
        let moves = Self::ways(reach, window, microns)?.is_some_and(|ways| ways.reach > 0);
        Ok(match (one, moves) {
            (true, _) => "misregistration-one",
            (false, false) => "misregistration-small",
            (false, true) => "misregistration-measure",
        })
    }

    /// The name; the distance in the window's unit; what it means; Shift Again with how often; a
    /// hint. As many at every state: a section whose lines change in number is made again.
    fn settings(reach: &mut dyn Reach, window: u64) -> Result<Vec<Content>, Failure> {
        let unit = unit(MISREGISTRATION, reach)?;
        let microns = Self::microns(reach)?;
        let value = f64::from(microns) / microns_in(unit);
        let of_unit = |id: &str| Text::message(id, vec![("unit", unit.short().to_string())]);
        let hint = Self::hint(reach, window, microns)?;
        Ok(vec![
            Content::Label(key("check-view-misregistration")),
            Content::Amount {
                label: key("misregistration-apart"),
                value,
                decimals: decimals(unit),
                unit: of_unit("misregistration-unit"),
                tip: None,
                run: run(APART, json!({ "apart": value, "units": Units::of(unit) })),
                key: "apart".to_string(),
                enabled: true,
                length: Some(LengthField {
                    shown: unit,
                    decimals: [Unit::Millimeters, Unit::Inches, Unit::Points].map(decimals),
                    key: "units".to_string(),
                }),
                range: None,
                check: None,
            },
            Content::Note(of_unit("misregistration-between")),
            Content::Line(
                Box::new(Content::Button {
                    label: key("misregistration-again"),
                    run: run(AGAIN, json!({})),
                    enabled: true,
                    tip: None,
                }),
                Box::new(Content::Note(key("misregistration-several"))),
            ),
            Content::Note(key(hint)),
        ])
    }

    /// The distance the picture shown was made with; that it is not there yet (another distance,
    /// or the ways before Shift Again); that at this zoom it moves nothing.
    fn status(reach: &mut dyn Reach, window: u64) -> Result<Text, Failure> {
        let microns = Self::microns(reach)?;
        let ways = Self::ways(reach, window, microns)?;
        let Some(ways) = ways.filter(|ways| ways.present) else {
            return Ok(key("status-misregistration-wait"));
        };
        let id = if ways.reach > 0 {
            "status-misregistration"
        } else {
            "status-misregistration-small"
        };
        Ok(message(id, microns, unit(MISREGISTRATION, reach)?))
    }
}

impl Guest for Misregistration {
    fn declare(&self) -> Declaration {
        Declaration {
            about: ifpdf_view_extension::About {
                id: MISREGISTRATION.to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                author: "ifPDF View".to_string(),
                name: "check-view-misregistration".to_string(),
                about: "extension-view-misregistration-about".to_string(),
            },
            commands: vec![command::<ApartSettings, NoOutput>(APART)],
            checks: vec![CheckDecl {
                id: MISREGISTRATION.to_string(),
                group: CheckGroup::Simulate,
                icon: Icon(ICON.to_string()),
                tool: None,
            }],
            treats: vec![Field::Shift],
            ..Default::default()
        }
    }

    fn handle(&mut self, reach: &mut dyn Reach, request: Request) -> Result<Response, Failure> {
        match request {
            Request::Run {
                command,
                settings: value,
                ..
            } if command == APART => {
                Self::set(reach, settings(APART, value)?)?;
                Ok(done())
            }
            Request::Run { command, .. } => Err(Failure::new("command.unknown").arg("id", command)),
            Request::Treatment {
                field: Field::Shift,
                ..
            } => {
                let microns = Self::microns(reach)?;
                Ok(Response::Treatment(Some(Treatment::Shift(Shift {
                    microns,
                }))))
            }
            Request::Treatment { .. } => Ok(Response::Treatment(None)),
            Request::CheckSettings { window, .. } => {
                Ok(Response::Contents(Self::settings(reach, window)?))
            }
            Request::CheckStatus { window, .. } => Ok(Response::Text(Self::status(reach, window)?)),
            Request::CheckNote { .. } => Ok(Response::Note(None)),
            Request::CheckOverlay { .. } => Ok(Response::Marks(Vec::new())),
            Request::Takes { .. } => Ok(Response::Takes(None)),
            // The requests of what it does not hold: nothing to do.
            _ => Ok(Response::Done),
        }
    }
}
