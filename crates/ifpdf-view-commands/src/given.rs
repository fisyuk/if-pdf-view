//! A file that goes to a command: `file.open` of a name whose
//! format gives [`ifpdf_view_extension::Gives::Command`] opens no document, but runs that command
//! with the file's path: inside the same call, or, given while the window's document opens, once
//! that document shows ([`Registry::run_asked`]). Where another format opens files of that name too,
//! the way the file comes decides, and which of the two is on:
//! [`Session::goes_to_command`] and [`Session::opens`].
//!
//! What came of an opening, and of the file that waited for it, is told to who watches it
//! ([`Session::watch`]): files opened together answer for each other.
//!

use super::{Session, WindowId};
use crate::guest::Format;
use crate::{Error, Registry, RunContext};

/// The files of one act and the format whose command they go to: one, or, of a format that asks for
/// all that come together ([`ifpdf_view_extension::Gives::Command`]'s `several`), each of them in
/// the order they came.
pub(crate) struct Given {
    pub(crate) format: Format,
    pub(crate) paths: Vec<String>,
}

impl Given {
    /// The settings its command runs with: `path` is an array for a format that asks for all, for
    /// one file too, as of the dialog for several files; else a string.
    pub(crate) fn settings(&self) -> serde_json::Value {
        match (self.format.several(), &self.paths[..]) {
            (false, [path]) => serde_json::json!({ "path": path }),
            (_, paths) => serde_json::json!({ "path": paths }),
        }
    }
}

/// A file given while a window's document opened. A window has the files of one act: they wait for
/// one opening and run their command once, all together.
pub(crate) struct Waiting {
    window: WindowId,
    /// The opening it was given in ([`crate::View`]'s generation): it runs under no other.
    generation: u64,
    /// The opening ended with its document shown.
    ready: bool,
    given: Given,
    /// Who watches that opening: told what came of the file.
    watch: Option<Watch>,
}

impl Waiting {
    /// The file's path.
    pub(super) fn path(&self) -> std::path::PathBuf {
        // Each that waits holds one ([`RunContext::give`]).
        (self.given.paths.first()).map_or_else(Default::default, std::path::PathBuf::from)
    }
}

/// The next opening of a window, watched from before it begins ([`Session::watch`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Watch(u64);

/// What came of an opening watched.
#[derive(Clone, Debug, PartialEq)]
pub enum Opening {
    /// Not begun, or not over.
    Runs,
    Shown,
    /// It failed for this reason, being the window's opening of this number
    /// ([`Session::opening_number`]).
    Failed(Error, u64),
    /// The person's own act took its place: a stop, another file, a close.
    Left,
}

/// What came of the file that waited for an opening watched.
#[derive(Clone, Debug, PartialEq)]
pub enum WaitingFile {
    Waits,
    /// Its command refused it for this reason.
    Refused(Error),
    /// Given to its command, or dropped with the opening it waited for.
    Over,
}

pub(crate) struct Watched {
    watch: Watch,
    window: WindowId,
    /// The opening's generation, moved with it ([`Session::files_follow`]).
    generation: u64,
    ended: Option<Opening>,
    refused: Option<Error>,
}

impl Session {
    /// Watches the next opening of `window`, until [`Session::unwatch`].
    pub fn watch(&mut self, window: WindowId) -> Watch {
        self.next_watch += 1;
        let watch = Watch(self.next_watch);
        self.watched.push(Watched {
            watch,
            window,
            generation: self.opening_number(window).unwrap_or_default() + 1,
            ended: None,
            refused: None,
        });
        watch
    }

    /// Watches it no more.
    pub fn unwatch(&mut self, watch: Watch) {
        self.watched.retain(|watched| watched.watch != watch);
    }

    /// The file brought to `window` was refused before its opening began: the window closes as one whose
    /// file did not open.
    pub fn not_begun(&mut self, window: WindowId) {
        if let Some(view) = self.views.get_mut(&window) {
            view.unopened = view.document.is_none();
        }
    }

    /// The number of the window's last opening, which each opening and each stop raises.
    pub fn opening_number(&self, window: WindowId) -> Option<u64> {
        (self.views.get(&window)).map(|view| view.opening_generation)
    }

    /// What came of an opening watched; one watched no more was left.
    pub fn opening_watched(&self, watch: Watch) -> Opening {
        let Some(watched) = self.watched.iter().find(|watched| watched.watch == watch) else {
            return Opening::Left;
        };
        let runs = || {
            self.opening_number(watched.window)
                .is_some_and(|now| now <= watched.generation)
        };
        match &watched.ended {
            Some(ended) => ended.clone(),
            None if runs() => Opening::Runs,
            None => Opening::Left,
        }
    }

    /// What came of the file given while an opening watched ran.
    pub fn file_watched(&self, watch: Watch) -> WaitingFile {
        let watched = self.watched.iter().find(|watched| watched.watch == watch);
        match watched.and_then(|watched| watched.refused.clone()) {
            Some(error) => WaitingFile::Refused(error),
            None if self.given.iter().any(|file| file.watch == Some(watch)) => WaitingFile::Waits,
            None => WaitingFile::Over,
        }
    }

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
    /// command is offered and not gray. One stopped after a fault counts as on: its file is refused
    /// there with the reason, and never opens in place of the document.
    fn command_on(&self, format: &Format) -> bool {
        self.extension_on(format.extension())
            && format
                .command()
                .is_some_and(|command| self.offers(command) && !self.gray(command))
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

    /// Whether two files of these names, come together, go to one command in one run: both their
    /// formats give them to it and ask for all that come together.
    pub fn go_together(&self, one: &str, other: &str) -> bool {
        let command = |name: &str| {
            (self.given_to(name))
                .filter(|format| format.several())
                .and_then(Format::command)
        };
        command(one).is_some_and(|id| command(other) == Some(id))
    }

    /// The files that come with the one `file.open` brings to `window` next, in their order, each
    /// of which goes together with it ([`Session::go_together`]); empty: none.
    pub fn bring_with(&mut self, window: WindowId, others: Vec<String>) {
        self.with = Some((window, others)).filter(|(_, others)| !others.is_empty());
    }

    /// The opening of a window ended: told to who watches it. Its waiting file is ready where the
    /// document shows, dropped where the opening failed or was replaced.
    pub(super) fn opening_ended(&mut self, window: WindowId, generation: u64, ended: Opening) {
        let shown = ended == Opening::Shown;
        self.given.retain_mut(|file| {
            if file.ready || file.window != window {
                return true;
            }
            file.ready = shown && file.generation == generation;
            file.ready
        });
        for watched in &mut self.watched {
            if (watched.window, watched.generation) == (window, generation) {
                watched.ended.get_or_insert_with(|| ended.clone());
            }
        }
    }

    /// The opening `from` of a window begins again as `to`: its files wait for that one, and who
    /// watched it watches that one.
    pub(super) fn files_follow(&mut self, window: WindowId, from: u64, to: u64) {
        for file in &mut self.given {
            if file.window == window && file.generation == from {
                file.generation = to;
            }
        }
        for watched in &mut self.watched {
            if (watched.window, watched.generation) == (window, from) {
                watched.generation = to;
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
        let with = self.session.with.take().filter(|(of, _)| *of == window);
        let goes = match onto_document {
            true => self.session.goes_to_command(path),
            false => !self.session.opens(path),
        };
        let Some(format) = self.session.given_to(path).filter(|_| goes).cloned() else {
            return false;
        };
        let with = with.filter(|_| format.several()).map(|(_, others)| others);
        let mut paths = vec![path.to_string()];
        paths.extend(with.unwrap_or_default());
        let opening = (self.session.views.get(&window))
            .filter(|view| view.comes())
            .map(|view| view.opening_generation);
        match opening {
            Some(generation) => {
                let watch = (self.session.watched.iter())
                    .find(|watched| (watched.window, watched.generation) == (window, generation))
                    .map(|watched| watched.watch);
                self.session.given.retain(|file| file.window != window);
                self.session
                    .given
                    .extend(paths.into_iter().map(|path| Waiting {
                        window,
                        generation,
                        ready: false,
                        given: Given {
                            format: format.clone(),
                            paths: vec![path],
                        },
                        watch,
                    }));
            }
            None => self.given = Some(Given { format, paths }),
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
        // The files of one act run their command once.
        let mut acts: Vec<Waiting> = Vec::new();
        for file in ready {
            match acts.last_mut() {
                Some(act) if (act.window, act.generation) == (file.window, file.generation) => {
                    act.given.paths.extend(file.given.paths);
                }
                _ => acts.push(file),
            }
        }
        let mut ran = false;
        for file in acts {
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
                tracing::warn!(files = ?file.given.paths, %error, "the command refused its file");
                for watched in &mut cx.session.watched {
                    if file.watch == Some(watched.watch) {
                        watched.refused = Some(error.clone());
                    }
                }
                cx.session.refuse_command(window, error);
            }
        }
        ran
    }
}
