//! The processor's pixels into a window by the system's own call: `GetDC`,
//! `SetDIBitsToDevice`, `ReleaseDC`. No graphics adapter takes part, so a machine without a card
//! copies the picture once instead of running the toolkit's write and copy on the processor. It
//! works only on a window no swap chain has presented to
//! (<https://learn.microsoft.com/en-us/windows/win32/api/dxgi/ne-dxgi-dxgi_swap_effect>).

use std::io::Error;

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Dwm::DwmFlush;
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetClipBox, GetDC, HDC, NULLREGION,
    RGBQUAD, ReleaseDC, SetDIBitsToDevice,
};

/// What became of a picture given to a window.
#[derive(Debug)]
pub(crate) enum Shown {
    Drawn,
    /// The window has no visible area now: hidden, or perhaps behind a locked screen. No fault.
    NoArea,
    /// The picture is not in the window: the system's call that refused, or what else is
    /// missing, and the error.
    Failed(&'static str, Error),
}

/// Puts a picture into the window's client area, its upper left corner in the area's. `pixels`
/// are the rasterizer's RGBA, `width` × `height` with no padding; the call exchanges their red
/// and blue.
pub(crate) fn show(hwnd: HWND, pixels: &mut [u8], width: u32, height: u32) -> Shown {
    if pixels.len() != 4 * width as usize * height as usize {
        let error = Error::other("the picture's length is not its sides'");
        return Shown::Failed("picture", error);
    }
    // SAFETY: `hwnd` is a window of this thread or none at all, which the call answers with null.
    #[allow(unsafe_code)]
    let dc = unsafe { GetDC(hwnd) };
    if dc.is_null() {
        return Shown::Failed("GetDC", Error::last_os_error());
    }
    let mut clip = RECT::default();
    // SAFETY: `dc` is the window's, held until `ReleaseDC` below; `clip` outlives the call.
    #[allow(unsafe_code)]
    let region = unsafe { GetClipBox(dc, &raw mut clip) };
    let shown = if region == NULLREGION {
        Shown::NoArea
    } else if put(dc, pixels, width, height) {
        Shown::Drawn
    } else {
        Shown::Failed("SetDIBitsToDevice", Error::last_os_error())
    };
    // SAFETY: `dc` came from `GetDC` of the same window in this thread and is not used after.
    #[allow(unsafe_code)]
    unsafe {
        ReleaseDC(hwnd, dc);
    }
    shown
}

/// Copies the rasterizer's RGBA rows into `dc`, the top row first; their red and blue are
/// exchanged in place, the order a 32-bit picture has in the system
/// (<https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-bitmapinfoheader>). The
/// fourth byte stays 255: 0 there would let what is behind the window show through where the
/// compositor honors alpha. Whether the system took any row.
fn put(dc: HDC, pixels: &mut [u8], width: u32, height: u32) -> bool {
    let (Ok(columns), Ok(rows)) = (i32::try_from(width), i32::try_from(height)) else {
        return false;
    };
    if pixels.len() != 4 * width as usize * height as usize {
        return false;
    }
    exchange(pixels);
    let picture = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: columns,
            biHeight: -rows,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..BITMAPINFOHEADER::default()
        },
        bmiColors: [RGBQUAD::default()],
    };
    // SAFETY: `dc` is a device context its caller holds; the header describes exactly `pixels`,
    // whose length was checked against the sides; both outlive the call, which only reads them.
    #[allow(unsafe_code)]
    let taken = unsafe {
        SetDIBitsToDevice(
            dc,
            0,
            0,
            width,
            height,
            0,
            0,
            0,
            height,
            pixels.as_ptr().cast(),
            &raw const picture,
            DIB_RGB_COLORS,
        )
    };
    taken != 0
}

/// Red and blue exchanged in every pixel.
pub(crate) fn exchange(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
}

/// Waits until the compositor has taken what was drawn, about one refresh of the screen: what
/// paces an animation in a window without a swap chain.
pub(crate) fn wait_for_compositor() {
    // SAFETY: the call takes nothing and only blocks this thread.
    #[allow(unsafe_code)]
    let waited = unsafe { DwmFlush() };
    if waited < 0 {
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use windows_sys::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GDI_REGION_TYPE,
        GdiFlush, HBITMAP, HGDIOBJ, SRCCOPY, SelectObject,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WS_POPUP, WS_VISIBLE,
    };

    use super::*;

    /// A device context in memory over a picture whose bytes can be read: BGRA, the top row
    /// first.
    pub(crate) struct Memory {
        dc: HDC,
        bitmap: HBITMAP,
        before: HGDIOBJ,
        bits: *const u8,
        length: usize,
    }

    impl Memory {
        #[allow(unsafe_code)]
        pub(crate) fn new(width: u32, height: u32) -> Memory {
            let picture = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width as i32,
                    biHeight: -(height as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..BITMAPINFOHEADER::default()
                },
                bmiColors: [RGBQUAD::default()],
            };
            let mut bits = std::ptr::null_mut();
            // SAFETY: the header describes a 32-bit picture with no file behind it; `bits` gets
            // its memory, which lives until `DeleteObject` in `drop`; a context of null asks for
            // one like the screen's.
            let (dc, bitmap, before) = unsafe {
                let dc = CreateCompatibleDC(std::ptr::null_mut());
                let bitmap = CreateDIBSection(
                    dc,
                    &raw const picture,
                    DIB_RGB_COLORS,
                    &raw mut bits,
                    std::ptr::null_mut(),
                    0,
                );
                assert!(!dc.is_null() && !bitmap.is_null() && !bits.is_null());
                (dc, bitmap, SelectObject(dc, bitmap))
            };
            Memory {
                dc,
                bitmap,
                before,
                bits: bits.cast(),
                length: 4 * width as usize * height as usize,
            }
        }

        /// As [`show`] puts a picture into a window.
        pub(crate) fn put(&self, pixels: &mut [u8], width: u32, height: u32) -> bool {
            put(self.dc, pixels, width, height)
        }

        /// The picture's bytes, once the system has drawn all it was asked for.
        #[allow(unsafe_code)]
        pub(crate) fn bytes(&self) -> Vec<u8> {
            // SAFETY: the picture's memory holds `length` bytes and lives as long as `self`;
            // after `GdiFlush` nothing writes to it.
            unsafe {
                GdiFlush();
                std::slice::from_raw_parts(self.bits, self.length).to_vec()
            }
        }
    }

    impl Drop for Memory {
        #[allow(unsafe_code)]
        fn drop(&mut self) {
            // SAFETY: both were made in `new` and are not used after; the picture is taken out
            // of the context before it is deleted.
            unsafe {
                SelectObject(self.dc, self.before);
                DeleteObject(self.bitmap);
                DeleteDC(self.dc);
            }
        }
    }

    /// A window of a system class with no frame, for the timing.
    pub(crate) struct Bare {
        pub(crate) hwnd: HWND,
    }

    impl Bare {
        #[allow(unsafe_code)]
        pub(crate) fn new(width: u32, height: u32, visible: bool) -> Bare {
            let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
            let style = if visible {
                WS_POPUP | WS_VISIBLE
            } else {
                WS_POPUP
            };
            // SAFETY: the class is the system's own, its name ends in a zero; every other
            // pointer may be null by the call's documentation.
            let hwnd = unsafe {
                CreateWindowExW(
                    0,
                    class.as_ptr(),
                    std::ptr::null(),
                    style,
                    0,
                    0,
                    width as i32,
                    height as i32,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                )
            };
            assert!(!hwnd.is_null(), "{}", Error::last_os_error());
            Bare { hwnd }
        }

        /// What the two calls of [`show`] say of the window: its clip box and whether a row was
        /// taken, the second asked whatever the first says.
        #[allow(unsafe_code)]
        pub(crate) fn answers(
            &self,
            pixels: &mut [u8],
            width: u32,
            height: u32,
        ) -> (GDI_REGION_TYPE, bool) {
            let mut clip = RECT::default();
            // SAFETY: the window is this one's; its context is released before the end.
            unsafe {
                let dc = GetDC(self.hwnd);
                assert!(!dc.is_null());
                let region = GetClipBox(dc, &raw mut clip);
                let taken = put(dc, pixels, width, height);
                ReleaseDC(self.hwnd, dc);
                (region, taken)
            }
        }

        /// What the window holds, BGRA rows from the top; `None` where the session gives
        /// nothing back.
        #[allow(unsafe_code)]
        pub(crate) fn read(&self, width: u32, height: u32) -> Option<Vec<u8>> {
            let memory = Memory::new(width, height);
            // SAFETY: both contexts live through the copy, the window's is released after it.
            let copied = unsafe {
                let dc = GetDC(self.hwnd);
                assert!(!dc.is_null());
                let (columns, rows) = (width as i32, height as i32);
                let copied = BitBlt(memory.dc, 0, 0, columns, rows, dc, 0, 0, SRCCOPY);
                ReleaseDC(self.hwnd, dc);
                copied
            };
            (copied != 0).then(|| memory.bytes())
        }
    }

    impl Drop for Bare {
        #[allow(unsafe_code)]
        fn drop(&mut self) {
            // SAFETY: the window was made in `new` by this thread and is not used after.
            unsafe {
                DestroyWindow(self.hwnd);
            }
        }
    }

    /// the rasterizer's colors come out in their places: the red where
    /// red was, the top row on top.
    #[test]
    fn the_pixels_keep_their_colors_and_places() {
        let (width, height) = (3, 2);
        // Six colors, none of which stays itself with red and blue exchanged.
        let colors: [[u8; 4]; 6] = [
            [255, 0, 0, 255],
            [10, 200, 30, 255],
            [0, 0, 255, 255],
            [255, 128, 0, 255],
            [1, 2, 3, 255],
            [90, 60, 240, 255],
        ];
        let memory = Memory::new(width, height);
        let mut pixels = colors.concat();
        assert!(memory.put(&mut pixels, width, height));
        let shown: Vec<[u8; 3]> = (memory.bytes().as_chunks::<4>().0.iter())
            .map(|[blue, green, red, _]| [*red, *green, *blue])
            .collect();
        assert_eq!(
            shown,
            colors.map(|[red, green, blue, _]| [red, green, blue])
        );
    }
}
