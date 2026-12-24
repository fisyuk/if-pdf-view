//! A file that goes to a command: `file.open` of a name whose
//! format gives [`ifpdf_view_extension::Gives::Command`] opens no document, but runs that command
//! with the file's path: inside the same call, or, given while the window's document opens, once
//! that document shows ([`Registry::run_asked`]).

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

    /// Whether a file of this name goes to a command and opens no document: by its extension, any
    /// case.
    pub fn goes_to_command(&self, name: &str) -> bool {
        self.given_to(name).is_some()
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

    /// Drops a window's waiting file: its opening was stopped or replaced.
    pub(super) fn drop_waiting(&mut self, window: WindowId) {
        self.given
            .retain(|file| file.ready || file.window != window);
    }
}

impl RunContext<'_> {
    /// Takes the file at `path`, whose name goes to a command, for `window`: it waits while the
    /// window's document opens, else stays here for [`Registry::run_json`] to run its command.
    /// Whether it goes to one.
    pub(crate) fn give(&mut self, window: WindowId, path: &str) -> bool {
        let Some(format) = self.session.given_to(path).cloned() else {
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
