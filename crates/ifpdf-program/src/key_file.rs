//! A key set's file: the text written
//! from a stored set, and a set read from a file's bytes within bounds. Nothing here knows the rows
//! or the session: what an entry gives is asked of the map once the set is stored.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::clean::clean_name;
use crate::shortcuts::RowId;

/// What tells a key set's file from any other JSON.
const FORMAT: &str = "ifpdf-view-keys";
/// The version written, and the newest one read.
const VERSION: u64 = 1;
/// The most bytes of a file.
#[doc(hidden)]
pub const FILE_BYTES: usize = 256 << 10;
/// The most entries of a file.
const ENTRIES: usize = 1000;
/// The most bytes of one entry's JSON.
const ENTRY_BYTES: usize = 1 << 10;

/// Why a file gives no set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[doc(hidden)]
pub enum Refused {
    /// It is not there, or View may not open it.
    Read,
    Large,
    /// It is no key set.
    Form,
    /// A newer View wrote it.
    Newer,
}

/// A set as a file gives it.
#[derive(Debug, PartialEq)]
#[doc(hidden)]
pub struct KeyFile {
    /// None: the file has no name, or nothing of it is left.
    pub name: Option<String>,
    pub keys: Vec<Value>,
    /// The entries that do not read.
    pub dropped: usize,
}

/// An entry as it is written: its row, then its keys.
#[derive(Serialize)]
struct Entry {
    #[serde(flatten)]
    row: RowId,
    keys: String,
}

/// An entry made anew of its row and its keys, whatever else it holds.
fn entry(given: &Value) -> Option<Entry> {
    if given.to_string().len() > ENTRY_BYTES {
        return None;
    }
    Some(Entry {
        keys: given.get("keys")?.as_str()?.to_string(),
        row: RowId::deserialize(given).ok()?,
    })
}

/// The entries that read, of a row given twice the last one, and how many do not.
fn entries(given: &[Value]) -> (Vec<Entry>, usize) {
    let mut kept: Vec<Entry> = Vec::new();
    let mut dropped = 0;
    for one in given {
        match entry(one) {
            Some(entry) => {
                kept.retain(|before| before.row != entry.row);
                kept.push(entry);
            }
            None => dropped += 1,
        }
    }
    (kept, dropped)
}

/// The text of the file of the set `name` with the stored entries `keys`.
#[doc(hidden)]
pub fn write(name: &str, keys: &[Value]) -> String {
    #[derive(Serialize)]
    struct File<'a> {
        format: &'a str,
        version: u64,
        name: &'a str,
        keys: Vec<Entry>,
    }
    let file = File {
        format: FORMAT,
        version: VERSION,
        name,
        keys: entries(keys).0,
    };
    let mut text = serde_json::to_string_pretty(&file).unwrap_or_default();
    text.push('\n');
    text
}

/// The set of a file's `bytes`.
#[doc(hidden)]
pub fn read(bytes: &[u8]) -> Result<KeyFile, Refused> {
    if bytes.len() > FILE_BYTES {
        return Err(Refused::Large);
    }
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let file: Value = serde_json::from_slice(text).map_err(|_| Refused::Form)?;
    if file.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(Refused::Form);
    }
    match file.get("version").and_then(Value::as_u64) {
        None | Some(0) => return Err(Refused::Form),
        Some(version) if version > VERSION => return Err(Refused::Newer),
        Some(_) => {}
    }
    let given = (file.get("keys").and_then(Value::as_array)).ok_or(Refused::Form)?;
    if given.len() > ENTRIES {
        return Err(Refused::Large);
    }
    let (keys, dropped) = entries(given);
    Ok(KeyFile {
        name: file
            .get("name")
            .and_then(Value::as_str)
            .and_then(clean_name),
        keys: keys.iter().map(|entry| json!(entry)).collect(),
        dropped,
    })
}

/// The name suggested for the file of the set `name` by the program `id`.
#[doc(hidden)]
pub fn file_name(id: &str, name: &str) -> String {
    let safe = |c: char| match c {
        '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
        c if c.is_control() => '-',
        c => c,
    };
    let name: String = name.chars().map(safe).collect();
    format!("{id}-keys-{name}.json")
}

#[cfg(test)]
#[path = "key_file_tests.rs"]
mod tests;
