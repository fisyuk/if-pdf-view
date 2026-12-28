//! The units of the page's lengths and the formatting of the file information.
//!

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The unit of the lengths shown: one for the application, every window's, kept in the stored
/// arrangement ([`crate::Arrangement::units`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Units {
    #[default]
    #[serde(rename = "mm")]
    Millimeters,
    #[serde(rename = "in")]
    Inches,
    #[serde(rename = "pt")]
    Points,
}

impl Units {
    /// The units in the order of the switch and of every list.
    pub const ALL: [Units; 3] = [Units::Millimeters, Units::Inches, Units::Points];

    /// The unit of a short name; any other is millimeters.
    pub fn of(name: &str) -> Units {
        let named = |one: &Units| one.short() == name;
        Units::ALL.into_iter().find(named).unwrap_or_default()
    }

    /// The next unit of the switch: mm → in → pt → mm.
    pub fn next(self) -> Units {
        match self {
            Units::Millimeters => Units::Inches,
            Units::Inches => Units::Points,
            Units::Points => Units::Millimeters,
        }
    }

    /// The unit's short name, in message ids, the settings and the stored form: `mm`, `in`, `pt`.
    pub fn short(self) -> &'static str {
        match self {
            Units::Millimeters => "mm",
            Units::Inches => "in",
            Units::Points => "pt",
        }
    }
}

use ifpdf_view_guests::units as shared;

use crate::extension::Text;
use crate::texts::TextKey;

fn message(id: String, args: Vec<(&'static str, String)>) -> Text {
    Text::Message {
        key: TextKey::message(id),
        args,
    }
}

/// The one conversion of the shared formatting's text (`ifpdf-view-guests`) to View's: its
/// message keys and its argument names, which are [`shared::ARGUMENTS`].
fn text(text: ifpdf_view_extension::Text) -> Text {
    use ifpdf_view_extension::Text as Shared;
    let argument = |name: &str| {
        (shared::ARGUMENTS.into_iter())
            .find(|known| *known == name)
            .unwrap_or("value")
    };
    match text {
        Shared::Key(key) => Text::Key(TextKey::message(key)),
        Shared::Message { key, args } => Text::Message {
            key: TextKey::message(key),
            args: (args.into_iter())
                .map(|(name, value)| (argument(&name), value))
                .collect(),
        },
        Shared::Plain(plain) => Text::Plain(plain),
        Shared::Join(texts) => Text::Join(texts.into_iter().map(self::text).collect()),
    }
}

/// The interface's unit of View's.
pub(crate) fn shared_unit(unit: Units) -> ifpdf_view_extension::Unit {
    crate::guest::unit(unit)
}

/// The number of a covered area, as the extensions write it
/// ([`shared::covered_number`]).
pub fn covered_number(sum: u64, ppi: u32, unit: Units) -> String {
    shared::covered_number(sum, ppi, shared_unit(unit))
}

/// A covered area with its unit (`meter-covered-<u>`, [`shared::covered`]).
pub fn covered(sum: u64, ppi: u32, unit: Units) -> Text {
    text(shared::covered(sum, ppi, shared_unit(unit)))
}

/// The message `id` in `unit`: the id followed by the unit's short name (`meter-area-mm`), so
/// each language's texts name the unit; its arguments any of View's.
pub fn in_unit(id: &str, unit: Units, args: Vec<(&'static str, String)>) -> Text {
    message(format!("{id}-{}", unit.short()), args)
}

/// A length of `points` in `unit`: mm and pt with 2 decimals, in with 3; the decimal separator
/// is a point in every language, and the texts give the language's sign
/// ([`crate::Language::numbers`]). The interface's own ([`ifpdf_view_extension::length`]), which
/// the extensions use.
pub fn length(points: f64, unit: Units) -> String {
    shared::length(points, shared_unit(unit))
}

/// A coordinate of a told point as [`length`] writes it, never "−0.00"
/// ([`ifpdf_view_tape::coordinate`]).
pub fn coordinate(points: f64, unit: Units) -> String {
    ifpdf_view_tape::coordinate(points, shared_unit(unit))
}

/// A length as [`length`] writes it with `finer` decimals more ([`shared::length_finer`]).
pub fn length_finer(points: f64, unit: Units, finer: usize) -> String {
    shared::length_finer(points, shared_unit(unit), finer)
}

/// "210.00 × 297.00 mm" (`length-size-<u>`, [`shared::size`]).
pub fn size(width: f64, height: f64, unit: Units) -> Text {
    text(shared::size(width, height, shared_unit(unit)))
}

/// The rows of four margins `[left, top, right, bottom]` in points ([`shared::margins`]).
pub fn margins(sides: [f64; 4], unit: Units) -> Vec<Text> {
    (shared::margins(sides, shared_unit(unit)).into_iter())
        .map(text)
        .collect()
}

/// The pages of `ifpdf_info::Pages` of a document of `count` pages ([`shared::pages`]).
pub fn pages(groups: &[[u32; 2]], count: usize) -> Text {
    text(shared::pages(groups, count))
}

/// The numbers alone of the pages of `groups` ([`shared::page_numbers`]).
pub fn page_numbers(groups: &[[u32; 2]]) -> Text {
    text(shared::page_numbers(groups))
}

/// The most page ranges [`pages`] names.
pub const PAGE_RANGES: usize = shared::PAGE_RANGES;

/// A file's size ([`shared::file_size`]).
pub fn file_size(bytes: u64) -> Text {
    text(shared::file_size(bytes))
}

/// An ICC profile class (ICC.1:2022, 7.2.5) in words ([`shared::icc_class`]).
pub fn icc_class(class: &str) -> Text {
    text(shared::icc_class(class))
}

/// The short name of an output intent's standard, by its `/S` ([`shared::intent_standard`]).
pub fn intent_standard(subtype: &str) -> &str {
    shared::intent_standard(subtype)
}

/// A substitute font's file name without its extension ([`shared::substitute`]).
pub fn substitute(file: &str) -> &str {
    shared::substitute(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Registrar, ViewExtension};

    fn english(text: &Text) -> String {
        let mut r = Registrar::new();
        r.add(&ViewExtension).expect("View's extension registers");
        let content = crate::Content::Label(text.clone());
        crate::panels::lines(r.text_tables(), &content).join("\n")
    }

    fn russian(text: &Text) -> String {
        let mut r = Registrar::new();
        r.add(&ViewExtension).expect("View's extension registers");
        let Text::Message { key, args } = text else {
            panic!("a message: {text:?}")
        };
        let russian = crate::Language::RUSSIAN;
        assert!(r.text_tables().has(&russian, key), "no Russian {key:?}");
        r.text_tables()
            .get(&russian, key, args)
            .expect("a Russian text")
    }

    /// a covered area of Σ v = 255 · 90000 (90000 solid pixels) at 300
    /// ppi is 300 × 300 pixels, an inch square: 25.4² = 645.16 mm², 1 in², 72² = 5184 pt²; at
    /// 150 ppi the same pixels are 2 inches square.
    ///
    #[test]
    fn covered_areas() {
        let solid = 255 * 90_000;
        let english = |sum, ppi, unit| english(&covered(sum, ppi, unit));
        assert_eq!(english(solid, 300, Units::Millimeters), "645.16 mm²");
        assert_eq!(english(solid, 300, Units::Inches), "1.000 in²");
        assert_eq!(english(solid, 300, Units::Points), "5184.00 pt²");
        assert_eq!(english(solid, 150, Units::Millimeters), "2580.64 mm²");
        assert_eq!(english(solid, 150, Units::Inches), "4.000 in²");
        assert_eq!(english(solid, 150, Units::Points), "20736.00 pt²");
        // The Russian case: the units
        // come from the Russian texts, the plain ones in a caption likewise, and so does the comma, by
        // `NUMBER`, with every zero kept.
        let at = |unit| {
            in_unit(
                "meter-area",
                unit,
                ["w", "h"].map(|arg| (arg, arg.into())).to_vec(),
            )
        };
        assert_eq!(
            [
                russian(&covered(solid, 300, Units::Millimeters)),
                russian(&covered(solid, 300, Units::Inches)),
                russian(&covered(solid, 300, Units::Points)),
                russian(&at(Units::Millimeters)),
                russian(&at(Units::Inches)),
                russian(&at(Units::Points)),
            ],
            [
                "645,16 мм²",
                "1,000 дюйм²",
                "5184,00 пт²",
                "Область w × h мм",
                "Область w × h\"",
                "Область w × h пт",
            ]
        );
    }

    /// lengths by 72 points and 25.4 mm to the inch (ISO 32000-2:2020,
    /// 8.3.2.3), margins, pages, sizes, ICC classes (ICC.1:2022, 7.2.5) and substitutes.
    #[test]
    fn formatting_follows_h6() {
        assert_eq!(length(595.2756, Units::Millimeters), "210.00");
        assert_eq!(length(595.2756, Units::Inches), "8.268");
        assert_eq!(length(595.2756, Units::Points), "595.28");
        assert_eq!(length(612.0, Units::Inches), "8.500");
        let across = margins([40.0, 20.0, 20.0, 20.0], Units::Millimeters);
        let across: Vec<String> = across.iter().map(english).collect();
        assert_eq!(
            across,
            ["left 14.11 · right 7.06 mm", "top 7.06 · bottom 7.06 mm"]
        );
        let each = margins([20.0; 4], Units::Millimeters);
        assert_eq!(
            each.iter().map(english).collect::<Vec<_>>(),
            ["7.06 mm each side"]
        );
        assert_eq!(english(&pages(&[[1, 3], [5, 5]], 6)), "pages 1–3, 5");
        assert_eq!(english(&pages(&[[2, 2]], 6)), "page 2");
        assert_eq!(english(&pages(&[[1, 6]], 6)), "all pages");
        assert_eq!(english(&pages(&[[1, 2], [3, 6]], 6)), "all pages");
        let odd: Vec<[u32; 2]> = (0..PAGE_RANGES as u32 + 5)
            .map(|i| [2 * i + 1; 2])
            .collect();
        assert_eq!(
            english(&pages(&odd, 40)),
            "pages 1, 3, 5, 7, 9, 11, 13, 15, 17, 19 … and 5 more"
        );
        assert_eq!(english(&file_size(999)), "999 bytes");
        assert_eq!(english(&file_size(1_234_567)), "1.2 MB");
        assert_eq!(english(&icc_class("prtr")), "output");
        assert_eq!(english(&icc_class("abcd")), "abcd");
        assert_eq!(substitute("PDFESymbol-Regular.pfa"), "PDFESymbol-Regular");
    }
}
