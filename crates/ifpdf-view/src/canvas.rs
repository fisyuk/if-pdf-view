//! The canvas of a program above, in a panel's section, its own window or over the page.
//! Its part is asked in the handler of each event, and its layers
//! are set in the same turn; a layer that only moves is not drawn anew.
//!
//! A content names the place of a canvas and its widget is made by that; the part comes to it from the
//! shell's table right after ([`give`]), for what a panel shows may go to another thread and a part may
//! not.

mod layer;
mod look;
#[cfg(test)]
pub(crate) mod tests;
mod view;

use std::cell::Cell;
use std::rc::Rc;

use ifpdf_page::over::Lays;
use ifpdf_view_commands::{CanvasParts, Invocation, Mods};
use masonry::core::{NewWidget, WidgetId};
pub(crate) use view::CanvasView;

use crate::menu::Platform;
use crate::pointer::Look;
use crate::view::Tree;

/// What a canvas runs, the action of its widget.
#[derive(Debug)]
pub(crate) struct CanvasRun(pub(crate) Invocation);

/// A press began in an area of a canvas over the page: its pane is the active one from now on.
#[derive(Debug)]
pub(crate) struct CanvasPressed;

/// The canvas over the page that has a press, shared by those of a window with its frame, which takes
/// Escape before the widgets do.
pub(crate) type Pressing = Rc<Cell<Option<WidgetId>>>;

/// What the page lays over itself: the canvases registered for it.
pub(crate) const LAYS: Lays = Lays {
    make: |shown, surface| NewWidget::new(CanvasView::over_page(shown, surface)).erased(),
    set: |mut canvas, shown| CanvasView::set_over(&mut canvas.downcast(), shown),
    place: |mut canvas, page| CanvasView::place(&mut canvas.downcast(), page),
};

/// Gives each of `canvases` its part, where it has none yet: to be called when widgets were made. Then
/// tells the parts whose waker was called.
pub(crate) fn tend(
    tree: &mut impl Tree,
    canvases: impl IntoIterator<Item = WidgetId>,
    parts: &CanvasParts,
    platform: Platform,
    pressing: &Pressing,
) {
    for id in canvases {
        tree.edit_id(id, |mut canvas| {
            let mut canvas = canvas.downcast();
            CanvasView::give(&mut canvas, parts, platform, pressing);
            CanvasView::woke(&mut canvas);
        });
    }
}

/// The look of the pointer over the one of `canvases` that has it: of ours the toolkit knows none.
pub(crate) fn pointed(
    tree: &impl Tree,
    canvases: impl IntoIterator<Item = WidgetId>,
) -> Option<Look> {
    let held = tree.captured();
    canvases.into_iter().find_map(|id| {
        let look = tree.look(id, |canvas| {
            let has = held.map_or(canvas.ctx().has_hovered(), |held| held == id);
            let canvas = canvas.downcast::<CanvasView>()?;
            has.then(|| canvas.inner().look()).flatten()
        });
        look.flatten()
    })
}

/// Escape while the canvas over the page that `pressing` names has a press: the press is taken back.
pub(crate) fn escape(tree: &mut impl Tree, pressing: &Pressing) {
    if let Some(id) = pressing.get() {
        tree.edit_id(id, |mut canvas| CanvasView::escape(&mut canvas.downcast()));
    }
}

/// The modifiers held are `mods` now: the toolkit tells no widget of it.
pub(crate) fn modifiers(
    tree: &mut impl Tree,
    canvases: impl IntoIterator<Item = WidgetId>,
    mods: Mods,
) {
    for id in canvases {
        tree.edit_id(id, |mut canvas| {
            CanvasView::modifiers(&mut canvas.downcast(), mods);
        });
    }
}

/// What the toolkit was given since the last [`counted`].
#[cfg(test)]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Counted {
    /// The recordings of each layer, by its id.
    pub(crate) recorded: std::collections::BTreeMap<u32, usize>,
    /// The images handed over for the first time: each goes to the graphics card.
    pub(crate) images: usize,
}

#[cfg(test)]
thread_local! {
    static COUNTED: std::cell::RefCell<Counted> = std::cell::RefCell::default();
}

/// What was recorded and handed over since the last call.
#[cfg(test)]
pub(crate) fn counted() -> Counted {
    COUNTED.take()
}
