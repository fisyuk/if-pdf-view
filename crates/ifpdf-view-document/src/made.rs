//! What a made PDF was made of.

use std::time::Duration;

/// What a PDF was made of ([`Document::made`](crate::Document::made)): the file the person opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MadeOf {
    /// The format's id.
    pub id: String,
    /// The format's name to show.
    pub format: String,
    /// The source's length.
    pub bytes: u64,
    /// The source's SHA-256.
    pub hash: [u8; 32],
    /// How long the source's SHA-256 took.
    pub hash_time: Duration,
    /// How long the extension took.
    pub time: Duration,
    /// Every page is of lines alone, as the format declares it.
    pub lines: bool,
}
