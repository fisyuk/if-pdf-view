//! A person's sets of keyboard shortcuts: read piece by piece from
//! the stored settings and given back whole, whatever in them this build does not know; the files of
//! the sets; and the map in effect, made anew as they change.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::Error;
use crate::clean::clean_name;
use crate::jobs::{Job, JobError, JobHandle, JobStop, Jobs};
use crate::key_file::{self, KeyFile, Refused};
use crate::keys::{Chord, Platform};
use crate::layout::Layout;
use crate::ready_set::ReadySet;
use crate::shortcuts::{Change, Declared, OwnKeys, RowId, Shortcuts};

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
struct KeyFiles {
    /// The import's read, and its file's name.
    import: Option<(String, JobHandle)>,
    exports: Vec<JobHandle>,
    /// An export failed, and the program's end has not asked yet ([`KeySets::take_failed`]).
    failed: bool,
    note: Option<KeysNote>,
    /// The Settings window has shown the note.
    shown: bool,
}

impl KeyFiles {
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

/// The stored pieces of the application settings, `key_set` and `key_sets`, whatever in them this
/// build does not know.
#[derive(Clone, Debug, PartialEq)]
#[doc(hidden)]
pub struct Stored {
    pub chosen: Value,
    pub sets: Value,
}

impl Stored {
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

/// The sets of keys of a program: the ready ones it hands in, the system and the keyboard's layout,
/// the declared rows, the map in effect and the files of sets on their way. The program stores: it
/// gives the stored pieces and gets them back changed.
#[doc(hidden)]
pub struct KeySets {
    /// The ready sets after Standard, in the order they are listed.
    ready: &'static [ReadySet],
    /// The system whose keys are in effect, its keyboard layout once told, the rows a key can run, and
    /// the map of them with the chosen set, made anew only as one of them changes.
    platform: Platform,
    layout: Option<Layout>,
    declared: Arc<Declared>,
    map: Arc<Shortcuts>,
    /// The stored keys without effect are still to be told in the log.
    untold: bool,
    /// The files of key sets on their way, and what is told of the last one.
    files: KeyFiles,
}

#[doc(hidden)]
impl KeySets {
    /// No row is declared yet; the system is the one the program runs on.
    pub fn new(ready: &'static [ReadySet]) -> KeySets {
        KeySets {
            ready,
            platform: Platform::current(),
            layout: None,
            declared: Arc::default(),
            map: Arc::default(),
            untold: false,
            files: KeyFiles::default(),
        }
    }

    /// The system whose keys are in effect.
    pub fn platform(&self) -> Platform {
        self.platform
    }

    /// The map is to be made anew after this ([`KeySets::made`]), as after the next two.
    pub fn set_platform(&mut self, platform: Platform) {
        self.platform = platform;
    }

    pub fn set_layout(&mut self, layout: Layout) {
        self.layout = Some(layout);
    }

    /// Takes the rows a key can run.
    pub fn declare(&mut self, declared: Declared) {
        self.declared = Arc::new(declared);
    }

    /// The map of the keys in effect. Another `Arc` is another map.
    pub fn map(&self) -> &Arc<Shortcuts> {
        &self.map
    }

    /// The map of `stored` with the rows `offered` says are there.
    pub fn made(&self, stored: &Stored, offered: impl Fn(&str) -> bool) -> Shortcuts {
        let layout = self.layout.clone().unwrap_or_default();
        let own: Vec<OwnKeys> = match self.at(stored) {
            Some(at) => entries(&stored.sets, at).iter().filter_map(read).collect(),
            None => self.ready_entries(stored, &layout),
        };
        Shortcuts::made(&self.declared, offered, self.platform, &layout, &own)
    }

    /// Puts `made` in effect, another map only where something in it changed.
    pub fn put(&mut self, made: Shortcuts) {
        if made != *self.map {
            self.map = Arc::new(made);
        }
    }

    /// The ready sets in the list's order, Standard the first: each its id and the message of its
    /// name.
    pub fn ready_sets(&self) -> impl Iterator<Item = (&'static str, &'static str)> + use<> {
        let ready = self.ready.iter().map(|set| (set.id, set.name));
        std::iter::once((STANDARD, "keys-standard")).chain(ready)
    }

    /// The set of the id `id`.
    fn ready_set(&self, id: &str) -> Option<&'static ReadySet> {
        self.ready.iter().find(|set| set.id == id)
    }

    /// Whether `id` is a ready set's.
    fn is_ready(&self, id: &str) -> bool {
        id == STANDARD || self.ready_set(id).is_some()
    }

    /// The sets among the stored `key_sets`, each with its place there: one that has no id and no name,
    /// or whose keys are no list, is none, and so is one of a ready set's id or a second one of the
    /// same id.
    fn sets(&self, stored: &Value) -> Vec<(usize, KeySet)> {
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
            if !self.is_ready(id) && !sets.iter().any(|(_, before)| before.id == id) {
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

    /// The own sets, in their order, each with its place among the stored ones.
    pub fn own_sets(&self, stored: &Stored) -> impl Iterator<Item = (usize, KeySet)> + use<> {
        self.sets(&stored.sets).into_iter()
    }

    /// The place of the chosen own set; none: a ready one is in effect.
    fn at(&self, stored: &Stored) -> Option<usize> {
        let id = stored.chosen.as_str()?;
        (self.own_sets(stored)).find_map(|(at, set)| (set.id == id).then_some(at))
    }

    /// The chosen ready set; none: an own one, or Standard.
    fn chosen_ready(&self, stored: &Stored) -> Option<&'static ReadySet> {
        self.ready_set(stored.chosen.as_str()?)
    }

    /// The id of the set in effect, ready or own.
    pub fn id(&self, stored: &Stored) -> String {
        let ready = || self.chosen_ready(stored).map_or(STANDARD, |set| set.id);
        (self.own(stored)).map_or_else(|| ready().to_string(), |set| set.id)
    }

    /// The own set in effect; none: a ready one.
    pub fn own(&self, stored: &Stored) -> Option<KeySet> {
        let id = stored.chosen.as_str()?;
        (self.own_sets(stored)).find_map(|(_, set)| (set.id == id).then_some(set))
    }

    /// The own set `id`, the chosen one for none, and its place.
    pub fn own_set(&self, stored: &Stored, id: Option<&str>) -> Result<(usize, KeySet), Error> {
        let chosen = self.own(stored).map(|set| set.id);
        let id = id.or(chosen.as_deref()).unwrap_or(STANDARD);
        if self.is_ready(id) {
            return Err(Error::new("keys.ready"));
        }
        (self.own_sets(stored))
            .find(|(_, set)| set.id == id)
            .ok_or_else(|| Error::new("keys.unknown").arg("what", id))
    }

    /// The entries of the ready set in effect for this system, as an own set stores them: by the
    /// places its keys have on `layout`. None for Standard.
    fn ready_entries(&self, stored: &Stored, layout: &Layout) -> Vec<OwnKeys> {
        let ready = self.chosen_ready(stored).into_iter();
        let entries = ready.flat_map(|set| set.entries(self.platform));
        entries
            .map(|own| OwnKeys {
                keys: own.keys.map(|chord| layout.place(chord)),
                ..own
            })
            .collect()
    }

    /// Adds an own set made of the ready one in effect, its entries written out, and chooses it.
    fn add_copy(&self, stored: &mut Stored, language: &str) {
        let own = self.ready_entries(stored, self.map.layout());
        let keys = own.iter().map(|own| entry(&own.row, own.keys)).collect();
        stored.add(&self.first_name(stored, language), keys);
    }

    /// The stored pieces are read: those without effect are to be told ([`KeySets::tell_unread`]).
    pub fn tell_unread_later(&mut self) {
        self.untold = true;
    }

    /// The stored pieces without effect in the log, at the start, a line for each set: they are kept,
    /// and an ordinary thing in a set of another system. Once both the store is read and a layout is
    /// known, for the layout may give a chord its effect.
    pub fn tell_unread(&mut self, stored: &Stored) {
        if self.layout.is_none() || !std::mem::take(&mut self.untold) {
            return;
        }
        let Stored { chosen, sets } = stored;
        let read_sets = self.sets(sets);
        if !sets.is_null() && !sets.is_array() {
            tracing::warn!("the stored key sets are no list: Standard's keys");
        }
        let none = (sets.as_array().map_or(0, Vec::len)).saturating_sub(read_sets.len());
        if none > 0 {
            tracing::warn!(none, "stored key sets that are none: kept, not shown");
        }
        let ready = chosen.as_str().is_some_and(|id| self.is_ready(id));
        if !chosen.is_null() && !ready && self.own(stored).is_none() {
            tracing::warn!(%chosen, "the chosen key set is not stored: Standard's keys");
        }
        for (at, set) in read_sets {
            let acts = |entry: &Value| {
                let own = read(entry);
                own.is_some_and(|own| self.map.may_hold(&own))
            };
            let idle: Vec<&Value> = (entries(sets, at).iter())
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
    fn free_name(&self, stored: &Stored, name: &str, but: Option<usize>) -> String {
        let own = self.sets(&stored.sets);
        let taken = |name: &str| {
            self.declared.ready_names().any(|ready| ready == name)
                || (own.iter()).any(|(at, set)| Some(*at) != but && set.name == name)
        };
        let numbered = (2_u32..).map(|number| format!("{name} {number}"));
        (std::iter::once(name.to_string()).chain(numbered))
            .find(|name| !taken(name))
            .unwrap_or_default()
    }

    /// The name of a set made from a ready one, in `language`.
    fn first_name(&self, stored: &Stored, language: &str) -> String {
        self.free_name(stored, self.declared.own_name(language), None)
    }

    /// Chooses the set `id`.
    pub fn choose(&self, mut stored: Stored, id: &str) -> Result<Stored, Error> {
        stored.chosen = match id {
            STANDARD => Value::Null,
            id if self.is_ready(id) || self.own_sets(&stored).any(|(_, set)| set.id == id) => {
                Value::from(id)
            }
            id => return Err(Error::new("keys.unknown").arg("what", id)),
        };
        Ok(stored)
    }

    /// Copies the chosen set and chooses the copy, one of a ready set named in `language`.
    pub fn duplicate(&self, mut stored: Stored, language: &str) -> Stored {
        match (self.at(&stored), self.own(&stored)) {
            (Some(at), Some(set)) => {
                let keys = entries(&stored.sets, at).to_vec();
                let name = self.free_name(&stored, &set.name, None);
                stored.add(&name, keys);
            }
            _ => self.add_copy(&mut stored, language),
        }
        stored
    }

    /// Renames the chosen own set; none: nothing of `name` is left.
    pub fn rename(&self, mut stored: Stored, name: &str) -> Result<Option<Stored>, Error> {
        let at = self.at(&stored).ok_or_else(|| Error::new("keys.ready"))?;
        let Some(name) = clean_name(name) else {
            return Ok(None);
        };
        let name = self.free_name(&stored, &name, Some(at));
        if let Some(set) = stored.sets.get_mut(at).and_then(Value::as_object_mut) {
            set.insert("name".to_string(), Value::String(name));
        }
        Ok(Some(stored))
    }

    /// Deletes the chosen own set; Standard is chosen.
    pub fn delete(&self, mut stored: Stored) -> Result<Stored, Error> {
        let at = self.at(&stored).ok_or_else(|| Error::new("keys.ready"))?;
        if let Some(list) = stored.sets.as_array_mut() {
            list.remove(at);
        }
        stored.chosen = Value::Null;
        Ok(stored)
    }

    /// Changes the chosen set, of a ready one a copy made now and named in `language`: a changed
    /// entry goes to its end.
    pub fn change(&self, mut stored: Stored, changes: Vec<Change>, language: &str) -> Stored {
        let layout = self.map.layout();
        if self.at(&stored).is_none() {
            self.add_copy(&mut stored, language);
        }
        let set = (self.at(&stored)).and_then(|at| stored.sets.get_mut(at)?.as_object_mut());
        let keys = set.map(|set| set.entry("keys").or_insert_with(|| json!([])));
        if let Some(list) = keys.and_then(Value::as_array_mut) {
            for (row, own) in changes {
                list.retain(|entry| row_of(entry).as_ref() != Some(&row));
                let own = own.map(|keys| keys.map(|chord| layout.place(chord)));
                list.extend(own.map(|places| entry(&row, places)));
            }
        }
        stored
    }

    /// Writes the set at `at` in a job by `write`, which brings its own error.
    pub fn export(
        &mut self,
        stored: &Stored,
        (at, set): (usize, KeySet),
        jobs: &Jobs,
        write: impl FnOnce(&[u8], &JobStop) -> Result<(), Error> + Send + 'static,
    ) {
        let keys = entries(&stored.sets, at).to_vec();
        let handle = jobs.spawn(Job::new(move |stop| {
            let text = key_file::write(&set.name, &keys);
            write(text.as_bytes(), stop).map_err(JobError::Failed)?;
            Ok(Box::new(keys.len()))
        }));
        self.files.exports.push(handle);
    }

    /// Reads the set of the file at `path` in a job, in the place of an import on its way.
    pub fn import(&mut self, path: PathBuf, jobs: &Jobs) {
        if let Some((_, former)) = self.files.import.take() {
            former.stop();
        }
        let name = path.file_name().unwrap_or(path.as_os_str());
        let name = name.to_string_lossy().into_owned();
        let handle = jobs.spawn(Job::new(move |_| Ok(Box::new(read_file(&path)))));
        self.files.import = Some((name, handle));
    }

    /// Whether a file is read or written.
    pub fn busy(&self) -> bool {
        self.files.import.is_some() || !self.files.exports.is_empty()
    }

    /// The key sets being written to files, taken out: the program ends.
    pub fn take_exports(&mut self) -> Vec<JobHandle> {
        std::mem::take(&mut self.files.exports)
    }

    /// The key sets being written to files.
    pub fn exports(&self) -> &[JobHandle] {
        &self.files.exports
    }

    /// Whether an export failed since the last call.
    pub fn take_failed(&mut self) -> bool {
        std::mem::take(&mut self.files.failed)
    }

    /// Takes the files that are read or written: whether one is done, and the set that is read, to
    /// be added ([`KeySets::add`]).
    pub fn poll(&mut self) -> (bool, Option<KeyFile>) {
        let mut changed = false;
        for handle in std::mem::take(&mut self.files.exports) {
            let Some(result) = handle.try_result() else {
                self.files.exports.push(handle);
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
                    self.files.failed = true;
                    self.files.tell(KeysNote::Failed(error));
                }
            }
        }
        let Some((name, handle)) = self.files.import.take() else {
            return (changed, None);
        };
        let Some(result) = handle.try_result() else {
            self.files.import = Some((name, handle));
            return (changed, None);
        };
        let read = (result.ok())
            .and_then(|any| any.downcast::<Result<KeyFile, Refused>>().ok())
            .map_or(Err(Refused::Read), |read| *read);
        let refused = match read {
            Ok(file) => return (true, Some(file)),
            Err(refused) => refused,
        };
        let error = match refused {
            Refused::Read => Error::new("keys.read"),
            Refused::Large => Error::new("keys.large"),
            Refused::Form => Error::new("keys.form"),
            Refused::Newer => Error::new("keys.newer"),
        };
        tracing::warn!(code = error.code, "a key set is not imported");
        self.files.tell(KeysNote::Failed(error.arg("file", name)));
        (true, None)
    }

    /// Adds the set of a file and chooses it, one without a name named in `language`. Once it is
    /// stored and in effect, [`KeySets::tell_idle`].
    pub fn add(&self, mut stored: Stored, file: &KeyFile, language: &str) -> Stored {
        let name = match &file.name {
            Some(name) => self.free_name(&stored, name, None),
            None => self.first_name(&stored, language),
        };
        stored.add(&name, file.keys.clone());
        stored
    }

    /// Tells what of the set of `file`, in effect now, has no effect here.
    pub fn tell_idle(&mut self, file: &KeyFile) {
        let map = &self.map;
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
            if rows.len() < NAMED && self.declared.knows(&row) {
                rows.push(row);
            }
        }
        tracing::info!(entries = file.keys.len(), idle, "a key set is imported");
        if idle > 0 {
            self.files.tell(KeysNote::Idle { idle, of, rows });
        }
    }

    /// What is to be told of a set's file.
    pub fn note(&self) -> Option<&KeysNote> {
        self.files.note.as_ref()
    }

    /// The Settings window shows the note now.
    pub fn note_shown(&mut self) {
        self.files.shown = self.files.note.is_some();
    }

    /// The note goes, if it has been shown: it was put away, or what it told of is past.
    pub fn put_note_away(&mut self) {
        if std::mem::take(&mut self.files.shown) {
            self.files.note = None;
        }
    }
}
