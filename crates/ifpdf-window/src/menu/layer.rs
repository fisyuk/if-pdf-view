//! The menu library's layer: muda draws the native core's
//! tree on macOS and Windows. Every muda type stays here; `app.rs` sees `NativeMenus` and
//! `install_events` only.
//!
//! macOS: one menu for the application, installed by `init_for_nsapp`, the new Window submenu
//! then made the system's windows menu, the old menu dropped last, so the list of open windows
//! survives a rebuild; the Edit menu's items are lit and dimmed by the system, which asks
//! whatever has the keys (`platform::macos`). Windows: one bar per window, set with the dark theme; a rebuild replaces
//! the changed top-level menus in place; the bar is removed only when its window closes; its
//! pixels are kept opaque (`opaque`). No accelerator on Windows (the item shows its chord after a tab) and no key equivalent without
//! Primary on macOS: the registry takes those keys, once.

use std::collections::HashMap;
use std::sync::Arc;

use ifpdf_view_commands::{Chord, Invocation, Key, Shortcuts, WindowId};
use muda::accelerator::Key::Character;
use muda::accelerator::{Accelerator, Code, KeyAccelerator, Modifiers};
use muda::{CheckMenuItem, Menu as Bar, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};

use super::native::{Backend, Native, NativeMenu, Node, Shortcut};
use super::{Menu, Platform, System, SystemItem};

/// The native menus of the application: the core's trees and the menus muda made from them.
pub(crate) struct NativeMenus {
    core: Native,
    layer: Layer,
}

impl NativeMenus {
    pub(crate) fn new() -> NativeMenus {
        NativeMenus {
            core: Native::new(Platform::current()),
            layer: Layer::default(),
        }
    }

    /// Whether the window's menus are installed (macOS: any window's).
    pub(crate) fn is_installed(&self, window: WindowId) -> bool {
        self.core.is_installed(window)
    }

    /// The window's handle, before its first install (Windows).
    #[cfg(target_os = "windows")]
    pub(crate) fn bind(&mut self, window: WindowId, hwnd: isize) {
        self.layer.handles.insert(window, hwnd);
    }

    /// Brings the window's menus to its model (macOS: the focused window's, and the key that the
    /// windows keep from the menu to the map in effect).
    pub(crate) fn update(&mut self, window: WindowId, model: &[Menu], keys: &Shortcuts) {
        #[cfg(target_os = "macos")]
        crate::platform::macos::set_keys(keys);
        self.core.update(window, model, keys, &mut self.layer);
    }

    /// The window and invocation of a menu event's item.
    pub(crate) fn resolve(&mut self, id: &str) -> Option<(WindowId, Invocation)> {
        self.core.resolve(id)
    }

    /// The windows show other documents each: [`Native::turned`].
    pub(crate) fn turned(&mut self, turned: &[(WindowId, WindowId)]) {
        self.core.turned(turned);
        let now = |of: WindowId| crate::windows::now_of(turned, of);
        let bars = std::mem::take(&mut self.layer.bars);
        self.layer.bars = (bars.into_iter())
            .map(|(of, made)| (now(of), made))
            .collect();
        #[cfg(target_os = "windows")]
        {
            let handles = std::mem::take(&mut self.layer.handles);
            let handles = handles.into_iter().map(|(of, handle)| (now(of), handle));
            self.layer.handles = handles.collect();
        }
    }

    /// Before the window closes: its bar removed (Windows).
    pub(crate) fn close(&mut self, window: WindowId) {
        self.core.close(window, &mut self.layer);
        #[cfg(target_os = "windows")]
        self.layer.handles.remove(&window);
    }
}

/// What called a native item: on Windows always a choice, its items have no key equivalents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) enum Called {
    /// A row of the menu, by the pointer or by Enter.
    Choice,
    /// The item's key equivalent.
    Chord,
    /// The key equivalent held down, called again.
    Held,
}

/// Sets muda's handler of menu events: `send` gets the item's id and what called it. muda calls it on
/// the main thread, inside the system's menu handling, where alone the system's event says what it
/// was; `send` only posts it to the event loop.
pub(crate) fn install_events(send: impl Fn(String, Called) + Send + Sync + 'static) {
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        #[cfg(target_os = "macos")]
        let called = crate::platform::macos::called();
        #[cfg(not(target_os = "macos"))]
        let called = Called::Choice;
        let item = super::native::printed_id(&event.id.0);
        tracing::info!(item, ?called, "menu event");
        send(event.id.0, called);
    })));
}

/// A muda item whose check or text the core sets.
enum Settable {
    Plain(MenuItem),
    Check(CheckMenuItem),
}

/// A bar muda made: the menu, its top-level submenus by index, its items by id.
struct Made {
    bar: Bar,
    menus: Vec<Submenu>,
    items: HashMap<String, Settable>,
}

#[derive(Default)]
struct Layer {
    /// macOS: the one bar, under the window whose model it shows; Windows: each window's.
    bars: HashMap<WindowId, Made>,
    /// Windows: each window's HWND, from its winit window.
    #[cfg(target_os = "windows")]
    handles: HashMap<WindowId, isize>,
}

impl Layer {
    /// The bar the core means: on macOS the only one, whatever window it names.
    fn made(&mut self, window: WindowId) -> Option<&mut Made> {
        if cfg!(target_os = "macos") {
            self.bars.values_mut().next()
        } else {
            self.bars.get_mut(&window)
        }
    }
}

impl Backend for Layer {
    fn install(&mut self, window: WindowId, menus: &[NativeMenu]) {
        let bar = Bar::new();
        let mut made = Made {
            bar,
            menus: Vec::new(),
            items: HashMap::new(),
        };
        for menu in menus {
            let submenu = submenu(menu, &mut made.items);
            if let Err(error) = made.bar.append(&submenu) {
                tracing::warn!(%error, menu = %menu.id, "a menu is not added");
            }
            made.menus.push(submenu);
        }
        #[cfg(target_os = "macos")]
        {
            made.bar.init_for_nsapp();
            let windows = menus.iter().position(|menu| menu.windows);
            if let Some(submenu) = windows.and_then(|index| made.menus.get(index)) {
                submenu.set_as_windows_menu_for_nsapp();
            }
            let help = menus.iter().position(|menu| menu.help);
            if let Some(submenu) = help.and_then(|index| made.menus.get(index)) {
                submenu.set_as_help_menu_for_nsapp();
            }
            if let Some(index) = menus.iter().position(|menu| menu.edit) {
                crate::platform::macos::ask_items(index);
            }
            crate::platform::macos::keep_equivalents();
            // The old menu dropped after the new one owns the windows menu.
            let old = std::mem::take(&mut self.bars);
            self.bars.insert(window, made);
            drop(old);
        }
        #[cfg(target_os = "windows")]
        {
            // A bar again for the same window: the old one dropped first, since its drop takes
            // the window's menu away.
            drop(self.bars.remove(&window));
            let Some(&hwnd) = self.handles.get(&window) else {
                tracing::warn!(?window, "no handle for the window's menus");
                return;
            };
            #[allow(unsafe_code)]
            // SAFETY: `hwnd` is the live window's, taken from its winit window at `Signal::Bind`;
            // `NativeMenus::close` removes the bar before the window closes; on quit `Driver`
            // drops before Masonry's windows (`Application`'s field order), and muda's drop
            // takes the bar off.
            let result = unsafe {
                made.bar
                    .init_for_hwnd_with_theme(hwnd, muda::MenuTheme::Dark)
            };
            if let Err(error) = result {
                tracing::warn!(%error, "the window's menus are not set");
                return;
            }
            if !opaque::keep(hwnd) {
                tracing::warn!(?window, "the menu bar's pixels are not kept opaque");
            }
            self.bars.insert(window, made);
        }
        tracing::info!(
            platform = ?Platform::current(),
            menus = menus.len(),
            ?window,
            "native menus installed"
        );
    }

    fn replace(&mut self, window: WindowId, index: usize, menu: &NativeMenu) {
        let Some(made) = self.made(window) else {
            return;
        };
        if let Some(old) = made.menus.get(index) {
            if let Err(error) = made.bar.remove(old) {
                tracing::warn!(%error, menu = %menu.id, "a menu is not removed");
            }
            forget(old, &mut made.items);
        }
        let submenu = submenu(menu, &mut made.items);
        if let Err(error) = made.bar.insert(&submenu, index) {
            tracing::warn!(%error, menu = %menu.id, "a menu is not inserted");
        }
        match made.menus.get_mut(index) {
            Some(slot) => *slot = submenu,
            None => made.menus.push(submenu),
        }
        tracing::debug!(menu = %menu.id, "a menu made again");
    }

    fn set_checked(&mut self, window: WindowId, id: &str, checked: bool) {
        if let Some(Settable::Check(item)) = self.made(window).and_then(|made| made.items.get(id)) {
            item.set_checked(checked);
        }
    }

    fn set_text(&mut self, window: WindowId, id: &str, text: &str) {
        match self.made(window).and_then(|made| made.items.get(id)) {
            Some(Settable::Check(item)) => item.set_text(text),
            Some(Settable::Plain(item)) => item.set_text(text),
            None => {}
        }
    }

    /// By the item's place: the library's own dims with `MF_DISABLED`, which is not drawn gray.
    fn set_enabled(&mut self, window: WindowId, place: &[usize], enabled: bool) {
        #[cfg(target_os = "windows")]
        if let Some(&hwnd) = self.handles.get(&window)
            && !lit::set(hwnd, place, enabled)
        {
            tracing::warn!(?place, "a menu item is not lit or dimmed");
        }
        #[cfg(not(target_os = "windows"))]
        let _ = (window, place, enabled);
    }

    fn remove(&mut self, window: WindowId) {
        let Some(made) = self.bars.remove(&window) else {
            return;
        };
        #[cfg(target_os = "windows")]
        if let Some(&hwnd) = self.handles.get(&window) {
            #[allow(unsafe_code)]
            // SAFETY: `hwnd` is the live window's: `Driver::close` calls this before it closes
            // the window.
            let result = unsafe { made.bar.remove_for_hwnd(hwnd) };
            if let Err(error) = result {
                tracing::warn!(%error, "the window's menus are not removed");
            }
        }
        drop(made);
    }
}

/// The items of a menu that leaves the bar, forgotten.
fn forget(menu: &Submenu, items: &mut HashMap<String, Settable>) {
    let prefix = format!("{}/", menu.id().0);
    items.retain(|id, _| !id.starts_with(&prefix));
}

fn submenu(menu: &NativeMenu, items: &mut HashMap<String, Settable>) -> Submenu {
    let submenu = Submenu::with_id(menu.id.as_str(), &menu.title, true);
    fill(&submenu, &menu.items, items);
    submenu
}

fn fill(parent: &Submenu, nodes: &[Node], items: &mut HashMap<String, Settable>) {
    for node in nodes {
        let result = match node {
            Node::Item {
                id,
                shortcut,
                checked,
                enabled,
                ..
            } => {
                let (chord, typed) = match shortcut {
                    Shortcut::Equivalent(chord, typed) => (Some(*chord), *typed),
                    Shortcut::None | Shortcut::Text(_) => (None, None),
                };
                // By the character the key types, or by its place where it types nothing.
                let sign = (chord.zip(typed)).map(|(chord, sign)| {
                    KeyAccelerator::new(modifiers(chord), Character(sign.to_string()))
                });
                let key = (chord.filter(|_| sign.is_none()))
                    .and_then(|chord| Some(Accelerator::new(modifiers(chord), code(chord.key)?)));
                let text = node.text();
                match checked {
                    Some(on) => {
                        let item = CheckMenuItem::with_id(id.as_str(), &text, *enabled, *on, key);
                        let set = sign.map_or(Ok(()), |sign| item.set_key_accelerator(Some(sign)));
                        let result = set.and_then(|()| parent.append(&item));
                        items.insert(id.clone(), Settable::Check(item));
                        result
                    }
                    None => {
                        let item = MenuItem::with_id(id.as_str(), &text, *enabled, key);
                        let set = sign.map_or(Ok(()), |sign| item.set_key_accelerator(Some(sign)));
                        let result = set.and_then(|()| parent.append(&item));
                        items.insert(id.clone(), Settable::Plain(item));
                        result
                    }
                }
            }
            Node::Submenu {
                id,
                title,
                items: inner,
            } => {
                let submenu = Submenu::with_id(id.as_str(), title, true);
                fill(&submenu, inner, items);
                parent.append(&submenu)
            }
            Node::Separator => parent.append(&PredefinedMenuItem::separator()),
            Node::System(System { item, title }) => parent.append(&predefined(*item, title)),
        };
        if let Err(error) = result {
            tracing::warn!(%error, "a menu item is not added");
        }
    }
}

fn predefined(item: SystemItem, title: &str) -> PredefinedMenuItem {
    let title = Some(title);
    match item {
        SystemItem::Services => PredefinedMenuItem::services(title),
        SystemItem::Hide => PredefinedMenuItem::hide(title),
        SystemItem::HideOthers => PredefinedMenuItem::hide_others(title),
        SystemItem::ShowAll => PredefinedMenuItem::show_all(title),
        SystemItem::Undo => PredefinedMenuItem::undo(title),
        SystemItem::Redo => PredefinedMenuItem::redo(title),
        SystemItem::Cut => PredefinedMenuItem::cut(title),
        SystemItem::Copy => PredefinedMenuItem::copy(title),
        SystemItem::Paste => PredefinedMenuItem::paste(title),
        SystemItem::SelectAll => PredefinedMenuItem::select_all(title),
        SystemItem::Minimize => PredefinedMenuItem::minimize(title),
        SystemItem::Zoom => PredefinedMenuItem::zoom(title),
        SystemItem::BringAllToFront => PredefinedMenuItem::bring_all_to_front(title),
    }
}

/// The modifiers of a key equivalent (macOS: Primary is Command).
fn modifiers(chord: Chord) -> Modifiers {
    let mut mods = Modifiers::empty();
    for (on, modifier) in [
        (chord.mods.primary, Modifiers::META),
        (chord.mods.shift, Modifiers::SHIFT),
        (chord.mods.alt, Modifiers::ALT),
        (chord.mods.control, Modifiers::CONTROL),
    ] {
        if on {
            mods |= modifier;
        }
    }
    mods
}

/// The place of a key that types nothing.
fn code(key: Key) -> Option<Code> {
    Some(match key {
        Key::F1 => Code::F1,
        Key::F2 => Code::F2,
        Key::F3 => Code::F3,
        Key::F4 => Code::F4,
        Key::F5 => Code::F5,
        Key::F6 => Code::F6,
        Key::F7 => Code::F7,
        Key::F8 => Code::F8,
        Key::F9 => Code::F9,
        Key::F10 => Code::F10,
        Key::F11 => Code::F11,
        Key::F12 => Code::F12,
        Key::Left => Code::ArrowLeft,
        Key::Right => Code::ArrowRight,
        Key::Up => Code::ArrowUp,
        Key::Down => Code::ArrowDown,
        Key::PageUp => Code::PageUp,
        Key::PageDown => Code::PageDown,
        Key::Home => Code::Home,
        Key::End => Code::End,
        Key::Space => Code::Space,
        Key::Enter => Code::Enter,
        Key::Escape => Code::Escape,
        Key::Tab => Code::Tab,
        Key::Backspace => Code::Backspace,
        Key::Delete => Code::Delete,
        _ => return None,
    })
}

/// An item of a window's own menu lit or dimmed in place.
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod lit {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnableMenuItem, GetMenu, GetSubMenu, HMENU, MF_BYPOSITION, MF_ENABLED, MF_GRAYED,
    };

    /// The menu that the item at `place` ([`super::Backend::set_enabled`]) stands in, and its place there.
    pub(super) fn found(hwnd: isize, place: &[usize]) -> Option<(HMENU, u32)> {
        let (last, path) = place.split_last()?;
        // SAFETY: reads of a live window's menu; a menu or a place that is not there answers with null.
        let menu = unsafe {
            path.iter().fold(GetMenu(hwnd as HWND), |menu, index| {
                GetSubMenu(menu, i32::try_from(*index).unwrap_or(-1))
            })
        };
        (!menu.is_null()).then_some((menu, u32::try_from(*last).ok()?))
    }

    /// `false`: there is no such item.
    pub(super) fn set(hwnd: isize, place: &[usize], on: bool) -> bool {
        let Some((menu, index)) = found(hwnd, place) else {
            return false;
        };
        let state = if on { MF_ENABLED } else { MF_GRAYED };
        // SAFETY: a menu of the live window, found above; -1 for an item that is not there.
        unsafe { EnableMenuItem(menu, index, MF_BYPOSITION | state) != -1 }
    }
}

/// The bar's pixels kept opaque. muda paints its dark bar with GDI, which leaves the
/// alpha of what it paints at 0. Where the desktop's compositor takes a window's alpha into
/// account ("the alpha values in the window are honored",
/// <https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/nf-dwmapi-dwmenableblurbehindwindow>),
/// what lies behind the window is added to the bar. So after each of muda's paints the bar's
/// pixels get alpha 255, whoever turned the blending on; a window that is not blended looks the
/// same either way.
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod opaque {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, ClientToScreen, DIB_RGB_COLORS, GetWindowDC, HDC,
        ReleaseDC, SRCPAINT, StretchDIBits,
    };
    use windows_sys::Win32::UI::Controls::DRAWITEMSTRUCT;
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DrawMenuBar, GetMenuBarInfo, GetWindowRect, HMENU, MENUBARINFO, OBJID_MENU, WM_NCACTIVATE,
        WM_NCDESTROY, WM_NCPAINT,
    };

    /// The bar's draw messages, which Microsoft does not document; names and layout as in muda
    /// (`dark_menu_bar.rs`).
    pub(super) const WM_UAHDRAWMENU: u32 = 0x0091;
    const WM_UAHDRAWMENUITEM: u32 = 0x0092;

    /// What `WM_UAHDRAWMENU` points at; `WM_UAHDRAWMENUITEM` begins with a `DRAWITEMSTRUCT`.
    #[repr(C)]
    pub(super) struct DrawMenu {
        pub(super) menu: HMENU,
        pub(super) dc: HDC,
        pub(super) flags: u32,
    }

    const SUBCLASS: usize = 0x5631_3336;

    /// Keeps the bar of the window opaque from now on, and paints it once more, since muda has
    /// painted it already. Called after muda's bar is set: the procedure set last is called
    /// first, so it sees muda's paint done. `false`: the system refused.
    pub(super) fn keep(hwnd: isize) -> bool {
        let hwnd = hwnd as HWND;
        // SAFETY: `hwnd` is the caller's live window, of this thread; the procedure is a
        // function of this program and removes itself when the window is destroyed. Removed
        // first, so that it comes before muda's again after a second bar of the same window.
        unsafe {
            RemoveWindowSubclass(hwnd, Some(after_paint), SUBCLASS);
            let set = SetWindowSubclass(hwnd, Some(after_paint), SUBCLASS, 0) != 0;
            DrawMenuBar(hwnd);
            set
        }
    }

    unsafe extern "system" fn after_paint(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        // SAFETY: the system calls this with its own window and message; the two draw messages
        // carry a pointer to their structure, valid during the call; the window's DC taken here
        // is given back here.
        unsafe {
            if message == WM_NCDESTROY {
                RemoveWindowSubclass(hwnd, Some(after_paint), SUBCLASS);
            }
            let result = DefSubclassProc(hwnd, message, wparam, lparam);
            match message {
                WM_UAHDRAWMENU => fill(hwnd, (*(lparam as *const DrawMenu)).dc),
                WM_UAHDRAWMENUITEM => fill(hwnd, (*(lparam as *const DRAWITEMSTRUCT)).hDC),
                // The line under the bar, which muda paints after these two.
                WM_NCPAINT | WM_NCACTIVATE => {
                    let dc = GetWindowDC(hwnd);
                    fill(hwnd, dc);
                    ReleaseDC(hwnd, dc);
                }
                _ => {}
            }
            result
        }
    }

    /// The bar and the line under it, from the window's corner; `None` without a bar.
    pub(super) fn row(hwnd: HWND) -> Option<RECT> {
        let mut bar = MENUBARINFO {
            cbSize: size_of::<MENUBARINFO>() as u32,
            ..Default::default()
        };
        let mut window = RECT::default();
        let mut client = POINT::default();
        // SAFETY: reads of a live window into places of this function.
        let read = unsafe {
            GetMenuBarInfo(hwnd, OBJID_MENU, 0, &mut bar) != 0
                && GetWindowRect(hwnd, &mut window) != 0
                && ClientToScreen(hwnd, &mut client) != 0
        };
        read.then(|| RECT {
            left: bar.rcBar.left - window.left,
            // muda's background begins one pixel above the bar.
            top: bar.rcBar.top - 1 - window.top,
            right: bar.rcBar.right - window.left,
            bottom: client.y - window.top,
        })
    }

    /// Alpha 255 for the row's pixels, their colors as they are: one black pixel of alpha 255,
    /// stretched over the row and joined to it by OR (`SRCPAINT`).
    fn fill(hwnd: HWND, dc: HDC) {
        let Some(row) = row(hwnd) else {
            return;
        };
        let pixel: u32 = 0xff00_0000;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: 1,
                biHeight: 1,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: `pixel` and `info` outlive the call and describe each other; a DC that is not
        // valid makes the call fail and draw nothing.
        unsafe {
            StretchDIBits(
                dc,
                row.left,
                row.top,
                row.right - row.left,
                row.bottom - row.top,
                0,
                0,
                1,
                1,
                (&raw const pixel).cast(),
                &info,
                DIB_RGB_COLORS,
                SRCPAINT,
            );
        }
    }
}

#[cfg(all(test, target_os = "windows"))]
#[allow(unsafe_code)]
mod tests {
    use std::ptr::{null, null_mut};

    use muda::{Menu as Bar, MenuTheme, Submenu};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
        DeleteDC, DeleteObject, GdiFlush, SelectObject,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetMenu, GetMenuState, MF_BYPOSITION, MF_GRAYED,
        SendMessageW, WS_OVERLAPPEDWINDOW,
    };
    use windows_sys::w;

    use ifpdf_view_commands::{Invocation, WindowId};

    use super::super::native::{Backend, NativeMenu, Node, Shortcut};
    use super::{Layer, lit, opaque};

    /// The row as the window's procedures paint it into a 32-bit picture in memory, by the
    /// message with which the system asks for the bar's background: its pixels as 0xAARRGGBB.
    fn painted(hwnd: HWND) -> Vec<u32> {
        let row = opaque::row(hwnd).expect("the window has a bar");
        let (width, height) = (row.right, row.bottom);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: the picture is made, painted, read within its size and freed here.
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let mut bits = null_mut();
            let picture = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            assert!(!picture.is_null(), "a picture of {width} x {height}");
            let old = SelectObject(dc, picture);
            let draw = opaque::DrawMenu {
                menu: GetMenu(hwnd),
                dc,
                flags: 0,
            };
            SendMessageW(hwnd, opaque::WM_UAHDRAWMENU, 0, (&raw const draw) as isize);
            GdiFlush();
            let pixels =
                std::slice::from_raw_parts(bits.cast::<u32>(), (width * height) as usize).to_vec();
            SelectObject(dc, old);
            DeleteObject(picture);
            DeleteDC(dc);
            let inside = |index: &usize| {
                let (x, y) = (*index as i32 % width, *index as i32 / width);
                x >= row.left && y >= row.top
            };
            (0..pixels.len())
                .filter(inside)
                .map(|index| pixels[index])
                .collect()
        }
    }

    /// A window of this thread, never shown; the test takes its bar off and destroys it.
    fn hidden_window() -> HWND {
        // SAFETY: a system class, no parent, no menu and no data.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                w!("STATIC"),
                null(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                600,
                300,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            )
        };
        assert!(!hwnd.is_null(), "a hidden window");
        hwnd
    }

    /// An item lit and dimmed by its place in the bar of a hidden window: that one alone, and gray.
    /// Defects: the separators not counted, the bar's own title dimmed, an item disabled and not gray.
    #[test]
    fn an_item_is_dimmed_by_its_place() {
        let hwnd = hidden_window();
        let item = |name: &str| Node::Item {
            id: name.to_string(),
            title: name.to_string(),
            shortcut: Shortcut::None,
            checked: None,
            enabled: true,
            run: Invocation::bare(name),
        };
        let menu = |name: &str| NativeMenu {
            id: name.to_string(),
            title: name.to_string(),
            items: vec![item("a"), Node::Separator, item("b"), item("c")],
            windows: false,
            help: false,
            edit: false,
        };
        let window = WindowId(1);
        let mut layer = Layer::default();
        layer.handles.insert(window, hwnd as isize);
        layer.install(window, &[menu("File"), menu("Edit")]);
        let gray = || {
            // The system has a separator gray at all times: line 1 is not asked.
            let places = (0..2).flat_map(|menu| [0, 2, 3].map(move |line| vec![menu, line]));
            let places = places.chain([vec![0], vec![1]]);
            let is_gray = |place: &Vec<usize>| {
                let (menu, line) = lit::found(hwnd as isize, place).expect("a menu");
                // SAFETY: the menu of the live window.
                unsafe { GetMenuState(menu, line, MF_BYPOSITION) & MF_GRAYED != 0 }
            };
            places.filter(is_gray).collect::<Vec<_>>()
        };
        let before = gray();
        layer.set_enabled(window, &[1, 2], false);
        let dimmed = gray();
        layer.set_enabled(window, &[1, 2], true);
        let after = gray();
        layer.remove(window);
        // SAFETY: made above; its bar is off it.
        unsafe { DestroyWindow(hwnd) };
        let none: Vec<Vec<usize>> = Vec::new();
        assert_eq!(
            (before, dimmed, after),
            (none.clone(), vec![vec![1, 2]], none)
        );
    }

    /// The bar of a hidden window, painted by muda alone and then with `opaque::keep`: the same
    /// colors, every pixel's alpha 255. Defects: no procedure set, one that runs before muda's
    /// paint, a fill that changes the colors or misses a part of the row.
    #[test]
    fn the_bar_is_opaque_after_its_paint() {
        let hwnd = hidden_window();
        let bar = Bar::new();
        bar.append(&Submenu::new("File", true)).expect("a menu");
        // SAFETY: the window is live; the bar is taken off it before it is destroyed.
        unsafe { bar.init_for_hwnd_with_theme(hwnd as isize, MenuTheme::Dark) }.expect("a bar");

        let alone = painted(hwnd);
        assert!(opaque::keep(hwnd as isize), "the procedure is set");
        let kept = painted(hwnd);

        // SAFETY: as above.
        unsafe {
            bar.remove_for_hwnd(hwnd as isize).expect("the bar removed");
            DestroyWindow(hwnd);
        }
        assert!(
            alone.iter().any(|pixel| pixel & 0x00ff_ffff != 0),
            "muda painted the row"
        );
        assert!(
            alone.iter().any(|pixel| pixel >> 24 != 255),
            "muda's paint alone is not opaque"
        );
        let opaque: Vec<u32> = alone.iter().map(|pixel| pixel | 0xff00_0000).collect();
        assert_eq!(kept, opaque, "the same colors, opaque");
    }
}
