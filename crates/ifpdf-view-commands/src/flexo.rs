//! Simulate Flexo: the quality control tool that shows the
//! highlights as a flexo press will print them. The tool is a guest of the interface:
//! it keeps Prints
//! at, Gain up to, the graph's fold and part, and answers `Treatment::Print`. What stays here is
//! View's: the press, its minimum dot and the curve read from a file (`curve.rs`),
//! and the print of the composites by the guest's part (`printed`), which `Session::sync_over`
//! takes while it is the window's tool; the window then draws without edge smoothing
//! (`View::ceiling`): a smoothed edge is a mean, which a press does not print.

use std::collections::BTreeMap;
use std::sync::Arc;

use ifpdf_view_drawing::Print;
use ifpdf_view_qc::{DOT, Flexo, Numbers, PRINTS, RANGE};
use serde_json::{Map, Value};

use super::Session;
use super::breaks::printing_inks;
use crate::arrangement::Arrangement;
use crate::registry::CommandId;
use crate::view::{Printed, View};

/// The tool Simulate Flexo: the highlights as they will print.
pub const FLEXO: &str = "view.flexo";
/// `flexo.prints`, the guest's: what the minimum dot prints at.
pub const FLEXO_PRINTS: CommandId = CommandId::new("flexo.prints");
/// `flexo.range`, the guest's: up to what percent the print strengthens the highlights.
pub const FLEXO_RANGE: CommandId = CommandId::new("flexo.range");
/// `flexo.graph`, the guest's: the graph folded or not, and the part it shows.
pub const FLEXO_GRAPH: CommandId = CommandId::new("flexo.graph");

/// The print of a view's inks `by` the numbers or a curve, from the file `file`: one table for
/// all the inks that print by the same curve.
pub(crate) fn printed(view: &View, by: Flexo, file: Option<String>) -> Printed {
    let mut made = BTreeMap::new();
    let inks = printing_inks(view).into_iter();
    let tables = inks.map(|ink| {
        let of = by.of(&ink);
        let table = made.entry(of).or_insert_with(|| Arc::new(by.table_by(of)));
        (ink, Arc::clone(table))
    });
    let print = Print {
        tables: tables.collect(),
    };
    Printed { by, file, print }
}

/// The settings of Simulate Flexo read from the keys it kept before it became an extension:
/// each of the six where it is not the default. Their
/// form is the guest's (`ifpdf-view-press`): `prints`, `range`, `curve_prints`, `curve_prints_on`,
/// `graph`, `whole`.
pub(crate) fn before(a: &Arrangement) -> Option<Value> {
    let mut entry = Map::new();
    let mut off = |key: &str, value: Value, default: Value| {
        if value != default {
            entry.insert(key.to_string(), value);
        }
    };
    off("prints", a.flexo_prints.into(), PRINTS.into());
    off("range", a.flexo_range.into(), RANGE[0].into());
    off("curve_prints", a.flexo_curve_prints.into(), PRINTS.into());
    off(
        "curve_prints_on",
        a.flexo_curve_prints_on.into(),
        false.into(),
    );
    off("graph", a.flexo_graph.into(), true.into());
    off("whole", a.flexo_whole.into(), false.into());
    (!entry.is_empty()).then_some(Value::Object(entry))
}

impl Session {
    /// A number Simulate Flexo keeps in its settings (the guest's form, [`before`]), in tenths of
    /// a percent; none where it is not kept or no such number.
    fn flexo_kept(&self, key: &str) -> Option<u32> {
        let kept = self.start.extension_settings.get(FLEXO)?.get(key)?;
        u32::try_from(kept.as_u64()?).ok()
    }

    /// The numbers of the print asked for, one set for the application: the minimum dot, and
    /// Prints at and Gain up to as Simulate Flexo keeps them; the two out of order (Prints at
    /// under 0.4 %, not under Gain up to, or Gain up to over 100 %) take their defaults.
    pub fn flexo_numbers(&self) -> Numbers {
        let ([_, least, _], [_, most]) = (DOT, RANGE);
        let prints = self.flexo_kept("prints").unwrap_or(PRINTS);
        let range = self.flexo_kept("range").unwrap_or(RANGE[0]);
        let (prints, range) = match least <= prints && prints < range && range <= most {
            true => (prints, range),
            false => (PRINTS, RANGE[0]),
        };
        Numbers {
            dot: self.start.minimum_dot,
            prints,
            range,
        }
    }

    /// Prints at of the way Curve in tenths, 0.1 to 99.9 %, where Simulate Flexo keeps it on;
    /// out of range, the default.
    pub(crate) fn flexo_curve_prints(&self) -> Option<u32> {
        let on = (self.start.extension_settings.get(FLEXO))
            .and_then(|kept| kept.get("curve_prints_on"))
            .and_then(Value::as_bool);
        let prints = self.flexo_kept("curve_prints");
        let prints = prints.filter(|tenths| (1..=999).contains(tenths));
        on.unwrap_or(false).then_some(prints.unwrap_or(PRINTS))
    }

    /// Whether the plates of the curve loaded are made with its file's compensation: it holds one
    /// and they are chosen so (`flexo.plates`); false with no curve (`Query::Press`).
    pub(crate) fn flexo_compensated(&self) -> bool {
        let plates = self.start.flexo_plates;
        (self.flexo_curve()).is_some_and(|stored| plates && stored.curve.compensates())
    }
}
