//! Colors of today's picture to the values of one display: the
//! engine's sRGB through the display's own profile, by a table made once for each profile. No
//! interface and no system here: who converts, and where, is the Window's.

use std::fmt;

use ifpdf_icc::{Intent, Limits, Model, Options, Precalc, Profile, Transform};
use ifpdf_render::Profiles;

/// The nodes along one side of the table. 255 is 5 × 51, so a node falls on every fifth value:
/// the one side of those tried with an error under half a step.
const SIDE: usize = 52;
/// Values of 255 in a cell.
const CELL: u32 = 5;
/// One step of 255 in 16 bits.
const STEP: u32 = 257;
/// The pixels along one side of the dither: a picture cut at a multiple of it goes on.
pub const DITHER: usize = 8;

/// A color of the display in 16 bits.
type Wide = [u16; 3];

/// Why a profile gives no table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenError(String);

impl fmt::Display for ScreenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ScreenError {}

/// Colors of today's picture to the values of one display.
pub struct ScreenTable {
    /// SIDE³ colors, the blue's place the fastest.
    nodes: Vec<Wide>,
    /// The start of the SHA-256 of the profile.
    id: u64,
}

impl fmt::Debug for ScreenTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ScreenTable({:016x})", self.id)
    }
}

/// Two tables of one profile are one.
impl PartialEq for ScreenTable {
    fn eq(&self, other: &ScreenTable) -> bool {
        self.id == other.id
    }
}

impl ScreenTable {
    /// The table to the display of `profile`; none where the profile changes nothing anyone could
    /// see. Some milliseconds: off the interface's thread.
    pub fn new(profile: &[u8]) -> Result<Option<Self>, ScreenError> {
        let nodes = nodes(&link(profile)?)?;
        if changes_nothing(&nodes) {
            return Ok(None);
        }
        let hash = ifpdf_view_document::sha256(profile);
        let id = hash
            .first_chunk::<8>()
            .map_or(0, |start| u64::from_be_bytes(*start));
        Ok(Some(ScreenTable { nodes, id }))
    }

    /// Two tables of one profile have one id.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// One flat color, 0 to 1, to the nearest value of 255: no dither.
    pub fn color(&self, rgb: [f32; 3]) -> [f32; 3] {
        // The parts of a cell in 256ths: a brush's color is not always a whole value.
        const PART: u32 = 256;
        let places = rgb.map(|v| (v.clamp(0.0, 1.0) * (255 * PART) as f32).round() as u32);
        self.between(places, CELL * PART).map(|value| {
            let value = (u32::from(value) + STEP / 2) / STEP;
            value as f32 / 255.0
        })
    }

    /// Pixels of RGBA in place, from the display's sRGB to its values, with dither; alpha stays, and
    /// a pixel without opacity is left. A run of equal pixels is converted once. The first row and
    /// column are the start of the dither's pattern: a part of a picture begins at a multiple of
    /// [`DITHER`].
    pub fn pixels(&self, rgba: &mut [u8], width: usize) {
        for (y, row) in rgba.chunks_mut(4 * width.max(1)).enumerate() {
            let lifts = lifts(y);
            let mut x = 0;
            for run in row.as_chunks_mut::<4>().0.chunk_by_mut(|a, b| a == b) {
                let start = x;
                x += run.len();
                let Some([r, g, b, alpha]) = run.first().copied() else {
                    continue;
                };
                if alpha == 0 {
                    continue;
                }
                let wide = self.value([r, g, b]);
                let phase = lifts.iter().cycle().skip(start % DITHER);
                for ([r, g, b, _], lift) in run.iter_mut().zip(phase) {
                    [*r, *g, *b] = dithered(wide, *lift);
                }
            }
        }
    }

    /// The display's color of a pixel, before the dither.
    fn value(&self, rgb: [u8; 3]) -> Wide {
        self.between(rgb.map(u32::from), CELL)
    }

    /// Tetrahedral interpolation at `places` along the axes, in units of which a cell has `cell`:
    /// from the cell's low corner to its high one along the axes in the order of their ways. Grays
    /// stay on the diagonal.
    fn between(&self, places: [u32; 3], cell: u32) -> Wide {
        // Which cell, and the way into it with the axis's step between nodes under it: one number,
        // so that the axes are put in order by comparing three numbers.
        let axis = |place: u32, step: u32| {
            let at = (place / cell).min(SIDE as u32 - 2);
            (at * step, (place - at * cell) << 16 | step)
        };
        let [r, g, b] = places;
        let side = SIDE as u32;
        let (r, g, b) = (axis(r, side * side), axis(g, side), axis(b, 1));
        let (high, low) = (r.1.max(g.1), r.1.min(g.1));
        let (first, rest) = (high.max(b.1), high.min(b.1));
        let (second, third) = (rest.max(low), rest.min(low));

        let mut corner = r.0 + g.0 + b.0;
        let mut sum = [cell / 2; 3];
        let mut add = |corner: u32, weight: u32| {
            let node = self.nodes.get(corner as usize).copied().unwrap_or_default();
            for (sum, node) in sum.iter_mut().zip(node) {
                *sum += weight * u32::from(node);
            }
        };
        add(corner, cell - (first >> 16));
        for (axis, next) in [(first, second), (second, third), (third, 0)] {
            corner += axis & 0xffff;
            add(corner, (axis >> 16) - (next >> 16));
        }
        sum.map(|sum| (sum / cell) as u16)
    }
}

/// A display's color in its 8 bits: the threshold `lift` of the pixel's place, one for the three
/// colors, decides between two neighboring values. A whole value stays.
fn dithered(wide: Wide, lift: u32) -> [u8; 3] {
    wide.map(|value| ((u32::from(value) * 2 + lift) / (2 * STEP)) as u8)
}

/// The thresholds of row `y`: Bayer's order of 8 × 8 as parts of twice a step, 4, 12, … 508 of 514.
fn lifts(y: usize) -> [u32; DITHER] {
    std::array::from_fn(|x| {
        let order = (0..3).fold(0, |order, bit| {
            let (x, y) = ((x >> bit & 1) as u32, (y >> bit & 1) as u32);
            order << 2 | (x ^ y) << 1 | y
        });
        order * 8 + 4
    })
}

/// From the engine's sRGB, the profile today's pictures are made to, to the display's: relative
/// colorimetric (ICC.1:2022, 6.2.2: the paper's white is the display's) with black point
/// compensation (ISO 18619:2015).
fn link(profile: &[u8]) -> Result<Transform, ScreenError> {
    let refused = |error: ifpdf_icc::Error| ScreenError(error.to_string());
    let limits = Limits::default();
    let from = Profile::from_bytes(Profiles::default().bytes().rgb, &limits).map_err(refused)?;
    let to = Profile::from_bytes(profile, &limits).map_err(refused)?;
    let options = Options {
        intent: Intent::RelativeColorimetric,
        black_point_compensation: true,
        precalc: Precalc::High,
    };
    Transform::new(&from, Model::Rgb, &to, Model::Rgb, &options, &limits).map_err(refused)
}

/// The nodes' own colors, in their order.
fn grid() -> impl Iterator<Item = Wide> {
    let at = |n: usize| (n as u32 * CELL * STEP) as u16;
    (0..SIDE).flat_map(move |r| {
        (0..SIDE).flat_map(move |g| (0..SIDE).map(move |b| [at(r), at(g), at(b)]))
    })
}

/// The display's color at each node. White and black are whole, so that the dither leaves paper and
/// full black flat: the transform rounds them by up to two steps on a measured display.
fn nodes(link: &Transform) -> Result<Vec<Wide>, ScreenError> {
    let input: Vec<u16> = grid().flatten().collect();
    let mut out = vec![0; input.len()];
    (link.apply(&input, &mut out)).map_err(|error| ScreenError(error.to_string()))?;
    let mut nodes = out.as_chunks::<3>().0.to_vec();
    if let [black, .., white] = nodes.as_mut_slice() {
        *black = [0; 3];
        *white = [u16::MAX; 3];
    }
    Ok(nodes)
}

/// Whether no node differs from its own color by more than half a step of 255.
fn changes_nothing(nodes: &[Wide]) -> bool {
    (nodes.iter().zip(grid())).all(|(node, own)| {
        (node.iter().zip(own)).all(|(a, b)| u32::from(a.abs_diff(b)) <= STEP / 2)
    })
}

/// Displays' profiles for the tests of this crate and those over it.
#[cfg(any(test, feature = "testing"))]
pub mod screen_testing {
    /// sRGB's primaries, adapted to D50.
    const SRGB: [[f64; 3]; 3] = [
        [0.4360, 0.2225, 0.0139],
        [0.3851, 0.7169, 0.0971],
        [0.1431, 0.0606, 0.7141],
    ];

    /// The engine's own sRGB: a display that needs nothing.
    pub fn srgb() -> Vec<u8> {
        ifpdf_render::Profiles::default().bytes().rgb.to_vec()
    }

    /// A display with sRGB's red and green changed over.
    pub fn swapped() -> Vec<u8> {
        let [r, g, b] = SRGB;
        display([g, r, b])
    }

    /// A display of wide primaries.
    pub fn wide() -> Vec<u8> {
        display([
            [0.5151, 0.2412, -0.0011],
            [0.2920, 0.6922, 0.0419],
            [0.1571, 0.0666, 0.7841],
        ])
    }

    /// A matrix profile of a display with the curve 2.2, version 2.1 (ICC.1:2001-04), of the
    /// colorants of red, green and blue.
    fn display(colorants: [[f64; 3]; 3]) -> Vec<u8> {
        // s15Fixed16Number.
        let xyz = |value: [f64; 3]| {
            let mut data = b"XYZ \0\0\0\0".to_vec();
            for v in value {
                data.extend(((v * 65536.0).round() as i32).to_be_bytes());
            }
            data
        };
        let white = [0.9642, 1.0, 0.8249];
        // One u8Fixed8Number, 2.2, and the padding to four bytes.
        let curve = || b"curv\0\0\0\0\0\0\0\x01\x02\x33\0\0".to_vec();
        let [r, g, b] = colorants;
        let tags: [(&[u8; 4], Vec<u8>); 7] = [
            (b"wtpt", xyz(white)),
            (b"rXYZ", xyz(r)),
            (b"gXYZ", xyz(g)),
            (b"bXYZ", xyz(b)),
            (b"rTRC", curve()),
            (b"gTRC", curve()),
            (b"bTRC", curve()),
        ];
        let start = 128 + 4 + 12 * tags.len();
        let mut table = (tags.len() as u32).to_be_bytes().to_vec();
        let mut body: Vec<u8> = Vec::new();
        for (name, data) in &tags {
            table.extend(*name);
            table.extend(((start + body.len()) as u32).to_be_bytes());
            table.extend((data.len() as u32).to_be_bytes());
            body.extend(data);
        }
        let mut out = ((start + body.len()) as u32).to_be_bytes().to_vec();
        out.extend([0; 4]);
        out.extend([2, 0x10, 0, 0]);
        out.extend(b"mntrRGB XYZ ");
        // 2026-01-01.
        out.extend([0x07, 0xEA, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0]);
        out.extend(b"acsp");
        out.resize(68, 0);
        // The header's illuminant is the bare number of an XYZ.
        out.extend(xyz(white).split_off(8));
        out.resize(128, 0);
        out.extend(table);
        out.extend(body);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(profile: &[u8]) -> ScreenTable {
        ScreenTable::new(profile)
            .expect("a table")
            .expect("the profile changes colors")
    }

    /// every gray and each channel's ramp, the others at none and full, against the transform.
    #[test]
    fn a_table_gives_what_the_transform_gives() {
        let profile = screen_testing::wide();
        let (table, link) = (table(&profile), link(&profile).expect("a link"));
        let ramps = (0..3).flat_map(|channel| {
            [0, 255].into_iter().flat_map(move |others| {
                (0..=255)
                    .map(move |v| std::array::from_fn(|c| if c == channel { v } else { others }))
            })
        });
        let colors = (0..=255).map(|v| [v; 3]).chain(ramps);
        // The four values next to black lie between it, which is whole by rule, and the first node.
        let colors =
            colors.filter(|c: &[u8; 3]| c.iter().all(|v| *v == 0) || c.iter().any(|v| *v > 4));
        for color in colors {
            let mut exact = [0; 3];
            link.apply(&color.map(|v| u16::from(v) * 257), &mut exact)
                .expect("converts");
            let got = table.value(color);
            for (got, exact) in got.iter().zip(exact) {
                assert!(
                    u32::from(got.abs_diff(exact)) <= STEP / 2,
                    "{color:?} gave {got:?}, not {exact:?}"
                );
            }
        }
    }

    /// `pixels` by the rule itself: each pixel converted alone, with the threshold of its place.
    fn one_by_one(table: &ScreenTable, rgba: &[u8], width: usize) -> Vec<u8> {
        let mut out = rgba.to_vec();
        for (n, pixel) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if pixel[3] > 0 {
                let wide = table.value([pixel[0], pixel[1], pixel[2]]);
                let lift = lifts(n / width)[n % width % DITHER];
                pixel[..3].copy_from_slice(&dithered(wide, lift));
            }
        }
        out
    }

    /// the dither keeps a color's mean, leaves white, black and what is not seen, and goes on
    /// from image to image; a run of one color ends where its color does.
    #[test]
    fn the_dither_keeps_the_color_and_the_paper() {
        let table = table(&screen_testing::wide());
        let block = |pixel: [u8; 4]| {
            let mut pixels = pixel.repeat(DITHER * DITHER);
            table.pixels(&mut pixels, DITHER);
            pixels
        };
        for color in [[200, 30, 90], [17, 18, 19], [128; 3], [254, 255, 1]] {
            let [r, g, b] = color;
            let got = block([r, g, b, 255]);
            for (channel, wide) in table.value(color).into_iter().enumerate() {
                let sum: u32 = (got.as_chunks::<4>().0.iter())
                    .map(|p| u32::from(p[channel]))
                    .sum();
                let far = f64::from(sum) / 64.0 - f64::from(wide) / f64::from(STEP);
                assert!(far.abs() <= 1.0 / 64.0, "{color:?}, {channel}: {far}");
            }
        }
        for kept in [[255; 4], [0, 0, 0, 255], [200, 30, 90, 0]] {
            assert_eq!(block(kept), kept.repeat(DITHER * DITHER));
        }

        // Runs of 1 to 23 pixels, some of them of the color before with another opacity.
        let (width, height) = (96, 2 * DITHER);
        let mut picture = Vec::new();
        for n in 0_usize.. {
            let color = [
                (n / 2 * 37) as u8,
                90,
                (n / 2 * 11) as u8,
                [255, 128][n % 2],
            ];
            picture.extend(color.repeat(n * 7 % 23 + 1));
            if picture.len() >= 4 * width * height {
                break;
            }
        }
        picture.truncate(4 * width * height);
        let mut whole = picture.clone();
        table.pixels(&mut whole, width);
        assert_eq!(whole, one_by_one(&table, &picture, width));

        let cut = 5 * DITHER;
        let part = |from: usize, to: usize| {
            let mut part: Vec<u8> = (picture.chunks_exact(4 * width))
                .flat_map(|row| row[4 * from..4 * to].to_vec())
                .collect();
            table.pixels(&mut part, to - from);
            part
        };
        let (left, right) = (part(0, cut), part(cut, width));
        let joined: Vec<u8> = (left.chunks_exact(4 * cut))
            .zip(right.chunks_exact(4 * (width - cut)))
            .flat_map(|(left, right)| [left, right].concat())
            .collect();
        assert!(whole == joined, "a seam at a multiple of {DITHER}");
    }
}
