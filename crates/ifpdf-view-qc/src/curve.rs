//! The curve of a press read from a file: points "percent in
//! the file → percent on the print" joined by straight segments, measured by the printer, and, in
//! the `.dgc` form, the plates' compensation made from them.
//!
//!
//!

use ifpdf_view_document::PROCESS;
use serde::{Deserialize, Serialize};

/// The most bytes a curve file may have.
pub const CURVE_BYTES: usize = 1 << 20;
/// The most points a file may hold: a tenth of a percent a point.
const MOST_POINTS: usize = 1001;
/// The steps of a compensation, evenly from 0 to 100 %.
const STEPS: usize = 256;
/// The least print, in percent, a plate holds a dot for, and the least minimum dot.
const LEAST: f64 = 0.4;
/// The `.acv` form: the first bytes of the two versions
/// known, the most curves of a file, and the least and the most points of a curve.
const ACV: [[u8; 2]; 2] = [[0, 4], [0, 5]];
const ACV_CURVES: usize = 19;
const ACV_POINTS: std::ops::RangeInclusive<usize> = 2..=19;
/// The `.amp` form: the most tables of a file, as many
/// as the curves of an `.acv` file.
const AMP_TABLES: usize = ACV_CURVES;
/// The first bytes of the `.dgc` form.
const SIGNATURE: [u8; 4] = [0xCC, 0xCF, 0xCB, 0xC0];
/// The size of the short `.dgc` form.
const SHORT: usize = 512;

/// A percent kept to 0.0001, which comes back from the settings exactly.
fn kept(percent: f64) -> f64 {
    (percent * 10_000.0).round() / 10_000.0
}

/// By which of a file's curves an ink prints. An ink's own curve is that one and then
/// the common one.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Of {
    #[default]
    Common,
    /// No curve: the print is the file's.
    None,
    Cyan,
    Magenta,
    Yellow,
    Black,
}

impl Of {
    /// The process inks' own, in the order of [`PROCESS`].
    pub const PROCESS: [Of; 4] = [Of::Cyan, Of::Magenta, Of::Yellow, Of::Black];

    /// The own curve of the ink `name`; none of a spot ink.
    pub fn process(name: &str) -> Option<Of> {
        let mut own = PROCESS.iter().zip(Of::PROCESS);
        own.find_map(|(process, of)| (*process == name).then_some(of))
    }
}

/// A curve of the press.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    /// Percents "in the file → on the print", to 0.0001, sorted, from 0 to 100; of an `.acv` or
    /// `.amp` file its common curve at 256 even steps.
    points: Vec<[f64; 2]>,
    /// What goes on the plate at 256 even steps, in percent; empty where the file has no
    /// compensation.
    #[serde(rename = "compensation")]
    plates: Vec<f64>,
    /// Of a version over those known.
    newer: bool,
    /// Of an `.acv` or `.amp` file the prints of Cyan, Magenta, Yellow and Black, each by its own
    /// curve and then the common one, in percent at 256 even steps; empty of any other.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    inks: Vec<Vec<f64>>,
    /// The file has a curve after the fifth that changes something: it names no ink and is left
    /// out.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    past: bool,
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
    /// A `.dgc` or `.acv` file whose numbers cannot be points, or an `.amp` file that is not 1 to
    /// 19 whole tables.
    Damaged,
    /// No point but 0 and 100.
    Points,
    /// Over 1001 points.
    Many,
    /// The first printing point over 50 %.
    Nothing,
}

impl Curve {
    /// The curve of a file's bytes, by its first bytes: the `.dgc` form, its short form, the
    /// `.acv` form or text. An `.amp` file has no first bytes of its own: [`Curve::read_amp`].
    pub fn read(bytes: &[u8]) -> Result<Curve, Refused> {
        Curve::checked(bytes, |bytes| {
            if bytes.starts_with(&SIGNATURE) {
                dgc(bytes)
            } else if bytes.len() == SHORT && bytes.starts_with(&[0; 4]) {
                Err(Refused::Short)
            } else if ACV.iter().any(|version| bytes.starts_with(version)) {
                acv(bytes)
            } else {
                csv(&text(bytes)?)
            }
        })
    }

    /// The curves of an `.amp` file's bytes, which are tables whatever they begin with: the form is
    /// known by the file's extension.
    pub fn read_amp(bytes: &[u8]) -> Result<Curve, Refused> {
        Curve::checked(bytes, amp)
    }

    /// What every form is held to: at most [`CURVE_BYTES`], read by `form`, printing from 50 % at
    /// the latest.
    fn checked(
        bytes: &[u8],
        form: impl FnOnce(&[u8]) -> Result<Curve, Refused>,
    ) -> Result<Curve, Refused> {
        if bytes.len() > CURVE_BYTES {
            return Err(Refused::Form);
        }
        let curve = form(bytes)?;
        let nothing = |compensated| curve.least_first(compensated) > 500;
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
        let inks = matches!(self.inks.len(), 0 | 4)
            && (self.inks.iter()).all(|ink| ink.len() == STEPS && ink.iter().all(percent));
        points
            && plates
            && inks
            && self.least_first(false) <= 500
            && (self.plates.is_empty() || self.least_first(true) <= 500)
    }

    /// Whether the file holds the plates' compensation: two prints to choose from.
    pub fn compensates(&self) -> bool {
        !self.plates.is_empty()
    }

    /// Whether the file is of a version over those known.
    pub fn newer(&self) -> bool {
        self.newer
    }

    /// Whether the file has a curve for each process ink beside the common one.
    pub fn per_ink(&self) -> bool {
        !self.inks.is_empty()
    }

    /// Whether a curve of the file that names no ink was left out.
    pub fn past(&self) -> bool {
        self.past
    }

    /// The points, the dots of the graph.
    pub fn points(&self) -> &[[f64; 2]] {
        &self.points
    }

    /// The print by the ink's own curve; none where `of` is no ink or the file has no such curve.
    fn own(&self, of: Of) -> Option<&[f64]> {
        let at = Of::PROCESS.iter().position(|own| *own == of)?;
        self.inks.get(at).map(Vec::as_slice)
    }

    /// The print of a tint of `percent` in the file by the curve `of`, an ink's where the file has
    /// one for each: by the points, or, `compensated`, of the plate the compensation makes of it.
    pub fn on_print(&self, of: Of, percent: f64, compensated: bool) -> f64 {
        if of == Of::None {
            return percent;
        }
        if let Some(own) = self.own(of) {
            return between(own, percent);
        }
        let percent = match compensated && self.compensates() {
            true => between(&self.plates, percent),
            false => percent,
        };
        along(&self.points, percent)
    }

    /// The least first printing point of the file's curves: the common one's and the inks',
    /// whatever inks a document has.
    pub fn least_first(&self, compensated: bool) -> u32 {
        let inks = Of::PROCESS.into_iter().filter(|_| self.per_ink());
        let firsts = inks
            .chain([Of::Common])
            .map(|of| self.first(of, compensated));
        firsts.min().unwrap_or(u32::MAX)
    }

    /// The first printing point by the curve `of` in tenths of a percent, 0 where it prints from
    /// the start: the points under 0.4 % in the file are passed over; where the first after them
    /// print under 0.4 %, the file's percent of the first that prints. The compensated print's
    /// points are its 256 steps, and so are an ink's. To the nearest tenth, but of a file with a
    /// curve per ink up, so that no sample under the step stays, and no further than the step's own
    /// sample. `u32::MAX` where nothing prints.
    pub fn first(&self, of: Of, compensated: bool) -> u32 {
        if of == Of::None {
            return 0;
        }
        let by_steps = self.own(of).is_some() || (compensated && self.compensates());
        let steps = (0..STEPS).map(|i| i as f64 * 100.0 / 255.0);
        let points: Box<dyn Iterator<Item = [f64; 2]>> = match by_steps {
            true => Box::new(steps.map(|x| [x, self.on_print(of, x, compensated)])),
            false => Box::new(self.points.iter().copied()),
        };
        let mut asked = points.filter(|[x, _]| *x >= LEAST).enumerate();
        match asked.find(|(_, [_, y])| *y >= LEAST) {
            Some((0, _)) => 0,
            Some((_, [x, _])) if self.per_ink() => {
                let step = (x * 255.0 / 100.0).round() as u8;
                let up = (x * 10.0 - 1e-6).ceil() as u32;
                up - u32::from(crate::dot(up) > step)
            }
            Some((_, [x, _])) => (x * 10.0).round() as u32,
            None => u32::MAX,
        }
    }

    /// Whether the print is lighter than the file by more than 2 points on average over the
    /// scale, by the points: the plates' compensation, or the gain alone. Of a file with a curve
    /// per ink the mean of the four inks' prints: one made lighter on purpose is not told.
    pub fn weakens(&self) -> bool {
        let on_print = |x: f64| match self.per_ink() {
            true => (self.inks.iter().map(|ink| between(ink, x)).sum::<f64>()) / 4.0,
            false => along(&self.points, x),
        };
        let lighter = (0..=1000)
            .map(|t| {
                let x = f64::from(t) / 10.0;
                x - on_print(x)
            })
            .sum::<f64>();
        lighter / 1001.0 > 2.0
    }
}

/// The value at `percent` of a list at even steps from 0 to 100 %, `percent` itself of none.
fn between(steps: &[f64], percent: f64) -> f64 {
    let at = percent.clamp(0.0, 100.0) / 100.0 * 255.0;
    let i = (at.floor() as usize).min(STEPS - 2);
    match (steps.get(i), steps.get(i + 1)) {
        (Some(a), Some(b)) => a + (b - a) * (at - i as f64),
        _ => percent,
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
        inks: Vec::new(),
        past: false,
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

/// The `.acv` form: 2-byte integers, the high byte first: the version, the number of
/// curves, then of each the number of its points and the points, the output before the input; 255
/// is no ink, 0 full ink. The common curve comes first, then Cyan's, Magenta's, Yellow's and
/// Black's; one that is not there changes nothing.
fn acv(bytes: &[u8]) -> Result<Curve, Refused> {
    let (numbers, odd) = bytes.as_chunks::<2>();
    let mut numbers = numbers.iter().map(|two| u16::from_be_bytes(*two)).skip(1);
    let mut next = || numbers.next().ok_or(Refused::Damaged);
    let count = usize::from(next()?);
    if !(1..=ACV_CURVES).contains(&count) {
        return Err(Refused::Damaged);
    }
    let mut curves = Vec::with_capacity(count);
    for _ in 0..count {
        let points = usize::from(next()?);
        if !ACV_POINTS.contains(&points) {
            return Err(Refused::Damaged);
        }
        let mut curve: Vec<[u16; 2]> = Vec::with_capacity(points);
        for _ in 0..points {
            let [output, input] = [next()?, next()?];
            let rises = curve.last().is_none_or(|[last, _]| *last < input);
            if output > 255 || input > 255 || !rises {
                return Err(Refused::Damaged);
            }
            curve.push([input, output]);
        }
        curves.push(curve);
    }
    if next().is_ok() || !odd.is_empty() {
        return Err(Refused::Damaged);
    }
    let touched = |curve: &Vec<[u16; 2]>| curve.as_slice() != [[0, 0], [255, 255]];
    let past = curves.iter().skip(5).any(touched);
    curves.truncate(5);
    if !curves.iter().any(touched) {
        return Err(Refused::Points);
    }
    let splines: [Spline; 5] = std::array::from_fn(|at| {
        let points = curves
            .get(at)
            .map_or(&[[0, 0], [255, 255]][..], Vec::as_slice);
        Spline::new(points)
    });
    Ok(five(
        splines.map(|spline| move |value| spline.at(value)),
        past,
    ))
}

/// The `.amp` form: no header, tables of 256 bytes one after another, byte *v* of a table
/// the output for the value *v*; 255 is no ink, 0 full ink, as in `.acv`. One table is the common
/// curve; three are Cyan's, Magenta's and Yellow's; otherwise the common one comes first, then
/// Cyan's, Magenta's, Yellow's and Black's, as many as there are. A table need not rise.
fn amp(bytes: &[u8]) -> Result<Curve, Refused> {
    let (tables, rest) = bytes.as_chunks::<256>();
    if !rest.is_empty() || !(1..=AMP_TABLES).contains(&tables.len()) {
        return Err(Refused::Damaged);
    }
    let same: [u8; 256] = std::array::from_fn(|value| value as u8);
    let curves = match tables {
        [cyan, magenta, yellow] => [same, *cyan, *magenta, *yellow, same],
        _ => std::array::from_fn(|at| tables.get(at).copied().unwrap_or(same)),
    };
    let past = tables.iter().skip(5).any(|table| *table != same);
    if curves.iter().all(|table| *table == same) {
        return Err(Refused::Points);
    }
    // A value is a whole number from 0 to 255 here: the step's, or a table's own output.
    let at = |table: [u8; 256]| {
        move |value: f64| {
            table
                .get(value as usize)
                .map_or(value, |out| f64::from(*out))
        }
    };
    Ok(five(curves.map(at), past))
}

/// The curve of five curves from a value to a value, 255 no ink and 0 full ink: the common one,
/// then Cyan's, Magenta's, Yellow's and Black's. An ink prints by its own and then the common one.
fn five<F: Fn(f64) -> f64>([common, own @ ..]: [F; 5], past: bool) -> Curve {
    // The print of step k of 255: of the value 255 − k.
    let print = |own: Option<&F>, step: usize| {
        let value = 255.0 - step as f64;
        let value = own.map_or(value, |own| own(value));
        kept((255.0 - common(value)) / 255.0 * 100.0)
    };
    Curve {
        points: (0..STEPS)
            .map(|step| [kept(step as f64 * 100.0 / 255.0), print(None, step)])
            .collect(),
        plates: Vec::new(),
        newer: false,
        inks: own
            .iter()
            .map(|own| (0..STEPS).map(|step| print(Some(own), step)).collect())
            .collect(),
        past,
    }
}

/// A natural cubic spline through the points of an `.acv` curve, the inputs rising: the second
/// derivative is 0 at both ends, so two points are a straight line.
struct Spline {
    /// Input, output and the second derivative there.
    knots: Vec<[f64; 3]>,
}

impl Spline {
    fn new(points: &[[u16; 2]]) -> Spline {
        let mut knots = points
            .iter()
            .map(|[x, y]| [f64::from(*x), f64::from(*y), 0.0])
            .collect::<Vec<[f64; 3]>>();
        // The system of three diagonals, swept down: of each inner point what is left of the
        // factor of the next one's derivative, and of the right side.
        let mut swept = vec![[0.0, 0.0]];
        for three in knots.windows(3) {
            let ([[x0, y0, _], [x1, y1, _], [x2, y2, _]], Some([factor, right])) =
                (three, swept.last().copied())
            else {
                break;
            };
            let (before, after) = (x1 - x0, x2 - x1);
            let bend = 6.0 * ((y2 - y1) / after - (y1 - y0) / before);
            let own = 2.0 * (before + after) - before * factor;
            swept.push([after / own, (bend - before * right) / own]);
        }
        let mut next = 0.0;
        let inner = knots.iter_mut().zip(&swept).skip(1);
        for (knot, [factor, right]) in inner.rev() {
            next = right - factor * next;
            knot[2] = next;
        }
        Spline { knots }
    }

    /// The value of `x`: beyond the first and the last point that point's own, and a spline that
    /// leaves 0 to 255 cut to it.
    fn at(&self, x: f64) -> f64 {
        let after = self.knots.partition_point(|knot| knot[0] < x);
        let pair = (
            after.checked_sub(1).and_then(|i| self.knots.get(i)),
            self.knots.get(after),
        );
        let y = match pair {
            (Some([x0, y0, m0]), Some([x1, y1, m1])) => {
                let step = x1 - x0;
                let [a, b] = [(x1 - x) / step, (x - x0) / step];
                let bend = (a * a * a - a) * m0 + (b * b * b - b) * m1;
                a * y0 + b * y1 + bend * step * step / 6.0
            }
            (_, Some([_, y, _])) | (Some([_, y, _]), None) => *y,
            (None, None) => x,
        };
        y.clamp(0.0, 255.0)
    }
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
