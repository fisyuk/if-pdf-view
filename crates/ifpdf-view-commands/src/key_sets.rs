//! The person's sets of keyboard shortcuts: read piece by piece from
//! the application settings and written back whole, whatever in them this build does not know; the
//! commands that change them; and the map in effect, made anew as they change.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::key_file::{self, KeyFile, Refused};
use super::open_files::write_whole;
use super::{RunContext, Session, WindowRequest};
use crate::Error;
use crate::extension::{Invocation, Registrar};
use crate::jobs::{Job, JobError, JobHandle, Jobs};
use crate::keys::{Chord, Platform};
use crate::layout::Layout;
use crate::methods::clean_name;
use crate::ready_sets::{READY_SETS, ReadySet};
use crate::registry::{Command, CommandId, NoOutput, NoSettings, Spec};
use crate::shortcuts::{Change, Declared, OwnKeys, RowId, Shortcuts};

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

/// The id of the ready set Standard. Own sets have numbers.
pub const STANDARD: &str = "standard";

/// How many entries of a set without effect the log shows.
const TOLD: usize = 8;

/// An own set of keys as the bar shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeySet {
    pub id: String,
    pub name: String,
    /// It has entries: deleting it loses work.
    pub filled: bool,
}

/// Whether `id` is a ready set's.
fn is_ready(id: &str) -> bool {
    id == STANDARD || ReadySet::of(id).is_some()
}

/// The sets among the stored `key_sets`, each with its place there: one that has no id and no name,
/// or whose keys are no list, is none, and so is one of a ready set's id or a second one of the
/// same id.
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
        if !is_ready(id) && !sets.iter().any(|(_, before)| before.id == id) {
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

/// What the Settings window tells of a set's file.
#[derive(Clone, Debug, PartialEq)]
pub enum KeysNote {
    /// Of the `of` entries of an imported set that give keys `idle` have no effect here; the first
    /// `rows` of them that View knows, on any system.
    Idle {
        idle: usize,
        of: usize,
        rows: Vec<RowId>,
    },
    /// Why an import or an export failed.
    Failed(Error),
}

/// How many rows without effect a note names.
const NAMED: usize = 3;

/// The files of sets on their way, and the one note, of the last of them that has something to tell.
#[derive(Default)]
pub(crate) struct KeyFiles {
    /// The import's read, and its file's name.
    import: Option<(String, JobHandle)>,
    exports: Vec<JobHandle>,
    /// An export failed, and the program's end has not asked yet ([`Session::take_failed_save`]).
    failed: bool,
    note: Option<KeysNote>,
    /// The Settings window has shown the note.
    shown: bool,
}

impl KeyFiles {
    /// Whether a file is read or written.
    pub(crate) fn busy(&self) -> bool {
        self.import.is_some() || !self.exports.is_empty()
    }

    fn tell(&mut self, note: KeysNote) {
        (self.note, self.shown) = (Some(note), false);
    }
}

/// Reads at most one byte over the limit, so a larger file is refused by its size.
fn read_file(path: &Path) -> Result<KeyFile, Refused> {
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path).map_err(|_| Refused::Read)?;
    let limit = u64::try_from(key_file::FILE_BYTES).unwrap_or(u64::MAX) + 1;
    (file.take(limit).read_to_end(&mut bytes)).map_err(|_| Refused::Read)?;
    key_file::read(&bytes)
}

/// The two stored fields of the application settings.
#[derive(Clone, Debug, PartialEq)]
struct Stored {
    chosen: Value,
    sets: Value,
}

impl Stored {
    /// The place of the chosen own set; none: a ready one is in effect.
    fn at(&self) -> Option<usize> {
        let id = self.chosen.as_str()?;
        (sets(&self.sets).into_iter()).find_map(|(at, set)| (set.id == id).then_some(at))
    }

    /// The chosen ready set; none: an own one, or Standard.
    fn ready(&self) -> Option<&'static ReadySet> {
        ReadySet::of(self.chosen.as_str()?)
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

    /// The ready sets in the list's order, Standard the first: each its id and the message of its
    /// name.
    pub fn ready_key_sets(&self) -> impl Iterator<Item = (&'static str, &'static str)> + use<> {
        let ready = READY_SETS.iter().map(|set| (set.id, set.name));
        std::iter::once((STANDARD, "keys-standard")).chain(ready)
    }

    /// The id of the set in effect, ready or own.
    pub fn key_set_id(&self) -> String {
        let ready = || self.stored_keys().ready().map_or(STANDARD, |set| set.id);
        (self.key_set()).map_or_else(|| ready().to_string(), |set| set.id)
    }

    /// The own set in effect; none: a ready one.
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
        self.put_keys_note_away();
    }

    /// What is to be told of a set's file.
    pub fn keys_note(&self) -> Option<&KeysNote> {
        self.key_files.note.as_ref()
    }

    /// The Settings window shows the note now.
    pub fn keys_note_shown(&mut self) {
        self.key_files.shown = self.key_files.note.is_some();
    }

    /// The note goes, if it has been shown: it was put away, or what it told of is past.
    pub fn put_keys_note_away(&mut self) {
        if std::mem::take(&mut self.key_files.shown) {
            self.key_files.note = None;
        }
    }

    /// Makes the map anew, and another one only where something in it changed.
    pub(crate) fn remake_shortcuts(&mut self) {
        let stored = self.stored_keys();
        let layout = self.layout.clone().unwrap_or_default();
        let own: Vec<OwnKeys> = match stored.at() {
            Some(at) => entries(&stored.sets, at).iter().filter_map(read).collect(),
            None => self.ready_entries(&stored, &layout),
        };
        let offered = |id: &str| self.offers(id);
        let made = Shortcuts::made(&self.declared_keys, offered, self.platform, &layout, &own);
        if made != *self.shortcuts {
            self.shortcuts = Arc::new(made);
        }
    }

    /// The entries of the ready set in effect for this system, as an own set stores them: by the
    /// places its keys have on `layout`. None for Standard.
    fn ready_entries(&self, stored: &Stored, layout: &Layout) -> Vec<OwnKeys> {
        let entries = (stored.ready().into_iter()).flat_map(|set| set.entries(self.platform));
        entries
            .map(|own| OwnKeys {
                keys: own.keys.map(|chord| layout.place(chord)),
                ..own
            })
            .collect()
    }

    /// Adds an own set made of the ready one in effect, its entries written out, and chooses it.
    fn add_copy(&self, stored: &mut Stored) {
        let own = self.ready_entries(stored, self.shortcuts.layout());
        let keys = own.iter().map(|own| entry(&own.row, own.keys)).collect();
        stored.add(&self.first_name(), keys);
    }

    /// The stored pieces without effect in the log, at the start, a line for each set: they are kept,
    /// and an ordinary thing in a set of another system. Once both the store is read and a layout is
    /// known, for the layout may give a chord its effect.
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
        let ready = chosen.as_str().is_some_and(is_ready);
        if !chosen.is_null() && !ready && self.key_set().is_none() {
            tracing::warn!(%chosen, "the chosen key set is not stored: Standard's keys");
        }
        for (at, set) in read_sets {
            let acts = |entry: &Value| {
                let own = read(entry);
                own.is_some_and(|own| self.shortcuts.may_hold(&own))
            };
            let idle: Vec<&Value> = (entries(stored, at).iter())
                .filter(|entry| !acts(entry))
                .collect();
            if !idle.is_empty() {
                let first: Vec<String> = idle.iter().take(TOLD).map(|e| e.to_string()).collect();
                let (count, first) = (idle.len(), first.join(", "));
                tracing::warn!(set = %set.name, count, %first, "stored keys without effect: kept");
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

    /// The name of a set made from a ready one, in the language now.
    fn first_name(&self) -> String {
        let name = self.declared_keys.own_name(&self.start.language);
        self.free_name(name, None)
    }

    fn choose_keys(&mut self, id: &str) -> Result<(), Error> {
        let mut stored = self.stored_keys();
        stored.chosen = match id {
            STANDARD => Value::Null,
            id if is_ready(id) || self.key_sets().iter().any(|set| set.id == id) => Value::from(id),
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
            _ => self.add_copy(&mut stored),
        }
        self.store_keys(&stored);
    }

    fn rename_keys(&mut self, name: &str) -> Result<(), Error> {
        let mut stored = self.stored_keys();
        let at = stored.at().ok_or_else(|| Error::new("keys.ready"))?;
        let Some(name) = clean_name(name) else {
            return Ok(());
        };
        let name = self.free_name(&name, Some(at));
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

    /// The own set `id`, the chosen one for none, and its place.
    fn own_set(&self, id: Option<&str>) -> Result<(usize, KeySet), Error> {
        let chosen = self.key_set().map(|set| set.id);
        let id = id.or(chosen.as_deref()).unwrap_or(STANDARD);
        if is_ready(id) {
            return Err(Error::new("keys.ready"));
        }
        (sets(&self.start.key_sets).into_iter())
            .find(|(_, set)| set.id == id)
            .ok_or_else(|| Error::new("keys.unknown").arg("what", id))
    }

    /// Writes the set at `at` to `path` in a job.
    fn export_keys(&mut self, (at, set): (usize, KeySet), path: PathBuf, jobs: &Jobs) {
        let keys = entries(&self.start.key_sets, at).to_vec();
        let open = self.open_files();
        let handle = jobs.spawn(Job::new(move |stop| {
            let text = key_file::write(&set.name, &keys);
            write_whole(&open, &path, text.as_bytes(), "keys.write", stop)
                .map_err(JobError::Failed)?;
            Ok(Box::new(keys.len()))
        }));
        self.key_files.exports.push(handle);
    }

    /// Reads the set of the file at `path` in a job, in the place of an import on its way.
    fn import_keys(&mut self, path: PathBuf, jobs: &Jobs) {
        if let Some((_, former)) = self.key_files.import.take() {
            former.stop();
        }
        let name = path.file_name().unwrap_or(path.as_os_str());
        let name = name.to_string_lossy().into_owned();
        let handle = jobs.spawn(Job::new(move |_| Ok(Box::new(read_file(&path)))));
        self.key_files.import = Some((name, handle));
    }

    /// The key sets being written to files, taken out: the program ends.
    pub(crate) fn take_key_exports(&mut self) -> Vec<JobHandle> {
        std::mem::take(&mut self.key_files.exports)
    }

    /// The key sets being written to files.
    pub(crate) fn key_exports(&self) -> &[JobHandle] {
        &self.key_files.exports
    }

    /// Whether an export failed since the last call.
    pub(crate) fn take_failed_export(&mut self) -> bool {
        std::mem::take(&mut self.key_files.failed)
    }

    /// Whether a key set is being written to a file.
    pub(crate) fn exporting_keys(&self) -> bool {
        !self.key_files.exports.is_empty()
    }

    /// Takes the files that are read or written.
    pub(super) fn poll_key_files(&mut self) -> bool {
        let mut changed = false;
        for handle in std::mem::take(&mut self.key_files.exports) {
            let Some(result) = handle.try_result() else {
                self.key_files.exports.push(handle);
                continue;
            };
            changed = true;
            match result {
                Ok(count) => {
                    let entries = count.downcast::<usize>().map_or(0, |count| *count);
                    tracing::info!(entries, "a key set is exported");
                }
                Err(error) => {
                    let error = error.to_error();
                    tracing::warn!(code = error.code, "a key set is not exported");
                    self.key_files.failed = true;
                    self.key_files.tell(KeysNote::Failed(error));
                }
            }
        }
        if let Some((name, handle)) = self.key_files.import.take() {
            let Some(result) = handle.try_result() else {
                self.key_files.import = Some((name, handle));
                return changed;
            };
            changed = true;
            let read = (result.ok())
                .and_then(|any| any.downcast::<Result<KeyFile, Refused>>().ok())
                .map_or(Err(Refused::Read), |read| *read);
            match read {
                Ok(file) => self.add_keys(&file),
                Err(refused) => {
                    let error = match refused {
                        Refused::Read => Error::new("keys.read"),
                        Refused::Large => Error::new("keys.large"),
                        Refused::Form => Error::new("keys.form"),
                        Refused::Newer => Error::new("keys.newer"),
                    };
                    tracing::warn!(code = error.code, "a key set is not imported");
                    let error = error.arg("file", name);
                    self.key_files.tell(KeysNote::Failed(error));
                }
            }
        }
        changed
    }

    /// Adds the set of a file, chooses it and tells what of it has no effect here.
    fn add_keys(&mut self, file: &KeyFile) {
        let name = match &file.name {
            Some(name) => self.free_name(name, None),
            None => self.first_name(),
        };
        let mut stored = self.stored_keys();
        stored.add(&name, file.keys.clone());
        self.store_keys(&stored);

        let map = &self.shortcuts;
        let (mut idle, mut of, mut rows) = (file.dropped, file.dropped, Vec::new());
        for entry in &file.keys {
            let text = entry.get("keys").and_then(Value::as_str);
            let (Some(row), Some(text)) = (row_of(entry), text.filter(|text| !text.is_empty()))
            else {
                continue;
            };
            of += 1;
            let keys = Chord::read(text).map(|place| map.layout().key(place));
            if keys.is_some() && map.row(&row).is_some_and(|row| row.keys == keys) {
                continue;
            }
            idle += 1;
            if rows.len() < NAMED && self.declared_keys.knows(&row) {
                rows.push(row);
            }
        }
        tracing::info!(entries = file.keys.len(), idle, "a key set is imported");
        if idle > 0 {
            self.key_files.tell(KeysNote::Idle { idle, of, rows });
        }
    }

    /// Changes the chosen set, of a ready one a copy made now: a changed entry goes to its end.
    fn change_keys(&mut self, changes: Vec<Change>) {
        if changes.is_empty() {
            return;
        }
        let layout = self.shortcuts.layout().clone();
        let mut stored = self.stored_keys();
        if stored.at().is_none() {
            self.add_copy(&mut stored);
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
        let set = cx.session().own_set(with.id.as_deref())?;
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
            session.import_keys(PathBuf::from(path), jobs);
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
    r.command(Back)?;
    r.command(Export)?;
    r.command(Import)
}

#[cfg(test)]
#[path = "key_sets_tests.rs"]
mod tests;
