//! The objects of a page that an extension leaves out of its picture:
//! each page of a window has a set of its own, and every document that comes into
//! the window begins with none. Stored nowhere.

use std::collections::BTreeMap;

use ifpdf_view_document::Tilt;
use ifpdf_view_drawing::{Drawn, PaintNames, PaintsOut};
use ifpdf_view_extension::Native;

use super::{Session, View, WindowId};

/// The set of one page.
#[derive(Clone, Debug)]
pub(crate) struct Given {
    /// The extension that gave it.
    by: &'static str,
    paints_out: PaintsOut,
    /// The value as given, which the extension is answered.
    native: Native,
}

/// The sets of a window, by page; none of them is empty.
pub(crate) type Sets = BTreeMap<usize, Given>;

impl View {
    /// What is left out of the page shown.
    pub(super) fn paints_out(&self) -> PaintsOut {
        (self.paints_out.get(&self.page))
            .map(|given| given.paints_out.clone())
            .unwrap_or_default()
    }

    /// Whether something is left out of the page shown.
    pub(crate) fn hides_paints(&self) -> bool {
        self.paints_out.contains_key(&self.page)
    }

    /// How many of the pages have something left out.
    pub(crate) fn pages_left_out(&self) -> usize {
        self.paints_out.len()
    }

    /// [`View::drawn`] with nothing left out and upright: how what is told of the file, and what is
    /// drawn of another page, is asked.
    pub(crate) fn drawn_whole(&self) -> Drawn {
        Drawn {
            tilt: Tilt::NONE,
            ..self.drawn().whole()
        }
    }

    /// [`View::read_as`] without the objects left out of the page shown: how what is measured on the
    /// picture is read.
    pub(crate) fn measured_as(&self) -> Drawn {
        Drawn {
            paints_out: self.paints_out(),
            ..self.read_as()
        }
    }
}

impl Session {
    /// `by` gives `set` for `page` of the document of `window`, in place of the one there; none, or
    /// an empty one, takes back its own. Nothing where the window shows another document than
    /// `document`. The page shown is drawn again where its set is another.
    pub(crate) fn leave_out(
        &mut self,
        window: WindowId,
        by: &'static str,
        document: u64,
        page: usize,
        set: Option<(PaintNames, Native)>,
    ) {
        let Some(view) = (self.views.get_mut(&window))
            .filter(|view| view.document.is_some_and(|shown| shown.0 == document))
        else {
            return;
        };
        let Some((names, native)) = set.filter(|(names, _)| !names.is_empty()) else {
            self.take_back_left_out(window, by, Some(page));
            return;
        };
        let given = Given {
            by,
            paints_out: PaintsOut::new(page, names),
            native,
        };
        let before = view.paints_out.get(&page);
        let same = before.is_some_and(|before| before.paints_out == given.paints_out);
        if same || page != view.page {
            view.paints_out.insert(page, given);
        } else {
            self.draw_anew(window, |view| {
                view.paints_out.insert(page, given);
            });
        }
    }

    /// `by` takes back its set of `page` of `window`, or of every page.
    pub(crate) fn take_back_left_out(&mut self, window: WindowId, by: &str, page: Option<usize>) {
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        let stays =
            |at: &usize, given: &mut Given| given.by != by || page.is_some_and(|page| page != *at);
        let mut left = view.paints_out.clone();
        left.retain(stays);
        if left.contains_key(&view.page) == view.paints_out.contains_key(&view.page) {
            view.paints_out = left;
        } else {
            self.draw_anew(window, |view| view.paints_out = left);
        }
    }

    /// The status line's part on the page shown, where an extension leaves something out of it.
    pub fn left_out_status(&self, window: WindowId) -> Option<&'static str> {
        (self.views.get(&window)?.hides_paints()).then_some("status-left-out")
    }

    /// Whether the extension `by` has a set in a window.
    pub(super) fn leaves_out(&self, by: &str) -> bool {
        let mut sets = self
            .views
            .values()
            .flat_map(|view| view.paints_out.values());
        sets.any(|given| given.by == by)
    }

    /// The very value `by` gave for `page` of `window`, while it stands.
    pub(crate) fn left_out_by(&self, window: WindowId, by: &str, page: usize) -> Option<Native> {
        let given = self.views.get(&window)?.paints_out.get(&page)?;
        (given.by == by).then(|| given.native.clone())
    }
}
