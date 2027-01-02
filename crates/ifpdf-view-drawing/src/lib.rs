//! Pictures of pages for a screen: tiles of the
//! engine's averaged plates at a view's exact ppi ([`Render::plates`], [`fetch`]), cached by the
//! file's hash in memory ([`TileCache`]) and on disk ([`TileStore`]); the composite of the shown
//! inks by the engine, each spot ink multiplied over the process ones, with the display colors
//! multiplied over it, in words of a wide RGB ([`Render::composite`]), one image per view
//! ([`ViewImage`]) and the live trial of a color ([`trial_split`], [`apply_trial`],
//! [`apply_levels`]); the page's size, raster and boxes, with cancellation and the engine's store
//! of decoded parts kept between renders ([`Kept`]).
//!
//! The picture's color goes through the profile the file names its printing condition by, or the
//! built-in one; the objects in RGB, Lab and ICC-based
//! colors come into its inks with black point compensation, as its inks come to the screen.
//!
//! Where nothing else converts the picture for its display, the Window sends its colors through
//! [`ScreenTable`], made from the display's profile.
//!
//! It never touches the window or the graphics card: the Window composes the tiles, and a host
//! builds the same tiles on a server. Every picture is a preview in sRGB until View's own color
//! conversion to the display, never called a proof.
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
//! A picture is drawn by `ppi` alone, never by `ifpdf_render::Options::resolution`, so its level is
//! `ppi / 72`. The document's store keeps the page's ink list
//! across `ppi`, not across `resolution`, which is a part of the list's key: by it the first
//! picture at every new scale would read the page's content once more.
//!
//! A page's boxes ([`Render::boxes`]) are the engine model's effective boxes mapped by the matrix
//! the picture is drawn by, so the boxes, the size and the picture share one geometry.
//!
//!
//! A file that is not a PDF is drawn by its format's reader, in the module `format`.
//!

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

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use ifpdf_host::Cancel;
use ifpdf_model::{AnnotationChoice, BoxKind};
use ifpdf_preview::{PreviewOptions, Show};
use ifpdf_render::{
    ColorLimits, KeptDocument, KeptStats, Limits, Options, Plane, Plates, Profiles, Window,
};
use ifpdf_view_document::comments::{Comments, Stopped};
use ifpdf_view_document::{ColorWalk, Document, FileInfo, Tilt, WalkEnd, WalkStop};

mod areas;
mod channels;
mod colors;
mod comments;
mod compose;
mod cover;
mod cut;
mod dashes;
mod edge;
mod field;
mod fills;
mod finer;
mod format;
mod geometry;
mod large;
mod letters;
mod light;
mod lines;
mod notes;
mod overview;
mod paints_out;
mod passes;
mod print;
mod readers;
mod screen;
mod shift;
mod store;
mod strips;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
mod tiles;
mod walk;
mod wide;
mod widths;
mod wire;
pub mod work;

/// The most pixels a side of a page's raster the engine draws.
pub use ifpdf_raster::MAX_SIDE;

pub use areas::{AreaCell, AreaPlanes, Areas, area_layer, area_over, area_planes};
pub use colors::{
    Conversion, OwnColor, PictureProfile, file_sha256, given, kept_intent, output_key,
    output_profile, picked_tints, picture_sha256, plates_key, prepare, simulation_sha256,
};
pub use comments::{CommentArea, CommentLayer, MARGIN, comment_regions};
pub use compose::{
    Beneath, Composite, Look, OVER, ShownInk, ShownInks, ViewImage, apply_trial, black, fade_over,
    mark_over, on_substrate, outline_over, trial_split,
};
pub use cover::{
    CHECKER_CELL, CHECKER_DARK, CHECKER_LIGHT, Covered, InkKind, METALLIZED, SUBSTRATE_NEAR,
    SUBSTRATE_SHADE, SUBSTRATE_WHITE, Substrate, SubstrateKind, VARNISH_STRENGTH, cover, shade,
};
pub use cut::{CUT_NEAR, Class, Cut, CutEdge, CutFace, CutPlace, Mask};
pub use field::{Field, Repeat, Run};
pub use finer::{FINER_BYTES, FINER_RATIO, Finer, finer};
use geometry::geometry_error;
pub use geometry::{InkRing, LayerPlace, Painted, PaintedEdge, Strokes};
pub use letters::{LETTER_GLYPHS, LetterFont, LetterRun, Letters};
pub use light::{
    LeveledBase, Overlay, TrialLevels, apply_levels, even_covered, shaded, simulate, trial_levels,
};
pub use lines::{Lines, lines_over};
pub use notes::{
    CmykProfile, Defect, Kind, NOT_DRAWN_YET_CODE, NoteRecords, Omission, PageNote, PageNotes,
    Reason, Repair, RepairReason,
};
pub use overview::{OVERVIEW, overview};
pub use paints_out::{PaintNames, PaintsOut};
pub use passes::next_window;
pub use print::{Print, Table, print};
#[cfg(any(test, feature = "testing"))]
pub use screen::screen_testing;
pub use screen::{DITHER, ScreenError, ScreenTable};
pub use shift::{GAP, OVERLAP, Offsets, Part, faults, moved, part, printed, printed_cells};
pub use store::{
    AccessLists, DiskPlace, ENGINE_REV, Found as FoundBeside, LevelCells, Own, Queued, StoredLevel,
    TILE_DISK_BYTES, TILE_FORMAT, TileStore,
};
pub use tiles::{
    AroundCall, CacheStats, Drawn, Drew, Dropped, FREED_AT_ONCE, GROUND_PIXELS, GROUND_SIDE,
    ImageFilter, LayerChoice, LineWeight, MapCall, ObjectProfiles, PREVIEW_OPTIONS, Plate,
    PlatesRequest, ROUGH_K, Ring, Samples, TILE_CACHE_BYTES, Tile, TileCache, TileKey, blocks,
    cells_area, center_out, fetch, ground_ppi, in_map_call, in_memory, lacking, lacking_near,
    lookup, quick_first, render_around, render_awaiting, render_level, render_map, render_missing,
    tile_cells, tile_region,
};
pub use wide::WideColor;
pub use widths::Widths;
pub use wire::wire_mask;

use large::Large;
use walk::{Walk, Walks};

/// The side of a tile in device pixels: one grid in memory, on disk and in the surface; an
/// engine call asks a block of 1 × 1, 2 × 2 or 4 × 4 of them.
pub const TILE_SIDE: u32 = 256;

/// A rectangle of a page raster at a ppi, in device pixels from its top left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Why a picture was not drawn. A canceled request is dropped silently; a refused page is
/// shown as an error.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DrawError {
    Canceled,
    /// The engine's or this crate's code (`draw.page`, `draw.region`, `draw.bits`, `draw.empty`,
    /// `draw.lines`) and message.
    Refused {
        code: &'static str,
        message: String,
    },
    /// The reader of a file that is not a PDF gave no picture: the code of View's error and its
    /// arguments by name.
    Reader {
        code: &'static str,
        args: Vec<(&'static str, String)>,
    },
}

impl fmt::Display for DrawError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DrawError::Canceled => write!(f, "draw.canceled: the request was canceled"),
            DrawError::Refused { code, message } => write!(f, "{code}: {message}"),
            DrawError::Reader { code, args } => {
                write!(f, "{code}:")?;
                (args.iter()).try_for_each(|(name, value)| write!(f, " {name}={value}"))
            }
        }
    }
}

impl std::error::Error for DrawError {}

/// The bytes of the engine's store of decoded page parts per open document, outside
/// `limits.memory` (`ifpdf_render::KeptDocument`), when the machine's memory is unknown: the
/// session's limit is a quarter of the memory.
pub const KEPT_BYTES: u64 = 2 << 30;

/// The most bytes of a cut page record (a render that cut an image or a shading draw to its
/// window) a window's store keeps (`ifpdf_render::Limits::cut_page_bytes`). Such a record serves
/// only its own window again, at its own ppi and k, and View serves that window from its tiles;
/// at 150 ppi on a production sheet one added 274.0 to 890.6 MiB a window.
///
///
///
///
pub const CUT_PAGE_BYTES: u64 = 0;

/// The engine's store of decoded page parts kept between the pictures of one document, the
/// bound of its cut page records, the renders' `limits.cut_page_bytes` (`preview_options`), what an
/// image of a marked page may take ([`large`]), and for a window's store the walks of the document's
/// pages; a clone shares the store. Empty for a file that is not a PDF.
#[derive(Clone)]
pub struct Kept {
    store: Option<KeptDocument>,
    cut_page_bytes: u64,
    /// The most bytes of one image of a marked page, never under the engine's own limit. A part of
    /// the key an image is kept by, so it stays as it was made.
    ///
    image_bytes: u64,
    /// The pages the engine refused for an image.
    large: Arc<Large>,
    /// Whether the one call this clone was made for goes under the raised limits: a page marked
    /// while the call runs changes nothing in it. None outside a call, where the mark tells.
    raised: Option<bool>,
    /// The holder of the pages' walks; none in a
    /// store that is not a window's, whose tiles are read and never shown.
    walks: Option<Arc<Walks<Painted>>>,
    /// The holder is another store's, which counts its bytes.
    shares: bool,
    /// The renders' `limits.memory`, a tight one in place of the engine's own.
    #[cfg(test)]
    memory: Option<u64>,
    /// The engine's own `limits.image_bytes`, a small one in its place.
    #[cfg(test)]
    engine_images: Option<u64>,
}

/// The walk of a page as a window holds it: while it lives, every taker of the page finds it.
#[derive(Clone)]
pub struct PageWalk {
    walk: Arc<Walk<Painted>>,
    painted: Arc<Painted>,
}

impl PageWalk {
    /// What was walked, shared by all who hold the walk.
    pub fn painted(&self) -> &Arc<Painted> {
        &self.painted
    }

    /// What was walked, the walk itself let go of at once: nobody finds or counts it by this hold
    /// any more, whenever the page's memory is freed.
    pub fn into_painted(self) -> Arc<Painted> {
        self.painted
    }

    /// Whether two hold one walk.
    pub fn same(&self, other: &PageWalk) -> bool {
        Arc::ptr_eq(&self.walk, &other.walk)
    }
}

impl std::ops::Deref for PageWalk {
    type Target = Painted;

    fn deref(&self) -> &Painted {
        &self.painted
    }
}

impl fmt::Debug for PageWalk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.painted.fmt(f)
    }
}

impl Kept {
    /// A store for `document` holding at most `bytes`, its cut page records under the engine's
    /// default bound (every one kept): a store that is not a window's (a search's). A page of lines
    /// alone has no smooth ones in its tiles.
    pub fn new(document: &Document, bytes: u64) -> Kept {
        Kept {
            walks: None,
            ..Kept::with_cut_pages(document, bytes, Limits::default().cut_page_bytes)
        }
    }

    /// A store for `document` holding at most `bytes`, each cut page record kept only up to
    /// `cut_page_bytes` (a window's store: [`CUT_PAGE_BYTES`]). An image of a marked page may take all
    /// of it: one decoded whole that does not fit its store is decoded by every call.
    pub fn with_cut_pages(document: &Document, bytes: u64, cut_page_bytes: u64) -> Kept {
        Kept {
            store: (document.engine()).map(|engine| KeptDocument::new(engine.clone(), bytes)),
            cut_page_bytes,
            image_bytes: bytes.max(Limits::default().image_bytes),
            large: Arc::default(),
            raised: None,
            walks: Some(Arc::new(Walks::new())),
            shares: false,
            #[cfg(test)]
            memory: None,
            #[cfg(test)]
            engine_images: None,
        }
    }

    /// The store with the holder of `of`'s walks in place of its own: one document has one.
    pub fn with_walks_of(self, of: &Kept) -> Kept {
        Kept {
            walks: of.walks.clone(),
            shares: true,
            ..self
        }
    }

    /// The store with `of`'s limit on an image in place of its own: what the window draws is drawn
    /// in small too.
    pub fn with_image_limit_of(self, of: &Kept) -> Kept {
        Kept {
            image_bytes: of.image_bytes,
            ..self
        }
    }

    /// How far an image of a marked page may go past the engine's own limit, bytes.
    fn more_image_bytes(&self) -> u64 {
        #[cfg(not(test))]
        let engine = Limits::default().image_bytes;
        #[cfg(test)]
        let engine = (self.engine_images).unwrap_or(Limits::default().image_bytes);
        self.image_bytes.saturating_sub(engine)
    }

    /// Whether a call of `page` goes under the raised limits.
    fn raises(&self, page: usize) -> bool {
        self.raised.unwrap_or_else(|| self.large.marked(page))
    }

    /// The engine's counters of the store; none for a file that is not a PDF.
    fn counted(&self) -> KeptStats {
        self.store
            .as_ref()
            .map(KeptDocument::stats)
            .unwrap_or_default()
    }

    /// The walk of `page` of `document` under `layers` without `paints_out`, waited for until `cancel`
    /// is set: the one somebody holds, else one started here.
    pub fn walk(
        &self,
        document: &Document,
        page: usize,
        layers: &LayerChoice,
        paints_out: &PaintsOut,
        cancel: &Cancel,
    ) -> Result<PageWalk, DrawError> {
        let key = walk_key(document, page, layers, paints_out);
        self.joined(document, key, false, cancel)
    }

    /// [`Kept::walk`] for a reader whose answer is the same under any layers
    /// ([`Painted::ink_rings`]) and is the file's: any walk of the whole page does.
    pub fn walk_of_any_layers(
        &self,
        document: &Document,
        page: usize,
        layers: &LayerChoice,
        cancel: &Cancel,
    ) -> Result<PageWalk, DrawError> {
        let key = walk_key(document, page, layers, &PaintsOut::default());
        self.joined(document, key, true, cancel)
    }

    fn joined(
        &self,
        document: &Document,
        key: walk::Key,
        any_layers: bool,
        cancel: &Cancel,
    ) -> Result<PageWalk, DrawError> {
        let walked = walked(document, &key);
        let walk = match &self.walks {
            Some(walks) => walks.join(key, any_layers, walked),
            None => Walks::new().join(key, any_layers, walked),
        };
        let painted = walk.wait(cancel)?;
        Ok(PageWalk { walk, painted })
    }

    /// The walks of pages started for the document.
    pub fn walks_started(&self) -> u64 {
        self.walks.as_ref().map_or(0, |walks| walks.started())
    }

    /// The bytes the store holds, among them every walk of a page that somebody
    /// holds, once.
    pub fn held(&self) -> u64 {
        let walks = self.walks.as_ref().filter(|_| !self.shares);
        let walked = walks.map_or(0, |walks| walks.held(Painted::bytes));
        self.store_held().saturating_add(walked)
    }

    /// The bytes of the engine's store alone: what grows with the calls, for a walk is made once.
    pub fn store_held(&self) -> u64 {
        self.counted().held
    }

    /// The renders the store served from a page record.
    ///
    pub fn page_hits(&self) -> u64 {
        self.counted().page_hits
    }

    /// The renders the store served from a prepared page.
    ///
    pub fn prepared_hits(&self) -> u64 {
        self.counted().prepared_hits
    }

    /// The page records the store holds.
    pub fn pages(&self) -> u64 {
        self.counted().pages
    }

    /// The path sites and text paints those renders served by the outside work on record.
    ///
    pub fn shortcuts(&self) -> u64 {
        self.counted().shortcuts
    }

    /// The paints those renders passed without a visit, their boxes missing the window.
    ///
    pub fn units_skipped(&self) -> u64 {
        self.counted().units_skipped
    }

    /// The times a render took the page's ink list from the store in place of a pass over the
    /// content: the first one at another ppi, at another k, a rough one.
    ///
    pub fn census_hits(&self) -> u64 {
        self.counted().census_hits
    }

    /// The renders from a prepared page made again, for they refused after taking a shading or an
    /// image record from it.
    pub fn redone(&self) -> u64 {
        self.counted().redone
    }

    /// Whether a call of `page` has the program's turn for a decode of an image over the engine's
    /// limit ([`large`]): stopped, it would leave nothing of it.
    pub fn has_turn(&self, page: usize) -> bool {
        self.large.has_turn(page)
    }

    /// The store's counters that tell of an image over the engine's limit.
    fn counts(&self) -> large::Counts {
        let cleared = self.large.cleared();
        let stats = self.counted();
        large::Counts {
            held: stats.held,
            evicted: stats.evicted,
            resumed: stats.resumed,
            page_hits: stats.page_hits,
            cleared,
        }
    }

    /// Drops every entry of the store and the walk kept for the tiles; one that a
    /// window holds stays, and is counted.
    pub fn clear(&self) {
        if let Some(kept) = &self.store {
            self.large.clears(|| kept.clear());
        }
        if let Some(walks) = &self.walks {
            walks.clear();
        }
    }

    /// The store's counters now: a copy the engine makes
    /// under its store's lock.
    pub fn stats(&self) -> KeptCounts {
        let stats = self.counted();
        KeptCounts {
            held: stats.held,
            items: stats.items,
            pages: stats.pages,
            evicted: stats.evicted,
            hits: stats.hits,
            misses: stats.misses,
            page_hits: stats.page_hits,
            prepared_hits: stats.prepared_hits,
            prepared_held: stats.prepared_held,
            cut_pages_dropped: stats.cut_pages_dropped,
            image_misses: stats.image_misses,
            resumed: stats.resumed,
            alone: self.large.alone(),
        }
    }
}

/// A kept store's counters, View's own copy of the engine's (the timing log's `store`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeptCounts {
    pub held: u64,
    pub items: u64,
    pub pages: u64,
    pub evicted: u64,
    pub hits: u64,
    pub misses: u64,
    pub page_hits: u64,
    pub prepared_hits: u64,
    /// The bytes the prepared pages hold (of `held`).
    pub prepared_held: u64,
    /// The cut page records not kept, over the store's bound.
    pub cut_pages_dropped: u64,
    /// The looks for an image that found no record of it.
    pub image_misses: u64,
    /// The images drawn by the index of a Flate stream in place of a record.
    pub resumed: u64,
    /// The calls of pages with an image over the engine's limit that went one at a time
    /// ([`large`]): View's own count.
    pub alone: u64,
}

impl fmt::Debug for Kept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Kept")
    }
}

/// A painter of pages: the engine for the application and a server, a stub of fixed pixels for
/// the window's tests.
pub trait Render: Send + Sync {
    /// The plates of the request's region (on the tile grid, within the raster), cut into
    /// tiles, every key with the k the engine took.
    fn plates(&self, document: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError>;
    /// [`Self::plates`] with the engine's notes of the page:
    /// empty by default, as a stub has none.
    fn plates_noted(
        &self,
        document: &Document,
        request: &PlatesRequest,
    ) -> Result<(Vec<Tile>, PageNotes), DrawError> {
        self.plates(document, request)
            .map(|tiles| (tiles, PageNotes::default()))
    }
    /// Whether a [`Self::plates`] call over the request's region at its `max_k` goes over the page's
    /// content once: one that does not leaves nothing prepared for
    /// the next. `true` where that is not known, for the call is then made as it is.
    fn one_pass(&self, _: &Document, _: &PlatesRequest) -> bool {
        true
    }
    /// A tile's composite of the shown inks.
    fn composite(
        &self,
        document: &Document,
        tile: &Tile,
        shown: &ShownInks,
    ) -> Result<Composite<u16>, DrawError>;
    /// The color of an ink known by its CMYK `equivalent` alone, in all its tones; the last is the
    /// ink's square.
    fn tints(&self, document: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError>;
    /// A Lab D50 color as the page is composed in it.
    #[allow(clippy::wrong_self_convention)]
    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError>;
    /// The Lab D50 of a color.
    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError>;
    /// The sides in points of the box a picture shows, after `/UserUnit` and the `/Rotate` swap: of a
    /// document shown at an angle (`Document::tilted`) the box about the turned page.
    fn size(&self, document: &Document, page: usize) -> Result<[f64; 2], DrawError>;
    /// The width and height of the page raster at `ppi`, as a picture's region counts them.
    fn raster(&self, document: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError>;
    /// The page's boxes as shown upright, whatever angle the document is shown at; by default the
    /// engine's reading ([`engine_boxes`]).
    fn boxes(&self, document: &Document, page: usize) -> Result<PageBoxes, DrawError> {
        engine_boxes(document, page)
    }
    /// The file information; by default [`Document::info_for`] the profile of the document's plates
    /// ([`output_profile`]), which a set `cancel` ends soon.
    /// The session's one seam to the engine, so the tests' stubs reach the gathering too.
    fn info(&self, document: &Document, cancel: &Cancel) -> FileInfo {
        document.info_for(output_profile(document), cancel)
    }
    /// Walks `pages` for the facts of their colors and tells `ended` of each page begun, until
    /// `stop` ends it; by default [`ColorWalk::walk`] on as many of the machine's threads as a walk
    /// takes.
    fn color_walk(
        &self,
        walk: &ColorWalk,
        pages: &[u32],
        stop: &WalkStop,
        ended: &(dyn Fn(u32, WalkEnd) + Sync),
    ) {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        walk.walk(pages, cores.min(ColorWalk::THREADS), stop, ended);
    }
    /// The comments of the file, by default the Document crate's reader, which a set `cancel` ends.
    fn comments(&self, document: &Document, cancel: &Cancel) -> Result<Comments, Stopped> {
        ifpdf_view_document::comments::read(document, cancel)
    }
    /// Where the page with its comments differs from the page without them, which a set `cancel` ends;
    /// by default nowhere.
    fn comment_area(
        &self,
        _document: &Document,
        _page: usize,
        _cancel: &Cancel,
    ) -> Result<CommentArea, DrawError> {
        Ok(CommentArea::default())
    }
}

/// A rectangle as the page is shown: points from the top left of the box shown
/// ([`PageBoxes::shown`]), y down, after `/Rotate` and `/UserUnit`; left ≤ right, top ≤ bottom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShownRect {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl ShownRect {
    pub fn width(&self) -> f64 {
        self.right - self.left
    }

    pub fn height(&self) -> f64 {
        self.bottom - self.top
    }
}

/// One box of a page as shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShownBox {
    /// The effective box (ISO 32000-2:2020, 14.11.2).
    pub rect: ShownRect,
    /// Given in the file: Media always; Crop its own or inherited.
    pub declared: bool,
}

/// The five boxes of a page as shown, with its `/Rotate` and `/UserUnit`: of the page before the tilt
/// of the view (`Document::tilted`), for a slanted box has no rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageBoxes {
    pub media: ShownBox,
    pub crop: ShownBox,
    pub bleed: ShownBox,
    pub trim: ShownBox,
    pub art: ShownBox,
    /// The box the page is drawn by: the crop box, or the media box in a document that shows it whole
    /// (`Document::by_media`).
    pub shown: ShownRect,
    /// `/Rotate`: 0, 90, 180, 270.
    pub rotate: u16,
    /// `/UserUnit`, 1 when absent.
    pub user_unit: f64,
    /// The device matrix `[a, b, c, d, e, f]` of the page's geometry: default user space to
    /// points from the shown box's top left, y down (`x' = a·x + c·y + e`,
    /// `y' = b·x + d·y + f`), after `/Rotate` and `/UserUnit`; the boxes are shown by it. The
    /// points are exact: the engine's whole-pixel rounding of the raster's height at 72 ppi is
    /// taken out of `f` ([`engine_boxes`]), so the shown crop box's bottom stands at the page's
    /// own height (`Render::size`) and its top at 0, as in a picture at any finer ppi.
    pub device: [f64; 6],
}

impl PageBoxes {
    /// The crop box's top left in shown points, from the top left of the box shown: what a point kept
    /// or told is written from. Exactly 0, 0 where the crop box
    /// is the box shown.
    pub fn corner(&self) -> [f64; 2] {
        match self.shown == self.crop.rect {
            true => [0.0, 0.0],
            false => [self.crop.rect.left, self.crop.rect.top],
        }
    }

    /// The crop box where it is not the box shown: its frame is drawn then, the other boxes shown or
    /// not, for the page goes on past it.
    pub fn cropped(&self) -> Option<ShownRect> {
        (self.shown != self.crop.rect).then_some(self.crop.rect)
    }

    /// These boxes with the crop box alone given, for its frame to be drawn alone; none where the crop
    /// box is the box shown.
    pub fn crop_alone(&self) -> Option<PageBoxes> {
        let not = |of: ShownBox| ShownBox {
            declared: false,
            ..of
        };
        self.cropped().map(|_| PageBoxes {
            media: not(self.media),
            bleed: not(self.bleed),
            trim: not(self.trim),
            art: not(self.art),
            ..*self
        })
    }

    /// The declared boxes in the order they are drawn, Media, Crop, Bleed, Trim, Art, each with its
    /// place in that order: the one list of what the page shows of them and of what an end of a
    /// measure snaps to.
    pub fn declared(&self) -> impl Iterator<Item = (usize, ShownRect)> + use<> {
        let all = [self.media, self.crop, self.bleed, self.trim, self.art];
        (all.into_iter().enumerate())
            .filter_map(|(index, shown)| shown.declared.then_some((index, shown.rect)))
    }
}

/// The engine's reading of a PDF page's boxes (a file that is not a PDF gives its own): each box the model's effective box, `declared` when
/// the model has it declared; the four corners through the device matrix of the page's geometry
/// at 72 ppi (whose pixels are points), the matrix the picture is drawn by, less the engine's
/// rounding; the shown rectangle is their bounds. A box whose corners or whose shown width or
/// height are not finite is refused as `draw.boxes`.
///
/// The engine rounds the raster's height to whole pixels at every ppi and stands the page on the
/// raster's bottom row, so at 72 ppi the rows of the matrix are moved by up to half a point from
/// the page's own: a picture at a finer ppi has the same rounding as a part of its pixel. The
/// matrix's translation `f` is the raster's height plus terms that are exact, so the rounding
/// is taken out of `f` alone: the page's height less the raster's.
///
/// Of a document shown by its media boxes (`Document::by_media`) the matrix and the box shown go by
/// those, and the five boxes are the file's.
pub fn engine_boxes(document: &Document, page: usize) -> Result<PageBoxes, DrawError> {
    if let Some(file) = document.format() {
        return format::boxes(file.as_ref(), page);
    }
    let page = page_of(document, page)?;
    let media = document.shows_media();
    let geometry = ifpdf_render::geometry(&page, &box_options(media, Tilt::NONE, 72))
        .map_err(engine_error)?
        .value;
    let height = geometry
        .media
        .map(|media| media.size[1])
        .ok_or_else(|| refused("draw.empty", "the page has no box"))?;
    let mut device = geometry.device;
    device[5] += height - f64::from(geometry.height);
    let [a, b, c, d, e, f] = device;
    let model = |error: ifpdf_model::Error| refused(error.code(), error);
    let through = |kind: BoxKind| -> Result<ShownRect, DrawError> {
        let rect = page.effective(kind).map_err(model)?.value;
        let corners = [
            [rect.left, rect.bottom],
            [rect.right, rect.bottom],
            [rect.right, rect.top],
            [rect.left, rect.top],
        ]
        .map(|[x, y]| [a * x + c * y + e, b * x + d * y + f]);
        if corners.iter().flatten().any(|v| !v.is_finite()) {
            return Err(refused(
                "draw.boxes",
                format!("the {kind:?} box is not finite: {rect:?}"),
            ));
        }
        let xs = corners.map(|[x, _]| x);
        let ys = corners.map(|[_, y]| y);
        let least = |v: [f64; 4]| v.into_iter().fold(f64::INFINITY, f64::min);
        let most = |v: [f64; 4]| v.into_iter().fold(f64::NEG_INFINITY, f64::max);
        let shown = ShownRect {
            left: least(xs),
            top: least(ys),
            right: most(xs),
            bottom: most(ys),
        };
        if !shown.width().is_finite() || !shown.height().is_finite() {
            return Err(refused(
                "draw.boxes",
                format!("the {kind:?} box's extent is not finite: {rect:?}"),
            ));
        }
        Ok(shown)
    };
    let shown = |kind: BoxKind| -> Result<ShownBox, DrawError> {
        Ok(ShownBox {
            rect: through(kind)?,
            declared: page.declared(kind).map_err(model)?.value.is_some(),
        })
    };
    Ok(PageBoxes {
        media: shown(BoxKind::Media)?,
        crop: shown(BoxKind::Crop)?,
        bleed: shown(BoxKind::Bleed)?,
        trim: shown(BoxKind::Trim)?,
        art: shown(BoxKind::Art)?,
        shown: through(box_shown(media))?,
        rotate: page.rotate(),
        user_unit: page.user_unit(),
        device,
    })
}

/// The process planes as the engine names them.
const PROCESS: [&str; 4] = ["Cyan", "Magenta", "Yellow", "Black"];

/// Whether the plate is of a process ink.
fn process(plate: &Plate) -> bool {
    PROCESS.contains(&plate.name.as_str())
}

/// The first shown ink alone in black.
fn alone_in_black(tile: &Tile, shown: &ShownInks) -> Composite<u16> {
    let name = shown.inks.first().map_or("", |ink| ink.name.as_str());
    black(tile, name)
}

/// The plates of `tile` whose inks are shown without a color of the person's and change the picture:
/// a plane without a sample changes no color, and a page may have 68.
fn laid_plates<'a>(tile: &'a Tile, shown: &ShownInks) -> Vec<&'a Plate> {
    let own: Vec<&str> = (shown.inks.iter())
        .filter(|ink| ink.color.is_none())
        .map(|ink| ink.name.as_str())
        .collect();
    (tile.plates.iter())
        .filter(|plate| own.contains(&plate.name.as_str()) && plate.samples.laid())
        .collect()
}

/// `plates` of `tile` as the engine takes them.
fn engine_plates(tile: &Tile, plates: &[&Plate]) -> Plates {
    let planes = plates.iter().map(|plate| Plane {
        name: ifpdf_model::Name::new(plate.name.as_bytes()),
        samples: ifpdf_render::Samples::U8(plate.samples.to_vec()),
        equivalent: plate.equivalent,
    });
    Plates {
        width: tile.region.width,
        height: tile.region.height,
        bits: ifpdf_render::Bits::Eight,
        capacity: plates.len().saturating_sub(4),
        free: 0,
        planes: planes.collect(),
        shared: None,
    }
}

/// The composite of `tile` from the picture of its other inks: those of a person's colors, `picked`,
/// over it, then the even edges.
fn finished(
    mut rgba: Vec<u16>,
    tile: &Tile,
    shown: &ShownInks,
    picked: &[(&str, OwnColor)],
) -> Composite<u16> {
    compose::fold(&mut rgba, tile, picked);
    edge::even(&mut rgba, tile, shown);
    Composite::of(tile, rgba)
}

/// The engine's renderer. Every page is the crop box (ISO 32000-2:2020, 14.11.2; absent, the
/// media box).
///
///
///
///
///
#[derive(Clone, Copy, Debug, Default)]
pub struct EngineRender;

impl Render for EngineRender {
    /// A plates call under the request's spot ceiling, by [`spot_tries`].
    fn plates(&self, document: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        self.plates_noted(document, request).map(|(tiles, _)| tiles)
    }

    /// The plates with the page's notes: the call's warnings without `render.aa`.
    fn plates_noted(
        &self,
        document: &Document,
        request: &PlatesRequest,
    ) -> Result<(Vec<Tile>, PageNotes), DrawError> {
        if let Some(file) = document.format() {
            let mut tiles = format::plates(document, file.as_ref(), request)?;
            give_channels(document, &mut tiles)?;
            return Ok((tiles, PageNotes::default()));
        }
        spot_tries(&REFUSED, document.hash(), request, |request| {
            self.plates_at(document, request, None)
        })
    }

    /// The engine's own plan of the call ([`passes`]).
    fn one_pass(&self, document: &Document, request: &PlatesRequest) -> bool {
        passes::one_pass(self, document, request)
    }

    fn composite(
        &self,
        document: &Document,
        tile: &Tile,
        shown: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        if shown.black {
            return Ok(alone_in_black(tile, shown));
        }
        let picture = colors::picture(document)?;
        let plates = laid_plates(tile, shown);
        // By all the plates of the tile: an ink hidden, or empty here, keeps its channel.
        let channels = picture.channels(&tile.plates);
        let channel = |plate: &Plate| {
            let mut of = channels
                .iter()
                .filter(|(at, _)| (tile.plates.get(*at)).is_some_and(|of| std::ptr::eq(of, plate)));
            of.next().map(|(_, further)| further.channel)
        };
        // What each other spot ink is shown by: its own color, else that of its CMYK.
        let tables = (plates.iter())
            .map(|plate| match (plate.own(), plate.equivalent) {
                _ if process(plate) || channel(plate).is_some() => Ok(None),
                (Some(own), _) => Ok(Some(own.clone())),
                (None, Some(equivalent)) => picture.table(equivalent).map(Some),
                (None, None) => Ok(None),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let show: Vec<Show<'_>> = (plates.iter().zip(&tables))
            .map(|(plate, table)| match (table, channel(plate)) {
                (_, Some(channel)) => Show::Channel(channel),
                (Some(table), None) => Show::Colour(table.table()),
                (None, None) if process(plate) => Show::Process,
                // A spot ink without either has no color to show.
                (None, None) => Show::Hidden,
            })
            .collect();
        let mut wide = vec![0; tile.region.width as usize * tile.region.height as usize * 4];
        (picture.screen)
            .compose(&engine_plates(tile, &plates), &show, &mut wide)
            .map_err(preview_error)?;
        let picked = (shown.inks.iter())
            .filter_map(|ink| Some((ink.name.as_str(), ink.color?)))
            .map(|(name, color)| {
                let plate = tile.plates.iter().find(|plate| plate.name == name);
                Ok((name, picked_tints(self, document, plate, color)?))
            })
            .collect::<Result<Vec<_>, DrawError>>()?;
        Ok(finished(wide, tile, shown, &picked))
    }

    fn tints(&self, document: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
        colors::picture(document)?.table(equivalent)
    }

    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
        colors::from_lab(lab)
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        colors::to_lab(color)
    }

    fn size(&self, document: &Document, page: usize) -> Result<[f64; 2], DrawError> {
        Ok(document.tilt().size(upright_size(document, page)?))
    }

    fn raster(&self, document: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        if let Some(file) = document.format() {
            return format::raster(file.as_ref(), page, document.tilt(), ppi);
        }
        let page = page_of(document, page)?;
        let options = box_options(document.shows_media(), document.tilt(), ppi);
        let geometry = ifpdf_render::geometry(&page, &options)
            .map_err(engine_error)?
            .value;
        if geometry.width == 0 || geometry.height == 0 {
            return Err(refused(
                "draw.empty",
                format!(
                    "the raster is {} × {} pixels",
                    geometry.width, geometry.height
                ),
            ));
        }
        Ok((geometry.width, geometry.height))
    }

    fn comment_area(
        &self,
        document: &Document,
        page: usize,
        cancel: &Cancel,
    ) -> Result<CommentArea, DrawError> {
        let Some(engine) = document.engine() else {
            return Ok(CommentArea::default());
        };
        let page = page_of(document, page)?;
        let mut options = ifpdf_geometry::Options::default();
        options.cancel = cancel.clone();
        let area = ifpdf_geometry::markup_on_screen(engine, &page, &options);
        Ok(match area.map_err(|error| geometry_error(error, cancel))? {
            ifpdf_geometry::MarkupArea::Boxes(boxes) => CommentArea::Boxes(boxes),
            _ => CommentArea::Page,
        })
    }
}

/// A plates call's failure, apart the refusals after which a page is asked once more: the spot
/// ceiling's and a limit on one image's ([`large`]).
enum Failure {
    /// The engine's refusal `spots`: the page's spot planes exceed the request's ceiling.
    Spots(DrawError),
    /// The engine's refusal `image_bytes` or `codec_memory`, and the least bytes the image takes
    /// decoded.
    Image(DrawError, u64),
    Other(DrawError),
}

impl Failure {
    fn of_engine(error: ifpdf_render::Error) -> Failure {
        match error {
            ifpdf_render::Error::Limit { what: "spots", .. } => Failure::Spots(engine_error(error)),
            ifpdf_render::Error::Limit {
                what: "image_bytes",
                need,
                ..
            } => Failure::Image(engine_error(error), need),
            // At most the planes, four bytes a sample of one: an eighth is under the image's size.
            ifpdf_render::Error::Limit {
                what: "codec_memory",
                need,
                ..
            } => Failure::Image(engine_error(error), need / 8),
            error => Failure::Other(engine_error(error)),
        }
    }

    fn error(self) -> DrawError {
        match self {
            Failure::Spots(error) | Failure::Image(error, _) | Failure::Other(error) => error,
        }
    }
}

impl From<DrawError> for Failure {
    fn from(error: DrawError) -> Failure {
        Failure::Other(error)
    }
}

/// The most spot planes the engine draws of a page at `ppi`, beside the four process ones.
pub fn most_spots(ppi: u32) -> usize {
    ColorLimits::for_ppi(ppi).spots
}

/// The pages whose census ceiling the engine refused, by the document's hash: rare.
static REFUSED: Refused = Mutex::new(Vec::new());

/// Pairs of a document's hash and a page.
type Refused = Mutex<Vec<([u8; 32], usize)>>;

/// The census's count of the request's page where a call is made under it: below the engine's own
/// ceiling, the page not among the `refused` ([`spot_tries`]).
fn tried_spots(refused: &Refused, hash: [u8; 32], request: &PlatesRequest) -> Option<usize> {
    let page = (hash, request.page);
    let refused = || refused.lock().unwrap_or_else(PoisonError::into_inner);
    (request.spots).filter(|&spots| spots < most_spots(request.ppi) && !refused().contains(&page))
}

/// A plates call under the census's spot ceiling.
/// `call` is one engine call at its request's ceiling; `refused` holds the (document
/// `hash`, page) pairs whose census ceiling the engine refused.
///
/// - The census's count is tried only below the engine's own ceiling, the one `None` gives
///   (`Options::new` takes `ColorLimits::for_ppi`): a count above it would let a page draw that
///   `None` refuses, so the output would change with the census; a count equal to it is `None`
///   already.
/// - A page in `refused` goes at `None` at once, without the refused call first.
/// - On the refusal `spots` the page enters `refused`, logged once, and the call runs once more
///   at `None`: a stale census, or a page the engine reads otherwise.
///
/// The ceiling changes no plate sample at a given k. The engine reserves (4 + spots) · w · h, so
/// near the memory limit the ceiling can change the k taken or a memory refusal.
///
fn spot_tries<T>(
    refused: &Refused,
    hash: [u8; 32],
    request: &PlatesRequest,
    call: impl Fn(&PlatesRequest) -> Result<T, Failure>,
) -> Result<T, DrawError> {
    let page = (hash, request.page);
    let tried = tried_spots(refused, hash, request);
    if tried.is_some() {
        match call(request) {
            Err(Failure::Spots(error)) => {
                let first = {
                    let mut refused = refused.lock().unwrap_or_else(PoisonError::into_inner);
                    let first = !refused.contains(&page);
                    if first {
                        refused.push(page);
                    }
                    first
                };
                if first {
                    tracing::info!(
                        page = request.page,
                        spots = tried,
                        %error,
                        "the census's spot ceiling refused: the engine's own from now on"
                    );
                }
            }
            result => return result.map_err(Failure::error),
        }
    }
    match request.spots {
        None => call(request),
        Some(_) => call(&PlatesRequest {
            spots: None,
            ..request.clone()
        }),
    }
    .map_err(Failure::error)
}

impl EngineRender {
    /// One plates call at the request's spot ceiling, without [`Render::plates`]' retry.
    #[doc(hidden)]
    pub fn plates_once(
        &self,
        document: &Document,
        request: &PlatesRequest,
    ) -> Result<Vec<Tile>, DrawError> {
        self.plates_at(document, request, None)
            .map(|(tiles, _)| tiles)
            .map_err(Failure::error)
    }

    /// [`Self::plates_once`] at `threads` threads, in place of the budget's grant and with no
    /// least of 2.
    #[doc(hidden)]
    pub fn plates_threads(
        &self,
        document: &Document,
        request: &PlatesRequest,
        threads: usize,
    ) -> Result<Vec<Tile>, DrawError> {
        self.plates_at(document, request, Some(threads))
            .map(|(tiles, _)| tiles)
            .map_err(Failure::error)
    }

    /// A plates call: at `threads` threads, or with `None` at the budget's grant, where it may
    /// go in strips ([`strips`], [`work::with_strips`]). A page the engine refuses for the size of an
    /// image is marked in the request's store and asked once more under the limits of that store, and
    /// at once under them from then on. Every other page keeps
    /// the engine's own: with `image_bytes` the plan of its passes changes, with `memory` what it may
    /// take. A call under the raised limits goes alone, unless the store is known to hold what it
    /// draws ([`large`]); it has the turn before it takes its threads.
    fn plates_at(
        &self,
        document: &Document,
        request: &PlatesRequest,
        threads: Option<usize>,
    ) -> Result<(Vec<Tile>, PageNotes), Failure> {
        let Some(kept) = &request.kept else {
            return self.plates_asked(document, request, threads, false);
        };
        let ask = |raised, alone| {
            let kept = Kept {
                raised: Some(raised),
                ..kept.clone()
            };
            let request = PlatesRequest {
                kept: Some(kept),
                ..request.clone()
            };
            self.plates_asked(document, &request, threads, alone)
        };
        if !kept.large.marked(request.page) {
            match ask(false, false) {
                Err(Failure::Image(error, size)) if kept.more_image_bytes() > 0 => {
                    if kept.large.mark(request.page, size) {
                        tracing::info!(
                            page = request.page,
                            size,
                            %error,
                            "an image over the engine's limit: the store's from now on"
                        );
                    }
                }
                result => return result,
            }
        }
        let call = large::Call {
            page: request.page,
            drawn: &request.drawn,
            region: request.region,
            raster: self.raster(document, request.page, request.ppi)?,
        };
        let counts = || kept.counts();
        let alone = (kept.large).wait(&call, &large::TURN, counts, &request.cancel)?;
        let begun = counts();
        let answer = ask(true, alone.is_some());
        // Before the turn is given back, or the next one would know nothing.
        kept.large.tell(&call, begun, counts(), answer.is_ok());
        drop(alone);
        answer
    }

    /// One plates call under the limits its store tells ([`Self::plates_at`]), in one piece where it
    /// goes `alone`.
    fn plates_asked(
        &self,
        document: &Document,
        request: &PlatesRequest,
        threads: Option<usize>,
        alone: bool,
    ) -> Result<(Vec<Tile>, PageNotes), Failure> {
        // A picture of one profile never goes under the key of another.
        if request.drawn.output != output_key(document) {
            return Err(refused(
                "draw.output",
                "the request's output is not the document's".to_string(),
            )
            .into());
        }
        // Nor one of the crop box under the key of the media box's.
        if request.drawn.media != document.shows_media() {
            return Err(refused(
                "draw.media",
                "the request's page box is not the document's".to_string(),
            )
            .into());
        }
        // Nor one of an upright page under the key of a turned one's.
        same_tilt(document, request)?;
        // Two pages may share one content, whose paints have the same names on both.
        if !request.drawn.paints_out.fits(request.page) {
            return Err(refused(
                "draw.left_out",
                "the paints left out are of another page".to_string(),
            )
            .into());
        }
        let page = page_of(document, request.page)?;
        let raster = self.raster(document, request.page, request.ppi)?;
        let region = request.region;
        let cells = tile_cells(region, raster)?;
        let inside = |cell: Region| {
            cell.x >= region.x
                && cell.y >= region.y
                && cell.x + cell.width <= region.x.saturating_add(region.width)
                && cell.y + cell.height <= region.y.saturating_add(region.height)
        };
        if !cells
            .iter()
            .all(|(column, row)| inside(tile_region(*column, *row, raster)))
        {
            return Err(refused(
                "draw.region",
                format!("the region {region:?} is not on the tile grid of {raster:?}"),
            )
            .into());
        }
        // One walk for the whole call, held to its end.
        let walk = walk_of(document, request);
        let walk = walk.as_deref();
        // The call's threads from the process's budget, held for its whole run; they
        // leave the budget's counts once the call's flag is set.
        let budget = work::Budget::process();
        let grant;
        let (mut tiles, mut notes, threads) = match threads {
            Some(threads) => {
                let drawn =
                    self.plates_in(document, &page, raster, (request, walk), region, threads);
                let (tiles, notes) = drawn?;
                (tiles, notes, threads)
            }
            None => {
                grant = budget.call(budget.threads(), &request.cancel);
                let most = if alone { 1 } else { work::strips_most() };
                let parts = strips::cut(region, most, grant.threads());
                let (drawn, strips) = strips::run(
                    region,
                    &parts,
                    grant.threads(),
                    || canceled(&request.cancel),
                    |region, threads| {
                        self.plates_in(document, &page, raster, (request, walk), region, threads)
                    },
                );
                work::went_in(strips);
                let mut drawn = drawn?.into_iter();
                let (mut tiles, mut notes) = drawn.next().unwrap_or_default();
                for (more, noted) in drawn {
                    tiles.extend(more);
                    notes.union(&noted);
                }
                (tiles, notes, grant.threads())
            }
        };
        notes.union(&give_own(document, &page, request, threads, &mut tiles)?);
        Ok((tiles, notes))
    }

    /// One engine call: the tiles and the notes of `region`, on the tile grid within the request's,
    /// at `threads` threads. A call that may smooth asks for the tiles' rings too ([`Ring`]). With
    /// the `walk` of a page of lines alone the region is asked with a margin, and the lines are
    /// drawn over the engine's by its paths ([`lines`]); without paths, for the walk was refused,
    /// the tiles are the engine's.
    fn plates_in(
        &self,
        document: &Document,
        page: &ifpdf_model::Page<'_>,
        raster: (u32, u32),
        (request, walk): (&PlatesRequest, Option<&Walk<Painted>>),
        region: Region,
        threads: usize,
    ) -> Result<(Vec<Tile>, PageNotes), Failure> {
        let cells = tile_cells(region, raster)?;
        let region = asked_region(request, walk.is_some(), region, raster);
        let profiles = colors::plates(document)?;
        let options = request_options(document, request, region, &profiles, threads)?;
        let preview = ifpdf_preview::preview_plates_max_k(
            engine_of(document)?,
            page,
            &options,
            request.max_k,
        )
        .map_err(Failure::of_engine)?;
        let engine = engine_of(document)?;
        let layer = |id| notes::layer_name(engine, id);
        let notes = PageNotes::of_engine(
            &preview.warnings,
            layer,
            &preview.omitted,
            &preview.repaired,
            &preview.noted,
        )
        .with_profiles(CmykProfile::of_engine(
            &preview.output_dependence,
            kept_intent(document),
        ));
        let free = free(&preview.output_dependence, request.drawn.profiles);
        let plates = preview.plates;
        if plates.width != region.width || plates.height != region.height {
            return Err(refused(
                "draw.region",
                format!(
                    "the engine gave {} × {} plates for the region {region:?}",
                    plates.width, plates.height
                ),
            )
            .into());
        }
        let planes = plates
            .planes
            .into_iter()
            .map(|plane| match plane.samples {
                ifpdf_render::Samples::U8(samples) => Ok((
                    ifpdf_view_document::info::name(plane.name.as_bytes()),
                    plane.equivalent,
                    samples,
                )),
                ifpdf_render::Samples::U16(_) => Err(refused("draw.bits", "16-bit plates")),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let hash = document.hash();
        let mut tiles = format::cut_tiles(&cells, raster, region, &planes, |column, row| TileKey {
            hash,
            options: request.drawn.options(),
            page: request.page,
            ppi: request.ppi,
            k: preview.k,
            column,
            row,
        });
        let painted = match walk.filter(|_| preview.k == 1) {
            Some(walk) => match walk.wait(&request.cancel) {
                Err(DrawError::Canceled) => return Err(DrawError::Canceled.into()),
                walked => walked.ok().filter(|painted| !painted.left_to_engine()),
            },
            None => None,
        };
        // The colors of View's own lines come by the walk, which the engine's marks do not cover.
        let free = free && painted.is_none();
        tiles.iter_mut().for_each(|tile| tile.free = free);
        if let Some(painted) = painted
            && let Ok(matrix) = self.raster_matrix(document, request.page, request.ppi, raster)
        {
            let drawn = (region, planes.as_slice());
            let slant = slant_of(document, request.page, request.ppi, raster)?;
            lines::smooth_tiles(
                &mut tiles,
                (&painted, request.drawn.lines),
                (matrix, slant.as_ref()),
                drawn,
                threads,
                &request.cancel,
            )?;
        }
        Ok((tiles, notes))
    }

    /// From the page's default user space to its raster at the request's ppi: the device matrix, then
    /// the turn of a document shown at an angle, its `f` moved by the raster's own whole-pixel rounding
    /// ([`engine_boxes`]), which lies at the top at any angle (`ifpdf_render::Options::turn`).
    fn raster_matrix(
        &self,
        document: &Document,
        page: usize,
        ppi: u32,
        raster: (u32, u32),
    ) -> Result<[f64; 6], DrawError> {
        let scale = f64::from(ppi) / 72.0;
        let (tilt, upright) = (document.tilt(), upright_size(document, page)?);
        let device = tilt.after(engine_boxes(document, page)?.device, upright);
        let [_, height] = tilt.size(upright);
        let [a, b, c, d, e, f] = device.map(|value| value * scale);
        let rounding = f64::from(raster.1) - height * scale;
        Ok([a, b, c, d, e, f + rounding])
    }
}

/// Where a page shown at an angle lies on its `raster`, by the sums of [`EngineRender::raster_matrix`];
/// none of an upright one.
fn slant_of(
    document: &Document,
    page: usize,
    ppi: u32,
    raster: (u32, u32),
) -> Result<Option<lines::Slant>, DrawError> {
    let tilt = document.tilt();
    if tilt == Tilt::NONE {
        return Ok(None);
    }
    let (sides, scale) = (upright_size(document, page)?, f64::from(ppi) / 72.0);
    let [_, height] = tilt.size(sides);
    let down = f64::from(raster.1) - height * scale;
    Ok(lines::Slant::of(tilt, sides, scale, down))
}

/// The sides in points of the box a page is shown by, before the tilt of its document.
fn upright_size(document: &Document, page: usize) -> Result<[f64; 2], DrawError> {
    if let Some(file) = document.format() {
        return format::size(file.as_ref(), page);
    }
    let page = page_of(document, page)?;
    let options = box_options(document.shows_media(), Tilt::NONE, 72);
    let geometry = ifpdf_render::geometry(&page, &options)
        .map_err(engine_error)?
        .value;
    let size = geometry
        .media
        .map(|media| media.size)
        .ok_or_else(|| refused("draw.empty", "the page has no box"))?;
    if size.iter().all(|side| side.is_finite() && *side > 0.0) {
        Ok(size)
    } else {
        Err(refused(
            "draw.empty",
            format!("the page's box is {size:?} pt"),
        ))
    }
}

/// Refuses a request whose tilt is not its document's.
fn same_tilt(document: &Document, request: &PlatesRequest) -> Result<(), DrawError> {
    match request.drawn.tilt == document.tilt() {
        true => Ok(()),
        false => Err(refused(
            "draw.tilt",
            "the request's tilt is not the document's",
        )),
    }
}

/// Whether the plates of an engine call are the same under the file's profile and under any given
/// one. The engine's mark speaks of the output alone, while
/// the mode of the tagged objects differs too: with their profiles used the call may have met none.
/// With them ignored each was read as DeviceCMYK, and one that is the output's own is left out of the
/// page's notes, where another output may need it.
fn free(dependence: &ifpdf_render::OutputDependence, profiles: ObjectProfiles) -> bool {
    let sources = &dependence.cmyk_sources;
    let same = match profiles {
        ObjectProfiles::Used => sources.is_empty(),
        ObjectProfiles::Ignored => {
            (sources.iter()).all(|source| source.replaced && !source.equals_output)
        }
    };
    same && !dependence.plates
}

/// What the engine is asked for `region` of `request`: grown by the tiles' rings where the call may
/// smooth, or by the margin of a page of lines alone, whose call is `walked`.
fn asked_region(
    request: &PlatesRequest,
    walked: bool,
    region: Region,
    raster: (u32, u32),
) -> Region {
    let lined = walked.then(|| request.drawn.lines.margin());
    let ringed = (request.max_k >= 2).then_some(tiles::RING);
    match lined.max(ringed) {
        Some(margin) => grown(region, margin, raster),
        None => region,
    }
}

/// Whether a call of `request` has the walk of its page ([`walk_of`]).
fn has_walk(document: &Document, request: &PlatesRequest) -> bool {
    document.made().is_some_and(|made| made.lines)
        && (request.kept.as_ref()).is_none_or(|kept| kept.walks.is_some())
}

/// The walk of the request's page where its document is of lines alone:
/// of the store's holder, or the call's own without a store; none for a store
/// that has no holder.
fn walk_of(document: &Document, request: &PlatesRequest) -> Option<Arc<Walk<Painted>>> {
    if !has_walk(document, request) {
        return None;
    }
    let key = walk_key(
        document,
        request.page,
        &request.drawn.layers,
        &request.drawn.paints_out,
    );
    let walked = walked(document, &key);
    match &request.kept {
        Some(kept) => Some(kept.walks.as_ref()?.take(key, walked)),
        None => Some(Walks::new().take(key, walked)),
    }
}

/// The key of the walk of `page` under `layers` without `paints_out`: with the output for a page of
/// lines alone.
fn walk_key(
    document: &Document,
    page: usize,
    layers: &LayerChoice,
    paints_out: &PaintsOut,
) -> walk::Key {
    let lines = document.made().is_some_and(|made| made.lines);
    let output = lines.then(|| plates_key(document)).flatten();
    let media = document.shows_media();
    (page, layers.clone(), output, media, paints_out.clone())
}

/// What walks the page of `key` in `document`.
fn walked(
    document: &Document,
    key: &walk::Key,
) -> impl FnOnce(&Cancel) -> Result<Painted, DrawError> + Send + 'static {
    let (document, (page, layers, _, _, paints_out)) = (document.clone(), key.clone());
    // One walk serves the drawer of lines and the tools: it tells the lines' colors and dashes too.
    let lines = document.made().is_some_and(|made| made.lines);
    move |cancel: &Cancel| {
        let walk = if lines {
            Painted::of_lines
        } else {
            Painted::without
        };
        walk(&document, page, &layers, &paints_out, cancel)
    }
}

/// `region` grown by `by` pixels on each side within the raster.
pub(crate) fn grown(region: Region, by: u32, raster: (u32, u32)) -> Region {
    let (x, y) = (region.x.saturating_sub(by), region.y.saturating_sub(by));
    let end = |from: u32, length: u32, most: u32| from.saturating_add(length + by).min(most);
    Region {
        x,
        y,
        width: end(region.x, region.width, raster.0).saturating_sub(x),
        height: end(region.y, region.height, raster.1).saturating_sub(y),
    }
}

/// Gives the spot plates of `tiles`, all the tiles of `request`, their inks' own colors, and tells
/// what the engine warns of them. Asked once a request, not once a strip: the colors depend neither
/// on the window nor on k, and with a store the reading the plates left there serves the call.
fn give_own(
    document: &Document,
    page: &ifpdf_model::Page<'_>,
    request: &PlatesRequest,
    threads: usize,
    tiles: &mut [Tile],
) -> Result<PageNotes, Failure> {
    let (profiles, picture) = (colors::plates(document)?, colors::picture(document)?);
    let options = request_options(document, request, request.region, &profiles, threads)?;
    let engine = engine_of(document)?;
    // For a link of CMYK it is `ifpdf_preview`'s own call for a page's inks.
    let screen = &picture.screen;
    let mut given = (screen.spot_colours(engine, page, &options)).map_err(Failure::of_engine)?;
    let own: Vec<Option<OwnColor>> = (given.colours.into_iter())
        .map(|(_, color)| color.map(OwnColor::new))
        .collect();
    for tile in tiles.iter_mut() {
        let spots = tile.plates.iter_mut().filter(|plate| !process(plate));
        let spots: Vec<&mut Plate> = spots.collect();
        if spots.len() != own.len() {
            let message = format!("{} colors for {} spot plates", own.len(), spots.len());
            return Err(refused("draw.colors", message).into());
        }
        // Both are in the order of the render's spot planes.
        for (plate, own) in spots.into_iter().zip(&own) {
            plate.set_own(own.clone());
        }
    }
    // The engine warns of each ink it gives no color, in their order, that the picture is without
    // it. One with a CMYK equivalent View shows by that.
    let mut shown = (tiles.iter().take(1))
        .flat_map(|tile| tile.plates.iter())
        .filter(|plate| !process(plate) && plate.own().is_none())
        .map(|plate| plate.equivalent.is_some());
    (given.warnings).retain(|warning| {
        warning.code != ifpdf_preview::NO_EQUIVALENT || !shown.next().unwrap_or(false)
    });
    // Only now: the warnings are told by the engine's answers, a channel's too, for a tile taken over
    // brings the file's notes and a page says the same whichever way it came.
    give_channels(document, tiles)?;
    Ok(PageNotes::of_engine(
        &given.warnings,
        |id| notes::layer_name(engine, id),
        &Default::default(),
        &Default::default(),
        &Default::default(),
    ))
}

/// Gives the plates of `tiles` that are channels of a given profile the tones of the channel alone in
/// place of the color the file gives them: an ink's square is its pixel.
fn give_channels(document: &Document, tiles: &mut [Tile]) -> Result<(), DrawError> {
    if colors::picture_alone(document).is_none() {
        return Ok(());
    }
    let picture = colors::picture(document)?;
    for tile in tiles {
        for (at, further) in picture.channels(&tile.plates) {
            if let Some(plate) = tile.plates.get_mut(at) {
                plate.set_own(Some(further.tones.clone()));
            }
        }
    }
    Ok(())
}

/// The options of both engine calls of `request`, its plates in `region` and its inks' colors: they
/// share a reading of the content only by the same ones.
fn request_options(
    document: &Document,
    request: &PlatesRequest,
    region: Region,
    profiles: &Profiles,
    threads: usize,
) -> Result<PreviewOptions, DrawError> {
    let mut options = preview_options(
        (request.drawn.media, request.drawn.tilt, request.ppi),
        region,
        (request.kept.as_ref()).map(|kept| (kept, kept.raises(request.page))),
        &request.cancel,
        profiles,
        threads,
    )?;
    options.render.layers = request.drawn.layers.engine();
    options.render.image_filter = match request.drawn.images {
        ImageFilter::Document => ifpdf_render::ImageFilter::Document,
        ImageFilter::Off => ifpdf_render::ImageFilter::Off,
    };
    options.render.icc_cmyk = match request.drawn.profiles {
        // An object with the output intent's profile keeps its numbers in plates by a given one.
        ObjectProfiles::Used => match kept_intent(document) {
            Some(own) => ifpdf_render::IccCmyk::listed([own]),
            None => ifpdf_render::IccCmyk::Convert,
        },
        ObjectProfiles::Ignored => ifpdf_render::IccCmyk::Device,
    };
    options.render.keys.force.opaque = request.drawn.opaque;
    if request.drawn.comments {
        options.render.annotations = AnnotationChoice::MarkupOnScreen;
    }
    if let Some(spots) = request.spots {
        options.render.color.spots = spots;
    }
    options.render.rough_window = request.rough;
    options.render.left_out = request.drawn.paints_out.names().clone();
    Ok(options)
}

/// The options of a preview or its plates: `ppi` alone (no `resolution`), the limits of that
/// ppi with the store's bound of its cut page records (with no store, the engine's default) and, of
/// a page told as marked, its limit on an image, `memory` raised by as much, for the engine takes the
/// one out of the other; the crop box, the region as the engine's window, the document's store, the
/// request's own cancel flag (a clone that shares it), `threads` (the call's grant, at least 2, since
/// a kept page record serves only renders with more than one thread), `profiles`, one value for all
/// of a document's calls (links and the store compare sets by pointer), and black point compensation
/// of the converted colors where the file's graphics state leaves it open: without it the shadows of
/// RGB, Lab and ICC-based objects close.
fn preview_options(
    (media, tilt, ppi): (bool, Tilt, u32),
    region: Region,
    kept: Option<(&Kept, bool)>,
    cancel: &Cancel,
    profiles: &Profiles,
    threads: usize,
) -> Result<PreviewOptions, DrawError> {
    let mut render = box_options(media, tilt, ppi);
    render.window = Some(window(region)?);
    if let Some((kept, marked)) = kept {
        let limits = &mut render.limits;
        limits.cut_page_bytes = kept.cut_page_bytes;
        #[cfg(test)]
        {
            limits.memory = kept.memory.unwrap_or(limits.memory);
            limits.image_bytes = kept.engine_images.unwrap_or(limits.image_bytes);
        }
        if marked {
            let more = kept.more_image_bytes();
            limits.image_bytes = limits.image_bytes.saturating_add(more);
            limits.memory = limits.memory.saturating_add(more);
        }
        render.kept = kept.store.clone();
    }
    render.cancel = cancel.clone();
    render.threads = threads;
    render.profiles = profiles.clone();
    render.bpc = true;
    Ok(PreviewOptions {
        render,
        ..PreviewOptions::default()
    })
}

/// A failure of the link to the display's colors, under View's own code: the engine's goes from the
/// text, which is what a person reads.
fn preview_error(error: ifpdf_render::Error) -> DrawError {
    let text = error.to_string();
    let message = text.strip_prefix(error.code()).unwrap_or(&text);
    refused("draw.link", message.strip_prefix(": ").unwrap_or(message))
}

/// The box a page is drawn by: with `media` the media box, else the crop box.
fn box_shown(media: bool) -> BoxKind {
    match media {
        true => BoxKind::Media,
        false => BoxKind::Crop,
    }
}

/// The options that fix a page's raster: `ppi`, its limits and the box shown ([`box_shown`]), of a
/// media box the whole of it, the angle the page is turned by, and the page's comments left out, as
/// every reading leaves them. A picture's options add to these only
/// what changes no geometry.
fn box_options(media: bool, tilt: Tilt, ppi: u32) -> Options {
    let mut options = Options::new(ppi);
    options.turn = tilt.degrees();
    options.annotations = AnnotationChoice::WithoutMarkup;
    options.resolution = None;
    options.page_box = box_shown(media);
    options.crop_clip = !media;
    options
}

/// The engine's window of a region.
fn window(region: Region) -> Result<Window, DrawError> {
    let x = i32::try_from(region.x);
    let y = i32::try_from(region.y);
    match (x, y) {
        (Ok(x), Ok(y)) if region.width > 0 && region.height > 0 => Ok(Window {
            x,
            y,
            width: region.width,
            height: region.height,
        }),
        _ => Err(refused(
            "draw.region",
            format!("no such region: {region:?}"),
        )),
    }
}

/// The engine's document; a file that is not a PDF is refused.
pub(crate) fn engine_of(document: &Document) -> Result<&Arc<ifpdf_model::Document>, DrawError> {
    (document.engine()).ok_or_else(|| refused("draw.format", "the file is not a PDF"))
}

fn page_of(document: &Document, page: usize) -> Result<ifpdf_model::Page<'_>, DrawError> {
    match engine_of(document)?.page(page) {
        Some(Ok(page)) => Ok(page),
        Some(Err(error)) => Err(refused(error.code(), error)),
        None => Err(refused("draw.page", "no such page")),
    }
}

/// The engine's refusal: its code and text, but of a page it cannot draw yet the list alone, without
/// the hint about a switch of the engine's command line.
fn engine_error(error: ifpdf_render::Error) -> DrawError {
    match error {
        ifpdf_render::Error::Cancelled => DrawError::Canceled,
        ifpdf_render::Error::NotReady(missing) => {
            refused("render.not_ready", ifpdf_render::missing_list(&missing))
        }
        error => refused(error.code(), error),
    }
}

/// Whether a job's cancel flag is set (the engine's `Cancel`).
pub fn canceled(cancel: &Cancel) -> bool {
    cancel.is_cancelled()
}

pub(crate) fn refused(code: &'static str, message: impl fmt::Display) -> DrawError {
    DrawError::Refused {
        code,
        message: message.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// of a page the engine cannot draw yet a person reads the list, not the engine's code nor
    /// its hint about a switch.
    #[test]
    fn a_page_not_ready_is_told_by_the_list_alone() {
        let missing = ifpdf_render::Missing {
            task: "R6",
            features: Vec::new(),
            kinds: vec!["a kind".to_string()],
        };
        let told = engine_error(ifpdf_render::Error::NotReady(vec![missing]));
        let DrawError::Refused { code, message } = told else {
            panic!("refused, not canceled");
        };
        assert_eq!(code, "render.not_ready");
        assert_eq!(message, "not supported yet: (a kind)");
    }

    /// the preview's cancel flag is the request's own: setting the request's flag after
    /// the options are built cancels the options' flag too.
    #[test]
    fn preview_options_share_the_request_cancel() {
        let cancel = Cancel::new();
        let region = Region {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
        };
        let options = preview_options(
            (false, Tilt::NONE, 72),
            region,
            None,
            &cancel,
            &Profiles::default(),
            2,
        )
        .expect("the region is a window");
        assert!(!options.render.cancel.is_cancelled());
        cancel.cancel();
        assert!(options.render.cancel.is_cancelled());
    }

    /// the engine's options take the store's own bound of its cut page records, a
    /// window's store's as given and `Kept::new`'s the engine's default (every record kept).
    /// Defect: the bound left out of the options, a constant used in place of the store's, or
    /// `Kept::new` given the windows' bound, so a search's store drops its cut records.
    ///
    ///
    ///
    ///
    #[test]
    fn preview_options_take_the_stores_cut_page_bound() {
        let document = crate::tiles::tests::document(0);
        let region = Region {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
        };
        let limits = |kept: &Kept, marked: bool| {
            preview_options(
                (false, Tilt::NONE, 72),
                region,
                Some((kept, marked)),
                &Cancel::new(),
                &Profiles::default(),
                2,
            )
            .expect("the region is a window")
            .render
            .limits
        };
        let window = Kept::with_cut_pages(&document, KEPT_BYTES, 0);
        assert_eq!(limits(&window, false).cut_page_bytes, 0, "a window's store");
        let search = Kept::new(&document, KEPT_BYTES);
        let kept = limits(&search, false).cut_page_bytes;
        assert_eq!(kept, u64::MAX, "`Kept::new`");

        const GIB: u64 = 1 << 30;
        let engine = Limits::default();
        let both = |limits: Limits| (limits.image_bytes, limits.memory);
        assert_eq!(both(limits(&window, false)), both(engine), "not marked");
        let raised = (2 * GIB, engine.memory + GIB);
        assert_eq!(both(limits(&window, true)), raised, "marked");
        let small = Kept::with_cut_pages(&document, 64 << 20, 0);
        assert_eq!(both(limits(&small, true)), both(engine), "a small store");
        let small = small.with_image_limit_of(&window);
        assert_eq!(
            both(limits(&small, true)),
            raised,
            "with the window's limit"
        );
    }

    /// the box about a page shown at an angle is the engine's raster, and a mark of the page
    /// lies in the plates where View's map says. The two signs shift the box otherwise, and a `/Rotate`
    /// tells the order of the two turns.
    #[test]
    fn a_turned_page_lies_where_the_map_says() {
        use ifpdf_view_document::testing::boxed_pages_pdf;
        const PPI: u32 = 150;
        for (thousandths, boxes, mark) in [
            (300, "/MediaBox [0 0 200 100]", [150.0, 70.0]),
            (
                -30_000,
                "/MediaBox [-20 -10 180 130] /CropBox [10 20 150 97.3] /Rotate 90 /UserUnit 2",
                [120.0, 30.0],
            ),
        ] {
            let [x, y] = mark;
            let content = format!("0 0 0 1 k {} {} 4 4 re f", x - 2.0, y - 2.0);
            let page = (boxes.to_string(), "<< >>".to_string(), content.into_bytes());
            let tilt = Tilt::of(thousandths).expect("within 45 degrees");
            let file = Document::open(boxed_pages_pdf(&[page])).expect("the file opens");
            let file = file.tilted(tilt);
            let size = EngineRender.size(&file, 1).expect("the size");
            let raster = EngineRender.raster(&file, 1, PPI).expect("the raster");
            let sides = size.map(|side| (side * f64::from(PPI) / 72.0 + 0.5).floor() as u32);
            assert_eq!((sides[0], sides[1]), raster, "{boxes}");

            let request = PlatesRequest {
                ppi: PPI,
                region: Region {
                    x: 0,
                    y: 0,
                    width: raster.0,
                    height: raster.1,
                },
                drawn: Drawn {
                    tilt,
                    ..Drawn::default()
                },
                ..crate::tiles::tests::need(0, 0, 1, 1)
            };
            let tiles = EngineRender.plates(&file, &request).expect("the plates");
            let (mut ink, mut at) = (0.0, [0.0; 2]);
            for tile in &tiles {
                let black = tile.plate("Black").expect("the black plate").samples.iter();
                for (place, sample) in (0..).zip(black) {
                    let sample = f64::from(*sample);
                    ink += sample;
                    at[0] += sample * (f64::from(tile.region.x + place % tile.region.width) + 0.5);
                    at[1] += sample * (f64::from(tile.region.y + place / tile.region.width) + 0.5);
                }
            }
            let [a, b, c, d, e, f] = EngineRender
                .raster_matrix(&file, 1, PPI, raster)
                .expect("the matrix");
            let told = [a * x + c * y + e, b * x + d * y + f];
            let off = [at[0] / ink - told[0], at[1] / ink - told[1]];
            assert!(
                off.iter().all(|off| off.abs() < 1.0),
                "{boxes}: off by {off:?} from {told:?} in {raster:?}"
            );
        }
    }

    /// A page for each of `sides`, of one gray image of `side` × `side` samples, a multiple of 64, in
    /// a progressive JPEG (ISO/IEC 10918-1, G): its decoder holds every coefficient, two bytes a
    /// sample. The one scan gives each block the difference 0 by a code of one bit.
    fn progressive_pdf(sides: &[u16]) -> Vec<u8> {
        let images = sides.iter().map(|side| progressive(*side)).collect();
        let pages: Vec<_> = (0..sides.len())
            .map(|at| {
                let resources = format!("<< /XObject << /I {} 0 R >> >>", 3 + at);
                let content = String::from("q 180 0 0 80 10 10 cm /I Do Q");
                [String::new(), resources, content]
            })
            .collect();
        ifpdf_view_document::testing::objects_pages_pdf("", images, &pages)
    }

    /// The image of a page of [`progressive_pdf`].
    fn progressive(side: u16) -> Vec<u8> {
        let [high, low] = side.to_be_bytes();
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xDB, 0, 67, 0];
        jpeg.extend([1; 64]);
        jpeg.extend([0xFF, 0xC2, 0, 11, 8, high, low, high, low, 1, 1, 0x11, 0]);
        jpeg.extend([0xFF, 0xC4, 0, 20, 0, 1]);
        jpeg.extend([0; 16]); // no longer code, then the symbol 0
        jpeg.extend([0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 0, 0]);
        jpeg.extend(vec![0; usize::from(side / 8) * usize::from(side / 8) / 8]);
        jpeg.extend([0xFF, 0xD9]);
        let dict = format!(
            "/Type /XObject /Subtype /Image /Width {side} /Height {side} /ColorSpace /DeviceGray \
             /BitsPerComponent 8 /Filter /DCTDecode"
        );
        ifpdf_view_document::testing::stream(&dict, &jpeg)
    }

    /// The whole of `page` of [`progressive_pdf`] by `kept`.
    fn progressive_request(page: usize, kept: Kept) -> PlatesRequest {
        PlatesRequest {
            page,
            region: Region {
                x: 0,
                y: 0,
                width: 200,
                height: 100,
            },
            kept: Some(kept),
            ..crate::tiles::tests::need(0, 0, 1, 1)
        }
    }

    /// under any memory limit a window whose image the store holds gives the
    /// tiles, or the refusal and its words, that it gives with nothing stored, and gives them again.
    /// Defect: an engine that serves the image without its decoder's memory, so
    /// that what a page draws or refuses depends on what was drawn before.
    #[test]
    fn a_store_changes_no_answer_to_a_tight_memory_limit() {
        let document = Document::open(progressive_pdf(&[2048])).expect("the page opens");
        let draw = |kept: &Kept, memory: Option<u64>| {
            let kept = Kept {
                memory,
                ..kept.clone()
            };
            let tiles = EngineRender.plates(&document, &progressive_request(1, kept));
            tiles.map_err(|error| error.to_string())
        };
        // The samples stay out of a failure's message.
        let same = |got: &Result<Vec<Tile>, String>, wanted: &Result<Vec<Tile>, String>, at| {
            let told = |answer: &Result<Vec<Tile>, String>| match answer {
                Ok(tiles) => format!("{} tiles", tiles.len()),
                Err(error) => error.clone(),
            };
            let (left, right) = (told(got), told(wanted));
            assert!(got == wanted, "{at}: {left}, in place of {right}");
        };
        let store = || Kept::with_cut_pages(&document, KEPT_BYTES, CUT_PAGE_BYTES);
        let full = draw(&store(), None);
        let error = full.as_ref().err();
        assert!(full.is_ok(), "the engine's own limit: {error:?}");
        let (mut drawn, mut refused) = (0, 0);
        for memory in (20..27).map(|power| 1 << power) {
            let at = |what| format!("{memory} bytes, {what}");
            let (cold, warm) = (store(), store());
            let first = draw(&cold, Some(memory));
            same(&draw(&cold, Some(memory)), &first, at("drawn again"));
            draw(&warm, None).expect("the image goes into the store");
            same(&draw(&warm, Some(memory)), &first, at("the image stored"));
            if first.is_ok() {
                same(&first, &full, at("the engine's own limit"));
                drawn += 1;
            } else {
                refused += 1;
            }
        }
        assert!(drawn > 0 && refused > 0, "{drawn} drawn, {refused} refused");
    }

    /// a page refused for the size of its image, 4 MiB where the engine is
    /// told to take 1 MiB, is asked once more by what the store holds, and gives what it gives under
    /// the engine's own limits; the other page, of 64 KiB, stays as it is. Defects: the second asking
    /// lost, or its picture another; the whole document marked.
    #[test]
    fn a_page_refused_for_its_image_is_asked_by_the_store() {
        const MIB: u64 = 1 << 20;
        let document = Document::open(progressive_pdf(&[2048, 256])).expect("the pages open");
        let store = || Kept::with_cut_pages(&document, KEPT_BYTES, CUT_PAGE_BYTES);
        let draw = |page: usize, kept: &Kept| {
            let tiles = EngineRender.plates(&document, &progressive_request(page, kept.clone()));
            tiles.map_err(|error| error.to_string())
        };
        let full = draw(1, &store());
        assert!(full.is_ok(), "the engine's own: {:?}", full.as_ref().err());

        let raised = Kept {
            engine_images: Some(MIB),
            ..store()
        };
        assert!(draw(1, &raised) == full, "the same tiles");
        draw(2, &raised).expect("within the limit");
        let marked = [1, 2].map(|page| raised.large.marked(page));
        assert_eq!(marked, [true, false], "the page alone");





        let fresh = Kept {
            large: Arc::default(),
            engine_images: Some(MIB),
            ..store()
        };
        let request = |height| PlatesRequest {
            ppi: 720,
            region: Region {
                x: 0,
                y: 0,
                width: 2000,
                height,
            },
            max_k: 1,
            ceiling: 1,
            ..progressive_request(1, fresh.clone())
        };
        let strips = |height| {
            let asked = request(height);
            let (drawn, strips) = work::with_strips(4, || EngineRender.plates(&document, &asked));
            drawn.expect("the store holds the image");
            (strips.is_some(), fresh.stats().alone)
        };
        assert_eq!(strips(512), (false, 1), "the first");
        assert_eq!(strips(1000).1, 1, "the next is not alone");
        // Strips come by the threads the process's other tests leave.
        if work::Budget::process().threads() >= 4 {
            let made = (0..200).any(|_| {
                std::thread::sleep(Duration::from_millis(10));
                strips(1000).0
            });
            assert!(made, "the next goes in strips");
        }
        fresh.clear();
        assert_eq!(strips(512), (false, 2), "after the clearing");

        let bound = Kept {
            engine_images: Some(MIB),
            image_bytes: MIB,
            ..store()
        };
        let refusal = draw(1, &bound).expect_err("no store holds it");
        assert!(refusal.contains("image_bytes"), "the engine's: {refusal}");
    }



    #[test]
    fn pages_share_the_windows_walk() {
        let lines = b"10 10 m 60 40 l S 10 40 m 60 10 l S".to_vec();
        let page = [(String::from("<< >>"), lines)];
        let pdf = ifpdf_view_document::testing::pages_pdf(72.0, 72.0, &page);
        let made = ifpdf_view_document::MadeOf {
            id: String::from("test.lines"),
            format: String::from("Lines"),
            bytes: 1,
            hash: [0; 32],
            hash_time: Duration::ZERO,
            time: Duration::ZERO,
            lines: true,
        };
        let document = Document::open_made(pdf, made).expect("the page opens");
        let window = Kept::with_cut_pages(&document, KEPT_BYTES, CUT_PAGE_BYTES);
        let small = Kept::with_cut_pages(&document, KEPT_BYTES, CUT_PAGE_BYTES);
        let small = small.with_walks_of(&window);
        let [one, other] = [&window, &small].map(|kept| kept.walks.as_ref().expect("a holder"));
        assert!(Arc::ptr_eq(one, other), "one holder");

        let whole = Region {
            x: 0,
            y: 0,
            width: 72,
            height: 72,
        };
        let request = PlatesRequest {
            region: whole,
            max_k: 1, // the call waits for the walk at 1 alone
            kept: Some(small.clone()),
            ..crate::tiles::tests::need(0, 0, 1, 1)
        };
        EngineRender.plates(&document, &request).expect("the tiles");
        assert_eq!(
            window.held(),
            2 * geometry::OBJECT_BYTES,
            "the window counts the walk"
        );
        assert_eq!(window.store_held(), 0, "no call went through its store");
        assert_eq!(small.held(), small.store_held(), "Pages does not");
    }

    /// The spot ceilings `spot_tries` gives `call` for a request of `page` at `spots`; `call`
    /// refuses `spots` under 2, as the engine does on a page of two spot planes.
    fn tries(
        pages: &Mutex<Vec<([u8; 32], usize)>>,
        hash: [u8; 32],
        page: usize,
        spots: usize,
    ) -> Vec<Option<usize>> {
        let seen = Mutex::new(Vec::new());
        let request = PlatesRequest {
            page,
            spots: Some(spots),
            ..crate::tiles::tests::need(0, 0, 1, 1)
        };
        spot_tries(pages, hash, &request, |request| {
            seen.lock().unwrap().push(request.spots);
            match request.spots {
                Some(spots) if spots < 2 => Err(Failure::Spots(refused("render.limit", "spots"))),
                _ => Ok(Vec::<Tile>::new()),
            }
        })
        .expect("the plates");
        seen.into_inner().unwrap()
    }

    /// a census count at or above the engine's own
    /// ceiling goes to the engine as `None`. Defect: a count above 64 raised the ceiling, so a
    /// page the engine refuses at `None` drew once the census was ready: the output changed with
    /// the census.
    #[test]
    fn a_count_from_the_engines_ceiling_up_is_the_engines() {
        let engine = ColorLimits::for_ppi(crate::tiles::tests::need(0, 0, 1, 1).ppi).spots;
        let pages = Mutex::new(Vec::new());
        let at = |spots| tries(&pages, [1; 32], 1, spots);
        assert_eq!(at(engine + 1), [None], "above the engine's");
        assert_eq!(at(engine), [None], "the engine's");
        assert_eq!(at(engine - 1), [Some(engine - 1)], "under the engine's");
    }

    /// once the engine refused a page's census
    /// count, that page's calls go at `None` at once; another page, and the same page of another
    /// document, still try their count. Defect: a page the census undercounts paid a refused
    /// call before each of its calls.
    #[test]
    fn a_refused_page_goes_at_the_engines_ceiling() {
        let pages = Mutex::new(Vec::new());
        assert_eq!(
            tries(&pages, [1; 32], 1, 1),
            [Some(1), None],
            "refused, then `None`"
        );
        assert_eq!(tries(&pages, [1; 32], 1, 1), [None], "the page again");
        assert_eq!(
            tries(&pages, [1; 32], 2, 1),
            [Some(1), None],
            "another page"
        );
        assert_eq!(
            tries(&pages, [2; 32], 1, 1),
            [Some(1), None],
            "another document"
        );
    }
}
