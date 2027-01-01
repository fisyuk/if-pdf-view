//! An XFDF file ("XML Forms Data Format Specification", version 3.0; the pages named are the ones
//! printed in it) as the walk of the comments takes it. The reader goes through the text and keeps no
//! tree of it: depth, count and the stop are looked at with each event.

use std::borrow::Cow;

use ifpdf_host::Cancel;
use ifpdf_model::{Dict, Name, Object, Real};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use super::beside::{Brought, DEPTH, Refusal};
use super::{Stopped, TEXT, go_on};

/// The mark of a text string in UTF-8.
const MARK: &str = "\u{FEFF}";
/// A text is taken no further than this: past what the walk looks at.
const TAKEN: usize = TEXT + 16;

pub(super) fn read(bytes: &[u8], cancel: &Cancel) -> Result<Result<Brought, Refusal>, Stopped> {
    let mark = MARK.len() * usize::from(bytes.starts_with(MARK.as_bytes()));
    // One cut within a character is a cut file, not one in another encoding.
    let (text, cut_at) = match std::str::from_utf8(bytes) {
        Ok(text) => (text, None),
        Err(error) if error.error_len().is_none() => {
            let whole = bytes.get(..error.valid_up_to()).unwrap_or_default();
            let text = std::str::from_utf8(whole).unwrap_or_default();
            (text, Some(text.len()))
        }
        Err(_) => return Ok(Err(Refusal::Encoding)),
    };
    let mut reader = Reader::from_str(text.get(mark..).unwrap_or_default());
    let mut making = Brought::default();
    let mut at = Walk::default();
    loop {
        go_on(cancel)?;
        let event = match reader.read_event() {
            Ok(event) => event,
            Err(_) => {
                making.damage = Some(place(reader.error_position(), mark));
                break;
            }
        };
        let going = match event {
            Event::Start(tag) => at.open(&tag, &mut making),
            Event::Empty(tag) => at.open(&tag, &mut making) && at.close(&mut making),
            Event::End(_) => at.close(&mut making),
            Event::Text(text) => {
                at.text(&lines(&String::from_utf8_lossy(&text)));
                true
            }
            Event::CData(text) => {
                at.text(&lines(&String::from_utf8_lossy(&text)));
                true
            }
            Event::GeneralRef(name) => {
                let name = String::from_utf8_lossy(&name);
                match entity(&name) {
                    Some(c) => at.text(c.encode_utf8(&mut [0; 4])),
                    None => at.text(&format!("&{name};")),
                }
                true
            }
            Event::Eof => {
                if at.depth > 0 {
                    making.damage = Some(text.len());
                }
                break;
            }
            Event::Comment(_) | Event::Decl(_) | Event::PI(_) | Event::DocType(_) => true,
        };
        if !going {
            break;
        }
    }
    if !at.root {
        return Ok(Err(Refusal::Form));
    }
    if let Some(cut_at) = cut_at {
        making.damage.get_or_insert(cut_at);
    }
    Ok(Ok(making))
}

fn place(position: u64, mark: usize) -> usize {
    usize::try_from(position).map_or(usize::MAX, |position| position.saturating_add(mark))
}

/// Where the walk is.
#[derive(Default)]
struct Walk {
    depth: usize,
    /// The root `xfdf` was met.
    root: bool,
    /// Within `annots`.
    annots: bool,
    /// The elements met in it.
    met: usize,
    annotation: Option<Annotation>,
}

/// The depth of `annots`, of an annotation and of its texts.
const ANNOTS: usize = 2;
const ANNOTATION: usize = 3;
const CONTENTS: usize = 4;

/// An annotation while its element is open.
struct Annotation {
    /// Its place among the elements in `annots`, from 1.
    nth: usize,
    /// None of a kind that is no comment.
    dict: Option<Dict>,
    page: Option<usize>,
    bad: bool,
    /// Which text is open.
    within: Option<Text>,
    contents: String,
    rich: Rich,
}

#[derive(Clone, Copy, PartialEq)]
enum Text {
    Plain,
    Rich,
}

impl Walk {
    /// An element begins; false ends the reading.
    fn open(&mut self, tag: &BytesStart<'_>, making: &mut Brought) -> bool {
        self.depth += 1;
        let local = tag.local_name();
        let local = local.as_ref();
        match self.depth {
            1 => {
                // Nothing stands behind the root.
                let first = !self.root;
                self.root |= local == b"xfdf";
                return first && self.root;
            }
            ANNOTS => {
                self.annots = local == b"annots";
                if local == b"ids" && making.ids.is_none() {
                    making.ids = ids(tag);
                }
            }
            ANNOTATION if self.annots => {
                if !making.another() {
                    return false;
                }
                self.met += 1;
                self.annotation = Some(annotation(local, tag, self.met));
            }
            depth => {
                let Some(annotation) = &mut self.annotation else {
                    return true;
                };
                if depth > DEPTH {
                    annotation.bad = true;
                } else if depth == CONTENTS {
                    annotation.within = match local {
                        b"contents" => Some(Text::Plain),
                        b"contents-richtext" => Some(Text::Rich),
                        _ => None,
                    };
                } else if annotation.within == Some(Text::Rich) {
                    annotation.rich.open(local);
                }
            }
        }
        true
    }

    /// The element last begun ends; false ends the reading.
    fn close(&mut self, making: &mut Brought) -> bool {
        let depth = self.depth;
        self.depth = depth.saturating_sub(1);
        match depth {
            ANNOTS => self.annots = false,
            ANNOTATION => {
                if let Some(annotation) = self.annotation.take() {
                    return annotation.end(making);
                }
            }
            _ => {
                if let Some(annotation) = &mut self.annotation {
                    if annotation.within == Some(Text::Rich) && depth <= DEPTH {
                        annotation.rich.close(depth == CONTENTS);
                    }
                    if depth == CONTENTS {
                        annotation.within = None;
                    }
                }
            }
        }
        true
    }

    fn text(&mut self, text: &str) {
        let Some(annotation) = &mut self.annotation else {
            return;
        };
        match annotation.within {
            Some(Text::Plain) => push(&mut annotation.contents, text),
            Some(Text::Rich) => push(&mut annotation.rich.run, text),
            None => {}
        }
    }
}

impl Annotation {
    fn end(self, making: &mut Brought) -> bool {
        let Some(mut dict) = self.dict else {
            return true;
        };
        let (false, Some(page)) = (self.bad, self.page) else {
            making.unread += 1;
            return true;
        };
        let text = if self.contents.is_empty() {
            self.rich.text
        } else {
            self.contents
        };
        if !text.is_empty() {
            dict.insert(Name::new(&b"Contents"[..]), string(&text));
        }
        making.put(page, dict, self.nth).is_some()
    }
}

/// The flat text of a rich one: the characters, a line break between paragraphs and for `br`.
#[derive(Default)]
struct Rich {
    text: String,
    /// The characters since the last tag.
    run: String,
    /// The elements open within the text, a paragraph or not, but for `body`.
    open: Vec<bool>,
    /// A paragraph came before.
    paragraphs: bool,
    /// The text goes on behind a paragraph, outside another one.
    behind: bool,
}

impl Rich {
    fn open(&mut self, local: &[u8]) {
        self.flush();
        let paragraph = local == b"p";
        if paragraph {
            if self.paragraphs || !self.text.is_empty() {
                push(&mut self.text, "\n");
            }
            self.paragraphs = true;
            self.behind = false;
        } else if local == b"br" {
            push(&mut self.text, "\n");
        }
        if local != b"body" {
            self.open.push(paragraph);
        }
    }

    /// The last element of the text ends, or with `all` the text itself.
    fn close(&mut self, all: bool) {
        self.flush();
        if !all && self.open.pop() == Some(true) {
            self.behind = true;
        }
    }

    /// Takes the characters since the last tag, white space alone only within an element.
    fn flush(&mut self) {
        let run = std::mem::take(&mut self.run);
        if run.is_empty() || (self.open.is_empty() && run.trim().is_empty()) {
            return;
        }
        if std::mem::take(&mut self.behind) {
            push(&mut self.text, "\n");
        }
        push(&mut self.text, &run);
    }
}

/// Adds `more` to `text`, no further than a text is looked at.
fn push(text: &mut String, more: &str) {
    let left = TAKEN.saturating_sub(text.len());
    text.push_str(more.get(..more.floor_char_boundary(left)).unwrap_or(more));
}

/// The annotation whose element `tag` begins.
fn annotation(local: &[u8], tag: &BytesStart<'_>, nth: usize) -> Annotation {
    let mut annotation = Annotation {
        nth,
        dict: None,
        page: None,
        bad: false,
        within: None,
        contents: String::new(),
        rich: Rich::default(),
    };
    let subtype: &[u8] = match local {
        b"text" => b"Text",
        b"freetext" => b"FreeText",
        b"line" => b"Line",
        b"square" => b"Square",
        b"circle" => b"Circle",
        b"polygon" => b"Polygon",
        b"polyline" => b"PolyLine",
        b"highlight" => b"Highlight",
        b"underline" => b"Underline",
        b"squiggly" => b"Squiggly",
        b"strikeout" => b"StrikeOut",
        b"stamp" => b"Stamp",
        b"caret" => b"Caret",
        b"ink" => b"Ink",
        b"fileattachment" => b"FileAttachment",
        b"sound" => b"Sound",
        b"redact" => b"Redact",
        b"projection" => b"Projection",
        _ => return annotation,
    };
    let mut dict = Dict::default();
    dict.insert(Name::new(&b"Subtype"[..]), Object::Name(Name::new(subtype)));
    for attribute in tag.attributes() {
        let Ok(attribute) = attribute else {
            annotation.bad = true;
            break;
        };
        let value = resolved(&attribute.value);
        let (key, value): (&[u8], Object) = match attribute.key.as_ref() {
            b"page" => {
                annotation.page = value.trim().parse().ok();
                continue;
            }
            b"rect" => (b"Rect", rect(&value)),
            b"flags" => (b"F", Object::Int(flags(&value))),
            b"name" => (b"NM", string(&value)),
            b"title" => (b"T", string(&value)),
            b"subject" => (b"Subj", string(&value)),
            b"date" => (b"M", string(&value)),
            b"creationdate" => (b"CreationDate", string(&value)),
            b"inreplyto" => (b"IRT", string(&value)),
            b"replyType" if value == "group" => (b"RT", Object::Name(Name::new(&b"Group"[..]))),
            b"state" => (b"State", string(&value)),
            b"statemodel" => (b"StateModel", string(&value)),
            b"file" if local == b"fileattachment" => (b"FS", string(&value)),
            _ => continue,
        };
        dict.insert(Name::new(key), value);
    }
    annotation.dict = Some(dict);
    annotation
}

/// The pair of `ids`, in hexadecimal digits.
fn ids(tag: &BytesStart<'_>) -> Option<[Vec<u8>; 2]> {
    let bytes = |name: &str| {
        let attribute = tag.try_get_attribute(name).ok()??;
        let mut digits = Vec::new();
        for c in resolved(&attribute.value)
            .chars()
            .filter(|c| !c.is_whitespace())
        {
            digits.push(u8::try_from(c.to_digit(16)?).ok()?);
        }
        (!digits.is_empty()).then(|| {
            let byte = |pair: &[u8]| pair.iter().fold(0, |byte, digit| byte << 4 | digit);
            digits.chunks(2).map(byte).collect::<Vec<u8>>()
        })
    };
    Some([bytes("original")?, bytes("modified")?])
}

/// Four numbers between commas (p. 71).
fn rect(value: &str) -> Object {
    let sides = value.split(',').take(5).map(|side| {
        let side: f64 = side.trim().parse().ok()?;
        Real::new(side).ok().map(Object::Real)
    });
    match sides.collect::<Option<Vec<Object>>>() {
        Some(sides) if sides.len() == 4 => Object::Array(sides),
        _ => Object::Bool(false),
    }
}

/// The bits 1 to 9 of ISO 32000-1, Table 165.
fn flags(value: &str) -> i64 {
    const NAMES: [&str; 9] = [
        "invisible",
        "hidden",
        "print",
        "nozoom",
        "norotate",
        "noview",
        "readonly",
        "locked",
        "togglenoview",
    ];
    let bit = |flag: &str| NAMES.iter().position(|name| *name == flag.trim());
    value
        .split(',')
        .filter_map(bit)
        .fold(0, |flags, bit| flags | 1 << bit)
}

/// A text string in UTF-8.
fn string(text: &str) -> Object {
    let text = text.get(..text.floor_char_boundary(TAKEN)).unwrap_or(text);
    Object::Str([MARK.as_bytes(), text.as_bytes()].concat())
}

/// The line ends of a text as XML has them (2.11).
fn lines(text: &str) -> Cow<'_, str> {
    if text.contains('\r') {
        Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

/// The character of a reference by its name: one of XML's own five or a number.
fn entity(name: &str) -> Option<char> {
    let number = |digits: &str, radix| {
        let first = digits.chars().next()?;
        // No sign, which the number's own reader would take.
        first.is_digit(radix).then_some(())?;
        char::from_u32(u32::from_str_radix(digits, radix).ok()?)
    };
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => match name.strip_prefix('#')?.strip_prefix('x') {
            Some(digits) => number(digits, 16),
            None => number(name.strip_prefix('#')?, 10),
        },
    }
}

/// The raw value of an attribute with its references resolved; one of a name not known, or without
/// its end, stays as written.
fn resolved(raw: &[u8]) -> String {
    /// The longest name looked for: no end is sought through a whole value again and again.
    const LONGEST: usize = 12;
    let raw = String::from_utf8_lossy(raw);
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw.as_ref();
    while let Some(at) = rest.find(['&', '\t', '\r', '\n']) {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let window = from
            .get(..from.floor_char_boundary(LONGEST))
            .unwrap_or(from);
        let name = window
            .strip_prefix('&')
            .and_then(|name| name.split_once(';'));
        match name.and_then(|(name, _)| Some((name.len() + 2, entity(name)?))) {
            Some((length, c)) => {
                out.push(c);
                rest = from.get(length..).unwrap_or_default();
            }
            None => {
                // White space of a value is a space (3.3.3).
                out.push(if from.starts_with('&') { '&' } else { ' ' });
                rest = from.get(1..).unwrap_or_default();
            }
        }
    }
    out.push_str(rest);
    out
}
