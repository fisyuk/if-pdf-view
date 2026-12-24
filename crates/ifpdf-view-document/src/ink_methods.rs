//! The printing method of each ink in the private per-ink dictionary of the first output intent:
//!
//! an entry per ink, keyed by the ink's name, whose method is a name. Read by exact
//! key from the engine's raw tree of the intent; a name is kept as written, `Unknown` is no
//! method, and what cannot be read gives no value and one note. The entries of inks the document
//! does not list are ignored.

use std::collections::BTreeMap;

use ifpdf_info::Tree;

use crate::Ink;

/// The intent's private per-ink dictionary (the foreign format's literal key).
pub(crate) const DICTIONARY: &str = "Esko_Colorants";
/// The key of an ink's method in its entry (the foreign format's literal key).
pub(crate) const METHOD_KEY: &str = "PrintProcess";
/// The value that names no method.
const UNKNOWN: &str = "Unknown";

/// The method of each of the `listed` inks in `intent`, the first output intent's tree, by ink
/// name, with a note in `notes` for each value that cannot be read.
pub(crate) fn read(
    intent: Option<&Tree>,
    listed: &[Ink],
    notes: &mut Vec<String>,
) -> BTreeMap<String, String> {
    let mut methods = BTreeMap::new();
    let entries = match intent {
        None => return methods,
        Some(Tree::Dict(entries)) => entries,
        Some(Tree::Cut) => {
            notes.push("the printing methods: the output intent is cut".to_string());
            return methods;
        }
        Some(_) => return methods,
    };
    let inks = match entry(entries, DICTIONARY) {
        None | Some(Tree::Null) => return methods,
        Some(Tree::Dict(inks)) => inks,
        Some(_) => {
            notes.push("the printing methods: the per-ink dictionary is not read".to_string());
            return methods;
        }
    };
    for ink in listed {
        let found = match entry(inks, &ink.name) {
            None | Some(Tree::Null) => continue,
            Some(Tree::Dict(of_ink)) => entry(of_ink, METHOD_KEY),
            Some(_) => {
                notes.push(format!(
                    "the printing methods: {}: the entry is not a dictionary",
                    ink.name
                ));
                continue;
            }
        };
        match found {
            None | Some(Tree::Null) => {}
            Some(Tree::Name(name)) if name.eq_ignore_ascii_case(UNKNOWN) => {}
            Some(Tree::Name(name)) => {
                methods.insert(ink.name.clone(), name.clone());
            }
            Some(_) => notes.push(format!(
                "the printing methods: {}: the method is not a name",
                ink.name
            )),
        }
    }
    methods
}

/// The value of `key` in the entries of a dictionary.
fn entry<'a>(entries: &'a [(String, Tree)], key: &str) -> Option<&'a Tree> {
    entries
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value)
}
