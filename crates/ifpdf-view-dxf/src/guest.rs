//! The built-in extension `view.dxf`: the format `.dxf`, whose
//! file it gives as a PDF of its real size, what it says of a drawing, and the background drawings are
//! shown on: its command and its tab of the Settings window.

use ifpdf_view_extension::{
    About, Answer, CommandDecl, Content, Declaration, ENDED, Effect, Failure, FormatDecl, Gives,
    Guest, Invocation, Level, Query, Reach, Remark, Request, Response, SettingsTabDecl, Text,
};
use ifpdf_view_shapes::ShapeError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::names::readable;
use crate::page::{Background, Unpaged, page};
use crate::{DxfDrawing, DxfError, DxfNote, DxfUnit, read_dxf};

/// The extension's id, and its format's.
const DXF: &str = "view.dxf";
/// The command that chooses the background of drawings, and the tab it is chosen in.
const BACKGROUND: &str = "dxf.background";
/// The longest file read, bytes.
const LONGEST: u64 = 512 << 20;
/// What one call of [`Reach::read`] and of [`Reach::give`] takes.
const PART: usize = 16 << 20;

/// The built-in extension `view.dxf`.
pub fn guest() -> Box<dyn Guest> {
    Box::new(Dxf)
}

/// The guest: it holds nothing.
struct Dxf;

/// The settings of [`BACKGROUND`], kept as the extension's own.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Settings {
    background: Background,
}

impl Guest for Dxf {
    fn declare(&self) -> Declaration {
        Declaration {
            about: About {
                id: DXF.to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                author: "ifPDF View".to_string(),
                name: "extension-view-dxf".to_string(),
                about: "extension-view-dxf-about".to_string(),
            },
            // A drawing may begin with comments: no leading bytes are sure.
            formats: vec![FormatDecl {
                id: DXF.to_string(),
                name: "DXF".to_string(),
                extensions: vec!["dxf".to_string()],
                starts: Vec::new(),
                gives: Gives::Pdf {
                    from_pdf: false,
                    lines: true,
                },
            }],
            commands: vec![CommandDecl {
                id: BACKGROUND.to_string(),
                settings: schemars::schema_for!(Settings).to_value(),
                output: json!({ "type": "object" }),
                ..Default::default()
            }],
            settings_tabs: vec![SettingsTabDecl {
                id: BACKGROUND.to_string(),
                title: "settings-tab-dxf".to_string(),
                own_tab: false,
            }],
            ..Default::default()
        }
    }

    fn handle(&mut self, reach: &mut dyn Reach, request: Request) -> Result<Response, Failure> {
        match request {
            Request::Make { length, .. } => make(reach, length),
            Request::Run { settings, .. } => choose(reach, settings),
            Request::SettingsTab { .. } => Ok(Response::Content(Some(tab(background(reach)?)))),
            _ => Ok(Response::Done),
        }
    }
}

/// View's answer was not the one its query takes.
fn out_of_place(query: &str) -> Failure {
    Failure::new("extension.failed")
        .arg("id", DXF)
        .arg("reason", format!("an answer out of place to `{query}`"))
}

/// The background chosen: black where none is, or its word is not known.
fn background(reach: &mut dyn Reach) -> Result<Background, Failure> {
    match reach.ask(Query::Settings)? {
        Answer::Settings(kept) => {
            let kept: Settings = serde_json::from_value(kept).unwrap_or_default();
            Ok(kept.background)
        }
        _ => Err(out_of_place("settings")),
    }
}

/// Keeps the background chosen, and has the drawings made anew: the one chosen already too, for a
/// making may have been stopped.
fn choose(reach: &mut dyn Reach, settings: Value) -> Result<Response, Failure> {
    let refused = |error| {
        Failure::new("command.settings")
            .arg("id", BACKGROUND)
            .arg("reason", error)
    };
    let chosen: Settings = serde_json::from_value(settings).map_err(refused)?;
    let settings = serde_json::to_value(chosen).map_err(refused)?;
    match reach.ask(Query::Save { settings })? {
        Answer::Done => Ok(Response::Ran {
            output: json!({}),
            effects: vec![Effect::Remake],
        }),
        _ => Err(out_of_place("save")),
    }
}

/// The tab of the Settings window: the background, `chosen` now.
fn tab(chosen: Background) -> Content {
    let key = |key: &str| Text::Key(key.to_string());
    let options = [
        ("dxf-background-black", Background::Black),
        ("dxf-background-white", Background::White),
        ("dxf-background-darkened", Background::Darkened),
    ];
    let choice = Content::Choice {
        label: key("dxf-background"),
        options: (options.iter())
            .map(|(name, background)| {
                let run = Invocation {
                    id: BACKGROUND.to_string(),
                    settings: json!({ "background": background }),
                };
                (key(name), run)
            })
            .collect(),
        chosen: (options.iter()).position(|(_, background)| *background == chosen),
    };
    Content::List(vec![Content::Setting {
        label: key("dxf-background"),
        control: Box::new(choice),
        note: Some(key("dxf-background-note")),
    }])
}

/// Makes the PDF of the drawing.
fn make(reach: &mut dyn Reach, length: u64) -> Result<Response, Failure> {
    if length > LONGEST {
        return Err(Failure::new("dxf.large"));
    }
    let background = background(reach)?;
    let stopped = reach.stopped();
    let going = || match stopped.is_set() {
        true => Err(Failure::new(ENDED)),
        false => Ok(()),
    };
    let mut bytes = Vec::new();
    while (bytes.len() as u64) < length {
        going()?;
        let at = bytes.len() as u64;
        let part = (length - at).min(PART as u64) as u32;
        bytes.extend(reach.read(0, at, part)?);
    }
    let drawing = read_dxf(&bytes).map_err(unread)?;
    drop(bytes);
    going()?;
    let unit = drawing.unit.unwrap_or(DxfUnit::Millimeters);
    let paths = drawing.paths(unit, 1.0).map_err(|error| match error {
        ShapeError::Coordinate => Failure::new("dxf.far"),
        ShapeError::TooLarge { .. } => Failure::new("dxf.large"),
    })?;
    going()?;
    let pdf = page(&drawing, &paths, background, &stopped).map_err(|why| {
        Failure::new(match why {
            Unpaged::Empty => "dxf.empty",
            Unpaged::Far => "dxf.far",
            Unpaged::Stopped => ENDED,
        })
    })?;
    for part in pdf.chunks(PART) {
        going()?;
        reach.give(part)?;
    }
    Ok(Response::Made {
        remarks: remarks(&drawing),
    })
}

/// Why a file is no drawing.
fn unread(error: DxfError) -> Failure {
    match error {
        DxfError::NotDxf => Failure::new("dxf.not"),
        DxfError::Binary => Failure::new("dxf.binary"),
        DxfError::Broken { line } => Failure::new("dxf.broken").arg("line", line),
        DxfError::TooLarge => Failure::new("dxf.large"),
    }
}

/// What the person should know of the drawing. A line that is missing is an error, for what is
/// measured may then be wrong; what never was a line is a warning; the rest is a note.
fn remarks(drawing: &DxfDrawing) -> Vec<Remark> {
    let remark = |level, key: &str, args: &[(&str, String)]| Remark {
        level,
        text: Text::Message {
            key: format!("remark-dxf-{key}"),
            args: (args.iter())
                .map(|(name, value)| (name.to_string(), value.clone()))
                .collect(),
        },
        places: Vec::new(),
    };
    let count = |count: &usize| ("count", count.to_string());
    let named = |name: &String| ("name", readable(name));
    let mut out = Vec::new();
    if drawing.unit.is_none() {
        out.push(remark(Level::Warning, "unit", &[]));
    }
    let mut splines = 0;
    for note in &drawing.notes {
        out.push(match note {
            DxfNote::Skipped { entity, count: n } => {
                let args = [("entity", entity.clone()), count(n)];
                remark(Level::Warning, "skipped", &args)
            }
            DxfNote::OffPlane(n) => remark(Level::Error, "plane", &[count(n)]),
            DxfNote::FitPointsOnly(n) | DxfNote::BadSpline(n) => {
                splines += n;
                continue;
            }
            DxfNote::ExternalBlock(name) => remark(Level::Error, "external", &[named(name)]),
            DxfNote::MissingBlock(name) => remark(Level::Error, "missing", &[named(name)]),
            DxfNote::BlockCycle(name) => remark(Level::Error, "cycle", &[named(name)]),
            DxfNote::PaperSpace(n) => remark(Level::Note, "paper", &[count(n)]),
            DxfNote::ZeroLength(n) => remark(Level::Note, "zero", &[count(n)]),
        });
    }
    if splines > 0 {
        out.push(remark(Level::Error, "splines", &[count(&splines)]));
    }
    // By block outside a block and by layer on a layer name no type; a group with no length has no
    // line on the page.
    let solid = |line_type: &str| {
        (["CONTINUOUS", "BYBLOCK", "BYLAYER"].iter()).any(|t| line_type.eq_ignore_ascii_case(t))
    };
    if (drawing.groups.iter()).any(|group| group.length > 0.0 && !solid(&group.line_type)) {
        out.push(remark(Level::Note, "types", &[]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The drawing of `text`, its pairs written `code value` between commas.
    fn drawn(text: &str) -> DxfDrawing {
        let pairs = text.split(',').map(|pair| {
            let (code, value) = pair.split_once(' ').expect("a code and its value");
            format!("{code}\n{value}\n")
        });
        read_dxf(pairs.collect::<String>().as_bytes()).expect("a drawing")
    }

    /// The remark on line types stands where a line of such a type is on the page, and only there.
    #[test]
    fn line_types_are_told_where_one_is_drawn() {
        let told = |layer_type: &str, line: &str| {
            let text = format!(
                "0 SECTION,2 TABLES,0 TABLE,2 LAYER,0 LAYER,2 A,70 0,62 7,6 {layer_type},0 ENDTAB,\
                 0 ENDSEC,0 SECTION,2 ENTITIES,0 LINE,8 A,{line},0 ENDSEC,0 EOF"
            );
            (remarks(&drawn(&text)).iter()).any(|remark| {
                matches!(&remark.text, Text::Message { key, .. } if key == "remark-dxf-types")
            })
        };
        let long = "10 0,20 0,11 9,21 0";
        assert!(told("DASHED", long));
        assert!(told("Continuous", &format!("6 Dashed,{long}")));
        assert!(!told("Continuous", long));
        assert!(!told("DASHED", &format!("6 ByBlock,{long}")));
        assert!(!told("ByLayer", long));
        assert!(!told("DASHED", "10 1,20 1,11 1,21 1"));
    }

    /// The escapes of a block's name are decoded in the remark on it.
    #[test]
    fn a_remark_has_the_name_as_it_is_read() {
        let drawing = drawn(r"0 SECTION,2 ENTITIES,0 INSERT,8 0,2 \U+0416,0 ENDSEC,0 EOF");
        let names: Vec<_> = (remarks(&drawing).into_iter())
            .filter_map(|remark| match remark.text {
                Text::Message { key, args } if key == "remark-dxf-missing" => Some(args),
                _ => None,
            })
            .collect();
        assert_eq!(names, [[("name".to_string(), "Ж".to_string())]]);
    }
}
