//! The picture on the clipboard for the report, on Windows:
//! what is there by its formats alone, and the picture itself on a thread of its own, for
//! another program may hold the clipboard open or be slow to give what it promised.

#![allow(unsafe_code)]

use std::ffi::c_void;
use std::ptr::null_mut;
use std::time::Duration;

use ifpdf_view_commands::problem::{NoPicture, limits};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetDC, GetDIBits, GetObjectW,
    HBITMAP, RGBQUAD, ReleaseDC,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW,
};
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::System::Ole::{
    CF_BITMAP, CF_DIB, CF_DIBV5, CF_HDROP, CF_TEXT, CF_UNICODETEXT,
};
use windows_sys::w;

use crate::clipboard::{Asker, Holds, Takes, takes};

/// How many times the clipboard is tried, and how far apart: it does not open while another
/// window has it open
/// (<https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-openclipboard>).
const TRIES: usize = 10;
const APART: Duration = Duration::from_millis(20);

/// The number of the format `PNG`, which programs register by its name; 0, which is no format,
/// where the system gives none.
fn png_format() -> u32 {
    // SAFETY: the name is a wide string with its zero at the end, alive for the whole program.
    unsafe { RegisterClipboardFormatW(w!("PNG")) }
}

fn has(format: u32) -> bool {
    // SAFETY: takes a number and needs no open clipboard.
    unsafe { IsClipboardFormatAvailable(format) != 0 }
}

/// What the clipboard holds, by its formats alone.
pub(crate) fn holds() -> Holds {
    let any = |formats: &[u16]| formats.iter().any(|format| has(u32::from(*format)));
    Holds {
        text: any(&[CF_UNICODETEXT, CF_TEXT]),
        picture: has(png_format()) || any(&[CF_BITMAP, CF_DIB, CF_DIBV5]),
        file: any(&[CF_HDROP]),
    }
}

/// The picture on the clipboard for the report, told to `came` from a thread of its own.
pub(crate) fn picture(came: impl FnOnce(Result<Vec<u8>, NoPicture>) + Send + 'static) {
    std::thread::spawn(move || came(read()));
}

/// The clipboard open in this thread; closed when it is dropped.
struct Open;

impl Open {
    fn new() -> Option<Open> {
        for attempt in 0..TRIES {
            if attempt > 0 {
                std::thread::sleep(APART);
            }
            // SAFETY: no window is named; what is opened is closed by `Drop`, in this thread.
            if unsafe { OpenClipboard(null_mut()) } != 0 {
                return Some(Open);
            }
        }
        None
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: this thread has the clipboard open.
        unsafe {
            CloseClipboard();
        }
    }
}

/// What the button Paste Picture takes from the clipboard.
fn read() -> Result<Vec<u8>, NoPicture> {
    match takes(holds(), Asker::Button) {
        Takes::File => return Err(NoPicture::File),
        Takes::Text | Takes::Nothing => return Err(NoPicture::None),
        Takes::Picture => {}
    }
    let open = Open::new().ok_or(NoPicture::Unread)?;
    if has(png_format())
        && let Some(bytes) = bytes(&open)
    {
        return Ok(bytes);
    }
    // SAFETY: the clipboard is open in this thread; the bitmap is the clipboard's and is only read
    // while it is open.
    let bitmap = unsafe { GetClipboardData(u32::from(CF_BITMAP)) };
    if bitmap.is_null() {
        return Err(NoPicture::Unread);
    }
    let (width, height, rgba) = pixels(bitmap)?;
    drop(open);
    crate::renderer::shot_png(width, height, &rgba).map_err(|_| NoPicture::Unread)
}

/// The bytes of the format `PNG`, with the clipboard `open`; none where they do not come.
fn bytes(_open: &Open) -> Option<Vec<u8>> {
    // SAFETY: the clipboard is open in this thread, so the handle is good until it is closed; the
    // memory is read while it is locked, as long as the system says it is.
    unsafe {
        let memory = GetClipboardData(png_format());
        if memory.is_null() {
            return None;
        }
        let start = GlobalLock(memory).cast::<u8>().cast_const();
        if start.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(start, GlobalSize(memory)).to_vec();
        GlobalUnlock(memory);
        Some(bytes)
    }
}

/// The sides of a bitmap and its RGBA, the top row first, every pixel opaque: the fourth byte of a
/// bitmap means nothing for most programs. Its pixels are counted before a buffer is made.
fn pixels(bitmap: HBITMAP) -> Result<(u32, u32, Vec<u8>), NoPicture> {
    let mut about = BITMAP::default();
    let size = size_of::<BITMAP>() as i32;
    // SAFETY: `about` is a `BITMAP` of the size told and outlives the call; what is no bitmap is
    // answered with 0.
    let told = unsafe { GetObjectW(bitmap, size, (&raw mut about).cast::<c_void>()) };
    let (Ok(width), Ok(height)) = (u32::try_from(about.bmWidth), u32::try_from(about.bmHeight))
    else {
        return Err(NoPicture::Unread);
    };
    if told == 0 || width == 0 || height == 0 {
        return Err(NoPicture::Unread);
    }
    let count = (width as usize).saturating_mul(height as usize);
    if count > limits::PIXELS {
        return Err(NoPicture::Pixels);
    }
    let mut rgba = vec![0_u8; 4 * count];
    let mut wanted = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: about.bmWidth,
            // Below zero: the top row first.
            biHeight: -about.bmHeight,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..BITMAPINFOHEADER::default()
        },
        bmiColors: [RGBQUAD::default()],
    };
    // SAFETY: the screen's device context is given back below in this thread; the header asks for
    // exactly the rows `rgba` has room for: `height` of `width` pixels of four bytes.
    let rows = unsafe {
        let dc = GetDC(null_mut());
        if dc.is_null() {
            return Err(NoPicture::Unread);
        }
        let rows = GetDIBits(
            dc,
            bitmap,
            0,
            height,
            rgba.as_mut_ptr().cast::<c_void>(),
            &raw mut wanted,
            DIB_RGB_COLORS,
        );
        ReleaseDC(null_mut(), dc);
        rows
    };
    if u32::try_from(rows) != Ok(height) {
        return Err(NoPicture::Unread);
    }
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    Ok((width, height, rgba))
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};

    use super::pixels;

    /// A bitmap of the system's gives a PNG of the same pixels in the same places, opaque though its
    /// fourth byte is 0.
    #[test]
    fn a_bitmap_becomes_a_png_of_its_pixels() {
        let colors: [[u8; 3]; 6] = [
            [255, 0, 0],
            [0, 255, 0],
            [0, 0, 255],
            [255, 255, 0],
            [10, 20, 30],
            [200, 100, 50],
        ];
        // The system's order: blue, green, red and a byte that means nothing.
        let given: Vec<u8> = (colors.iter())
            .flat_map(|[r, g, b]| [*b, *g, *r, 0])
            .collect();
        // SAFETY: three pixels by two of 32 bits are the 24 bytes of `given`, which the call copies.
        let bitmap = unsafe { CreateBitmap(3, 2, 1, 32, given.as_ptr().cast()) };
        let read = pixels(bitmap);
        // SAFETY: the bitmap was made above and is not used after.
        unsafe { DeleteObject(bitmap) };
        let (width, height, rgba) = read.expect("the pixels");
        let png = crate::renderer::shot_png(width, height, &rgba).expect("a PNG");
        let mut reader =
            (png::Decoder::new(std::io::Cursor::new(png)).read_info()).expect("a header");
        let mut made = vec![0; reader.output_buffer_size().expect("a size")];
        let frame = reader.next_frame(&mut made).expect("its pixels");
        assert_eq!((frame.width, frame.height), (3, 2));
        let wanted: Vec<u8> = (colors.iter())
            .flat_map(|[r, g, b]| [*r, *g, *b, 255])
            .collect();
        assert_eq!(made, wanted);
    }
}
