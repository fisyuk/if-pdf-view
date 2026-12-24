//! The app icon: one 1024 px master picture in `icons/`,
//! every smaller size resampled from it but the 16 px one, drawn by hand as the brand does,
//! and the Windows icon file made of some of those sizes. The
//! drawings are the ifPDF logo's, © 2026 Fisyuk Ilya, all rights reserved, not under this
//! repository's license (`icons/README.md`).
//!
//! - `write_icons`, ignored: draws the master and the 16 px picture, then resamples the master and
//!   writes every size and `ifpdf-view.ico`:
//!   `cargo test -p ifpdf-view --test app_icon -- --ignored write_icons`.
//! - `committed_icons_match`: the 16 px picture and its entry in the icon file against its
//!   drawing, every other committed size and entry against the committed master resampled, and the
//!   master against the drawing. Decoded pixels with a difference of at most 1 per channel, since
//!   tiny-skia's code paths differ between processors; never file bytes.

use std::error::Error;
use std::path::{Path, PathBuf};

use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Transform};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// The master's side in pixels.
const MASTER: u32 = 1024;

/// The sizes written beside the master: those of the Linux icon theme, the macOS icon set and the
/// Windows icon file.
const SIZES: [u32; 10] = [16, 20, 24, 32, 40, 48, 64, 128, 256, 512];

/// The sizes in `ifpdf-view.ico`, each a PNG entry.
const ICO_SIZES: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];

/// The largest difference per channel between a committed picture and the one it must match.
const TOLERANCE: u8 = 1;

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("icons")
}

fn png_path(size: u32) -> PathBuf {
    folder().join(format!("ifpdf-view-{size}.png"))
}

fn ico_path() -> PathBuf {
    folder().join("ifpdf-view.ico")
}



const TILE: [u8; 3] = [0xd6, 0xf4, 0xa9];
const LIDS: [u8; 3] = [0x69, 0x7f, 0x26];
const LETTERS: [u8; 3] = [0x37, 0x25, 0x57];
const DOT: [u8; 3] = [0x69, 0x7f, 0x26];
const SMALL_DOT: [u8; 3] = [0x77, 0x9a, 0x24];

/// The side drawn by hand, as the brand does, not resampled from the master.
const SMALL: u32 = 16;

/// The master drawn by code: the ifPDF logo's mark inside the outline of an eye, on the logo's
/// rounded tile. The
/// whole drawing of 1024 px is scaled by 824/1024 into the square 100..924, so the tile keeps a
/// margin of 100 px all round; macOS 27 shows it so with no plate.
fn draw_master() -> Result<Pixmap> {
    let mut pixmap = Pixmap::new(MASTER, MASTER).ok_or("no pixmap of the master's size")?;
    let scale = 824.0 / 1024.0;
    let margin = Transform::from_row(scale, 0.0, 0.0, scale, 100.0, 100.0);
    // The SVG's `translate(268.25 293.25) scale(7.5)` of the mark, inside the margin's.
    let mark = margin.pre_concat(Transform::from_row(7.5, 0.0, 0.0, 7.5, 268.25, 293.25));
    fill(&mut pixmap, &tile()?, TILE, margin);
    // The two lids, one path filled even-odd:
    // M42 512C230 58.67 794 58.67 982 512C794 965.33 230 965.33 42 512Z
    // M133.52 512C284.91 117.33 739.09 117.33 890.48 512C739.09 906.67 284.91 906.67 133.52 512Z
    let mut lids = PathBuilder::new();
    lids.move_to(42.0, 512.0);
    lids.cubic_to(230.0, 58.67, 794.0, 58.67, 982.0, 512.0);
    lids.cubic_to(794.0, 965.33, 230.0, 965.33, 42.0, 512.0);
    lids.close();
    lids.move_to(133.52, 512.0);
    lids.cubic_to(284.91, 117.33, 739.09, 117.33, 890.48, 512.0);
    lids.cubic_to(739.09, 906.67, 284.91, 906.67, 133.52, 512.0);
    lids.close();
    let lids = lids.finish().ok_or("no path of the lids")?;
    fill(&mut pixmap, &lids, LIDS, margin);
    // M4 28H20V40C20 45 23 48 28 48V24C28 11 35 4 48 4H61L56 17H49C45 17 43 20 43 24V28H60L55 40
    // H43V61H28C13 61 4 54 4 41Z
    let mut letters = PathBuilder::new();
    letters.move_to(4.0, 28.0);
    letters.line_to(20.0, 28.0);
    letters.line_to(20.0, 40.0);
    letters.cubic_to(20.0, 45.0, 23.0, 48.0, 28.0, 48.0);
    letters.line_to(28.0, 24.0);
    letters.cubic_to(28.0, 11.0, 35.0, 4.0, 48.0, 4.0);
    letters.line_to(61.0, 4.0);
    letters.line_to(56.0, 17.0);
    letters.line_to(49.0, 17.0);
    letters.cubic_to(45.0, 17.0, 43.0, 20.0, 43.0, 24.0);
    letters.line_to(43.0, 28.0);
    letters.line_to(60.0, 28.0);
    letters.line_to(55.0, 40.0);
    letters.line_to(43.0, 40.0);
    letters.line_to(43.0, 61.0);
    letters.line_to(28.0, 61.0);
    letters.cubic_to(13.0, 61.0, 4.0, 54.0, 4.0, 41.0);
    letters.close();
    let letters = letters.finish().ok_or("no path of the letters")?;
    fill(&mut pixmap, &letters, LETTERS, mark);
    // M4 6H20V22H4Z
    let dot = square(4.0, 6.0, 16.0).ok_or("no path of the dot")?;
    fill(&mut pixmap, &dot, DOT, mark);
    Ok(pixmap)
}

/// The 16 px picture: the brand's hand-tuned mark
/// on the master's rounded tile, so it
/// reads on dark grounds as on light; no eye. The tile fills the whole 16 px: View's margin of
/// 100/1024 would leave it smaller than the mark, which spans 1..15.
fn draw_small() -> Result<Pixmap> {
    let mut pixmap = Pixmap::new(SMALL, SMALL).ok_or("no pixmap of the small size")?;
    let scale = SMALL as f32 / MASTER as f32;
    let whole = Transform::from_scale(scale, scale);
    fill(&mut pixmap, &tile()?, TILE, whole);
    let at = Transform::identity();
    // M1 7H5V10C5 11.4 5.7 12 7 12V6C7 2.8 8.8 1 12 1H15L14 4H12C11 4 10.5 4.7 10.5 6V7H15L14 10
    // H10.5V15H7C3.2 15 1 13.5 1 10Z
    let mut letters = PathBuilder::new();
    letters.move_to(1.0, 7.0);
    letters.line_to(5.0, 7.0);
    letters.line_to(5.0, 10.0);
    letters.cubic_to(5.0, 11.4, 5.7, 12.0, 7.0, 12.0);
    letters.line_to(7.0, 6.0);
    letters.cubic_to(7.0, 2.8, 8.8, 1.0, 12.0, 1.0);
    letters.line_to(15.0, 1.0);
    letters.line_to(14.0, 4.0);
    letters.line_to(12.0, 4.0);
    letters.cubic_to(11.0, 4.0, 10.5, 4.7, 10.5, 6.0);
    letters.line_to(10.5, 7.0);
    letters.line_to(15.0, 7.0);
    letters.line_to(14.0, 10.0);
    letters.line_to(10.5, 10.0);
    letters.line_to(10.5, 15.0);
    letters.line_to(7.0, 15.0);
    letters.cubic_to(3.2, 15.0, 1.0, 13.5, 1.0, 10.0);
    letters.close();
    let letters = letters.finish().ok_or("no path of the small letters")?;
    fill(&mut pixmap, &letters, LETTERS, at);
    // M1 1h4v4h-4z
    let dot = square(1.0, 1.0, 4.0).ok_or("no path of the small dot")?;
    fill(&mut pixmap, &dot, SMALL_DOT, at);
    Ok(pixmap)
}





fn tile() -> Result<tiny_skia::Path> {
    let mut tile = PathBuilder::new();
    tile.move_to(224.0, 0.0);
    tile.line_to(800.0, 0.0);
    tile.cubic_to(949.0, 0.0, 1024.0, 75.0, 1024.0, 224.0);
    tile.line_to(1024.0, 800.0);
    tile.cubic_to(1024.0, 949.0, 949.0, 1024.0, 800.0, 1024.0);
    tile.line_to(224.0, 1024.0);
    tile.cubic_to(75.0, 1024.0, 0.0, 949.0, 0.0, 800.0);
    tile.line_to(0.0, 224.0);
    tile.cubic_to(0.0, 75.0, 75.0, 0.0, 224.0, 0.0);
    tile.close();
    Ok(tile.finish().ok_or("no path of the tile")?)
}

/// The picture at `size` that the committed one must match: the hand-tuned drawing at 16 px, the
/// master resampled at every other size.
fn expected(master: &Pixmap, size: u32) -> Result<Pixmap> {
    if size == SMALL {
        draw_small()
    } else {
        resample(master, size)
    }
}

fn fill(pixmap: &mut Pixmap, path: &tiny_skia::Path, [red, green, blue]: [u8; 3], at: Transform) {
    let mut paint = Paint::default();
    paint.set_color_rgba8(red, green, blue, 0xff);
    paint.anti_alias = true;
    pixmap.fill_path(path, &paint, FillRule::EvenOdd, at, None);
}

/// A square of `side` with its upper left corner at `left`, `top`.
fn square(left: f32, top: f32, side: f32) -> Option<tiny_skia::Path> {
    let mut path = PathBuilder::new();
    path.move_to(left, top);
    path.line_to(left + side, top);
    path.line_to(left + side, top + side);
    path.line_to(left, top + side);
    path.close();
    path.finish()
}

/// For each pixel of a row of `to` pixels laid over a row of `from`, the pixels of the longer row
/// under it, each with the length it covers; one pixel of `from` is `to` units long and one of
/// `to` is `from` units, so every length is a whole number and each pixel's lengths sum to `from`.
fn spans(from: u32, to: u32) -> Vec<Vec<(usize, u64)>> {
    let (from, to) = (u64::from(from), u64::from(to));
    (0..to)
        .map(|pixel| {
            let (start, end) = (pixel * from, (pixel + 1) * from);
            (start / to..end.div_ceil(to))
                .map(|under| {
                    let covered = end.min((under + 1) * to) - start.max(under * to);
                    (under as usize, covered)
                })
                .collect()
        })
        .collect()
}

/// The master resampled to `size` by area: each pixel of the result is the mean of the master's
/// premultiplied pixels under it, each weighted by the area it covers, rounded to the nearest. In
/// whole numbers, so every machine gets the same pixels from the same master.
fn resample(master: &Pixmap, size: u32) -> Result<Pixmap> {
    let side = master.width();
    if master.height() != side {
        return Err(format!("the master is {side} × {} px, not square", master.height()).into());
    }
    let spans = spans(side, size);
    let total = u64::from(side) * u64::from(side);
    let source = master.data();
    let row = side as usize * 4;
    let mut result = Pixmap::new(size, size).ok_or("no pixmap of the size")?;
    let mut pixels = result.data_mut().as_chunks_mut::<4>().0.iter_mut();
    for rows in &spans {
        for columns in &spans {
            let mut sum = [0u64; 4];
            for &(y, height) in rows {
                for &(x, width) in columns {
                    let at = y * row + x * 4;
                    for (channel, value) in sum.iter_mut().zip(&source[at..at + 4]) {
                        *channel += u64::from(*value) * height * width;
                    }
                }
            }
            let pixel = pixels.next().ok_or("fewer pixels than the size")?;
            for (out, channel) in pixel.iter_mut().zip(sum) {
                *out = u8::try_from((channel + total / 2) / total)?;
            }
        }
    }
    Ok(result)
}

/// The Windows icon file: a header of three 16-bit words (0, the type 1, the count), one 16-byte
/// directory entry per image (width, height, palette size, reserved, planes, bits per pixel, the
/// image's length and offset), then the images
/// (https://learn.microsoft.com/en-us/previous-versions/ms997538(v=msdn.10)).
///
fn ico(images: &[(u32, Vec<u8>)]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&u16::try_from(images.len())?.to_le_bytes());
    let mut offset = 6 + 16 * images.len();
    for (size, png) in images {
        let side = if *size == 256 {
            0
        } else {
            u8::try_from(*size)?
        };
        out.extend_from_slice(&[side, side, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&u32::try_from(png.len())?.to_le_bytes());
        out.extend_from_slice(&u32::try_from(offset)?.to_le_bytes());
        offset += png.len();
    }
    for (_, png) in images {
        out.extend_from_slice(png);
    }
    Ok(out)
}

/// The images of an icon file as `ico` writes it: each entry's side and its PNG stream.
fn ico_images(bytes: &[u8]) -> Result<Vec<(u32, &[u8])>> {
    let word = |at: usize| -> Result<u16> {
        let field = bytes.get(at..at + 2).ok_or("the icon file ends early")?;
        Ok(u16::from_le_bytes(field.try_into()?))
    };
    let long = |at: usize| -> Result<usize> {
        let field = bytes.get(at..at + 4).ok_or("the icon file ends early")?;
        Ok(usize::try_from(u32::from_le_bytes(field.try_into()?))?)
    };
    if (word(0)?, word(2)?) != (0, 1) {
        return Err("not an icon file".into());
    }
    (0..usize::from(word(4)?))
        .map(|index| {
            let entry = 6 + 16 * index;
            let side = *bytes.get(entry).ok_or("the icon file ends early")?;
            let (length, offset) = (long(entry + 8)?, long(entry + 12)?);
            let image = bytes
                .get(offset..offset + length)
                .ok_or("an image lies outside the icon file")?;
            Ok((if side == 0 { 256 } else { u32::from(side) }, image))
        })
        .collect()
}

/// The first pixel where two pictures differ by more than `TOLERANCE` in a channel.
fn first_difference(found: &Pixmap, expected: &Pixmap) -> Option<String> {
    let (width, height) = (found.width(), found.height());
    if (width, height) != (expected.width(), expected.height()) {
        let (w, h) = (expected.width(), expected.height());
        return Some(format!("{width} × {height} px, expected {w} × {h} px"));
    }
    let pixels = found
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(expected.data().as_chunks::<4>().0);
    pixels
        .enumerate()
        .find(|(_, (a, b))| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > TOLERANCE))
        .map(|(index, (a, b))| {
            let (x, y) = (index % width as usize, index / width as usize);
            format!("pixel {x}, {y} is {a:?}, expected {b:?} (premultiplied RGBA)")
        })
}

#[test]
#[ignore = "writes the committed icons; run by hand when the master changes"]
fn write_icons() -> Result<()> {
    std::fs::create_dir_all(folder())?;
    std::fs::write(png_path(MASTER), draw_master()?.encode_png()?)?;
    // Resampled from the master as written, as `committed_icons_match` reads it.
    let master = Pixmap::load_png(png_path(MASTER))?;
    let mut images = Vec::new();
    for size in SIZES {
        let png = expected(&master, size)?.encode_png()?;
        std::fs::write(png_path(size), &png)?;
        if ICO_SIZES.contains(&size) {
            images.push((size, png));
        }
    }
    std::fs::write(ico_path(), ico(&images)?)?;
    Ok(())
}

/// a master changed without the sizes written again, or a size edited by hand, fails here.
#[test]
fn committed_icons_match() -> Result<()> {
    let stale = "; run `cargo test -p ifpdf-view --test app_icon -- --ignored write_icons`";
    let master = Pixmap::load_png(png_path(MASTER))?;
    if let Some(difference) = first_difference(&master, &draw_master()?) {
        panic!(
            "{} against the drawing: {difference}{stale}",
            png_path(MASTER).display()
        );
    }
    for size in SIZES {
        let committed = Pixmap::load_png(png_path(size))?;
        if let Some(difference) = first_difference(&committed, &expected(&master, size)?) {
            panic!(
                "{} against its drawing or the master: {difference}{stale}",
                png_path(size).display()
            );
        }
    }
    let bytes = std::fs::read(ico_path())?;
    let images = ico_images(&bytes)?;
    let sizes: Vec<u32> = images.iter().map(|&(size, _)| size).collect();
    assert_eq!(
        sizes,
        ICO_SIZES,
        "the sizes in {}{stale}",
        ico_path().display()
    );
    for (size, png) in images {
        let committed = Pixmap::decode_png(png)?;
        if let Some(difference) = first_difference(&committed, &expected(&master, size)?) {
            panic!("{size} px in {}: {difference}{stale}", ico_path().display());
        }
    }
    Ok(())
}
