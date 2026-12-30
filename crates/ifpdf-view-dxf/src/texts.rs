//! The texts of a drawing: from the groups of an entity to runs of letters with their places, and the
//! lines under, over and through them.
//!

use std::collections::HashMap;

use ifpdf_view_shapes::model::Point;

use crate::letters::{CODES, HEIGHTS, MONO, SANS, SERIF};
use crate::names::{Page, escape, read};
use crate::pairs::Pair;
use crate::read::{Map, bounded};
use crate::{DxfError, Passes};

/// The units of the advances and the heights in the size of a font.
const UNITS: f64 = 2048.0;

/// The distance of two base lines over the height, "3-on-5".
const LEADING: f64 = 5.0 / 3.0;

/// The places of the lines under, over and through a text, and the gap between the rows of a stacked
/// one, over the height of its capitals.
const LINES: [f64; 3] = [-0.2, 1.2, 0.5];
const GAP: f64 = 0.4;

/// The braces kept of a text, one in another.
const BRACES: usize = 64;

/// The fonts of a drawing by their own names; every further one is [`OTHER`].
const FONTS: usize = 64;
const OTHER: &str = "other";
/// The bytes of a font's name in a PDF.
const FONT_NAME: usize = 127;

/// How far the `;` of a code with a number is looked for, and that of a stacked text, bytes: a text of
/// such codes alone, none with an end, is so read in a time that goes by its length.
const NUMBER: usize = 32;
const STACK: usize = 1024;

/// The letters the engine draws for a font that is not in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Letters {
    Sans,
    Serif,
    Mono,
}

impl Letters {
    /// By the name of the font, as [`Letters::flags`] tells the engine.
    pub(crate) fn of(font: &str) -> Letters {
        if font.starts_with("times") {
            Letters::Serif
        } else if font.starts_with("cour") {
            Letters::Mono
        } else {
            Letters::Sans
        }
    }

    /// `/Flags` of the font's descriptor (ISO 32000-2, 9.8.2): not symbolic, with serifs, of one width.
    #[cfg(feature = "guest")]
    pub(crate) fn flags(self) -> u32 {
        match self {
            Letters::Sans => 32,
            Letters::Serif => 34,
            Letters::Mono => 33,
        }
    }

    /// The ascent, the descent below the base line and the height of the capitals, for a size of 1.
    pub(crate) fn heights(self) -> [f64; 3] {
        let [sans, serif, mono] = HEIGHTS;
        let heights = match self {
            Letters::Sans => sans,
            Letters::Serif => serif,
            Letters::Mono => mono,
        };
        heights.map(|height| f64::from(height) / UNITS)
    }

    /// The advance of a character for a size of 1; none where there is no letter to show it.
    pub(crate) fn advance(self, character: char) -> Option<f64> {
        let code = u16::try_from(u32::from(character)).ok()?;
        let at = CODES.binary_search(&code).ok()?;
        let advance = match self {
            Letters::Sans => *SANS.get(at)?,
            Letters::Serif => *SERIF.get(at)?,
            Letters::Mono => MONO,
        };
        Some(f64::from(advance) / UNITS)
    }

    /// The corners of the box round letters, for a font of size 1: as long as they are, and from the
    /// descent to the ascent.
    #[cfg(feature = "guest")]
    pub(crate) fn corners(self, words: &Words) -> [Point; 4] {
        let [ascent, descent, _] = self.heights();
        let long: f64 = (words.string.chars())
            .map(|c| self.advance(c).unwrap_or(0.0) + words.spacing)
            .sum();
        [
            (0.0, -descent),
            (long, -descent),
            (long, ascent),
            (0.0, ascent),
        ]
        .map(|(x, y)| Point { x, y })
    }

    /// The width of a blank left for a character with no letter.
    fn blank(self) -> f64 {
        self.advance('n').unwrap_or(0.5)
    }
}

/// The names of the fonts, in the order they are met: lower case, without the extension of a file.
#[derive(Debug, Default)]
pub(crate) struct Fonts {
    pub(crate) names: Vec<String>,
    of: HashMap<String, usize>,
}

/// A font as a text asks for it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Face {
    /// Its place in [`Fonts::names`].
    font: usize,
    letters: Letters,
    /// Its height counts from the top of the accents, not of the capitals.
    true_type: bool,
}

impl Face {
    /// The size of the font for this height of a text.
    fn size(self, height: f64) -> f64 {
        let [ascent, _, capitals] = self.letters.heights();
        height / if self.true_type { ascent } else { capitals }
    }
}

impl Fonts {
    /// The font of this file's name; `named`: given by the name of a TrueType font.
    fn face(&mut self, file: &str, named: bool) -> Face {
        let name = file.rsplit(['/', '\\']).next().unwrap_or(file).trim();
        let mut name = name.to_lowercase();
        let extension = name.rsplit_once('.').map(|(_, extension)| extension);
        let outlines = extension.is_some_and(|e| ["ttf", "ttc", "otf"].contains(&e));
        if outlines || extension.is_some_and(|e| ["shx", "pfb"].contains(&e)) {
            name.truncate(name.len() - 4);
        }
        let end = (name.char_indices().map(|(at, c)| at + c.len_utf8()))
            .take_while(|end| *end <= FONT_NAME)
            .last();
        name.truncate(end.unwrap_or(0));
        if name.is_empty() || !self.of.contains_key(&name) && self.names.len() >= FONTS {
            name = OTHER.to_string();
        }
        let letters = Letters::of(&name);
        let font = *self.of.entry(name).or_insert_with_key(|name| {
            self.names.push(name.clone());
            self.names.len() - 1
        });
        Face {
            font,
            letters,
            true_type: named || outlines,
        }
    }
}

/// A text style of the drawing's table.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Style {
    /// The file of its font, or its own name.
    pub(crate) font: String,
    /// Not above 0: none is fixed.
    pub(crate) height: f64,
    pub(crate) width: f64,
    pub(crate) slant: f64,
}

/// Which entity a text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Text,
    Attribute,
    /// The empty form of an attribute in a block.
    Form,
    Many,
}

impl Kind {
    pub(crate) fn of(entity: &str) -> Option<Kind> {
        match entity {
            "TEXT" => Some(Kind::Text),
            "ATTRIB" => Some(Kind::Attribute),
            "ATTDEF" => Some(Kind::Form),
            "MTEXT" => Some(Kind::Many),
            _ => None,
        }
    }
}

/// The groups of a text as they are read. None refuses the drawing: one that is no number damages the
/// text alone.
#[derive(Debug, Default)]
pub(crate) struct Groups {
    bytes: Vec<u8>,
    ended: bool,
    damaged: bool,
    numbers: [Option<f64>; 9],
    /// Of 70 to 74.
    places: [i64; 5],
    style: Option<String>,
    /// The last of 11 and 50 is 11.
    vector: bool,
    /// The groups after its own subclasses are met.
    past: bool,
}

/// The codes of [`Groups::numbers`].
const NUMBERS: [i32; 9] = [10, 20, 11, 21, 40, 41, 44, 50, 51];

impl Groups {
    pub(crate) fn take(&mut self, kind: Kind, pair: &Pair, page: Option<Page>) {
        self.past |= pair.code == 101 || pair.is(100, "AcDbXrecord");
        if self.past {
            return;
        }
        match pair.code {
            1 => {
                if kind != Kind::Many {
                    self.bytes.clear();
                }
                self.bytes.extend(pair.whole());
                self.ended = true;
            }
            3 if kind == Kind::Many => {
                self.bytes.extend(pair.whole());
                self.ended = true;
            }
            7 => match bounded(read(pair.bytes(), page)) {
                Ok(name) => self.style = Some(name),
                Err(_) => self.damaged = true,
            },
            code @ 70..=74 => {
                let to = usize::try_from(code - 70).ok();
                match (to.and_then(|to| self.places.get_mut(to)), pair.int()) {
                    (Some(to), Ok(value)) => *to = value,
                    _ => self.damaged = true,
                }
            }
            code => {
                let at = NUMBERS.iter().position(|number| *number == code);
                if let Some(to) = at.and_then(|at| self.numbers.get_mut(at)) {
                    *to = pair.num().ok();
                    self.damaged |= to.is_none();
                    match code {
                        11 => self.vector = true,
                        50 => self.vector = false,
                        _ => {}
                    }
                }
            }
        }
    }

    pub(crate) fn text(self, kind: Kind, ext: [f64; 3], page: Option<Page>) -> Text {
        let [x, y, x2, y2, height, width, spacing, turn, slant] = self.numbers;
        let [flags, first, second, third, fourth] = self.places;
        let point = |x: Option<f64>, y: Option<f64>| Some(Point { x: x?, y: y? });
        let held = (self.ended && !self.damaged).then(|| point(x, y)).flatten();
        Text {
            kind,
            flags,
            held: held.map(|at| Held {
                string: read(&self.bytes, page),
                style: self.style,
                at,
                to: point(x2, y2),
                height: height.unwrap_or(0.0),
                width,
                spacing: spacing.unwrap_or(1.0),
                turn: turn.unwrap_or(0.0),
                vector: self.vector,
                slant: slant.unwrap_or(0.0),
                first,
                across: second,
                up: if kind == Kind::Attribute || kind == Kind::Form {
                    fourth
                } else {
                    third
                },
                ext,
            }),
        }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct Text {
    pub(crate) kind: Kind,
    /// Of group 70.
    pub(crate) flags: i64,
    /// None: damaged.
    pub(crate) held: Option<Held>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Held {
    /// With its codes.
    pub(crate) string: String,
    pub(crate) style: Option<String>,
    /// Groups 10 and 11.
    at: Point,
    to: Option<Point>,
    /// Group 40, and 41: the letters' width, or that of the box.
    height: f64,
    width: Option<f64>,
    spacing: f64,
    turn: f64,
    vector: bool,
    slant: f64,
    /// Groups 71 and 72, and 73, of an attribute 74.
    first: i64,
    across: i64,
    up: i64,
    pub(crate) ext: [f64; 3],
}

/// What a text shows, in the coordinates of its entity.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Laid {
    pub(crate) runs: Vec<Run>,
    pub(crate) lines: Vec<Ruled>,
    /// The characters with no letter.
    pub(crate) missing: usize,
}

/// Letters one after another in one font.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Run {
    /// The color number a code gives; none: that of the entity.
    pub(crate) color: Option<i64>,
    pub(crate) words: Words,
}

/// Letters with their place.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Words {
    pub(crate) font: usize,
    pub(crate) string: String,
    /// More space after each letter, for a size of 1.
    pub(crate) spacing: f64,
    /// From a font of size 1 at its base line's beginning.
    pub(crate) map: Map,
}

/// A line under, over or through letters, or between two rows.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Ruled {
    pub(crate) color: Option<i64>,
    pub(crate) ends: [Point; 2],
}

impl Laid {
    fn moved(mut self, by: &Map) -> Laid {
        for run in &mut self.runs {
            run.words.map = by.after(&run.words.map);
        }
        for line in &mut self.lines {
            line.ends = line.ends.map(|end| by.apply(end));
        }
        self
    }
}

/// How letters look at a place of a text.
#[derive(Debug, Clone, PartialEq)]
struct Look {
    face: Face,
    height: f64,
    width: f64,
    slant: f64,
    /// The space between the letters over the usual one.
    apart: f64,
    color: Option<i64>,
    /// Lower letters beside higher ones: 0 on the base line, 1 in the middle, 2 at the top.
    align: i64,
    /// Lines under, over and through.
    lines: [bool; 3],
}

impl Look {
    fn size(&self) -> f64 {
        self.face.size(self.height)
    }

    fn capitals(&self) -> f64 {
        let [_, _, capitals] = self.face.letters.heights();
        self.size() * capitals
    }

    /// The space added after each letter, for a size of 1. The reference gives a factor and not of
    /// what: taken is the width of an `n`.
    fn spacing(&self) -> f64 {
        (self.apart - 1.0) * self.face.letters.blank()
    }

    fn advance(&self, character: char) -> f64 {
        let letters = self.face.letters;
        let own = letters.advance(character).unwrap_or(letters.blank());
        (own + self.spacing()) * self.size() * self.width
    }
}

/// How far letters slanted by so many degrees lean to the right for each step up.
fn slant(degrees: f64) -> f64 {
    if degrees.abs() <= 85.0 {
        degrees.to_radians().tan()
    } else {
        0.0
    }
}

fn above_zero(value: f64) -> Option<f64> {
    (value > 0.0).then_some(value)
}

/// What stands at a place of a text.
#[derive(Debug, Clone, PartialEq)]
enum Sign {
    Letter(char),
    /// One where a line may break.
    Blank,
    /// Two rows, and whether with a line between them.
    Stack(Box<[Vec<char>; 2]>, bool),
    Break,
}

/// The signs of a text, each with the number of its look.
struct Signs {
    looks: Vec<Look>,
    signs: Vec<(Sign, usize)>,
}

impl Signs {
    fn new(look: Look) -> Signs {
        Signs {
            looks: vec![look],
            signs: Vec::new(),
        }
    }

    fn put(&mut self, sign: Sign) {
        self.signs.push((sign, self.looks.len() - 1));
    }

    fn character(&mut self, character: char) {
        match character {
            ' ' => self.put(Sign::Blank),
            _ => self.put(Sign::Letter(character)),
        }
    }

    fn look(&mut self, change: impl FnOnce(&mut Look)) {
        if let Some(mut look) = self.looks.last().cloned() {
            change(&mut look);
            self.looks.push(look);
        }
    }

    /// Turns the lines of this place in [`Look::lines`] on or off.
    fn lines(&mut self, place: usize, on: Option<bool>) {
        self.look(|look| {
            if let Some(line) = look.lines.get_mut(place) {
                *line = on.unwrap_or(!*line);
            }
        });
    }

    fn look_of(&self, at: usize) -> Option<&Look> {
        self.looks.get(at)
    }

    fn advance(&self, (sign, look): &(Sign, usize)) -> f64 {
        let Some(look) = self.look_of(*look) else {
            return 0.0;
        };
        match sign {
            Sign::Letter(character) => look.advance(*character),
            Sign::Blank => look.advance(' '),
            Sign::Stack(rows, _) => rows
                .iter()
                .map(|row| row.iter().map(|c| look.advance(*c)).sum::<f64>())
                .fold(0.0, f64::max),
            Sign::Break => 0.0,
        }
    }
}

/// What is at the start of a text that a text of one line and one of many have alike.
enum Code {
    Character(char),
    /// A sign that shows nothing anywhere.
    Nothing,
    /// Lines on or off, by the place in [`Look::lines`].
    Lines(usize),
}

/// The character as it is shown: the signs of the diameter by the letter all fonts have, a control
/// character as a blank.
fn shown(character: char) -> Code {
    match character {
        '\u{2205}' | '\u{2300}' => Code::Character('\u{D8}'),
        '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}' | '\u{FEFF}' => {
            Code::Nothing
        }
        control if control.is_control() => Code::Character(' '),
        other => Code::Character(other),
    }
}

/// The code or the character `text` starts with, and the rest.
fn first(text: &str) -> Option<(Code, &str)> {
    let mut characters = text.chars();
    let character = characters.next()?;
    let rest = characters.as_str();
    let found = match character {
        '\\' => escape(rest).map(|(character, rest)| (shown(character), rest)),
        '%' => rest.strip_prefix('%').and_then(percent),
        '^' => {
            let next = characters.next();
            match next {
                Some(' ') => Some((Code::Character('^'), characters.as_str())),
                Some(letter) if letter.is_ascii_alphabetic() => {
                    Some((Code::Character(' '), characters.as_str()))
                }
                _ => None,
            }
        }
        _ => None,
    };
    Some(found.unwrap_or((shown(character), rest)))
}

/// What stands after `%%`; none: it stays as written.
fn percent(text: &str) -> Option<(Code, &str)> {
    let mut characters = text.chars();
    let code = match characters.next()?.to_ascii_lowercase() {
        'c' => Code::Character('\u{D8}'),
        'd' => Code::Character('\u{B0}'),
        'p' => Code::Character('\u{B1}'),
        '%' => Code::Character('%'),
        'u' => Code::Lines(0),
        'o' => Code::Lines(1),
        'k' => Code::Lines(2),
        _ => {
            let (digits, rest) = text.split_at_checked(3)?;
            let digits =
                Some(digits).filter(|digits| digits.bytes().all(|b| b.is_ascii_digit()))?;
            return Some((shown(char::from_u32(digits.parse().ok()?)?), rest));
        }
    };
    Some((code, characters.as_str()))
}

impl Held {
    /// The look a text begins with; none where it has no height.
    fn look(
        &self,
        style: Option<&Style>,
        width: f64,
        slanted: f64,
        fonts: &mut Fonts,
    ) -> Option<Look> {
        let height = above_zero(self.height).or_else(|| above_zero(style?.height))?;
        let font = style.map_or(self.style.as_deref().unwrap_or("standard"), |style| {
            &style.font
        });
        Some(Look {
            face: fonts.face(font, false),
            height,
            width: above_zero(width).unwrap_or(1.0),
            slant: slant(slanted),
            apart: 1.0,
            color: None,
            align: 0,
            lines: [false; 3],
        })
    }

    /// The letters of a text of this kind in `style`, no more than `most`; none where it has no height
    /// or no direction.
    pub(crate) fn laid(
        &self,
        kind: Kind,
        style: Option<&Style>,
        fonts: &mut Fonts,
        most: usize,
        passes: &Passes,
    ) -> Result<Option<Laid>, DxfError> {
        let pen = Pen {
            laid: Laid::default(),
            open: [None; 3],
            at: None,
            letters: 0,
            most,
            passes,
        };
        match kind {
            Kind::Many => {
                let (width, slant) = style.map_or((1.0, 0.0), |style| (style.width, style.slant));
                let Some(look) = self.look(style, width, slant, fonts) else {
                    return Ok(None);
                };
                self.many(look, fonts, pen)
            }
            Kind::Text | Kind::Attribute | Kind::Form => {
                let width = self.width.unwrap_or(1.0);
                let Some(look) = self.look(style, width, self.slant, fonts) else {
                    return Ok(None);
                };
                self.one(look, pen).map(Some)
            }
        }
    }


    fn one(&self, look: Look, mut pen: Pen) -> Result<Laid, DxfError> {
        let mut signs = Signs::new(look.clone());
        let mut rest = self.string.as_str();
        while let Some((code, after)) = first(rest) {
            pen.passes.going()?;
            rest = after;
            match code {
                Code::Character(character) => signs.character(character),
                Code::Nothing => {}
                Code::Lines(place) => signs.lines(place, None),
            }
        }
        let long: f64 = signs.signs.iter().map(|sign| signs.advance(sign)).sum();
        let placed = self.to.filter(|_| (self.across, self.up) != (0, 0));
        let capitals = look.capitals();
        let [_, descent, _] = look.face.letters.heights();
        let (mut at, mut turn, mut by) = (self.at, self.turn.to_radians(), [0.0, 0.0]);
        if let Some(to) = placed {
            let way = [to.x - at.x, to.y - at.y];
            let span = way[0].hypot(way[1]);
            if matches!(self.across, 3 | 5) {
                if span > 0.0 && long > 0.0 {
                    turn = way[1].atan2(way[0]);
                    for look in &mut signs.looks {
                        look.width *= span / long;
                    }
                }
            } else {
                at = to;
                by[0] = match self.across {
                    1 | 4 => -long / 2.0,
                    2 => -long,
                    _ => 0.0,
                };
                by[1] = match (self.across, self.up) {
                    (4, _) | (_, 2) => -capitals / 2.0,
                    (_, 1) => look.size() * descent,
                    (_, 3) => -capitals,
                    _ => 0.0,
                };
            }
        }
        pen.row(&signs, 0..signs.signs.len(), by, None)?;
        let mirrored = |bit: i64| if self.first & bit != 0 { -1.0 } else { 1.0 };
        let (x, y) = (mirrored(2), mirrored(4));
        let (sin, cos) = turn.sin_cos();
        Ok(pen.laid.moved(&Map {
            a: cos * x,
            b: sin * x,
            c: -sin * y,
            d: cos * y,
            e: at.x,
            f: at.y,
        }))
    }


    fn many(&self, look: Look, fonts: &mut Fonts, mut pen: Pen) -> Result<Option<Laid>, DxfError> {
        let [x, y] = match (self.vector, self.to) {
            (true, Some(to)) => [to.x, to.y],
            (true, None) => return Ok(None),
            (false, _) => {
                let (sin, cos) = self.turn.to_radians().sin_cos();
                [cos, sin]
            }
        };
        let far = x.hypot(y);
        if !(far > 0.0 && far.is_finite()) {
            return Ok(None);
        }
        let [x, y] = [x / far, y / far];
        let height = look.height;
        let signs = coded(&self.string, look, fonts, pen.passes)?;
        let rows = rows(&signs, self.width.and_then(above_zero), pen.passes)?;
        // The base lines, from that of the first row down.
        let spacing = above_zero(self.spacing).unwrap_or(1.0);
        let mut base = Vec::with_capacity(rows.len());
        let mut at = 0.0;
        for row in &rows {
            if !base.is_empty() {
                let height = if self.up == 2 { height } else { row.height };
                at -= height * LEADING * spacing;
            }
            base.push(at);
        }
        let top = rows.first().map_or(0.0, |row| row.capitals);
        let place = if (1..=9).contains(&self.first) {
            self.first - 1
        } else {
            0
        };
        let up = match place / 3 {
            0 => -top,
            1 => -(top + at) / 2.0,
            _ => -at,
        };
        // The rows stand in the box as the box stands on the point, so its width falls out.
        let across = (place % 3) as f64 / 2.0;
        for (row, base) in rows.iter().zip(base) {
            pen.row(
                &signs,
                row.signs.clone(),
                [-row.long * across, base + up],
                Some(row.capitals),
            )?;
        }
        let over = if self.ext[2] < 0.0 { -1.0 } else { 1.0 };
        Ok(Some(pen.laid.moved(&Map {
            a: x,
            b: y,
            c: -y * over,
            d: x * over,
            e: self.at.x,
            f: self.at.y,
        })))
    }
}

/// The signs of a text of many lines.
fn coded(text: &str, look: Look, fonts: &mut Fonts, passes: &Passes) -> Result<Signs, DxfError> {
    let mut signs = Signs::new(look);
    let mut braces: Vec<Look> = Vec::new();
    // The braces passed over.
    let mut deeper = 0_usize;
    let mut rest = text;
    while let Some((code, after)) = first(rest) {
        passes.going()?;
        let mut characters = rest.chars();
        let (character, next) = (characters.next(), characters.as_str());
        match character {
            Some('\\') => {
                if let Some(after) = command(next, &mut signs, fonts) {
                    rest = after;
                    continue;
                }
            }
            Some('^') if next.starts_with('J') => {
                signs.put(Sign::Break);
                rest = after;
                continue;
            }
            Some('{') => {
                match signs.looks.last() {
                    Some(look) if braces.len() < BRACES => braces.push(look.clone()),
                    _ => deeper += 1,
                }
                rest = next;
                continue;
            }
            Some('}') => {
                if deeper > 0 {
                    deeper -= 1;
                } else if let Some(look) = braces.pop() {
                    signs.looks.push(look);
                }
                rest = next;
                continue;
            }
            _ => {}
        }
        rest = after;
        match code {
            Code::Character(character) => signs.character(character),
            Code::Nothing => {}
            Code::Lines(place) => signs.lines(place, None),
        }
    }
    Ok(signs)
}

/// Does what the code `text`, which stood after `\`, starts with, and gives the rest; none: it is no
/// code of a text of many lines, or it stays as written.
fn command<'a>(text: &'a str, signs: &mut Signs, fonts: &mut Fonts) -> Option<&'a str> {
    let mut characters = text.chars();
    let code = characters.next()?;
    let rest = characters.as_str();
    let number = || -> Option<(f64, &'a str)> {
        let (value, rest) = up_to_end(rest, NUMBER)?;
        let value: f64 = value.trim().parse().ok()?;
        value.is_finite().then_some((value, rest))
    };
    match code {
        'P' => signs.put(Sign::Break),
        '~' => signs.put(Sign::Letter('\u{A0}')),
        '\\' | '{' | '}' => signs.put(Sign::Letter(code)),
        'L' => signs.lines(0, Some(true)),
        'l' => signs.lines(0, Some(false)),
        'O' => signs.lines(1, Some(true)),
        'o' => signs.lines(1, Some(false)),
        'K' => signs.lines(2, Some(true)),
        'k' => signs.lines(2, Some(false)),
        'C' => {
            let (value, rest) = up_to_end(rest, NUMBER)?;
            let value = value
                .trim()
                .parse()
                .ok()
                .filter(|n| (0..=256).contains(n))?;
            signs.look(|look| look.color = Some(value));
            return Some(rest);
        }
        'A' => {
            let (value, rest) = up_to_end(rest, NUMBER)?;
            let value = value.trim().parse().ok().filter(|n| (0..=2).contains(n))?;
            signs.look(|look| look.align = value);
            return Some(rest);
        }
        'H' => {
            let (value, rest) = up_to_end(rest, NUMBER)?;
            let times = value.trim().strip_suffix(['x', 'X']);
            let value: f64 = times.unwrap_or(value).trim().parse().ok()?;
            let present = signs.looks.last()?.height;
            let height = if times.is_some() {
                value * present
            } else {
                value
            };
            above_zero(height).filter(|height| height.is_finite())?;
            signs.look(|look| look.height = height);
            return Some(rest);
        }
        'W' => {
            let (value, rest) = number()?;
            let value = above_zero(value)?;
            signs.look(|look| look.width = value);
            return Some(rest);
        }
        'Q' => {
            let (value, rest) = number()?;
            signs.look(|look| look.slant = slant(value));
            return Some(rest);
        }
        'T' => {
            let (value, rest) = number()?;
            let value = above_zero(value)?;
            signs.look(|look| look.apart = value);
            return Some(rest);
        }
        'F' | 'f' => {
            let (name, rest) = up_to_end(rest, STACK)?;
            let name = name
                .split('|')
                .next()
                .filter(|name| !name.trim().is_empty())?;
            let face = fonts.face(name, code == 'f');
            signs.look(|look| look.face = face);
            return Some(rest);
        }
        'p' | 'c' => return up_to_end(rest, STACK).map(|(_, rest)| rest),
        'S' => return stacked(rest, signs),
        _ => return None,
    }
    Some(rest)
}

/// `text` up to its first `;`, looked for in no more than `most` bytes, and what stands after it.
fn up_to_end(text: &str, most: usize) -> Option<(&str, &str)> {
    let at = text.bytes().take(most).position(|byte| byte == b';')?;
    let (value, rest) = text.split_at_checked(at)?;
    Some((value, rest.strip_prefix(';')?))
}

/// The rows of `\S`: the first `^`, `/` or `#` parts them, and `\` before a sign takes it as it is.
fn stacked<'a>(text: &'a str, signs: &mut Signs) -> Option<&'a str> {
    let mut rows = [Vec::new(), Vec::new()];
    let mut parted = None;
    let mut rest = text;
    loop {
        if text.len() - rest.len() > STACK {
            return None;
        }
        let mut characters = rest.chars();
        let (character, after) = (characters.next()?, characters.as_str());
        let [upper, lower] = &mut rows;
        let row = if parted.is_some() { lower } else { upper };
        rest = match character {
            ';' => {
                rest = after;
                break;
            }
            '^' | '/' | '#' if parted.is_none() => {
                parted = Some(character);
                // A caret is written with a blank after it.
                match character {
                    '^' => after.strip_prefix(' ').unwrap_or(after),
                    _ => after,
                }
            }
            '\\' if escape(after).is_none() => {
                row.push(characters.next()?);
                characters.as_str()
            }
            _ => {
                let (code, after) = first(rest)?;
                match code {
                    Code::Character(character) => row.push(character),
                    Code::Nothing | Code::Lines(_) => {}
                }
                after
            }
        };
    }
    match parted {
        Some(sign @ ('^' | '/')) => signs.put(Sign::Stack(Box::new(rows), sign == '/')),
        _ => {
            let [upper, lower] = rows;
            let slash = parted.map(|_| '/');
            for character in upper.into_iter().chain(slash).chain(lower) {
                signs.put(Sign::Letter(character));
            }
        }
    }
    Some(rest)
}

/// A line of a text of many.
struct Row {
    signs: std::ops::Range<usize>,
    long: f64,
    /// Of the greatest letters in it: the height of the text, and of its capitals.
    height: f64,
    capitals: f64,
}

/// The lines, broken where the text says and at blanks where it would be wider than `width`.
fn rows(signs: &Signs, width: Option<f64>, passes: &Passes) -> Result<Vec<Row>, DxfError> {
    let mut out = Vec::new();
    let mut row = |range: std::ops::Range<usize>, long: f64, after: usize| {
        // An empty line is as high as a letter in it would be.
        let looks = signs.signs.get(range.clone()).unwrap_or_default();
        let empty = signs
            .signs
            .get(after)
            .map_or(signs.looks.len() - 1, |(_, look)| *look);
        let empty = range.is_empty().then_some(empty);
        let looks =
            (looks.iter().map(|(_, look)| *look).chain(empty)).filter_map(|at| signs.look_of(at));
        let (mut height, mut capitals) = (0.0_f64, 0.0_f64);
        for look in looks {
            height = height.max(look.height);
            capitals = capitals.max(look.capitals());
        }
        out.push(Row {
            signs: range,
            long,
            height,
            capitals,
        });
    };
    let (mut start, mut at) = (0, 0);
    // The end of the last word, and the width to it and to here.
    let (mut end, mut ended, mut x) = (0, 0.0, 0.0);
    loop {
        // A word with the blanks before it.
        let (mut blanks, mut word) = (0.0, 0.0);
        let mut begin = at;
        while let Some(sign @ (Sign::Blank, _)) = signs.signs.get(begin) {
            passes.going()?;
            blanks += signs.advance(sign);
            begin += 1;
        }
        at = begin;
        while let Some(sign) = signs
            .signs
            .get(at)
            .filter(|(sign, _)| !matches!(sign, Sign::Blank | Sign::Break))
        {
            passes.going()?;
            word += signs.advance(sign);
            at += 1;
        }
        let long = x + blanks + word;
        // Within a billionth, for a box made as wide as its text.
        if end > start && at > begin && width.is_some_and(|width| long > width * (1.0 + 1.0e-9)) {
            row(start..end, ended, end);
            (start, x) = (begin, word);
        } else {
            x = long;
        }
        (end, ended) = (at, x);
        match signs.signs.get(at) {
            Some((Sign::Break, _)) => {
                row(start..end, ended, at);
                at += 1;
                (start, end, ended, x) = (at, at, 0.0, 0.0);
            }
            Some(_) => {}
            None => {
                row(start..end, ended, at);
                return Ok(out);
            }
        }
    }
}

/// Puts signs down one after another.
struct Pen<'a> {
    laid: Laid,
    /// The lines under, over and through that go on, by their places in [`Laid::lines`].
    open: [Option<usize>; 3],
    /// The look, the base line and the end of the last run, where it goes on.
    at: Option<(usize, f64)>,
    letters: usize,
    most: usize,
    passes: &'a Passes,
}

impl Pen<'_> {
    /// These signs from `x` on the base line `y`; `capitals`: of the greatest letters of the row.
    fn row(
        &mut self,
        signs: &Signs,
        range: std::ops::Range<usize>,
        [mut x, y]: [f64; 2],
        capitals: Option<f64>,
    ) -> Result<(), DxfError> {
        self.at = None;
        self.open = [None; 3];
        for sign in signs.signs.get(range).unwrap_or_default() {
            let Some(look) = signs.look_of(sign.1) else {
                continue;
            };
            let own = look.capitals();
            let y = y + match look.align {
                0 => 0.0,
                align => (capitals.unwrap_or(own) - own) * align as f64 / 2.0,
            };
            let end = x + signs.advance(sign);
            match &sign.0 {
                Sign::Letter(character) => self.letter(*character, (sign.1, look), [x, y])?,
                Sign::Blank => self.letter(' ', (sign.1, look), [x, y])?,
                Sign::Stack(rows, ruled) => {
                    let ups = [(1.0 + GAP) / 2.0, -(1.0 + GAP) / 2.0].map(|up| y + up * own);
                    for (row, y) in rows.iter().zip(ups) {
                        let long: f64 = row.iter().map(|c| look.advance(*c)).sum();
                        let mut x = (x + end - long) / 2.0;
                        self.at = None;
                        for character in row {
                            self.letter(*character, (sign.1, look), [x, y])?;
                            x += look.advance(*character);
                        }
                    }
                    self.at = None;
                    if *ruled {
                        let ends = [x, end].map(|x| Point {
                            x,
                            y: y + own / 2.0,
                        });
                        let color = look.color;
                        self.laid.lines.push(Ruled { color, ends });
                    }
                }
                Sign::Break => {}
            }
            for ((open, on), up) in self.open.iter_mut().zip(look.lines).zip(LINES) {
                if !on {
                    *open = None;
                    continue;
                }
                let y = y + up * own;
                let last = open.and_then(|at| self.laid.lines.get_mut(at));
                match last.filter(|line| line.ends[1].y == y && line.color == look.color) {
                    Some(line) => line.ends[1].x = end,
                    None => {
                        *open = Some(self.laid.lines.len());
                        self.laid.lines.push(Ruled {
                            color: look.color,
                            ends: [x, end].map(|x| Point { x, y }),
                        });
                    }
                }
            }
            x = end;
        }
        Ok(())
    }

    fn letter(
        &mut self,
        character: char,
        (number, look): (usize, &Look),
        [x, y]: [f64; 2],
    ) -> Result<(), DxfError> {
        self.passes.going()?;
        if look.face.letters.advance(character).is_none() {
            self.laid.missing += 1;
            self.at = None;
            return Ok(());
        }
        self.letters += 1;
        if self.letters > self.most {
            return Err(DxfError::TooLarge);
        }
        if self.at == Some((number, y))
            && let Some(run) = self.laid.runs.last_mut()
        {
            run.words.string.push(character);
            return Ok(());
        }
        self.at = Some((number, y));
        let size = look.size();
        self.laid.runs.push(Run {
            color: look.color,
            words: Words {
                font: look.face.font,
                string: character.to_string(),
                spacing: look.spacing(),
                map: Map {
                    a: size * look.width,
                    b: 0.0,
                    c: size * look.slant,
                    d: size,
                    e: x,
                    f: y,
                },
            },
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::aside::Thing;
    use crate::{DxfDrawing, read_dxf};

    /// Of Sans, in units of 1/2048 of the size: the advances of an `H`, a blank and an `n`, the
    /// ascent, the descent and the capitals. A text of the
    /// height of the capitals has so the size 2048, and its places are these numbers.
    const H: f64 = 1479.0;
    const BLANK: f64 = 569.0;
    const N: f64 = 1139.0;
    const ASCENT: f64 = 1854.0;
    const DESCENT: f64 = 434.0;
    const CAPITALS: f64 = 1409.0;

    /// The drawing of a header, styles, blocks and entities, written `code value` a line; `_` is a
    /// blank, so that one may end a value.
    fn drawn([header, styles, blocks, entities]: [&str; 4]) -> DxfDrawing {
        let section =
            |name: &str, inside: &str| format!("0 SECTION\n2 {name}\n{inside}\n0 ENDSEC\n");
        let text = section("HEADER", header)
            + &section("TABLES", styles)
            + &section("BLOCKS", blocks)
            + &section("ENTITIES", entities)
            + "0 EOF\n";
        let pairs: String = (text.lines().filter(|line| !line.trim().is_empty()))
            .map(|line| {
                let (code, value) = line.trim().split_once(' ').expect("a code and its value");
                format!("{code}\r\n{}\r\n", value.replace('_', " "))
            })
            .collect();
        read_dxf(pairs.as_bytes()).expect("a drawing")
    }

    /// The runs of letters of a drawing: the string, the color, the map.
    fn runs(drawing: &DxfDrawing) -> Vec<(String, Option<crate::Color>, [f64; 6])> {
        (drawing.aside.things.iter())
            .filter_map(|(_, thing)| match thing {
                Thing::Words(shown, words) => {
                    let m = words.map;
                    Some((
                        words.string.clone(),
                        shown.color,
                        [m.a, m.b, m.c, m.d, m.e, m.f],
                    ))
                }
                Thing::Line(_) | Thing::Solid(..) => None,
            })
            .collect()
    }

    /// The ends of its lines.
    fn ruled(drawing: &DxfDrawing) -> Vec<[f64; 4]> {
        (drawing.aside.things.iter())
            .filter_map(|(_, thing)| match thing {
                Thing::Line(path) => match path.steps.as_slice() {
                    [crate::Step::Line(end)] => Some([path.start.x, path.start.y, end.x, end.y]),
                    _ => None,
                },
                Thing::Words(..) | Thing::Solid(..) => None,
            })
            .collect()
    }

    #[track_caller]
    fn near<const N: usize>(found: [f64; N], expected: [f64; N], of: &str) {
        let same = found
            .iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() < 1.0e-6);
        assert!(same, "{of}: {found:?} for {expected:?}");
    }

    const STYLES: &str = "0 STYLE\n2 STANDARD\n3 txt.shx\n0 STYLE\n2 Outlines\n3 Arial.TTF
        0 STYLE\n2 Fixed\n3 txt\n40 1409";

    /// `HH`: its left end and base line for each way to place it, with the turn, the slant, the width
    /// and the mirrors about its point, and the size by the capitals or, of a TrueType font, by the
    /// ascent.
    #[test]
    fn a_text_stands_on_its_point() {
        // The groups; the map of the letters.
        const S: f64 = 2048.0;
        let upright = |x: f64, y: f64| [S, 0.0, 0.0, S, x, y];
        let far = CAPITALS / 2.0;
        let tall = S * ASCENT / CAPITALS;
        let cases: Vec<(&str, [f64; 6])> = vec![
            ("", upright(100.0, 200.0)),
            ("72 1", upright(5000.0 - H, 6000.0)),
            ("72 2", upright(5000.0 - 2.0 * H, 6000.0)),
            ("72 4", upright(5000.0 - H, 6000.0 - far)),
            ("73 1", upright(5000.0, 6000.0 + DESCENT)),
            ("73 2", upright(5000.0, 6000.0 - far)),
            ("72 1\n73 3", upright(5000.0 - H, 6000.0 - CAPITALS)),
            // Twice as long as it is, along the line.
            (
                "72 3\n11 6016\n21 200",
                [2.0 * S, 0.0, 0.0, S, 100.0, 200.0],
            ),
            ("72 5\n11 100\n21 3158", [0.0, S, -S, 0.0, 100.0, 200.0]),
            ("72 2\n50 90", [0.0, S, -S, 0.0, 5000.0, 6000.0 - 2.0 * H]),
            ("51 45\n50 90", [0.0, S, -S, S, 100.0, 200.0]),
            ("51 88", upright(100.0, 200.0)),
            (
                "72 2\n41 2",
                [2.0 * S, 0.0, 0.0, S, 5000.0 - 4.0 * H, 6000.0],
            ),
            ("72 2\n71 2", [-S, 0.0, 0.0, S, 5000.0 + 2.0 * H, 6000.0]),
            ("73 3\n71 4", [S, 0.0, 0.0, -S, 5000.0, 6000.0 + CAPITALS]),
            ("230 -1", [-S, 0.0, 0.0, S, -100.0, 200.0]),
            ("7 fixed\n40 0", upright(100.0, 200.0)),
            (
                "73 3\n40 1854\n7 outlines",
                upright(5000.0, 6000.0 - CAPITALS),
            ),
            ("40 1854", [tall, 0.0, 0.0, tall, 100.0, 200.0]),
        ];
        let text = |more: &str| {
            format!("0 TEXT\n8 0\n1 HH\n10 100\n20 200\n11 5000\n21 6000\n40 1409\n{more}\n")
        };
        for (more, expected) in cases {
            let found = runs(&drawn(["", STYLES, "", &text(more)]));
            assert_eq!(found.len(), 1, "{more}");
            near(found[0].2, expected, more);
        }
        let lone = "0 TEXT\n8 0\n1 HH\n10 100\n20 200\n40 1409\n72 2";
        near(
            runs(&drawn(["", "", "", lone]))[0].2,
            upright(100.0, 200.0),
            "no 11",
        );
        let block = "0 BLOCK\n2 B\n".to_string() + &text("50 90") + "0 ENDBLK";
        let mirrored = drawn(["", "", &block, "0 INSERT\n8 0\n2 B\n41 -1"]);
        near(
            runs(&mirrored)[0].2,
            [0.0, S, S, 0.0, -100.0, 200.0],
            "in a mirrored block",
        );

        // The codes, a control character, a sign no font has, one that shows nothing.
        let codes = "0 TEXT\n8 0\n10 0\n20 0\n40 1409
            1 H%%C%%d%%p%%%%%072%%uH_%%U\\U+0416^_^IH%%z\u{2300}\u{200B}\u{6F22}H";
        let drawing = drawn(["", "", "", codes]);
        let strings: Vec<String> = runs(&drawing)
            .into_iter()
            .map(|(string, ..)| string)
            .collect();
        assert_eq!(
            strings,
            ["H\u{D8}\u{B0}\u{B1}%H", "H ", "\u{416}^ H%%z\u{D8}", "H"]
        );
        let found = ruled(&drawing);
        assert_eq!(found.len(), 1);
        assert!((found[0][2] - found[0][0] - H - BLANK).abs() < 1.0e-6 && found[0][1] < 0.0);
        assert_eq!(drawing.aside.missing, 1);

        // An attribute, and the fields after its own.
        let attribute = |more: &str| {
            "0 INSERT\n8 0\n2 B\n66 1\n0 ATTRIB\n8 0\n100 AcDbText\n10 100\n20 200\n40 1409\n1 HH
             100 AcDbAttribute\n2 TAG\n73 9\n"
                .to_string()
                + more
                + "\n0 SEQEND\n8 0"
        };
        let shown = |header: &str, more: &str| runs(&drawn([header, "", "", &attribute(more)]));
        let past = "70 0\n100 AcDbXrecord\n10 7\n20 7\n40 7\n1 X";
        near(
            shown("", past)[0].2,
            upright(100.0, 200.0),
            "after its own fields",
        );
        assert_eq!(shown("", past)[0].0, "HH");
        near(
            shown("", "74 2\n11 5000\n21 6000")[0].2,
            upright(5000.0, 6000.0 - far),
            "74",
        );
        let mode = |mode: i32| format!("9 $ATTMODE\n70 {mode}");
        for (header, flags, count) in [("", 1, 0), (&mode(2), 1, 1), (&mode(0), 0, 0)] {
            let found = shown(header, &format!("70 {flags}"));
            assert_eq!(found.len(), count, "{header} {flags}");
        }
        // The form of an attribute: a constant one alone, and that in a block.
        let form = |flags: i32| {
            format!("0 ATTDEF\n8 0\n10 0\n20 0\n40 1409\n1 F{flags}\n2 T\n3 Prompt\n70 {flags}\n")
        };
        let block = format!("0 BLOCK\n2 B\n{}{}0 ENDBLK", form(0), form(2));
        let drawing = drawn(["", "", &block, &(form(2) + "0 INSERT\n8 0\n2 B")]);
        assert_eq!(runs(&drawing).len(), 1);
        assert_eq!(runs(&drawing)[0].0, "F2");
        assert_eq!((drawing.aside.forms, drawing.aside.left_out), (1, 0));
    }

    /// Texts of many lines: the strings with their left ends and base lines from the point of the
    /// text, then what each code changes.
    #[test]
    fn a_text_of_many_lines_is_laid() {
        const STEP: f64 = CAPITALS * 5.0 / 3.0;
        let text = |more: &str| {
            drawn([
                "",
                STYLES,
                "",
                &format!("0 MTEXT\n8 0\n62 3\n10 0\n20 0\n40 1409\n{more}"),
            ])
        };
        let two = |up: f64, step: f64| [up, up - step];
        // The groups of the text, and each string with its place.
        type Case = (&'static str, Vec<(&'static str, f64, f64)>);
        let cases: Vec<Case> = vec![
            // A code cut between two chunks, and a blank at the end of one.
            (
                "3 HH\\\n3 PH_\n1 H",
                vec![("HH", 0.0, -CAPITALS), ("H H", 0.0, -CAPITALS - STEP)],
            ),
            // As wide as `HH H` is.
            (
                "41 5006\n1 HH_H_HHHH_H",
                vec![
                    ("HH H", 0.0, -CAPITALS),
                    ("HHHH", 0.0, -CAPITALS - STEP),
                    ("H", 0.0, -CAPITALS - 2.0 * STEP),
                ],
            ),
            ("71 1\n1 HH^JH", {
                let [a, b] = two(-CAPITALS, STEP);
                vec![("HH", 0.0, a), ("H", 0.0, b)]
            }),
            ("71 5\n1 HH\\PH", {
                let [a, b] = two((STEP - CAPITALS) / 2.0, STEP);
                vec![("HH", -H, a), ("H", -H / 2.0, b)]
            }),
            ("71 9\n41 9000\n1 HH\\PH", {
                let [a, b] = two(STEP, STEP);
                vec![("HH", -2.0 * H, a), ("H", -H, b)]
            }),
            ("44 2\n1 H\\PH", {
                let [a, b] = two(-CAPITALS, 2.0 * STEP);
                vec![("H", 0.0, a), ("H", 0.0, b)]
            }),
            ("73 1\n1 H\\P\\H2x;H", {
                let [a, b] = two(-CAPITALS, 2.0 * STEP);
                vec![("H", 0.0, a), ("H", 0.0, b)]
            }),
            ("73 2\n1 H\\P\\H2818;H", {
                let [a, b] = two(-CAPITALS, STEP);
                vec![("H", 0.0, a), ("H", 0.0, b)]
            }),
        ];
        for (more, expected) in cases {
            let found = runs(&text(more));
            let strings: Vec<&str> = found.iter().map(|(string, ..)| string.as_str()).collect();
            let names: Vec<&str> = expected.iter().map(|(string, ..)| *string).collect();
            assert_eq!(strings, names, "{more}");
            for ((.., map), (_, x, y)) in found.iter().zip(expected) {
                near([map[4], map[5]], [x, y], more);
            }
        }

        // The color comes back after the brace; the one of the text is 3.
        let number = |n| Some(crate::Color::Number(n));
        let colors = |string: &str| -> Vec<_> {
            runs(&text(&format!("1 {string}")))
                .into_iter()
                .map(|(_, color, _)| color)
                .collect()
        };
        assert_eq!(colors("H{\\C1;H{\\C2;H}H}H"), [3, 1, 2, 1, 3].map(number));

        // Over a true color too; and the groups after 101 are not the text's.
        let more = "420 255\n1 H\\C1;H\n101 Embedded Object\n10 7\n20 7\n40 7";
        let found = runs(&text(more));
        let seen: Vec<_> = found.iter().map(|(_, color, _)| *color).collect();
        assert_eq!(seen, [Some(crate::Color::Rgb([0, 0, 255])), number(1)]);
        near(found[0].2, [2048.0, 0.0, 0.0, 2048.0, 0.0, -CAPITALS], more);

        // What each code makes of the second letter: its map, from where the first ends.
        let y = -CAPITALS;
        for (string, expected) in [
            ("\\W2;H", [4096.0, 0.0, 0.0, 2048.0, H, y]),
            ("\\Q45;H", [2048.0, 0.0, 2048.0, 2048.0, H, y]),
            ("\\H0.5x;H", [1024.0, 0.0, 0.0, 1024.0, H, y]),
            (
                "\\H0.5x;\\A1;H",
                [1024.0, 0.0, 0.0, 1024.0, H, y + CAPITALS / 4.0],
            ),
            (
                "\\A2;\\H0.5x;H",
                [1024.0, 0.0, 0.0, 1024.0, H, y + CAPITALS / 2.0],
            ),
        ] {
            let found = runs(&text(&format!("1 H{string}")));
            near(found[1].2, expected, string);
        }
        // Twice the space: an `n` more after each letter.
        let apart = text("1 \\T2;HH\\T1;H");
        near([runs(&apart)[1].2[4]], [2.0 * (H + N)], "\\T");
        let fonts = text("1 H\\fTimes New Roman|b1|i0|c204|p18;H\\Fcour.shx;H")
            .aside
            .fonts;
        assert_eq!(fonts, ["txt", "times new roman", "cour"]);

        // The lines: under, over, through, that of a fraction.
        let lines = |string: &str| ruled(&text(&format!("1 {string}")));
        for (string, up) in [
            ("\\LH\\lH", -0.2),
            ("\\OH\\oH", 1.2),
            ("\\KH\\kH", 0.5),
            ("\\SH/H;", 0.5),
        ] {
            let found = lines(string);
            assert_eq!(found.len(), 1, "{string}");
            let y = y + up * CAPITALS;
            near(found[0], [0.0, y, H, y], string);
        }
        assert_eq!(lines("\\SH^H;").len(), 0);
        let strings = |string: &str| -> Vec<String> {
            runs(&text(&format!("1 {string}")))
                .into_iter()
                .map(|(string, ..)| string)
                .collect()
        };
        let stacked = runs(&text("1 \\S+0^_-H;H"));
        let rows: Vec<&str> = stacked.iter().map(|(string, ..)| string.as_str()).collect();
        assert_eq!(rows, ["+0", "-H", "H"]);
        // About the middle of the capitals, one over the other.
        near([stacked[0].2[5] + stacked[1].2[5]], [2.0 * y], "the rows");
        assert!(stacked[0].2[5] - stacked[1].2[5] > CAPITALS);

        for (string, expected) in [
            ("\\SH#H;\\~\\\\\\{\\}%%d", "H/H\u{A0}\\{}\u{B0}"),
            ("\\pxqc,t4;H\\c255;H", "HH"),
            // Not known, no number, without an end.
            ("\\zH", "\\zH"),
            ("\\C300;H", "\\C300;H"),
            ("\\HH;", "\\HH;"),
            ("\\C1", "\\C1"),
            ("\\SH/H", "\\SH/H"),
            ("H}^IH", "H H"),
        ] {
            assert_eq!(strings(string).concat(), expected, "{string}");
        }

        // Of the angle and the direction the last one counts; an extrusion down mirrors the letters.
        for (more, expected) in [
            ("50 90\n11 1\n21 0", [2048.0, 0.0, 0.0, 2048.0]),
            ("11 1\n21 0\n50 90", [0.0, 2048.0, -2048.0, 0.0]),
            ("11 1\n21 0\n230 -1", [2048.0, 0.0, 0.0, -2048.0]),
        ] {
            let [a, b, c, d, ..] = runs(&text(&format!("{more}\n1 H")))[0].2;
            near([a, b, c, d], expected, more);
        }
    }
}
