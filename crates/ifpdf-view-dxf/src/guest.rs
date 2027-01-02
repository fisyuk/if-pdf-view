//! The built-in extension `view.dxf`: the format `.dxf`, whose
//! file it gives as a PDF of its real size, what it says of a drawing, and the background drawings are
//! shown on: its command and its tab of the Settings window.

use std::collections::HashMap;
use std::mem::discriminant;

use ifpdf_view_extension::{
    About, Answer, CommandDecl, Content, Declaration, Draft, ENDED, Effect, Failure, FormatDecl,
    Gives, Guest, Invocation, Level, Query, Reach, Remark, Request, Response, SettingsPlace,
    SettingsTabDecl, Text,
};
use ifpdf_view_shapes::ShapeError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::aside::{BOUNDS, Thing};
use crate::line_types::LISTS;
use crate::names::readable;
use crate::page::{Background, Paged, Unpaged, page};
use crate::unit::{self, Answer as Answered, UNIT};
use crate::{By, DxfDrawing, DxfError, DxfNote, DxfUnit, Passes, Stopped, read};

/// The extension's id, and its format's.
const DXF: &str = "view.dxf";
/// The command that chooses the background of drawings, and the tab it is chosen in.
const BACKGROUND: &str = "dxf.background";
/// The longest file read, bytes.
const LONGEST: u64 = 512 << 20;
/// What one call of [`Reach::read`] and of [`Reach::give`] takes.
const PART: usize = 16 << 20;
/// The most notes of one kind that name a type or a block: the file chooses how many there are, up to
/// one for each entity, and View shows [`ifpdf_view_extension::REMARKS_MAX`] remarks in all. Each kind
/// has its own, so types passed over leave the blocks that are missing their place.
const NAMED_MAX: usize = 1_000;
/// The most line types named one by one as not read: the rest are counted in one row, which View
/// drops with the other notes past its own bound.
const UNREAD_MAX: usize = 20;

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
                turns: false,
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
                place: SettingsPlace::OF_EXTENSION,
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
    let stopped = Stopped::from(reach.stopped());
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
    let beside = drawing.beside(unit, scale, BOUNDS.steps, &stopped);
    let beside = beside.ok_or_else(|| Failure::new(ENDED))?;
    let size = (unit, scale);
    let paged =
        page(&drawing, &paths, beside, size, background, LISTS, &stopped).map_err(unpaged)?;
    for part in paged.pdf.chunks(PART) {
        going()?;
        reach.give(part)?;
    }
    let remarks = remarks(&drawing, answer, paged.undashed, &stopped);
    let mut remarks = remarks.ok_or_else(|| Failure::new(ENDED))?;
    remarks.extend(remarks_beside(&drawing, &paged));
    Ok(Response::Made {
        remarks,
        about: (drawing.unit.is_none()).then(|| json!(unit::About::new(&paged.lines, answer))),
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

/// What is not shown of the drawing and why, a row for each, of a kind with names the first
/// [`NAMED_MAX`]: the notes another product reads count what stands beside the lines as skipped, but
/// the page has it. They have a type as the file writes it. None: stopped.
fn not_shown(drawing: &DxfDrawing, stopped: &Stopped) -> Option<Vec<DxfNote>> {
    let forms = DxfNote::Skipped {
        entity: "ATTDEF".to_string(),
        count: drawing.aside.forms,
    };
    let kept = |note: &DxfNote| match note {
        DxfNote::Skipped { entity, .. } => !matches!(
            entity.to_ascii_uppercase().as_str(),
            "DIMENSION" | "TEXT" | "MTEXT" | "ATTRIB" | "ATTDEF" | "SOLID" | "TRACE" | "HATCH"
        ),
        _ => true,
    };
    let passes = Passes::new(stopped);
    let mut out: Vec<DxfNote> = Vec::new();
    // The place in `out` of a kind and the name it has, and how many names of a kind are there.
    let mut places = HashMap::new();
    let mut named = HashMap::new();
    let notes = drawing.notes.iter().chain(&drawing.aside.notes);
    let notes = notes.map(|note| (note, kept(note)));
    for (note, kept) in notes.chain([(&forms, drawing.aside.forms > 0)]) {
        if !passes.go_on() {
            return None;
        }
        if !kept {
            continue;
        }
        let kind = discriminant(note);
        let name = match note {
            DxfNote::Skipped { entity: name, .. }
            | DxfNote::ExternalBlock(name)
            | DxfNote::MissingBlock(name)
            | DxfNote::BlockCycle(name) => Some(name.as_str()),
            DxfNote::OffPlane(_)
            | DxfNote::FitPointsOnly(_)
            | DxfNote::BadSpline(_)
            | DxfNote::PaperSpace(_)
            | DxfNote::ZeroLength(_) => None,
        };
        if let Some(told) = places.get(&(kind, name)).and_then(|&at| out.get_mut(at)) {
            match (told, note) {
                (DxfNote::Skipped { count: n, .. }, DxfNote::Skipped { count: more, .. })
                | (DxfNote::OffPlane(n), DxfNote::OffPlane(more))
                | (DxfNote::FitPointsOnly(n), DxfNote::FitPointsOnly(more))
                | (DxfNote::BadSpline(n), DxfNote::BadSpline(more))
                | (DxfNote::PaperSpace(n), DxfNote::PaperSpace(more))
                | (DxfNote::ZeroLength(n), DxfNote::ZeroLength(more)) => *n += more,
                _ => {}
            }
            continue;
        }
        if name.is_some() {
            let names = named.entry(kind).or_insert(0);
            if *names >= NAMED_MAX {
                continue;
            }
            *names += 1;
        }
        places.insert((kind, name), out.len());
        out.push(note.clone());
    }
    Some(out)
}

fn remark(level: Level, key: &str, args: &[(&str, String)]) -> Remark {
    Remark {
        level,
        text: Text::Message {
            key: format!("remark-dxf-{key}"),
            args: (args.iter())
                .map(|(name, value)| (name.to_string(), value.clone()))
                .collect(),
        },
        places: Vec::new(),
        asks: false,
    }
}

/// What the person should know of the texts, dimensions, solids and hatches of the drawing and of its
/// page, by the levels of [`remarks`].
fn remarks_beside(drawing: &DxfDrawing, paged: &Paged) -> Vec<Remark> {
    let aside = &drawing.aside;
    let left_out = aside.left_out + paged.left_out.len() + paged.hatches_left_out;
    let counted = [
        (Level::Error, "dimensions", aside.without_picture),
        (Level::Warning, "aside", left_out),
        (Level::Warning, "hatches-outline", paged.untold),
        (Level::Warning, "hatches-many", paged.many),
        (Level::Warning, "letters-missing", aside.missing),
    ];
    let mut out: Vec<Remark> = (counted.iter())
        .filter(|(.., n)| *n > 0)
        .map(|(level, key, n)| remark(*level, key, &[("count", n.to_string())]))
        .collect();
    if paged.letters {
        out.push(remark(Level::Note, "letters", &[]));
    }
    out
}

/// What the person should know of the drawing. A line that is missing is an error, for what is
/// measured may then be wrong; what never was a line is a warning; the rest is a note. `large`: its
/// line types were too large to show. `answer`: by it the drawing, which names no unit, was made:
/// nothing is left to check there. None: stopped.
fn remarks(
    drawing: &DxfDrawing,
    answer: Option<Answered>,
    large: bool,
    stopped: &Stopped,
) -> Option<Vec<Remark>> {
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
    for note in &not_shown(drawing, stopped)? {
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
    // Of the lines on the page alone, those of a dimension among them.
    let mut unread = vec![false; drawing.unread.len()];
    let mut symbols = false;
    let beside = (drawing.aside.things.iter()).filter_map(|(_, thing)| match thing {
        Thing::Line(path) => Some(path),
        _ => None,
    });
    let passes = Passes::new(stopped);
    for path in drawing.drawn().chain(beside) {
        if !passes.go_on() {
            return None;
        }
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
    let mut more = 0;
    let unread = drawing.unread.iter().zip(unread);
    for (at, (name, _)) in unread.filter(|(_, told)| *told).enumerate() {
        if !passes.go_on() {
            return None;
        }
        match at < UNREAD_MAX {
            true => out.push(remark(Level::Note, "type-unread", &[named(name)])),
            false => more += 1,
        }
    }
    if more > 0 {
        out.push(remark(Level::Note, "type-unread-more", &[count(&more)]));
    }
    if symbols {
        out.push(remark(Level::Note, "type-symbols", &[]));
    }
    if large {
        out.push(remark(Level::Note, "types-large", &[]));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::aside::Bounds;
    use crate::hatches::tests::squares;
    use crate::hatches::{Hatched, MOST, Most, NUMBERS, Part};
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

    /// The remarks of [`remarks`] with no answer and no stop.
    fn told(drawing: &DxfDrawing, large: bool) -> Vec<Remark> {
        remarks(drawing, None, large, &Stopped::never()).expect("not stopped")
    }

    /// A stop set from its look `from` on, and the count of its looks.
    fn stop(from: usize) -> (Stopped, Arc<AtomicUsize>) {
        let looks = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&looks);
        let look = move || counted.fetch_add(1, Ordering::Relaxed) + 1 >= from;
        let stopped = ifpdf_view_extension::Stopped::new(Arc::new(look));
        (Stopped::from(stopped), looks)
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

        fn stopped(&self) -> ifpdf_view_extension::Stopped {
            let own = self.stopped.clone();
            ifpdf_view_extension::Stopped::new(Arc::new(move || own.is_set()))
        }
    }

    /// Whichever look sees the stop, the reading, the paths and the making end by it, and nothing cut
    /// short passes for a drawing. A file for each loop that may be long: comments, an array, the
    /// steps of a polyline, the pieces of a spline, what a dimension holds and does not show.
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
        let hidden = "0 ATTRIB,8 0,10 0,20 0,40 1,1 A,70 1,".repeat(100);
        let hidden = entities(
            &format!(
                "0 BLOCK,2 B,70 0,{hidden}0 ENDBLK,\
                 0 BLOCK,2 D,70 1,0 INSERT,8 0,2 B,70 100,71 1,44 2,45 2,0 ENDBLK,"
            ),
            "0 DIMENSION,8 0,2 D,",
        );
        for (name, file, reading, making) in [
            ("comments", &comments, 20, 0),
            ("array", &array(line, "70 100,71 50"), 9, 0),
            ("polyline", &array(&polyline, "70 16,71 1"), 4, 4),
            ("spline", &spline, 15, 15),
            ("hidden", &hidden, 9, 0),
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

    /// Whatever a text or a dimension holds, the drawing opens with its line, and what is not shown is
    /// counted. With small bounds, the dimension after the one that reaches them is counted too, though
    /// it is sound; a walk without end would meet the stop.
    #[test]
    fn a_text_refuses_no_drawing() {
        let line = "0 LINE,8 0,10 0,20 0,11 9,21 0,";
        let file = |blocks: &str, entities: &str| {
            written(&format!(
                "0 SECTION,2 BLOCKS,0 BLOCK,2 D,70 1,{line}0 ENDBLK,{blocks}0 ENDSEC,\
                 0 SECTION,2 ENTITIES,{line}{entities}0 ENDSEC,0 EOF"
            ))
        };
        // How many things the rows tell as not shown, and whether there are letters on the page.
        let shown = |file: &str, bounds: Bounds, stopped: &Stopped| {
            let drawing = read::read_within(file.as_bytes(), stopped, bounds)?;
            let (unit, scale) = (DxfUnit::Millimeters, 1.0);
            let paths = drawing.paths_until(unit, scale, stopped);
            let paths = paths.expect("in range").ok_or(DxfError::Stopped)?;
            let beside = drawing.beside(unit, scale, bounds.steps, stopped);
            let beside = beside.ok_or(DxfError::Stopped)?;
            let size = (unit, scale);
            let paged = page(
                &drawing,
                &paths,
                beside,
                size,
                Background::Black,
                LISTS,
                stopped,
            );
            let paged = paged.ok().ok_or(DxfError::Stopped)?;
            let counts = |wanted: &str| {
                (remarks_beside(&drawing, &paged).into_iter())
                    .find_map(|row| match row.text {
                        Text::Message { key, args } if key == wanted => args.into_iter().next(),
                        _ => None,
                    })
                    .map_or(0, |(_, n)| n.parse::<usize>().expect("a count"))
            };
            let b = &paged.lines;
            let (w, h) = (b.x1 - b.x0, b.y1 - b.y0);
            assert!(
                (w * 25.4 / 72.0 - 9.0).abs() < 0.001 && h < 0.001,
                "the line"
            );
            Ok::<_, DxfError>((counts("remark-dxf-aside"), paged.letters))
        };
        let text = |point: &str, more: &str| format!("0 TEXT,8 0,{point},20 0,{more},1 A,");
        let long = "x".repeat(300);
        let inserted = format!(
            "0 BLOCK,2 B,70 0,{}0 INSERT,8 0,2 B,0 ENDBLK,",
            text("10 0", "40 1")
        );
        let never = stop(usize::MAX).0;
        for (blocks, entities, expected) in [
            ("", text("10 0", "40 x"), (1, false)),
            ("", text("10 inf", "40 1"), (1, false)),
            ("", text("10 0", &format!("40 1,7 {long}")), (1, false)),
            ("", text("10 1e12", "40 1"), (1, false)),
            (&*inserted, "0 INSERT,8 0,2 B,".to_string(), (0, true)),
        ] {
            let file = file(blocks, &entities);
            assert_eq!(shown(&file, BOUNDS, &never), Ok(expected), "{entities:.60}");
        }

        // The layout looks at the stop too: letters enough for a look of its own.
        let letters = "A".repeat(4096);
        let of = |letters: &str| file("", &format!("0 MTEXT,8 0,10 0,20 0,40 1,1 {letters},"));
        let looks_of = |file: &str| {
            let (never, looks) = stop(usize::MAX);
            assert_eq!(shown(file, BOUNDS, &never), Ok((0, true)));
            looks.load(Ordering::Relaxed)
        };
        let (few, many) = (looks_of(&of("A")), looks_of(&of(&letters)));
        assert!(many >= few + 4, "{many} looks, {few} of a letter");
        for k in 1..=many {
            assert_eq!(
                shown(&of(&letters), BOUNDS, &stop(k).0),
                Err(DxfError::Stopped),
                "look {k}"
            );
        }

        let small = Bounds {
            looked: 5_000,
            steps: 1_000,
            characters: 1_000,
            letters: 100,
        };
        let mut chain = String::new();
        for k in 0..16 {
            chain += &format!("0 BLOCK,2 K{k},70 0,");
            match k {
                15 => chain += "0 POINT,8 0,10 0,20 0,",
                _ => chain += &format!("0 INSERT,8 0,2 K{},", k + 1).repeat(100),
            }
            chain += "0 ENDBLK,";
        }
        let cells = "0 BLOCK,2 E,70 0,0 ENDBLK,\
                     0 BLOCK,2 A,70 0,0 INSERT,8 0,2 E,70 32767,71 32767,44 1,45 1,0 ENDBLK,";
        // What shows nothing in a dimension, by itself under the bound and in 40 cells over it.
        let repeated = |entity: &str| {
            format!(
                "0 BLOCK,2 B,70 0,{}0 ENDBLK,\
                 0 BLOCK,2 A,70 0,0 INSERT,8 0,2 B,70 40,71 1,44 1,45 1,0 ENDBLK,",
                entity.repeat(200)
            )
        };
        let hidden = repeated("0 ATTRIB,8 0,10 0,20 0,40 1,1 A,70 1,");
        let forms = repeated("0 ATTDEF,8 0,10 0,20 0,40 1,1 A,2 T,70 0,");
        let codes = "\\L\\l".repeat(300);
        let many = "A".repeat(200);
        for (name, blocks, entities) in [
            (
                "letters",
                "",
                format!("0 MTEXT,8 0,10 0,20 0,40 1,1 {many},"),
            ),
            (
                "codes",
                "",
                format!("0 MTEXT,8 0,10 0,20 0,40 1,1 {codes},"),
            ),
            ("blocks", &*chain, "0 DIMENSION,8 0,2 K0,".to_string()),
            ("cells", cells, "0 DIMENSION,8 0,2 A,".to_string()),
            ("hidden", &*hidden, "0 DIMENSION,8 0,2 A,".to_string()),
            ("forms", &*forms, "0 DIMENSION,8 0,2 A,".to_string()),
        ] {
            let file = file(blocks, &(entities + "0 DIMENSION,8 0,2 D,"));
            let found = shown(&file, small, &stop(1_000).0);
            assert_eq!(found, Ok((2, false)), "{name}");
        }
        // Within the bounds a dimension alone is there.
        let sound = file("", "0 DIMENSION,8 0,2 D,");
        assert_eq!(shown(&sound, small, &never), Ok((0, false)));
    }




    #[test]
    fn a_hatch_refuses_no_drawing() {
        let line = "0 LINE,8 0,10 0,20 0,11 9,21 0,";
        let file = |blocks: &str, entities: &str| {
            written(&format!(
                "0 SECTION,2 BLOCKS,0 BLOCK,2 D,70 1,{line}0 ENDBLK,{blocks}0 ENDSEC,\
                 0 SECTION,2 ENTITIES,{line}{entities}0 TEXT,8 0,10 0,20 0,40 1,1 A,\
                 0 DIMENSION,8 0,2 D,0 ENDSEC,0 EOF"
            ))
        };
        // What there is of each hatch: how many lines of a pattern, or of what else.
        #[derive(Debug, PartialEq)]
        enum Is {
            Lines(usize),
            Solid,
            Outline,
        }
        // Of a file its hatches, how many are left out, and whether its text and its dimension are there.
        let shown =
            |file: &str, (bounds, numbers, most): (Bounds, usize, Most), stopped: &Stopped| {
                let drawing = read::read_hatched(file.as_bytes(), stopped, bounds, numbers)?;
                let (unit, scale) = (DxfUnit::Millimeters, 1.0);
                let paths = drawing.paths_until(unit, scale, stopped);
                let paths = paths.expect("in range").ok_or(DxfError::Stopped)?;
                let beside = drawing.beside_within(unit, scale, bounds.steps, most, stopped);
                let beside = beside.ok_or(DxfError::Stopped)?;
                let is = |hatch: &Hatched| {
                    let lines = hatch.parts.iter().map(|part| match part {
                        Part::Lines(_, path) => path.0.len() / 2,
                        _ => 0,
                    });
                    match hatch.parts.first() {
                        Some(Part::Outline(_)) => Is::Outline,
                        Some(Part::Solid(_)) => Is::Solid,
                        _ => Is::Lines(lines.sum()),
                    }
                };
                let is: Vec<Is> = beside.hatches.iter().map(is).collect();
                let there = beside.items.len();
                let (on, size) = (Background::Black, (unit, scale));
                let paged = page(&drawing, &paths, beside, size, on, LISTS, stopped);
                let paged = paged.ok().ok_or(DxfError::Stopped)?;
                let pdf = String::from_utf8_lossy(&paged.pdf);
                for row in pdf.lines().filter(|row| row.ends_with(" S")) {
                    let pieces = row.split(' ').filter(|word| ["l", "h"].contains(word));
                    // The straight ones: there is no other here.
                    assert!(pieces.count() <= 1_000, "{row:.60}");
                }
                let left_out = paged.hatches_left_out + drawing.aside.left_out;
                Ok::<_, DxfError>((is, left_out, there + paged.left_out.len()))
            };
        // Hatches over a square of 10 millimeters: a pattern of lines so far apart, of dashes, a solid.
        let square = [[0.0, 0.0, 10.0]];
        let pattern = |apart: &str, dashes: &str| {
            let more = format!("75 0,76 1,78 1,53 0,43 0,44 0,45 0,46 {apart},{dashes}");
            squares("8 0,10 0,20 0,70 0", &square, &more)
        };
        let far = |lines: &str, dashes: &str| {
            let more = format!("75 0,76 1,78 1,53 0,{lines},79 2,{dashes}");
            squares("8 0,10 0,20 0,70 0", &square, &more)
        };
        let five = || pattern("2", "79 0");
        let many = |solid: u8, count: u8| {
            let loops: Vec<_> = (0..count).map(|x| [f64::from(x) * 2.0, 0.0, 1.0]).collect();
            squares(&format!("8 0,10 0,20 0,70 {solid}"), &loops, "75 0,76 1")
        };
        // Each round all those after it.
        let nest = |count: u8| {
            let loops: Vec<_> = (0..count)
                .map(|x| [f64::from(x), f64::from(x), f64::from(count - x) * 2.0])
                .collect();
            squares("8 0,10 0,20 0,70 1", &loops, "75 0,76 1")
        };
        // 40 stripes one over the other, 10.55 high. The end of the first is an arc of one cubic that
        // comes to 10.47, its control points to 10.63: round those the drawer finds the stack wider than
        // high.
        let stripes = || {
            let rows: String = (0..39)
                .map(|row| {
                    let low = 2.77 + f64::from(row) * 0.2;
                    let high = low + 0.18;
                    format!(
                        "92 2,72 0,73 1,93 4,10 0,20 {low},10 10,20 {low},10 10,20 {high},10 0,20 {high},97 0,"
                    )
                })
                .collect();
            format!(
                "0 HATCH,8 0,10 0,20 0,70 1,91 40,92 2,72 1,73 1,93 4,10 0,20 0,42 0,\
                 10 10,20 0,42 0.365,10 10,20 2.577,42 0,10 0,20 2.577,42 0,97 0,\
                 {rows}75 0,76 1,98 0,"
            )
        };
        let none = usize::MAX;
        let wide = Most {
            pieces: none,
            own: none,
            all: none,
            work: none,
        };
        let small = |numbers: usize, most: Most| (BOUNDS, numbers, most);
        let triangle = "0 HATCH,8 0,10 0,20 0,70 0,91 1,92 2,72 0,73 1,93 3,10 0,20 0,10 9,20 0,10 0,20 9,\
                        97 0,75 0,76 1,98 0,";
        let block = format!("0 BLOCK,2 T,70 0,{triangle}0 ENDBLK,");
        let array = "0 INSERT,8 0,2 T,70 20,71 1,44 1,45 1,";
        let own = Most { own: 50, ..wide };
        let letters = Bounds {
            letters: 1,
            ..BOUNDS
        };
        let outlines = |n: usize| (0..n).map(|_| Is::Outline).collect::<Vec<_>>();
        for (name, blocks, entities, bounds, expected, left_out, there) in [
            // 100 lines; 5 lines of 50 dashes.
            (
                "own, lines",
                "",
                pattern("0.1", "79 0") + &five(),
                small(none, own),
                vec![Is::Outline, Is::Lines(5)],
                0,
                2,
            ),
            (
                "own, dashes",
                "",
                pattern("2", "79 2,49 0.1,49 -0.1") + &five(),
                small(none, own),
                vec![Is::Outline, Is::Lines(5)],
                0,
                2,
            ),
            // The third would fit, and a solid is none of them.
            (
                "all",
                "",
                [five(), five(), pattern("5", "79 0"), many(1, 1)].concat(),
                small(none, Most { all: 8, ..wide }),
                vec![Is::Lines(5), Is::Outline, Is::Outline, Is::Solid],
                0,
                2,
            ),
            // 40 loops one in the other are 780 pairs, and side by side none.
            (
                "work",
                "",
                [five(), many(1, 40), nest(40), five(), many(1, 1)].concat(),
                small(none, Most { work: 700, ..wide }),
                vec![
                    Is::Lines(5),
                    Is::Solid,
                    Is::Outline,
                    Is::Outline,
                    Is::Outline,
                ],
                0,
                2,
            ),
            // Along the height none of them is asked, along the width every pair.
            (
                "work, a stack near a square",
                "",
                stripes(),
                small(none, Most { work: 700, ..wide }),
                vec![Is::Outline],
                0,
                2,
            ),
            (
                "numbers",
                "",
                [five(), many(0, 40), five()].concat(),
                small(100, wide),
                vec![Is::Lines(5)],
                2,
                2,
            ),
            (
                "pieces",
                &*block,
                array.to_string() + &five(),
                small(none, Most { pieces: 99, ..wide }),
                outlines(19),
                2,
                2,
            ),
            // The text ends what stands beside the lines, and no hatch.
            (
                "letters",
                "",
                "0 TEXT,8 0,10 0,20 0,40 1,1 AAA,".to_string() + &five(),
                (letters, NUMBERS, MOST),
                vec![Is::Lines(5)],
                3,
                0,
            ),
            (
                "step",
                "",
                pattern("1e-12", "79 0") + &pattern("0.002", "79 0"),
                small(NUMBERS, MOST),
                vec![Is::Outline, Is::Lines(5_000)],
                0,
                2,
            ),
            // Origins and a base too far off along their lines for a period to count there.
            (
                "far origins",
                "",
                far("43 0,44 -1000000000,45 100000000,46 1", "49 1,49 -1.2") + &five(),
                small(NUMBERS, MOST),
                // The lines at 0 to 9, 5 dashes each wherever the first begins: 10 = 5 * 2.2 - 1.
                vec![Is::Lines(50), Is::Lines(5)],
                0,
                2,
            ),
            (
                "far base",
                "",
                far("43 1e16,44 0,45 0,46 2", "49 0.1,49 -0.1") + &five(),
                small(NUMBERS, MOST),
                vec![Is::Outline, Is::Lines(5)],
                0,
                2,
            ),
            // 303,030 crossings of one side, and the next goes over what is held.
            (
                "crossings",
                "",
                pattern("3.3e-5", "79 0") + &five(),
                small(
                    NUMBERS,
                    Most {
                        work: 300_000,
                        ..MOST
                    },
                ),
                vec![Is::Outline, Is::Outline],
                0,
                2,
            ),
            (
                "gap",
                "",
                pattern("2", "79 2,49 0,49 -1e-12") + &five(),
                small(NUMBERS, MOST),
                vec![Is::Outline, Is::Lines(5)],
                0,
                2,
            ),
            (
                "loops",
                "",
                squares("8 0,10 0,20 0,70 0", &[[0.0, 0.0, 1.0]; 1_000], "75 0,76 1") + &five(),
                small(NUMBERS, MOST),
                vec![Is::Outline, Is::Lines(5)],
                0,
                2,
            ),
        ] {
            let found = shown(&file(blocks, &entities), bounds, &stop(5_000).0);
            assert_eq!(found, Ok((expected, left_out, there)), "{name}");
        }

        // Each loop that may be long, with the least of its looks, one in 1,024 steps.
        let corners: String = (0..4_096)
            .map(|x| format!("10 {x},20 {},", x % 2))
            .collect();
        let corners = format!(
            "0 HATCH,8 0,10 0,20 0,70 1,91 1,92 2,72 0,73 1,93 4096,{corners}97 0,75 0,76 1,98 0,"
        );
        for (name, entity, least) in [
            // The crossings, each again on its line, the count and the making.
            ("lines", pattern("0.002", "79 0"), 9 + 9 + 4 + 4),
            ("dashes", pattern("5", "79 2,49 0.001,49 -0.001"), 9),
            // Every loop against every other.
            ("solid", many(1, 100).replace("75 0", "75 2"), 9),
            // The pairs of the file, and its corners on the page.
            ("corners", corners, 8 + 4),
        ] {
            let file = file("", &entity);
            let (never, looks) = stop(usize::MAX);
            let bounds = (BOUNDS, NUMBERS, MOST);
            shown(&file, bounds, &never).expect(name);
            let looks = looks.load(Ordering::Relaxed);
            assert!(looks >= least, "{name}: {looks} looks");
            for k in 1..=looks {
                let found = shown(&file, bounds, &stop(k).0);
                assert_eq!(found, Err(DxfError::Stopped), "{name}: look {k}");
            }
        }
    }

    /// What a drawing and the pictures of its dimensions do not show has one row, in the order met.
    #[test]
    fn what_is_not_shown_is_told_once() {
        let circle = "0 CIRCLE,8 0,10 0,20 0,40 5,210 1,220 0,230 0,";
        let drawing = drawn(&format!(
            "0 SECTION,2 BLOCKS,0 BLOCK,2 D,70 1,0 WIPEOUT,8 0,0 LEADER,8 0,0 TOLERANCE,8 0,{circle}\
             0 INSERT,8 0,2 M,0 INSERT,8 0,2 N,0 ENDBLK,0 ENDSEC,\
             0 SECTION,2 ENTITIES,0 TOLERANCE,8 0,0 LEADER,8 0,0 TOLERANCE,8 0,{circle}0 INSERT,8 0,2 M,\
             0 ATTDEF,8 0,10 0,20 0,40 1,1 A,2 T,70 0,0 TEXT,8 0,10 0,20 0,40 1,1 A,\
             0 DIMENSION,8 0,2 D,0 ENDSEC,0 EOF"
        ));
        let skipped = |entity: &str, count| DxfNote::Skipped {
            entity: entity.to_string(),
            count,
        };
        let expected = [
            skipped("TOLERANCE", 3),
            skipped("LEADER", 2),
            DxfNote::OffPlane(2),
            DxfNote::MissingBlock("M".to_string()),
            skipped("WIPEOUT", 1),
            DxfNote::MissingBlock("N".to_string()),
            skipped("ATTDEF", 1),
        ];
        let found = not_shown(&drawing, &Stopped::never());
        assert_eq!(found.as_deref(), Some(&expected[..]));
    }

    /// Of names without number, of types and of blocks, each kind has the first of its own, a type
    /// among them is counted to the end, and the stop is looked at among them.
    #[test]
    fn names_without_number_are_bounded() {
        let all =
            |one: &dyn Fn(usize) -> String| -> String { (0..NAMED_MAX + 500).map(one).collect() };
        let blocks = all(&|i| {
            format!(
                "0 BLOCK,2 E{i},70 4,0 ENDBLK,0 BLOCK,2 C{i},70 0,0 INSERT,8 0,2 C{i},0 ENDBLK,"
            )
        });
        let entities = all(&|i| {
            format!("0 X{i},8 0,0 INSERT,8 0,2 E{i},0 INSERT,8 0,2 M{i},0 INSERT,8 0,2 C{i},")
        });
        let file = written(&format!(
            "0 SECTION,2 BLOCKS,{blocks}0 BLOCK,2 D,70 1,0 X0,8 0,0 Y,8 0,0 ENDBLK,0 ENDSEC,\
             0 SECTION,2 ENTITIES,0 LINE,8 0,10 0,20 0,11 9,21 0,{entities}\
             0 CIRCLE,8 0,10 0,20 0,40 5,210 1,220 0,230 0,0 DIMENSION,8 0,2 D,0 ENDSEC,0 EOF"
        ));
        let first = |one: &dyn Fn(String) -> DxfNote, letter: &str| -> Vec<DxfNote> {
            (0..NAMED_MAX)
                .map(|i| one(format!("{letter}{i}")))
                .collect()
        };
        let skipped = |entity: String| DxfNote::Skipped {
            count: if entity == "X0" { 2 } else { 1 },
            entity,
        };
        let drawing = read_dxf(file.as_bytes()).expect("a drawing");
        let found = not_shown(&drawing, &Stopped::never()).expect("not stopped");
        for (kind, expected) in [
            ("types", first(&skipped, "X")),
            ("external", first(&DxfNote::ExternalBlock, "E")),
            ("missing", first(&DxfNote::MissingBlock, "M")),
            ("cycle", first(&DxfNote::BlockCycle, "C")),
            ("off the plane", vec![DxfNote::OffPlane(1)]),
        ] {
            let of = |note: &&DxfNote| {
                (expected.first()).is_some_and(|e| discriminant(e) == discriminant(*note))
            };
            let found: Vec<&DxfNote> = found.iter().filter(of).collect();
            assert!(
                found.iter().copied().eq(&expected),
                "{kind}: {}",
                found.len()
            );
        }

        // The last look is among the notes, once the page is given.
        let made = |stopped: Stopped| {
            let mut making = Making {
                file: file.as_bytes(),
                stopped,
                given: Vec::new(),
            };
            let result = make(&mut making, file.len() as u64, None);
            (result, making.given.len())
        };
        let (never, looks) = stop(usize::MAX);
        made(never).0.expect("a page");
        let (result, given) = made(stop(looks.load(Ordering::Relaxed)).0);
        assert_eq!(result.expect_err("ended"), Failure::new(ENDED));
        assert!(given > 0, "ended before the notes");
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
            (self::told(&drawn(&text), large).into_iter())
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

    /// Of line types without number that cannot be read the first are named and the last row counts
    /// the rest, and the pass over the lines, the only long one here, looks at the stop.
    #[test]
    fn unread_line_types_are_bounded() {
        let drawing = |types: usize| {
            let line = |i| format!("0 LINE,8 0,6 T{},10 0,20 0,11 9,21 0,", i % types);
            let lines: String = (0..3_000).map(line).collect();
            drawn(&format!("0 SECTION,2 ENTITIES,{lines}0 ENDSEC,0 EOF"))
        };
        let rows = |types: usize| -> Vec<(String, String)> {
            (told(&drawing(types), false).into_iter())
                .filter_map(|remark| match remark.text {
                    Text::Message { key, mut args } if key.contains("type-unread") => {
                        Some((key.replace("remark-dxf-", ""), args.pop()?.1))
                    }
                    _ => None,
                })
                .collect()
        };
        let named = |i| ("type-unread".to_string(), format!("T{i}"));
        let mut expected: Vec<_> = (0..UNREAD_MAX).map(named).collect();
        assert_eq!(rows(UNREAD_MAX), expected);
        expected.push(("type-unread-more".to_string(), 2_000.to_string()));
        assert_eq!(rows(UNREAD_MAX + 2_000), expected);

        let stopped = remarks(&drawing(1), None, false, &stop(1).0);
        assert_eq!(stopped, None);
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
                let found = (self::told(&drawing, false).iter()).any(|remark| {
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
        let names: Vec<_> = (told(&drawing, false).into_iter())
            .filter_map(|remark| match remark.text {
                Text::Message { key, args } if key == "remark-dxf-missing" => Some(args),
                _ => None,
            })
            .collect();
        assert_eq!(names, [[("name".to_string(), "Ж".to_string())]]);
    }
}
