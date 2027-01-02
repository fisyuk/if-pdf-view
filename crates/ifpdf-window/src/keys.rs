//! The keys of a window before its widgets and beside them: who has them, what a text does not get, the
//! menus they open. An event as a chord is of [`crate::key_events`].

use ifpdf_view_commands::{Chord, Invocation, Key, Layout, Mods, Platform};
use masonry::app::{RenderRoot, RenderRootSignal};
use masonry::core::keyboard::{Code, Key as Logical, KeyState, NamedKey};
use masonry::core::{ErasedAction, KeyboardEvent, Modifiers, TextEvent, WidgetId};
use masonry::kurbo::Point;

use crate::content::run_of;
use crate::frame::TOOLBAR_ROW;
use crate::help_window::Sheet;
pub(crate) use crate::key_events::*;
use crate::view::Tree;
use crate::widgets::list_row::ListRow;
use crate::widgets::menu_bar::Picked;
use crate::widgets::picker::Picker;
use crate::widgets::text_edit::{Borrower, MenuAsked, TextEdit};
use crate::widgets::tool_menu::{Shown, ToolMenu};
use crate::widgets::toolbar::Toolbar;

/// What a key of the window becomes before anything sees it ([`Presses::own`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OwnKey {
    /// The key by the sign it types, named by that sign's place on the US layout.
    pub(crate) code: Code,
    /// The character of a dead key pressed as a chord: it composes nothing then.
    pub(crate) sign: Option<char>,
}

/// The keys Enter and Space pressed in a window since it got the focus. The toolkit's button acts on
/// their release alone, and a file dialog that closes on the press leaves the release to the window
/// under it.
#[derive(Default)]
pub(crate) struct Presses {
    seen: Vec<Code>,
    /// Those down as the focus came ([`Presses::held`]).
    before: Vec<Logical>,
    /// The keys a layout moves that are down, by their places, and what each became at its press.
    turned: Vec<(Code, Code)>,
}

impl Presses {
    /// The key of `event` by `layout`. What a press became its repeats and its
    /// release are too, whatever is held or in effect by then.
    pub(crate) fn own(&mut self, event: &KeyboardEvent, layout: &Layout) -> OwnKey {
        let held = mods(event.modifiers);
        let down = event.state == KeyState::Down;
        let place = PLACES.iter().find(|(_, _, code)| *code == event.code);
        let Some((place, _, code)) = place else {
            let code = event.code;
            return OwnKey { code, sign: None };
        };
        let at = self.turned.iter().position(|(from, _)| from == code);
        let before = at.map(|at| self.turned.swap_remove(at).1);
        let now = || {
            let chord = layout.key(Chord::new(held, *place));
            let own = PLACES.iter().find(|(key, _, _)| *key == chord.key);
            own.map_or(*code, |(_, _, own)| *own)
        };
        let own = (before.filter(|_| event.repeat || !down)).unwrap_or_else(now);
        if down {
            self.turned.push((*code, own));
        }
        let chord = down && (held.primary || held.control) && !alt_gr(event.modifiers);
        let dead = chord && !matches!(event.key, Logical::Character(_));
        let key = PLACES.iter().find(|(_, _, code)| *code == own);
        let sign =
            (key.filter(|_| dead)).and_then(|(key, _, _)| layout.sign(Chord::new(held, *key)));
        OwnKey { code: own, sign }
    }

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

    /// The press of `event` ([`presses`]) went to who acts on it ([`at_press`]): it is over with that,
    /// and its release reaches nobody, wherever the focus is by then.
    pub(crate) fn over(&mut self, event: &KeyboardEvent) {
        self.seen.retain(|code| *code != event.code);
    }
}

/// Whether the key is a press of Enter or Space, not a repeat of one.
pub(crate) fn presses(event: &KeyboardEvent) -> bool {
    event.state == KeyState::Down && !event.repeat && acts(event)
}

/// Whether who has the keys acts at the press ([`presses`]), and not at the release as a button and a
/// row do: a text field, and a menu, which gives the focus back to its row at once; at Enter alone the
/// color picker, which does so too.
pub(crate) fn at_press(tree: &impl Tree) -> AtPress {
    let menu = |widget: masonry::core::WidgetRef<'_, dyn masonry::core::Widget>| {
        let menu = widget.downcast::<ToolMenu>().map(|_| AtPress::Both);
        menu.or_else(|| widget.downcast::<Picker>().map(|_| AtPress::Enter))
    };
    if in_text(tree) {
        return AtPress::Both;
    }
    let found = tree.focused().and_then(|id| tree.look(id, menu).flatten());
    found.unwrap_or_default()
}

/// Which of Enter and Space acts at its press where the focus is ([`at_press`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum AtPress {
    #[default]
    None,
    Enter,
    Both,
}

impl AtPress {
    /// Whether `event` is the press ([`presses`]) of such a key.
    pub(crate) fn takes(self, event: &KeyboardEvent) -> bool {
        let one = match self {
            AtPress::None => false,
            AtPress::Enter => event.key == Logical::Named(NamedKey::Enter),
            AtPress::Both => true,
        };
        one && presses(event)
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
/// chord, and the text would type the character, in any alphabet. Not select all, copy, cut, paste,
/// undo and redo with Primary ([`letter`]), on which the text acts; not Ctrl with Alt
/// outside macOS: that is AltGr, which types. Outside macOS Alt alone too: a character with it is a
/// menu's access key, which on Windows the system acts on besides and on Linux the bar of
/// the window, where winit does not name AltGr so.
pub(crate) fn types_nothing(event: &KeyboardEvent, platform: Platform) -> bool {
    if !matches!(event.key, Logical::Character(_)) {
        return false;
    }
    let held = event.modifiers;
    let access = !cfg!(target_os = "macos") && held.alt();
    if event.state != KeyState::Down || !(held.ctrl() || held.meta() || access) {
        return false;
    }
    let edits = mods(held).primary && letter(event, platform).is_some();
    !alt_gr(held) && !edits
}

fn alt_gr(held: Modifiers) -> bool {
    !cfg!(target_os = "macos") && held.ctrl() && held.alt()
}

/// The letters of select all, copy, cut, paste and undo, with Shift redo, the only ones a text acts on;
/// and Windows' other one of redo.
const EDITING: [(&str, Key); 5] = [
    ("a", Key::A),
    ("c", Key::C),
    ("v", Key::V),
    ("x", Key::X),
    ("z", Key::Z),
];
const REDOES: (&str, Key) = ("y", Key::Y);

fn editing(platform: Platform) -> impl Iterator<Item = (&'static str, Key)> {
    let redoes = (platform == Platform::Windows).then_some(REDOES);
    EDITING.into_iter().chain(redoes)
}

/// Which of the letters a text acts on ([`editing`]) a key press is, whatever is held with it: by the
/// character in either case and, where the layout gives a character outside ASCII, by the key at that
/// place, so a chord is the same under a Russian layout; the text goes by the character alone. An
/// ASCII character counts as itself: a layout may have a full stop on the key V.
pub(crate) fn letter(event: &KeyboardEvent, platform: Platform) -> Option<Key> {
    if event.state != KeyState::Down {
        return None;
    }
    let Logical::Character(text) = &event.key else {
        return None;
    };
    let by_place = if text.is_ascii() { None } else { key(event) };
    let mut found = editing(platform).filter(|(letter, key)| match by_place {
        Some(place) => *key == place,
        None => text.eq_ignore_ascii_case(letter),
    });
    found.next().map(|(_, key)| key)
}

/// The Latin letter the text is to see in place of the layout's character, for [`letter`] under a
/// layout of another alphabet with Primary held: the key then does what it does under a Latin one.
/// None where the character already is that letter, and under AltGr, which types.
pub(crate) fn latin(event: &KeyboardEvent, platform: Platform) -> Option<&'static str> {
    let Logical::Character(text) = &event.key else {
        return None;
    };
    let held = event.modifiers;
    if text.is_ascii() || !mods(held).primary || alt_gr(held) {
        return None;
    }
    let found = letter(event, platform)?;
    let found = editing(platform).find(|(_, key)| *key == found);
    found.map(|(letter, _)| letter)
}

/// The text field of the window that has the focus, in any window, whoever has its keys now.
pub(crate) fn focused_text(tree: &impl Tree) -> Option<WidgetId> {
    let id = tree.focused()?;
    let text = tree.look(id, |widget| widget.downcast::<TextEdit>().is_some());
    text.filter(|text| *text).map(|_| id)
}

/// Whether the keys of the window go to a text field: one has the focus and has not lent them
/// ([`lent`]).
pub(crate) fn in_text(tree: &impl Tree) -> bool {
    focused_text(tree).is_some() && lent(tree).is_none()
}

/// Who has the keys that the text field with the focus has lent: its own menu, or the bar of the
/// window.
pub(crate) fn lent(tree: &impl Tree) -> Option<Borrower> {
    let id = tree.focused()?;
    let text = |widget: masonry::core::WidgetRef<'_, dyn masonry::core::Widget>| {
        widget
            .downcast::<TextEdit>()
            .and_then(|text| text.inner().lent())
    };
    let page = || page_menu(tree).map(|_| Borrower::Menu(id));
    tree.look(id, text).flatten().or_else(page)
}

/// The help page whose menu has the focus.
fn page_menu(tree: &impl Tree) -> Option<WidgetId> {
    let menu = |widget: masonry::core::WidgetRef<'_, dyn masonry::core::Widget>| {
        widget
            .downcast::<ToolMenu>()
            .and_then(|menu| menu.inner().page())
    };
    tree.look(tree.focused()?, menu).flatten()
}

/// Closes the menu that has the keys of the text field with the focus or of the help page, if one has:
/// they are the text's again.
pub(crate) fn take_back(tree: &mut impl Tree) {
    if let Some(id) = focused_text(tree) {
        tree.edit_id(id, |mut text| TextEdit::take_back(&mut text.downcast()));
    } else if let Some(page) = page_menu(tree) {
        tree.edit_id(page, |mut page| {
            Sheet::menu_over(&mut page.downcast(), None);
        });
    }
}

/// Whether a key press is the one that opens a menu of what has the focus: Shift+F10 or the
/// context menu key; none on macOS, whose own is [`asks_menu_by_return`].
#[cfg(any(not(target_os = "macos"), test, feature = "testing"))]
pub(crate) fn asks_menu(event: &KeyboardEvent, platform: Platform) -> bool {
    let Logical::Named(key) = &event.key else {
        return false;
    };
    let mods = match key {
        NamedKey::F10 => Mods::SHIFT,
        NamedKey::ContextMenu => Mods::NONE,
        _ => return false,
    };
    let down = event.state == KeyState::Down && !event.repeat;
    platform != Platform::MacOs && down && self::mods(event.modifiers) == mods
}

/// The same press on macOS: Control+Return, where the system has no hotkey of its own for the
/// menu. From macOS 15 on it has one, `hotkey`, which the person may change, and it sends the view a
/// message in place of the key (`platform::macos`).
#[cfg(any(target_os = "macos", test))]
pub(crate) fn asks_menu_by_return(event: &KeyboardEvent, hotkey: bool) -> bool {
    let down = event.state == KeyState::Down && !event.repeat;
    let key = event.key == Logical::Named(NamedKey::Enter);
    !hotkey && down && key && held(event) == Modifiers::CONTROL
}

/// The modifiers held at a press, without the locks: as the keyboard has them, whatever system the
/// program is made for.
#[cfg(any(target_os = "macos", test))]
fn held(event: &KeyboardEvent) -> Modifiers {
    event.modifiers & (Modifiers::CONTROL | Modifiers::ALT | Modifiers::SHIFT | Modifiers::META)
}

/// What the menu key found in a window ([`menu_key`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuKey {
    /// A text, the help page, a row or the toolbar has asked for its menu; a row that has none asks in
    /// vain.
    Opened,
    /// Nothing has the focus: the page has the keys, and the tool is to be asked.
    Nothing,
    /// A menu, a list, the picker or a control without a menu has the keys: the key does nothing.
    Spent,
}

/// The menu key was pressed ([`asks_menu`]): asks for the menu of the text field with the focus or of
/// the help page ([`TextMenu::Asked`]), else of the button of the toolbar with the focus
/// ([`Toolbar::ask_menu`]) or of the row with it, brought into view first ([`ListRow::ask_menu`]).
pub(crate) fn menu_key(root: &mut RenderRoot) -> MenuKey {
    if lent(root).is_some() {
        return MenuKey::Spent;
    }
    if let Some(id) = focused_text(root) {
        root.edit_widget(id, |mut text| TextEdit::ask_menu(&mut text.downcast()));
        return MenuKey::Opened;
    }
    if crate::help_window::ask_menu(root) {
        return MenuKey::Opened;
    }
    // An open menu, a field's open list and the picker hold the focus themselves.
    let Some(id) = root.focused() else {
        return MenuKey::Nothing;
    };
    let toolbar = root.get_widget_with_tag(TOOLBAR_ROW);
    let button = toolbar.and_then(|toolbar| {
        let mut children = toolbar.children().into_iter();
        let button = children.find_map(|child| child.find_widget_by_id(id))?;
        let button = button.ctx();
        Some((button.window_transform()).transform_rect_bbox(button.border_box()))
    });
    if let Some(at) = button {
        root.edit_widget_with_tag(TOOLBAR_ROW, |mut toolbar| {
            Toolbar::ask_menu(&mut toolbar, id, at);
        });
        return MenuKey::Opened;
    }
    if root.look(id, |widget| widget.downcast::<ListRow>().is_some()) != Some(true) {
        return MenuKey::Spent;
    }
    crate::frame::Focus::show_widget(root, id);
    root.edit_widget(id, |mut row| ListRow::ask_menu(&mut row.downcast()));
    MenuKey::Opened
}

/// What a menu asks of the text field with the focus: the field's own and the Edit menu, which on
/// macOS asks it of the help page too. Undo and Redo are in the menu of macOS
/// and, where the program has the two, of every system: where no text has the focus they are its
/// commands ([`Shell::undo`](crate::shell::Shell::undo)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edit {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

/// What a menu drawn by View and the bar of Windows have, by the names their rows carry.
const PICKS: [(Edit, &str); 6] = [
    (Edit::Undo, "text.undo"),
    (Edit::Redo, "text.redo"),
    (Edit::Cut, "text.cut"),
    (Edit::Copy, "text.copy"),
    (Edit::Paste, "text.paste"),
    (Edit::SelectAll, "text.select-all"),
];

impl Edit {
    /// What a row of a menu carries for it. No command of the registry: it acts on a field's text, not
    /// on the document or the application, as the system's items of macOS do.
    pub(crate) fn run(self) -> Invocation {
        let own = PICKS.iter().find(|(edit, _)| *edit == self);
        Invocation::bare(own.map_or("", |(_, name)| name))
    }

    /// The one a picked row carries ([`Edit::run`]); none for a command. Asked before a pick goes to the
    /// shell, which knows none of them.
    pub(crate) fn of(run: &Invocation) -> Option<Edit> {
        let own = PICKS.iter().find(|(_, name)| *name == run.id);
        own.map(|(edit, _)| *edit)
    }
}

/// What the menu of a text field or of the help page tells the window, in any kind of window.
pub(crate) enum TextMenu {
    /// The menu is to open at this point of the window ([`MenuAsked`]).
    Asked(Point),
    /// The help page's is in the window and is to have the focus ([`Shown`]).
    Shown,
    /// A row was picked, of the field's menu or of a bar drawn by View.
    Picked(Edit),
}

impl TextMenu {
    /// The one `action` is; none for an action of the window's own widgets, a command picked in the bar
    /// with them.
    pub(crate) fn of(action: &ErasedAction) -> Option<TextMenu> {
        if let Some(MenuAsked(at)) = action.downcast_ref::<MenuAsked>() {
            return Some(TextMenu::Asked(*at));
        }
        if action.is::<Shown>() {
            return Some(TextMenu::Shown);
        }
        let picked = action.downcast_ref::<Picked>()?;
        Edit::of(run_of(&picked.0)?).map(TextMenu::Picked)
    }
}

/// Does `edit` in the window's text field with the focus, by the event the toolkit makes of the
/// item's key; `pasted` reads the clipboard. With no such field Copy and Select All are the help
/// page's, by the function of their keys. `false`: neither. The menu that had the field's keys is
/// closed by then ([`take_back`]).
pub(crate) fn edit(
    root: &mut RenderRoot,
    edit: Edit,
    pasted: impl FnOnce() -> Option<String>,
) -> bool {
    let [_, page] = crate::help_window::edits(root);
    let page = page && matches!(edit, Edit::Copy | Edit::SelectAll);
    if !page && focused_text(root).is_none() {
        return false;
    }
    let held = Modifiers::empty();
    let (letter, code, held) = match edit {
        Edit::Undo => ("z", Code::KeyZ, held),
        Edit::Redo => ("z", Code::KeyZ, Modifiers::SHIFT),
        Edit::Cut => ("x", Code::KeyX, held),
        Edit::Copy => ("c", Code::KeyC, held),
        Edit::SelectAll => ("a", Code::KeyA, held),
        Edit::Paste => {
            if let Some(text) = pasted() {
                root.handle_text_event(TextEvent::ClipboardPaste(text));
            }
            return true;
        }
    };
    let event = KeyboardEvent {
        state: KeyState::Down,
        key: Logical::Character(letter.into()),
        code,
        modifiers: if cfg!(target_os = "macos") {
            held | Modifiers::META
        } else {
            held | Modifiers::CONTROL
        },
        ..KeyboardEvent::default()
    };
    if page {
        let own = crate::help_window::key(root, &event);
        if let Some(text) = own.and_then(|own| own.copy) {
            root.emit_signal(RenderRootSignal::ClipboardStore(text));
        }
    } else {
        root.handle_text_event(TextEvent::Keyboard(event));
    }
    true
}

/// Whether the text with the focus has something to take back and something to bring again: what
/// Undo and Redo of the Edit menu ask. None of either where no text has the keys.
pub(crate) fn undoes(tree: &impl Tree) -> [bool; 2] {
    let text = tree.focused().and_then(|id| {
        tree.look(id, |widget| {
            widget
                .downcast::<TextEdit>()
                .map(|text| text.inner().undoes())
        })
    });
    text.flatten().unwrap_or_default()
}

/// Whether a chord is the key that opens a field's list, Alt+Down: the toolkits' and the systems' usual one ([W3C, ARIA
/// Authoring Practices, Combobox](https://www.w3.org/WAI/ARIA/apg/patterns/combobox/)).
pub(crate) fn opens_list(chord: Chord) -> bool {
    let alt = Mods {
        alt: true,
        ..Mods::NONE
    };
    chord == Chord::new(alt, Key::Down)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ifpdf_view_commands::{Chord, Key, Layout, Mods, Platform, Session};
    use masonry::core::keyboard::{Code, Key as Logical, KeyState, NamedKey};
    use masonry::core::{KeyboardEvent, Modifiers, StyleSet};
    use masonry::parley::fontique::{Collection, CollectionOptions, SourceCache};
    use masonry::parley::{FontContext, LayoutContext, PositionedLayoutItem};
    use masonry::theme;

    use crate::testing::{DVORAK, FRENCH, GERMAN, TURKISH, layout_of};
    use crate::widgets::elided::lay_text;

    /// a click in the Edit menu does in the field with the focus what the item's key does,
    /// and nothing where no field has it: the clipboard is not even read.
    #[test]
    fn an_item_of_the_edit_menu_in_a_field() {
        use super::{Edit, edit};
        use crate::testing::default_property_set;
        use crate::widgets::text_edit::TextEdit;
        use masonry::core::NewWidget;
        use masonry_testing::{TestHarness, TestHarnessParams};

        let field = NewWidget::new(TextEdit::new("abab"));
        let params = TestHarnessParams::default();
        let mut harness = TestHarness::create_with(default_property_set(), field, params);
        let items = [Edit::Undo, Edit::Redo, Edit::Cut, Edit::Copy, Edit::Paste];
        for item in items.into_iter().chain([Edit::SelectAll]) {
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
            let text = harness.root_widget().text();
            (text, harness.clipboard_contents())
        };
        let nothing = done(Edit::Copy, "");
        assert_eq!(nothing.0, "abab");
        done(Edit::SelectAll, "");
        assert_eq!(done(Edit::Copy, ""), ("abab".into(), "abab".into()));
        assert_eq!(done(Edit::Paste, "cd").0, "cd", "over the selection");
        done(Edit::SelectAll, "");
        assert_eq!(done(Edit::Cut, ""), (String::new(), "cd".into()));
        // The menu's two items: the text as before the cut, then as after it.
        assert_eq!(done(Edit::Undo, "").0, "cd");
        assert_eq!(done(Edit::Redo, "").0, "");
    }

    /// The menu of the right button in a box: the press on the selection keeps it, elsewhere it
    /// moves the caret, on the padding too; whatever closes the menu, the text, its selection and the focus
    /// stand, and the menu is gone. What an input method tells of a focus just given closes nothing.
    #[test]
    fn the_menu_of_a_text_in_a_box() {
        use ifpdf_ui::testing::rect_in;
        use masonry::core::{
            Ime, NewWidget, PointerButton, PointerButtonEvent, PointerEvent, PointerState,
            TextEvent,
        };
        use masonry::dpi::PhysicalPosition;
        use masonry::kurbo::Point;
        use masonry_testing::{PRIMARY_MOUSE, TestHarness, TestHarnessParams};

        use super::{Edit, TextMenu, edit};
        use crate::widgets::text_edit::{Borrower, TextBox, TextEdit};
        use crate::widgets::tool_menu::ToolMenu;

        type Lines = Vec<(String, bool)>;
        type Bench = TestHarness<TextBox>;
        // A key by its place alone: a menu asks for no more.
        let key = |harness: &mut Bench, code: Code| {
            let event = KeyboardEvent {
                code,
                ..KeyboardEvent::default()
            };
            harness.process_text_event(TextEvent::Keyboard(event));
        };
        let clicked = |harness: &mut Bench, at: Point, button: PointerButton, count: u8| {
            let state = PointerState {
                position: PhysicalPosition::new(at.x, at.y),
                count,
                ..PointerState::default()
            };
            let event = PointerButtonEvent {
                pointer: PRIMARY_MOUSE,
                button: Some(button),
                state,
            };
            harness.process_pointer_event(PointerEvent::Down(event.clone()));
            harness.process_pointer_event(PointerEvent::Up(event));
        };
        let (shell, _) = crate::menu::tests::shell();
        let field = TextBox::new(NewWidget::new(TextEdit::new("ab дом"))).boxed();
        // Room for a press outside the menu.
        let params = TestHarnessParams::size_and_padding((400, 300), 4);
        let mut harness =
            TestHarness::create_with(crate::testing::default_property_set(), field, params);
        let id = harness.root_widget().children()[0].id();
        let text = harness.make_dyn_tag_for_widget(id);
        harness.focus_on(text);
        assert!(harness.render_root().focus_on(None));
        let open = |harness: &Bench| -> Option<Lines> {
            let text = harness.get_widget(text);
            let lent = text.downcast::<TextEdit>().expect("our text").lent()?;
            let Borrower::Menu(menu) = lent else {
                panic!("{lent:?}");
            };
            let menu = harness.get_widget_with_id(menu);
            let menu = menu.downcast::<ToolMenu>().expect("the menu");
            let lines = menu.inner().lines().into_iter();
            Some(lines.map(|(title, on)| (title.to_string(), on)).collect())
        };
        // The right button at a point, and what the window does of it.
        let right = |harness: &mut Bench, at: Point| {
            clicked(harness, at, PointerButton::Secondary, 1);
            while let Some((action, widget)) = harness.pop_action_erased() {
                if let Some(TextMenu::Asked(at)) = TextMenu::of(&action) {
                    let root = harness.render_root();
                    crate::menu::open_on_text(root, (widget, at), true, &shell, Platform::Linux);
                }
            }
            // The harness hears what the root asks for: the subwindow, below a copy.
            harness.edit_root_widget(|_| {});
        };
        let now = |harness: &Bench| {
            let text = harness.get_widget(text);
            let text = text.downcast::<TextEdit>().expect("our text");
            let focused = harness.focused_widget_id() == Some(text.id());
            ((text.text(), text.at()), focused)
        };
        let lines = |lit: [bool; 4]| -> Option<Lines> {
            let titles = ["Cut", "Copy", "Paste", "Select All"].map(str::to_string);
            Some(titles.into_iter().zip(lit).collect())
        };
        let box_id = harness.root_id();
        let whole = rect_in(&harness, box_id);
        let word = Point::new(40.0, 14.0);

        // On the padding, the field without the focus: the caret at the nearest point of the text.
        let padding = Point::new(whole.x0 + 1.0, whole.y0 + 1.0);
        assert!(!rect_in(&harness, id).contains(padding));
        right(&mut harness, padding);
        assert_eq!(open(&harness), lines([false, false, true, true]));
        assert!(now(&harness).1, "the focus in the text");
        assert_eq!(now(&harness).0.1, (0, 0));
        key(&mut harness, Code::Escape);
        assert_eq!(open(&harness), None);

        // On the selection.
        clicked(&mut harness, word, PointerButton::Primary, 2);
        let selected = now(&harness);
        assert_eq!(selected.0.1, (3, 9), "the word");
        while harness.pop_action_erased().is_some() {}
        for close in ["pick", "Escape", "outside", "window"] {
            right(&mut harness, word);
            assert_eq!(open(&harness), lines([true; 4]), "{close}");
            harness.process_text_event(TextEvent::Ime(Ime::Disabled));
            harness.process_text_event(TextEvent::Ime(Ime::Enabled));
            assert!(open(&harness).is_some(), "{close}: an input method");
            // The paste key, and as it comes under Wayland, where the toolkit has no clipboard.
            for text in ["x", ""] {
                let paste = TextEvent::ClipboardPaste(text.to_string());
                harness.process_text_event(paste);
                assert!(open(&harness).is_some(), "{close}: the paste key {text:?}");
                assert_eq!(now(&harness), selected, "{close}: the paste key {text:?}");
            }
            match close {
                "pick" => {
                    for code in [Code::ArrowDown, Code::ArrowDown, Code::Enter] {
                        key(&mut harness, code);
                    }
                    let (action, _) = harness.pop_action_erased().expect("a pick");
                    let Some(TextMenu::Picked(picked)) = TextMenu::of(&action) else {
                        panic!("{action:?}");
                    };
                    assert_eq!(picked, Edit::Copy);
                    let root = harness.render_root();
                    assert!(edit(root, picked, || None));
                    harness.edit_root_widget(|_| {});
                    assert_eq!(harness.clipboard_contents(), "дом");
                }
                "Escape" => key(&mut harness, Code::Escape),
                "outside" => {
                    let outside = Point::new(390.0, 290.0);
                    clicked(&mut harness, outside, PointerButton::Primary, 1);
                }
                _ => {
                    harness.process_text_event(TextEvent::WindowFocusChange(false));
                }
            }
            assert_eq!(open(&harness), None, "{close}");
            assert_eq!(now(&harness), selected, "{close}");
            harness.process_text_event(TextEvent::WindowFocusChange(true));
            let left = harness.pop_action_erased();
            assert!(left.is_none(), "{close}: {left:?}");
        }

        // Beside it, on the first letters.
        right(&mut harness, Point::new(whole.x0 + 8.0, word.y));
        assert_eq!(open(&harness), lines([false, false, true, true]));
        let (state, focused) = now(&harness);
        assert!(
            focused && state.1.0 == state.1.1 && state.1.0 <= 2,
            "{state:?}"
        );
    }

    /// the menu key of macOS where the system has none of its own. Defects: Control+Return taken
    /// where the system's hotkey has opened the menu already; a menu at a held key's repeat, at its
    /// release or with one modifier more.
    #[test]
    fn who_asks_for_a_menu() {
        use super::asks_menu_by_return;
        let press = |modifiers| KeyboardEvent {
            key: Logical::Named(NamedKey::Enter),
            modifiers,
            ..KeyboardEvent::default()
        };
        let asks = |event: &KeyboardEvent| asks_menu_by_return(event, false);
        let control = press(Modifiers::CONTROL);
        assert!(asks(&control));
        assert!(!asks_menu_by_return(&control, true), "the system's own");
        assert!(
            asks(&press(Modifiers::CONTROL | Modifiers::CAPS_LOCK)),
            "a lock"
        );
        for more in [Modifiers::SHIFT, Modifiers::ALT, Modifiers::META] {
            assert!(!asks(&press(Modifiers::CONTROL | more)), "{more:?}");
        }
        assert!(!asks(&press(Modifiers::empty())));
        let repeat = KeyboardEvent {
            repeat: true,
            ..control.clone()
        };
        let release = KeyboardEvent {
            state: KeyState::Up,
            ..control
        };
        assert!(!asks(&repeat) && !asks(&release));
    }

    /// which keys a text field does not get. Defects: a chord's letter typed, in
    /// another alphabet too; outside macOS the letter of a menu opened with Alt typed;
    /// select all, copy, cut, paste, undo or redo, a capital, or a character of AltGr or of a Mac's Option lost.
    #[test]
    fn a_chord_types_nothing() {
        let mac = cfg!(target_os = "macos");
        let (ctrl, meta) = (Modifiers::CONTROL, Modifiers::META);
        let (alt, shift) = (Modifiers::ALT, Modifiers::SHIFT);
        let primary = if mac { meta } else { ctrl };
        for (text, modifiers, nothing) in [
            ("z", ctrl, mac),
            ("Z", ctrl | shift, mac),
            ("e", meta, true),
            ("a", primary, false),
            ("c", primary, false),
            ("v", primary, false),
            ("x", primary, false),
            ("z", primary, false),
            ("Z", primary | shift, false),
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
            assert_eq!(
                super::types_nothing(&press, Platform::current()),
                nothing,
                "{press:?}"
            );
            let release = KeyboardEvent {
                state: KeyState::Up,
                ..press
            };
            assert!(
                !super::types_nothing(&release, Platform::current()),
                "{release:?}"
            );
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
            assert_eq!(
                super::latin(&chord, Platform::current()),
                Some(letter),
                "{chord:?}"
            );
            assert!(
                !super::types_nothing(&chord, Platform::current()),
                "{chord:?}"
            );
            for types in [Modifiers::empty(), Modifiers::CONTROL | Modifiers::ALT] {
                if mac && !types.is_empty() {
                    continue;
                }
                let typed = press(text, code, types);
                assert_eq!(super::latin(&typed, Platform::current()), None, "{typed:?}");
                assert!(
                    !super::types_nothing(&typed, Platform::current()),
                    "{typed:?}"
                );
            }
        }
        let dot_on_v = press(".", Code::KeyV, primary);
        assert_eq!(super::latin(&dot_on_v, Platform::current()), None);
        assert!(super::types_nothing(&dot_on_v, Platform::current()));
        let v_elsewhere = press("v", Code::Period, primary);
        assert_eq!(super::latin(&v_elsewhere, Platform::current()), None);
        assert_eq!(
            super::letter(&v_elsewhere, Platform::current()),
            Some(Key::V)
        );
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

    /// under Dvorak with QWERTY under Cmd a letter pressed with Cmd and let go without it
    /// is let go as the key that was pressed. Defect: a page that waits for that key's release waits
    /// for ever, and the menus stay without keys.
    #[test]
    fn a_key_is_let_go_as_it_was_pressed() {
        let qwerty = "q w e r t y u i o p a s d f g h j k l z x c v b n m - = [ ] , . / ; ' \\";
        let layout = layout_of(DVORAK, qwerty);
        let mac = cfg!(target_os = "macos");
        let held = if mac {
            Modifiers::META
        } else {
            Modifiers::CONTROL
        };
        let event = |state, repeat, modifiers| KeyboardEvent {
            state,
            repeat,
            modifiers,
            code: Code::KeyK,
            key: Logical::Character("k".into()),
            ..KeyboardEvent::default()
        };
        let mut presses = super::Presses::default();
        let mut code = |event| presses.own(&event, &layout).code;
        assert_eq!(code(event(KeyState::Down, false, held)), Code::KeyK);
        assert_eq!(code(event(KeyState::Down, true, held)), Code::KeyK);
        assert_eq!(
            code(event(KeyState::Up, false, Modifiers::empty())),
            Code::KeyK
        );
        let alone = event(KeyState::Down, false, Modifiers::empty());
        assert_eq!(code(alone), Code::KeyT, "Dvorak's");
    }

    /// The signs of the notes the engine gives, shown in Messages: those outside ASCII in the string
    /// literals of the engine's crates at View's `rev`, its tools, tests and comments left out.
    ///
    const NOTE_SIGNS: &str = "§—–×…≠·→−³¹²½≥≤±∞⁵⁻⁸′⁶⁴⁷";

    /// every sign a key's or a chord's text can hold, and every one of an engine's note, has
    /// a glyph in the font the windows draw their texts in. The program ships no font, its texts are
    /// in the system's: so the signs are those of the system the test runs on, and a letter is no
    /// sign.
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
        // And those a layout gives them.
        let layouts = [GERMAN, FRENCH, TURKISH, DVORAK].map(|table| layout_of(table, table));
        let mut names = Vec::new();
        for layout in layouts.into_iter().chain([Layout::default()]) {
            let mut session = Session::new(Arc::new(crate::view::tests::Stub));
            session.set_layout(layout);
            let named = |key| {
                session
                    .shortcuts()
                    .chord_text(Chord::new(mods, key), Platform::current())
            };
            names.extend(Key::ALL.map(named));
        }
        names.push(NOTE_SIGNS.to_string());
        for text in names {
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
                    boxes.push((text.clone(), sign));
                }
            }
        }
        assert_eq!(boxes, []);
    }



    #[test]
    fn f11_and_f12_are_the_users_keys() {
        use ifpdf_view_commands::{INK_ALL, Invocation, RowId, TURN_CLOCKWISE, UNITS};

        use crate::frame::tests::inks_bench;
        use crate::testing::{Bench, chord_strokes};

        let press = |bench: &mut Bench, keys: &str| -> Vec<Invocation> {
            for event in chord_strokes(Chord::read(keys).expect("a chord")) {
                bench.key_event(event);
            }
            bench.ran()
        };
        // The toolkit's inspector tints the widget the pointer comes over.
        let picture = |bench: &mut Bench| {
            bench.harness.mouse_move((10.0, 10.0));
            bench.harness.mouse_move((600.0, 400.0));
            bench.harness.render()
        };
        let (mut bench, _file) = inks_bench(1200, 750);
        bench.ran();
        let before = picture(&mut bench);
        for keys in ["F11", "F12"] {
            assert_eq!(press(&mut bench, keys), [], "{keys}");
            assert!(picture(&mut bench) == before, "{keys} changed the picture");
        }

        let given = [
            ("F9", TURN_CLOCKWISE.as_str()),
            ("F11", UNITS.as_str()),
            ("Shift+F12", INK_ALL.as_str()),
        ];
        for (keys, command) in given {
            crate::shortcuts_tests::give(&mut bench, &RowId::command(command), keys);
        }
        for (keys, command) in given {
            let ran = press(&mut bench, keys);
            let ran: Vec<_> = ran.iter().map(|run| run.id.as_str()).collect();
            assert_eq!(ran, [command], "{keys}");
        }

        // F10 opens the bar's first menu.
        press(&mut bench, "F10");
        assert!(crate::frame::lists(&bench.harness, &bench.state), "no menu");
        let open = picture(&mut bench);
        for (keys, _) in given {
            assert_eq!(press(&mut bench, keys), [], "{keys} behind a menu");
        }
        assert!(crate::frame::lists(&bench.harness, &bench.state), "no menu");
        assert!(picture(&mut bench) == open, "behind a menu");
    }
}
