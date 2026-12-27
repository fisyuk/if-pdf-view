//! From the wide RGB of the engine's composite ([`ifpdf_preview::wide_profile`]) to sRGB of 8 bits.
//! Both spaces have the curve of sRGB and the white of
//! paper, so between their lights lies one matrix, and what sRGB does not hold is cut to it channel
//! by channel. The way to a display's own profile is another one: a table of `ifpdf-icc`.

use std::sync::LazyLock;

use ifpdf_preview::wide_from_srgb;

/// The pixels converted together: a run of one color is filled, any other goes channel by channel,
/// which the compiler makes of vectors.
const BLOCK: usize = 32;

/// The pixels of `wide`, four words each, as RGBA of 8 bits, opaque.
pub(crate) fn srgb(wide: &[u16]) -> Vec<u8> {
    static WAY: LazyLock<ToSrgb> = LazyLock::new(ToSrgb::new);
    WAY.rgba(wide)
}

struct ToSrgb {
    /// The light of a word, 0 to 1.
    light: Box<[f32; 1 << 16]>,
    /// From the light of the wide RGB to that of sRGB, a row a channel.
    matrix: [[f32; 3]; 3],
    /// The sRGB of a light, of 65535.
    byte: Box<[u8; 1 << 16]>,
}

/// The light of an encoded value, both 0 to 1 (IEC 61966-2-1).
fn decoded(value: f64) -> f64 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// The other way.
fn encoded(light: f64) -> f64 {
    if light <= 0.003_130_8 {
        light * 12.92
    } else {
        1.055 * light.powf(1.0 / 2.4) - 0.055
    }
}

/// The inverse of the engine's way from sRGB, read from what it gives for the three primaries: each
/// is a column, and a row brought to the sum 1 keeps white white.
fn matrix() -> [[f32; 3]; 3] {
    let light = |primary| wide_from_srgb(primary).map(|word| decoded(f64::from(word) / 65535.0));
    let [red, green, blue] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(light);
    let row = |of: [f64; 3]| of.map(|share| share / of.iter().sum::<f64>());
    let [
        [red_r, red_g, red_b],
        [green_r, green_g, green_b],
        [blue_r, blue_g, blue_b],
    ] = [red, green, blue];
    let [a, b, c] = row([red_r, green_r, blue_r]);
    let [d, e, f] = row([red_g, green_g, blue_g]);
    let [g, h, i] = row([red_b, green_b, blue_b]);
    let whole = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    [
        [e * i - f * h, c * h - b * i, b * f - c * e],
        [f * g - d * i, a * i - c * g, c * d - a * f],
        [d * h - e * g, b * g - a * h, a * e - b * d],
    ]
    .map(|row| row.map(|cofactor| (cofactor / whole) as f32))
}

impl ToSrgb {
    fn new() -> ToSrgb {
        let mut light = Box::new([0.0; 1 << 16]);
        let mut byte = Box::new([0; 1 << 16]);
        for (word, (light, byte)) in (0..=u16::MAX).zip(light.iter_mut().zip(byte.iter_mut())) {
            let value = f64::from(word) / 65535.0;
            *light = decoded(value) as f32;
            *byte = (encoded(value) * 255.0 + 0.5) as u8;
        }
        ToSrgb {
            light,
            matrix: matrix(),
            byte,
        }
    }

    fn light(&self, word: u16) -> f32 {
        self.light.get(usize::from(word)).copied().unwrap_or(1.0)
    }

    /// The sRGB of a light of 65535, in it.
    fn byte(&self, light: i32) -> u8 {
        let light = usize::from(light as u16);
        self.byte.get(light).copied().unwrap_or(u8::MAX)
    }

    fn pixel(&self, [red, green, blue, _]: [u16; 4]) -> [u8; 4] {
        let light = [red, green, blue].map(|word| self.light(word));
        let [red, green, blue] = self.matrix.map(|row| self.byte(place(row, light)));
        [red, green, blue, 255]
    }

    fn rgba(&self, wide: &[u16]) -> Vec<u8> {
        let mut out = vec![255; wide.len()];
        let blocks = wide.as_chunks::<4>().0.chunks(BLOCK);
        for (wide, out) in blocks.zip(out.as_chunks_mut::<4>().0.chunks_mut(BLOCK)) {
            let Some(first) = wide.first() else {
                continue;
            };
            // No early end: a loop without one is made of vectors.
            if wide
                .iter()
                .fold(true, |same, pixel| same & (pixel == first))
            {
                out.fill(self.pixel(*first));
            } else {
                self.block(wide, out);
            }
        }
        out
    }

    /// At most [`BLOCK`] pixels, a channel at a time.
    fn block(&self, wide: &[[u16; 4]], out: &mut [[u8; 4]]) {
        let (mut reds, mut greens, mut blues) = ([0.0; BLOCK], [0.0; BLOCK], [0.0; BLOCK]);
        let lights = reds.iter_mut().zip(&mut greens).zip(&mut blues);
        for (((red, green), blue), pixel) in lights.zip(wide) {
            [*red, *green, *blue, _] = pixel.map(|word| self.light(word));
        }
        for (channel, row) in self.matrix.iter().enumerate() {
            let mut places = [0; BLOCK];
            let lights = reds.iter().zip(&greens).zip(&blues);
            for (to, ((red, green), blue)) in places.iter_mut().zip(lights) {
                *to = place(*row, [*red, *green, *blue]);
            }
            for (pixel, light) in out.iter_mut().zip(places) {
                if let Some(value) = pixel.get_mut(channel) {
                    *value = self.byte(light);
                }
            }
        }
    }
}

/// The light one row of the matrix gives, cut to 0 to 1, of 65535.
#[inline(always)]
fn place([by_red, by_green, by_blue]: [f32; 3], [red, green, blue]: [f32; 3]) -> i32 {
    let light = by_red * red + by_green * green + by_blue * blue;
    (light.clamp(0.0, 1.0) * 65535.0 + 0.5) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(color: [u8; 3]) -> [u16; 4] {
        let [red, green, blue] = wide_from_srgb(color.map(|value| f32::from(value) / 255.0));
        [red, green, blue, u16::MAX]
    }

    /// what the engine brings from sRGB into the wide RGB comes
    /// back the same, and a run of pixels is the same by blocks and one by one, its first block of
    /// one color and its last a shorter one. Defects: the matrix by columns in place of rows, the
    /// last block left out.
    #[test]
    fn a_color_of_srgb_comes_back() {
        let step = |at: u32| u8::try_from(at % 18 * 15).expect("a step");
        let grid: Vec<[u8; 3]> = (0..18 * 18 * 18)
            .map(|at| [step(at / 324), step(at / 18), step(at)])
            .collect();
        let wide: Vec<u16> = grid.iter().flat_map(|color| words(*color)).collect();
        let back = srgb(&wide);
        assert_eq!(back.len(), wide.len());
        for (color, [red, green, blue, alpha]) in grid.iter().zip(back.as_chunks::<4>().0) {
            assert_eq!((*color, 255), ([*red, *green, *blue], *alpha));
        }

        let run: Vec<u16> = (0..70u8)
            .map(|at| {
                if at < 32 {
                    [200, 40, 30]
                } else {
                    [at, 3 * at, 255 - at]
                }
            })
            .flat_map(words)
            .collect();
        let alone = run.as_chunks::<4>().0.iter().flat_map(|pixel| srgb(pixel));
        assert_eq!(srgb(&run), alone.collect::<Vec<u8>>());
    }
}
