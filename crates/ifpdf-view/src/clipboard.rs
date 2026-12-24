//! The clipboard where View does it itself, under Wayland: the keys
//! by which a text field asks for it, the field's selection, and what became of a copy, judged by
//! what the system told since. `platform::wayland` does the work and holds every Wayland object.
//! Elsewhere the toolkit's own clipboard serves, so outside the tests this module is Linux's alone.

use std::cell::RefCell;
use std::mem::swap;
use std::rc::Rc;
use std::sync::Arc;

use ifpdf_view_commands::Key;
use masonry::app::{RenderRoot, RenderRootOptions, RenderRootSignal, WindowSizePolicy};
use masonry::core::keyboard::{Code, Key as Logical, KeyState};
use masonry::core::{DefaultProperties, KeyboardEvent, Modifiers, NewWidget, TextEvent};
use masonry::dpi::PhysicalSize;
use masonry::widgets::TextArea;

/// What a key asks of the clipboard in a text field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    Copy,
    Cut,
    Paste,
}

/// What a key pressed with Ctrl asks: by the character C, X or V in either case and, where the
/// layout gives a character outside ASCII, by the key at that place, so a chord is the same under
/// a Russian layout; the toolkit goes by the character alone. An ASCII character counts as itself:
/// a layout may have a full stop on the key V.
pub(crate) fn asked(event: &KeyboardEvent) -> Option<Asked> {
    if event.state != KeyState::Down || !event.modifiers.ctrl() {
        return None;
    }
    let Logical::Character(text) = &event.key else {
        return None;
    };
    if !text.is_ascii() {
        return match crate::keys::of(event)?.1.key {
            Key::C => Some(Asked::Copy),
            Key::X => Some(Asked::Cut),
            Key::V => Some(Asked::Paste),
            _ => None,
        };
    }
    match text.to_ascii_lowercase().as_str() {
        "c" => Some(Asked::Copy),
        "x" => Some(Asked::Cut),
        "v" => Some(Asked::Paste),
        _ => None,
    }
}

/// The text selected in a field; `None` with no selection. The toolkit gives it to its own copy
/// alone, so the field is lent for a moment to a tree of ours that gets the key of Copy and hears
/// what the toolkit would put on the clipboard; the field comes back as it was.
pub(crate) fn selected(field: &mut TextArea<true>) -> Option<String> {
    let copied = Rc::new(RefCell::new(None));
    let sink = {
        let copied = Rc::clone(&copied);
        move |signal| {
            if let RenderRootSignal::ClipboardStore(text) = signal {
                *copied.borrow_mut() = Some(text);
            }
        }
    };
    let mut root = RenderRoot::new(
        NewWidget::new(TextArea::<true>::new("")),
        sink,
        RenderRootOptions {
            default_properties: Arc::new(DefaultProperties::new()),
            use_system_fonts: false,
            size_policy: WindowSizePolicy::User,
            size: PhysicalSize::new(1, 1),
            scale_factor: 1.0,
            test_font: None,
        },
    );
    let lent = root.get_subwindow_root(0).id();
    root.focus_on(Some(lent));
    let mut exchange = |root: &mut RenderRoot| {
        root.edit_widget(lent, |mut widget| {
            if let Some(widget) = widget.try_downcast::<TextArea<true>>() {
                swap(field, widget.widget);
            }
        });
    };
    exchange(&mut root);
    let _ = root.handle_text_event(TextEvent::Keyboard(KeyboardEvent {
        state: KeyState::Down,
        key: Logical::Character("c".into()),
        code: Code::KeyC,
        modifiers: if cfg!(target_os = "macos") {
            Modifiers::META
        } else {
            Modifiers::CONTROL
        },
        ..KeyboardEvent::default()
    }));
    exchange(&mut root);
    copied.take()
}

/// What the system told since the newest copy was given to it.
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
    use masonry::widgets::TextArea;
    use masonry_testing::{TestHarness, TestHarnessParams};

    use super::{Asked, Became, Seen, asked, became, selected};

    /// Copy, Cut and Paste go by the character, and by the key's place where the character is
    /// outside ASCII; never without Ctrl, and never by the place of a key that gives an ASCII sign.
    #[test]
    fn the_keys_of_the_clipboard() {
        for (character, code, modifiers, wanted) in [
            ("c", Code::KeyC, Modifiers::CONTROL, Some(Asked::Copy)),
            ("X", Code::KeyX, Modifiers::CONTROL, Some(Asked::Cut)),
            ("v", Code::KeyV, Modifiers::CONTROL, Some(Asked::Paste)),
            ("с", Code::KeyC, Modifiers::CONTROL, Some(Asked::Copy)),
            (".", Code::KeyV, Modifiers::CONTROL, None),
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

    /// The selection comes out of a field, which keeps its text and its selection; without one
    /// nothing comes out; an empty paste, Cut's second half, deletes the selection.
    #[test]
    fn the_selection_of_a_field() {
        let field = NewWidget::new(TextArea::new_editable("abab"));
        let params = TestHarnessParams::default();
        let mut harness = TestHarness::create_with(default_property_set(), field, params);
        harness.press_tab_key(false);
        let copied = |harness: &mut TestHarness<TextArea<true>>| {
            harness.edit_root_widget(|root| selected(root.widget))
        };
        let text = |harness: &TestHarness<TextArea<true>>| harness.root_widget().text().to_string();
        assert_eq!(copied(&mut harness), None);
        harness.edit_root_widget(|mut root| TextArea::select_byte_range(&mut root, 1, 3));
        assert_eq!(copied(&mut harness).as_deref(), Some("ba"));
        assert_eq!(text(&harness), "abab");
        assert_eq!(
            copied(&mut harness).as_deref(),
            Some("ba"),
            "still selected"
        );
        harness.process_text_event(TextEvent::ClipboardPaste(String::new()));
        assert_eq!(text(&harness), "ab");
        assert_eq!(copied(&mut harness), None);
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
