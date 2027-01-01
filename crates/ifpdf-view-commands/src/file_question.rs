//! The question about the file of a document: the
//! extension that made the document asks what the file leaves out ([`Request::Question`]), in a small
//! window of its own. Here is what a window has of it: whether it is open, and what the person has
//! chosen in it so far. The answer lives with the open document; nothing of it is saved.
//!
//! [`Request::Question`]: ifpdf_view_extension::Request::Question

use ifpdf_view_extension::Draft;
use serde_json::Value;

use super::{Session, WindowId};
use crate::{Invocation, Text};

/// What the window of a question shows, from top to bottom
/// ([`ifpdf_view_extension::FileQuestion`]).
#[derive(Clone, Debug, PartialEq)]
pub struct FileQuestion {
    pub title: Text,
    pub note: Option<Text>,
    /// The name of each choice and what comes of it.
    pub choices: Vec<(Text, Option<Text>)>,
    pub chosen: usize,
    pub number: Option<FileNumber>,
    /// Why what stands chosen cannot be.
    pub refused: Option<Text>,
    /// What OK runs.
    pub run: Option<Invocation>,
}

/// The number of a [`FileQuestion`].
#[derive(Clone, Debug, PartialEq)]
pub struct FileNumber {
    pub label: Text,
    pub value: f64,
    pub decimals: u8,
    pub range: [f64; 2],
    pub about: Option<Text>,
}

/// The open question of a window.
#[derive(Default)]
pub(crate) struct Asking {
    draft: Option<Draft>,
    /// Its row in Messages was pressed: its window comes to the front.
    front: bool,
}

/// What a document had of a question before another came in its place.
pub(crate) struct Before {
    pub asked: bool,
}

impl Session {
    /// The windows whose question is open.
    pub fn file_questions(&self) -> impl Iterator<Item = WindowId> + '_ {
        (self.windows().iter().copied()).filter(|window| self.asks_file(*window))
    }

    /// Whether the question of `window` is open.
    pub fn asks_file(&self, window: WindowId) -> bool {
        self.asking.contains_key(&window)
    }

    /// The question of `window`, by what the person has chosen in it so far; none where it is not
    /// open, or nothing is asked any more: it is then ended.
    pub fn file_question(&mut self, window: WindowId) -> Option<FileQuestion> {
        let draft = self.asking.get(&window)?.draft.clone();
        let question = self.file_question_of(window, draft);
        if question.is_none() {
            self.asking.remove(&window);
        }
        question
    }

    fn file_question_of(&self, window: WindowId, draft: Option<Draft>) -> Option<FileQuestion> {
        let (format, about) = self.document_about(window)?;
        format.question(self, about.clone(), draft)
    }

    /// What the person has chosen in the question of `window` and OK has not run yet.
    pub fn file_question_set(&mut self, window: WindowId, draft: Draft) {
        if let Some(asking) = self.asking.get_mut(&window)
            && draft.number.is_none_or(f64::is_finite)
        {
            asking.draft = Some(draft);
        }
    }

    /// What OK runs in the question of `window`; none where what stands chosen cannot be.
    pub fn file_question_run(&mut self, window: WindowId) -> Option<Invocation> {
        self.file_question(window)?.run
    }

    /// The window of the question was closed without an answer: what was chosen in it goes.
    pub fn file_question_closed(&mut self, window: WindowId) {
        self.asking.remove(&window);
    }

    /// Whether the window of the question of `window` is to come to the front, told once.
    pub fn file_question_to_front(&mut self, window: WindowId) -> bool {
        (self.asking.get_mut(&window)).is_some_and(|asking| std::mem::take(&mut asking.front))
    }

    /// Opens the question of `window` by its row in Messages, or brings its window to the front.
    pub(crate) fn ask_file(&mut self, window: WindowId) {
        if self.document_about(window).is_some() {
            self.asking.entry(window).or_default().front = true;
        }
    }

    /// What the document `window` shows has of a question now, before another comes.
    pub(crate) fn asked_before(&self, window: WindowId) -> Before {
        let shown = self.shown(window);
        Before {
            asked: shown.is_some_and(|open| open.about.is_some() || open.answer.is_some()),
        }
    }

    /// The question of `window` as its new document came, `before` of the one it stands in place of,
    /// none for an opening: it opens by itself for an opening, and for a document whose file was
    /// asked nothing about before and that has no answer; else it stays as it is.
    pub(crate) fn asks_anew(&mut self, window: WindowId, before: Option<Before>) {
        let Some(open) = self.shown(window) else {
            return;
        };
        // A document of pages has an `about` by which nothing is asked.
        let made = open.document.made().is_some();
        let (about, answered) = (made && open.about.is_some(), open.answer.is_some());
        let opens = match before {
            None => true,
            Some(before) => !before.asked && !answered,
        };
        if !about {
            self.asking.remove(&window);
        } else if opens {
            self.asking.insert(window, Asking::default());
        }
    }

    /// The format that made the document `window` shows, and what it asks about its file.
    fn document_about(&self, window: WindowId) -> Option<(&crate::guest::Format, &Value)> {
        let made = &self.shown(window)?.document.made()?.id;
        let format = self
            .formats_known()
            .find(|format| format.decl().id == *made)?;
        Some((format, self.asked_about(window, format.extension())?))
    }
}
