//! The menu bar after a hold of Alt that showed the deeper zoom.
//! On Windows the release of Alt sends the window `WM_SYSCOMMAND` with `SC_KEYMENU`, and
//! the menu bar takes the keys. The window's
//! subclass answers that message itself when this hold showed the box; a tap of Alt that showed
//! none, Alt with a letter and F10 go on to the system. What is decided here is pure and
//! compiled on every system; only the subclass is Windows'.

use std::cell::Cell;

use masonry_winit::winit::keyboard::{Key, NamedKey};

/// `WM_SYSCOMMAND`: a command of the window's system menu or its menu bar.
pub(crate) const SYSTEM_COMMAND: u32 = 0x0112;
/// `SC_KEYMENU`: the menu bar asked for by a key.
pub(crate) const KEY_MENU: usize = 0xF100;

/// Whether the last hold of Alt showed the box and its message is still to come. It outlives
/// the hold: the toolkit reports the release first, so the box is closed by then.
#[derive(Debug, Default)]
pub(crate) struct AltHold {
    held: Cell<bool>,
    showed: Cell<bool>,
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
impl AltHold {
    /// The modifiers held changed, before the box is asked for: a new hold showed nothing yet.
    pub(crate) fn modifiers(&self, alt: bool) {
        if alt && !self.held.get() {
            self.showed.set(false);
        }
        self.held.set(alt);
    }

    /// Alt shows the box, at its press or by a later move in the same hold.
    pub(crate) fn shows(&self) {
        self.showed.set(true);
    }

    /// A key was pressed: the menu it may ask for, as F10 does, is its own. A modifier says
    /// nothing here: Alt's own event comes after the change of the modifiers, so after the box,
    /// and again while it is held.
    pub(crate) fn pressed(&self, key: &Key) {
        let modifier = matches!(
            key,
            Key::Named(
                NamedKey::Alt
                    | NamedKey::AltGraph
                    | NamedKey::Control
                    | NamedKey::Shift
                    | NamedKey::Super
            )
        );
        if !modifier {
            self.showed.set(false);
        }
    }

    /// Whether the window answers this message itself, the system never seeing it: once a hold.
    pub(crate) fn takes(&self, message: u32, wparam: usize, lparam: isize) -> bool {
        let takes = swallows(message, wparam, lparam, self.showed.get());
        if takes {
            self.showed.set(false);
        }
        takes
    }
}

/// Whether the message opens the menu bar for Alt alone (`lparam` is the letter pressed with
/// it) after a hold that showed the box. The four low bits of `wparam` are the system's.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn swallows(message: u32, wparam: usize, lparam: isize, showed: bool) -> bool {
    showed && message == SYSTEM_COMMAND && wparam & 0xFFF0 == KEY_MENU && lparam == 0
}

/// Puts the subclass that asks `hold` on the window `hwnd`, until the window is destroyed.
#[cfg(target_os = "windows")]
pub(crate) fn watch(hwnd: isize, hold: std::rc::Rc<AltHold>) {
    use windows_sys::Win32::UI::Shell::SetWindowSubclass;

    let hold = std::rc::Rc::into_raw(hold);
    // SAFETY: `hwnd` is the live window's, taken from its winit window, whose thread this is;
    // the reference counted by `into_raw` stays the window's until `answer` gives it back.
    #[allow(unsafe_code)]
    let set = unsafe { SetWindowSubclass(hwnd as _, Some(answer), SUBCLASS, hold as usize) };
    if set == 0 {
        tracing::warn!("the menu bar opens after every hold of Alt: no subclass");
        // SAFETY: the pointer is `into_raw`'s own, and no window keeps it.
        #[allow(unsafe_code)]
        drop(unsafe { std::rc::Rc::from_raw(hold) });
    }
}

/// Our subclass's id; the system tells subclasses apart by the procedure and the id together.
#[cfg(target_os = "windows")]
const SUBCLASS: usize = 1;

/// The subclass: the menu's message answered by 0 when `AltHold` takes it, every other message
/// passed on.
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
unsafe extern "system" fn answer(
    hwnd: windows_sys::Win32::Foundation::HWND,
    message: u32,
    wparam: usize,
    lparam: isize,
    _id: usize,
    hold: usize,
) -> isize {
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SC_KEYMENU, WM_NCDESTROY, WM_SYSCOMMAND};

    const { assert!(SYSTEM_COMMAND == WM_SYSCOMMAND && KEY_MENU == SC_KEYMENU as usize) };
    let hold = hold as *const AltHold;
    if message == WM_NCDESTROY {
        // SAFETY: the window's last message: the subclass goes, and with it the reference
        // `watch` counted, dropped once.
        unsafe {
            RemoveWindowSubclass(hwnd, Some(answer), SUBCLASS);
            drop(std::rc::Rc::from_raw(hold));
        }
    } else {
        // SAFETY: the window keeps the reference `watch` counted until `WM_NCDESTROY`, and its
        // messages come on the thread that made it.
        if unsafe { &*hold }.takes(message, wparam, lparam) {
            return 0;
        }
    }
    // SAFETY: the arguments are the ones the system gave this subclass.
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use masonry_winit::winit::keyboard::{Key, NamedKey};

    use super::{AltHold, KEY_MENU, SYSTEM_COMMAND};

    /// `SC_CLOSE`.
    const CLOSE: usize = 0xF060;

    /// the events in the toolkit's order. The modifiers change before the key's own event,
    /// and the menu's message comes after both, when Alt is up and the box is closed.
    #[test]
    fn the_menu_stays_closed_once() {
        let alt = Key::Named(NamedKey::Alt);
        // Alt pressed, its event and two repeats, Alt let go; `shown`: the box showed at once.
        let held = |hold: &AltHold, shown: bool| {
            hold.modifiers(true);
            if shown {
                hold.shows();
            }
            for _ in 0..3 {
                hold.pressed(&alt);
            }
            hold.modifiers(false);
        };
        let menu = |hold: &AltHold, letter: isize| hold.takes(SYSTEM_COMMAND, KEY_MENU, letter);
        let hold = AltHold::default();
        held(&hold, true);
        assert!(
            hold.takes(SYSTEM_COMMAND, KEY_MENU | 0x3, 0),
            "after a hold with the box, the system's low bits set"
        );
        assert!(!menu(&hold, 0), "the next one is the system's");
        held(&hold, true);
        assert!(!menu(&hold, 'f' as isize), "Alt with a letter");
        assert!(!hold.takes(SYSTEM_COMMAND, CLOSE, 0), "another command");
        // Nothing took that hold's latch, and the next hold shows no box.
        held(&hold, false);
        assert!(!menu(&hold, 0), "a hold without the box");
        held(&hold, true);
        hold.pressed(&Key::Named(NamedKey::F10));
        assert!(!menu(&hold, 0), "F10 after a hold with the box");
    }
}
