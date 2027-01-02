//! The display a window is on, as the system describes it:
//! the display's own name, its logical size and the size in millimeters the system reports. macOS
//! gives the size by `CGDisplayScreenSize` and the name by `NSScreen`'s `localizedName`; Windows
//! the size by the raw pixels per inch of `GetDpiForMonitor` and the name by the display
//! configuration's target; Wayland both by the `wl_output` winit holds, read from the data of the
//! window's surface (`platform/wayland.rs`). X11 and the rest give none. Then what the system says of
//! a window among others, for Window › Arrange: the frame a person sees ([`visible`]), whether
//! it is on the desktop in front ([`here`]), and the place right under another one ([`under`]).

#![allow(unsafe_code)]

use ifpdf_view_commands::Display;
use masonry_winit::winit::monitor::MonitorHandle;
use masonry_winit::winit::window::Window;

/// Millimeters in an inch.
const INCH: f64 = 25.4;

/// The display `window` is on, the only way View asks for it; none where the window is on
/// none, as between two displays.
///
/// On Wayland winit's own `current_monitor` is the first output of the surface, and that may be an
/// output without data: a compositor may name one already released in `wl_surface.enter`, which
/// comes as a null object and stays in the surface's list, and every call on its handle panics, `==`
/// too. So the handle is taken from the window's list of displays: winit has only outputs with their
/// data there and takes a removed one out. Every `MonitorHandle` in View comes from here or from such
/// a list, so every call on it is safe, also after its display is gone.
pub(crate) fn current(window: &Window) -> Option<MonitorHandle> {
    #[cfg(target_os = "linux")]
    if let Some((display, surface)) = wayland_surface(window) {
        use masonry_winit::winit::platform::wayland::MonitorHandleExtWayland;
        let entered = crate::platform::wayland::entered(display, surface);
        return living(&entered, window.available_monitors(), |monitor| {
            monitor.native_id()
        });
    }
    window.current_monitor()
}

/// The `wl_display` and the `wl_surface` of `window`; none off Wayland.
#[cfg(target_os = "linux")]
fn wayland_surface(
    window: &Window,
) -> Option<(
    std::ptr::NonNull<std::ffi::c_void>,
    std::ptr::NonNull<std::ffi::c_void>,
)> {
    use masonry_winit::winit::raw_window_handle::{
        HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
    };
    match (
        window.display_handle().ok()?.as_raw(),
        window.window_handle().ok()?.as_raw(),
    ) {
        (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(surface)) => {
            Some((display.display, surface.surface))
        }
        _ => None,
    }
}

/// An output a Wayland surface is on, plain data for [`living`].
#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Entered {
    /// The number of its global; none for an output without data, a null object.
    pub(crate) id: Option<u32>,
    /// It is not released.
    pub(crate) alive: bool,
}

/// The one of `displays` that is the first output of `entered` with data and alive; none where
/// there is no such output or `displays` lacks it.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn living<M>(
    entered: &[Entered],
    displays: impl IntoIterator<Item = M>,
    id_of: impl Fn(&M) -> u32,
) -> Option<M> {
    let id = (entered.iter().filter(|output| output.alive)).find_map(|output| output.id)?;
    displays.into_iter().find(|display| id_of(display) == id)
}

/// The name by which the reader of the displays' colors tells `monitor`
/// (`platform::screen_color::ScreenColor::display`): the number of the display on macOS, `\\.\DISPLAYn` on
/// Windows, the connector on Wayland. Asked of a display a window is on now ([`current`]): winit
/// panics on Windows for one that is gone.
pub(crate) fn key(monitor: &MonitorHandle) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        use masonry_winit::winit::platform::macos::MonitorHandleExtMacOS;
        Some(monitor.native_id().to_string())
    }
    #[cfg(not(target_os = "macos"))]
    monitor.name()
}

/// `monitor` for a window at the display scale `scale`. On Wayland the name and the millimeters are
/// read through `window`, on that display now; without it there are winit's name and no millimeters.
pub(crate) fn describe(window: Option<&Window>, monitor: &MonitorHandle, scale: f64) -> Display {
    let pixels = monitor.size();
    let pixels = [pixels.width, pixels.height];
    let named = (monitor.name(), model(monitor));
    description(system(window, monitor, pixels), named, pixels, scale)
}

/// The maker's and the model's numbers of a display; none where the system knows them not
/// (<https://developer.apple.com/documentation/coregraphics/cgdisplayvendornumber(_:)>).
#[cfg(target_os = "macos")]
fn model(monitor: &MonitorHandle) -> Option<[u32; 2]> {
    use masonry_winit::winit::platform::macos::MonitorHandleExtMacOS;
    // The declarations of `CGDirectDisplay.h` in the macOS SDK; linked as in `system`.
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGDisplayVendorNumber(display: u32) -> u32;
        fn CGDisplayModelNumber(display: u32) -> u32;
    }
    let id = monitor.native_id();
    // SAFETY: any display number is taken; one that is no display gives all bits set.
    known(unsafe { [CGDisplayVendorNumber(id), CGDisplayModelNumber(id)] })
}

/// The numbers of a display where they name a model. A virtual display gives 0 and 0.
#[cfg(target_os = "macos")]
fn known([vendor, model]: [u32; 2]) -> Option<[u32; 2]> {
    // `kDisplayVendorIDUnknown` and `kDisplayProductIDGeneric` of IOKit's `IOGraphicsTypes.h`.
    const UNKNOWN: u32 = 0x756e_6b6e;
    const GENERIC: u32 = 0x717;
    let known = ![0, UNKNOWN, u32::MAX].contains(&vendor) && ![GENERIC, u32::MAX].contains(&model);
    known.then_some([vendor, model])
}

/// Elsewhere the name is the display's own.
#[cfg(not(target_os = "macos"))]
fn model(_: &MonitorHandle) -> Option<[u32; 2]> {
    None
}

/// The description of a display of `pixels` at the display scale `scale`. The name is the display's
/// `own`, else winit's `name`, empty where none; the logical size its pixel size over `scale`; the size
/// in millimeters the `reported` one, none where the system gives none or 0.
fn description(
    (own, reported): (Option<String>, Option<[f64; 2]>),
    (name, model): (Option<String>, Option<[u32; 2]>),
    pixels: [u32; 2],
    scale: f64,
) -> Display {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    Display {
        name: own
            .filter(|name| !name.trim().is_empty())
            .or(name)
            .unwrap_or_default(),
        logical: pixels.map(|side| f64::from(side) / scale),
        reported: reported.filter(|[width, height]| *width > 0.0 && *height > 0.0),
        model,
    }
}

/// How far the system's bars (the Dock and the menu bar, the taskbar) reach into `monitor` from its
/// left, top, right and bottom, now: what is left is the display's work area. In points on macOS, in
/// physical pixels on Windows, as the places of windows there. macOS gives the area by `NSScreen`'s
/// `visibleFrame`, which is not to be kept
/// (<https://developer.apple.com/documentation/appkit/nsscreen/visibleframe>); Windows by
/// `MONITORINFO`'s `rcWork`
/// (<https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-monitorinfo>).
#[cfg(target_os = "macos")]
pub(crate) fn bars(monitor: &MonitorHandle) -> [f64; 4] {
    use masonry_winit::winit::platform::macos::MonitorHandleExtMacOS;
    use objc2::rc::Retained;
    use objc2_app_kit::NSScreen;
    let screen = (monitor.ns_screen())
        // SAFETY: as in `system`.
        .and_then(|screen| unsafe { Retained::retain(screen.cast::<NSScreen>()) });
    let Some(screen) = screen else {
        return [0.0; 4];
    };
    // Inside one frame, so that no y is turned over: there y goes up, from the bottom.
    let (whole, work) = (screen.frame(), screen.visibleFrame());
    [
        work.origin.x - whole.origin.x,
        (whole.origin.y + whole.size.height) - (work.origin.y + work.size.height),
        (whole.origin.x + whole.size.width) - (work.origin.x + work.size.width),
        work.origin.y - whole.origin.y,
    ]
}

#[cfg(target_os = "windows")]
pub(crate) fn bars(monitor: &MonitorHandle) -> [f64; 4] {
    use masonry_winit::winit::platform::windows::MonitorHandleExtWindows;
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO};
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: winit's monitor handle, and a local of the type and the size it states.
    if unsafe { GetMonitorInfoW(monitor.hmonitor() as _, &mut info) } == 0 {
        return [0.0; 4];
    }
    let (whole, work) = (info.rcMonitor, info.rcWork);
    [
        work.left - whole.left,
        work.top - whole.top,
        whole.right - work.right,
        whole.bottom - work.bottom,
    ]
    .map(f64::from)
}

/// Linux tells none: the whole display.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(crate) fn bars(_: &MonitorHandle) -> [f64; 4] {
    [0.0; 4]
}

/// The left, top, right and bottom of the frame of `window` a person sees, in the units of the
/// system's space ([`bars`]). On Windows without the borders nobody sees, which a window has there
/// (`DWMWA_EXTENDED_FRAME_BOUNDS`,
/// <https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute>);
/// elsewhere the outer rectangle. None where the system tells no place.
#[cfg(target_os = "windows")]
pub(crate) fn visible(window: &Window) -> Option<[f64; 4]> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
    let mut seen = RECT::default();
    let size = size_of::<RECT>() as u32;
    // SAFETY: a window of this thread, and a local of the type and the size it states.
    let read = unsafe {
        DwmGetWindowAttribute(
            hwnd(window)?,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&raw mut seen).cast(),
            size,
        )
    };
    (read == 0).then(|| [seen.left, seen.top, seen.right, seen.bottom].map(f64::from))
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn visible(window: &Window) -> Option<[f64; 4]> {
    let by = if cfg!(target_os = "macos") {
        window.scale_factor()
    } else {
        1.0
    };
    let (at, size) = (window.outer_position().ok()?, window.outer_size());
    let [left, top] = [at.x, at.y].map(|v| f64::from(v) / by);
    let [width, height] = [size.width, size.height].map(|v| f64::from(v) / by);
    Some([left, top, left + width, top + height])
}

/// The system's handle of `window`.
#[cfg(target_os = "windows")]
fn hwnd(window: &Window) -> Option<windows_sys::Win32::Foundation::HWND> {
    use masonry_winit::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as _),
        _ => None,
    }
}

/// The system's own object of `window`.
#[cfg(target_os = "macos")]
fn ns_window(window: &Window) -> Option<objc2::rc::Retained<objc2_app_kit::NSWindow>> {
    use masonry_winit::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match window.window_handle().ok()?.as_raw() {
        // SAFETY: winit's view of a live window, asked on this, the main thread, for its window.
        RawWindowHandle::AppKit(handle) => {
            unsafe { handle.ns_view.cast::<objc2_app_kit::NSView>().as_ref() }.window()
        }
        _ => None,
    }
}

/// Whether `window`, one that is shown, is on the desktop in front: on macOS by `NSWindow`'s
/// `isOnActiveSpace` (AppKit's `NSWindow.h`); on Windows by `DWMWA_CLOAKED`, the page of
/// [`visible`]. Elsewhere, and where the system does not say, it is.
#[cfg(target_os = "macos")]
pub(crate) fn here(window: &Window) -> bool {
    // SAFETY: a live window, asked on this, the main thread.
    ns_window(window).is_none_or(|window| unsafe { window.isOnActiveSpace() })
}

#[cfg(target_os = "windows")]
pub(crate) fn here(window: &Window) -> bool {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    let Some(hwnd) = hwnd(window) else {
        return true;
    };
    let mut cloaked = 0_u32;
    let size = size_of::<u32>() as u32;
    // SAFETY: a window of this thread, and a local of the type and the size it states.
    let read = unsafe {
        DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as u32, (&raw mut cloaked).cast(), size)
    };
    read != 0 || cloaked == 0
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(crate) fn here(_: &Window) -> bool {
    true
}

/// What the system tells `window` by in the stacking order ([`under`]).
#[cfg(target_os = "macos")]
pub(crate) fn number(window: &Window) -> Option<isize> {
    // SAFETY: a live window, asked on this, the main thread.
    ns_window(window).map(|window| unsafe { window.windowNumber() })
}

#[cfg(target_os = "windows")]
pub(crate) fn number(window: &Window) -> Option<isize> {
    hwnd(window).map(|hwnd| hwnd as isize)
}

/// Linux has no Arrange: nothing to tell.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(crate) fn number(_: &Window) -> Option<isize> {
    None
}

/// Puts `window` right under the one of the number `top` ([`number`]) in the stacking order, above every
/// other program's window under that one, without the focus: `orderWindow:relativeTo:` on macOS, on
/// Windows `SetWindowPos`
/// (<https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowpos>).
#[cfg(target_os = "macos")]
pub(crate) fn under(window: &Window, top: isize) {
    use objc2_app_kit::NSWindowOrderingMode;
    if let Some(window) = ns_window(window) {
        // SAFETY: a live window, on this, the main thread; the system looks the number up.
        unsafe { window.orderWindow_relativeTo(NSWindowOrderingMode::NSWindowBelow, top) };
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn under(window: &Window, top: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
    };
    let Some(window) = hwnd(window) else {
        return;
    };
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
    // SAFETY: a window of this thread; a wrong handle of the other the call only refuses.
    if unsafe { SetWindowPos(window, top as _, 0, 0, 0, 0, flags) } == 0 {
        tracing::info!("the system did not put the window under the one in front");
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(crate) fn under(_: &Window, _: isize) {}

/// The display's own name and its size in millimeters, where the system gives them.
#[cfg(target_os = "macos")]
fn system(
    _: Option<&Window>,
    monitor: &MonitorHandle,
    _: [u32; 2],
) -> (Option<String>, Option<[f64; 2]>) {
    use masonry_winit::winit::platform::macos::MonitorHandleExtMacOS;
    use objc2::rc::Retained;
    use objc2_app_kit::NSScreen;

    #[repr(C)]
    struct CGSize {
        width: f64,
        height: f64,
    }
    // The declaration of `CGDirectDisplay.h` in the macOS SDK; CoreGraphics is linked by
    // winit already.
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGDisplayScreenSize(display: u32) -> CGSize;
    }
    let id = monitor.native_id();
    // SAFETY: any display number is taken; an unknown one gives 0 × 0 (Apple's page above).
    let size = unsafe { CGDisplayScreenSize(id) };
    // SAFETY: winit finds the screen in `NSScreen.screens` on this, the main thread, and
    // AppKit keeps it; it is retained at once and asked here alone.
    let name = monitor.ns_screen().and_then(|screen| {
        let screen = unsafe { Retained::retain(screen.cast::<NSScreen>()) }?;
        Some(unsafe { screen.localizedName() }.to_string())
    });
    (name, Some([size.width, size.height]))
}

#[cfg(target_os = "windows")]
fn system(
    _: Option<&Window>,
    monitor: &MonitorHandle,
    pixels: [u32; 2],
) -> (Option<String>, Option<[f64; 2]>) {
    use masonry_winit::winit::platform::windows::MonitorHandleExtWindows;
    use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_RAW_DPI};
    let (mut x, mut y) = (0u32, 0u32);
    // SAFETY: winit's monitor handle, and two locals of the type the call writes.
    let read = unsafe { GetDpiForMonitor(monitor.hmonitor() as _, MDT_RAW_DPI, &mut x, &mut y) };
    let reported = (read == 0 && x > 0 && y > 0).then(|| {
        [
            f64::from(pixels[0]) / f64::from(x) * INCH,
            f64::from(pixels[1]) / f64::from(y) * INCH,
        ]
    });
    (windows::friendly_name(&monitor.native_id()), reported)
}

#[cfg(target_os = "linux")]
fn system(
    window: Option<&Window>,
    monitor: &MonitorHandle,
    _: [u32; 2],
) -> (Option<String>, Option<[f64; 2]>) {
    use masonry_winit::winit::platform::wayland::MonitorHandleExtWayland;
    window
        .and_then(wayland_surface)
        .and_then(|(display, surface)| {
            crate::platform::wayland::output(display, surface, monitor.native_id())
        })
        .map_or((None, None), |output| told(&output))
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn system(
    _: Option<&Window>,
    _: &MonitorHandle,
    _: [u32; 2],
) -> (Option<String>, Option<[f64; 2]>) {
    (None, None)
}

/// What a `wl_output` says of itself, plain data for [`told`].
#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Output {
    /// Its name (`wl_output` version 4), the connector; empty where none.
    pub(crate) connector: String,
    pub(crate) make: String,
    pub(crate) model: String,
    /// Its physical width and height, 0 where there is none.
    pub(crate) millimeters: [i32; 2],
}

/// The display's own name and its size in millimeters: the name its make and model, the connector
/// where they are empty. GNOME's compositor says "unknown" for both of a virtual output:
/// no name.
#[cfg(any(target_os = "linux", test))]
fn told(output: &Output) -> (Option<String>, Option<[f64; 2]>) {
    let said = |text: &str| {
        let text = text.trim();
        if text.eq_ignore_ascii_case("unknown") {
            String::new()
        } else {
            text.to_string()
        }
    };
    let own = format!("{} {}", said(&output.make), said(&output.model));
    let own = own.trim();
    let name = if own.is_empty() {
        &output.connector
    } else {
        own
    };
    (
        Some(name.to_string()),
        Some(output.millimeters.map(f64::from)),
    )
}

#[cfg(target_os = "windows")]
pub(crate) mod windows {
    use windows_sys::Win32::Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
        DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
        DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME,
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS,
        QueryDisplayConfig,
    };

    /// The text of a wide string ending at its first 0.
    pub(crate) fn text(wide: &[u16]) -> String {
        let end = wide
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(wide.len());
        String::from_utf16_lossy(wide.get(..end).unwrap_or(wide))
    }

    /// The active paths of the display configuration, each with the GDI name of its source (winit's
    /// `\\.\DISPLAY<n>`): displays that show one picture have one source.
    pub(crate) fn paths() -> Vec<(String, DISPLAYCONFIG_PATH_INFO)> {
        let (mut paths, mut modes) = (0u32, 0u32);
        // SAFETY: two locals of the type the call writes.
        if unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) }
            != 0
        {
            return Vec::new();
        }
        let mut path = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
        let mut mode = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        // SAFETY: the arrays are as long as the counts given; the topology may be null with
        // `QDC_ONLY_ACTIVE_PATHS`.
        let queried = unsafe {
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut paths,
                path.as_mut_ptr(),
                &mut modes,
                mode.as_mut_ptr(),
                std::ptr::null_mut(),
            )
        };
        if queried != 0 {
            return Vec::new();
        }
        path.truncate(paths as usize);
        let named = path.into_iter().filter_map(|each| {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                    adapterId: each.sourceInfo.adapterId,
                    id: each.sourceInfo.id,
                },
                ..Default::default()
            };
            // SAFETY: the header heads a packet of the size it states.
            let read = unsafe { DisplayConfigGetDeviceInfo(&mut source.header) } == 0;
            read.then(|| (text(&source.viewGdiDeviceName), each))
        });
        named.collect()
    }

    /// The friendly name of the display whose source has the GDI name `gdi`.
    pub(super) fn friendly_name(gdi: &str) -> Option<String> {
        for (_, each) in paths().iter().filter(|(name, _)| name == gdi) {
            let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                    size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                    adapterId: each.targetInfo.adapterId,
                    id: each.targetInfo.id,
                },
                ..Default::default()
            };
            // SAFETY: as above.
            if unsafe { DisplayConfigGetDeviceInfo(&mut target.header) } == 0 {
                let name = text(&target.monitorFriendlyDeviceName);
                if !name.is_empty() {
                    return Some(name);
                }
            }
        }
        None
    }
}

/// What the example `displays` prints: for each display winit lists, the
/// description, winit's name, the pixel size, the scale, the logical size, the reported
/// millimeters, both axes' pixels per inch and the source `ppi` gives. It has no window, so on Wayland
/// the name is winit's and there are no millimeters.
pub(crate) fn report(event_loop: &masonry_winit::winit::event_loop::ActiveEventLoop) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for monitor in event_loop.available_monitors() {
        let scale = monitor.scale_factor();
        let display = describe(None, &monitor, scale);
        let pixels = monitor.size();
        let (ppi, measure) = ifpdf_view_commands::display::ppi(&display, &[]);
        let axes = display.reported.map(|[width, height]| {
            [
                display.logical[0] * INCH / width,
                display.logical[1] * INCH / height,
            ]
        });
        let _ = writeln!(
            out,
            "display {:?}: winit {:?}, pixels {} x {}, scale {scale}, logical {:?}, \
             reported mm {:?}, ppi by axis {axes:?}, ppi {ppi:.2} {measure:?}",
            display.name,
            monitor.name(),
            pixels.width,
            pixels.height,
            display.logical,
            display.reported,
        );
    }
    if out.is_empty() {
        out.push_str("winit lists no display\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Entered, Output, description, living, told};

    /// a display without a maker's number has no model, so its name tells it apart.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_display_without_a_maker_has_no_model() {
        assert_eq!(super::known([0, 0]), None);
        assert_eq!(super::known([1552, 41_039]), Some([1552, 41_039]));
    }

    /// the display of a window is its first output with data and alive, whatever stands
    /// before it; none where there is no such output, or where the list of displays lacks it.
    #[test]
    fn a_window_is_on_a_living_output() {
        let null = Entered {
            id: None,
            alive: false,
        };
        let odd = Entered {
            id: None,
            alive: true,
        };
        let on = |id| Entered {
            id: Some(id),
            alive: true,
        };
        let gone = Entered {
            id: Some(7),
            alive: false,
        };
        // The number of a display and its place in the list, so that the handle found is the list's.
        let listed = [(7, "first"), (9, "second")];
        let found = |entered: &[Entered]| living(entered, listed, |display| display.0);
        assert_eq!(found(&[on(9), on(7)]), Some(listed[1]));
        assert_eq!(found(&[null, on(9)]), Some(listed[1]));
        assert_eq!(found(&[odd, on(9)]), Some(listed[1]));
        assert_eq!(found(&[gone, on(9)]), Some(listed[1]));
        assert_eq!(found(&[null, odd, null]), None);
        assert_eq!(found(&[gone]), None);
        assert_eq!(found(&[]), None);
        assert_eq!(found(&[on(8)]), None);
    }

    /// the description of an output: the name its make and model, the connector where they are
    /// empty or GNOME's "unknown", winit's where there is none either; no size where it says 0.
    #[test]
    fn an_output_is_described() {
        let at = |connector: &str, make: &str, model: &str, millimeters: [i32; 2]| {
            let output = Output {
                connector: connector.to_string(),
                make: make.to_string(),
                model: model.to_string(),
                millimeters,
            };
            description(
                told(&output),
                (Some("winit's".to_string()), None),
                [1920, 1080],
                1.5,
            )
        };
        let panel = at("eDP-1", "Maker", "Panel", [300, 200]);
        assert_eq!(panel.name, "Maker Panel");
        assert_eq!(panel.logical, [1280.0, 720.0]);
        assert_eq!(panel.reported, Some([300.0, 200.0]));
        assert_eq!(at("eDP-1", " ", "Panel", [300, 200]).name, "Panel");
        assert_eq!(at("Virtual-1", " ", "", [300, 200]).name, "Virtual-1");
        let virtual_one = at("Virtual-1", "unknown", "unknown", [0, 0]);
        assert_eq!(virtual_one.name, "Virtual-1");
        assert_eq!(virtual_one.reported, None);
        assert_eq!(at("", "unknown", "", [300, 0]).name, "winit's");
        assert_eq!(at("", "unknown", "", [300, 0]).reported, None);
    }
}
