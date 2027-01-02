//! What the page shows of a document: made by the program above, held by it, and given to the surface
//! by reference.

use std::ops::Range;
use std::sync::Arc;

use ifpdf_view_commands::{
    Askew, DeeperShown, Mark, Orientation, PageSheet, Popup, Sign, Tag, Units,
};
use ifpdf_view_drawing::{Cut, PageBoxes, ViewImage};

use crate::look::Look;
use crate::over::OverPage;

/// What the main view shows of a window, taken after every change.
#[derive(Clone, Debug, Default)]
pub struct Shown {
    /// Whether a document is open in the window.
    pub document: bool,
    /// The status line: page, zoom, the profile the colors are seen by, the drawing state, the message.
    pub status: String,
    /// The bytes of the status line told in the color of a warning, part by part.
    pub status_warning: Vec<Range<usize>>,
    /// The window's last message, as text; empty if none.
    pub message: String,
    /// The command for a terminal that mends what the message tells.
    pub command: Option<String>,
    /// The pictures, bottom first: the shown image alone
    /// once it is on screen; while tiles are missing, a coarser level under the tiles in.
    pub pictures: Vec<Arc<ViewImage>>,
    /// The one of them that is of the page before a reader described it with another size, and where it
    /// stands from its place by this page ([`ifpdf_view_commands::View::shown_apart`]).
    pub apart: Option<(Arc<ViewImage>, [f64; 2])>,
    /// The view's ppi, and the page's sheet at it, which all of the page stands by, a picture at
    /// another ppi too; `None`: the page's exact sides.
    pub ppi: u32,
    pub sheet: Option<PageSheet>,
    /// The page is of lines alone: its picture shows pixel for pixel, but where it is finer
    /// than the window's pixels.
    pub lines: bool,
    pub finer: bool,
    /// Logical pixels per point.
    pub scale: f64,
    /// The top left corner of the box the page shows as, in the area, logical pixels.
    pub origin: [f64; 2],
    /// How the page is shown.
    pub orientation: Orientation,
    /// The sides of the page as it is shown, in points: at an angle those of the box about it; and its
    /// color before a picture comes.
    pub page: Option<[f64; 2]>,
    /// The angle the page is shown at and its own sides; none of an upright page.
    ///
    pub askew: Option<Askew>,
    pub paper: [u8; 3],
    /// The page's frame with its copies while it is repeated, points from the page's top left; the
    /// color of the seam lines while they are shown.
    pub stage: Option<[f64; 4]>,
    pub seams: Option<[u8; 3]>,
    /// Where the seam lines stand, upright then level, points from the page's top left: the own
    /// frame's edges and its neighbors' within an overlap, none across an axis that does not
    /// repeat.
    pub seam_places: [Vec<f64>; 2],
    /// While the staggered cut is in effect and the seam lines are shown, the cut they follow in
    /// place of the frame's edges.
    pub seam_cut: Option<Arc<Cut>>,
    /// The own frame's sides in the hand, drawn under the pointer at once while the picture
    /// and the stage of their frame come: the frame, points from the page's top left, and the
    /// sides taken, left, top, right and bottom as the window shows them.
    pub side: Option<([f64; 4], [bool; 4])>,
    /// The sides a press at the pointer would take, with none in the hand, drawn wide: the
    /// frame, points from the page's top left, and those sides. A move of the pointer repaints.
    pub lit: Option<([f64; 4], [bool; 4])>,
    /// The area the session knows: width and height in logical pixels, the display scale.
    pub area: (f64, f64, f64),
    /// Where the session knows its free part to begin, from its top.
    pub free_top: f64,
    /// The current page's boxes, while they are shown over it; the crop box alone while the page is
    /// shown past it and the boxes are not.
    pub boxes: Option<PageBoxes>,
    /// The window's unit of length, the boxes' sizes in it.
    pub units: Units,
    /// The page shown, from 1, and its default user space to the shown box.
    pub page_number: usize,
    pub device: Option<[f64; 6]>,
    /// The active tool's overlay.
    pub overlay: Vec<Mark>,
    /// The box the active tool keeps over the document.
    pub popup: Option<Popup>,
    /// The boxes beside what the active tool found: the same `Arc` while
    /// nothing in them changes.
    pub tags: Option<Arc<[Tag]>>,
    /// The signs at the page that stand, the triangle and the wrench.
    pub signs: [Option<Sign>; 2],
    /// The sign of a linked window.
    pub linked: Option<Linked>,
    /// The deeper zoom beside the pointer, while it is open.
    pub deeper: Option<DeeperShown>,
    /// The canvases of the programs above over the page, the lowest first, and the number of
    /// the document they are told.
    pub canvases: Vec<OverPage>,
    pub page_document: u64,
    /// The pointer's look over the surface.
    pub look: Look,
    /// While the window waits for its level past the mark's first 0.3 s, the share of it done,
    /// 0 to 1: the page area dimmed under the mark.
    pub preparing: Option<f64>,
}

/// What the sign of a linked window says and how it looks.
#[derive(Clone, Debug, PartialEq)]
pub struct Linked {
    /// The window moves alone for now.
    pub alone: bool,
    pub name: String,
    pub tip: String,
}
