//! The events of the toolkit's keyboard as chords:
//! a key by the letter or the sign it types, under a layout of another alphabet by its
//! place on the US one. Primary is Command on macOS and Control elsewhere.

use ifpdf_program::input::KeyEvent;
use ifpdf_program::keys::{Chord, Key, Mods, Platform, chord_text};
use ifpdf_program::layout::Layout;
use ifpdf_ui::press;
use masonry::core::keyboard::{Code, Key as Logical, KeyState};
use masonry::core::{KeyboardEvent, Modifiers};
use masonry_winit::winit::keyboard::KeyCode;

/// The chord and the tool's key event of a key press; `None` for a release or a key with
/// no name here.
pub fn of(event: &KeyboardEvent) -> Option<(Chord, KeyEvent)> {
    if event.state != KeyState::Down {
        return None;
    }
    let key = key(event)?;
    let mods = mods(event.modifiers);
    let text = match &event.key {
        Logical::Character(text) => text.to_string(),
        _ => String::new(),
    };
    Some((Chord::new(mods, key), KeyEvent { key, mods, text }))
}

/// The keys a layout moves ([`Layout::keys`]), each with the names winit and the toolkit give its
/// place: one table for the presses, for the three readings of the layout and for the bench.
pub const PLACES: [(Key, KeyCode, Code); 36] = [
    (Key::Q, KeyCode::KeyQ, Code::KeyQ),
    (Key::W, KeyCode::KeyW, Code::KeyW),
    (Key::E, KeyCode::KeyE, Code::KeyE),
    (Key::R, KeyCode::KeyR, Code::KeyR),
    (Key::T, KeyCode::KeyT, Code::KeyT),
    (Key::Y, KeyCode::KeyY, Code::KeyY),
    (Key::U, KeyCode::KeyU, Code::KeyU),
    (Key::I, KeyCode::KeyI, Code::KeyI),
    (Key::O, KeyCode::KeyO, Code::KeyO),
    (Key::P, KeyCode::KeyP, Code::KeyP),
    (Key::A, KeyCode::KeyA, Code::KeyA),
    (Key::S, KeyCode::KeyS, Code::KeyS),
    (Key::D, KeyCode::KeyD, Code::KeyD),
    (Key::F, KeyCode::KeyF, Code::KeyF),
    (Key::G, KeyCode::KeyG, Code::KeyG),
    (Key::H, KeyCode::KeyH, Code::KeyH),
    (Key::J, KeyCode::KeyJ, Code::KeyJ),
    (Key::K, KeyCode::KeyK, Code::KeyK),
    (Key::L, KeyCode::KeyL, Code::KeyL),
    (Key::Z, KeyCode::KeyZ, Code::KeyZ),
    (Key::X, KeyCode::KeyX, Code::KeyX),
    (Key::C, KeyCode::KeyC, Code::KeyC),
    (Key::V, KeyCode::KeyV, Code::KeyV),
    (Key::B, KeyCode::KeyB, Code::KeyB),
    (Key::N, KeyCode::KeyN, Code::KeyN),
    (Key::M, KeyCode::KeyM, Code::KeyM),
    (Key::Minus, KeyCode::Minus, Code::Minus),
    (Key::Equal, KeyCode::Equal, Code::Equal),
    (Key::BracketLeft, KeyCode::BracketLeft, Code::BracketLeft),
    (Key::BracketRight, KeyCode::BracketRight, Code::BracketRight),
    (Key::Comma, KeyCode::Comma, Code::Comma),
    (Key::Period, KeyCode::Period, Code::Period),
    (Key::Slash, KeyCode::Slash, Code::Slash),
    (Key::Semicolon, KeyCode::Semicolon, Code::Semicolon),
    (Key::Quote, KeyCode::Quote, Code::Quote),
    (Key::Backslash, KeyCode::Backslash, Code::Backslash),
];

pub fn mods(modifiers: Modifiers) -> Mods {
    let (primary, control) = if cfg!(target_os = "macos") {
        (modifiers.meta(), modifiers.ctrl())
    } else {
        (modifiers.ctrl(), modifiers.meta())
    };
    Mods {
        primary,
        shift: modifiers.shift(),
        alt: modifiers.alt(),
        control,
    }
}

/// The key a release lets go of, whatever is held with it; none for a press.
pub fn released(event: &KeyboardEvent) -> Option<Key> {
    (event.state == KeyState::Up).then(|| key(event)).flatten()
}

/// The numpad's digits are the top row's where they type: with NumLock off they are Home, an arrow
/// and so on, by the logical key, and name nothing.
pub fn key(event: &KeyboardEvent) -> Option<Key> {
    if let Some((key, _, _)) = PLACES.iter().find(|(_, _, code)| *code == event.code) {
        return Some(*key);
    }
    let types = matches!(event.key, Logical::Character(_));
    Some(match event.code {
        Code::Digit0 => Key::Digit0,
        Code::Digit1 => Key::Digit1,
        Code::Digit2 => Key::Digit2,
        Code::Digit3 => Key::Digit3,
        Code::Digit4 => Key::Digit4,
        Code::Digit5 => Key::Digit5,
        Code::Digit6 => Key::Digit6,
        Code::Digit7 => Key::Digit7,
        Code::Digit8 => Key::Digit8,
        Code::Digit9 => Key::Digit9,
        Code::Numpad0 if types => Key::Digit0,
        Code::Numpad1 if types => Key::Digit1,
        Code::Numpad2 if types => Key::Digit2,
        Code::Numpad3 if types => Key::Digit3,
        Code::Numpad4 if types => Key::Digit4,
        Code::Numpad5 if types => Key::Digit5,
        Code::Numpad6 if types => Key::Digit6,
        Code::Numpad7 if types => Key::Digit7,
        Code::Numpad8 if types => Key::Digit8,
        Code::Numpad9 if types => Key::Digit9,
        Code::F1 => Key::F1,
        Code::F2 => Key::F2,
        Code::F3 => Key::F3,
        Code::F4 => Key::F4,
        Code::F5 => Key::F5,
        Code::F6 => Key::F6,
        Code::F7 => Key::F7,
        Code::F8 => Key::F8,
        Code::F9 => Key::F9,
        Code::F10 => Key::F10,
        Code::F11 => Key::F11,
        Code::F12 => Key::F12,
        Code::ArrowLeft => Key::Left,
        Code::ArrowRight => Key::Right,
        Code::ArrowUp => Key::Up,
        Code::ArrowDown => Key::Down,
        Code::PageUp => Key::PageUp,
        Code::PageDown => Key::PageDown,
        Code::Home => Key::Home,
        Code::End => Key::End,
        Code::Space => Key::Space,
        Code::Enter | Code::NumpadEnter => Key::Enter,
        Code::Escape => Key::Escape,
        Code::Tab => Key::Tab,
        Code::Backspace => Key::Backspace,
        Code::Delete => Key::Delete,
        Code::NumpadSubtract => Key::Minus,
        Code::NumpadAdd => Key::Equal,
        _ => return None,
    })
}

/// The modifiers a row of a list is moved with.
fn item_mods(platform: Platform) -> Mods {
    match platform {
        Platform::MacOs => Mods {
            primary: true,
            control: true,
            ..Mods::NONE
        },
        Platform::Windows => Mods {
            alt: true,
            shift: true,
            ..Mods::NONE
        },
        Platform::Linux => Mods {
            alt: true,
            ..Mods::NONE
        },
    }
}

/// The keys of [`press::moves_across`], out of the first list and into it, as `platform` writes them.
pub fn across_keys(platform: Platform) -> [String; 2] {
    let mods = item_mods(platform);
    let chords = [Chord::new(mods, Key::Right), Chord::new(mods, Key::Left)];
    chords.map(|chord| chord_text(chord, platform, &Layout::default()))
}

/// The keys of [`press::moves_item`], up and down, then the one that opens a row's menu (on macOS
/// the one a person has not changed), as `platform` writes them.
pub fn item_keys(platform: Platform) -> [String; 3] {
    let mods = item_mods(platform);
    let menu = match platform {
        Platform::MacOs => {
            let control = Mods {
                control: true,
                ..Mods::NONE
            };
            Chord::new(control, Key::Enter)
        }
        Platform::Windows | Platform::Linux => Chord::new(Mods::SHIFT, Key::F10),
    };
    let chords = [Chord::new(mods, Key::Up), Chord::new(mods, Key::Down), menu];
    // None of them is a sign of the keyboard's layout.
    let layout = Layout::default();
    chords.map(|chord| chord_text(chord, platform, &layout))
}

/// The system of `platform` for the widgets, which know no command.
pub fn platform(platform: Platform) -> press::Platform {
    match platform {
        Platform::MacOs => press::Platform::MacOs,
        Platform::Windows => press::Platform::Windows,
        Platform::Linux => press::Platform::Linux,
    }
}
