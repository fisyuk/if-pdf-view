//! Documents of ifPDF View: a PDF open from bytes over the engine's model (`ifpdf_model`), with
//! its pages; later its boxes, inks, layers, file information and remarks.
//!
//! It never reads a file or talks to a host: the session reads bytes through the host contract
//! and hands them here, so a server opens documents with no contract at all. Its test
//! `tests/engine.rs` proves the link with the engine by opening a PDF built in the test.
//!
//!
//!
//! - G1, the screen fence: only the Window crate `ifpdf-view` depends, in any way, on the
//!   toolkit, windowing, graphics, accessibility and menu packages (`masonry*`, `winit`, `wgpu`,
//!   `vello*`, `muda`, `accesskit*`); every other crate builds and tests with no display.
//! - G2, the contract stands alone: `ifpdf-view-host` depends on no engine crate and no other
//!   crate of View.
//! - G3, foreign types stay inside: no public item names a type of the toolkit, the graphics
//!   layer or the platform; types of `serde`, `serde_json` and `schemars` are the allowed data
//!   border.
//! - G4, lints and panics: no `unsafe`; outside tests no `unwrap`, `expect`, `panic!` or
//!   indexing that can panic; panics unwind, and the job and command borders catch them.
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//! a PDF an extension made of a file ([`Document::open_made`]) is a PDF like any other;
//! [`Document::made`] tells what of.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use sha2::{Digest as _, Sha256};

mod file_info;
mod format;
mod ink_list;
mod ink_methods;
mod inks;
mod intent_profile;
mod layers;
mod made;
mod print_colors;
mod screens;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
mod values;

pub use file_info::{Claims, FileInfo, Refused};
pub use format::{FormatError, FormatFile, FormatInfo, FormatInk, FormatPage, format_hash};
pub use ifpdf_conform::{Carrier, Claim};
pub use ifpdf_info as info;
pub use inks::{Ink, InkKind, PROCESS, inks};
pub use intent_profile::{IntentProfile, NotUsed};
pub use layers::{Layer, Layers, Node};
pub use made::MadeOf;
pub use print_colors::{Differing, PrintColors};
pub use screens::{Dot, ScreenLabel, Screens};
pub use values::{
    Applied, FileInk, FileKind, FileOrder, FileValues, Origin, Reading, source_order,
};

/// A document open from bytes: a PDF, or a file a format's reader opened.
#[derive(Clone)]
pub struct Document {
    pub(crate) kind: Kind,
    bytes: u64,
    /// The length of the PDF: of a made one not the file's.
    pdf_bytes: u64,
    file_hash: [u8; 32],
    hash: [u8; 32],
    hash_time: Duration,
    /// What a made PDF was made of.
    made: Option<Arc<MadeOf>>,
    /// [`Document::intent_profile`], read at its first call.
    intent: Arc<intent_profile::Read>,
}

/// What holds the document. The engine's is in an `Arc`: the engine's page store kept between
/// renders (`ifpdf_render::KeptDocument`) takes it so.
#[derive(Clone)]
pub(crate) enum Kind {
    Pdf(Arc<ifpdf_model::Document>),
    Format(Arc<dyn FormatFile>),
}

impl Document {
    /// Opens the bytes of a PDF with View's parse limits for a file of their length ([`limits`])
    /// by the engine's drawing reading with no repair, as the engine's own preview opens a file
    /// (`ifpdf_preview`, its file opening), so the picture is that preview of the same file
    /// wherever the preview's default limits let it open. Such a document is never written.
    pub fn open(bytes: Vec<u8>) -> Result<Document, ifpdf_model::Error> {
        Document::read(ifpdf_model::Bytes::from(bytes))
    }

    /// [`Document::open`] of bytes another thread may still read, with no copy of them.
    pub fn open_shared(bytes: Arc<Vec<u8>>) -> Result<Document, ifpdf_model::Error> {
        Document::read(ifpdf_model::Bytes::from_owner(bytes))
    }

    /// The document of `pdf`, which an extension made of the file `made` tells of: opened as any PDF
    /// is, and [`Document::bytes`] and [`Document::file_hash`] are that file's.
    pub fn open_made(pdf: Vec<u8>, made: MadeOf) -> Result<Document, ifpdf_model::Error> {
        let opened = Document::open(pdf)?;
        // Its lines are not the engine's, so its tiles are not those of the PDF opened as such.
        let hash = if made.lines {
            sha256(&[opened.hash.as_slice(), b"lines"].concat())
        } else {
            opened.hash
        };
        Ok(Document {
            hash,
            bytes: made.bytes,
            file_hash: made.hash,
            hash_time: opened.hash_time.saturating_add(made.hash_time),
            made: Some(Arc::new(made)),
            ..opened
        })
    }

    fn read(bytes: ifpdf_model::Bytes) -> Result<Document, ifpdf_model::Error> {
        let length = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        let limits = limits(bytes.len());
        let started = Instant::now();
        let hash = sha256(&bytes);
        let hash_time = started.elapsed();
        let engine =
            ifpdf_model::Document::open_gs_reading(bytes, &limits, ifpdf_model::Repair::off())?;
        Ok(Document {
            kind: Kind::Pdf(Arc::new(engine)),
            bytes: length,
            pdf_bytes: length,
            file_hash: hash,
            hash,
            hash_time,
            made: None,
            intent: Arc::default(),
        })
    }

    /// The document of `file`, a file of `bytes` bytes that is not a PDF: its own SHA-256,
    /// [`Document::file_hash`], and its [`Document::hash`] ([`format_hash`]), both taken in
    /// `hash_time`.
    pub fn of_format(
        file: Arc<dyn FormatFile>,
        bytes: u64,
        file_hash: [u8; 32],
        hash: [u8; 32],
        hash_time: Duration,
    ) -> Document {
        Document {
            kind: Kind::Format(file),
            bytes,
            pdf_bytes: 0,
            file_hash,
            hash,
            hash_time,
            made: None,
            intent: Arc::default(),
        }
    }

    pub fn page_count(&self) -> usize {
        match &self.kind {
            Kind::Pdf(engine) => engine.page_count(),
            Kind::Format(file) => file.pages().len(),
        }
    }

    /// The length of the file the person opened: of a made PDF that of its source, not of the PDF
    /// ([`Document::made_bytes`]).
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// The SHA-256 of the bytes the document was opened from, for a file that is not a PDF with its
    /// reader's in it ([`format_hash`]), for a made PDF that of the PDF, with a word of its own where
    /// the pages are of lines alone ([`MadeOf::lines`]): the cache of its plates is keyed by it, so another file's tiles are never shown for this one. What names the file itself is
    /// [`Document::file_hash`].
    pub fn hash(&self) -> [u8; 32] {
        self.hash
    }

    /// The SHA-256 of the file the person opened, whatever opened it, of a made PDF that of its
    /// source: what tells whether a file is the one opened. Of a PDF opened as such
    /// [`Document::hash`] is the same.
    pub fn file_hash(&self) -> [u8; 32] {
        self.file_hash
    }

    /// How long [`Document::hash`] took in the opening, of a made PDF with
    /// [`Document::file_hash`].
    pub fn hash_time(&self) -> Duration {
        self.hash_time
    }

    /// The engine's document, for the crates over the engine (drawing, quality control); none for a
    /// file that is not a PDF.
    pub fn engine(&self) -> Option<&Arc<ifpdf_model::Document>> {
        match &self.kind {
            Kind::Pdf(engine) => Some(engine),
            Kind::Format(_) => None,
        }
    }

    /// What the PDF was made of by an extension; none for a file opened as it is. For what tells of
    /// the file alone: a tool, a color view or a check draws and reads a made PDF as any other. The
    /// one exception is [`MadeOf::lines`]: on a page of lines alone the view draws the lines itself,
    /// thin and smooth on the pixels of the display.
    pub fn made(&self) -> Option<&MadeOf> {
        self.made.as_deref()
    }

    /// The length of a made PDF; none for a file opened as it is.
    pub fn made_bytes(&self) -> Option<u64> {
        self.made.as_ref().map(|_| self.pdf_bytes)
    }

    /// The file a format's reader opened; none for a PDF, a made one too.
    pub fn format(&self) -> Option<&Arc<dyn FormatFile>> {
        match &self.kind {
            Kind::Pdf(_) => None,
            Kind::Format(file) => Some(file),
        }
    }
}

/// View's parse limits for a file of `length` bytes. The engine's defaults are bounds for an
/// unattended reader; View opens the files a person chose, and production files of packaging and
/// large catalogs pass them. The fields not named here stay the engine's.
///
/// All four go by the length, so that a small hostile file gets no more room than the engine
/// gives it.
fn limits(length: usize) -> ifpdf_model::Limits {
    let engine = ifpdf_model::Limits::default();
    // Objects: about 1 KB of memory each at the opening, so a million cost about 1 GB, twice as
    // many about 2 GB. By the length because a compressed xref stream declares entries the file
    // does not carry: with a flat million, 47 KB with four sections of 999,000 free rows took
    // 2.38 GB.
    //
    let entries = (length / 4).clamp(engine.entries, 1_000_000);
    ifpdf_model::Limits {
        // The file itself, up to [`LONGEST_PDF`]; the engine refuses a longer one. The same bound
        // caps what a file can make the engine copy or hold (names and strings of annotations and
        // output intents, the labels of the layer tree, edits).
        file_bytes: length.clamp(engine.file_bytes, LONGEST_PDF),
        // What a Flate bomb in an object stream unpacks at the opening. 16 times the file: the
        // object streams of a large catalog unpack to well over four times their size.
        structural: length
            .saturating_mul(16)
            .clamp(engine.structural, 512 << 20),
        entries,
        // Four full sections, the engine's ratio to `entries`.
        chain_entries: 4 * entries,
        ..engine
    }
}

/// The longest PDF View opens, in bytes: 2 GiB, the largest one a problem report sends.
pub const LONGEST_PDF: usize = 2 << 30;

/// The engine's error for a PDF of `length` bytes that it refuses by its length alone, told before
/// the file is read; none for one of at most [`LONGEST_PDF`].
pub fn length_refused(length: u64) -> Option<ifpdf_model::Error> {
    let fits = usize::try_from(length).is_ok_and(|length| length <= LONGEST_PDF);
    (!fits)
        .then(|| ifpdf_model::Error::new(ifpdf_model::ErrorKind::Limit, "file size limit exceeded"))
}

/// The SHA-256 of `bytes`: a document's [`Document::hash`].
///
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

#[cfg(test)]
mod tests {
    use super::{Document, LONGEST_PDF, length_refused, limits};
    use crate::testing::many_objects_pdf;

    /// More objects than the engine's default limits take (100 000): the file opens and has its
    /// page.
    #[test]
    fn a_document_of_many_objects_opens() {
        let objects = ifpdf_model::Limits::default().entries + 1;
        let document = Document::open(many_objects_pdf(objects)).expect("the file opens");
        assert_eq!(document.page_count(), 1);
    }

    /// A small file keeps the engine's defaults, a file between the bounds gets its own length,
    /// 16 times it, a quarter of it and 4 times that, a file past them View's ceilings.
    #[test]
    fn limits_go_by_the_files_length() {
        let engine = ifpdf_model::Limits::default();
        let small = limits(4 << 10);
        assert_eq!(small.file_bytes, engine.file_bytes);
        assert_eq!(small.structural, engine.structural);
        assert_eq!(small.entries, engine.entries);
        assert_eq!(small.chain_entries, engine.chain_entries);
        // No one length lies between every pair of bounds.
        assert_eq!(limits(1 << 30).file_bytes, 1 << 30);
        assert_eq!(limits(16 << 20).structural, 16 * (16 << 20));
        let middle = limits(2 << 20);
        assert_eq!(middle.entries, (2 << 20) / 4);
        assert_eq!(middle.chain_entries, 4 * ((2 << 20) / 4));
        let large = limits(3 << 30);
        assert_eq!(large.file_bytes, 2 << 30);
        assert_eq!(large.structural, 512 << 20);
        assert_eq!(large.entries, 1_000_000);
        assert_eq!(large.chain_entries, 4_000_000);
    }

    /// a file is refused by its length where the engine would
    /// refuse it, in the engine's own words.
    #[test]
    fn a_file_is_refused_by_its_length_as_the_engine_does() {
        let longest = LONGEST_PDF as u64;
        assert!(length_refused(longest).is_none());
        let ours = length_refused(longest + 1).expect("one byte more is refused");
        let small = ifpdf_model::Limits {
            file_bytes: 5,
            ..ifpdf_model::Limits::default()
        };
        let ten = ifpdf_model::Bytes::from(vec![b' '; 10]);
        let off = ifpdf_model::Repair::off();
        let Err(engine) = ifpdf_model::Document::open_gs_reading(ten, &small, off) else {
            panic!("the engine refuses it");
        };
        assert_eq!(ours.to_string(), engine.to_string());
    }
}
