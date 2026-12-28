//! The Inkspector's pop-up: the rows of the held
//! points or the held area, from View's meter, its inks and what the window shows.

use ifpdf_view_extension::{
    Answer, Content, Failure, InkKind, ListedInk, Meter, MeterPrint, Native, PagePoint, Popup,
    Query, Reach, ReadAt, Reading, Simulation, Text, Unit, Values, apply,
};
use ifpdf_view_guests::units::{covered, in_unit, length};

use crate::ask::{By, OriginalsAsk, Outcome};
use crate::{METER_POINTS, NEAR, on_surface, out_of_place, shown, shown_area, shows};

/// What the pop-up of an area keeps clear around its rectangle, logical pixels.
const AREA_NEAR: f64 = 6.0;
/// The most inks of a page whose zeros a point's pop-up lists too.
const POPUP_INKS: usize = 12;
/// The pop-up's width for points without their columns, a column's, and its width for an area:
/// a name of the length of "PANTONE 485 C" is whole, beside a whole sheet's covered area
/// too.
const POPUP_NAMES: f64 = 184.0;
const POPUP_COLUMN: f64 = 52.0;
/// A column's width beside the column Original, for the longer heads; View's cells take the same.
pub const POPUP_ORIGINAL: f64 = 72.0;
const POPUP_AREA: f64 = 352.0;
/// The most points the pop-up lists with two columns each, in the file and on the print.
const POPUP_PRINTED: usize = 4;

/// The most characters of a profile's name in a line, as in Messages.
const PROFILE_NAME: usize = 80;

/// An area of a page, in its default user space: left, bottom, right, top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub page: usize,
    pub left: f64,
    pub bottom: f64,
    pub right: f64,
    pub top: f64,
}

/// The tenths of a percent of a mean `sum / (255 · pixels)`, rounded half up in integers:
/// ⌊(2000 · Σ + 255 · n) / (510 · n)⌋; 0 over no pixel. View's quality
/// control reads it so.
pub fn tenths(sum: u64, pixels: u64) -> u64 {
    if pixels == 0 {
        return 0;
    }
    let (sum, pixels) = (u128::from(sum), u128::from(pixels));
    u64::try_from((2000 * sum + 255 * pixels) / (510 * pixels)).unwrap_or(u64::MAX)
}

/// [`tenths`] as text with one decimal and a point: "36.9".
pub fn percent(sum: u64, pixels: u64) -> String {
    let tenths = tenths(sum, pixels);
    format!("{}.{}", tenths / 10, tenths % 10)
}

fn key(id: &str) -> Text {
    Text::Key(id.to_string())
}

fn plain(text: impl Into<String>) -> Text {
    Text::Plain(text.into())
}

/// The message `id` of the number `value`, which the language gives its sign.
fn number(id: &str, value: String) -> Text {
    Text::message(id, vec![("value", value)])
}

/// [`percent`] alone, as a column of percents has it: "36.9", "36,9" in Russian.
fn percent_number(sum: u64, pixels: u64) -> Text {
    number("number-plain", percent(sum, pixels))
}

/// [`percent`] with its sign: "36.9 %", "36,9 %" in Russian.
fn percent_text(sum: u64, pixels: u64) -> Text {
    number("number-percent", percent(sum, pixels))
}

/// The kind of the listed ink `name` as it applies; Normal for one not listed.
fn kind(inks: &[ListedInk], name: &str) -> InkKind {
    (inks.iter().find(|ink| ink.name == name)).map_or(InkKind::Normal, |ink| ink.kind)
}

/// The window's pop-up: an area's, else the points'; none with nothing shown.
pub(crate) fn popup(reach: &mut dyn Reach, window: u64) -> Result<Option<Popup>, Failure> {
    let Some(meter) = crate::meter(reach, window)? else {
        return Ok(None);
    };
    let Some(shows) = shows(reach, window)? else {
        return Ok(None);
    };
    if let Some(area) = shown_area(&meter) {
        let Some(device) = shows.device else {
            return Ok(None);
        };
        let [l, t, r, b] = shown_rect(device, area);
        let [l, t, r, b] = bounds(&[shows.surface([l, t]), shows.surface([r, b])]);
        let target = [l - AREA_NEAR, t - AREA_NEAR, r + AREA_NEAR, b + AREA_NEAR];
        let unit = match reach.ask(Query::Unit)? {
            Answer::Unit(unit) => unit,
            _ => return Err(out_of_place("unit")),
        };
        let inks = listed(reach, window)?;
        let reading = meter.readings.first();
        let mut rows = area_block(&inks, unit, Some(device), area, reading);
        rows.extend(file_only(&meter));
        rows.extend(layers_line(&meter));
        rows.extend(reading.and_then(|reading| capped(reading, meter.ppi)));
        rows.extend(given_profile(reach, window)?);
        return Ok(Some(Popup {
            rows: Content::List(rows),
            width: POPUP_AREA,
            target,
            clear: vec![target],
        }));
    }
    let points = shown(&meter);
    let clear: Vec<[f64; 4]> = points
        .iter()
        .filter_map(|(point, _)| on_surface(&shows, *point))
        .map(|[x, y]| [x - NEAR, y - NEAR, x + NEAR, y + NEAR])
        .collect();
    let Some(target) = clear.last().copied() else {
        return Ok(None);
    };
    let print = (meter.print.as_ref()).map(|print| OnPrint(print.clone()));
    // Two columns a point: more than the last points would not fit the window.
    let most = print.as_ref().map_or(METER_POINTS, |_| POPUP_PRINTED);
    let passed = points.len().saturating_sub(most);
    let mut readings = Vec::new();
    for (point, reading) in points.into_iter().skip(passed) {
        readings.push(value(reach, window, point, reading)?);
    }
    let inks = listed(reach, window)?;
    let outcomes: Vec<Outcome> = originals(reach, window)?.into_iter().skip(passed).collect();
    let original = original(&readings, &outcomes).is_some();
    let columns = readings.len() * if print.is_some() { 2 } else { 1 } + usize::from(original);
    let column = if original {
        POPUP_ORIGINAL
    } else {
        POPUP_COLUMN
    };
    let mut rows: Vec<Content> = moved_line(&meter).into_iter().collect();
    rows.extend(layers_line(&meter));
    rows.extend(points_block(
        &inks,
        passed,
        &readings,
        print.as_ref(),
        &outcomes,
    ));
    if let Some(line) = given_profile(reach, window)? {
        // Under the lines on converted points, which have a rule of their own.
        if outcomes.iter().all(|outcome| *outcome == Outcome::Same) {
            rows.push(Content::Rule);
        }
        rows.push(line);
    }
    Ok(Some(Popup {
        width: POPUP_NAMES + column * columns as f64,
        rows: Content::List(rows),
        target,
        clear,
    }))
}

/// Every ink listed for the window's document, none with no document.
fn listed(reach: &mut dyn Reach, window: u64) -> Result<Vec<ListedInk>, Failure> {
    match reach.ask(Query::Inks { window })? {
        Answer::Inks(inks) => Ok(inks.map(|inks| inks.listed).unwrap_or_default()),
        _ => Err(out_of_place("inks")),
    }
}

/// The outcomes of the window's held points; none while one is carried.
fn originals(reach: &mut dyn Reach, window: u64) -> Result<Vec<Outcome>, Failure> {
    match reach.ask(Query::Native(Native::new(OriginalsAsk(window))))? {
        Answer::Native(answer) => {
            (answer.of::<Vec<Outcome>>().cloned()).ok_or_else(|| out_of_place("originals"))
        }
        _ => Err(out_of_place("originals")),
    }
}

/// The values of the column Original: of one point alone, converted.
fn original<'a>(readings: &[Option<Values>], outcomes: &'a [Outcome]) -> Option<&'a Values> {
    match (readings, outcomes) {
        ([Some(_)], [Outcome::Converted { original, .. }]) => Some(original),
        _ => None,
    }
}

/// The last line, while an extension's profile is in force in place of the file's: which one the
/// values are for.
fn given_profile(reach: &mut dyn Reach, window: u64) -> Result<Option<Content>, Failure> {
    let told = match reach.ask(Query::SimulationProfile { window })? {
        Answer::SimulationProfile(told) => told,
        _ => return Err(out_of_place("simulation_profile")),
    };
    let Some(Simulation::Given { name, .. }) = told.map(|told| told.simulation) else {
        return Ok(None);
    };
    let name: String = name.chars().take(PROFILE_NAME).collect();
    let line = vec![key("info-simulation"), plain(": "), plain(name)];
    Ok(Some(Content::Note(Text::Join(line))))
}

/// The lines under the table on the points an embedded profile converts, alike ones together; of
/// several points each line begins with their numbers.
fn converted_lines(passed: usize, points: usize, outcomes: &[Outcome]) -> Vec<Content> {
    let named = |id: &str, name: &Option<String>| {
        let name = match name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
        {
            Some(name) => plain(name.chars().take(PROFILE_NAME).collect::<String>()),
            None => key("info-profile-nodesc"),
        };
        Text::Join(vec![key(id), plain(" "), name])
    };
    let mut lines: Vec<(Text, Vec<String>)> = Vec::new();
    for (index, outcome) in outcomes.iter().enumerate() {
        let line = match outcome {
            Outcome::Same => continue,
            Outcome::Mixed if points > 1 => key("meter-converted-mixed-short"),
            Outcome::Mixed => key("meter-converted-mixed"),
            Outcome::Converted { by, .. } => match by {
                By::Object(name) => named("meter-converted", name),
                By::Unnamed => key("meter-converted-unnamed"),
                By::File(name) => named("meter-converted-file", name),
            },
        };
        let number = (passed + index + 1).to_string();
        match lines.iter_mut().find(|(of, _)| *of == line) {
            Some((_, numbers)) => numbers.push(number),
            None => lines.push((line, vec![number])),
        }
    }
    if lines.is_empty() {
        return Vec::new();
    }
    let note = |(line, numbers): (Text, Vec<String>)| {
        Content::Note(if points > 1 {
            Text::Join(vec![plain(format!("{}: ", numbers.join(", "))), line])
        } else {
            line
        })
    };
    std::iter::once(Content::Rule)
        .chain(lines.into_iter().map(note))
        .collect()
}

/// What is shown for a point: its reading at the measurement resolution, else the value of
/// the tiles on the screen; none where those are not there yet.
fn value(
    reach: &mut dyn Reach,
    window: u64,
    point: PagePoint,
    reading: Option<&Values>,
) -> Result<Option<Values>, Failure> {
    if let Some(reading) = reading {
        return Ok(Some(reading.clone()));
    }
    let at = ReadAt::Point(point);
    match reach.ask(Query::Reading { window, at })? {
        Answer::Reading(Reading::Ready(values)) => Ok(Some(values)),
        Answer::Reading(Reading::None | Reading::Wait) => Ok(None),
        _ => Err(out_of_place("reading")),
    }
}

/// The shown rectangle (points from the shown box's top left, y down: left, top, right, bottom)
/// of an area, by the page's device matrix.
fn shown_rect(device: [f64; 6], r: Rect) -> [f64; 4] {
    bounds(&[
        apply(device, [r.left, r.bottom]),
        apply(device, [r.right, r.bottom]),
        apply(device, [r.right, r.top]),
        apply(device, [r.left, r.top]),
    ])
}

/// The least rectangle (left, top, right, bottom) around `points`.
fn bounds(points: &[[f64; 2]]) -> [f64; 4] {
    let start = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    points.iter().fold(start, |[l, t, r, b], [x, y]| {
        [l.min(*x), t.min(*y), r.max(*x), b.max(*y)]
    })
}

/// The print of a point's values while Simulate Flexo is the window's check:
/// by the ink's table of the picture shown, the
/// printed sample of each sample of the file; none while it holds no print. An ink not shown has its
/// value too, as it has the file's.
pub struct OnPrint(pub MeterPrint);

impl OnPrint {
    /// The sample of the ink `name` on the print, by its own table, else by the one of all, `common`;
    /// a Technical ink is not printed, so it stays.
    fn sample(&self, common: &[u8], inks: &[ListedInk], name: &str, sum: u64) -> u64 {
        let own = self.0.inks.iter().find(|own| own.ink == name);
        let table = own.map_or(common, |own| &own.table);
        match usize::try_from(sum).ok().and_then(|v| table.get(v)) {
            Some(printed) if kind(inks, name) != InkKind::Technical => u64::from(*printed),
            _ => sum,
        }
    }

    /// The percent of `name` on the print, "…" while there is none.
    fn ink(&self, inks: &[ListedInk], name: &str, sum: u64) -> Text {
        let of = |common| percent_number(self.sample(common, inks, name, sum), 1);
        self.0.table.as_deref().map_or_else(|| plain("…"), of)
    }

    /// The total coverage of a point on the print: the counted inks' printed samples.
    fn total(&self, inks: &[ListedInk], reading: &Values) -> Text {
        let of = |common| {
            let counted =
                (reading.sums.iter()).filter(|(name, _)| kind(inks, name) != InkKind::Technical);
            let samples = counted.map(|(name, sum)| self.sample(common, inks, name, *sum));
            percent_number(samples.sum(), 1)
        };
        self.0.table.as_deref().map_or_else(|| plain("…"), of)
    }
}

/// The line that an area's values are the file's alone, while Simulate Flexo is the window's
/// check, for the print of a mean is not the mean of the print, or the picture shown has its inks
/// shifted or lent by a neighbor (Overhang) or cut by the staggered cut: an area is read at its
/// home, as the file has it.
fn file_only(meter: &Meter) -> Option<Content> {
    let says = meter.shifted || meter.lent || meter.print.is_some();
    says.then(|| Content::Note(key("meter-file-only")))
}

/// The line that an area was read below the measurement resolution `setting`:
/// too large for the memory cap at it, it is read at the largest
/// ppi that fits. A reading at the setting names no resolution; a setting's change reads every
/// area again, so a reading below it is always a capped one.
fn capped(reading: &Values, setting: u32) -> Option<Content> {
    (reading.ppi < setting).then(|| {
        let args = vec![
            ("ppi", reading.ppi.to_string()),
            ("set", setting.to_string()),
        ];
        Content::Note(Text::message("meter-capped-ppi", args))
    })
}

/// The line that a point's inks are read where the picture shown has them.
fn moved_line(meter: &Meter) -> Option<Content> {
    meter.shifted.then(|| Content::Note(key("meter-moved")))
}

/// The line that the picture read is not the print's: its layers were switched.
///
fn layers_line(meter: &Meter) -> Option<Content> {
    (meter.switched).then(|| Content::Note(key("meter-layers")))
}

/// The first line of an area's pop-up: its size, in `unit`, as shown by `device` (the page's own
/// sides while it is not read).
fn head(unit: Unit, device: Option<[f64; 6]>, r: Rect) -> Text {
    let length = |v: f64| length(v, unit);
    let [l, t, rr, b] = device.map_or([r.left, r.top, r.right, r.bottom], |device| {
        shown_rect(device, r)
    });
    in_unit(
        "meter-area",
        unit,
        vec![("w", length(rr - l)), ("h", length(b - t))],
    )
}

fn in_parentheses(text: Text, counted: bool) -> Text {
    if counted {
        text
    } else {
        Text::Join(vec![plain("("), text, plain(")")])
    }
}

/// A row of the pop-up.
fn popup_row(items: Vec<Content>) -> Content {
    Content::Row {
        items,
        selected: false,
        dimmed: false,
        tooltip: None,
        run: None,
        context: None,
        tree: None,
        hover: None,
    }
}

/// An ink's swatch and name in the pop-up: the color the person chose, else its own.
fn ink_label(inks: &[ListedInk], name: &str) -> Content {
    let ink = inks.iter().find(|ink| ink.name == name);
    Content::Swatch {
        color: ink.and_then(|ink| ink.chosen.or(ink.own)),
        label: plain(name),
        run: None,
    }
}

/// The inks besides `names` that read above 0.0 in one of `readings`, the listed ones first: a
/// total counts every plate, so what it adds up has a row whatever the list says.
fn others<'a>(inks: &'a [ListedInk], names: &[&str], readings: &[&'a Values]) -> Vec<&'a str> {
    let listed = inks.iter().map(|ink| ink.name.as_str());
    let read = (readings.iter()).flat_map(|reading| reading.sums.keys().map(String::as_str));
    let mut others: Vec<&str> = Vec::new();
    for name in listed.chain(read) {
        if !names.contains(&name) && !others.contains(&name) && above(name, readings) {
            others.push(name);
        }
    }
    others
}

/// Whether the ink `name` reads above 0.0 in one of `readings`.
fn above(name: &str, readings: &[&Values]) -> bool {
    readings.iter().any(|reading| {
        let sum = reading.sums.get(name);
        sum.is_some_and(|sum| tenths(*sum, reading.pixels) > 0)
    })
}

/// The inks' rows as a list of their own, the one that gives way where the box is too high (`Popup`);
/// none where no ink is listed.
fn ink_list(rows: Vec<Content>) -> Option<Content> {
    (!rows.is_empty()).then(|| Content::List(rows))
}

/// The pop-up's rows for points, a column for each of `readings`, "…" where one is not
/// there: the points' numbers after the `passed` ones, the listed inks the page uses, zeros too,
/// any other ink above 0.0 at a point, the total. With `print` a point has two columns, in the file and on the print, and
/// one alone no number.
/// Of more than [`POPUP_INKS`] such inks only those above 0.0 at a point at least. By `outcomes`,
/// those of the points in the same order, one point that an embedded profile converts has one more
/// column, before its others: Original; and under the table lines tell which points are converted.
pub fn points_block(
    inks: &[ListedInk],
    passed: usize,
    readings: &[Option<Values>],
    print: Option<&OnPrint>,
    outcomes: &[Outcome],
) -> Vec<Content> {
    let original = original(readings, outcomes);
    let on_page = inks.iter().filter(|ink| ink.on_page);
    let mut names: Vec<&str> = on_page.map(|ink| ink.name.as_str()).collect();
    let there: Vec<&Values> = readings.iter().flatten().chain(original).collect();
    let others = others(inks, &names, &there);
    if names.len() > POPUP_INKS {
        names.retain(|name| above(name, &there));
    }
    names.extend(others);
    // A cell for each reading by `file`, with `print` one more by `printed`.
    let cells = |file: &dyn Fn(&Values) -> Text, printed: &dyn Fn(&OnPrint, &Values) -> Text| {
        let mut cells: Vec<Text> = original.map(file).into_iter().collect();
        for reading in readings {
            let reading = reading.as_ref();
            cells.push(reading.map_or_else(|| plain("…"), file));
            if let Some(print) = print {
                cells.push(reading.map_or_else(|| plain("…"), |reading| printed(print, reading)));
            }
        }
        Content::Cells(cells)
    };
    let head = |cells: Vec<Text>| popup_row(vec![Content::Label(plain("")), Content::Cells(cells)]);
    let mut rows = Vec::new();
    if original.is_some() {
        let heads = ["meter-original", "meter-converted-short"].map(key);
        let print = print.map(|_| key("meter-print"));
        rows.push(head(heads.into_iter().chain(print).collect()));
    } else if print.is_none() || readings.len() > 1 {
        let numbers = (passed + 1..).take(readings.len());
        rows.push(head(match print {
            None => numbers.map(|n| plain(n.to_string())).collect(),
            Some(_) => numbers
                .flat_map(|n| [plain(n.to_string()), plain("")])
                .collect(),
        }));
    }
    if print.is_some() && original.is_none() {
        let pair = ["meter-file", "meter-print"].map(key);
        rows.push(head(readings.iter().flat_map(|_| pair.clone()).collect()));
    }
    let inks_rows = names.into_iter().map(|name| {
        let counted = kind(inks, name) != InkKind::Technical;
        let values = cells(
            &|reading| match reading.sums.get(name) {
                Some(sum) => in_parentheses(percent_number(*sum, reading.pixels), counted),
                None => plain(""),
            },
            &|print, reading| match reading.sums.get(name) {
                Some(sum) => in_parentheses(print.ink(inks, name, *sum), counted),
                None => plain(""),
            },
        );
        popup_row(vec![ink_label(inks, name), values])
    });
    rows.extend(ink_list(inks_rows.collect()));
    rows.push(Content::Rule);
    rows.push(popup_row(vec![
        Content::Label(key("meter-total-short")),
        cells(
            &|reading| percent_number(reading.total_sum, reading.pixels),
            &|print, reading| print.total(inks, reading),
        ),
    ]));
    rows.extend(converted_lines(passed, readings.len(), outcomes));
    rows
}

/// The pop-up's rows for an area: its size, in `unit` as shown by `device`, then, once it is
/// read, each ink above 0.0, the listed ones first, with its percent and its covered area, then
/// the totals.
pub fn area_block(
    inks: &[ListedInk],
    unit: Unit,
    device: Option<[f64; 6]>,
    area: Rect,
    reading: Option<&Values>,
) -> Vec<Content> {
    let mut rows = vec![Content::Note(head(unit, device, area))];
    let Some(reading) = reading else {
        rows.push(Content::Label(plain("…")));
        return rows;
    };
    let above = (others(inks, &[], &[reading]).into_iter())
        .filter_map(|name| Some((name, *reading.sums.get(name)?)));
    let inks_rows = above.map(|(name, sum)| {
        let counted = kind(inks, name) != InkKind::Technical;
        let pct = percent_text(sum, reading.pixels);
        let covered = covered(sum, reading.ppi, unit);
        popup_row(vec![
            ink_label(inks, name),
            Content::Meter {
                text: in_parentheses(pct, counted),
                area: Some(in_parentheses(covered, counted)),
            },
        ])
    });
    rows.extend(ink_list(inks_rows.collect()));
    rows.extend(total_rows(unit, reading));
    rows
}

/// The total rows of an area's reading: the covered areas of all
/// inks added up, the mean of the inks' sum in percent, and its maximum, each with one value and by
/// its short name; no tooltip, for the pop-up takes no pointer.
fn total_rows(unit: Unit, reading: &Values) -> Vec<Content> {
    let row = |label: &str, text: Text, area: Option<Text>| Content::Row {
        items: vec![
            Content::Label(key(&format!("{label}-short"))),
            Content::Meter { text, area },
        ],
        selected: false,
        dimmed: false,
        tooltip: None,
        run: None,
        context: None,
        tree: None,
        hover: None,
    };
    let area = covered(reading.total_sum, reading.ppi, unit);
    vec![
        // No percent: the area stays in the column of the inks' areas.
        row("meter-total-area", plain(""), Some(area)),
        row(
            "meter-total-mean",
            percent_text(reading.total_sum, reading.pixels),
            None,
        ),
        row(
            "meter-total-max",
            percent_text(u64::from(reading.total_max), 1),
            None,
        ),
    ]
}
