//! A ready set of keys: a permanent id, the message of its name and its entries over Standard.

use serde_json::{Map, json};

use crate::keys::{Chord, Key, Mods, Platform};
use crate::shortcuts::{OwnKeys, RowId};

/// A row by its id and slot; a slot over 1 that no command and no tool declares is a further row
/// ([`further_rows`]).
#[doc(hidden)]
#[derive(Clone, Copy)]
pub enum At {
    Command(&'static str, u32),
    /// A command for a place, its second keys: the settings name the place.
    Place(&'static str, u32),
    Tool(&'static str, u32),
    Check(&'static str),
}

#[doc(hidden)]
pub struct Entry {
    pub at: At,
    /// The key by its letter or sign, as Standard's.
    pub keys: Chord,
    /// Also on macOS, where some chords are the system's.
    pub mac: bool,
}

/// An entry for every system.
#[doc(hidden)]
pub const fn all(at: At, mods: Mods, key: Key) -> Entry {
    Entry {
        at,
        keys: Chord::new(mods, key),
        mac: true,
    }
}

/// An entry for Windows and Linux.
#[doc(hidden)]
pub const fn not_mac(at: At, mods: Mods, key: Key) -> Entry {
    Entry {
        at,
        keys: Chord::new(mods, key),
        mac: false,
    }
}

#[doc(hidden)]
pub const fn command(id: &'static str) -> At {
    At::Command(id, 1)
}

#[doc(hidden)]
pub const fn tool(id: &'static str) -> At {
    At::Tool(id, 1)
}

/// A ready set.
#[doc(hidden)]
pub struct ReadySet {
    pub id: &'static str,
    /// The message of its name.
    pub name: &'static str,
    pub entries: &'static [Entry],
}

impl At {
    fn slot(self) -> u32 {
        match self {
            At::Command(_, slot) | At::Tool(_, slot) => slot,
            At::Place(..) => 2,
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
            At::Place(id, place) => RowId::Command {
                command: id.to_string(),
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
    /// Its entries on `platform`, the keys by their letters and signs.
    #[doc(hidden)]
    pub fn entries(&self, platform: Platform) -> impl Iterator<Item = OwnKeys> {
        let mac = platform == Platform::MacOs;
        (self.entries.iter())
            .filter(move |entry| entry.mac || !mac)
            .map(|entry| OwnKeys {
                row: entry.at.row(),
                keys: Some(entry.keys),
            })
    }
}

/// The rows after the first that `sets` ask for, of every system: a command's or a tool's own
/// further keys.
#[doc(hidden)]
pub fn further_rows(sets: &[ReadySet]) -> impl Iterator<Item = RowId> {
    (sets.iter().flat_map(|set| set.entries))
        .filter(|entry| entry.at.slot() > 1)
        .map(|entry| entry.at.row())
}
