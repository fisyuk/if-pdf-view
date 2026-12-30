//! Keys of the toolkit to View's chords:
//! a key by the letter or the sign it types, under a layout of another alphabet by its place on the
//! US one. Primary is Command on macOS and Control elsewhere.

use ifpdf_view_commands::{Chord, Invocation, Key, KeyEvent, Layout, Mods, Platform, Shortcuts};
use masonry::app::{RenderRoot, RenderRootSignal};
use masonry::core::keyboard::{Code, Key as Logical, KeyState, NamedKey};
use masonry::core::{ErasedAction, KeyboardEvent, Modifiers, TextEvent, WidgetId};
use masonry::kurbo::Point;
use masonry_winit::winit::keyboard::KeyCode;

use crate::help_window::Sheet;
use crate::view::Tree;
use crate::widgets::ink_row::InkRow;
use crate::widgets::menu_bar::Picked;
use crate::widgets::picker::Picker;
use crate::widgets::text_edit::{Borrower, MenuAsked, TextEdit};
use crate::widgets::tool_menu::{Shown, ToolMenu};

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

/// The keys a layout moves ([`Layout::keys`]), each with the names winit and the toolkit give its
/// place: one table for the presses, for the three readings of the layout and for the bench.
pub(crate) const PLACES: [(Key, KeyCode, Code); 36] = [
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

/// Whether a key press moves the row with the focus a place down (`true`) or up its list,
/// a held key's repeat too: by the system's own keys for a list put
/// in order, with exactly their modifiers.
pub(crate) fn moves_item(event: &KeyboardEvent, platform: Platform) -> Option<bool> {
    let meant = match platform {
        Platform::MacOs => Modifiers::CONTROL | Modifiers::META,
        Platform::Windows => Modifiers::ALT | Modifiers::SHIFT,
        Platform::Linux => Modifiers::ALT,
    };
    if event.state != KeyState::Down || held(event) != meant {
        return None;
    }
    match event.key {
        Logical::Named(NamedKey::ArrowDown) => Some(true),
        Logical::Named(NamedKey::ArrowUp) => Some(false),
        _ => None,
    }
}

/// The keys of [`moves_item`], up and down, then the one that opens a row's menu ([`asks_menu`]; on
/// macOS the one a person has not changed), as `platform` writes them.
pub(crate) fn item_keys(platform: Platform) -> [String; 3] {
    let (mods, menu) = match platform {
        Platform::MacOs => {
            let mods = Mods {
                primary: true,
                control: true,
                ..Mods::NONE
            };
            let control = Mods {
                control: true,
                ..Mods::NONE
            };
            (mods, Chord::new(control, Key::Enter))
        }
        Platform::Windows => {
            let mods = Mods {
                alt: true,
                shift: true,
                ..Mods::NONE
            };
            (mods, Chord::new(Mods::SHIFT, Key::F10))
        }
        Platform::Linux => {
            let mods = Mods {
                alt: true,
                ..Mods::NONE
            };
            (mods, Chord::new(Mods::SHIFT, Key::F10))
        }
    };
    let chords = [Chord::new(mods, Key::Up), Chord::new(mods, Key::Down), menu];
    // None of them is a sign of the keyboard's layout.
    let keys = Shortcuts::default();
    chords.map(|chord| keys.chord_text(chord, platform))
}

/// The modifiers held at a press, without the locks: as the keyboard has them, whatever system the
/// program is made for.
fn held(event: &KeyboardEvent) -> Modifiers {
    event.modifiers & (Modifiers::CONTROL | Modifiers::ALT | Modifiers::SHIFT | Modifiers::META)
}

/// What the menu key found in a window ([`menu_key`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuKey {
    /// A text, the help page or a row has asked for its menu; a row that has none asks in vain.
    Opened,
    /// Nothing has the focus: the page has the keys, and the tool is to be asked.
    Nothing,
    /// A menu, a list, the picker or a control without a menu has the keys: the key does nothing.
    Spent,
}

/// The menu key was pressed ([`asks_menu`]): asks for the menu of the text field with the focus or of
/// the help page ([`TextMenu::Asked`]), else of the row with the focus, brought into view first
/// ([`InkRow::ask_menu`]).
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
    if root.look(id, |widget| widget.downcast::<InkRow>().is_some()) != Some(true) {
        return MenuKey::Spent;
    }
    crate::frame::Focus::show_widget(root, id);
    root.edit_widget(id, |mut row| InkRow::ask_menu(&mut row.downcast()));
    MenuKey::Opened
}

/// What a menu asks of the text field with the focus: the field's own and the Edit menu, which on
/// macOS asks it of the help page too. Undo and Redo are of macOS' menu alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edit {
    #[cfg(any(target_os = "macos", test))]
    Undo,
    #[cfg(any(target_os = "macos", test))]
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

/// The four that a menu drawn by View and the bar of Windows have, by the names their rows carry.
const PICKS: [(Edit, &str); 4] = [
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
    /// shell, which knows none of the four.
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
        Edit::of(&picked.0).map(TextMenu::Picked)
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
        #[cfg(any(target_os = "macos", test))]
        Edit::Undo => ("z", Code::KeyZ, held),
        #[cfg(any(target_os = "macos", test))]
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
#[cfg(target_os = "macos")]
pub(crate) fn undoes(root: &RenderRoot) -> [bool; 2] {
    let focused = root.focused_widget().and_then(|id| root.get_widget(id));
    let text = focused.and_then(|widget| widget.downcast::<TextEdit>());
    text.map_or([false; 2], |text| text.undoes())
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

/// The key a release lets go of, whatever is held with it; none for a press.
pub(crate) fn released(event: &KeyboardEvent) -> Option<Key> {
    (event.state == KeyState::Up).then(|| key(event)).flatten()
}

/// The numpad's digits are the top row's where they type: with NumLock off they are Home, an arrow
/// and so on, by the logical key, and name nothing.
fn key(event: &KeyboardEvent) -> Option<Key> {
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
}
