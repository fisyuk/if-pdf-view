//! The view of a window: the document and page it shows,
//! the zoom mode and the scale it gives, the page's orientation,
//! the page's place in the area, and the region of the page raster the area shows. Pure
//! arithmetic, no job and no toolkit type.
//!
//! Units: the area is in logical pixels, with `Area::scale` device pixels per logical pixel; the
//! view's scale is in logical pixels per point; its level, the scale times the display's scale,
//! is in device pixels per point. A picture is drawn at `ppi = max(1, round(72 · level))`, of a page
//! of lines alone rounded down; from 24 ppi up the level of Fit ([`whole_ppi`]) and of a step of zoom
//! at rest ([`Zoom::Near`]) is of a whole one. Under it a page of lines alone is drawn up to twice
//! finer than the window's pixels and shrunk by the window ([`View::ppi`]).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use ifpdf_view_document::{Document, Tilt};
use ifpdf_view_drawing::{
    Composite, Drawn, Field, ImageFilter, InkKind, LineWeight, Look, MAX_SIDE, ObjectProfiles,
    Offsets, Overlay, PageBoxes, Print, ROUGH_K, Region, Repeat, ShownInks, TILE_SIDE, Tile,
    TileKey, ViewImage, WideColor,
};
use ifpdf_view_extension::AreaShapes;
use ifpdf_view_qc::{Apart, Flexo, Marks};

use serde::{Deserialize, Serialize};

use crate::Error;
use crate::extension::PagePoint;
use crate::history::{History, Spot};
use crate::info::InfoList;
use crate::inks::Inks;
use crate::keys::Mods;
use crate::layers::ViewLayers;
use crate::session::geometry::Geometry;
use crate::session::letters::HeldLetters;
use crate::session::meter::{MeterBasis, MeterMark, MeterState};
use crate::session::modes::Mode;
use crate::session::schedule::ShownKey;
use crate::session::settings::LineWidth;
use crate::session::simulation::Gift;
use crate::session::smoothing::Smoothing;
use crate::session::trial::Trial;
use crate::split::Pass;
use crate::substrate::ViewSubstrate;
use crate::units::Units;

/// The least and the greatest level, device pixels per point.
pub const MIN_LEVEL: f64 = 1.0 / 64.0;
pub const MAX_LEVEL: f64 = 64.0;

/// The least and the greatest level of a view, of
/// its page's sides and those of what it shows of it, the page or a repeat's stage, points, and the
/// level Fit gives. The least is Fit's where that is under [`MIN_LEVEL`], but only where all that is
/// shown is at 1 ppi, the least the engine draws, at most [`View::FINER_PIECES`] pieces: a wrong
/// `/UserUnit` would else ask for a picture of gigabytes. The greatest is that of the greatest whole
/// ppi whose raster the engine still draws, at most [`MAX_LEVEL`] and never under [`MIN_LEVEL`].
fn levels(page: [f64; 2], shown: [f64; 2], fit: f64) -> [f64; 2] {
    let pieces = |side: f64| (side / 72.0 / f64::from(TILE_SIDE)).ceil();
    let whole = pieces(shown[0]) * pieces(shown[1]) <= f64::from(View::FINER_PIECES);
    let least = if whole { MIN_LEVEL.min(fit) } else { MIN_LEVEL };
    let ppi = (72.0 * f64::from(MAX_SIDE) / page[0].max(page[1])).floor();
    [least, (ppi / 72.0).clamp(MIN_LEVEL, MAX_LEVEL)]
}

/// The least ppi Fit ([`whole_ppi`]) and a step of zoom ([`Zoom::Near`]) make a whole one. Under it the
/// step to a whole one would be seen, and a page of lines alone is drawn finer instead
/// (`View::finer_ppi`).
const LEAST_WHOLE: f64 = 24.0;
/// How far off a whole ppi a level's own rounding can leave it.
const GRAIN: f64 = 1e-6;
/// The factor from which on a zoom is a step, shown at its whole ppi at once; a smaller one is a part
/// of a movement ([`Loose`]).
const STEP: f64 = 1.1;
/// The margin around the visible region a picture covers, and the grid its sides round out to,
/// in device pixels.
pub const MARGIN: u32 = 256;

/// How a view shows its page: the page as the PDF shows it (after `/Rotate`), flipped
/// about its own vertical axis when `flipped`, then turned `turns` quarter turns clockwise;
/// `back` when the sheet is seen from its back through a clear substrate. The default: upright,
/// front, unflipped. Every command acts on the picture as it stands on the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Orientation {
    turns: u8,
    flipped: bool,
    back: bool,
}

impl Orientation {
    /// The page as the PDF shows it.
    pub(crate) const UPRIGHT: Orientation = Orientation {
        turns: 0,
        flipped: false,
        back: false,
    };

    /// Quarter turns clockwise, 0 to 3.
    pub fn turns(self) -> u8 {
        self.turns
    }

    /// Whether the picture is a mirror image: the flip and the back side cancel each other.
    pub fn mirrored(self) -> bool {
        self.flipped != self.back
    }

    /// Whether the sheet is seen from its back.
    pub fn back(self) -> bool {
        self.back
    }

    /// The picture turned by `quarters` quarter turns clockwise (negative: counterclockwise).
    pub fn turned(self, quarters: i8) -> Orientation {
        let turns = (i16::from(self.turns) + i16::from(quarters)).rem_euclid(4);
        Orientation {
            turns: turns as u8,
            ..self
        }
    }

    /// The same side and mirror at `turns` quarter turns clockwise.
    pub(crate) fn at(self, turns: u8) -> Orientation {
        Orientation {
            turns: turns % 4,
            ..self
        }
    }

    /// The picture flipped left to right about the screen's vertical axis:
    /// with the stored form "flip first, then turn", the turns negated and the flip
    /// toggled.
    pub fn mirror(self) -> Orientation {
        Orientation {
            turns: (4 - self.turns) % 4,
            flipped: !self.flipped,
            back: self.back,
        }
    }

    /// The sheet turned over: the geometry of [`Orientation::mirror`], the side toggled.
    pub fn turn_over(self) -> Orientation {
        Orientation {
            back: !self.back,
            ..self.mirror()
        }
    }

    /// This after `first`: a page shown by `first`, and the picture then shown by this, is the page
    /// shown by the result. With the stored form "flip first, then turn" a turn made before a flip
    /// counts backward.
    pub(crate) fn after(self, first: Orientation) -> Orientation {
        let turns = if self.flipped {
            4 + self.turns - first.turns
        } else {
            self.turns + first.turns
        };
        Orientation {
            turns: turns % 4,
            flipped: self.flipped != first.flipped,
            back: self.back != first.back,
        }
    }

    /// What undoes this: a flipped one is its own inverse.
    pub(crate) fn undone(self) -> Orientation {
        Orientation {
            turns: if self.flipped {
                self.turns
            } else {
                (4 - self.turns) % 4
            },
            ..self
        }
    }

    /// This as seen from the front: the turn and the mirror alone.
    pub(crate) fn of_front(self) -> Orientation {
        Orientation {
            back: false,
            ..self
        }
    }

    /// The point `at` turned and mirrored about the page's top left corner: the linear part of
    /// [`Orientation::affine`].
    pub(crate) fn way(self, at: [f64; 2]) -> [f64; 2] {
        apply(self.affine([0.0, 0.0]), at)
    }

    /// The angle as seen of a line at `page` degrees on the shown page, both counterclockwise from
    /// the level by the rest of 180 ([`crate::gauge::rest`]): the stored form "flip first, then
    /// turn", read from the field `flipped`, for [`Orientation::affine`], which the surface draws
    /// by, reads it and not [`Orientation::mirrored`]. Plain arithmetic: 0 and 90 stay exact.
    pub fn angle_seen(self, page: f64) -> f64 {
        let flipped = if self.flipped { 180.0 - page } else { page };
        crate::gauge::rest(flipped - 90.0 * f64::from(self.turns))
    }

    /// The angle on the shown page of a line at `seen` degrees as seen: [`Orientation::angle_seen`]
    /// undone.
    pub fn angle_on_page(self, seen: f64) -> f64 {
        let turned = seen + 90.0 * f64::from(self.turns);
        crate::gauge::rest(if self.flipped { 180.0 - turned } else { turned })
    }

    /// The sides of the shown box of a box of `size`: swapped for an odd number of turns.
    pub fn sides(self, size: [f64; 2]) -> [f64; 2] {
        let [width, height] = size;
        if self.turns % 2 == 1 {
            [height, width]
        } else {
            [width, height]
        }
    }

    /// The map of the points of the box `size` (y down from its top left) onto its shown box,
    /// as kurbo's `Affine` coefficients `[a, b, c, d, e, f]`: x' = a·x + c·y + e,
    /// y' = b·x + d·y + f.
    pub fn affine(self, size: [f64; 2]) -> [f64; 6] {
        let [w, h] = size;
        match (self.turns % 4, self.flipped) {
            (0, false) => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            (1, false) => [0.0, 1.0, -1.0, 0.0, h, 0.0],
            (2, false) => [-1.0, 0.0, 0.0, -1.0, w, h],
            (_, false) => [0.0, -1.0, 1.0, 0.0, 0.0, w],
            (0, true) => [-1.0, 0.0, 0.0, 1.0, w, 0.0],
            (1, true) => [0.0, -1.0, -1.0, 0.0, h, w],
            (2, true) => [1.0, 0.0, 0.0, -1.0, 0.0, h],
            (_, true) => [0.0, 1.0, 1.0, 0.0, 0.0, 0.0],
        }
    }
}

/// A page shown at an angle: the angle and the sides of the upright
/// page, in points. What is shown is the box about it, of the sides `tilt.size(sides)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Askew {
    pub tilt: Tilt,
    pub sides: [f64; 2],
}

pub(crate) use ifpdf_view_extension::{apply, invert};

/// A view's turn and mirror of the page, their inverse, its scale and its origin
/// ([`View::turned`]).
pub(crate) type Turned = ([f64; 6], [f64; 6], f64, [f64; 2]);

/// The inverse of an orientation's map: its linear part is a signed permutation, so the inverse
/// is its transpose, exact.
fn inverse(m: [f64; 6]) -> [f64; 6] {
    let [a, b, c, d, e, f] = m;
    [a, c, b, d, -(a * e + b * f), -(c * e + d * f)]
}

/// A view's zoom mode. `Natural` and `Pixels` are recomputed from their ppi, the display's
/// and the area's display scale whenever one changes. `view.zoom.set` gives `Scale` for a scale and a
/// percent, but for 100 %; every zoom by a factor and the zoom to a
/// rectangle give `Near`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Zoom {
    /// The whole page inside the area.
    Fit,
    /// The real size: `ppi / 72` logical pixels per point, the display's pixels per inch when none.
    ///
    Natural(Option<f64>),
    /// One device pixel per pixel of the page raster at `ppi`.
    Pixels(f64),
    /// Logical pixels per point.
    Scale(f64),
    /// The scale the steps of zoom came to, logical pixels per point: the aim. Shown is the scale of
    /// the whole ppi its picture is drawn at, so that the picture stands pixel for pixel; under
    /// [`LEAST_WHOLE`] the aim itself. The next step goes on from the aim ([`View::aim`]), so that a
    /// step back gives the first scale again.
    Near(f64),
}

/// A movement of the zoom, by steps under [`STEP`]: it is shown exact until the view rests, and then
/// lands at the whole ppi beside ([`View::land`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Loose {
    /// When its last event came.
    at: Instant,
    /// The aim it is at: of a zoom set beside it the mark says nothing.
    aim: f64,
    /// The scale it shows.
    scale: f64,
}

/// The document area of a window, as the Window reports it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    /// Logical pixels.
    pub width: f64,
    pub height: f64,
    /// Device pixels per logical pixel.
    pub scale: f64,
}

impl Default for Area {
    fn default() -> Area {
        Area {
            width: 0.0,
            height: 0.0,
            scale: 1.0,
        }
    }
}

/// Whether the view draws.
#[derive(Clone, Debug, PartialEq)]
pub enum DrawState {
    Idle,
    Drawing,
    /// `view.draw.stop`: nothing is drawn until the view changes.
    Stopped,
    /// The page cannot be drawn: the error shows on the page area and in the status line.
    Refused(Error),
}

/// What is on its way into a window ([`View::opening`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Coming {
    #[default]
    Nothing,
    /// A file is being read, for less than [`crate::session::READING`]: the document shown stands
    /// still.
    Reads,
    /// The reading goes on, or a PDF of the file read is being made: the document shown lives.
    Makes,
}

/// A document of the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DocumentId(pub u64);

/// What a relayout keeps in place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Keep {
    /// The kept place ([`Kept`]) as it is: the area changed, the scale with its display, or the
    /// repeat's frame.
    Place,
    /// The kept place, zoomed about this point of the area (logical pixels).
    Zoom([f64; 2]),
    /// The page point shown at this point of the area (logical pixels): `Move` to the same point,
    /// the kept place going on where it gives the same.
    At([f64; 2]),
    /// The page point at `from` at the old scale goes to `to` at the new one (logical pixels of
    /// the area), and the place is kept anew.
    Move { from: [f64; 2], to: [f64; 2] },
    /// The page's top left corner at the area's; the place is kept anew.
    Corner,
}

/// The place chosen last, by a pan or a command that puts one ([`View::choose`]). A zoom, a change
/// of the area and a new frame of the repeat derive the shown place from it ([`View::stand`]) and
/// leave it whole, so that the way back gives it back. In the page's own axes: a turn and a mirror
/// carry it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Kept {
    /// The page point ([`View::page_point`]) at the area's middle, no limit applied.
    middle: [f64; 2],
    /// The sides whose edge was past the area's: left and top below 0, right and bottom above, each
    /// by the stage's reach then ([`Edges`]); 0 for a side whose edge nobody took there.
    past: [f64; 4],
    /// The point the zooms since then were about, from the area's middle, logical pixels.
    about: [f64; 2],
    /// Whether a zoom was made since then, in the area as it is: `about` is a point somebody chose.
    zoomed: bool,
    /// The largest scale since then: a zoom in from it goes on from the place shown.
    deepest: f64,
}

impl Kept {
    /// The same place of the page by its other area, whose top left lies `by` from this one's. Its
    /// edges are others: none is past the area's.
    pub(crate) fn of_other_area(self, by: [f64; 2]) -> Kept {
        let [x, y] = self.middle;
        Kept {
            middle: [x + by[0], y + by[1]],
            past: [0.0; 4],
            ..self
        }
    }
}

/// How far from the first point of a turn of zooms, along each axis, a zoom is still about it,
/// logical pixels: a hand on a wheel moves the mouse.
const PLAY: f64 = 3.0;

/// The gray beside the stage above which its edge counts as past the area's, logical pixels: more
/// than rounding leaves.
const PAST: f64 = 1e-6;

/// How the shown stage lies over the area along one axis, logical pixels ([`View::edges`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Edges {
    /// How much larger than the area the stage is.
    room: f64,
    /// The same in areas, a half at most.
    reach: f64,
    /// The gray before the stage and after it.
    gray: [f64; 2],
}

/// A picture a view needs or has in flight.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Need {
    pub page: usize,
    pub ppi: u32,
    /// Of the field, as `visible` is.
    pub region: Region,
    pub max_k: u8,
    /// A first picture that may miss fine details, at `max_k` 1:
    /// the exact one is asked after it, at k 1 too with smoothing Off.
    pub rough: bool,
    /// The page's raster at `ppi`, and the raster the pictures stand on.
    pub field: Field,
    /// How far past the field's own edge the region reads ([`View::past`]).
    pub past: u32,
    /// How the page is drawn: its layers and the filter of its
    /// images.
    pub drawn: Drawn,
    /// The visible region, updated by a pan inside the need: the center the next call's cells
    /// are sorted from.
    pub visible: Region,
}

/// The page, the ppi, the weight of the lines and the angle of a picture: pictures of one ppi stand for
/// several zooms.
pub(crate) type PictureOf = (usize, u32, LineWeight, Tilt);

impl Need {
    /// What the need's picture is of.
    pub(crate) fn of(&self) -> PictureOf {
        (self.page, self.ppi, self.drawn.lines, self.drawn.tilt)
    }

    /// The sheet's cells the need asks.
    pub(crate) fn cells(&self) -> Vec<(u32, u32)> {
        self.cells_of(self.region)
    }

    /// Whether the need asks a quick pass under a smoothing `ceiling`, as
    /// [`ifpdf_view_drawing::PlatesRequest::quick`] says it.
    pub(crate) fn quick(&self, ceiling: u8) -> bool {
        self.rough || self.max_k < ceiling
    }

    /// The pass its calls' costs are kept under: a rough one's apart, at [`ROUGH_K`], for they say
    /// nothing of the exact ones'.
    pub(crate) fn pass(&self) -> Pass {
        let kind = if self.rough { ROUGH_K } else { self.max_k };
        (self.page, kind, self.ppi)
    }

    /// The sheet's cells a region of the need's field reads.
    pub(crate) fn cells_of(&self, region: Region) -> Vec<(u32, u32)> {
        self.field.cells(region, self.past)
    }

    /// Whether a region of the need's field, as its visible one, reads every cell of the sheet. Its
    /// call has the whole page for its window then, where the engine's `rough_window` leaves
    /// nothing out.
    pub(crate) fn whole(&self, visible: Region) -> bool {
        let (width, height) = self.field.sheet;
        let sheet = u64::from(width.div_ceil(TILE_SIDE)) * u64::from(height.div_ceil(TILE_SIDE));
        self.cells_of(visible).len() as u64 == sheet
    }

    /// Whether `other` asks the same picture: page, ppi, region, pass, how the page is drawn and
    /// what its pictures stand on; the visible region aside.
    pub(crate) fn same(&self, other: &Need) -> bool {
        self.page == other.page
            && self.ppi == other.ppi
            && self.region == other.region
            && (self.max_k, self.rough) == (other.max_k, other.rough)
            && self.drawn == other.drawn
            && (self.field, self.past) == (other.field, other.past)
    }
}

/// The bytes of composites a view keeps across needs: about five needs of
/// 3456 × 2160 with their margin.
pub(crate) const COMPOSITES_KEPT_BYTES: usize = 256 << 20;

/// The composites a view keeps across needs: every composite made at the shown inks,
/// the least recently used let go first past a limit, never one the held need pins.
#[derive(Clone, Debug, Default)]
pub(crate) struct KeptComposites {
    map: HashMap<TileKey, (Arc<Composite>, u64)>,
    order: BTreeMap<u64, TileKey>,
    bytes: usize,
    clock: u64,
}

impl KeptComposites {
    /// The composites kept (the timing log's `composites_kept`).
    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }

    /// The composite of `key`, now the most recently used.
    pub(crate) fn get(&mut self, key: &TileKey) -> Option<Arc<Composite>> {
        self.clock += 1;
        let clock = self.clock;
        let (composite, used) = self.map.get_mut(key)?;
        self.order.remove(used);
        *used = clock;
        self.order.insert(clock, *key);
        Some(Arc::clone(composite))
    }

    /// Keeps `composite`, then lets go of the least recently used not `pinned` while the bytes
    /// pass `limit`.
    pub(crate) fn insert(
        &mut self,
        composite: Arc<Composite>,
        pinned: impl Fn(&TileKey) -> bool,
        limit: usize,
    ) {
        self.clock += 1;
        let key = composite.key;
        let bytes = composite.rgba.len();
        if let Some((old, used)) = self.map.insert(key, (composite, self.clock)) {
            self.order.remove(&used);
            self.bytes -= old.rgba.len();
        }
        self.order.insert(self.clock, key);
        self.bytes += bytes;
        let mut spared = Vec::new();
        while self.bytes > limit {
            let Some((used, key)) = self.order.pop_first() else {
                break;
            };
            if pinned(&key) {
                spared.push((used, key));
            } else if let Some((old, _)) = self.map.remove(&key) {
                self.bytes -= old.rgba.len();
            }
        }
        self.order.extend(spared);
    }

    /// Whether `key`'s composite is kept.
    pub(crate) fn contains(&self, key: &TileKey) -> bool {
        self.map.contains_key(key)
    }

    /// Keeps only the `pinned` composites.
    pub(crate) fn retain_pinned(&mut self, pinned: impl Fn(&TileKey) -> bool) {
        let (map, order) = (&mut self.map, &mut self.order);
        let mut freed = 0;
        map.retain(|key, (composite, used)| {
            let keep = pinned(key);
            if !keep {
                freed += composite.rgba.len();
                order.remove(used);
            }
            keep
        });
        self.bytes -= freed;
    }

    pub(crate) fn clear(&mut self) {
        *self = Self {
            clock: self.clock,
            ..Self::default()
        };
    }

    /// The composites kept, in no order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &Arc<Composite>> {
        self.map.values().map(|(composite, _)| composite)
    }

    /// The bytes kept.
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }
}

/// A plates job's call, set by the job once chosen: its cells and whether a margin strip.
pub(crate) type FlightCall = Arc<std::sync::Mutex<Option<(Vec<(u32, u32)>, bool)>>>;

/// The tiles of a need's pass so far, held while the need lasts: the cells found in
/// memory or on disk, then those of each engine call as it returns.
#[derive(Clone, Debug)]
pub(crate) struct Held {
    pub need: Need,
    /// The window's smoothing ceiling the pass was held under.
    pub ceiling: u8,
    pub tiles: Vec<Arc<Tile>>,
    /// The quick k = 1 pass; after a pan its cells found at the ppi's k are held at that k.
    pub quick: bool,
    /// The pass's cells not yet asked, center-out at the last sort; forgotten when the view
    /// leaves the need.
    pub remaining: Vec<(u32, u32)>,
    /// The pass's engine calls: their cells and their `Render::plates` time.
    pub calls: Vec<(usize, Duration)>,
    /// A quick pass going screen first, and any rough one: the box of its visible cells,
    /// which it ends with and its image covers, with a repeat the visible region itself; else
    /// the need's region.
    pub scope: Option<Region>,
    /// Started on the interface thread from the tiles in memory with kept composites while its
    /// first job looks up the other cells: that job's tiles join it.
    pub lookup: bool,
    /// When the pass was held: a move after it holds its next call until the rest,
    /// but for a k 1 pass that misses a visible cell.
    ///
    pub since: std::time::Instant,
    /// The complete quick pass whose picture is on the screen while this one draws the same need:
    /// until every cell has its own tile, every change of what is shown is made of these
    /// tiles where this pass has none ([`View::under`]).
    pub under: Option<Box<Held>>,
}

impl Held {
    /// What stays under a pass of `need` that takes this one's place: this one, a quick pass
    /// complete, else what lies under it; nothing for another need.
    pub(crate) fn stays_under(mut self, need: &Need) -> Option<Box<Held>> {
        let now = &self.need;
        if (now.page, now.ppi, now.region, &now.drawn, now.field)
            != (need.page, need.ppi, need.region, &need.drawn, need.field)
        {
            return None;
        }
        let under = self.under.take();
        if self.quick && self.complete() {
            Some(Box::new(self))
        } else {
            under
        }
    }

    /// Whether every cell of the need has a held tile.
    pub(crate) fn complete(&self) -> bool {
        let cells = self.need.cells_of(self.scope.unwrap_or(self.need.region));
        let held: HashSet<(u32, u32)> = self
            .tiles
            .iter()
            .map(|tile| (tile.key.column, tile.key.row))
            .collect();
        !cells.is_empty() && cells.iter().all(|cell| held.contains(cell))
    }

    /// Whether a tile of the pass is its cell's own, drawn as the full pass draws it: by the pass,
    /// for with smoothing Off that is at k 1 too, or found at a higher k by a quick one, with Off
    /// at k 1 by a rough one.
    pub(crate) fn own(&self, key: &TileKey) -> bool {
        !self.quick || key.k >= self.ceiling.min(2)
    }

    /// Whether the pass holds a rough tile.
    pub(crate) fn rough(&self) -> bool {
        self.need.rough && self.tiles.iter().any(|tile| tile.key.k == ROUGH_K)
    }

    /// The k of the pass's image: 1 for a quick pass, [`ROUGH_K`] with a rough tile in it, else its
    /// tiles'.
    pub(crate) fn k(&self) -> u8 {
        if self.rough() {
            ROUGH_K
        } else if self.quick {
            1
        } else {
            self.tiles.first().map_or(0, |tile| tile.key.k)
        }
    }
}

/// The tile pictures of a need: one per cell, made once from its composite as it
/// comes, a k = 4 picture replacing a quick one, and one that holds more of a shifted cell one
/// that holds less; started with the pictures of the cells it shares with the need before it.
#[derive(Clone, Debug)]
pub(crate) struct Partial {
    pub need: Need,
    /// By cell; a picture has the region and the k of the composite it was made from.
    pub pictures: HashMap<(u32, u32), Arc<ViewImage>>,
    /// The cells whose picture is their own tile's ([`Held::own`]).
    pub own: HashSet<(u32, u32)>,
    /// The stand-ins by cell: pictures at k 0 made from finer
    /// tiles in memory, over the cell whole or a part of it, until its own tile is drawn.
    pub stands: HashMap<(u32, u32), Arc<ViewImage>>,
    /// The cells looked at for a stand-in in the shown inks, found or not.
    pub looked: HashSet<(u32, u32)>,
    /// Its quick pass is shown whole, or its need, smaller than its raster, completed: it is
    /// still drawn, over the image, and seeds the next pass or need with the same pictures, so
    /// the window keeps their images.
    pub done: bool,
}

/// The cells a composite job makes stand-ins of, and their page, ppi, way of drawing and smoothing
/// ceiling: a job that fails says nothing of them itself.
#[derive(Clone, Debug)]
pub(crate) struct Standing {
    pub of: (usize, u32, Drawn, u8),
    /// Rough tiles serve too: not while the window's tool goes by exact ones alone.
    pub rough: bool,
    pub cells: Vec<(u32, u32)>,
}

/// What a ground is of: its page, ppi and way of drawing, and the frame that is repeated.
pub(crate) type GroundKey = (usize, u32, Drawn, Option<Repeat>);

/// A ground's tiles: the whole page, or the frame that is repeated, at a coarse ppi, k = 1.
#[derive(Clone, Debug)]
pub(crate) struct GroundTiles {
    pub page: usize,
    pub ppi: u32,
    pub field: Field,
    pub drawn: Drawn,
    pub tiles: Vec<Arc<Tile>>,
}

/// A view's ground, with a job slot and a generation of its own: only a page change,
/// an opening, `view.draw.stop` and closing raise it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Ground {
    pub generation: u64,
    /// The page, the frame that is repeated, and the ppi cap, computed once for both.
    pub cap: Option<(usize, Option<Repeat>, Option<u32>)>,
    /// The ground job in flight.
    pub in_flight: Option<GroundKey>,
    /// A refused ground: not asked again.
    pub refused: Option<GroundKey>,
    pub held: Option<GroundTiles>,
    pub composites: HashMap<TileKey, Arc<Composite>>,
    /// The ground's image, or a bridged one.
    pub image: Option<Arc<ViewImage>>,
    /// The image is a replaced whole-page image, until the ground's own comes; it has no tiles.
    pub bridged: bool,
    /// The composite generation the image was made at.
    pub made: Option<u64>,
    /// The inks the image is in, a bridged one too: [`View::ink_generation`].
    pub inks: u64,
}

/// What a window's quality control tool makes of its pictures:
/// the inks shifted, then the plates as the print has them, both before the covering, or the places
/// marked, last of all. A tool that changes the plates in another way brings a field of its own.
/// The repeat goes before them all, and together with any.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Treatment {
    /// What is repeated: the frame, left, top, right, bottom in points from the page's top left,
    /// y down, as [`View::page_point`] gives them; the axes; the overhang.
    pub repeat: Option<Repeat>,
    pub shift: Option<Shift>,
    /// The filter of images the window draws with while the tool reads samples:
    /// `Off` where the page's census says it may
    /// change the page, else `Document`.
    pub images: ImageFilter,
    /// The tool reads samples and the census is not there yet: neither print nor marks.
    ///
    pub waits: bool,
    pub print: Option<Printed>,
    pub marking: Option<Marking>,
    /// Areas an extension fills over the page, in place of a marking:
    /// neither [`Treatment::reads_samples`] nor
    /// [`Treatment::exact_only`] asks of them, for they come from no plate.
    pub areas: Option<Areas>,
    /// A mode's outlines, laid last.
    ///
    pub outlines: Option<Outlines>,
}

/// What a window's mode asks of its composites.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Outlines {
    /// How much of the artwork's own color stays, as [`ifpdf_view_drawing::Look::artwork`]: 0 in
    /// Wireframe.
    pub artwork: u8,
    /// The images' frames and their crosses are outlined.
    pub images: bool,
}

impl Treatment {
    /// Whether what the tool makes goes by single samples, not by their means: it waits for the
    /// census, it prints, or it marks weak inks or the overlaps of inks. Neither a smoothed tile
    /// nor one reduced from finer ones holds them, nor one the filter of images made.
    ///
    pub fn reads_samples(&self) -> bool {
        let marks = self.marking.as_ref().map(|marking| &marking.marks);
        self.waits
            || self.print.is_some()
            || matches!(marks, Some(Marks::Weak(_) | Marks::Overlap(_)))
    }

    /// Whether the picture is made of exact tiles alone, from the first: it finds
    /// something by the plates, and on a rough tile, which may miss a fine detail, it would show
    /// none where there is one. So with any marks but those of a comparison, which come from no plate
    /// of the picture, with the overlaps of a repeat's copies marked
    /// ([`Repeat::overlaps`]), and while it waits, for what comes may mark. A print, a shift and a
    /// repeat find nothing: alone or together they take rough tiles.
    pub fn exact_only(&self) -> bool {
        let of_plates = |marking: &Marking| !matches!(marking.marks, Marks::Differ(_));
        self.waits
            || self.marking.as_ref().is_some_and(of_plates)
            || (self.repeat.as_ref())
                .is_some_and(|repeat| repeat.faults.is_some() && repeat.overlaps())
    }

    /// Whether `next` differs in what the print goes by alone: the numbers, the curve, its way,
    /// the plates' choice, Prints at; the same inks printed.
    pub fn new_numbers(&self, next: &Treatment) -> bool {
        let (Some(now), Some(asked)) = (&self.print, &next.print) else {
            return false;
        };
        let of = now.print.tables.iter().map(|(ink, _)| ink);
        (&now.by, &now.file) != (&asked.by, &asked.file)
            && of.eq(asked.print.tables.iter().map(|(ink, _)| ink))
            && (&self.repeat, &self.shift, &self.marking, &self.outlines)
                == (&next.repeat, &next.shift, &next.marking, &next.outlines)
            && self.areas == next.areas
            && (self.images, self.waits) == (next.images, next.waits)
    }

    /// Whether `next` differs only by how faded the artwork is around the marks of a comparison: its
    /// slider dragged waits for the picture on its way as new numbers do.
    pub(crate) fn new_look(&self, next: &Treatment) -> bool {
        let faded =
            (self.marking.as_ref().zip(next.marking.as_ref())).is_some_and(|(now, asked)| {
                matches!(now.marks, Marks::Differ(_))
                    && now.marks == asked.marks
                    && now.look != asked.look
            });
        faded
            && Treatment {
                marking: next.marking.clone(),
                ..self.clone()
            } == *next
    }

    /// Whether `next` differs only by the frame repeated: a side dragged waits for the
    /// picture on its way as new numbers do.
    pub(crate) fn new_frame(&self, next: &Treatment) -> bool {
        let moved = (self.repeat.as_ref().zip(next.repeat.as_ref()))
            .is_some_and(|(now, asked)| now.frame != asked.frame);
        moved
            && Treatment {
                repeat: next.repeat.clone(),
                ..self.clone()
            } == *next
    }
}

/// The shift of a window's shown inks: how far apart they stand
/// and the inks that move, sorted, all shown ones but the Technical.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shift {
    pub apart: Apart,
    pub inks: Vec<String>,
}

impl Shift {
    /// How far each ink stands from its place at `ppi`; `None` where none moves, the shift being
    /// under a pixel there: the picture is the file's.
    pub fn offsets(&self, ppi: u32) -> Option<Offsets> {
        let offset = |ink: &String| (ink.clone(), self.apart.offset(ink, ppi));
        (self.apart.reach(ppi) > 0).then(|| Offsets(self.inks.iter().map(offset).collect()))
    }
}

/// The print of a window's shown inks, what it is made by, and the name of the curve's file,
/// the status line's.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Printed {
    pub by: Flexo,
    pub file: Option<String>,
    pub print: Print,
}

/// What the composites of a window are marked with: the
/// places its quality control tool finds, and how they look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Marking {
    pub marks: Marks,
    pub look: Look,
}

/// The areas a window's check fills over the page.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Areas {
    /// The page the shapes are of, from 1.
    pub page: usize,
    pub shapes: AreaShapes,
    /// Of each group its color and its opacity in percent.
    pub looks: Vec<([u8; 3], u32)>,
    /// How much of the artwork's own color stays, as [`ifpdf_view_drawing::Look::artwork`].
    pub artwork: u8,
}

/// The navigator's picture: the page's last whole picture made
/// small, and what it was made from; a replaced image's pixels are not kept for it.
#[derive(Clone, Debug)]
pub(crate) struct Overview {
    pub image: Arc<ViewImage>,
    pub source: Weak<ViewImage>,
}

/// The color of an ink's square in the list.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Swatch {
    /// The last tone of the ink's table. The square is its sRGB, one for many of them; the Lab is
    /// its own.
    pub(crate) color: WideColor,
    pub(crate) lab: [f32; 3],
    /// The solid of the color the file gives the ink on the page shown last with it; else that of
    /// its CMYK, which gives way to such a one.
    pub(crate) own: bool,
}

/// The view of one window.
#[derive(Clone, Debug)]
pub struct View {
    pub(crate) document: Option<DocumentId>,
    pub(crate) name: Option<String>,
    pub(crate) pages: usize,
    pub(crate) page: usize,
    /// The sides of the page as it is shown, in points: of one turned by `tilt` those of the box about
    /// it. `None` before a document or when refused. [`View::take_page`] and [`View::lean`] write it
    /// with the two fields below.
    pub(crate) size: Option<[f64; 2]>,
    /// The page's own sides (`Render::size`), before the tilt.
    pub(crate) upright: Option<[f64; 2]>,
    /// The angle the page is shown turned by, before the side, the mirror and the quarter turns.
    ///
    pub(crate) tilt: Tilt,
    /// The document with its pages turned by `tilt`; none of an upright page
    /// ([`View::picture_document`]).
    pub(crate) tilted: Option<Document>,
    /// The page's images are drawn without the smoothing they ask for, since of the files linked this
    /// one or another is shown at an angle. The session writes it.
    pub(crate) unsmoothed: bool,
    pub(crate) zoom: Zoom,
    /// The scale Fit gives at most: the panes linked beside it have pages that fit no larger.
    /// The session writes it.
    pub(crate) fit_most: Option<f64>,
    /// What the files aligned with this one by points show, its own page with it.
    /// The session writes it.
    pub(crate) beside: Option<Beside>,
    pub(crate) scale: f64,
    /// The movement of the zoom that has not landed yet.
    pub(crate) loose: Option<Loose>,
    pub(crate) orientation: Orientation,
    /// The top left corner of the box the page shows as (`orientation.sides(size)`), in the
    /// area, logical pixels.
    pub(crate) origin: [f64; 2],
    /// The place `origin` is derived from.
    pub(crate) kept: Kept,
    /// The places looked at before and left by Previous View.
    pub(crate) history: History,
    pub(crate) area: Area,
    /// Where the area's part with nothing laid over it begins, from its top ([`Session::set_free_top`]).
    ///
    /// [`Session::set_free_top`]: crate::Session::set_free_top
    pub(crate) free_top: f64,
    pub(crate) picture_generation: u64,
    pub(crate) opening_generation: u64,
    /// The view's one image: its need's composites placed into one picture.
    pub(crate) shown: Option<Arc<ViewImage>>,
    /// What the shown image holds, for its need.
    pub(crate) shown_key: Option<ShownKey>,
    /// The sides and the anchor, both before the tilt, of the page shown by the picture that
    /// [`View::under_picture_of`] left here, until one of this document's own comes.
    pub(crate) shown_of: Option<([f64; 2], [f64; 2])>,
    /// Of a document whose pages a reader describes, what stays at its place on the screen as a page
    /// gets another size, by the page, points from its top left corner; empty for any other.
    pub(crate) anchors: Arc<[[f64; 2]]>,
    /// The shown image is of the quick k = 1 tiles: `max_k` 4 tiles follow.
    pub(crate) shown_quick: bool,
    /// The last Stop Drawing came while the window was not yet drawn in full.
    pub(crate) stopped_short: bool,
    /// The shown image was sharp and up to date when the tab was hidden, and nothing it is drawn
    /// with has changed since.
    pub(crate) stands: bool,
    /// The k of the shown image's tiles.
    pub(crate) shown_k: u8,
    /// The plates job in flight: its need.
    pub(crate) in_flight: Option<Need>,
    /// The plates job in flight: its call's cells once chosen, and whether a margin strip.
    ///
    pub(crate) flight_call: FlightCall,
    /// The tiles of the current need, held (pinned) while the need lasts.
    pub(crate) held: Option<Held>,
    /// The tile pictures of the newest need; dropped when its image is shown.
    pub(crate) partial: Option<Partial>,
    /// The whole page at a coarse ppi, under the missing tiles.
    pub(crate) ground: Ground,
    /// The navigator's picture of the page, none before one is made.
    pub(crate) overview: Option<Overview>,
    /// Raised by every ink command and by all that raises the picture generation.
    pub(crate) composite_generation: u64,
    /// Raised by new inks alone: the inks a picture is in.
    pub(crate) ink_generation: u64,
    /// The held tiles' composites at the composite generation.
    pub(crate) composites: HashMap<TileKey, Arc<Composite>>,
    /// The composites kept across needs, cleared with the inks.
    pub(crate) composites_kept: KeptComposites,
    /// The composite job in flight: its composite generation and its trial generation, 0 for a job
    /// of no trial. By both, for a trial begun anew stops its job and starts the next at the same
    /// composite generation: the stopped one, as it returns, frees no slot but its own.
    pub(crate) composing: Option<(u64, u64)>,
    /// What that job stands in for, when it makes stand-ins.
    pub(crate) standing: Option<Standing>,
    /// The inks of the view.
    pub(crate) inks: Inks,
    /// The layers of the view.
    pub(crate) layers: ViewLayers,
    /// The embedded profiles of CMYK objects: the window's choice, at first the setting's
    /// ([`crate::profiles`]).
    pub(crate) profiles: ObjectProfiles,
    /// The swatches known, by ink name: of an ink not on the page shown the one known last.
    pub(crate) swatches: HashMap<String, Swatch>,
    /// The shades near the substrate and their Lab, by ink name, computed with the swatches, each
    /// anew with its own.
    pub(crate) shades: HashMap<String, ([u8; 3], [f32; 3])>,
    /// What the inks are printed on.
    pub(crate) substrate: ViewSubstrate,
    /// The trial of a display color in the open picker.
    pub(crate) trial: Option<Trial>,
    /// Raised by `trial_start` and `trial_end`, and as a number begins or ends to be tried.
    pub(crate) trial_generation: u64,
    /// The time the shown image's tiles took in their plates job, and its composites in theirs.
    pub(crate) plates_time: Option<std::time::Duration>,
    pub(crate) composite_time: Option<std::time::Duration>,
    /// The run times of every composite job applied, summed (`tile_time`'s `compose_ms`).
    pub(crate) composed_time: std::time::Duration,
    /// What is on its way into the window in place of the document shown.
    pub(crate) coming: Coming,
    pub(crate) state: DrawState,
    /// It draws nothing yet, for the window it follows has work under way;
    /// each ask sets it anew.
    pub(crate) held_back: bool,
    pub(crate) message: Option<Error>,
    /// A file brought to it did not open while it showed no document. It outlives the message,
    /// and says nothing once a document is shown.
    pub(crate) unopened: bool,
    /// The current page's boxes (`Render::boxes`), read with its size; `None` before a document.
    pub(crate) boxes: Option<Result<PageBoxes, Error>>,
    /// The unit of lengths: the application's (`Session::set_units`, its one writer), here so that
    /// what reads a view has it.
    pub(crate) units: Units,
    /// The window's edge smoothing: from the stored setting
    /// when the window opens, kept across its openings, never stored per window.
    pub(crate) smoothing: Smoothing,
    /// The document is not a PDF: the reader of its format gives samples that are means already,
    /// and nothing beside them.
    pub(crate) means: bool,
    /// Every page of the document is of lines alone (`MadeOf::lines`): drawn one sample to a pixel, at
    /// a ppi never over the view's, and shown pixel for pixel.
    ///
    pub(crate) lines: bool,
    /// How thick such lines are drawn: the setting's choice, set as a document opens and by
    /// `app.lineweight`.
    pub(crate) line_width: LineWidth,
    /// The boxes are drawn over the page; kept while the window lives, never stored.
    pub(crate) boxes_shown: bool,
    /// The page's whole media box is wished in place of its crop box ([`crate::session`]'s `area`);
    /// kept while the window lives, never stored.
    pub(crate) whole_media: bool,
    /// The profile an extension gave for the document, and the digest its page is drawn under, none
    /// while the file's own profile is in force: both set by [`crate::session`]'s `simulation` alone.
    pub(crate) given: Option<Gift>,
    /// The person closed the strip that tells of that profile: until another is in force, or a file is
    /// opened. It goes wherever `given` goes.
    pub(crate) strip_closed: bool,
    pub(crate) output: Option<[u8; 32]>,
    /// What extensions leave out of the pages: set by [`crate::session`]'s `paints_out` alone.
    pub(crate) paints_out: crate::session::paints_out::Sets,
    /// The page is drawn by its whole media box: the wish of [`View::whole_media`] where the document
    /// has a page that is cropped.
    pub(crate) media: bool,
    /// Preview or a mode of an extension's: Preview
    /// when the window opens; kept while the window lives, never stored.
    pub(crate) mode: Mode,
    /// The quality control tool that is on, none when a window
    /// opens; kept while the window lives, never stored.
    pub(crate) check: Option<&'static str>,
    /// Another document of its window is shown over it and it is not drawn
    /// ([`crate::Session::hidden`]).
    pub(crate) hidden: bool,
    /// Simulate Seamless Print is on; kept while the window
    /// lives, never stored. The frame in effect is the treatment's.
    pub(crate) repeat: bool,
    /// The place the window showed when the repeat went on, for when it goes off.
    pub(crate) before: Option<Spot>,
    /// What the meter held when the repeat went on, and what the repeat has made of it since: while
    /// the second is still held, the first comes back as the repeat goes off.
    pub(crate) marked: Option<[MeterMark; 2]>,
    /// What its tool makes of the composites, `None` as the file has them: set by
    /// `Session::sync_over` alone.
    pub(crate) treatment: Option<Arc<Treatment>>,
    /// `treatment` as the image shown came with it: none with no
    /// image, and once what is drawn changed under the image kept (`Session::restart_picture`).
    pub(crate) shown_treatment: Option<Arc<Treatment>>,
    /// The long lists shown whole, by [`InfoList`]: none when a window opens and when another
    /// document opens in it.
    pub(crate) whole: [bool; 4],
    /// The pointer's point over the shown page (`Session::pointer`), `None` off it.
    pub(crate) pointer: Option<PagePoint>,
    /// Where the pointer's last event was on the surface, and its modifiers ([`View::pointer_at`]).
    pub(crate) pointer_at: Option<([f64; 2], Mods)>,
    /// What the ink meter holds and carries, with its readings.
    pub(crate) meter: MeterState,
    /// Raised by every change that drops the held readings and by a stop; a meter job of an
    /// older one is dropped.
    pub(crate) meter_generation: u64,
    /// What the held readings depend on besides their places, when they were asked.
    pub(crate) meter_basis: MeterBasis,
    /// How many held points, always the first ones, had a reading under this mark, dropped since
    /// or not: those a stop leaves.
    pub(crate) meter_read: usize,
    /// Drawing was stopped or a reading failed: no held place is read until a `meter.point` or a
    /// raise of the generation.
    pub(crate) meter_halted: bool,
    /// The page's painted geometry for the gauge's catch, with its key.
    pub(crate) geometry: Geometry,
    /// The page's live text for the gauge's readout, with its key.
    pub(crate) letters: HeldLetters,
    /// After a Piece Size redraw, the keys of the tiles the
    /// window received under its current picture generation: its lookups take only these from
    /// memory and read nothing on disk. `None` again once the view is sharp or its pass fails.
    pub(crate) fresh: Option<HashSet<TileKey>>,
    /// The window's Piece Size redraws (the timing log's action kind `piece`).
    pub(crate) redraws: u64,
    /// The last poll's (page, ppi, layers, ceiling, visible region), and the instant of the
    /// last poll at which it changed: the view's last move.
    pub(crate) moved: Option<(MoveKey, std::time::Instant)>,
    /// The ring around the view.
    pub(crate) around: crate::around::AroundState,
    /// The level ahead and the window's wait for it.
    pub(crate) prepare: crate::prepare::PrepareState,
    /// The deeper zoom beside the pointer.
    pub(crate) deeper: crate::session::deeper::Deeper,
    /// The comments over the page.
    pub(crate) comment_layers: crate::session::comment_pass::CommentLayers,
    /// The map for the lens: the deeper zoom's pieces drawn ahead at rest.
    pub(crate) map: crate::map::MapState,
    /// The piece of a tool's search in flight.
    pub(crate) search: crate::session::search::SearchState,
    /// The row of the barcodes' list that is open, and how many rows show.
    /// The frame held in the hand of a tool, and its job.
    pub(crate) held_frame: crate::session::held_frame::FrameHeld,
    /// The other notes unfolded in Messages, and every row shown.
    pub(crate) omitted: crate::session::omitted::OmittedShown,
    /// The place an extension's command showed last: of this page and this tool.
    pub(crate) brought: Option<crate::session::places::Brought>,
    /// The way back from the zoom a list of places made.
    pub(crate) zoomed_in: Option<crate::session::places::ZoomedIn>,
    /// The own frame's sides in the hand, from a press to its release or Escape.
    ///
    pub(crate) sides: Option<crate::session::repeat::SideHold>,
    /// The die line being read for the window: its page and
    /// ink, and the generation of the job reading it.
    pub(crate) die: Option<(crate::session::repeat::DieKey, u64)>,
    /// The generation of the window's last die line job.
    pub(crate) die_generation: u64,
    /// The display the window is on, as the Window reports it;
    /// none while none is reported.
    pub(crate) display: Option<crate::display::Display>,
    /// Its logical pixels per inch in effect and their source: [`crate::display::ASSUMED`] and
    /// none with no display.
    pub(crate) display_ppi: f64,
    pub(crate) measure: Option<crate::display::Measure>,
}

/// What a move changes: page, ppi, way of drawing, smoothing
/// ceiling, visible region and the frame that is repeated.
pub(crate) type MoveKey = (usize, u32, Drawn, u8, Region, Option<Repeat>);

impl View {
    /// This view of a document just made anew from the file of `old` ([`crate::session`]'s
    /// `Session::remake`), with what the person set there, a line a field. Every other field is this
    /// view's own: no picture and no reading of the old document stays.
    pub(crate) fn made_anew(self, old: &View) -> View {
        View {
            page: old.page,
            zoom: old.zoom,
            fit_most: old.fit_most,
            beside: old.beside,
            scale: old.scale,
            loose: old.loose,
            orientation: old.orientation,
            tilt: old.tilt,
            origin: old.origin,
            kept: old.kept,
            history: old.history.clone(),
            zoomed_in: old.zoomed_in,
            layers: old.layers.clone(),
            profiles: old.profiles,
            inks: self.inks.set_as(&old.inks),
            substrate: old.substrate,
            whole: old.whole,
            before: old.before,
            marked: old.marked.clone(),
            // The frame the place stands in, until the session asks for the treatment anew.
            treatment: old.treatment.clone().filter(|of| of.repeat.is_some()),
            meter: MeterState {
                mark: old.meter.mark.clone(),
                ..self.meter
            },
            // A stop before the points are read again leaves those that had a reading.
            meter_read: old.meter_read,
            ..self
        }
    }
}

impl View {
    /// This view, made anew over a version that adds to the one before, with the layers and the ink
    /// shown alone by what that version lists.
    pub(crate) fn listing(self, crossing: Crossing) -> View {
        let mut inks = self.inks;
        if crossing.inks_shown {
            inks.show_all();
        }
        View {
            layers: crossing.layers,
            inks,
            ..self
        }
    }

    /// This view with the picture `old` shows, until its own first one is complete, is refused or is
    /// stopped ([`View::drop_picture_before`]): no empty page stands between them. For the same page;
    /// where a reader described it with another size, the picture stands by its anchor
    /// ([`View::shown_apart`]). It is no picture of this document's (`shown_key`), so all of its own is
    /// asked for.
    pub(crate) fn under_picture_of(self, old: &View) -> View {
        // One that was itself under the picture before it: the page is still that one's.
        let before = old.shown_of.filter(|_| old.shown_key.is_none());
        View {
            shown: old.shown.clone(),
            shown_of: before.or_else(|| old.upright.zip(old.anchor())),
            shown_quick: old.shown_quick,
            stands: false,
            shown_k: old.shown_k,
            shown_treatment: old.shown_treatment.clone(),
            ..self
        }
    }

    /// This view with the page in small as `old` has it, of the same size.
    pub(crate) fn with_overview_of(self, old: &View) -> View {
        View {
            overview: old.overview.clone(),
            ..self
        }
    }

    /// What stays at its place on the screen as the page shown gets another size, points from its top
    /// left corner before the tilt; none of a document no reader describes.
    pub(crate) fn anchor(&self) -> Option<[f64; 2]> {
        self.anchors.get(self.page.checked_sub(1)?).copied()
    }

    /// The point of the area (logical pixels) the anchor of the page shown stands at.
    pub(crate) fn anchor_place(&self) -> Option<[f64; 2]> {
        self.area_point(apply(self.tilt.affine(self.upright?), self.anchor()?))
    }

    /// The image shown, where it is of this page before a reader described it with another size or
    /// anchor, and how far it stands from where it would by this page: points of the page as turned.
    pub fn shown_apart(&self) -> Option<(&Arc<ViewImage>, [f64; 2])> {
        let image = self.shown.as_ref().filter(|_| self.shown_key.is_none())?;
        let (was, now) = self.shown_of.zip(self.upright.zip(self.anchor()))?;
        let at = |(sides, anchor)| {
            let leant = apply(self.tilt.affine(sides), anchor);
            apply(self.orientation.affine(self.tilt.size(sides)), leant)
        };
        let ([x, y], [left, top]) = (at(now), at(was));
        (was != now).then_some((image, [x - left, y - top]))
    }

    /// Takes the picture of [`View::under_picture_of`] away: none of this document's is to come.
    pub(crate) fn drop_picture_before(&mut self) {
        if self.shown.is_some() && self.shown_key.is_none() {
            self.shown = None;
            self.shown_treatment = None;
            self.shown_quick = false;
            self.overview = None;
        }
    }
}

impl View {
    /// This view, which holds no document yet, as a second one on what `of` shows: the same
    /// page and place and the same picture, which nothing has to draw again. What the person holds and
    /// has under way there stays there.
    pub(crate) fn twin(self, of: &View) -> View {
        let meter = self.meter.clone();
        View {
            document: of.document,
            name: of.name.clone(),
            pages: of.pages,
            size: of.size,
            upright: of.upright,
            tilted: of.tilted.clone(),
            unsmoothed: of.unsmoothed,
            shown: of.shown.clone(),
            shown_key: of.shown_key.clone(),
            shown_of: of.shown_of,
            anchors: Arc::clone(&of.anchors),
            shown_quick: of.shown_quick,
            shown_k: of.shown_k,
            shown_treatment: of.shown_treatment.clone(),
            treatment: of.treatment.clone(),
            overview: of.overview.clone(),
            ink_generation: of.ink_generation,
            composites: of.composites.clone(),
            inks: of.inks.clone(),
            swatches: of.swatches.clone(),
            shades: of.shades.clone(),
            message: of.message.clone(),
            state: match &of.state {
                DrawState::Drawing | DrawState::Stopped => DrawState::Idle,
                state => state.clone(),
            },
            boxes: of.boxes.clone(),
            means: of.means,
            lines: of.lines,
            given: of.given.clone(),
            strip_closed: of.strip_closed,
            output: of.output,
            media: of.media,
            mode: Mode::Preview,
            check: None,
            repeat: false,
            history: History::default(),
            before: None,
            marked: None,
            meter,
            meter_read: 0,
            ..self.made_anew(of)
        }
    }
}

/// The common region of files aligned by points, as it lies on the page of one of them.
///
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Beside {
    /// The page it lies on, and its sides: it holds on no other.
    pub page: usize,
    pub size: [f64; 2],
    /// Left, top, right and bottom, points from the page's top left.
    pub of: [f64; 4],
}

impl Beside {
    /// Whether the two are one but for the rounding of a stand read anew.
    pub(crate) fn is(&self, other: &Beside) -> bool {
        let mut sides = self.of.into_iter().zip(other.of);
        (self.page, self.size) == (other.page, other.size)
            && sides.all(|(one, other)| (one - other).abs() <= 1e-6)
    }
}

/// The place of a page that a reader describes ([`View::held`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct HeldAnchor {
    /// Where its anchor stands in the area, logical pixels.
    pub at: [f64; 2],
    pub size: [f64; 2],
    pub scale: f64,
}

/// What of a view holds in another version of its file ([`View::reloaded`]).
pub(crate) struct Crossing {
    /// The page shown: the old one, or the last where there are fewer.
    pub page: usize,
    /// The pages there are.
    pub pages: usize,
    /// The layers' state by the new file, its choice not made yet.
    pub layers: ViewLayers,
    /// The ink shown alone is gone: every ink is shown.
    pub inks_shown: bool,
}

impl View {
    /// This view of another version of the file of `old`, with what the person set there and holds
    /// here. The old view is taken apart with no `..`: a field added later is sorted by hand into
    /// what is kept and what goes with the old version.
    pub(crate) fn reloaded(self, old: &View, crossing: Crossing) -> View {
        let View {
            // Kept.
            zoom,
            fit_most,
            beside,
            scale,
            loose,
            orientation,
            tilt,
            origin,
            kept,
            history,
            zoomed_in,
            profiles,
            inks,
            substrate,
            whole,
            before,
            treatment,
            // The session's, by what holds in the new file.
            page: _,
            layers: _,
            // The window's own, not the document's: they are in this view already.
            area: _,
            free_top: _,
            picture_generation: _,
            opening_generation: _,
            composite_generation: _,
            ink_generation: _,
            trial_generation: _,
            units: _,
            smoothing: _,
            boxes_shown: _,
            whole_media: _,
            // Laid on the new version before it came into the window.
            given: _,
            strip_closed: _,
            output: _,
            media: _,
            mode: _,
            check: _,
            hidden: _,
            repeat: _,
            display: _,
            display_ppi: _,
            measure: _,
            ground: _,
            meter_generation: _,
            around: _,
            prepare: _,
            search: _,
            meter: _,
            // They speak of the old version: its pictures, readings, measurements, searches.
            document: _,
            name: _,
            pages: _,
            size: _,
            upright: _,
            tilted: _,
            unsmoothed: _,
            shown: _,
            shown_key: _,
            shown_of: _,
            anchors: _,
            shown_quick: _,
            stopped_short: _,
            stands: _,
            shown_k: _,
            in_flight: _,
            flight_call: _,
            held: _,
            partial: _,
            overview: _,
            composites: _,
            composites_kept: _,
            composing: _,
            standing: _,
            swatches: _,
            shades: _,
            trial: _,
            plates_time: _,
            composite_time: _,
            composed_time: _,
            coming: _,
            state: _,
            held_back: _,
            message: _,
            unopened: _,
            boxes: _,
            means: _,
            lines: _,
            line_width: _,
            marked: _,
            shown_treatment: _,
            pointer: _,
            pointer_at: _,
            meter_basis: _,
            meter_read: _,
            meter_halted: _,
            geometry: _,
            letters: _,
            fresh: _,
            redraws: _,
            moved: _,
            deeper: _,
            comment_layers: _,
            map: _,
            held_frame: _,
            omitted: _,
            brought: _,
            sides: _,
            die: _,
            die_generation: _,
            // The names are of the old version's operators.
            paints_out: _,
        } = old;
        let mut inks = self.inks.set_as(inks);
        if crossing.inks_shown {
            inks.show_all();
        }
        // The frame the place stands in, until the session asks for the treatment anew.
        let frame = |of: &Arc<Treatment>| of.repeat.is_some() && crossing.page == old.page;
        View {
            page: crossing.page,
            zoom: *zoom,
            fit_most: *fit_most,
            beside: *beside,
            scale: *scale,
            loose: *loose,
            orientation: *orientation,
            tilt: *tilt,
            origin: *origin,
            kept: *kept,
            history: history.within(crossing.pages),
            zoomed_in: *zoomed_in,
            layers: crossing.layers,
            profiles: *profiles,
            inks,
            substrate: *substrate,
            whole: *whole,
            before: *before,
            treatment: treatment.clone().filter(frame),
            ..self
        }
    }
}

impl Default for View {
    fn default() -> View {
        View {
            document: None,
            name: None,
            pages: 0,
            page: 1,
            size: None,
            upright: None,
            tilt: Tilt::NONE,
            tilted: None,
            unsmoothed: false,
            zoom: Zoom::Fit,
            fit_most: None,
            beside: None,
            scale: 1.0,
            loose: None,
            orientation: Orientation::default(),
            origin: [0.0, 0.0],
            kept: Kept::default(),
            history: History::default(),
            area: Area::default(),
            free_top: 0.0,
            picture_generation: 0,
            opening_generation: 0,
            shown: None,
            shown_key: None,
            shown_of: None,
            anchors: Arc::default(),
            shown_quick: false,
            stopped_short: false,
            stands: false,
            shown_k: 0,
            in_flight: None,
            flight_call: FlightCall::default(),
            held: None,
            partial: None,
            ground: Ground::default(),
            overview: None,
            composite_generation: 0,
            ink_generation: 0,
            composites: HashMap::new(),
            composites_kept: KeptComposites::default(),
            composing: None,
            standing: None,
            inks: Inks::default(),
            layers: ViewLayers::default(),
            profiles: ObjectProfiles::default(),
            swatches: HashMap::new(),
            shades: HashMap::new(),
            substrate: ViewSubstrate::default(),
            trial: None,
            trial_generation: 0,
            plates_time: None,
            composite_time: None,
            composed_time: std::time::Duration::ZERO,
            coming: Coming::Nothing,
            state: DrawState::Idle,
            held_back: false,
            message: None,
            unopened: false,
            boxes: None,
            units: Units::Millimeters,
            smoothing: Smoothing::default(),
            means: false,
            lines: false,
            line_width: LineWidth::default(),
            boxes_shown: false,
            whole_media: false,
            given: None,
            strip_closed: false,
            output: None,
            paints_out: Default::default(),
            media: false,
            mode: Mode::Preview,
            check: None,
            hidden: false,
            repeat: false,
            before: None,
            marked: None,
            treatment: None,
            shown_treatment: None,
            whole: [false; 4],
            pointer: None,
            pointer_at: None,
            meter: MeterState::default(),
            meter_generation: 0,
            meter_basis: MeterBasis::default(),
            meter_read: 0,
            meter_halted: false,
            geometry: Geometry::default(),
            letters: HeldLetters::default(),
            fresh: None,
            redraws: 0,
            moved: None,
            around: crate::around::AroundState::default(),
            prepare: crate::prepare::PrepareState::default(),
            deeper: crate::session::deeper::Deeper::default(),
            comment_layers: crate::session::comment_pass::CommentLayers::default(),
            map: crate::map::MapState::default(),
            search: crate::session::search::SearchState::default(),
            held_frame: crate::session::held_frame::FrameHeld::default(),
            omitted: crate::session::omitted::OmittedShown::default(),
            brought: None,
            zoomed_in: None,
            sides: None,
            die: None,
            die_generation: 0,
            display: None,
            display_ppi: crate::display::ASSUMED,
            measure: None,
        }
    }
}

impl View {
    /// The document shown.
    pub fn document(&self) -> Option<DocumentId> {
        self.document
    }

    /// The name of the document shown, as its host gives it.
    pub fn document_name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// The page shown, from 1.
    pub fn page(&self) -> usize {
        self.page
    }

    /// The pages of the document shown; 0 with none.
    pub fn pages(&self) -> usize {
        self.pages
    }

    /// The sides of the page as it is shown, in points, when known: of a page shown at an angle those
    /// of the box about it.
    pub fn page_size(&self) -> Option<[f64; 2]> {
        self.size
    }

    pub fn zoom(&self) -> Zoom {
        self.zoom
    }

    /// Logical pixels per point.
    pub fn scale(&self) -> f64 {
        self.scale
    }

    /// The logical pixels per inch of the window's display in effect: 72 with none or of unknown
    /// size.
    pub fn display_ppi(&self) -> f64 {
        self.display_ppi
    }

    /// How the display's size is known; none while no display is reported.
    pub fn measure(&self) -> Option<crate::display::Measure> {
        self.measure
    }

    /// The display the window is on, as the Window reported it last.
    pub fn display(&self) -> Option<&crate::display::Display> {
        self.display.as_ref()
    }

    /// The zoom as a percent of the real size: scale × 72 / `display_ppi` × 100.
    pub fn percent(&self) -> f64 {
        self.scale * crate::display::ASSUMED / self.display_ppi * 100.0
    }

    /// The scale of `percent` of the real size.
    pub fn scale_at(&self, percent: f64) -> f64 {
        percent / 100.0 * self.display_ppi / crate::display::ASSUMED
    }

    /// Device pixels per point: the scale times the display's scale.
    pub fn level(&self) -> f64 {
        self.scale * self.area.scale
    }

    /// The most pieces of the window's surface a picture finer than the window's pixels comes to
    /// ([`View::finer_ppi`]): the renderer has 961 places for all windows and keeps one for three
    /// frames, each of which can bring a wholly new picture, and the ground and the drawer Pages stand
    /// beside them.
    pub const FINER_PIECES: u32 = 280;

    /// The ppi a picture of the view is drawn at: [`View::finer_ppi`] where there is one, else
    /// that of the window's pixels.
    pub fn ppi(&self) -> u32 {
        (self.finer_ppi()).unwrap_or_else(|| ppi_of(self.level(), self.lines))
    }

    /// The ppi of a picture finer than the window's pixels, which the window shrinks smoothly:
    /// of a page of lines alone under
    /// [`LEAST_WHOLE`], where the view's ppi is not whole and a picture of a whole one would be
    /// stretched, some of its columns doubled. It is the greatest whole ppi up to twice the view's
    /// whose picture has at most [`View::FINER_PIECES`] pieces; `None` where even the least has more, and
    /// everywhere else. The pieces are those of all a picture is asked for ([`asked`]) at the worst
    /// place on the page, so that a pan never changes the ppi.
    fn finer_ppi(&self) -> Option<u32> {
        let ppi = 72.0 * self.level();
        if !self.lines || ppi >= LEAST_WHOLE || (ppi - ppi.round()).abs() <= GRAIN {
            return None;
        }
        let [left, top, right, bottom] = self.shown_stage()?;
        let (area, piece) = (self.area, f64::from(TILE_SIDE));
        let sides = [(right - left, area.width), (bottom - top, area.height)];
        let pieces = |finer: u32| -> f64 {
            let finer = f64::from(finer);
            let along = |(side, room): (f64, f64)| {
                let whole = (side * finer / 72.0).ceil() / piece;
                let asked = room * area.scale * finer / ppi / piece;
                whole.ceil().min(asked.ceil() + 3.0)
            };
            sides.into_iter().map(along).product()
        };
        let least = (ppi - GRAIN).ceil().max(1.0) as u32;
        // Under half a ppi the range would be empty, and a whole ppi is the least there is.
        let most = (2.0 * ppi + GRAIN).floor().max(1.0) as u32;
        (least..=most)
            .rev()
            .find(|finer| pieces(*finer) <= f64::from(View::FINER_PIECES))
    }

    /// The ppi of the window's own pixels: what a distance on the screen goes by, a click's reach among
    /// them. That of the picture ([`View::ppi`]) wherever this one is not finer.
    pub(crate) fn window_ppi(&self) -> u32 {
        ppi_of(self.level(), self.lines)
    }

    /// Whether the view's picture is finer than the window's pixels, to be shrunk smoothly.
    pub fn finer(&self) -> bool {
        self.finer_ppi().is_some()
    }

    /// Every page of the document is of lines alone, thin on the pixels of the display: its picture is
    /// to be shown pixel for pixel, but where it is of more pixels than the window shows it on
    /// ([`View::finer`]).
    pub fn lines(&self) -> bool {
        self.lines
    }

    /// The top left corner of the box the page shows as, in the area, logical pixels.
    pub fn origin(&self) -> [f64; 2] {
        self.origin
    }

    /// How the page is shown.
    pub fn orientation(&self) -> Orientation {
        self.orientation
    }

    /// The inks the composite shows now: the inks' `shown`, the side and the
    /// substrate.
    pub fn shown_inks(&self) -> ShownInks {
        self.shown_inks_in(self.inks.overlay)
    }

    /// The page's color before a picture comes: the substrate's; white for one ink
    /// alone in black, a film with no substrate.
    pub fn paper(&self) -> [u8; 3] {
        let shown = self.shown_inks();
        if shown.black {
            ifpdf_view_drawing::SUBSTRATE_WHITE
        } else {
            shown.substrate.paper()
        }
    }

    /// [`View::shown_inks`] read in `overlay`.
    pub(crate) fn shown_inks_in(&self, overlay: Overlay) -> ShownInks {
        self.shown_of(&self.inks, overlay)
    }

    /// The list of a composite that shows `inks` in this view.
    fn shown_of(&self, inks: &crate::inks::Inks, overlay: Overlay) -> ShownInks {
        let mut shown = inks.shown_in(overlay);
        shown.back = self.orientation.back();
        shown.substrate = self.substrate.drawn();
        shown
    }

    /// What the page would show after OK of the trial in the open picker,
    /// and whether the ink tried has a shade then: a copy of the window's inks
    /// with the kind and percent tried set as the user's own, then the color as its command does. None
    /// without a trial.
    pub(crate) fn tried_inks(&self) -> Option<(ShownInks, bool)> {
        let trial = self.trial.as_ref()?;
        let mut inks = std::borrow::Cow::Borrowed(&self.inks);
        if let Some(value) = trial.value {
            inks.to_mut().try_value(&trial.ink, value);
        }
        if let Some(color) = trial.color {
            crate::inks::set_color(inks.to_mut(), trial.ink.clone(), color);
        }
        let shaded = inks.shade_shown(&trial.ink, inks.overlay).is_some();
        Some((self.shown_of(&inks, inks.overlay), shaded))
    }

    /// Whether the page may show `ink` with the kind `kind` before OK: a
    /// treatment and [`View::printing`] are made of the inks in force and leave the Technical ones
    /// out, so there a pick that makes the ink Technical, or takes that from it, waits.
    pub(crate) fn may_try(&self, ink: &str, kind: InkKind) -> bool {
        let technical = |kind| kind == InkKind::Technical;
        self.treatment.is_none() || technical(kind) == technical(self.inks.kind(ink))
    }

    /// The inks that judge a place empty under Overhang: the
    /// page's inks but the technical kinds, shown or hidden, for the print has them all.
    pub(crate) fn printing(&self) -> Vec<String> {
        let every = self.inks.every().iter();
        let printing = every.filter(|ink| self.inks.kind(&ink.name) != InkKind::Technical);
        printing.map(|ink| ink.name.clone()).collect()
    }

    /// What the inks are printed on.
    pub fn substrate(&self) -> ViewSubstrate {
        self.substrate
    }

    /// The status line's inks part, with the substrate's.
    pub fn inks_status(&self) -> Vec<(&'static str, Vec<(&'static str, String)>)> {
        self.inks.status(self.substrate.changed())
    }

    /// The page point (points, y down from the page's top left) under a point of the area
    /// (logical pixels); `None` with no page. Tools map the pointer by it.
    pub fn page_point(&self, at: [f64; 2]) -> Option<[f64; 2]> {
        let (_, back, scale, origin) = self.turned()?;
        Some(ifpdf_view_extension::shown_at(back, scale, origin, at))
    }

    /// The view's turn and mirror of the page and their inverse, its scale and origin: the maps of
    /// [`View::page_point`] and [`View::area_point`], which an extension's tool maps by, as
    /// View does; `None` with no page.
    pub(crate) fn turned(&self) -> Option<Turned> {
        let turn = self.orientation.affine(self.size?);
        Some((turn, inverse(turn), self.scale, self.origin))
    }

    /// The point of the area (logical pixels) a page point shows at; `None` with no page.
    pub fn area_point(&self, page: [f64; 2]) -> Option<[f64; 2]> {
        let (turn, _, scale, origin) = self.turned()?;
        Some(ifpdf_view_extension::surface_at(turn, scale, origin, page))
    }

    /// Where the anchor of the page shown stands, for the page in its place to put its own there.
    pub(crate) fn held(&self) -> Option<HeldAnchor> {
        Some(HeldAnchor {
            at: self.anchor_place()?,
            size: self.size?,
            scale: self.scale,
        })
    }

    /// The place shown now, as the history keeps it: by the page point at the area's center.
    /// `None` without a document.
    pub(crate) fn spot(&self) -> Option<Spot> {
        self.document?;
        Some(Spot {
            page: self.page,
            zoom: self.zoom,
            scale: self.scale,
            orientation: self.orientation,
            tilt: self.tilt,
            center: self.page_point(self.center()).map(|at| self.told(at)),
        })
    }

    /// The point of the page's default user space under a point of the area: the
    /// page point s of [`View::page_point`], `None` off the page's own stage
    /// ([`View::upright_stage`]), through the inverse of the page's device matrix
    /// (`PageBoxes::device`); `None` while the boxes are not read or refused.
    pub fn user_point(&self, at: [f64; 2]) -> Option<PagePoint> {
        let [left, top, right, bottom] = self.upright_stage()?;
        let [x, y] = self.upright_point(self.page_point(at)?)?;
        if !(left..=right).contains(&x) || !(top..=bottom).contains(&y) {
            return None;
        }
        let [ux, uy] = apply(invert(self.page_device()?)?, [x, y]);
        Some(PagePoint {
            page: self.page,
            x: ux,
            y: uy,
        })
    }

    /// A point of the page's default user space as shown: points from the top left of the shown box,
    /// or of the box about the turned page, y down ([`View::device`]); `None` while the boxes are not
    /// read or refused.
    pub fn shown_point(&self, x: f64, y: f64) -> Option<[f64; 2]> {
        Some(apply(self.device()?, [x, y]))
    }

    /// The areas of the window's check that can be laid over its page, and the page's boxes: the
    /// shapes are of this page, and its boxes are read.
    pub(crate) fn laid_areas(&self) -> Option<(&Areas, &PageBoxes)> {
        let areas = self.treatment.as_deref()?.areas.as_ref()?;
        let boxes = self.boxes.as_ref()?.as_ref().ok()?;
        (areas.page == self.page).then_some((areas, boxes))
    }

    /// The map from the page's default user space into the page as it is shown, turned by its angle;
    /// when its boxes are read.
    pub fn device(&self) -> Option<[f64; 6]> {
        let device = self.page_device()?;
        match self.tilt == Tilt::NONE {
            true => Some(device),
            false => Some(self.tilt.after(device, self.upright?)),
        }
    }

    /// The angle the page is shown turned by, before the side, the mirror and the quarter turns.
    pub fn tilt(&self) -> Tilt {
        self.tilt
    }

    /// The page's own sides in points and the angle it is shown at; `None` of an upright page, and
    /// before its size is read.
    pub fn askew(&self) -> Option<Askew> {
        let (tilt, sides) = (self.tilt, self.upright?);
        (tilt != Tilt::NONE).then_some(Askew { tilt, sides })
    }

    /// The page's own device matrix, upright whatever the angle, when its boxes are read.
    pub(crate) fn page_device(&self) -> Option<[f64; 6]> {
        match self.boxes.as_ref()? {
            Ok(boxes) => Some(boxes.device),
            Err(_) => None,
        }
    }

    /// The ink meter's state.
    pub fn meter(&self) -> &MeterState {
        &self.meter
    }

    /// The page point (default user space) of a shown point `s`, clamped to the page's own stage
    /// (`tape::end_point`); `None` while the boxes are not read.
    pub fn from_shown(&self, s: [f64; 2]) -> Option<PagePoint> {
        let (device, stage) = (self.page_device()?, self.upright_stage()?);
        let [x, y] = crate::tape::end_point(device, stage, self.upright_point(s)?)?;
        Some(PagePoint {
            page: self.page,
            x,
            y,
        })
    }

    /// The pointer's point over the shown page, as the shell last gave it.
    pub fn pointer(&self) -> Option<PagePoint> {
        self.pointer
    }

    /// Where the pointer's last event was on the surface, off the page too, and its modifiers,
    /// whatever tool took it; none after a `Leave`.
    pub fn pointer_at(&self) -> Option<([f64; 2], Mods)> {
        self.pointer_at
    }

    pub fn area(&self) -> Area {
        self.area
    }

    /// Where the area's part with nothing laid over it begins, from its top, logical pixels.
    pub fn free_top(&self) -> f64 {
        self.free_top
    }

    /// The image shown, if any; it stands scaled by the view's level over its own (`ppi / 72`)
    /// until the next one is complete.
    pub fn shown(&self) -> Option<&Arc<ViewImage>> {
        self.shown.as_ref()
    }

    /// The page as the navigator draws it: its last whole
    /// picture, made small.
    pub fn overview(&self) -> Option<&Arc<ViewImage>> {
        self.overview.as_ref().map(|overview| &overview.image)
    }

    /// The sides of the shown image's page raster at its ppi: the box the image is turned and
    /// flipped in.
    pub fn shown_raster(&self) -> Option<(u32, u32)> {
        self.shown.as_ref().map(|image| image.raster)
    }

    /// The k of the shown image's tiles.
    pub fn shown_k(&self) -> u8 {
        self.shown_k
    }

    /// The time the shown image took: its tiles' plates job and its composites' job, for the
    /// Window's log line.
    pub fn picture_time(&self) -> Option<std::time::Duration> {
        match (self.plates_time, self.composite_time) {
            (None, None) => None,
            (plates, composite) => Some(plates.unwrap_or_default() + composite.unwrap_or_default()),
        }
    }

    /// The time the shown image's tiles took in their plates job and its composites in theirs
    /// (`tile_time`).
    pub fn job_times(&self) -> (Option<std::time::Duration>, Option<std::time::Duration>) {
        (self.plates_time, self.composite_time)
    }

    /// The run times of every composite job applied to this view, summed.
    ///
    pub fn composed_time(&self) -> std::time::Duration {
        self.composed_time
    }

    /// The bytes of the composites kept across needs.
    pub fn composites_kept(&self) -> usize {
        self.composites_kept.bytes()
    }

    /// The tiles held for the current need.
    pub fn held_tiles(&self) -> &[Arc<Tile>] {
        self.held.as_ref().map_or(&[], |held| held.tiles.as_slice())
    }

    /// The view's inks.
    pub fn inks(&self) -> &Inks {
        &self.inks
    }

    /// The view's layers.
    pub fn layers(&self) -> &ViewLayers {
        &self.layers
    }

    /// The filter of images the window draws with: its treatment's, else the file's.
    ///
    pub(crate) fn images(&self) -> ImageFilter {
        (self.treatment.as_deref()).map_or(ImageFilter::Document, |treatment| treatment.images)
    }

    /// How the window draws its page, its look: the view's layers, what an extension leaves out of the
    /// page shown, [`View::images`] or none in a link with a file at an angle, the angle and, on a page
    /// of lines alone, their weight on the display the window stands on now. Its document is
    /// [`View::picture_document`]. A picture is asked by [`View::drawn_at`].
    pub fn drawn(&self) -> Drawn {
        let lines = self.lines.then(|| self.line_width.weight(self.area.scale));
        Drawn {
            images: if self.unsmoothed {
                ImageFilter::Off
            } else {
                self.images()
            },
            lines: lines.unwrap_or_default(),
            tilt: self.tilt,
            ..self.measured_as()
        }
    }

    /// The look for a picture of `ppi` the window shows at the present zoom: where the view's own is
    /// finer than the window's pixels, the lines of one that is shrunk are as much thicker; those of
    /// one that is stretched stay ([`LineWeight::finer`]).
    pub(crate) fn drawn_at(&self, ppi: u32) -> Drawn {
        let mut drawn = self.drawn();
        if self.finer() {
            let ratio = f64::from(ppi) / (72.0 * self.level());
            drawn.lines = drawn.lines.finer(ratio);
        }
        drawn
    }

    /// The look of the view's own picture: [`View::drawn_at`] its ppi.
    pub(crate) fn picture_drawn(&self) -> Drawn {
        self.drawn_at(self.ppi())
    }

    /// The page, the ppi, the weight of lines and the angle of the view's own picture.
    pub(crate) fn picture_of(&self) -> PictureOf {
        (self.page, self.ppi(), self.picture_drawn().lines, self.tilt)
    }

    /// How a page is drawn for what reads the file by its plates, whatever the window's tool: the
    /// view's layers and profiles, the file's filter of images and the thinnest lines, and nothing left
    /// out. What is measured on the picture goes by [`View::measured_as`].
    pub(crate) fn read_as(&self) -> Drawn {
        Drawn {
            layers: self.layers.choice.clone(),
            profiles: self.profiles,
            output: self.output,
            media: self.media,
            ..Drawn::default()
        }
    }

    /// How the window takes the embedded profiles of CMYK objects.
    pub fn profiles(&self) -> ObjectProfiles {
        self.profiles
    }

    /// Whether an opening of the window is in flight, or the window waits for its level ahead:
    /// it reads as not yet open. The
    /// document it still shows is drawn, read and searched but for the first 100 ms of the other's
    /// reading: what only needs that document asks [`View::stands_still`]; that another file is on
    /// its way tells [`View::being_opened`].
    pub fn opening(&self) -> bool {
        self.comes() || self.prepare.waits.is_some()
    }

    /// Whether another file is on its way into the window: its reading or the making of its PDF.
    pub(crate) fn comes(&self) -> bool {
        self.coming != Coming::Nothing
    }

    /// Whether the document shown asks for nothing: a file has been read in its place for less than
    /// 100 ms, and an ordinary one comes before a picture would. `being_opened() && !stands_still()`:
    /// the other file takes longer, seconds for its reading or up to a minute for the making of its
    /// PDF, and the document shown is worked with.
    pub fn stands_still(&self) -> bool {
        self.coming == Coming::Reads
    }

    /// Whether the document asks for nothing to be drawn, read or searched: it stands still or is
    /// hidden behind another tab. A place led by a link and an area wished go on in a hidden one, and
    /// ask [`View::stands_still`] alone.
    pub(crate) fn asks_nothing(&self) -> bool {
        self.hidden || self.stands_still()
    }

    /// Whether an opening of the window is in flight, the wait for the level ahead left out: the
    /// document is there from its end on, whatever [`View::opening`] says.
    pub fn being_opened(&self) -> bool {
        self.comes()
    }

    pub fn state(&self) -> &DrawState {
        &self.state
    }

    /// The current page's boxes as shown, or why they could not be read; `None` with no page.
    pub fn page_boxes(&self) -> Option<&Result<PageBoxes, Error>> {
        self.boxes.as_ref()
    }

    /// The unit of lengths, the same in every window.
    pub fn units(&self) -> Units {
        self.units
    }

    /// The window's edge smoothing.
    pub fn smoothing(&self) -> Smoothing {
        self.smoothing
    }

    /// The page's boxes are drawn over it.
    pub fn boxes_shown(&self) -> bool {
        self.boxes_shown
    }

    /// How the window shows its page: Preview or a mode of an extension's.
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The `max_k` of the window's full pass: 1 while
    /// the tool reads samples ([`Treatment::reads_samples`]), whose samples a smoothed edge does
    /// not hold,
    /// the document is not a PDF, or its pages are of lines
    /// alone, else the smoothing setting's. Every draw asks this one; the menu and the toolbar show
    /// the setting.
    pub(crate) fn ceiling(&self) -> u8 {
        if self.means || self.lines || self.samples() {
            1
        } else {
            self.smoothing.ceiling()
        }
    }

    /// Whether the window's picture is made of exact tiles alone ([`Treatment::exact_only`]).
    pub(crate) fn exact_only(&self) -> bool {
        (self.treatment.as_deref()).is_some_and(Treatment::exact_only)
    }

    /// The quick pass under `held` ([`Held::under`]) whose tiles are shown where `held` has none
    /// yet: a rough one not while the window's tool goes by exact tiles alone.
    pub(crate) fn under<'a>(&self, held: &'a Held) -> Option<&'a Held> {
        let under = held.under.as_deref().filter(|_| !held.complete())?;
        (!(self.exact_only() && under.rough())).then_some(under)
    }

    /// Whether a rough picture is on the window: its image, or its cells' pictures.
    fn rough_shown(&self) -> bool {
        let held = self.held.as_ref();
        let under = held.and_then(|held| self.under(held));
        (self.shown.is_some() && self.shown_k == ROUGH_K)
            || held.is_some_and(Held::rough)
            || under.is_some_and(Held::rough)
    }

    /// The status line's word on the drawing, a text id: that it goes on while the window is owed
    /// a part of what it shows ([`View::drawing`]); once it stopped or was refused over a rough
    /// picture, that the picture is not finished. A stop over a finished one stopped no drawing and
    /// says nothing.
    pub fn draw_status(&self) -> Option<&'static str> {
        match self.state {
            DrawState::Drawing => self.drawing().then_some("status-drawing"),
            DrawState::Stopped | DrawState::Refused(_) if self.rough_shown() => {
                Some("status-unfinished")
            }
            DrawState::Stopped => self.stopped_short.then_some("status-stopped"),
            _ => None,
        }
    }

    /// Whether the window holds a rough tile, has a rough pass in flight or holds one with cells
    /// left to ask, as Stop Drawing and a refusal leave it.
    pub(crate) fn rough_pass(&self) -> bool {
        let held = |held: &Held| held.rough() || (held.need.rough && !held.remaining.is_empty());
        self.held.as_ref().is_some_and(held)
            || self.in_flight.as_ref().is_some_and(|need| need.rough)
    }

    /// Whether what the window's tool makes goes by samples, not by their means
    /// ([`Treatment::reads_samples`]).
    pub(crate) fn samples(&self) -> bool {
        (self.treatment.as_deref()).is_some_and(Treatment::reads_samples)
    }

    /// How far the window's shift can read from a pixel's own place at `ppi`, pixels: from the
    /// distance alone, never from the ways, so that Shift Again and an ink hidden or shown ask for
    /// no tile.
    fn reach(&self, ppi: u32) -> u32 {
        let shift = (self.treatment.as_deref()).and_then(|treatment| treatment.shift.as_ref());
        shift.map_or(0, |shift| shift.apart.reach(ppi))
    }

    /// The frame the window repeats, points from the page's top left.
    pub(crate) fn frame(&self) -> Option<[f64; 4]> {
        Some(self.repetition()?.frame)
    }

    /// What the window repeats: the frame, the step and the axes in effect.
    pub(crate) fn repetition(&self) -> Option<Repeat> {
        self.treatment.as_deref()?.repeat.clone()
    }

    /// Which axes repeat, columns first, where the window repeats its page.
    pub fn repeat_axes(&self) -> Option<[bool; 2]> {
        Some(self.repetition()?.repeats)
    }

    /// The raster the window's pictures stand on at `ppi`, where the page's has the sides `sheet`.
    ///
    pub(crate) fn field(&self, sheet: (u32, u32), ppi: u32) -> Field {
        let repeat = self.repetition().zip(self.size);
        let field = repeat.and_then(|(repeat, page)| Field::repeat(sheet, page, &repeat, ppi));
        field.unwrap_or_else(|| Field::page(sheet))
    }

    /// Whether the image shown is of the present page, angle and stage: while a new frame's pictures come
    /// the former ones stand in their places, but none of them is the whole of what is shown now.
    pub(crate) fn of_stage(&self) -> bool {
        self.shown_key.as_ref().is_some_and(|key| {
            (key.page, key.tilt) == (self.page, self.tilt)
                && self.field(key.field.sheet, key.ppi) == key.field
        })
    }

    /// Whether the sharp picture kept while the tab was hidden is still of what the window shows:
    /// its page, ppi, weight of lines and angle on `field`, all of `visible` in it.
    pub(crate) fn kept_stands(&self, field: &Field, visible: Region) -> bool {
        self.stands
            && self.shown_key.as_ref().is_some_and(|key| {
                key.is_of(self.picture_of()) && key.field == *field && contains(key.region, visible)
            })
    }

    /// How far past the field's own edge the window reads at `ppi`: its shift's reach, for the
    /// repeat goes on there; a sheet ends at its edge.
    pub(crate) fn past(&self, field: &Field, ppi: u32) -> u32 {
        if field.repeats() { self.reach(ppi) } else { 0 }
    }

    /// What the window shows, left, top, right and bottom in points from the page's top left: the
    /// page, or the frame and a step past each edge along an axis that repeats and the frame across
    /// one that does not ([`Repeat::stage`]).
    pub fn stage(&self) -> Option<[f64; 4]> {
        let [width, height] = self.size?;
        let Some(repeat) = self.repetition() else {
            return Some([0.0, 0.0, width, height]);
        };
        Some(repeat.stage())
    }

    /// The stage on the page before its angle, points from the page's own top left: what of the page
    /// there is to point at. A page shown at an angle repeats nothing,
    /// so its stage is the page.
    pub(crate) fn upright_stage(&self) -> Option<[f64; 4]> {
        if self.tilt == Tilt::NONE {
            return self.stage();
        }
        let [width, height] = self.upright?;
        Some([0.0, 0.0, width, height])
    }

    /// The point of the page before its angle under one of the page as it is shown.
    pub(crate) fn upright_point(&self, at: [f64; 2]) -> Option<[f64; 2]> {
        if self.tilt == Tilt::NONE {
            return Some(at);
        }
        Some(apply(invert(self.tilt.affine(self.upright?))?, at))
    }

    /// The document the view's pictures are drawn from: `open`, the one it shows, or that one with its
    /// pages turned by the view's angle.
    pub(crate) fn picture_document<'a>(&'a self, open: &'a Document) -> &'a Document {
        self.tilted.as_ref().unwrap_or(open)
    }

    /// The page shown is of `document` and has the sides `size`.
    pub(crate) fn take_page(&mut self, document: &Document, size: [f64; 2]) {
        self.upright = Some(size);
        self.lean(document, self.tilt);
    }

    /// The pages of `document`, the one shown, stand at the angle `tilt`; upright where its reader
    /// draws them so alone ([`Document::turns`]).
    pub(crate) fn lean(&mut self, document: &Document, tilt: Tilt) {
        let tilt = if document.turns() { tilt } else { Tilt::NONE };
        self.tilt = tilt;
        self.tilted = (tilt != Tilt::NONE).then(|| document.tilted(tilt));
        self.size = self.upright.map(|size| tilt.size(size));
    }

    /// [`View::lean`] of a page shown: none of its pictures at the angle before is a source of the new
    /// ones.
    pub(crate) fn lean_anew(&mut self, document: &Document, tilt: Tilt) {
        self.lean(document, tilt);
        self.overview = None;
        self.ground.cap = None;
        self.around.rested = None;
        self.comment_layers.turn();
    }

    /// How a comparison reads the page: [`View::read_as`], as it is shown, at its angle and with no
    /// smoothing of images where one of the files is at an angle.
    pub(crate) fn compared_as(&self) -> Drawn {
        Drawn {
            images: if self.unsmoothed {
                ImageFilter::Off
            } else {
                ImageFilter::Document
            },
            tilt: self.tilt,
            ..self.read_as()
        }
    }

    /// The stage as the window shows the page, turned and mirrored with it, points from the shown
    /// page's top left.
    pub(crate) fn shown_stage(&self) -> Option<[f64; 4]> {
        let size = self.size?;
        Some(turned(self.orientation.affine(size), self.stage()?))
    }

    /// What the window fits, centers and holds by the pan limits, as [`View::stage`]: of a file aligned
    /// with others by points the region common to them, else the stage. Everything drawn and told goes
    /// by the stage: a view shows its own page alone.
    pub(crate) fn bounds(&self) -> Option<[f64; 4]> {
        let stage = self.stage()?;
        let beside = self.beside.filter(|beside| {
            (beside.page, Some(beside.size)) == (self.page, self.size)
                && self.repetition().is_none()
        });
        Some(beside.map_or(stage, |beside| beside.of))
    }

    /// The bounds as the window shows the page ([`View::shown_stage`]).
    fn shown_bounds(&self) -> Option<[f64; 4]> {
        let size = self.size?;
        Some(turned(self.orientation.affine(size), self.bounds()?))
    }

    /// The region of the field the window's visible region reads: itself, with a shift
    /// widened by [`View::reach`] on each side, cut to the raster. What is asked goes by it; what
    /// is shown, by [`View::visible`].
    pub(crate) fn reads(&self, field: &Field, ppi: u32) -> Option<Region> {
        Some(self.read_by(self.visible(field, ppi)?, field, ppi))
    }

    /// What a region shown reads: itself widened by [`View::reach`], cut to the raster.
    pub(crate) fn read_by(&self, visible: Region, field: &Field, ppi: u32) -> Region {
        let raster = field.raster;
        let reach = self.reach(ppi);
        let side = |start: u32, length: u32, size: u32| {
            let from = start.saturating_sub(reach);
            let to = start.saturating_add(length).saturating_add(reach).min(size);
            (from, to.saturating_sub(from))
        };
        let (x, width) = side(visible.x, visible.width, raster.0);
        let (y, height) = side(visible.y, visible.height, raster.1);
        Region {
            x,
            y,
            width,
            height,
        }
    }

    /// The region a picture can be made of from the tiles of `region`: `region` less
    /// [`View::reach`] on each side but the field's own: a sheet ends there, and past a repeat's
    /// the need reads on ([`View::past`]). Every place that compares a picture's
    /// region with a need's or a pass's compares this one.
    pub(crate) fn pictured(&self, region: Region, field: &Field, ppi: u32) -> Region {
        let raster = field.raster;
        let reach = self.reach(ppi);
        let side = |start: u32, length: u32, size: u32| {
            let end = start.saturating_add(length);
            let from = if start == 0 {
                0
            } else {
                start.saturating_add(reach)
            };
            let to = if end >= size {
                end
            } else {
                end.saturating_sub(reach)
            };
            (from, to.saturating_sub(from))
        };
        let (x, width) = side(region.x, region.width, raster.0);
        let (y, height) = side(region.y, region.height, raster.1);
        Region {
            x,
            y,
            width,
            height,
        }
    }

    /// The region the image of `held`'s pass covers: [`View::pictured`] of what the pass ends with.
    pub(crate) fn imaged(&self, held: &Held) -> Region {
        let region = held.scope.unwrap_or(held.need.region);
        self.pictured(region, &held.need.field, held.need.ppi)
    }

    /// The quality control tool that is on.
    pub fn check(&self) -> Option<&'static str> {
        self.check
    }

    /// The long list `list` is shown whole, not capped.
    pub fn whole(&self, list: InfoList) -> bool {
        self.whole.get(list.index()).copied().unwrap_or(false)
    }

    /// The window's last message: a refusal of an opening, a page or a path.
    pub fn message(&self) -> Option<&Error> {
        self.message.as_ref()
    }

    /// The scale the zoom mode gives for the page and the area, the level within its limits;
    /// `None` with no page size or an empty area.
    pub(crate) fn zoom_scale(&self) -> Option<f64> {
        self.scale_of(self.zoom)
    }

    /// The scale `zoom` would give, as [`View::zoom_scale`].
    pub(crate) fn scale_of(&self, zoom: Zoom) -> Option<f64> {
        self.shown_stage()?;
        let display = self.area.scale;
        let scale = match zoom {
            Zoom::Fit => {
                let [least, _] = self.levels();
                return Some(self.asked_fit()?.max(least / display));
            }
            Zoom::Natural(ppi) => ppi.unwrap_or(self.display_ppi) / 72.0,
            Zoom::Pixels(ppi) => ppi / 72.0 / display,
            Zoom::Scale(scale) => scale,
            Zoom::Near(aim) => match self.loose.filter(|loose| loose.aim == aim) {
                Some(loose) => loose.scale,
                None => return self.landed(aim),
            },
        };
        self.within_levels(scale)
    }

    /// The scale [`Zoom::Near`] shows at rest: of the ppi the picture of `aim` is drawn at, which is a
    /// whole one; under [`LEAST_WHOLE`], where the loss would be seen, `aim` itself.
    fn landed(&self, aim: f64) -> Option<f64> {
        let (scale, display) = (self.within_levels(aim)?, self.area.scale);
        let level = scale * display;
        if 72.0 * level < LEAST_WHOLE {
            return Some(scale);
        }
        Some(f64::from(ppi_of(level, self.lines)) / 72.0 / display)
    }

    /// The scale the next zoom by a factor goes on from: the aim of the steps before it
    /// ([`Zoom::Near`]), within the levels of the display the window is on now, else the scale shown.
    pub(crate) fn aim(&self) -> f64 {
        match self.zoom {
            Zoom::Near(aim) => self.within_levels(aim).unwrap_or(self.scale),
            _ => self.scale,
        }
    }

    /// Whether `scale` is the aim but for its rounding: a zoom there changes nothing.
    pub(crate) fn aims_at(&self, scale: f64) -> bool {
        let aim = self.aim();
        (scale - aim).abs() <= 1e-12 * aim
    }

    /// The zoom `factor` times this one, its aim within the levels; `None` where that is this one: by a
    /// factor of 1, or past a limit. From [`STEP`] on, either way, it lands at once; a smaller factor
    /// is a part of a movement, which never goes against the hand: the aim can lie on the other side
    /// of the scale shown than the hand goes to, and there that scale stays until the aim has come by.
    pub(crate) fn zoomed_by(&self, factor: f64) -> Option<(Zoom, Option<Loose>)> {
        let aim = self.within_levels(self.aim() * factor)?;
        if self.aims_at(aim) {
            return None;
        }
        let step = factor >= STEP || factor <= 1.0 / STEP;
        let loose = (!step).then(|| Loose {
            at: Instant::now(),
            aim,
            scale: if factor > 1.0 {
                self.scale.max(aim)
            } else {
                self.scale.min(aim)
            },
        });
        Some((Zoom::Near(aim), loose))
    }

    /// The zoom at which a part `factor` times smaller than the area fills it: of a whole ppi, rounded
    /// down as Fit's is, so that all of the part stays in the area.
    pub(crate) fn zoom_filling(&self, factor: f64) -> Option<Zoom> {
        let scale = self.within_levels(self.scale * factor)?;
        Some(Zoom::Near(whole_ppi(scale, self.area.scale)))
    }

    /// When the movement of the zoom lands: `rest` after its last event and after the last poll that
    /// saw the view move, which comes later; `None` with no movement.
    pub(crate) fn lands_at(&self, rest: Duration) -> Option<Instant> {
        let at = self.loose?.at;
        let moved = self.moved.as_ref().map_or(at, |(_, moved)| at.max(*moved));
        Some(moved + rest)
    }

    /// Ends the movement of the zoom: the view goes over to the scale its picture stands pixel for
    /// pixel at, about the point of the last zoom. No move of the person's: what is stopped stays
    /// stopped, and the next zoom goes on from the place shown now.
    pub(crate) fn land(&mut self) {
        let Some(loose) = self.loose.take() else {
            return;
        };
        let before = self.scale;
        if self.zoom != Zoom::Near(loose.aim) || self.zoom_scale() == Some(before) {
            return;
        }
        let ([x, y], [middle, level]) = (apply(self.turn(), self.kept.about), self.center());
        self.relayout(Keep::Zoom([middle + x, level + y]));
        if self.kept.deepest == before {
            self.kept.deepest = self.scale;
        }
    }

    /// The scale `Zoom::Fit` would give a page of `size` points in this window:
    /// the shown page's stage stretched by the ratio of the sides, turned with
    /// the shown page, so that a page of the shown page's size gets the shown page's fit.
    pub(crate) fn fit_of(&self, size: [f64; 2]) -> Option<f64> {
        let ([width, height], size) = (self.size?, self.tilt.size(size));
        let mut stretch = [size[0] / width, size[1] / height];
        if self.orientation.turns() % 2 == 1 {
            stretch.swap(0, 1);
        }
        self.fit_by(stretch)
    }

    /// The scale at which the view's bounds fit its own area, whatever the panes beside it ask.
    pub(crate) fn own_fit(&self) -> Option<f64> {
        self.fit_by([1.0, 1.0])
    }

    /// The scale the panes linked beside it leave to Fit, the view's least level not yet looked at.
    fn asked_fit(&self) -> Option<f64> {
        let own = self.own_fit()?;
        Some(self.fit_most.map_or(own, |most| own.min(most)))
    }

    /// `Zoom::Fit`'s scale, the sides of the shown bounds times `stretch`: within the levels of a page of
    /// those sides ([`levels`]), and of a whole ppi, rounded down ([`whole_ppi`]), so that the window
    /// shows the picture unstretched.
    fn fit_by(&self, [wide, tall]: [f64; 2]) -> Option<f64> {
        let sides =
            |[left, top, right, bottom]: [f64; 4]| [(right - left) * wide, (bottom - top) * tall];
        let (shown, [width, height]) = (sides(self.shown_stage()?), sides(self.shown_bounds()?));
        if self.area.width <= 0.0 || self.area.height <= 0.0 {
            return None;
        }
        // With a repeat 1.5 frames along an axis that repeats: the own one whole, a quarter of
        // each neighbor; the frame across one that does not.
        let part = |repeats: bool| if repeats { 0.5 } else { 1.0 };
        let [mut across, mut down] = self.repeat_axes().map_or([1.0; 2], |r| r.map(part));
        if self.orientation.turns() % 2 == 1 {
            std::mem::swap(&mut across, &mut down);
        }
        let room = (self.area.width / (width * across)).min(self.area.height / (height * down));
        let level = self.level_of(room)?;
        let mut page = self.size?;
        if self.orientation.turns() % 2 == 1 {
            page.swap(0, 1);
        }
        let page = [page[0] * wide, page[1] * tall];
        let [least, most] = levels(page, shown, level);
        let display = self.area.scale;
        Some(whole_ppi(level.clamp(least, most) / display, display))
    }

    /// The least and the greatest level the view can have ([`levels`]); [`MIN_LEVEL`] and
    /// [`MAX_LEVEL`] with no page.
    pub fn levels(&self) -> [f64; 2] {
        let Some((page, [left, top, right, bottom])) = self.size.zip(self.shown_stage()) else {
            return [MIN_LEVEL, MAX_LEVEL];
        };
        let fit = (self.asked_fit()).map_or(MIN_LEVEL, |fit| fit * self.area.scale);
        levels(page, [right - left, bottom - top], fit)
    }

    /// The level of a scale on the display; `None` for no positive scale or display.
    fn level_of(&self, scale: f64) -> Option<f64> {
        let positive = |value: f64| value.is_finite() && value > 0.0;
        (positive(scale) && positive(self.area.scale)).then_some(scale * self.area.scale)
    }

    /// A scale within the view's levels ([`View::levels`]); `None` for no positive scale or display.
    fn within_levels(&self, scale: f64) -> Option<f64> {
        let [least, most] = self.levels();
        Some(self.level_of(scale)?.clamp(least, most) / self.area.scale)
    }

    /// Recomputes the scale from the zoom mode and places the page, keeping `keep`; then the pan
    /// limits hold. Fit stands the middle of the bounds in the area's, with a repeat the frame's, whatever
    /// `keep`; a page just shown at another zoom with a repeat, the frame's top left corner, where
    /// four copies meet, as near as no gray beside the copies lets it.
    pub(crate) fn relayout(&mut self, keep: Keep) {
        let of = (self.zoom_scale().zip(self.size)).zip(self.bounds());
        let Some(((scale, size), bounds)) = of else {
            return;
        };
        let (turn, frame) = (self.orientation.affine(size), self.frame());
        let [left, top, right, bottom] = turned(turn, frame.unwrap_or(bounds));
        let put = match keep {
            _ if self.zoom == Zoom::Fit => {
                Some([f64::midpoint(left, right), f64::midpoint(top, bottom)])
            }
            Keep::Corner if frame.is_some() => Some([left, top]),
            _ => None,
        };
        if let Some(point) = put {
            self.scale = scale;
            self.kept = Kept {
                middle: apply(inverse(turn), point),
                ..Kept::default()
            };
            self.stand();
            self.choose();
            return;
        }
        let (from, to) = match keep {
            Keep::Place | Keep::Zoom(_) => {
                if let Keep::Zoom(at) = keep {
                    self.zoom_kept(at, scale);
                } else {
                    // The area changed: the next zoom begins a turn of its own.
                    self.kept.zoomed = false;
                }
                self.scale = scale;
                self.stand();
                return;
            }
            Keep::At(at) => (at, at),
            Keep::Move { from, to } => (from, to),
            Keep::Corner => (self.origin, [0.0, 0.0]),
        };
        let old = self.scale;
        for ((origin, from), to) in self.origin.iter_mut().zip(from).zip(to) {
            let point = (from - *origin) / old;
            *origin = to - point * scale;
        }
        self.scale = scale;
        self.clamp();
        if let Keep::At(_) = keep {
            let shown = self.origin;
            self.stand();
            let mut axes = self.origin.iter().zip(shown);
            if axes.all(|(kept, shown)| (kept - shown).abs() <= PAST) {
                return;
            }
            self.origin = shown;
        }
        self.choose();
    }

    /// The bounds are others: the view is laid out by them. The place shown stays where the page moves
    /// both ways, also one past the edge of a region that is gone.
    pub(crate) fn lay_by_bounds(&mut self) {
        if self.zoom != Zoom::Fit && self.moves() == [true; 2] {
            self.choose();
        }
        self.relayout(Keep::Place);
    }

    /// Keeps the place shown now: its point in the middle, and the edges that are past the area's.
    fn choose(&mut self) {
        let Some((middle, edges)) = self.page_point(self.center()).zip(self.edges()) else {
            return;
        };
        let ([across, down], [moves_x, moves_y]) = (edges, self.moves());
        let past = |axis: Edges, moves: bool| {
            (axis.gray).map(|gray| f64::from(u8::from(moves && gray > PAST)) * axis.reach)
        };
        let ([left, right], [top, bottom]) = (past(across, moves_x), past(down, moves_y));
        self.kept = Kept {
            middle,
            past: turned(inverse(self.turn()), [-left, -top, right, bottom]),
            about: [0.0, 0.0],
            zoomed: false,
            deepest: self.scale,
        };
    }

    /// The view's turn and mirror alone, as a map: it takes a way on the page to the way shown.
    fn turn(&self) -> [f64; 6] {
        self.orientation.affine([0.0, 0.0])
    }

    /// Zooms the kept place to `scale` about a point of the area; within [`PLAY`] of the point of
    /// the zooms before it, about that one. The place shown is kept first, so that the point stays
    /// where it is seen: about another point than the zooms before it, whole; deeper than any of
    /// them, along each of the page's axes where no edge was taken past the area's, for there the
    /// shown place can have less gray than the kept one. Not along an axis where the page point
    /// under the first of these zooms lies on the stage: the kept place brings that one back under
    /// the pointer as soon as the pan limits let it. At a scale already passed the kept place goes
    /// on: that is the way back.
    fn zoom_kept(&mut self, at: [f64; 2], scale: f64) {
        let ([x, y], [middle, level]) = (at, self.center());
        let mut about = apply(inverse(self.turn()), [x - middle, y - level]);
        let mut axes = about.iter().zip(self.kept.about);
        if self.kept.zoomed && axes.all(|(at, first)| (at - first).abs() <= PLAY) {
            about = self.kept.about;
        }
        if about != self.kept.about {
            self.choose();
            self.kept.about = about;
        } else if scale > self.scale
            && self.scale >= self.kept.deepest
            && let Some(shown) = self.page_point(self.center())
        {
            let [left, top, right, bottom] = self.kept.past;
            let taken = [[left, right], [top, bottom]].map(|sides| sides != [0.0, 0.0]);
            let stage = self.stage().filter(|_| self.kept.zoomed);
            let stage = stage.map_or([None, None], |[left, top, right, bottom]| {
                [Some(left..=right), Some(top..=bottom)]
            });
            let axes = self.kept.middle.iter_mut().zip(shown).zip(taken);
            for (((middle, shown), taken), (about, stage)) in axes.zip(about.iter().zip(stage)) {
                let start = *middle + about / self.scale;
                let on = stage.is_some_and(|stage| stage.contains(&start));
                if !taken && !on {
                    *middle = shown;
                }
            }
        }
        self.kept.zoomed = true;
        self.kept.deepest = self.kept.deepest.max(scale);
        let by = 1.0 / self.scale - 1.0 / scale;
        for (middle, about) in self.kept.middle.iter_mut().zip(about) {
            *middle += about * by;
        }
    }

    /// Derives the place shown from the kept one: the kept point in the area's
    /// middle, less the gray that would come on a side whose edge nobody took past the area's. On
    /// one whose edge was taken there the gray stays while the stage's reach is what it was then,
    /// and closes evenly with less, so that it is gone as the page comes to fit.
    fn stand(&mut self) {
        let Some(size) = self.size else {
            return;
        };
        let [x, y] = apply(self.orientation.affine(size), self.kept.middle);
        let center = self.center();
        let [middle, level] = center;
        self.origin = [middle - x * self.scale, level - y * self.scale];
        let Some(edges) = self.edges() else {
            return;
        };
        let [left, top, right, bottom] = turned(self.turn(), self.kept.past);
        let past = [[-left, right], [-top, bottom]];
        let axes = self.origin.iter_mut().zip(edges).zip(past).zip(center);
        for (((origin, axis), [near, far]), half) in axes {
            let stays = |gray: f64, past: f64| {
                if past > 0.0 {
                    gray.min(half) * (axis.reach / past).min(1.0)
                } else {
                    0.0
                }
            };
            let [before, after] = axis.gray;
            *origin += (after - stays(after, far)) - (before - stays(before, near));
        }
        self.clamp();
    }

    /// The area's center, logical pixels.
    pub(crate) fn center(&self) -> [f64; 2] {
        [self.area.width / 2.0, self.area.height / 2.0]
    }

    /// How the shown bounds lie over the area, across and down; `None` with no page size.
    fn edges(&self) -> Option<[Edges; 2]> {
        let [left, top, right, bottom] = self.shown_bounds()?;
        let axis = |low: f64, high: f64, area: f64, origin: f64| {
            let room = (high - low) * self.scale - area;
            let gray = [origin + low * self.scale, area - origin - high * self.scale];
            Edges {
                room,
                reach: (room / area).min(0.5),
                gray: gray.map(|side| side.max(0.0)),
            }
        };
        Some([
            axis(left, right, self.area.width, self.origin[0]),
            axis(top, bottom, self.area.height, self.origin[1]),
        ])
    }

    /// Whether a pan moves the page across and down: where the shown bounds are larger than the area
    /// by one device pixel or more. By less they are larger only by rounding, as Fit's own side can
    /// come out, and stay centered.
    pub(crate) fn moves(&self) -> [bool; 2] {
        let larger = |axis: Edges| axis.room * self.area.scale >= 1.0;
        self.edges().map_or([false; 2], |edges| edges.map(larger))
    }

    /// The pan limits: along an axis where the page moves ([`View::moves`]), the edge of the
    /// bounds goes as far as the area's middle, so that any point of them can stand there; along any
    /// other they are centered. On the shown sides.
    pub(crate) fn clamp(&mut self) {
        let Some([left, top, right, bottom]) = self.shown_bounds() else {
            return;
        };
        let moves = self.moves();
        let area = [self.area.width, self.area.height];
        let bounds = [(left, right), (top, bottom)];
        let axes = self.origin.iter_mut().zip(bounds).zip(area).zip(moves);
        for (((origin, (low, high)), area), moves) in axes {
            let (first, last) = (0.0 - low * self.scale, area - high * self.scale);
            *origin = if moves {
                origin.clamp(last - area / 2.0, first + area / 2.0)
            } else {
                f64::midpoint(first, last)
            };
        }
    }

    /// Moves the page by `(dx, dy)` logical pixels within the pan limits and keeps the place. A pan
    /// that moves nothing, by 0 or of a page that fits, chooses no place: the kept one stays.
    pub(crate) fn pan(&mut self, dx: f64, dy: f64) {
        if dx.is_finite() && dy.is_finite() {
            let before = self.origin;
            self.origin[0] += dx;
            self.origin[1] += dy;
            self.clamp();
            if self.origin != before {
                self.choose();
            }
        }
    }

    /// The region of the field at `ppi` the area shows; `None` if it shows none of it.
    pub(crate) fn visible(&self, field: &Field, ppi: u32) -> Option<Region> {
        let per = f64::from(ppi) / 72.0 / self.scale;
        let side =
            |origin: f64, area: f64| [(-origin * per).floor(), ((area - origin) * per).ceil()];
        let [x, y] = self.origin;
        self.region_in(field, [side(x, self.area.width), side(y, self.area.height)])
    }

    /// The region of the field between two columns and two rows of the shown raster; `None` if
    /// there is none of it. Found on the shown raster (the sheet turned, the field about it), then
    /// mapped back to the field by the inverse of the orientation's map: whole pixels throughout.
    pub(crate) fn region_in(&self, field: &Field, shown: [[f64; 2]; 2]) -> Option<Region> {
        let size = [f64::from(field.sheet.0), f64::from(field.sheet.1)];
        let map = self.orientation.affine(size);
        let [x, y] = field.corner.map(|side| side as f64);
        let ends = [x + f64::from(field.raster.0), y + f64::from(field.raster.1)];
        let [left, top, right, bottom] = turned(map, [x, y, ends[0], ends[1]]);
        let side = |[start, end]: [f64; 2], low: f64, high: f64| {
            let (start, end) = (start.max(low), end.min(high));
            (end > start).then_some((start, end))
        };
        let (x0, x1) = side(shown[0], left, right)?;
        let (y0, y1) = side(shown[1], top, bottom)?;
        let [left, top, right, bottom] = turned(inverse(map), [x0, y0, x1, y1]);
        Some(Region {
            x: (left - x) as u32,
            y: (top - y) as u32,
            width: (right - left) as u32,
            height: (bottom - top) as u32,
        })
    }
}

/// The bounds of a rectangle (left, top, right, bottom) through a map of quarter turns and mirrors.
fn turned(map: [f64; 6], [left, top, right, bottom]: [f64; 4]) -> [f64; 4] {
    let ([x0, y0], [x1, y1]) = (apply(map, [left, top]), apply(map, [right, bottom]));
    [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)]
}

/// The scale of Fit on a display of `display`: `scale` lowered so that 72 · scale · `display` is
/// whole, and the picture drawn at that ppi is shown pixel for pixel; under
/// [`LEAST_WHOLE`], where the loss would be seen, `scale` itself. So is a scale its own rounding
/// left a little off a whole ppi, the greatest level's among them.
fn whole_ppi(scale: f64, display: f64) -> f64 {
    let ppi = 72.0 * (scale * display);
    if ppi < LEAST_WHOLE || (ppi - ppi.round()).abs() <= GRAIN {
        return scale;
    }
    ppi.floor() / 72.0 / display
}

/// The ppi of a level: `max(1, round(72 · level))`; of a page of `lines` alone rounded down, so that
/// the window never shrinks a picture it shows pixel for pixel, and a row with a line in it never falls
/// out (the finer picture of [`View::ppi`] is shrunk smoothly). The grain keeps
/// a whole ppi that the level's own rounding left a little under itself, and a level half way between
/// two of them, where steps of zoom there and back come to it a little off, at the upper one.
pub(crate) fn ppi_of(level: f64, lines: bool) -> u32 {
    let ppi = 72.0 * level + GRAIN;
    let ppi = if lines { ppi.floor() } else { ppi.round() };
    ppi.clamp(1.0, f64::from(u32::MAX)) as u32
}

/// The region a picture is asked for: `visible` widened by [`MARGIN`] on each side, rounded
/// out to multiples of it and clamped to the raster.
pub(crate) fn asked(visible: Region, raster: (u32, u32)) -> Region {
    let side = |start: u32, length: u32, size: u32| {
        let first = start.saturating_sub(MARGIN) / MARGIN * MARGIN;
        let end = start.saturating_add(length).saturating_add(MARGIN);
        let end = end.div_ceil(MARGIN).saturating_mul(MARGIN).min(size);
        (first, end.saturating_sub(first))
    };
    let (x, width) = side(visible.x, visible.width, raster.0);
    let (y, height) = side(visible.y, visible.height, raster.1);
    Region {
        x,
        y,
        width,
        height,
    }
}

/// Whether `inner` lies inside `outer`.
pub(crate) fn contains(outer: Region, inner: Region) -> bool {
    let end = |start: u32, length: u32| u64::from(start) + u64::from(length);
    inner.x >= outer.x
        && inner.y >= outer.y
        && end(inner.x, inner.width) <= end(outer.x, outer.width)
        && end(inner.y, inner.height) <= end(outer.y, outer.height)
}

#[cfg(test)]
mod tests {
    use ifpdf_view_drawing::{Field, Region};

    use super::{Area, MAX_LEVEL, MIN_LEVEL, Orientation, View, apply, levels};

    /// The eight orientations: every `(turns, flipped)`, on the front.
    fn all() -> impl Iterator<Item = Orientation> {
        (0..4u8).flat_map(|turns| {
            [false, true].map(|flipped| Orientation {
                turns,
                flipped,
                back: false,
            })
        })
    }

    /// The four corners of a box of `size`, as integers for comparing sets.
    fn corners([w, h]: [f64; 2]) -> Vec<[i64; 2]> {
        let mut corners = vec![[0, 0], [w as i64, 0], [0, h as i64], [w as i64, h as i64]];
        corners.sort();
        corners
    }



    #[test]
    fn a_long_page_widens_and_narrows_the_levels() {
        let of = |[wide, tall]: [f64; 2], fit| levels([wide, tall], [wide, tall], fit);
        let (ordinary, long, far) = ([595.0, 842.0], [4_535.43, 141_732.28], 0.00635);
        assert_eq!(of(ordinary, 1.0), [MIN_LEVEL, MAX_LEVEL]);
        assert_eq!(of(long, far), [far, 4228.0 / 72.0], "50 m");
        assert_eq!(of(ordinary, far), [far, MAX_LEVEL], "linked with it");
        assert_eq!(of([14_400_000.0; 2], 0.00006), [MIN_LEVEL, 41.0 / 72.0]);
        assert_eq!(of([1e11; 2], 1e-8), [MIN_LEVEL; 2]);
    }

    /// the maps of the eight orientations and the relations of the commands on states.
    #[test]
    fn orientation_maps_and_commands() {
        let page = [600.0, 400.0];
        for orientation in all() {
            let map = orientation.affine(page);
            let mut mapped: Vec<[i64; 2]> =
                [[0.0, 0.0], [600.0, 0.0], [0.0, 400.0], [600.0, 400.0]]
                    .map(|corner| apply(map, corner).map(|v| v as i64))
                    .to_vec();
            mapped.sort();
            assert_eq!(
                mapped,
                corners(orientation.sides(page)),
                "{orientation:?}: the page's corners onto the shown box's"
            );
        }
        let start = Orientation::default();
        let (top_left, top_right) = ([0.0, 0.0], [600.0, 0.0]);
        // One turn clockwise, y down: the shown box is 400 × 600.
        let one = start.turned(1).affine(page);
        assert_eq!(apply(one, top_left), [400.0, 0.0], "top left to top right");
        assert_eq!(
            apply(one, top_right),
            [400.0, 600.0],
            "top right to bottom right"
        );
        let flip = Orientation {
            flipped: true,
            ..start
        }
        .affine(page);
        assert_eq!(
            apply(flip, top_left),
            [600.0, 0.0],
            "flipped: top left to top right"
        );
        assert_eq!(
            apply(flip, top_right),
            [0.0, 0.0],
            "flipped: top right to top left"
        );

        assert_eq!(start.turned(1).turned(1).turned(1).turned(1), start);
        assert_eq!(start.mirror().mirror(), start);
        assert_eq!(start.turn_over().turn_over(), start);
        for orientation in all() {
            assert_eq!(
                orientation.turned(1).mirror(),
                orientation.mirror().turned(-1),
                "{orientation:?}: a mirror on the screen after a turn"
            );
            let over = orientation.turn_over();
            assert_eq!(over.affine(page), orientation.mirror().affine(page));
            assert_ne!(over.back(), orientation.back());
        }
        // Choice 6, Turn: the start mirrored sends the page's top left to the shown top right.
        assert_eq!(apply(start.mirror().affine(page), top_left), [600.0, 0.0]);
        assert!(
            !start.turn_over().mirrored(),
            "the back side alone is not mirrored"
        );
        assert!(
            start.turn_over().mirror().mirrored(),
            "a mirror over the back side is"
        );
    }

    /// two orientations in a row are one, over all pairs of turns, mirrors and
    /// sides, and one after its inverse is upright.
    #[test]
    fn orientations_in_a_row() {
        let each = || {
            all().flat_map(|front| {
                [
                    front,
                    Orientation {
                        back: true,
                        ..front
                    },
                ]
            })
        };
        let at = [3.0, 5.0];
        for a in each() {
            for b in each() {
                let both = a.after(b);
                assert_eq!(both.way(at), a.way(b.way(at)), "{a:?} after {b:?}");
                assert_eq!(both.back(), a.back() != b.back(), "{a:?} after {b:?}");
            }
            for upright in [a.after(a.undone()), a.undone().after(a)] {
                assert_eq!(upright, Orientation::default(), "{a:?}");
            }
        }
    }

    /// for every turn, mirrored or not, turned over or not, a direction on the
    /// page mapped by the linear part of the orientation's map has the angle `angle_seen` gives;
    /// `angle_on_page` takes it back exactly; level and upright stay multiples of 90 exactly.
    #[test]
    fn angles_as_seen() {
        let page = [600.0, 400.0];
        for orientation in all() {
            for over in [orientation, orientation.turn_over()] {
                let [a, b, c, d, ..] = over.affine(page);
                for angle in [0.0, 24.0, 90.0, 156.0, 179.99] {
                    let at = format!("{over:?}, {angle}");
                    let (sin, cos) = f64::to_radians(angle).sin_cos();
                    let [x, y] = [cos, -sin];
                    let shown = [a * x + c * y, b * x + d * y];
                    let want = crate::tape::angle_of(shown).rem_euclid(180.0);
                    let seen = over.angle_seen(angle);
                    let off = (seen - want).abs();
                    assert!(off.min(180.0 - off) < 1e-9, "{at}: {seen} for {want}");
                    assert_eq!(over.angle_on_page(seen), angle, "{at}");
                    if angle == 0.0 || angle == 90.0 {
                        assert!(seen == 0.0 || seen == 90.0, "{at}: {seen}");
                    }
                }
            }
        }
    }

    /// the visible region of the raster, mapped back from the shown raster.
    #[test]
    fn visible_region_turned_and_flipped() {
        let view = |turns: u8, flipped: bool| View {
            size: Some([600.0, 400.0]),
            scale: 1.0,
            origin: [-50.0, -30.0],
            area: Area {
                width: 200.0,
                height: 100.0,
                scale: 1.0,
            },
            orientation: Orientation {
                turns,
                flipped,
                back: false,
            },
            ..View::default()
        };
        let region = |x, y, width, height| {
            Some(Region {
                x,
                y,
                width,
                height,
            })
        };
        assert_eq!(
            view(1, false).visible(&Field::page((600, 400)), 72),
            region(30, 150, 100, 200)
        );
        assert_eq!(
            view(0, true).visible(&Field::page((600, 400)), 72),
            region(350, 30, 200, 100)
        );
        assert_eq!(
            view(3, true).visible(&Field::page((600, 400)), 72),
            region(30, 50, 100, 200)
        );
        assert_eq!(
            view(1, false).visible(&Field::page((1200, 800)), 144),
            region(60, 300, 200, 400)
        );
    }
}
