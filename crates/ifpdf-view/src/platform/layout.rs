//! What the keys of the keyboard type, as the system tells it, and its word of a change.
//! The rule by which a key has its place
//! and its name is [`Layout`]'s; here is the reading alone.
//!
//! macOS and Windows are asked ([`read`]) at the start, at a window's focus and at the system's
//! notice. A Wayland compositor sends the keymap itself: `platform::wayland` hands it to
//! [`Keymap`].

use ifpdf_view_commands::Layout;

/// The layout in effect; none where nobody can be asked for it (Linux). On the main thread alone.
#[cfg(target_os = "linux")]
pub(crate) fn read() -> Option<Layout> {
    None
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) use system::{read, watch};

/// The layout by what the key of each scan code types, with Primary held or alone.
fn by_codes(typed: impl Fn(u32, bool) -> Option<char>) -> Layout {
    use masonry_winit::winit::platform::scancode::PhysicalKeyExtScancode as _;

    Layout::read(|key, primary| {
        let (_, code, _) = crate::keys::PLACES.iter().find(|(one, _, _)| *one == key)?;
        typed(code.to_scancode()?, primary)
    })
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod system {
    use std::ffi::c_void;
    use std::ptr::NonNull;

    use block2::RcBlock;
    use ifpdf_view_commands::Layout;
    use objc2_app_kit::NSTextInputContextKeyboardSelectionDidChangeNotification;
    use objc2_foundation::{MainThreadMarker, NSNotification, NSNotificationCenter};

    /// `kUCKeyActionDisplay`, `kUCKeyTranslateNoDeadKeysMask` (`UnicodeUtilities.h`) and `cmdKey`
    /// (`Events.h`), the last as the call takes it, shifted by 8.
    const DISPLAY: u16 = 3;
    const NO_DEAD_KEYS: u32 = 1;
    const COMMAND: u32 = 1;

    // `TextInputSources.h`, `UnicodeUtilities.h` and `CFData.h`; the first two are in Carbon.
    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        static kTISPropertyUnicodeKeyLayoutData: *const c_void;
        fn TISCopyCurrentKeyboardLayoutInputSource() -> *mut c_void;
        fn TISGetInputSourceProperty(source: *mut c_void, key: *const c_void) -> *mut c_void;
        fn LMGetKbdType() -> u8;
        fn UCKeyTranslate(
            layout: *const u8,
            code: u16,
            action: u16,
            modifiers: u32,
            keyboard: u32,
            options: u32,
            dead: *mut u32,
            most: usize,
            count: *mut usize,
            text: *mut u16,
        ) -> i32;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
        fn CFRelease(object: *const c_void);
    }

    /// The layout in effect; the US one, with a warning, where the system has no data of it. None
    /// off the main thread, where the system does not answer.
    pub(crate) fn read() -> Option<Layout> {
        MainThreadMarker::new()?;
        // SAFETY: on the main thread; the source is ours to release, and the data is its own, so
        // it is read before the release. `UCKeyTranslate` writes no more than the 8 units it is
        // told of and reads the layout the system gave.
        unsafe {
            let source = TISCopyCurrentKeyboardLayoutInputSource();
            if source.is_null() {
                tracing::warn!("no keyboard layout: the US one");
                return Some(Layout::default());
            }
            let data = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData);
            let layout = if data.is_null() {
                tracing::warn!("the keyboard layout has no data: the US one");
                Layout::default()
            } else {
                let table = CFDataGetBytePtr(data);
                let keyboard = u32::from(LMGetKbdType());
                super::by_codes(|code, primary| {
                    let (mut dead, mut count, mut text) = (0, 0, [0u16; 8]);
                    let error = UCKeyTranslate(
                        table,
                        u16::try_from(code).ok()?,
                        DISPLAY,
                        if primary { COMMAND } else { 0 },
                        keyboard,
                        NO_DEAD_KEYS,
                        &raw mut dead,
                        text.len(),
                        &raw mut count,
                        text.as_mut_ptr(),
                    );
                    let typed = text.get(..count).filter(|_| error == 0)?;
                    only(char::decode_utf16(typed.iter().copied()).map(Result::ok))
                })
            };
            CFRelease(source);
            Some(layout)
        }
    }

    /// The one character there is.
    fn only(mut typed: impl Iterator<Item = Option<char>>) -> Option<char> {
        let one = typed.next()??;
        typed.next().is_none().then_some(one)
    }

    /// Calls `changed` on the main thread whenever another input source is selected, while the
    /// program runs.
    pub(crate) fn watch(changed: impl Fn() + 'static) {
        let block = RcBlock::new(move |_: NonNull<NSNotification>| changed());
        // SAFETY: called on the main thread at the start, where AppKit posts the notice; the
        // system copies the block and keeps it with the observer, which is never taken off.
        unsafe {
            let center = NSNotificationCenter::defaultCenter();
            let observer = center.addObserverForName_object_queue_usingBlock(
                Some(NSTextInputContextKeyboardSelectionDidChangeNotification),
                None,
                None,
                &block,
            );
            std::mem::forget(observer);
        }
    }
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod system {
    use std::rc::Rc;

    use ifpdf_view_commands::Layout;
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyboardLayout, MAPVK_VSC_TO_VK_EX, MapVirtualKeyExW, ToUnicodeEx,
    };
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{WM_INPUTLANGCHANGE, WM_NCDESTROY};

    /// Bit 2 of the flags of `ToUnicodeEx`: the keyboard's state is left alone (Windows 10 1607 and
    /// later), so a dead key asked about does not wait for the next character.
    const LEAVE_STATE: u32 = 4;

    /// The layout of this thread, whose windows are View's.
    pub(crate) fn read() -> Option<Layout> {
        // SAFETY: a question about this thread.
        let layout = unsafe { GetKeyboardLayout(0) };
        Some(super::by_codes(|code, _| {
            let up = [0u8; 256];
            let mut text = [0u16; 8];
            // SAFETY: the state is the 256 bytes the call reads, and it writes no more than the
            // 8 units it is told of.
            let count = unsafe {
                let key = MapVirtualKeyExW(code, MAPVK_VSC_TO_VK_EX, layout);
                if key == 0 {
                    return None;
                }
                ToUnicodeEx(
                    key,
                    code,
                    up.as_ptr(),
                    text.as_mut_ptr(),
                    8,
                    LEAVE_STATE,
                    layout,
                )
            };
            // One character, or below nought a dead key with its own sign in the buffer.
            let one = matches!(count, 1 | -1);
            let [first, ..] = text;
            one.then(|| char::from_u32(u32::from(first))).flatten()
        }))
    }

    type Changed = Rc<dyn Fn()>;

    /// Calls `changed` after the window `hwnd` is told of another layout, until it is destroyed.
    pub(crate) fn watch(hwnd: isize, changed: impl Fn() + 'static) {
        let changed: Box<Changed> = Box::new(Rc::new(changed));
        let changed = Box::into_raw(changed);
        // SAFETY: `hwnd` is the live window's, taken from its winit window, whose thread this is;
        // the box is the window's until `answer` gives it back.
        let set = unsafe { SetWindowSubclass(hwnd as _, Some(answer), SUBCLASS, changed as usize) };
        if set == 0 {
            tracing::warn!("another keyboard layout is read at the next focus: no subclass");
            // SAFETY: the pointer is `into_raw`'s own, and no window keeps it.
            drop(unsafe { Box::from_raw(changed) });
        }
    }

    /// Our subclass's id; the system tells subclasses apart by the procedure and the id together.
    const SUBCLASS: usize = 1;

    /// The subclass: every message passed on, `changed` called after the one of the layout.
    unsafe extern "system" fn answer(
        hwnd: HWND,
        message: u32,
        wparam: usize,
        lparam: isize,
        _id: usize,
        changed: usize,
    ) -> isize {
        let changed = changed as *mut Changed;
        if message == WM_NCDESTROY {
            // SAFETY: the window's last message: the subclass goes, and with it the box `watch`
            // made, dropped once.
            unsafe {
                RemoveWindowSubclass(hwnd, Some(answer), SUBCLASS);
                drop(Box::from_raw(changed));
            }
        }
        // SAFETY: the arguments are the ones the system gave this subclass.
        let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
        if message == WM_INPUTLANGCHANGE {
            // SAFETY: the window keeps the box until `WM_NCDESTROY`, and its messages come on the
            // thread that made it.
            let changed = Rc::clone(unsafe { &*changed });
            changed();
        }
        result
    }
}

/// A keymap the compositor sent, by libxkbcommon.
#[cfg(target_os = "linux")]
pub(crate) use keymap::Keymap;

#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
mod keymap {
    use std::os::fd::{AsFd, OwnedFd};
    use std::ptr::{NonNull, null, null_mut};

    use ifpdf_view_commands::Layout;
    use rustix::mm::{MapFlags, ProtFlags, mmap, munmap};
    use xkbcommon_dl::{
        XkbCommon, keysyms, xkb_context_flags, xkb_keymap, xkb_keymap_compile_flags,
        xkb_keymap_format, xkbcommon_option,
    };

    /// A key's code in the keymap is that of the event plus 8
    /// (<https://wayland.app/protocols/wayland#wl_keyboard:enum:keymap_format>).
    const EVENT_TO_KEYMAP: u32 = 8;

    /// The dead keys and their signs: libxkbcommon has no character for them.
    const DEAD: [(u32, char); 13] = [
        (keysyms::dead_grave, '`'),
        (keysyms::dead_acute, '´'),
        (keysyms::dead_circumflex, '^'),
        (keysyms::dead_tilde, '~'),
        (keysyms::dead_diaeresis, '¨'),
        (keysyms::dead_cedilla, '¸'),
        (keysyms::dead_caron, 'ˇ'),
        (keysyms::dead_breve, '˘'),
        (keysyms::dead_ogonek, '˛'),
        (keysyms::dead_doubleacute, '˝'),
        (keysyms::dead_abovedot, '˙'),
        (keysyms::dead_abovering, '˚'),
        (keysyms::dead_macron, '¯'),
    ];

    pub(crate) struct Keymap {
        xkb: &'static XkbCommon,
        /// Counted for this one alone, given back at its drop.
        map: NonNull<xkb_keymap>,
    }

    impl Keymap {
        /// The keymap in the file `fd` of `size` bytes, a closing NUL among them; why there is none.
        pub(crate) fn of_file(fd: OwnedFd, size: u32) -> Result<Keymap, String> {
            let size = usize::try_from(size).map_err(|error| error.to_string())?;
            let file = std::fs::File::from(fd);
            let is = file.metadata().map_err(|error| error.to_string())?.len();
            // A read past the file's end would end the program.
            if size == 0 || is < size as u64 {
                return Err(format!("a file of {is} bytes, {size} told"));
            }
            // SAFETY: a new private mapping, only read and unmapped once, of a file no shorter
            // than it. The protocol has the compositor's file mapped so (`wl_keyboard.keymap`).
            unsafe {
                let flags = (ProtFlags::READ, MapFlags::PRIVATE);
                let at = mmap(null_mut(), size, flags.0, flags.1, file.as_fd(), 0)
                    .map_err(|error| error.to_string())?;
                let text = std::slice::from_raw_parts(at.cast::<u8>().cast_const(), size);
                let made = Keymap::of_text(text);
                if let Err(error) = munmap(at, size) {
                    tracing::warn!(%error, "a keymap stays mapped");
                }
                made
            }
        }

        /// The keymap of a text, up to its first NUL; why there is none.
        pub(crate) fn of_text(text: &[u8]) -> Result<Keymap, String> {
            let xkb = xkbcommon_option().ok_or("no libxkbcommon.so.0")?;
            let text = text.split(|byte| *byte == 0).next().unwrap_or_default();
            // SAFETY: the library reads the text by its length alone; the context is ours and given
            // back, the keymap keeping its own count of it.
            let map = unsafe {
                let context = (xkb.xkb_context_new)(xkb_context_flags::XKB_CONTEXT_NO_FLAGS);
                if context.is_null() {
                    return Err("no context of libxkbcommon".to_string());
                }
                let map = (xkb.xkb_keymap_new_from_buffer)(
                    context,
                    text.as_ptr().cast(),
                    text.len(),
                    xkb_keymap_format::XKB_KEYMAP_FORMAT_TEXT_V1,
                    xkb_keymap_compile_flags::XKB_KEYMAP_COMPILE_NO_FLAGS,
                );
                (xkb.xkb_context_unref)(context);
                map
            };
            let map = NonNull::new(map).ok_or("a keymap libxkbcommon does not read")?;
            Ok(Keymap { xkb, map })
        }

        /// What the keys type alone in the layout `group` of the keymap.
        pub(crate) fn layout(&self, group: u32) -> Layout {
            super::by_codes(|code, _| {
                let mut signs = null();
                let key = code + EVENT_TO_KEYMAP;
                // SAFETY: the keymap lives as long as this; the library gives the number of the
                // signs and where they lie, in the keymap's own memory.
                let sign = unsafe {
                    let get = &self.xkb.xkb_keymap_key_get_syms_by_level;
                    let count = get(self.map.as_ptr(), key, group, 0, &raw mut signs);
                    (count == 1 && !signs.is_null()).then(|| *signs)?
                };
                let dead = DEAD.iter().find(|(dead, _)| *dead == sign);
                dead.map(|(_, sign)| *sign).or_else(|| {
                    // SAFETY: a question about a number.
                    char::from_u32(unsafe { (self.xkb.xkb_keysym_to_utf32)(sign) })
                        .filter(|sign| *sign != '\0')
                })
            })
        }
    }

    impl Drop for Keymap {
        fn drop(&mut self) {
            // SAFETY: the count this one holds, given back once.
            unsafe { (self.xkb.xkb_keymap_unref)(self.map.as_ptr()) }
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::Keymap;
    use crate::testing::{GERMAN, layout_of};

    /// The codes of the 36 keys in a keymap, in the order of the layout's tables: those of
    /// `linux/input-event-codes.h` plus 8.
    const CODES: [u32; 36] = [
        24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 38, 39, 40, 41, 42, 43, 44, 45, 46, 52, 53, 54, 55,
        56, 57, 58, 20, 21, 34, 35, 59, 60, 61, 47, 48, 51,
    ];
    /// What they type in its two groups, by the names of `xkbcommon-keysyms.h`.
    const GERMAN_SYMS: &str = "q w e r t z u i o p a s d f g h j k l y x c v b n m ssharp \
        dead_acute udiaeresis plus comma period minus odiaeresis adiaeresis numbersign";
    const RUSSIAN_SYMS: &str = "Cyrillic_shorti Cyrillic_tse Cyrillic_u Cyrillic_ka Cyrillic_ie \
        Cyrillic_en Cyrillic_ghe Cyrillic_sha Cyrillic_shcha Cyrillic_ze Cyrillic_ef \
        Cyrillic_yeru Cyrillic_ve Cyrillic_a Cyrillic_pe Cyrillic_er Cyrillic_o Cyrillic_el \
        Cyrillic_de Cyrillic_ya Cyrillic_che Cyrillic_es Cyrillic_em Cyrillic_i Cyrillic_te \
        Cyrillic_softsign minus equal Cyrillic_ha Cyrillic_hardsign Cyrillic_be Cyrillic_yu \
        period Cyrillic_zhe Cyrillic_e backslash";

    /// a compositor's keymap of two layouts gives each one's signs. Defects: the codes
    /// without their 8; the group left out; a dead key without a sign.
    #[test]
    fn a_keymap_gives_what_its_layouts_type() {
        let syms = [GERMAN_SYMS, RUSSIAN_SYMS].map(|row| row.split_whitespace());
        let [german, russian] = syms;
        let (mut codes, mut symbols) = (String::new(), String::new());
        for ((code, german), russian) in CODES.into_iter().zip(german).zip(russian) {
            codes += &format!("<K{code}> = {code};\n");
            symbols += &format!("key <K{code}> {{ [ {german} ], [ {russian} ] }};\n");
        }
        let text = format!(
            "xkb_keymap {{\n\
             xkb_keycodes \"test\" {{ minimum = 8; maximum = 255;\n{codes}}};\n\
             xkb_types \"test\" {{ type \"ONE_LEVEL\" {{ modifiers = none; \
             level_name[Level1] = \"Any\"; }}; }};\n\
             xkb_compatibility \"test\" {{ }};\n\
             xkb_symbols \"test\" {{ name[group1] = \"German\"; name[group2] = \"Russian\";\n\
             {symbols}}};\n}};\n"
        );
        let keymap = Keymap::of_text(text.as_bytes()).unwrap_or_else(|why| panic!("{why}"));
        assert_eq!(keymap.layout(0).signs(), layout_of(GERMAN, GERMAN).signs());
        assert_eq!(keymap.layout(0), layout_of(GERMAN, GERMAN));
        // Fewer than half of the letters: the US one, whole.
        assert_eq!(keymap.layout(1), ifpdf_view_commands::Layout::default());
    }
}
