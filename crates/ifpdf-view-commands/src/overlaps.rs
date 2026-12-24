//! Highlight Overprints, the core's side: its pass, the places where
//! two or more of the shown printing inks lie over each other, which `Session::sync_over` marks
//! while it is the window's tool, and the window then draws without edge smoothing
//! (`View::ceiling`): a smoothed edge holds both inks of a joint that has no overlap. The tool
//! itself is a built-in extension.

use ifpdf_view_drawing::Look;
use ifpdf_view_qc::{Marks, Overlap};

use super::breaks::printing_inks;
use crate::arrangement::Arrangement;
use crate::view::{Marking, View};

/// The tool Highlight Overprints: the places where inks lie over each other, marked.
pub const OVERLAP: &str = "view.overlap";

/// What marks a view's places where its shown inks lie over each other.
pub(crate) fn marking(view: &View, look: Look) -> Marking {
    Marking {
        marks: Marks::Overlap(Overlap {
            inks: printing_inks(view),
        }),
        look,
    }
}

/// Highlight Overprints' settings from the keys it kept before it became an extension,
/// read once.
pub(crate) fn overlap_before(a: &Arrangement) -> Option<serde_json::Value> {
    let inks = &a.overlap_inks;
    ifpdf_view_marks::overlap_before(&a.overlap_color, a.overlap_fading, a.overlap_any, inks)
}
