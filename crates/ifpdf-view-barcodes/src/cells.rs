//! The one place that calls the library: the cells of a matrix
//! code that was found and checked here go in, its content comes out. The library's own finder is
//! never asked.

use std::panic::{AssertUnwindSafe, catch_unwind};

use rxing::common::DecoderRXingResult;
use rxing::datamatrix::decoder::Decoder;
use rxing::qrcode::decoder::qrcode_decoder;

/// What a matrix code holds.
pub struct Content {
    /// The separators of a GS1 code are the character 29.
    pub text: String,
    /// FNC1 stands in its first place.
    pub gs1: bool,
}

/// The cells of a QR code row by row, true is dark. `None`: not a code.
pub fn qr(cells: &[Vec<bool>]) -> Option<Content> {
    // The symbology modifiers of AIM: 3, and 4 with an ECI.
    content(&[3, 4], || qrcode_decoder::decode_bool_array(cells).ok())
}

/// The cells of a Data Matrix, its solid corner at the lower left.
pub fn data_matrix(cells: &[Vec<bool>]) -> Option<Content> {
    // 2, and 5 with an ECI.
    content(&[2, 5], || Decoder::new().decode_bools(cells).ok())
}

fn content(gs1: &[u32], decode: impl Fn() -> Option<DecoderRXingResult>) -> Option<Content> {
    // 120 000 random grids gave no panic; should a grid give one, it is not a code.
    let result = catch_unwind(AssertUnwindSafe(decode)).ok()??;
    Some(Content {
        text: utf_8(result.getText()),
        gs1: gs1.contains(&result.getSymbologyModifier()),
    })
}

/// A content whose encoding the code does not name: UTF-8 where its bytes are that, else as the
/// library gives it, a character a byte.
fn utf_8(text: &str) -> String {
    let bytes: Option<Vec<u8>> = text.chars().map(|c| u8::try_from(c).ok()).collect();
    bytes
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_else(|| text.to_string())
}
