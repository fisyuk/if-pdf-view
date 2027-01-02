//! What the page was asked: the action its widgets submit, which the program above makes its own input
//! of.

use ifpdf_view_commands::{Invocation, PointerEvent};

use crate::panes::HeadAct;

#[derive(Clone, Debug, PartialEq)]
pub enum PageAct {
    /// The size of the page's area in logical pixels and the display scale.
    Area { width: f64, height: f64, scale: f64 },
    /// Where that area's part with nothing laid over it begins, from its top, logical pixels.
    FreeTop(f64),
    /// A pointer event over the page's area.
    Pointer(PointerEvent),
    /// A widget over the page runs an invocation.
    Run(Invocation),
    /// The secondary press of a linked window's sign: its menu opens at this point of the area.
    LinkMenu([f64; 2]),
    /// A sign at the page pressed by a screen reader: what its press by the pointer does, with the
    /// text key of its heading in Messages.
    Messages(&'static str),
    /// The button at a command for a terminal: its text for the clipboard.
    Copy(String),
    /// The "Open…" button of the empty view.
    Open,
    /// A press on a pane's head or on a button of it; of which pane says
    /// [`Page::document_of`](crate::page::Page::document_of).
    Head(HeadAct),
}
