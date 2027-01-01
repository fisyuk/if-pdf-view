//! Simulate Flexo: the quality control tool that shows the
//! highlights as a flexo press will print them. An ink weaker than the minimum dot is gone, the
//! minimum dot comes out larger than asked, and the gain falls away to Gain up to; or the print
//! goes by a curve of the press read from a file. The guest keeps Prints at, Gain up to, the
//! curve's Prints at and the graph's fold and part, one set for the application, and answers
//! `Treatment::Print` with them. The press is View's: the minimum dot (`check.dot`),
//! the way, the curve read from a file and its plates (`flexo.way`, `flexo.curve`,
//! `flexo.plates`) come by `Query::Press`; View prints the plates by the guest's part. The status
//! line names the print of the picture shown (`Query::Printed`), not the numbers just typed.

use ifpdf_view_extension::{
    Answer, CheckDecl, CheckGroup, Content, CurveNote, CurveOf, Declaration, Failure, Field, Graph,
    GraphLine, GraphMark, Guest, Icon, InkCurve, Invocation, ListedInk, PickOption, Press,
    PressCurve, Print, Printed, Query, Reach, Request, Response, Text, Treatment, kinds,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{NoOutput, command, done, kept, key, out_of_place, run, save, settings};

/// The tool Simulate Flexo: the highlights as they will print.
pub const FLEXO: &str = "view.flexo";
/// `flexo.prints`: what the minimum dot prints at.
const PRINTS_AT: &str = "flexo.prints";
/// `flexo.range`: up to what percent the print strengthens the highlights.
const RANGE_UP_TO: &str = "flexo.range";
/// `flexo.graph`: the graph folded or not, and the part it shows.
const GRAPH: &str = "flexo.graph";
/// `check.dot`, View's: the minimum dot of the way in effect.
const CHECK_DOT: &str = "check.dot";
/// `flexo.curve`, View's: loads a curve file; without a path it asks by the system's dialog.
const CURVE: &str = "flexo.curve";
/// `flexo.way`, View's: what the print goes by, Numbers or Curve.
const WAY: &str = "flexo.way";
/// `flexo.plates`, View's: the print of a file's plates made with its compensation, or without.
const PLATES: &str = "flexo.plates";
/// `flexo.ink`, View's: the curve of the loaded file a spot ink prints by, or none.
const INK: &str = "flexo.ink";

/// What the minimum dot prints at by default, tenths of a percent.
const PRINTS: u32 = 50;
/// Gain up to by default and at most, tenths of a percent.
const RANGE: [u32; 2] = [500, 1000];
/// The minimum dot's default, least but 0 and most, tenths of a percent.
///
const DOT: [u32; 3] = [20, 4, 500];
/// The most a tone of View's print takes, tenths of a percent: 100 %.
const PERMILLE: u32 = 1000;
/// The extensions of a curve file, as View's dialog takes them, in capitals too.
const CURVE_EXTENSIONS: [&str; 5] = ["dgc", "csv", "txt", "acv", "amp"];

/// Simulate Flexo: a plate cylinder with its halftone dots.
const ICON: &str = "M6.5 6A2.5 6 0 0 0 6.5 18A2.5 6 0 0 0 6.5 6ZM6.5 6H17.5M6.5 18H17.5M17.5 6A2.5 \
                    6 0 0 1 17.5 18M11 9.8V10.6M14.5 9.8V10.6M11 13.6V14.4M14.5 13.6V14.4";
/// The × that takes the curve out of effect.
const CROSS: &str = "M7 7L17 17M17 7L7 17";

/// The settings it keeps, tenths of a percent: Prints at and Gain up to of the numbers, Prints at
/// of the way Curve and whether it is on, the graph unfolded and showing 0 to 100 %. Each stored
/// only while not its default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    #[serde(default = "prints_default", skip_serializing_if = "is_prints_default")]
    prints: u32,
    #[serde(default = "range_default", skip_serializing_if = "is_range_default")]
    range: u32,
    #[serde(default = "prints_default", skip_serializing_if = "is_prints_default")]
    curve_prints: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    curve_prints_on: bool,
    #[serde(default = "unfolded", skip_serializing_if = "is_unfolded")]
    graph: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    whole: bool,
}

impl Default for Kept {
    fn default() -> Kept {
        Kept {
            prints: PRINTS,
            range: RANGE[0],
            curve_prints: PRINTS,
            curve_prints_on: false,
            graph: true,
            whole: false,
        }
    }
}

fn prints_default() -> u32 {
    PRINTS
}

fn is_prints_default(tenths: &u32) -> bool {
    *tenths == PRINTS
}

fn range_default() -> u32 {
    RANGE[0]
}

fn is_range_default(tenths: &u32) -> bool {
    *tenths == RANGE[0]
}

fn unfolded() -> bool {
    true
}

fn is_unfolded(open: &bool) -> bool {
    *open
}

impl Kept {
    /// The settings as kept, each number checked as View's form checked it: Prints at under
    /// 0.4 %, not under Gain up to, or Gain up to over 100 % give both their defaults; the curve's
    /// Prints at out of 0.1 to 99.9 %, its default.
    fn checked(self) -> Kept {
        let ([_, least, _], [_, most]) = (DOT, RANGE);
        let ordered = least <= self.prints && self.prints < self.range && self.range <= most;
        let (prints, range) = match ordered {
            true => (self.prints, self.range),
            false => (PRINTS, RANGE[0]),
        };
        let curve_prints = match (1..=999).contains(&self.curve_prints) {
            true => self.curve_prints,
            false => PRINTS,
        };
        Kept {
            prints,
            range,
            curve_prints,
            ..self
        }
    }
}

/// The settings of `flexo.prints` and `flexo.range`: percent, rounded to a tenth.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FlexoSettings {
    pub percent: f64,
}

/// The settings of `flexo.prints`: the percent, rounded to a tenth, and, for the way Curve alone,
/// whether it is on; what is left out stays.
#[derive(Clone, Copy, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PrintsSettings {
    #[serde(default)]
    pub percent: Option<f64>,
    #[serde(default)]
    pub on: Option<bool>,
}

/// The settings of `flexo.graph`: unfolded, and 0 to 100 % shown; what is left out stays.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphSettings {
    #[serde(default)]
    pub open: Option<bool>,
    #[serde(default)]
    pub whole: Option<bool>,
}

/// The numbers of the print in tenths of a percent, and their rule,
/// as View's print takes them (`ifpdf_view_qc::Numbers`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Numbers {
    dot: u32,
    prints: u32,
    range: u32,
}

impl Numbers {
    /// What the minimum dot prints at in effect: the larger of the two numbers.
    fn step(&self) -> u32 {
        self.prints.max(self.dot)
    }

    /// Whether Prints at has something to act on: a minimum dot under the gain's range.
    fn gains(&self) -> bool {
        0 < self.dot && self.dot < self.range
    }

    /// The percent on the print of a tint of `percent` in the file: nothing under the minimum
    /// dot; from it the gain, falling in a line to the end of its range; the file's own after.
    fn on_print(&self, percent: f64) -> f64 {
        let [dot, step, range] = [self.dot, self.step(), self.range].map(|t| f64::from(t) / 10.0);
        if percent < dot {
            return 0.0;
        }
        if !self.gains() || percent >= range {
            return percent;
        }
        percent + (step - dot) * (range - percent) / (range - dot)
    }
}

/// The print by the press's curve in effect: the curve, its plates compensated or not, the
/// minimum dot in effect, and Prints at where it is on (tenths of a percent).
struct Curved<'a> {
    curve: &'a PressCurve,
    compensated: bool,
    dot: u32,
    prints: Option<u32>,
}

/// The value at `percent` of a table of each tenth of a percent; past its ends, its last; with no
/// table, the percent.
fn at_tenth<T: Copy>(table: &[T], percent: f64, of: impl Fn(T) -> f64) -> f64 {
    let Some(last) = table.len().checked_sub(1) else {
        return percent;
    };
    let at = (percent * 10.0).round().clamp(0.0, last as f64) as usize;
    of(table[at])
}

impl Curved<'_> {
    /// The curve's own print of a tint of `percent`, from View's print of each tenth of a percent
    /// (`PressCurve::prints`).
    fn curve_at(&self, percent: f64) -> f64 {
        let plates = usize::from(self.compensated);
        at_tenth(&self.curve.prints, percent, |prints: [f64; 2]| {
            prints[plates]
        })
    }

    /// The print where an ink prints and a curve gives `print`: the larger of it and Prints at,
    /// which a minimum dot of 0 turns off.
    fn strengthened(&self, print: f64) -> f64 {
        match self.prints.filter(|_| self.dot > 0) {
            Some(prints) => print.max(f64::from(prints) / 10.0),
            None => print,
        }
    }

    /// From what percent an ink by one of the curves of a file with a curve per ink prints: the
    /// larger of the minimum dot and the curve's first printing point; none, it never prints.
    ///
    fn from(&self, ink: &InkCurve) -> Option<f64> {
        let first = ink.first?;
        Some(f64::from(first.max(self.dot)) / 10.0)
    }
}

/// Tenths of a percent as a percent's text: "2", "2.5".
fn percent(tenths: u32) -> String {
    match tenths % 10 {
        0 => format!("{}", tenths / 10),
        rest => format!("{}.{rest}", tenths / 10),
    }
}

/// A percent asked for in tenths, rounded; below 0, 0; past the most a number holds, the most.
fn tenths(percent: f64) -> u32 {
    (percent * 10.0).round() as u32
}

/// The part the graph shows, in percent from 0: the whole scale, or the highlights.
fn most(whole: bool) -> f64 {
    if whole { 100.0 } else { 20.0 }
}

/// A line of a number in percent, with a checkbox in its label's place where `check` is.
fn checked(
    label: &str,
    value: f64,
    set: &str,
    enabled: bool,
    check: Option<(bool, Option<Invocation>)>,
) -> Content {
    Content::Amount {
        label: key(label),
        value,
        decimals: 1,
        unit: Text::Plain("%".to_string()),
        tip: None,
        run: run(set, json!({ "percent": value })),
        key: "percent".to_string(),
        enabled,
        length: None,
        range: None,
        check,
    }
}

/// A line of one of the numbers, in tenths of a percent.
fn amount(label: &str, tenths: u32, set: &str, enabled: bool) -> Content {
    checked(label, f64::from(tenths) / 10.0, set, enabled, None)
}

/// A mark of a graph within `least` and the part shown, shown only where it lies in the part.
fn mark(
    at: [f64; 2],
    up: bool,
    [least, limit]: [f64; 2],
    shown: bool,
    id: &str,
    most: f64,
) -> GraphMark {
    GraphMark {
        at,
        up,
        least,
        most: limit.min(most),
        shown: shown && at.iter().all(|at| *at <= most),
        run: run(id, json!({})),
        key: "percent".to_string(),
    }
}

/// The graph of `numbers` from 0 to `most` percent: the ink on
/// the print by the ink in the file, with the marks of the minimum dot, moved across, and of what
/// it prints at, moved up and down.
fn graph(numbers: Numbers, most: f64) -> Graph {
    let [dot, step, range] =
        [numbers.dot, numbers.step(), numbers.range].map(|tenths| f64::from(tenths) / 10.0);
    let mut line = vec![[0.0, 0.0]];
    if dot <= most {
        line.push([dot, 0.0]);
        line.push([dot, numbers.on_print(dot)]);
        // A point every half percent.
        let first = (dot * 2.0).floor() as u32 + 1;
        let halves = (first..=(most * 2.0) as u32).map(|half| f64::from(half) / 2.0);
        line.extend(halves.map(|at| [at, numbers.on_print(at)]));
    } else {
        line.push([most, 0.0]);
    }
    let largest = f64::from(DOT[2]) / 10.0;
    let below_range = f64::from(numbers.range.saturating_sub(1)) / 10.0;
    Graph {
        label: key("flexo-graph-name"),
        axes: ["flexo-file", "flexo-print"].map(key),
        most,
        line,
        dots: Vec::new(),
        lines: Vec::new(),
        marks: vec![
            mark([dot, 0.0], false, [0.0, largest], true, CHECK_DOT, most),
            mark(
                [dot, step],
                true,
                [dot, below_range],
                dot < range && numbers.gains(),
                PRINTS_AT,
                most,
            ),
        ],
    }
}

/// The graph of a curve in effect from 0 to `most` percent: the
/// print at 200 steps of the part, zero below the minimum dot; the mark of the minimum dot from
/// the curve's first printing point, and that of Prints at where the print begins, from the
/// curve's own value there to 99.9, while it is on and the curve leaves it room; the file's
/// points as dots, never with Compensated plates, for that print is not what was measured.
///
/// Of a file with a curve per ink a line with a name for each of its curves, from where
/// its ink prints; Prints at stands on the lowest that prints at the minimum dot; no dots, for no
/// point of the file is a print.
fn curve_graph(curved: &Curved<'_>, most: f64) -> Graph {
    let dot = f64::from(curved.dot) / 10.0;
    // Zero up to `from`, all along with none, then the curve and Prints at.
    let drawn = |from: Option<f64>, curve: &dyn Fn(f64) -> f64| {
        let from = from.unwrap_or(f64::INFINITY);
        let on_print = |at: f64| [at, curved.strengthened(curve(at))];
        let steps = (0..=200).map(|step| most * f64::from(step) / 200.0);
        let zero = steps.clone().take_while(|at| *at < from);
        let mut line: Vec<[f64; 2]> = zero.map(|at| [at, 0.0]).collect();
        if from <= most {
            line.extend([[from, 0.0], on_print(from)]);
        }
        line.extend(steps.skip_while(|at| *at <= from).map(on_print));
        line
    };
    let inks = &curved.curve.inks;
    let ink_at = |ink: &InkCurve, at: f64| at_tenth(&ink.prints, at, |print| print);
    let lines: Vec<GraphLine> = (inks.iter())
        .map(|ink| {
            let (name, color) = line_look(ink.of);
            GraphLine {
                name,
                color,
                at: drawn(curved.from(ink), &|at| ink_at(ink, at)),
            }
        })
        .collect();
    let line = match inks.is_empty() {
        true => drawn(Some(dot), &|at| curved.curve_at(at)),
        false => Vec::new(),
    };
    let own = match inks.is_empty() {
        true => curved.curve_at(dot),
        false => (inks.iter())
            .filter(|ink| curved.from(ink).is_some_and(|from| from <= dot))
            .map(|ink| ink_at(ink, dot))
            .fold(100.0, f64::min),
    };
    let first = f64::from(curved.curve.first[usize::from(curved.compensated)]) / 10.0;
    let top = 99.9;
    let prints = curved.prints.filter(|_| curved.dot > 0 && own < top);
    let dots = curved.curve.points.iter().copied();
    Graph {
        label: key("flexo-graph-name"),
        axes: ["flexo-file", "flexo-print"].map(key),
        most,
        line,
        dots: match curved.compensated || !inks.is_empty() {
            true => Vec::new(),
            false => dots.filter(|[at, _]| *at <= most).collect(),
        },
        lines,
        marks: vec![
            mark(
                [dot, 0.0],
                false,
                [first, f64::from(DOT[2]) / 10.0],
                true,
                CHECK_DOT,
                most,
            ),
            mark(
                [dot, curved.strengthened(own)],
                true,
                [own, top],
                prints.is_some(),
                PRINTS_AT,
                most,
            ),
        ],
    }
}

/// The name and the color of a file's curve on the graph, over its dark ground; the common one's is
/// the graph's own blue.
fn line_look(of: CurveOf) -> (Text, [u8; 3]) {
    let color = match of {
        CurveOf::Cyan => [0x35, 0xb8, 0xf0],
        CurveOf::Magenta => [0xf0, 0x56, 0xa5],
        CurveOf::Yellow => [0xf2, 0xdc, 0x3c],
        CurveOf::Black => [0xd8, 0xd8, 0xd8],
        CurveOf::Common | CurveOf::None => [0x6e, 0xa0, 0xf0],
    };
    (curve_name(of), color)
}

/// The name of a file's curve: an ink's as in a document, in every language.
fn curve_name(of: CurveOf) -> Text {
    let ink = |name: &str| Text::Plain(name.to_string());
    match of {
        CurveOf::Common => key("flexo-common"),
        CurveOf::None => key("flexo-none"),
        CurveOf::Cyan => ink("Cyan"),
        CurveOf::Magenta => ink("Magenta"),
        CurveOf::Yellow => ink("Yellow"),
        CurveOf::Black => ink("Black"),
    }
}

/// The row of a spot ink under the graph: its swatch and name, and which of the file's
/// curves it prints by. None for an ink with no choice.
fn ink_row(ink: &ListedInk) -> Option<Content> {
    let chosen = ink.curve?;
    let curves = [
        CurveOf::Common,
        CurveOf::None,
        CurveOf::Cyan,
        CurveOf::Magenta,
        CurveOf::Yellow,
        CurveOf::Black,
    ];
    let name = Text::Plain(ink.name.clone());
    let options = curves.map(|of| PickOption {
        name: curve_name(of),
        note: Text::Plain(String::new()),
        enabled: true,
        run: run(INK, json!({ "ink": ink.name, "curve": of })),
    });
    Some(Content::Line(
        Box::new(Content::Swatch {
            color: ink.chosen.or(ink.own),
            label: name.clone(),
            run: None,
        }),
        Box::new(Content::Pick {
            label: name,
            options: options.to_vec(),
            chosen: curves.iter().position(|of| *of == chosen).unwrap_or(0),
        }),
    ))
}

/// The curve's line: the file of a command's read on its way, else of the curve in
/// effect, else that none is loaded; one line in every state, its text cut with "…" and whole in
/// its tip, a file's in its path. While a curve is in effect or read, × at its right end runs
/// `flexo.way` with `numbers`: the read dropped, the curve out of effect and kept.
fn curve_line(press: &Press, by: Option<&PressCurve>) -> Content {
    let reading =
        (press.reading.clone()).map(|file| Text::message("flexo-reading", vec![("file", file)]));
    let shown = reading.is_some() || by.is_some();
    let (label, tip) = match (reading, by) {
        (Some(reading), _) => (reading.clone(), reading),
        (None, Some(curve)) => (
            Text::Plain(curve.name.clone()),
            Text::Plain(curve.path.clone()),
        ),
        (None, None) => (key("flexo-nofile"), key("flexo-nofile")),
    };
    let remove = shown.then(|| {
        Box::new(Content::Press {
            icon: Icon(CROSS.to_string()),
            label: key("flexo-remove"),
            run: run(WAY, json!({ "way": "numbers" })),
            on: false,
            enabled: true,
        })
    });
    Content::Tipped { label, tip, remove }
}

/// The yellow notes of a curve in effect: one that mostly weakens the ink, a curve of
/// the file left out, a newer file, then what the look after the file says, with Read
/// Again under a changed one.
fn curve_notes(press: &Press, curve: &PressCurve) -> Vec<Content> {
    let warnings = [
        (curve.weakens, "flexo-weakens"),
        (curve.past, "flexo-past"),
        (curve.newer, "flexo-newer"),
    ];
    let warnings = warnings.into_iter().filter(|(shown, _)| *shown);
    let mut notes: Vec<Content> = warnings
        .map(|(_, name)| Content::Warning(key(name)))
        .collect();
    match press.note {
        None => {}
        Some(CurveNote::Gone) => notes.push(Content::Warning(key("flexo-gone"))),
        Some(CurveNote::Changed) => notes.extend([
            Content::Warning(key("flexo-changed")),
            Content::Button {
                label: key("flexo-again"),
                run: run(CURVE, json!({ "path": curve.path })),
                enabled: true,
                tip: None,
            },
        ]),
    }
    notes
}

/// Simulate Flexo as a guest: it holds nothing but what it keeps in its settings.
pub struct Flexo;

impl Flexo {
    /// The settings kept, checked.
    fn kept(reach: &mut dyn Reach) -> Result<Kept, Failure> {
        Ok(kept::<Kept>(FLEXO, reach)?.checked())
    }

    /// The press as View holds it.
    fn press(reach: &mut dyn Reach) -> Result<Press, Failure> {
        match reach.ask(Query::Press)? {
            Answer::Press(press) => Ok(press),
            _ => Err(out_of_place(FLEXO, "press")),
        }
    }

    /// The numbers of the print: the press's minimum dot, Prints at and Gain up to kept.
    fn numbers(press: &Press, kept: Kept) -> Numbers {
        Numbers {
            dot: press.dot,
            prints: kept.prints,
            range: kept.range,
        }
    }

    /// The curve in effect, with its plates, the minimum dot and Prints at; none by the numbers.
    fn curved(press: &Press, kept: Kept) -> Option<Curved<'_>> {
        let curve = press.curve.as_deref().filter(|_| press.in_effect)?;
        Some(Curved {
            curve,
            compensated: press.compensated,
            dot: press.dot,
            prints: kept.curve_prints_on.then_some(kept.curve_prints),
        })
    }

    /// `flexo.prints`: Prints at of the way in effect; `on` passed over by the numbers. By the
    /// numbers: from the minimum dot to a tenth under Gain up to, else refused; refused too while
    /// nothing is left for it to act on. By a curve: 0.1 to 99.9 %, refused while the minimum dot
    /// is 0.
    fn set_prints(reach: &mut dyn Reach, settings: PrintsSettings) -> Result<(), Failure> {
        let (press, kept) = (Self::press(reach)?, Self::kept(reach)?);
        let asked = settings.percent.map(tenths);
        let kept = if press.curve.is_some() && press.in_effect {
            if asked.is_some_and(|tenths| !(1..=999).contains(&tenths)) {
                return Err(Failure::new("flexo.at"));
            }
            if asked.is_some() && press.dot == 0 {
                return Err(Failure::new("flexo.none"));
            }
            Kept {
                curve_prints: asked.unwrap_or(kept.curve_prints),
                curve_prints_on: settings.on.unwrap_or(kept.curve_prints_on),
                ..kept
            }
        } else {
            let Some(tenths) = asked else {
                return Ok(());
            };
            let numbers = Self::numbers(&press, kept);
            if !numbers.gains() {
                return Err(Failure::new("flexo.none"));
            }
            let (least, most) = (numbers.dot, numbers.range - 1);
            if !(least..=most).contains(&tenths) {
                return Err(Failure::new("flexo.prints")
                    .arg("least", percent(least))
                    .arg("most", percent(most)));
            }
            Kept {
                prints: tenths,
                ..kept
            }
        };
        save(FLEXO, reach, &kept)
    }

    /// `flexo.range`: Gain up to from a tenth over Prints at in effect to 100 %, else refused;
    /// refused too with no minimum dot.
    fn set_range(reach: &mut dyn Reach, settings: FlexoSettings) -> Result<(), Failure> {
        let (press, kept) = (Self::press(reach)?, Self::kept(reach)?);
        let numbers = Self::numbers(&press, kept);
        if numbers.dot == 0 {
            return Err(Failure::new("flexo.none"));
        }
        let ([_, most], least) = (RANGE, numbers.step() + 1);
        let tenths = tenths(settings.percent);
        if !(least..=most).contains(&tenths) {
            return Err(Failure::new("flexo.range").arg("least", percent(least)));
        }
        save(
            FLEXO,
            reach,
            &Kept {
                range: tenths,
                ..kept
            },
        )
    }

    /// `flexo.graph`: the graph unfolded, and the part it shows.
    fn set_graph(reach: &mut dyn Reach, settings: GraphSettings) -> Result<(), Failure> {
        let kept = Self::kept(reach)?;
        let kept = Kept {
            graph: settings.open.unwrap_or(kept.graph),
            whole: settings.whole.unwrap_or(kept.whole),
            ..kept
        };
        save(FLEXO, reach, &kept)
    }

    /// The print asked of View: the numbers, or the curve in effect. A curve that prints nothing
    /// under 100 % has its first point past the scale; its minimum dot is 100 %, which prints the
    /// same, as View takes no tone over it.
    fn print(reach: &mut dyn Reach) -> Result<Print, Failure> {
        let (press, kept) = (Self::press(reach)?, Self::kept(reach)?);
        let dot = press.dot.min(PERMILLE);
        Ok(match Self::curved(&press, kept) {
            Some(curved) => Print::Curve {
                compensated: curved.compensated,
                dot,
                prints: curved.prints,
            },
            None => Print::Numbers {
                dot,
                prints: kept.prints,
                range: kept.range,
            },
        })
    }

    /// One list in every state: the name; Load Curve…; the curve's line; Compensated
    /// plates; the minimum dot; Prints at; Gain up to; the graph; that the print holds for every
    /// ink, or by a curve per ink the rows of the spot inks; the notes. Only values,
    /// texts, what is enabled, the × and the notes differ, so a change rebuilds no line and a mark
    /// of the graph keeps the pointer while it is dragged. The way in effect is the press's:
    /// Curve only with a curve loaded.
    fn settings(reach: &mut dyn Reach, window: u64) -> Result<Vec<Content>, Failure> {
        let (press, kept) = (Self::press(reach)?, Self::kept(reach)?);
        let (open, whole) = (kept.graph, kept.whole);
        let parts = [("flexo-light", false), ("flexo-whole", true)];
        let part = Content::Choice {
            label: key("flexo-graph"),
            options: parts
                .map(|(name, whole)| (key(name), run(GRAPH, json!({ "whole": whole }))))
                .to_vec(),
            chosen: Some(usize::from(whole)),
        };
        let group = |shown: Graph| {
            let fold = run(GRAPH, json!({ "open": !open }));
            let content = match open {
                true => Content::Graph(shown),
                false => Content::List(Vec::new()),
            };
            Content::from(kinds::Group {
                folded: !open,
                control: open.then(|| part.clone()),
                ..kinds::Group::new(key("flexo-graph"), fold, content)
            })
        };
        let numbers = Self::numbers(&press, kept);
        let curved = Self::curved(&press, kept);
        let by = curved.as_ref().map(|curved| curved.curve);
        let plates = match &curved {
            Some(curved) => (curved.compensated, curved.curve.compensates),
            None => (false, false),
        };
        let compensated = Content::Toggle {
            label: key("flexo-compensated"),
            on: plates.0,
            run: run(PLATES, json!({ "compensated": !plates.0 })),
            enabled: plates.1,
        };
        let (prints, graph) = match &curved {
            Some(curved) => {
                let on = kept.curve_prints_on;
                let prints = checked(
                    "flexo-prints",
                    f64::from(kept.curve_prints) / 10.0,
                    PRINTS_AT,
                    on && curved.dot > 0,
                    Some((on, Some(run(PRINTS_AT, json!({ "on": !on }))))),
                );
                (prints, curve_graph(curved, most(whole)))
            }
            None => {
                let prints = checked(
                    "flexo-prints",
                    f64::from(numbers.step()) / 10.0,
                    PRINTS_AT,
                    numbers.gains(),
                    Some((true, None)),
                );
                (prints, graph(numbers, most(whole)))
            }
        };
        let range = curved.is_none() && numbers.dot > 0;
        let notes = by.map(|curve| curve_notes(&press, curve));
        let holds = match by.is_some_and(|curve| !curve.inks.is_empty()) {
            true => Content::List(
                Self::listed(reach, window)?
                    .iter()
                    .filter_map(ink_row)
                    .collect(),
            ),
            false => Content::Note(key("flexo-holds")),
        };
        Ok(vec![
            Content::Label(key("check-view-flexo")),
            Content::Button {
                label: key("flexo-load"),
                run: run(CURVE, json!({})),
                enabled: true,
                tip: None,
            },
            curve_line(&press, by),
            compensated,
            amount("flexo-dot", press.dot, CHECK_DOT, true),
            prints,
            amount("flexo-range", numbers.range, RANGE_UP_TO, range),
            group(graph),
            holds,
            Content::List(notes.unwrap_or_default()),
        ])
    }

    /// The inks listed for the window's document, none with no document.
    fn listed(reach: &mut dyn Reach, window: u64) -> Result<Vec<ListedInk>, Failure> {
        match reach.ask(Query::Inks { window })? {
            Answer::Inks(inks) => Ok(inks.map(|inks| inks.listed).unwrap_or_default()),
            _ => Err(out_of_place(FLEXO, "inks")),
        }
    }

    /// What the picture shown was made by: the numbers, or the curve, its file named.
    fn status(reach: &mut dyn Reach, window: u64) -> Result<Text, Failure> {
        let printed: Option<Printed> = match reach.ask(Query::Printed { window })? {
            Answer::Printed(printed) => printed,
            _ => return Err(out_of_place(FLEXO, "printed")),
        };
        let Some(printed) = printed else {
            return Ok(key("status-flexo-wait"));
        };
        let message = |name: &str, args: Vec<(&str, String)>| Text::message(name, args);
        Ok(match printed.print {
            Print::Numbers { dot: 0, .. } => key("status-flexo-none"),
            Print::Numbers { dot, prints, range } => {
                let step = Numbers { dot, prints, range }.step();
                message(
                    "status-flexo",
                    vec![("dot", percent(dot)), ("prints", percent(step))],
                )
            }
            Print::Curve {
                compensated,
                dot,
                prints,
            } => {
                let file = printed.file.unwrap_or_default();
                let mut parts = vec![message("status-flexo-curve", vec![("file", file)])];
                if printed.compensates && !compensated {
                    parts.push(key("status-flexo-plain"));
                }
                parts.push(match dot {
                    0 => key("status-flexo-nodot"),
                    dot => message("status-flexo-dot", vec![("dot", percent(dot))]),
                });
                if let Some(prints) = prints.filter(|_| dot > 0) {
                    parts.push(message(
                        "status-flexo-at",
                        vec![("prints", percent(prints))],
                    ));
                }
                Text::Join(parts)
            }
        })
    }

    /// A curve file, by its extension in capitals too, is loaded.
    fn takes(path: &str) -> Option<Invocation> {
        let extension = std::path::Path::new(path).extension()?.to_str()?;
        let curve = CURVE_EXTENSIONS
            .iter()
            .any(|known| known.eq_ignore_ascii_case(extension));
        curve.then(|| run(CURVE, json!({ "path": path })))
    }
}

impl Guest for Flexo {
    fn declare(&self) -> Declaration {
        Declaration {
            about: ifpdf_view_extension::About {
                id: FLEXO.to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                author: "ifPDF View".to_string(),
                name: "check-view-flexo".to_string(),
                about: "extension-view-flexo-about".to_string(),
            },
            commands: vec![
                command::<PrintsSettings, NoOutput>(PRINTS_AT),
                command::<FlexoSettings, NoOutput>(RANGE_UP_TO),
                command::<GraphSettings, NoOutput>(GRAPH),
            ],
            checks: vec![CheckDecl {
                id: FLEXO.to_string(),
                group: CheckGroup::Simulate,
                icon: Icon(ICON.to_string()),
                tool: None,
            }],
            treats: vec![Field::Print],
            ..Default::default()
        }
    }

    fn handle(&mut self, reach: &mut dyn Reach, request: Request) -> Result<Response, Failure> {
        match request {
            Request::Run {
                command,
                settings: value,
                ..
            } => {
                match command.as_str() {
                    PRINTS_AT => Self::set_prints(reach, settings(PRINTS_AT, value)?)?,
                    RANGE_UP_TO => Self::set_range(reach, settings(RANGE_UP_TO, value)?)?,
                    GRAPH => Self::set_graph(reach, settings(GRAPH, value)?)?,
                    _ => return Err(Failure::new("command.unknown").arg("id", command)),
                }
                Ok(done())
            }
            Request::Treatment {
                field: Field::Print,
                ..
            } => Ok(Response::Treatment(Some(Treatment::Print(Self::print(
                reach,
            )?)))),
            Request::Treatment { .. } => Ok(Response::Treatment(None)),
            Request::CheckSettings { window, .. } => {
                Ok(Response::Contents(Self::settings(reach, window)?))
            }
            Request::CheckStatus { window, .. } => Ok(Response::Text(Self::status(reach, window)?)),
            Request::CheckNote { .. } => Ok(Response::Note(Some(Text::Join(vec![
                key("flexo-note"),
                Text::Plain(" ".to_string()),
                key("flexo-wanted"),
            ])))),
            Request::CheckOverlay { .. } => Ok(Response::Marks(Vec::new())),
            Request::Takes { path, .. } => Ok(Response::Takes(Self::takes(&path))),
            // The requests of what it does not hold: nothing to do.
            _ => Ok(Response::Done),
        }
    }
}
