//! A diagram of the help: a drawing in the two languages, brought as
//! WebP files, and what a screen reader says of it. Its size is read from the file's header, with
//! no decoder here: a page has the right room for it before it is decoded.

use std::collections::BTreeMap;

use crate::page::{ParseError, is_page_id};
use crate::scene::{HEIGHTS, WIDTHS, parse_alts};

/// A diagram whose three files are whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagram {
    /// The module that brings it; none: View.
    pub(crate) by: Option<&'static str>,
    en: Drawing,
    ru: Drawing,
}

/// A diagram in one language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drawing {
    /// The size it is shown at, logical pixels: half that of the file.
    pub width: u32,
    pub height: u32,
    /// The bytes of its file.
    pub webp: Vec<u8>,
    /// What it shows, for someone who does not see it.
    pub alt: String,
}

impl Diagram {
    /// The one in `language`, `en` or `ru`.
    pub fn drawing(&self, language: &str) -> &Drawing {
        match language {
            "ru" => &self.ru,
            _ => &self.en,
        }
    }
}

/// The files of diagrams as they come, by id: the English one, the Russian one, the `alt` lines.
#[derive(Default)]
pub(crate) struct Parts<'a>(BTreeMap<&'a str, [Option<&'a [u8]>; 3]>);

/// The ends of the three files' names, in the order of [`Parts`].
const ENDS: [&str; 3] = [".en.webp", ".ru.webp", ".txt"];

/// The name of a diagram's file, `part` one of [`ENDS`].
fn file(id: &str, part: usize) -> String {
    let end = ENDS.get(part).copied().unwrap_or_default();
    format!("diagrams/{id}{end}")
}

impl<'a> Parts<'a> {
    /// Takes the file `name`; `Some(false)`: it is there already, `None`: no file of a diagram.
    pub(crate) fn take(&mut self, name: &'a str, bytes: &'a [u8]) -> Option<bool> {
        let rest = name.strip_prefix("diagrams/")?;
        let (part, id) = (ENDS.iter().enumerate())
            .find_map(|(part, end)| Some((part, rest.strip_suffix(end)?)))
            .filter(|(_, id)| is_page_id(id))?;
        let place = self.0.entry(id).or_default().get_mut(part)?;
        Some(place.replace(bytes).is_none())
    }

    pub(crate) fn ids(&self) -> impl Iterator<Item = &'a str> {
        self.0.keys().copied()
    }

    /// The first file that is not there.
    pub(crate) fn missing(&self) -> Option<String> {
        self.0.iter().find_map(|(id, files)| {
            let part = files.iter().position(Option::is_none)?;
            Some(file(id, part))
        })
    }

    /// The diagrams whole, brought by `by`; every problem with its file.
    pub(crate) fn whole(
        self,
        by: Option<&'static str>,
    ) -> (BTreeMap<String, Diagram>, Vec<(String, ParseError)>) {
        let (mut out, mut problems) = (BTreeMap::new(), Vec::new());
        for (id, files) in self.0 {
            let mut told = |part: usize, error: ParseError| {
                problems.push((file(id, part), error));
            };
            let first = |text: String| ParseError { line: 1, text };
            let mut there = |part: usize, bytes: Option<&'a [u8]>| {
                if bytes.is_none() {
                    told(
                        part,
                        first("no such file, though the diagram is there".into()),
                    );
                }
                bytes
            };
            let [en, ru, alt] = files;
            let (en, ru, alt) = (there(0, en), there(1, ru), there(2, alt));
            let mut sized = |part: usize, bytes: Option<&'a [u8]>| {
                let bytes = bytes?;
                match shown_size(bytes) {
                    Ok(size) => Some((size, bytes)),
                    Err(text) => {
                        told(part, first(text));
                        None
                    }
                }
            };
            let (en, ru) = (sized(0, en), sized(1, ru));
            let alts = alt.and_then(|bytes| {
                let alts = crate::text_of(bytes).and_then(parse_alts);
                alts.map_err(|error| told(2, error)).ok()
            });
            let (Some(en), Some(ru), Some((alt_en, alt_ru))) = (en, ru, alts) else {
                continue;
            };
            let drawing = |((width, height), webp): ((u32, u32), &[u8]), alt: String| Drawing {
                width,
                height,
                webp: webp.to_vec(),
                alt,
            };
            let diagram = Diagram {
                by,
                en: drawing(en, alt_en),
                ru: drawing(ru, alt_ru),
            };
            out.insert(id.to_string(), diagram);
        }
        (out, problems)
    }
}

/// The size a diagram's file is shown at, half its pixels, from its header; else why it is no
/// diagram's: RFC 9649 (<https://www.rfc-editor.org/rfc/rfc9649.txt>), section 2.6, the simple
/// lossless file, one chunk `VP8L` after the RIFF header, and section 3.4, how its data begins.
fn shown_size(bytes: &[u8]) -> Result<(u32, u32), String> {
    let four = |at: usize| -> Option<[u8; 4]> {
        let end = at.checked_add(4)?;
        bytes.get(at..end)?.try_into().ok()
    };
    if four(0) != Some(*b"RIFF") || four(8) != Some(*b"WEBP") {
        return Err("no WebP file".into());
    }
    match four(12).as_ref() {
        Some(b"VP8L") => {}
        Some(b"VP8X") => {
            return Err(
                "a WebP file in the extended form: save it as a simple lossless one, with no \
                 color profile, metadata or animation"
                    .into(),
            );
        }
        _ => return Err("a WebP file that is not lossless".into()),
    }
    let cut = "a WebP file cut short, or with more than its one chunk";
    let length = |at: usize| four(at).map(|length| u32::from_le_bytes(length) as usize);
    let (Some(file), Some(chunk)) = (length(4), length(16)) else {
        return Err(cut.into());
    };
    // A chunk of an odd length has a byte after it; the file's length counts from its ninth byte.
    let end = chunk.checked_add(20 + chunk % 2);
    if end != Some(bytes.len()) || file.checked_add(8) != Some(bytes.len()) {
        return Err(cut.into());
    }
    let (Some(0x2f), Some(bits)) = (bytes.get(20), four(21)) else {
        return Err("a WebP file whose lossless data does not begin as such".into());
    };
    let bits = u32::from_le_bytes(bits);
    let side = |bits: u32| (bits & 0x3fff) + 1;
    let (width, height) = (side(bits), side(bits >> 14));
    if bits >> 29 != 0 {
        return Err("lossless data of another version than 0".into());
    }
    if bits >> 28 & 1 == 1 {
        return Err("a picture marked as having transparency: a diagram is opaque".into());
    }
    let most = (2 * WIDTHS.1, 2 * HEIGHTS.1);
    if width % 2 == 1 || height % 2 == 1 || width > most.0 || height > most.1 {
        return Err(format!(
            "{width} × {height} pixels: both sides are even, at most {} × {}",
            most.0, most.1
        ));
    }
    Ok((width / 2, height / 2))
}
