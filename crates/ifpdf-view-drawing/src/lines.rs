//! The smooth lines of a page of lines alone: View draws them itself
//! from their exact paths, as wide as their [`LineWeight`] says, the engine's one-sample raster giving
//! each its inks. The plates hold whole inks; the color of a pixel a line covers
//! in part is mixed with the ground's on the screen, last. The solids
//! and the letters of View's own drawings are fills beside them:
//! a pixel has the inks of one line or one fill.

use std::sync::{Mutex, PoisonError};

use ifpdf_host::Cancel;
use ifpdf_view_document::Tilt;

use crate::compose::overlap;
use crate::cover::{CHECKER_CELL, CHECKER_DARK, SubstrateKind, checker};
use crate::fills::{Covered, covered};
use crate::format::Plane;
use crate::geometry::Painted;
use crate::tiles::{LineWeight, Tile};
use crate::wire::{segment, segments};
use crate::{DrawError, Region};

/// The power the share is raised to on a dark ground, where a line's thin parts look paler. Not in a
/// picture finer than the window's pixels ([`LineWeight::scaled`]): there the window's filter makes the
/// thin parts, and a power would make a line thicker by the zoom.
pub const DARK_CURVE: f64 = 0.5;

/// A ground whose red, green and blue sum to less is dark.
const DARK: u32 = 384;

/// Within this of the next pixel a coordinate is in it: a line on the border of two pixels falls to
/// the same one in the two tiles that meet there.
const BORDER: f64 = 1e-6;

/// The greatest slope of a level segment, and of an upright one turned.
const LEVEL: f64 = 1e-4;

/// How near the paths come to their curves, pixels.
const NEAR: f64 = 0.1;

/// Squares of distances no further apart than this are of one distance, computed two ways.
const AS_NEAR: f64 = 1e-6;

impl LineWeight {
    /// How far from a line's path a pixel's middle may lie to have a share of it.
    fn reach(self) -> f64 {
        self.width() / 2.0 + 0.5
    }

    /// The square of the distance within which a line covers a pixel's middle.
    fn body(self) -> f64 {
        self.width() / 2.0 * (self.width() / 2.0)
    }

    /// How far a tile's lines read the raster about it and the paths, pixels: the reach, the half
    /// pixel of [`stood`] and the neighbor of [`Raster::inks`].
    pub(crate) fn margin(self) -> u32 {
        (self.width() / 2.0).ceil() as u32 + 1
    }

    /// How far a line's round end reaches past that of the thinnest line, pixels.
    fn over(self) -> f64 {
        (self.width() - LineWeight::default().width()) / 2.0
    }

    /// The share of a pixel whose middle lies this far from a line, by the square of the distance.
    fn share_of(self, square: f64) -> f64 {
        (self.reach() - square.sqrt()).clamp(0.0, 1.0)
    }
}

/// The smooth lines of a tile. The plates hold a line's whole inks wherever its share
/// is above 0; the picture mixes its color with the ground's by the share, last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lines {
    /// The share of each pixel its line covers, 0 to 255, row by row.
    pub share: Vec<u8>,
    /// The ground's sample of each plate, in the plates' order.
    pub ground: Vec<u8>,
}

/// What the engine drew about some tiles: a region of the page's raster, its planes and the ground's
/// sample of each.
#[derive(Clone, Copy)]
pub(crate) struct Raster<'a> {
    pub region: Region,
    pub planes: &'a [Plane],
    pub ground: &'a [u8],
    /// On a page that tells its lines' colors: the picture is not read there, for a dashed line covers
    /// in it what its gaps show.
    pub colors: Option<Told<'a>>,
}

/// The colors of a page that tells them, and the fills on the tile.
#[derive(Clone, Copy)]
pub(crate) struct Told<'a> {
    /// The samples of each color, in the planes' order.
    pub samples: &'a [Vec<u8>],
    /// The place among them of each line drawn, and its object.
    pub lines: &'a [usize],
    pub objects: &'a [u32],
    pub fills: Option<&'a Covered>,
    pub weight: LineWeight,
}

impl Told<'_> {
    /// The share of the pixel at `at` and the place of its color, by the square of the distance of the
    /// nearest line and the line that has the pixel among the lines. Of it and the fill that has the
    /// pixel among the fills: the later painted where both cover the pixel's middle or neither with a
    /// greater share, else the one that covers it, else the greater share.
    fn pixel(&self, at: usize, square: f64, line: u32) -> (f64, Option<usize>) {
        let line = line as usize;
        let share = self.weight.share_of(square);
        let color = self.lines.get(line).copied();
        let Some((covered, own)) = self.fills.and_then(|fills| {
            let own = fills.own.get(at).copied().flatten()?;
            Some((f64::from(fills.shares.get(at)?.min(1.0)), own))
        }) else {
            return (share, color);
        };
        let later = (self.objects.get(line)).is_some_and(|object| *object >= own.object);
        let line_has = share > 0.0
            && match (square <= self.weight.body(), own.middle) {
                (true, true) => later,
                (true, false) => true,
                (false, true) => false,
                (false, false) => {
                    let less = share - f64::from(own.share);
                    less > AS_NEAR || later && less >= -AS_NEAR
                }
            };
        let color = if line_has { color } else { Some(own.color) };
        (share.max(covered), color)
    }
}

impl Raster<'_> {
    /// The place among the samples of the pixel at `x`, `y` of the page's raster.
    fn at(&self, x: i64, y: i64) -> Option<usize> {
        let x = u32::try_from(x - i64::from(self.region.x)).ok()?;
        let y = u32::try_from(y - i64::from(self.region.y)).ok()?;
        (x < self.region.width && y < self.region.height)
            .then_some(y as usize * self.region.width as usize + x as usize)
    }

    /// Whether the sample's pixel holds more than the ground.
    fn marked(&self, at: usize) -> bool {
        let mut planes = self.planes.iter().zip(self.ground);
        planes.any(|((.., samples), ground)| samples.get(at).is_some_and(|v| v != ground))
    }

    /// the place of the inks of the line at `point`: the pixel that holds it, or of its 8
    /// neighbors the nearest that is not of the ground alone.
    fn inks(&self, [x, y]: [f64; 2]) -> Option<usize> {
        let (column, row) = (x.floor() as i64, y.floor() as i64);
        if let Some(at) = self.at(column, row).filter(|at| self.marked(*at)) {
            return Some(at);
        }
        let mut nearest: Option<(f64, usize)> = None;
        for row in row - 1..=row + 1 {
            for column in column - 1..=column + 1 {
                let Some(at) = self.at(column, row).filter(|at| self.marked(*at)) else {
                    continue;
                };
                let off = (column as f64 + 0.5 - x).hypot(row as f64 + 0.5 - y);
                if nearest.is_none_or(|(least, _)| off < least) {
                    nearest = Some((off, at));
                }
            }
        }
        nearest.map(|(_, at)| at)
    }
}

/// a level or an upright segment between the middles of the pixels its ends lie in, or at
/// an even weight between the nearest borders of pixels, so that it has no gray edges; at a scaled one,
/// whatever its number, between borders too, where the window's filter leaves it the most even;
/// any other as it is.
fn stood([p, q]: [[f64; 2]; 2], weight: LineWeight) -> [[f64; 2]; 2] {
    let (dx, dy) = ((p[0] - q[0]).abs(), (p[1] - q[1]).abs());
    if dy <= dx * LEVEL || dx <= dy * LEVEL {
        let half = if weight.scaled() || weight.pixels().is_multiple_of(2) {
            0.5
        } else {
            0.0
        };
        [p, q].map(|end| end.map(|v| (v + BORDER + half).floor() + 0.5 - half))
    } else {
        [p, q]
    }
}

/// The samples of each plane and the share of the pixels of `cell` that the paths `lines`, in paint
/// order, cover at `weight` through `matrix`, default user space to the page's raster.
///
pub(crate) fn smooth(
    (lines, weight): (&[Vec<[f64; 2]>], LineWeight),
    matrix: [f64; 6],
    cell: Region,
    raster: Raster<'_>,
) -> (Vec<Vec<u8>>, Vec<u8>) {
    let size = [cell.width as usize, cell.height as usize];
    let pixels = size[0] * size[1];
    let origin = [f64::from(cell.x), f64::from(cell.y)];
    // Of each pixel the square of the nearest line's distance, and of the line whose inks it has the
    // nearest point, from the cell's corner, or on a page of told colors the line itself.
    let mut nearest = vec![f64::INFINITY; pixels];
    // Of two lines as near, the picture shows the later at the nearest point of both; where it is not
    // read, the later is taken, so that a dash over a line of its place has no edges of that one.
    let (points, whole, as_near) = match raster.colors {
        Some(_) => (0, pixels, AS_NEAR),
        None => (pixels, 0, 0.0),
    };
    let mut own = vec![[0.0f32; 2]; points];
    let mut of = vec![0u32; whole];
    let (reach, body) = (weight.reach(), weight.body());
    for (line, place) in lines.iter().zip(0u32..) {
        for ends in segments(line, matrix) {
            // Stood in the raster's pixels, not in the cell's: the same in every tile.
            let ends = stood(ends, weight).map(|[x, y]| [x - origin[0], y - origin[1]]);
            segment(size, ends, reach, |at, center, off| {
                let square = off[0] * off[0] + off[1] * off[1];
                if square > reach * reach {
                    return;
                }
                let Some(nearest) = nearest.get_mut(at) else {
                    return;
                };
                // The last painted that covers the pixel's middle, else the nearest: once one covers
                // it, a nearer one covers it too.
                if square <= body || square < *nearest + as_near {
                    if let Some(own) = own.get_mut(at) {
                        *own = [center[0] - off[0], center[1] - off[1]].map(|v| v as f32);
                    } else if let Some(of) = of.get_mut(at) {
                        *of = place;
                    }
                }
                *nearest = nearest.min(square);
            });
        }
    }
    let grounds = raster.ground.iter();
    let mut inks: Vec<Vec<u8>> = grounds.map(|ground| vec![*ground; pixels]).collect();
    let mut shares = vec![0; pixels];
    for (at, (square, share)) in nearest.iter().zip(&mut shares).enumerate() {
        let (covered, color) = match raster.colors {
            Some(told) => told.pixel(at, *square, of.get(at).copied().unwrap_or(0)),
            None => (weight.share_of(*square), None),
        };
        let covered = (covered * 255.0).round() as u8;
        if covered == 0 {
            continue;
        }
        if let Some(told) = raster.colors {
            let Some(color) = color.and_then(|color| told.samples.get(color)) else {
                continue;
            };
            *share = covered;
            for (to, sample) in inks.iter_mut().zip(color) {
                if let Some(to) = to.get_mut(at) {
                    *to = *sample;
                }
            }
            continue;
        }
        let Some(from) = own.get(at).and_then(|point| {
            raster.inks([
                f64::from(point[0]) + origin[0],
                f64::from(point[1]) + origin[1],
            ])
        }) else {
            continue;
        };
        *share = covered;
        for (to, (.., samples)) in inks.iter_mut().zip(raster.planes) {
            if let (Some(to), Some(sample)) = (to.get_mut(at), samples.get(from)) {
                *to = *sample;
            }
        }
    }
    (inks, shares)
}

/// A page shown at an angle on its raster: past its four corners the
/// raster is empty, and View's own lines, which run on past a page's edge, are cut there.
pub(crate) struct Slant {
    /// The page's own sides in points, and its way into the box about it ([`Tilt::affine`]).
    sides: [f64; 2],
    turn: [f64; 6],
    /// Pixels a point, and how far down the raster the box begins.
    scale: f64,
    down: f64,
}

impl Slant {
    /// Of a page of these sides, `down` pixels below the top of its raster; none of an upright one,
    /// whose edges are the raster's.
    pub(crate) fn of(tilt: Tilt, sides: [f64; 2], scale: f64, down: f64) -> Option<Slant> {
        (tilt != Tilt::NONE).then(|| Slant {
            sides,
            turn: tilt.affine(sides),
            scale,
            down,
        })
    }

    /// Whether the page holds this point of its raster.
    fn holds(&self, [x, y]: [f64; 2]) -> bool {
        let [a, b, c, d, e, f] = self.turn;
        let (x, y) = (x / self.scale - e, (y - self.down) / self.scale - f);
        // A turn undone is its transpose.
        let ([x, y], [width, height]) = ([a * x + b * y, c * x + d * y], self.sides);
        (0.0..=width).contains(&x) && (0.0..=height).contains(&y)
    }

    /// Takes all out of the pixels of `cell` whose middles lie off the page.
    fn cut(&self, cell: Region, inks: &mut [Vec<u8>], shares: &mut [u8]) {
        let (x, y) = (f64::from(cell.x), f64::from(cell.y));
        let (right, bottom) = (x + f64::from(cell.width), y + f64::from(cell.height));
        if [[x, y], [right, y], [right, bottom], [x, bottom]]
            .iter()
            .all(|corner| self.holds(*corner))
        {
            return;
        }
        let width = cell.width.max(1) as usize;
        for (at, share) in shares.iter_mut().enumerate() {
            let middle = [(at % width) as f64 + 0.5, (at / width) as f64 + 0.5];
            if self.holds([x + middle[0], y + middle[1]]) {
                continue;
            }
            *share = 0;
            for sample in inks.iter_mut().filter_map(|plane| plane.get_mut(at)) {
                *sample = 0;
            }
        }
    }
}

/// Draws the lines of `painted` into `tiles`, cut out of the `planes` of `region` of the page's
/// raster, on up to `threads` threads, at `weight`: `matrix` leads from default user space to the
/// raster, and a page shown at an angle is cut at its `slant`. A tile whose paths are refused stays
/// the engine's.
pub(crate) fn smooth_tiles(
    tiles: &mut [Tile],
    (painted, weight): (&Painted, LineWeight),
    (matrix, slant): ([f64; 6], Option<&Slant>),
    (region, planes): (Region, &[Plane]),
    threads: usize,
    cancel: &Cancel,
) -> Result<(), DrawError> {
    let grounds = painted.ground();
    let ground: Vec<u8> = (planes.iter())
        .map(|(name, ..)| {
            let found = grounds.iter().find(|(ink, _)| ink == name);
            found.map_or(0, |(_, sample)| *sample)
        })
        .collect();
    // The samples of each color the page tells, in the planes' order.
    let samples: Option<Vec<Vec<u8>>> = painted.samples().map(|colors| {
        let of = |inks: &Vec<(String, u8)>| {
            let sample = |(name, ..): &Plane| {
                let found = inks.iter().find(|(ink, _)| ink == name);
                found.map_or(0, |(_, sample)| *sample)
            };
            planes.iter().map(sample).collect()
        };
        colors.iter().map(of).collect()
    });
    let [a, b, c, d, e, f] = matrix;
    let scale = (a * d - b * c).abs().sqrt();
    if !(scale.is_finite() && scale > 0.0) {
        return Ok(());
    }
    let near = [NEAR / scale, 1.0 / scale, weight.over() / scale];
    let one = |tile: &mut Tile| -> Result<(), DrawError> {
        let cell = tile.region;
        let margin = f64::from(weight.margin());
        let [left, top] = [f64::from(cell.x) - margin, f64::from(cell.y) - margin];
        let [right, bottom] = [
            f64::from(cell.x + cell.width) + margin,
            f64::from(cell.y + cell.height) + margin,
        ];
        let corners = [[left, top], [right, top], [right, bottom], [left, bottom]];
        let corners = corners.map(|[x, y]| {
            let (x, y) = (x - e, y - f);
            [d * x - c * y, a * y - b * x].map(|v| v / (a * d - b * c))
        });
        let area = corners.iter().fold(
            [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ],
            |[x0, y0, x1, y1], [x, y]| [x0.min(*x), y0.min(*y), x1.max(*x), y1.max(*y)],
        );
        let lines = match painted.middles_finer(area, near, weight.ratio(), cancel) {
            Ok(lines) => lines,
            Err(DrawError::Canceled) => return Err(DrawError::Canceled),
            Err(_) => return Ok(()),
        };
        let fills = covered(painted.fills(), matrix, cell, cancel)?;
        let raster = Raster {
            region,
            planes,
            ground: &ground,
            colors: samples.as_deref().map(|samples| Told {
                samples,
                lines: &lines.colors,
                objects: &lines.objects,
                fills: fills.as_ref(),
                weight,
            }),
        };
        let (mut inks, mut share) = smooth((&lines.lines, weight), matrix, cell, raster);
        if let Some(slant) = slant {
            slant.cut(cell, &mut inks, &mut share);
        }
        for (plate, samples) in tile.plates.iter_mut().zip(inks) {
            plate.samples = samples.into();
        }
        tile.lines = Some(Lines {
            share,
            ground: ground.clone(),
        });
        Ok(())
    };
    let count = threads.min(tiles.len());
    let next = Mutex::new(tiles.iter_mut());
    let work = || loop {
        let tile = next.lock().unwrap_or_else(PoisonError::into_inner).next();
        match tile {
            Some(tile) => one(tile)?,
            None => return Ok(()),
        }
    };
    std::thread::scope(|scope| {
        let others: Vec<_> = (1..count).map(|_| scope.spawn(work)).collect();
        let first = work();
        // All joined before a panic goes on, so that it is the tile's own.
        let others: Vec<_> = others.into_iter().map(|other| other.join()).collect();
        others.into_iter().fold(first, |ended, other| {
            ended.and(other.unwrap_or_else(|payload| std::panic::resume_unwind(payload)))
        })
    })
}

impl Tile {
    /// The ground of a tile with lines as tiles of one pixel, to be composed as the tile is:
    /// on clear film one at a light cell of the checker, then one at a dark; else one.
    pub fn grounds(&self, substrate: SubstrateKind) -> Vec<Tile> {
        let Some(lines) = &self.lines else {
            return Vec::new();
        };
        let places: &[u32] = match substrate {
            SubstrateKind::Clear => &[0, CHECKER_CELL],
            SubstrateKind::Paper | SubstrateKind::Metallized => &[0],
        };
        let ground = |x: &u32| Tile {
            key: self.key,
            region: Region {
                x: *x,
                y: 0,
                width: 1,
                height: 1,
            },
            plates: (self.plates.iter().zip(&lines.ground))
                .map(|(plate, sample)| plate.like(vec![*sample]))
                .collect(),
            lines: None,
            ring: None,
            free: false,
        };
        places.iter().map(ground).collect()
    }
}

/// Mixes the color of each pixel of `region` that a line covers in part with the ground's by its
/// `share`, in `rgba`, rows of an image `width` pixels wide whose top left is `origin`,
/// clipped to it: `grounds` the colors of [`Tile::grounds`], in their order, `weight` that the tile was
/// asked with. A pixel no line covers keeps its color.
pub fn lines_over(
    region: Region,
    share: &[u8],
    grounds: &[[u8; 3]],
    rgba: &mut [u8],
    origin: (u32, u32),
    width: u32,
    weight: LineWeight,
) {
    let (Some(light), Some(dark)) = (grounds.first(), grounds.last()) else {
        return;
    };
    let rows = u32::try_from(rgba.len() / (width.max(1) as usize * 4)).unwrap_or(u32::MAX);
    let Some((left, right, top, bottom)) = overlap(origin, width, rows, region) else {
        return;
    };
    let parts = |ground: &[u8; 3]| -> [f32; 256] {
        let dark = ground.iter().map(|c| u32::from(*c)).sum::<u32>() < DARK;
        let power = if dark && !weight.scaled() {
            DARK_CURVE
        } else {
            1.0
        };
        std::array::from_fn(|share| (share as f64 / 255.0).powf(power) as f32)
    };
    let (on_light, on_dark) = (parts(light), parts(dark));
    let count = (right - left) as usize;
    for y in top..bottom {
        let from = (y - region.y) as usize * region.width as usize + (left - region.x) as usize;
        let to = ((y - origin.1) as usize * width as usize + (left - origin.0) as usize) * 4;
        let (Some(shares), Some(row)) = (
            share.get(from..from + count),
            rgba.get_mut(to..to + count * 4),
        ) else {
            continue;
        };
        for ((x, share), pixel) in (left..).zip(shares).zip(row.as_chunks_mut::<4>().0) {
            if matches!(*share, 0 | u8::MAX) {
                continue;
            }
            let (ground, parts) = match checker(x, y) {
                CHECKER_DARK => (dark, &on_dark),
                _ => (light, &on_light),
            };
            let part = parts.get(usize::from(*share)).copied().unwrap_or(1.0);
            for (channel, ground) in pixel.iter_mut().zip(ground) {
                let (own, ground) = (f32::from(*channel), f32::from(*ground));
                *channel = (ground + (own - ground) * part).round() as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::cover::cover;
    use crate::tiles::tests::{document, noise};
    use crate::{
        Cut, CutFace, Drawn, EngineRender, Field, InkKind, Offsets, PageNotes, Plate, Print,
        Region, Render, Repeat, ShownInk, ShownInks, Tile, TileCache, TileKey, TileStore, finer,
        moved, print, printed_cells, tile_cells, tile_region,
    };

    /// The plates, the ground's sample of each and the line's.
    const PLATES: [(&str, u8, u8); 3] = [("Cyan", 10, 200), ("Magenta", 0, 150), ("Black", 255, 0)];

    /// The share of an upright line in the column `x` of the page's raster.
    fn share(x: u32) -> u8 {
        [32, 255, 32]
            .get(x.wrapping_sub(20) as usize)
            .copied()
            .unwrap_or(0)
    }

    /// A tile of an upright line.
    fn tile(key: TileKey, region: Region) -> Tile {
        let row = |of: &dyn Fn(u8) -> u8| -> Vec<u8> {
            let row = (region.x..region.x + region.width).map(|x| of(share(x)));
            row.collect::<Vec<u8>>().repeat(region.height as usize)
        };
        Tile {
            key,
            region,
            plates: PLATES
                .map(|(name, ground, line)| {
                    Plate::new(
                        name,
                        None,
                        row(&|share| if share > 0 { line } else { ground }),
                    )
                })
                .to_vec(),
            lines: Some(Lines {
                share: row(&|share| share),
                ground: PLATES.map(|(_, ground, _)| ground).to_vec(),
            }),
            ring: None,
            free: false,
        }
    }

    fn shown(inks: &[(&str, InkKind)]) -> ShownInks {
        let ink = |(name, kind): &(&str, InkKind)| ShownInk {
            name: (*name).to_owned(),
            color: None,
            kind: *kind,
            opacity: kind.opacity(),
        };
        ShownInks {
            inks: inks.iter().map(ink).collect(),
            ..ShownInks::default()
        }
    }

    /// The row `y` of a tile: each pixel's share, and by the inks of each plate whether it is a
    /// line's (`Some(true)`), the ground's or nothing's (`None`).
    fn row(tile: &Tile, y: u32) -> Vec<(u8, Vec<Option<bool>>)> {
        let lines = tile.lines.as_ref().expect("the lines");
        let at = (y * tile.region.width) as usize;
        let of = |plate: &Plate, at: usize| {
            let known = PLATES.iter().find(|(name, ..)| *name == plate.name);
            let (_, ground, line) = known.expect("a plate of the tile");
            match plate.samples[at] {
                v if v == *line => Some(true),
                v if v == *ground => Some(false),
                0 => None,
                v => panic!("{}: {v} at {at}", plate.name),
            }
        };
        (at..at + tile.region.width as usize)
            .map(|at| {
                (
                    lines.share[at],
                    tile.plates.iter().map(|p| of(p, at)).collect(),
                )
            })
            .collect()
    }

    const SAME: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    const CELL: Region = Region {
        x: 0,
        y: 0,
        width: 48,
        height: 48,
    };

    /// The distance of the middle of the pixel at `x`, `y` to the segment `p`-`q`.
    fn distance([x, y]: [u32; 2], ends: [[f64; 2]; 2]) -> f64 {
        let [px, py] = foot([x, y], ends);
        (f64::from(x) + 0.5 - px).hypot(f64::from(y) + 0.5 - py)
    }

    /// The point of the segment `p`-`q` nearest to the middle of the pixel at `x`, `y`.
    fn foot([x, y]: [u32; 2], [p, q]: [[f64; 2]; 2]) -> [f64; 2] {
        let at = [f64::from(x) + 0.5 - p[0], f64::from(y) + 0.5 - p[1]];
        let way = [q[0] - p[0], q[1] - p[1]];
        let length = way[0] * way[0] + way[1] * way[1];
        let t = ((at[0] * way[0] + at[1] * way[1]) / length.max(f64::MIN_POSITIVE)).clamp(0.0, 1.0);
        [p[0] + t * way[0], p[1] + t * way[1]]
    }




    #[test]
    fn level_and_upright_lines_stand_on_pixels() {
        // Each path, and the middles of the pixels its ends lie in: its place; none is its own.
        type Row = (&'static str, Vec<[f64; 2]>, Option<[[f64; 2]; 2]>);
        let rows: [Row; 5] = [
            (
                "level, on a border",
                vec![[5.2, 10.0 - 1e-9], [40.9, 10.0 - 1e-9]],
                Some([[5.5, 10.5], [40.5, 10.5]]),
            ),
            (
                "level, at 0.3",
                vec![[40.9, 10.3], [5.2, 10.3]],
                Some([[5.5, 10.5], [40.5, 10.5]]),
            ),
            (
                "upright",
                vec![[20.8, 4.1], [20.8, 30.0]],
                Some([[20.5, 4.5], [20.5, 30.5]]),
            ),
            ("a point", vec![[7.1, 8.9]], Some([[7.5, 8.5], [7.5, 8.5]])),
            ("nearly level", vec![[4.0, 10.02], [44.0, 10.06]], None),
        ];
        let planes = [("Black".to_owned(), None, vec![200; 48 * 48])];
        let raster = Raster {
            region: CELL,
            planes: &planes,
            ground: &[0],
            colors: None,
        };
        for (what, line, place) in rows {
            let at = |pixels| (std::slice::from_ref(&line), LineWeight::new(pixels));
            let (inks, shares) = smooth(at(1), SAME, CELL, raster);
            for (at, (share, ink)) in (0..).zip(shares.iter().zip(&inks[0])) {
                let pixel = [at % 48, at / 48];
                let ends = place.unwrap_or([line[0], line[line.len() - 1]]);
                let expected = match place {
                    // Full on the line, an eighth beside it, nothing farther.
                    Some(_) => match distance(pixel, ends) {
                        d if d < 1e-9 => 255,
                        d if (d - 1.0).abs() < 1e-9 => 32,
                        d if d < 1.125 => panic!("{what}: {d} at {pixel:?}"),
                        _ => 0,
                    },
                    None => {
                        let share = 1.25 / 2.0 + 0.5 - distance(pixel, ends);
                        (share.clamp(0.0, 1.0) * 255.0).round() as u8
                    }
                };
                assert_eq!(*share, expected, "{what} at {pixel:?}");
                assert_eq!(
                    *ink,
                    if expected > 0 { 200 } else { 0 },
                    "{what} at {pixel:?}"
                );
            }
            // Across the line, away from its round ends.
            let level = line[0][1] == line[line.len() - 1][1];
            for pixels in [2, 3, 8] {
                if place.is_none() || line.len() < 2 {
                    continue;
                }
                let (_, shares) = smooth(at(pixels), SAME, CELL, raster);
                let across = (0..48).map(|v| if level { v * 48 + 20 } else { 17 * 48 + v });
                let across: Vec<u8> = across.map(|at| shares[at]).collect();
                let full = across.iter().filter(|share| **share == 255).count();
                assert_eq!(full, pixels as usize, "{what} at {pixels}: {across:?}");
                let gray = across.iter().any(|share| !matches!(share, 0 | 255));
                assert!(!gray, "{what} at {pixels}: {across:?}");
            }
            // in a finer picture an odd weight too, the same on both sides of a border.
            for pixels in [1, 3] {
                if place.is_none() || line.len() < 2 {
                    continue;
                }
                let weight = LineWeight::new(pixels).finer(24.0 / 16.0);
                let (_, shares) = smooth((std::slice::from_ref(&line), weight), SAME, CELL, raster);
                let across = (0..48).map(|v| if level { v * 48 + 20 } else { 17 * 48 + v });
                let across: Vec<u8> = across.map(|at| shares[at]).filter(|at| *at > 0).collect();
                let back: Vec<u8> = across.iter().rev().copied().collect();
                let even = !across.is_empty() && across.len().is_multiple_of(2);
                assert!(
                    even && across == back,
                    "{what} at {pixels}, finer: {across:?}"
                );
            }
        }
    }



    #[test]
    fn the_later_line_runs_over_the_earlier() {
        // At a sharp angle: beside the crossing a pixel of the later line is nearer to a place where the
        // earlier one's color still stands.
        let lines = [[[3.0, 14.2], [44.0, 25.7]], [[4.0, 23.1], [43.0, 16.4]]];
        const GROUND: [u8; 2] = [10, 20];
        const INKS: [[u8; 2]; 2] = [[200, 20], [10, 150]];
        // The engine's picture: each pixel a line passes, the later over the earlier.
        let mut planes = GROUND.map(|v| (String::new(), None, vec![v; 48 * 48]));
        for ([p, q], inks) in lines.iter().zip(INKS) {
            for step in 0..=10_000 {
                let t = f64::from(step) / 10_000.0;
                let [x, y] = [0, 1].map(|axis| (p[axis] + t * (q[axis] - p[axis])) as usize);
                for (plane, ink) in planes.iter_mut().zip(inks) {
                    plane.2[y * 48 + x] = ink;
                }
            }
        }
        let raster = Raster {
            region: CELL,
            planes: &planes,
            ground: &GROUND,
            colors: None,
        };
        let paths = lines.map(|ends| ends.to_vec());
        let (inks, shares) = smooth((&paths, LineWeight::default()), SAME, CELL, raster);
        let mut crossed = 0;
        for (at, share) in (0..).zip(&shares) {
            let pixel = [at % 48, at / 48];
            let own = [inks[0][at as usize], inks[1][at as usize]];
            let [earlier, later] = lines.map(|ends| distance(pixel, ends));
            if later <= 1.25 / 2.0 {
                assert_eq!(own, INKS[1], "the later line at {pixel:?}");
                let [x, y] = foot(pixel, lines[0]).map(|v| v as usize);
                let there = [planes[0].2[y * 48 + x], planes[1].2[y * 48 + x]];
                crossed += u32::from(earlier < later && there == INKS[0]);
            } else if *share == 0 {
                assert_eq!(own, GROUND, "the ground at {pixel:?}");
            } else {
                assert!(INKS.contains(&own), "{own:?} at {pixel:?}");
            }
        }
        assert!(crossed > 0, "no pixel nearer to the earlier line's color");
    }




    #[test]
    fn a_tile_carries_its_lines() {
        use InkKind::{Normal, Technical};
        let hash = [0; 32];
        let key = |ppi, column, row| TileKey {
            hash,
            options: Drawn::default().options(),
            page: 1,
            ppi,
            k: 1,
            column,
            row,
        };
        let sheet = (64, 48);
        let whole = tile_region(0, 0, sheet);
        let own = tile(key(72, 0, 0), whole);
        let held = |cell: (u32, u32)| (cell == (0, 0)).then_some(&own);
        let grounds = |tile: &Tile| -> Vec<(String, u8)> {
            let ground = &tile.lines.as_ref().expect("the lines").ground;
            let names = tile.plates.iter().map(|plate| plate.name.clone());
            assert_eq!(ground.len(), tile.plates.len());
            names.zip(ground.iter().copied()).collect()
        };
        let two = [("Magenta".to_owned(), 0), ("Black".to_owned(), 255)];

        // A repeat of two copies across and down, the first ink hidden.
        let repeat = |cut: Option<Arc<Cut>>| Repeat {
            frame: [0.0, 0.0, 64.0, 48.0],
            step: [64.0, 48.0],
            repeats: [true; 2],
            cut,
            faults: None,
            bottom: true,
        };
        let page = [64.0, 48.0];
        let inks = shown(&[("Magenta", Normal), ("Black", Normal)]);
        let part = Region {
            x: 0,
            y: 0,
            width: 128,
            height: 96,
        };
        let none = Offsets::default();
        let field = Field::repeat(sheet, page, &repeat(None), 72).expect("a field");
        let made = moved(own.key, part, &inks, &none, (&field, None), &held);
        assert_eq!(grounds(&made), two, "a repeat");
        for y in [0, 95] {
            let row = row(&made, y);
            let lines: Vec<u8> = row.iter().map(|(share, _)| *share).collect();
            let copies = field.runs(0, 0, 128).into_iter();
            let copies = copies.flat_map(|run| run.from..run.from + run.len);
            assert_eq!(lines, copies.map(share).collect::<Vec<_>>(), "a repeat");
            for (share, inks) in &row {
                assert!(inks.iter().all(|ink| *ink == Some(*share > 0)), "a repeat");
            }
        }

        // With a staggered cut, 8 pixels between the copies.
        let cut = Cut::new(
            &[CutFace {
                outline: vec![[4.0, 4.0], [60.0, 4.0], [60.0, 44.0], [4.0, 44.0]],
                holes: Vec::new(),
            }],
            &Cancel::new(),
        )
        .unwrap();
        let cut = Arc::new(cut.expect("a cut"));
        let repeat = repeat(Some(Arc::clone(&cut)));
        let field = Field::repeat(sheet, page, &repeat, 72).expect("a field");
        let cells = printed_cells([0, 0], (128, 96), &field);
        assert_eq!(cells, [(0, 0)]);
        let made = moved(own.key, part, &inks, &none, (&field, Some(&cut)), &held);
        assert_eq!(grounds(&made), two, "a cut");
        let (mut lines, mut gaps) = (0, 0);
        for y in 0..96 {
            for (x, (share, inks)) in row(&made, y).into_iter().enumerate() {
                // Black alone tells the ground from nothing: Magenta's ground is 0.
                let samples: Vec<u8> = (made.plates.iter())
                    .map(|plate| plate.samples[y as usize * 128 + x])
                    .collect();
                if samples == [0, 0] {
                    assert_eq!(share, 0, "the gap at {x}, {y}");
                    gaps += 1;
                } else {
                    assert_eq!(inks, [Some(share > 0); 2], "a cut at {x}, {y}");
                    lines += u32::from(share > 0);
                }
            }
        }
        assert!(lines > 0 && gaps > 0, "{lines} of lines, {gaps} of the gap");

        // A misregistration: the share wherever a shown ink has its line.
        let offsets = Offsets(vec![("Magenta".to_owned(), [7, 0])]);
        let field = Field::page(sheet);
        let made = moved(own.key, whole, &inks, &offsets, (&field, None), &held);
        assert_eq!(grounds(&made), two, "a misregistration");
        for (x, (of, _)) in (0..).zip(row(&made, 5)) {
            let most = share(x).max(x.checked_sub(7).map_or(0, share));
            assert_eq!(of, most, "a misregistration at {x}");
        }

        // The print: the ground's values through the same tables.
        let table = Arc::new(std::array::from_fn(|v| 255 - v as u8));
        let tables = vec![("Black".to_owned(), table)];
        let made = print(&own, &inks, &Print { tables }).expect("a change");
        let printed = [("Magenta".to_owned(), 0), ("Black".to_owned(), 0)];
        assert_eq!(grounds(&made), printed, "a print");
        assert_eq!(
            made.lines.as_ref().unwrap().share,
            own.lines.as_ref().unwrap().share
        );

        // The covering: Black covers the inks under it; no value changes.
        let covering = shown(&[("Magenta", Normal), ("Cyan", Normal), ("Black", Technical)]);
        let covered = cover(&own, &covering).expect("a covering ink");
        assert_eq!(
            covered.tile().lines,
            own.lines,
            "the plates stay in the tile's order"
        );
        let kept = covered.keep(&["Cyan", "Black"]);
        let ends = [("Cyan".to_owned(), 10), ("Black".to_owned(), 255)];
        assert_eq!(grounds(kept.tile()), ends, "the fold's planes");
        assert_eq!(
            kept.tile().lines.as_ref().unwrap().share,
            own.lines.as_ref().unwrap().share
        );

        // The reduction from twice the resolution: the mean share, whole inks.
        let document = document(0);
        let raster = |ppi| EngineRender.raster(&document, 1, ppi).expect("the raster");
        let cache = TileCache::new(u64::MAX, None);
        let fine = raster(144);
        let all = Region {
            x: 0,
            y: 0,
            width: fine.0,
            height: fine.1,
        };
        let mut pins = Vec::new();
        for (column, row) in tile_cells(all, fine).expect("the cells") {
            let key = TileKey {
                hash: document.hash(),
                ..key(144, column, row)
            };
            pins.push(cache.put(tile(key, tile_region(column, row, fine))));
        }
        let drawn = Drawn::default();
        let ask = (&[(0, 0)][..], 1);
        let found = finer(
            &cache,
            &EngineRender,
            &document,
            (1, 72),
            &drawn,
            (1, false),
            ask,
        );
        let made = found.expect("the finer tiles").0[0].reduce();
        assert_eq!(
            made.lines.as_ref().unwrap().ground,
            own.lines.as_ref().unwrap().ground
        );
        for (x, (of, inks)) in (0..).zip(row(&made, 9)) {
            let sum = u32::from(share(2 * x)) + u32::from(share(2 * x + 1));
            assert_eq!(u32::from(of), sum.div_ceil(2), "the reduction at {x}");
            assert_eq!(inks, [Some(of > 0); 3], "the reduction at {x}");
        }

        // The disk: a plate of noise beside one of a single value.
        let mut own = own;
        own.plates[0].samples = noise(1, own.plates[0].samples.len()).into();
        own.plates[1].samples = vec![9; own.plates[1].samples.len()].into();
        let name = format!("ifpdf-view-tiles-lines-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let store = TileStore::open(&folder, u64::MAX).expect("a store");
        store.write(Arc::new(own.clone()), Arc::new(PageNotes::default()), 1);
        store.settle();
        let read = store.read(&own.key, sheet, 1).map(|(tile, _)| tile);
        drop(store);
        std::fs::remove_dir_all(&folder).ok();
        assert_eq!(read, Some(own), "the disk");
    }
}
