//! The person's sets of keyboard shortcuts in the application
//! settings: the session stores what [`KeySets`](ifpdf_program::key_sets::KeySets) makes of them,
//! and the commands change them.

use std::path::PathBuf;
use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use ifpdf_program::key_file;
use ifpdf_program::key_sets::{KeySet, KeysNote, Stored};

use super::open_files::write_whole;
use super::{RunContext, Session, WindowRequest};
use crate::Error;
use crate::extension::{Invocation, Registrar};
use crate::jobs::{JobHandle, Jobs};
use crate::keys::{Chord, Platform};
use crate::layout::Layout;
use crate::ready_sets::keyed;
use crate::registry::{Command, CommandId, NoOutput, NoSettings, Spec};
use crate::shortcuts::{Change, Declared, RowId, Shortcuts};

/// Chooses a set of keys by its id, a ready one's ([`Session::ready_key_sets`]) or an own one's.
pub const KEYS_SET: CommandId = CommandId::new("app.keys.set");
/// Copies the chosen set and chooses the copy.
pub const KEYS_DUPLICATE: CommandId = CommandId::new("app.keys.duplicate");
/// Renames the chosen own set.
pub const KEYS_RENAME: CommandId = CommandId::new("app.keys.rename");
/// Deletes the chosen own set; Standard is chosen.
pub const KEYS_DELETE: CommandId = CommandId::new("app.keys.delete");
/// Gives a row keys, or none.
pub const KEYS_GIVE: CommandId = CommandId::new("app.keys.give");
/// Brings a row's Standard keys back.
pub const KEYS_BACK: CommandId = CommandId::new("app.keys.back");
/// Writes an own set to a file; without a path it asks where by the system's dialog.
pub const KEYS_EXPORT: CommandId = CommandId::new("app.keys.export");
/// Adds the set of a file and chooses it; without a path it asks for one by the system's dialog.
pub const KEYS_IMPORT: CommandId = CommandId::new("app.keys.import");

impl Session {
    /// Sets the system whose keys are in effect; at first the one View runs on. A test of another
    /// system's menu asks that system's map.
    pub fn set_platform(&mut self, platform: Platform) {
        self.keys.set_platform(platform);
        self.remake_shortcuts();
    }

    /// Sets the keyboard layout in effect, as the system tells it: the names of the keys and the
    /// keys themselves follow. The first one, whatever it is, ends the wait of
    /// [`Session::tell_unread_keys`].
    pub fn set_layout(&mut self, layout: Layout) {
        self.keys.set_layout(layout);
        self.remake_shortcuts();
        self.tell_unread_keys();
    }

    /// Takes the rows a key can run, as registered: commands cannot see the registrar.
    pub(crate) fn declare_shortcuts(&mut self, registrar: &Registrar) {
        self.keys.declare(Declared::of(&keyed(registrar)));
        self.remake_shortcuts();
    }

    /// The map of the keys in effect. Another `Arc` is another map.
    pub fn shortcuts(&self) -> &Arc<Shortcuts> {
        self.keys.map()
    }

    /// The person's own sets, in their order.
    pub fn key_sets(&self) -> Vec<KeySet> {
        let own = self.keys.own_sets(&self.stored_keys());
        own.map(|(_, set)| set).collect()
    }

    /// The ready sets in the list's order, Standard the first: each its id and the message of its
    /// name.
    pub fn ready_key_sets(&self) -> impl Iterator<Item = (&'static str, &'static str)> + use<> {
        self.keys.ready_sets()
    }

    /// The id of the set in effect, ready or own.
    pub fn key_set_id(&self) -> String {
        self.keys.id(&self.stored_keys())
    }

    /// The own set in effect; none: a ready one.
    pub fn key_set(&self) -> Option<KeySet> {
        self.keys.own(&self.stored_keys())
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
        self.put_keys_note_away();
    }

    /// What is to be told of a set's file.
    pub fn keys_note(&self) -> Option<&KeysNote> {
        self.keys.note()
    }

    /// The Settings window shows the note now.
    pub fn keys_note_shown(&mut self) {
        self.keys.note_shown();
    }

    /// The note goes, if it has been shown: it was put away, or what it told of is past.
    pub fn put_keys_note_away(&mut self) {
        self.keys.put_note_away();
    }

    /// Makes the map anew, and another one only where something in it changed.
    pub(crate) fn remake_shortcuts(&mut self) {
        let made = (self.keys).made(&self.stored_keys(), |id| self.offers(id));
        self.keys.put(made);
    }

    /// Tells the stored keys without effect in the log, once both the store is read and a layout is
    /// known.
    pub(super) fn tell_unread_keys(&mut self) {
        let stored = self.stored_keys();
        self.keys.tell_unread(&stored);
    }

    fn choose_keys(&mut self, id: &str) -> Result<(), Error> {
        let stored = self.keys.choose(self.stored_keys(), id)?;
        self.store_keys(&stored);
        Ok(())
    }

    fn duplicate_keys(&mut self) {
        let stored = (self.keys).duplicate(self.stored_keys(), &self.start.language);
        self.store_keys(&stored);
    }

    fn rename_keys(&mut self, name: &str) -> Result<(), Error> {
        if let Some(stored) = self.keys.rename(self.stored_keys(), name)? {
            self.store_keys(&stored);
        }
        Ok(())
    }

    fn delete_keys(&mut self) -> Result<(), Error> {
        let stored = self.keys.delete(self.stored_keys())?;
        self.store_keys(&stored);
        Ok(())
    }

    /// Writes the set at its place to `path` in a job.
    fn export_keys(&mut self, set: (usize, KeySet), path: PathBuf, jobs: &Jobs) {
        let (stored, open) = (self.stored_keys(), self.open_files());
        (self.keys).export(&stored, set, jobs, move |text, stop| {
            write_whole(&open, &path, text, "keys.write", stop)
        });
    }

    /// The key sets being written to files, taken out: the program ends.
    pub(crate) fn take_key_exports(&mut self) -> Vec<JobHandle> {
        self.keys.take_exports()
    }

    /// The key sets being written to files.
    pub(crate) fn key_exports(&self) -> &[JobHandle] {
        self.keys.exports()
    }

    /// Whether an export failed since the last call.
    pub(crate) fn take_failed_export(&mut self) -> bool {
        self.keys.take_failed()
    }

    /// Whether a key set is being written to a file.
    pub(crate) fn exporting_keys(&self) -> bool {
        !self.keys.exports().is_empty()
    }

    /// Takes the files that are read or written.
    pub(super) fn poll_key_files(&mut self) -> bool {
        let (changed, file) = self.keys.poll();
        if let Some(file) = file {
            let stored = (self.keys).add(self.stored_keys(), &file, &self.start.language);
            self.store_keys(&stored);
            self.keys.tell_idle(&file);
        }
        changed
    }

    /// Changes the chosen set, of a ready one a copy made now.
    fn change_keys(&mut self, changes: Vec<Change>) {
        if changes.is_empty() {
            return;
        }
        let stored = (self.keys).change(self.stored_keys(), changes, &self.start.language);
        self.store_keys(&stored);
    }
}

/// The settings of [`KEYS_SET`].
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeysSetSettings {
    /// A ready set's id (`standard`, `prepress-viewer`, `prepress-editor`, `tool-letters`), or an
    /// own one's.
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

/// The settings of [`KEYS_EXPORT`].
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeysExportSettings {
    /// The id of an own set; absent, the chosen one.
    #[serde(default)]
    pub id: Option<String>,
    /// Where the set is written, never over a file open in View; absent, the save dialog asks.
    #[serde(default)]
    pub path: Option<String>,
}

/// The settings of [`KEYS_IMPORT`]: the file's path; absent, the system's dialog asks for it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeysImportSettings {
    #[serde(default)]
    pub path: Option<String>,
}

struct Export;

impl Command for Export {
    type Settings = KeysExportSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(KEYS_EXPORT).application()
    }

    fn run(&self, cx: &mut RunContext<'_>, with: KeysExportSettings) -> Result<NoOutput, Error> {
        let session = cx.session();
        let set = (session.keys).own_set(&session.stored_keys(), with.id.as_deref())?;
        if let Some(path) = with.path {
            let (session, jobs) = cx.session_and_jobs();
            session.export_keys(set, PathBuf::from(path), jobs);
        } else if let Some(window) = cx.window() {
            // The set the dialog names is the one written, whatever is chosen by its answer.
            let (_, set) = set;
            let name = key_file::file_name(cx.session().program(), &set.name);
            cx.request(WindowRequest::SaveFile {
                window,
                invocation: Invocation {
                    id: KEYS_EXPORT.as_str().to_string(),
                    settings: json!({ "id": set.id }),
                },
                key: "path",
                name,
            });
        }
        Ok(NoOutput {})
    }
}

struct Import;

impl Command for Import {
    type Settings = KeysImportSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(KEYS_IMPORT).application()
    }

    fn run(&self, cx: &mut RunContext<'_>, with: KeysImportSettings) -> Result<NoOutput, Error> {
        if let Some(path) = with.path {
            let (session, jobs) = cx.session_and_jobs();
            session.keys.import(PathBuf::from(path), jobs);
        } else if let Some(window) = cx.window() {
            cx.request(WindowRequest::OpenFile {
                window,
                invocation: Invocation::bare(KEYS_IMPORT.as_str()),
                key: "path",
                extensions: &["json"],
                several: false,
            });
        }
        Ok(NoOutput {})
    }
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
    let changes = s.shortcuts().give(&with.row, keys, with.take)?;
    s.change_keys(changes);
    Ok::<(), Error>(())
});
keys_command!(Back, KEYS_BACK, KeysBackSettings, |s, with| {
    let changes = s.shortcuts().back(&with.row, with.take)?;
    s.change_keys(changes);
    Ok::<(), Error>(())
});

pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(Choose)?;
    r.command(Duplicate)?;
    r.command(Rename)?;
    r.command(Delete)?;
    r.command(Give)?;
    r.command(Back)?;
    r.command(Export)?;
    r.command(Import)
}

#[cfg(test)]
#[path = "key_sets_tests.rs"]
mod tests;
