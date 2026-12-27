//! The person's sets of keyboard shortcuts: read piece by piece from
//! the application settings and written back whole, whatever in them this build does not know; the
//! commands that change them; and the map in effect, made anew as they change.

use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{RunContext, Session};
use crate::Error;
use crate::extension::Registrar;
use crate::keys::{Chord, Platform};
use crate::layout::Layout;
use crate::registry::{Command, CommandId, NoOutput, NoSettings, Spec};
use crate::shortcuts::{Change, Declared, OwnKeys, RowId, Shortcuts};

/// Chooses a set of keys by its id, [`STANDARD`] or an own one's.
pub const KEYS_SET: CommandId = CommandId::new("app.keys.set");
/// Copies the chosen set and chooses the copy.
pub const KEYS_DUPLICATE: CommandId = CommandId::new("app.keys.duplicate");
/// Renames the chosen set.
pub const KEYS_RENAME: CommandId = CommandId::new("app.keys.rename");
/// Deletes the chosen set; Standard is chosen.
pub const KEYS_DELETE: CommandId = CommandId::new("app.keys.delete");
/// Gives a row keys, or none.
pub const KEYS_GIVE: CommandId = CommandId::new("app.keys.give");
/// Brings a row's Standard keys back.
pub const KEYS_BACK: CommandId = CommandId::new("app.keys.back");

/// The id of the ready set Standard. Own sets have numbers.
pub const STANDARD: &str = "standard";

/// An own set of keys as the bar shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeySet {
    pub id: String,
    pub name: String,
    /// It has entries: deleting it loses work.
    pub filled: bool,
}

/// The sets among the stored `key_sets`, each with its place there: one that has no id and no name,
/// or whose keys are no list, is none, and so is a second one of the same id.
fn sets(stored: &Value) -> Vec<(usize, KeySet)> {
    let mut sets: Vec<(usize, KeySet)> = Vec::new();
    for (at, set) in stored.as_array().into_iter().flatten().enumerate() {
        let text = |name| set.get(name).and_then(Value::as_str);
        let (Some(id), Some(name)) = (text("id"), text("name")) else {
            continue;
        };
        let entries = match set.get("keys") {
            None => 0,
            Some(Value::Array(entries)) => entries.len(),
            Some(_) => continue,
        };
        if id != STANDARD && !sets.iter().any(|(_, before)| before.id == id) {
            let set = KeySet {
                id: id.to_string(),
                name: name.to_string(),
                filled: entries > 0,
            };
            sets.push((at, set));
        }
    }
    sets
}

/// The entries of the set at `at`.
fn entries(stored: &Value, at: usize) -> &[Value] {
    (stored.get(at))
        .and_then(|set| set.get("keys"))
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn row_of(entry: &Value) -> Option<RowId> {
    RowId::deserialize(entry).ok()
}

/// An entry as this build reads it; none: a row or keys it does not know.
fn read(entry: &Value) -> Option<OwnKeys> {
    let keys = match entry.get("keys")?.as_str()? {
        "" => None,
        text => Some(Chord::read(text)?),
    };
    Some(OwnKeys {
        row: row_of(entry)?,
        keys,
    })
}

/// The stored entry of a row's own keys, given by their place.
fn entry(row: &RowId, keys: Option<Chord>) -> Value {
    let mut entry = json!(row);
    if let Some(entry) = entry.as_object_mut() {
        let keys = keys.map(|chord| chord.to_string()).unwrap_or_default();
        entry.insert("keys".to_string(), Value::String(keys));
    }
    entry
}

/// The two stored fields of the application settings.
#[derive(Clone, Debug, PartialEq)]
struct Stored {
    chosen: Value,
    sets: Value,
}

impl Stored {
    /// The place of the chosen own set; none: Standard is in effect.
    fn at(&self) -> Option<usize> {
        let id = self.chosen.as_str()?;
        (sets(&self.sets).into_iter()).find_map(|(at, set)| (set.id == id).then_some(at))
    }

    /// Adds the set `name` of `keys` and chooses it.
    fn add(&mut self, name: &str, keys: Vec<Value>) {
        if !self.sets.is_array() {
            self.sets = Value::Array(Vec::new());
        }
        let Some(list) = self.sets.as_array_mut() else {
            return;
        };
        let ids = (list.iter()).filter_map(|set| set.get("id")?.as_str()?.parse::<u64>().ok());
        let id = ids.max().unwrap_or(0).saturating_add(1).to_string();
        list.push(json!({ "id": id, "name": name, "keys": keys }));
        self.chosen = Value::String(id);
    }
}

impl Session {
    /// Sets the system whose keys are in effect; at first the one View runs on. A test of another
    /// system's menu asks that system's map.
    pub fn set_platform(&mut self, platform: Platform) {
        self.platform = platform;
        self.remake_shortcuts();
    }

    /// Sets the keyboard layout in effect, as the system tells it: the names of the keys and the
    /// keys themselves follow. The first one, whatever it is, ends the wait of
    /// [`Session::tell_unread_keys`].
    pub fn set_layout(&mut self, layout: Layout) {
        self.layout = Some(layout);
        self.remake_shortcuts();
        self.tell_unread_keys();
    }

    /// Takes the rows a key can run, as registered: commands cannot see the registrar.
    pub(crate) fn declare_shortcuts(&mut self, registrar: &Registrar) {
        self.declared_keys = Arc::new(Declared::of(registrar));
        self.remake_shortcuts();
    }

    /// The map of the keys in effect. Another `Arc` is another map.
    pub fn shortcuts(&self) -> &Arc<Shortcuts> {
        &self.shortcuts
    }

    /// The person's own sets, in their order.
    pub fn key_sets(&self) -> Vec<KeySet> {
        let own = sets(&self.start.key_sets).into_iter();
        own.map(|(_, set)| set).collect()
    }

    /// The own set in effect; none: Standard.
    pub fn key_set(&self) -> Option<KeySet> {
        let id = self.start.key_set.as_str()?;
        self.key_sets().into_iter().find(|set| set.id == id)
    }

    fn stored_keys(&self) -> Stored {
        Stored {
            chosen: self.start.key_set.clone(),
            sets: self.start.key_sets.clone(),
        }
    }

    fn store_keys(&mut self, stored: &Stored) {
        self.set_application(|a| {
            a.key_set.clone_from(&stored.chosen);
            a.key_sets.clone_from(&stored.sets);
        });
        self.remake_shortcuts();
    }

    /// Makes the map anew, and another one only where something in it changed.
    pub(crate) fn remake_shortcuts(&mut self) {
        let stored = self.stored_keys();
        let own: Vec<OwnKeys> = (stored.at().into_iter())
            .flat_map(|at| entries(&stored.sets, at))
            .filter_map(read)
            .collect();
        let offered = |id: &str| self.offers(id);
        let layout = self.layout.clone().unwrap_or_default();
        let made = Shortcuts::made(&self.declared_keys, offered, self.platform, &layout, &own);
        if made != *self.shortcuts {
            self.shortcuts = Arc::new(made);
        }
    }

    /// One line in the log for each stored piece without effect, at the start: it is kept. Once both
    /// the store is read and a layout is known, for the layout may give a chord its effect.
    pub(super) fn tell_unread_keys(&mut self) {
        if self.layout.is_none() || !std::mem::take(&mut self.keys_untold) {
            return;
        }
        let stored = &self.start.key_sets;
        let read_sets = sets(stored);
        if !stored.is_null() && !stored.is_array() {
            tracing::warn!("the stored key sets are no list: Standard's keys");
        }
        let none = (stored.as_array().map_or(0, Vec::len)).saturating_sub(read_sets.len());
        if none > 0 {
            tracing::warn!(none, "stored key sets that are none: kept, not shown");
        }
        let chosen = &self.start.key_set;
        if !chosen.is_null() && chosen != STANDARD && self.key_set().is_none() {
            tracing::warn!(%chosen, "the chosen key set is not stored: Standard's keys");
        }
        for (at, set) in read_sets {
            for entry in entries(stored, at) {
                let acts = read(entry).is_some_and(|own| self.shortcuts.may_hold(&own));
                if !acts {
                    tracing::warn!(set = %set.name, %entry, "stored keys without effect: kept");
                }
            }
        }
    }

    /// `name`, or with the first free number behind it where a set, ready or own, has it already;
    /// the set at `but` is not asked.
    fn free_name(&self, name: &str, but: Option<usize>) -> String {
        let own = sets(&self.start.key_sets);
        let taken = |name: &str| {
            self.declared_keys.ready_names().any(|ready| ready == name)
                || (own.iter()).any(|(at, set)| Some(*at) != but && set.name == name)
        };
        let numbered = (2_u32..).map(|number| format!("{name} {number}"));
        (std::iter::once(name.to_string()).chain(numbered))
            .find(|name| !taken(name))
            .unwrap_or_default()
    }

    /// The name of a set made from Standard, in the language now.
    fn first_name(&self) -> String {
        let name = self.declared_keys.own_name(&self.start.language);
        self.free_name(name, None)
    }

    fn choose_keys(&mut self, id: &str) -> Result<(), Error> {
        let mut stored = self.stored_keys();
        stored.chosen = match id {
            STANDARD => Value::Null,
            id if self.key_sets().iter().any(|set| set.id == id) => Value::from(id),
            id => return Err(Error::new("keys.unknown").arg("what", id)),
        };
        self.store_keys(&stored);
        Ok(())
    }

    fn duplicate_keys(&mut self) {
        let mut stored = self.stored_keys();
        match (stored.at(), self.key_set()) {
            (Some(at), Some(set)) => {
                let keys = entries(&stored.sets, at).to_vec();
                stored.add(&self.free_name(&set.name, None), keys);
            }
            _ => stored.add(&self.first_name(), Vec::new()),
        }
        self.store_keys(&stored);
    }

    fn rename_keys(&mut self, name: &str) -> Result<(), Error> {
        let mut stored = self.stored_keys();
        let at = stored.at().ok_or_else(|| Error::new("keys.ready"))?;
        let name = name.trim();
        if name.is_empty() {
            return Ok(());
        }
        let name = self.free_name(name, Some(at));
        if let Some(set) = stored.sets.get_mut(at).and_then(Value::as_object_mut) {
            set.insert("name".to_string(), Value::String(name));
        }
        self.store_keys(&stored);
        Ok(())
    }

    fn delete_keys(&mut self) -> Result<(), Error> {
        let mut stored = self.stored_keys();
        let at = stored.at().ok_or_else(|| Error::new("keys.ready"))?;
        if let Some(list) = stored.sets.as_array_mut() {
            list.remove(at);
        }
        stored.chosen = Value::Null;
        self.store_keys(&stored);
        Ok(())
    }

    /// Changes the chosen set, in Standard one made of it now: a changed entry goes to its end.
    fn change_keys(&mut self, changes: Vec<Change>) {
        if changes.is_empty() {
            return;
        }
        let layout = self.shortcuts.layout().clone();
        let mut stored = self.stored_keys();
        if stored.at().is_none() {
            stored.add(&self.first_name(), Vec::new());
        }
        let set = (stored.at()).and_then(|at| stored.sets.get_mut(at)?.as_object_mut());
        let keys = set.map(|set| set.entry("keys").or_insert_with(|| json!([])));
        if let Some(list) = keys.and_then(Value::as_array_mut) {
            for (row, own) in changes {
                list.retain(|entry| row_of(entry).as_ref() != Some(&row));
                let own = own.map(|keys| keys.map(|chord| layout.place(chord)));
                list.extend(own.map(|places| entry(&row, places)));
            }
        }
        self.store_keys(&stored);
    }
}

/// The settings of [`KEYS_SET`].
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeysSetSettings {
    /// `standard`, or the id of an own set.
    pub id: String,
}

/// The settings of [`KEYS_RENAME`].
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeysRenameSettings {
    pub name: String,
}

/// The settings of [`KEYS_GIVE`].
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeysGiveSettings {
    pub row: RowId,
    /// The text of a chord (`Primary+Shift+K`), the key by its letter or sign; empty, no keys.
    pub keys: String,
    /// Takes them from the row that holds them; else that is an error.
    #[serde(default)]
    pub take: bool,
}

/// The settings of [`KEYS_BACK`].
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeysBackSettings {
    pub row: RowId,
    /// As in [`KeysGiveSettings`].
    #[serde(default)]
    pub take: bool,
}

/// A command over the chosen set.
macro_rules! keys_command {
    ($name:ident, $id:expr, $settings:ty, |$session:ident, $with:ident| $act:expr) => {
        struct $name;

        impl Command for $name {
            type Settings = $settings;
            type Output = NoOutput;

            fn spec(&self) -> Spec {
                Spec::new($id)
            }

            fn run(&self, cx: &mut RunContext<'_>, $with: $settings) -> Result<NoOutput, Error> {
                let $session = cx.session();
                $act?;
                Ok(NoOutput {})
            }
        }
    };
}

keys_command!(Choose, KEYS_SET, KeysSetSettings, |s, with| s
    .choose_keys(&with.id));
keys_command!(Duplicate, KEYS_DUPLICATE, NoSettings, |s, _with| {
    s.duplicate_keys();
    Ok::<(), Error>(())
});
keys_command!(Rename, KEYS_RENAME, KeysRenameSettings, |s, with| s
    .rename_keys(&with.name));
keys_command!(Delete, KEYS_DELETE, NoSettings, |s, _with| s.delete_keys());
keys_command!(Give, KEYS_GIVE, KeysGiveSettings, |s, with| {
    let keys = match with.keys.as_str() {
        "" => None,
        text => {
            Some(Chord::read(text).ok_or_else(|| Error::new("keys.unknown").arg("what", text))?)
        }
    };
    let changes = s.shortcuts.give(&with.row, keys, with.take)?;
    s.change_keys(changes);
    Ok::<(), Error>(())
});
keys_command!(Back, KEYS_BACK, KeysBackSettings, |s, with| {
    let changes = s.shortcuts.back(&with.row, with.take)?;
    s.change_keys(changes);
    Ok::<(), Error>(())
});

pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(Choose)?;
    r.command(Duplicate)?;
    r.command(Rename)?;
    r.command(Delete)?;
    r.command(Give)?;
    r.command(Back)
}

#[cfg(test)]
#[path = "key_sets_tests.rs"]
mod tests;
