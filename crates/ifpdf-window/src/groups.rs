//! The files that came together: what goes to the window's tool,
//! what to a window or a tab of its own, what to the window given to, and what is left out.

use std::path::PathBuf;

use ifpdf_view_commands::{Error, Files, FilesNew, FilesOutside, Invocation, WindowId};
use masonry::kurbo::Point;

use super::record::{CommandFile, Document, Together};
use super::{OpenFrom, Shell};
use crate::menu::Platform;

/// Files as they came: from where, their paths in the order given, and the names of those that have
/// no path here (a file on a server, dropped on Linux), each with the number of paths before it.
#[derive(Clone, Debug)]
pub(crate) struct Came {
    pub(crate) paths: Vec<PathBuf>,
    pub(crate) lost: Vec<(usize, String)>,
    pub(crate) from: OpenFrom,
    /// Where they were dropped in the window's inside, logical, where the system told it.
    pub(crate) at: Option<Point>,
    /// That is over the row of its tabs: a document becomes one, whatever the settings say.
    pub(crate) on_row: bool,
}

impl Came {
    pub(crate) fn new(paths: Vec<PathBuf>, from: OpenFrom) -> Came {
        Came {
            paths,
            lost: Vec::new(),
            from,
            at: None,
            on_row: false,
        }
    }
}

/// What a program without a document runs for the files at `paths`: those of one drop, or the one of a
/// row of File › Open Recent.
pub(crate) fn of_files(files: &Files, paths: &[String]) -> Invocation {
    Invocation {
        id: files.command.clone(),
        settings: serde_json::json!({ "path": paths }),
    }
}

/// A path and its place in the order given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    at: usize,
    pub(crate) path: PathBuf,
}

/// The files that came together, taken apart ([`Shell::group`]): each path in exactly one place.
#[derive(Clone, Debug)]
pub(crate) struct Group {
    pub(crate) from: OpenFrom,
    /// The file the window's tool takes, and what it runs for it; in a window with no document the
    /// first its program takes, with the run that takes them all.
    pub(crate) tool: Option<(Item, Invocation)>,
    /// The files of each window: a document, the first with the file that goes to a command; or none
    /// at all, for a window to begin in.
    pub(crate) parts: Vec<Vec<Item>>,
    /// Those are tabs of the window given to, not windows.
    pub(crate) tabs: bool,
    /// What goes to the window given to: a document, with its command file, or a command file alone.
    pub(crate) here: Vec<Item>,
    /// Left out.
    pub(crate) left: Vec<Item>,
    /// [`Came::lost`], left out too.
    pub(crate) lost: Vec<(usize, String)>,
    /// One document goes beside what the window given to shows: to a tab, from outside View too,
    /// or from View itself to a window. Should it fail, what was made for it goes and the
    /// word of it comes back here (`record`).
    pub(crate) beside: bool,
}

/// What puts something else in the place of a window's document, once its unsaved work was asked
/// about.
#[derive(Clone, Debug)]
pub(crate) enum Then {
    Run(Invocation),
    Group(Group),
}

impl Item {
    /// Its place among the names of the group: after those of [`Came::lost`] that came before it.
    fn place(&self) -> usize {
        self.at * 2 + 1
    }

    fn name(&self) -> String {
        let name = self.path.file_name().unwrap_or(self.path.as_os_str());
        name.to_string_lossy().into_owned()
    }
}

impl Group {
    /// The window given to is closed, and its tool with it: the tool's file is left out.
    pub(crate) fn leave_tool(&mut self) {
        self.left.extend(self.tool.take().map(|(item, _)| item));
    }

    /// The names of the files left out, each by its place.
    fn left_names(&self) -> Vec<(usize, String)> {
        let left = self.left.iter().map(|item| (item.place(), item.name()));
        let lost = self.lost.iter().map(|(at, name)| (at * 2, name.clone()));
        left.chain(lost).collect()
    }
}

impl Shell {
    /// Takes apart the files that came together to `window`, and alone decides where each goes.
    /// One document takes the place of the one `window` shows; from
    /// outside View under Open Files from Other Programs = New, and dropped on the row of the tabs, it
    /// goes beside that. Two or more go each to a tab or a window of its own, by Open Files; so
    /// does the one that goes beside. An empty `window` takes the first of any. A file with both uses
    /// is a document only where no other is and the group is not dropped on one.
    /// No files from outside: a window to begin in, where
    /// one file would get one; macOS brings the program forward itself.
    pub(crate) fn group(&self, window: WindowId, came: Came) -> Group {
        if self.session.middle().is_some() {
            return self.to_program(came);
        }
        let on_row = came.on_row;
        let Came {
            paths, lost, from, ..
        } = came;
        let session = &self.session;
        let shows = !self.is_empty(window);
        // Whether one document goes beside the one shown, not in its place.
        let one_beside = on_row || from.outside() && session.files_outside() == FilesOutside::New;
        let tabs = on_row || session.files_new() == FilesNew::Tab;
        let begins = from.outside()
            && one_beside
            && !tabs
            && self.platform != Platform::MacOs
            && paths.is_empty()
            && lost.is_empty();

        let check = session.check(window).filter(|_| from == OpenFrom::Drop);
        let (mut tool, mut left, mut rest) = (None, Vec::new(), Vec::new());
        for (at, path) in paths.into_iter().enumerate() {
            let run = (path.to_str())
                .filter(|path| !(on_row && session.opens(path)))
                .and_then(|path| check?.takes(path));
            let item = Item { at, path };
            match run {
                Some(run) if tool.is_none() => tool = Some((item, run)),
                Some(_) => left.push(item),
                None => rest.push(item),
            }
        }

        let onto = from == OpenFrom::Drop && shows && !on_row;
        let plain = rest.iter().any(|item| !self.is_command(item));
        let (documents, commands): (Vec<_>, Vec<_>) = rest.into_iter().partition(|item| {
            !self.is_command(item) || (!plain && !onto && self.has_both_uses(item))
        });
        // The first goes to its command, and with it those that go to the same one together.
        let mut given: Vec<Item> = Vec::new();
        for item in commands {
            let goes = given.first().is_none_or(|first| {
                let names = [first, &item].map(|item| item.path.to_string_lossy());
                session.go_together(&names[0], &names[1])
            });
            match goes {
                true => given.push(item),
                false => left.push(item),
            }
        }
        left.sort_by_key(|item| item.at);

        let one = documents.len() == 1 && one_beside && shows;
        let beside = one && (tabs || !from.outside());
        let own = documents.len() > 1 || one;
        let mut parts: Vec<_> = documents.into_iter().map(|item| vec![item]).collect();
        match parts.first_mut() {
            Some(first) => first.extend(given),
            None if given.is_empty() => {}
            None => parts.push(given),
        }
        let here = match own {
            true => Vec::new(),
            false => parts.pop().unwrap_or_default(),
        };
        if begins {
            parts.push(Vec::new());
        }
        Group {
            from,
            tool,
            parts,
            tabs,
            here,
            left,
            lost,
            beside,
        }
    }

    /// The files that came together to a window with no document:
    /// those its program takes go to one run of its command, in the order given, the others are
    /// left out.
    fn to_program(&self, came: Came) -> Group {
        let files = self.session.edges().files.as_ref();
        let takes = |path: &PathBuf| files.is_some_and(|files| files.takes(path));
        let (mut taken, mut left, mut paths) = (None, Vec::new(), Vec::new());
        for (at, path) in came.paths.into_iter().enumerate() {
            let item = Item { at, path };
            let whole = crate::copies::absolute(&item.path);
            match whole.to_str().filter(|_| takes(&item.path)) {
                Some(path) => {
                    paths.push(path.to_string());
                    taken.get_or_insert(item);
                }
                None => left.push(item),
            }
        }
        Group {
            from: came.from,
            tool: taken.zip(files.map(|files| of_files(files, &paths))),
            parts: Vec::new(),
            tabs: false,
            here: Vec::new(),
            left,
            lost: came.lost,
            beside: false,
        }
    }

    /// A file of File › Open Recent, taken apart as the other files are ([`Shell::group`]): it opens
    /// in `window`, or waits for the driver to make its window ([`Shell::take_beside`]).
    pub(crate) fn open_recent(&mut self, window: WindowId, path: PathBuf) {
        let group = self.group(window, Came::new(vec![path], OpenFrom::Recent));
        if group.parts.is_empty() {
            let together = self.open_here(window, &group);
            self.keep(together);
        } else {
            self.beside.push((window, group));
        }
    }

    /// The groups that need a window made, each with the one it was asked in.
    pub(crate) fn take_beside(&mut self) -> Vec<(WindowId, Group)> {
        std::mem::take(&mut self.beside)
    }

    /// Whether the file goes to a command when brought to a document.
    fn is_command(&self, item: &Item) -> bool {
        self.session.goes_to_command(&item.path.to_string_lossy())
    }

    /// Whether the file both goes to a command and opens.
    fn has_both_uses(&self, item: &Item) -> bool {
        self.is_command(item) && self.session.opens(&item.path.to_string_lossy())
    }

    /// Begins to open the group: what of it goes to the window given to, its tool's file,
    /// then the files of [`Group::here`]. The files of [`Group::parts`] follow
    /// ([`Shell::open_part`]), then [`Shell::keep`].
    ///
    /// A group with a document for a window whose own has unsaved work is put aside whole, for its
    /// other files act on the document that comes: nothing of it runs before the answer
    /// ([`Shell::take_aside`]).
    pub(crate) fn open_here(&mut self, window: WindowId, group: &Group) -> Together {
        let comes = self.document_of(window, &group.here, group.from).is_some();
        let window = match comes {
            true => self.session.opens_in(window),
            false => window,
        };
        if comes && !self.session.unsaved(Some(window)).is_empty() {
            self.aside.push((window, Then::Group(group.clone())));
            return Together::default();
        }
        self.open_now(window, group)
    }

    /// Takes what was put aside since the last call. The first is kept as what goes on after the
    /// answer where `asks`; the rest is dropped, for one document is left at a time.
    pub(crate) fn take_aside(
        &mut self,
        more: impl IntoIterator<Item = (WindowId, Then)>,
        asks: bool,
    ) -> Option<WindowId> {
        let first = self.aside.drain(..).chain(more).next()?;
        let window = first.0;
        if asks {
            self.then = Some(first);
        }
        Some(window)
    }

    /// The document of `window` goes: what was put aside for it goes on.
    pub(crate) fn go_on(&mut self, window: WindowId) {
        let then = self.then.take().filter(|(of, _)| *of == window);
        let Some((_, then)) = then.filter(|_| self.session.windows().contains(&window)) else {
            return;
        };
        match then {
            Then::Run(run) => self.run(window, run),
            Then::Group(group) => {
                let together = self.open_now(window, &group);
                self.keep(together);
            }
        }
        self.session.goes_after(window);
    }

    /// The leaving is called off: what waited for it is dropped, and the documents stay.
    pub(crate) fn stay(&mut self) {
        self.then = None;
        self.session.called_off();
    }

    /// [`Shell::open_here`] with nothing left to ask.
    fn open_now(&mut self, window: WindowId, group: &Group) -> Together {
        let left = group.left_names();
        for (_, file) in &left {
            let source = group.from.name();
            tracing::info!(source, %file, "left out of the files that came together");
        }
        if let Some((_, run)) = &group.tool {
            self.run(window, run.clone());
        }
        let mut together = Together {
            left,
            opened_in: group.beside.then_some(window),
            ..Together::default()
        };
        self.open_part(window, false, &group.here, group.from, &mut together);
        together
    }

    /// Opens the parts of the group as tabs, right of the one shown in the window `window` stands in,
    /// the first of them shown; an empty tab of that window takes the first.
    pub(crate) fn open_tabs(
        &mut self,
        window: WindowId,
        group: &Group,
        together: &mut Together,
    ) -> Option<WindowId> {
        let shown = self.session.shown_tab(window).unwrap_or(window);
        let empty = self.session.empty_tab(window);
        let mut last = empty.unwrap_or(shown);
        let mut empty = empty.is_some();
        let mut first = None;
        for part in &group.parts {
            let made = !std::mem::take(&mut empty);
            if made {
                last = self.session.open_tab(last);
            }
            if first.is_none() {
                self.session.turn(last);
                first = Some(last);
            }
            self.open_part(last, made, part, group.from, together);
        }
        first
    }

    /// The document among the files that come to `window`.
    fn document_of<'a>(
        &self,
        window: WindowId,
        files: &'a [Item],
        from: OpenFrom,
    ) -> Option<&'a Item> {
        let onto = from == OpenFrom::Drop && !self.is_empty(window);
        let opens = |item: &&Item| !self.is_command(item) || (!onto && self.has_both_uses(item));
        files.first().filter(opens)
    }

    /// Opens the files of one window, `made` for them or not: the document, then the files that go
    /// to a command in one run, which acts on it; not where the document has
    /// failed. With no document the command acts on the window's own.
    pub(crate) fn open_part(
        &mut self,
        window: WindowId,
        made: bool,
        files: &[Item],
        from: OpenFrom,
        together: &mut Together,
    ) {
        let document = self.document_of(window, files, from);
        let given = (files.get(usize::from(document.is_some())..)).unwrap_or_default();
        let mut failed = false;
        if let Some(item) = document {
            let watch = self.session.watch(window);
            let result = self.bring_path(window, &item.path, from, false);
            if result.is_err() {
                self.session.not_begun(window);
            }
            let number = self.session.opening_number(window).unwrap_or_default();
            let document = Document {
                at: item.place(),
                name: item.name(),
                window,
                made,
                watch,
                refused: result.err().map(|error| (error, number)),
            };
            failed = document.failed(self);
            together.documents.push(document);
        }
        if let Some(item) = given.first() {
            let refused = match failed {
                true => None,
                false => self.bring_together(window, given, from).err(),
            };
            let names: Vec<_> = given.iter().map(Item::name).collect();
            together.file = Some(CommandFile {
                at: item.place(),
                name: names.join(", "),
                refused,
            });
        }
    }

    /// Brings `files` to the command they go to, in one run. With a path that is not Unicode among
    /// them nothing runs, and the window says which.
    fn bring_together(
        &mut self,
        window: WindowId,
        files: &[Item],
        from: OpenFrom,
    ) -> Result<(), Error> {
        let [first, others @ ..] = files else {
            return Ok(());
        };
        let path = |item: &Item| item.path.to_str().map(str::to_string);
        let onto = self.has_both_uses(first);
        if let Some(unnamed) = files.iter().find(|item| path(item).is_none()) {
            tracing::warn!(files = files.len(), "not run: a path is not Unicode");
            return self.bring_path(window, &unnamed.path, from, onto);
        }
        let others = others.iter().filter_map(path).collect();
        self.session.bring_with(window, others);
        let result = self.bring_path(window, &first.path, from, onto);
        // Nothing of them stays for another file.
        self.session.bring_with(window, Vec::new());
        result
    }
}
