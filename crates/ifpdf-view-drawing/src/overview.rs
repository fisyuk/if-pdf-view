//! A whole-page picture made small: what the navigator draws.

use crate::{Field, Region, TILE_SIDE, ViewImage};

/// The longest side the session asks of [`overview`], in pixels.
pub const OVERVIEW: u32 = 2 * TILE_SIDE;

/// How many of `from` places in a row go into each of `to`, place x into ⌊x · `to` / `from`⌋.
fn runs(from: u32, to: u32) -> Vec<usize> {
    let (from, to) = (u64::from(from), u64::from(to));
    let first = |place: u64| (place * from).div_ceil(to);
    (0..to)
        .map(|place| usize::try_from(first(place + 1) - first(place)).unwrap_or(0))
        .collect()
}

/// A whole-page image in small, a whole-page image itself: its raster and its region are its
/// sides. Every pixel of `image` goes into one pixel, x to ⌊x · w / W⌋, and each pixel is the
/// mean of its own, so no thin line and no small mark is skipped; the longer side becomes
/// `most`, the other in proportion and at least 1; an image no larger is copied. The `ppi` stays
/// the image's, the one its inks were drawn at.
pub fn overview(image: &ViewImage, most: u32) -> ViewImage {
    let (width, height) = (image.region.width, image.region.height);
    let longer = width.max(height);
    if longer <= most || width == 0 || height == 0 {
        return image.clone();
    }
    let small = |side: u32| {
        let side = u64::from(side) * u64::from(most) + u64::from(longer / 2);
        u32::try_from(side / u64::from(longer))
            .unwrap_or(most)
            .max(1)
    };
    let sides = (small(width), small(height));
    let columns = runs(width, sides.0);
    let region = Region {
        x: 0,
        y: 0,
        width: sides.0,
        height: sides.1,
    };
    let mut out = ViewImage::new(image.page, image.ppi, Field::page(sides), region).at(image.tilt);
    let mut lines = image.rgba.chunks_exact(width as usize * 4);
    let into = out.rgba.chunks_exact_mut(sides.0 as usize * 4);
    for (into, rows) in into.zip(runs(height, sides.1)) {
        let mut sums = vec![[0_u64; 4]; columns.len()];
        for line in lines.by_ref().take(rows) {
            let mut rest = line.as_chunks::<4>().0;
            for (sum, run) in sums.iter_mut().zip(&columns) {
                let (own, after) = rest.split_at((*run).min(rest.len()));
                for pixel in own {
                    for (sum, value) in sum.iter_mut().zip(pixel) {
                        *sum += u64::from(*value);
                    }
                }
                rest = after;
            }
        }
        for ((pixel, sum), run) in into
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(sums)
            .zip(&columns)
        {
            let count = (run * rows).max(1) as u64;
            *pixel = sum.map(|sum| u8::try_from((sum + count / 2) / count).unwrap_or(255));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: u32, height: u32, rgba: Vec<u8>) -> ViewImage {
        let region = Region {
            x: 0,
            y: 0,
            width,
            height,
        };
        let mut image = ViewImage::new(3, 72, Field::page((width, height)), region);
        image.rgba = rgba;
        image
    }

    /// a small image is the mean of every pixel that falls into each of its own; an
    /// image within the bound comes out as it is.
    #[test]
    fn every_pixel_counts() {
        // 5 × 3 at most 2 a side is 2 × 1 (3 · 2 / 5 = 1.2): columns 0 to 2 go left (⌊2 · 2 / 5⌋ =
        // 0), 3 and 4 right. Red is 10 a column, green 100 a row, blue one pixel of 180.
        let mut rgba = Vec::new();
        for y in 0..3_u8 {
            for x in 0..5_u8 {
                let blue = if (x, y) == (4, 2) { 180 } else { 0 };
                rgba.extend([10 * x, 100 * y, blue, 255]);
            }
        }
        let source = image(5, 3, rgba);
        let small = overview(&source, 2);
        // Left: the mean of 0, 10, 20; right: of 30, 40; blue 180 / 6.
        assert_eq!(small.rgba, [10, 100, 0, 255, 35, 100, 30, 255]);
        assert_eq!((small.raster, small.page), ((2, 1), 3));
        assert_eq!((small.region.width, small.region.height), (2, 1));
        assert_eq!(overview(&source, 5), source, "within the bound");

        // One black pixel of 2000 × 10, at a place no step of four reads.
        let mut rgba = vec![255; 2000 * 10 * 4];
        let at = (7 * 2000 + 1001) * 4;
        rgba[at..at + 3].fill(0);
        let small = overview(&image(2000, 10, rgba), 512);
        assert_eq!(small.raster, (512, 3), "10 · 512 / 2000 is 2.56");
        let pixels = small.rgba.as_chunks::<4>().0;
        let darker: Vec<usize> = (0..pixels.len()).filter(|i| pixels[*i][0] < 255).collect();
        // Column ⌊1001 · 512 / 2000⌋ = 256 of row ⌊7 · 3 / 10⌋ = 2.
        assert_eq!(darker, [2 * 512 + 256]);
    }
}
