//! The canvases of the panels and over the page: an extension registers who makes the part of
//! each, and there is one part for each place a canvas stands in, a section or an own window of a
//! document window, or its page. A widget comes and goes on the same part. Every call of a part passes
//! the border of its extension, and what it shows is checked before a widget has it.
//!
//! What a panel shows may go to another thread and a part may not, so a panel's content names the
//! place ([`CanvasKey`]), as the session does for the page ([`Session::page_canvases`]), and the shell,
//! on the thread of the windows, keeps the parts ([`CanvasParts`]) and drops those whose place is gone
//! by the session.

use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ifpdf_view_extension::canvas::{Act, Answer, Canvas, Part, Place, Waker};

use super::{Session, WindowId};
use crate::Text;
use crate::guest::{Border, CanvasRead, canvas_fits};
use crate::jobs::Wake;

/// Makes the part of a canvas for one place ([`crate::Registrar::canvas`],
/// [`crate::Registrar::page_canvas`]). What it captures, an `Arc` of the program's, is how the part
/// shares a state with the extension's commands and its attendant.
pub type CanvasMaker = Box<dyn Fn(CanvasAt) -> Box<dyn Part> + Send + Sync>;

/// The place a part is made for.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CanvasAt {
    /// The document window.
    pub window: WindowId,
    /// In the panel's own window, not in its section or drawer, nor over the page.
    pub own_window: bool,
}

/// A canvas in its place, by which the shell finds its part.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CanvasKey {
    window: WindowId,
    of: CanvasOf,
    own_window: bool,
}

/// What a canvas was registered as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum CanvasOf {
    Panel {
        panel: &'static str,
        id: &'static str,
    },
    /// The one over the page of this extension.
    Page(&'static str),
}

impl CanvasKey {
    /// The panel; of a canvas over the page its extension.
    pub fn panel(&self) -> &'static str {
        match self.of {
            CanvasOf::Panel { panel, .. } => panel,
            CanvasOf::Page(extension) => extension,
        }
    }

    /// Its own among the pictures and canvases of its panel; `page` of one over the page.
    pub fn id(&self) -> &'static str {
        match self.of {
            CanvasOf::Panel { id, .. } => id,
            CanvasOf::Page(_) => "page",
        }
    }
}

/// A canvas as a panel shows it ([`crate::ViewKind::Canvas`]).
#[derive(Clone, Debug, PartialEq)]
pub struct PanelCanvas {
    pub panel: String,
    /// Its own among the pictures and canvases of its panel.
    pub id: String,
    /// Its part ([`CanvasParts::part`]).
    pub key: CanvasKey,
    /// The place's height over its width in a section, 0.1 to 4.
    pub ratio: f64,
    /// What a screen reader calls it.
    pub name: Text,
}

/// A canvas over the page of a document window ([`Session::page_canvases`]).
#[derive(Clone, Debug, PartialEq)]
pub struct PageCanvas {
    /// Its part ([`CanvasParts::part`]).
    pub key: CanvasKey,
    /// What a screen reader calls it.
    pub name: Text,
}

/// A canvas registered: who makes its parts, and the border they are called within.
pub(crate) struct Maker {
    pub(crate) border: Border,
    pub(crate) of: CanvasOf,
    /// Of one over the page; a panel's content names its own.
    pub(crate) name: Option<Text>,
    pub(crate) make: CanvasMaker,
}

/// The canvases registered and the parts made so far, for the thread of the windows.
pub struct CanvasParts {
    makers: Vec<Arc<Maker>>,
    parts: RefCell<HashMap<CanvasKey, CanvasPart>>,
    /// Wakes the loop: a part was called, or stopped its extension.
    wake: Wake,
}

impl CanvasParts {
    pub(crate) fn new(makers: Vec<Arc<Maker>>, wake: Wake) -> CanvasParts {
        CanvasParts {
            makers,
            parts: RefCell::default(),
            wake,
        }
    }

    /// The part in the place `key`, made at the first call for it; none where that panics, which stops
    /// its extension, or comes after the stop.
    pub fn part(&self, key: CanvasKey) -> Option<CanvasPart> {
        if let Some(part) = self.parts.borrow().get(&key) {
            return Some(part.clone());
        }
        let maker = self.makers.iter().find(|maker| maker.of == key.of)?;
        let at = CanvasAt {
            window: key.window,
            own_window: key.own_window,
        };
        let stopped = maker.border.stop.is();
        let Ok(part) = (maker.border).call("canvas.make", || (maker.make)(at)) else {
            if !stopped {
                (self.wake)();
            }
            return None;
        };
        let part = CanvasPart::new(maker.border.clone(), at, part, &self.wake);
        self.parts.borrow_mut().insert(key, part.clone());
        Some(part)
    }

    /// Lets go of the parts whose document window or own window is closed by now, those of the tabs
    /// an own window showed before too; one a widget stands on goes with the widget. To be called
    /// when the session has changed.
    pub fn settle(&self, session: &Session) {
        let gone: Vec<_> = (self.parts.borrow_mut())
            .extract_if(|key, _| !session.canvas_stands(key))
            .collect();
        // Out of the borrow: what a program does as its part goes is its own.
        drop(gone);
    }
}

impl Session {
    /// The canvases registered, in that order.
    pub(crate) fn set_canvases(&mut self, canvases: Vec<Arc<Maker>>) {
        self.canvases = canvases;
    }

    /// The place of the canvas `id` of `panel`; or why there is none, which stops its extension.
    pub(crate) fn canvas_key(
        &self,
        panel: &str,
        id: &str,
        at: CanvasAt,
    ) -> Result<CanvasKey, String> {
        let its = |of: &CanvasOf| match of {
            CanvasOf::Panel { panel: of, id: own } => (*of, *own) == (panel, id),
            CanvasOf::Page(_) => false,
        };
        let of = (self.canvases.iter().map(|maker| maker.of))
            .find(its)
            .ok_or_else(|| format!("the canvas `{id}` of `{panel}`, which nobody registered"))?;
        Ok(CanvasKey {
            window: at.window,
            of,
            own_window: at.own_window,
        })
    }

    /// The canvases over the page of the document window `window`, the lowest first: one of each
    /// extension that registered it ([`crate::Registrar::page_canvas`]), is on and is not stopped. None
    /// with no document, and none over the tab Differences, where nothing of such an extension is asked.
    pub fn page_canvases(&self, window: WindowId) -> Vec<PageCanvas> {
        if !self.has_document(window) || self.is_differences(window) {
            return Vec::new();
        }
        let runs = |of: &Border| !of.stop.is() && self.extension_on(of.id);
        let makers = self.canvases.iter().filter(|maker| runs(&maker.border));
        makers
            .filter_map(|maker| {
                Some(PageCanvas {
                    key: CanvasKey {
                        window,
                        of: maker.of,
                        own_window: false,
                    },
                    name: maker.name.clone()?,
                })
            })
            .collect()
    }

    /// The number of the document in `window` for a canvas over its page
    /// ([`ifpdf_view_extension::canvas::PageAt::document`]): another one once a document came into the
    /// window, and the same as another area of its pages is shown, or an opening begins and is stopped.
    pub fn page_document(&self, window: WindowId) -> Option<u64> {
        let came = self.came_in.get(&window).copied();
        came.filter(|_| self.has_document(window))
    }

    /// Whether the window of a canvas is open yet, and where it is in an own window, that one.
    fn canvas_stands(&self, key: &CanvasKey) -> bool {
        self.windows.contains(&key.window)
            && (!key.own_window || self.panel_window(key.window, key.panel()))
    }
}

/// The part of one place, shared by [`CanvasParts`] and the widget on it; equal where it is the same
/// part. Once its extension is stopped it shows nothing and passes every act on.
#[derive(Clone)]
pub struct CanvasPart(Rc<Held>);

struct Held {
    border: Border,
    at: CanvasAt,
    /// Never dropped once stopped: its `Drop` may use the state.
    part: RefCell<Option<ManuallyDrop<Box<dyn Part>>>>,
    /// What of its canvas was read before, and is not read again.
    read: RefCell<CanvasRead>,
    /// Its waker was called and it is not told yet. Of the part and not of a widget, so that a call
    /// with no widget there is kept.
    called: Arc<AtomicBool>,
    waker: Waker,
    wake: Wake,
}

impl CanvasPart {
    fn new(border: Border, at: CanvasAt, part: Box<dyn Part>, wake: &Wake) -> CanvasPart {
        let called = Arc::new(AtomicBool::new(false));
        let waker = {
            let (called, wake) = (Arc::clone(&called), Arc::clone(wake));
            Waker::new(move || {
                if !called.swap(true, Ordering::AcqRel) {
                    wake();
                }
            })
        };
        CanvasPart(Rc::new(Held {
            border,
            at,
            part: RefCell::new(Some(ManuallyDrop::new(part))),
            read: RefCell::default(),
            called,
            waker,
            wake: Arc::clone(wake),
        }))
    }

    /// One call of the part within its border; none once stopped. The loop is woken where the
    /// call stops the extension, for no other event need follow.
    fn call<T>(&self, name: &str, call: impl FnOnce(&mut dyn Part) -> T) -> Option<T> {
        let mut part = self.0.part.try_borrow_mut().ok()?;
        let part = part.as_mut()?;
        let stopped = self.0.border.stop.is();
        let said = self.0.border.call(name, || call(part.as_mut())).ok();
        if said.is_none() && !stopped {
            (self.0.wake)();
        }
        said
    }

    /// What stands on the canvas now. None where its extension is stopped, by a wrong answer of this
    /// very call too.
    pub fn show(&self, at: &Place<'_>) -> Option<Canvas> {
        let canvas = self.call("canvas.show", |part| part.show(at))?;
        if let Err(reason) = canvas_fits(&canvas, &mut self.0.read.borrow_mut()) {
            let border = &self.0.border;
            border.stop.set(border.id, "canvas.show", reason);
            (self.0.wake)();
            return None;
        }
        Some(canvas)
    }

    /// What the part did with an act. A press taken back runs no command: what it did goes back.
    pub fn event(&self, at: &Place<'_>, act: &Act) -> Answer {
        let answer = self.call("canvas.event", |part| part.event(at, act));
        let mut answer = answer.unwrap_or_default();
        if matches!(act, Act::Cancel(_)) {
            answer.run = None;
        }
        answer
    }

    /// The place it was made for.
    pub fn at(&self) -> CanvasAt {
        self.0.at
    }

    /// The part's own waker, for its [`Place`].
    pub fn waker(&self) -> &Waker {
        &self.0.waker
    }

    /// Whether its waker was called since this was last asked: [`Act::Woke`] is to be told then. A
    /// call from here on wakes the loop again.
    pub fn take_call(&self) -> bool {
        self.0.called.swap(false, Ordering::AcqRel)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if let Some(part) = self.part.get_mut().take() {
            self.border.discard("canvas.drop", part);
        }
    }
}

impl PartialEq for CanvasPart {
    fn eq(&self, other: &CanvasPart) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for CanvasPart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CanvasPart({}, {:?})", self.0.border.id, self.0.at)
    }
}
