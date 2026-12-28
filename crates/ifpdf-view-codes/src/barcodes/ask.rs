//! What Barcodes, the guest, and View's reading of codes in a frame tell each other natively: where
//! the frame stands, what its region gave, and what a piece of the guest's own is made of.

use ifpdf_view_extension as wire;

use super::read::{Due, FrameRead};

/// The guest's questions ([`wire::Query::Native`]), each of a window.
pub enum CodesAsk {
    /// `Option<FrameAt>`: none where the frame held cannot be read as a page is, or still waits for
    /// the census of the file; the guest gives its region piece all the same.
    Frame(u64),
}

/// Where the frame held stands on a page read whole at the first ppi.
#[derive(Clone, Copy, Debug)]
pub struct FrameAt {
    pub ppi: u32,
    /// The frame in its pixels.
    pub within: [f64; 4],
    /// The trim box in points of the page as shown.
    pub trim: Option<[f64; 4]>,
}

/// What a frame's region gave ([`wire::Output::Codes`]).
pub struct Handed {
    pub document: u64,
    pub layers: u64,
    pub read: FrameRead,
}

/// The input of a piece of the guest's own ([`wire::Reader::Native`]).
pub struct Work {
    /// The opening and the choice of layers it was planned under.
    pub document: u64,
    pub layers: u64,
    pub again: Again,
    /// Of the record: the pixels of the look's place and of the code.
    pub ppi: u32,
    /// The page's pixels at the piece's ppi.
    pub raster: (u32, u32),
    /// In a frame: a Pharmacode as high as PG's least with two sensor heads.
    pub frame: bool,
}

/// What is drawn and read again, alone.
#[derive(Clone, Debug)]
pub enum Again {
    Look(Due),
    /// What a guest reads beside the looks, a type of its own.
    Own(wire::Native),
}
