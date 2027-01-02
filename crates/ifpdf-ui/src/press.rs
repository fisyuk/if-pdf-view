//! Presses of the keyboard and of the pointer, read from the toolkit's own event: what a widget
//! here asks of a press before it acts. What a press means to a program is that program's.

use masonry::core::keyboard::{Code, Key, KeyState, NamedKey};
use masonry::core::{KeyboardEvent, Modifiers, PointerButton, PointerButtonEvent};

/// The modifiers a person holds: the locks are in the same set.
fn held(modifiers: Modifiers) -> Modifiers {
    modifiers & (Modifiers::CONTROL | Modifiers::ALT | Modifiers::SHIFT | Modifiers::META)
}

/// Whether none of Shift, Control, Alt and Meta is held. Caps Lock and Num Lock may be on.
pub fn plain(modifiers: Modifiers) -> bool {
    held(modifiers).is_empty()
}

/// The place of a key that goes down, a held one's repeat too: how a menu and a list know their keys.
/// The Enter of the numpad is Enter.
pub fn place(event: &KeyboardEvent) -> Option<Code> {
    (event.state == KeyState::Down).then_some(match event.code {
        Code::NumpadEnter => Code::Enter,
        code => code,
    })
}

/// Whether a press is the right button's, which opens a menu: on macOS one with Control too.
pub fn right_press(press: &PointerButtonEvent) -> bool {
    match press.button {
        Some(PointerButton::Secondary) => true,
        None | Some(PointerButton::Primary) => {
            cfg!(target_os = "macos") && press.state.modifiers.ctrl()
        }
        _ => false,
    }
}

/// The system whose keys a widget goes by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    MacOs,
    Windows,
    Linux,
}

impl Platform {
    /// The one the program is made for.
    pub const fn current() -> Platform {
        if cfg!(target_os = "macos") {
            Platform::MacOs
        } else if cfg!(windows) {
            Platform::Windows
        } else {
            Platform::Linux
        }
    }
}

/// The arrow of a key press that puts a list in order, a held
/// key's repeat too: by the system's own keys for it, with exactly their modifiers.
fn sorts(event: &KeyboardEvent, platform: Platform) -> Option<NamedKey> {
    let meant = match platform {
        Platform::MacOs => Modifiers::CONTROL | Modifiers::META,
        Platform::Windows => Modifiers::ALT | Modifiers::SHIFT,
        Platform::Linux => Modifiers::ALT,
    };
    if event.state != KeyState::Down || held(event.modifiers) != meant {
        return None;
    }
    match event.key {
        Key::Named(key) => Some(key),
        _ => None,
    }
}

/// Whether a key press moves the row with the focus a place down (`true`) or up its list.
pub fn moves_item(event: &KeyboardEvent, platform: Platform) -> Option<bool> {
    match sorts(event, platform)? {
        NamedKey::ArrowDown => Some(true),
        NamedKey::ArrowUp => Some(false),
        _ => None,
    }
}

/// Whether a key press with the same modifiers moves the row with the focus into the list at the right
/// (`true`) or at the left of its own.
pub fn moves_across(event: &KeyboardEvent, platform: Platform) -> Option<bool> {
    match sorts(event, platform)? {
        NamedKey::ArrowRight => Some(true),
        NamedKey::ArrowLeft => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use masonry::core::keyboard::{Code, KeyState};
    use masonry::core::{KeyboardEvent, Modifiers};

    use super::{place, plain};

    /// The locks are in the modifiers of every press, and Num Lock is on at most keyboards of Windows.
    #[test]
    fn a_lock_is_no_modifier() {
        let locks = Modifiers::CAPS_LOCK | Modifiers::NUM_LOCK;
        assert!(plain(locks));
        for one in [
            Modifiers::SHIFT,
            Modifiers::CONTROL,
            Modifiers::ALT,
            Modifiers::META,
        ] {
            assert!(!plain(one) && !plain(one | locks), "{one:?}");
        }
    }

    /// A menu and a list ask for `Enter` alone, and only a key that goes down has a place.
    #[test]
    fn the_enter_of_the_numpad_is_enter() {
        let enter = |state| KeyboardEvent {
            state,
            code: Code::NumpadEnter,
            ..KeyboardEvent::default()
        };
        assert_eq!(place(&enter(KeyState::Down)), Some(Code::Enter));
        assert_eq!(place(&enter(KeyState::Up)), None);
    }
}
