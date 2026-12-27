//! The file's ink values: each listed ink's kind with its
//! opacity, from the mixing hints (ISO 32000-1 8.6.6.5, Table 73; ISO 32000-2's output intent
//! entry) and the known editor's XMP ink list, and the file's print order from the hints'
//! `PrintingOrder` arrays. Every value read is kept with its origin for the drawer Ink Details;
//! values of one ink that disagree are kept and none of them applies.

use std::collections::{BTreeMap, BTreeSet};

use crate::info::{self, HintFrom, MixingData};
use crate::ink_list::Entry;
use crate::{Ink, InkKind};

/// An ink's kind as a file gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Normal,
    Opaque,
    Technical,
    Varnish,
}

impl FileKind {
    /// Opaque and Technical cover the inks beneath; Normal and Varnish do not.
    pub fn covers(self) -> bool {
        matches!(self, FileKind::Opaque | FileKind::Technical)
    }
}

/// Where in the file a value was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// An output intent's mixing hints.
    Intent,
    /// A DeviceN or NChannel color space's mixing hints.
    Space,
    /// The XMP ink list.
    InkList,
}

/// A value of one source: none, one that applies, or several that disagree, none applied.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Applied<T> {
    #[default]
    Absent,
    Applied(T),
    Differ,
}

/// One value read from the file, with its origin: a line of the ink's block in Ink Details.
#[derive(Clone, Debug, PartialEq)]
pub enum Reading {
    /// A solidity (Table 73) as written, by the hint dictionary's entry that gives it.
    Solidity {
        value: f64,
        from: HintFrom,
        origin: Origin,
    },
    /// A place in a `PrintingOrder` array, from 1, of the array's length.
    Place {
        place: u32,
        count: u32,
        origin: Origin,
    },
    /// The ink list's attribute as written.
    InkList { attribute: String },
}

/// One ink's values in the file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileInk {
    /// The kind that applies and its opacity 0–255.
    pub kind: Applied<(FileKind, u8)>,
    /// Every value read with its origin.
    pub readings: Vec<Reading>,
    /// The printing method as the file names it ("OffsetLithography"), read from the private
    /// per-ink dictionary of the first output intent.
    pub method: Option<String>,
}

impl FileInk {
    /// Whether the kind that applies is the standard's default and not the file's word: the
    /// mixing hints leave the ink out, so every solidity read is `unspecified` (Table 73), and
    /// no reading is of the ink list.
    pub fn implied(&self) -> bool {
        matches!(self.kind, Applied::Applied(_))
            && self.readings.iter().all(|reading| match reading {
                Reading::Solidity { from, .. } => *from == HintFrom::Unspecified,
                Reading::Place { .. } => true,
                Reading::InkList { .. } => false,
            })
    }
}

/// The file's print order: the listed inks merged under the hints' arrays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileOrder {
    pub order: Applied<Vec<String>>,
    /// The inks an applied array names, or those the disagreeing arrays name.
    pub named: BTreeSet<String>,
}

/// The file's ink values (`FileInfo::values`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileValues {
    /// By ink name: the listed inks with a value or a reading.
    pub inks: BTreeMap<String, FileInk>,
    pub order: FileOrder,
    /// What was read and ignored: an ink list the XMP reader refused, an unknown attribute.
    pub notes: Vec<String>,
}

/// A solidity v (0–1, clamped) as a kind and an opacity ⌊v · 255 + 0.5⌋: Opaque at 128
/// and above, else Normal.
fn from_solidity(value: f64) -> (FileKind, u8) {
    let clamped = if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    };
    let opacity = (clamped * 255.0 + 0.5).floor().clamp(0.0, 255.0) as u8;
    let kind = if opacity >= 128 {
        FileKind::Opaque
    } else {
        FileKind::Normal
    };
    (kind, opacity)
}

/// The kind of an ink list attribute: `normal`, `opaque`, `technical`, `varnish`.
fn from_attribute(attribute: &str) -> Option<(FileKind, u8)> {
    match attribute {
        "normal" => Some((FileKind::Normal, 0)),
        "opaque" => Some((FileKind::Opaque, 255)),
        "technical" => Some((FileKind::Technical, 255)),
        "varnish" => Some((FileKind::Varnish, 0)),
        _ => None,
    }
}

/// The four process inks, which the ink list names without case (it writes `cyan`).
const PROCESS_NAMES: [&str; 4] = ["Cyan", "Magenta", "Yellow", "Black"];

/// Whether the ink list's entry `entry` names the listed ink `ink`: the exact text, and for the
/// four process inks the text without case.
fn list_names(entry: &str, ink: &str) -> bool {
    entry == ink || (PROCESS_NAMES.contains(&ink) && entry.eq_ignore_ascii_case(ink))
}

/// The origins of one mixing hints entry.
fn origins(mixing: &MixingData) -> Vec<Origin> {
    let mut origins = Vec::new();
    if !mixing.intents.is_empty() {
        origins.push(Origin::Intent);
    }
    if !mixing.spaces.is_empty() {
        origins.push(Origin::Space);
    }
    origins
}

/// The hints' solidity of one ink: none, a value of the strongest class present (the ink's own
/// key, else `Default`, else `unspecified`), or a disagreement within that class.
enum Hint {
    None,
    Unspecified(f64),
    Named(f64),
    Differ,
}

fn hint(mixing: &[MixingData]) -> Hint {
    for class in [HintFrom::Ink, HintFrom::Default, HintFrom::Unspecified] {
        let values: Vec<f64> = mixing
            .iter()
            .filter_map(|entry| entry.solidity)
            .filter(|solidity| solidity.from == class)
            .map(|solidity| solidity.value)
            .collect();
        let Some(first) = values.first().copied() else {
            continue;
        };
        if values.iter().any(|value| *value != first) {
            return Hint::Differ;
        }
        return match class {
            HintFrom::Unspecified => Hint::Unspecified(first),
            _ => Hint::Named(first),
        };
    }
    Hint::None
}

/// The values of `data` for the `listed` inks, with the ink list's entries `list` (or the note
/// of its refusal).
pub(crate) fn read(
    data: &info::Data,
    listed: &[Ink],
    list: Result<Vec<Entry>, String>,
) -> FileValues {
    let mut notes = Vec::new();
    let entries = list.unwrap_or_else(|note| {
        notes.push(note);
        Vec::new()
    });
    let names: BTreeSet<&str> = listed.iter().map(|ink| ink.name.as_str()).collect();
    let gathered: BTreeMap<&str, &info::InkData> = data
        .inks
        .iter()
        .filter(|ink| names.contains(ink.name.as_str()))
        .map(|ink| (ink.name.as_str(), ink))
        .collect();
    let intent = data
        .trees
        .as_ref()
        .and_then(|trees| trees.output_intents.first());
    let methods = crate::ink_methods::read(intent, listed, &mut notes);
    let mut inks = BTreeMap::new();
    for ink in listed {
        let mixing: &[MixingData] = gathered
            .get(ink.name.as_str())
            .map_or(&[], |data| data.mixing.as_slice());
        let mut readings = Vec::new();
        for entry in mixing {
            for origin in origins(entry) {
                if let Some(solidity) = entry.solidity {
                    push(
                        &mut readings,
                        Reading::Solidity {
                            value: solidity.value,
                            from: solidity.from,
                            origin,
                        },
                    );
                }
                if let (Some(order), Some(position)) = (&entry.printing_order, entry.position) {
                    push(
                        &mut readings,
                        Reading::Place {
                            place: position.saturating_add(1),
                            count: u32::try_from(order.len()).unwrap_or(u32::MAX),
                            origin,
                        },
                    );
                }
            }
        }
        let mut from_list: Applied<(FileKind, u8)> = Applied::Absent;
        for entry in entries
            .iter()
            .filter(|entry| list_names(&entry.name, &ink.name))
        {
            let Some(kind) = from_attribute(&entry.attribute) else {
                notes.push(format!(
                    "the ink list: {}: the attribute {:?} is not read",
                    ink.name, entry.attribute
                ));
                continue;
            };
            push(
                &mut readings,
                Reading::InkList {
                    attribute: entry.attribute.clone(),
                },
            );
            from_list = match from_list {
                Applied::Absent => Applied::Applied(kind),
                Applied::Applied(earlier) if earlier == kind => Applied::Applied(kind),
                _ => Applied::Differ,
            };
        }
        // A process ink's solidity is not applied (ISO 32000-1 8.6.6.5, the paragraph after
        // Table 73): the preview's CMYK profile characterizes how those inks mix.
        let hint = match ink.kind {
            InkKind::Process => Hint::None,
            InkKind::Spot => hint(mixing),
        };
        let kind = match (hint, from_list) {
            (Hint::Differ, _) | (_, Applied::Differ) => Applied::Differ,
            (Hint::None, Applied::Absent) => Applied::Absent,
            (Hint::None | Hint::Unspecified(_), Applied::Applied(kind)) => Applied::Applied(kind),
            (Hint::Unspecified(value) | Hint::Named(value), Applied::Absent) => {
                Applied::Applied(from_solidity(value))
            }
            // The number is the standard's own entry (Table 73) and wins over a word that can say
            // only 0 or 100 %; Technical and Varnish are the word's alone.
            //
            (Hint::Named(value), Applied::Applied(kind)) => {
                let number = from_solidity(value);
                if number.0.covers() != kind.0.covers() {
                    Applied::Differ
                } else if matches!(kind.0, FileKind::Normal | FileKind::Opaque) {
                    Applied::Applied(number)
                } else {
                    Applied::Applied(kind)
                }
            }
        };
        let method = methods.get(&ink.name).cloned();
        if kind != Applied::Absent || !readings.is_empty() || method.is_some() {
            inks.insert(
                ink.name.clone(),
                FileInk {
                    kind,
                    readings,
                    method,
                },
            );
        }
    }
    FileValues {
        inks,
        order: order(&gathered, listed),
        notes,
    }
}

/// Adds `reading` unless an equal one is there.
fn push(readings: &mut Vec<Reading>, reading: Reading) {
    if !readings.contains(&reading) {
        readings.push(reading);
    }
}

/// The file's order: the distinct `PrintingOrder` arrays of the listed inks' entries, each with
/// the names not listed dropped, merged over the plate order.
fn order(gathered: &BTreeMap<&str, &info::InkData>, listed: &[Ink]) -> FileOrder {
    let base: Vec<String> = listed.iter().map(|ink| ink.name.clone()).collect();
    let mut arrays: Vec<Vec<String>> = Vec::new();
    for ink in gathered.values() {
        for entry in &ink.mixing {
            let Some(order) = &entry.printing_order else {
                continue;
            };
            let kept: Vec<String> = order
                .iter()
                .filter(|name| base.contains(name))
                .cloned()
                .collect();
            if !kept.is_empty() && !arrays.contains(&kept) {
                arrays.push(kept);
            }
        }
    }
    if arrays.is_empty() {
        return FileOrder::default();
    }
    match source_order(&base, &arrays) {
        Some(order) => FileOrder {
            order: Applied::Applied(order),
            named: arrays.iter().flatten().cloned().collect(),
        },
        None => FileOrder {
            order: Applied::Differ,
            named: disagreeing(&base, &arrays),
        },
    }
}

/// The constraints of `arrays` over `base`: for each ink of `base` (by index), the inks that
/// must come after it. Names not in `base` are dropped.
fn constraints(base: &[String], arrays: &[Vec<String>]) -> Vec<BTreeSet<usize>> {
    let index = |name: &String| base.iter().position(|listed| listed == name);
    let mut after = vec![BTreeSet::new(); base.len()];
    for array in arrays {
        let kept: Vec<usize> = array.iter().filter_map(index).collect();
        for pair in kept.windows(2) {
            if let [first, second] = pair
                && first != second
                && let Some(set) = after.get_mut(*first)
            {
                set.insert(*second);
            }
        }
    }
    after
}

/// The source order: the stable topological order of `base` under the consecutive pairs
/// of each array, the next free ink taken by its place in `base`. A full array gives exactly
/// itself; a partial one moves only what it orders. `None` when the arrays order a pair both
/// ways (a cycle). Names not in `base` are dropped.
pub fn source_order(base: &[String], arrays: &[Vec<String>]) -> Option<Vec<String>> {
    let after = constraints(base, arrays);
    let mut before = vec![0usize; base.len()];
    for set in &after {
        for next in set {
            if let Some(count) = before.get_mut(*next) {
                *count += 1;
            }
        }
    }
    let mut done = vec![false; base.len()];
    let mut order = Vec::with_capacity(base.len());
    while order.len() < base.len() {
        let next = (0..base.len()).find(|&i| {
            !done.get(i).copied().unwrap_or(true) && before.get(i).copied() == Some(0)
        })?;
        if let Some(flag) = done.get_mut(next) {
            *flag = true;
        }
        for later in after.get(next).into_iter().flatten() {
            if let Some(count) = before.get_mut(*later) {
                *count = count.saturating_sub(1);
            }
        }
        order.push(base.get(next)?.clone());
    }
    Some(order)
}

/// The inks of the arrays that order a pair inside a cycle: the disagreeing arrays.
fn disagreeing(base: &[String], arrays: &[Vec<String>]) -> BTreeSet<String> {
    let after = constraints(base, arrays);
    // reach[i]: the inks reachable from i by the constraints.
    let reach: Vec<BTreeSet<usize>> = (0..base.len())
        .map(|start| {
            let mut seen = BTreeSet::new();
            let mut stack: Vec<usize> = after.get(start).into_iter().flatten().copied().collect();
            while let Some(i) = stack.pop() {
                if seen.insert(i) {
                    stack.extend(after.get(i).into_iter().flatten().copied());
                }
            }
            seen
        })
        .collect();
    let index = |name: &String| base.iter().position(|listed| listed == name);
    let mut named = BTreeSet::new();
    for array in arrays {
        let kept: Vec<usize> = array.iter().filter_map(index).collect();
        let cyclic = kept.windows(2).any(|pair| match pair {
            [first, second] => reach.get(*second).is_some_and(|set| set.contains(first)),
            _ => false,
        });
        if cyclic {
            named.extend(array.iter().filter(|name| base.contains(name)).cloned());
        }
    }
    named
}

#[cfg(test)]
mod tests {
    use ifpdf_host::Cancel;

    use super::*;
    use crate::Document;
    use crate::testing::{hints_pdf, methods_pdf};

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| name.to_string()).collect()
    }

    /// the mixing hints of an output intent and of a DeviceN, through the engine.
    #[test]
    fn the_mixing_hints() {
        let info = Document::open(hints_pdf())
            .expect("hints_pdf opens")
            .info(&Cancel::new());
        assert!(info.report.is_ok(), "{:?}", info.report);
        let values = info.values();
        let kind = |name: &str| values.inks.get(name).map(|ink| ink.kind.clone());
        let applied = |kind, opacity| Some(Applied::Applied((kind, opacity)));
        assert_eq!(kind("White"), applied(FileKind::Opaque, 255));
        assert_eq!(kind("Gold"), applied(FileKind::Opaque, 179));
        assert_eq!(kind("Bronze"), applied(FileKind::Opaque, 128));
        assert_eq!(kind("Silver"), applied(FileKind::Normal, 77));
        // A process ink's solidity is not applied; its reading is kept.
        assert_eq!(kind("Black"), Some(Applied::Absent));
        let black = &values.inks["Black"].readings;
        assert!(
            black.contains(&Reading::Solidity {
                value: 1.0,
                from: HintFrom::Ink,
                origin: Origin::Intent
            }),
            "{black:?}"
        );
        // 1 in the intent against 0 in the DeviceN, both the ink's own key.
        assert_eq!(kind("Copper"), Some(Applied::Differ));
        // The DeviceN's `Default` wins over the intent's `unspecified`.
        assert_eq!(kind("Tin"), applied(FileKind::Opaque, 255));
        assert_eq!(kind("Lead"), applied(FileKind::Normal, 0));
        // Lead is left out of the hints: the standard's default, not the file's word.
        let implied = |name: &str| values.inks[name].implied();
        assert!(implied("Lead"));
        assert!(!implied("White") && !implied("Silver") && !implied("Tin"));
        let white = &values.inks["White"].readings;
        assert!(
            white.contains(&Reading::Place {
                place: 9,
                count: 9,
                origin: Origin::Intent
            }),
            "{white:?}"
        );
        assert_eq!(
            values.order.order,
            Applied::Applied(names(&[
                "Cyan", "Magenta", "Yellow", "Black", "Silver", "Gold", "Bronze", "Copper",
                "White", "Tin", "Lead"
            ]))
        );
        assert!(!values.order.named.contains("Lead"));
        assert!(values.order.named.contains("Tin"));
    }

    /// an ink with both a number and a word of the ink list: the number wins over
    /// `opaque` and `normal`, the word `technical` stays, and the two that disagree give none.
    #[test]
    fn the_number_and_the_word() {
        let info = Document::open(hints_pdf())
            .expect("hints_pdf opens")
            .info(&Cancel::new());
        let data = &info.report.as_ref().expect("the report").data;
        let words = [
            ("Gold", "opaque"),
            ("Silver", "normal"),
            ("Bronze", "technical"),
            ("White", "normal"),
        ];
        let entry = |(name, attribute): (&str, &str)| Entry {
            name: name.to_string(),
            attribute: attribute.to_string(),
        };
        let listed = crate::inks(&data.inks);
        let values = read(data, &listed, Ok(words.map(entry).to_vec()));
        let kinds = words.map(|(name, _)| values.inks[name].kind.clone());
        // The opacity is the number of `hints_pdf` times 255, rounded.
        assert_eq!(
            kinds,
            [
                Applied::Applied((FileKind::Opaque, 179)),
                Applied::Applied((FileKind::Normal, 77)),
                Applied::Applied((FileKind::Technical, 255)),
                Applied::Differ,
            ]
        );
    }

    /// the method per ink from the first output intent's private dictionary, through the
    /// engine. A second intent and an ink the document does not list are ignored; an ink with a
    /// method alone gets its entry; `Unknown`, a value that is not a name and a missing entry
    /// give none; the kinds and the order are those of the file without the dictionary.
    #[test]
    fn the_methods_of_the_file() {
        let read = |dictionary: bool| {
            let info = Document::open(methods_pdf(dictionary))
                .expect("methods_pdf opens")
                .info(&Cancel::new());
            assert!(info.report.is_ok(), "{:?}", info.report);
            info.values().clone()
        };
        let (values, plain) = (read(true), read(false));
        let methods: Vec<(&str, &str)> = values
            .inks
            .iter()
            .filter_map(|(name, ink)| Some((name.as_str(), ink.method.as_deref()?)))
            .collect();
        assert_eq!(
            methods,
            [
                ("Cyan", "OffsetLithography"),
                ("Gold", "LetterPress"),
                ("Stamp ink", "HotStamp"),
            ]
        );
        assert_eq!(values.notes.len(), 1, "{:?}", values.notes);
        assert!(values.notes[0].contains("Silver"), "{:?}", values.notes);
        let kinds = |values: &FileValues| {
            ["Cyan", "Gold", "Stamp ink", "White", "Silver", "Lead"].map(|name| {
                values
                    .inks
                    .get(name)
                    .map_or(Applied::Absent, |ink| ink.kind.clone())
            })
        };
        assert_eq!(kinds(&values), kinds(&plain));
        assert_eq!(values.order, plain.order);
    }


    #[test]
    fn the_order_merge() {
        let base = names(&["C", "M", "Y", "K", "Green", "White"]);
        let full = names(&["C", "M", "Y", "K", "White", "Green"]);
        assert_eq!(
            source_order(&base, std::slice::from_ref(&full)),
            Some(full.clone())
        );
        assert_eq!(
            source_order(&base, &[names(&["White", "Green"])]),
            Some(full)
        );
        assert_eq!(
            source_order(&base, &[names(&["Gold", "Tin"])]),
            Some(base.clone())
        );
        assert_eq!(
            source_order(
                &base,
                &[names(&["Green", "White"]), names(&["White", "Green"])]
            ),
            None
        );
    }
}
