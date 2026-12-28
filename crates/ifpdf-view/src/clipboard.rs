//! What a paste in the Report window takes of what the clipboard holds, the same on every system,
//! and the clipboard where View does it itself, under Wayland:
//! the keys by which a text field asks for it and what became of a
//! copy, judged by what the system told since. `platform::wayland` does the work and holds every
//! Wayland object. Elsewhere the toolkit's own clipboard serves the keys. On every system too: what
//! the clipboard holds and its text, for the menus of a text field, since the toolkit keeps
//! its clipboard to itself.

use ifpdf_view_commands::{Key, Platform};
use masonry::core::KeyboardEvent;

/// Whether the clipboard holds a text, by its types alone: what it holds is not read. On Linux it
/// always may: there the answer comes from another program, after a wait.
pub(crate) fn holds_text() -> bool {
    #[cfg(target_os = "macos")]
    return crate::platform::macos::holds_text();
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::System::DataExchange::IsClipboardFormatAvailable;
        use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
        #[allow(unsafe_code)]
        // SAFETY: a question by a number; it opens nothing and takes no pointer.
        unsafe {
            IsClipboardFormatAvailable(u32::from(CF_UNICODETEXT)) != 0
        }
    }
    #[cfg(target_os = "linux")]
    true
}

/// The text on the clipboard: on Windows and X11 by the crate the toolkit reads it with.
pub(crate) fn text() -> Option<String> {
    #[cfg(target_os = "macos")]
    return crate::platform::macos::clipboard();
    #[cfg(not(target_os = "macos"))]
    {
        use copypasta::{ClipboardContext, ClipboardProvider};
        let read = ClipboardContext::new().and_then(|mut clipboard| clipboard.get_contents());
        match read {
            Ok(text) => Some(text),
            Err(error) => {
                tracing::info!(%error, "no text on the clipboard");
                None
            }
        }
    }
}

/// What a key asks of the clipboard in a text field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    Copy,
    Cut,
    Paste,
}

#[cfg(target_os = "linux")]
impl Asked {
    /// What a pick of a menu asks, where it is of the clipboard.
    pub(crate) fn by(edit: crate::keys::Edit) -> Option<Asked> {
        use crate::keys::Edit;
        match edit {
            Edit::Cut => Some(Asked::Cut),
            Edit::Copy => Some(Asked::Copy),
            Edit::Paste => Some(Asked::Paste),
            _ => None,
        }
    }
}

/// What a key pressed with Ctrl asks, on macOS with ⌘, by [`crate::keys::letter`].
pub(crate) fn asked(event: &KeyboardEvent) -> Option<Asked> {
    if !crate::keys::mods(event.modifiers).primary {
        return None;
    }
    match crate::keys::letter(event, Platform::current())? {
        Key::C => Some(Asked::Copy),
        Key::X => Some(Asked::Cut),
        Key::V => Some(Asked::Paste),
        _ => None,
    }
}

/// What the clipboard holds, by its types alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Holds {
    pub(crate) text: bool,
    pub(crate) picture: bool,
    /// A copied file.
    pub(crate) file: bool,
}

/// Who asks for a paste in the Report window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asker {
    /// The key, and Paste of the Edit menu and of a text field's own.
    Key,
    /// The button Paste Picture: the command `report.paste`.
    Button,
}

/// What a paste in the Report window takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Takes {
    /// The text, into the field with the focus.
    Text,
    /// The picture, into the report.
    Picture,
    /// Nothing, and the person is told of Add Pictures….
    File,
    Nothing,
}

/// What a paste takes of what the clipboard `holds`:
/// a text goes before a picture beside it, but for the button, which asks for a picture
/// alone.
pub(crate) fn takes(holds: Holds, asker: Asker) -> Takes {
    if holds.text && asker == Asker::Key {
        Takes::Text
    } else if holds.picture {
        Takes::Picture
    } else if holds.file {
        Takes::File
    } else {
        Takes::Nothing
    }
}

/// What the system told since the newest copy was given to it.
#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Seen {
    /// A text is on the clipboard: a new one was set while the keyboard is with View.
    Selection,
    /// Another program, or View's own paste, asked for the copied text.
    Send,
    /// The copied text was given up by the system.
    End,
    /// The keyboard is not with View, or went for a while: the system tells it nothing then.
    Left,
}

/// What became of a copy.
#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Became {
    /// It stands on the clipboard, or stood there: nothing is said.
    Copied,
    /// The system did not take it: the person is told.
    NotCopied,
    /// Nobody can know: nothing is said.
    Unknown,
}

/// What became of a copy by what was `seen` since, in any order; `waited`: its second has passed.
/// `None`: too early to say. A clipboard keeper may read the text and take the clipboard over at
/// once, so an end after a selection or a reading is no refusal.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn became(seen: &[Seen], waited: bool) -> Option<Became> {
    if seen.contains(&Seen::Selection) || seen.contains(&Seen::Send) {
        Some(Became::Copied)
    } else if seen.contains(&Seen::End) {
        Some(Became::NotCopied)
    } else if !waited {
        None
    } else if seen.contains(&Seen::Left) {
        Some(Became::Unknown)
    } else {
        Some(Became::NotCopied)
    }
}

#[cfg(test)]
mod tests {
    use masonry::core::keyboard::{Code, Key, KeyState};
    use masonry::core::{KeyboardEvent, Modifiers, NewWidget, TextEvent};
    use masonry::theme::default_property_set;
    use masonry_testing::{TestHarness, TestHarnessParams};

    use super::{Asked, Asker, Became, Holds, Seen, Takes, asked, became, takes};
    use crate::widgets::text_edit::TextEdit;

    /// Copy, Cut and Paste go by the character, and by the key's place where the character is
    /// outside ASCII; never without Ctrl, on macOS ⌘, and never by the place of a key that gives an
    /// ASCII sign.
    #[test]
    fn the_keys_of_the_clipboard() {
        let primary = match cfg!(target_os = "macos") {
            true => Modifiers::META,
            false => Modifiers::CONTROL,
        };
        for (character, code, modifiers, wanted) in [
            ("c", Code::KeyC, primary, Some(Asked::Copy)),
            ("X", Code::KeyX, primary, Some(Asked::Cut)),
            ("v", Code::KeyV, primary, Some(Asked::Paste)),
            ("с", Code::KeyC, primary, Some(Asked::Copy)),
            (".", Code::KeyV, primary, None),
            ("c", Code::KeyC, Modifiers::empty(), None),
        ] {
            let event = KeyboardEvent {
                state: KeyState::Down,
                key: Key::Character(character.into()),
                code,
                modifiers,
                ..KeyboardEvent::default()
            };
            assert_eq!(asked(&event), wanted, "{character:?} on {code:?}");
        }
    }

    /// A text goes before a picture beside it for the key, never for the button; a copied file with
    /// no picture is told, and with nothing to take the key's paste goes on.
    #[test]
    fn what_a_paste_in_the_report_takes() {
        for (text, picture, file, key, button) in [
            (true, false, false, Takes::Text, Takes::Nothing),
            (true, true, false, Takes::Text, Takes::Picture),
            (true, false, true, Takes::Text, Takes::File),
            (true, true, true, Takes::Text, Takes::Picture),
            (false, true, false, Takes::Picture, Takes::Picture),
            (false, true, true, Takes::Picture, Takes::Picture),
            (false, false, true, Takes::File, Takes::File),
            (false, false, false, Takes::Nothing, Takes::Nothing),
        ] {
            let holds = Holds {
                text,
                picture,
                file,
            };
            assert_eq!(takes(holds, Asker::Key), key, "{holds:?}, the key");
            assert_eq!(takes(holds, Asker::Button), button, "{holds:?}, the button");
        }
    }

    /// The selection comes out of a field, which keeps its text and its selection; without one
    /// nothing comes out; an empty paste, Cut's second half, deletes the selection.
    #[test]
    fn the_selection_of_a_field() {
        let field = NewWidget::new(TextEdit::new("abab"));
        let params = TestHarnessParams::default();
        let mut harness = TestHarness::create_with(default_property_set(), field, params);
        harness.press_tab_key(false);
        let copied =
            |harness: &TestHarness<TextEdit>| harness.root_widget().selected().map(str::to_string);
        let text = |harness: &TestHarness<TextEdit>| harness.root_widget().text();
        assert_eq!(copied(&harness), None);
        harness.edit_root_widget(|mut root| TextEdit::select_byte_range(&mut root, 1, 3));
        assert_eq!(copied(&harness).as_deref(), Some("ba"));
        assert_eq!(text(&harness), "abab");
        assert_eq!(copied(&harness).as_deref(), Some("ba"), "still selected");
        harness.process_text_event(TextEvent::ClipboardPaste(String::new()));
        assert_eq!(text(&harness), "ab");
        assert_eq!(copied(&harness), None);
    }

    /// A copy is told as failed only when the system gave it up unread and unset, or stayed
    /// silent for the whole second with the keyboard in View: never after a clipboard keeper took
    /// it over, nor after a quick switch to another window.
    #[test]
    fn what_became_of_a_copy() {
        for (seen, became_after) in [
            (vec![Seen::Selection, Seen::End], Became::Copied),
            (vec![Seen::Send, Seen::End], Became::Copied),
            (vec![Seen::End], Became::NotCopied),
            (vec![], Became::NotCopied),
            (vec![Seen::Left], Became::Unknown),
        ] {
            assert_eq!(became(&seen, true), Some(became_after), "{seen:?}");
        }
    }
}
