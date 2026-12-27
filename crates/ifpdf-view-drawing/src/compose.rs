//! The shown inks of a tile: which inks, the display
//! colors multiplied over the engine's composite, one ink alone in black, the view's one image,
//! the live trial's base and apply, the substrate laid last,
//! and the places a tool finds marked over it all.
//!

use crate::Region;
use crate::cover::{CHECKER_CELL, InkKind, Substrate, SubstrateKind, checker, tinted};
use crate::field::Field;
use crate::light::Overlay;
use crate::tiles::{Tile, TileKey};

/// One shown ink: its name, when changed its display color in the display's sRGB, its kind and
/// its opacity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownInk {
    pub name: String,
    /// `None`: its own color, in the engine's sum; `Some`: multiplied over it.
    pub color: Option<[u8; 3]>,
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

/// A tile's composite: 4 bytes a pixel, alpha 255, the tile's region.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Composite {
    pub key: TileKey,
    /// The tile's region: the whole cell, or the part of it that can be shown while the inks are
    /// shifted.
    pub region: Region,
    /// The least k of the tiles it is read from: the key's, or less where a shifted ink comes
    /// from a neighbor of a quick pass.
    pub k: u8,
    pub rgba: Vec<u8>,
}

impl Composite {
    /// The composite of `tile`: its pixels under the tile's key, region and k.
    pub fn of(tile: &Tile, rgba: Vec<u8>) -> Composite {
        Composite {
            key: tile.key,
            region: tile.region,
            k: tile.key.k,
            rgba,
        }
    }

    /// The composite of `tile` out of this one, of the same tile with its ring
    /// ([`Tile::with_ring`]).
    pub fn crop(&self, tile: &Tile) -> Composite {
        let Region {
            x,
            y,
            width,
            height,
        } = tile.region;
        let mut rgba = vec![u8::MAX; pixel_count(tile.region) * 4];
        copy_into(&mut rgba, (x, y), width, height, self.region, &self.rgba);
        Composite::of(tile, rgba)
    }
}





pub fn blend(backdrop: u8, v: u8, color: u8) -> u8 {
    let backdrop = u32::from(backdrop);
    let cover = u32::from(v) * (255 - u32::from(color));
    let out = (backdrop * (65025 - cover) + 32512) / 65025;
    u8::try_from(out).unwrap_or(u8::MAX)
}

/// One ink alone in black: sRGB 255 − v of its plate in R, G and B; a tile without the plate is
/// paper.
pub fn black(tile: &Tile, name: &str) -> Composite {
    let pixels = pixel_count(tile.region);
    let mut rgba = Vec::with_capacity(pixels * 4);
    match tile.plate(name) {
        Some(plate) => {
            for v in plate.samples.iter().take(pixels) {
                let gray = 255 - v;
                rgba.extend_from_slice(&[gray, gray, gray, 255]);
            }
            rgba.resize(pixels * 4, 255);
        }
        None => rgba.resize(pixels * 4, 255),
    }
    Composite::of(tile, rgba)
}

/// Multiplies each shown ink with a display color over `rgba` (the tile's composite of the
/// others), in print order, by [`blend`]. A shown name the tile lacks adds nothing.
pub fn fold(rgba: &mut [u8], tile: &Tile, shown: &ShownInks) {
    for ink in &shown.inks {
        let (Some(color), Some(plate)) = (ink.color, tile.plate(&ink.name)) else {
            continue;
        };
        multiply(rgba, &plate.samples, color);
    }
}

/// Multiplies one plate of display color `color` over `rgba`.
fn multiply(rgba: &mut [u8], samples: &[u8], color: [u8; 3]) {
    for (pixel, v) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(samples) {
        if *v == 0 {
            continue;
        }
        for (channel, c) in pixel.iter_mut().zip(color) {
            *channel = blend(*channel, *v, c);
        }
    }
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
            region,
            rgba: vec![255; pixel_count(region) * 4],
            k: u8::MAX,
            stand_in: false,
        }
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
fn copy_into(
    target: &mut [u8],
    origin: (u32, u32),
    width: u32,
    rows: u32,
    region: Region,
    rgba: &[u8],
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

/// The substrate's colors for one call, taken once: flat, or a clear film's two
/// cells, tinted on the front and untinted with the tint over them on the back side.
pub(crate) struct Lay {
    clear: bool,
    back: bool,
    tint: [u8; 3],
    light: [u8; 3],
    dark: [u8; 3],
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
        let cell = |value: u8| {
            if back {
                [value; 3]
            } else {
                tinted(value, substrate.color)
            }
        };
        Some(Lay {
            clear,
            back,
            tint: substrate.color,
            light: cell(crate::cover::CHECKER_LIGHT),
            dark: cell(crate::cover::CHECKER_DARK),
        })
    }

    /// The substrate's color at raster (`x`, `y`), and how many pixels of the row from there on have
    /// it.
    fn run(&self, x: u32, y: u32) -> ([u8; 3], usize) {
        if !self.clear {
            return (self.tint, usize::MAX);
        }
        let rest = (CHECKER_CELL - x % CHECKER_CELL) as usize;
        if checker(x, y) == crate::cover::CHECKER_DARK {
            (self.dark, rest)
        } else {
            (self.light, rest)
        }
    }

    /// Lays the substrate under one pixel at raster (`x`, `y`) with share `u`: per channel
    /// blend(out, u, s); on the back side of clear film blend(blend(out, u, cell), 255, tint).
    pub(crate) fn pixel(&self, pixel: &mut [u8; 4], u: u8, x: u32, y: u32) {
        let (s, _) = self.run(x, y);
        for (channel, s) in pixel.iter_mut().zip(s) {
            *channel = blend(*channel, u, s);
        }
        if self.back {
            for (channel, c) in pixel.iter_mut().zip(self.tint) {
                *channel = blend(*channel, 255, c);
            }
        }
    }
}

/// Lays the substrate under a composite of `region`, after its colors: per pixel and
/// channel blend(out, u, s), u the share at the pixel's sample and s the substrate at its raster
/// pixel, by runs of one color; skipped on white paper. Alpha stays.
pub fn on_substrate(rgba: &mut [u8], region: Region, beneath: &Beneath<'_>) {
    let Some(lay) = Lay::of(beneath) else {
        return;
    };
    let width = region.width.max(1) as usize;
    let rows = rgba.as_chunks_mut::<4>().0.chunks_mut(width);
    for (y, mut row) in (region.y..).zip(rows) {
        let mut at = (y - region.y) as usize * width;
        let mut x = region.x;
        while !row.is_empty() {
            let (s, run) = lay.run(x, y);
            let (pixels, rest) = row.split_at_mut(run.min(row.len()));
            let share = (beneath.share).and_then(|share| share.get(at..at + pixels.len()));
            under(pixels, share, s);
            if lay.back {
                under(pixels, None, lay.tint);
            }
            at += pixels.len();
            x += pixels.len() as u32;
            row = rest;
        }
    }
}

/// Lays one color `s` under `pixels`, each by its own `share`; without one, by the whole.
fn under(pixels: &mut [[u8; 4]], share: Option<&[u8]>, s: [u8; 3]) {
    let lay = |[r, g, b, _]: &mut [u8; 4], u: u8| {
        *r = blend(*r, u, s[0]);
        *g = blend(*g, u, s[1]);
        *b = blend(*b, u, s[2]);
    };
    match share {
        Some(share) => (pixels.iter_mut().zip(share)).for_each(|(pixel, u)| lay(pixel, *u)),
        None => pixels.iter_mut().for_each(|pixel| lay(pixel, 255)),
    }
}

/// A trial's move: [`blend`] of each fold plane in turn over the tile's base (`base`, the
/// composite of [`trial_split`]'s set), then the substrate laid under it as [`on_substrate`]
/// lays it at the raster pixel written, written at the tile's place in `band`, rows
/// of an image `width` pixels wide whose top left is `band_origin` in raster pixels, clipped to
/// the band. On white paper, where the planes are 0, the base's bytes. On an edge the base has the
/// mix of its own inks alone and the fold is laid on it ink by ink: once the trial ends, its
/// composite has the mix of them all.
pub fn apply_trial(
    base: &Composite,
    tile: &Tile,
    fold: &[(&str, [u8; 3])],
    beneath: &Beneath<'_>,
    band: &mut [u8],
    band_origin: (u32, u32),
    width: u32,
) {
    let rows = u32::try_from(band.len() / (width.max(1) as usize * 4)).unwrap_or(u32::MAX);
    let Some((left, right, top, bottom)) = overlap(band_origin, width, rows, tile.region) else {
        return;
    };
    let planes: Vec<(&[u8], [u8; 3])> = fold
        .iter()
        .filter_map(|(name, color)| {
            tile.plate(name)
                .map(|plate| (plate.samples.as_slice(), *color))
        })
        .collect();
    let lay = Lay::of(beneath);
    let tile_width = tile.region.width as usize;
    for y in top..bottom {
        let row = (y - tile.region.y) as usize * tile_width;
        let out = (y - band_origin.1) as usize * width as usize;
        for x in left..right {
            let at = row + (x - tile.region.x) as usize;
            let Some(mut pixel) = base
                .rgba
                .get(at * 4..at * 4 + 4)
                .and_then(|pixel| <[u8; 4]>::try_from(pixel).ok())
            else {
                continue;
            };
            for (samples, color) in &planes {
                let v = samples.get(at).copied().unwrap_or(0);
                if v == 0 {
                    continue;
                }
                for (channel, c) in pixel.iter_mut().zip(color) {
                    *channel = blend(*channel, v, *c);
                }
            }
            if let Some(lay) = &lay {
                let u = beneath
                    .share
                    .map_or(255, |share| share.get(at).copied().unwrap_or(255));
                lay.pixel(&mut pixel, u, x, y);
            }
            let to = (out + (x - band_origin.0) as usize) * 4;
            if let Some(target) = band.get_mut(to..to + 4) {
                target.copy_from_slice(&pixel);
            }
        }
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
    fn white(pixels: usize) -> Vec<u8> {
        vec![255; pixels * 4]
    }

    fn rgb(rgba: &[u8], at: usize) -> [u8; 3] {
        [rgba[at * 4], rgba[at * 4 + 1], rgba[at * 4 + 2]]
    }

    fn lay(
        rgba: &mut [u8],
        region: Region,
        share: Option<&[u8]>,
        substrate: &Substrate,
        back: bool,
    ) {
        let beneath = Beneath {
            share,
            substrate,
            back,
        };
        on_substrate(rgba, region, &beneath);
    }

    /// the checker and the substrate step.
    #[test]
    fn the_checker_and_the_substrate_step() {
        // (a) kraft under three white pixels, by the share.
        let mut rgba = white(3);
        lay(
            &mut rgba,
            region(0, 0, 3, 1),
            Some(&[0, 127, 255]),
            &KRAFT,
            false,
        );
        assert_eq!(rgb(&rgba, 0), [255, 255, 255], "(a) covered");
        let half = KRAFT.color.map(|c| blend(255, 127, c));
        assert_eq!(rgb(&rgba, 1), half, "(a) half covered");
        assert_eq!(rgb(&rgba, 2), [190, 150, 105], "(a) uncovered");
        assert!(rgba.chunks(4).all(|pixel| pixel[3] == 255), "(a) alpha");
        let mut rgba = white(3);
        lay(&mut rgba, region(0, 0, 3, 1), None, &KRAFT, false);
        assert!(
            rgba.chunks(4).all(|pixel| pixel == [190, 150, 105, 255]),
            "(a) no share: kraft"
        );

        // (b) clear film's checker, anchored at the raster's (0, 0).
        let film = clear([200, 150, 100]);
        let (light, dark) = ([188, 141, 94], [160, 120, 80]);
        let place = region(8, 0, 32, 17);
        let mut rgba = white(32 * 17);
        lay(&mut rgba, place, None, &film, false);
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
            plates: vec![Plate {
                name: "F".to_string(),
                equivalent: None,
                samples: vec![200; pixels],
            }],
            lines: None,
            ring: None,
        };
        let base = Composite::of(&tile, white(pixels));
        let share: Vec<u8> = (0..pixels)
            .map(|at| if at as u32 % width < 24 { 255 } else { 0 })
            .collect();
        let gray = [128, 128, 128];
        // At raster (8, 0) the two orders differ by rounding alone.
        let (s, v) = (film.at(8, 0), 200);
        let after = (0..3).map(|c| blend(blend(255, v, gray[c]), 255, s[c]));
        let before = (0..3).map(|c| blend(blend(255, 255, s[c]), v, gray[c]));
        assert!(after.ne(before), "(c) the orders differ at (8, 0)");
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
            &[("F", gray)],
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
                let want: Vec<u8> = (0..3)
                    .map(|c| blend(blend(255, v, gray[c]), u, s[c]))
                    .chain([255])
                    .collect();
                let to = ((y * width + x - band_origin.0) * 4) as usize;
                assert_eq!(band[to..to + 4], want[..], "(c) raster ({x}, {y})");
            }
        }

        // (d) the back side of clear film: its tint over the whole print.
        let film = clear([200, 150, 100]);
        let two = region(0, 0, 2, 1);
        let mut rgba = white(2);
        lay(&mut rgba, two, Some(&[0, 255]), &film, true);
        assert_eq!(rgb(&rgba, 0), [200, 150, 100], "(d) back, covered");
        assert_eq!(rgb(&rgba, 1), [188, 141, 94], "(d) back, uncovered");
        let mut rgba = white(2);
        lay(&mut rgba, two, Some(&[0, 255]), &film, false);
        assert_eq!(rgb(&rgba, 0), [255, 255, 255], "(d) front, covered");
        assert_eq!(rgb(&rgba, 1), [188, 141, 94], "(d) front, uncovered");
        let mut rgba = white(1);
        lay(&mut rgba, region(0, 0, 1, 1), Some(&[0]), &KRAFT, true);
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
