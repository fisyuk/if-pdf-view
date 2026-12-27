//! The built-in extension `view.dxf`: the format `.dxf`, whose
//! file it gives as a PDF of its real size, what it says of a drawing, and the background drawings are
//! shown on: its command and its tab of the Settings window.

use ifpdf_view_extension::{
    About, Answer, CommandDecl, Content, Declaration, Draft, ENDED, Effect, Failure, FormatDecl,
    Gives, Guest, Invocation, Level, Query, Reach, Remark, Request, Response, SettingsTabDecl,
    Text,
};
use ifpdf_view_shapes::ShapeError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::line_types::{LISTS, Lists, lists};
use crate::names::readable;
use crate::page::{Background, Unpaged, page};
use crate::unit::{self, Answer as Answered, UNIT};
use crate::{By, DxfDrawing, DxfError, DxfNote, DxfUnit, read};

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
            commands: vec![
                CommandDecl {
                    id: BACKGROUND.to_string(),
                    settings: schemars::schema_for!(Settings).to_value(),
                    output: json!({ "type": "object" }),
                    ..Default::default()
                },
                CommandDecl {
                    id: UNIT.to_string(),
                    settings: schemars::schema_for!(Answered).to_value(),
                    output: json!({ "type": "object" }),
                    ..Default::default()
                },
            ],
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
            Request::Make { length, answer, .. } => {
                let answer = answer.and_then(|answer| serde_json::from_value(answer).ok());
                make(reach, length, answer)
            }
            Request::Question { about, draft } => ask(reach, about, draft),
            Request::Run {
                window,
                command,
                settings,
            } if command == UNIT => answered(reach, window, settings),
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

/// The question about a drawing that names no unit; none where `about` is of no such drawing.
fn ask(reach: &mut dyn Reach, about: Value, draft: Option<Draft>) -> Result<Response, Failure> {
    let Ok(about) = serde_json::from_value::<unit::About>(about) else {
        return Ok(Response::Question(None));
    };
    match reach.ask(Query::Unit)? {
        Answer::Unit(shown) => Ok(Response::Question(Some(about.question(draft, shown)))),
        _ => Err(out_of_place("unit")),
    }
}

/// Has the drawing of `window`, which names no unit, made anew by the unit and the scale of
/// `settings`. Nothing is saved.
fn answered(
    reach: &mut dyn Reach,
    window: Option<u64>,
    settings: Value,
) -> Result<Response, Failure> {
    let window = window.ok_or_else(|| Failure::new("command.window").arg("id", UNIT))?;
    let refused = |reason: String| {
        Failure::new("command.settings")
            .arg("id", UNIT)
            .arg("reason", reason)
    };
    let answer: Answered =
        serde_json::from_value(settings).map_err(|error| refused(error.to_string()))?;
    let answer = answer
        .taken()
        .ok_or_else(|| refused("a scale is 0.001 to 1000".to_string()))?;
    let about = match reach.ask(Query::About { window })? {
        Answer::About(about) => about,
        _ => return Err(out_of_place("about")),
    };
    let about: Option<unit::About> = about.and_then(|about| serde_json::from_value(about).ok());
    let about = about.ok_or_else(|| Failure::new("dxf.unit"))?;
    if about.too_large(answer) {
        return Err(Failure::new("dxf.unit-large"));
    }
    Ok(Response::Ran {
        output: json!({}),
        effects: vec![Effect::RemakeFile {
            answer: json!(answer),
        }],
    })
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

/// Makes the PDF of the drawing, in the unit it names; where it names none, in that of the person's
/// `answer`, else in millimeters.
fn make(reach: &mut dyn Reach, length: u64, answer: Option<Answered>) -> Result<Response, Failure> {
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
    let drawing = read::read_until(&bytes, &stopped).map_err(unread)?;
    drop(bytes);
    going()?;
    let answer = answer.filter(|_| drawing.unit.is_none());
    let (unit, scale) = match (drawing.unit, answer) {
        (Some(unit), _) => (unit, 1.0),
        (None, Some(answer)) => (answer.unit.of_drawing(), answer.scale),
        (None, None) => (DxfUnit::Millimeters, 1.0),
    };
    let far = match drawing.unit.is_none() && answer.is_none() {
        true => "dxf.far-unit",
        false => "dxf.far",
    };
    let paths = drawing.paths_until(unit, scale, &stopped);
    let paths = paths.map_err(|error| match error {
        ShapeError::Coordinate => Failure::new(far),
        ShapeError::TooLarge { .. } => Failure::new("dxf.large"),
    })?;
    let paths = paths.ok_or_else(|| Failure::new(ENDED))?;
    going()?;
    let unpaged = |why| {
        Failure::new(match why {
            Unpaged::Empty => "dxf.empty",
            Unpaged::Far => far,
            Unpaged::Stopped => ENDED,
        })
    };
    let lists = lists(&drawing, unit, scale, background, LISTS, &stopped).map_err(unpaged)?;
    let (pdf, lines) = page(&drawing, &paths, background, &lists, &stopped).map_err(unpaged)?;
    for part in pdf.chunks(PART) {
        going()?;
        reach.give(part)?;
    }
    Ok(Response::Made {
        remarks: remarks(&drawing, answer, lists == Lists::TooLarge),
        about: (drawing.unit.is_none()).then(|| json!(unit::About::new(&lines, answer))),
    })
}

/// Why a file is no drawing.
fn unread(error: DxfError) -> Failure {
    match error {
        DxfError::NotDxf => Failure::new("dxf.not"),
        DxfError::Broken { line } => Failure::new("dxf.broken").arg("line", line),
        DxfError::BrokenAt { byte } => Failure::new("dxf.broken-at").arg("byte", byte),
        DxfError::TooLarge => Failure::new("dxf.large"),
        DxfError::Stopped => Failure::new(ENDED),
    }
}

/// What the person should know of the drawing. A line that is missing is an error, for what is
/// measured may then be wrong; what never was a line is a warning; the rest is a note. `large`: its
/// line types were too large to show. `answer`: by it the drawing, which names no unit, was made:
/// nothing is left to check there.
fn remarks(drawing: &DxfDrawing, answer: Option<Answered>, large: bool) -> Vec<Remark> {
    let remark = |level, key: &str, args: &[(&str, String)]| Remark {
        level,
        text: Text::Message {
            key: format!("remark-dxf-{key}"),
            args: (args.iter())
                .map(|(name, value)| (name.to_string(), value.clone()))
                .collect(),
        },
        places: Vec::new(),
        asks: false,
    };
    let count = |count: &usize| ("count", count.to_string());
    let named = |name: &String| ("name", readable(name));
    let mut out = Vec::new();
    if drawing.unit.is_none() {
        let told = match answer {
            None => remark(Level::Warning, "unit", &[]),
            Some(answer) => {
                let unit = ("unit", answer.unit.short().to_string());
                match answer.scale_told() {
                    None => remark(Level::Note, "unit-taken", &[unit]),
                    Some(scale) => remark(Level::Note, "unit-scaled", &[unit, ("scale", scale)]),
                }
            }
        };
        out.push(Remark { asks: true, ..told });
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
    if drawing.by_byte {
        out.push(remark(Level::Note, "names", &[]));
    }
    // Of the lines on the page alone.
    let mut unread = vec![false; drawing.unread.len()];
    let mut symbols = false;
    for path in drawing.drawn() {
        match path.dashed.by {
            By::Solid => {}
            By::Type(at) => symbols |= drawing.line_types.get(at).is_some_and(|t| t.symbols),
            By::Unread(at) => {
                if let Some(told) = unread.get_mut(at) {
                    *told = true;
                }
            }
        }
    }
    for (name, _) in drawing.unread.iter().zip(unread).filter(|(_, told)| *told) {
        out.push(remark(Level::Note, "type-unread", &[named(name)]));
    }
    if symbols {
        out.push(remark(Level::Note, "type-symbols", &[]));
    }
    if large {
        out.push(remark(Level::Note, "types-large", &[]));
    }
    out
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use ifpdf_view_extension::Stopped;

    use super::*;
    use crate::read_dxf;

    /// The file of `text`, its pairs written `code value` between commas.
    fn written(text: &str) -> String {
        let pairs = text.split(',').map(|pair| {
            let (code, value) = pair.split_once(' ').expect("a code and its value");
            format!("{code}\n{value}\n")
        });
        pairs.collect()
    }

    /// The drawing of [`written`].
    fn drawn(text: &str) -> DxfDrawing {
        read_dxf(written(text).as_bytes()).expect("a drawing")
    }

    /// A stop set from its look `from` on, and the count of its looks.
    fn stop(from: usize) -> (Stopped, Arc<AtomicUsize>) {
        let looks = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&looks);
        let look = move || counted.fetch_add(1, Ordering::Relaxed) + 1 >= from;
        (Stopped::new(Arc::new(look)), looks)
    }

    /// View's side of a making: the file, no settings, and the stop.
    struct Making<'a> {
        file: &'a [u8],
        stopped: Stopped,
        given: Vec<u8>,
    }

    impl Reach for Making<'_> {
        fn ask(&mut self, _: Query) -> Result<Answer, Failure> {
            Ok(Answer::Settings(Value::Null))
        }

        fn read(&mut self, _: u32, at: u64, length: u32) -> Result<Vec<u8>, Failure> {
            let at = at as usize;
            Ok(self.file[at..at + length as usize].to_vec())
        }

        fn give(&mut self, part: &[u8]) -> Result<(), Failure> {
            self.given.extend(part);
            Ok(())
        }

        fn stopped(&self) -> Stopped {
            self.stopped.clone()
        }
    }

    /// Whichever look sees the stop, the reading, the paths and the making end by it, and nothing cut
    /// short passes for a drawing. A file for each loop that may be long: comments, an array, the
    /// steps of a polyline, the pieces of a spline.
    #[test]
    fn a_stop_ends_the_making() {
        let entities = |blocks: &str, entities: &str| {
            written(&format!(
                "0 SECTION,2 BLOCKS,{blocks}0 ENDSEC,0 SECTION,2 ENTITIES,{entities}0 ENDSEC,0 EOF"
            ))
        };
        let line = "0 LINE,8 0,10 0,20 0,11 9,21 0,";
        let array = |entity: &str, counts: &str| {
            entities(
                &format!("0 BLOCK,2 B,70 0,{entity}0 ENDBLK,"),
                &format!("0 INSERT,8 0,2 B,{counts},44 2,45 2,"),
            )
        };
        let comments = "999\nx\n".repeat(20_480) + &entities("", line);
        let steps: String = (0..=300).map(|x| format!("10 {x},20 0,42 0.5,")).collect();
        let polyline = format!("0 LWPOLYLINE,8 0,70 0,{steps}");
        // The spline of `d6_broken` on a straight line: 4 pieces to a span at any size.
        let knots: String = (0..503)
            .map(|i: i32| format!("40 {},", i.clamp(2, 500) - 2))
            .collect();
        let points: String = (0..500).map(|y| format!("10 0,20 {y},")).collect();
        let spline = array(
            &format!("0 SPLINE,8 0,70 8,71 2,{knots}{points}"),
            "70 8,71 1",
        );
        for (name, file, reading, making) in [
            ("comments", &comments, 20, 0),
            ("array", &array(line, "70 100,71 50"), 9, 0),
            ("polyline", &array(&polyline, "70 16,71 1"), 4, 4),
            ("spline", &spline, 15, 15),
        ] {
            let read = |stopped: &Stopped| read::read_until(file.as_bytes(), stopped);
            let (never, looks) = stop(usize::MAX);
            let drawing = read(&never).expect("a drawing");
            let looks = looks.load(Ordering::Relaxed);
            assert!(looks >= reading, "{name}: {looks} looks of the reading");
            for k in 1..=looks {
                let ended = read(&stop(k).0);
                assert!(
                    ended == Err(DxfError::Stopped),
                    "{name}: read past look {k}"
                );
            }

            let paths = |stopped: &Stopped| {
                let paths = drawing.paths_until(DxfUnit::Millimeters, 1.0, stopped);
                paths.expect("in range")
            };
            let (never, looks) = stop(usize::MAX);
            assert!(paths(&never).is_some(), "{name}");
            let looks = looks.load(Ordering::Relaxed);
            assert!(looks >= making, "{name}: {looks} looks of the paths");
            for k in 1..=looks {
                assert!(paths(&stop(k).0).is_none(), "{name}: made past look {k}");
            }
        }

        let made = |stopped: Stopped| {
            let file = spline.as_bytes();
            let given = Vec::new();
            make(
                &mut Making {
                    file,
                    stopped,
                    given,
                },
                file.len() as u64,
                None,
            )
        };
        let (never, looks) = stop(usize::MAX);
        made(never).expect("a page");
        let looks = looks.load(Ordering::Relaxed);
        assert!(looks >= 30, "{looks} looks of the making");
        for k in 1..=looks {
            let failure = made(stop(k).0).expect_err("ended");
            assert_eq!(failure, Failure::new(ENDED), "look {k}");
        }
    }

    /// the scale of a drawing with no unit reaches its dashes, not its lines alone.
    #[test]
    fn dashes_follow_the_scale() {
        let file = written(
            "0 SECTION,2 TABLES,0 TABLE,2 LTYPE,0 LTYPE,2 PLAIN,49 5,49 -3,74 0,0 ENDTAB,0 ENDSEC,\
             0 SECTION,2 ENTITIES,0 LINE,8 0,6 PLAIN,10 0,20 0,11 90,21 0,0 ENDSEC,0 EOF",
        );
        let dash = |scale: f64| -> Vec<f64> {
            let answer = Answered {
                unit: unit::Unit::Millimeters,
                scale,
            };
            let mut making = Making {
                file: file.as_bytes(),
                stopped: Stopped::never(),
                given: Vec::new(),
            };
            make(&mut making, file.len() as u64, Some(answer)).expect("a page");
            let pdf = String::from_utf8(making.given).expect("a text");
            let (_, dash) = pdf.split_once("/Dash [").expect("a dashed line");
            let (dash, _) = dash.split_once(']').expect("its end");
            (dash.split(' ').map(|n| n.parse().expect("a number"))).collect()
        };
        let (one, two) = (dash(1.0), dash(2.0));
        assert_eq!(one.len(), 2);
        for (one, two) in one.iter().zip(two) {
            // Each is written with 4 decimals.
            assert!((two - 2.0 * one).abs() < 2.0e-4, "{one} {two}");
        }
    }

    /// A type that is not in the file or cannot be read is told once, however its name is written,
    /// and letters or a shape in one are; each where a line of the type is on the page, and only
    /// there.
    #[test]
    fn line_types_are_told_where_one_is_drawn() {
        let told = |layer_type: &str, lines: &str, large| -> Vec<String> {
            let text = format!(
                "0 SECTION,2 TABLES,0 TABLE,2 LTYPE,0 LTYPE,2 PLAIN,49 5,49 -5,74 0,\
                 0 LTYPE,2 LETTERS,49 5,74 0,49 -2,74 2,75 0,9 W,49 -2,74 0,0 LTYPE,2 BAD,49 x,\
                 0 ENDTAB,0 TABLE,2 LAYER,0 LAYER,2 A,70 0,62 7,6 {layer_type},0 ENDTAB,\
                 0 ENDSEC,0 SECTION,2 ENTITIES,{lines},0 ENDSEC,0 EOF"
            );
            (remarks(&drawn(&text), None, large).into_iter())
                .filter_map(|remark| match remark.text {
                    Text::Message { key, args } if key.contains("-type") => {
                        let args = args.into_iter().map(|(_, value)| format!(" {value}"));
                        Some(key.replace("remark-dxf-", "") + &args.collect::<String>())
                    }
                    _ => None,
                })
                .collect()
        };
        let long = "10 0,20 0,11 9,21 0";
        let line = format!("0 LINE,8 A,{long}");
        let own = |name: &str| format!("0 LINE,8 A,6 {name},{long}");
        let none: [&str; 0] = [];
        assert_eq!(told("Dashed", &line, false), ["type-unread Dashed"]);
        let twice = [line.clone(), own("DASHED"), own("bad")].join(",");
        let unread = ["type-unread Dashed", "type-unread bad"];
        assert_eq!(told("Dashed", &twice, false), unread);
        assert_eq!(told("Letters", &line, false), ["type-symbols"]);
        assert_eq!(told("Plain", &line, false), none);
        assert_eq!(told("Plain", &line, true), ["types-large"]);
        for solid in ["Continuous", "ByLayer", "ByBlock"] {
            assert_eq!(told(solid, &line, false), none, "{solid}");
        }
        assert_eq!(told("Dashed", &own("ByBlock"), false), none);
        assert_eq!(
            told("Dashed", "0 LINE,8 A,10 1,20 1,11 1,21 1", false),
            none
        );
    }

    /// The note on names stands where a name of a layer, a block or a line type was read byte by
    /// byte, and only there.
    #[test]
    fn names_that_look_garbled_are_told() {
        // AA has no character in the page 1253.
        let (greek, not_greek) = (&b"\xC1"[..], &b"\xAA"[..]);
        let layer = "0 LAYER,2 #,70 0,62 7,";
        let block = "0 BLOCK,2 #,0 ENDBLK,";
        let line = "0 LINE,8 0,6 #,10 0,20 0,11 9,21 0,";
        for (page, bytes, told) in [
            ("ANSI_1253", greek, false),
            ("ANSI_1253", not_greek, true),
            ("ANSI_1361", greek, true),
            ("", greek, true),
            ("ANSI_1361", b"Plain", false),
            ("", "\u{0416}".as_bytes(), false),
        ] {
            for [tables, blocks, entities] in [[layer, "", ""], ["", block, ""], ["", "", line]] {
                let text = format!(
                    "0 SECTION,2 HEADER,9 $DWGCODEPAGE,3 {page},0 ENDSEC,\
                     0 SECTION,2 TABLES,{tables}0 ENDSEC,0 SECTION,2 BLOCKS,{blocks}0 ENDSEC,\
                     0 SECTION,2 ENTITIES,{entities}0 ENDSEC,0 EOF"
                );
                let file = written(&text);
                let parts: Vec<&[u8]> = file.as_bytes().split(|&b| b == b'#').collect();
                let drawing = read_dxf(&parts.join(bytes)).expect("a drawing");
                let found = (remarks(&drawing, None, false).iter()).any(|remark| {
                    matches!(&remark.text, Text::Message { key, .. } if key == "remark-dxf-names")
                });
                assert_eq!(found, told, "{page} {bytes:X?} {text}");
            }
        }
    }

    /// The escapes of a block's name are decoded in the remark on it.
    #[test]
    fn a_remark_has_the_name_as_it_is_read() {
        let drawing = drawn(r"0 SECTION,2 ENTITIES,0 INSERT,8 0,2 \U+0416,0 ENDSEC,0 EOF");
        let names: Vec<_> = (remarks(&drawing, None, false).into_iter())
            .filter_map(|remark| match remark.text {
                Text::Message { key, args } if key == "remark-dxf-missing" => Some(args),
                _ => None,
            })
            .collect();
        assert_eq!(names, [[("name".to_string(), "Ж".to_string())]]);
    }
}
