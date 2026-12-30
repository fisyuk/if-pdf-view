//! The pointer where no event tells it: in a window as files are dropped on it, for
//! `WindowEvent::DroppedFile` has no place, and over which window of the program a dragged tab is let
//! go outside its own.
#![cfg_attr(any(target_os = "macos", target_os = "windows"), allow(unsafe_code))]

use masonry::kurbo::Point;
use masonry_winit::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use masonry_winit::winit::window::Window;

/// Where the pointer is now in the inside of `window`, logical, from its left top corner. None where
/// the system does not tell, as on Wayland, whose drops tell it themselves.
#[cfg(target_os = "macos")]
pub(crate) fn within(window: &Window) -> Option<Point> {
    let RawWindowHandle::AppKit(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    // SAFETY: winit's view of a live window, asked on this, the main thread.
    let view = unsafe { handle.ns_view.cast::<objc2_app_kit::NSView>().as_ref() };
    // "The current location of the pointer regardless of the current event being handled or of any
    // events pending", in the window's own space
    // (<https://developer.apple.com/documentation/appkit/nswindow/mouselocationoutsideofeventstream>).
    // SAFETY: as above.
    let at = unsafe { view.window()?.mouseLocationOutsideOfEventStream() };
    // winit's view counts from its top.
    let at = view.convertPoint_fromView(at, None);
    Some(Point::new(at.x, at.y))
}

#[cfg(target_os = "windows")]
pub(crate) fn within(window: &Window) -> Option<Point> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    let mut at = POINT { x: 0, y: 0 };
    // SAFETY: a point of this call's own, and a live window of this program.
    let told = unsafe {
        GetCursorPos(&raw mut at) != 0 && ScreenToClient(handle.hwnd.get() as _, &raw mut at) != 0
    };
    let scale = window.scale_factor();
    told.then(|| Point::new(f64::from(at.x) / scale, f64::from(at.y) / scale))
}

#[cfg(target_os = "linux")]
pub(crate) fn within(window: &Window) -> Option<Point> {
    use x11rb::protocol::xproto::ConnectionExt as _;
    let id = match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).ok()?,
        RawWindowHandle::Xcb(handle) => handle.window.get(),
        _ => return None,
    };
    let (connection, _) = x11rb::connect(None).ok()?;
    let told = connection.query_pointer(id).ok()?.reply().ok()?;
    let scale = window.scale_factor();
    let at = Point::new(f64::from(told.win_x), f64::from(told.win_y));
    told.same_screen
        .then(|| Point::new(at.x / scale, at.y / scale))
}

/// The number the system knows `window` by, as [`under`] tells it.
#[cfg(target_os = "macos")]
pub(crate) fn number(window: &Window) -> Option<isize> {
    // SAFETY: a live window of this program on the main thread.
    super::over::Own::of(window).map(|own| unsafe { own.0.windowNumber() })
}

#[cfg(target_os = "windows")]
pub(crate) fn number(window: &Window) -> Option<isize> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}

/// The number of the window under the pointer, of any program; `own` is one of this. Under X11 and
/// Wayland none ever: the first has no one question for it, the second tells no program.
#[cfg(target_os = "macos")]
pub(crate) fn under(own: &Window) -> Option<isize> {
    let own = super::over::Own::of(own)?.0;
    let main = objc2_foundation::MainThreadMarker::new()?;
    // SAFETY: a live window of this program on the main thread, and a question to the system: "the
    // number of the frontmost window that would be hit by a mouseDown at the screen location"
    // (NSWindow.h).
    Some(unsafe {
        let at = own.convertPointToScreen(own.mouseLocationOutsideOfEventStream());
        objc2_app_kit::NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(at, 0, main)
    })
}

#[cfg(target_os = "windows")]
pub(crate) fn under(_: &Window) -> Option<isize> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GA_ROOT, GetAncestor, GetCursorPos, WindowFromPoint,
    };
    let mut at = POINT { x: 0, y: 0 };
    // SAFETY: a point of this call's own; a window that is gone meanwhile has no root.
    unsafe {
        (GetCursorPos(&raw mut at) != 0).then(|| GetAncestor(WindowFromPoint(at), GA_ROOT) as isize)
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn number(_: &Window) -> Option<isize> {
    None
}

#[cfg(target_os = "linux")]
pub(crate) fn under(_: &Window) -> Option<isize> {
    None
}
