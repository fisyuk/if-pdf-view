//! Highlight Overprints: the places where two or more
//! of the shown printing inks lie over each other, so the traps of a sheet show, and where one was
//! forgotten, by View's pass `Overlap`. An ink counts from sample 1, however weak. "Any", the row of
//! any number, marks them all at first; the user adds a number of inks, each a row with a color and
//! an eye of its own. The window draws without edge smoothing while it
//! is on (`View::ceiling`). Until the picture shown carries the present marking, it says it is not
//! checked. Its settings are one for the application: the color and the eye of "Any", the rows and
//! Fading.

use std::fmt;

use ifpdf_view_extension::{
    About, Content, Declaration, Failure, Field, Guest, Icon, MarkColors, MarkLook, MarkPass,
    Marking, Reach, Reply, Request, Response, Text, Treatment,
};
use ifpdf_view_guests::look::{self, ColorName, FadingSettings, Look, READY, fading_line, swatch};
use schemars::JsonSchema;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::common::{
    check, checked, command, fading_of, inks, key, no_command, pick, printing, run, save, settings,
    settings_error, shows, stored, written,
};

/// The tool Highlight Overprints.
pub const OVERLAP: &str = "view.overlap";
/// `overlap.color`: the color of the marks of any number of inks, or of a row's.
const COLOR: &str = "overlap.color";
/// `overlap.add`: a number of inks is marked in a color of its own.
const ADD: &str = "overlap.add";
/// `overlap.number`: another number for a row.
const NUMBER: &str = "overlap.number";
/// `overlap.show`: a row's eye.
const SHOW: &str = "overlap.show";
/// `overlap.remove`: a row goes.
const REMOVE: &str = "overlap.remove";
/// `overlap.fading`: how much it fades the artwork around the marks.
const FADING: &str = "overlap.fading";

/// Its look at first: red; the marks are thin, so the artwork steps back
/// further than Total ink coverage's.
pub const DEFAULT: Look = Look {
    color: READY[0],
    fading: 75,
};

/// Highlight Overprints: two squares, their overlap hatched.
const ICON: &str = "M4 4H15V15H4ZM9 9H20V20H9ZM9 12L12 9M9 15L15 9M12 15L15 12";
/// The icons of a row that goes and of the line that adds one.
const CROSS: &str = "M7 7L17 17M17 7L7 17";
const PLUS: &str = "M6 12H18M12 6V18";

/// The least and the most inks a row asks.
const NUMBERS: [u16; 2] = [2, 999];
/// The least number of inks that lie over each other: what "Any" asks.
const ANY: u16 = 2;

/// How many inks a row of the list asks: exactly so many, or, written with "+",
/// so many and more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct InkNumber {
    least: u16,
    more: bool,
}

impl InkNumber {
    /// "3", "4+", " 04 "; `None` for other words and for a number that is not 2 to 999.
    fn read(text: &str) -> Option<InkNumber> {
        let text = text.trim();
        let (digits, more) = match text.strip_suffix('+') {
            Some(digits) => (digits, true),
            None => (text, false),
        };
        if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let least = digits.parse().ok()?;
        let [first, last] = NUMBERS;
        (first..=last)
            .contains(&least)
            .then_some(InkNumber { least, more })
    }
}

impl fmt::Display for InkNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let more = if self.more { "+" } else { "" };
        write!(f, "{}{more}", self.least)
    }
}

/// A row of the list: a number of inks, its marks' color and its eye; stored.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    inks: InkNumber,
    color: [u8; 3],
    on: bool,
}

/// The stored list, each entry read alone: one with no number, or with that of
/// one before it, is dropped and the rest stays; a color that is none is red, an eye not stored is
/// open.
fn read_rows(stored: &Value) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    for entry in stored.as_array().into_iter().flatten() {
        let text = |key: &str| entry.get(key).and_then(Value::as_str);
        let Some(inks) = text("inks").and_then(InkNumber::read) else {
            continue;
        };
        if rows.iter().all(|row| row.inks != inks) {
            rows.push(Row {
                inks,
                color: text("color").and_then(look::read).unwrap_or(READY[0]),
                on: entry.get("on").and_then(Value::as_bool).unwrap_or(true),
            });
        }
    }
    rows
}

/// The color of a place with `count` inks, 255 for 255 and more as in the mask:
/// of the rows with an open eye the one of exactly its number, else of those with "+" that it
/// reaches the one with the greatest number, else `any`, the color of "Any" while its eye is open,
/// from two inks on.
fn color_at(any: Option<[u8; 3]>, rows: &[Row], count: u8) -> Option<[u8; 3]> {
    let inks = u16::from(count);
    let open = || rows.iter().filter(|row| row.on);
    let exact = open().find(|row| !row.inks.more && row.inks.least == inks && count < u8::MAX);
    let more = || {
        open()
            .filter(|row| row.inks.more && row.inks.least <= inks)
            .max_by_key(|row| row.inks.least)
    };
    let row = exact.or_else(more).map(|row| row.color);
    row.or(any.filter(|_| inks >= ANY))
}

/// The number of a new row left out: the least that no row has; "4+" is not 4.
fn new_number(rows: &[Row]) -> Option<InkNumber> {
    let [first, last] = NUMBERS;
    (first..=last)
        .map(|least| InkNumber { least, more: false })
        .find(|inks| rows.iter().all(|row| row.inks != *inks))
}

/// The color of a new row left out: of the ready ones but the last row's, the
/// one the fewest rows have, "Any" and hidden rows counted; of equals the first in this order.
fn new_color(any: [u8; 3], rows: &[Row]) -> [u8; 3] {
    let [red, green, blue, magenta, orange, cyan, brown] = READY;
    let colors = || std::iter::once(any).chain(rows.iter().map(|row| row.color));
    let last = colors().last();
    [blue, green, magenta, orange, cyan, brown, red]
        .into_iter()
        .filter(|color| Some(*color) != last)
        .min_by_key(|color| colors().filter(|one| one == color).count())
        .unwrap_or(red)
}

/// Its settings, one for the application: the look of "Any" (its color, and Fading for every
/// mark), the eye of "Any" and the rows the user added, in their order.
#[derive(Clone, Debug, PartialEq, Eq)]
struct OverlapSettings {
    look: Look,
    any: bool,
    rows: Vec<Row>,
}

impl OverlapSettings {
    /// The settings kept, each value read alone; what is not there the default.
    fn read(stored: &Value) -> OverlapSettings {
        OverlapSettings {
            look: Look::read(stored, DEFAULT),
            any: stored.get("any").and_then(Value::as_bool).unwrap_or(true),
            rows: read_rows(stored.get("inks").unwrap_or(&Value::Null)),
        }
    }

    /// What differs from the defaults.
    fn write(&self) -> Map<String, Value> {
        let mut settings = Map::new();
        self.look.write(DEFAULT, &mut settings);
        if !self.any {
            settings.insert("any".to_string(), json!(false));
        }
        if !self.rows.is_empty() {
            let rows = self.rows.iter().map(|row| {
                json!({ "inks": row.inks.to_string(), "color": look::name(row.color), "on": row.on })
            });
            settings.insert("inks".to_string(), Value::Array(rows.collect()));
        }
        settings
    }

    /// The look of the marks: a color, or none, for each number of inks.
    fn marking(&self) -> MarkLook {
        let any = self.any.then_some(self.look.color);
        let colors = (0..=u8::MAX).map(|count| color_at(any, &self.rows, count));
        MarkLook {
            colors: MarkColors::ByCount(colors.collect()),
            fading: self.look.fading,
        }
    }

    /// The place of the row `inks` in the list: refused where the words are no number
    /// (`overlap.inks`) and where no row has it (`overlap.none`).
    fn row(&self, inks: &str) -> Result<usize, Failure> {
        let inks = number(inks)?;
        let mut rows = self.rows.iter();
        rows.position(|row| row.inks == inks)
            .ok_or_else(|| Failure::new("overlap.none").arg("inks", inks))
    }
}

/// Its settings from the keys it kept before it became an extension (`overlap_color`,
/// `overlap_fading`, `overlap_any`, `overlap_inks`); `None` where they hold only the defaults.
pub fn before(color: &str, fading: u32, any: bool, inks: &Value) -> Option<Value> {
    let stored = json!({ "color": color, "fading": fading, "any": any, "inks": inks });
    written(OverlapSettings::read(&stored).write())
}

/// A stored list read alone, as its settings read theirs, and written in the stored form: the rows
/// before it became an extension (`overlap_inks`).
pub fn rows(stored: &Value) -> Value {
    let settings = OverlapSettings {
        look: DEFAULT,
        any: true,
        rows: read_rows(stored),
    };
    settings
        .write()
        .remove("inks")
        .unwrap_or(Value::Array(Vec::new()))
}

/// A number of inks as a command's setting says it.
fn number(text: &str) -> Result<InkNumber, Failure> {
    InkNumber::read(text).ok_or_else(|| Failure::new("overlap.inks"))
}

/// The settings of `overlap.color`: a ready color by its name or any as `#rrggbb`, or `r`, `g`
/// and `b` as View's picker adds them; the row, "3" or "4+", left out the one of any number.
#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ColorSettings {
    #[serde(default)]
    color: Option<ColorName>,
    #[serde(default)]
    r: Option<u8>,
    #[serde(default)]
    g: Option<u8>,
    #[serde(default)]
    b: Option<u8>,
    #[serde(default)]
    inks: Option<String>,
}

/// The settings of `overlap.add`: the number, "3" or "4+", and the color; what is left out is found
/// ([`new_number`], [`new_color`]).
#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AddSettings {
    #[serde(default)]
    inks: Option<String>,
    #[serde(default)]
    color: Option<ColorName>,
}

/// The settings of `overlap.number`: the row, and the number it gets.
#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NumberSettings {
    inks: String,
    to: String,
}

/// The settings of `overlap.show`: the row, left out the one of any number; its eye open or closed,
/// left out switched.
#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ShowSettings {
    #[serde(default)]
    inks: Option<String>,
    #[serde(default)]
    on: Option<bool>,
}

/// The settings of `overlap.remove`: the row.
#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RemoveSettings {
    inks: String,
}

/// The color of a row, or of "Any" where the settings name no row.
fn set_color(now: &mut OverlapSettings, asked: ColorSettings) -> Result<(), Failure> {
    let ColorSettings {
        color,
        r,
        g,
        b,
        inks,
    } = asked;
    let color = (look::ColorSettings { color, r, g, b }.rgb())
        .map_err(|reason| settings_error(COLOR, reason))?;
    if let Some(inks) = inks {
        let at = now.row(&inks)?;
        now.rows[at].color = color;
        return Ok(());
    }
    now.look.color = color;
    Ok(())
}

/// A row last in the list, its eye open. Of a number that is there no second one: its eye opens, its
/// color is set if given, so a step repeated leaves the same.
fn add(now: &mut OverlapSettings, asked: AddSettings) -> Result<(), Failure> {
    let inks = match asked.inks {
        Some(inks) => number(&inks)?,
        None => new_number(&now.rows).ok_or_else(|| Failure::new("overlap.inks"))?,
    };
    let color = asked.color.map(|ColorName(rgb)| rgb);
    if let Some(row) = now.rows.iter_mut().find(|row| row.inks == inks) {
        row.on = true;
        row.color = color.unwrap_or(row.color);
        return Ok(());
    }
    let color = color.unwrap_or_else(|| new_color(now.look.color, &now.rows));
    now.rows.push(Row {
        inks,
        color,
        on: true,
    });
    Ok(())
}

/// Another number for a row, its color, eye and place as they are; that of another row is refused
/// (`overlap.twice`).
fn set_number(now: &mut OverlapSettings, asked: NumberSettings) -> Result<(), Failure> {
    let at = now.row(&asked.inks)?;
    let to = number(&asked.to)?;
    let mut rows = now.rows.iter().enumerate();
    if rows.any(|(other, row)| other != at && row.inks == to) {
        return Err(Failure::new("overlap.twice").arg("inks", to));
    }
    now.rows[at].inks = to;
    Ok(())
}

fn show(now: &mut OverlapSettings, asked: ShowSettings) -> Result<(), Failure> {
    if let Some(inks) = asked.inks {
        let at = now.row(&inks)?;
        let row = &mut now.rows[at];
        row.on = asked.on.unwrap_or(!row.on);
        return Ok(());
    }
    now.any = asked.on.unwrap_or(!now.any);
    Ok(())
}

fn remove(now: &mut OverlapSettings, asked: RemoveSettings) -> Result<(), Failure> {
    let at = now.row(&asked.inks)?;
    now.rows.remove(at);
    Ok(())
}

/// A row of the list, its eye, its square and what follows; `inks` names it to the commands.
fn row<const N: usize>((on, color): (bool, [u8; 3]), inks: &Value, rest: [Content; N]) -> Content {
    let mut shown = inks.clone();
    if let Some(shown) = shown.as_object_mut() {
        shown.insert("on".to_string(), json!(!on));
    }
    let eye = Content::Eye {
        label: key(if on { "overlap-hide" } else { "overlap-show" }),
        on,
        run: run(SHOW, shown),
        enabled: true,
    };
    let square = swatch(key("look-color"), color, run(COLOR, inks.clone()));
    line([eye, square].into_iter().chain(rest).collect(), None)
}

fn line(items: Vec<Content>, run: Option<ifpdf_view_extension::Invocation>) -> Content {
    Content::Row {
        items,
        selected: false,
        dimmed: false,
        tooltip: None,
        run,
        context: None,
        tree: None,
        hover: None,
    }
}

/// "Any": its name in the place of a number, nothing that removes it.
fn any_row(look: (bool, [u8; 3])) -> Content {
    let name = Content::Label(key("overlap-any"));
    row(look, &json!({}), [name])
}

/// The row of a number the user added: its field, the cross at the right edge.
fn number_row(of: &Row) -> Content {
    let name = of.inks.to_string();
    let inks = json!({ "inks": name });
    let count = Content::Count {
        label: key("overlap-number"),
        value: name.clone(),
        unit: Text::message("overlap-unit", vec![("number", name)]),
        run: run(NUMBER, inks.clone()),
        key: "to".to_string(),
    };
    let cross = Content::Press {
        icon: Icon(CROSS.to_string()),
        label: key("overlap-remove"),
        run: run(REMOVE, inks.clone()),
        on: false,
        enabled: true,
    };
    row((of.on, of.color), &inks, [count, cross])
}

/// The guest: it holds nothing, its settings are View's.
struct Overlaps;

/// Made by its row of the built-in extensions, for registration.
pub fn guest() -> Box<dyn Guest> {
    Box::new(Overlaps)
}

/// A command's settings and what it does with them.
fn act<S: DeserializeOwned>(
    now: &mut OverlapSettings,
    id: &str,
    asked: Value,
    act: fn(&mut OverlapSettings, S) -> Result<(), Failure>,
) -> Result<(), Failure> {
    act(now, settings(id, asked)?)
}

impl Overlaps {
    fn settings(reach: &mut dyn Reach) -> Result<OverlapSettings, Failure> {
        Ok(OverlapSettings::read(&stored(reach, OVERLAP)?))
    }

    /// A command of the list, one for the application, so it needs no window.
    fn command(reach: &mut dyn Reach, id: &str, asked: Value) -> Result<Response, Failure> {
        let mut now = Overlaps::settings(reach)?;
        match id {
            COLOR => act(&mut now, id, asked, set_color)?,
            ADD => act(&mut now, id, asked, add)?,
            NUMBER => act(&mut now, id, asked, set_number)?,
            SHOW => act(&mut now, id, asked, show)?,
            REMOVE => act(&mut now, id, asked, remove)?,
            FADING => now.look.fading = fading_of(id, asked)?,
            _ => return Err(no_command(OVERLAP, id)),
        }
        save(reach, OVERLAP, now.write())?;
        Ok(Response::Output(json!({})))
    }

    /// The name; the list, one item so that the section stays as with any other tool: "Any", the
    /// rows in the order they were added, the line that adds one; then Fading.
    fn section(now: &OverlapSettings) -> Vec<Content> {
        let mut list = vec![any_row((now.any, now.look.color))];
        list.extend(now.rows.iter().map(number_row));
        let add = run(ADD, json!({}));
        let plus = Content::Press {
            icon: Icon(PLUS.to_string()),
            label: key("overlap-add"),
            run: add.clone(),
            on: false,
            enabled: true,
        };
        list.push(line(
            vec![plus, Content::Label(key("overlap-add"))],
            Some(add),
        ));
        vec![
            Content::Label(key("check-view-overlap")),
            Content::List(list),
            fading_line(now.look.fading, FADING),
        ]
    }

    /// With a document, what was checked and what the check cannot see, or that the view is not
    /// checked yet.
    fn note(reach: &mut dyn Reach, window: u64) -> Result<Option<Text>, Failure> {
        let Some(shows) = shows(reach, OVERLAP, window)? else {
            return Ok(None);
        };
        if !checked(reach, OVERLAP, window)? {
            return Ok(Some(key("break-wait")));
        }
        let ppi = vec![("ppi", shows.ppi.to_string())];
        let mut note = vec![Text::message("overlap-note", ppi)];
        // With "Any" alone no number is told from another.
        if !Overlaps::settings(reach)?.rows.is_empty() {
            note.extend([Text::Plain(" ".to_string()), key("overlap-note-number")]);
        }
        Ok(Some(Text::Join(note)))
    }

    /// Not checked yet, first: until a file just opened lists its inks, "fewer inks shown" would be
    /// said of one with all its inks shown. Then why nothing can be marked: every row is hidden, or
    /// fewer printing inks are shown than any open row asks; checked, they are those the marking
    /// shown was made of.
    fn status(reach: &mut dyn Reach, window: u64) -> Result<Text, Failure> {
        if !checked(reach, OVERLAP, window)? {
            return Ok(key("status-overlap-wait"));
        }
        let now = Overlaps::settings(reach)?;
        let rows = now.rows.iter().filter(|row| row.on);
        let any = now.any.then_some(ANY);
        let Some(least) = rows.map(|row| row.inks.least).chain(any).min() else {
            return Ok(key("status-overlap-closed"));
        };
        let shown = inks(reach, OVERLAP, window)?.map(|inks| printing(&inks));
        Ok(match shown {
            Some(shown) if shown < usize::from(least) => {
                Text::message("status-overlap-few", vec![("number", least.to_string())])
            }
            _ => key("status-overlap"),
        })
    }

    /// The title and the color of the picker of a row's color, or of "Any"'s where `settings` name
    /// no row; ignored where the row is not there.
    fn pick(reach: &mut dyn Reach, settings: Value) -> Result<Response, Failure> {
        let now = Overlaps::settings(reach)?;
        let Some(inks) = settings.get("inks") else {
            return Ok(pick(
                key("overlap-picker-any"),
                now.look.color,
                COLOR,
                settings,
            ));
        };
        let inks = inks.as_str().and_then(InkNumber::read);
        let row = inks.and_then(|inks| now.rows.iter().find(|row| row.inks == inks));
        let Some(row) = row else {
            return Ok(Response::Reply(Reply::Ignored));
        };
        let number = vec![("number", row.inks.to_string())];
        let title = Text::message("overlap-picker", number);
        Ok(pick(title, row.color, COLOR, settings))
    }
}

impl Guest for Overlaps {
    fn declare(&self) -> Declaration {
        Declaration {
            about: About {
                id: OVERLAP.to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                author: "ifPDF View".to_string(),
                name: "check-view-overlap".to_string(),
                about: "extension-view-overlap-about".to_string(),
            },
            commands: vec![
                command::<ColorSettings>(COLOR),
                command::<AddSettings>(ADD),
                command::<NumberSettings>(NUMBER),
                command::<ShowSettings>(SHOW),
                command::<RemoveSettings>(REMOVE),
                command::<FadingSettings>(FADING),
            ],
            checks: vec![check(OVERLAP, ICON)],
            treats: vec![Field::Marking],
            ..Default::default()
        }
    }

    fn handle(&mut self, reach: &mut dyn Reach, request: Request) -> Result<Response, Failure> {
        match request {
            Request::Run {
                command, settings, ..
            } => Overlaps::command(reach, &command, settings),
            Request::CheckSettings { .. } => Ok(Response::Contents(Overlaps::section(
                &Overlaps::settings(reach)?,
            ))),
            Request::CheckNote { window, .. } => Ok(Response::Note(Overlaps::note(reach, window)?)),
            Request::CheckStatus { window, .. } => {
                Ok(Response::Text(Overlaps::status(reach, window)?))
            }
            Request::Treatment {
                field: Field::Marking,
                ..
            } => {
                let now = Overlaps::settings(reach)?;
                Ok(Response::Treatment(Some(Treatment::Marking(Marking {
                    pass: MarkPass::Overlap,
                    look: now.marking(),
                }))))
            }
            Request::Treatment { .. } => Ok(Response::Treatment(None)),
            Request::Pick { command, settings } if command == COLOR => {
                Overlaps::pick(reach, settings)
            }
            Request::Pick { .. } => Ok(Response::Reply(Reply::Ignored)),
            Request::CheckOverlay { .. } => Ok(Response::Marks(Vec::new())),
            Request::Takes { .. } => Ok(Response::Takes(None)),
            // The requests of what it does not hold: nothing to do.
            _ => Ok(Response::Done),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{InkNumber, Row, color_at, new_color, new_number};
    use ifpdf_view_guests::look::{self, READY};

    fn row(inks: &str, color: [u8; 3]) -> Row {
        Row {
            inks: InkNumber::read(inks).expect(inks),
            color,
            on: true,
        }
    }

    /// which row a place takes, by the numbers alone, the order of the list and
    /// the hidden rows; then the number and the color of a new row.
    #[test]
    fn the_rows_of_a_place() {
        const COUNTS: [u8; 10] = [1, 2, 3, 4, 5, 6, 7, 253, 254, 255];
        let any = [1, 1, 1];
        let numbers = ["3", "4", "4+", "6+", "254", "255", "300"];
        let color = |at: usize| [2, 2, at as u8];
        let list: Vec<Row> = (numbers.iter().enumerate())
            .map(|(at, inks)| row(inks, color(at)))
            .collect();
        // The row of each count by its name, "" where nothing is marked.
        let taken = |any_open: bool, rows: &[Row]| {
            COUNTS.map(
                |count| match color_at(any_open.then_some(any), rows, count) {
                    Some(one) if one == any => "Any",
                    Some(one) => numbers[usize::from(one[2])],
                    None => "",
                },
            )
        };
        let turned: Vec<Row> = list.iter().rev().cloned().collect();
        for mut rows in [list, turned] {
            let mut hide = |inks: &str| {
                let row = rows.iter_mut().find(|row| row.inks.to_string() == inks);
                row.expect(inks).on = false;
                rows.clone()
            };
            let without_4 = hide("4");
            let without_6 = hide("6+");
            rows.iter_mut().for_each(|row| row.on = true);
            for (name, any_open, rows, want) in [
                (
                    "all",
                    true,
                    &rows,
                    ["", "Any", "3", "4", "4+", "6+", "6+", "6+", "254", "6+"],
                ),
                (
                    "4 hidden",
                    true,
                    &without_4,
                    ["", "Any", "3", "4+", "4+", "6+", "6+", "6+", "254", "6+"],
                ),
                (
                    "6+ too",
                    true,
                    &without_6,
                    ["", "Any", "3", "4+", "4+", "4+", "4+", "4+", "254", "4+"],
                ),
                (
                    "Any too",
                    false,
                    &without_6,
                    ["", "", "3", "4+", "4+", "4+", "4+", "4+", "254", "4+"],
                ),
            ] {
                assert_eq!(taken(any_open, rows), want, "{name}");
            }
        }
        let most = [row("255+", color(0))];
        let reached = [253, 254, 255].map(|count| color_at(None, &most, count).is_some());
        assert_eq!(reached, [false, false, true], "255+ alone");

        let red = READY[0];
        let there = ["2", "4+", "3"].map(|inks| row(inks, red));
        let next = new_number(&there).map(|inks| inks.to_string());
        assert_eq!(next.as_deref(), Some("4"));
        for (any, want) in [
            (
                "red",
                "blue green magenta orange cyan brown blue green magenta",
            ),
            (
                "blue",
                "green magenta orange cyan brown red blue green magenta",
            ),
        ] {
            let mut rows = Vec::new();
            for inks in 2..11 {
                let color = new_color(look::read(any).expect(any), &rows);
                rows.push(row(&inks.to_string(), color));
            }
            let colors: Vec<String> = rows.iter().map(|row| look::name(row.color)).collect();
            assert_eq!(colors.join(" "), want, "beside {any}");
        }
    }
}
