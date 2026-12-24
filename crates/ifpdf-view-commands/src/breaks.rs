//! Highlight Break, the core's side: its pass, the places where a
//! printing ink is weaker than the minimum dot, which `Session::sync_over` marks while it is the
//! window's tool, and the window then draws without edge smoothing (`View::ceiling`). The tool
//! itself is a built-in extension; the minimum dot is the
//! press's (`curve.rs`).

use ifpdf_view_drawing::{InkKind, Look};
use ifpdf_view_qc::{Flexo, Marks, Weak, dot};

use crate::arrangement::Arrangement;
use crate::registry::CommandId;
use crate::view::{Marking, View};

/// The tool Highlight Break: the places with an ink weaker than the minimum dot, marked.
pub const BREAK: &str = "view.break";
/// `break.color`: the color of the marks, a command of its extension.
pub const BREAK_COLOR: CommandId = CommandId::new("break.color");

/// The inks of a view that Highlight Break and Highlight Overprints ask and Simulate Flexo prints:
/// those shown now but the Technical ones, varnish and opaque inks with them,
/// by their names, sorted; hidden inks are not asked.
pub(crate) fn printing_inks(view: &View) -> Vec<String> {
    let shown = view.shown_inks().inks.into_iter();
    let mut inks: Vec<String> = shown
        .filter(|ink| ink.kind != InkKind::Technical)
        .map(|ink| ink.name)
        .collect();
    inks.sort();
    inks
}

/// What marks a view's places with an ink weaker than `tenths` of a percent, each ink under its
/// own minimum dot at that one by the print in effect `by` (`Flexo::dot_of`): what Simulate Flexo
/// loses.
pub(crate) fn marking(view: &View, by: &Flexo, tenths: u32, look: Look) -> Marking {
    let inks = printing_inks(view).into_iter().map(|ink| {
        let weak = by.dot_of(&ink, tenths).map(dot);
        (ink, weak)
    });
    Marking {
        marks: Marks::Weak(Weak {
            inks: inks.collect(),
        }),
        look,
    }
}

/// Tenths of a percent as text: "2", "1.5".
pub(crate) fn percent(tenths: u32) -> String {
    match tenths % 10 {
        0 => format!("{}", tenths / 10),
        rest => format!("{}.{rest}", tenths / 10),
    }
}

/// Highlight Break's settings from the keys it kept before it became an extension,
/// read once; the minimum dot stays the core's.
pub(crate) fn break_before(a: &Arrangement) -> Option<serde_json::Value> {
    ifpdf_view_marks::break_before(&a.break_color, a.break_fading)
}
