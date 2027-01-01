//! The documents of an extension that makes PDFs, made anew by its new settings:
//! which
//! windows open again, and what goes with a window from one opening to the next. What the person set
//! goes to the new document as it is installed, by [`crate::View::made_anew`]; the number the ways of
//! the inks are drawn from goes with the document itself.

use std::path::PathBuf;

use serde_json::Value;

use super::{Answered, Open, Opened, Remaking, Session, Source, WindowId, WindowRequest};
use crate::guest::{Again, Format};
use crate::jobs::Jobs;

impl Session {
    /// The documents of `extension`'s formats that windows show or open are made anew from their
    /// files, by its settings as they are now.
    pub(crate) fn remake(&mut self, extension: &str, jobs: &Jobs) {
        let own = self.makers_of(extension);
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
            let answer = match self.remaking.get(&window) {
                _ if !anew => None,
                Some(of) if self.makes_anew(window) => of.answer.clone(),
                _ => self.shown(window).and_then(Open::answered),
            };
            self.open_again(window, source, anew.then_some(answer), jobs);
        }
    }

    /// The document `window` shows, where a format of `extension` made it, is made anew from its file
    /// by `answer`, which it has from then on ([`ifpdf_view_extension::Effect::RemakeFile`]); nothing
    /// where the window opens another file.
    pub(crate) fn remake_file(
        &mut self,
        window: WindowId,
        extension: &str,
        answer: Value,
        jobs: &Jobs,
    ) {
        if self.describes(window, extension) {
            self.describe_again(window, |of| of.answer = Some(answer), jobs);
            return;
        }
        let own = self.makers_of(extension);
        let Some((source, true)) = self.opens_again(window, &own) else {
            return;
        };
        let made = self.shown(window).and_then(|open| open.document.made());
        let Some(format) = made.map(|made| made.id.clone()) else {
            return;
        };
        tracing::info!(
            window = window.0,
            extension,
            "the document is made anew by the person's answer"
        );
        let answer = Some(Answered { format, answer });
        self.file_question_closed(window);
        self.open_again(window, source, Some(answer), jobs);
    }

    /// Whether `window` shows a document whose pages a reader of `extension` describes, and opens no
    /// other file.
    pub(crate) fn describes(&self, window: WindowId, extension: &str) -> bool {
        let comes = self.views.get(&window).is_none_or(crate::View::comes);
        let reader = self.shown(window).and_then(|open| open.reader.as_ref());
        reader.is_some_and(|reader| reader.extension() == extension)
            && (!comes || self.makes_anew(window))
    }

    /// Whether `window` shows a PDF that a format of `extension` made.
    pub(crate) fn made_by(&self, window: WindowId, extension: &str) -> bool {
        let made = self.shown(window).and_then(|open| open.document.made());
        made.is_some_and(|made| {
            let mut own = self.formats_known();
            own.any(|format| format.extension() == extension && format.decl().id == made.id)
        })
    }

    /// The document of pages `window` shows is described anew, with `change`. An opening again in flight
    /// is replaced, and what it was to bring goes on with this one.
    fn describe_again(
        &mut self,
        window: WindowId,
        change: impl FnOnce(&mut Again),
        jobs: &Jobs,
    ) -> Option<()> {
        let reader = self.shown(window)?.reader.clone()?;
        let flight = self
            .remaking
            .get(&window)
            .filter(|_| self.makes_anew(window));
        let before = flight.map_or_else(
            || Again {
                answer: reader.answer().cloned(),
                added: reader.added().to_vec(),
                picked: Vec::new(),
            },
            |of| of.again.clone(),
        );
        let mut again = before;
        change(&mut again);
        tracing::info!(window = window.0, "the document is described anew");
        let from = self.views.get(&window)?.opening_generation;
        let generation = self.begin_again(window, &reader, again.clone(), jobs)?;
        let format = reader.format_id().to_string();
        let remaking = Remaking {
            generation,
            answer: (again.answer.clone()).map(|answer| Answered { format, answer }),
            again,
        };
        self.remaking.insert(window, remaking);
        self.reopening_mut().follow(window, from, generation);
        self.files_follow(window, from, generation);
        Some(())
    }

    /// The files `removed`, by their numbers, go from those added to the document of pages `window`
    /// shows, with the person's `answer` where one came too ([`ifpdf_view_extension::Effect::RemoveFile`]):
    /// nothing where `extension` does not describe it or none of them was added.
    pub(crate) fn remove_files(
        &mut self,
        window: WindowId,
        extension: &str,
        (removed, answer): (&[u32], Option<Value>),
        jobs: &Jobs,
    ) {
        if !self.describes(window, extension) {
            return;
        }
        let flight = self
            .remaking
            .get(&window)
            .filter(|_| self.makes_anew(window));
        let shown = self.shown(window).and_then(|open| open.reader.as_ref());
        let added = match flight {
            Some(of) => &of.again.added[..],
            None => shown.map_or(&[][..], |reader| reader.added()),
        };
        if answer.is_none() && !added.iter().any(|file| removed.contains(file)) {
            tracing::info!(window = window.0, ?removed, "no file added has the number");
            return;
        }
        let change = |again: &mut Again| {
            again.added.retain(|file| !removed.contains(file));
            again.answer = answer.or(again.answer.take());
        };
        self.describe_again(window, change, jobs);
    }

    /// What asks the person for one more file for the document of pages `window` shows, which
    /// `extension` describes ([`ifpdf_view_extension::Effect::AddFile`]); none for any other.
    pub(crate) fn wants_file(&self, window: WindowId, extension: &str) -> Option<WindowRequest> {
        let open = self
            .shown(window)
            .filter(|_| self.describes(window, extension))?;
        let (extensions, name) = open.reader.as_ref()?.of_format();
        Some(WindowRequest::AddFile {
            window,
            document: open.source.clone(),
            format: name.to_string(),
            extensions: extensions.to_vec(),
        })
    }

    /// The file at `path`, which the person picked for `document` ([`WindowRequest::AddFile`]), is
    /// added to it, and it is described anew. It goes no further than here: the extension is told its
    /// name alone. Refused at once where the window shows another document by now and for a file of
    /// another kind; what the disk says of it is told in the window.
    pub fn add_file(
        &mut self,
        window: WindowId,
        document: &Source,
        path: PathBuf,
        jobs: &Jobs,
    ) -> Result<(), crate::Error> {
        let name = (path.file_name().unwrap_or_default().to_string_lossy()).into_owned();
        let of = self.shown(window).and_then(|open| open.reader.as_ref());
        let of = of.filter(|_| self.still_over(window, document));
        let reader = of.filter(|reader| self.describes(window, reader.extension()));
        let Some(reader) = reader else {
            return Err(crate::Error::new("window.another").arg("name", name));
        };
        if let Some(refused) = reader.refuses_ending(&name) {
            return Err(refused);
        }
        self.describe_again(window, |again| again.picked.push(path), jobs);
        Ok(())
    }

    /// What `extension` asks about the document `window` shows, where one of its formats made it, or
    /// what its reader told of its pages; none while the window opens another file
    /// ([`ifpdf_view_extension::Query::About`]).
    pub(crate) fn asked_about(&self, window: WindowId, extension: &str) -> Option<&Value> {
        let view = self.views.get(&window)?;
        if view.comes() && !self.makes_anew(window) {
            return None;
        }
        let open = self.shown(window)?;
        if let Some(reader) = &open.reader {
            let own = reader.extension() == extension;
            return own.then_some(open.about.as_ref())?;
        }
        let made = &open.document.made()?.id;
        let own = |format: &Format| format.extension() == extension && format.decl().id == *made;
        (self.formats_known().any(own)).then_some(open.about.as_ref())?
    }

    /// The document `window` shows.
    pub(super) fn shown(&self, window: WindowId) -> Option<&Open> {
        let id = self.views.get(&window)?.document?;
        self.documents.get(&id)
    }

    /// The formats of `extension` that a PDF is made of.
    fn makers_of(&self, extension: &str) -> Vec<Format> {
        (self.formats_known())
            .filter(|format| format.extension() == extension && format.gives_pdf())
            .cloned()
            .collect()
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
        if !view.comes() {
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
    /// opening generation follows to the new one, the mark of a making anew (`anew`, with the answer
    /// it is made by), the spot the window goes to and the files that wait for its document.
    fn open_again(
        &mut self,
        window: WindowId,
        source: Source,
        anew: Option<Option<Answered>>,
        jobs: &Jobs,
    ) {
        let generation =
            |session: &Session| (session.views.get(&window)).map(|view| view.opening_generation);
        let Some(from) = generation(self) else {
            return;
        };
        self.begin_opening(window, source, anew.clone().flatten(), jobs);
        let Some(to) = generation(self) else {
            return;
        };
        if let Some(answer) = anew {
            let remaking = Remaking {
                generation: to,
                answer,
                again: Again::default(),
            };
            self.remaking.insert(window, remaking);
        }
        self.reopening_mut().follow(window, from, to);
        self.files_follow(window, from, to);
    }

    /// Whether the opening in flight in `window` makes the document it shows anew.
    pub(crate) fn makes_anew(&self, window: WindowId) -> bool {
        (self.views.get(&window)).is_some_and(|view| {
            let generation = self.remaking.get(&window).map(|of| of.generation);
            view.comes() && generation == Some(view.opening_generation)
        })
    }
}

impl Open {
    /// The person's answer about it, for the format that made it.
    pub(super) fn answered(&self) -> Option<Answered> {
        let (made, answer) = self.document.made().zip(self.answer.clone())?;
        Some(Answered {
            format: made.id.clone(),
            answer,
        })
    }

    /// Whether `new` is this document described anew: by another answer, or with other files added.
    pub(super) fn is_described_anew(&self, new: &Opened) -> bool {
        let of = self.reader.as_ref().zip(new.reader.as_ref());
        of.is_some_and(|(old, new)| old.is_of(new))
    }

    /// Whether `new` is this document made anew, the size of the page shown apart: by the same format
    /// from the same file, with as many pages; of one of pages, described anew. By the format, for one asked about a PDF may leave it
    /// to the engine by its new settings, and the layers then have other object ids.
    pub(super) fn is_made_anew(&self, opened: &Opened) -> bool {
        let (old, new) = (&self.document, &opened.document);
        let same_maker = (old.made().zip(new.made())).is_some_and(|(old, new)| old.id == new.id);
        (same_maker || self.is_described_anew(opened))
            && old.file_hash() == new.file_hash()
            && old.page_count() == new.page_count()
    }
}
