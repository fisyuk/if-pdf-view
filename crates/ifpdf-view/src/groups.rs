//! The files that came together: what goes to the window's tool,
//! what to a window of its own, what to the window given to, and what is left out.

use std::path::PathBuf;

use ifpdf_view_commands::{FilesIn, Invocation, WindowId};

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
}

impl Came {
    pub(crate) fn new(paths: Vec<PathBuf>, from: OpenFrom) -> Came {
        Came {
            paths,
            lost: Vec::new(),
            from,
        }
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
    /// The file the window's tool takes, and what it runs for it.
    pub(crate) tool: Option<(Item, Invocation)>,
    /// The files of each window: a document, the first with the file that goes to a command; or none
    /// at all, for a window to begin in.
    pub(crate) parts: Vec<Vec<Item>>,
    /// What goes to the window given to: a document, with its command file, or a command file alone.
    pub(crate) here: Vec<Item>,
    /// Left out.
    pub(crate) left: Vec<Item>,
    /// [`Came::lost`], left out too.
    pub(crate) lost: Vec<(usize, String)>,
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
    /// Takes apart the files that came together to `window`. Two or more documents, or one from
    /// outside View under Open Files In = New Window, get a window each; a file with both uses is a
    /// document only where no other is and the group is not dropped on one.
    /// No files from outside: a window to begin in, by
    /// the same setting; macOS brings the program forward itself.
    pub(crate) fn group(&self, window: WindowId, came: Came) -> Group {
        let Came { paths, lost, from } = came;
        let session = &self.session;
        let macos = self.platform == Platform::MacOs;
        let apart = from.outside()
            && session.files_in() == FilesIn::NewWindow
            && !(macos && from == OpenFrom::CommandLine);
        let begins = apart && !macos && paths.is_empty() && lost.is_empty();

        let check = session.check(window).filter(|_| from == OpenFrom::Drop);
        let (mut tool, mut left, mut rest) = (None, Vec::new(), Vec::new());
        for (at, path) in paths.into_iter().enumerate() {
            let run = (path.to_str()).and_then(|path| check?.takes(path));
            let item = Item { at, path };
            match run {
                Some(run) if tool.is_none() => tool = Some((item, run)),
                Some(_) => left.push(item),
                None => rest.push(item),
            }
        }

        let onto = from == OpenFrom::Drop && !self.is_empty(window);
        let plain = rest.iter().any(|item| !self.is_command(item));
        let (documents, commands): (Vec<_>, Vec<_>) = rest.into_iter().partition(|item| {
            !self.is_command(item) || (!plain && !onto && self.has_both_uses(item))
        });
        let mut commands = commands.into_iter();
        let given = commands.next();
        left.extend(commands);
        left.sort_by_key(|item| item.at);

        let own = documents.len() > 1 || (apart && !documents.is_empty());
        let mut parts: Vec<_> = documents.into_iter().map(|item| vec![item]).collect();
        match parts.first_mut() {
            Some(first) => first.extend(given),
            None => parts.extend(given.map(|given| vec![given])),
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
            here,
            left,
            lost,
        }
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
    pub(crate) fn open_here(&mut self, window: WindowId, group: &Group) -> Together {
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
            ..Together::default()
        };
        self.open_part(window, false, &group.here, group.from, &mut together);
        together
    }

    /// Opens the files of one window, `made` for them or not: the document, then the file that goes
    /// to a command, which acts on it; not where the document has failed. With
    /// no document the command acts on the window's own.
    pub(crate) fn open_part(
        &mut self,
        window: WindowId,
        made: bool,
        files: &[Item],
        from: OpenFrom,
        together: &mut Together,
    ) {
        let onto = from == OpenFrom::Drop && !self.is_empty(window);
        let opens = |item: &&Item| !self.is_command(item) || (!onto && self.has_both_uses(item));
        let document = files.first().filter(opens);
        let given = files.get(usize::from(document.is_some()));
        let mut failed = false;
        if let Some(item) = document {
            let watch = self.session.watch(window);
            let result = self.bring_path(window, &item.path, from, false);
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
        if let Some(item) = given {
            let onto = self.has_both_uses(item);
            let refused = match failed {
                true => None,
                false => self.bring_path(window, &item.path, from, onto).err(),
            };
            together.file = Some(CommandFile {
                at: item.place(),
                name: item.name(),
                refused,
            });
        }
    }
}
