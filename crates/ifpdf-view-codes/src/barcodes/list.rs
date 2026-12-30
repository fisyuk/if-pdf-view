//! What the list `barcodes.list` gives of a code: its content, its
//! check and its place.

use ifpdf_view_barcodes::{Part, Type, Verdict, parts};
#[cfg(feature = "guest")]
use ifpdf_view_extension::{Held, HeldState};
use schemars::JsonSchema;
use serde::Serialize;

use super::read::{Found, FoundCode, other_reading};

/// What a check says: the digit or the character found and the one it must be, where wrong.
#[derive(Serialize, JsonSchema)]
pub struct ListedCheck {
    /// `none`: the type has no check that can be told; `right`; `wrong`.
    pub verdict: &'static str,
    pub found: Option<String>,
    pub expected: Option<String>,
}

impl ListedCheck {
    fn of(verdict: &Verdict) -> ListedCheck {
        let (verdict, sides) = match verdict {
            Verdict::None => ("none", None),
            Verdict::Right => ("right", None),
            Verdict::Wrong { found, expected } => ("wrong", Some((found, expected))),
        };
        ListedCheck {
            verdict,
            found: sides.map(|(found, _)| found.clone()),
            expected: sides.map(|(_, expected)| expected.clone()),
        }
    }
}

/// A part of a GS1 code.
#[derive(Serialize, JsonSchema)]
pub struct ListedPart {
    /// The application identifier.
    pub id: String,
    pub value: String,
    pub check: ListedCheck,
}

/// What the `barcodes.list` of a guest that adds nothing to it gives: the codes the frames read of
/// a page. View's own Barcodes gives a type of its own with these keys and more.
#[cfg(feature = "guest")]
#[derive(Serialize, JsonSchema)]
pub struct FrameList {
    /// From 1.
    pub page: usize,
    pub codes: Vec<ListedCode>,
    /// The corners of each place that looks like a code and is not read, in millimeters.
    pub unread: Vec<[[f64; 2]; 4]>,
    /// The state of the frame held on the page, if any: `waiting`, `reading`, `read`, `stopped`
    /// or `failed`.
    pub frame: Option<&'static str>,
}

/// A code of `barcodes.list`.
#[derive(Serialize, JsonSchema)]
pub struct ListedCode {
    /// Its row in the window's list, from 1; the numbers stand once the search is done.
    pub row: usize,
    #[serde(rename = "type")]
    pub kind: &'static str,
    /// The content, the separators of a GS1 code as the character 29; a Pharmacode's reading
    /// from its left side as shown.
    pub text: String,
    /// A Pharmacode's reading from its other end; none for other types.
    pub reversed: Option<String>,
    /// The two or five digits beside an EAN or UPC code.
    pub add_on: Option<String>,
    pub check: ListedCheck,
    /// Whole degrees clockwise as the page shows it, 0 to 359, of the code's upward side; within
    /// 2° of a quarter turn that quarter turn. A Pharmacode's is 270 to 359 or 0 to 89, for a
    /// half turn gives the same code read the other way.
    pub turn: u16,
    /// Millimeters from the top left corner of the page as shown: the code's own lower left
    /// corner, then clockwise.
    pub corners: [[f64; 2]; 4],
    /// The parts of a GS1 code.
    pub parts: Vec<ListedPart>,
    /// What of it could not be split into parts.
    pub rest: Option<String>,
    /// A frame read it.
    pub framed: bool,
}

/// The name of a type in the settings and outputs.
fn type_name(kind: Type) -> &'static str {
    match kind {
        Type::Ean13 => "ean-13",
        Type::Ean8 => "ean-8",
        Type::UpcA => "upc-a",
        Type::UpcE => "upc-e",
        Type::Itf14 => "itf-14",
        Type::Itf => "itf",
        Type::Code128 => "code-128",
        Type::Gs1_128 => "gs1-128",
        Type::Code39 => "code-39",
        Type::Pharmacode => "pharmacode",
        Type::DataMatrix => "data-matrix",
        Type::Gs1DataMatrix => "gs1-data-matrix",
        Type::Qr => "qr",
        Type::Gs1Qr => "gs1-qr",
    }
}

/// Whether the content is made of application identifiers and their values.
pub(super) fn has_parts(kind: Type) -> bool {
    matches!(kind, Type::Gs1_128 | Type::Gs1DataMatrix | Type::Gs1Qr)
}

/// The code `found` of the row `row`, from 0.
fn listed(row: usize, found: &FoundCode, framed: bool) -> ListedCode {
    let code = &found.code;
    let (split, rest) = if has_parts(code.kind) {
        parts(&code.text)
    } else {
        (Vec::new(), None)
    };
    let part = |part: Part| ListedPart {
        id: part.id,
        value: part.value,
        check: ListedCheck::of(&part.verdict),
    };
    ListedCode {
        row: row + 1,
        kind: type_name(code.kind),
        text: code.text.clone(),
        reversed: other_reading(code),
        add_on: code.add_on.clone(),
        check: ListedCheck::of(&code.verdict),
        turn: found.turn,
        corners: found.mm,
        parts: split.into_iter().map(part).collect(),
        rest,
        framed,
    }
}

/// The codes of a page's list row by row, each with its place in `found`; `framed`: what the
/// frames alone read there.
pub fn listed_codes(found: &Found, framed: &Found) -> Vec<(usize, ListedCode)> {
    let rows = found.rows.iter().enumerate();
    let codes = rows.flat_map(|(row, of)| of.codes.iter().map(move |index| (row, *index)));
    let listed = codes.filter_map(|(row, index)| {
        let code = found.codes.get(index)?;
        let known = framed.codes.iter().any(|known| known.code.same(&code.code));
        Some((index, listed(row, code, known)))
    });
    listed.collect()
}

/// The error of a frame that Stop Drawing ended while it showed.
#[cfg(feature = "guest")]
const STOPPED: &str = "frame.stopped";

/// The state of the frame held on `page` in the list.
#[cfg(feature = "guest")]
pub fn frame_state(held: Option<&Held>, page: usize) -> Option<&'static str> {
    let held = held.filter(|held| held.page == page)?;
    Some(match held.state {
        HeldState::Waiting => "waiting",
        HeldState::Reading => "reading",
        HeldState::Read => "read",
        HeldState::Failed => match &held.failed {
            Some(failed) if failed.key == STOPPED => "stopped",
            _ => "failed",
        },
    })
}
