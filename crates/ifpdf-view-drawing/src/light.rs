//! The Simulation mode's covering: an Opaque ink of any opacity
//! hides a share of what is printed before it, and the shares of the pixel are mixed as light, as
//! a halftone or a translucent film mixes them. The picture of each covering ink with all that is
//! printed after it, a level, is a composite like any other; the levels are mixed by the shares
//! the opacities leave. The Technical and the Varnish inks keep the simple rule (`cover.rs`).

use std::sync::OnceLock;

use ifpdf_view_document::Document;

use crate::compose::{Beneath, Composite, Lay, ShownInk, ShownInks, blend, on_substrate, overlap};
use crate::cover::{
    Covered, InkKind, SUBSTRATE_WHITE, Substrate, SubstrateKind, cover, covered, laid, walk,
};
use crate::tiles::{Plate, Tile};
use crate::{DrawError, Render, edge};

/// The whole of a pixel, 255 · 255: an opacity of 255 at a plate value of 255.
const WHOLE: u32 = 65025;


struct Tables {
    /// The light of a screen value, of 65535.
    light: [u32; 256],
    /// The screen value of a light, of 65535.
    code: Vec<u8>,
}

/// The tables, made once in a process.
fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let light = std::array::from_fn(|c| {
            let c = c as f64 / 255.0;
            let light = if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            };
            (65535.0 * light + 0.5) as u32
        });
        let code = (0..=u16::MAX).map(|x| {
            let x = f64::from(x) / 65535.0;
            let c = if x <= 0.003_130_8 {
                12.92 * x
            } else {
                1.055 * x.powf(1.0 / 2.4) - 0.055
            };
            (255.0 * c + 0.5) as u8
        });
        Tables {
            light,
            code: code.collect(),
        }
    })
}

impl Tables {
    fn light(&self, c: u8) -> u32 {
        self.light.get(usize::from(c)).copied().unwrap_or(0)
    }

    fn code(&self, light: u32) -> u8 {
        self.code
            .get(light as usize)
            .copied()
            .unwrap_or(SUBSTRATE_WHITE[0])
    }
}

/// The share `p` of the pixel left by a covering ink that hides `a` of it, both of [`WHOLE`].
fn left(p: u32, a: u32) -> u32 {
    (p * (WHOLE - a) + WHOLE / 2) / WHOLE
}

/// The color an Opaque ink near the substrate is shown in at `opacity`: its full `shade` at
/// 255, its `swatch` at 0, mixed as light between them.
pub fn shaded(swatch: [u8; 3], shade: [u8; 3], opacity: u8) -> [u8; 3] {
    let tables = tables();
    let o = u32::from(opacity);
    let mut out = shade;
    for (out, swatch) in out.iter_mut().zip(swatch) {
        let light = o * tables.light(*out) + (255 - o) * tables.light(swatch);
        *out = tables.code((light + 127) / 255);
    }
    out
}

/// The places in the walk, from the top down, of the Opaque inks that have a level in `tile`: laid
/// in it over a laid ink, or over a substrate other than white paper.
fn leveled(tile: &Tile, walk: &[&ShownInk], substrate: &Substrate) -> Vec<usize> {
    let mut over = !substrate.white();
    let mut places = Vec::new();
    for (at, ink) in walk.iter().enumerate() {
        let laid = (tile.plate(&ink.name)).is_some_and(|plate| laid(&plate.samples));
        if ink.kind == InkKind::Opaque && laid && over {
            places.push(at);
        }
        over |= laid;
    }
    places.reverse();
    places
}

/// `shown` with its Opaque inks as Normal: what a level sums.
fn normal(shown: &ShownInks) -> ShownInks {
    let mut shown = ShownInks {
        overlay: Overlay::Simple,
        ..shown.clone()
    };
    for ink in &mut shown.inks {
        if ink.kind == InkKind::Opaque {
            (ink.kind, ink.opacity) = (InkKind::Normal, 0);
        }
    }
    shown
}

/// How an ink of an opacity between none and full is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Overlay {
    /// An ink covers in full or not at all.
    #[default]
    Simple,
    /// An ink covers by its opacity, mixed as light.
    Simulation,
}

/// The light of a row of pixels while its levels are laid, from the top of the walk down.
struct Row {
    /// The share of each pixel not yet given to a level, of [`WHOLE`].
    left: Vec<u32>,
    /// The light given so far, of 65535 · [`WHOLE`].
    light: Vec<[u32; 3]>,
}

impl Row {
    fn new(width: usize) -> Row {
        Row {
            left: vec![WHOLE; width],
            light: vec![[0; 3]; width],
        }
    }

    fn clear(&mut self) {
        self.left.fill(WHOLE);
        self.light.fill([0; 3]);
    }

    /// The level `rgba` of a covering ink of `opacity` laid by `samples`.
    fn level(&mut self, rgba: &[u8], samples: &[u8], opacity: u8) {
        let tables = tables();
        let pixels = rgba.as_chunks::<4>().0.iter().zip(samples);
        for ((p, light), (pixel, v)) in self.left.iter_mut().zip(&mut self.light).zip(pixels) {
            let a = u32::from(opacity) * u32::from(*v);
            if a == 0 || *p == 0 {
                continue;
            }
            let rest = left(*p, a);
            for (light, c) in light.iter_mut().zip(pixel) {
                *light += (*p - rest) * tables.light(*c);
            }
            *p = rest;
        }
    }

    /// The last level, the picture of all the inks, in what is left; the row's colors to `out`.
    fn end(&self, rgba: &[u8], out: &mut [u8]) {
        let tables = tables();
        let pixels = rgba.as_chunks::<4>().0.iter();
        let to = out.as_chunks_mut::<4>().0.iter_mut();
        for (((p, light), pixel), to) in self.left.iter().zip(&self.light).zip(pixels).zip(to) {
            for ((light, c), to) in light.iter().zip(pixel).zip(to) {
                let light = light + p * tables.light(*c);
                *to = tables.code((light + WHOLE / 2) / WHOLE);
            }
        }
    }
}

/// The planes `laid` as the covering leaves them: each times the product of
/// the shares the Opaque inks above it leave, by their plates in `tile`.
fn left_by(laid: &Tile, tile: &Tile, walk: &[&ShownInk]) -> Tile {
    let mut plates = Vec::with_capacity(walk.len());
    let mut product: Vec<u32> = Vec::new();
    for ink in walk.iter().rev() {
        if let Some(plate) = laid.plate(&ink.name) {
            let mut samples = plate.samples.clone();
            for (v, p) in samples.iter_mut().zip(&product) {
                *v = covered(*v, *p);
            }
            plates.push(Plate {
                name: plate.name.clone(),
                equivalent: plate.equivalent,
                samples,
            });
        }
        if ink.kind == InkKind::Opaque
            && let Some(plate) = tile.plate(&ink.name)
        {
            product.resize(plate.samples.len(), WHOLE);
            for (p, v) in product.iter_mut().zip(&plate.samples) {
                *p = left(*p, u32::from(ink.opacity) * u32::from(*v));
            }
        }
    }
    Tile {
        key: laid.key,
        region: laid.region,
        plates,
        lines: None,
        ring: None,
    }
}

/// Whether the covering plane `samples` at `opacity` hides all or nothing of every pixel: the
/// simple rule then leaves the planes of the one level each pixel shows.
fn sheer(samples: &[u8], opacity: u8) -> bool {
    opacity == u8::MAX && samples.iter().all(|v| matches!(*v, 0 | u8::MAX))
}

/// What a clear film's tint is on the back side, where it lies over the whole print and so over the
/// mix of the levels; and the substrate then laid under the last level.
fn over_mix(substrate: &Substrate, back: bool) -> (Option<[u8; 3]>, Substrate) {
    if !back || substrate.kind != SubstrateKind::Clear {
        return (None, *substrate);
    }
    let untinted = Substrate {
        color: SUBSTRATE_WHITE,
        ..*substrate
    };
    (Some(substrate.color), untinted)
}

/// Lays a clear film's tint over a mix.
fn tint_over(rgba: &mut [u8], tint: [u8; 3]) {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        for (channel, c) in pixel.iter_mut().zip(tint) {
            *channel = blend(*channel, u8::MAX, c);
        }
    }
}

/// A covering ink's level in a tile.
struct Level<'a> {
    /// The ink's place in the walk.
    at: usize,
    ink: &'a ShownInk,
    /// The ink's plate as laid.
    samples: &'a [u8],
    /// The picture of the inks from it up, on white paper.
    rgba: Vec<u8>,
}

/// A tile's levels, not mixed and without the substrate.
struct Pictures<'a> {
    /// From the top of the walk down.
    levels: Vec<Level<'a>>,
    /// The shown inks as the levels sum them.
    whole: ShownInks,
    /// Their planes as the Technical and the Varnish inks leave them.
    covered: Option<Covered>,
    /// The last level's picture, of all the inks.
    last: Composite,
}

/// The levels of `tile` by the inks `shown`, whose `walk` is given, each a picture of those `drawn`
/// of them alone. `None` where the tile goes the simple mode's way.
fn pictures<'a>(
    (render, document): (&dyn Render, &Document),
    tile: &'a Tile,
    shown: &ShownInks,
    walk: &[&'a ShownInk],
    drawn: &ShownInks,
) -> Result<Option<Pictures<'a>>, DrawError> {
    if shown.overlay != Overlay::Simulation || shown.black {
        return Ok(None);
    }
    let covers: Vec<(usize, &'a ShownInk, &'a [u8])> = leveled(tile, walk, &shown.substrate)
        .into_iter()
        .filter_map(|at| {
            let ink = *walk.get(at)?;
            Some((at, ink, tile.plate(&ink.name)?.samples.as_slice()))
        })
        .collect();
    if (covers.iter()).all(|(_, ink, samples)| sheer(samples, ink.opacity)) {
        return Ok(None);
    }
    let whole = normal(shown);
    let covered = cover(tile, &whole);
    let laid = covered.as_ref().map_or(tile, Covered::tile);
    let picture = |from: usize| {
        let holds = |ink: &ShownInk| {
            (walk.iter().skip(from)).any(|above| above.name == ink.name)
                && drawn.inks.iter().any(|one| one.name == ink.name)
        };
        let inks = whole.inks.iter().filter(|ink| holds(ink)).cloned();
        let level = ShownInks {
            inks: inks.collect(),
            substrate: Substrate::default(),
            ..whole.clone()
        };
        render.composite(document, laid, &level)
    };
    let mut levels = Vec::with_capacity(covers.len());
    for (at, ink, samples) in covers {
        levels.push(Level {
            at,
            ink,
            samples,
            rgba: picture(at)?.rgba,
        });
    }
    let last = picture(0)?;
    Ok(Some(Pictures {
        levels,
        whole,
        covered,
        last,
    }))
}

/// The two last passes of the even edges over a picture with covering inks: by the planes of the
/// inks `shown` as `laid`, then as `covered`. The substrate is in the picture already, so an edge on
/// it is as good as one on paper, and both are told white paper.
fn last_passes(rgba: &mut [u8], laid: &Tile, covered: &Tile, shown: ShownInks) {
    let on_paper = ShownInks {
        substrate: Substrate::default(),
        ..shown
    };
    edge::even(rgba, laid, &on_paper);
    edge::even(rgba, covered, &on_paper);
}

/// The even edges of the covering inks outside the levels of [`simulate`]:
/// its two last passes over `rgba`, the composite of `tile` as
/// `covered` has it, on its substrate. Nothing where no ink covers another or a substrate other than
/// white paper, and where each that does hides all or nothing of every pixel: there the composite's
/// own pass is right, and two more would move even edges.
pub fn even_covered(rgba: &mut [u8], tile: &Tile, covered: Option<&Covered>, shown: &ShownInks) {
    if let Some(covered) = covered.filter(|covered| tile.key.k >= 2 && covered.cuts()) {
        last_passes(rgba, tile, covered.tile(), shown.clone());
    }
}

/// The composite of `tile` by the Simulation mode, on the substrate. `None` where the tile
/// goes the simple mode's way: in that mode, in black, where no Opaque ink is laid over a laid ink
/// or over a substrate other than white paper, and where those that are hide all or nothing.
pub fn simulate(
    render: &dyn Render,
    document: &Document,
    tile: &Tile,
    shown: &ShownInks,
) -> Result<Option<Composite>, DrawError> {
    let walk = walk(shown);
    let Some(pictures) = pictures((render, document), tile, shown, &walk, shown)? else {
        return Ok(None);
    };
    let Pictures {
        levels,
        whole,
        covered,
        mut last,
    } = pictures;
    let laid = covered.as_ref().map_or(tile, Covered::tile);
    let (tint, substrate) = over_mix(&shown.substrate, shown.back);
    let beneath = Beneath {
        share: covered.as_ref().and_then(Covered::share),
        substrate: &substrate,
        back: shown.back,
    };
    on_substrate(&mut last.rgba, tile.region, &beneath);

    let width = (tile.region.width as usize).max(1);
    let mut rgba = vec![u8::MAX; last.rgba.len()];
    let mut row = Row::new(width);
    let rows = rgba.chunks_mut(width * 4).zip(last.rgba.chunks(width * 4));
    for (y, (out, last)) in rows.enumerate() {
        row.clear();
        for level in &levels {
            let rgba = level.rgba.get(y * width * 4..).unwrap_or_default();
            let samples = level.samples.get(y * width..).unwrap_or_default();
            row.level(rgba, samples, level.ink.opacity);
        }
        row.end(last, out);
    }
    if tile.key.k >= 2 {
        last_passes(&mut rgba, laid, &left_by(laid, tile, &walk), whole);
    }
    if let Some(tint) = tint {
        tint_over(&mut rgba, tint);
    }
    Ok(Some(Composite::of(tile, rgba)))
}

/// A tile's levels kept for a trial of a color, without the inks the move folds: all but the
/// last, which is the tile's base. The shares are made in the move from the planes kept here.
#[derive(Debug)]
pub struct TrialLevels(Vec<TrialLevel>);

/// One of them, from the top of the walk down.
#[derive(Debug)]
struct TrialLevel {
    /// The covering ink and its plate as laid.
    ink: String,
    samples: Vec<u8>,
    rgba: Vec<u8>,
    /// The inks of the fold that it holds.
    holds: Vec<String>,
}

/// The base of a trial in a tile with levels: the picture of the last, the planes as the Technical
/// and the Varnish inks leave them, and the levels over it.
pub type LeveledBase = (Composite, Option<Covered>, TrialLevels);

/// The trial's base of `tile` in the Simulation mode: the levels of the inks `shown`, each of
/// the inks `base` of [`crate::trial_split`] it holds and without the inks of its `fold`. `None`
/// where [`simulate`] gives none: the base is then the simple mode's.
pub fn trial_levels(
    render: &dyn Render,
    document: &Document,
    tile: &Tile,
    shown: &ShownInks,
    base: &ShownInks,
    fold: &[String],
) -> Result<Option<LeveledBase>, DrawError> {
    let walk = walk(shown);
    let Some(pictures) = pictures((render, document), tile, shown, &walk, base)? else {
        return Ok(None);
    };
    let kept = |level: Level<'_>| TrialLevel {
        ink: level.ink.name.clone(),
        samples: level.samples.to_vec(),
        rgba: level.rgba,
        holds: (walk.iter().skip(level.at))
            .filter(|ink| fold.contains(&ink.name))
            .map(|ink| ink.name.clone())
            .collect(),
    };
    let levels = pictures.levels.into_iter().map(kept).collect();
    Ok(Some((pictures.last, pictures.covered, TrialLevels(levels))))
}

/// The planes of a fold laid on a row of pixels, `from` the row's first sample.
fn fold_row(rgba: &mut [u8], planes: &[(&[u8], [u8; 3])], from: usize) {
    for (samples, color) in planes {
        let samples = samples.get(from..).unwrap_or_default();
        for (pixel, v) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(samples) {
            if *v == 0 {
                continue;
            }
            for (channel, c) in pixel.iter_mut().zip(color) {
                *channel = blend(*channel, *v, *c);
            }
        }
    }
}

/// A trial's move over the levels of a tile, as [`crate::apply_trial`] over a base without
/// them, whose arguments it has: on each level the inks of the fold it holds, the substrate under
/// the last, `base`, the mix by the `opacities` of the covering inks, and a clear film's tint of
/// the back side over it. On an edge the levels are mixed without [`simulate`]'s two last passes:
/// the composite after the trial has them.
#[allow(clippy::too_many_arguments)] // `apply_trial`'s, with the levels and their opacities
pub fn apply_levels(
    base: &Composite,
    levels: &TrialLevels,
    tile: &Tile,
    fold: &[(&str, [u8; 3])],
    opacities: &[(&str, u8)],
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
    let planes = |holds: &dyn Fn(&str) -> bool| -> Vec<(&[u8], [u8; 3])> {
        (fold.iter().filter(|(name, _)| holds(name)))
            .filter_map(|(name, color)| Some((tile.plate(name)?.samples.as_slice(), *color)))
            .collect()
    };
    let over: Vec<_> = (levels.0.iter())
        .map(|level| {
            let opacity = opacities.iter().find(|(name, _)| *name == level.ink);
            let holds = |name: &str| level.holds.iter().any(|held| held == name);
            (level, opacity.map_or(0, |(_, of)| *of), planes(&holds))
        })
        .collect();
    let all = planes(&|_| true);
    let (tint, substrate) = over_mix(beneath.substrate, beneath.back);
    let lay = Lay::of(&Beneath {
        substrate: &substrate,
        ..*beneath
    });
    let count = (right - left) as usize;
    let mut row = Row::new(count);
    let mut picture = vec![0; count * 4];
    for y in top..bottom {
        let from = (y - tile.region.y) as usize * tile.region.width as usize
            + (left - tile.region.x) as usize;
        let to =
            ((y - band_origin.1) as usize * width as usize + (left - band_origin.0) as usize) * 4;
        let (Some(last), Some(out)) = (
            base.rgba.get(from * 4..(from + count) * 4),
            band.get_mut(to..to + count * 4),
        ) else {
            continue;
        };
        row.clear();
        for (level, opacity, planes) in &over {
            let Some(rgba) = level.rgba.get(from * 4..(from + count) * 4) else {
                continue;
            };
            picture.copy_from_slice(rgba);
            fold_row(&mut picture, planes, from);
            let samples = level.samples.get(from..).unwrap_or_default();
            row.level(&picture, samples, *opacity);
        }
        picture.copy_from_slice(last);
        fold_row(&mut picture, &all, from);
        if let Some(lay) = &lay {
            for (at, pixel) in picture.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let u = beneath
                    .share
                    .map_or(255, |share| share.get(from + at).copied().unwrap_or(255));
                lay.pixel(pixel, u, left + at as u32, y);
            }
        }
        // The alpha is the last level's.
        out.copy_from_slice(&picture);
        row.end(&picture, out);
        if let Some(tint) = tint {
            tint_over(out, tint);
        }
    }
}
