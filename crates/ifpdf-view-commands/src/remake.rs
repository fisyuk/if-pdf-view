//! The documents of an extension that makes PDFs, made anew by its new settings:
//! which
//! windows open again, and what goes with a window from one opening to the next. What the person set
//! goes to the new document as it is installed, by [`crate::View::made_anew`]; the number the ways of
//! the inks are drawn from goes with the document itself.

use super::{Open, Session, Source, WindowId};
use crate::guest::Format;
use crate::jobs::Jobs;

impl Session {
    /// The documents of `extension`'s formats that windows show or open are made anew from their
    /// files, by its settings as they are now.
    pub(crate) fn remake(&mut self, extension: &str, jobs: &Jobs) {
        let own: Vec<Format> = (self.formats_known())
            .filter(|format| format.extension() == extension && format.gives_pdf())
            .cloned()
            .collect();
        for window in self.windows.clone() {
            let Some((source, anew)) = self.opens_again(window, &own) else {
                continue;
            };
            tracing::info!(
                window = window.0,
                extension,
                shown = anew,
                "the file opens again by the extension's new settings"
            );
            self.open_again(window, source, anew, jobs);
        }
    }

    /// What `window` opens again for the maker of the formats `own`, and whether that makes the
    /// document it shows anew; none for a window it leaves alone. A window that opens a file is judged
    /// by that opening, for the person asked for that file: the document shown counts only where it is
    /// the one being made anew, whose file need not have a name of the maker's.
    fn opens_again(&self, window: WindowId, own: &[Format]) -> Option<(Source, bool)> {
        let view = self.views.get(&window)?;
        let shown = (view.document)
            .and_then(|id| self.documents.get(&id))
            .filter(|open| {
                let made = open.document.made();
                made.is_some_and(|made| own.iter().any(|format| format.decl().id == made.id))
            });
        if !view.opening {
            return shown.map(|open| (open.source.clone(), true));
        }
        let (_, source) = self.opening_sources.get(&window)?;
        let anew = self.makes_anew(window);
        let path = match source {
            Source::Path(path) => Some(path.clone()),
            Source::Handle(handle) => self.disk.path(handle),
        };
        let named = path.is_some_and(|path| {
            let name = path.to_string_lossy();
            own.iter().any(|format| format.opens_named(&name))
        });
        (named || anew && shown.is_some()).then(|| (source.clone(), anew))
    }

    /// Opens `source` in `window` in place of the opening in flight, or of none: what goes by the
    /// opening generation follows to the new one, the mark of a making anew (`anew`), the spot the
    /// window goes to and the files that wait for its document.
    fn open_again(&mut self, window: WindowId, source: Source, anew: bool, jobs: &Jobs) {
        let generation =
            |session: &Session| (session.views.get(&window)).map(|view| view.opening_generation);
        let Some(from) = generation(self) else {
            return;
        };
        self.begin_opening(window, source, jobs);
        let Some(to) = generation(self) else {
            return;
        };
        if anew {
            self.remaking.insert(window, to);
        }
        self.reopening_mut().follow(window, from, to);
        self.files_follow(window, from, to);
    }

    /// Whether the opening in flight in `window` makes the document it shows anew.
    pub(crate) fn makes_anew(&self, window: WindowId) -> bool {
        (self.views.get(&window)).is_some_and(|view| {
            view.opening && self.remaking.get(&window) == Some(&view.opening_generation)
        })
    }
}

impl Open {
    /// Whether `new` is this document made anew, the size of the page shown apart: by the same format
    /// from the same file, with as many pages. By the format, for one asked about a PDF may leave it
    /// to the engine by its new settings, and the layers then have other object ids.
    pub(super) fn is_made_anew(&self, new: &ifpdf_view_document::Document) -> bool {
        let old = &self.document;
        let same_maker = (old.made().zip(new.made())).is_some_and(|(old, new)| old.id == new.id);
        same_maker && old.file_hash() == new.file_hash() && old.page_count() == new.page_count()
    }
}
