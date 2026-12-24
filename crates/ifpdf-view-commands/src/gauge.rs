//! The Size Gauge's part in the core: its guest, the
//! built-in extension `view.gauge` of `ifpdf-view-gauge`; its settings read once from the keys the
//! arrangement kept before it became one; and what the core's own passes share with
//! it (the catch's measure across lines, the letters' click, the letter shares of the Deeper
//! zoom's sight).

use serde_json::Value;

use crate::Arrangement;
use crate::registry::CommandId;
use crate::session::quality::MarkColor;

pub use ifpdf_view_gauge::{KeptSize, read_kept};

/// The tool's id.
pub const GAUGE: &str = ifpdf_view_gauge::GAUGE;
pub const GAUGE_SET: CommandId = CommandId::new(ifpdf_view_gauge::GAUGE_SET);
pub const GAUGE_CLEAR: CommandId = CommandId::new(ifpdf_view_gauge::GAUGE_CLEAR);
pub const GAUGE_SHOW: CommandId = CommandId::new(ifpdf_view_gauge::GAUGE_SHOW);
pub const GAUGE_KEEP: CommandId = CommandId::new(ifpdf_view_gauge::GAUGE_KEEP);
pub const GAUGE_NAME: CommandId = CommandId::new(ifpdf_view_gauge::GAUGE_NAME);
pub const GAUGE_DROP: CommandId = CommandId::new(ifpdf_view_gauge::GAUGE_DROP);
pub const GAUGE_COLOR: CommandId = CommandId::new(ifpdf_view_gauge::GAUGE_COLOR);
pub const GAUGE_FADING: CommandId = CommandId::new(ifpdf_view_gauge::GAUGE_FADING);

/// How much the page outside the band is faded at first, percent: the old key's default.
pub(crate) const FADING_DEFAULT: u32 = ifpdf_view_gauge::FADING_DEFAULT;
/// The color of the lines at first: the old key's default.
pub(crate) const COLOR_DEFAULT: MarkColor = MarkColor::READY[2];

/// A capital's height in a common sans serif, in shares of the type size: other
/// fonts differ, so a type size from it is an estimate. The Deeper zoom's sight draws its curve of
/// type sizes by it.
pub const CAPITAL_SHARE: f64 = 0.716;
/// The small x's height in a common sans serif, in shares of the type size.
pub const X_SHARE: f64 = 0.519;

/// A release at most this far from a place (logical pixels) is a click there.
pub(crate) const CLICK: f64 = 3.0;

/// The Size Gauge, a guest of the interface registered as the built-in extension `view.gauge`.
///
pub(crate) fn guest() -> Box<dyn ifpdf_view_extension::Guest> {
    Box::new(ifpdf_view_gauge::Gauge::new())
}

/// The gauge's settings as the arrangement kept them before it became an extension: the kept
/// sizes, the lines' color and Fading, the catch and the estimate, in the guest's stored form;
/// `None` where all five are at their defaults.
pub(crate) fn before(a: &Arrangement) -> Option<Value> {
    let stored = ifpdf_view_gauge::stored(
        &a.gauge_sizes,
        &a.gauge_color,
        a.gauge_fading,
        a.gauge_snap,
        a.gauge_estimate,
    );
    (stored.as_object())
        .is_some_and(|form| !form.is_empty())
        .then_some(stored)
}

/// An angle by the rest of 180 in hundredths of a degree: from 0
/// up to 180, never −0, never 180.
pub fn rest(angle: f64) -> f64 {
    (angle * 100.0).round().rem_euclid(18000.0) / 100.0 + 0.0
}

/// The place of a point across lines at `angle`, along their normal (the catch's walk,
/// `geometry.rs`): at 0 and 90 its y and its x as they are, to the last bit;
/// the one normal of the catch, `ifpdf_view_qc::normal`.
pub(crate) fn along(at: [f64; 2], angle: f64) -> f64 {
    let [x, y] = at;
    match angle {
        0.0 => y,
        90.0 => x,
        _ => {
            let [sin, cos] = ifpdf_view_qc::normal(angle);
            x * sin + y * cos
        }
    }
}
