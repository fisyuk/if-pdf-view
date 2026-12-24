//! The curve of a press read from a file: points "percent in
//! the file → percent on the print" joined by straight segments, measured by the printer, and, in
//! the `.dgc` form, the plates' compensation made from them.
//!

use serde::{Deserialize, Serialize};

/// The most bytes a curve file may have.
pub const CURVE_BYTES: usize = 1 << 20;
/// The most points a file may hold: a tenth of a percent a point.
const MOST_POINTS: usize = 1001;
/// The steps of a compensation, evenly from 0 to 100 %.
const STEPS: usize = 256;
/// The least print, in percent, a plate holds a dot for, and the least minimum dot.
const LEAST: f64 = 0.4;
/// The first bytes of the `.dgc` form.
const SIGNATURE: [u8; 4] = [0xCC, 0xCF, 0xCB, 0xC0];
/// The size of the short `.dgc` form.
const SHORT: usize = 512;

/// A percent kept to 0.0001, which comes back from the settings exactly.
fn kept(percent: f64) -> f64 {
    (percent * 10_000.0).round() / 10_000.0
}

/// A curve of the press.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    /// Percents "in the file → on the print", to 0.0001, sorted, from 0 to 100.
    points: Vec<[f64; 2]>,
    /// What goes on the plate at 256 even steps, in percent; empty where the file has no
    /// compensation.
    #[serde(rename = "compensation")]
    plates: Vec<f64>,
    /// Of a version over those known.
    newer: bool,
}

/// Why a file is not a curve; the commands name them `flexo.*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Over 1 MB, neither the `.dgc` form nor text, or a `.dgc` version of an unknown form.
    Form,
    /// Curves in XML.
    Xml,
    /// The short `.dgc` form.
    Short,
    /// Not two numbers on the line, or a percent out of range.
    Line(usize),
    /// More than two columns on the line.
    Columns(usize),
    /// Parts of 1, not percents.
    Fractions,
    /// A `.dgc` file whose numbers cannot be points.
    Damaged,
    /// No point but 0 and 100.
    Points,
    /// Over 1001 points.
    Many,
    /// The first printing point over 50 %.
    Nothing,
}

impl Curve {
    /// The curve of a file's bytes, by its first bytes: the `.dgc` form, its short form, or text.
    pub fn read(bytes: &[u8]) -> Result<Curve, Refused> {
        if bytes.len() > CURVE_BYTES {
            return Err(Refused::Form);
        }
        let curve = if bytes.starts_with(&SIGNATURE) {
            dgc(bytes)?
        } else if bytes.len() == SHORT && bytes.starts_with(&[0; 4]) {
            return Err(Refused::Short);
        } else {
            csv(&text(bytes)?)?
        };
        let nothing = |compensated| curve.first(compensated) > 500;
        if nothing(false) || (!curve.plates.is_empty() && nothing(true)) {
            return Err(Refused::Nothing);
        }
        Ok(curve)
    }

    /// Whether a curve stored in the settings keeps the rules of one read.
    pub fn is_sound(&self) -> bool {
        let percent = |v: &f64| v.is_finite() && (0.0..=100.0).contains(v) && kept(*v) == *v;
        let points = self.points.iter().all(|[x, y]| percent(x) && percent(y))
            && self
                .points
                .windows(2)
                .all(|w| matches!(w, [a, b] if a[0] < b[0]))
            && self.points.first().is_some_and(|p| p[0] == 0.0)
            && self.points.last().is_some_and(|p| p[0] == 100.0)
            && (3..=MOST_POINTS + 2).contains(&self.points.len());
        let plates = matches!(self.plates.len(), 0 | STEPS) && self.plates.iter().all(percent);
        points
            && plates
            && self.first(false) <= 500
            && (self.plates.is_empty() || self.first(true) <= 500)
    }

    /// Whether the file holds the plates' compensation: two prints to choose from.
    pub fn compensates(&self) -> bool {
        !self.plates.is_empty()
    }

    /// Whether the file is of a version over those known.
    pub fn newer(&self) -> bool {
        self.newer
    }

    /// The points, the dots of the graph.
    pub fn points(&self) -> &[[f64; 2]] {
        &self.points
    }

    /// The print of a tint of `percent` in the file: by the points, or, `compensated`, of the
    /// plate the compensation makes of it.
    pub fn on_print(&self, percent: f64, compensated: bool) -> f64 {
        let percent = match compensated && self.compensates() {
            true => self.plate(percent),
            false => percent,
        };
        along(&self.points, percent)
    }

    /// The plate's percent of a tint, between the compensation's even steps.
    fn plate(&self, percent: f64) -> f64 {
        let at = percent.clamp(0.0, 100.0) / 100.0 * 255.0;
        let i = (at.floor() as usize).min(STEPS - 2);
        match (self.plates.get(i), self.plates.get(i + 1)) {
            (Some(a), Some(b)) => a + (b - a) * (at - i as f64),
            _ => percent,
        }
    }

    /// The first printing point in tenths of a percent, 0 where the curve prints from the start:
    /// the points under 0.4 % in the file are passed over; where the first after them print
    /// under 0.4 %, the file's percent of the first that prints. The compensated print's points
    /// are its 256 steps. `u32::MAX` where nothing prints.
    pub fn first(&self, compensated: bool) -> u32 {
        let steps = (0..STEPS).map(|i| i as f64 * 100.0 / 255.0);
        let points: Box<dyn Iterator<Item = [f64; 2]>> = match compensated && self.compensates() {
            true => Box::new(steps.map(|x| [x, self.on_print(x, true)])),
            false => Box::new(self.points.iter().copied()),
        };
        let mut asked = points.filter(|[x, _]| *x >= LEAST).enumerate();
        match asked.find(|(_, [_, y])| *y >= LEAST) {
            Some((0, _)) => 0,
            Some((_, [x, _])) => (x * 10.0).round() as u32,
            None => u32::MAX,
        }
    }

    /// Whether the print is lighter than the file by more than 2 points on average over the
    /// scale, by the points: the plates' compensation, or the gain alone.
    pub fn weakens(&self) -> bool {
        let lighter = (0..=1000)
            .map(|t| {
                let x = f64::from(t) / 10.0;
                x - along(&self.points, x)
            })
            .sum::<f64>();
        lighter / 1001.0 > 2.0
    }
}

/// The value at `x` of the straight segments through `points`, sorted by their first number.
fn along(points: &[[f64; 2]], x: f64) -> f64 {
    let after = points.partition_point(|p| p[0] < x);
    match (
        after.checked_sub(1).and_then(|i| points.get(i)),
        points.get(after),
    ) {
        (Some([x0, y0]), Some([x1, y1])) => y0 + (y1 - y0) * (x - x0) / (x1 - x0),
        (_, Some([_, y])) | (Some([_, y]), None) => *y,
        (None, None) => x,
    }
}

/// The curve of points read: the file's percents kept, equal ones averaged, the prints kept after,
/// 0 → 0 and 100 → 100 added where missing.
fn curve(read: Vec<[f64; 2]>, plates: Vec<f64>, newer: bool) -> Result<Curve, Refused> {
    if read.len() > MOST_POINTS {
        return Err(Refused::Many);
    }
    if read.iter().all(|[x, _]| *x == 0.0 || *x == 100.0) {
        return Err(Refused::Points);
    }
    let mut read = read
        .into_iter()
        .map(|[x, y]| [kept(x), y])
        .collect::<Vec<_>>();
    read.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut points: Vec<[f64; 2]> = Vec::with_capacity(read.len() + 2);
    let mut equal = read.chunk_by(|a, b| a[0] == b[0]);
    for run in &mut equal {
        let sum = run.iter().map(|p| p[1]).sum::<f64>();
        let x = run.first().map_or(0.0, |p| p[0]);
        points.push([x, kept(sum / run.len() as f64)]);
    }
    if points.first().is_none_or(|p| p[0] > 0.0) {
        points.insert(0, [0.0, 0.0]);
    }
    if points.last().is_none_or(|p| p[0] < 100.0) {
        points.push([100.0, 100.0]);
    }
    let plates = plates.into_iter().map(kept).collect();
    Ok(Curve {
        points,
        plates,
        newer,
    })
}

/// A print in range: over 105 refused, 100 to 105 taken as 100.
fn print(percent: f64) -> Option<f64> {
    (0.0..=105.0)
        .contains(&percent)
        .then_some(percent.min(100.0))
}

/// The full `.dgc` form: 4-byte integers, the high byte first, at the research file's offsets.
fn dgc(bytes: &[u8]) -> Result<Curve, Refused> {
    let version = *bytes.get(0x1FF).ok_or(Refused::Damaged)?;
    if version >> 4 != 0 {
        return Err(Refused::Form);
    }
    let int = |at: usize| -> Result<i32, Refused> {
        let four = bytes.get(at..at + 4).ok_or(Refused::Damaged)?;
        let four = <[u8; 4]>::try_from(four).map_err(|_| Refused::Damaged)?;
        Ok(i32::from_be_bytes(four))
    };
    // A list of `count` entries of `size` integers at `at`, each a percent by `scale`.
    let list = |head: usize, size: usize| -> Result<Vec<f64>, Refused> {
        let [at, count, scale] = [int(head)?, int(head + 4)?, int(head + 8)?];
        let at = usize::try_from(at).map_err(|_| Refused::Damaged)?;
        let count = usize::try_from(count).map_err(|_| Refused::Damaged)?;
        if count == 0 {
            return Ok(Vec::new());
        }
        if scale < 1 {
            return Err(Refused::Damaged);
        }
        let end = count
            .checked_mul(4 * size)
            .and_then(|length| at.checked_add(length))
            .filter(|end| *end <= bytes.len())
            .ok_or(Refused::Damaged)?;
        let numbers = bytes
            .get(at..end)
            .ok_or(Refused::Damaged)?
            .as_chunks::<4>()
            .0;
        let percent =
            |four: &[u8; 4]| f64::from(i32::from_be_bytes(*four)) * 100.0 / f64::from(scale);
        Ok(numbers.iter().map(percent).collect())
    };
    let numbers = list(0x200, 2)?;
    let plates = list(0x20C, 1)?;
    if !matches!(plates.len(), 0 | STEPS) {
        return Err(Refused::Damaged);
    }
    let plates = plates
        .into_iter()
        .map(print)
        .collect::<Option<Vec<f64>>>()
        .ok_or(Refused::Damaged)?;
    let points = numbers
        .as_chunks::<2>()
        .0
        .iter()
        .map(|[x, y]| (0.0..=100.0).contains(x).then_some(*x).zip(print(*y)))
        .map(|point| point.map(|(x, y)| [x, y]))
        .collect::<Option<Vec<[f64; 2]>>>()
        .ok_or(Refused::Damaged)?;
    if points.len() > MOST_POINTS {
        return Err(Refused::Many);
    }
    curve(points, plates, (version & 0x0F) > 3)
}

/// The text of a file: UTF-8, or UTF-16 with a byte order mark; with no other control sign than
/// a tab and the ends of lines.
fn text(bytes: &[u8]) -> Result<String, Refused> {
    let utf16 = |bytes: &[u8], big: bool| {
        let units = bytes.chunks(2).map(|two| match (two, big) {
            ([a, b], true) => Some(u16::from_be_bytes([*a, *b])),
            ([a, b], false) => Some(u16::from_le_bytes([*a, *b])),
            _ => None,
        });
        let units = units.collect::<Option<Vec<u16>>>().ok_or(Refused::Form)?;
        String::from_utf16(&units).map_err(|_| Refused::Form)
    };
    let text = match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => std::str::from_utf8(rest)
            .map(str::to_owned)
            .map_err(|_| Refused::Form)?,
        [0xFF, 0xFE, rest @ ..] => utf16(rest, false)?,
        [0xFE, 0xFF, rest @ ..] => utf16(rest, true)?,
        _ => std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|_| Refused::Form)?,
    };
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\t' | '\r' | '\n'))
    {
        return Err(Refused::Form);
    }
    if text.trim_start().starts_with('<') {
        return Err(Refused::Xml);
    }
    Ok(text)
}

/// Our CSV: an optional heading, then two percents a line.
fn csv(text: &str) -> Result<Curve, Refused> {
    let mut separator = None;
    let mut points = Vec::new();
    let mut heading = true;
    for (n, line) in text.split('\n').enumerate() {
        let (n, line) = (n + 1, line.trim());
        if line.is_empty() {
            continue;
        }
        if std::mem::take(&mut heading) && !line.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let separator = *separator.get_or_insert_with(|| {
            ['\t', ';', ',']
                .into_iter()
                .find(|s| line.contains(*s))
                .unwrap_or('\t')
        });
        let mut cells = line.split(separator).map(str::trim).collect::<Vec<_>>();
        while cells.last().is_some_and(|cell| cell.is_empty()) {
            cells.pop();
        }
        let number = |cell: &str| percent(cell, separator != ',');
        let point = match cells.as_slice() {
            [x, y] => number(x).zip(number(y)),
            [_, _, _, ..] => return Err(Refused::Columns(n)),
            _ => None,
        };
        let point = point.and_then(|(x, y)| (x <= 100.0).then_some(x).zip(print(y)));
        points.push(point.map(|(x, y)| [x, y]).ok_or(Refused::Line(n))?);
        if points.len() > MOST_POINTS {
            return Err(Refused::Many);
        }
    }
    if points.iter().all(|[x, _]| *x <= 1.0) && points.iter().any(|[x, _]| *x > 0.0) {
        return Err(Refused::Fractions);
    }
    curve(points, Vec::new(), false)
}

/// A percent of a cell: digits with at most one decimal sign, a point or, `comma`, a comma too;
/// a `%` after it allowed.
fn percent(cell: &str, comma: bool) -> Option<f64> {
    let cell = cell.strip_suffix('%').map_or(cell, str::trim_end);
    let mut signs = 0;
    let mut digits = 0;
    let mut plain = String::with_capacity(cell.len());
    for c in cell.chars() {
        match c {
            '0'..='9' => {
                digits += 1;
                plain.push(c);
            }
            '.' => {
                signs += 1;
                plain.push('.');
            }
            ',' if comma => {
                signs += 1;
                plain.push('.');
            }
            _ => return None,
        }
    }
    if digits == 0 || signs > 1 {
        return None;
    }
    plain.parse::<f64>().ok().filter(|v| v.is_finite())
}
