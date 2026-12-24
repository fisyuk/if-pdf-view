//! View's library of printing methods: the built-in entries
//! with the names a file may bring, what each entry brings to the inks printed by it (a kind),
//! and the list the application keeps (`Arrangement::methods`). A printing method belongs to an
//! ink; "process" is only the word of the process inks.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use ifpdf_view_drawing::InkKind;
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

use crate::extension::Text;
use crate::texts::{Language, TextKey, Texts};
use crate::{ENGLISH_TEXTS, RUSSIAN_TEXTS};

/// The most characters of a method's name.
const NAME_LENGTH: usize = 64;
/// The word a file writes for no method.
const UNKNOWN: &str = "unknown";

/// A built-in entry: its id and the names a file may write for it, the foreign format's literals.
struct Entry {
    id: &'static str,
    files: &'static [&'static str],
}

/// The built-in entries in their order. Their names on the screen are the texts `method-<id>`; a
/// name equal to an id, to a name in either language or to a file's name finds the entry.
const ENTRIES: [Entry; 10] = [
    Entry {
        id: "offset",
        files: &["OffsetLithography"],
    },
    Entry {
        id: "gravure",
        files: &["Rotogravure"],
    },
    Entry {
        id: "flexo",
        files: &["Flexography"],
    },
    Entry {
        id: "letterpress",
        files: &["Letterpress"],
    },
    Entry {
        id: "screen",
        files: &["ScreenPrinting"],
    },
    Entry {
        id: "inkjet",
        files: &["InkJet"],
    },
    Entry {
        id: "uv-inkjet",
        files: &[],
    },
    Entry {
        id: "toner",
        files: &["Electrophotography"],
    },
    Entry {
        id: "liquid-toner",
        files: &["ElectroInk"],
    },
    Entry {
        id: "thermal-transfer",
        files: &["ThermalTransfer"],
    },
];

/// What an entry brings to the inks printed by its method.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum MethodKind {
    /// It brings nothing: the ink's kind is the next source's.
    #[default]
    NotSet,
    Normal,
    Opaque,
}

impl MethodKind {
    /// Every kind an entry may bring, in the order the settings offer them.
    pub(crate) const ALL: [MethodKind; 3] =
        [MethodKind::NotSet, MethodKind::Normal, MethodKind::Opaque];

    /// The id of the text that names the choice.
    pub(crate) fn text_key(self) -> &'static str {
        match self {
            MethodKind::NotSet => "method-brings-not-set",
            MethodKind::Normal => "kind-normal",
            MethodKind::Opaque => "kind-opaque",
        }
    }

    /// The kind the entry brings, if it brings one.
    pub(crate) fn brings(self) -> Option<InkKind> {
        match self {
            MethodKind::NotSet => None,
            MethodKind::Normal => Some(InkKind::Normal),
            MethodKind::Opaque => Some(InkKind::Opaque),
        }
    }
}

/// A printing method: a built-in entry by its id, else a name as cleaned (of the user's own or of
/// a file). Two names are one method when equal without case.
#[derive(Clone, Debug)]
pub enum MethodName {
    BuiltIn(&'static str),
    Own(String),
}

impl PartialEq for MethodName {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (MethodName::BuiltIn(a), MethodName::BuiltIn(b)) => a == b,
            (MethodName::Own(a), MethodName::Own(b)) => same(a, b),
            _ => false,
        }
    }
}

impl Eq for MethodName {}

impl MethodName {
    /// The name as a command takes it: a built-in's id, else the name.
    pub fn id(&self) -> &str {
        match self {
            MethodName::BuiltIn(id) => id,
            MethodName::Own(name) => name,
        }
    }

    /// The method as the interface shows it: a built-in's text, else the name as it stands.
    pub fn text(&self) -> Text {
        match self {
            MethodName::BuiltIn(id) => Text::Key(TextKey::message(format!("method-{id}"))),
            MethodName::Own(name) => Text::Plain(name.clone()),
        }
    }
}

/// The form of a name that names are matched by: without case.
fn folded(name: &str) -> String {
    name.to_lowercase()
}

/// Whether two names are one name.
fn same(a: &str, b: &str) -> bool {
    folded(a) == folded(b)
}

/// The ids of the built-in entries, in their order.
pub fn built_in_methods() -> impl Iterator<Item = &'static str> {
    ENTRIES.iter().map(|entry| entry.id)
}

/// A name cleaned: control characters out, runs of space made one, trimmed, at most
/// [`NAME_LENGTH`] characters; `None` for an empty one and for the word of no method.
fn clean(given: &str) -> Option<String> {
    let spoken: String = given.chars().filter(|c| !c.is_control()).collect();
    let words: Vec<&str> = spoken.split_whitespace().collect();
    let cut: String = words.join(" ").chars().take(NAME_LENGTH).collect();
    let name = cut.trim_end();
    (!name.is_empty() && !same(name, UNKNOWN)).then(|| name.to_string())
}

/// Every name that finds a built-in, without case: its id, its names in the built-in languages
/// and the names a file may write.
static NAMES: LazyLock<BTreeMap<String, &'static str>> = LazyLock::new(|| {
    let mut texts = Texts::new();
    let languages = [
        (Language::ENGLISH, ENGLISH_TEXTS),
        (Language::RUSSIAN, RUSSIAN_TEXTS),
    ];
    for (language, table) in &languages {
        // The registry adds the same tables; a refusal there is a build error of View.
        let _ = texts.add("view", language, table);
    }
    let mut names = BTreeMap::new();
    for entry in &ENTRIES {
        let key = TextKey::message(format!("method-{}", entry.id));
        let shown = (languages.iter()).filter_map(|(language, _)| texts.get(language, &key, &[]));
        let spelled = [entry.id].into_iter().chain(entry.files.iter().copied());
        for name in spelled.map(str::to_string).chain(shown) {
            names.insert(folded(&name), entry.id);
        }
    }
    names
});

/// A method as the application's settings keep it: a built-in under its id while its kind is set,
/// the user's own always.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptMethod {
    pub name: String,
    pub kind: MethodKind,
}

/// The kept methods of a stored form, each read alone: an entry that is not one is dropped, the
/// rest kept.
pub(crate) fn read_kept<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<KeptMethod>, D::Error> {
    let stored = serde_json::Value::deserialize(from)?;
    let entries = stored.as_array().into_iter().flatten();
    let kept = entries.filter_map(|entry| serde_json::from_value(entry.clone()).ok());
    Ok(kept.collect())
}

/// The library: the kinds the built-in entries bring and the user's own with theirs, in the order
/// they were added.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Methods {
    built_in: BTreeMap<&'static str, MethodKind>,
    own: Vec<(String, MethodKind)>,
}

impl Methods {
    /// The library of the kept methods; a name that is none, and a second entry of one method,
    /// are dropped.
    pub fn of(kept: &[KeptMethod]) -> Methods {
        let mut methods = Methods::default();
        for one in kept {
            match methods.named(&one.name) {
                Some(MethodName::BuiltIn(id)) => {
                    methods.built_in.entry(id).or_insert(one.kind);
                }
                Some(MethodName::Own(name)) if methods.own_at(&name).is_none() => {
                    methods.own.push((name, one.kind));
                }
                _ => {}
            }
        }
        methods
    }

    /// The method `given` names: cleaned, then matched with the built-ins and the user's own, the
    /// latter as they are spelled; `None` for an empty name and for `Unknown`.
    pub fn named(&self, given: &str) -> Option<MethodName> {
        let name = clean(given)?;
        if let Some(id) = NAMES.get(&folded(&name)) {
            return Some(MethodName::BuiltIn(id));
        }
        let spelled = self.own_at(&name).and_then(|at| self.own.get(at));
        Some(MethodName::Own(spelled.map_or(name, |one| one.0.clone())))
    }

    /// What the method brings; [`MethodKind::NotSet`] for a name no entry has.
    pub fn kind(&self, method: &MethodName) -> MethodKind {
        let found = match method {
            MethodName::BuiltIn(id) => self.built_in.get(id).copied(),
            MethodName::Own(name) => (self.own_at(name))
                .and_then(|at| self.own.get(at))
                .map(|one| one.1),
        };
        found.unwrap_or_default()
    }

    /// The user's own methods, in the order they were added.
    pub(crate) fn own(&self) -> impl Iterator<Item = &str> {
        self.own.iter().map(|one| one.0.as_str())
    }

    /// Whether the user's own holds `method`.
    pub(crate) fn has_own(&self, method: &MethodName) -> bool {
        matches!(method, MethodName::Own(name) if self.own_at(name).is_some())
    }

    fn own_at(&self, name: &str) -> Option<usize> {
        self.own.iter().position(|one| same(&one.0, name))
    }

    /// Sets what `method` brings; a name no entry has becomes the user's own.
    pub(crate) fn set(&mut self, method: &MethodName, kind: MethodKind) {
        match method {
            MethodName::BuiltIn(id) => {
                self.built_in.insert(id, kind);
            }
            MethodName::Own(name) => match self.own_at(name).and_then(|at| self.own.get_mut(at)) {
                Some(one) => one.1 = kind,
                None => self.own.push((name.clone(), kind)),
            },
        }
    }

    /// Adds `given` as the user's own with nothing set; nothing for an empty name and for a
    /// method that is there.
    pub(crate) fn add(&mut self, given: &str) {
        if let Some(MethodName::Own(name)) = self.named(given)
            && self.own_at(&name).is_none()
        {
            self.own.push((name, MethodKind::NotSet));
        }
    }

    /// Removes the user's own `method`; a built-in stays.
    pub(crate) fn remove(&mut self, method: &MethodName) {
        if let MethodName::Own(name) = method
            && let Some(at) = self.own_at(name)
        {
            self.own.remove(at);
        }
    }

    /// What the settings keep: the built-ins whose kind is set, in their order, then the user's
    /// own.
    pub(crate) fn kept(&self) -> Vec<KeptMethod> {
        let built_in = built_in_methods().filter_map(|id| {
            let kind = self.built_in.get(id).copied().unwrap_or_default();
            (kind != MethodKind::NotSet).then(|| KeptMethod {
                name: id.to_string(),
                kind,
            })
        });
        let own = self.own.iter().map(|(name, kind)| KeptMethod {
            name: name.clone(),
            kind: *kind,
        });
        built_in.chain(own).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// each file name of the table, as written and in lower case, finds its
    /// entry; a name no entry has stays as given.
    #[test]
    fn a_files_name_finds_its_entry() {
        let methods = Methods::default();
        for (given, id) in [
            ("OffsetLithography", "offset"),
            ("Rotogravure", "gravure"),
            ("Flexography", "flexo"),
            ("Letterpress", "letterpress"),
            ("LetterPress", "letterpress"),
            ("ScreenPrinting", "screen"),
            ("InkJet", "inkjet"),
            ("Electrophotography", "toner"),
            ("ElectroInk", "liquid-toner"),
            ("ThermalTransfer", "thermal-transfer"),
        ] {
            for name in [given.to_string(), given.to_lowercase()] {
                assert_eq!(
                    methods.named(&name),
                    Some(MethodName::BuiltIn(id)),
                    "{name}"
                );
            }
        }
        for name in ["Thermal", "Potato", "HotStamp"] {
            let found = methods.named(name);
            assert!(
                matches!(&found, Some(MethodName::Own(kept)) if kept == name),
                "{found:?}"
            );
        }
    }



    #[test]
    fn a_method_that_is_there_is_not_added() {
        let mut methods = Methods::default();
        methods.add("stamp");
        let before = methods.kept();
        for name in ["offset", "ОФСЕТНАЯ", " Flexo ", "Rotogravure", "", "Stamp"] {
            methods.add(name);
            assert_eq!(methods.kept(), before, "{name:?}");
        }
        methods.add("Hot\u{7}  Stamp");
        assert_eq!(methods.own().collect::<Vec<_>>(), ["stamp", "Hot Stamp"]);
    }
}
