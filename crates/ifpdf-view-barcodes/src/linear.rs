//! One line across a linear code: EAN, UPC, ITF, Code 128 and
//! Code 39 from the widths of its bars and spaces.
//!
//! The engine paints every pixel a shape touches, so each bar is wider, and each space narrower,
//! by the same gain. It is taken from the elements whose width is known, before a character is
//! read.

use std::ops::Range;

use crate::tables::{
    ADD_ON_FIVE, CODE_128, DIGITS, FIRST_DIGIT, STOP_BAR, TWO_OF_FIVE, UPC_E_CHECK, code_39,
};
use crate::{Type, Verdict};

/// The least module, in pixels, worth a try: under three the code is a place for a second look.
const LEAST: f64 = 1.2;
/// How far an element may stand from its width, in modules.
const BOUND: f64 = 0.46;
/// How far the farthest element of a sound code may stand from its width, in modules, and over the
/// rest of the code: the rounding of pixels is all over a code, damage in one place.
///
const STRAY: f64 = 0.15;
const STRAY_REST: f64 = 2.0;
/// The light margin asked of the types whose stretches pass for other codes, in modules.
pub(crate) const MARGIN: f64 = 5.0;
/// Light under this may be a space inside a longer code, whose elements are all narrower, in
/// modules.
pub(crate) const INSIDE: f64 = 4.0;
/// From this width on an element of ITF is a wide one, in modules.
const WIDE: f64 = 1.65;

/// A stretch of a line as its edges, in the direction of reading, and the first run that is a
/// bar.
pub struct Runs<'a> {
    pub edges: &'a [i32],
    pub first_bar: usize,
    /// Whether the edge of what is read cuts its first and its last run.
    pub cut: [bool; 2],
}

/// A code read on one line.
pub struct Reading {
    pub kind: Type,
    pub text: String,
    pub add_on: Option<String>,
    pub verdict: Verdict,
    /// From the first bar to the end of the last, without the add-on, as the edges count.
    pub from: i32,
    pub to: i32,
    /// The end of the last bar of its add-on, `to` where it has none.
    pub end: i32,
    pub module: f64,
    pub gain: f64,
    /// A light margin beside it is under [`MARGIN`].
    pub tight: bool,
    /// Its check is wrong, and it looks damaged in one place ([`stray`]).
    pub stray: bool,
    /// Before and after it, where the stretch ends right there: the modules of light seen, none
    /// where its own bar ends the stretch.
    pub at_end: [Option<f64>; 2],
    /// The run after its last bar.
    next: usize,
}

/// All codes of the stretch in one direction.
pub fn read(runs: &Runs<'_>, out: &mut Vec<Reading>) {
    let mut at = runs.first_bar;
    while at + 6 < runs.edges.len() {
        match runs.code(at) {
            Some(reading) => {
                // The run after a code is a space.
                at = reading.next + 1;
                out.push(reading);
            }
            None => at += 2,
        }
    }
}

/// The module and the gain of a code, in pixels.
#[derive(Clone, Copy)]
struct Scale {
    module: f64,
    gain: f64,
}

impl Scale {
    /// The width of a bar or a space in modules, the gain taken out.
    fn bar(self, pixels: f64) -> f64 {
        (pixels - self.gain) / self.module
    }

    fn space(self, pixels: f64) -> f64 {
        (pixels + self.gain) / self.module
    }
}

/// The narrow bars and spaces met so far of a code with two widths: their means give the scale.
#[derive(Default)]
struct Narrow {
    bars: (f64, f64),
    spaces: (f64, f64),
}

impl Narrow {
    fn bar(&mut self, pixels: f64) {
        self.bars.0 += pixels;
        self.bars.1 += 1.0;
    }

    fn space(&mut self, pixels: f64) {
        self.spaces.0 += pixels;
        self.spaces.1 += 1.0;
    }

    fn scale(&self) -> Scale {
        let (bar, space) = (self.bars.0 / self.bars.1, self.spaces.0 / self.spaces.1);
        Scale {
            module: (bar + space) / 2.0,
            gain: (bar - space) / 2.0,
        }
    }
}

/// Beside a code.
#[derive(Clone, Copy, PartialEq)]
enum Beside {
    /// A light margin of [`MARGIN`] or more.
    Free,
    /// Less of it, then a rule or a ground, no element of a longer code.
    Rule,
}

impl Runs<'_> {
    /// The distance between two edges; not a number past the stretch, so every test fails there.
    fn span(&self, from: usize, to: usize) -> f64 {
        match (self.edges.get(from), self.edges.get(to)) {
            (Some(from), Some(to)) => f64::from(to - from),
            _ => f64::NAN,
        }
    }

    fn run(&self, at: usize) -> f64 {
        self.span(at, at + 1)
    }

    /// The light run `at`, beside a code. One at an end of the stretch is as wide as it likes:
    /// nothing more is known there.
    fn margin(&self, at: Option<usize>) -> f64 {
        match at {
            Some(at) if at > 0 && at + 2 < self.edges.len() => self.run(at),
            _ => f64::INFINITY,
        }
    }

    /// What stands beside a code: the light run there, the dark one beyond it and the light one
    /// beyond that; `cut`: whether the edge of what is read cuts the stretch on this side. `None`:
    /// it may be more of a longer code, whose elements are all under [`INSIDE`].
    fn beside(
        &self,
        cut: bool,
        [light, dark, beyond]: [Option<usize>; 3],
        module: f64,
    ) -> Option<Beside> {
        if self.margin(light) >= MARGIN * module {
            return Some(Beside::Free);
        }
        // Of a run that the edge of what is read cuts only the width seen counts, and past it
        // nothing.
        let wide = |at: Option<usize>, least: f64| match at {
            Some(at) if at > 0 && at + 2 < self.edges.len() => self.run(at) >= least * module,
            _ if !cut => true,
            at => at.is_some_and(|at| self.run(at) >= INSIDE * module),
        };
        let rule = wide(beyond, INSIDE) || wide(dark, 10.0);
        rule.then_some(Beside::Rule)
    }

    fn code(&self, at: usize) -> Option<Reading> {
        self.code_128(at)
            .or_else(|| self.ean_13(at))
            .or_else(|| self.ean_8(at))
            .or_else(|| self.upc_e(at))
            .or_else(|| self.itf(at))
            .or_else(|| self.code_39(at))
    }

    fn reading(
        &self,
        (at, next): (usize, usize),
        scale: Scale,
        kind: Type,
        text: String,
        verdict: Verdict,
        offs: &[f64],
    ) -> Option<Reading> {
        let light = |run: usize| self.run(run) / scale.module;
        let at_end = [
            match at {
                0 => Some(0.0),
                1 => Some(light(0)),
                _ => None,
            },
            match self.edges.len().checked_sub(next + 1)? {
                0 => Some(0.0),
                1 => Some(light(next)),
                _ => None,
            },
        ];
        Some(Reading {
            at_end,
            stray: matches!(verdict, Verdict::Wrong { .. }) && stray(offs),
            kind,
            text,
            add_on: None,
            verdict,
            from: *self.edges.get(at)?,
            to: *self.edges.get(next)?,
            end: *self.edges.get(next)?,
            module: scale.module,
            gain: scale.gain,
            tight: false,
            next,
        })
    }

    // EAN and UPC.

    /// The scale of a code of `runs` runs and `modules` modules from its guard bars, the groups of
    /// them given by their places from its first bar: every one is a module wide.
    fn guards(
        &self,
        at: usize,
        runs: usize,
        modules: f64,
        groups: &[Range<usize>],
    ) -> Option<Scale> {
        let whole = self.span(at, at + runs);
        let rough = whole / modules;
        // The first two like edges stand two modules apart, whatever the gain.
        let near = |from: usize| (self.span(from, from + 2) - 2.0 * rough).abs() < 0.9 * rough;
        if !(rough >= LEAST && near(at) && near(at + 1) && near(at + runs - 3)) {
            return None;
        }
        let bars = || (groups.iter().cloned().flatten()).filter(|place| place.is_multiple_of(2));
        let mean = bars().map(|place| self.run(at + place)).sum::<f64>() / bars().count() as f64;
        let mut scale = Scale {
            module: rough,
            gain: mean - rough,
        };
        scale.module = (whole - scale.gain) / modules;
        scale.gain = mean - scale.module;
        (groups.iter())
            .all(|group| self.guard_off(at, group, scale) < BOUND)
            .then_some(scale)
    }

    /// How far the farthest of a group of guards stands from its module.
    fn guard_off(&self, at: usize, group: &Range<usize>, scale: Scale) -> f64 {
        let off = |place: usize| {
            let pixels = self.run(at + place);
            let width = if place.is_multiple_of(2) {
                scale.bar(pixels)
            } else {
                scale.space(pixels)
            };
            (width - 1.0).abs()
        };
        group.clone().map(off).fold(0.0, f64::max)
    }

    /// The digit of the four runs from `at`, whether it is of set B, and how far its farthest
    /// element stands from its width. `bar`: the first run is a bar, set C.
    fn digit(&self, at: usize, scale: Scale, bar: bool) -> Option<(u8, bool, f64)> {
        let mut widths = [0.0; 4];
        for (index, width) in widths.iter_mut().enumerate() {
            let pixels = self.run(at + index);
            *width = if (index % 2 == 0) == bar {
                scale.bar(pixels)
            } else {
                scale.space(pixels)
            };
        }
        let mut best: Option<(f64, u8, bool, f64)> = None;
        for (digit, row) in (0u8..).zip(DIGITS) {
            for b in [false, true] {
                // Set C has one row a digit.
                if b && bar {
                    continue;
                }
                let mut row = row.map(f64::from);
                if b {
                    row.reverse();
                }
                if let Some(error) = error(&widths, &row)
                    && best.is_none_or(|(least, ..)| error < least)
                {
                    best = Some((error, digit, b, farthest(&widths, &row)));
                }
            }
        }
        best.map(|(_, digit, b, off)| (digit, b, off))
    }

    /// `count` digits from `at`, `step` runs apart, and their sets as bits, B as a one. `offs`: how
    /// far each stands off, put after those before it.
    fn digits(
        &self,
        at: usize,
        (count, step): (usize, usize),
        scale: Scale,
        bar: bool,
        (text, offs): (&mut String, &mut Vec<f64>),
    ) -> Option<u8> {
        let mut sets = 0;
        for index in 0..count {
            let (digit, b, off) = self.digit(at + index * step, scale, bar)?;
            offs.push(off);
            text.push(char::from(b'0' + digit));
            sets = sets << 1 | u8::from(b);
        }
        Some(sets)
    }

    fn ean_13(&self, at: usize) -> Option<Reading> {
        let guards = [0..3, 27..32, 56..59];
        let scale = self.guards(at, 59, 95.0, &guards)?;
        let [left, middle, right] = guards.map(|group| self.guard_off(at, &group, scale));
        let (mut text, mut offs) = (String::from("0"), vec![left]);
        let sets = self.digits(at + 3, (6, 4), scale, false, (&mut text, &mut offs))?;
        let first = FIRST_DIGIT.iter().position(|order| *order == sets)?;
        offs.push(middle);
        self.digits(at + 32, (6, 4), scale, true, (&mut text, &mut offs))?;
        offs.push(right);
        text.replace_range(..1, &first.to_string());
        let verdict = check_digit(&text);
        let kind = if first == 0 {
            text.remove(0);
            Type::UpcA
        } else {
            Type::Ean13
        };
        let reading = self.reading((at, at + 59), scale, kind, text, verdict, &offs)?;
        Some(self.with_add_on(reading, self.add_on(at + 59, scale)))
    }

    fn ean_8(&self, at: usize) -> Option<Reading> {
        let guards = [0..3, 19..24, 40..43];
        let scale = self.guards(at, 43, 67.0, &guards)?;
        let [left, middle, right] = guards.map(|group| self.guard_off(at, &group, scale));
        let (mut text, mut offs) = (String::new(), vec![left]);
        if self.digits(at + 3, (4, 4), scale, false, (&mut text, &mut offs))? != 0 {
            return None;
        }
        offs.push(middle);
        self.digits(at + 24, (4, 4), scale, true, (&mut text, &mut offs))?;
        offs.push(right);
        let verdict = check_digit(&text);
        self.reading((at, at + 43), scale, Type::Ean8, text, verdict, &offs)
    }

    fn upc_e(&self, at: usize) -> Option<Reading> {
        let guards = [0..3, 27..33];
        let scale = self.guards(at, 33, 51.0, &guards)?;
        let add_on = self.add_on(at + 33, scale);
        let before = [1, 2, 3].map(|back| at.checked_sub(back));
        let left = self.beside(self.cut[0], before, scale.module)?;
        let after = [33, 34, 35].map(|on| Some(at + on));
        let right = match &add_on {
            Some(_) => Beside::Free,
            None => self.beside(self.cut[1], after, scale.module)?,
        };
        let tight = [left, right].contains(&Beside::Rule);
        let [start, end] = guards.map(|group| self.guard_off(at, &group, scale));
        let (mut text, mut offs) = (String::from("0"), vec![start]);
        let sets = self.digits(at + 3, (6, 4), scale, false, (&mut text, &mut offs))?;
        offs.push(end);
        let found = UPC_E_CHECK.iter().position(|order| *order == sets)?;
        // The twelve digits it stands for give the check digit.
        let [_, a, b, c, d, e, last] = *text.as_bytes() else {
            return None;
        };
        let long = match last {
            b'0'..=b'2' => [b'0', a, b, last, b'0', b'0', b'0', b'0', c, d, e],
            b'3' => [b'0', a, b, c, b'0', b'0', b'0', b'0', b'0', d, e],
            b'4' => [b'0', a, b, c, d, b'0', b'0', b'0', b'0', b'0', e],
            _ => [b'0', a, b, c, d, e, b'0', b'0', b'0', b'0', last],
        };
        let expected = check_of(&long);
        text.push_str(&found.to_string());
        let verdict = verdict(found as u32, expected);
        if tight && verdict != Verdict::Right {
            return None;
        }
        let mut reading = self.reading((at, at + 33), scale, Type::UpcE, text, verdict, &offs)?;
        reading.tight = tight;
        Some(self.with_add_on(reading, add_on))
    }

    /// A code with its add-on, whose first bar stands after the space at the code's own end: three
    /// runs, then four a digit and two between.
    fn with_add_on(&self, mut reading: Reading, add_on: Option<String>) -> Reading {
        let runs = add_on.as_ref().map_or(0, |digits| 2 + 6 * digits.len());
        reading.end = (self.edges.get(reading.next + runs).copied()).unwrap_or(reading.to);
        reading.add_on = add_on;
        reading
    }

    /// The two or five digits beside a code that ends at the space `at`, at most 12 modules away.
    fn add_on(&self, at: usize, scale: Scale) -> Option<String> {
        let gap = scale.space(self.run(at));
        let start = [at + 1, at + 2, at + 3].map(|place| self.run(place));
        let widths = [
            scale.bar(start[0]),
            scale.space(start[1]),
            scale.bar(start[2]),
        ];
        if !(gap > MARGIN && gap < 12.0 + BOUND) || error(&widths, &[1.0, 1.0, 2.0]).is_none() {
            return None;
        }
        // Between two digits stand a space and a bar of one module.
        let between = |count: usize| {
            (1..count).all(|index| {
                let place = at + 6 * index + 2;
                (scale.space(self.run(place)) - 1.0).abs() < BOUND
                    && (scale.bar(self.run(place + 1)) - 1.0).abs() < BOUND
            })
        };
        let read = |count: usize| {
            let mut text = String::new();
            let into = (&mut text, &mut Vec::new());
            let sets = self.digits(at + 4, (count, 6), scale, false, into)?;
            between(count).then_some((text, sets))
        };
        if let Some((text, sets)) = read(5) {
            let value = |every: usize| -> u32 {
                let of = text.bytes().skip(every).step_by(2);
                of.map(|digit| u32::from(digit - b'0')).sum()
            };
            let check = (3 * value(0) + 9 * value(1)) % 10;
            if ADD_ON_FIVE.get(check as usize) == Some(&sets) {
                return Some(text);
            }
        }
        let (text, sets) = read(2)?;
        let value: u8 = text.parse().ok()?;
        let end = self.margin(Some(at + 14)) >= (MARGIN - 1.0) * scale.module;
        (sets == value % 4 && end).then_some(text)
    }

    // Code 128.

    fn code_128(&self, at: usize) -> Option<Reading> {
        // All three start characters begin with 2, 1, 1.
        let rough = self.span(at, at + 6) / 11.0;
        let near = |from: usize, modules: f64| {
            (self.span(from, from + 2) - modules * rough).abs() < 0.7 * rough
        };
        if !(rough >= LEAST && near(at, 3.0) && near(at + 1, 2.0)) {
            return None;
        }
        // Only distances between like edges: the gain is not known yet.
        let like = |row: &[f64; 6]| {
            [0, 1, 2, 3].map(|index: usize| row.iter().skip(index).take(2).sum::<f64>())
        };
        let found = like(&[0, 1, 2, 3, 4, 5].map(|index| self.run(at + index) / rough));
        let (start, row) = (103usize..106)
            .filter_map(|value| Some((value, CODE_128.get(value)?.map(f64::from))))
            .filter_map(|(value, row)| Some((error_of(&found, &like(&row), 0.7)?, value, row)))
            .min_by(|one, other| one.0.total_cmp(&other.0))
            .map(|(_, value, row)| (value, row))?;

        let mut gain = Mean::default();
        gain.add(self.gain(at, &row, rough));
        let first = Scale {
            module: rough,
            gain: gain.value(),
        };
        let mut offs = vec![farthest(&self.widths(at, first), &row)];
        let mut values = vec![start];
        let mut here = at + 6;
        loop {
            let scale = Scale {
                module: self.span(here, here + 6) / 11.0,
                gain: gain.value(),
            };
            let steady = (scale.module - rough).abs() < 0.15 * rough + 0.2;
            if !steady {
                return None;
            }
            let widths = self.widths(here, scale);
            let (_, value, row) = CODE_128
                .iter()
                .enumerate()
                .filter_map(|(value, row)| {
                    let row = row.map(f64::from);
                    Some((error(&widths, &row)?, value, row))
                })
                .min_by(|one, other| one.0.total_cmp(&other.0))?;
            offs.push(farthest(&widths, &row));
            here += 6;
            match value {
                0..=102 => {
                    values.push(value);
                    gain.add(self.gain(here - 6, &row, scale.module));
                }
                106 if (scale.bar(self.run(here)) - STOP_BAR).abs() < BOUND => {
                    here += 1;
                    break;
                }
                _ => return None,
            }
        }
        let found = values.pop()?;
        if values.len() < 2 {
            return None;
        }
        let sum: usize = values
            .iter()
            .enumerate()
            .map(|(place, value)| place.max(1) * value)
            .sum();
        let (gs1, text) = text_128(&values)?;
        let modules = 11.0 * (values.len() + 1) as f64 + 13.0;
        let scale = Scale {
            module: (self.span(at, here) - gain.value()) / modules,
            gain: gain.value(),
        };
        let kind = if gs1 { Type::Gs1_128 } else { Type::Code128 };
        let verdict = verdict(found as u32, (sum % 103) as u32);
        self.reading((at, here), scale, kind, text, verdict, &offs)
    }

    /// The widths of the six runs from the bar `at`, in modules.
    fn widths(&self, at: usize, scale: Scale) -> [f64; 6] {
        std::array::from_fn(|index| {
            let pixels = self.run(at + index);
            if index.is_multiple_of(2) {
                scale.bar(pixels)
            } else {
                scale.space(pixels)
            }
        })
    }

    /// The gain of the three bars of a character whose row is known.
    fn gain(&self, at: usize, row: &[f64; 6], module: f64) -> f64 {
        let over = |index: usize, width: &f64| self.run(at + index) - width * module;
        let bars = row.iter().enumerate().step_by(2);
        bars.map(|(index, width)| over(index, width)).sum::<f64>() / 3.0
    }

    // The codes of two widths.

    fn itf(&self, at: usize) -> Option<Reading> {
        let mut narrow = Narrow::default();
        for index in [0, 2] {
            narrow.bar(self.run(at + index));
            narrow.space(self.run(at + index + 1));
        }
        let mut scale = narrow.scale();
        let even = |from: usize| (self.run(from) - self.run(from + 2)).abs() < scale.module;
        if !(scale.module >= LEAST
            && scale.gain.abs() < 0.8 * scale.module
            && even(at)
            && even(at + 1))
        {
            return None;
        }
        let before = [1, 2, 3].map(|back| at.checked_sub(back));
        let left = self.beside(self.cut[0], before, scale.module)?;
        let mut text = String::new();
        let mut here = at + 4;
        let right = loop {
            let wide = |width: f64| (WIDE..4.0).contains(&width);
            let thin = |width: f64| width > 0.3 && width < WIDE;
            // Stop: a wide bar, a narrow space, a narrow bar, and the margin.
            let stop = wide(scale.bar(self.run(here)))
                && thin(scale.space(self.run(here + 1)))
                && thin(scale.bar(self.run(here + 2)));
            let after = [3, 4, 5].map(|on| Some(here + on));
            if stop && let Some(beside) = self.beside(self.cut[1], after, scale.module) {
                here += 3;
                break beside;
            }
            let (mut bars, mut spaces) = (0u8, 0u8);
            for index in (0..10).step_by(2) {
                let (bar, space) = (self.run(here + index), self.run(here + index + 1));
                let (b, s) = (scale.bar(bar), scale.space(space));
                if !((thin(b) || wide(b)) && (thin(s) || wide(s))) {
                    return None;
                }
                bars = bars << 1 | u8::from(wide(b));
                spaces = spaces << 1 | u8::from(wide(s));
                if thin(b) {
                    narrow.bar(bar);
                }
                if thin(s) {
                    narrow.space(space);
                }
            }
            for wide in [bars, spaces] {
                let digit = TWO_OF_FIVE.iter().position(|row| *row == wide)?;
                text.push_str(&digit.to_string());
            }
            scale = narrow.scale();
            here += 10;
        };
        let (kind, verdict) = match text.len() {
            14 => (Type::Itf14, check_digit(&text)),
            6.. => (Type::Itf, Verdict::None),
            _ => return None,
        };
        let tight = [left, right].contains(&Beside::Rule);
        if tight && !(kind == Type::Itf14 && verdict == Verdict::Right) {
            return None;
        }
        let mut reading = self.reading((at, here), scale, kind, text, verdict, &[])?;
        reading.tight = tight;
        Some(reading)
    }

    fn code_39(&self, at: usize) -> Option<Reading> {
        let mut narrow = Narrow::default();
        for index in [0, 2, 8] {
            narrow.bar(self.run(at + index));
        }
        for index in [3, 5, 7] {
            narrow.space(self.run(at + index));
        }
        let scale = narrow.scale();
        if !(scale.module >= LEAST && scale.gain.abs() < 0.8 * scale.module) {
            return None;
        }
        if self.character_39(at, &mut narrow)? != '*' {
            return None;
        }
        let mut text = String::new();
        let mut here = at + 9;
        loop {
            let gap = narrow.scale().space(self.run(here));
            if !(gap > 0.3 && gap < 5.5) {
                return None;
            }
            here += 10;
            match self.character_39(here - 9, &mut narrow)? {
                '*' => break,
                character => text.push(character),
            }
        }
        if text.is_empty() {
            return None;
        }
        self.reading(
            (at, here),
            narrow.scale(),
            Type::Code39,
            text,
            Verdict::None,
            &[],
        )
    }

    /// The character of the nine runs from `at`, its three widest elements by their order.
    fn character_39(&self, at: usize, narrow: &mut Narrow) -> Option<char> {
        let scale = narrow.scale();
        let mut widths = [(0.0, 0usize); 9];
        for (index, width) in widths.iter_mut().enumerate() {
            let pixels = self.run(at + index);
            let modules = if index % 2 == 0 {
                scale.bar(pixels)
            } else {
                scale.space(pixels)
            };
            if !(modules > 0.3 && modules < 4.5) {
                return None;
            }
            *width = (modules, index);
        }
        widths.sort_by(|one, other| other.0.total_cmp(&one.0));
        let [first, second, third, fourth, ..] = widths;
        if third.0 < 1.5 * fourth.0 {
            return None;
        }
        let (mut bars, mut spaces) = (0u8, 0u8);
        for index in [first.1, second.1, third.1] {
            if index % 2 == 0 {
                bars |= 1 << (4 - index / 2);
            } else {
                spaces |= 1 << (3 - index / 2);
            }
        }
        for (_, index) in widths.iter().skip(3) {
            let pixels = self.run(at + index);
            if index % 2 == 0 {
                narrow.bar(pixels);
            } else {
                narrow.space(pixels);
            }
        }
        code_39(bars, spaces)
    }
}

/// A mean that grows.
#[derive(Default)]
struct Mean {
    sum: f64,
    count: f64,
}

impl Mean {
    fn add(&mut self, value: f64) {
        self.sum += value;
        self.count += 1.0;
    }

    fn value(&self) -> f64 {
        self.sum / self.count
    }
}

/// How far the farthest of the widths is from its own of a row, in modules.
fn farthest<const N: usize>(widths: &[f64; N], row: &[f64; N]) -> f64 {
    let offs = widths
        .iter()
        .zip(row)
        .map(|(width, row)| (width - row).abs());
    offs.fold(0.0, f64::max)
}

/// Whether a code looks damaged in one place, by how far the farthest element of each of its
/// characters and groups of guards, in their order, stands from the width it was read as: one over
/// [`STRAY`] and over [`STRAY_REST`] times all but its own and the two beside it. With none left
/// there is nothing to measure it by.
fn stray(offs: &[f64]) -> bool {
    let most = offs
        .iter()
        .enumerate()
        .max_by(|one, other| one.1.total_cmp(other.1));
    let Some((at, most)) = most else {
        return false;
    };
    let rest = (offs.iter().enumerate())
        .filter(|(place, _)| place.abs_diff(at) > 1)
        .map(|(_, off)| *off)
        .reduce(f64::max);
    *most > STRAY && rest.is_some_and(|rest| *most > STRAY_REST * rest)
}

/// How far the widths are from a row of a table, in modules, by the elements and by the distances
/// between like edges, which a gain does not change. `None` where one element is out of bounds.
fn error<const N: usize>(widths: &[f64; N], row: &[f64; N]) -> Option<f64> {
    let like = |of: &[f64; N]| -> f64 {
        let pairs = widths.iter().zip(of).map(|(width, row)| width - row);
        let next = pairs.clone().skip(1);
        pairs.zip(next).map(|(one, two)| (one + two).powi(2)).sum()
    };
    Some(error_of(widths, row, BOUND)? + like(row))
}

fn error_of<const N: usize>(widths: &[f64; N], row: &[f64; N], bound: f64) -> Option<f64> {
    let mut sum = 0.0;
    for (width, row) in widths.iter().zip(row) {
        let off = (width - row).abs();
        if off >= bound || off.is_nan() {
            return None;
        }
        sum += off * off;
    }
    Some(sum)
}

/// The check digit these digits ask for: from the right, times 3 and
/// 1 in turn.
pub fn check_of(digits: &[u8]) -> u32 {
    let weights = [3, 1].into_iter().cycle();
    let sum: u32 = digits
        .iter()
        .rev()
        .zip(weights)
        .map(|(digit, weight)| u32::from(digit.saturating_sub(b'0')) * weight)
        .sum();
    (10 - sum % 10) % 10
}

/// Whether the last digit is the one the others ask for.
pub fn check_digit(text: &str) -> Verdict {
    match text.as_bytes().split_last() {
        Some((last, body)) => verdict(u32::from(last.saturating_sub(b'0')), check_of(body)),
        None => Verdict::None,
    }
}

fn verdict(found: u32, expected: u32) -> Verdict {
    if found == expected {
        Verdict::Right
    } else {
        Verdict::Wrong {
            found: found.to_string(),
            expected: expected.to_string(),
        }
    }
}

/// The content of Code 128 from its values, the start character first and the check character
/// gone; and whether FNC1 stands right after the start.
fn text_128(values: &[usize]) -> Option<(bool, String)> {
    let (start, values) = values.split_first()?;
    let mut set = match start {
        103 => 'A',
        104 => 'B',
        _ => 'C',
    };
    let gs1 = values.first() == Some(&102);
    let mut text = String::new();
    // The one character after a shift is of the other set; FNC4 adds 128 to one character, and
    // twice in a row to all that follow.
    let (mut shift, mut high, mut highs) = (false, false, false);
    for value in values.iter().skip(usize::from(gs1)) {
        let value = *value;
        let of = match (set, shift) {
            ('A', true) => 'B',
            ('B', true) => 'A',
            (set, _) => set,
        };
        shift = false;
        match (of, value) {
            (_, 102) => text.push('\u{1d}'),
            ('C', 0..=99) => text.push_str(&format!("{value:02}")),
            ('C', 100) | ('A', 100) => set = 'B',
            ('C', 101) | ('B', 101) => set = 'A',
            (_, 99) => set = 'C',
            (_, 98) => shift = true,
            (_, 96 | 97) => {}
            (_, 100 | 101) => {
                if high {
                    highs = !highs;
                }
                high = !high;
            }
            (of, value) => {
                let code = match value {
                    0..=63 => value + 32,
                    64..=95 if of == 'A' => value - 64,
                    _ => value + 32,
                };
                let code = if high != highs { code + 128 } else { code };
                text.push(char::from(u8::try_from(code).ok()?));
                high = false;
            }
        }
    }
    Some((gs1, text))
}

/// An element of a linear code by its decoded character, for its measure:
/// `narrow` modules and `wide` wide elements of
/// N modules each (ITF, Code 39), and the 1/13 module by which EAN's and UPC's characters 1, 2, 7
/// and 8 move their bars and spaces. Code 39's gap between
/// characters has no nominal width: `gap`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Element {
    pub narrow: f64,
    pub wide: f64,
    pub adjust: f64,
    pub gap: bool,
}

impl Element {
    fn narrow(modules: f64) -> Element {
        Element {
            narrow: modules,
            wide: 0.0,
            adjust: 0.0,
            gap: false,
        }
    }

    fn two(wide: bool) -> Element {
        Element {
            narrow: if wide { 0.0 } else { 1.0 },
            wide: if wide { 1.0 } else { 0.0 },
            ..Element::narrow(0.0)
        }
    }

    /// Its width in modules, `ratio` the wide elements' N.
    pub fn modules(self, ratio: f64) -> f64 {
        self.narrow + self.wide * ratio + self.adjust
    }
}

/// The elements of a code read, bars and spaces in turn from its first bar, by its decoded
/// characters, its add-on left out. `runs`: the widths one line gives from the first bar, in
/// pixels, which name Code 128's characters (its content does not name their sets). `None` for a
/// type of no such elements, or a content or runs not of its type.
pub fn elements(kind: Type, text: &str, runs: &[f64]) -> Option<Vec<Element>> {
    let digits: Option<Vec<u8>> = (text.bytes())
        .map(|byte| byte.is_ascii_digit().then(|| byte - b'0'))
        .collect();
    let mut out = Vec::new();
    match kind {
        Type::Ean13 | Type::UpcA => {
            let mut digits = digits?;
            if kind == Type::UpcA {
                digits.insert(0, 0);
            }
            let [first, left @ .., _] = digits.as_slice() else {
                return None;
            };
            let left = left.get(..6)?;
            let sets = *FIRST_DIGIT.get(usize::from(*first))?;
            ean_half(&mut out, left, Some(sets), 3)?;
            ean_half(&mut out, digits.get(7..13)?, None, 5)?;
            guard(&mut out, 3);
        }
        Type::Ean8 => {
            let digits = digits?;
            ean_half(&mut out, digits.get(..4)?, Some(0), 3)?;
            ean_half(&mut out, digits.get(4..8)?, None, 5)?;
            guard(&mut out, 3);
        }
        Type::UpcE => {
            let digits = digits?;
            let sets = *UPC_E_CHECK.get(usize::from(*digits.get(7)?))?;
            ean_half(&mut out, digits.get(1..7)?, Some(sets), 3)?;
            // The end guard, from a space.
            guard(&mut out, 6);
        }
        Type::Itf | Type::Itf14 => {
            let digits = digits?;
            if digits.is_empty() || !digits.len().is_multiple_of(2) {
                return None;
            }
            out.extend([false; 4].map(Element::two));
            for pair in digits.chunks(2) {
                let bars = *TWO_OF_FIVE.get(usize::from(*pair.first()?))?;
                let spaces = *TWO_OF_FIVE.get(usize::from(*pair.get(1)?))?;
                for place in (0..5).rev() {
                    out.push(Element::two(bars >> place & 1 == 1));
                    out.push(Element::two(spaces >> place & 1 == 1));
                }
            }
            out.extend([true, false, false].map(Element::two));
        }
        Type::Code39 => {
            let characters: Vec<char> = std::iter::once('*')
                .chain(text.chars())
                .chain(std::iter::once('*'))
                .collect();
            for (index, character) in characters.iter().enumerate() {
                if index > 0 {
                    out.push(Element {
                        gap: true,
                        ..Element::two(false)
                    });
                }
                let (bars, spaces) = (0u8..32)
                    .flat_map(|bars| (0u8..16).map(move |spaces| (bars, spaces)))
                    .find(|(bars, spaces)| code_39(*bars, *spaces) == Some(*character))?;
                for place in (0..5).rev() {
                    out.push(Element::two(bars >> place & 1 == 1));
                    if place > 0 {
                        out.push(Element::two(spaces >> (place - 1) & 1 == 1));
                    }
                }
            }
        }
        Type::Code128 | Type::Gs1_128 => code_128_elements(runs, &mut out)?,
        _ => return None,
    }
    Some(out)
}

/// Bars and spaces of one module each, `count` of them, the first a bar where the elements so far
/// end with a space.
fn guard(out: &mut Vec<Element>, count: usize) {
    out.extend(std::iter::repeat_n(Element::narrow(1.0), count));
}

/// A guard of `guard` elements, then the characters of `digits`: by `sets` (B as a one, the first
/// the highest bit) from a space, set C from a bar where `sets` is none.
fn ean_half(
    out: &mut Vec<Element>,
    digits: &[u8],
    sets: Option<u8>,
    guard_of: usize,
) -> Option<()> {
    guard(out, guard_of);
    let count = digits.len();
    for (index, digit) in digits.iter().enumerate() {
        let mut row = DIGITS.get(usize::from(*digit))?.map(f64::from);
        let b = sets.is_some_and(|sets| sets >> (count - 1 - index) & 1 == 1);
        if b {
            row.reverse();
        }
        // GS1 Table 5-10: set A's 1 and 2 have thinner bars, its 7 and 8 wider ones; sets B and C
        // the other way; a space by as much the other way.
        let thinner = match digit {
            1 | 2 => sets.is_some() && !b,
            7 | 8 => sets.is_none() || b,
            _ => {
                out.extend(row.map(Element::narrow));
                continue;
            }
        };
        let by = if thinner { -1.0 / 13.0 } else { 1.0 / 13.0 };
        for (place, modules) in row.into_iter().enumerate() {
            let bar = place % 2 == usize::from(sets.is_some());
            out.push(Element {
                adjust: if bar { by } else { -by },
                ..Element::narrow(modules)
            });
        }
    }
    Some(())
}

/// Code 128's characters by the runs of one line: each six runs the row of the table nearest by
/// their like edges, until Stop and its last bar.
fn code_128_elements(runs: &[f64], out: &mut Vec<Element>) -> Option<()> {
    let like = |row: &[f64; 6]| -> [f64; 4] {
        std::array::from_fn(|index| {
            (row.get(index).zip(row.get(index + 1))).map_or(0.0, |(one, next)| one + next)
        })
    };
    let mut at = 0;
    loop {
        let group: [f64; 6] = runs.get(at..at + 6)?.try_into().ok()?;
        let module = group.iter().sum::<f64>() / 11.0;
        let found = like(&group.map(|width| width / module));
        let (value, row) = CODE_128
            .iter()
            .enumerate()
            .map(|(value, row)| (value, row.map(f64::from)))
            .min_by(|(_, one), (_, other)| {
                let off = |row: &[f64; 6]| -> f64 {
                    (like(row).iter().zip(found))
                        .map(|(a, b)| (a - b).powi(2))
                        .sum()
                };
                off(one).total_cmp(&off(other))
            })?;
        out.extend(row.map(Element::narrow));
        at += 6;
        if value == 106 {
            out.push(Element::narrow(STOP_BAR));
            return Some(());
        }
    }
}

/// The places of the guard bars among the elements of EAN and UPC, which reach lower than the
/// others (GS1, 5.2.3.2); UPC-A's first and last characters' bars with them.
pub fn guard_bars(kind: Type) -> &'static [usize] {
    match kind {
        Type::Ean13 => &[0, 2, 28, 30, 56, 58],
        Type::UpcA => &[0, 2, 4, 6, 28, 30, 52, 54, 56, 58],
        Type::Ean8 => &[0, 2, 20, 22, 40, 42],
        Type::UpcE => &[0, 2, 28, 30, 32],
        _ => &[],
    }
}
