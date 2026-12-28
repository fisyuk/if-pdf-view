//! The ready sets of keys beside Standard: each a permanent id,
//! the message of its name and its entries over Standard. An id, once released, is never renamed or
//! used for another set: the settings store it.

use serde_json::{Map, json};

use crate::keys::{Chord, Key, Mods, Platform};
use crate::shortcuts::{OwnKeys, RowId};

const PRIMARY: Mods = Mods::PRIMARY;
const PRIMARY_SHIFT: Mods = Mods::PRIMARY.with(Mods::SHIFT);

/// A row by its id and slot; a slot over 1 that no command and no tool declares is a further row
/// ([`further_rows`]).
#[derive(Clone, Copy)]
enum At {
    Command(&'static str, u32),
    /// Show Ink Alone for the ink at a place, its second keys.
    Ink(u32),
    Tool(&'static str, u32),
    Check(&'static str),
}

struct Entry {
    at: At,
    /// The key by its letter or sign, as Standard's.
    keys: Chord,
    /// Also on macOS, where some chords are the system's.
    mac: bool,
}

/// An entry for every system.
const fn all(at: At, mods: Mods, key: Key) -> Entry {
    Entry {
        at,
        keys: Chord::new(mods, key),
        mac: true,
    }
}

/// An entry for Windows and Linux.
const fn not_mac(at: At, mods: Mods, key: Key) -> Entry {
    Entry {
        at,
        keys: Chord::new(mods, key),
        mac: false,
    }
}

const fn command(id: &'static str) -> At {
    At::Command(id, 1)
}

const fn tool(id: &'static str) -> At {
    At::Tool(id, 1)
}

/// A ready set.
pub(crate) struct ReadySet {
    pub id: &'static str,
    /// The message of its name.
    pub name: &'static str,
    entries: &'static [Entry],
}

/// The ready sets after Standard, in the order they are listed.
pub(crate) static READY_SETS: [ReadySet; 3] = [
    ReadySet {
        id: "prepress-viewer",
        name: "keys-prepress-viewer",
        entries: &[
            all(At::Command("view.zoom.in", 2), Mods::NONE, Key::F5),
            all(At::Command("view.zoom.out", 2), Mods::NONE, Key::F6),
            all(At::Command("view.zoom.fit", 2), Mods::NONE, Key::F9),
            all(tool("view.hand"), Mods::NONE, Key::F7),
            all(At::Tool("view.magnifier", 2), Mods::NONE, Key::F8),
            not_mac(command("view.mirror"), PRIMARY, Key::M),
            not_mac(command("window.minimize"), PRIMARY_SHIFT, Key::M),
            all(At::Command("view.place.previous", 3), Mods::NONE, Key::F2),
            all(At::Command("view.place.next", 3), Mods::SHIFT, Key::F2),
            all(At::Ink(1), PRIMARY, Key::Digit1),
            all(At::Ink(2), PRIMARY, Key::Digit2),
            all(At::Ink(3), PRIMARY, Key::Digit3),
            all(At::Ink(4), PRIMARY, Key::Digit4),
            all(At::Ink(5), PRIMARY, Key::Digit5),
            all(At::Ink(6), PRIMARY, Key::Digit6),
            all(At::Ink(7), PRIMARY, Key::Digit7),
            all(At::Ink(8), PRIMARY, Key::Digit8),
            all(At::Ink(9), PRIMARY, Key::Digit9),
            all(At::Command("ink.alone.next", 2), PRIMARY, Key::N),
            all(At::Command("repeat.lines", 2), PRIMARY, Key::R),
            all(command("view.turn.clockwise"), PRIMARY_SHIFT, Key::Equal),
            all(
                At::Command("view.turn.counterclockwise", 2),
                PRIMARY_SHIFT,
                Key::Minus,
            ),
            all(command("view.zoom.natural"), PRIMARY_SHIFT, Key::Digit1),
            all(command("view.zoom.pixels"), PRIMARY_SHIFT, Key::Digit2),
            not_mac(At::Check("view.overlap"), PRIMARY, Key::H),
        ],
    },
    ReadySet {
        id: "prepress-editor",
        name: "keys-prepress-editor",
        entries: &[
            all(tool("view.hand"), Mods::NONE, Key::H),
            all(tool("view.meter"), Mods::NONE, Key::D),
            all(At::Command("view.wireframe", 2), PRIMARY, Key::Y),
            all(
                At::Command("view.turn.clockwise", 2),
                PRIMARY_SHIFT,
                Key::Equal,
            ),
            all(
                At::Command("view.turn.counterclockwise", 2),
                PRIMARY_SHIFT,
                Key::Minus,
            ),
            all(At::Command("view.page.first", 2), PRIMARY, Key::PageUp),
            all(At::Command("view.page.last", 2), PRIMARY, Key::PageDown),
            not_mac(At::Command("app.settings", 2), PRIMARY, Key::K),
        ],
    },
    ReadySet {
        id: "tool-letters",
        name: "keys-tool-letters",
        entries: &[
            all(tool("view.hand"), Mods::NONE, Key::H),
            all(tool("view.meter"), Mods::NONE, Key::I),
            all(tool("view.tape"), Mods::NONE, Key::M),
            all(tool("view.gauge"), Mods::NONE, Key::G),
            all(At::Check("view.coverage"), Mods::NONE, Key::T),
            all(At::Check("view.break"), Mods::NONE, Key::K),
            all(At::Check("view.barcodes"), Mods::NONE, Key::B),
            all(At::Check("view.overlap"), Mods::NONE, Key::O),
            all(At::Check("view.flexo"), Mods::NONE, Key::F),
            all(At::Check("view.misregistration"), Mods::NONE, Key::R),
            all(command("repeat.on"), Mods::NONE, Key::S),
        ],
    },
];

impl At {
    fn slot(self) -> u32 {
        match self {
            At::Command(_, slot) | At::Tool(_, slot) => slot,
            At::Ink(_) => 2,
            At::Check(_) => 1,
        }
    }

    fn row(self) -> RowId {
        let slot = self.slot();
        match self {
            At::Command(id, _) => RowId::Command {
                command: id.to_string(),
                slot,
                settings: Map::new(),
            },
            At::Ink(place) => RowId::Command {
                command: crate::INK_ALONE.as_str().to_string(),
                slot,
                settings: Map::from_iter([("place".to_string(), json!(place))]),
            },
            At::Tool(id, _) => RowId::Tool {
                tool: id.to_string(),
                slot,
            },
            At::Check(id) => RowId::check(id),
        }
    }
}

impl ReadySet {
    /// The set of the id `id`.
    pub(crate) fn of(id: &str) -> Option<&'static ReadySet> {
        READY_SETS.iter().find(|set| set.id == id)
    }

    /// Its entries on `platform`, the keys by their letters and signs.
    pub(crate) fn entries(&self, platform: Platform) -> impl Iterator<Item = OwnKeys> {
        let mac = platform == Platform::MacOs;
        (self.entries.iter())
            .filter(move |entry| entry.mac || !mac)
            .map(|entry| OwnKeys {
                row: entry.at.row(),
                keys: Some(entry.keys),
            })
    }
}

/// The rows after the first that the sets ask for, of every system: a command's or a tool's own
/// further keys.
pub(crate) fn further_rows() -> impl Iterator<Item = RowId> {
    (READY_SETS.iter().flat_map(|set| set.entries))
        .filter(|entry| entry.at.slot() > 1)
        .map(|entry| entry.at.row())
}
