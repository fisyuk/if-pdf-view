//! One window of the program kept above another, whatever is pressed in the one under it: the window
//! of a question about a file over its document window.
//! Where the system does not take it, the window stands as any other and the log says so.
#![allow(unsafe_code)]

#[cfg(target_os = "linux")]
use std::ffi::c_void;
#[cfg(target_os = "linux")]
use std::ptr::NonNull;

use masonry_winit::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use masonry_winit::winit::window::Window;

/// `attributes` of a window that `below` owns: "An owned window is always above its owner in the
/// z-order"
/// (<https://learn.microsoft.com/en-us/windows/win32/winmsg/window-features#owned-windows>).
#[cfg(target_os = "windows")]
pub(crate) fn owned(
    attributes: masonry_winit::winit::window::WindowAttributes,
    below: &Window,
) -> masonry_winit::winit::window::WindowAttributes {
    use masonry_winit::winit::platform::windows::WindowAttributesExtWindows;
    match below.window_handle().map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => attributes.with_owner_window(handle.hwnd.get()),
        other => {
            tracing::info!(?other, "no owner for the window over another");
            attributes
        }
    }
}

/// A window of the program as its system knows it.
#[cfg(target_os = "macos")]
pub(crate) struct Own(pub(super) objc2::rc::Retained<objc2_app_kit::NSWindow>);

#[cfg(target_os = "macos")]
impl Own {
    pub(crate) fn of(window: &Window) -> Option<Own> {
        match window.window_handle().ok()?.as_raw() {
            // SAFETY: winit's view of a live window, asked on this, the main thread, for its window.
            RawWindowHandle::AppKit(handle) => {
                unsafe { handle.ns_view.cast::<objc2_app_kit::NSView>().as_ref() }
                    .window()
                    .map(Own)
            }
            _ => None,
        }
    }
}

/// Keeps `above` over `below`: the child window "is maintained in relative position"
/// (<https://developer.apple.com/documentation/appkit/nswindow/addchildwindow(_:ordered:)>). Of a
/// window that shows, for the call shows a hidden one.
#[cfg(target_os = "macos")]
pub(crate) fn stand(above: &Own, below: &Own) {
    // SAFETY: both are live windows of this program, `above` no window's child yet, on the main
    // thread; AppKit lets the child go as it closes.
    unsafe {
        (below.0)
            .addChildWindow_ordered(&above.0, objc2_app_kit::NSWindowOrderingMode::NSWindowAbove);
    }
}

/// A window of the program as its system knows it.
#[cfg(target_os = "linux")]
pub(crate) enum Own {
    X11(u32),
    /// The display and the `xdg_toplevel`, both winit's.
    Wayland(NonNull<c_void>, NonNull<c_void>),
}

#[cfg(target_os = "linux")]
impl Own {
    pub(crate) fn of(window: &Window) -> Option<Own> {
        use masonry_winit::winit::platform::wayland::WindowExtWayland;
        use masonry_winit::winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
        match window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).ok().map(Own::X11),
            RawWindowHandle::Xcb(handle) => Some(Own::X11(handle.window.get())),
            RawWindowHandle::Wayland(_) => match window.display_handle().ok()?.as_raw() {
                RawDisplayHandle::Wayland(display) => {
                    Some(Own::Wayland(display.display, window.xdg_toplevel()?))
                }
                _ => None,
            },
            _ => None,
        }
    }
}

/// Keeps `above` over `below`, before `above` shows: on Wayland by `xdg_toplevel.set_parent`, "should
/// be stacked above the parent surface" (<https://wayland.app/protocols/xdg-shell>); on X11 by
/// `WM_TRANSIENT_FOR`, "should be kept above this window"
/// (<https://specifications.freedesktop.org/wm/latest-single/>, 9.10).
#[cfg(target_os = "linux")]
pub(crate) fn stand(above: &Own, below: &Own) {
    let kept = match (above, below) {
        (Own::X11(above), Own::X11(below)) => transient(*above, *below),
        (Own::Wayland(display, above), Own::Wayland(_, below)) => {
            parented(*display, *above, *below)
        }
        _ => return,
    };
    if let Err(error) = kept {
        tracing::info!(%error, "the window is not kept over its document's");
    }
}

/// The property on the X window `above`, checked by a round trip: it is there as the window shows.
#[cfg(target_os = "linux")]
fn transient(above: u32, below: u32) -> Result<(), Box<dyn std::error::Error>> {
    use x11rb::protocol::xproto::{AtomEnum, PropMode};
    use x11rb::wrapper::ConnectionExt as _;
    let (connection, _) = x11rb::connect(None)?;
    let (name, kind) = (AtomEnum::WM_TRANSIENT_FOR, AtomEnum::WINDOW);
    connection
        .change_property32(PropMode::REPLACE, above, name, kind, &[below])?
        .check()?;
    Ok(())
}

/// The parent of a Wayland toplevel, asked for on winit's connection.
#[cfg(target_os = "linux")]
fn parented(
    display: NonNull<c_void>,
    above: NonNull<c_void>,
    below: NonNull<c_void>,
) -> Result<(), Box<dyn std::error::Error>> {
    use smithay_client_toolkit::reexports::protocols::xdg::shell::client::xdg_toplevel::XdgToplevel;
    use wayland_backend::client::{Backend, ObjectId};
    use wayland_client::{Connection, Proxy};
    // SAFETY: the display is winit's, alive while its event loop runs, on whose thread this is
    // called; the guest backend is dropped before this returns.
    let backend = unsafe { Backend::from_foreign_display(display.as_ptr().cast()) };
    let connection = Connection::from_backend(backend);
    let toplevel = |pointer: NonNull<c_void>| {
        // SAFETY: the pointer is the `xdg_toplevel` winit gave for a window alive during this call.
        let id = unsafe { ObjectId::from_ptr(XdgToplevel::interface(), pointer.as_ptr().cast()) }?;
        XdgToplevel::from_id(&connection, id)
    };
    toplevel(above)?.set_parent(Some(&toplevel(below)?));
    connection.flush()?;
    Ok(())
}
