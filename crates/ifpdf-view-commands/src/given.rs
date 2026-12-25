//! A file that goes to a command: `file.open` of a name whose
//! format gives [`ifpdf_view_extension::Gives::Command`] opens no document, but runs that command
//! with the file's path: inside the same call, or, given while the window's document opens, once
//! that document shows ([`Registry::run_asked`]). Where another format opens files of that name too,
//! the way the file comes decides, and which of the two is on:
//! [`Session::goes_to_command`] and [`Session::opens`].

use super::{Session, WindowId};
use crate::guest::Format;
use crate::{Registry, RunContext};

/// A file and the format whose command it goes to.
pub(crate) struct Given {
    pub(crate) format: Format,
    pub(crate) path: String,
}

/// A file given while a window's document opened, one a window.
pub(crate) struct Waiting {
    window: WindowId,
    /// The opening it was given in ([`crate::View`]'s generation): it runs under no other.
    generation: u64,
    /// The opening ended with its document shown.
    ready: bool,
    given: Given,
}

impl Waiting {
    /// The file's path.
    pub(super) fn path(&self) -> std::path::PathBuf {
        std::path::PathBuf::from(&self.given.path)
    }
}

impl Session {
    /// The format whose command a file of this name goes to, its extension on or not; none for a
    /// command the program leaves out.
    fn given_to(&self, name: &str) -> Option<&Format> {
        self.formats_known().find(|format| format.takes(name))
    }

    /// Whether any format that opens files of this name has its extension on; `None` where no
    /// format that opens names it.
    fn opener_on(&self, name: &str) -> Option<bool> {
        let mut openers = (self.formats_known())
            .filter(|format| format.opens_named(name))
            .peekable();
        openers.peek()?;
        Some(openers.any(|format| self.extension_on(format.extension())))
    }

    /// Whether a file can go to the command of `format`: the format's extension is on and the
    /// command is offered. One stopped after a fault counts as on: its file is refused there with
    /// the reason, and never opens in place of the document.
    fn command_on(&self, format: &Format) -> bool {
        self.extension_on(format.extension())
            && format.command().is_some_and(|command| self.offers(command))
    }

    /// Whether a file of this name brought to a window's document goes to a command: by its
    /// extension, any case. One that a format opens too does not while the command's side alone is
    /// off.
    pub fn goes_to_command(&self, name: &str) -> bool {
        self.given_to(name).is_some_and(|format| {
            self.opener_on(name)
                .is_none_or(|on| !on || self.command_on(format))
        })
    }

    /// Whether a file of this name that comes by itself opens as a document: any but one that goes
    /// to a command. One with both uses goes there only while every format that opens it is off and
    /// the command's side is on.
    pub fn opens(&self, name: &str) -> bool {
        self.given_to(name).is_none_or(|format| {
            self.opener_on(name)
                .is_some_and(|on| on || !self.command_on(format))
        })
    }

    /// The opening of a window ended: its waiting file is ready where the document shows, dropped
    /// where the opening failed or was replaced.
    pub(super) fn opening_ended(&mut self, window: WindowId, generation: u64, shown: bool) {
        self.given.retain_mut(|file| {
            if file.ready || file.window != window {
                return true;
            }
            file.ready = shown && file.generation == generation;
            file.ready
        });
    }

    /// The opening `from` of a window begins again as `to`: its files wait for that one.
    pub(super) fn files_follow(&mut self, window: WindowId, from: u64, to: u64) {
        for file in &mut self.given {
            if file.window == window && file.generation == from {
                file.generation = to;
            }
        }
    }

    /// Drops a window's waiting file: its opening was stopped or replaced.
    pub(super) fn drop_waiting(&mut self, window: WindowId) {
        self.given
            .retain(|file| file.ready || file.window != window);
    }
}

impl RunContext<'_> {
    /// Takes the file at `path` for `window`, if it goes to a command, brought to the window's
    /// document (`onto_document`) or by itself: it waits while the window's document opens, else
    /// stays here for [`Registry::run_json`] to run its command. Whether it goes to one.
    pub(crate) fn give(&mut self, window: WindowId, path: &str, onto_document: bool) -> bool {
        let goes = match onto_document {
            true => self.session.goes_to_command(path),
            false => !self.session.opens(path),
        };
        let Some(format) = self.session.given_to(path).filter(|_| goes).cloned() else {
            return false;
        };
        let path = path.to_string();
        let given = Given { format, path };
        let opening = (self.session.views.get(&window))
            .filter(|view| view.opening)
            .map(|view| view.opening_generation);
        match opening {
            Some(generation) => {
                self.session.given.retain(|file| file.window != window);
                self.session.given.push(Waiting {
                    window,
                    generation,
                    ready: false,
                    given,
                });
            }
            None => self.given = Some(given),
        }
        true
    }

    /// The file [`RunContext::give`] left here, once.
    pub(crate) fn take_given(&mut self) -> Option<Given> {
        self.given.take()
    }
}

impl Registry {
    /// Runs the files whose document showed, the head of [`Registry::run_asked`]: each in its own
    /// window, if the window is there and no other opening has begun in it; a refusal is that
    /// window's message. Whether any ran.
    pub(super) fn run_ready(&self, cx: &mut RunContext<'_>) -> bool {
        let files = std::mem::take(&mut cx.session.given);
        let (ready, waiting) = files.into_iter().partition(|file| file.ready);
        cx.session.given = waiting;
        let ready: Vec<Waiting> = ready;
        let mut ran = false;
        for file in ready {
            let window = file.window;
            let opening = (cx.session.views.get(&window)).map(|view| view.opening_generation);
            if opening != Some(file.generation) {
                continue;
            }
            let of = cx.window.replace(window);
            let result = self.run_given(cx, &file.given);
            cx.window = of;
            ran = true;
            if let Err(error) = result {
                cx.session.refuse(window, error);
            }
        }
        ran
    }
}
