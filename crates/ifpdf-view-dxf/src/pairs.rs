//! The pairs of a DXF, a group code and its value: the one place that knows how a file is written.

use crate::names;
use crate::{DxfError, Passes};

/// The start of a binary DXF (the reference, p. 259).
const BINARY_SENTINEL: &[u8] = b"AutoCAD Binary DXF\r\n\x1a\x00";
/// The group code of a comment.
const COMMENT: i32 = 999;

/// A value as the file has it: text in an ASCII file whatever the code; in a binary one by the code's
/// type, a chunk's bytes as text.
#[derive(Clone, Copy)]
enum Value<'a> {
    Text(&'a [u8]),
    Int(i64),
    Double(f64),
}

/// Where a pair stands: the line of its code, or its first byte in a binary file.
#[derive(Clone, Copy)]
enum Place {
    Line(usize),
    Byte(usize),
}

/// A group code and its value.
#[derive(Clone, Copy)]
pub(crate) struct Pair<'a> {
    pub(crate) code: i32,
    value: Value<'a>,
    place: Place,
}

impl<'a> Pair<'a> {
    pub(crate) fn is(&self, code: i32, value: &str) -> bool {
        self.code == code && self.bytes().eq_ignore_ascii_case(value.as_bytes())
    }

    /// The value's text as the file has it; empty where it is a number of a binary file.
    pub(crate) fn bytes(&self) -> &'a [u8] {
        match self.value {
            Value::Text(bytes) => bytes.trim_ascii(),
            Value::Int(_) | Value::Double(_) => &[],
        }
    }

    /// The same with the blanks at its ends.
    pub(crate) fn whole(&self) -> &'a [u8] {
        match self.value {
            Value::Text(bytes) => bytes,
            Value::Int(_) | Value::Double(_) => &[],
        }
    }

    pub(crate) fn text(&self) -> String {
        names::read(self.bytes(), None)
    }

    pub(crate) fn num(&self) -> Result<f64, DxfError> {
        let value = match self.value {
            Value::Text(bytes) => parsed(bytes),
            Value::Int(value) => Some(value as f64),
            Value::Double(value) => Some(value),
        };
        value.filter(|v| v.is_finite()).ok_or(self.broken())
    }

    pub(crate) fn int(&self) -> Result<i64, DxfError> {
        let value = match self.value {
            Value::Text(bytes) => parsed(bytes),
            Value::Int(value) => Some(value),
            Value::Double(_) => None,
        };
        value.ok_or(self.broken())
    }

    /// The value is not one its code takes.
    fn broken(&self) -> DxfError {
        match self.place {
            Place::Line(line) => DxfError::Broken { line: line + 1 },
            Place::Byte(byte) => DxfError::BrokenAt { byte },
        }
    }

    /// The length of an element of a line type, or none: no value of a type refuses the drawing.
    pub(crate) fn length(&self) -> Option<f64> {
        self.num().ok()
    }

    /// The scale of line types: 1 where the value cannot be one.
    pub(crate) fn scale(&self) -> f64 {
        self.num().ok().filter(|scale| *scale > 0.0).unwrap_or(1.0)
    }

    /// The red, green and blue of a true color, blue its lowest byte; none when the value is no
    /// such number: the color number holds then.
    pub(crate) fn true_color(&self) -> Option<[u8; 3]> {
        match u32::try_from(self.int().ok()?).ok()?.to_be_bytes() {
            [0, rgb @ ..] => Some(rgb),
            _ => None,
        }
    }
}

/// The number a text is.
fn parsed<T: std::str::FromStr>(bytes: &[u8]) -> Option<T> {
    std::str::from_utf8(bytes.trim_ascii()).ok()?.parse().ok()
}

/// The pairs of a file, comments (999) passed over.
pub(crate) struct Pairs<'a> {
    source: Source<'a>,
    back: Option<Pair<'a>>,
    passes: &'a Passes,
}

/// How the file is written.
enum Source<'a> {
    Text(Lines<'a>),
    Binary(Binary<'a>),
}

impl<'a> Pairs<'a> {
    /// The pairs of the file of `bytes`, `passes` counted at each.
    pub(crate) fn new(bytes: &'a [u8], passes: &'a Passes) -> Pairs<'a> {
        let source = match bytes.starts_with(BINARY_SENTINEL) {
            true => Source::Binary(Binary::new(bytes)),
            false => Source::Text(Lines {
                rest: bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes),
                line: 0,
            }),
        };
        Pairs {
            source,
            back: None,
            passes,
        }
    }

    pub(crate) fn next(&mut self) -> Result<Option<Pair<'a>>, DxfError> {
        if let Some(p) = self.back.take() {
            return Ok(Some(p));
        }
        loop {
            self.passes.going()?;
            let pair = match &mut self.source {
                Source::Text(lines) => lines.pair()?,
                Source::Binary(binary) => binary.pair()?,
            };
            if pair.is_none_or(|pair| pair.code != COMMENT) {
                return Ok(pair);
            }
        }
    }

    /// The next pair; the end of the file there is a file without its end.
    pub(crate) fn must(&mut self) -> Result<Pair<'a>, DxfError> {
        let end = match &self.source {
            Source::Text(lines) => DxfError::Broken {
                line: lines.line + 1,
            },
            Source::Binary(binary) => DxfError::BrokenAt {
                byte: binary.file.len(),
            },
        };
        self.next()?.ok_or(end)
    }

    pub(crate) fn push_back(&mut self, p: Pair<'a>) {
        self.back = Some(p);
    }
}

/// An ASCII file: a group code and its value on two lines.
struct Lines<'a> {
    rest: &'a [u8],
    line: usize,
}

impl<'a> Lines<'a> {
    fn next(&mut self) -> Option<&'a [u8]> {
        if self.rest.is_empty() {
            return None;
        }
        let (line, rest) = match self.rest.iter().position(|&b| b == b'\n') {
            Some(i) => (self.rest.get(..i)?, self.rest.get(i + 1..)?),
            None => (self.rest, &[][..]),
        };
        self.rest = rest;
        self.line += 1;
        Some(line.strip_suffix(b"\r").unwrap_or(line))
    }

    fn pair(&mut self) -> Result<Option<Pair<'a>>, DxfError> {
        let Some(code) = self.next() else {
            return Ok(None);
        };
        let line = self.line;
        let broken = DxfError::Broken { line };
        let value = self.next().ok_or(broken.clone())?;
        let code = parsed(code).ok_or(broken)?;
        Ok(Some(Pair {
            code,
            value: Value::Text(value),
            place: Place::Line(line),
        }))
    }
}

/// A binary file: after
/// the sentinel a group code and its value, the least byte first.
struct Binary<'a> {
    file: &'a [u8],
    /// The byte the next pair begins at.
    at: usize,
    /// A group code has two bytes; in the older layout one, or [`ESCAPE`] and two.
    wide: bool,
}

/// In the older layout of a binary file, the byte before a group code of two bytes.
const ESCAPE: u8 = 255;

impl<'a> Binary<'a> {
    fn new(file: &'a [u8]) -> Binary<'a> {
        let at = BINARY_SENTINEL.len();
        Binary {
            file,
            at,
            // The first pair is `0 SECTION`: its second byte is the code's other 0, or a letter.
            wide: file.get(at + 1) == Some(&0),
        }
    }

    fn pair(&mut self) -> Result<Option<Pair<'a>>, DxfError> {
        let byte = self.at;
        if byte >= self.file.len() {
            return Ok(None);
        }
        let read = self.code().and_then(|code| Some((code, self.value(code)?)));
        let (code, value) = read.ok_or(DxfError::BrokenAt { byte })?;
        Ok(Some(Pair {
            code: i32::from(code),
            value,
            place: Place::Byte(byte),
        }))
    }

    fn code(&mut self) -> Option<u16> {
        if !self.wide {
            let [code] = self.take()?;
            if code != ESCAPE {
                return Some(u16::from(code));
            }
        }
        self.take().map(u16::from_le_bytes)
    }

    /// The value of a pair of `code`; none where the file ends in it, or where the code has no type,
    /// for then its length is not known.
    fn value(&mut self, code: u16) -> Option<Value<'a>> {
        Some(match code {
            0..=9
            | 100..=102
            | 105
            | 300..=309
            | 320..=369
            | 390..=399
            | 410..=419
            | 430..=439
            | 470..=481
            | 999..=1003
            | 1005..=1009 => {
                let rest = self.file.get(self.at..)?;
                let text = self.part(rest.iter().position(|&b| b == 0)?)?;
                self.at += 1;
                Value::Text(text)
            }
            10..=59 | 110..=149 | 210..=239 | 460..=469 | 1010..=1059 => {
                Value::Double(f64::from_le_bytes(self.take()?))
            }
            60..=79 | 170..=179 | 270..=289 | 370..=389 | 400..=409 | 1060..=1070 | 1072..=1079 => {
                Value::Int(i16::from_le_bytes(self.take()?).into())
            }
            90..=99 | 420..=429 | 440..=459 | 1071 => {
                Value::Int(i32::from_le_bytes(self.take()?).into())
            }
            160..=169 => Value::Int(i64::from_le_bytes(self.take()?)),
            290..=299 => {
                let [value] = self.take()?;
                Value::Int(value.into())
            }
            310..=319 | 1004 => {
                let [length] = self.take()?;
                Value::Text(self.part(length.into())?)
            }
            _ => return None,
        })
    }

    /// The next `length` bytes of the file.
    fn part(&mut self, length: usize) -> Option<&'a [u8]> {
        let part = self.file.get(self.at..)?.get(..length)?;
        self.at += length;
        Some(part)
    }

    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.part(N)?.try_into().ok()
    }
}
