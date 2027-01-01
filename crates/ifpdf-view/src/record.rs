//! What came of the files opened together, told once every opening of them is over:
//! the files that did not open and those left out, in
//! one message, and the windows made for a document that failed, which close.

use ifpdf_view_commands::{Error, FilePermission, Opening, WaitingFile, Watch, WindowId};

use super::Shell;

/// The files opened together, from the first one's opening on.
#[derive(Default)]
pub(crate) struct Together {
    pub(super) documents: Vec<Document>,
    /// The file that goes to a command, on the first document or on the window's own.
    pub(super) file: Option<CommandFile>,
    /// The names left out, each by its place.
    pub(super) left: Vec<(usize, String)>,
    /// The window a single document given a window or a tab beside it was opened in
    /// ([`super::groups::Group::beside`]).
    pub(super) opened_in: Option<WindowId>,
}

pub(super) struct Document {
    pub(super) at: usize,
    pub(super) name: String,
    pub(super) window: WindowId,
    /// The window was made for it.
    pub(super) made: bool,
    pub(super) watch: Watch,
    /// Why its opening never began, and the number of the window's opening then.
    pub(super) refused: Option<(Error, u64)>,
}

pub(super) struct CommandFile {
    pub(super) at: usize,
    pub(super) name: String,
    /// Its command refused it at once.
    pub(super) refused: Option<Error>,
}

/// A file that did not open: its place and name, and why, unless its document failed before it; the
/// permission that would have shown the program the file.
struct Failed {
    at: usize,
    name: String,
    error: Option<Error>,
    lacks: Option<FilePermission>,
}

/// The one permission every file of `failed` lacks.
fn lacking(failed: &[Failed]) -> Option<FilePermission> {
    let first = failed.first()?.lacks?;
    (failed.iter().all(|file| file.lacks == Some(first))).then_some(first)
}

/// The files of a [`Together`] that did not open, and the windows made for them with the numbers of
/// their openings.
type Ended = (Vec<Failed>, Vec<(WindowId, u64)>);

/// A window made for a document that failed, to be closed while its opening has this number.
pub(super) struct Closing {
    window: WindowId,
    number: u64,
    /// The driver has it ([`Shell::take_closings`]).
    sent: bool,
}

impl Document {
    /// What came of it.
    fn ended(&self, shell: &Shell) -> Opening {
        match &self.refused {
            Some((error, number)) => Opening::Failed(error.clone(), *number),
            None => shell.session.opening_watched(self.watch),
        }
    }

    pub(super) fn failed(&self, shell: &Shell) -> bool {
        matches!(self.ended(shell), Opening::Failed(..))
    }
}

impl Together {
    /// Its files that did not open, and the windows made for them; `None` while one still opens.
    fn ended(&self, shell: &Shell) -> Option<Ended> {
        let (mut failed, mut made) = (Vec::new(), Vec::new());
        for document in &self.documents {
            match document.ended(shell) {
                Opening::Runs => return None,
                Opening::Shown | Opening::Left => {}
                Opening::Failed(error, number) => {
                    // The number of one that never began is an earlier opening's.
                    let began = document.refused.is_none();
                    let lacks = began.then(|| shell.session.lacked(document.window, number));
                    made.extend(document.made.then_some((document.window, number)));
                    failed.push(Failed {
                        at: document.at,
                        name: document.name.clone(),
                        error: Some(error),
                        lacks: lacks.flatten(),
                    });
                }
            }
        }
        if let Some(file) = &self.file {
            let first = self.documents.first();
            let lost = first.is_some_and(|document| document.failed(shell));
            let refused =
                file.refused
                    .clone()
                    .or_else(|| match shell.session.file_watched(first?.watch) {
                        WaitingFile::Refused(error) => Some(error),
                        WaitingFile::Waits | WaitingFile::Over => None,
                    });
            let waits = |document: &Document| {
                shell.session.file_watched(document.watch) == WaitingFile::Waits
            };
            if !lost && first.is_some_and(waits) {
                return None;
            }
            if lost || refused.is_some() {
                failed.push(Failed {
                    at: file.at,
                    name: file.name.clone(),
                    error: refused,
                    lacks: None,
                });
            }
        }
        Some((failed, made))
    }
}

impl Shell {
    /// Keeps the record of files opened together where they answer for each other: several
    /// documents, a command file beside its document, or a file left out; and of a document given a
    /// window or a tab beside the one it was opened in, which answers to that one.
    pub(crate) fn keep(&mut self, together: Together) {
        let documents = together.documents.len();
        let pair = documents > 0 && together.file.is_some();
        let beside = documents > 0 && together.opened_in.is_some();
        if documents > 1 || pair || beside || !together.left.is_empty() {
            self.together.push(together);
            self.end_together();
        } else {
            self.forget(&together);
        }
    }

    fn forget(&mut self, together: &Together) {
        for document in &together.documents {
            self.session.unwatch(document.watch);
        }
    }

    /// Ends each record whose openings are all over. Looked at every round: an opening the person
    /// stopped or replaced ends without a word. Whether any ended.
    pub(super) fn end_together(&mut self) -> bool {
        let mut any = false;
        for together in std::mem::take(&mut self.together) {
            match together.ended(self) {
                Some(ended) => {
                    self.forget(&together);
                    self.tell_together(together, ended);
                    any = true;
                }
                None => self.together.push(together),
            }
        }
        any
    }

    /// Says what did not open in the front one of the document windows that stay; where the window of
    /// a single document beside another closes, in the one it was opened in. Of the windows `made`
    /// for documents that failed those that nothing has been opened in since close; with no other
    /// left the front one stays. Where Flatpak showed the program none of the files for want of
    /// one permission, the message says so and the window keeps that permission, as for one file.
    fn tell_together(&mut self, together: Together, (failed, made): Ended) {
        let opened_in = together.opened_in.filter(|_| !made.is_empty());
        self.closings
            .extend(made.into_iter().map(|(window, number)| Closing {
                window,
                number,
                sent: false,
            }));
        let session = &self.session;
        let windows = session.windows_by_front();
        self.closings
            .retain(|closing| session.opening_number(closing.window) == Some(closing.number));
        let closes = |window: &WindowId| (self.closings.iter()).any(|it| it.window == *window);
        let stays = opened_in
            .as_ref()
            .filter(|window| windows.contains(window) && !closes(window))
            .or_else(|| windows.iter().rev().find(|window| !closes(window)))
            .and_then(|window| session.shown_after(*window, |tab| closes(&tab)));
        let Some(front) = stays.or(windows.last().copied()) else {
            return;
        };
        self.closings.retain(|closing| closing.window != front);

        let lacks = lacking(&failed).filter(|_| together.left.is_empty());
        let error = match (&failed[..], &together.left[..]) {
            ([], []) => return,
            (
                [
                    Failed {
                        error: Some(error), ..
                    },
                ],
                [],
            ) => error.clone(),
            _ => {
                let mut names = together.left;
                names.extend(failed.into_iter().map(|file| (file.at, file.name)));
                names.sort_by_key(|(at, _)| *at);
                let names: Vec<_> = names.into_iter().map(|(_, name)| name).collect();
                let code = match lacks {
                    Some(_) => "open.several.flatpak",
                    None => "open.several",
                };
                Error::new(code).arg("files", names.join(", "))
            }
        };
        tracing::info!(%error, "of files opened together some did not open");
        match lacks {
            Some(permission) => self.session.refuse_lacking(front, error, permission),
            None => self.session.refuse(front, error),
        }
    }

    /// The windows to close that the driver does not know yet, each with the number
    /// [`Shell::closes`] is to be asked with.
    pub(crate) fn take_closings(&mut self) -> Vec<(WindowId, u64)> {
        let new = self.closings.iter_mut().filter(|closing| !closing.sent);
        new.map(|closing| {
            closing.sent = true;
            (closing.window, closing.number)
        })
        .collect()
    }

    /// Whether a window made for a document that failed closes now: nothing has been opened in it
    /// since, and another document window is left, for the last one ends the program.
    pub(crate) fn closes(&mut self, window: WindowId, number: u64) -> bool {
        let of = |closing: &Closing| (closing.window, closing.number) == (window, number);
        let asked = self.closings.iter().any(of);
        self.closings.retain(|closing| !of(closing));
        asked
            && self.session.opening_number(window) == Some(number)
            && self.session.windows().len() > 1
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, RwLock};

    use ifpdf_view_commands::{Error, Invocation, Origin, Registrar, ViewExtension, WindowId};
    use ifpdf_view_extension as wire;
    use serde_json::json;

    use crate::shell::groups::{Came, Group};
    use crate::shell::{OpenFrom, Shell};
    use crate::view::tests::{File, Stub, three_pages};

    /// Reads `.held` while the lock is not held, then refuses it; takes `.plan` by a command, which
    /// refuses `no.plan`. How many files the command was given is counted.
    struct Sample(Arc<RwLock<()>>, Arc<AtomicUsize>);

    impl wire::Guest for Sample {
        fn declare(&self) -> wire::Declaration {
            let format = |extension: &str, gives| wire::FormatDecl {
                id: format!("sample.{extension}"),
                name: "Sample".to_string(),
                extensions: vec![extension.to_string()],
                starts: Vec::new(),
                gives,
            };
            let id = "sample.load".to_string();
            wire::Declaration {
                about: wire::About {
                    id: "sample".to_string(),
                    ..Default::default()
                },
                commands: vec![wire::CommandDecl {
                    id: id.clone(),
                    settings: json!({
                        "type": "object",
                        "properties": { "path": { "type": "string" } },
                    }),
                    output: json!({ "type": "object" }),
                    ..Default::default()
                }],
                formats: vec![
                    format("plan", wire::Gives::Command { id, several: false }),
                    format("held", wire::Gives::Pages),
                ],
                ..Default::default()
            }
        }

        fn handle(
            &mut self,
            _: &mut dyn wire::Reach,
            request: wire::Request,
        ) -> Result<wire::Response, wire::Failure> {
            match request {
                wire::Request::Run { settings, .. } => {
                    self.1.fetch_add(1, Ordering::SeqCst);
                    let path = settings["path"].as_str().unwrap_or_default();
                    match path.ends_with("no.plan") {
                        true => Err(wire::Failure::new("none")),
                        false => Ok(wire::Response::Output(json!({}))),
                    }
                }
                wire::Request::Describe { .. } => {
                    let _free = self.0.read();
                    Err(wire::Failure::new("none"))
                }
                _ => Ok(wire::Response::Done),
            }
        }
    }

    /// A shell, and the folder of its files: `a` and `c` open, `b` and `d` are no PDF.
    pub(crate) struct Bench {
        pub(crate) shell: Shell,
        folder: File,
        lock: Arc<RwLock<()>>,
        /// The files the command was given.
        given: Arc<AtomicUsize>,
        /// The window given to, then those made, in their order.
        windows: Vec<WindowId>,
    }

    impl Bench {
        /// Its first window shows `c.pdf`, or is empty.
        pub(crate) fn new(shows: bool) -> Bench {
            let folder = File::named("opened-together", "a.pdf", &three_pages());
            for (name, bytes) in [
                ("c.pdf", three_pages()),
                ("b.pdf", b"wrong".to_vec()),
                ("d.pdf", b"wrong".to_vec()),
                ("s.held", b"held".to_vec()),
            ] {
                std::fs::write(folder.path().with_file_name(name), bytes).expect("written");
            }
            let lock = Arc::new(RwLock::new(()));
            let given = Arc::new(AtomicUsize::new(0));
            let of = (Arc::clone(&lock), Arc::clone(&given));
            let mut registrar = Registrar::new();
            (registrar.add(&ViewExtension)).expect("View's extension registers");
            registrar
                .guest_made(
                    Origin::BuiltIn,
                    Arc::new(move || Box::new(Sample(Arc::clone(&of.0), Arc::clone(&of.1)))),
                )
                .expect("the formats register");
            let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
                .expect("the shell starts");
            let windows = vec![shell.open_window()];
            let mut bench = Bench {
                shell,
                folder,
                lock,
                given,
                windows,
            };
            if shows {
                bench.open(0, "c.pdf");
                bench.shell.settle();
            }
            bench.set("app.files.new", "window");
            bench
        }

        fn path(&self, name: &str) -> PathBuf {
            self.folder.path().with_file_name(name)
        }

        fn open(&mut self, window: usize, name: &str) {
            let path = self.path(name);
            (self.shell).open_path(self.windows[window], &path, OpenFrom::Dialog);
        }

        /// Files dropped together on the first window, each of the windows made in front in turn.
        fn drop(&mut self, files: &[&str], lost: &[(usize, &str)]) {
            let paths = files.iter().map(|name| self.path(name)).collect();
            self.drop_paths(paths, lost);
        }

        /// Files dropped on the first window, taken apart but not opened: it and the group.
        pub(crate) fn group(&self, files: &[&str], lost: &[(usize, &str)]) -> (WindowId, Group) {
            let paths = files.iter().map(|name| self.path(name)).collect();
            self.group_of(paths, lost)
        }

        fn group_of(&self, paths: Vec<PathBuf>, lost: &[(usize, &str)]) -> (WindowId, Group) {
            let lost = lost.iter().map(|(at, name)| (*at, name.to_string()));
            let came = Came {
                paths,
                lost: lost.collect(),
                ..Came::new(Vec::new(), OpenFrom::Drop)
            };
            (self.windows[0], self.shell.group(self.windows[0], came))
        }

        fn drop_paths(&mut self, paths: Vec<PathBuf>, lost: &[(usize, &str)]) {
            let (given, group) = self.group_of(paths, lost);
            self.open_group(given, &group);
        }

        /// As the driver opens a group: a part given to the window while it is empty, then each in a
        /// window of its own.
        fn open_group(&mut self, given: WindowId, group: &Group) {
            let shell = &mut self.shell;
            let mut empty = shell.is_empty(given);
            let mut together = shell.open_here(given, group);
            if group.tabs && !group.parts.is_empty() {
                shell.open_tabs(given, group, &mut together);
                shell.keep(together);
                let tabs = shell.session().tabs(given).to_vec();
                (self.windows).extend(tabs.into_iter().filter(|tab| *tab != given));
                return;
            }
            if !group.parts.is_empty() {
                shell.set_front(given);
            }
            for part in &group.parts {
                let made = !std::mem::take(&mut empty);
                if made {
                    self.windows.push(shell.open_window());
                }
                let window = if made {
                    *self.windows.last().expect("a window")
                } else {
                    given
                };
                shell.set_front(window);
                shell.open_part(window, made, part, group.from, &mut together);
            }
            shell.keep(together);
        }

        /// A setting of where files go: Open Files, which begins here as windows, or Open Files
        /// from Other Programs.
        fn set(&mut self, id: &str, value: &str) {
            let id = id.to_string();
            let settings = json!({ "in": value });
            (self.shell).run(self.windows[0], Invocation { id, settings });
        }

        /// One document opened from View by `way` in the first window.
        fn way(&mut self, way: OpenFrom, name: &str) {
            let given = self.windows[0];
            let path = self.path(name);
            if way == OpenFrom::Recent {
                let text = path.to_str().expect("a Unicode path");
                self.shell.menu(given, Invocation::open_path(text));
                for (window, group) in self.shell.take_beside() {
                    self.open_group(window, &group);
                }
            } else {
                let group = self.shell.group(given, Came::new(vec![path], way));
                self.open_group(given, &group);
            }
        }

        /// Every opening ended and every window closed that is to: which of [`Bench::windows`] are
        /// left, each with its message.
        fn end(&mut self) -> Vec<(usize, Option<Error>)> {
            self.shell.settle();
            let closings = self.shell.take_closings();
            self.close(closings);
            assert!(self.shell.together.is_empty(), "every record ended");
            assert!(self.shell.closings.is_empty(), "every closing judged");
            self.left()
        }

        fn close(&mut self, closings: Vec<(WindowId, u64)>) {
            for (window, number) in closings {
                if self.shell.closes(window, number) {
                    self.shell.close_window(window);
                }
            }
        }

        fn left(&self) -> Vec<(usize, Option<Error>)> {
            let windows = self.windows.iter().enumerate();
            windows
                .filter_map(|(at, window)| Some((at, self.shell.session().view(*window)?)))
                .map(|(at, view)| (at, view.message().cloned()))
                .collect()
        }

        /// What a window says of the file opened alone.
        fn alone(&mut self, name: &str) -> Option<Error> {
            let window = self.shell.open_window();
            let path = self.path(name);
            self.shell.open_path(window, &path, OpenFrom::Dialog);
            self.shell.settle();
            let view = self.shell.session().view(window);
            let error = view.and_then(|view| view.message().cloned());
            self.shell.close_window(window);
            assert!(error.is_some(), "{name} does not open");
            error
        }

        fn shows(&self, window: usize) -> Option<&str> {
            (self.shell.session().view(self.windows[window])).and_then(|view| view.document_name())
        }
    }

    fn several(files: &str) -> Option<Error> {
        Some(Error::new("open.several").arg("files", files))
    }

    /// what is told of files opened together, and which windows close. Defects: a file
    /// is lost in silence, or a failed one leaves an empty window, or its message in one that closes.
    #[test]
    fn what_did_not_open_is_told_once() {
        let own = |name: &str| Bench::new(false).alone(name);
        let (b, d) = (own("b.pdf"), own("d.pdf"));
        assert_ne!(b, d, "each names its file");

        // Whether the window given to shows a document, the files, those on a server; the windows
        // left with their messages.
        type Row<'a> = (
            bool,
            &'a [&'a str],
            &'a [(usize, &'a str)],
            Vec<(usize, Option<Error>)>,
        );
        let rows: [Row<'_>; 11] = [
            (false, &["a.pdf", "c.pdf"], &[], vec![(0, None), (1, None)]),
            (false, &["a.pdf", "b.pdf"], &[], vec![(0, b.clone())]),
            (
                false,
                &["a.pdf", "b.pdf", "c.pdf", "d.pdf"],
                &[],
                vec![(0, None), (2, several("b.pdf, d.pdf"))],
            ),
            // The window that was there before stays, its own message in it.
            (
                false,
                &["b.pdf", "a.pdf"],
                &[],
                vec![(0, b.clone()), (1, b.clone())],
            ),
            (
                false,
                &["a.pdf", "p.plan", "q.plan"],
                &[],
                vec![(0, several("q.plan"))],
            ),
            (
                true,
                &["a.pdf", "p.plan", "q.plan"],
                &[],
                vec![(0, several("q.plan"))],
            ),
            (false, &[], &[(0, "r.pdf")], vec![(0, several("r.pdf"))]),
            (
                false,
                &["a.pdf", "b.pdf"],
                &[(1, "r.pdf")],
                vec![(0, several("r.pdf, b.pdf"))],
            ),
            (
                false,
                &["p.plan", "b.pdf"],
                &[],
                vec![(0, several("p.plan, b.pdf"))],
            ),
            (
                false,
                &["b.pdf", "p.plan", "a.pdf"],
                &[],
                vec![(0, b.clone()), (1, several("b.pdf, p.plan"))],
            ),
            (
                false,
                &["a.pdf", "b.pdf", "no.plan"],
                &[],
                vec![(0, several("b.pdf, no.plan"))],
            ),
        ];
        for (shows, files, lost, left) in rows {
            let mut bench = Bench::new(shows);
            bench.drop(files, lost);
            assert_eq!(
                bench.end(),
                left,
                "{files:?}, {lost:?}, on a document {shows}"
            );
            let first = files.iter().find(|name| name.ends_with(".pdf"));
            let runs = files.iter().any(|name| name.ends_with(".plan")) && first != Some(&"b.pdf");
            let given = bench.given.load(Ordering::SeqCst);
            assert_eq!(given, usize::from(runs), "{files:?}");
        }

        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let mut bench = Bench::new(false);
            let name = bench.path("a.pdf");
            let odd = name.with_file_name(std::ffi::OsStr::from_bytes(b"\xff.pdf"));
            let error = Some(ifpdf_view_commands::path_refused(&odd));
            bench.drop_paths(vec![name, odd], &[]);
            assert_eq!(bench.end(), [(0, error)], "a name that is not Unicode");
        }
    }

    /// files opened together that Flatpak does not show for want of one permission: the message
    /// says so and the window has the command, both gone with the next opening; with another reason
    /// among them, a file left out, two permissions or no sandbox, the message of any group and no
    /// command.
    #[cfg(unix)]
    #[test]
    fn a_group_not_seen_in_flatpak() {
        use ifpdf_view_commands::Sandbox;
        let flatpak = |files: &str| Error::new("open.several.flatpak").arg("files", files);
        let plain = |files: &str| Error::new("open.several").arg("files", files);
        let (one, two) = ("/home/anna/1.pdf", "/home/anna/Jobs/2.pdf");
        let info = "[Application]\nname=app.test.view\n";
        type Row<'a> = (
            bool,
            &'a [&'a str],
            &'a [(usize, &'a str)],
            Error,
            Option<&'a str>,
        );
        let rows: [Row<'_>; 6] = [
            (
                true,
                &[one, two],
                &[],
                flatpak("1.pdf, 2.pdf"),
                Some("home"),
            ),
            (
                true,
                &["/mnt/1.pdf", "/mnt/2.pdf"],
                &[],
                flatpak("1.pdf, 2.pdf"),
                Some("host"),
            ),
            (
                true,
                &[one, "b.pdf", two],
                &[],
                plain("1.pdf, b.pdf, 2.pdf"),
                None,
            ),
            (
                true,
                &[one, two],
                &[(1, "r.pdf")],
                plain("1.pdf, r.pdf, 2.pdf"),
                None,
            ),
            (true, &[one, "/mnt/2.pdf"], &[], plain("1.pdf, 2.pdf"), None),
            (false, &[one, two], &[], plain("1.pdf, 2.pdf"), None),
        ];
        for (sandboxed, files, lost, message, place) in rows {
            let mut bench = Bench::new(false);
            let sandbox = Sandbox::new(info.to_string(), Some("/home/anna".into()));
            bench.shell.set_sandbox(sandboxed.then_some(sandbox));
            // A path of its own replaces the folder's.
            let paths = files.iter().map(|name| bench.path(name)).collect();
            bench.drop_paths(paths, lost);
            assert_eq!(bench.end(), [(0, Some(message))], "{files:?}, {lost:?}");
            let window = bench.windows[0];
            let command = place.map(|place| {
                format!("flatpak override --user --filesystem={place}:ro app.test.view")
            });
            assert_eq!(
                bench.shell.shown(window).command,
                command,
                "{files:?}, {lost:?}"
            );
            bench.open(0, "c.pdf");
            bench.shell.settle();
            assert_eq!(bench.left(), [(0, None)]);
            assert_eq!(
                bench.shell.shown(window).command,
                None,
                "gone with the message"
            );
        }
    }

    /// one document from View itself that does not open, by each way: told in the window it was
    /// opened in, whatever is in front by then, and the document there stays. Defects: a document lost
    /// for a file that is none, the word told where nobody opened anything.
    #[test]
    fn a_document_from_view_that_does_not_open() {
        for way in [OpenFrom::Dialog, OpenFrom::Recent, OpenFrom::Drop] {
            for shows in [false, true] {
                for wrong in ["b.pdf", "gone.pdf"] {
                    let row = format!("{way:?}, on a document {shows}, {wrong}");
                    let mut bench = Bench::new(shows);
                    let told = bench.alone(wrong);
                    bench.way(way, wrong);
                    // The person turns to another window meanwhile.
                    let other = bench.shell.open_window();
                    bench.shell.set_front(other);
                    assert_eq!(bench.end(), [(0, told)], "{row}");
                    assert_eq!(bench.shows(0), shows.then_some("c.pdf"), "{row}");
                    let view = bench.shell.session().view(other).expect("the other");
                    assert_eq!(view.message(), None, "{row}");
                }
            }
        }
    }





    #[test]
    fn where_files_go() {
        use OpenFrom::{CommandLine, Dialog, Drop, DropOutside, OpenUrls, Recent};
        let (one, two): (&[&str], &[&str]) = (&["a.pdf"], &["a.pdf", "e.pdf"]);
        let (news, outs): (&[&str], &[&str]) = (&["tab", "window"], &["same", "new"]);
        let (tab, window): (&[&str], &[&str]) = (&["tab"], &["window"]);
        let outside = &[CommandLine, DropOutside, OpenUrls][..];
        // From where, on the row of the tabs; the files; Open Files, Open Files from Other
        // Programs; the windows, each by its tabs, on the document `c` and on an empty tab beside it.
        for (ways, on_row, files, news, outs, document, empty_tab) in [
            (
                &[Dialog, Recent, Drop][..],
                false,
                one,
                news,
                outs,
                "a",
                "c a",
            ),
            (&[Dialog, Drop], false, two, tab, outs, "c a e", "c a e"),
            (
                &[Dialog, Drop],
                false,
                two,
                window,
                outs,
                "c | a | e",
                "c a | e",
            ),
            (&[Drop], true, one, news, outs, "c a", "c a"),
            (&[Drop], true, two, news, outs, "c a e", "c a e"),
            (outside, false, one, news, &["same"], "a", "c a"),
            (outside, false, one, tab, &["new"], "c a", "c a"),
            (outside, false, one, window, &["new"], "c | a", "c a"),
            (outside, false, two, tab, outs, "c a e", "c a e"),
            (outside, false, two, window, outs, "c | a | e", "c a | e"),
        ] {
            let empty = empty_tab.strip_prefix("c ").expect("the document");
            let cases = ways.iter().flat_map(|way| {
                let sets = news
                    .iter()
                    .flat_map(|new| outs.iter().map(move |out| (new, out)));
                sets.map(move |(new, out)| (*way, *new, *out))
            });
            for (way, new, out) in cases {
                for (on, meant) in [
                    ("empty", empty),
                    ("c", document),
                    ("c, empty tab", empty_tab),
                ] {
                    if on_row && on == "empty" {
                        continue;
                    }
                    let row = format!("{way:?}, row {on_row}, {files:?}, {new}, {out}, on {on}");
                    let mut bench = Bench::new(on != "empty");
                    std::fs::copy(bench.path("a.pdf"), bench.path("e.pdf")).expect("a copy");
                    bench.set("app.files.new", new);
                    bench.set("app.files.outside", out);
                    if on == "c, empty tab" {
                        let first = bench.windows[0];
                        bench.shell.run(first, Invocation::bare("window.tab.new"));
                        let tab = bench.shell.session().shown_tab(first).expect("a tab");
                        assert_ne!(tab, first, "{row}");
                        bench.windows[0] = tab;
                    }
                    if way == Recent {
                        bench.way(way, files[0]);
                    } else {
                        let paths = files.iter().map(|name| bench.path(name)).collect();
                        let mut came = Came::new(paths, way);
                        came.on_row = on_row;
                        let given = bench.windows[0];
                        let group = bench.shell.group(given, came);
                        bench.open_group(given, &group);
                    }
                    bench.shell.settle();
                    let session = bench.shell.session();
                    let name = |window: &WindowId| {
                        let name = session.view(*window).and_then(|view| view.document_name());
                        name.and_then(|name| name.strip_suffix(".pdf"))
                            .unwrap_or("-")
                    };
                    let windows: Vec<String> = (session.rows().into_iter())
                        .map(|row| {
                            let tabs: Vec<_> = session.row_tabs(row).iter().map(name).collect();
                            tabs.join(" ")
                        })
                        .collect();
                    assert_eq!(windows.join(" | "), meant, "{row}");
                    let shown: Vec<_> = (session.rows().into_iter())
                        .filter_map(|row| session.row_shown(row))
                        .map(|tab| name(&tab))
                        .collect();
                    assert!(shown.contains(&"a"), "{row}: {shown:?}");
                }
            }
        }
    }

    /// An empty tab behind the document takes the file that would get a tab of its own.
    #[test]
    fn an_empty_tab_behind_takes_the_new_file() {
        let mut bench = Bench::new(true);
        bench.set("app.files.new", "tab");
        let first = bench.windows[0];
        bench.shell.run(first, Invocation::bare("window.tab.new"));
        bench.shell.session_mut().turn(first);
        assert_eq!(bench.shell.session().shown_tab(first), Some(first));
        let came = Came::new(vec![bench.path("a.pdf")], OpenFrom::OpenUrls);
        let group = bench.shell.group(first, came);
        bench.open_group(first, &group);
        let names = crate::menu::names_by(&bench.shell, str::to_string);
        let names: Vec<_> = names.iter().map(|(_, name)| name.as_str()).collect();
        assert_eq!(names, ["c.pdf", "New Tab"], "while the file is read");
        bench.shell.settle();
        let session = bench.shell.session();
        assert_eq!(session.tabs(first).len(), 2);
        let shown = session.shown_tab(first).and_then(|tab| session.view(tab));
        assert_eq!(shown.and_then(|view| view.document_name()), Some("a.pdf"));
    }

    /// of three files as tabs the hidden second does not open, then the first, which is
    /// shown, does not: the tab made for each goes alone, and the message stands in the tab shown
    /// then. Defects: the closing names the tab shown, or the word is told where nobody looks.
    #[test]
    fn a_tab_whose_file_does_not_open_goes_alone() {
        for (files, left, shown) in [
            (
                ["a.pdf", "b.pdf", "e.pdf"],
                &["c.pdf", "a.pdf", "e.pdf"][..],
                "a.pdf",
            ),
            (
                ["b.pdf", "a.pdf", "e.pdf"],
                &["c.pdf", "a.pdf", "e.pdf"],
                "c.pdf",
            ),
            (["b.pdf", "d.pdf", "e.pdf"], &["c.pdf", "e.pdf"], "c.pdf"),
        ] {
            let mut bench = Bench::new(true);
            bench.set("app.files.new", "tab");
            std::fs::copy(bench.path("a.pdf"), bench.path("e.pdf")).expect("a copy");
            bench.drop(&files, &[]);
            let told: Vec<_> = (bench.end().into_iter())
                .filter_map(|(at, message)| Some((bench.windows[at], message?)))
                .collect();
            let given = bench.windows[0];
            let session = bench.shell.session();
            let name = |window: &WindowId| session.view(*window)?.document_name();
            let tabs: Vec<_> = session.tabs(given).iter().filter_map(name).collect();
            assert_eq!(tabs, left, "{files:?}");
            let front = session.shown_tab(given).expect("a tab");
            assert_eq!(name(&front), Some(shown), "{files:?}");
            let windows: Vec<_> = told.iter().map(|(window, _)| *window).collect();
            assert_eq!(windows, [front], "{files:?}: told in the tab shown");
        }
    }

    /// one file that comes as a tab, from outside View and dropped on the row of the tabs, by
    /// what the window shows: one that does not open, for its content or refused before it begins,
    /// leaves no tab and is told in the tab shown before; where the window is empty, in it.
    #[test]
    fn one_file_as_a_tab_that_does_not_open_leaves_none() {
        for (from, on_row, shows) in [
            (OpenFrom::OpenUrls, false, false),
            (OpenFrom::OpenUrls, false, true),
            (OpenFrom::Drop, true, true),
        ] {
            for (file, opens) in [("a.pdf", true), ("b.pdf", false), ("gone.pdf", false)] {
                let row = format!("{from:?}, {file}, on a document {shows}");
                let mut bench = Bench::new(shows);
                bench.set("app.files.new", "tab");
                let told = (!opens).then(|| bench.alone(file)).flatten();
                let given = bench.windows[0];
                let mut came = Came::new(vec![bench.path(file)], from);
                came.on_row = on_row;
                let group = bench.shell.group(given, came);
                bench.open_group(given, &group);
                let left = bench.end();
                let session = bench.shell.session();
                let made = usize::from(opens && shows);
                assert_eq!(session.tabs(given).len(), 1 + made, "{row}");
                let meant: Vec<_> = (0..=made).map(|at| (at, told.clone())).collect();
                assert_eq!(left, meant, "{row}");
                let shown = session.shown_tab(given).expect("a tab");
                let name = session.view(shown).and_then(|view| view.document_name());
                let before = shows.then_some("c.pdf");
                let meant = if opens { Some(file) } else { before };
                assert_eq!(name, meant, "{row}");
            }
        }
    }

    /// what Open Files has no say in, on a window with a document: a command file, a
    /// document with its command file, which both go there, Reload.
    #[test]
    fn what_open_files_does_not_change() {
        for value in ["tab", "window"] {
            let mut bench = Bench::new(true);
            bench.set("app.files.new", value);
            let (_, group) = bench.group(&["p.plan"], &[]);
            assert_eq!((group.here.len(), group.parts.len()), (1, 0), "{value}");

            bench.drop(&["a.pdf", "p.plan"], &[]);
            assert_eq!(bench.end(), [(0, None)], "{value}");
            assert_eq!(bench.given.load(Ordering::SeqCst), 1, "{value}");
            assert_eq!(bench.shows(0), Some("a.pdf"), "{value}");

            let first = bench.windows[0];
            (bench.shell).run(first, Invocation::bare("file.reload"));
            assert!(bench.shell.take_beside().is_empty(), "{value}: Reload");
            bench.shell.settle();
            assert_eq!(bench.shell.session().windows().len(), 1, "{value}");
        }
    }

    /// the person acts while the files open. Defects: a stop is told as a failure, a
    /// record waits for ever, a window closes with the person's document in it, the last window
    /// closes and ends the program.
    #[test]
    fn the_persons_act_is_no_failure() {
        let b = Bench::new(false).alone("b.pdf");
        for closed in [false, true] {
            let mut bench = Bench::new(false);
            let lock = Arc::clone(&bench.lock);
            let holds = lock.write().expect("the lock");
            bench.drop(&["s.held", "b.pdf", "p.plan"], &[]);
            let first = bench.windows[0];
            if closed {
                bench.shell.close_window(first);
            } else {
                let id = "view.draw.stop".to_string();
                let settings = json!({});
                bench.shell.run(first, Invocation { id, settings });
            }
            std::mem::drop(holds);
            let left = if closed { 1 } else { 0 };
            assert_eq!(bench.end(), [(left, b.clone())], "closed: {closed}");
            assert_eq!(bench.given.load(Ordering::SeqCst), 0, "closed: {closed}");
        }

        // All fail, the window that was there before closed meanwhile.
        let mut bench = Bench::new(true);
        let lock = Arc::clone(&bench.lock);
        let holds = lock.write().expect("the lock");
        bench.drop(&["b.pdf", "s.held"], &[]);
        bench.shell.close_window(bench.windows[0]);
        std::mem::drop(holds);
        assert_eq!(bench.end(), [(2, several("b.pdf, s.held"))]);

        // Another file opened in the window of the failed one before the last opening ends.
        let mut bench = Bench::new(false);
        let lock = Arc::clone(&bench.lock);
        let holds = lock.write().expect("the lock");
        bench.drop(&["a.pdf", "b.pdf", "s.held"], &[]);
        let failed = bench.windows[1];
        for _ in 0..5000 {
            bench.shell.poll();
            let view = bench.shell.session().view(failed).expect("its window");
            if view.message().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(bench.left()[1], (1, b.clone()), "its own message till then");
        bench.open(1, "c.pdf");
        std::mem::drop(holds);
        let left = bench.end();
        assert_eq!(left, [(0, None), (1, several("b.pdf, s.held"))]);
        assert_eq!(bench.shows(1), Some("c.pdf"));

        // And between the end and the closing.
        let mut bench = Bench::new(false);
        bench.drop(&["a.pdf", "b.pdf"], &[]);
        bench.shell.settle();
        let closings = bench.shell.take_closings();
        assert_eq!(closings.len(), 1);
        bench.open(1, "c.pdf");
        bench.shell.settle();
        bench.close(closings);
        assert_eq!(bench.left(), [(0, b), (1, None)]);
        assert_eq!(bench.shows(1), Some("c.pdf"));
    }
}
