//! The shown inks of a tile: which inks, the display
//! colors multiplied over the engine's composite in its words, one ink alone in black, the view's
//! one image, the live trial's base and apply, the substrate laid last,
//! and the places a tool finds marked over it all.
//!

use ifpdf_view_document::Tilt;

use crate::Region;
use crate::colors::OwnColor;
use crate::cover::{
    CHECKER_CELL, CHECKER_DARK, CHECKER_LIGHT, InkKind, SUBSTRATE_WHITE, Substrate, SubstrateKind,
    checker, tinted,
};
use crate::field::Field;
use crate::light::Overlay;
use crate::tiles::{Tile, TileKey};
use crate::wide::{self, WideColor};

/// One shown ink: its name, when changed its display color, its kind and
/// its opacity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownInk {
    pub name: String,
    /// `None`: its own color, in the engine's composite; `Some`: multiplied over it.
    pub color: Option<WideColor>,
    /// How it is shown; Normal by default.
    pub kind: InkKind,
    /// 0 not opaque, 255 opaque: an Opaque ink's own,
    /// else its kind's. The simple mode shows every Opaque ink as fully opaque.
    pub opacity: u8,
}

/// The inks a composite shows, in print order, the first printed first, on both sides.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShownInks {
    pub inks: Vec<ShownInk>,
    /// One ink alone as a gray film: only with one ink.
    pub black: bool,
    /// The back side is shown: the covering walks the printed inks reversed, and a
    /// clear film's tint covers the whole print.
    pub back: bool,
    /// What the inks are printed on: laid last, never with `black`.
    pub substrate: Substrate,
    /// How the Opaque inks cover.
    pub overlay: Overlay,
}

/// One value of a composite: a word of the wide RGB, or a byte of sRGB.
pub trait Sample: Copy {
    /// Paper's, and an opaque pixel's alpha.
    const WHOLE: Self;
}

impl Sample for u16 {
    const WHOLE: u16 = u16::MAX;
}

impl Sample for u8 {
    const WHOLE: u8 = u8::MAX;
}

/// A tile's composite: 4 values a pixel, opaque, the tile's region. In words of the wide RGB while
/// inks and the substrate are laid on it; then in sRGB of 8 bits, as it is kept and shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Composite<T = u8> {
    pub key: TileKey,
    /// The tile's region: the whole cell, or the part of it that can be shown while the inks are
    /// shifted.
    pub region: Region,
    /// The least k of the tiles it is read from: the key's, or less where a shifted ink comes
    /// from a neighbor of a quick pass.
    pub k: u8,
    pub rgba: Vec<T>,
}

impl Composite<u16> {
    /// The composite in sRGB.
    pub fn srgb(&self) -> Composite {
        Composite {
            key: self.key,
            region: self.region,
            k: self.k,
            rgba: wide::srgb(&self.rgba),
        }
    }
}

impl<T: Sample> Composite<T> {
    /// The composite of `tile`: its pixels under the tile's key, region and k.
    pub fn of(tile: &Tile, rgba: Vec<T>) -> Composite<T> {
        Composite {
            key: tile.key,
            region: tile.region,
            k: tile.key.k,
            rgba,
        }
    }

    /// The composite of `tile` out of this one, of the same tile with its ring
    /// ([`Tile::with_ring`]).
    pub fn crop(&self, tile: &Tile) -> Composite<T> {
        let Region {
            x,
            y,
            width,
            height,
        } = tile.region;
        let mut rgba = vec![T::WHOLE; pixel_count(tile.region) * 4];
        copy_into(&mut rgba, (x, y), width, height, self.region, &self.rgba);
        Composite::of(tile, rgba)
    }
}

/// A color over another, a channel: their product in the words of the wide RGB, the Multiply blend
/// (ISO 32000-2, 11.3.5). An ink's plate is its opacity over an opaque backdrop (11.3.3), so `tint`
/// is the ink's color at the plate's value. The one product of colors: of the inks, of the
/// substrate, of a clear film's tint.
pub(crate) fn times(backdrop: u16, tint: u16) -> u16 {
    let product = u32::from(backdrop) * u32::from(tint);
    ((product + 32767) / 65535) as u16
}

/// One ink alone in black: the gray 255 − v of its plate in sRGB; a tile without the plate is paper.
pub fn black(tile: &Tile, name: &str) -> Composite<u16> {
    let pixels = pixel_count(tile.region);
    let mut rgba = Vec::with_capacity(pixels * 4);
    if let Some(plate) = tile.plate(name) {
        for v in plate.samples.iter().take(pixels) {
            // Both spaces have one curve and one white, so a gray's word is 257 times its byte.
            let gray = u16::from(255 - v) * 257;
            rgba.extend_from_slice(&[gray, gray, gray, u16::MAX]);
        }
    }
    rgba.resize(pixels * 4, u16::MAX);
    Composite::of(tile, rgba)
}

/// Lays each ink of `picked`, by its name and its color's tints, over `rgba`, the tile's composite of
/// the others, one after another. A name the tile lacks adds nothing.
pub(crate) fn fold(rgba: &mut [u16], tile: &Tile, picked: &[(&str, OwnColor)]) {
    fold_row(rgba, &planes(tile, picked, |_| true), 0);
}

/// An ink's plate with its color's tints.
pub(crate) type Plane<'a> = (&'a [u8], &'a [[u16; 3]; 256]);

/// The planes of a `fold` in `tile`, of the inks that it `holds`.
pub(crate) fn planes<'a>(
    tile: &'a Tile,
    fold: &'a [(&str, OwnColor)],
    holds: impl Fn(&str) -> bool,
) -> Vec<Plane<'a>> {
    (fold.iter().filter(|(name, _)| holds(name)))
        .filter_map(|(name, color)| Some((&tile.plate(name)?.samples[..], color.tints())))
        .collect()
}

/// The planes of a fold laid in turn on a run of pixels, `from` the first one's place in the tile.
pub(crate) fn fold_row(rgba: &mut [u16], planes: &[Plane<'_>], from: usize) {
    for (samples, tints) in planes {
        lay_by(
            rgba.as_chunks_mut::<4>().0,
            samples.get(from..).unwrap_or_default(),
            tints,
        );
    }
}

/// Lays one color on `pixels`, each by its sample in `tints`: paper at 0, so nothing there.
fn lay_by(pixels: &mut [[u16; 4]], samples: &[u8], tints: &[[u16; 3]; 256]) {
    for ([red, green, blue, _], v) in pixels.iter_mut().zip(samples) {
        if *v == 0 {
            continue;
        }
        let [by_red, by_green, by_blue] = tint(tints, *v);
        *red = times(*red, by_red);
        *green = times(*green, by_green);
        *blue = times(*blue, by_blue);
    }
}

fn tint(tints: &[[u16; 3]; 256], v: u8) -> [u16; 3] {
    (tints.get(usize::from(v)).copied()).unwrap_or([u16::MAX; 3])
}

fn pixel_count(region: Region) -> usize {
    usize::try_from(u64::from(region.width) * u64::from(region.height)).unwrap_or(0)
}

/// The view's one image: the composites of its tiles copied into one picture of the asked
/// region of the raster of `raster` pixels at `ppi`.
#[derive(Clone, Debug)]
pub struct ViewImage {
    /// The page, from 1.
    pub page: usize,
    pub ppi: u32,
    /// The sides of the raster the image is of: the page's at `ppi` (`Render::raster`), or the
    /// field's with a repeat ([`Field::raster`]).
    pub raster: (u32, u32),
    /// The sides of the page's raster at `ppi`, and where the raster's top left pixel stands on
    /// it ([`Field::corner`]): a turned view turns the image about the page.
    pub sheet: (u32, u32),
    pub corner: [i64; 2],
    /// The angle the page was drawn turned by: the raster is of the box about it.
    ///
    pub tilt: Tilt,
    /// The rectangle of the raster the image shows.
    pub region: Region,
    /// 4 bytes a pixel, `region.width` a row; paper where no tile was placed.
    pub rgba: Vec<u8>,
    /// The least k of the tiles placed (`TileKey::k`); `u8::MAX` for paper alone. Set here only:
    /// the speed test tells a quick pass's picture from the full pass's by it.
    k: u8,
    /// Made from finer tiles in memory, not from the ppi's own ([`ViewImage::of_finer`]).
    stand_in: bool,
}

/// Compares what the image shows: its k is not compared.
impl PartialEq for ViewImage {
    fn eq(&self, other: &ViewImage) -> bool {
        self.page == other.page
            && self.ppi == other.ppi
            && (self.raster, self.sheet, self.corner) == (other.raster, other.sheet, other.corner)
            && self.tilt == other.tilt
            && self.region == other.region
            && self.rgba == other.rgba
    }
}

impl Eq for ViewImage {}

impl ViewImage {
    /// A paper image of `region`.
    pub fn new(page: usize, ppi: u32, field: Field, region: Region) -> ViewImage {
        ViewImage {
            page,
            ppi,
            raster: field.raster,
            sheet: field.sheet,
            corner: field.corner,
            tilt: Tilt::NONE,
            region,
            rgba: vec![255; pixel_count(region) * 4],
            k: u8::MAX,
            stand_in: false,
        }
    }

    /// The image as one of the page drawn turned by `tilt`.
    pub fn at(self, tilt: Tilt) -> ViewImage {
        ViewImage { tilt, ..self }
    }

    /// The least k of the tiles placed in the image; `u8::MAX` when none was.
    pub fn k(&self) -> u8 {
        self.k
    }

    /// A cell's picture: its composite's region of the field,
    /// one copy of the composite, at the composite's k.
    pub fn of_cell(field: Field, composite: &Composite) -> ViewImage {
        let mut rgba = composite.rgba.clone();
        rgba.resize(pixel_count(composite.region) * 4, 255);
        ViewImage {
            page: composite.key.page,
            ppi: composite.key.ppi,
            raster: field.raster,
            sheet: field.sheet,
            corner: field.corner,
            tilt: Tilt::NONE,
            region: composite.region,
            rgba,
            k: composite.k,
            stand_in: false,
        }
    }

    /// A cell's stand-in: the picture of a composite made from
    /// finer tiles. Its k is a rough tile's too, so it says itself what it is.
    pub fn of_finer(field: Field, composite: &Composite) -> ViewImage {
        ViewImage {
            stand_in: true,
            ..ViewImage::of_cell(field, composite)
        }
    }

    /// Whether the picture is a stand-in made from finer tiles.
    pub fn stand_in(&self) -> bool {
        self.stand_in
    }

    /// Copies a cell's composite into the image at the composite's region less the image's origin,
    /// clipped to the image.
    pub fn place(&mut self, composite: &Composite) {
        self.k = self.k.min(composite.k);
        let width = self.region.width;
        let origin = (self.region.x, self.region.y);
        let rows = self.region.height;
        copy_into(
            &mut self.rgba,
            origin,
            width,
            rows,
            composite.region,
            &composite.rgba,
        );
    }
}

/// Copies `rgba` of `region` into `target` of `width` × `rows` pixels whose top left is `origin`,
/// clipped.
fn copy_into<T: Copy>(
    target: &mut [T],
    origin: (u32, u32),
    width: u32,
    rows: u32,
    region: Region,
    rgba: &[T],
) {
    let Some((left, right, top, bottom)) = overlap(origin, width, rows, region) else {
        return;
    };
    let span = (right - left) as usize * 4;
    for y in top..bottom {
        let from =
            ((y - region.y) as usize * region.width as usize + (left - region.x) as usize) * 4;
        let to = ((y - origin.1) as usize * width as usize + (left - origin.0) as usize) * 4;
        if let (Some(source), Some(target)) =
            (rgba.get(from..from + span), target.get_mut(to..to + span))
        {
            target.copy_from_slice(source);
        }
    }
}

/// The overlap of `region` with the rectangle of `width` × `rows` at `origin`: left, right, top,
/// bottom in raster pixels.
pub(crate) fn overlap(
    origin: (u32, u32),
    width: u32,
    rows: u32,
    region: Region,
) -> Option<(u32, u32, u32, u32)> {
    let left = region.x.max(origin.0);
    let right = (region.x + region.width).min(origin.0.saturating_add(width));
    let top = region.y.max(origin.1);
    let bottom = (region.y + region.height).min(origin.1.saturating_add(rows));
    (left < right && top < bottom).then_some((left, right, top, bottom))
}

/// The trial's split: `None` when trying `ink` changes no pixel (not shown: hidden or
/// another ink alone; or alone in black). Else the base's set, the shown inks less `ink` and less
/// every ink with a display color after it in print order; and the fold, `ink`, then those inks,
/// in order.
pub fn trial_split(shown: &ShownInks, ink: &str) -> Option<(ShownInks, Vec<String>)> {
    if shown.black {
        return None;
    }
    let at = shown.inks.iter().position(|shown| shown.name == ink)?;
    let mut base = Vec::with_capacity(shown.inks.len());
    let mut fold = vec![ink.to_string()];
    for (index, shown) in shown.inks.iter().enumerate() {
        if index == at {
            continue;
        }
        if index > at && shown.color.is_some() {
            fold.push(shown.name.clone());
        } else {
            base.push(shown.clone());
        }
    }
    Some((
        ShownInks {
            inks: base,
            black: false,
            back: shown.back,
            substrate: shown.substrate,
            overlay: shown.overlay,
        },
        fold,
    ))
}

/// What lies beneath a tile's composite: the share of the substrate left uncovered
/// per tile sample (`None`: 255 everywhere), the substrate and the side.
#[derive(Clone, Copy, Debug)]
pub struct Beneath<'a> {
    pub share: Option<&'a [u8]>,
    pub substrate: &'a Substrate,
    pub back: bool,
}

/// The substrate's colors for one call, taken once, each as its tints by the share left
/// uncovered, a straight line from paper: flat, or a clear film's two cells, tinted on the front and
/// untinted with the tint over them on the back side.
pub(crate) struct Lay {
    back: bool,
    /// The flat color, or the tint.
    tint: OwnColor,
    /// The light and the dark cell of a clear film.
    cells: Option<[OwnColor; 2]>,
}

impl Lay {
    /// `None` when laying the substrate is the identity (white paper).
    pub(crate) fn of(beneath: &Beneath<'_>) -> Option<Lay> {
        let substrate = beneath.substrate;
        if substrate.white() {
            return None;
        }
        let clear = substrate.kind == SubstrateKind::Clear;
        let back = clear && beneath.back;
        let tint = if back {
            SUBSTRATE_WHITE
        } else {
            substrate.color
        };
        let cell = |value: u8| OwnColor::straight(tinted(value, tint));
        Some(Lay {
            back,
            tint: OwnColor::straight(WideColor::from_srgb(substrate.color)),
            cells: clear.then(|| [CHECKER_LIGHT, CHECKER_DARK].map(cell)),
        })
    }

    /// The substrate's color at raster (`x`, `y`), and how many pixels of the row from there on have
    /// it.
    fn run(&self, x: u32, y: u32) -> (&OwnColor, usize) {
        let Some([light, dark]) = &self.cells else {
            return (&self.tint, usize::MAX);
        };
        let rest = (CHECKER_CELL - x % CHECKER_CELL) as usize;
        if checker(x, y) == CHECKER_DARK {
            (dark, rest)
        } else {
            (light, rest)
        }
    }

    /// Lays the substrate under a row of pixels from raster (`x`, `y`) on, each by its own `share`;
    /// without one, by the whole. Over the back side of a clear film then its tint, whole.
    pub(crate) fn row(&self, row: &mut [u16], share: Option<&[u8]>, mut x: u32, y: u32) {
        let mut row = row.as_chunks_mut::<4>().0;
        let mut at = 0;
        while !row.is_empty() {
            let (color, run) = self.run(x, y);
            let (pixels, rest) = row.split_at_mut(run.min(row.len()));
            match share.and_then(|share| share.get(at..at + pixels.len())) {
                Some(share) => lay_by(pixels, share, color.tints()),
                None => lay_whole(pixels, color.solid()),
            }
            if self.back {
                lay_whole(pixels, self.tint.solid());
            }
            at += pixels.len();
            x += pixels.len() as u32;
            row = rest;
        }
    }
}

/// Lays one color on `pixels`, whole.
pub(crate) fn lay_whole(pixels: &mut [[u16; 4]], color: WideColor) {
    let [by_red, by_green, by_blue] = color.words();
    for [red, green, blue, _] in pixels {
        *red = times(*red, by_red);
        *green = times(*green, by_green);
        *blue = times(*blue, by_blue);
    }
}

/// Lays the substrate under a composite of `region`, after its inks: over each pixel the
/// substrate's color at its place on the raster, by the share left uncovered there; skipped on white
/// paper. Alpha stays.
pub fn on_substrate(rgba: &mut [u16], region: Region, beneath: &Beneath<'_>) {
    let Some(lay) = Lay::of(beneath) else {
        return;
    };
    let width = region.width.max(1) as usize;
    for ((y, row), at) in (region.y..)
        .zip(rgba.chunks_mut(width * 4))
        .zip((0..).step_by(width))
    {
        let share = beneath.share.and_then(|share| share.get(at..at + width));
        lay.row(row, share, region.x, y);
    }
}

/// A trial's move: each plane of the `fold` in turn over the tile's base (`base`, the composite
/// of [`trial_split`]'s set), then the substrate laid under it as [`on_substrate`] lays it, both as
/// the composite after the trial has them; then in sRGB at the tile's place in `band`, rows of an
/// image `width` pixels wide whose top left is `band_origin` in raster pixels, clipped to the band.
/// On an edge the base has the mix of its own inks alone and the fold is laid on it ink by ink: once
/// the trial ends, its composite has the mix of them all.
pub fn apply_trial(
    base: &Composite<u16>,
    tile: &Tile,
    fold: &[(&str, OwnColor)],
    beneath: &Beneath<'_>,
    band: &mut [u8],
    band_origin: (u32, u32),
    width: u32,
) {
    let width = width.max(1);
    let rows = u32::try_from(band.len() / (width as usize * 4)).unwrap_or(u32::MAX);
    let Some((left, right, top, bottom)) = overlap(band_origin, width, rows, tile.region) else {
        return;
    };
    let planes = planes(tile, fold, |_| true);
    let lay = Lay::of(beneath);
    let count = (right - left) as usize;
    let mut row = vec![0; count * 4];
    for y in top..bottom {
        let from = (y - tile.region.y) as usize * tile.region.width as usize
            + (left - tile.region.x) as usize;
        let to =
            ((y - band_origin.1) as usize * width as usize + (left - band_origin.0) as usize) * 4;
        let (Some(base), Some(out)) = (
            base.rgba.get(from * 4..(from + count) * 4),
            band.get_mut(to..to + count * 4),
        ) else {
            continue;
        };
        row.copy_from_slice(base);
        fold_row(&mut row, &planes, from);
        if let Some(lay) = &lay {
            let share = beneath
                .share
                .and_then(|share| share.get(from..from + count));
            lay.row(&mut row, share, left, y);
        }
        wide::srgb_into(&row, out);
    }
}

/// Total ink coverage's default color for its marks, the places over the total coverage limit:
/// the first of the ready colors of the marks, which the user may change.
pub const OVER: [u8; 3] = [220, 0, 0];

/// How a marking looks: which bytes of its mask take a
/// color, and which.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// The color of a pixel by its byte in the mask, in the display's sRGB; `None`: not marked.
    colors: [Option<[u8; 3]>; 256],
    /// How much of the artwork's own color the pixels not marked keep, in percent: 100 as it is, 0
    /// white; above 100 reads as 100.
    pub artwork: u8,
}

impl Look {
    /// One color for every byte but 0.
    pub fn one(color: [u8; 3], artwork: u8) -> Look {
        let mut colors = [Some(color); 256];
        colors[0] = None;
        Look { colors, artwork }
    }

    /// A color, or none, for each byte.
    pub fn table(colors: [Option<[u8; 3]>; 256], artwork: u8) -> Look {
        Look { colors, artwork }
    }

    /// The color of the pixels whose byte in the mask is `byte`; `None`: they are not marked.
    pub fn color(&self, byte: u8) -> Option<[u8; 3]> {
        self.colors.get(usize::from(byte)).copied().flatten()
    }

    /// A channel of a pixel not marked: 255 − ⌊(255 − c) · artwork / 100⌋.
    ///
    fn pale(&self, c: u8) -> u8 {
        let kept = u16::from(255 - c) * u16::from(self.artwork.min(100)) / 100;
        255 - u8::try_from(kept).unwrap_or(u8::MAX)
    }

    /// [`Look::pale`] of each value of a channel.
    fn paleness(&self) -> [u8; 256] {
        std::array::from_fn(|c| self.pale(u8::try_from(c).unwrap_or(u8::MAX)))
    }
}

/// Marks `mask` (a byte a pixel of `region`) in `rgba`, rows of `width` pixels whose top left is
/// `origin`, clipped: a pixel takes the color `look` has for its byte; where there is
/// none, the paleness of its artwork. Alpha stays. The last step over a picture, once a pixel.
pub fn mark_over(
    region: Region,
    mask: &[u8],
    look: &Look,
    rgba: &mut [u8],
    origin: (u32, u32),
    width: u32,
) {
    let rows = u32::try_from(rgba.len() / (width.max(1) as usize * 4)).unwrap_or(u32::MAX);
    let Some((left, right, top, bottom)) = overlap(origin, width, rows, region) else {
        return;
    };
    let span = (right - left) as usize;
    let paleness = look.paleness();
    let pale = |c: u8| paleness.get(usize::from(c)).copied().unwrap_or(c);
    for y in top..bottom {
        let from = (y - region.y) as usize * region.width as usize + (left - region.x) as usize;
        let to = ((y - origin.1) as usize * width as usize + (left - origin.0) as usize) * 4;
        let (Some(mask), Some(row)) =
            (mask.get(from..from + span), rgba.get_mut(to..to + span * 4))
        else {
            continue;
        };
        for (pixel, byte) in row.as_chunks_mut::<4>().0.iter_mut().zip(mask) {
            let [r, g, b, a] = *pixel;
            let [r, g, b] = match look.color(*byte) {
                Some(color) => color,
                None => [r, g, b].map(pale),
            };
            *pixel = [r, g, b, a];
        }
    }
}

/// Fades the artwork of a mode with outlines
/// in `rgba`, rows of `width` pixels whose top left is `origin`, clipped: each pixel of `region`
/// faded as a marking's pixels not marked are (`artwork`, [`Look::artwork`]). Alpha stays.
/// View's own marks go over it, the outlines last ([`outline_over`]).
pub fn fade_over(region: Region, artwork: u8, rgba: &mut [u8], origin: (u32, u32), width: u32) {
    let rows = u32::try_from(rgba.len() / (width.max(1) as usize * 4)).unwrap_or(u32::MAX);
    let Some((left, right, top, bottom)) = overlap(origin, width, rows, region) else {
        return;
    };
    let span = (right - left) as usize;
    let paleness = Look::table([None; 256], artwork).paleness();
    let pale = |c: u8| paleness.get(usize::from(c)).copied().unwrap_or(c);
    for y in top..bottom {
        let to = ((y - origin.1) as usize * width as usize + (left - origin.0) as usize) * 4;
        let Some(row) = rgba.get_mut(to..to + span * 4) else {
            continue;
        };
        for pixel in row.as_chunks_mut::<4>().0.iter_mut() {
            let [r, g, b, a] = *pixel;
            let [r, g, b] = [r, g, b].map(pale);
            *pixel = [r, g, b, a];
        }
    }
}

/// Lays a mode's outlines over `rgba`, rows of `width`
/// pixels whose top left is `origin`, clipped: each pixel of `region` toward black by its byte in
/// `mask`, the line's coverage, over the artwork [`fade_over`] faded. Alpha stays.
pub fn outline_over(region: Region, mask: &[u8], rgba: &mut [u8], origin: (u32, u32), width: u32) {
    let rows = u32::try_from(rgba.len() / (width.max(1) as usize * 4)).unwrap_or(u32::MAX);
    let Some((left, right, top, bottom)) = overlap(origin, width, rows, region) else {
        return;
    };
    let span = (right - left) as usize;
    for y in top..bottom {
        let from = (y - region.y) as usize * region.width as usize + (left - region.x) as usize;
        let to = ((y - origin.1) as usize * width as usize + (left - origin.0) as usize) * 4;
        let (Some(mask), Some(row)) =
            (mask.get(from..from + span), rgba.get_mut(to..to + span * 4))
        else {
            continue;
        };
        for (pixel, coverage) in row.as_chunks_mut::<4>().0.iter_mut().zip(mask) {
            let [r, g, b, a] = *pixel;
            let keep = 255 - u32::from(*coverage);
            let [r, g, b] = [r, g, b].map(|c| {
                let out = (u32::from(c) * keep + 127) / 255;
                u8::try_from(out).unwrap_or(u8::MAX)
            });
            *pixel = [r, g, b, a];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PREVIEW_OPTIONS;
    use crate::testing::overprinted;
    use crate::tiles::{Plate, TileKey};

    const KRAFT: Substrate = Substrate {
        kind: SubstrateKind::Paper,
        color: [190, 150, 105],
    };

    fn clear(tint: [u8; 3]) -> Substrate {
        Substrate {
            kind: SubstrateKind::Clear,
            color: tint,
        }
    }

    fn region(x: u32, y: u32, width: u32, height: u32) -> Region {
        Region {
            x,
            y,
            width,
            height,
        }
    }

    /// `pixels` white pixels.
    fn white<T: Sample>(pixels: usize) -> Vec<T> {
        vec![T::WHOLE; pixels * 4]
    }

    fn rgb(rgba: &[u8], at: usize) -> [u8; 3] {
        [rgba[at * 4], rgba[at * 4 + 1], rgba[at * 4 + 2]]
    }

    /// White pixels of `region` on `substrate`, in sRGB.
    fn laid(region: Region, share: Option<&[u8]>, substrate: &Substrate, back: bool) -> Vec<u8> {
        let mut rgba = white(pixel_count(region));
        let beneath = Beneath {
            share,
            substrate,
            back,
        };
        on_substrate(&mut rgba, region, &beneath);
        wide::srgb(&rgba)
    }

    /// The two lie at most a level apart: the one rounded at every product, the other at the end.
    fn near(one: [u8; 3], other: [u8; 3], what: &str) {
        let apart = one.iter().zip(other).map(|(a, b)| a.abs_diff(b));
        assert!(apart.max() <= Some(1), "{what}: {one:?}, not {other:?}");
    }

    /// the checker and the substrate step.
    #[test]
    fn the_checker_and_the_substrate_step() {
        // (a) kraft under three white pixels, by the share.
        let rgba = laid(region(0, 0, 3, 1), Some(&[0, 127, 255]), &KRAFT, false);
        assert_eq!(rgb(&rgba, 0), [255, 255, 255], "(a) covered");
        near(
            rgb(&rgba, 1),
            overprinted(&[(KRAFT.color, 127)]),
            "(a) half covered",
        );
        assert_eq!(rgb(&rgba, 2), [190, 150, 105], "(a) uncovered");
        assert!(rgba.chunks(4).all(|pixel| pixel[3] == 255), "(a) alpha");
        let rgba = laid(region(0, 0, 3, 1), None, &KRAFT, false);
        assert!(
            rgba.chunks(4).all(|pixel| pixel == [190, 150, 105, 255]),
            "(a) no share: kraft"
        );

        // (b) clear film's checker, anchored at the raster's (0, 0).
        let film = clear([200, 150, 100]);
        let (light, dark) = ([188, 141, 94], [160, 120, 80]);
        let place = region(8, 0, 32, 17);
        let rgba = laid(place, None, &film, false);
        let at = |x: u32, y: u32| rgb(&rgba, (y * 32 + (x - 8)) as usize);
        for x in 8..16 {
            assert_eq!(at(x, 0), light, "(b) row 0, x {x}");
            assert_eq!(at(x, 16), dark, "(b) row 16, x {x}");
        }
        for x in 16..40 {
            // The last cell is cut by the region's end.
            let (first, next) = if x < 32 { (dark, light) } else { (light, dark) };
            assert_eq!(at(x, 0), first, "(b) row 0, x {x}");
            assert_eq!(at(x, 16), next, "(b) row 16, x {x}");
        }
        assert!(rgba.chunks(4).all(|pixel| pixel[3] == 255), "(b) alpha");

        // (c) the trial's apply on clear film, into a band whose origin is (8, 0).
        let film = clear([255, 34, 255]);
        let (width, height) = (32u32, 17u32);
        let pixels = (width * height) as usize;
        let tile = Tile {
            key: TileKey {
                hash: [0; 32],
                options: PREVIEW_OPTIONS,
                page: 1,
                ppi: 72,
                k: 1,
                column: 0,
                row: 0,
            },
            region: region(0, 0, width, height),
            plates: vec![Plate::new("F", None, vec![200; pixels])],
            lines: None,
            ring: None,
            free: false,
        };
        let base = Composite::of(&tile, white(pixels));
        let share: Vec<u8> = (0..pixels)
            .map(|at| if at as u32 % width < 24 { 255 } else { 0 })
            .collect();
        let gray = [128, 128, 128];
        let band_origin = (8, 0);
        let mut band = vec![0u8; pixels * 4];
        let beneath = Beneath {
            share: Some(&share),
            substrate: &film,
            back: false,
        };
        apply_trial(
            &base,
            &tile,
            &[("F", OwnColor::straight(WideColor::from_srgb(gray)))],
            &beneath,
            &mut band,
            band_origin,
            width,
        );
        for y in 0..height {
            for x in 8..width {
                let at = (y * width + x) as usize;
                let u = share[at];
                let s = film.at(x, y);
                let to = (y * width + x - band_origin.0) as usize;
                let want = overprinted(&[(gray, 200), (s, u)]);
                near(rgb(&band, to), want, &format!("(c) raster ({x}, {y})"));
                assert_eq!(band[to * 4 + 3], 255, "(c) alpha");
            }
        }

        // (d) the back side of clear film: its tint over the whole print.
        let film = clear([200, 150, 100]);
        let two = region(0, 0, 2, 1);
        let rgba = laid(two, Some(&[0, 255]), &film, true);
        assert_eq!(rgb(&rgba, 0), [200, 150, 100], "(d) back, covered");
        assert_eq!(rgb(&rgba, 1), [188, 141, 94], "(d) back, uncovered");
        let rgba = laid(two, Some(&[0, 255]), &film, false);
        assert_eq!(rgb(&rgba, 0), [255, 255, 255], "(d) front, covered");
        assert_eq!(rgb(&rgba, 1), [188, 141, 94], "(d) front, uncovered");
        let rgba = laid(region(0, 0, 1, 1), Some(&[0]), &KRAFT, true);
        assert_eq!(rgb(&rgba, 0), [255, 255, 255], "(d) kraft on the back");
    }

    /// the outline over a picture at Fading 75 (artwork 25): black where
    /// the line covers the pixel, the pixel as a marking leaves it unmarked where nothing does,
    /// darker step by step between.
    #[test]
    fn outlines_over_the_artwork() {
        let artwork: Vec<[u8; 4]> = vec![
            [0, 0, 0, 255],
            [255, 255, 255, 255],
            [30, 140, 220, 255],
            [255, 0, 128, 90],
        ];
        let coverage = [0u8, 64, 128, 192, 255];
        let picture: Vec<u8> = (coverage.iter())
            .flat_map(|_| artwork.iter().flatten().copied())
            .collect();
        let mask: Vec<u8> = (coverage.iter())
            .flat_map(|byte| std::iter::repeat_n(*byte, artwork.len()))
            .collect();
        let rows = region(0, 0, artwork.len() as u32, coverage.len() as u32);
        let mut faded = picture.clone();
        mark_over(rows, &[0; 20], &Look::one(OVER, 25), &mut faded, (0, 0), 4);
        let mut rgba = picture.clone();
        fade_over(rows, 25, &mut rgba, (0, 0), 4);
        outline_over(rows, &mask, &mut rgba, (0, 0), 4);
        for x in 0..artwork.len() {
            let at = |row: usize| row * artwork.len() + x;
            assert_eq!(rgb(&rgba, at(0)), rgb(&faded, at(0)), "no line, pixel {x}");
            assert_eq!(rgb(&rgba, at(4)), [0, 0, 0], "a whole line, pixel {x}");
            for row in 0..coverage.len() {
                assert_eq!(rgba[at(row) * 4 + 3], artwork[x][3], "alpha");
            }
            for (row, byte) in coverage.iter().enumerate().skip(1) {
                let [before, now] = [rgb(&rgba, at(row - 1)), rgb(&rgba, at(row))];
                for (now, before) in now.iter().zip(before) {
                    assert!(
                        *now <= before && (before == 0 || *now < before),
                        "pixel {x}, coverage {byte}: {now} after {before}"
                    );
                }
            }
        }
    }

    /// the marking over a picture. Every value of a channel, not marked and
    /// marked in turn, by each look; a region reaching past the picture is clipped.
    #[test]
    fn a_marking_by_its_look() {
        // Row 0 is not marked, row 1 is: pixel x holds x, 255 − x and 7, alpha x.
        let rows = region(0, 0, 256, 2);
        let channels = |x: u8| [x, 255 - x, 7];
        let picture: Vec<u8> = [0, 1]
            .iter()
            .flat_map(|_| 0..=255u8)
            .flat_map(|x| {
                let [r, g, b] = channels(x);
                [r, g, b, x]
            })
            .collect();
        let mask: Vec<u8> = (0..512).map(|at| if at < 256 { 0 } else { 255 }).collect();
        let check = |color: [u8; 3], artwork: u8, pale: &dyn Fn(u8) -> u8| {
            let mut rgba = picture.clone();
            let look = Look::one(color, artwork);
            mark_over(rows, &mask, &look, &mut rgba, (0, 0), 256);
            for x in 0..=255u8 {
                let (at, marked) = (usize::from(x), 256 + usize::from(x));
                let name = format!("{color:?} at {artwork}, {x}");
                assert_eq!(rgb(&rgba, at), channels(x).map(pale), "{name}");
                assert_eq!(rgb(&rgba, marked), color, "{name} marked");
                assert_eq!([rgba[at * 4 + 3], rgba[marked * 4 + 3]], [x, x], "alpha");
            }
        };
        let blue = [0, 70, 255];

        check(OVER, 50, &|c| 128 + c / 2);
        check(blue, 100, &|c| c);
        check(blue, 0, &|_| 255);
        check(blue, 25, &|c| {
            255 - (f64::from(255 - c) * 0.25).floor() as u8
        });

        // A table with colors at 2 and at 4 over a mask of 0 to 5: the other bytes pale.
        let mut colors = [None; 256];
        (colors[2], colors[4]) = (Some(OVER), Some(blue));
        let mut rgba = [40, 80, 120, 9].repeat(6);
        let look = Look::table(colors, 50);
        let mask = [0, 1, 2, 3, 4, 5];
        mark_over(region(0, 0, 6, 1), &mask, &look, &mut rgba, (0, 0), 6);
        let pale = [148, 168, 188];
        assert_eq!(
            [0, 1, 2, 3, 4, 5].map(|at| rgb(&rgba, at)),
            [pale, pale, OVER, pale, blue, pale],
            "by the byte"
        );

        // A region of 3 × 3 at (1, 1) over a picture of 2 × 2 at (2, 2): its last four pixels.
        let mut rgba = white(4);
        let mask = [0, 0, 0, 0, 255, 0, 0, 0, 255];
        mark_over(
            region(1, 1, 3, 3),
            &mask,
            &Look::one(blue, 0),
            &mut rgba,
            (2, 2),
            2,
        );
        let paper = [255, 255, 255];
        assert_eq!(
            [0, 1, 2, 3].map(|at| rgb(&rgba, at)),
            [blue, paper, paper, blue],
            "clipped"
        );
    }
}
