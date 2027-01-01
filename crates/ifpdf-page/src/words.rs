//! The words of the page in the interface's language.

use ifpdf_view_commands::{Text, Texts};

pub use crate::reticle::{language, set_language};

/// `text` in the interface's language.
pub fn text(texts: &Texts, text: &Text) -> String {
    text.words(Some(texts), &language())
}
