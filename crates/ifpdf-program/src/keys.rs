//! Hot keys: keys by the letter or the sign
//! they type, under a layout of another alphabet by their place on the US one, so there a chord means
//! the key it means under a Latin layout. And their text as each system's menus write it,
//! shared by the menus and the help.

use std::fmt;

use crate::layout::Layout;

/// Modifiers of a chord. `primary` is Command on macOS and Control elsewhere; `control` is the
/// Control key apart from it (macOS only).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Mods {
    pub primary: bool,
    pub shift: bool,
    pub alt: bool,
    pub control: bool,
}

impl Mods {
    pub const NONE: Mods = Mods {
        primary: false,
        shift: false,
        alt: false,
        control: false,
    };
    pub const PRIMARY: Mods = Mods {
        primary: true,
        ..Mods::NONE
    };
    pub const SHIFT: Mods = Mods {
        shift: true,
        ..Mods::NONE
    };
    pub const ALT: Mods = Mods {
        alt: true,
        ..Mods::NONE
    };
    pub const CONTROL: Mods = Mods {
        control: true,
        ..Mods::NONE
    };

    /// The modifiers of both.
    pub const fn with(self, other: Mods) -> Mods {
        Mods {
            primary: self.primary || other.primary,
            shift: self.shift || other.shift,
            alt: self.alt || other.alt,
            control: self.control || other.control,
        }
    }
}

/// A key by the letter or the sign it types ([`crate::layout::Layout`] says where it lies); the
/// rest, the digits among them, by their place. In a stored chord of a person's own set, the place
/// on the US layout.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
    Digit0,
    Digit1,
    Digit2,
    Digit3,
    Digit4,
    Digit5,
    Digit6,
    Digit7,
    Digit8,
    Digit9,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Space,
    Enter,
    Escape,
    Tab,
    Backspace,
    Delete,
    Minus,
    Equal,
    BracketLeft,
    BracketRight,
    Comma,
    Period,
    Slash,
    Semicolon,
    Quote,
    Backslash,
}

impl Key {
    /// Every key, in the order of the enumeration.
    pub const ALL: [Key; 72] = [
        Key::A,
        Key::B,
        Key::C,
        Key::D,
        Key::E,
        Key::F,
        Key::G,
        Key::H,
        Key::I,
        Key::J,
        Key::K,
        Key::L,
        Key::M,
        Key::N,
        Key::O,
        Key::P,
        Key::Q,
        Key::R,
        Key::S,
        Key::T,
        Key::U,
        Key::V,
        Key::W,
        Key::X,
        Key::Y,
        Key::Z,
        Key::Digit0,
        Key::Digit1,
        Key::Digit2,
        Key::Digit3,
        Key::Digit4,
        Key::Digit5,
        Key::Digit6,
        Key::Digit7,
        Key::Digit8,
        Key::Digit9,
        Key::F1,
        Key::F2,
        Key::F3,
        Key::F4,
        Key::F5,
        Key::F6,
        Key::F7,
        Key::F8,
        Key::F9,
        Key::F10,
        Key::F11,
        Key::F12,
        Key::Left,
        Key::Right,
        Key::Up,
        Key::Down,
        Key::PageUp,
        Key::PageDown,
        Key::Home,
        Key::End,
        Key::Space,
        Key::Enter,
        Key::Escape,
        Key::Tab,
        Key::Backspace,
        Key::Delete,
        Key::Minus,
        Key::Equal,
        Key::BracketLeft,
        Key::BracketRight,
        Key::Comma,
        Key::Period,
        Key::Slash,
        Key::Semicolon,
        Key::Quote,
        Key::Backslash,
    ];

    /// The key whose variant is named `name` (`Enter`, `F1`, `Digit0`).
    pub fn named(name: &str) -> Option<Key> {
        Key::ALL.into_iter().find(|key| format!("{key:?}") == name)
    }
}

/// A hot key: modifiers and a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    pub mods: Mods,
    pub key: Key,
}

impl Chord {
    pub const fn new(mods: Mods, key: Key) -> Chord {
        Chord { mods, key }
    }

    /// The chord whose text, as `Display` writes it, is `text`; none for any other text.
    pub fn read(text: &str) -> Option<Chord> {
        let mut parts = text.split('+').rev();
        let key = Key::named(parts.next()?)?;
        let mut mods = Mods::NONE;
        for part in parts {
            let on = match part {
                "Primary" => &mut mods.primary,
                "Control" => &mut mods.control,
                "Alt" => &mut mods.alt,
                "Shift" => &mut mods.shift,
                _ => return None,
            };
            if std::mem::replace(on, true) {
                return None;
            }
        }
        Some(Chord { mods, key })
    }
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Mods {
            primary,
            shift,
            alt,
            control,
        } = self.mods;
        for (on, name) in [
            (primary, "Primary"),
            (control, "Control"),
            (alt, "Alt"),
            (shift, "Shift"),
        ] {
            if on {
                write!(f, "{name}+")?;
            }
        }
        write!(f, "{:?}", self.key)
    }
}

/// The keys of the text of the Help window's page, which are no commands: a selection is a widget's
/// own, as in a text field. The window goes by them and the page Keyboard Shortcuts lists them.
pub const HELP_SELECT_ALL: Chord = Chord::new(Mods::PRIMARY, Key::A);
pub const HELP_COPY: Chord = Chord::new(Mods::PRIMARY, Key::C);

/// The system the menus and the help are made for: a runtime value, so every system builds and
/// tests every platform's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Platform {
    MacOs,
    Windows,
    Linux,
}

impl Platform {
    /// The system the program runs on.
    pub fn current() -> Platform {
        if cfg!(target_os = "macos") {
            Platform::MacOs
        } else if cfg!(windows) {
            Platform::Windows
        } else {
            Platform::Linux
        }
    }
}

/// The text of a chord as the platform's menus show it: "⌘O", "⇧⌘N" on macOS; "Ctrl+O",
/// "Ctrl+Shift+N" elsewhere; the key by its sign in `layout`.
pub fn chord_text(chord: Chord, platform: Platform, layout: &Layout) -> String {
    let primary_mark = primary_name(platform);
    let Mods {
        primary,
        shift,
        alt,
        control,
    } = chord.mods;
    let key = (layout.name(chord)).unwrap_or_else(|| fixed_text(chord.key, platform));
    if platform == Platform::MacOs {
        let mut text = String::new();
        for (on, mark) in [
            (control, "⌃"),
            (alt, "⌥"),
            (shift, "⇧"),
            (primary, primary_mark),
        ] {
            if on {
                text.push_str(mark);
            }
        }
        text + &key
    } else {
        let system = if platform == Platform::Windows {
            "Win"
        } else {
            "Super"
        };
        let mut parts = Vec::new();
        for (on, name) in [
            (primary, primary_mark),
            (control, system),
            (alt, "Alt"),
            (shift, "Shift"),
        ] {
            if on {
                parts.push(name.to_string());
            }
        }
        parts.push(key);
        parts.join("+")
    }
}

/// The primary modifier's name as the platform's menus show it: "⌘" on macOS, "Ctrl" on
/// Windows and Linux; the Settings' wheel row says it so.
pub fn primary_name(platform: Platform) -> &'static str {
    match platform {
        Platform::MacOs => "⌘",
        Platform::Windows | Platform::Linux => "Ctrl",
    }
}

/// The text of a key that no layout moves, as the platform's menus show it. On macOS its sign, where the system's
/// font has a glyph for it; the menus' signs of Return, Tab, Page Up and Page Down it has not, and
/// the toolkit draws a box there: the key's name stands.
fn fixed_text(key: Key, platform: Platform) -> String {
    let mac = platform == Platform::MacOs;
    let named = match key {
        Key::Left => Some(if mac { "←" } else { "Left" }),
        Key::Right => Some(if mac { "→" } else { "Right" }),
        Key::Up => Some(if mac { "↑" } else { "Up" }),
        Key::Down => Some(if mac { "↓" } else { "Down" }),
        Key::PageUp => Some(if mac { "Page Up" } else { "PgUp" }),
        Key::PageDown => Some(if mac { "Page Down" } else { "PgDn" }),
        Key::Home => Some(if mac { "↖" } else { "Home" }),
        Key::End => Some(if mac { "↘" } else { "End" }),
        Key::Space => Some("Space"),
        Key::Enter => Some(if mac { "Return" } else { "Enter" }),
        Key::Escape => Some(if mac { "⎋" } else { "Esc" }),
        Key::Tab => Some("Tab"),
        Key::Backspace => Some(if mac { "⌫" } else { "Backspace" }),
        Key::Delete => Some(if mac { "⌦" } else { "Del" }),
        _ => None,
    };
    match named {
        Some(name) => name.to_string(),
        // Digits and function keys: the name of the variant ("Digit0", "F10").
        None => format!("{key:?}").replace("Digit", ""),
    }
}
