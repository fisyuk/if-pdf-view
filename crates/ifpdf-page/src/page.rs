//! The page as the middle of a window's frame has it: its bodies side by side, the document of each, what
//! it is told and what it asks for. It takes the tree, ids and plain values, and knows no shell, no
//! session and no frame: the program above asks those and translates.

use std::cell::{Cell, RefCell};
use std::sync::PoisonError;

use ifpdf_ui::root::{Tree, edit_as};
use ifpdf_view_commands::timing::Paint;
use ifpdf_view_commands::{Texts, WindowId};
use masonry::core::{ErasedAction, LayoutCtx, NewWidget, WidgetId};
use masonry::kurbo::{Point, Size};
use masonry::widgets::{ButtonPress, Flex};

use crate::act::PageAct;
use crate::body::{self, Body, PANES, Words};
use crate::makes::Makes;
use crate::panes::{HeadShown, PaneAct, Panes, bodies_at};
use crate::shown::Shown;
use crate::surface::{Counted, Surface};
use crate::titles::Titles;

/// A pane of the center: its body, and the document that stands there since the page last followed the
/// window's tabs.
struct Paned {
    body: Body,
    document: Option<WindowId>,
    /// The canvases over its page, since the last [`Page::find_canvases`].
    canvases: Vec<WidgetId>,
}

/// The page in the middle of a window: one to three files side by side, or the empty view. All of it
/// but where it stands, which the frame tells by [`Under`]. Shared with the root of the frame, so what
/// changes is in cells: an edit of the tree lays the root out.
pub struct Page {
    /// The widget that has the panes.
    widget: WidgetId,
    /// The panes, from the left, and which of them is the active one.
    ///
    panes: RefCell<Vec<Paned>>,
    active: Cell<usize>,
    /// There are several panes, or there were before the last [`Page::follow`].
    several: Cell<bool>,
    /// The surface of the first pane, which stays as long as the window.
    first: WidgetId,
    makes: Makes,
    titles: Titles,
}

impl Page {
    /// The page with one pane, and its widget.
    pub fn new(words: &Words, makes: Makes, titles: Titles) -> (NewWidget<Flex>, Page) {
        let (center, body, widget) = body::center(words, makes);
        let page = Page {
            widget,
            first: body.surface,
            panes: RefCell::new(vec![Paned {
                body,
                document: None,
                canvases: Vec::new(),
            }]),
            active: Cell::new(0),
            several: Cell::new(false),
            makes,
            titles,
        };
        (center, page)
    }

    /// What the root of the frame tells of the page's place.
    pub fn under(&self) -> Under {
        Under {
            widget: self.widget,
            at: None,
            free: None,
        }
    }

    /// Gives the first body the titles of the boxes, at the frame's first refresh.
    pub fn share(&self, tree: &mut impl Tree) {
        self.share_surface(tree, self.first);
    }

    fn share_surface(&self, tree: &mut impl Tree, surface: WidgetId) {
        let titles = self.titles.clone();
        edit_as::<Surface>(tree, surface, |surface| Surface::share(surface, titles));
    }

    /// The words of the empty view set again: the language changed.
    pub fn say(&self, tree: &mut impl Tree, words: &Words) {
        body::set_center(tree, words);
    }

    /// As many bodies as there are `documents`, those of the window's panes from the left, of which `now`
    /// is the active one; a new body gets its titles. Where each is going to stand says
    /// [`Page::places`], and it is told before anything polls.
    pub fn follow(
        &self,
        tree: &mut impl Tree,
        words: &Words,
        documents: &[WindowId],
        now: WindowId,
    ) {
        let had = self.panes.borrow().len();
        self.several.set(documents.len().max(had) > 1);
        for _ in documents.len().max(1)..had {
            self.panes.borrow_mut().pop();
            tree.edit(PANES, |mut center| Panes::drop_last(&mut center));
        }
        for _ in had..documents.len() {
            let (widget, body) = body::body(words, self.makes, false);
            let ids = body.clone();
            tree.edit(PANES, |mut center| Panes::add(&mut center, widget, ids));
            tree.edit(PANES, |mut center| Panes::tell_surfaces(&mut center));
            self.share_surface(tree, body.surface);
            self.panes.borrow_mut().push(Paned {
                body,
                document: None,
                canvases: Vec::new(),
            });
        }
        for (pane, document) in self.panes.borrow_mut().iter_mut().zip(documents) {
            pane.document = Some(*document);
        }
        let active = documents.iter().position(|pane| *pane == now);
        self.active.set(active.unwrap_or(0));
    }

    /// The area each document is going to be laid out in, and the display's scale, where the center gets
    /// `higher` by what comes or goes over it in the refresh to come; none before the first layout.
    pub fn places(&self, tree: &mut impl Tree, higher: f64) -> Vec<(WindowId, Size, f64)> {
        let measured = tree.edit_id(self.first, |mut surface| {
            surface.downcast::<Surface>().widget.measured()
        });
        let Some((width, height, scale)) = measured.flatten() else {
            return Vec::new();
        };
        let panes = self.panes.borrow();
        let sizes = match tree.edit(PANES, |center| center.widget.laid()) {
            Some(mut size) if self.several.get() => {
                size.height = (size.height + higher).max(0.0);
                let places = bodies_at(size, panes.len()).into_iter();
                places.map(|place| place.size()).collect()
            }
            _ => vec![Size::new(width, height)],
        };
        let documents = panes.iter().filter_map(|pane| pane.document);
        let places = documents.zip(sizes).filter(|(_, size)| size.area() > 0.0);
        places
            .map(|(document, size)| (document, size, scale))
            .collect()
    }

    /// The document of each pane, from the left; none in one that has followed no tab yet.
    pub fn documents(&self) -> Vec<Option<WindowId>> {
        (self.panes.borrow().iter().map(|pane| pane.document)).collect()
    }

    /// The bodies of the panes, from the left.
    pub fn bodies(&self) -> Vec<Body> {
        (self.panes.borrow().iter().map(|pane| pane.body.clone())).collect()
    }

    /// Looks up the canvases over each page, which a refresh of its body brings and takes away.
    pub fn find_canvases(&self, tree: &impl Tree) {
        for pane in self.panes.borrow_mut().iter_mut() {
            let canvases = tree.look(pane.body.surface, |surface| {
                let surface = surface.downcast::<Surface>()?;
                Some(surface.inner().canvases().collect())
            });
            pane.canvases = canvases.flatten().unwrap_or_default();
        }
    }

    /// The canvases over the pages, as last looked up.
    pub fn canvases(&self) -> Vec<WidgetId> {
        let panes = self.panes.borrow();
        (panes.iter().flat_map(|pane| pane.canvases.iter().copied())).collect()
    }

    /// The surface of the active pane: keys are its, and a pop-up that names a place of the document
    /// hangs at it.
    pub fn surface(&self) -> WidgetId {
        let panes = self.panes.borrow();
        (panes.get(self.active.get())).map_or(self.first, |pane| pane.body.surface)
    }

    /// The document of the pane that has `widget`, the surface, a canvas over it or what its empty view
    /// acts by, or of the pane whose head `action` came from. Asked before [`Page::act`], which takes the action.
    pub fn document_of(&self, widget: WidgetId, action: &ErasedAction) -> Option<WindowId> {
        let panes = self.panes.borrow();
        let pane = match action.downcast_ref::<PaneAct>() {
            Some(PaneAct { at, .. }) => panes.get(*at),
            None => {
                let of = |body: &Body| [body.surface, body.open, body.told];
                let has = |pane: &&Paned| {
                    of(&pane.body).contains(&widget) || pane.canvases.contains(&widget)
                };
                panes.iter().find(has)
            }
        };
        pane?.document
    }

    /// What `action` of `widget` asks for; the action itself back where it is none of the page's.
    pub fn act(&self, widget: WidgetId, action: ErasedAction) -> Result<PageAct, ErasedAction> {
        if let Some(PaneAct { act, .. }) = action.downcast_ref::<PaneAct>() {
            return Ok(PageAct::Head(*act));
        }
        let opens = |pane: &Paned| pane.body.open == widget;
        if action.is::<ButtonPress>() && self.panes.borrow().iter().any(opens) {
            return Ok(PageAct::Open);
        }
        action.downcast::<PageAct>().map(|act| *act)
    }

    /// The document whose pane has the pointer: the one with the press, else the one under it; none
    /// where it is on no page.
    pub fn pointed(&self, tree: &impl Tree) -> Option<WindowId> {
        let panes = self.panes.borrow();
        let held = tree.captured();
        let has = |pane: &&Paned, held| pane.body.surface == held || pane.canvases.contains(&held);
        let held = held.and_then(|held| panes.iter().find(|pane| has(pane, held)));
        let under = |pane: &&Paned| {
            let hovered = tree.look(pane.body.surface, |surface| surface.ctx().has_hovered());
            hovered == Some(true)
        };
        held.or_else(|| panes.iter().find(under))?.document
    }

    /// What it painted for the frame just drawn, its surfaces added up.
    pub fn painted(&self) -> Option<Paint> {
        let mut sum: Option<Paint> = None;
        for pane in self.panes.borrow().iter() {
            let mut cell = (pane.body.cell.lock()).unwrap_or_else(PoisonError::into_inner);
            if let Some(paint) = cell.paint.take() {
                let sum = sum.get_or_insert_default();
                sum.ms += paint.ms;
                sum.pieces += paint.pieces;
                sum.culled += paint.culled;
                sum.fresh += paint.fresh;
                sum.fresh_bytes += paint.fresh_bytes;
                sum.pictures += paint.pictures;
            }
        }
        sum
    }
}

/// What the root of the frame keeps of the page, to tell it its place at each layout.
pub struct Under {
    /// The widget that has the panes.
    widget: WidgetId,
    /// What was told last.
    at: Option<Point>,
    free: Option<f64>,
}

impl Under {
    /// The page's place in the window. A surface snaps the picture to it, and the toolkit paints no
    /// widget that moved and kept its size.
    pub fn at(&mut self, ctx: &mut LayoutCtx<'_>, at: Point) {
        if self.at.replace(at).is_some_and(|before| before != at) {
            ctx.mutate_later(self.widget, |mut panes| {
                Panes::moved(&mut panes.downcast());
            });
        }
    }

    /// Where what lies over the page ends, from its top. A surface is laid out before that, and places a
    /// tool's box under it: it lays itself out anew when it changes.
    pub fn free(&mut self, ctx: &mut LayoutCtx<'_>, free: f64) {
        if self.free.replace(free) != Some(free) {
            ctx.mutate_later(self.widget, move |mut panes| {
                Panes::set_free_top(&mut panes.downcast(), free);
            });
        }
    }
}

/// Brings the body of a pane to what its document shows. What its surface counted in that, but for the
/// painting, which [`Page::painted`] takes.
pub fn show(tree: &mut impl Tree, body: &Body, shown: &Shown, texts: &Texts) -> Counted {
    body::refresh_body(tree, body, shown, texts);
    let mut cell = (body.cell.lock()).unwrap_or_else(PoisonError::into_inner);
    let counted = std::mem::take(&mut *cell);
    cell.paint = counted.paint;
    counted
}

/// The heads of the panes, from the left; none where there is one pane.
pub fn heads(tree: &mut impl Tree, shown: &[HeadShown]) {
    if !shown.is_empty() {
        tree.edit(PANES, |mut center| Panes::set_heads(&mut center, shown));
    }
}
