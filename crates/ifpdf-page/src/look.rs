//! The pointer's look over the page.

use ifpdf_view_commands::PointerShape;
use masonry::core::CursorIcon;

/// How a shape shows: the system's shape, or our picture of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    System(PointerShape),
    Ours(PointerShape),
}

impl Default for Look {
    fn default() -> Look {
        Look::System(PointerShape::Arrow)
    }
}

/// The icon the surface gives Masonry: the system's, or the marker `Cell` for our picture,
/// which the program above then sets.
pub fn icon(look: Look) -> CursorIcon {
    match look {
        Look::Ours(_) => CursorIcon::Cell,
        Look::System(PointerShape::Hand) => CursorIcon::Grab,
        Look::System(PointerShape::HandClosed) => CursorIcon::Grabbing,
        Look::System(PointerShape::Cross) => CursorIcon::Crosshair,
        Look::System(PointerShape::Move) => CursorIcon::Move,
        Look::System(PointerShape::EdgeLevel) => CursorIcon::RowResize,
        Look::System(PointerShape::EdgeUpright) => CursorIcon::ColResize,
        Look::System(PointerShape::EdgeRising) => CursorIcon::NwseResize,
        Look::System(PointerShape::EdgeFalling) => CursorIcon::NeswResize,
        Look::System(_) => CursorIcon::Default,
    }
}
