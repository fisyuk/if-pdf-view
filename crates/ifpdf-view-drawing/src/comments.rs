//! The comments of a page over its finished artwork. The engine
//! draws the page twice, without its comments and with them; of the two a layer is made that is laid
//! on the artwork however the window shows it: with an ink off or in another color, in the
//! Simulation mode, on a colored substrate.

use ifpdf_view_document::Document;

use crate::compose::overlap;
use crate::cover::InkKind;
use crate::tiles::{Plate, RING, Tile};
use crate::{Composite, DrawError, EngineRender, Region, ShownInk, ShownInks, grown};

/// How far apart two samples still are one: a page that only its comment makes a composed one may
/// round otherwise.
const EQUAL: u8 = 2;

/// How far out of its rectangle a comment without an appearance may be drawn, in points: where the
/// engine tells no boxes, the places of the comments are grown by it. The most of the types of
/// comments with a border of 1 pt. Text that runs past
/// its rectangle is not bounded by it, see [`CommentLayer`].
pub const MARGIN: f64 = 19.0;

/// The pixels a side by which the engine's boxes are grown, as `ifpdf_geometry::markup_on_screen`
/// has it.
const CONTRACT: f64 = 2.0;

/// Where a page with its comments differs from the page without them.
#[derive(Clone, Debug, PartialEq)]
pub enum CommentArea {
    /// `[left, bottom, right, top]` in the page's default user space.
    Boxes(Vec<[f64; 4]>),
    /// Anywhere: a comment changes how the page is composed.
    Page,
}

impl Default for CommentArea {
    /// Nowhere.
    fn default() -> CommentArea {
        CommentArea::Boxes(Vec::new())
    }
}

/// The boxes of a [`CommentArea`], or places, in the pixels of the page's `raster` at `ppi`: each
/// grown by the engine's two pixels, then outward to whole ones, and cut to the raster.
pub fn comment_regions(
    document: &Document,
    page: usize,
    ppi: u32,
    raster: (u32, u32),
    boxes: &[[f64; 4]],
) -> Result<Vec<Region>, DrawError> {
    if boxes.is_empty() {
        return Ok(Vec::new());
    }
    let [a, b, c, d, e, f] = EngineRender.raster_matrix(document, page, ppi, raster)?;
    let side = |low: f64, high: f64, most: u32| {
        let most_f = f64::from(most);
        // Cut to the raster first, so that both fit.
        let from = (low - CONTRACT).floor().clamp(0.0, most_f) as u32;
        let to = (high + CONTRACT).ceil().clamp(0.0, most_f) as u32;
        (from, to.saturating_sub(from))
    };
    let regions = boxes.iter().filter_map(|&[left, bottom, right, top]| {
        let corners = [[left, bottom], [right, bottom], [right, top], [left, top]]
            .map(|[x, y]| [a * x + c * y + e, b * x + d * y + f]);
        let bounds = |axis: usize| {
            let of = corners.map(|[x, y]| if axis == 0 { x } else { y });
            let low = of.iter().copied().fold(f64::INFINITY, f64::min);
            (low, of.iter().copied().fold(f64::NEG_INFINITY, f64::max))
        };
        let ((left, right), (top, bottom)) = (bounds(0), bounds(1));
        let (x, width) = side(left, right, raster.0);
        let (y, height) = side(top, bottom, raster.1);
        (width > 0 && height > 0).then_some(Region {
            x,
            y,
            width,
            height,
        })
    });
    Ok(regions.collect())
}

/// A pixel of a layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pixel {
    /// The artwork without its comments and with them, every ink in its own color.
    without: [u8; 3],
    with: [u8; 3],
    /// The color of the comment's own ink on white.
    own: [u8; 3],
    /// How much of the artwork the comment leaves: 255 all of it.
    left: u8,
}

/// Nothing of a comment.
const BARE: Pixel = Pixel {
    without: [255; 3],
    with: [255; 3],
    own: [255; 3],
    left: 255,
};

/// The comments over one cell of a page, for the box of the pixels they change; empty where they
/// change none, and that is a layer too. It depends on no ink's state: [`CommentLayer::lay`] lays it
/// on the artwork as it is shown.
///
/// What it does not tell, for the engine draws no page of the comments alone:
/// - an opaque comment that has some of every ink of the artwork under it is taken for a
///   transparent one, so it changes when those inks are switched;
/// - a highlight over a solid of its own ink adds nothing to the plates, and goes with that ink;
/// - over artwork of several process inks, one of them switched, a highlight is off by a part of
///   what the profile mixes: 10 to 15 levels over a photo's tint;
/// - an opaque white comment on a colored substrate is seen only where the artwork is: the bare
///   paper about it keeps its color; on such a substrate a comment has its tint, as an ink has;
/// - where the engine names no boxes, a comment without an appearance may be cut at [`MARGIN`]: one
///   with a border thicker than 1 pt, a line under or through letters higher than 60 pt, or a
///   FreeText whose text runs past its rectangle (large letters or many lines: the engine does not
///   clip it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommentLayer {
    region: Region,
    raster: (u32, u32),
    pixels: Vec<Pixel>,
}

impl CommentLayer {
    /// The layer of a cell of the page's `raster` from its tiles `without` the comments and `with`
    /// them, both of one k, within `places` ([`comment_regions`]). `compose` gives the picture of a
    /// tile on white, every ink of it in its own color; it is not asked where no plate differs.
    pub fn new<E>(
        without: &Tile,
        with: &Tile,
        places: &[Region],
        raster: (u32, u32),
        mut compose: impl FnMut(&Tile, &ShownInks) -> Result<Composite, E>,
    ) -> Result<CommentLayer, E> {
        let cell = without.region;
        let mut layer = CommentLayer {
            region: Region {
                width: 0,
                height: 0,
                ..cell
            },
            raster,
            pixels: Vec::new(),
        };
        let shown = own_colors([without, with]);
        let larger = (without.with_ring(&shown).zip(with.with_ring(&shown)))
            .filter(|(without, with)| without.region == with.region);
        let (from, to) = (larger.as_ref()).map_or((without, with), |(from, to)| (from, to));
        if from.region != to.region {
            return Ok(layer);
        }
        let Some(region) = changed(from, to, places, raster).and_then(|found| meet(found, cell))
        else {
            return Ok(layer);
        };
        let (left, own) = parts(from, to);
        let pictures = [
            (compose(without, &shown)?),
            (compose(with, &shown)?),
            (compose(&own, &shown)?),
        ];
        let share = |x: u32, y: u32| {
            let at = (y - from.region.y) as usize * from.region.width as usize;
            let share = left.get(at + (x - from.region.x) as usize);
            share.map_or(255, |share| (share * 255.0).round() as u8)
        };
        let inside = mask(region, places.iter().copied());
        layer.pixels = (inside.iter().enumerate())
            .map(|(at, inside)| {
                if !inside {
                    return BARE;
                }
                let at = u32::try_from(at).unwrap_or(0);
                let (x, y) = (region.x + at % region.width, region.y + at / region.width);
                let [without, with, own] = pictures.each_ref().map(|of| color(of, x, y));
                Pixel {
                    without,
                    with,
                    own,
                    left: share(x, y),
                }
            })
            .collect();
        layer.region = region;
        Ok(layer)
    }

    /// Whether the comments change no pixel of the cell.
    pub fn is_empty(&self) -> bool {
        self.pixels.is_empty()
    }

    /// The bytes held.
    pub fn bytes(&self) -> u64 {
        (self.pixels.len() * size_of::<Pixel>()) as u64
    }

    /// Lays the comments on `within` of `rgba`, the artwork as it is shown: rows of `width` pixels
    /// whose top left is `origin` in a raster of the page, clipped. Where that `raster` is not the
    /// layer's own, at another ppi, the layer is stretched to it. Alpha stays.
    pub fn lay(
        &self,
        within: Region,
        raster: (u32, u32),
        rgba: &mut [u8],
        origin: (u32, u32),
        width: u32,
    ) {
        let rows = u32::try_from(rgba.len() / (width.max(1) as usize * 4)).unwrap_or(u32::MAX);
        let own = raster == self.raster;
        let region = if own {
            Some(self.region)
        } else {
            self.stretched(raster)
        };
        let region = region.and_then(|region| meet(region, within));
        let over = region.and_then(|region| overlap(origin, width, rows, region));
        let Some((left, right, top, bottom)) = over else {
            return;
        };
        let columns: Vec<Near> = (left..right)
            .map(|x| near(x, raster.0, self.raster.0, self.region.x, self.region.width))
            .collect();
        for y in top..bottom {
            let to = ((y - origin.1) as usize * width as usize + (left - origin.0) as usize) * 4;
            let span = (right - left) as usize;
            let Some(row) = rgba.get_mut(to..to + span * 4) else {
                continue;
            };
            let row = row.as_chunks_mut::<4>().0;
            if own {
                let from = (y - self.region.y) as usize * self.region.width as usize
                    + (left - self.region.x) as usize;
                for (pixel, of) in row.iter_mut().zip(self.pixels.iter().skip(from)) {
                    of.lay(pixel);
                }
                continue;
            }
            let down = near(
                y,
                raster.1,
                self.raster.1,
                self.region.y,
                self.region.height,
            );
            for (pixel, across) in row.iter_mut().zip(&columns) {
                self.between(*across, down).lay(pixel);
            }
        }
    }

    /// The pixels of `raster` whose middles lie in the layer's box.
    fn stretched(&self, raster: (u32, u32)) -> Option<Region> {
        // The first pixel whose middle is not before `at` of the layer's raster.
        let first = |at: u32, to: u32, from: u32| {
            let twice = u64::from(at) * 2 * u64::from(to);
            let first = twice
                .saturating_sub(u64::from(from))
                .div_ceil(2 * u64::from(from.max(1)));
            u32::try_from(first).unwrap_or(u32::MAX).min(to)
        };
        let axis = |at: u32, length: u32, to: u32, from: u32| {
            let low = first(at, to, from);
            (low, first(at + length, to, from).saturating_sub(low))
        };
        let Region {
            x,
            y,
            width,
            height,
        } = self.region;
        let (x, width) = axis(x, width, raster.0, self.raster.0);
        let (y, height) = axis(y, height, raster.1, self.raster.1);
        (width > 0 && height > 0).then_some(Region {
            x,
            y,
            width,
            height,
        })
    }

    /// The layer between four of its pixels.
    fn between(&self, across: Near, down: Near) -> Pixel {
        let at = |x: usize, y: usize| {
            let at = y * self.region.width as usize + x;
            self.pixels.get(at).copied().unwrap_or(BARE)
        };
        let mix = |a: u8, b: u8, share: f32| {
            (f32::from(a) + (f32::from(b) - f32::from(a)) * share).round() as u8
        };
        let blend = |a: Pixel, b: Pixel, share: f32| {
            let three = |[a, b, c]: [u8; 3], [d, e, f]: [u8; 3]| {
                [mix(a, d, share), mix(b, e, share), mix(c, f, share)]
            };
            Pixel {
                without: three(a.without, b.without),
                with: three(a.with, b.with),
                own: three(a.own, b.own),
                left: mix(a.left, b.left, share),
            }
        };
        let row = |y: usize| blend(at(across.0, y), at(across.1, y), across.2);
        blend(row(down.0), row(down.1), down.2)
    }
}

/// Two neighbors on an axis, counted from the box, and how near the second is.
type Near = (usize, usize, f32);

/// Where the pixel `at` of a side of `to` pixels lies on one of `from`, within the box that begins
/// at `first` and is `length` long.
fn near(at: u32, to: u32, from: u32, first: u32, length: u32) -> Near {
    let place = (f64::from(at) + 0.5) * f64::from(from) / f64::from(to.max(1)) - 0.5;
    let last = f64::from(length.saturating_sub(1));
    let place = (place - f64::from(first)).clamp(0.0, last);
    let low = place.floor();
    let next = (low + 1.0).min(last);
    (low as usize, next as usize, (place - low) as f32)
}

impl Pixel {
    /// The comment on one pixel of the artwork as it is shown.
    fn lay(self, pixel: &mut [u8; 4]) {
        let [r, g, b, a] = *pixel;
        let shown = [r, g, b];
        let most = |of: [u8; 3], other: [u8; 3]| {
            let apart = of.iter().zip(other).map(|(a, b)| a.abs_diff(b));
            f32::from(apart.max().unwrap_or(0))
        };
        // How much of what the profile mixes otherwise than a product of colors does still holds:
        // it goes with the inks it came from.
        let share = match most(shown, self.without) {
            0.0 => 1.0,
            _ if self.without == [255; 3] => 0.0,
            apart => 1.0 - (apart / most(self.without, [255; 3])).min(1.0),
        };
        let left = f32::from(self.left) / 255.0;
        let under = |of: u8, own: u8| {
            (f32::from(of) * left + 255.0 * (1.0 - left)) * f32::from(own) / 255.0
        };
        let channel = |shown: u8, without: u8, with: u8, own: u8| {
            let mixed = f32::from(with) - under(without, own);
            let laid = under(shown, own) + mixed * share;
            laid.round().clamp(0.0, 255.0) as u8
        };
        let (from, to, own) = (self.without, self.with, self.own);
        *pixel = [
            channel(r, from[0], to[0], own[0]),
            channel(g, from[1], to[1], own[1]),
            channel(b, from[2], to[2], own[2]),
            a,
        ];
    }
}

fn pixel_count(region: Region) -> usize {
    region.width as usize * region.height as usize
}

/// What two regions share.
fn meet(a: Region, b: Region) -> Option<Region> {
    let (left, right, top, bottom) = overlap((a.x, a.y), a.width, a.height, b)?;
    Some(Region {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    })
}

/// The pixels of `region` that some of `places` have.
fn mask(region: Region, places: impl Iterator<Item = Region>) -> Vec<bool> {
    let mut mask = vec![false; pixel_count(region)];
    for place in places.filter_map(|place| meet(place, region)) {
        for y in place.y - region.y..place.y - region.y + place.height {
            let from = y as usize * region.width as usize + (place.x - region.x) as usize;
            if let Some(row) = mask.get_mut(from..from + place.width as usize) {
                row.fill(true);
            }
        }
    }
    mask
}

/// Every ink of the tiles in its own color, on white.
fn own_colors(tiles: [&Tile; 2]) -> ShownInks {
    let mut shown = ShownInks::default();
    for plate in tiles.iter().flat_map(|tile| &tile.plates) {
        if !shown.inks.iter().any(|ink| ink.name == plate.name) {
            shown.inks.push(ShownInk {
                name: plate.name.clone(),
                color: None,
                kind: InkKind::default(),
                opacity: 0,
            });
        }
    }
    shown
}

/// The plates of the two tiles by their inks, those empty on both left out.
fn pairs<'a>(
    without: &'a Tile,
    with: &'a Tile,
) -> impl Iterator<Item = (Option<&'a Plate>, Option<&'a Plate>)> {
    let first = (without.plates.iter()).map(|plate| (Some(plate), with.plate(&plate.name)));
    let more = (with.plates.iter()).filter(|plate| without.plate(&plate.name).is_none());
    first
        .chain(more.map(|plate| (None, Some(plate))))
        .filter(|(a, b)| {
            [a, b]
                .iter()
                .any(|of| of.is_some_and(|of| of.samples.laid()))
        })
}

/// The sample of a plate a page may lack.
fn sample(plate: Option<&Plate>, at: usize) -> u8 {
    plate
        .and_then(|plate| plate.samples.get(at))
        .map_or(0, |of| *of)
}

/// The box of the pixels where some plate differs, as far about them as the even edges carry it,
/// within `places`.
fn changed(without: &Tile, with: &Tile, places: &[Region], raster: (u32, u32)) -> Option<Region> {
    let region = without.region;
    let near = mask(
        region,
        places.iter().map(|place| grown(*place, RING, raster)),
    );
    let mut found: Option<[u32; 4]> = None;
    for (from, to) in pairs(without, with) {
        if let (Some(from), Some(to)) = (from, to)
            && from.samples[..] == to.samples[..]
        {
            continue;
        }
        for (at, _) in near.iter().enumerate().filter(|(_, near)| **near) {
            if sample(from, at).abs_diff(sample(to, at)) > EQUAL {
                let at = u32::try_from(at).unwrap_or(0);
                let (x, y) = (region.x + at % region.width, region.y + at / region.width);
                found = Some(match found {
                    Some([l, t, r, b]) => [l.min(x), t.min(y), r.max(x), b.max(y)],
                    None => [x, y, x, y],
                });
            }
        }
    }
    let [left, top, right, bottom] = found?;
    let found = Region {
        x: left,
        y: top,
        width: right - left + 1,
        height: bottom - top + 1,
    };
    let found = grown(found, RING, raster);
    // No larger than the places in it.
    (places.iter())
        .filter_map(|place| meet(*place, found))
        .reduce(|a, b| {
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            Region {
                x,
                y,
                width: (a.x + a.width).max(b.x + b.width) - x,
                height: (a.y + a.height).max(b.y + b.height) - y,
            }
        })
}

/// How much of the artwork the comments leave, a pixel; and the tile of their own ink. Where
/// nothing is covered a comment is taken as multiplied, `with = without + own · (1 − without)`; a
/// covering one lays `with = left · without + own`; `left⁸` joins the two without an edge.
fn parts(without: &Tile, with: &Tile) -> (Vec<f32>, Tile) {
    let pixels = pixel_count(without.region);
    let mut left = vec![1.0f32; pixels];
    let pair = |from: Option<&Plate>, to: Option<&Plate>, at: usize| {
        let (from, to) = (sample(from, at), sample(to, at));
        // Two that count as equal are.
        (from, if from.abs_diff(to) <= EQUAL { from } else { to })
    };
    for (from, to) in pairs(without, with) {
        for (at, left) in left.iter_mut().enumerate() {
            let (from, to) = pair(from, to, at);
            if from > EQUAL {
                *left = left.min(f32::from(to) / f32::from(from));
            }
        }
    }
    let plates = pairs(without, with).filter_map(|(from, to)| {
        let plate = to?;
        let samples: Vec<u8> = (left.iter().enumerate())
            .map(|(at, left)| {
                let (from, to) = pair(from, to, at);
                let (from, to) = (f32::from(from) / 255.0, f32::from(to) / 255.0);
                let bare = 1.0 - left.powi(8) * from;
                if bare < 1.0 / 255.0 {
                    return 0;
                }
                (((to - left * from) / bare).clamp(0.0, 1.0) * 255.0).round() as u8
            })
            .collect();
        Some(plate.like(samples))
    });
    let own = Tile {
        key: without.key,
        region: without.region,
        plates: plates.collect(),
        lines: None,
        ring: None,
        free: false,
    };
    (left, own)
}

/// A picture's color at a pixel of the raster; white where it has none.
fn color(of: &Composite, x: u32, y: u32) -> [u8; 3] {
    let Region {
        x: left,
        y: top,
        width,
        ..
    } = of.region;
    let at = (y.wrapping_sub(top)) as usize * width as usize + x.wrapping_sub(left) as usize;
    let pixel = of.rgba.get(at * 4..at * 4 + 3);
    pixel
        .and_then(|of| of.first_chunk().copied())
        .unwrap_or([255; 3])
}

#[cfg(test)]
mod tests {
    use ifpdf_view_document::testing::commented_pdf;

    use super::*;
    use crate::compose::{Beneath, on_substrate};
    use crate::tiles::{Ring, TileKey};
    use crate::{Render, Substrate, SubstrateKind};

    const PROCESS: [&str; 4] = ["Cyan", "Magenta", "Yellow", "Black"];
    /// The raster of the tests, one color to a tile of it or an edge over it.
    const RASTER: (u32, u32) = (24, 8);
    const ALL: Region = Region {
        x: 0,
        y: 0,
        width: RASTER.0,
        height: RASTER.1,
    };

    fn region(x: u32, y: u32, width: u32, height: u32) -> Region {
        Region {
            x,
            y,
            width,
            height,
        }
    }

    /// The tile of `region` of a page whose four plates `ink` gives, in shares; at k 2 with its ring,
    /// but for the whole page.
    fn tile(region: Region, k: u8, ink: &dyn Fn(u32) -> [f64; 4]) -> Tile {
        let of = |area: Region, plate: usize, kept: &dyn Fn(u32, u32) -> bool| -> Vec<u8> {
            let rows = area.y..area.y + area.height;
            rows.flat_map(|y| (area.x..area.x + area.width).map(move |x| (x, y)))
                .filter(|(x, y)| kept(*x, *y))
                .map(|(x, _)| (ink(x)[plate] * 255.0).round() as u8)
                .collect()
        };
        let inside = |x: u32, y: u32| {
            (region.x..region.x + region.width).contains(&x)
                && (region.y..region.y + region.height).contains(&y)
        };
        let about = grown(region, RING, RASTER);
        Tile {
            key: TileKey {
                hash: [0; 32],
                options: 0,
                page: 1,
                ppi: 72,
                k,
                column: 0,
                row: 0,
            },
            region,
            plates: (PROCESS.iter().enumerate())
                .map(|(plate, name)| Plate::new(*name, None, of(region, plate, &|_, _| true)))
                .collect(),
            lines: None,
            free: false,
            ring: (k > 1 && about != region).then(|| Ring {
                region: about,
                samples: (0..4)
                    .map(|plate| of(about, plate, &|x, y| !inside(x, y)).into())
                    .collect(),
            }),
        }
    }

    struct Page(Document);

    impl Page {
        fn new() -> Page {
            Page(Document::open(commented_pdf(0, false)).expect("the file opens"))
        }

        /// A tile as the window shows it.
        fn picture(&self, tile: &Tile, shown: &ShownInks) -> Composite {
            let larger = tile.with_ring(shown);
            let whole = larger.as_ref().unwrap_or(tile);
            let mut words = EngineRender
                .composite(&self.0, whole, shown)
                .expect("the composite");
            let beneath = Beneath {
                share: None,
                substrate: &shown.substrate,
                back: false,
            };
            on_substrate(&mut words.rgba, whole.region, &beneath);
            words.crop(tile).srgb()
        }

        fn layer(&self, without: &Tile, with: &Tile, places: &[Region]) -> CommentLayer {
            let compose = |tile: &Tile, shown: &ShownInks| Ok::<_, ()>(self.picture(tile, shown));
            CommentLayer::new(without, with, places, RASTER, compose).expect("the layer")
        }

        /// One color of artwork under one of a comment: the artwork shown by `change` with the
        /// comment on it. With nothing changed it is the picture of the comment's plates in the
        /// comment's place, and the artwork's beside it.
        fn laid(
            &self,
            without: [f64; 4],
            with: [f64; 4],
            change: &dyn Fn(&mut ShownInks),
        ) -> [u8; 3] {
            let cell = region(0, 0, RASTER.0, RASTER.1);
            let place = region(4, 2, 12, 4);
            let (from, to) = (tile(cell, 1, &|_| without), tile(cell, 1, &|_| with));
            let layer = self.layer(&from, &to, &[place]);
            let mut shown = own_colors([&from, &to]);
            let [artwork, both] = [&from, &to].map(|of| self.picture(of, &shown));
            let mut laid = artwork.rgba.clone();
            layer.lay(ALL, RASTER, &mut laid, (0, 0), RASTER.0);
            let inside = mask(cell, [place].into_iter());
            for (at, inside) in inside.iter().enumerate() {
                let wanted = if *inside { &both } else { &artwork };
                assert_eq!(
                    laid[at * 4..][..4],
                    wanted.rgba[at * 4..][..4],
                    "pixel {at}"
                );
            }
            change(&mut shown);
            let mut picture = self.picture(&from, &shown);
            layer.lay(ALL, RASTER, &mut picture.rgba, (0, 0), RASTER.0);
            color(&picture, 10, 4)
        }

        /// The color of plates on white.
        fn color(&self, inks: [f64; 4]) -> [u8; 3] {
            let of = tile(region(0, 0, 1, 1), 1, &|_| inks);
            color(&self.picture(&of, &own_colors([&of, &of])), 0, 0)
        }
    }

    fn off(names: &'static [&str]) -> impl Fn(&mut ShownInks) {
        |shown| shown.inks.retain(|ink| !names.contains(&ink.name.as_str()))
    }

    fn within(levels: u8, one: [u8; 3], other: [u8; 3], what: &str) {
        let apart = one.iter().zip(other).map(|(a, b)| a.abs_diff(b)).max();
        assert!(apart <= Some(levels), "{what}: {one:?}, wanted {other:?}");
    }

    /// A comment on artwork with an ink off or in another color is that of the plates themselves,
    /// the comment laid on what is left of the artwork.
    #[test]
    fn a_comment_lies_on_the_artwork_as_it_is_shown() {
        let page = Page::new();
        let multiplied = |under: [f64; 4], ink: [f64; 4]| {
            [0, 1, 2, 3].map(|i: usize| under[i] + ink[i] * (1.0 - under[i]))
        };
        let (cyan, magenta) = ([1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]);
        let yellow = |share: f64| [0.0, 0.0, share, 0.0];

        let opaque = page.color(magenta);
        let laid = page.laid(cyan, magenta, &off(&["Cyan"]));
        assert_eq!(laid, opaque, "opaque, the ink off");
        let green = |shown: &mut ShownInks| {
            let color = EngineRender.from_lab([60.0, -60.0, 40.0]).expect("a color");
            shown.inks[0].color = Some(color);
        };
        let laid = page.laid(cyan, magenta, &green);
        assert_eq!(laid, opaque, "opaque, the ink in another color");

        for (under, ink, hidden, what) in [
            (cyan, yellow(1.0), off(&["Cyan"]), "over Cyan"),
            (
                [0.0, 0.0, 0.0, 1.0],
                yellow(0.6),
                off(&["Black"]),
                "over Black",
            ),
            (
                yellow(0.5),
                yellow(1.0),
                off(&["Yellow"]),
                "over its own ink",
            ),
        ] {
            let laid = page.laid(under, multiplied(under, ink), &hidden);
            within(2, laid, page.color(ink), what);
        }

        let tint = [0.4, 0.5, 0.5, 0.2];
        let half = [0.2, 0.75, 0.25, 0.1];
        let laid = page.laid(tint, half, &off(&PROCESS));
        within(2, laid, page.color([0.0, 0.5, 0.0, 0.0]), "half opaque");
        let laid = page.laid(tint, multiplied(tint, yellow(1.0)), &off(&["Black"]));
        within(15, laid, page.color([0.4, 0.5, 1.0, 0.0]), "over a tint");

        let brown = [190, 150, 105];
        let board = |shown: &mut ShownInks| {
            shown.substrate = Substrate {
                kind: SubstrateKind::Paper,
                color: brown,
            };
        };
        let ink = page.color(yellow(1.0));
        let product = [0, 1, 2]
            .map(|i: usize| (f64::from(brown[i]) * f64::from(ink[i]) / 255.0).round() as u8);
        let laid = page.laid([0.0; 4], yellow(1.0), &board);
        within(2, laid, product, "on a colored substrate");
    }

    /// What stands about a comment. At the border of two tiles its smoothed edge is as in one
    /// piece, also beside a smoothed edge of the artwork; a rounding beside it covers nothing.
    #[test]
    fn a_comment_changes_nothing_about_it() {
        let page = Page::new();
        let places = [region(9, 0, 15, 8)];
        // The comment begins at 11 with a pixel half covered; the artwork's Black ends at 10.
        let black = |x: u32| match x {
            0..10 => 1.0,
            10 => 0.5,
            _ => 0.0,
        };
        let without = |x: u32| [1.0, 0.0, 0.0, black(x)];
        let with = |x: u32| match x {
            0..11 => without(x),
            11 => [0.5, 0.5, 0.0, 0.0],
            _ => [0.0, 1.0, 0.0, 0.0],
        };
        let whole = region(0, 0, RASTER.0, RASTER.1);
        for border in 10..14 {
            let halves = [
                region(0, 0, border, RASTER.1),
                region(border, 0, RASTER.0 - border, RASTER.1),
            ];
            let laid = |cells: &[Region], shown: &ShownInks| {
                let mut picture = page.picture(&tile(whole, 2, &without), shown);
                for cell in cells {
                    let layer =
                        page.layer(&tile(*cell, 2, &without), &tile(*cell, 2, &with), &places);
                    layer.lay(ALL, RASTER, &mut picture.rgba, (0, 0), RASTER.0);
                }
                picture.rgba
            };
            let both = tile(whole, 2, &with);
            let mut shown = own_colors([&both, &both]);
            let wanted = page.picture(&both, &shown).rgba;
            assert!(laid(&halves, &shown) == wanted, "all inks, {border}");
            off(&["Cyan"])(&mut shown);
            let one = laid(&[whole], &shown);
            assert!(laid(&halves, &shown) == one, "the ink off, {border}");
        }

        let without = |_: u32| [1.0 / 255.0, 0.6, 0.0, 0.5];
        let with = |x: u32| match x {
            0..12 => [0.0, 0.0, 1.0, 0.0],
            _ => [0.0, 0.6, 0.0, 0.5],
        };
        let (from, to) = (tile(whole, 1, &without), tile(whole, 1, &with));
        let layer = page.layer(&from, &to, &[whole]);
        let mut shown = own_colors([&from, &to]);
        off(&["Black"])(&mut shown);
        let artwork = page.picture(&from, &shown);
        let mut picture = artwork.clone();
        layer.lay(ALL, RASTER, &mut picture.rgba, (0, 0), RASTER.0);
        within(
            2,
            color(&picture, 13, 4),
            color(&artwork, 13, 4),
            "beside it",
        );
    }
}
