//! Tiles of plates and their cache:
//! 512 × 512 device pixels of one ppi on the page raster's grid, every plate at 8 bits,
//! kept in memory by the file's hash, least recently used first, the tiles a window holds pinned;
//! behind it the disk store.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use ifpdf_host::Cancel;
use ifpdf_view_document::{Document, Tilt};

use crate::colors::{OwnColor, picture_alone};
use crate::compose::ShownInks;
use crate::cover::laid;
use crate::field::{Field, Repeat};
use crate::format::Plane;
use crate::lines::Lines;
use crate::notes::PageNotes;
use crate::paints_out::PaintsOut;
use crate::readers::{Of, Readers, STEP, Shape, Under};
use crate::store::{FarStore, StoredLevel, TileStore};
use crate::work::{Budget, last_grant};
use crate::{DrawError, Kept, Region, Render, TILE_SIDE, grown, refused};

/// The bound of the memory cache in bytes.
pub const TILE_CACHE_BYTES: u64 = 1 << 30;




pub const PREVIEW_OPTIONS: u64 = 0x0001_5247_4250_0001;

/// The layers a page is drawn with, View's own, mapped to
/// the engine's `ifpdf_render::LayerChoice` by [`crate::EngineRender`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum LayerChoice {
    /// The file as printed: the engine's reading of `/D` and the Print event's `/AS`.
    #[default]
    Document,
    /// No optional content: every layer drawn (ISO 32000-2:2020, §8.11.4.2).
    Absent,
    /// The given states of OCGs by `[number, generation]` over the print state.
    States(Vec<([u32; 2], bool)>),
}

impl LayerChoice {
    /// The engine's choice for this one: the pictures' ([`crate::EngineRender`]) and the painted
    /// geometry's ([`crate::Painted`]).
    pub(crate) fn engine(&self) -> ifpdf_model::LayerChoice {
        match self {
            LayerChoice::Document => ifpdf_model::LayerChoice::Document,
            LayerChoice::Absent => ifpdf_model::LayerChoice::Absent,
            LayerChoice::States(states) => {
                ifpdf_model::LayerChoice::States(states.iter().copied().collect())
            }
        }
    }

    /// Whether content under each of `ids`, optional content's dictionaries of `document`, is shown
    /// with these layers, as the engine draws it. One the engine refuses is left out, each where it
    /// refuses the choice, and those not asked by the time `cancel` is set.
    pub fn shows(
        &self,
        document: &ifpdf_model::Document,
        ids: &[[u32; 2]],
        cancel: &Cancel,
    ) -> BTreeMap<[u32; 2], bool> {
        let Ok((layers, _)) = document.chosen_layers(&self.engine()) else {
            return BTreeMap::new();
        };
        let asked = ids.iter().take_while(|_| !crate::canceled(cancel));
        let read = asked.filter_map(|&[num, generation]| {
            let r#gen = u16::try_from(generation).ok()?;
            let object = ifpdf_model::Object::Ref(ifpdf_model::ObjId { num, r#gen });
            let shown = layers.visible(&object).ok()?;
            Some(([num, generation], shown.value))
        });
        read.collect()
    }

    /// The value of [`TileKey::options`] for this choice: `Document` keeps [`PREVIEW_OPTIONS`];
    /// any other the first 8 bytes, big-endian, of SHA-256 over `PREVIEW_OPTIONS` as 8 bytes
    /// big-endian, then `A`, or `S` and per pair, sorted by id, the number and generation as 4
    /// bytes big-endian each and the state as a byte. Stable across processes.
    pub fn options(&self) -> u64 {
        let mut bytes = PREVIEW_OPTIONS.to_be_bytes().to_vec();
        match self {
            LayerChoice::Document => return PREVIEW_OPTIONS,
            LayerChoice::Absent => bytes.push(b'A'),
            LayerChoice::States(states) => {
                bytes.push(b'S');
                let mut sorted = states.clone();
                sorted.sort_unstable();
                for ([number, generation], on) in sorted {
                    bytes.extend_from_slice(&number.to_be_bytes());
                    bytes.extend_from_slice(&generation.to_be_bytes());
                    bytes.push(u8::from(on));
                }
            }
        }
        let hash = ifpdf_view_document::sha256(&bytes);
        let mut head = [0; 8];
        head.copy_from_slice(hash.get(..8).unwrap_or(&[0; 8]));
        u64::from_be_bytes(head)
    }
}

/// Which filter images go through: View's own of `ifpdf_render::ImageFilter`, mapped by
/// [`crate::EngineRender`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ImageFilter {
    /// As the file asks (`/Interpolate`): the engine's default.
    #[default]
    Document,
    /// No filter: each painted pixel of an image takes one sample, for the tools that read
    /// samples.
    Off,
}

/// How the embedded profiles of CMYK objects are taken: View's own of `ifpdf_render::IccCmyk`.
///
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ObjectProfiles {
    /// Honored: the objects are converted where the profile differs from the simulation profile.
    #[default]
    Used,
    /// Ignored: the objects are `DeviceCMYK`, so the plates hold their numbers.
    Ignored,
}

/// How thick the lines of a page of lines are: whole device pixels, 1 to 8,
/// and how many times finer than the window's pixels the
/// picture is that they are drawn in, in 16ths, so that a
/// step of zoom there and back finds its tiles and a pinch has few weights.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LineWeight {
    pixels: u8,
    finer: u8,
}

/// The part [`LineWeight`] holds how much finer a picture is in.
const FINER_PARTS: u8 = 16;

impl LineWeight {
    /// The weight of so many pixels; a greater or a smaller number is brought to the nearest.
    pub fn new(pixels: u32) -> LineWeight {
        LineWeight {
            pixels: pixels.clamp(1, 8) as u8,
            finer: FINER_PARTS,
        }
    }

    /// The weight of as many pixels of the window in a picture `ratio` times finer than it; one that
    /// is not finer has the weight of [`LineWeight::new`].
    #[must_use]
    pub fn finer(self, ratio: f64) -> LineWeight {
        let least = f64::from(FINER_PARTS);
        LineWeight {
            finer: (ratio * least).round().clamp(least, 255.0) as u8,
            ..self
        }
    }

    /// The pixels of the window: the setting's number.
    pub fn pixels(self) -> u32 {
        u32::from(self.pixels)
    }

    /// How many times finer than the window's pixels the picture is, 1 where it is not.
    pub fn ratio(self) -> f64 {
        f64::from(self.finer) / f64::from(FINER_PARTS)
    }

    /// Whether the picture is finer than the window's pixels, and its lines as much thicker.
    pub fn scaled(self) -> bool {
        self.finer > FINER_PARTS
    }

    /// The width a line is drawn with, pixels of the picture: 1.25 for 1, since a true 1 is uneven on
    /// a slant, any other as it is called, times the ratio.
    pub(crate) fn width(self) -> f64 {
        let width = match self.pixels {
            1 => 1.25,
            pixels => f64::from(pixels),
        };
        width * self.ratio()
    }
}

impl Default for LineWeight {
    fn default() -> LineWeight {
        LineWeight::new(1)
    }
}

/// How a page is drawn: its layers, the filter of its images, the profiles of its CMYK objects,
/// the weight of its lines, the given profile it is drawn by, the box it is shown by, the objects left
/// out of it and the angle it is turned by. Part of every tile's key.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Drawn {
    pub layers: LayerChoice,
    pub images: ImageFilter,
    pub profiles: ObjectProfiles,
    /// Transparency off, overprint as it is: tells whether transparency mixes a point's numbers.
    /// Never set for a picture, and its plates are not for showing beside the list of inks, which
    /// may tell an ink of theirs as not in use.
    pub opaque: bool,
    /// The page with its comments, as a screen shows them: for the layers of the comments alone
    /// ([`crate::CommentLayer`]), never for a picture or a reading.
    pub comments: bool,
    /// Read on a page of lines alone; the default on any other.
    pub lines: LineWeight,
    /// The SHA-256 of the given profile the document is drawn by: [`crate::output_key`] of it, and
    /// a request with another is refused. None while the file's own profile is in force.
    pub output: Option<[u8; 32]>,
    /// The page by its media box: `Document::shows_media` of the document, and a request with
    /// another is refused.
    pub media: bool,
    /// The objects of the page an extension leaves out; a request with those of another page is
    /// refused.
    pub paints_out: PaintsOut,
    /// The angle the page is turned by: `Document::tilt` of the document, and a request with another is
    /// refused. The tiles of a turned page stay in memory: they are neither written to the disk store
    /// nor looked up there.
    pub tilt: Tilt,
}

impl Drawn {
    /// The value of [`TileKey::options`]: by default that of the layers
    /// ([`LayerChoice::options`]), so every tile kept on disk stays good. Each of
    /// [`ImageFilter::Off`], [`ObjectProfiles::Ignored`], `opaque` and `comments`, in this order,
    /// makes of it the first 8 bytes, big-endian, of SHA-256 over that value as 8 bytes big-endian,
    /// then its letter: `I`, `P`, `O`, `C`. Then a weight of lines that is not the default adds `W` and its
    /// number as a byte in the same way, a scaled one its ratio in 16ths as a byte after it, an `output`
    /// adds `G` and its 32 bytes, `media` adds `M`, `paints_out` that is not empty adds `L`
    /// and the 32 bytes of its names' SHA-256, and last a `tilt` adds `T` and its thousandths of a
    /// degree as 4 bytes big-endian.
    /// Stable across processes.
    pub fn options(&self) -> u64 {
        self.options_by(self.lines, self.tilt)
    }

    /// The same with nothing left out: how the page is drawn whole.
    #[must_use]
    pub fn whole(&self) -> Drawn {
        Drawn {
            paints_out: PaintsOut::default(),
            ..self.clone()
        }
    }

    /// The options the notes of a page are kept and asked under, whatever its lines' weight and its tilt:
    /// what a page leaves out does not depend on them, and a picture finer than the window's pixels has
    /// a weight of its own at each zoom.
    fn noted(&self) -> u64 {
        self.options_by(LineWeight::default(), Tilt::NONE)
    }

    /// [`Drawn::options`] with its lines of the weight `lines` and the page turned by `tilt`.
    fn options_by(&self, lines: LineWeight, tilt: Tilt) -> u64 {
        let weight = [b'W', lines.pixels, lines.finer];
        let weight = weight.get(..if lines.scaled() { 3 } else { 2 });
        let output = [b"G".as_slice(), &self.output.unwrap_or_default()].concat();
        let paints_out = [b"L".as_slice(), self.paints_out.digest()].concat();
        let [a, b, c, d] = tilt.thousandths().to_be_bytes();
        let letters: [(bool, &[u8]); 9] = [
            (self.images == ImageFilter::Off, b"I"),
            (self.profiles == ObjectProfiles::Ignored, b"P"),
            (self.opaque, b"O"),
            (self.comments, b"C"),
            (lines != LineWeight::default(), weight.unwrap_or_default()),
            (self.output.is_some(), &output),
            (self.media, b"M"),
            (!self.paints_out.is_empty(), &paints_out),
            (tilt != Tilt::NONE, &[b'T', a, b, c, d]),
        ];
        (letters.into_iter().filter(|(set, _)| *set)).fold(
            self.layers.options(),
            |value, (_, letters)| {
                let mut bytes = value.to_be_bytes().to_vec();
                bytes.extend_from_slice(letters);
                let hash = ifpdf_view_document::sha256(&bytes);
                let mut head = [0; 8];
                head.copy_from_slice(hash.get(..8).unwrap_or(&[0; 8]));
                u64::from_be_bytes(head)
            },
        )
    }
}

/// The k of a rough tile's key: the engine never takes it, so whoever asks a tile by its
/// k, 1 or the ppi's full one, gets an exact one; below every k, so that an exact tile takes a
/// rough one's place.
pub const ROUGH_K: u8 = 0;

/// A tile: the document's bytes, the options, the page, the ppi, the anti-aliasing factor the
/// engine took ([`ROUGH_K`] for a rough tile) and the tile's place on the ppi's grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TileKey {
    /// [`Document::hash`].
    pub hash: [u8; 32],
    pub options: u64,
    /// The page, from 1.
    pub page: usize,
    pub ppi: u32,
    pub k: u8,
    pub column: u32,
    pub row: u32,
}

/// The samples of one plane of a tile or of its ring, row by row. An empty plane, all of zeros, holds
/// its length alone, for a page may have 68 inks and a tile few of them. It reads as a
/// slice and is never changed in place: whoever changes samples makes them anew from a `Vec`.
#[derive(Clone)]
pub struct Samples(Held);

#[derive(Clone)]
enum Held {
    Laid(Vec<u8>),
    /// The length of an empty plane no longer than [`ZEROS`].
    Empty(usize),
    /// An empty plane longer than that, its zeros its own.
    Long(Vec<u8>),
}

/// What an empty plane reads as: as long as the longest plane of a tile, one with its ring.
static ZEROS: [u8; ((TILE_SIDE + 2 * RING) * (TILE_SIDE + 2 * RING)) as usize] =
    [0; ((TILE_SIDE + 2 * RING) * (TILE_SIDE + 2 * RING)) as usize];

impl Samples {
    /// A plane known to be empty.
    pub(crate) fn empty(length: usize) -> Samples {
        Samples(if length <= ZEROS.len() {
            Held::Empty(length)
        } else {
            Held::Long(vec![0; length])
        })
    }

    /// Whether a sample is other than 0: as found when they were made, with no look at them.
    pub fn laid(&self) -> bool {
        matches!(self.0, Held::Laid(_))
    }

    /// The bytes they take in memory.
    fn held(&self) -> usize {
        match &self.0 {
            Held::Laid(samples) | Held::Long(samples) => samples.len(),
            Held::Empty(_) => 0,
        }
    }
}

impl From<Vec<u8>> for Samples {
    /// Looks at the samples: of an empty plane the buffer is given back at once.
    fn from(samples: Vec<u8>) -> Samples {
        if laid(&samples) {
            Samples(Held::Laid(samples))
        } else {
            Samples::empty(samples.len())
        }
    }
}

impl std::ops::Deref for Samples {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match &self.0 {
            Held::Laid(samples) | Held::Long(samples) => samples,
            Held::Empty(length) => ZEROS.get(..*length).unwrap_or_default(),
        }
    }
}

impl<'a> IntoIterator for &'a Samples {
    type Item = &'a u8;
    type IntoIter = std::slice::Iter<'a, u8>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl PartialEq for Samples {
    fn eq(&self, other: &Samples) -> bool {
        self[..] == other[..]
    }
}

impl Eq for Samples {}

impl std::fmt::Debug for Samples {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self[..].fmt(f)
    }
}

/// One plate of a tile: its colorant name (the engine's text of the PDF name,
/// `ifpdf_info::name`), its CMYK equivalent (frac 0…32760, as `ifpdf_render::Plane::equivalent`),
/// its 8-bit samples, row by row, and the ink's own color ([`Plate::own`]). Made by [`Plate::new`],
/// or by [`Plate::like`] where it is another's ink: a copy by its fields would lose the color.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plate {
    pub name: String,
    pub equivalent: Option<[u16; 4]>,
    pub samples: Samples,
    own: Option<OwnColor>,
}

impl Plate {
    /// A plate of an ink without a color of its own.
    pub fn new(
        name: impl Into<String>,
        equivalent: Option<[u16; 4]>,
        samples: impl Into<Samples>,
    ) -> Plate {
        Plate {
            name: name.into(),
            equivalent,
            samples: samples.into(),
            own: None,
        }
    }

    /// The plate of the same ink with other samples.
    pub fn like(&self, samples: impl Into<Samples>) -> Plate {
        Plate {
            name: self.name.clone(),
            equivalent: self.equivalent,
            samples: samples.into(),
            own: self.own.clone(),
        }
    }

    /// The color the file gives the ink, a spot one; `None` for a process ink, and where the file
    /// gives none.
    pub fn own(&self) -> Option<&OwnColor> {
        self.own.as_ref()
    }

    /// Gives the plate its ink's own color: of a tile the engine drew, or read from the disk.
    pub(crate) fn set_own(&mut self, own: Option<OwnColor>) {
        self.own = own;
    }
}

/// How many pixels about it a tile of smoothed plates has with it ([`Ring`]): one for each pass of
/// `edge::even` a tile may take in a row, the composite's own and the two after the covering inks
/// (`light.rs`). A pass is wrong on the outermost pixels of what it is given, whose opposite
/// neighbors are cut off, and each next pass, which reads their colors, one pixel further in; so
/// after three the tile itself is exact. The width is in the disk's layout: another one takes a new
/// [`crate::TILE_FORMAT`].
pub(crate) const RING: u32 = 3;

/// The samples about a tile of k 2 or more, from the tile's own engine call: with them an edge at
/// the tile's border has its opposite neighbors, and the tile's
/// picture is of that tile alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ring {
    /// The tile's region with [`RING`] pixels more on each side, within the raster.
    pub region: Region,
    /// For each plate, in the plates' order, the samples of that region outside the tile, row by
    /// row.
    pub samples: Vec<Samples>,
}

impl Ring {
    /// The ring of the tile at `tile` of a raster: `samples` gives those of each of the `plates` in
    /// turn, by their number. `None` where it gives none, and about a tile that is the whole page.
    pub(crate) fn read(
        tile: Region,
        raster: (u32, u32),
        plates: usize,
        mut samples: impl FnMut(usize) -> Option<Samples>,
    ) -> Option<Ring> {
        let region = grown(tile, RING, raster);
        let pixels = outside(region, tile).map(|(_, length)| length).sum();
        let samples = (0..plates)
            .map(|_| samples(pixels))
            .collect::<Option<_>>()?;
        (region != tile).then_some(Ring { region, samples })
    }

    /// The ring of the tile at `tile` of a raster out of the planes of `drawn`, which holds it;
    /// `laid` tells of each whether it has a sample in all of `drawn`.
    pub(crate) fn cut(
        tile: Region,
        raster: (u32, u32),
        drawn: Region,
        planes: &[Plane],
        laid: &[bool],
    ) -> Option<Ring> {
        let region = grown(tile, RING, raster);
        let (width, stride) = (region.width as usize, drawn.width as usize);
        let first = (region.y - drawn.y) as usize * stride + (region.x - drawn.x) as usize;
        let mut planes = planes.iter().zip(laid);
        Ring::read(tile, raster, planes.len(), |pixels| {
            let ((_, _, samples), laid) = planes.next()?;
            if !laid {
                return Some(Samples::empty(pixels));
            }
            let mut cut = Vec::with_capacity(pixels);
            for (at, length) in outside(region, tile) {
                let from = first + at / width * stride + at % width;
                cut.extend_from_slice(samples.get(from..from + length)?);
            }
            Some(cut.into())
        })
    }
}

/// The runs of `whole` outside `tile`, which it holds, row by row: the place of each among the
/// samples of `whole`, and its length.
fn outside(whole: Region, tile: Region) -> impl Iterator<Item = (usize, usize)> {
    let width = whole.width as usize;
    let left = (tile.x - whole.x) as usize;
    let right = left + tile.width as usize;
    let rows = tile.y - whole.y..tile.y - whole.y + tile.height;
    let runs = (0..whole.height).flat_map(move |y| {
        let row = y as usize * width;
        if rows.contains(&y) {
            [(row, left), (row + right, width - right)]
        } else {
            [(row, width), (row, 0)]
        }
    });
    runs.filter(|(_, length)| *length > 0)
}

/// The plates of one tile: every plate of the page in the region, from one engine call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tile {
    pub key: TileKey,
    /// The rectangle of the page raster at the key's ppi the plates cover.
    pub region: Region,
    pub plates: Vec<Plate>,
    /// How much of each pixel its line covers, on a page of lines alone.
    pub lines: Option<Lines>,
    /// The samples about it, for the edges at its border; `None` at k 1, in a rough tile, in one
    /// made of others and in one that is the whole page. A tile has a ring or lines, never both.
    pub ring: Option<Ring>,
    /// The plates are the same by the file's own profile and by any given one.
    /// The colors of the inks are not: a tile goes to
    /// another profile only with those of the inks there ([`lookup`]). False is always safe.
    pub free: bool,
}

impl Tile {
    /// The bytes held: of the samples, the lines' and the ring's among them, and of a plate without
    /// a sample its record, or a cache full of white tiles would have no bound. The own colors of the inks are
    /// not counted, as their names are not: 1.5 KB each, shared by the tiles of a call.
    pub fn bytes(&self) -> u64 {
        let plates = self.plates.iter().map(|plate| match plate.samples.held() {
            0 => size_of::<Plate>() + plate.name.len(),
            held => held,
        });
        let ring = (self.ring.iter()).flat_map(|ring| ring.samples.iter().map(Samples::held));
        let lines = (self.lines.iter()).flat_map(|of| [of.share.len(), of.ground.len()]);
        plates
            .chain(lines)
            .chain(ring)
            .map(|bytes| u64::try_from(bytes).unwrap_or(u64::MAX))
            .fold(0, u64::saturating_add)
    }

    /// The bytes of the samples as they are read, those of the empty planes too: the work ahead shares
    /// out the disk by them, as by [`Tile::planes`], and `finer` bounds what it gives to read.
    pub(crate) fn full_bytes(&self) -> u64 {
        let plates = self.plates.iter().map(|plate| plate.samples.len());
        let ring = (self.ring.iter()).flat_map(|ring| ring.samples.iter().map(|of| of.len()));
        let lines = (self.lines.iter()).flat_map(|of| [of.share.len(), of.ground.len()]);
        plates.chain(ring).chain(lines).map(|of| of as u64).sum()
    }

    /// The ground's sample of the plate `name`; 0 in a tile without lines or without the plate.
    pub(crate) fn ground(&self, name: &str) -> u8 {
        let of = self.lines.as_ref().map_or(&[][..], |lines| &lines.ground);
        let mut plates = self.plates.iter().zip(of);
        let found = plates.find(|(plate, _)| plate.name == name);
        found.map_or(0, |(_, value)| *value)
    }

    /// How many bytes a pixel has: the plates, and the share of the lines.
    pub fn planes(&self) -> usize {
        self.plates.len() + usize::from(self.lines.is_some())
    }

    /// The tile with its ring as one tile of the ring's region: what it is composed as before the
    /// crop ([`crate::Composite::crop`]). Of the plates those `shown` that have a sample there: the
    /// others change no color, and a page may have 68. `None` without a ring.
    pub fn with_ring(&self, shown: &ShownInks) -> Option<Tile> {
        let ring = self.ring.as_ref()?;
        let (stride, width) = (ring.region.width as usize, self.region.width as usize);
        let first = (self.region.y - ring.region.y) as usize * stride
            + (self.region.x - ring.region.x) as usize;
        let mut plates = Vec::new();
        for (plate, about) in self.plates.iter().zip(&ring.samples) {
            let is_shown = shown.inks.iter().any(|ink| ink.name == plate.name);
            if !is_shown || !(plate.samples.laid() || about.laid()) {
                continue;
            }
            let mut samples = vec![0; stride * ring.region.height as usize];
            let mut rest = &about[..];
            for (at, length) in outside(ring.region, self.region) {
                let (run, after) = rest.split_at_checked(length)?;
                samples.get_mut(at..at + length)?.copy_from_slice(run);
                rest = after;
            }
            for (y, row) in plate.samples.chunks_exact(width.max(1)).enumerate() {
                let at = first + y * stride;
                samples.get_mut(at..at + width)?.copy_from_slice(row);
            }
            plates.push(plate.like(samples));
        }
        Some(Tile {
            key: self.key,
            region: ring.region,
            plates,
            lines: None,
            ring: None,
            free: false,
        })
    }

    /// The tile's inks: its plates without samples.
    fn inks(&self) -> Arc<[Plate]> {
        let inks = self.plates.iter();
        inks.map(|plate| plate.like(Samples::empty(0))).collect()
    }

    /// The free tile under `options`, which differ by the profile alone, with the colors of `inks`, the
    /// page's there. `None` where the inks are not the same ones.
    fn taken_over(self, options: u64, inks: &[Plate]) -> Option<Tile> {
        let names = inks.iter().map(|ink| &ink.name);
        if !names.eq(self.plates.iter().map(|plate| &plate.name)) {
            return None;
        }
        let plates = inks.iter().zip(self.plates);
        Some(Tile {
            key: TileKey {
                options,
                ..self.key
            },
            plates: plates.map(|(ink, plate)| ink.like(plate.samples)).collect(),
            ..self
        })
    }

    /// The plate of the colorant `name`.
    pub fn plate(&self, name: &str) -> Option<&Plate> {
        self.plates.iter().find(|plate| plate.name == name)
    }
}

/// What to fetch: a region of the raster of a page at `ppi`, anti-aliased with k up to `max_k`,
/// with the store of the document and the cancel flag of the job that runs it.
#[derive(Clone, Debug)]
pub struct PlatesRequest {
    /// The page, from 1.
    pub page: usize,
    pub ppi: u32,
    /// The rectangle of the page raster at `ppi`; [`fetch`] widens it to the tile grid.
    pub region: Region,
    pub max_k: u8,
    pub kept: Option<Kept>,
    pub cancel: Cancel,
    /// How the page is drawn: its layers and the filter of its images.
    pub drawn: Drawn,
    /// The call's spot ceiling: the page's spot planes by the census
    /// (`FileInfo::spot_planes`), `None` for the engine's own. It changes no output, so it
    /// enters no key of View's.
    pub spots: Option<usize>,
    /// The smoothing ceiling of the window that asks: the
    /// `max_k` of its full pass, 1, 2 or 4. A request below it is quick ([`Self::quick`]); a
    /// full one finds its tiles through the ppi's k under this ceiling.
    pub ceiling: u8,
    /// The first picture alone: one sample a pixel that may miss fine details, sooner
    /// than the exact one. Its tiles are kept in memory only, at [`ROUGH_K`], its notes dropped;
    /// the exact tiles are asked after it. Only with `max_k` 1.
    pub rough: bool,
}

impl PlatesRequest {
    /// Whether the request is a quick pass: `max_k` below its ceiling, or a rough one
    /// under any ceiling. A quick request keys its tiles by k 1, a rough one by
    /// [`ROUGH_K`], and never writes them to disk.
    pub fn quick(&self) -> bool {
        self.rough || self.max_k < self.ceiling
    }

    /// The key of the k of the request's ppi under its ceiling.
    fn ppi_key(&self, hash: [u8; 32]) -> PpiKey {
        (
            hash,
            self.drawn.options(),
            self.page,
            self.ppi,
            self.ceiling,
        )
    }

    /// Whose tiles the readers are asked for.
    fn of(&self, hash: [u8; 32]) -> Of {
        Of {
            ppi: self.ppi_key(hash),
            quick: self.quick(),
        }
    }
}

/// The cache's counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheStats {
    pub tiles: usize,
    pub bytes: u64,
    /// The bytes of the tiles a window holds.
    pub pinned: u64,
    pub bound: u64,
}

/// A ppi of a page of a document under options and a smoothing ceiling: the key of its k.
///
pub(crate) type PpiKey = ([u8; 32], u64, usize, u32, u8);

struct Entry {
    tile: Arc<Tile>,
    bytes: u64,
    used: u64,
}

/// A page of a document under options.
type PageKey = ([u8; 32], u64, usize);

struct Inner {
    tiles: HashMap<TileKey, Entry>,
    /// The keys of `tiles` by their use time, the least recently used first: each use has a time of
    /// its own.
    ///
    order: BTreeMap<u64, TileKey>,
    /// Every tile a caller may hold: those handed out since [`TileCache::stats`] last looked and
    /// those it found held then. Any other is held by the cache alone.
    out: HashSet<TileKey>,
    /// The documents closed and not opened again ([`TileCache::forget`]).
    closed: HashSet<[u8; 32]>,
    /// The documents whose tiles stay in memory alone ([`TileCache::keep_from_store`]).
    unstored: HashSet<[u8; 32]>,
    ks: HashMap<PpiKey, u8>,
    /// The greatest ppi ever put of a page ([`TileCache::finest`]).
    finest: HashMap<PageKey, u32>,
    bytes: u64,
    bound: u64,
    clock: u64,
}

/// The engine's notes of the pages drawn so far, by page key:
/// the union of every call's and of every tile read from disk, never evicted.
#[derive(Default)]
struct Notes {
    pages: HashMap<PageKey, Arc<PageNotes>>,
    /// As `Inner`'s, under this lock.
    closed: HashSet<[u8; 32]>,
    /// Counts the sets that gained a note ([`TileCache::notes_changes`]).
    changes: u64,
    /// The given profiles a document was asked under since it was opened, by its hash: each with
    /// whether it is of the picture alone, so its plates are the file's.
    outputs: HashMap<[u8; 32], Vec<([u8; 32], bool)>>,
    /// The inks of a page, plates without samples, as the first tile put under its key has them: the
    /// colors of a spot one are by the profile in force.
    inks: HashMap<PageKey, Arc<[Plate]>>,
}

/// A document under another profile than a request's ([`TileCache::others`]).
struct Other {
    /// The options of its tiles, and their k of the request's ppi.
    options: u64,
    k: u8,
    /// Its plates are made by the same profile as the request's: each tile serves both.
    same_plates: bool,
}

/// The memory cache of tiles, one per process; a clone shares it.
#[derive(Clone)]
pub struct TileCache {
    inner: Arc<Mutex<Inner>>,
    notes: Arc<Mutex<Notes>>,
    store: Option<TileStore>,
    /// What reads next to the files, while the engine draws.
    pub(crate) readers: Readers,
}

/// A cache as its readers hold it: it does not keep the cache, nor its store.
pub(crate) struct FarCache {
    inner: Weak<Mutex<Inner>>,
    notes: Weak<Mutex<Notes>>,
    store: Option<FarStore>,
    readers: Readers,
}

impl FarCache {
    /// The cache while it is there.
    pub fn near(&self) -> Option<TileCache> {
        Some(TileCache {
            inner: self.inner.upgrade()?,
            notes: self.notes.upgrade()?,
            store: Some(self.store.as_ref()?.near()?),
            readers: self.readers.clone(),
        })
    }
}

impl std::fmt::Debug for TileCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("TileCache").field(&self.stats()).finish()
    }
}

impl TileCache {
    /// A cache of at most `bytes` of tiles no window holds, over `store` when given.
    pub fn new(bytes: u64, store: Option<TileStore>) -> TileCache {
        TileCache {
            inner: Arc::new(Mutex::new(Inner {
                tiles: HashMap::new(),
                order: BTreeMap::new(),
                out: HashSet::new(),
                closed: HashSet::new(),
                unstored: HashSet::new(),
                ks: HashMap::new(),
                finest: HashMap::new(),
                bytes: 0,
                bound: bytes,
                clock: 0,
            })),
            notes: Arc::default(),
            store,
            readers: Readers::default(),
        }
    }

    pub(crate) fn far(&self) -> FarCache {
        FarCache {
            inner: Arc::downgrade(&self.inner),
            notes: Arc::downgrade(&self.notes),
            store: self.store.as_ref().map(TileStore::far),
            readers: self.readers.clone(),
        }
    }

    fn notes_lock(&self) -> MutexGuard<'_, Notes> {
        self.notes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Merges `notes` into the set of a page key and gives the set now: the
    /// notes a tile of that key is written with.
    pub(crate) fn merge_notes(&self, key: PageKey, notes: &PageNotes) -> Arc<PageNotes> {
        let mut map = self.notes_lock();
        if map.closed.contains(&key.0) {
            return Arc::new(notes.clone());
        }
        let known = map.pages.contains_key(&key);
        let set = map.pages.entry(key).or_default();
        // The contract's common case, the same notes again: one comparison, no copy.
        if known && **set == *notes {
            return Arc::clone(set);
        }
        let mut merged = PageNotes::clone(set);
        let gained = merged.union(notes);
        if gained {
            *set = Arc::new(merged);
        }
        let set = Arc::clone(set);
        if gained || !known {
            map.changes += 1;
        }
        set
    }

    /// Keeps that `document` is asked under the given profile `output`, its own.
    fn asked_under(&self, document: &Document, output: Option<[u8; 32]>) {
        let Some(output) = output else {
            return;
        };
        let hash = document.hash();
        let output = (output, picture_alone(document).is_some());
        let mut notes = self.notes_lock();
        if notes.closed.contains(&hash) {
            return;
        }
        let known = notes.outputs.entry(hash).or_default();
        if !known.contains(&output) {
            known.push(output);
        }
    }

    /// The `document` of `request` under the other profiles it was asked under, its own first: each
    /// with its k of the request's ppi, 1 for a `quick` request. Those without a k there have no tile.
    fn others(&self, document: &Document, request: &PlatesRequest, quick: bool) -> Vec<Other> {
        let hash = document.hash();
        (self.under_others(document, request).into_iter())
            .filter_map(|under| {
                let options = under.options;
                let ppi_key = (hash, options, request.page, request.ppi, request.ceiling);
                let k = if quick { Some(1) } else { self.ppi_k(ppi_key) };
                Some(Other {
                    options,
                    k: k?,
                    same_plates: under.same_plates,
                })
            })
            .collect()
    }

    /// The `document` of `request` under those other profiles, whatever there is of its tiles. By whose
    /// plates the request itself is, the document tells: it may be the first ask under its profile,
    /// which the cache does not know yet.
    fn under_others(&self, document: &Document, request: &PlatesRequest) -> Vec<Under> {
        let by_files = request.drawn.output.is_none() || picture_alone(document).is_some();
        let given = self.notes_lock().outputs.get(&document.hash()).cloned();
        let given = given.unwrap_or_default().into_iter();
        let given = given.map(|(output, alone)| (Some(output), alone));
        (std::iter::once((None, true)).chain(given))
            .filter(|(output, _)| *output != request.drawn.output)
            .map(|(output, of_files)| {
                let drawn = Drawn {
                    output,
                    ..request.drawn.clone()
                };
                Under {
                    options: drawn.options(),
                    noted: drawn.noted(),
                    same_plates: by_files && of_files,
                }
            })
            .collect()
    }

    /// What the readers are asked for by `request`, on a raster of `raster` pixels.
    fn shape(&self, document: &Document, request: &PlatesRequest, raster: (u32, u32)) -> Shape {
        Shape {
            of: request.of(document.hash()),
            noted: request.drawn.noted(),
            raster,
            others: self.under_others(document, request),
        }
    }

    /// Counts a tile read next to a file ([`TileStore::reads`]).
    pub(crate) fn counts_beside(&self) {
        if let Some(store) = &self.store {
            store.count_read();
        }
    }

    /// Takes in a `tile` read next to a file under another profile, free or of the same plates, whose
    /// `notes` are kept under the options `noted`: under the asked options where its inks' colors do not
    /// depend on the profile, or are known there, and gives it; else under its own, where [`take_over`]
    /// finds it at the next look-up.
    pub(crate) fn take_beside(
        &self,
        shape: &Shape,
        tile: Tile,
        (notes, noted): (&PageNotes, u64),
    ) -> Option<Arc<Tile>> {
        let (hash, options, page, ppi, ceiling) = shape.of.ppi;
        let (from, k) = (tile.key.options, tile.key.k);
        let inks = self.notes_lock().inks.get(&(hash, options, page)).cloned();
        let spots = tile.plates.iter().any(|plate| !crate::process(plate));
        let known = !spots || inks.is_some();
        if known && (shape.of.quick || self.set_ppi_k(shape.of.ppi, k) == k) {
            let inks = inks.unwrap_or_else(|| tile.inks());
            let tile = tile.taken_over(options, &inks)?;
            self.merge_notes((hash, shape.noted, page), notes);
            return Some(self.put(tile));
        }
        self.merge_notes((hash, noted, page), notes);
        if !shape.of.quick {
            self.set_ppi_k((hash, from, page, ppi, ceiling), k);
        }
        self.put(tile);
        None
    }

    /// Keeps the inks of the page of `tile`, where none are known.
    fn keep_inks(&self, tile: &Tile) {
        let key = (tile.key.hash, tile.key.options, tile.key.page);
        let mut notes = self.notes_lock();
        if !notes.closed.contains(&key.0) && !notes.inks.contains_key(&key) {
            notes.inks.insert(key, tile.inks());
        }
    }

    /// The engine's notes of a page of a document under the options of `drawn` but the weight of its
    /// lines ([`Drawn::noted`]), known once a tile of it was drawn or read from disk; `None` before.
    ///
    pub fn notes(&self, document: &Document, page: usize, drawn: &Drawn) -> Option<Arc<PageNotes>> {
        let key = (document.hash(), drawn.noted(), page);
        self.notes_lock().pages.get(&key).cloned()
    }

    /// The notes of every known page of a document under the options of `drawn`, by page.
    pub fn drawn_notes(&self, document: &Document, drawn: &Drawn) -> Vec<(usize, Arc<PageNotes>)> {
        let (hash, options) = (document.hash(), drawn.noted());
        let mut pages: Vec<(usize, Arc<PageNotes>)> = (self.notes_lock().pages.iter())
            .filter(|((of, with, _), _)| (*of, *with) == (hash, options))
            .map(|((_, _, page), notes)| (*page, Arc::clone(notes)))
            .collect();
        pages.sort_unstable_by_key(|(page, _)| *page);
        pages
    }

    /// How many times a page's set gained a note or became known since the cache was made: a
    /// change tells the panels to read the notes again.
    pub fn notes_changes(&self) -> u64 {
        self.notes_lock().changes
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The cache a page drawn so has its tiles in: of a turned one memory alone ([`Drawn::tilt`]).
    pub(crate) fn of(&self, drawn: &Drawn) -> Cow<'_, TileCache> {
        if drawn.tilt == Tilt::NONE {
            return Cow::Borrowed(self);
        }
        Cow::Owned(TileCache {
            store: None,
            ..self.clone()
        })
    }

    /// The disk store behind the cache.
    pub fn store(&self) -> Option<&TileStore> {
        self.store.as_ref()
    }

    /// The disk store where it takes the tiles of the document `hash` now ([`TileStore::takes`]).
    pub fn taking(&self, hash: &[u8; 32]) -> Option<&TileStore> {
        (self.store.as_ref())
            .filter(|store| store.takes(hash) && !self.lock().unstored.contains(hash))
    }

    /// Keeps the tiles of the document `hash` in memory alone: one described by a person's answer,
    /// which lives as long as the document is open, so nobody would find them later.
    pub fn keep_from_store(&self, hash: &[u8; 32]) {
        self.lock().unstored.insert(*hash);
    }

    /// The tile of `key`, now the most recently used.
    pub fn get(&self, key: &TileKey) -> Option<Arc<Tile>> {
        let mut guard = self.lock();
        let inner = &mut *guard;
        let entry = inner.tiles.get_mut(key)?;
        inner.clock += 1;
        inner.order.remove(&entry.used);
        inner.order.insert(inner.clock, *key);
        inner.out.insert(*key);
        entry.used = inner.clock;
        Some(Arc::clone(&entry.tile))
    }

    /// Whether the tile of `key` is in memory, its recency left as it is: a readout's check
    /// keeps no tile from eviction.
    pub fn contains(&self, key: &TileKey) -> bool {
        self.lock().tiles.contains_key(key)
    }

    /// The greatest ppi a tile of the page was ever put at, or is held at k 1 in the disk store:
    /// whether there may be finer ones than a ppi's, for the
    /// cost of one look. After an eviction it may be of a tile let go.
    pub fn finest(&self, document: &Document, page: usize, drawn: &Drawn) -> Option<u32> {
        let key = (document.hash(), drawn.options(), page);
        let memory = self.lock().finest.get(&key).copied();
        let disk = (self.of(drawn).store.as_ref()).and_then(|store| store.finest_k1(key));
        memory.max(disk)
    }

    /// The tiles in memory of a page finer than `ppi`, up to `last`, each with the count of its
    /// planes (the plates, and the share of the lines), their recency left as it is; the `rough` ones too when asked. It goes over the whole cache: never on the interface
    /// thread.
    pub(crate) fn finer_than(
        &self,
        (hash, options, page): PageKey,
        ppi: u32,
        last: u64,
        rough: bool,
    ) -> Vec<(TileKey, usize)> {
        let of = |key: &TileKey| {
            (key.hash, key.options, key.page) == (hash, options, page)
                && key.ppi > ppi
                && u64::from(key.ppi) <= last
                && (rough || key.k != ROUGH_K)
        };
        let inner = self.lock();
        let tiles = inner.tiles.iter().filter(|(key, _)| of(key));
        tiles
            .map(|(key, entry)| (*key, entry.tile.planes()))
            .collect()
    }

    /// The tile of `key`, its recency left as it is.
    pub(crate) fn peek(&self, key: &TileKey) -> Option<Arc<Tile>> {
        let mut inner = self.lock();
        let tile = inner.tiles.get(key).map(|entry| Arc::clone(&entry.tile))?;
        inner.out.insert(*key);
        Some(tile)
    }

    /// Puts `tile`, the most recently used, then evicts the least recently used tiles no window
    /// holds until the bytes are within the bound or none such is left. The returned `Arc` holds
    /// the tile. A tile of a closed document is its caller's alone ([`TileCache::forget`]).
    pub fn put(&self, tile: Tile) -> Arc<Tile> {
        let bytes = tile.bytes();
        let key = tile.key;
        let tile = Arc::new(tile);
        let mut guard = self.lock();
        let inner = &mut *guard;
        if inner.closed.contains(&key.hash) {
            return tile;
        }
        inner.clock += 1;
        let finest = inner
            .finest
            .entry((key.hash, key.options, key.page))
            .or_default();
        *finest = key.ppi.max(*finest);
        let entry = Entry {
            tile: Arc::clone(&tile),
            bytes,
            used: inner.clock,
        };
        inner.order.insert(inner.clock, key);
        inner.out.insert(key);
        if let Some(old) = inner.tiles.insert(key, entry) {
            inner.order.remove(&old.used);
            inner.bytes = inner.bytes.saturating_sub(old.bytes);
        }
        inner.bytes = inner.bytes.saturating_add(bytes);
        let gone = evict(inner, inner.bound);
        drop(guard);
        let_go(gone);
        self.keep_inks(&tile);
        tile
    }

    /// Sets the bound of the tiles no window holds and evicts down to it at once.
    ///
    pub fn set_bound(&self, bytes: u64) {
        let_go(self.set_bound_later(bytes).0);
    }

    /// Sets the bound of the tiles no window holds and returns the evicted tiles for the caller
    /// to drop.
    pub fn set_bound_later(&self, bytes: u64) -> Dropped {
        let mut inner = self.lock();
        inner.bound = bytes;
        Dropped(evict(&mut inner, bytes))
    }

    /// Evicts down to `bytes` once, the bound left as it is.
    ///
    pub fn shrink(&self, bytes: u64) {
        let_go(self.shrink_later(bytes).0);
    }

    /// Evicts down to `bytes` once and returns the evicted tiles for the caller to drop.
    ///
    pub fn shrink_later(&self, bytes: u64) -> Dropped {
        Dropped(evict(&mut self.lock(), bytes))
    }

    /// The bound now: one look, where [`TileCache::stats`] goes over the tiles handed out.
    pub fn bound(&self) -> u64 {
        self.lock().bound
    }

    /// Drops every tile no window holds.
    ///
    pub fn trim(&self) {
        let_go(self.trim_later().0);
    }

    /// Removes every tile no window holds and returns them for the caller to drop.
    pub fn trim_later(&self) -> Dropped {
        self.shrink_later(0)
    }

    /// The document of `hash` is open: its tiles are kept (again, [`TileCache::forget`]).
    pub fn admit(&self, hash: &[u8; 32]) {
        self.lock().closed.remove(hash);
        self.notes_lock().closed.remove(hash);
    }

    /// Drops everything of the document of `hash`, whose last window closed: its tiles,
    /// the held ones freed by their holders, and what is known of its pages. A draw still in
    /// flight then keeps what it draws to itself, until [`TileCache::admit`]. The disk store's
    /// files stay.
    pub fn forget(&self, hash: &[u8; 32]) {
        let_go(self.forget_later(hash).0);
    }

    /// Removes everything of the document of `hash` from the cache and returns its tiles for the
    /// caller to drop.
    pub fn forget_later(&self, hash: &[u8; 32]) -> Dropped {
        let mut guard = self.lock();
        let inner = &mut *guard;
        inner.closed.insert(*hash);
        inner.ks.retain(|key, _| key.0 != *hash);
        inner.finest.retain(|key, _| key.0 != *hash);
        inner.out.retain(|key| key.hash != *hash);
        let (tiles, bytes) = (&mut inner.tiles, &mut inner.bytes);
        let mut gone = Vec::new();
        inner.order.retain(|_, key| {
            if key.hash != *hash {
                return true;
            }
            if let Some(entry) = tiles.remove(key) {
                *bytes = bytes.saturating_sub(entry.bytes);
                gone.push(entry.tile);
            }
            false
        });
        drop(guard);
        let mut notes = self.notes_lock();
        notes.closed.insert(*hash);
        notes.pages.retain(|key, _| key.0 != *hash);
        notes.outputs.remove(hash);
        notes.inks.retain(|key, _| key.0 != *hash);
        drop(notes);
        self.readers.forget(hash);
        Dropped(gone)
    }

    /// The counts now.
    pub fn stats(&self) -> CacheStats {
        let mut guard = self.lock();
        let inner = &mut *guard;
        let (tiles, mut pinned) = (&inner.tiles, 0u64);
        inner.out.retain(|key| {
            let held = tiles.get(key).filter(|entry| held(entry));
            pinned = pinned.saturating_add(held.map_or(0, |entry| entry.bytes));
            held.is_some()
        });
        CacheStats {
            tiles: inner.tiles.len(),
            bytes: inner.bytes,
            pinned,
            bound: inner.bound,
        }
    }

    /// The k of a ppi under a ceiling: 1 under ceiling 1, which keeps no record;
    /// else memory's, else the record in the system's folder (then kept in memory). Nobody waits
    /// here for a record next to a file: only the readers fetch one.
    fn ppi_k(&self, key: PpiKey) -> Option<u8> {
        let (hash, options, page, ppi, ceiling) = key;
        if ceiling <= 1 {
            return Some(1);
        }
        if let Some(k) = self.lock().ks.get(&key) {
            return Some(*k);
        }
        let k = self
            .store
            .as_ref()?
            .ppi_k(&hash, options, page, ppi, ceiling)?;
        Some(self.keep_k(key, k))
    }

    /// The k of a ppi under a ceiling as memory knows it, with no disk read: 1
    /// under ceiling 1.
    pub(crate) fn memory_k(&self, key: PpiKey) -> Option<u8> {
        if key.4 <= 1 {
            return Some(1);
        }
        self.lock().ks.get(&key).copied()
    }

    /// Records the k of a ppi under a ceiling the first time; ceiling 1 records none (its k
    /// is 1).
    fn set_ppi_k(&self, key: PpiKey, k: u8) -> u8 {
        if key.4 <= 1 {
            return 1;
        }
        self.keep_k(key, k)
    }

    /// Keeps the k of a ppi the first time, of a closed document none.
    pub(crate) fn keep_k(&self, key: PpiKey, k: u8) -> u8 {
        let mut inner = self.lock();
        if inner.closed.contains(&key.0) {
            return k;
        }
        *inner.ks.entry(key).or_insert(k)
    }
}

/// Whether anyone but the cache holds the tile.
fn held(entry: &Entry) -> bool {
    Arc::strong_count(&entry.tile) > 1
}

/// Removes the least recently used tiles no one holds until the bytes are within `bound`, and
/// gives them: freed by [`let_go`], outside the cache's lock.
fn evict(inner: &mut Inner, bound: u64) -> Vec<Arc<Tile>> {
    let mut over = inner.bytes.saturating_sub(bound);
    let mut victims = Vec::new();
    for (used, key) in &inner.order {
        if over == 0 {
            break;
        }
        if let Some(entry) = inner.tiles.get(key).filter(|entry| !held(entry)) {
            over = over.saturating_sub(entry.bytes);
            victims.push((*used, *key));
        }
    }
    let mut gone = Vec::with_capacity(victims.len());
    for (used, key) in victims {
        inner.order.remove(&used);
        if let Some(entry) = inner.tiles.remove(&key) {
            inner.bytes = inner.bytes.saturating_sub(entry.bytes);
            gone.push(entry.tile);
        }
    }
    gone
}

/// The most tiles freed on the caller's thread: 64 MB of four plates.
pub const FREED_AT_ONCE: usize = 256;

/// Tiles removed from a [`TileCache`] for the caller to drop.
#[derive(Default)]
pub struct Dropped(Vec<Arc<Tile>>);

impl Dropped {
    /// Whether no tiles were removed.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// How many tiles were removed.
    pub fn len(&self) -> usize {
        self.0.len()
    }
}

/// Frees the tiles the cache let go of; many, on a thread of their own: the interface asks for
/// some of these, and freeing 64 GB takes about half a second.
fn let_go(tiles: Vec<Arc<Tile>>) {
    if tiles.len() > FREED_AT_ONCE {
        // Where no thread starts, the tiles are freed here with the closure.
        let freed = std::thread::Builder::new().name("tiles freed".to_string());
        freed.spawn(move || drop(tiles)).ok();
    }
}

/// The region of the tile at `column`, `row` of a raster of `raster` pixels.
pub fn tile_region(column: u32, row: u32, raster: (u32, u32)) -> Region {
    let x = column.saturating_mul(TILE_SIDE);
    let y = row.saturating_mul(TILE_SIDE);
    Region {
        x,
        y,
        width: TILE_SIDE.min(raster.0.saturating_sub(x)),
        height: TILE_SIDE.min(raster.1.saturating_sub(y)),
    }
}

/// The tiles, as (column, row), of a raster of `raster` pixels that meet `region`, row by row;
/// a region outside the raster is refused (`draw.region`).
pub fn tile_cells(region: Region, raster: (u32, u32)) -> Result<Vec<(u32, u32)>, DrawError> {
    let right = region.x.saturating_add(region.width).min(raster.0);
    let bottom = region.y.saturating_add(region.height).min(raster.1);
    if region.x >= right || region.y >= bottom {
        return Err(refused(
            "draw.region",
            format!("the region {region:?} is outside the raster {raster:?}"),
        ));
    }
    let columns = region.x / TILE_SIDE..=(right - 1) / TILE_SIDE;
    let rows = region.y / TILE_SIDE..=(bottom - 1) / TILE_SIDE;
    Ok(rows
        .flat_map(|row| columns.clone().map(move |column| (column, row)))
        .collect())
}

/// The bounding box of the tiles `cells` of a raster of `raster` pixels.
fn bounds(cells: &[(u32, u32)], raster: (u32, u32)) -> Option<Region> {
    let left = cells.iter().map(|(column, _)| *column).min()?;
    let right = cells.iter().map(|(column, _)| *column).max()?;
    let top = cells.iter().map(|(_, row)| *row).min()?;
    let bottom = cells.iter().map(|(_, row)| *row).max()?;
    let first = tile_region(left, top, raster);
    let last = tile_region(right, bottom, raster);
    Some(Region {
        x: first.x,
        y: first.y,
        width: last.x + last.width - first.x,
        height: last.y + last.height - first.y,
    })
}

/// The pixels of a ground: the whole page at a coarse ppi,
/// drawn under the tiles not yet in.
pub const GROUND_PIXELS: u64 = 1 << 20;
/// The longest side of a ground in pixels: a page longer than 64:1 stays within the atlas.
pub const GROUND_SIDE: u32 = 8192;

/// The largest ppi, at least 1, whose ground has at most [`GROUND_PIXELS`] pixels and sides of at
/// most [`GROUND_SIDE`]: the page's raster, or with a `repeat` of it the field, three frames
/// by three, or one across an axis that does not repeat.
/// From ⌊72 · √(`GROUND_PIXELS` / (w · h))⌋ of its sides in points, stepped down while the raster
/// exceeds either bound. On the calling thread, once per page and repeat.
pub fn ground_ppi(
    render: &dyn Render,
    document: &Document,
    page: usize,
    repeat: Option<&Repeat>,
) -> Result<u32, DrawError> {
    let size = render.size(document, page)?;
    let [width, height] = repeat.map_or(size, |repeat| {
        let [left, top, right, bottom] = repeat.frame;
        let copies = repeat
            .repeats
            .map(|repeats| if repeats { 3.0 } else { 1.0 });
        [copies[0] * (right - left), copies[1] * (bottom - top)]
    });
    let start = 72.0 * (GROUND_PIXELS as f64 / (width * height)).sqrt();
    // No side over its bound: a long thin frame would be stepped down to it for long.
    let start = match repeat {
        Some(_) => start.min(72.0 * f64::from(GROUND_SIDE) / width.max(height)),
        None => start,
    };
    let mut ppi = if start.is_finite() {
        start.floor().clamp(1.0, f64::from(u32::MAX)) as u32
    } else {
        1
    };
    while ppi > 1 {
        let sheet = render.raster(document, page, ppi)?;
        let field = repeat.and_then(|repeat| Field::repeat(sheet, size, repeat, ppi));
        let (w, h) = field.map_or(sheet, |field| field.raster);
        if u64::from(w) * u64::from(h) <= GROUND_PIXELS && w.max(h) <= GROUND_SIDE {
            break;
        }
        ppi -= 1;
    }
    Ok(ppi)
}

/// Whether the `cell`'s square, its full side, meets the `visible` region.
fn meets((column, row): (u32, u32), visible: Region) -> bool {
    let side = i64::from(TILE_SIDE);
    let (x, y) = (i64::from(column) * side, i64::from(row) * side);
    x < i64::from(visible.x) + i64::from(visible.width)
        && x + side > i64::from(visible.x)
        && y < i64::from(visible.y) + i64::from(visible.height)
        && y + side > i64::from(visible.y)
}

/// The squared distance from the center of the square of `side` pixels at `column` and `row` of
/// its grid to the `visible` region's center, in doubled coordinates, which keep the centers whole.
fn distance((column, row): (u32, u32), side: i64, visible: Region) -> i64 {
    let off = |at: u32, start: u32, length: u32| {
        2 * i64::from(at) * side + side - (2 * i64::from(start) + i64::from(length))
    };
    let dx = off(column, visible.x, visible.width);
    let dy = off(row, visible.y, visible.height);
    dx * dx + dy * dy
}

/// The cells `cells` center-out from `visible`: those meeting the visible region first, then
/// the others; each group by the squared distance from the cell's center to the visible
/// region's center (raster pixels, the cell's full side), ties by row, then column.
pub fn center_out(cells: &[(u32, u32)], visible: Region) -> Vec<(u32, u32)> {
    let mut ordered = cells.to_vec();
    ordered.sort_by_key(|&cell| {
        let far = distance(cell, i64::from(TILE_SIDE), visible);
        (!meets(cell, visible), far, cell.1, cell.0)
    });
    ordered
}

/// The cells `cells` grouped by blocks of `side` pixels,
/// the blocks center-out from `visible`: those with
/// a cell of `cells` that meets it first (a block's square may meet it while only cells of the
/// margin are asked of it), then by the block's distance as [`center_out`] orders cells; each
/// block's cells center-out. A block of [`TILE_SIDE`] is one cell.
pub fn blocks(cells: &[(u32, u32)], visible: Region, side: u32) -> Vec<Vec<(u32, u32)>> {
    let per = (side / TILE_SIDE).max(1);
    let mut grouped: HashMap<(u32, u32), Vec<(u32, u32)>> = HashMap::new();
    for &(column, row) in cells {
        grouped
            .entry((column / per, row / per))
            .or_default()
            .push((column, row));
    }
    let side = i64::from(per * TILE_SIDE);
    let mut ordered: Vec<_> = grouped.into_iter().collect();
    ordered.sort_by_cached_key(|(block, group)| {
        let shows = group.iter().any(|&cell| meets(cell, visible));
        (!shows, distance(*block, side, visible), block.1, block.0)
    });
    ordered
        .into_iter()
        .map(|(_, group)| center_out(&group, visible))
        .collect()
}

/// The pixels of the bounding box of `cells` on a raster of `raster` pixels: what one engine
/// call over them asks.
pub fn cells_area(cells: &[(u32, u32)], raster: (u32, u32)) -> u64 {
    bounds(cells, raster).map_or(0, |b| u64::from(b.width) * u64::from(b.height))
}

/// What [`lookup`] gives: the tiles found and the cells missing.
pub type Found = (Vec<Arc<Tile>>, Vec<(u32, u32)>);

/// The tiles `cells` of a request found without the engine: the
/// tiles in memory, then those the disk store reads; and the cells still missing, in their order.
/// A quick request ([`PlatesRequest::quick`]) keys its tiles by k 1 and reads the disk for them;
/// a full one uses the ppi's k under its ceiling, the one the engine took at the ppi's first
/// full request under that ceiling (all missing before it), 1 under ceiling 1. A
/// `fresh` set takes from memory only the tiles whose key it
/// holds, at the k memory knows, and reads nothing on disk; `None` takes every tile. A rough
/// request takes a cell's rough tile, in memory only, where its exact one is found nowhere.
/// The disk's tiles are read and decoded at once on a job's threads. The cells
/// found nowhere are taken over from the document under another profile where their tiles are free
/// ([`take_over`]), but for a `fresh` set; that may draw one cell. The disk is the system's folder:
/// the cells that lie next to the file are missing too, and the readers go for them, but for a
/// `fresh` set. The returned `Arc`s are the caller's pins.
pub fn lookup(
    cache: &TileCache,
    render: &dyn Render,
    document: &Document,
    request: &PlatesRequest,
    cells: &[(u32, u32)],
    fresh: Option<&HashSet<TileKey>>,
) -> Result<Found, DrawError> {
    let cache = &cache.of(&request.drawn);
    let raster = render.raster(document, request.page, request.ppi)?;
    let hash = document.hash();
    cache.asked_under(document, request.drawn.output);
    let quick = request.quick();
    let k = if quick {
        Some(1)
    } else if fresh.is_some() {
        cache.memory_k(request.ppi_key(hash))
    } else {
        cache.ppi_k(request.ppi_key(hash))
    };
    let mut found = Vec::with_capacity(cells.len());
    let mut missing = Vec::new();
    let beside = |missing: &[(u32, u32)]| {
        if fresh.is_none() && !missing.is_empty() {
            (cache.readers).ask(cache, cache.shape(document, request, raster), missing);
        }
    };
    let Some(k) = k else {
        let missing = cells.to_vec();
        beside(&missing);
        return match fresh {
            Some(_) => Ok((found, missing)),
            None => take_over(cache, render, document, request, None, (found, missing)),
        };
    };
    let kept = |key: &TileKey| match fresh {
        Some(fresh) => fresh.contains(key).then(|| cache.get(key)).flatten(),
        None => cache.get(key),
    };
    let held: Vec<(TileKey, Option<Arc<Tile>>)> = (cells.iter())
        .map(|&(column, row)| {
            let key = TileKey {
                hash,
                options: request.drawn.options(),
                page: request.page,
                ppi: request.ppi,
                k,
                column,
                row,
            };
            (key, kept(&key))
        })
        .collect();
    let mut read = match cache.store().filter(|_| fresh.is_none()) {
        Some(store) => {
            let absent = held.iter().filter(|(_, tile)| tile.is_none());
            let keys: Vec<TileKey> = absent.map(|(key, _)| *key).collect();
            // A quick request's tiles are no ppi's of a record.
            let ceiling = if quick { 1 } else { request.ceiling };
            read_all(&keys, |key| store.read(key, raster, ceiling))
        }
        None => Vec::new(),
    }
    .into_iter();
    for (key, tile) in held {
        let rough = TileKey { k: ROUGH_K, ..key };
        if let Some(tile) = tile {
            found.push(tile);
        } else if let Some((tile, notes)) = read.next().flatten() {
            // No picture without its notes: a tile from disk brings its page's.
            cache.merge_notes((hash, request.drawn.noted(), key.page), &notes);
            found.push(cache.put(tile));
        } else if let Some(tile) = request.rough.then(|| kept(&rough)).flatten() {
            found.push(tile);
        } else {
            missing.push((key.column, key.row));
        }
    }
    beside(&missing);
    match fresh {
        Some(_) => Ok((found, missing)),
        None => take_over(cache, render, document, request, Some(k), (found, missing)),
    }
}

/// A tile of a document under another profile that serves the request: a free one ([`Tile::free`]), or
/// any where the plates of the two are made by the same profile.
enum Free {
    Held(Arc<Tile>),
    /// On disk, known by the head of its file.
    Stored,
}

/// Where the tile of `key` is, if it is free or the plates are the `same`: in memory, its recency left
/// as it is, else in the system's folder.
fn free_of(cache: &TileCache, key: &TileKey, same: bool) -> Option<Free> {
    match cache.peek(key) {
        Some(tile) => (same || tile.free).then_some(Free::Held(tile)),
        None => {
            let store = cache.store()?;
            let there = if same {
                store.has_here(key)
            } else {
                store.free(key)
            };
            there.then_some(Free::Stored)
        }
    }
}

/// The cells `missing` of a [`lookup`] whose tiles are free under the file's own profile, or under
/// another given one of those the document was asked under since it was opened, or whose plates are
/// made by the same profile there, which asks for no mark,
/// copied into the memory cache under the request's own key, with the page's notes there.
/// `k` is the k of the request's tiles; none known is
/// that of the tiles taken. The colors of spot inks are by the profile in force, and no mark tells of
/// them: where the page's are not known one cell is drawn for them, a cell that is free nowhere if
/// there is one, and with a single cell missing nothing is taken over.
fn take_over(
    cache: &TileCache,
    render: &dyn Render,
    document: &Document,
    request: &PlatesRequest,
    mut k: Option<u8>,
    (mut found, mut missing): Found,
) -> Result<Found, DrawError> {
    if missing.is_empty() {
        return Ok((found, missing));
    }
    let (hash, quick) = (document.hash(), request.quick());
    let raster = render.raster(document, request.page, request.ppi)?;
    let mut taken: HashMap<(u32, u32), (Tile, Arc<PageNotes>)> = HashMap::new();
    let others = cache.others(document, request, quick).into_iter();
    for (options, of, same) in others.map(|other| (other.options, other.k, other.same_plates)) {
        if k.is_some_and(|k| k != of) {
            continue;
        }
        let keys: Vec<TileKey> = (missing.iter())
            .filter(|cell| !taken.contains_key(cell))
            .map(|&(column, row)| TileKey {
                hash,
                options,
                page: request.page,
                ppi: request.ppi,
                k: of,
                column,
                row,
            })
            .collect();
        let ceiling = if quick { 1 } else { request.ceiling };
        let read = read_all(&keys, |key| match free_of(cache, key, same)? {
            Free::Held(tile) => Some((Tile::clone(&tile), None)),
            Free::Stored => {
                let (tile, notes) = cache.store()?.read(key, raster, ceiling)?;
                (same || tile.free).then(|| (tile, Some(Arc::new(notes))))
            }
        });
        let known = cache
            .notes_lock()
            .pages
            .get(&(hash, options, request.page))
            .cloned();
        for (tile, notes) in read.into_iter().flatten() {
            k = Some(of);
            let notes = notes.or_else(|| known.clone()).unwrap_or_default();
            taken.insert((tile.key.column, tile.key.row), (tile, notes));
        }
    }
    let Some(k) = k.filter(|_| !taken.is_empty()) else {
        return Ok((found, missing));
    };
    let (options, noted) = (request.drawn.options(), request.drawn.noted());
    let page = (hash, options, request.page);
    let mut inks = cache.notes_lock().inks.get(&page).cloned();
    let spots = |(tile, _): &(Tile, _)| tile.plates.iter().any(|plate| !crate::process(plate));
    let unknown = inks.is_none() && taken.values().any(spots);
    if unknown && missing.len() == 1 {
        return Ok((found, missing));
    }
    if !quick && cache.set_ppi_k(request.ppi_key(hash), k) != k {
        return Ok((found, missing));
    }
    if unknown {
        let bound = missing.iter().position(|cell| !taken.contains_key(cell));
        let cell = missing.remove(bound.unwrap_or(0));
        let (drawn, _) = render_missing(cache, render, document, request, &[cell])?;
        inks = drawn.first().map(|tile| tile.inks());
        found.extend(drawn);
        if inks.is_none() {
            return Ok((found, missing));
        }
    }
    missing.retain(|cell| {
        let Some((tile, notes)) = taken.remove(cell) else {
            return true;
        };
        // Without a spot ink the page's inks have no color of the profile's.
        let inks = inks.clone().unwrap_or_else(|| tile.inks());
        let Some(tile) = tile.taken_over(options, &inks) else {
            return true;
        };
        cache.merge_notes((hash, noted, request.page), &notes);
        found.push(cache.put(tile));
        false
    });
    Ok((found, missing))
}

/// What `read` gives for each of `keys`, in their order, split over a job's grant as the
/// composites are, of half the budget at most: at an opening the engine's own work goes on beside
/// it, and on all the threads the reading slowed that down.
fn read_all<T: Send>(keys: &[TileKey], read: impl Fn(&TileKey) -> T + Sync) -> Vec<T> {
    if let [] | [_] = keys {
        return keys.iter().map(read).collect();
    }
    let budget = Budget::process();
    let grant = budget.job(keys.len().min(budget.threads().div_ceil(2)));
    // The caller reads its engine call's grant, not this one.
    let _ = last_grant();
    let per = keys.len().div_ceil(grant.threads().max(1)).max(1);
    std::thread::scope(|scope| {
        let read = &read;
        let parts: Vec<_> = (keys.chunks(per))
            .map(|keys| scope.spawn(move || keys.iter().map(read).collect::<Vec<T>>()))
            .collect();
        let ended = parts.into_iter().map(|part| part.join());
        ended
            .flat_map(|part| part.unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
            .collect()
    })
}

/// The tiles in memory of `cells` at a page's ppi and its k under `ceiling` as memory knows it,
/// those whose key is `wanted`: no disk read and
/// no engine, so the interface thread may ask. The returned `Arc`s are the caller's pins.
pub fn in_memory(
    cache: &TileCache,
    document: &Document,
    (page, ppi): (usize, u32),
    ceiling: u8,
    drawn: &Drawn,
    cells: &[(u32, u32)],
    mut wanted: impl FnMut(&TileKey) -> bool,
) -> Vec<Arc<Tile>> {
    let hash = document.hash();
    let options = drawn.options();
    let Some(k) = cache.memory_k((hash, options, page, ppi, ceiling)) else {
        return Vec::new();
    };
    cells
        .iter()
        .filter_map(|&(column, row)| {
            let key = TileKey {
                hash,
                options,
                page,
                ppi,
                k,
                column,
                row,
            };
            wanted(&key).then(|| cache.get(&key)).flatten()
        })
        .collect()
}

/// What [`render_awaiting`] did.
#[derive(Debug, Default)]
pub struct Drew {
    /// The tiles drawn and those that came from next to the file: the caller's pins.
    pub tiles: Vec<Arc<Tile>>,
    /// The cells asked of the engine by the call, where it was made and ended by itself.
    pub call: Option<Vec<(u32, u32)>>,
    /// The time of the engine's call, ended by itself or not; zero without one.
    pub took: Duration,
    /// How many of `tiles` came from next to the file.
    pub came: usize,
    /// The engine's call was ended by the tiles that came.
    pub ended: bool,
    /// The k of the tiles drawn and that of the ppi's record next to the file, where they differ: the
    /// tiles there are of no use then.
    pub ks: Option<(u8, u8)>,
}

/// The tiles `cells` of a request by one [`Render::plates`] call over their bounding box:
/// cut, put and handed to the store as [`fetch`] does; with the time of that call alone (not
/// the lookup, not the store). No cell: no call. A rough call's tiles are put at [`ROUGH_K`], its
/// notes dropped: the exact call gives them. A cell whose tile comes from next to the file
/// may be that tile ([`render_awaiting`]).
pub fn render_missing(
    cache: &TileCache,
    render: &dyn Render,
    document: &Document,
    request: &PlatesRequest,
    cells: &[(u32, u32)],
) -> Result<(Vec<Arc<Tile>>, Duration), DrawError> {
    let drew = render_awaiting(cache, render, document, request, cells, cells)?;
    Ok((drew.tiles, drew.took))
}

/// [`render_missing`] for a need that still lacks the cells `awaited`, `cells` among them: the readers
/// of what lies next to the file run beside the engine.
/// The awaited cells that have come are not asked of the engine, and where they are all of `cells`
/// there is no call. The call ends when every awaited cell has come, never earlier, for a call cut
/// short may lose the prepared page; then it gives the tiles of them all. A stop of the request is
/// [`DrawError::Canceled`] whatever has come, and nobody here sets it: the call that waits has a stop
/// of its own.
pub fn render_awaiting(
    cache: &TileCache,
    render: &dyn Render,
    document: &Document,
    request: &PlatesRequest,
    cells: &[(u32, u32)],
    awaited: &[(u32, u32)],
) -> Result<Drew, DrawError> {
    let cache = &cache.of(&request.drawn);
    let hash = document.hash();
    let beside = (cache.store()).is_some_and(|store| !store.beside(&hash).is_empty());
    if !beside || awaited.is_empty() || cells.is_empty() {
        return render_cells(cache, render, document, request, cells, None);
    }
    if crate::canceled(&request.cancel) {
        return Err(DrawError::Canceled);
    }
    let awaited: HashSet<(u32, u32)> = awaited.iter().chain(cells).copied().collect();
    // First the watch, then memory: a tile put in between is told by one of them.
    let waiting = (cache.readers).watch(request.of(hash), awaited.iter().copied());
    let (options, quick) = (request.drawn.options(), request.quick());
    let ks = [cache.memory_k(request.ppi_key(hash)), quick.then_some(1)];
    for &(column, row) in &awaited {
        let tile = ks.into_iter().flatten().find_map(|k| {
            cache.peek(&TileKey {
                hash,
                options,
                page: request.page,
                ppi: request.ppi,
                k,
                column,
                row,
            })
        });
        if let Some(tile) = tile {
            waiting.has((column, row), tile);
        }
    }
    let ready = waiting.tiles();
    let left: Vec<(u32, u32)> = (cells.iter().copied())
        .filter(|cell| !ready.contains_key(cell))
        .collect();
    let came = |tiles: HashMap<(u32, u32), Arc<Tile>>, drew: Drew| {
        let drawn: HashSet<(u32, u32)> = (drew.tiles.iter())
            .map(|tile| (tile.key.column, tile.key.row))
            .collect();
        let mut tiles: Vec<Arc<Tile>> = (tiles.into_iter())
            .filter(|(cell, _)| !drawn.contains(cell))
            .map(|(_, tile)| tile)
            .collect();
        tiles.sort_unstable_by_key(|tile| (tile.key.row, tile.key.column));
        Drew {
            came: tiles.len(),
            tiles: drew.tiles.into_iter().chain(tiles).collect(),
            ..drew
        }
    };
    if left.is_empty() {
        return Ok(came(ready, Drew::default()));
    }
    drop(ready);
    if !waiting.may_come() {
        let drew = render_cells(cache, render, document, request, &left, None)?;
        return Ok(came(waiting.tiles(), drew));
    }
    let (stop, over) = (Cancel::new(), AtomicBool::new(false));
    let started = Instant::now();
    let drew = std::thread::scope(|scope| {
        let ends = || {
            waiting.until(
                || crate::canceled(&request.cancel),
                || over.load(Ordering::SeqCst),
                || stop.cancel(),
            );
        };
        let watcher = std::thread::Builder::new().name("tile race".to_string());
        let watched = watcher.spawn_scoped(scope, ends).is_ok();
        // The watcher ends with the call, one that panics too.
        let _over = Over(|| {
            over.store(true, Ordering::SeqCst);
            waiting.wake();
        });
        let stop = watched.then_some(&stop);
        render_cells(cache, render, document, request, &left, stop)
    });
    let took = started.elapsed();
    if crate::canceled(&request.cancel) {
        return Err(DrawError::Canceled);
    }
    match drew {
        Ok(drew) => Ok(came(waiting.tiles(), drew)),
        Err(DrawError::Canceled) if waiting.all_came() => {
            let ended = Drew {
                took,
                ended: true,
                ..Drew::default()
            };
            Ok(came(waiting.tiles(), ended))
        }
        Err(error) => Err(error),
    }
}

/// Does its work when it goes, by a panic too.
struct Over<F: Fn()>(F);

impl<F: Fn()> Drop for Over<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

/// The engine's call of [`render_awaiting`] over the bounding box of `cells`, stopped by `stop` where
/// given, else by the request's own.
fn render_cells(
    cache: &TileCache,
    render: &dyn Render,
    document: &Document,
    request: &PlatesRequest,
    cells: &[(u32, u32)],
    stop: Option<&Cancel>,
) -> Result<Drew, DrawError> {
    let raster = render.raster(document, request.page, request.ppi)?;
    let Some(region) = bounds(cells, raster) else {
        return Ok(Drew::default());
    };
    if crate::canceled(&request.cancel) {
        return Err(DrawError::Canceled);
    }
    let hash = document.hash();
    let ppi_key = request.ppi_key(hash);
    let quick = request.quick();
    let k = if quick { Some(1) } else { cache.ppi_k(ppi_key) };
    let asked = PlatesRequest {
        region,
        max_k: k.unwrap_or(request.max_k),
        cancel: stop.unwrap_or(&request.cancel).clone(),
        ..request.clone()
    };
    let started = Instant::now();
    let (rendered, notes) = render.plates_noted(document, &asked)?;
    let took = started.elapsed();
    let page = (hash, request.drawn.noted(), request.page);
    let notes = (!request.rough).then(|| cache.merge_notes(page, &notes));
    let wanted: HashSet<(u32, u32)> = cells.iter().copied().collect();
    let mut tiles = Vec::with_capacity(cells.len());
    let mut ks = None;
    for mut tile in rendered {
        if !wanted.contains(&(tile.key.column, tile.key.row)) {
            continue;
        }
        if request.rough {
            tile.key.k = ROUGH_K;
        }
        let ppi_k = if quick {
            1
        } else {
            let record = || {
                let store = cache.store()?;
                store.k_beside(ppi_key).filter(|of| *of != tile.key.k)
            };
            ks = ks.or_else(|| Some((tile.key.k, record()?)));
            cache.set_ppi_k(ppi_key, tile.key.k)
        };
        let tile = cache.put(tile);
        if !quick
            && tile.key.k == ppi_k
            && let (Some(store), Some(notes)) = (cache.taking(&document.hash()), &notes)
        {
            store.write(Arc::clone(&tile), Arc::clone(notes), request.ceiling);
        }
        tiles.push(tile);
    }
    Ok(Drew {
        tiles,
        call: Some(cells.to_vec()),
        took,
        ks,
        ..Drew::default()
    })
}

/// The tiles of a request (run in the plates job, never on the interface thread): [`lookup`],
/// then the bounding box of the still missing ones by one [`render_missing`] call. The
/// returned `Arc`s are the caller's pins.
pub fn fetch(
    cache: &TileCache,
    render: &dyn Render,
    document: &Document,
    request: &PlatesRequest,
) -> Result<Vec<Arc<Tile>>, DrawError> {
    let raster = render.raster(document, request.page, request.ppi)?;
    let cells = tile_cells(request.region, raster)?;
    let (mut found, missing) = lookup(cache, render, document, request, &cells, None)?;
    let (rendered, _) = render_missing(cache, render, document, request, &missing)?;
    found.extend(rendered);
    Ok(found)
}

/// What one ring call did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AroundCall {
    /// The cells asked of the engine: the piece's cells with no tile at the ppi's full k under
    /// the request's ceiling, nor at k 1, in memory or on disk.
    pub asked: usize,
    /// The tiles queued for the store's writer and those not queued (the wait stopped, the
    /// writer gone).
    pub written: usize,
    pub unwritten: usize,
    /// The bytes of the tiles queued.
    pub bytes: u64,
    /// No call made: the asked cells' tiles would pass the bytes left under the disk cap.
    pub capped: bool,
    /// The `Render::plates` call's time; zero with no call.
    pub engine: Duration,
    /// The time spent in the store's `write_waiting` and its wait for the queue's level after
    /// it.
    pub write_wait: Duration,
}

/// One ring call: the `cells` of a piece with
/// no tile at the ppi's full k under the request's ceiling, nor at k 1, in memory
/// ([`TileCache::contains`], no recency bump) or on disk, by [`render_k1`]. No store that takes the
/// document's tiles ([`TileStore::takes`]): no call.
pub fn render_around(
    cache: &TileCache,
    render: &dyn Render,
    document: &Document,
    request: &PlatesRequest,
    cells: &[(u32, u32)],
    share: (usize, u64),
) -> Result<AroundCall, DrawError> {
    let cache = &cache.of(&request.drawn);
    let hash = document.hash();
    let Some(store) = cache.taking(&hash) else {
        return Ok(AroundCall::default());
    };
    let full = cache.ppi_k(request.ppi_key(hash));
    let options = request.drawn.options();
    let present = |(column, row): (u32, u32), k: u8| {
        let key = TileKey {
            hash,
            options,
            page: request.page,
            ppi: request.ppi,
            k,
            column,
            row,
        };
        cache.contains(&key) || store.has(&key)
    };
    let missing: Vec<(u32, u32)> = cells
        .iter()
        .copied()
        .filter(|&cell| !(full.is_some_and(|k| present(cell, k)) || present(cell, 1)))
        .collect();
    render_k1(cache, render, document, request, &missing, share)
}

/// One level call: the `cells` of a block not held on disk
/// at k 1, as the store's index in memory has them ([`TileStore::cells_k1`], no file checked),
/// by [`render_k1`]; a cell held only at the full k is drawn again at k 1. No store that takes them:
/// no call.
pub fn render_level(
    cache: &TileCache,
    render: &dyn Render,
    document: &Document,
    request: &PlatesRequest,
    cells: &[(u32, u32)],
    share: (usize, u64),
) -> Result<AroundCall, DrawError> {
    let cache = &cache.of(&request.drawn);
    let hash = document.hash();
    let Some(store) = cache.taking(&hash) else {
        return Ok(AroundCall::default());
    };
    let held = store.cells_k1(&StoredLevel {
        hash,
        options: request.drawn.options(),
        page: request.page,
        ppi: request.ppi,
    });
    let missing: Vec<(u32, u32)> = cells
        .iter()
        .copied()
        .filter(|cell| !held.contains(cell))
        .collect();
    render_k1(cache, render, document, request, &missing, share)
}

/// The call the ring and the level share: the cells `missing` by one
/// [`Render::plates`] call at k 1 over their bounding box, each wanted cell's tile handed to the
/// store's waiting write as smoothing Off writes it: no `cache.put`, no ppi's k. Before the
/// call, the asked cells' tiles (each 256² bytes per plate, `plates` plates) must fit in `room`
/// bytes, else no call (`capped`). Before it returns it waits until the store's unhandled
/// messages are back to their count at its start. No store that takes them or no cell: no call.
pub fn render_k1(
    cache: &TileCache,
    render: &dyn Render,
    document: &Document,
    request: &PlatesRequest,
    missing: &[(u32, u32)],
    (plates, room): (usize, u64),
) -> Result<AroundCall, DrawError> {
    let cache = &cache.of(&request.drawn);
    let mut done = AroundCall::default();
    let hash = document.hash();
    let Some(store) = cache.taking(&hash) else {
        return Ok(done);
    };
    let level = store.pending(&hash);
    let raster = render.raster(document, request.page, request.ppi)?;
    let Some(region) = bounds(missing, raster) else {
        return Ok(done);
    };
    let side = u64::from(TILE_SIDE);
    let bytes = u64::try_from(missing.len() * plates.max(1)).unwrap_or(u64::MAX) * side * side;
    if bytes > room {
        done.capped = true;
        return Ok(done);
    }
    if crate::canceled(&request.cancel) {
        return Err(DrawError::Canceled);
    }
    let asked = PlatesRequest {
        region,
        max_k: 1,
        rough: false,
        ..request.clone()
    };
    let started = Instant::now();
    let (rendered, notes) = render.plates_noted(document, &asked)?;
    done.engine = started.elapsed();
    let notes = cache.merge_notes((hash, request.drawn.noted(), request.page), &notes);
    done.asked = missing.len();
    let wanted: HashSet<(u32, u32)> = missing.iter().copied().collect();
    let tiles: Vec<Arc<Tile>> = rendered
        .into_iter()
        .filter(|tile| wanted.contains(&(tile.key.column, tile.key.row)))
        .map(Arc::new)
        .collect();
    let sizes: Vec<u64> = tiles.iter().map(|tile| tile.full_bytes()).collect();
    let writing = Instant::now();
    let queued = store.write_waiting(tiles, &notes, 1, &request.cancel);
    done.written = queued.written;
    done.unwritten = queued.unwritten;
    done.bytes = sizes.iter().take(queued.written).sum();
    store.wait_until(&hash, level, &request.cancel);
    done.write_wait = writing.elapsed();
    Ok(done)
}

/// The cells of `cells` with no tile at the request's ppi's full k under its ceiling in memory
/// nor in the disk store ([`TileStore::has`], not read): what a full call over them would ask
/// the engine. No k known at the ppi yet: every
/// cell. In their order.
pub fn lacking(
    cache: &TileCache,
    document: &Document,
    request: &PlatesRequest,
    cells: &[(u32, u32)],
) -> Vec<(u32, u32)> {
    let cache = &cache.of(&request.drawn);
    let k = cache.ppi_k(request.ppi_key(document.hash()));
    lacking_at(cache, document, request, cells, k, TileStore::has)
}

/// [`lacking`] for the interface thread, which asks memory alone, no disk: every cell is
/// lacking while only a record on the disk knows the k, and the tiles there are those of the names
/// ([`TileStore::known`]).
pub fn lacking_near(
    cache: &TileCache,
    document: &Document,
    request: &PlatesRequest,
    cells: &[(u32, u32)],
) -> Vec<(u32, u32)> {
    let cache = &cache.of(&request.drawn);
    let k = cache.memory_k(request.ppi_key(document.hash()));
    lacking_at(cache, document, request, cells, k, TileStore::known)
}

/// The `cells` whose tiles at `k` neither memory has nor `stored` finds.
fn lacking_at(
    cache: &TileCache,
    document: &Document,
    request: &PlatesRequest,
    cells: &[(u32, u32)],
    k: Option<u8>,
    stored: fn(&TileStore, &TileKey) -> bool,
) -> Vec<(u32, u32)> {
    let hash = document.hash();
    let Some(k) = k else {
        return cells.to_vec();
    };
    let options = request.drawn.options();
    let present = |(column, row): (u32, u32)| {
        let key = TileKey {
            hash,
            options,
            page: request.page,
            ppi: request.ppi,
            k,
            column,
            row,
        };
        cache.contains(&key) || cache.store().is_some_and(|store| stored(store, &key))
    };
    cells
        .iter()
        .copied()
        .filter(|cell| !present(*cell))
        .collect()
}

/// What one map call did.
#[derive(Clone, Debug, Default)]
pub struct MapCall {
    /// The cells asked of the engine: those of the piece [`lacking`].
    pub asked: usize,
    /// The tiles queued for the store's writer and those not queued (the wait stopped, the
    /// writer gone).
    pub written: usize,
    pub unwritten: usize,
    /// The bytes of the tiles queued.
    pub bytes: u64,
    /// No call made: the asked cells' tiles would pass both the pins' bytes and the disk's
    /// bytes left.
    pub capped: bool,
    /// The tiles had nowhere to go but the pins: no store takes them now ([`TileStore::takes`]).
    pub nowhere: bool,
    /// The `Render::plates` call's time; zero with no call.
    pub engine: Duration,
    /// The tiles also put in the cache, the map's pins, in the order of the cells asked.
    pub pinned: Vec<Arc<Tile>>,
}

thread_local! {
    /// Set on a worker while [`render_map`]'s engine call runs.
    static MAP_CALL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether this thread is inside [`render_map`]'s engine call: a [`Render`] wrapper tells the
/// map's calls from the lens's at the same ppi by it (`tile_time`'s columns).
pub fn in_map_call() -> bool {
    MAP_CALL.with(std::cell::Cell::get)
}

/// One map call: the `cells` of a piece
/// [`lacking`] at the ppi's full k, by one [`Render::plates`] call over their bounding box at
/// that k (the request's `max_k` when the ppi has none yet, then recorded as
/// [`render_missing`] records it). The first tiles, in the order of `cells`, whose bytes fit in
/// `pin` are put in the cache and returned, the map's pins; the rest go to the store alone, so
/// that no tile more pushes out the view's. When the asked cells' tiles (each 256² bytes per
/// plate, `plates` plates) fit in `room`, every tile, the pinned ones too, is handed to the
/// store's waiting write at the request's ceiling, with the ppi's k record, and before it
/// returns it waits until the store's unhandled messages are back to their count at its start;
/// else none is written. Fitting neither `room` (or with no store that takes them, `nowhere`) nor
/// `pin`: no call (`capped`).
pub fn render_map(
    cache: &TileCache,
    render: &dyn Render,
    document: &Document,
    request: &PlatesRequest,
    cells: &[(u32, u32)],
    (plates, pin, room): (usize, u64, u64),
) -> Result<MapCall, DrawError> {
    let cache = &cache.of(&request.drawn);
    let hash = document.hash();
    let store = cache.taking(&hash);
    let mut done = MapCall {
        nowhere: store.is_none(),
        ..MapCall::default()
    };
    let level = store.map(|store| store.pending(&hash));
    let raster = render.raster(document, request.page, request.ppi)?;
    wait_record(cache, document, request, raster)?;
    let missing = lacking(cache, document, request, cells);
    let Some(region) = bounds(&missing, raster) else {
        return Ok(done);
    };
    let side = u64::from(TILE_SIDE);
    let bytes = u64::try_from(missing.len() * plates.max(1)).unwrap_or(u64::MAX) * side * side;
    let writes = store.is_some() && bytes <= room;
    if !writes && bytes > pin {
        done.capped = true;
        return Ok(done);
    }
    if crate::canceled(&request.cancel) {
        return Err(DrawError::Canceled);
    }
    let ppi_key = request.ppi_key(hash);
    let asked = PlatesRequest {
        region,
        max_k: cache.ppi_k(ppi_key).unwrap_or(request.max_k),
        rough: false,
        ..request.clone()
    };
    let started = Instant::now();
    MAP_CALL.with(|call| call.set(true));
    let noted = render.plates_noted(document, &asked);
    MAP_CALL.with(|call| call.set(false));
    let (rendered, notes) = noted?;
    done.engine = started.elapsed();
    let notes = cache.merge_notes((hash, request.drawn.noted(), request.page), &notes);
    done.asked = missing.len();
    let mut made: HashMap<(u32, u32), Tile> = rendered
        .into_iter()
        .map(|tile| ((tile.key.column, tile.key.row), tile))
        .collect();
    let mut left = pin;
    let mut tiles = Vec::with_capacity(missing.len());
    for cell in &missing {
        let Some(tile) = made.remove(cell) else {
            continue;
        };
        // A tile at another k than the ppi's would never be met: as `render_missing`, none kept.
        if tile.key.k != cache.set_ppi_k(ppi_key, tile.key.k) {
            continue;
        }
        let size = tile.bytes();
        let tile = if size <= left {
            left -= size;
            let tile = cache.put(tile);
            done.pinned.push(Arc::clone(&tile));
            tile
        } else {
            Arc::new(tile)
        };
        tiles.push(tile);
    }
    if let Some(store) = store.filter(|_| writes) {
        let sizes: Vec<u64> = tiles.iter().map(|tile| tile.full_bytes()).collect();
        let queued = store.write_waiting(tiles, &notes, request.ceiling, &request.cancel);
        done.written = queued.written;
        done.unwritten = queued.unwritten;
        done.bytes = sizes.iter().take(queued.written).sum();
        if let Some(level) = level {
            store.wait_until(&hash, level, &request.cancel);
        }
    }
    Ok(done)
}

/// Waits until the record of the request's ppi has come from next to the file, or will not: by the
/// readers, its stop read every [`STEP`]. For the map alone, for which no page waits: without the
/// record it would draw again what lies there.
fn wait_record(
    cache: &TileCache,
    document: &Document,
    request: &PlatesRequest,
    raster: (u32, u32),
) -> Result<(), DrawError> {
    let (key, store) = (request.ppi_key(document.hash()), cache.store());
    if cache.ppi_k(key).is_some() || !store.is_some_and(|store| store.may_have_k(key)) {
        return Ok(());
    }
    let mut shape = cache.shape(document, request, raster);
    shape.of.quick = false;
    cache.readers.ask(cache, shape, &[]);
    while cache.memory_k(key).is_none() && cache.readers.seeks(key) {
        if crate::canceled(&request.cancel) {
            return Err(DrawError::Canceled);
        }
        std::thread::sleep(STEP);
    }
    Ok(())
}

/// Whether a need of the cells `cells` asks the quick k = 1 tiles first:
/// only when no tile of it at the ppi's k under the request's ceiling is in memory or on
/// disk, nor a free one under another profile, which [`lookup`] takes over (a file drawn before at
/// that ppi draws from there at once; a ppi's k record alone, its tiles evicted, is not drawn). What
/// lies next to the file does not count: it may never come. A `fresh` set counts only its
/// tiles in memory and tests nothing on disk, as [`lookup`] does.
pub fn quick_first(
    cache: &TileCache,
    document: &Document,
    request: &PlatesRequest,
    cells: &[(u32, u32)],
    fresh: Option<&HashSet<TileKey>>,
) -> bool {
    let cache = &cache.of(&request.drawn);
    let hash = document.hash();
    let k = match fresh {
        Some(_) => cache.memory_k(request.ppi_key(hash)),
        None => cache.ppi_k(request.ppi_key(hash)),
    };
    let elsewhere = |k: Option<u8>| {
        let others = match fresh {
            Some(_) => Vec::new(),
            None => cache.others(document, request, false),
        };
        (others.iter().filter(|other| k.is_none_or(|k| k == other.k))).any(|other| {
            cells.iter().any(|&(column, row)| {
                let key = TileKey {
                    hash,
                    options: other.options,
                    page: request.page,
                    ppi: request.ppi,
                    k: other.k,
                    column,
                    row,
                };
                free_of(cache, &key, other.same_plates).is_some()
            })
        })
    };
    let Some(k) = k else {
        return !elsewhere(None);
    };
    let drawn = (cells.iter()).any(|&(column, row)| {
        let key = TileKey {
            hash,
            options: request.drawn.options(),
            page: request.page,
            ppi: request.ppi,
            k,
            column,
            row,
        };
        match fresh {
            Some(fresh) => fresh.contains(&key) && cache.get(&key).is_some(),
            None => {
                cache.get(&key).is_some() || cache.store().is_some_and(|store| store.has_here(&key))
            }
        }
    });
    !(drawn || elsewhere(Some(k)))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::format::cut_tiles;
    use crate::{Composite, OwnColor, ShownInks, WideColor};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A counting stub: tiles of `planes` planes of value 7, a raster of 2048 × 2048, each call
    /// with the page's `notes`.
    pub(crate) struct Counting {
        pub calls: AtomicUsize,
        pub planes: usize,
        pub notes: PageNotes,
        /// Its tiles are [`Tile::free`].
        pub free: bool,
    }

    impl Counting {
        pub(crate) fn new(planes: usize) -> Counting {
            Counting {
                calls: AtomicUsize::new(0),
                planes,
                notes: PageNotes::default(),
                free: false,
            }
        }

        pub(crate) fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl Render for Counting {
        fn plates_noted(
            &self,
            document: &Document,
            request: &PlatesRequest,
        ) -> Result<(Vec<Tile>, PageNotes), DrawError> {
            Ok((self.plates(document, request)?, self.notes.clone()))
        }

        fn plates(
            &self,
            document: &Document,
            request: &PlatesRequest,
        ) -> Result<Vec<Tile>, DrawError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let raster = (2048, 2048);
            let k = request.max_k.clamp(1, 4);
            Ok(tile_cells(request.region, raster)?
                .into_iter()
                .map(|(column, row)| {
                    let region = tile_region(column, row, raster);
                    let pixels = (region.width * region.height) as usize;
                    Tile {
                        key: TileKey {
                            hash: document.hash(),
                            options: request.drawn.options(),
                            page: request.page,
                            ppi: request.ppi,
                            k,
                            column,
                            row,
                        },
                        region,
                        plates: (0..self.planes)
                            .map(|index| {
                                Plate::new(
                                    format!("P{index}"),
                                    Some([32760, 0, 0, 0]),
                                    vec![7; pixels],
                                )
                            })
                            .collect(),
                        lines: None,
                        ring: None,
                        free: self.free,
                    }
                })
                .collect())
        }

        fn composite(
            &self,
            _: &Document,
            tile: &Tile,
            _: &ShownInks,
        ) -> Result<Composite<u16>, DrawError> {
            Ok(Composite::of(tile, Vec::new()))
        }

        fn tints(&self, _: &Document, _: [u16; 4]) -> Result<OwnColor, DrawError> {
            Ok(crate::testing::tints([0; 4]))
        }

        fn from_lab(&self, _: [f32; 3]) -> Result<WideColor, DrawError> {
            Ok(WideColor::from_srgb([0; 3]))
        }

        fn to_lab(&self, _: WideColor) -> Result<[f32; 3], DrawError> {
            Ok([0.0; 3])
        }

        fn size(&self, _: &Document, _: usize) -> Result<[f64; 2], DrawError> {
            Ok([2048.0, 2048.0])
        }

        fn raster(&self, _: &Document, _: usize, _: u32) -> Result<(u32, u32), DrawError> {
            Ok((2048, 2048))
        }
    }

    /// `count` samples no compressor shortens, the same for the same `seed`, not 0 (xorshift).
    pub(crate) fn noise(seed: u32, count: usize) -> Vec<u8> {
        let mut state = seed;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 24) as u8
        };
        (0..count).map(|_| next()).collect()
    }

    /// A tiny document of its own bytes: `seed` changes the bytes and so the hash.
    pub(crate) fn document(seed: u8) -> Document {
        let mut bytes = ifpdf_view_document::testing::names_pdf();
        bytes.extend_from_slice(&[b'%', seed, b'\n']);
        Document::open(bytes).expect("names_pdf opens")
    }

    pub(crate) fn need(column: u32, row: u32, columns: u32, rows: u32) -> PlatesRequest {
        PlatesRequest {
            page: 1,
            ppi: 72,
            region: Region {
                x: column * TILE_SIDE,
                y: row * TILE_SIDE,
                width: columns * TILE_SIDE,
                height: rows * TILE_SIDE,
            },
            max_k: 4,
            kept: None,
            drawn: Drawn::default(),
            cancel: Cancel::new(),
            spots: None,
            ceiling: 4,
            rough: false,
        }
    }

    const ONE_TILE: u64 = (TILE_SIDE * TILE_SIDE) as u64;

    /// An empty plane of a tile and of its ring takes no memory and reads as its zeros, and a cache of
    /// white tiles has its bound.
    #[test]
    fn a_plane_without_ink_holds_nothing() {
        const LAID: usize = 6;
        let raster = (3 * TILE_SIDE, 3 * TILE_SIDE);
        let cell = tile_region(1, 1, raster);
        let drawn = grown(cell, RING, raster);
        let pixels = (drawn.width * drawn.height) as usize;
        let key = |column| TileKey {
            hash: [1; 32],
            options: 0,
            page: 1,
            ppi: 72,
            k: 2,
            column,
            row: 1,
        };
        let plane = |value: u8| {
            let name = format!("Spot {value:02}");
            (name, None, vec![value; pixels])
        };
        let planes: Vec<Plane> = (0..68)
            .map(|at| plane(if at < LAID { at as u8 + 1 } else { 0 }))
            .collect();
        let cut = |planes: &[Plane]| {
            let mut tiles = cut_tiles(&[(1, 1)], raster, drawn, planes, |column, _| key(column));
            tiles.pop().expect("a tile")
        };
        let tile = cut(&planes);
        let record = size_of::<Plate>() + "Spot 00".len();
        // With its ring a tile's plane has the pixels of the region drawn.
        assert_eq!(tile.bytes(), (LAID * pixels + (68 - LAID) * record) as u64);
        // Made from samples, as the disk's are, they are the same.
        let ring = tile.ring.as_ref().expect("a ring");
        let own = (cell.width * cell.height) as usize;
        for ((plate, about), (.., of)) in tile.plates.iter().zip(&ring.samples).zip(&planes) {
            assert_eq!(plate.samples[..], of[..own], "{}", plate.name);
            assert_eq!(about[..], of[..pixels - own], "about {}", plate.name);
            for samples in [&plate.samples, about] {
                assert_eq!(Samples::from(samples.to_vec()).held(), samples.held());
            }
        }

        let cache = TileCache::new(1 << 20, None);
        let white = |column| Tile {
            key: key(column),
            ..cut(&planes[LAID..])
        };
        let taken = (0..1000).find(|column| {
            drop(cache.put(white(*column)));
            cache.stats().tiles <= *column as usize
        });
        assert!(taken.is_some(), "a cache of white tiles without a bound");
    }

    /// a key holds the file's hash; the least recently used tile goes first; tiles a
    /// window holds stay, past the bound, until let go.
    #[test]
    fn the_cache_keys_bounds_and_pins() {
        let render = Counting::new(1);
        let one = document(1);
        let cache = TileCache::new(TILE_CACHE_BYTES, None);
        let held = fetch(&cache, &render, &one, &need(0, 0, 2, 1)).unwrap();
        assert_eq!(
            fetch(&cache, &render, &one, &need(0, 0, 2, 1))
                .unwrap()
                .len(),
            2
        );
        assert_eq!(render.calls(), 1);
        drop(held);
        let two = document(2);
        fetch(&cache, &render, &two, &need(0, 0, 2, 1)).unwrap();
        assert_eq!(render.calls(), 2, "another file's tiles are its own");

        let render = Counting::new(1);
        let cache = TileCache::new(3 * ONE_TILE, None);
        for column in 0..4 {
            fetch(&cache, &render, &one, &need(column, 0, 1, 1)).unwrap();
        }
        assert_eq!(render.calls(), 4);
        assert_eq!(cache.stats().tiles, 3);
        assert_eq!(cache.stats().bytes, 3 * ONE_TILE);
        fetch(&cache, &render, &one, &need(3, 0, 1, 1)).unwrap();
        assert_eq!(render.calls(), 4, "the newest stays");
        fetch(&cache, &render, &one, &need(0, 0, 1, 1)).unwrap();
        assert_eq!(render.calls(), 5, "the least recently used was evicted");

        let render = Counting::new(2);
        let cache = TileCache::new(3 * 2 * ONE_TILE, None);
        let held = fetch(&cache, &render, &one, &need(0, 0, 3, 2)).unwrap();
        assert_eq!(held.len(), 6);
        assert_eq!(render.calls(), 1);
        let again = fetch(&cache, &render, &one, &need(0, 0, 3, 2)).unwrap();
        assert_eq!(render.calls(), 1, "a held need stays whole");
        let stats = cache.stats();
        assert!(stats.pinned > stats.bound, "{stats:?}");
        drop((held, again));
        fetch(&cache, &render, &one, &need(3, 0, 1, 1)).unwrap();
        let stats = cache.stats();
        assert!(stats.bytes <= stats.bound, "{stats:?}");
    }




    #[test]
    fn a_rough_tile_is_never_an_exact_one() {
        let one = document(1);
        let folder = std::env::temp_dir().join(format!("ifpdf-view-rough-{}", std::process::id()));
        for ceiling in [1, 2] {
            std::fs::remove_dir_all(&folder).ok();
            let store = TileStore::open(&folder, u64::MAX).unwrap();
            let cache = TileCache::new(u64::MAX, Some(store.clone()));
            let render = Counting::new(1);
            let exact = PlatesRequest {
                max_k: ceiling,
                ceiling,
                ..need(0, 0, 2, 1)
            };
            let rough = PlatesRequest {
                max_k: 1,
                rough: true,
                ..exact.clone()
            };
            let ks = |request: &PlatesRequest, cache: &TileCache| -> Vec<u8> {
                let tiles = fetch(cache, &render, &one, request).unwrap();
                tiles.iter().map(|tile| tile.key.k).collect()
            };
            let level = StoredLevel {
                hash: one.hash(),
                options: exact.drawn.options(),
                page: exact.page,
                ppi: exact.ppi,
            };
            assert_eq!(ks(&rough, &cache), [ROUGH_K; 2]);
            assert_eq!(ks(&rough, &cache), [ROUGH_K; 2]);
            assert_eq!(render.calls(), 1, "a rough request finds its own tiles");
            store.settle();
            assert!(store.cells_k1(&level).is_empty(), "nothing on disk");
            assert_eq!(store.used(), 0, "nothing on disk");
            assert_eq!(cache.notes(&one, 1, &exact.drawn), None, "no note");

            assert_eq!(ks(&exact, &cache), [ceiling; 2]);
            assert_eq!(render.calls(), 2, "an exact request finds no rough tile");
            assert!(cache.notes(&one, 1, &exact.drawn).is_some());
            store.settle();
            if ceiling == 1 {
                let disk = TileCache::new(u64::MAX, Some(store.clone()));
                assert_eq!(ks(&rough, &cache), [1; 2], "exact, from memory");
                assert_eq!(ks(&rough, &disk), [1; 2], "exact, from the disk");
                assert_eq!(render.calls(), 2);
            }
        }
        std::fs::remove_dir_all(&folder).ok();
    }

    /// a lookup that reads the disk on several threads gives each cell its own file: the
    /// one on disk is found, the other is missing.
    #[test]
    fn a_split_lookup_keeps_the_order() {
        let one = document(1);
        let folder = std::env::temp_dir().join(format!("ifpdf-view-order-{}", std::process::id()));
        std::fs::remove_dir_all(&folder).ok();
        let store = TileStore::open(&folder, u64::MAX).unwrap();
        let render = Counting::new(1);
        let first = TileCache::new(u64::MAX, Some(store.clone()));
        fetch(&first, &render, &one, &need(0, 0, 1, 1)).unwrap();
        store.settle();

        let fresh = TileCache::new(u64::MAX, Some(store.clone()));
        let cells = [(0, 0), (1, 0)];
        let request = need(0, 0, 2, 1);
        let (found, missing) = lookup(&fresh, &render, &one, &request, &cells, None).unwrap();
        let found: Vec<(u32, u32)> = (found.iter())
            .map(|tile| (tile.key.column, tile.key.row))
            .collect();
        assert_eq!((found, missing), (vec![(0, 0)], vec![(1, 0)]));
        std::fs::remove_dir_all(&folder).ok();
    }

    /// the interface thread's question asks memory alone: a tile of k 4 whose folder went
    /// behind the store is told still, and a k that only the disk knows is none, until a job asked
    /// for it.
    #[test]
    fn the_near_question_asks_no_disk() {
        let one = document(1);
        let folder = std::env::temp_dir().join(format!("ifpdf-view-near-{}", std::process::id()));
        std::fs::remove_dir_all(&folder).ok();
        let tiles = folder.join("tiles");
        // The cache holds no tile, only the k.
        let open = || {
            let store = TileStore::open(&tiles, u64::MAX).unwrap();
            (TileCache::new(0, Some(store.clone())), store)
        };
        let (cache, store) = open();
        let request = need(0, 0, 2, 1);
        let drawn = fetch(&cache, &Counting::new(1), &one, &request).unwrap();
        assert!(drawn.iter().all(|tile| tile.key.k == 4));
        drop(drawn);
        // The store's queue holds the tiles until they are written.
        store.settle();
        cache.set_bound(0);
        assert_eq!(cache.stats().tiles, 0);

        let cells = [(0, 0), (1, 0), (2, 0)];
        let near = |cache: &TileCache| lacking_near(cache, &one, &request, &cells);
        let asked = |cache: &TileCache| lacking(cache, &one, &request, &cells);
        let root = std::fs::read_dir(&tiles).unwrap().next().unwrap().unwrap();
        let away = folder.join("away");
        std::fs::rename(root.path(), &away).unwrap();
        assert_eq!(near(&cache), [(2, 0)], "by the names");
        assert_eq!(asked(&cache), cells, "by the disk");
        std::fs::rename(&away, root.path()).unwrap();
        drop((cache, store));

        let (cache, store) = open();
        store.settle();
        assert_eq!(near(&cache), cells, "the k is on the disk alone");
        assert_eq!(asked(&cache), [(2, 0)]);
        assert_eq!(
            near(&cache),
            [(2, 0)],
            "the k is known, the names are the sweep's"
        );
        store.clear();
        assert_eq!(near(&cache), cells, "a Clear is asked");
        std::fs::remove_dir_all(&folder).ok();
    }

    /// `set_bound` below the bytes evicts the unheld tiles, the least
    /// recently used first, down to it at once; the held tiles stay.
    #[test]
    fn a_bound_set_evicts_at_once() {
        let render = Counting::new(1);
        let one = document(1);
        let cache = TileCache::new(TILE_CACHE_BYTES, None);
        let held = fetch(&cache, &render, &one, &need(0, 0, 2, 1)).unwrap();
        for column in 0..4 {
            fetch(&cache, &render, &one, &need(column, 1, 1, 1)).unwrap();
        }
        assert_eq!(cache.stats().tiles, 6);
        cache.set_bound(4 * ONE_TILE);
        let stats = cache.stats();
        assert_eq!((stats.tiles, stats.bytes), (4, 4 * ONE_TILE), "{stats:?}");
        assert_eq!(stats.pinned, 2 * ONE_TILE);
        let calls = render.calls();
        fetch(&cache, &render, &one, &need(0, 0, 2, 1)).unwrap();
        fetch(&cache, &render, &one, &need(2, 1, 2, 1)).unwrap();
        assert_eq!(render.calls(), calls, "the held and the newest stay");
        fetch(&cache, &render, &one, &need(0, 1, 1, 1)).unwrap();
        assert_eq!(render.calls(), calls + 1, "the oldest went");
        drop(held);
    }



    #[test]
    fn contains_leaves_the_recency() {
        let (a, b) = (small(0), small(1));
        let cache = TileCache::new(a.bytes() + b.bytes(), None);
        let keys = (a.key, b.key);
        drop((cache.put(a), cache.put(b)));
        assert!(cache.contains(&keys.0));
        drop(cache.put(small(2)));
        assert!(
            !cache.contains(&keys.0) && cache.contains(&keys.1),
            "the oldest went"
        );
    }

    /// A small tile of column `column`.
    fn small(column: u32) -> Tile {
        Tile {
            key: TileKey {
                hash: [0; 32],
                options: 0,
                page: 1,
                ppi: 72,
                k: 1,
                column,
                row: 0,
            },
            region: Region {
                x: 0,
                y: 0,
                width: 4,
                height: 4,
            },
            plates: vec![Plate::new("", None, vec![7; 16])],
            lines: None,
            ring: None,
            free: false,
        }
    }

    /// 65,536 small unheld tiles cut to an
    /// eighth by `set_bound`.
    #[test]
    #[ignore = "a probe, run by hand with --release"]
    fn e1_the_memory_cut() {
        let cache = TileCache::new(u64::MAX, None);
        for column in 0..65_536 {
            cache.put(small(column));
        }
        let started = Instant::now();
        cache.set_bound(cache.stats().bytes / 8);
        let took = started.elapsed();
        println!("the memory cache: 65536 tiles cut to an eighth in {took:?}");
        assert_eq!(cache.stats().tiles, 8_192);
    }

    /// 1,000 puts into
    /// a full cache of 65,536 small tiles, each evicting one; `TileCache::new` and `put` alone.
    #[test]
    #[ignore = "a probe, run by hand with --release"]
    fn e1_puts_into_a_full_cache() {
        let cache = TileCache::new(65_536 * 16, None);
        for column in 0..65_536 {
            cache.put(small(column));
        }
        let started = Instant::now();
        for column in 65_536..66_536 {
            cache.put(small(column));
        }
        let took = started.elapsed();
        println!("1000 puts into a full cache of 65536 in {took:?}");
        assert_eq!(cache.stats().tiles, 65_536);
    }

    ///
    /// 1,000 puts of tiles twice the small one's size into a full cache of 65,536 small tiles,
    /// each evicting two; `TileCache::new` and `put` alone.
    #[test]
    #[ignore = "a probe, run by hand with --release"]
    fn e1_puts_of_twice_the_size() {
        let cache = TileCache::new(65_536 * 16, None);
        for column in 0..65_536 {
            cache.put(small(column));
        }
        let started = Instant::now();
        for column in 65_536..66_536 {
            let mut tile = small(column);
            tile.plates[0].samples = vec![7; 32].into();
            cache.put(tile);
        }
        let took = started.elapsed();
        println!("1000 puts of twice the size, two victims each, in {took:?}");
        assert_eq!(cache.stats().tiles, 65_536 - 1_000, "two victims a put");
    }

    /// a ppi keeps one full k per ceiling. A ceiling-2 fetch after a ceiling-4
    /// one at the same ppi asks the engine once at `max_k` 2 (the stub's tiles carry the
    /// `max_k` asked as their k); ceiling 4 again finds its k 4 tiles.
    #[test]
    fn a_ppi_keeps_a_k_per_ceiling() {
        let render = Counting::new(1);
        let one = document(1);
        let cache = TileCache::new(TILE_CACHE_BYTES, None);
        let four = need(0, 0, 2, 1);
        let two = PlatesRequest {
            max_k: 2,
            ceiling: 2,
            ..four.clone()
        };
        let first = fetch(&cache, &render, &one, &four).unwrap();
        assert!(first.iter().all(|tile| tile.key.k == 4));
        assert_eq!(render.calls(), 1);
        let second = fetch(&cache, &render, &one, &two).unwrap();
        assert_eq!(render.calls(), 2, "ceiling 2 asks the engine itself");
        assert_eq!(second.len(), 2);
        assert!(
            second.iter().all(|tile| tile.key.k == 2),
            "ceiling 2 is served k 2 tiles, asked at max_k 2"
        );
        let third = fetch(&cache, &render, &one, &four).unwrap();
        assert_eq!(render.calls(), 2, "ceiling 4's k 4 tiles are found");
        assert!(third.iter().all(|tile| tile.key.k == 4));
    }

    /// the layer choice in the tiles' key, no engine.
    #[test]
    fn the_layer_choice_keys_the_tiles() {
        use super::{Drawn, ImageFilter, LayerChoice, LineWeight, ObjectProfiles, PREVIEW_OPTIONS};
        use ifpdf_content::{PaintName, Pos, Span, StreamRef};
        let span = |offset| {
            let stream = StreamRef::Object(ifpdf_model::ObjId { num: 7, r#gen: 0 });
            let at = |offset| Pos { stream, offset };
            Span {
                from: at(offset),
                to: at(offset + 1),
            }
        };
        assert_eq!(LayerChoice::Document.options(), PREVIEW_OPTIONS);
        // `printf '\x00\x01\x52\x47\x42\x50\x00\x01S\x00\x00\x00\x05\x00\x00\x00\x00\x01' |
        // shasum -a 256`, its first 8 bytes.
        assert_eq!(
            LayerChoice::States(vec![([5, 0], true)]).options(),
            0x237f_3f1c_961f_7c76
        );
        let one = LayerChoice::States(vec![([5, 0], true), ([10, 0], false)]);
        let other = LayerChoice::States(vec![([10, 0], false), ([5, 0], true)]);
        assert_eq!(one.options(), other.options());
        assert_ne!(LayerChoice::Absent.options(), PREVIEW_OPTIONS);
        // a whole weight keeps the tiles on disk:
        // `printf '\x00\x01\x52\x47\x42\x50\x00\x01W\x02' | shasum -a 256`, its first 8 bytes. A
        // scaled one is of its number and its ratio, and none of the whole ones.
        let weighed = |pixels, sixteenths| {
            let drawn = Drawn {
                lines: LineWeight::new(pixels).finer(f64::from(sixteenths) / 16.0),
                ..Drawn::default()
            };
            drawn.options()
        };
        assert_eq!(weighed(2, 16), 0x0367_e821_53bf_5ce2);
        let mut weights: Vec<u64> = (1..=8).map(|pixels| weighed(pixels, 16)).collect();
        weights.extend([weighed(2, 24), weighed(2, 28), weighed(1, 32)]);
        weights.sort_unstable();
        weights.dedup();
        assert_eq!(weights.len(), 11, "a key for each weight");
        // the filter of images in the key. The default keeps every tile on
        // disk; `Off` is a key of its own over the file's layers and over `Absent`.
        // so are the profiles ignored, and transparency off beside them.
        // so is each weight of lines over any of them. so is the page with its comments.
        assert_eq!(Drawn::default().options(), PREVIEW_OPTIONS);
        for layers in [LayerChoice::Document, LayerChoice::Absent] {
            let (mut seen, mut thick) = (Vec::new(), Vec::new());
            for images in [ImageFilter::Document, ImageFilter::Off] {
                for (profiles, opaque, comments) in [
                    (ObjectProfiles::Used, false, false),
                    (ObjectProfiles::Ignored, false, false),
                    (ObjectProfiles::Ignored, true, false),
                    (ObjectProfiles::Used, false, true),
                ] {
                    let drawn = |pixels| Drawn {
                        layers: layers.clone(),
                        images,
                        profiles,
                        opaque,
                        comments,
                        lines: LineWeight::new(pixels),
                        output: None,
                        media: false,
                        paints_out: PaintsOut::default(),
                        tilt: Tilt::NONE,
                    };
                    seen.push(drawn(1).options());
                    thick.extend([2, 8].map(|pixels| drawn(pixels).options()));
                }
            }
            assert_eq!(seen[0], layers.options());
            // The value the filter had before the profiles joined the key, kept on disk: the
            // layers' 8 bytes, then `I`.
            let mut off = layers.options().to_be_bytes().to_vec();
            off.push(b'I');
            let off = ifpdf_view_document::sha256(&off);
            assert_eq!(seen[4].to_be_bytes(), off[..8]);
            seen.extend(thick);
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(seen.len(), 24, "{layers:?}: a key for each");

            let output = |output| {
                let drawn = Drawn {
                    layers: layers.clone(),
                    output,
                    ..Drawn::default()
                };
                drawn.options()
            };
            assert_eq!(output(None), layers.options());
            seen.extend([output(Some([1; 32])), output(Some([2; 32]))]);
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(seen.len(), 26, "{layers:?}: a key for each profile");
            // so is the media box, under a given profile too.
            seen.extend([None, Some([1; 32])].map(|output| {
                let drawn = Drawn {
                    layers: layers.clone(),
                    output,
                    media: true,
                    ..Drawn::default()
                };
                drawn.options()
            }));
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(seen.len(), 28, "{layers:?}: a key for the media box");


            let name = |annotation, within: &[u64], operator| PaintName {
                annotation,
                within: within.iter().copied().map(span).collect(),
                operator: span(operator),
            };
            let sets = [
                vec![name(None, &[], 1)],
                vec![name(None, &[], 1), name(None, &[], 2)],
                vec![name(None, &[3], 1)],
                vec![name(None, &[4], 1)],
                vec![name(Some(0), &[], 1)],
                vec![name(Some(1), &[], 1)],
            ];
            let keyed = |media, names: Vec<PaintName>| {
                let drawn = Drawn {
                    layers: layers.clone(),
                    media,
                    paints_out: PaintsOut::new(1, names.into_iter().collect()),
                    ..Drawn::default()
                };
                drawn.options()
            };
            assert_eq!(keyed(false, Vec::new()), layers.options());
            for names in sets {
                let turned = names.iter().rev().cloned().collect();
                assert_eq!(keyed(false, names.clone()), keyed(false, turned));
                seen.extend([keyed(false, names.clone()), keyed(true, names)]);
            }
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(seen.len(), 40, "{layers:?}: a key for the paints left out");
            // so is each angle, and the notes of a page are the same at any.
            let tilted = |thousandths| Drawn {
                layers: layers.clone(),
                tilt: Tilt::of(thousandths).expect("within 45 degrees"),
                ..Drawn::default()
            };
            seen.extend([300, -300].map(|angle| tilted(angle).options()));
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(seen.len(), 42, "{layers:?}: a key for each angle");
            assert_eq!(tilted(0).options(), layers.options());
            assert_eq!(tilted(300).noted(), tilted(0).noted());
        }
        // The document's 32 bytes, two words, three numbers of 4 bytes and the k, to a whole word.
        assert_eq!(size_of::<super::TileKey>(), 64);
    }

    /// the tiles of a page shown at an angle are not written to the disk store, by a draw,
    /// the ring, the level ahead or the map, and a tile that lies there under their key is not taken.
    #[test]
    fn a_turned_page_stays_in_memory() {
        let tilt = Tilt::of(300).expect("within 45 degrees");
        let one = document(1).tilted(tilt);
        let folder = std::env::temp_dir().join(format!("ifpdf-view-turned-{}", std::process::id()));
        std::fs::remove_dir_all(&folder).ok();
        let store = TileStore::open(&folder, u64::MAX).unwrap();
        let cache = TileCache::new(u64::MAX, Some(store.clone()));
        let render = Counting::new(1);
        let mut request = need(0, 0, 1, 1);
        request.drawn.tilt = tilt;

        let held = fetch(&cache, &render, &one, &request).unwrap();
        let room = (1, u64::MAX);
        render_around(&cache, &render, &one, &request, &[(1, 0)], room).unwrap();
        render_level(&cache, &render, &one, &request, &[(2, 0)], room).unwrap();
        let map = (1, u64::MAX, u64::MAX);
        let map = render_map(&cache, &render, &one, &request, &[(3, 0)], map).unwrap();
        assert_eq!(map.pinned.len(), 1, "the map's tile is in memory");
        store.settle();
        assert_eq!(store.used(), 0, "nothing on disk");

        let notes = cache.notes(&one, 1, &request.drawn).expect("the notes");
        store.write(Arc::clone(&held[0]), notes, request.ceiling);
        store.settle();
        assert!(store.used() > 0);
        let fresh = TileCache::new(u64::MAX, Some(store.clone()));
        assert!(quick_first(&fresh, &one, &request, &[(0, 0)], None));
        let looked = lookup(&fresh, &render, &one, &request, &[(0, 0)], None).unwrap();
        assert_eq!((looked.0.len(), looked.1), (0, vec![(0, 0)]));
        std::fs::remove_dir_all(&folder).ok();
    }



    #[test]
    fn a_request_has_the_output_of_its_document() {
        use ifpdf_view_document::testing::{pale_cmyk_profile, printed_pdf};
        let file = Document::open(printed_pdf(None)).expect("the file opens");
        let given = crate::given("Given", pale_cmyk_profile("The guard").into());
        let under = file.under(Some(given.expect("the profile is taken")));
        let of = crate::output_key(&under);
        assert!(of.is_some());
        for (what, document, output, taken) in [
            ("the file's", &file, None, true),
            ("the given one's", &under, of, true),
            ("forgotten", &under, None, false),
            ("left from the given one", &file, of, false),
        ] {
            let mut request = need(0, 0, 1, 1);
            request.region = Region {
                x: 0,
                y: 0,
                width: 200,
                height: 100,
            };
            request.drawn.output = output;
            let drawn = crate::EngineRender.plates(document, &request);
            assert_eq!(drawn.is_ok(), taken, "{what}: {:?}", drawn.err());
        }
    }



    #[test]
    fn a_request_has_the_page_box_of_its_document() {
        let page = "/MediaBox [0 0 200 100] /CropBox [0 0 200 90]".to_string();
        let pdf = ifpdf_view_document::testing::boxed_pages_pdf(&[(
            page,
            "<< >>".to_string(),
            Vec::new(),
        )]);
        let file = Document::open(pdf).expect("the file opens");
        for (shown, asked) in [(false, false), (true, true), (true, false), (false, true)] {
            let mut request = need(0, 0, 1, 1);
            request.region = Region {
                x: 0,
                y: 0,
                width: 200,
                height: if shown { 100 } else { 90 },
            };
            request.drawn.media = asked;
            let drawn = crate::EngineRender.plates(&file.by_media(shown), &request);
            assert_eq!(drawn.is_ok(), shown == asked, "{:?}", drawn.err());
        }
    }


    #[test]
    fn the_paints_left_out_are_not_drawn() {
        let (resources, content) = crate::testing::overlap_page();
        let mut blank = content.clone();
        // With the operators of its color, which alone list the ink.
        let spot = (blank.windows(5).position(|word| word == b"/S cs")).expect("the spot ink");
        blank[spot..].fill(b' ');
        let open = |content: Vec<u8>| {
            let page = (resources.clone(), content);
            let pdf = ifpdf_view_document::testing::pages_pdf(100.0, 100.0, &[page.clone(), page]);
            Document::open(pdf).expect("the file opens")
        };
        let (file, without) = (open(content), open(blank));
        let tiles = |file: &Document, page, paints_out: PaintsOut| {
            let mut request = need(0, 0, 1, 1);
            request.page = page;
            (request.region.width, request.region.height) = (100, 100);
            request.drawn.paints_out = paints_out;
            crate::EngineRender.plates(file, &request)
        };
        let spot = crate::testing::paint_names(&file, 1).pop();
        let set = PaintsOut::new(1, spot.into_iter().collect());
        let whole = tiles(&file, 1, PaintsOut::default()).expect("the whole page");
        let hidden = tiles(&file, 1, set.clone()).expect("the page without the square");
        let blank = tiles(&without, 1, PaintsOut::default()).expect("the page of one square");
        assert_eq!((hidden.len(), blank.len()), (1, 1));
        let (hidden, blank) = (&hidden[0], &blank[0]);
        assert_eq!(hidden.plates.len(), blank.plates.len() + 1);
        for plate in &hidden.plates {
            let samples = |tile: &Tile| tile.plate(&plate.name).map(|plate| plate.samples.to_vec());
            if plate.name == "Spot" {
                assert!(samples(hidden).is_some_and(|spot| spot.iter().all(|value| *value == 0)));
                assert!(samples(&whole[0]).is_some_and(|spot| spot.contains(&255)));
            } else {
                assert_eq!(samples(hidden), samples(blank), "{}", plate.name);
            }
        }
        let refused = tiles(&file, 2, set).expect_err("a set of page 1");
        assert!(
            matches!(
                refused,
                DrawError::Refused {
                    code: "draw.left_out",
                    ..
                }
            ),
            "{refused:?}"
        );
    }

    /// a need of 7 × 3 cells seen through its middle row's 5 cells: the visible cells
    /// first (the middle, its neighbors, the ends), then the margin cells.
    #[test]
    fn center_out_puts_the_visible_cells_first() {
        let side = TILE_SIDE;
        let cells = tile_cells(
            Region {
                x: 0,
                y: 0,
                width: 7 * side,
                height: 3 * side,
            },
            (7 * side, 3 * side),
        )
        .unwrap();
        let visible = Region {
            x: side,
            y: side,
            width: 5 * side,
            height: side,
        };
        let ordered = center_out(&cells, visible);
        assert_eq!(
            ordered[..5],
            [(3, 1), (2, 1), (4, 1), (1, 1), (5, 1)],
            "the visible cells first, center-out"
        );
        assert_eq!(ordered.len(), cells.len());
        assert!(
            ordered[5..]
                .iter()
                .all(|&(column, row)| row != 1 || column == 0 || column == 6),
            "then the margin cells"
        );
    }

    /// A painter that must not be called: every tile comes from the disk.
    struct Panics;

    impl Render for Panics {
        fn plates(&self, _: &Document, _: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
            panic!("the engine called for a tile on disk")
        }

        fn composite(
            &self,
            _: &Document,
            _: &Tile,
            _: &ShownInks,
        ) -> Result<Composite<u16>, DrawError> {
            panic!("no composite")
        }

        fn tints(&self, _: &Document, _: [u16; 4]) -> Result<OwnColor, DrawError> {
            panic!("no swatch")
        }

        fn from_lab(&self, _: [f32; 3]) -> Result<WideColor, DrawError> {
            panic!("no color")
        }

        fn to_lab(&self, _: WideColor) -> Result<[f32; 3], DrawError> {
            panic!("no color")
        }

        fn size(&self, _: &Document, _: usize) -> Result<[f64; 2], DrawError> {
            Ok([2048.0, 2048.0])
        }

        fn raster(&self, _: &Document, _: usize, _: u32) -> Result<(u32, u32), DrawError> {
            Ok((2048, 2048))
        }
    }

    /// a page's notes, omissions, repairs, the
    /// objects its notes concern and CMYK profiles come back, and the name of a note's
    /// layer,
    /// with its tiles from the disk in a new process's cache, equal to the engine's, so the engine's
    /// next call of the same set leaves it as it is. Defect: the mark "Drawn with omissions"
    /// vanishing after a relaunch; the set not written with the tile, a field lost by the encoder or
    /// the decoder, or not merged by `lookup`; bounds that do not come back bit for bit, which would
    /// double every omission and every repair at the next call.
    #[test]
    fn the_notes_come_back_with_the_tiles_from_disk() {
        use crate::{Kind, Omission, Repair};
        let folder = std::env::temp_dir().join(format!("ifpdf-view-notes-{}", std::process::id()));
        std::fs::remove_dir_all(&folder).ok();
        let (one, request) = (document(73), need(0, 0, 2, 1));
        let mut render = Counting::new(2);
        render.notes = PageNotes::new([
            crate::PageNote::new("test.lost", "the object is not drawn", Some([12, 0])),
            crate::PageNote::new("test.other", "read as empty", None),
            crate::PageNote::new("test.other", "a layer in no list", Some([17, 1]))
                .with_layer("Die \u{2014} \u{3a9}"),
        ])
        .with_omissions(
            [
                Omission::new(
                    Kind::Image,
                    "image_data",
                    "test.lost",
                    "the object is not drawn",
                )
                .with_clause("test clause 7.4")
                .with_bounds([10.1, 20.2, 30.3, 40.4])
                .with_object([12, 0])
                .at([15, 1], 120)
                .in_part(),
                Omission::new(Kind::Annotation, "annotation_rect", "test.lost", "no place"),
            ],
            [("font".to_string(), 3)],
        )
        .with_repairs(
            [
                Repair::new(Kind::Text, "text_state", "test.other", "read as empty")
                    .with_clause("test clause 9.3")
                    .with_bounds([0.1, -1e39, 0.3, 1e300])
                    .with_object([14, 2])
                    .at([15, 1], 160)
                    .caused([16, 3], 17),
                Repair::new(Kind::Fill, "operands", "test.other", "no field"),
            ],
            [("operands".to_string(), 4)],
        )
        .with_noted(
            [
                Repair::new(Kind::Form, "form_empty", "test.other", "read as empty")
                    .with_bounds([30.0, 30.0, 30.0, 30.0])
                    .with_object([18, 0])
                    .at([15, 1], 200)
                    .caused([15, 1], 200),
            ],
            [("form_empty".to_string(), 1)],
        )
        .with_profiles([
            crate::CmykProfile {
                sha256: [7; 32],
                description: Some("Uncoated".into()),
                replaced: true,
            },
            crate::CmykProfile {
                sha256: [3; 32],
                description: None,
                replaced: false,
            },
        ]);
        let store = TileStore::open(&folder, crate::TILE_DISK_BYTES).unwrap();
        let first = TileCache::new(1 << 30, Some(store.clone()));
        fetch(&first, &render, &one, &request).unwrap();
        store.settle();
        let drawn = Drawn::default();
        let noted = first.notes(&one, 1, &drawn).expect("the notes of the call");
        assert_eq!(*noted, render.notes);

        let store = TileStore::open(&folder, crate::TILE_DISK_BYTES).unwrap();
        let second = TileCache::new(1 << 30, Some(store.clone()));
        let tiles = fetch(&second, &Panics, &one, &request).unwrap();
        assert_eq!((tiles.len(), store.reads()), (2, 2), "the tiles from disk");
        assert_eq!(second.notes(&one, 1, &drawn), Some(Arc::clone(&noted)));

        // The engine's next call of a region not in the store gives the same set: no change.
        let calls = render.calls();
        fetch(&second, &render, &one, &need(2, 0, 2, 1)).unwrap();
        assert_eq!(
            render.calls(),
            calls + 1,
            "the region not in the store is drawn"
        );
        assert_eq!(second.notes(&one, 1, &drawn), Some(noted));
        std::fs::remove_dir_all(&folder).ok();
    }
}
