//! A document that is not a PDF: the
//! pages, inks and plates a format's reader gives of a file, in the terms of the engine's tiles,
//! so the drawing, the tile cache, the ink list and the Inkspector work over it unchanged.
//!
//! A page is `size` points, its rectangles left, top, right, bottom in points from its top left
//! corner, y down. A plate's sample is the mean ink over its pixel, 0 none, 255 full. An ink named
//! `Cyan`, `Magenta`, `Yellow` or `Black` is the process ink; any other name is a spot ink.

use std::collections::BTreeMap;

use ifpdf_host::Cancel;
use sha2::{Digest as _, Sha256};

use crate::info::{Data, DefSource, FileData, InkData, InkDefData, MetadataData, Pages, Report};
use crate::inks::PROCESS;
use crate::{Claims, Document, FileInfo, FileValues, Layers, Screens, Tilt, info};

/// A file open by a format's reader. What it says of the file is checked before a document is
/// made of it: one page at least, the inks of a page distinct places in [`FormatFile::inks`].
pub trait FormatFile: Send + Sync {
    /// The format's name as it is shown.
    fn format(&self) -> &str;
    /// The pages, in order.
    fn pages(&self) -> &[FormatPage];
    /// The inks of the file, in order.
    fn inks(&self) -> &[FormatInk];
    /// The most draws at once.
    fn at_once(&self) -> usize {
        1
    }
    /// Whether its reader draws a page at any angle; else [`FormatFile::draw`] is asked for upright
    /// pages alone.
    fn turns(&self) -> bool {
        false
    }
    /// The plates of `region` (left, top, right, bottom, pixels) of `page` (from 1), turned by `tilt`,
    /// at `ppi`: one for each of the page's inks, in their order there, row by row. The region is in
    /// the raster of the box about the turned page ([`Tilt::size`], [`Tilt::affine`]), which stands on
    /// its top row.
    fn draw(
        &self,
        page: usize,
        ppi: u32,
        tilt: Tilt,
        region: [u32; 4],
        cancel: &Cancel,
    ) -> Result<Vec<Vec<u8>>, FormatError>;
    /// The id of the extension whose reader it is; empty for none.
    fn extension(&self) -> &str {
        ""
    }
    /// Whether the files it read beside the opened one are on the disk as it read them: asked by a
    /// reload whose opened file is as it was. Gives up as `stop` is set.
    fn stands(&self, _stop: &Cancel) -> bool {
        true
    }
    /// Lets go of what it keeps between draws where nothing may be asked of its reader now.
    fn release(&self) {}
}

/// A page of such a file.
#[derive(Clone, Debug, PartialEq)]
pub struct FormatPage {
    pub name: Option<String>,
    /// The width and height, points.
    pub size: [f64; 2],
    pub bleed: Option<[f64; 4]>,
    pub trim: Option<[f64; 4]>,
    /// The page's inks, places in [`FormatFile::inks`].
    pub inks: Vec<usize>,
    /// Where the top left corner of the opened file's own page lies on it, points.
    pub anchor: [f64; 2],
}

/// An ink of such a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormatInk {
    pub name: String,
    /// Its CMYK at 100 %, tenths of a percent; none where the file gives none. A process ink's is
    /// its own whatever is here.
    pub cmyk: Option<[u32; 4]>,
}

impl FormatInk {
    /// Its place among the four process inks.
    pub fn process(&self) -> Option<usize> {
        PROCESS.iter().position(|name| *name == self.name)
    }
}

/// Why a region was not drawn.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormatError {
    Canceled,
    /// View's error: its code and its arguments by name.
    Refused {
        code: &'static str,
        args: Vec<(&'static str, String)>,
    },
}

/// What the file information says of a file that is not a PDF: its format's name, and the name of
/// each page that has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormatInfo {
    pub name: String,
    pub pages: Vec<Option<String>>,
}

/// [`Document::hash`] of a file a reader opened: SHA-256 over the file's SHA-256,
/// the reader's own (zeros for a built-in one), the format's id, a zero byte and the extension's
/// version, so another reader's tiles are never shown for this one's.
pub fn format_hash(file: [u8; 32], reader: [u8; 32], format: &str, version: &str) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(file);
    hash.update(reader);
    hash.update(format.as_bytes());
    hash.update([0]);
    hash.update(version.as_bytes());
    hash.finalize().into()
}

/// [`Document::hash`] of a file whose pages a reader describes: `by_reader` ([`format_hash`]) and
/// `described`, one text of all else the pictures hang on: the pages and inks, the person's answer, the
/// files beside.
pub fn pages_hash(by_reader: [u8; 32], described: &str) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(by_reader);
    hash.update(described.as_bytes());
    hash.finalize().into()
}

/// The numbers of the pages that hold the ink `index`, as ranges from 1.
fn pages_of(file: &dyn FormatFile, index: usize) -> Pages {
    let mut ranges: Pages = Vec::new();
    for (number, page) in (1u32..).zip(file.pages()) {
        if !page.inks.contains(&index) {
            continue;
        }
        match ranges.last_mut() {
            Some([_, last]) if *last + 1 == number => *last = number,
            _ => ranges.push([number, number]),
        }
    }
    ranges
}

/// The ink's record, as the engine gathers one of a PDF: the place in the plate order after the
/// four process inks, one definition with its CMYK.
fn ink_data(file: &dyn FormatFile, index: usize, ink: &FormatInk) -> InkData {
    let pages = pages_of(file, index);
    let place = |index: usize| u32::try_from(index).unwrap_or(u32::MAX);
    let process = ink.process();
    let definition = |[c, m, y, k]: [u32; 4]| InkDefData {
        source: DefSource::Separation,
        alternate: "DeviceCMYK".to_string(),
        components: 4,
        function: None,
        equivalent: Some([c, m, y, k].map(|tenths| f64::from(tenths.min(1000)) / 1000.0)),
        pages: pages.clone(),
    };
    InkData {
        name: ink.name.clone(),
        kind: match process {
            Some(_) => info::InkKind::Process,
            None => info::InkKind::Spot,
        },
        plates: process.is_none().then(|| pages.clone()),
        painted: Some(pages.clone()),
        dropped: None,
        order: process.map_or(place(index).saturating_add(5), |at| place(at) + 1),
        definitions: match process {
            Some(_) => Vec::new(),
            None => ink.cmyk.map(definition).into_iter().collect(),
        },
        mixing: Vec::new(),
    }
}

impl Document {
    /// The file information of a file that is not a PDF: its inks and its format; the
    /// lists only a PDF has are empty, never refused.
    pub(crate) fn format_info(&self, file: &dyn FormatFile) -> FileInfo {
        let count = u32::try_from(file.pages().len()).unwrap_or(u32::MAX);
        let inks: Vec<InkData> = (file.inks().iter().enumerate())
            .map(|(index, ink)| ink_data(file, index, ink))
            .collect();
        let document_inks = crate::inks::of_format(&inks);
        let data = Data {
            schema: info::SCHEMA,
            file: FileData {
                bytes: self.bytes(),
                sha256: String::new(),
                header: String::new(),
                version: String::new(),
                catalog_version: None,
                id: None,
                repairs: Vec::new(),
            },
            page_count: count,
            unread: Vec::new(),
            document_info: BTreeMap::new(),
            document_info_kinds: BTreeMap::new(),
            xmp: false,
            metadata: MetadataData {
                read: false,
                gts_pdfx_version: None,
                trapped: None,
            },
            output_intents: Vec::new(),
            page_output_intents: Vec::new(),
            layers: Vec::new(),
            layer_config: None,
            alternate_configs: Vec::new(),
            pages: Vec::new(),
            inks,
            color_spaces: Vec::new(),
            profiles: Vec::new(),
            fonts: Vec::new(),
            images: Vec::new(),
            trees: None,
            screening: None,
            layer_inks: None,
            ink_values: None,
            forms: None,
            features_shown: None,
        };
        FileInfo {
            bytes: self.bytes(),
            version: String::new(),
            header: String::new(),
            claims: Ok(Claims {
                claims: Vec::new(),
                notes: Vec::new(),
            }),
            report: Ok(Report {
                data,
                notes: Vec::new(),
            }),
            intents_refused: None,
            profiles_unread: Vec::new(),
            page_profiles_unread: Vec::new(),
            layers: Ok(Layers::default()),
            configurations: Vec::new(),
            configurations_left: 0,
            memberships: Vec::new(),
            values: FileValues::default(),
            screens: Screens::default(),
            document_inks,
            format: Some(FormatInfo {
                name: file.format().to_string(),
                pages: file.pages().iter().map(|page| page.name.clone()).collect(),
            }),
            made: None,
        }
    }
}
