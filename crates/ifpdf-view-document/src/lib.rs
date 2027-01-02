//! Documents of ifPDF View: a PDF open from bytes over the engine's model (`ifpdf_model`), with
//! its pages; later its boxes, inks, layers, file information and remarks.
//!
//! It never reads a file or talks to a host: the session reads bytes through the host contract
//! and hands them here, so a server opens documents with no contract at all. Its test
//! `tests/engine.rs` proves the link with the engine by opening a PDF built in the test.
//!
//!
//!
//! - G1, the screen fence: only the crates of the window, `ifpdf-view` and `ifpdf-window`, of the page,
//!   `ifpdf-page`, and of the look with its widgets, `ifpdf-ui`, depend, in any way, on the toolkit,
//!   windowing, graphics, accessibility and menu packages (`masonry*`, `winit`, `wgpu`, `vello*`,
//!   `muda`, `accesskit*`); every other crate builds and tests with no display.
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
//!
//!
//!
//! a document whose pages show their whole media box ([`Document::by_media`]).
//!
//! a document whose pages are shown turned by any angle ([`Document::tilted`]).
//!
//! a document seen through a CMYK profile an extension gives ([`Document::under`]).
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

mod color_walk;
pub mod comments;
mod file_info;
mod format;
mod given_profile;
mod ink_list;
mod ink_methods;
mod inks;
mod intent_profile;
mod layers;
mod made;
mod media_box;
mod print_colors;
mod screens;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
mod tilt;
mod values;

pub use color_walk::{
    Begun, ColorClass, ColorFacts, ColorWalk, NotRead, ObjectKind, PageColors, UnreadProfile,
    WalkEnd, WalkProfile, WalkStop,
};
pub use file_info::{Claims, FileInfo, Refused};
pub use format::{
    FormatError, FormatFile, FormatInfo, FormatInk, FormatPage, format_hash, pages_hash,
};
pub use given_profile::{GivenProfile, ProfileRefused};
pub use ifpdf_conform::{Carrier, Claim};
pub use ifpdf_info as info;
pub use inks::{DocumentInk, Ink, InkKind, PROCESS, definitions_told, inks};
pub use intent_profile::{
    ChosenProfile, IntentProfile, MANY_PROFILES, NotUsed, ProfilesUnread, choose_profile,
};
pub use layers::{InkSteps, Layer, Layers, Node, Step};
pub use made::MadeOf;
pub use print_colors::{Differing, PrintColors};
pub use screens::{Dot, ScreenLabel, Screens};
pub use tilt::Tilt;
pub use values::{
    Applied, FileInk, FileKind, FileOrder, FileValues, Origin, Reading, source_order,
};

/// Whether the bounds against a PDF bomb hold at an opening ([`limits`]): a file whose structure
/// declares or unpacks to far more than its length accounts for, by the engine's shares of the
/// length, is refused with `pdf.limit`. The person may turn them off for a test (the Debug drawer).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Guard {
    #[default]
    On,
    Off,
}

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
    /// [`Document::color_walk`], made at its first call.
    colors: Arc<color_walk::Made>,
    /// [`Document::given`].
    given: Option<Arc<GivenProfile>>,
    /// [`Document::shows_media`].
    media: bool,
    /// [`Document::tilt`].
    tilt: Tilt,
    /// [`Document::cropped`].
    cropped: Arc<media_box::Cropped>,
}

impl std::fmt::Debug for Document {
    /// Nothing of what is in the file: its length and the angle it is shown at.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (f.debug_struct("Document"))
            .field("bytes", &self.bytes)
            .field("tilt", &self.tilt)
            .finish_non_exhaustive()
    }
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
        Document::read(ifpdf_model::Bytes::from(bytes), Guard::On)
    }

    /// [`Document::open`] of bytes another thread may still read, with no copy of them, and with
    /// `guard` in place of the protection that [`Document::open`] always has.
    pub fn open_shared(bytes: Arc<Vec<u8>>, guard: Guard) -> Result<Document, ifpdf_model::Error> {
        Document::read(ifpdf_model::Bytes::from_owner(bytes), guard)
    }

    /// The document of `pdf`, which an extension made of the file `made` tells of: opened as any PDF
    /// is, and [`Document::bytes`] and [`Document::file_hash`] are that file's.
    pub fn open_made(pdf: Vec<u8>, made: MadeOf) -> Result<Document, ifpdf_model::Error> {
        Document::open_made_guarded(pdf, made, Guard::On)
    }

    /// [`Document::open_made`] with `guard`.
    pub fn open_made_guarded(
        pdf: Vec<u8>,
        made: MadeOf,
        guard: Guard,
    ) -> Result<Document, ifpdf_model::Error> {
        let opened = Document::read(ifpdf_model::Bytes::from(pdf), guard)?;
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

    fn read(bytes: ifpdf_model::Bytes, guard: Guard) -> Result<Document, ifpdf_model::Error> {
        let length = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        let limits = limits(bytes.len(), guard);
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
            colors: Arc::default(),
            given: None,
            media: false,
            tilt: Tilt::NONE,
            cropped: Arc::default(),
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
            colors: Arc::default(),
            given: None,
            media: false,
            tilt: Tilt::NONE,
            cropped: Arc::default(),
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
    /// reader's in it ([`format_hash`]), and for a made PDF that of the PDF, with a word of its own
    /// where the pages are of lines alone ([`MadeOf::lines`]): the cache of its plates is keyed by it,
    /// so another file's tiles are never shown for this one. What names the file itself is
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
/// large catalogs pass them. A very large file may be heavy, but it opens: none of the bounds
/// raised here has a ceiling of its own. The fields not named here stay the engine's.
///
/// What stops a small file that declares or unpacks to far more than it carries is the engine's:
/// its two shares by the file's length ([`ifpdf_model::Limits::by_length`]), one of the memory of
/// the cross-reference index, charged before it is taken, one of what the cross-reference and
/// object streams unpack to. View's numbers only keep the engine's counts from refusing a large
/// file.
///
/// With `guard` off the bounds on the structure are [`UNBOUNDED`] and the two shares are lifted;
/// the nesting's `depth` (the stack), `header_window` and `file_bytes` stay, as does `cache_items`,
/// which protects nothing.
fn limits(length: usize, guard: Guard) -> ifpdf_model::Limits {
    let engine = ifpdf_model::Limits::default();


    let objects = length / 4;
    let guarded = ifpdf_model::Limits {
        // The file itself, whatever its length: how long a file may be was asked before it was read
        // ([`length_refused`]). The same bound caps what a file can make the engine copy or hold
        // (names and strings of annotations and output intents, the labels of the layer tree,
        // edits).
        file_bytes: length.max(engine.file_bytes),
        entries: engine.entries.max(objects),
        // Four full sections, the engine's ratio to `entries`.
        chain_entries: engine.chain_entries.max(4 * objects),
        // A page tree of one node has all its pages in one `/Kids` array. By the objects of the
        // length, not by `entries`: a small file needs no more than the engine gives.
        items: engine.items.max(objects),
        value_items: engine.value_items.max(objects),
        // The build of the document view reads the page tree, whose items grow with the objects.
        open_items: engine.open_items.max(4 * objects),
        // The engine takes the lesser of each and its share by the length: only its ceiling, which
        // would refuse a long sound file, is lifted here.
        structural: UNBOUNDED,
        index_bytes: UNBOUNDED,
        ..engine
    };
    match guard {
        Guard::On => guarded,
        Guard::Off => ifpdf_model::Limits {
            entries: UNBOUNDED,
            chain_entries: UNBOUNDED,
            sections: UNBOUNDED,
            items: UNBOUNDED,
            value_items: UNBOUNDED,
            open_items: UNBOUNDED,
            by_length: false,
            ..guarded
        },
    }
}

/// Why a PDF is not opened: the engine's `code` and whole `reason`, for the log and automation, and
/// `why`, by which the texts choose what the person reads (`pdf-why-<why>`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotOpened {
    pub code: &'static str,
    pub reason: String,
    pub why: &'static str,
}

/// The refusal of a file opened under `guard`: `bomb` only where [`limits`] without the guard would
/// lift the bound. The nesting's stays, and the engine gives it no code of its own: it is told by
/// its message. An impossible `/Size` of a cross-reference stream is `bomb` too, though no guard
/// lifts it: the opening without the guard then says `large`.
pub fn refused(error: &ifpdf_model::Error, guard: Guard) -> NotOpened {
    use ifpdf_model::ErrorKind;
    let why = match error.kind {
        ErrorKind::Malformed => "damaged",
        ErrorKind::Encrypted => "encrypted",
        ErrorKind::Limit if guard == Guard::On && !error.message.contains(NESTED) => "bomb",
        ErrorKind::Limit => "large",
        _ => "unsupported",
    };
    NotOpened {
        code: error.code(),
        reason: error.to_string(),
        why,
    }
}

/// The engine's words for a value nested past `Limits::depth`.
const NESTED: &str = "nested too deeply";

/// A bound no real file reaches, far enough from the end of `usize` that no sum in the engine
/// overflows.
const UNBOUNDED: usize = 1 << 40;

/// The longest PDF that opens on any machine, whatever its memory, and the longest one an extension
/// makes, in bytes: 2 GiB.
pub const LONGEST_PDF: usize = 2 << 30;

/// The engine's error for a PDF of `length` bytes that it refuses by its length alone, told before
/// the file is read; none for one of at most `longest`.
pub fn length_refused(length: u64, longest: u64) -> Option<ifpdf_model::Error> {
    (length > longest)
        .then(|| ifpdf_model::Error::new(ifpdf_model::ErrorKind::Limit, "file size limit exceeded"))
}

/// The SHA-256 of `bytes`: a document's [`Document::hash`].
///
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ifpdf_model::{Error, ErrorKind};

    use super::{Document, Guard, UNBOUNDED, length_refused, limits, refused};
    use crate::testing::{deep_pdf, info_pdf, many_entries_pdf};

    /// A small file keeps the engine's defaults but for the two ceilings its shares by the length
    /// stand under; a larger one gets each count the engine's falls short of, by its length, with no
    /// ceiling.
    #[test]
    fn limits_go_by_the_files_length() {
        let engine = ifpdf_model::Limits {
            structural: UNBOUNDED,
            index_bytes: UNBOUNDED,
            ..ifpdf_model::Limits::default()
        };
        let limits = |length| limits(length, Guard::On);
        assert_eq!(limits(4 << 10), engine);
        // The objects of the length pass the engine's items, not yet its entries.
        let objects = (16 << 20) / 4;
        assert_eq!(
            limits(16 << 20),
            ifpdf_model::Limits {
                items: objects,
                value_items: objects,
                open_items: 4 * objects,
                ..engine
            }
        );
        // A roll of 20 m, well over what any machine opens.
        let long = 4_464_022_973;
        let objects = long / 4;
        assert_eq!(
            limits(long),
            ifpdf_model::Limits {
                file_bytes: long,
                entries: objects,
                chain_entries: 4 * objects,
                items: objects,
                value_items: objects,
                open_items: 4 * objects,
                ..engine
            }
        );
    }

    /// A small file whose xref stream declares more entries than the engine takes is refused
    /// protected and opens unprotected; a nesting past the engine's depth, which bounds the
    /// stack, is refused in both.
    #[test]
    fn the_guard_off_lifts_every_bound_but_the_depth() {
        let open = |pdf: Vec<u8>, guard| Document::open_shared(Arc::new(pdf), guard);
        let limit = "pdf.limit";
        let bomb = open(many_entries_pdf(), Guard::On).expect_err("refused");
        assert_eq!(bomb.code(), limit);
        assert_eq!(refused(&bomb, Guard::On).why, "bomb");
        let opened = open(many_entries_pdf(), Guard::Off).expect("opens");
        assert_eq!(opened.page_count(), 1);
        // The other bounds, that no small file here reaches: every one on the structure is lifted,
        // the rest stay as they are with the protection on.
        let length = 4 << 10;
        assert_eq!(
            limits(length, Guard::Off),
            ifpdf_model::Limits {
                entries: UNBOUNDED,
                chain_entries: UNBOUNDED,
                sections: UNBOUNDED,
                items: UNBOUNDED,
                value_items: UNBOUNDED,
                structural: UNBOUNDED,
                index_bytes: UNBOUNDED,
                by_length: false,
                open_items: UNBOUNDED,
                ..limits(length, Guard::On)
            }
        );
        for guard in [Guard::On, Guard::Off] {
            let deep = open(deep_pdf(), guard).expect_err("refused");
            assert_eq!(deep.code(), limit, "{guard:?}");
            assert_eq!(refused(&deep, guard).why, "large", "{guard:?}");
        }
    }

    /// Each kind of the engine's refusal has its words, and only a bound the guard sets names it.
    #[test]
    fn a_refusal_says_why_by_its_kind_and_the_guard() {
        let rows = [
            (ErrorKind::Malformed, Guard::On, "damaged"),
            (ErrorKind::Encrypted, Guard::On, "encrypted"),
            (ErrorKind::Unsupported, Guard::On, "unsupported"),
            (ErrorKind::Argument, Guard::On, "unsupported"),
            (ErrorKind::Limit, Guard::On, "bomb"),
            (ErrorKind::Limit, Guard::Off, "large"),
        ];
        for (kind, guard, why) in rows {
            let error = Error::new(kind, "the engine's words");
            let told = refused(&error, guard);
            assert_eq!(told.why, why, "{kind:?}, {guard:?}");
            assert_eq!((told.code, told.reason), (error.code(), error.to_string()));
        }
    }




    #[test]
    fn files_beside_the_document_are_not_read() {
        let document = Document::open(info_pdf()).expect("the file opens");
        assert!(document.engine().expect("a PDF").external_files_off());
    }

    /// a file is refused by its length where the engine would
    /// refuse it, in the engine's own words.
    #[test]
    fn a_file_is_refused_by_its_length_as_the_engine_does() {
        assert!(length_refused(5, 5).is_none());
        let ours = length_refused(6, 5).expect("one byte more is refused");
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
