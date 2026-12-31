//! The objects of a page an extension leaves out of its picture:
//! the engine's names of their paints, and what a tile's key takes of them.

use std::hash::{Hash, Hasher};

use ifpdf_content::{Pos, Span, StreamRef};
use ifpdf_model::ObjId;

pub use ifpdf_content::PaintNames;

/// The paints left out of one page. Two are equal by the page and the names, whatever the order
/// they were collected in; the empty set is that of any page.
#[derive(Clone, Debug, Default)]
pub struct PaintsOut {
    page: usize,
    names: PaintNames,
    digest: [u8; 32],
}

impl PaintsOut {
    /// `names` left out of `page`, from 1. The digest is made here, once for all the tiles.
    pub fn new(page: usize, names: PaintNames) -> PaintsOut {
        if names.is_empty() {
            return PaintsOut::default();
        }
        PaintsOut {
            page,
            digest: digest(&names),
            names,
        }
    }

    /// The names as they were given.
    pub fn names(&self) -> &PaintNames {
        &self.names
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// The set may stand in a drawing of `page`.
    pub(crate) fn fits(&self, page: usize) -> bool {
        self.is_empty() || self.page == page
    }

    /// The SHA-256 a tile's key takes.
    pub(crate) fn digest(&self) -> &[u8; 32] {
        &self.digest
    }
}

impl PartialEq for PaintsOut {
    fn eq(&self, other: &PaintsOut) -> bool {
        (self.page, self.digest) == (other.page, other.digest)
    }
}

impl Eq for PaintsOut {}

impl Hash for PaintsOut {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (self.page, self.digest).hash(state);
    }
}

/// The SHA-256 over the names in their order. Every number is 8 bytes, big-endian: of a name the
/// annotation, a byte 0 for none or 1 and its number; how many `Do`s it lies in, and their spans;
/// the span of its operator. A span is its two places, each the stream, a byte 0, the part and the
/// object for the page's content or 1 and the object for any other, then the offset. Stable across
/// processes.
fn digest(names: &PaintNames) -> [u8; 32] {
    let mut bytes = Vec::with_capacity(names.names().len() * 96);
    for name in names.names() {
        match name.annotation {
            None => bytes.push(0),
            Some(index) => {
                bytes.push(1);
                number(&mut bytes, index as u64);
            }
        }
        number(&mut bytes, name.within.len() as u64);
        for within in name.within.iter().chain([&name.operator]) {
            span(&mut bytes, within);
        }
    }
    ifpdf_view_document::sha256(&bytes)
}

fn number(bytes: &mut Vec<u8>, number: u64) {
    bytes.extend_from_slice(&number.to_be_bytes());
}

fn span(bytes: &mut Vec<u8>, span: &Span) {
    let Span { from, to } = span;
    for Pos { stream, offset } in [from, to] {
        let ObjId { num, r#gen } = match stream {
            StreamRef::Contents { part, id } => {
                bytes.push(0);
                number(bytes, u64::from(*part));
                id
            }
            StreamRef::Object(id) => {
                bytes.push(1);
                id
            }
        };
        number(bytes, u64::from(*num));
        number(bytes, u64::from(*r#gen));
        number(bytes, *offset);
    }
}
