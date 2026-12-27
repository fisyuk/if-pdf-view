//! Keys of the toolkit to View's chords: by physical key, named by its place
//! on the US layout, so a chord is the same under any layout. Primary is Command on macOS and
//! Control elsewhere.

use ifpdf_view_commands::{Chord, Key, KeyEvent, Mods};
use masonry::app::RenderRoot;
#[cfg(any(target_os = "macos", test))]
use masonry::core::TextEvent;
use masonry::core::keyboard::{Code, Key as Logical, KeyState, NamedKey};
use masonry::core::{KeyboardEvent, Modifiers};
use masonry::widgets::TextArea;

/// The chord and the tool's key event of a key press; `None` for a release or a key View does
/// not name.
pub(crate) fn of(event: &KeyboardEvent) -> Option<(Chord, KeyEvent)> {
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

/// The keys Enter and Space pressed in a window since it got the focus. The toolkit's button acts on
/// their release alone, and a file dialog that closes on the press leaves the release to the window
/// under it.
#[derive(Default)]
pub(crate) struct Presses {
    seen: Vec<Code>,
    /// Those down as the focus came ([`Presses::held`]).
    before: Vec<Logical>,
}

impl Presses {
    /// A key the system names as down while the window gets the focus. On X11 its next repeat comes
    /// as a press like any other, so until its release it counts as no press. Kept by what the key
    /// is, not by its place: winit names it on Windows by the virtual key, which both Enters share.
    pub(crate) fn held(&mut self, event: &KeyboardEvent) {
        if event.state == KeyState::Down && acts(event) {
            self.before.push(event.key.clone());
        }
    }

    /// Whether the widgets are to get this key: any but a release of Enter or Space whose press the
    /// window has not seen. A repeat is of a press before it, so it is none itself.
    pub(crate) fn passes(&mut self, event: &KeyboardEvent) -> bool {
        if !acts(event) {
            return true;
        }
        let at = self.seen.iter().position(|code| *code == event.code);
        if event.state == KeyState::Down {
            if at.is_none() && !event.repeat && !self.before.contains(&event.key) {
                self.seen.push(event.code);
            }
            return true;
        }
        self.before.retain(|key| *key != event.key);
        at.map(|at| self.seen.swap_remove(at)).is_some()
    }
}

/// Whether the key is Enter or Space, as the toolkit's button knows them.
fn acts(event: &KeyboardEvent) -> bool {
    match &event.key {
        Logical::Character(text) => text == " ",
        key => *key == Logical::Named(NamedKey::Enter),
    }
}

/// Whether a text field must not get the key: a press of a character with Ctrl or Cmd held is a
/// chord, and the toolkit's text area would type the character, in any alphabet. Not select all,
/// copy, cut and paste with Primary ([`letter`]), on which the toolkit acts; not Ctrl with Alt
/// outside macOS: that is AltGr, which types. Outside macOS Alt alone too: a character with it is a
/// menu's access key, which on Windows the system acts on besides and on Linux the bar of
/// the window, where winit does not name AltGr so.
pub(crate) fn types_nothing(event: &KeyboardEvent) -> bool {
    if !matches!(event.key, Logical::Character(_)) {
        return false;
    }
    let held = event.modifiers;
    let access = !cfg!(target_os = "macos") && held.alt();
    if event.state != KeyState::Down || !(held.ctrl() || held.meta() || access) {
        return false;
    }
    let edits = mods(held).primary && letter(event).is_some();
    !alt_gr(held) && !edits
}

fn alt_gr(held: Modifiers) -> bool {
    !cfg!(target_os = "macos") && held.ctrl() && held.alt()
}

/// The letters of select all, copy, cut and paste, the only ones the toolkit acts on.
const EDITING: [(&str, Key); 4] = [("a", Key::A), ("c", Key::C), ("v", Key::V), ("x", Key::X)];

/// Which letter of select all, copy, cut and paste a key press is, whatever is held with it: by the
/// character A, C, V or X in either case and, where the layout gives a character outside ASCII, by
/// the key at that place, so a chord is the same under a Russian layout; the toolkit goes by the
/// character alone. An ASCII character counts as itself: a layout may have a full stop on the key V.
pub(crate) fn letter(event: &KeyboardEvent) -> Option<Key> {
    if event.state != KeyState::Down {
        return None;
    }
    let Logical::Character(text) = &event.key else {
        return None;
    };
    let by_place = if text.is_ascii() { None } else { key(event) };
    let mut editing = EDITING.iter().filter(|(letter, key)| match by_place {
        Some(place) => *key == place,
        None => text.eq_ignore_ascii_case(letter),
    });
    editing.next().map(|(_, key)| *key)
}

/// The Latin letter the toolkit is to see in place of the layout's character, for [`letter`] under a
/// layout of another alphabet with Primary held: the key then does what it does under a Latin one.
/// None where the character already is that letter, and under AltGr, which types.
pub(crate) fn latin(event: &KeyboardEvent) -> Option<&'static str> {
    let Logical::Character(text) = &event.key else {
        return None;
    };
    let held = event.modifiers;
    if text.is_ascii() || !mods(held).primary || alt_gr(held) {
        return None;
    }
    let found = letter(event)?;
    let editing = EDITING.iter().find(|(_, key)| *key == found);
    editing.map(|(letter, _)| *letter)
}

/// Whether the widget that has the keys is a text field's, in any window.
pub(crate) fn in_text(root: &RenderRoot) -> bool {
    let focused = root.focused_widget().and_then(|id| root.get_widget(id));
    focused.is_some_and(|widget| widget.downcast::<TextArea<true>>().is_some())
}

/// What a click in the Edit menu of macOS asks of the text field with the focus.
#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edit {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

/// Does `edit` in the window's text field with the focus, by the event the toolkit makes of the
/// item's key; `pasted` reads the clipboard. `false`: no such field.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn edit(
    root: &mut RenderRoot,
    edit: Edit,
    pasted: impl FnOnce() -> Option<String>,
) -> bool {
    if !in_text(root) {
        return false;
    }
    let (letter, code) = match edit {
        Edit::Cut => ("x", Code::KeyX),
        Edit::Copy => ("c", Code::KeyC),
        Edit::SelectAll => ("a", Code::KeyA),
        Edit::Paste => {
            if let Some(text) = pasted() {
                root.handle_text_event(TextEvent::ClipboardPaste(text));
            }
            return true;
        }
    };
    root.handle_text_event(TextEvent::Keyboard(KeyboardEvent {
        state: KeyState::Down,
        key: Logical::Character(letter.into()),
        code,
        modifiers: if cfg!(target_os = "macos") {
            Modifiers::META
        } else {
            Modifiers::CONTROL
        },
        ..KeyboardEvent::default()
    }));
    true
}

pub(crate) fn mods(modifiers: Modifiers) -> Mods {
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

/// The numpad's digits are the top row's where they type: with NumLock off they are Home, an arrow
/// and so on, by the logical key, and name nothing.
fn key(event: &KeyboardEvent) -> Option<Key> {
    let types = matches!(event.key, Logical::Character(_));
    Some(match event.code {
        Code::KeyA => Key::A,
        Code::KeyB => Key::B,
        Code::KeyC => Key::C,
        Code::KeyD => Key::D,
        Code::KeyE => Key::E,
        Code::KeyF => Key::F,
        Code::KeyG => Key::G,
        Code::KeyH => Key::H,
        Code::KeyI => Key::I,
        Code::KeyJ => Key::J,
        Code::KeyK => Key::K,
        Code::KeyL => Key::L,
        Code::KeyM => Key::M,
        Code::KeyN => Key::N,
        Code::KeyO => Key::O,
        Code::KeyP => Key::P,
        Code::KeyQ => Key::Q,
        Code::KeyR => Key::R,
        Code::KeyS => Key::S,
        Code::KeyT => Key::T,
        Code::KeyU => Key::U,
        Code::KeyV => Key::V,
        Code::KeyW => Key::W,
        Code::KeyX => Key::X,
        Code::KeyY => Key::Y,
        Code::KeyZ => Key::Z,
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
        Code::Minus | Code::NumpadSubtract => Key::Minus,
        Code::Equal | Code::NumpadAdd => Key::Equal,
        Code::BracketLeft => Key::BracketLeft,
        Code::BracketRight => Key::BracketRight,
        Code::Comma => Key::Comma,
        Code::Period => Key::Period,
        Code::Slash => Key::Slash,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use ifpdf_view_commands::{Chord, Key, Mods, Platform, chord_text};
    use masonry::core::keyboard::{Code, Key as Logical, KeyState, NamedKey};
    use masonry::core::{KeyboardEvent, Modifiers, StyleSet};
    use masonry::parley::fontique::{Collection, CollectionOptions, SourceCache};
    use masonry::parley::{FontContext, LayoutContext, PositionedLayoutItem};
    use masonry::theme;

    use crate::widgets::elided::lay_text;

    /// a click in the Edit menu does in the field with the focus what the item's key does,
    /// and nothing where no field has it: the clipboard is not even read.
    #[test]
    fn an_item_of_the_edit_menu_in_a_field() {
        use super::{Edit, edit};
        use masonry::core::NewWidget;
        use masonry::theme::default_property_set;
        use masonry::widgets::TextArea;
        use masonry_testing::{TestHarness, TestHarnessParams};

        let field = NewWidget::new(TextArea::new_editable("abab"));
        let params = TestHarnessParams::default();
        let mut harness = TestHarness::create_with(default_property_set(), field, params);
        for item in [Edit::Cut, Edit::Copy, Edit::Paste, Edit::SelectAll] {
            let done = edit(harness.render_root(), item, || {
                panic!("the clipboard is read")
            });
            assert!(!done, "{item:?} with no focus");
        }
        harness.press_tab_key(false);
        let mut done = |item, pasted: &str| {
            assert!(edit(harness.render_root(), item, || Some(
                pasted.to_string()
            )));
            // Has the harness hear what the field put on the clipboard.
            harness.edit_root_widget(|_| ());
            let text = harness.root_widget().text().to_string();
            (text, harness.clipboard_contents())
        };
        let nothing = done(Edit::Copy, "");
        assert_eq!(nothing.0, "abab");
        done(Edit::SelectAll, "");
        assert_eq!(done(Edit::Copy, ""), ("abab".into(), "abab".into()));
        assert_eq!(done(Edit::Paste, "cd").0, "cd", "over the selection");
        done(Edit::SelectAll, "");
        assert_eq!(done(Edit::Cut, ""), (String::new(), "cd".into()));
    }

    /// which keys a text field does not get. Defects: a chord's letter typed, in
    /// another alphabet too; outside macOS the letter of a menu opened with Alt typed;
    /// select all, copy, cut or paste, a capital, or a character of AltGr or of a Mac's Option lost.
    #[test]
    fn a_chord_types_nothing() {
        let mac = cfg!(target_os = "macos");
        let (ctrl, meta) = (Modifiers::CONTROL, Modifiers::META);
        let (alt, shift) = (Modifiers::ALT, Modifiers::SHIFT);
        let primary = if mac { meta } else { ctrl };
        for (text, modifiers, nothing) in [
            ("z", ctrl, true),
            ("я", ctrl, true),
            ("Z", ctrl | shift, true),
            ("e", meta, true),
            ("a", primary, false),
            ("c", primary, false),
            ("v", primary, false),
            ("x", primary, false),
            ("z", Modifiers::empty(), false),
            ("Z", shift, false),
            ("ß", alt, !mac),
            ("ф", alt, !mac),
            ("e", ctrl | alt, mac),
        ] {
            let press = KeyboardEvent {
                key: Logical::Character(text.into()),
                modifiers,
                ..KeyboardEvent::default()
            };
            assert_eq!(super::types_nothing(&press), nothing, "{press:?}");
            let release = KeyboardEvent {
                state: KeyState::Up,
                ..press
            };
            assert!(!super::types_nothing(&release), "{release:?}");
        }
    }

    /// under a Russian layout the chords of a field reach the toolkit as the Latin
    /// letters, by the key's place; without Primary, and with AltGr, the key types; a Latin letter
    /// goes by itself wherever it is (Dvorak). Defect: a field where Primary with A, C, X or V does
    /// nothing, or AltGr's character lost.
    #[test]
    fn another_alphabets_chord_is_the_latin_one() {
        let mac = cfg!(target_os = "macos");
        let primary = if mac {
            Modifiers::META
        } else {
            Modifiers::CONTROL
        };
        let press = |text: &str, code, modifiers| KeyboardEvent {
            key: Logical::Character(text.into()),
            code,
            modifiers,
            ..KeyboardEvent::default()
        };
        for (text, code, letter) in [
            ("ф", Code::KeyA, "a"),
            ("с", Code::KeyC, "c"),
            ("ч", Code::KeyX, "x"),
            ("м", Code::KeyV, "v"),
        ] {
            let chord = press(text, code, primary);
            assert_eq!(super::latin(&chord), Some(letter), "{chord:?}");
            assert!(!super::types_nothing(&chord), "{chord:?}");
            for types in [Modifiers::empty(), Modifiers::CONTROL | Modifiers::ALT] {
                if mac && !types.is_empty() {
                    continue;
                }
                let typed = press(text, code, types);
                assert_eq!(super::latin(&typed), None, "{typed:?}");
                assert!(!super::types_nothing(&typed), "{typed:?}");
            }
        }
        let dot_on_v = press(".", Code::KeyV, primary);
        assert_eq!(super::latin(&dot_on_v), None);
        assert!(super::types_nothing(&dot_on_v));
        let v_elsewhere = press("v", Code::Period, primary);
        assert_eq!(super::latin(&v_elsewhere), None);
        assert_eq!(super::letter(&v_elsewhere), Some(Key::V));
    }

    /// a digit of the numpad is the top row's, with NumLock off it is no key of View's.
    /// Defect: a numpad's arrow that runs an ink's command.
    #[test]
    fn the_numpads_digits() {
        let mac = cfg!(target_os = "macos");
        let modifiers = if mac {
            Modifiers::META
        } else {
            Modifiers::CONTROL
        };
        let chord = |code, key| {
            let press = KeyboardEvent {
                key,
                code,
                modifiers,
                ..KeyboardEvent::default()
            };
            super::of(&press).map(|(chord, _)| chord)
        };
        let digit = chord(Code::Numpad0, Logical::Character("0".into()));
        assert_eq!(digit, Some(Chord::new(Mods::PRIMARY, Key::Digit0)));
        let home = chord(Code::Numpad7, Logical::Named(NamedKey::Home));
        assert_eq!(home, None);
    }

    /// every sign a key's or a chord's text can hold has a glyph in the font the windows
    /// draw their texts in. The program ships no font, its texts are in the system's: so the signs
    /// are those of the system the test runs on, and a letter is no sign.
    #[test]
    fn every_key_sign_has_a_glyph() {
        // As the toolkit makes a window's fonts, and its default style, every text's but its size.
        let mut font = FontContext {
            collection: Collection::new(CollectionOptions {
                system_fonts: true,
                ..CollectionOptions::default()
            }),
            source_cache: SourceCache::default(),
        };
        let mut styles = StyleSet::new(theme::TEXT_SIZE_NORMAL);
        theme::default_text_styles(&mut styles);
        let mods = Mods {
            primary: true,
            shift: true,
            alt: true,
            control: true,
        };
        let mut boxes = Vec::new();
        for key in Key::ALL {
            let text = chord_text(Chord::new(mods, key), Platform::current());
            for sign in text.chars().filter(|sign| !sign.is_ascii()) {
                let cx = &mut LayoutContext::new();
                let laid = lay_text(&mut font, cx, &styles, &sign.to_string(), None);
                let glyphs = (laid.lines().flat_map(|line| line.items()))
                    .filter_map(|item| match item {
                        PositionedLayoutItem::GlyphRun(run) => Some(run),
                        PositionedLayoutItem::InlineBox(_) => None,
                    })
                    .flat_map(|run| run.glyphs().map(|glyph| glyph.id).collect::<Vec<_>>());
                let glyphs: Vec<u32> = glyphs.collect();
                // Glyph 0 is the font's box for what it lacks.
                if glyphs.is_empty() || glyphs.contains(&0) {
                    boxes.push((key, sign));
                }
            }
        }
        assert_eq!(boxes, []);
    }
}
