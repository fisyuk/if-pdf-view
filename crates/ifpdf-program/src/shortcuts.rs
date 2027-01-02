//! What runs by which keys: the rows a key can run, Standard's keys
//! as the commands and the tools declare them, the person's own over them, and the map in effect,
//! which every reader of a key asks. And the order of the commands by menu, one for the list of the
//! Settings window and the help's pages.

use std::collections::HashMap;
use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::command::{
    ABOUT, APP_SETTINGS, CHECK_PICK, Catalog, MINIMIZE, MenuId, QUIT, Spec, TOOL_PICK,
};
use crate::keys::{Chord, Key, Mods, Platform, chord_text};
use crate::layout::Layout;
use crate::ready_set::{ReadySet, further_rows};
use crate::texts::{Language, TextKey, Texts};
use crate::{Error, Invocation};

/// The menus in the order of the menu bar.
const MENUS: [MenuId; 8] = [
    MenuId::Application,
    MenuId::File,
    MenuId::Edit,
    MenuId::View,
    MenuId::Document,
    MenuId::Tools,
    MenuId::Window,
    MenuId::Help,
];

/// Where a command stands in the menus of `platform`: the menu, the group and the order, as the
/// menu model of the Window crate places it (`crates/ifpdf-window/src/menu.rs`, `model`). Off
/// macOS the Application menu's first group ends the Help menu and its other groups end the File
/// menu; Settings stands in Edit there.
pub fn menu_place(
    catalog: &Catalog,
    spec: &Spec,
    platform: Platform,
) -> Option<(MenuId, u16, u16)> {
    let at = spec.menu?;
    let mac = platform == Platform::MacOs;
    if spec.id == APP_SETTINGS {
        return Some(if mac {
            (MenuId::Application, 0, u16::MAX)
        } else {
            (MenuId::Edit, 0, 0)
        });
    }
    if mac && spec.is_in_view_on_mac() {
        return Some((MenuId::View, u16::MAX, at.order));
    }
    if !mac && at.menu == MenuId::Application {
        let first = (catalog.specs())
            .filter(|s| s.id != APP_SETTINGS)
            .filter_map(|s| s.menu)
            .filter(|p| p.menu == MenuId::Application)
            .map(|p| p.group)
            .min();
        return Some(if Some(at.group) == first {
            (MenuId::Help, u16::MAX, at.order)
        } else {
            (MenuId::File, u16::MAX - 1, at.order)
        });
    }
    Some((at.menu, at.group, at.order))
}

/// Commands by menu: each menu with its own in their order, then those without a menu.
pub type ByMenu<'a> = (Vec<(MenuId, Vec<&'a Spec>)>, Vec<&'a Spec>);

/// The commands `listed` with a menu place, by menu, each menu's in its order; then those without,
/// in the catalog's order. The menus are those of `platform`, or with none the declared ones, the
/// same for all systems.
pub fn by_menu<'a>(
    catalog: &'a Catalog,
    listed: impl Fn(&str) -> bool,
    platform: Option<Platform>,
) -> ByMenu<'a> {
    let mut placed = Vec::new();
    let mut other = Vec::new();
    let specs = catalog.specs().filter(|spec| listed(spec.id.as_str()));
    for (seq, spec) in specs.enumerate() {
        let at = match platform {
            Some(platform) => menu_place(catalog, spec, platform),
            None => spec.menu.map(|at| (at.menu, at.group, at.order)),
        };
        match at {
            Some((menu, group, order)) => {
                let at = MENUS.iter().position(|m| *m == menu).unwrap_or(MENUS.len());
                placed.push(((at, group, order, seq), menu, spec));
            }
            None => other.push(spec),
        }
    }
    placed.sort_by_key(|(key, _, _)| *key);
    let mut menus: Vec<(MenuId, Vec<&Spec>)> = Vec::new();
    for (_, menu, spec) in placed {
        match menus.last_mut() {
            Some((last, list)) if *last == menu => list.push(spec),
            _ => menus.push((menu, vec![spec])),
        }
    }
    (menus, other)
}

/// The title of a command as its menu item shows it on `platform`, `app` the program's name.
pub fn item_title(
    texts: &Texts,
    language: &Language,
    platform: Platform,
    app: &str,
    id: &str,
) -> String {
    let message = match id {
        id if id == ABOUT.as_str() => Some("menu-about"),
        id if id == QUIT.as_str() => match platform {
            Platform::MacOs => Some("menu-quit"),
            Platform::Windows => Some("menu-exit"),
            Platform::Linux => None,
        },
        _ => None,
    };
    let key = match message {
        Some(message) => TextKey::message(message),
        None => TextKey::message(format!("command-{}", id.replace('.', "-"))),
    };
    (texts.get(language, &key, &[("app", app.to_string())]))
        .unwrap_or_else(|| id.to_string())
        .replace('&', "")
}

/// The title of a menu, `app` the program's name: that of a group of the commands.
pub fn menu_title(texts: &Texts, language: &Language, menu: MenuId, app: &str) -> String {
    if menu == MenuId::Application {
        return app.to_string();
    }
    let id = format!("menu-{}", format!("{menu:?}").to_lowercase());
    (texts.get(language, &TextKey::message(&id), &[]))
        .unwrap_or(id)
        .replace('&', "")
}

fn first() -> u32 {
    1
}

fn is_first(slot: &u32) -> bool {
    *slot == 1
}

/// What a row of the list runs, as the settings and the stored sets name it: a command with its
/// settings, a tool taken in hand, a quality control tool. `slot` tells the rows of one command
/// with the same settings, or of one tool, apart, the first of them 1.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum RowId {
    Command {
        command: String,
        #[serde(default = "first", skip_serializing_if = "is_first")]
        slot: u32,
        #[serde(default, skip_serializing_if = "Map::is_empty")]
        settings: Map<String, Value>,
    },
    Tool {
        tool: String,
        #[serde(default = "first", skip_serializing_if = "is_first")]
        slot: u32,
    },
    Check {
        check: String,
    },
}

impl Default for RowId {
    fn default() -> RowId {
        RowId::command("")
    }
}

impl RowId {
    /// The first row of the command `id`, run bare.
    pub fn command(id: impl Into<String>) -> RowId {
        RowId::Command {
            command: id.into(),
            slot: 1,
            settings: Map::new(),
        }
    }

    pub fn tool(id: impl Into<String>) -> RowId {
        RowId::Tool {
            tool: id.into(),
            slot: 1,
        }
    }

    pub fn check(id: impl Into<String>) -> RowId {
        RowId::Check { check: id.into() }
    }

    /// The id of its command, tool or quality control tool: what is offered or not.
    pub fn id(&self) -> &str {
        match self {
            RowId::Command { command, .. } => command,
            RowId::Tool { tool, .. } => tool,
            RowId::Check { check } => check,
        }
    }

    /// Whether `other` runs the same, by other keys.
    fn runs_as(&self, other: &RowId) -> bool {
        match (self, other) {
            (
                RowId::Command {
                    command, settings, ..
                },
                RowId::Command {
                    command: other,
                    settings: with,
                    ..
                },
            ) => command == other && settings == with,
            (RowId::Tool { tool, .. }, RowId::Tool { tool: other, .. }) => tool == other,
            (RowId::Check { check }, RowId::Check { check: other }) => check == other,
            _ => false,
        }
    }

    /// The invocation of the row.
    pub fn run(&self) -> Invocation {
        let (id, settings) = match self {
            RowId::Command {
                command, settings, ..
            } => (command.as_str(), Value::Object(settings.clone())),
            RowId::Tool { tool, .. } => (TOOL_PICK.as_str(), json!({ "id": tool })),
            RowId::Check { check } => (CHECK_PICK.as_str(), json!({ "id": check })),
        };
        Invocation {
            id: id.to_string(),
            settings,
        }
    }

    /// The row as the list names it.
    pub fn name(
        &self,
        texts: &Texts,
        language: &Language,
        platform: Platform,
        app: &str,
    ) -> String {
        let titled = |key: TextKey| {
            (texts.get(language, &key, &[])).unwrap_or_else(|| self.id().to_string())
        };
        let (mut name, slot) = match self {
            RowId::Tool { tool, slot } => (titled(TextKey::tool_title(tool)), *slot),
            RowId::Check { check } => return titled(TextKey::check_menu(check)),
            RowId::Command {
                command,
                slot,
                settings,
            } => {
                let mut name = item_title(texts, language, platform, app, command);
                if !settings.is_empty() {
                    let values = settings.values().map(|value| match value {
                        Value::String(text) => text.clone(),
                        other => other.to_string(),
                    });
                    name = format!("{name}: {}", values.collect::<Vec<_>>().join(", "));
                }
                (name, *slot)
            }
        };
        if slot > 1 {
            let slot = match slot {
                2 => "second".to_string(),
                more => more.to_string(),
            };
            let key = TextKey::message("keys-more");
            let args = [("name", name.clone()), ("slot", slot)];
            name = texts.get(language, &key, &args).unwrap_or(name);
        }
        name
    }
}

/// Why keys cannot be given to a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Escape is Stop Drawing's: it ends a drag, a mark, a list and a wait everywhere.
    Stop,
    /// ⌘M is that of the system's own item Minimize, on macOS.
    Minimize,
    /// The windows are worked by it.
    Windows,
    /// Alt shows the Deeper Zoom, opens the menus and types characters.
    Alt,
    /// It edits text in fields.
    Editing,
    /// It belongs to the system.
    System,
    /// Ctrl+Alt types characters on many keyboards.
    Typing,
    /// [`Key`] has no name for it.
    Unknown,
}

impl Refusal {
    /// The message that says it.
    pub fn text(self) -> TextKey {
        TextKey::message(match self {
            Refusal::Stop => "keys-refused-stop",
            Refusal::Minimize => "keys-refused-minimize",
            Refusal::Windows => "keys-refused-windows",
            Refusal::Alt => "keys-refused-alt",
            Refusal::Editing => "keys-refused-editing",
            Refusal::System => "keys-refused-system",
            Refusal::Typing => "keys-refused-typing",
            Refusal::Unknown => "keys-refused-unknown",
        })
    }
}

/// The chords of macOS itself: Hide, Hide Others, and the Help menu, which take them before any
/// window.
const OF_MACOS: [Chord; 3] = [
    Chord::new(Mods::PRIMARY, Key::H),
    Chord::new(Mods::PRIMARY.with(Mods::ALT), Key::H),
    Chord::new(Mods::PRIMARY.with(Mods::SHIFT), Key::Slash),
];

/// Whether a key alone types a character.
fn types(key: Key) -> bool {
    key as usize <= Key::Digit9 as usize
        || matches!(
            key,
            Key::Minus
                | Key::Equal
                | Key::BracketLeft
                | Key::BracketRight
                | Key::Comma
                | Key::Period
                | Key::Slash
                | Key::Semicolon
                | Key::Quote
                | Key::Backslash
                | Key::Space
        )
}

/// Why nobody's own keys may be `chord` on `platform`, whatever the row; the chords the rows
/// declare are not asked.
fn never(chord: Chord, platform: Platform, layout: &Layout) -> Option<Refusal> {
    let Chord { mods, key } = chord;
    let mac = platform == Platform::MacOs;
    match key {
        Key::Escape
        | Key::Tab
        | Key::Space
        | Key::Enter
        | Key::Backspace
        | Key::Left
        | Key::Right
        | Key::Up
        | Key::Down
        | Key::F10 => return Some(Refusal::Windows),
        _ => {}
    }
    if mods.alt && !mods.primary && !mods.control {
        return Some(Refusal::Alt);
    }
    let plain = Mods {
        shift: false,
        ..mods
    };
    let edits = match key {
        Key::A | Key::C | Key::V | Key::X => mods == Mods::PRIMARY,
        // Undo and redo of a text.
        Key::Z => plain == Mods::PRIMARY,
        Key::Home | Key::End | Key::Delete => plain == Mods::PRIMARY,
        _ => false,
    };
    if edits {
        return Some(Refusal::Editing);
    }
    if mac {
        // Where another key stands for the chord's own, the system's chord is not on it.
        let system = OF_MACOS.contains(&chord) && layout.is_own(chord);
        return system.then_some(Refusal::System);
    }
    if mods.control {
        return Some(Refusal::System);
    }
    (mods.primary && mods.alt && types(key)).then_some(Refusal::Typing)
}

/// A row as the extensions declare it.
#[derive(Clone, Debug, PartialEq)]
struct DeclaredRow {
    id: RowId,
    group: Option<MenuId>,
    standard: Option<Chord>,
    /// Its keys never change, for this reason.
    fixed: Option<Refusal>,
    /// A row the ready sets ask for: it is listed only while the set in effect has an entry for it.
    further: bool,
}

/// What the rows are made of, as the program that holds the commands hands it in.
#[doc(hidden)]
pub struct Keyed<'a> {
    pub catalog: &'a Catalog,
    /// The tools that get a row, each with its chord.
    pub tools: Vec<(&'a str, Option<Chord>)>,
    /// The quality control tools.
    pub checks: Vec<&'a str>,
    /// The commands of Undo and of Redo, if the program names them.
    pub undoes: Vec<&'a str>,
    /// The ready sets after Standard.
    pub ready: &'static [ReadySet],
    pub texts: &'a Texts,
    pub languages: &'static [&'static str],
}

/// The rows declared, in the list's order, for each system.
#[derive(Clone, Debug, Default, PartialEq)]
#[doc(hidden)]
pub struct Declared {
    systems: Vec<(Platform, Vec<DeclaredRow>)>,
    /// The name of a set made from a ready one and the ready sets' own, by the language.
    names: Vec<(&'static str, String, Vec<String>)>,
}

impl Declared {
    /// The rows of everything handed in.
    #[doc(hidden)]
    pub fn of(keyed: &Keyed<'_>) -> Declared {
        let systems = [Platform::MacOs, Platform::Windows, Platform::Linux]
            .map(|platform| (platform, declared_rows(keyed, platform)));
        let named = |language: &str, id: &str| {
            let language = Language::new(language.to_string());
            (keyed.texts).get(&language, &TextKey::message(id), &[])
        };
        let names = keyed.languages.iter().filter_map(|&tag| {
            let ready = keyed.ready.iter().map(|set| set.name);
            let ready = std::iter::once("keys-standard").chain(ready);
            Some((
                tag,
                named(tag, "keys-my-set")?,
                ready.filter_map(|name| named(tag, name)).collect(),
            ))
        });
        Declared {
            systems: systems.to_vec(),
            names: names.collect(),
        }
    }

    fn rows(&self, platform: Platform) -> &[DeclaredRow] {
        (self.systems.iter())
            .find(|(of, _)| *of == platform)
            .map_or(&[], |(_, rows)| rows)
    }

    /// Whether a row is declared on any of the systems, this one or another.
    #[doc(hidden)]
    pub fn knows(&self, id: &RowId) -> bool {
        (self.systems.iter()).any(|(_, rows)| rows.iter().any(|row| row.id == *id))
    }

    /// The name of a set made from a ready one, in `language`.
    #[doc(hidden)]
    pub fn own_name(&self, language: &str) -> &str {
        (self.names.iter().find(|(tag, ..)| *tag == language))
            .or(self.names.first())
            .map_or("My Set", |(_, own, _)| own)
    }

    /// The names of the ready sets, in every language.
    #[doc(hidden)]
    pub fn ready_names(&self) -> impl Iterator<Item = &str> {
        let ready = self.names.iter().flat_map(|(_, _, ready)| ready);
        ready.map(String::as_str)
    }
}

/// The rows of a system: the group Tools first, its tools, quality control tools and commands,
/// then the other menus, last the commands without a menu.
fn declared_rows(keyed: &Keyed<'_>, platform: Platform) -> Vec<DeclaredRow> {
    let tools = (keyed.tools.iter()).map(|(id, chord)| (RowId::tool(*id), *chord));
    let checks = (keyed.checks.iter()).map(|id| (RowId::check(*id), None));
    let mut rows: Vec<DeclaredRow> = tools
        .chain(checks)
        .map(|(id, standard)| DeclaredRow {
            id,
            group: Some(MenuId::Tools),
            standard,
            fixed: None,
            further: false,
        })
        .collect();
    let (mut menus, mut other) = by_menu(keyed.catalog, |_| true, Some(platform));
    // What the Window makes a submenu of has no menu place and stands after the command it names.
    let after = |spec: &Spec| spec.is_listed_after().is_some();
    let listed: Vec<&Spec> = other.extract_if(.., |spec| after(spec)).collect();
    if let Some((_, specs)) = menus.iter_mut().find(|(menu, _)| *menu == MenuId::Window) {
        let end = specs.len();
        // The last first, so those after one command keep their order.
        for spec in listed.into_iter().rev() {
            let of = (specs.iter()).position(|own| Some(own.id) == spec.is_listed_after());
            specs.insert(of.map_or(end, |at| at + 1), spec);
        }
    }
    // Undo and Redo of a program stand first in Edit, by the keys a text has.
    let undoes: Vec<&Spec> = (keyed.undoes.iter())
        .filter_map(|id| keyed.catalog.spec(id))
        .collect();
    if !undoes.is_empty() {
        other.retain(|spec| !undoes.iter().any(|own| own.id == spec.id));
        match menus.iter_mut().find(|(menu, _)| *menu == MenuId::Edit) {
            Some((_, specs)) => drop(specs.splice(0..0, undoes.iter().copied())),
            None => menus.push((MenuId::Edit, undoes.clone())),
        }
        let place = |menu: &MenuId| MENUS.iter().position(|own| own == menu);
        menus.sort_by_key(|(menu, _)| place(menu));
    }
    menus.sort_by_key(|(menu, _)| *menu != MenuId::Tools);
    let groups = (menus.into_iter().map(|(menu, specs)| (Some(menu), specs)))
        .chain(std::iter::once((None, other)));
    for (group, specs) in groups {
        for spec in specs {
            if let Some(at) = undoes.iter().position(|own| own.id == spec.id) {
                let keys = undo_keys(at, platform).into_iter().zip(1..);
                rows.extend(keys.map(|(chord, slot)| DeclaredRow {
                    id: RowId::Command {
                        command: spec.id.as_str().to_string(),
                        slot,
                        settings: serde_json::Map::new(),
                    },
                    group,
                    standard: Some(chord),
                    fixed: Some(Refusal::Editing),
                    further: false,
                }));
                continue;
            }
            command_rows(spec, group, platform, &mut rows);
        }
    }
    for id in further_rows(keyed.ready) {
        let last = rows.iter().rposition(|row| row.id.runs_as(&id));
        let Some((at, group)) = last.and_then(|at| Some((at, rows.get(at)?.group))) else {
            continue;
        };
        if !rows.iter().any(|row| row.id == id) {
            let further = DeclaredRow {
                id,
                group,
                standard: None,
                fixed: None,
                further: true,
            };
            rows.insert(at + 1, further);
        }
    }
    rows
}

/// The keys of Undo, `at` 0, and of Redo, as a text field has them: the first is the one the menu shows.
fn undo_keys(at: usize, platform: Platform) -> Vec<Chord> {
    let undo = Chord::new(Mods::PRIMARY, Key::Z);
    let redo = Chord::new(Mods::PRIMARY.with(Mods::SHIFT), Key::Z);
    match (at, platform) {
        (0, _) => vec![undo],
        (_, Platform::Windows) => vec![redo, Chord::new(Mods::PRIMARY, Key::Y)],
        _ => vec![redo],
    }
}

/// The rows of one command: bare, where a menu, the toolbar or a key runs it so, then one of each
/// further chord.
fn command_rows(
    spec: &Spec,
    group: Option<MenuId>,
    platform: Platform,
    rows: &mut Vec<DeclaredRow>,
) {
    let mac = platform == Platform::MacOs;
    let listed = spec.is_listed_after().is_some();
    if spec.menu.is_some() || spec.toolbar.is_some() || spec.chord.is_some() || listed {
        let fixed = match spec.id {
            _ if spec.is_stop() => Some(Refusal::Stop),
            id if mac && id == MINIMIZE => Some(Refusal::Minimize),
            _ => None,
        };
        rows.push(DeclaredRow {
            id: RowId::command(spec.id.as_str()),
            group,
            standard: spec.chord,
            fixed,
            further: false,
        });
    }
    let mut more: Vec<(&Value, u32)> = Vec::new();
    for (chord, with) in &spec.also {
        // Ctrl+Tab is declared as each system tells it: the switcher of macOS takes the
        // other one, and elsewhere that is the system key.
        let turns = chord.key == Key::Tab;
        if turns && chord.mods.control != mac {
            continue;
        }
        let settings = with.as_object().cloned().unwrap_or_default();
        let slot = match more.iter_mut().find(|(before, _)| *before == with) {
            Some((_, slot)) => {
                *slot += 1;
                *slot
            }
            None => {
                let slot = if settings.is_empty() { 2 } else { 1 };
                more.push((with, slot));
                slot
            }
        };
        // The system's own chord never arrives: no row stands for it.
        if mac && OF_MACOS.contains(chord) {
            continue;
        }
        rows.push(DeclaredRow {
            id: RowId::Command {
                command: spec.id.as_str().to_string(),
                slot,
                settings,
            },
            group,
            standard: Some(*chord),
            fixed: turns.then_some(Refusal::Windows),
            further: false,
        });
    }
}

/// An entry of a set: a row and its own keys, none for a row without.
#[derive(Clone, Debug, PartialEq)]
#[doc(hidden)]
pub struct OwnKeys {
    pub row: RowId,
    pub keys: Option<Chord>,
}

/// What is asked of a set: the row's own keys, or with `None` no entry of it.
#[doc(hidden)]
pub type Change = (RowId, Option<Option<Chord>>);

/// A row of the list with its keys in effect.
#[derive(Clone, Debug, PartialEq)]
pub struct ShortcutRow {
    pub id: RowId,
    /// The menu it is listed under; none: the last group, Other.
    pub group: Option<MenuId>,
    /// Its keys in effect.
    pub keys: Option<Chord>,
    /// Standard's.
    pub standard: Option<Chord>,
    /// Its keys never change, for this reason.
    pub fixed: Option<Refusal>,
    /// The set's own entry for it, in effect or taken by a later one.
    own: Option<Option<Chord>>,
    /// Listed for its entry alone: without keys it keeps one.
    further: bool,
}

impl ShortcutRow {
    /// Its keys in effect are not Standard's: they can be brought back.
    pub fn changed(&self) -> bool {
        self.keys != self.standard
    }
}

/// The map in effect: what each chord runs and each row's keys. Made anew when the set, the rows,
/// the system, the keyboard layout or what is offered changes, never on a key press. Its chords are
/// keys by their signs; a set stores the places ([`Layout`]).
#[derive(Clone, Debug)]
pub struct Shortcuts {
    platform: Platform,
    layout: Layout,
    declared: Arc<Declared>,
    rows: Vec<ShortcutRow>,
    by_chord: HashMap<Chord, (usize, Invocation)>,
}

impl Default for Shortcuts {
    /// No rows: a session given none.
    fn default() -> Shortcuts {
        Shortcuts::made(
            &Arc::default(),
            |_| true,
            Platform::current(),
            &Layout::default(),
            &[],
        )
    }
}

impl PartialEq for Shortcuts {
    /// The same rows with the same keys, of the same names: the rest follows from them.
    fn eq(&self, other: &Shortcuts) -> bool {
        self.platform == other.platform
            && self.layout == other.layout
            && self.rows == other.rows
            && self.declared == other.declared
    }
}

impl Shortcuts {
    /// The map of the rows `offered`, `own`, as a set stores them, over Standard's: of two own alike
    /// the later wins, and a row whose Standard's keys an own one holds is left without. A further
    /// row is there by an entry alone, one that gives it no keys too.
    #[doc(hidden)]
    pub fn made(
        declared: &Arc<Declared>,
        offered: impl Fn(&str) -> bool,
        platform: Platform,
        layout: &Layout,
        own: &[OwnKeys],
    ) -> Shortcuts {
        let all = declared.rows(platform);
        let acting: Vec<&OwnKeys> = (own.iter())
            .filter(|entry| {
                let refused = (entry.keys)
                    .and_then(|place| refused_stored(all, &entry.row, place, platform, layout));
                refused.is_none()
            })
            .collect();
        let asked = |row: &RowId| acting.iter().any(|entry| entry.row == *row);
        let mut rows: Vec<ShortcutRow> = (all.iter())
            .filter(|row| offered(row.id.id()) && (!row.further || asked(&row.id)))
            .map(|row| ShortcutRow {
                id: row.id.clone(),
                group: row.group,
                keys: None,
                standard: row.standard,
                fixed: row.fixed,
                own: None,
                further: row.further,
            })
            .collect();
        let mut by_chord = HashMap::new();
        for entry in acting.iter().rev() {
            let at = (rows.iter())
                .position(|row| row.id == entry.row && row.fixed.is_none() && row.own.is_none());
            let Some((at, row)) = at.and_then(|at| Some((at, rows.get_mut(at)?))) else {
                continue;
            };
            let keys = entry.keys.map(|place| layout.key(place));
            row.own = Some(keys);
            if let Some(chord) = keys
                && !by_chord.contains_key(&chord)
            {
                row.keys = Some(chord);
                by_chord.insert(chord, (at, row.id.run()));
            }
        }
        for (at, row) in rows.iter_mut().enumerate() {
            if row.own.is_none()
                && let Some(chord) = row.standard
                && !by_chord.contains_key(&chord)
            {
                row.keys = Some(chord);
                by_chord.insert(chord, (at, row.id.run()));
            }
        }
        Shortcuts {
            platform,
            layout: layout.clone(),
            declared: Arc::clone(declared),
            rows,
            by_chord,
        }
    }

    /// The system whose map it is.
    pub fn platform(&self) -> Platform {
        self.platform
    }

    /// The keyboard layout its keys are read by.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The text of a chord as the menus of `platform` show it, the key by the sign it types.
    pub fn chord_text(&self, chord: Chord, platform: Platform) -> String {
        chord_text(chord, platform, &self.layout)
    }

    /// The text of a key alone, as [`Shortcuts::chord_text`].
    pub fn key_text(&self, key: Key, platform: Platform) -> String {
        self.chord_text(Chord::new(Mods::NONE, key), platform)
    }

    /// The rows, in the list's order.
    pub fn rows(&self) -> &[ShortcutRow] {
        &self.rows
    }

    /// The row `id`, if it is offered now.
    pub fn row(&self, id: &RowId) -> Option<&ShortcutRow> {
        self.rows.iter().find(|row| row.id == *id)
    }

    /// Whether a stored entry can act on this system, its row offered now or not.
    #[doc(hidden)]
    pub fn may_hold(&self, own: &OwnKeys) -> bool {
        (self.declared.rows(self.platform).iter())
            .any(|row| row.id == own.row && row.fixed.is_none())
            && (own.keys).is_none_or(|place| {
                let all = self.declared.rows(self.platform);
                refused_stored(all, &own.row, place, self.platform, &self.layout).is_none()
            })
    }

    /// What a chord runs: a command with its settings, `tool.pick`, `check.pick`.
    pub fn run_of(&self, chord: Chord) -> Option<&Invocation> {
        self.by_chord.get(&chord).map(|(_, run)| run)
    }

    /// The row a chord runs.
    pub fn by_chord(&self, chord: Chord) -> Option<&ShortcutRow> {
        (self.by_chord.get(&chord)).and_then(|(at, _)| self.rows.get(*at))
    }

    /// The keys shown for the command `id` run bare: of its first row that has any.
    pub fn of_command(&self, id: &str) -> Option<Chord> {
        self.keys_of(&RowId::command(id))
    }

    /// The keys shown for the tool `id`: of its first row that has any.
    pub fn of_tool(&self, id: &str) -> Option<Chord> {
        self.keys_of(&RowId::tool(id))
    }

    /// The keys of the quality control tool `id`.
    pub fn of_check(&self, id: &str) -> Option<Chord> {
        self.keys_of(&RowId::check(id))
    }

    /// The keys shown for what `id` runs: of the first row of it that has any.
    #[doc(hidden)]
    pub fn keys_of(&self, id: &RowId) -> Option<Chord> {
        (self.rows.iter())
            .filter(|row| row.id.runs_as(id))
            .find_map(|row| row.keys)
    }

    /// Why `row` cannot be given `chord`; none: it can.
    pub fn refusal(&self, row: &RowId, chord: Chord) -> Option<Refusal> {
        let all = self.declared.rows(self.platform);
        refused(all, row, chord, self.platform, &self.layout)
    }

    /// The other row that holds `chord`.
    pub fn taken(&self, row: &RowId, chord: Chord) -> Option<&ShortcutRow> {
        self.by_chord(chord).filter(|holder| holder.id != *row)
    }

    fn changeable(&self, id: &RowId) -> Result<&ShortcutRow, Error> {
        let row = (self.row(id)).ok_or_else(|| Error::new("keys.unknown").arg("what", id.id()))?;
        match (row.fixed, row.standard) {
            (Some(_), keys) => Err(refused_error(id, keys)),
            _ => Ok(row),
        }
    }

    /// The changes of the set that give `row` the keys `keys`, none for no keys; with `take` they
    /// are taken from the row that holds them, which is `keys.taken` else. Empty: nothing changes.
    #[doc(hidden)]
    pub fn give(&self, id: &RowId, keys: Option<Chord>, take: bool) -> Result<Vec<Change>, Error> {
        let row = self.changeable(id)?;
        if let Some(chord) = keys
            && self.refusal(id, chord).is_some()
        {
            return Err(refused_error(id, keys));
        }
        let mut changes = self.freed(id, keys, take)?;
        // Keys equal to Standard's are no entry, but of a row that is there by its entry alone.
        let own = (row.further || keys != row.standard).then_some(keys);
        if own != row.own {
            changes.push((id.clone(), own));
        }
        Ok(changes)
    }

    /// The changes of the set that bring Standard's keys of `row` back, as [`Shortcuts::give`].
    #[doc(hidden)]
    pub fn back(&self, id: &RowId, take: bool) -> Result<Vec<Change>, Error> {
        let standard = self.changeable(id)?.standard;
        self.give(id, standard, take)
    }

    /// The change that takes `keys` from the row that holds them, for `id`. Against Standard's keys
    /// it is none: that row is left without while they are another's own.
    fn freed(&self, id: &RowId, keys: Option<Chord>, take: bool) -> Result<Vec<Change>, Error> {
        match keys.and_then(|chord| Some((chord, self.taken(id, chord)?))) {
            None => Ok(Vec::new()),
            Some((chord, holder)) if !take => Err(Error::new("keys.taken")
                .arg("keys", chord)
                .arg("row", id.id())
                .arg("taken", holder.id.id())),
            Some((_, holder)) if holder.own.is_some() => Ok(vec![(holder.id.clone(), Some(None))]),
            Some(_) => Ok(Vec::new()),
        }
    }
}

fn refused_error(row: &RowId, keys: Option<Chord>) -> Error {
    Error::new("keys.refused")
        .arg(
            "keys",
            keys.map(|chord| chord.to_string()).unwrap_or_default(),
        )
        .arg("row", row.id())
}

/// Why `row` cannot be given `chord`, among the `declared` rows of `platform`: a fixed row's keys
/// go to nobody else; those Standard gives a row that can be changed may go back to it, whatever
/// else is refused; then [`never`].
fn refused(
    declared: &[DeclaredRow],
    row: &RowId,
    chord: Chord,
    platform: Platform,
    layout: &Layout,
) -> Option<Refusal> {
    let of_row = declared.iter().find(|one| one.id == *row);
    let fixed = of_row.and_then(|one| one.fixed).or_else(|| {
        (declared.iter().filter(|one| one.standard == Some(chord))).find_map(|one| one.fixed)
    });
    if fixed.is_some() {
        return fixed;
    }
    match declared.iter().any(|one| one.standard == Some(chord)) {
        true => None,
        false => never(chord, platform, layout),
    }
}

/// Why keys stored at `place` do not act: as [`refused`] by the key that lies there now. One that
/// edits text there is left out only where its place is refused on the US layout too: what worked
/// goes on, and what [`Shortcuts::give`] took is read again.
fn refused_stored(
    declared: &[DeclaredRow],
    row: &RowId,
    place: Chord,
    platform: Platform,
    layout: &Layout,
) -> Option<Refusal> {
    let why = refused(declared, row, layout.key(place), platform, layout)?;
    let by_place = || refused(declared, row, place, platform, &Layout::default());
    (why != Refusal::Editing || by_place().is_some()).then_some(why)
}
