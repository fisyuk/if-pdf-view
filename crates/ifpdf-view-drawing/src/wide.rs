//! Between the wide RGB of the engine's composite ([`ifpdf_preview::wide_profile`]), in words of 16
//! bits, and sRGB of 8 bits: a color a person picks goes
//! into the words, and a composite with everything laid on it comes out of them, once. Both spaces
//! have the curve of sRGB and the white of paper, so between their lights lies one matrix, and what
//! sRGB does not hold is cut to it channel by channel. A word's light and the way back serve what is
//! mixed as light, too. The way to a display's own profile is another one: a table of `ifpdf-icc`.

use std::sync::LazyLock;

use ifpdf_preview::wide_from_srgb;

/// The pixels converted together: a run of one color is filled, any other goes channel by channel,
/// which the compiler makes of vectors.
const BLOCK: usize = 32;

/// A color of the wide RGB, three words: one a person picked or the solid of an ink. sRGB does not
/// hold every one, so it is cut only where it is shown by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WideColor([u16; 3]);

impl WideColor {
    pub fn new(words: [u16; 3]) -> WideColor {
        WideColor(words)
    }

    /// A color of sRGB; [`WideColor::srgb`] gives it back.
    pub fn from_srgb(rgb: [u8; 3]) -> WideColor {
        WideColor(ways().words(rgb))
    }

    /// The color in sRGB, by the way the page's picture goes.
    pub fn srgb(self) -> [u8; 3] {
        let [red, green, blue] = self.0;
        let [red, green, blue, _] = ways().pixel([red, green, blue, u16::MAX]);
        [red, green, blue]
    }

    pub fn words(self) -> [u16; 3] {
        self.0
    }
}

/// The pixels of `wide`, four words each, as RGBA of 8 bits, opaque.
pub(crate) fn srgb(wide: &[u16]) -> Vec<u8> {
    let mut out = vec![255; wide.len()];
    srgb_into(wide, &mut out);
    out
}

/// [`srgb`] into `out`, as long as `wide`.
pub(crate) fn srgb_into(wide: &[u16], out: &mut [u8]) {
    ways().rgba(wide, out);
}

/// The tables, made once in a process.
pub(crate) fn ways() -> &'static Ways {
    static WAYS: LazyLock<Ways> = LazyLock::new(Ways::new);
    &WAYS
}

pub(crate) struct Ways {
    /// The light of a word, 0 to 1.
    light: Box<[f32; 1 << 16]>,
    /// The word of a light, at 65,536 even steps and the end of the last; a straight line lies
    /// between two of them, or the darks would be 6 words off.
    word: Box<[f32; (1 << 16) + 1]>,
    /// From the light of the wide RGB to that of sRGB, a row a channel.
    matrix: [[f32; 3]; 3],
    /// The way back.
    inward: [[f32; 3]; 3],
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

/// The engine's way from the light of sRGB to that of the wide RGB, read from what it gives for the
/// three primaries: each is a column, and a row brought to the sum 1 keeps white white.
fn inward() -> [[f64; 3]; 3] {
    let light = |primary| wide_from_srgb(primary).map(|word| decoded(f64::from(word) / 65535.0));
    let [red, green, blue] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(light);
    let row = |of: [f64; 3]| of.map(|share| share / of.iter().sum::<f64>());
    let [
        [red_r, red_g, red_b],
        [green_r, green_g, green_b],
        [blue_r, blue_g, blue_b],
    ] = [red, green, blue];
    [
        row([red_r, green_r, blue_r]),
        row([red_g, green_g, blue_g]),
        row([red_b, green_b, blue_b]),
    ]
}

fn inverse([[a, b, c], [d, e, f], [g, h, i]]: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let whole = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    [
        [e * i - f * h, c * h - b * i, b * f - c * e],
        [f * g - d * i, a * i - c * g, c * d - a * f],
        [d * h - e * g, b * g - a * h, a * e - b * d],
    ]
    .map(|row| row.map(|cofactor| cofactor / whole))
}

impl Ways {
    fn new() -> Ways {
        let mut light = Box::new([0.0; 1 << 16]);
        let mut byte = Box::new([0; 1 << 16]);
        for (word, (light, byte)) in (0..=u16::MAX).zip(light.iter_mut().zip(byte.iter_mut())) {
            let value = f64::from(word) / 65535.0;
            *light = decoded(value) as f32;
            *byte = (encoded(value) * 255.0 + 0.5) as u8;
        }
        let mut word = Box::new([0.0; (1 << 16) + 1]);
        for (step, word) in (0..=1 << 16).zip(word.iter_mut()) {
            *word = (encoded(f64::from(step) / 65536.0) * 65535.0) as f32;
        }
        let single = |rows: [[f64; 3]; 3]| rows.map(|row| row.map(|share| share as f32));
        let inward = inward();
        Ways {
            light,
            byte,
            word,
            matrix: single(inverse(inward)),
            inward: single(inward),
        }
    }

    /// The word of a light, cut to 0 to 1.
    pub(crate) fn word(&self, light: f32) -> u16 {
        let place = light.clamp(0.0, 1.0) * 65536.0;
        let step = place as usize;
        let at = |step: usize| self.word.get(step).copied().unwrap_or(65535.0);
        let (low, high) = (at(step), at(step + 1));
        (low + (high - low) * (place - step as f32) + 0.5) as u16
    }

    /// The words of a color of sRGB. The curve of both spaces is one, so the light of a byte is that
    /// of the word 257 times it.
    fn words(&self, rgb: [u8; 3]) -> [u16; 3] {
        let [red, green, blue] = rgb.map(|byte| self.light(u16::from(byte) * 257));
        self.inward.map(|[by_red, by_green, by_blue]| {
            self.word(by_red * red + by_green * green + by_blue * blue)
        })
    }

    /// The light of a word, 0 to 1.
    pub(crate) fn light(&self, word: u16) -> f32 {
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

    fn rgba(&self, wide: &[u16], out: &mut [u8]) {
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
    }

    /// At most [`BLOCK`] pixels, a channel at a time.
    fn block(&self, wide: &[[u16; 4]], out: &mut [[u8; 4]]) {
        out.fill([u8::MAX; 4]);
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

    /// The words by View's way, which are the engine's within 1; a gray's are 257 times its byte.
    fn words(color: [u8; 3]) -> [u16; 4] {
        let [red, green, blue] = WideColor::from_srgb(color).words();
        let engine = wide_from_srgb(color.map(|value| f32::from(value) / 255.0));
        for (own, engine) in [red, green, blue].into_iter().zip(engine) {
            assert!(own.abs_diff(engine) <= 1, "{color:?}: {own}, {engine}");
        }
        if color == [color[0]; 3] {
            assert_eq!(
                [red, green, blue],
                color.map(|value| u16::from(value) * 257)
            );
        }
        [red, green, blue, u16::MAX]
    }

    /// What goes from sRGB into the wide RGB comes back the same, and a run of pixels
    /// is the same by blocks and one by one, its first block of one color and its last a shorter
    /// one. Defects: the matrix by columns in place of rows, the last block left out.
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
