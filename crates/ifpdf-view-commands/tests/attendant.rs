//! A module's extension with a state of its own: a guest and what
//! the module registers beside it, written with public items alone, so a type left private does not
//! compile here. The extension is a tally: it counts by hand what the user marks.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use ifpdf_view_commands::jobs::{Job, JobError, JobResult, Jobs, Wake};
use ifpdf_view_commands::{
    AbsentRow, Answer, Arrangement, Attendant, Attending, Availability, Button, COLUMN_WIDTH,
    Command, CommandId, Content, DRAWER_SHOWN, DRAWER_WIDTH, DocumentId, Edges, Error, Files, HAND,
    INKS, Icon, Invocation, JobId, JobOf, JobWhen, MESSAGES, MarkColor, MarkPick, Mods, NAVIGATOR,
    NamedLayout, News, NoOutput, NoSettings, Overlay, OwnPart, PAGES, Panel, PanelLayout,
    PanelSpec, PanelView, PictureAct, PictureDo, PointerEvent, PointerKind, PointerShape, Pressure,
    Registrar, Reply, RunContext, Session, SettingsTab, Source, Spec, Start, SurfacePoint, Text,
    TextKey, Tool, ToolContext, ToolGate, ToolSpec, ToolView, Turn, Unavailable, Values,
    ViewWithout, WindowId, WindowRequest,
};
use ifpdf_view_extension as wire;
use serde_json::{Value, json};

mod counting;
use counting::Trial;

const ENGLISH: &str = "tally-name = Tally\ntally-about = Counts by hand\n\
    tally-counted = Counted { $marks }\npanel-tally-sheet = Tally\n\
    command-tally-add = Count One More\ncommand-tally-save = Save the Sheet\n\
    tool-tally-mark = Count\ntool-tally-own = Count by Hand\n";

/// What a call of the tally that panics says: words of a file, which no log may hold.
const SECRET: &str = "a word of the file";

/// The state the guest and the own part share.
#[derive(Default)]
struct Book {
    counted: usize,
    /// Its tool can be taken.
    offered: bool,
    /// The one window its drawer `tally.ask` is offered in, with its tool in hand.
    asked_in: Option<WindowId>,
    /// The questions whether a panel is offered, each by the panel and the window, in order.
    offers: Vec<(String, u64)>,
    /// The windows its panel was asked for.
    panels: Vec<u64>,
    /// The windows an attendant finds `second.tray` in sight in, as it was called last.
    sees: Vec<WindowId>,
    /// The calls of the extension, in order.
    calls: Vec<&'static str>,
    /// The call that panics.
    fault: Option<&'static str>,
    /// What its attendant was told, in order, and how many turns it had.
    news: Vec<News>,
    turns: usize,
    /// The starts of the program it was told of: how much news came before each, the value of `job`,
    /// the number of files and the window.
    begun: Vec<(usize, Option<String>, usize, Option<WindowId>)>,
    /// What each window shows by the news, and what is counted in each document.
    shown: HashMap<WindowId, DocumentId>,
    marks: HashMap<DocumentId, usize>,
    /// What each turn answers, and what the next one asks of the Window.
    turn: Turn,
    asks: Vec<WindowRequest>,
    /// What its next turn does with a window's message: tells an error, or takes one back by its
    /// code.
    says: Vec<(WindowId, Result<&'static str, Error>)>,
    /// The ends of its own saves, told at its next turn.
    own_saves: Vec<(WindowId, Result<String, Error>)>,
    /// Its words for its unsaved work, on whatever document, and the windows whose save does not take
    /// place, told at its next turn.
    unsaved: Option<&'static str>,
    stays: Vec<WindowId>,
    /// The arrangement of the panels its next turn says of a window.
    arranges: Vec<(WindowId, Option<&'static str>)>,
    /// The way to wake the loop, from its last turn.
    waker: Option<Wake>,
    /// The extensions that cannot be used.
    held: Vec<&'static str>,
    /// The jobs its next turn starts, those it started, those its next turn stops by their place
    /// among them, and the ends it was told by the same.
    starts: Vec<(&'static str, JobOf, JobWhen, Job)>,
    jobs: Vec<(JobId, JobOf)>,
    stops: Vec<usize>,
    ends: Vec<(usize, End)>,
    /// The job it starts as it is told the next end.
    follows: Option<(&'static str, JobOf, JobWhen, Job)>,
    /// The files its next turn holds with a document, and those it holds as it is told the next end.
    holds: Vec<(DocumentId, Vec<PathBuf>)>,
    gains: Vec<(DocumentId, Vec<PathBuf>)>,
    /// What [`Save`] was refused with, file by file.
    saves: Vec<Result<(), &'static str>>,
}

/// How a job ended, as its attendant is told.
#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    Counted(usize),
    Failed(&'static str),
    Panicked,
    Stopped,
}

impl Book {
    /// The count of the document a window shows, of the whole tally where none was told.
    fn count(&mut self, window: WindowId) -> &mut usize {
        match self.shown.get(&window) {
            Some(document) => self.marks.entry(*document).or_default(),
            None => &mut self.counted,
        }
    }

    /// The news since the last look.
    fn told(&mut self) -> Vec<News> {
        std::mem::take(&mut self.news)
    }

    /// The ends since the last look.
    fn ended(&mut self) -> Vec<(usize, End)> {
        std::mem::take(&mut self.ends)
    }

    /// The calls since the last look.
    fn called(&mut self) -> Vec<&'static str> {
        std::mem::take(&mut self.calls)
    }

    /// The news of an opening, less those of its inks, whose list comes once it is read.
    fn told_opening(&mut self) -> Vec<News> {
        let mut news = self.told();
        news.retain(|news| !matches!(news, News::Inks { .. }));
        news
    }
}

type Shared = Arc<Mutex<Book>>;

/// The state, also after a call that panicked with its lock held: what the test looks at.
fn open(book: &Shared) -> MutexGuard<'_, Book> {
    book.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The state in a call of the extension, noted. The one that is to panic does so with the lock
/// held, so any call after it would find the state poisoned and panic too.
fn enter<'a>(book: &'a Shared, call: &'static str) -> MutexGuard<'a, Book> {
    let mut book = book.lock().expect("its state");
    book.calls.push(call);
    assert!(book.fault != Some(call), "{SECRET}");
    book
}

/// The tally's guest: its panel shows the count.
struct Sheet(wire::Declaration, Shared);

impl wire::Guest for Sheet {
    fn declare(&self) -> wire::Declaration {
        self.0.clone()
    }

    fn handle(
        &mut self,
        reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(match request {
            wire::Request::Offered { window, panel } => {
                open(&self.1).offers.push((panel, window));
                let hand = reach.ask(wire::Query::Tool { window })?;
                let own = hand == wire::Answer::Tool(Some("tally.mark".to_string()));
                let here = open(&self.1).asked_in == Some(WindowId(window));
                wire::Response::Offered(own && here)
            }
            wire::Request::Panel { window, .. } => {
                open(&self.1).panels.push(window);
                let counted = *enter(&self.1, "guest.panel").count(WindowId(window));
                wire::Response::Content(Some(wire::Content::Label(wire::Text::Message {
                    key: "tally-counted".to_string(),
                    args: vec![("marks".to_string(), counted.to_string())],
                })))
            }
            _ => wire::Response::Done,
        })
    }
}

/// The declaration of the tally under `id`.
fn declaration(id: &str) -> wire::Declaration {
    wire::Declaration {
        about: wire::About {
            id: id.to_string(),
            version: "1.0".to_string(),
            author: "The Counting House".to_string(),
            name: "tally-name".to_string(),
            about: "tally-about".to_string(),
        },
        texts: vec![wire::TextTable {
            language: "en".to_string(),
            ftl: ENGLISH.to_string(),
        }],
        panels: vec![wire::PanelDecl {
            id: "tally.sheet".to_string(),
            place: wire::PanelPlace::Side,
            contexts: Vec::new(),
            full_mode: false,
            title: "panel-tally-sheet".to_string(),
            window: None,
        }],
        ..Default::default()
    }
}

/// The own command `0`: one more counted.
struct Add(&'static str, Shared);

impl Command for Add {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(CommandId::new(self.0))
    }

    fn run(&self, cx: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
        let window = cx.window().ok_or(Error::new("command.window"))?;
        *enter(&self.1, "command.run").count(window) += 1;
        Ok(NoOutput {})
    }
}

/// The own command `tally.save`, its state locked through the whole run: it holds the first two of
/// its files with the window's document and asks of each whether a save may replace it.
struct Save(Vec<PathBuf>, Shared);

impl Command for Save {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(CommandId::new("tally.save"))
    }

    fn run(&self, cx: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
        let window = cx.window().ok_or(Error::new("command.window"))?;
        let mut book = enter(&self.1, "command.run");
        let document = cx.session().view(window).and_then(|view| view.document());
        let document = document.expect("its document");
        (cx.session()).hold_files("tally", document, self.0[..2].to_vec());
        let open = cx.session().open_files();
        let refused = |file: &PathBuf| open.refuse(file).map_err(|error| error.code);
        book.saves = self.0.iter().map(refused).collect();
        Ok(NoOutput {})
    }
}

/// The tally's attendant: it writes down what it is told and keeps the count by document.
struct Watch(Shared);

impl Attendant for Watch {
    fn started(&mut self, _: &mut Attending<'_>, start: &Start) {
        let mut book = enter(&self.0, "attendant.started");
        let (told, job) = (book.news.len(), start.value("job").map(str::to_string));
        (book.begun).push((told, job, start.files().len(), start.window()));
    }

    fn news(&mut self, _: &mut Attending<'_>, news: News) {
        let mut book = enter(&self.0, "attendant.news");
        book.news.push(news);
        match news {
            News::Opened {
                window, document, ..
            } => {
                book.shown.insert(window, document);
            }
            News::Closed { document, .. } => {
                book.marks.remove(&document);
                book.shown.retain(|_, shown| *shown != document);
            }
            _ => {}
        }
    }

    /// A count goes to its document, a failure to the window that shows it.
    fn ended(&mut self, cx: &mut Attending<'_>, job: JobId, result: JobResult) {
        let mut book = enter(&self.0, "attendant.ended");
        let at = (book.jobs.iter()).position(|(id, _)| *id == job);
        let at = at.expect("a job it started");
        let document = match book.jobs[at].1 {
            JobOf::Document(document) => Some(document),
            JobOf::Window(window) => book.shown.get(&window).copied(),
        };
        let end = match result {
            Ok(value) => {
                let count = *value.downcast::<usize>().expect("a count");
                if let Some(document) = document {
                    *book.marks.entry(document).or_default() += count;
                }
                End::Counted(count)
            }
            Err(JobError::Failed(error)) => {
                let code = error.code;
                let shows = |(_, shown): &(&WindowId, &DocumentId)| Some(**shown) == document;
                let window = book.shown.iter().find(shows).map(|(window, _)| *window);
                cx.refuse(window.expect("its window"), error);
                End::Failed(code)
            }
            Err(JobError::Panicked(_)) => End::Panicked,
            Err(_) => End::Stopped,
        };
        book.ends.push((at, end));
        for (document, files) in std::mem::take(&mut book.gains) {
            cx.hold_files(document, files);
        }
        if let Some((name, of, when, job)) = book.follows.take() {
            let job = cx.start(name, of, when, job);
            book.jobs.push((job, of));
        }
    }

    fn turn(&mut self, cx: &mut Attending<'_>) -> Turn {
        let waker = cx.waker();
        let mut book = enter(&self.0, "attendant.turn");
        book.turns += 1;
        let windows = cx.session().windows().iter().copied();
        book.sees = (windows.filter(|w| cx.session().in_sight(*w, "second.tray"))).collect();
        for (name, of, when, job) in std::mem::take(&mut book.starts) {
            let job = cx.start(name, of, when, job);
            book.jobs.push((job, of));
        }
        for at in std::mem::take(&mut book.stops) {
            cx.stop(book.jobs[at].0);
        }
        for (document, files) in std::mem::take(&mut book.holds) {
            cx.hold_files(document, files);
        }
        book.waker = Some(waker);
        for request in std::mem::take(&mut book.asks) {
            cx.request(request);
        }
        for (window, does) in std::mem::take(&mut book.says) {
            match does {
                Ok(code) => cx.take_back(window, code),
                Err(error) => cx.refuse(window, error),
            }
        }
        for (window, end) in std::mem::take(&mut book.own_saves) {
            cx.save_ended(window, end);
        }
        for window in std::mem::take(&mut book.stays) {
            cx.stay(window);
        }
        for (window, arrangement) in std::mem::take(&mut book.arranges) {
            cx.arrange(window, arrangement);
        }
        book.turn
    }

    fn unsaved(&self, _: WindowId, _: DocumentId) -> Option<Text> {
        let book = open(&self.0);
        assert!(book.fault != Some("attendant.unsaved"), "{SECRET}");
        (book.unsaved).map(|what| Text::Plain(what.to_string()))
    }
}

/// The own tool `0`, there while the state offers it.
struct Mark(&'static str, Shared);

impl Tool for Mark {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            id: self.0,
            chord: None,
            icon: Icon::NONE,
            toolbar: None,
            shape: PointerShape::Cross,
        }
    }

    fn gate(&self) -> Option<ToolGate> {
        let book = Arc::clone(&self.1);
        Some(Arc::new(move |_, _| enter(&book, "tool.gate").offered))
    }

    fn pointer(&mut self, _: &mut ToolContext<'_>, _: &PointerEvent) -> Reply {
        enter(&self.1, "tool.pointer").counted += 1;
        Reply::Handled
    }

    fn overlay(&self, _: &ToolView<'_>, _: &mut Overlay) {
        drop(enter(&self.1, "tool.overlay"));
    }
}

/// Registers View without the extensions `left`, then the tally under `id` with the own part
/// `own`.
fn register(
    left: &'static [&'static str],
    id: &str,
    book: &Shared,
    own: OwnPart,
) -> Result<Registrar, Error> {
    register_as(left, declaration(id), book, own)
}

/// [`register`], the tally declared as given.
fn register_as(
    left: &'static [&'static str],
    declaration: wire::Declaration,
    book: &Shared,
    own: OwnPart,
) -> Result<Registrar, Error> {
    let mut r = Registrar::new();
    r.add(&ViewWithout(left)).expect("View registers");
    let book = Arc::clone(book);
    let make =
        move || Box::new(Sheet(declaration.clone(), Arc::clone(&book))) as Box<dyn wire::Guest>;
    r.guest_module_with(Arc::new(make), own)?;
    Ok(r)
}

/// The tally with its command and its attendant.
fn attended(book: &Shared) -> Registrar {
    let own = Arc::clone(book);
    let own: OwnPart = Box::new(move |r| {
        r.command(Add("tally.add", own.clone()))?;
        r.attendant(Box::new(Watch(own)))
    });
    register(&[], "tally", book, own).expect("the module registers")
}

/// A tab of the Settings window.
fn tab(id: &str, title: &str) -> wire::SettingsTabDecl {
    wire::SettingsTabDecl {
        id: id.to_string(),
        title: title.to_string(),
        place: wire::SettingsPlace::Page,
    }
}

/// Registers behind it a second extension, with a command and an attendant of its own.
fn second(r: &mut Registrar, book: &Shared) {
    let mut beside = declaration("second");
    beside.panels.clear();
    beside.texts[0].ftl = "second-name = Second\ncommand-second-add = Count\n".to_string();
    beside.about.name = "second-name".to_string();
    beside.about.about = "second-name".to_string();
    beside.settings_tabs = vec![tab("second.tab", "second-name")];
    let (guest, own) = (Arc::clone(book), Arc::clone(book));
    r.guest_module_with(
        Arc::new(move || Box::new(Sheet(beside.clone(), Arc::clone(&guest)))),
        Box::new(move |r| {
            r.command(Add("second.add", own.clone()))?;
            r.attendant(Box::new(Watch(own)))
        }),
    )
    .expect("the second registers");
}

/// How long a wait for another thread lasts before the test fails: a guard, no measure.
const HANG: Duration = Duration::from_secs(60);

/// Where a thread waits until the test opens it.
#[derive(Clone, Default)]
struct Gate(Arc<(Mutex<Door>, Condvar)>);

#[derive(Default)]
struct Door {
    reached: bool,
    open: bool,
    stopped: bool,
}

impl Gate {
    fn set(&self, change: impl FnOnce(&mut Door)) {
        change(&mut self.0.0.lock().expect("a gate"));
        self.0.1.notify_all();
    }

    fn wait(&self, until: impl Fn(&Door) -> bool) {
        let door = self.0.0.lock().expect("a gate");
        let waited = (self.0.1).wait_timeout_while(door, HANG, |door| !until(door));
        assert!(!waited.expect("a gate").1.timed_out(), "a wait that hangs");
    }

    fn opened() -> Gate {
        let gate = Gate::default();
        gate.open();
        gate
    }

    fn open(&self) {
        self.set(|door| door.open = true);
    }

    /// Waits until a thread is at it.
    fn reached(&self) {
        self.wait(|door| door.reached);
    }

    fn is_reached(&self) -> bool {
        self.0.0.lock().expect("a gate").reached
    }

    /// Whether the job at it was stopped.
    fn stopped(&self) -> bool {
        self.0.0.lock().expect("a gate").stopped
    }

    /// Waits there, on a worker.
    fn pass(&self) {
        self.set(|door| door.reached = true);
        self.wait(|door| door.open);
    }

    /// A job that waits there, whatever stops it, then ends by `end`.
    fn job(&self, end: fn() -> JobResult) -> Job {
        let gate = self.clone();
        Job::new(move |stop| {
            let seen = gate.clone();
            stop.on_stop(move || seen.set(|door| door.stopped = true));
            gate.pass();
            end()
        })
    }
}

/// What a job counts.
fn counts() -> JobResult {
    Ok(Box::new(7_usize))
}

/// A module's reader of files that waits at a gate as it opens one and as it draws.
struct Slow {
    describe: Gate,
    draw: Gate,
}

impl wire::Guest for Slow {
    fn declare(&self) -> wire::Declaration {
        wire::Declaration {
            about: wire::About {
                id: "slow".to_string(),
                version: "1.0".to_string(),
                name: "slow-name".to_string(),
                about: "slow-name".to_string(),
                ..Default::default()
            },
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: "slow-name = Slow\n".to_string(),
            }],
            formats: vec![wire::FormatDecl {
                id: "slow.sheets".to_string(),
                name: "Slow".to_string(),
                extensions: vec!["slow".to_string()],
                starts: Vec::new(),
                gives: wire::Gives::Pages,
                turns: false,
            }],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        match request {
            wire::Request::Describe { .. } => {
                self.describe.pass();
                let sheet = wire::Sheet {
                    name: None,
                    size: [100.0; 2],
                    bleed: None,
                    trim: None,
                    inks: vec![0],
                    anchor: [0.0; 2],
                };
                let ink = wire::SheetInk {
                    name: "Black".to_string(),
                    cmyk: None,
                };
                let sheets = wire::Sheets {
                    pages: vec![sheet],
                    inks: vec![ink],
                    about: None,
                };
                Ok(wire::Response::Described(wire::Described::Pages(sheets)))
            }
            wire::Request::Draw {
                region: [left, top, right, bottom],
                ..
            } => {
                self.draw.pass();
                reach.plate(0, vec![0; ((right - left) * (bottom - top)) as usize])?;
                Ok(wire::Response::Done)
            }
            _ => Ok(wire::Response::Done),
        }
    }
}

/// Registers the reader, and gives a file it reads.
fn slow(r: &mut Registrar, name: &str, describe: &Gate, draw: &Gate) -> File {
    let (describe, draw) = (describe.clone(), draw.clone());
    r.guest_module(Arc::new(move || {
        Box::new(Slow {
            describe: describe.clone(),
            draw: draw.clone(),
        })
    }))
    .expect("the reader registers");
    let name = format!("ifpdf-117-{name}-{}.slow", std::process::id());
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, b"slow").expect("the file is written");
    File(path)
}

struct Bench {
    r: Registrar,
    session: Session,
    window: WindowId,
    jobs: Jobs,
    /// A word for each result the pool has sent.
    waked: Receiver<()>,
}

/// A pool of `workers`, and a word for each result it sends.
fn pool(workers: usize) -> (Jobs, Receiver<()>) {
    let (sends, waked) = channel();
    let sends = Mutex::new(sends);
    let wake: Wake = Arc::new(move || {
        let _ = sends.lock().expect("whole").send(());
    });
    (Jobs::new(workers, Some(wake)), waked)
}

/// A session with one window and the points of `r`.
fn bench(r: Registrar) -> Bench {
    let (jobs, waked) = pool(4);
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    r.give_points(&mut session).expect("the points hold");
    let window = session.open_window();
    session.set_area(window, 200.0, 200.0, 1.0);
    Bench {
        r,
        session,
        window,
        jobs,
        waked,
    }
}

impl Bench {
    fn run(&mut self, id: &str, settings: Value) -> Result<Value, Error> {
        self.run_in(self.window, id, settings)
    }

    fn run_in(&mut self, window: WindowId, id: &str, settings: Value) -> Result<Value, Error> {
        let mut cx = RunContext::new(&mut self.session, Some(window), &self.jobs);
        self.r.registry().run_json(&mut cx, id, settings)
    }

    /// What the tally's panel shows in the window.
    fn sheet(&self) -> Content {
        self.sheet_in(self.window)
    }

    fn sheet_in(&self, window: WindowId) -> Content {
        let panel = self.r.find_panel("tally.sheet").expect("its panel");
        panel.content(&PanelView::new(&self.session, window))
    }

    /// Opens `file` in `window` and waits for its picture; the document shown.
    fn open(&mut self, window: WindowId, file: &File) -> DocumentId {
        let path = json!({ "path": file.0.to_str().expect("a path of Unicode") });
        self.run_in(window, "file.open", path).expect("it opens");
        self.session.settle(&self.jobs);
        let view = self.session.view(window).expect("its view");
        view.document().expect("its document")
    }

    /// Runs `file.open` of `file`; what is to run after the question, where it asks one.
    fn asks(&mut self, file: &File) -> Option<Invocation> {
        let run = Invocation::open_path(file.0.to_str().expect("a path of Unicode"));
        self.asks_by(run)
    }

    /// [`Bench::asks`] of any command.
    fn asks_by(&mut self, run: Invocation) -> Option<Invocation> {
        let mut cx = RunContext::new(&mut self.session, Some(self.window), &self.jobs);
        let registry = self.r.registry();
        (registry.run_json(&mut cx, &run.id, run.settings)).expect("it runs");
        leave_of(cx.take_requests())
    }

    /// Runs `then` as the Window does once the question is answered, and waits for its end.
    fn goes(&mut self, then: Invocation) {
        assert_eq!(self.asks_by(then), None, "not asked again");
        self.session.goes_after(self.window);
        self.session.settle(&self.jobs);
    }

    fn poll(&mut self) -> bool {
        self.session.poll(&self.jobs)
    }

    /// Has the attendant of `book` start a job of `of` that waits at the gate given, then ends by
    /// `end`; one whose time has come is in the pool.
    fn start(
        &mut self,
        book: &Shared,
        (name, of, when): (&'static str, JobOf, JobWhen),
        end: fn() -> JobResult,
    ) -> Gate {
        let gate = Gate::default();
        open(book).starts.push((name, of, when, gate.job(end)));
        self.poll();
        gate
    }

    /// Opens the gate of the one job that runs and waits until its result was sent.
    fn finish(&mut self, gate: &Gate) {
        while self.waked.try_recv().is_ok() {}
        gate.open();
        self.waked.recv_timeout(HANG).expect("its result");
    }

    /// Polls until `done` holds, at each result and as often as that takes.
    fn until(&mut self, done: impl Fn(&Bench) -> bool) {
        let began = Instant::now();
        loop {
            self.poll();
            if done(self) {
                return;
            }
            assert!(began.elapsed() < HANG, "a wait that hangs");
            let _ = self.waked.recv_timeout(Duration::from_millis(1));
        }
    }

    /// The places among all lines of the timing log of those named `name` about jobs of `kind`.
    fn places(&self, name: &str, kind: &str) -> Vec<usize> {
        (self.session.timing().events().iter().enumerate())
            .filter(|(_, event)| event.name == name && event.text("kind") == Some(kind))
            .map(|(at, _)| at)
            .collect()
    }

    /// Whether a job of `kind` was given to the pool.
    fn given(&self, kind: &str) -> bool {
        !self.places("job", kind).is_empty()
    }

    /// The next poll is due with nothing to bring it.
    fn due(&self) -> bool {
        (self.session.wake_at()).is_some_and(|at| at <= Instant::now())
    }

    fn message(&self, window: WindowId) -> Option<Error> {
        let view = self.session.view(window).expect("its view");
        view.message().cloned()
    }

    /// The lines of the timing log named `name`.
    fn lines(&self, name: &str) -> Vec<Value> {
        (self.session.timing().events().iter())
            .filter(|event| event.name == name)
            .map(|event| {
                let mut line = String::new();
                event.write(&mut line);
                serde_json::from_str(&line).expect("a line of the log")
            })
            .collect()
    }
}

/// What the one question asked for leads to.
fn leave_of(requests: Vec<WindowRequest>) -> Option<Invocation> {
    let mut asked = requests.into_iter().filter_map(|request| match request {
        WindowRequest::Leave { then, .. } => Some(then),
        _ => None,
    });
    let then = asked.next();
    assert_eq!(asked.next(), None, "one question");
    then
}

/// A move of the pointer over the surface.
fn moved() -> PointerEvent {
    PointerEvent {
        kind: PointerKind::Move,
        button: None,
        mods: Mods::NONE,
        surface: SurfacePoint { x: 1.0, y: 1.0 },
        page: None,
    }
}

/// A folder of a test's own, gone with it.
struct Folder(PathBuf);

impl Folder {
    /// The folder's path, nothing there: its user makes it.
    fn new(name: &str) -> Folder {
        let name = format!("ifpdf-view-{name}-{}", std::process::id());
        let folder = Folder(std::env::temp_dir().join(name));
        let _ = std::fs::remove_dir_all(&folder.0);
        folder
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A file of a test's own, gone with it.
struct File(PathBuf);

impl Drop for File {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A document of `pages` pages alike, a corner in the four process inks, named by the test.
fn file(name: &str, pages: usize) -> File {
    let name = format!("ifpdf-117-{name}-{}.pdf", std::process::id());
    let path = std::env::temp_dir().join(name);
    let pages = vec![("<< >>".to_string(), b"1 1 1 1 k 0 0 9 9 re f".to_vec()); pages];
    let bytes = ifpdf_view_document::testing::pages_pdf(200.0, 200.0, &pages);
    std::fs::write(&path, bytes).expect("the file is written");
    File(path)
}

/// What the panel shows of `marks`.
fn counted(marks: usize) -> Content {
    Content::Label(Text::Message {
        key: TextKey::message("tally-counted"),
        args: vec![("marks", marks.to_string())],
    })
}

/// A panel in Rust, which no own part may register.
struct Loose;

impl Panel for Loose {
    fn spec(&self) -> PanelSpec {
        PanelSpec::side("tally.loose")
    }

    fn content(&self, _: &PanelView<'_>) -> Content {
        counted(0)
    }
}

/// what an own part registers acts with the state it shares with its guest:
/// its command counts and the guest's panel shows it, its tool is offered and taken away by its
/// gate, its command's color stands in the picker.
#[test]
fn an_own_part_acts_with_the_state_of_its_guest() {
    let book = Shared::default();
    let own = Arc::clone(&book);
    let r = register(
        &[],
        "tally",
        &book,
        Box::new(move |r| {
            r.command(Add("tally.add", own.clone()))?;
            r.pick(
                "tally.add",
                Arc::new(|_, run| {
                    let title = Text::Key(TextKey::message("tally-name"));
                    Some(MarkPick::new(title, MarkColor::new([1, 2, 3]), run))
                }),
            )?;
            r.tool(Box::new(move || Box::new(Mark("tally.mark", own.clone()))))
        }),
    );
    let mut bench = bench(r.expect("the module registers"));
    assert_eq!(bench.sheet(), counted(0));
    bench.run("tally.add", json!({})).expect("its command");
    assert_eq!(bench.sheet(), counted(1));

    let pick = |bench: &mut Bench| bench.run("tool.pick", json!({ "id": "tally.mark" }));
    let refused = pick(&mut bench).expect_err("its gate is closed");
    assert_eq!(refused.code, "tool.unavailable");
    open(&book).offered = true;
    pick(&mut bench).expect("its gate is open");
    open(&book).offered = false;
    bench.poll();
    assert_eq!(bench.session.tool(bench.window), Some(HAND));

    let run = Invocation::bare("tally.add");
    let shown = bench.session.mark_pick(&run).expect("its color");
    assert_eq!(shown.color, MarkColor::new([1, 2, 3]));
}

/// The declaration of an extension `id` whose guest has the tool `tool`.
fn with_tool(id: &str, tool: &str) -> wire::Declaration {
    wire::Declaration {
        tools: vec![wire::ToolDecl {
            id: tool.to_string(),
            ..Default::default()
        }],
        ..declaration(id)
    }
}

/// an own part says when a tool its guest declares can be taken, as a factory's tool says
/// it. Closed, the tool is offered dimmed and `tool.pick` refuses it; open by the state of the
/// extension, it is taken; closed again, it gives way to the Hand. A panic of the gate stops the
/// extension, and the gate is closed for good, not asked again.
#[test]
fn a_declared_tool_is_taken_by_its_gate() {
    let book = Shared::default();
    let own = Arc::clone(&book);
    let own: OwnPart = Box::new(move |r| {
        let gate: ToolGate = Arc::new(move |_, _| enter(&own, "tool.gate").offered);
        r.gate("tally.mark", gate)
    });
    let r = register_as(&[], with_tool("tally", "tally.mark"), &book, own);
    let mut bench = bench(r.expect("the module registers"));
    let window = bench.window;
    let pick = |bench: &mut Bench| {
        let picked = bench.run("tool.pick", json!({ "id": "tally.mark" }));
        picked.map(drop).map_err(|error| error.code)
    };
    assert!(!bench.session.tool_available(window, "tally.mark"));
    assert_eq!(pick(&mut bench), Err("tool.unavailable"));
    for fault in [None, Some("tool.gate")] {
        open(&book).offered = true;
        assert!(bench.session.tool_available(window, "tally.mark"));
        assert_eq!(pick(&mut bench), Ok(()));
        bench.poll();
        assert_eq!(bench.session.tool(window), Some("tally.mark"), "it stays");
        assert_eq!(bench.message(window), None);
        open(&book).offered = fault.is_some();
        open(&book).fault = fault;
        bench.poll();
        assert_eq!(bench.session.tool(window), Some(HAND), "{fault:?}");
    }
    bench.poll();
    let told = bench.message(window).expect("the window says it");
    assert_eq!(told.code, "extension.stopped");
    open(&book).called();
    assert!(!bench.session.tool_available(window, "tally.mark"));
    assert_eq!(open(&book).called(), [""; 0]);
}

/// a gate is given to a tool of the extension's own guest alone: refused, by the name of
/// the tool, for one nobody has, for one of View's guest and of another module's, for one its own
/// part registers by a factory, and for its own guest's from outside of its own part.
#[test]
fn a_gate_is_of_a_tool_its_own_guest_declares() {
    let open_gate = || -> ToolGate { Arc::new(|_, _| true) };
    let registered = |of: &'static str| {
        let book = Shared::default();
        let mut r = Registrar::new();
        r.add(&ViewWithout(&[])).expect("View registers");
        let mut beside = with_tool("second", "second.mark");
        beside.texts[0].ftl = "second-name = Second\n".to_string();
        beside.about.name = "second-name".to_string();
        beside.about.about = "second-name".to_string();
        beside.panels.clear();
        for (declaration, own) in [
            (beside, None),
            (with_tool("tally", "tally.mark"), Some(Arc::clone(&book))),
        ] {
            let guest = Arc::clone(&book);
            let make = move || -> Box<dyn wire::Guest> {
                Box::new(Sheet(declaration.clone(), Arc::clone(&guest)))
            };
            let own: OwnPart = Box::new(move |r| {
                let Some(own) = own else { return Ok(()) };
                r.tool(Box::new(move || Box::new(Mark("tally.own", own.clone()))))?;
                r.gate(of, open_gate())
            });
            r.guest_module_with(Arc::new(make), own)?;
        }
        Ok(r)
    };
    let refused = |error: Error, of: &str, source: &str| {
        assert_eq!(error.code, "tool.gate", "{of}");
        assert_eq!(error.get("id"), Some(of));
        assert_eq!(error.get("source"), Some(source), "{of}");
    };
    for of in ["tally.none", "view.tape", "second.mark", "tally.own"] {
        refused(registered(of).err().expect("refused"), of, "tally");
    }
    let mut r = registered("tally.mark").expect("its own guest's");
    let outside = r.gate("tally.mark", open_gate()).expect_err("outside");
    refused(outside, "tally.mark", "application");
}

/// an own part that registers what it may not refuses the start, each by its code and the
/// name of what is wrong. The title of View's is allowed to the extension in the place of the one
/// left out alone.
#[test]
fn an_own_part_registers_what_it_may_alone() {
    let refused = |id: &'static str, own: fn(&mut Registrar, Shared) -> Result<(), Error>| {
        let book = Shared::default();
        let shared = Arc::clone(&book);
        let own = Box::new(move |r: &mut Registrar| own(r, shared));
        let error = register(&["view.meter"], id, &book, own).err()?;
        let reason = error.get("reason").unwrap_or_default().to_string();
        assert_eq!(
            (error.code, error.get("id")),
            ("extension.failed", Some(id))
        );
        Some(reason)
    };
    let of_view = |r: &mut Registrar, book| r.command(Add("meter.clear", book));
    let titled = refused("tally", of_view).expect("a title only View's tables have");
    assert!(titled.contains("command-meter-clear"), "{titled}");
    assert_eq!(refused("view.meter", of_view), None, "in its place");

    let nameless = refused("tally", |r, book| {
        r.tool(Box::new(move || {
            Box::new(Mark("tally.nameless", book.clone()))
        }))
    });
    let nameless = nameless.expect("a tool with no title");
    assert!(nameless.contains("tool-tally-nameless"), "{nameless}");

    let panel = refused("tally", |r, _| r.panel(Box::new(Loose)));
    let panel = panel.expect("a panel beside the declaration");
    assert!(panel.contains("a panel"), "{panel}");

    // The command of a panel's own window is looked for once the own part has run.
    let mut windowed = declaration("tally");
    windowed.panels[0].window = Some(wire::OwnWindow {
        command: "tally.open".to_string(),
    });
    let book = Shared::default();
    let own = Arc::clone(&book);
    let own: OwnPart = Box::new(move |r| r.command(Add("tally.add", own)));
    let error = register_as(&[], windowed, &book, own).err();
    let error = error.expect("a window opened by no command of its own");
    assert_eq!(error.code, "extension.failed");
    let reason = error.get("reason").unwrap_or_default();
    assert!(reason.contains("tally.open"), "{reason}");

    let panicked = refused("tally", |_, _| panic!("the ink is dry"));
    assert_eq!(panicked.as_deref(), Some("the ink is dry"));

    let program = refused("tally", |r, book| {
        r.program_attendant("watch", Box::new(Watch(book)))
    });
    let program = program.expect("an attendant of the program");
    assert!(program.contains("of the program"), "{program}");
}

/// one attendant an own part, and one an id: a second is refused, as are an attendant outside
/// an own part, one of the program under an extension's id or out of the form of one, and an
/// extension under the id of such an attendant.
#[test]
fn an_attendant_has_an_id_of_its_own() {
    let book = Shared::default();
    let watch = || Box::new(Watch(Shared::default()));
    let names = |error: Error| {
        let of = |arg: &str| error.get(arg).unwrap_or_default().to_string();
        (error.code, of("point"), of("name"), of("id"))
    };
    let taken = |point: &str, name: &str| {
        let none = String::new();
        ("point.taken", point.to_string(), name.to_string(), none)
    };
    let failed = |id: &str| {
        let none = String::new;
        ("extension.failed", none(), none(), id.to_string())
    };
    let twice: OwnPart = Box::new(move |r| {
        r.attendant(watch())?;
        r.attendant(watch())
    });
    let error = register(&[], "tally", &book, twice).err();
    assert_eq!(names(error.expect("a second")), taken("attendant", "tally"));

    let mut r = attended(&book);
    let error = r.attendant(watch()).expect_err("outside of an own part");
    assert_eq!(error.code, "extension.failed");
    let mut program = |id| r.program_attendant(id, watch()).map_err(names);
    assert_eq!(program("tally"), Err(taken("attendant", "tally")));
    assert_eq!(program("A Watch"), Err(failed("A Watch")));
    assert_eq!(program("watch"), Ok(()));
    assert_eq!(program("watch"), Err(taken("attendant", "watch")));

    let guest = move || Box::new(Sheet(declaration("watch"), Shared::default())) as Box<_>;
    let error = r.guest_module(Arc::new(guest)).expect_err("its id");
    assert_eq!(names(error), taken("extension", "watch"));
}

/// an attendant is told what happened in each window, once, so its extension keeps a state by
/// document: a count in one window is not the other's. A file opened in place comes with the one
/// before it, which is gone after; a failed opening is no news; a window closed brings a poll by
/// itself.
#[test]
fn the_news_are_told_once_and_the_state_goes_by_document() {
    let book = Shared::default();
    let mut bench = bench(attended(&book));
    let first = bench.window;
    let second = bench.session.open_window();
    bench.session.set_area(second, 200.0, 200.0, 1.0);
    let one = bench.open(first, &file("one", 2));
    let two = bench.open(second, &file("two", 1));
    let opened = |window, document, before| News::Opened {
        window,
        document,
        before,
        again: false,
    };
    let expected = [
        News::On,
        opened(first, one, None),
        opened(second, two, None),
    ];
    assert_eq!(open(&book).told_opening(), expected);
    (bench.run_in(second, "tally.add", json!({}))).expect("its command");
    assert_eq!(bench.sheet_in(second), counted(1));
    assert_eq!(bench.sheet_in(first), counted(0), "the other document's");

    let path = {
        let file = file("three", 2);
        let three = bench.open(first, &file);
        let closed = News::Closed {
            window: first,
            document: one,
        };
        let expected = [opened(first, three, Some(one)), closed];
        assert_eq!(open(&book).told_opening(), expected);
        assert!(bench.session.document(one).is_none());
        let document = bench.session.document(three).expect("it is shown");
        assert_eq!(document.page_count(), 2);
        assert_eq!(bench.session.document_path(three), Some(file.0.as_path()));
        file.0.clone()
    };
    let gone = json!({ "path": path.to_str().expect("a path of Unicode") });
    bench.run("file.open", gone).expect("it begins");
    bench.session.settle(&bench.jobs);
    assert!(bench.message(first).is_some(), "it failed");
    assert_eq!(open(&book).told(), []);

    let ink = json!({ "ink": "Cyan", "on": false });
    let changes = [
        ("view.page.next", json!({}), News::Page { window: first }),
        (
            "view.zoom.set",
            json!({ "scale": 3.0 }),
            News::Zoom { window: first },
        ),
        ("ink.visible", ink, News::Inks { window: first }),
        ("view.draw.stop", json!({}), News::Stopped { window: first }),
    ];
    for (command, settings, news) in changes {
        bench.run(command, settings).expect(command);
        assert!(bench.due(), "{command}: a poll follows at once");
        bench.poll();
        assert_eq!(open(&book).told(), [news], "{command}");
        bench.poll();
        assert_eq!(open(&book).told(), [], "{command}: told once");
    }
    for _ in 0..2 {
        bench.session.attendants_focus(first);
        bench.poll();
        let focused = News::Focused { window: first };
        assert_eq!(open(&book).told(), [focused], "at each gain");
    }

    open(&book).turn.held = 4096;
    for told in [vec![News::Pressure(Pressure::Warning)], Vec::new()] {
        bench.session.on_pressure(Pressure::Warning);
        bench.poll();
        assert_eq!(open(&book).told(), told);
    }
    let held = bench.lines("held");
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(
        (&held[0]["ext"], &held[0]["bytes"]),
        (&json!("tally"), &json!(4096))
    );

    bench.session.settle(&bench.jobs);
    assert!(!bench.due());
    bench.session.attendants_focus(second);
    assert!(bench.session.close_window(second));
    assert!(bench.due(), "a poll follows at once");
    bench.poll();
    let closed = [
        News::Closed {
            window: second,
            document: two,
        },
        News::WindowClosed { window: second },
    ];
    assert_eq!(open(&book).told(), closed);
}

/// the other area of the page is the document made again: an
/// attendant is told what came in its place, and that the old one is closed.
#[test]
fn the_area_shown_is_told_as_the_document_again() {
    let book = Shared::default();
    let mut bench = bench(attended(&book));
    let window = bench.window;
    let boxes = "/MediaBox [0 0 200 200] /CropBox [20 20 180 180]".to_string();
    let page = (
        boxes,
        "<< >>".to_string(),
        b"0 0 0 1 k 0 0 9 9 re f".to_vec(),
    );
    let cropped = file("cropped", 1);
    let bytes = ifpdf_view_document::testing::boxed_pages_pdf(&[page]);
    std::fs::write(&cropped.0, bytes).expect("the file is written");
    let mut before = bench.open(window, &cropped);
    open(&book).told();
    for on in [true, false] {
        let shown = json!({ "shown": on });
        bench.run("view.media", shown).expect("it runs");
        bench.session.settle(&bench.jobs);
        let document = bench.session.view(window).and_then(|view| view.document());
        let document = document.expect("a document");
        assert_ne!(document, before);
        let opened = News::Opened {
            window,
            document,
            before: Some(before),
            again: true,
        };
        let closed = News::Closed {
            window,
            document: before,
        };
        assert_eq!(open(&book).told_opening(), [opened, closed], "{on}");
        before = document;
    }
}

/// an attendant with nothing to do leaves the loop asleep; one with a time is waked then, and a
/// time that has passed makes no busy loop. Its waker is the pool's.
#[test]
fn an_attendant_with_nothing_to_do_lets_the_loop_sleep() {
    let book = Shared::default();
    let mut bench = bench(attended(&book));
    let waked = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&waked);
    let wake: Wake = Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    });
    bench.jobs = Jobs::new(4, Some(wake));
    bench.open(bench.window, &file("asleep", 1));
    assert_eq!(bench.session.wake_at(), None);
    assert!(!bench.session.busy());
    let turns = open(&book).turns;
    bench.poll();
    assert_eq!(open(&book).turns, turns + 1, "a turn a poll");

    let hour = Instant::now() + Duration::from_secs(3600);
    open(&book).turn.wake_at = Some(hour);
    bench.poll();
    assert_eq!(bench.session.wake_at(), Some(hour));
    let before = Instant::now();
    open(&book).turn.wake_at = before.checked_sub(Duration::from_millis(1));
    bench.poll();
    let at = bench.session.wake_at().expect("its next turn");
    assert!(at >= before + Duration::from_millis(10));

    open(&book).turn = Turn {
        busy: true,
        ..Turn::default()
    };
    bench.poll();
    assert!(bench.session.busy(), "it says so");
    let waker = open(&book).waker.take().expect("its waker");
    let before = waked.load(Ordering::SeqCst);
    std::thread::spawn(move || waker())
        .join()
        .expect("it wakes");
    assert_eq!(waked.load(Ordering::SeqCst), before + 1);
}

/// a panic in a call of an extension with an own part ends that extension alone. The page
/// turns, another module's attendant has its turn and its command answers; nothing of the first is
/// called again, though its state is poisoned; its job is stopped, its command refuses with the
/// reason, the Hand is in hand; the window says so once; the timing log has one line, with the call
/// and without what the panic said.
#[test]
fn a_panic_stops_its_own_extension_alone() {
    for fault in [
        "tool.pointer",
        "tool.overlay",
        "command.run",
        "guest.panel",
        "attendant.news",
        "attendant.ended",
        "attendant.turn",
    ] {
        let (book, other) = (Shared::default(), Shared::default());
        let own = Arc::clone(&book);
        let r = register(
            &[],
            "tally",
            &book,
            Box::new(move |r| {
                r.command(Add("tally.add", own.clone()))?;
                r.attendant(Box::new(Watch(own.clone())))?;
                r.tool(Box::new(move || Box::new(Mark("tally.mark", own.clone()))))
            }),
        );
        let mut r = r.expect("the module registers");
        second(&mut r, &other);
        let mut bench = bench(r);
        bench.open(bench.window, &file(&fault.replace('.', "-"), 2));
        open(&book).offered = true;
        bench
            .run("tool.pick", json!({ "id": "tally.mark" }))
            .expect("its tool");
        let mut tool = bench.r.make_tool("tally.mark").expect("its tool");
        bench.session.settle(&bench.jobs);
        assert_eq!(bench.session.wake_at(), None, "{fault}: at rest");
        let of = JobOf::Window(bench.window);
        let ends = bench.start(&book, ("ends", of, JobWhen::Beside), counts);
        let goes = bench.start(&book, ("goes", of, JobWhen::Beside), counts);
        ends.reached();
        goes.reached();

        // Every way the extension is called but the turn of its attendant.
        let mut call_all = |bench: &mut Bench| {
            let (session, window) = (&bench.session, bench.window);
            let reply = tool.pointer(&mut ToolContext::new(session, window), &moved());
            tool.overlay(&ToolView::new(session, window), &mut Overlay::default());
            let sheet = bench.sheet();
            (reply, sheet, bench.run("tally.add", json!({})))
        };
        let turns = open(&other).turns;
        open(&book).fault = Some(fault);
        if fault == "attendant.ended" {
            bench.finish(&ends);
            assert!(bench.session.busy());
        } else if fault.starts_with("attendant") {
            bench.session.attendants_focus(bench.window);
            assert!(bench.due(), "{fault}: a poll follows at once");
        } else {
            let (.., ran) = call_all(&mut bench);
            assert_eq!(ran.expect_err("stopped").code, "extension.stopped");
            assert_eq!(open(&book).calls.last(), Some(&fault));
            assert!(bench.due(), "{fault}: a poll follows at once");
        }

        assert!(bench.poll(), "{fault}: shown anew");
        assert_eq!(open(&book).calls.last(), Some(&fault));
        assert!(open(&other).turns > turns, "{fault}: the second's turn");
        let calls = open(&book).calls.len();
        assert!(goes.stopped(), "{fault}: its job is stopped");
        ends.open();
        goes.open();
        assert_eq!(bench.session.tool(bench.window), Some(HAND), "{fault}");
        let told = bench.message(bench.window).expect("the window says it");
        assert_eq!(
            (told.code, told.get("id"), told.get("reason")),
            ("extension.stopped", Some("tally"), Some(SECRET))
        );
        let another = Error::new("command.window").arg("id", "second.add");
        bench.session.refuse(bench.window, another.clone());

        bench.run("view.page.next", json!({})).expect("it turns");
        bench.session.settle(&bench.jobs);
        let view = bench.session.view(bench.window).expect("its view");
        assert_eq!(view.page(), 2, "{fault}");
        bench
            .run("second.add", json!({}))
            .expect("the second answers");
        assert_eq!(open(&other).marks.values().sum::<usize>(), 1, "{fault}");
        let (reply, sheet, ran) = call_all(&mut bench);
        assert!(matches!(reply, Reply::Run(run) if run.settings["id"] == HAND));
        let empty = |sheet| (0..9).all(|marks| counted(marks) != sheet);
        assert!(empty(sheet), "{fault}: its panel is empty");
        let refused = ran.expect_err("stopped");
        assert_eq!(refused.code, "extension.stopped", "{fault}");
        bench.poll();
        assert_eq!(open(&book).calls.len(), calls, "{fault}: called again");
        assert_eq!(bench.message(bench.window), Some(another), "{fault}: once");
        assert_eq!(bench.session.wake_at(), None, "{fault}: at rest again");

        let lines = bench.lines("extension");
        assert_eq!(lines.len(), 1, "{fault}: one line");
        assert_eq!(
            (&lines[0]["ext"], &lines[0]["call"]),
            (&json!("tally"), &json!(fault))
        );
        assert!(!lines[0].to_string().contains(SECRET), "{lines:?}");
    }
}

/// An attendant of the program: a thread of its own finds which extension cannot be used, and the
/// state it keeps answers for it.
struct Finder {
    watch: Watch,
    /// What the thread waits for, taken by it.
    gate: Option<Receiver<()>>,
    found: Option<Receiver<&'static str>>,
}

impl Attendant for Finder {
    fn news(&mut self, cx: &mut Attending<'_>, news: News) {
        if let (News::On, Some(gate)) = (news, self.gate.take()) {
            let ((found, comes), waker) = (channel(), cx.waker());
            self.found = Some(comes);
            std::thread::spawn(move || {
                gate.recv().expect("the test opens it");
                found.send("tally").expect("it is waited for");
                waker();
            });
        }
        self.watch.news(cx, news);
    }

    fn turn(&mut self, cx: &mut Attending<'_>) -> Turn {
        let mut turn = self.watch.turn(cx);
        if let Some(held) = self.found.as_ref().and_then(|found| found.try_recv().ok()) {
            self.found = None;
            open(&self.watch.0).held.push(held);
            turn.changed = true;
        }
        turn.busy = self.found.is_some();
        turn
    }
}

/// What answers for the extensions from the state of [`Finder`], and panics once that is poisoned.
struct Found(Shared);

impl Availability for Found {
    fn unavailable(&self, id: &str) -> Option<Unavailable> {
        let held = self.0.lock().expect("its state").held.contains(&id);
        held.then(|| Unavailable {
            reason: Text::Plain("counted out".to_string()),
            more: None,
            action: None,
        })
    }

    fn absent(&self) -> Vec<AbsentRow> {
        Vec::new()
    }

    fn revision(&self) -> u64 {
        self.0.lock().expect("its state").held.len() as u64
    }
}

/// an attendant of the program stands beside no extension: it has no row and no switch. What
/// it finds is in effect at the end of the poll of the turn that says so; the commands it asks for
/// run without a shell; a panic of it leaves the answers as they were and every extension at work.
#[test]
fn an_attendant_of_the_program_stands_alone() {
    let (book, tally, other) = (Shared::default(), Shared::default(), Shared::default());
    let (gate, waits) = channel();
    let mut r = attended(&tally);
    second(&mut r, &other);
    let finder = Finder {
        watch: Watch(Arc::clone(&book)),
        gate: Some(waits),
        found: None,
    };
    r.program_attendant("watch", Box::new(finder))
        .expect("an id of its own");
    r.availability(Arc::new(Found(Arc::clone(&book))))
        .expect("the first");
    let mut bench = bench(r);
    let tab = (bench.session).settings_content(SettingsTab::Extensions, None);
    let tab = format!("{tab:?}");
    assert!(tab.contains("tally") && !tab.contains("watch"), "{tab}");
    bench.poll();
    assert!(bench.session.busy(), "its thread goes on");
    bench.run("tally.add", json!({})).expect("not held yet");

    while bench.waked.try_recv().is_ok() {}
    gate.send(()).expect("its thread waits");
    let waked = bench.waked.recv_timeout(HANG);
    waked.expect("its thread wakes the loop");
    assert!(bench.poll(), "it changed");
    let refused = bench.run("tally.add", json!({})).expect_err("held");
    assert_eq!(refused.code, "extension.unavailable");
    bench.run("second.add", json!({})).expect("not held");

    let window = bench.window;
    bench.open(window, &file("alone", 2));
    let run = |id: &str, settings| Invocation {
        id: id.to_string(),
        settings,
    };
    open(&book).asks = vec![
        WindowRequest::Run {
            window: Some(window),
            run: run("view.page.next", json!({})),
        },
        WindowRequest::Run {
            window: None,
            run: run("app.extension", json!({ "id": "second", "on": false })),
        },
    ];
    loop {
        bench.session.settle(&bench.jobs);
        let mut cx = RunContext::new(&mut bench.session, None, &bench.jobs);
        if !bench.r.registry().run_asked(&mut cx) {
            break;
        }
    }
    let view = bench.session.view(window).expect("its view");
    assert_eq!(view.page(), 2, "run in the window");
    assert!(!bench.session.extension_on("second"), "run in none");
    let switched = |news: &News| matches!(news, News::On | News::Off);
    let told: Vec<_> = open(&book).told().into_iter().filter(switched).collect();
    assert_eq!(told, [News::On], "it has no switch");
    assert_eq!(open(&other).news.last(), Some(&News::Off));

    let on = json!({ "id": "second", "on": true });
    bench.run("app.extension", on).expect("on again");
    open(&book).fault = Some("attendant.turn");
    for _ in 0..2 {
        bench.poll();
        let refused = bench.run("tally.add", json!({})).expect_err("held still");
        assert_eq!(refused.code, "extension.unavailable");
        bench.run("second.add", json!({})).expect("at work");
    }
    let told = bench.message(window).expect("the window says it");
    assert_eq!(
        (told.code, told.get("id")),
        ("attendant.stopped", Some("watch"))
    );
    let lines = bench.lines("extension");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0]["ext"], "watch");
}

/// the end of a job is told once, before the turn of the same poll, so the panel shows what it
/// counted; its times are in the timing log. What stops with a document, a window or the drawing
/// ends before the news of that, though its value had come. A panic ends its own job alone.
#[test]
fn a_job_ends_once_and_before_the_news_of_what_stopped_it() {
    let book = Shared::default();
    let mut bench = bench(attended(&book));
    let window = bench.window;
    let document = bench.open(window, &file("jobs", 2));
    let count = ("count", JobOf::Document(document), JobWhen::Beside);
    let gate = bench.start(&book, count, counts);
    gate.reached();
    assert!(bench.session.busy());
    bench.finish(&gate);
    open(&book).called();
    bench.poll();
    let calls = open(&book).called();
    assert_eq!(calls, ["attendant.ended", "attendant.turn"]);
    assert_eq!(open(&book).ended(), [(0, End::Counted(7))]);
    assert_eq!(bench.sheet(), counted(7));
    let of_count = |line: &Value| line["kind"] == "tally.count";
    let job: Vec<_> = bench.lines("job").into_iter().filter(of_count).collect();
    let end: Vec<_> = (bench.lines("job.end").into_iter())
        .filter(of_count)
        .collect();
    assert_eq!((job.len(), end.len()), (1, 1));
    assert_eq!(end[0]["id"], job[0]["id"]);
    assert_eq!(end[0]["outcome"], "finished");
    assert!(end[0]["queue_ms"].is_number() && end[0]["job_ms"].is_number());

    for finished in [false, true] {
        let window = bench.session.open_window();
        bench.session.set_area(window, 200.0, 200.0, 1.0);
        let document = bench.open(window, &file("closed", 1));
        let count = ("count", JobOf::Document(document), JobWhen::Beside);
        let gate = bench.start(&book, count, counts);
        gate.reached();
        if finished {
            bench.finish(&gate);
        }
        let at = {
            let mut book = open(&book);
            book.told();
            book.called();
            book.jobs.len() - 1
        };
        bench.session.close_window(window);
        bench.poll();
        let news = "attendant.news";
        let calls = ["attendant.ended", news, news, "attendant.turn"];
        assert_eq!(open(&book).called(), calls, "finished: {finished}");
        assert_eq!(open(&book).ended(), [(at, End::Stopped)]);
        let closed = News::Closed { window, document };
        assert_eq!(open(&book).told(), [closed, News::WindowClosed { window }]);
        if !finished {
            assert!(gate.stopped());
            assert!(bench.session.busy(), "its worker is not free");
            bench.finish(&gate);
        }
        bench.poll();
        assert!(!bench.session.busy());
        assert_eq!(open(&book).ended(), [], "once");
    }

    let of = [JobOf::Window(window), JobOf::Document(document)];
    let gates = of.map(|of| bench.start(&book, ("count", of, JobWhen::Beside), counts));
    gates.iter().for_each(Gate::reached);
    open(&book).called();
    bench.run("view.draw.stop", json!({})).expect("it stops");
    bench.poll();
    let ended = "attendant.ended";
    let calls = [ended, ended, "attendant.news", "attendant.turn"];
    assert_eq!(open(&book).called(), calls);
    let ends = [(3, End::Stopped), (4, End::Stopped)];
    assert_eq!(open(&book).ended(), ends);
    assert_eq!(open(&book).told(), [News::Stopped { window }]);
    gates.iter().for_each(Gate::open);
    bench.session.settle(&bench.jobs);

    let ends: [fn() -> JobResult; 2] = [|| panic!("the ink is dry"), counts];
    for end in ends {
        bench.start(&book, count, end).open();
        bench.session.settle(&bench.jobs);
    }
    let ends = [(5, End::Panicked), (6, End::Counted(7))];
    assert_eq!(open(&book).ended(), ends);
}

/// a job that fails while another file opens in its window is told as a refusal is, by the
/// window's message and a line of its code, and the opening goes on: its lines are in the log of the
/// document it opens, not in the application's.
#[test]
fn a_failure_leaves_an_opening_its_own_lines() {
    let book = Shared::default();
    let mut r = attended(&book);
    let describe = Gate::default();
    let next = slow(&mut r, "opens", &describe, &Gate::opened());
    // Before the bench, so gone after it.
    let folder = Folder::new("attendant-logs");
    let mut bench = bench(r);
    let logs = folder.0.clone();
    bench.session.set_log_folder(Some(logs.clone()));
    let window = bench.window;
    let document = bench.open(window, &file("fails", 1));
    let gate = bench.start(
        &book,
        ("count", JobOf::Document(document), JobWhen::Beside),
        || {
            let error = Error::new("command.window").arg("id", "tally.add");
            Err(JobError::Failed(error))
        },
    );
    gate.reached();
    let path = json!({ "path": next.0.to_str().expect("a path of Unicode") });
    bench.run("file.open", path).expect("it begins");
    bench.poll();
    describe.reached();
    bench.finish(&gate);
    bench.poll();
    let ends = [(0, End::Failed("command.window"))];
    assert_eq!(open(&book).ended(), ends);
    let view = bench.session.view(window).expect("its view");
    assert!(view.opening(), "the opening goes on");
    let told = bench.message(window).expect("the window says it");
    assert_eq!(told.code, "command.window");
    let line = bench.lines("document").pop().expect("its line");
    assert_eq!(line["code"], "command.window");
    assert_eq!(line.get("a"), None, "not the opening's action");

    describe.open();
    bench.session.settle(&bench.jobs);
    let view = bench.session.view(window).expect("its view");
    let shown = view.document().expect("it opened");
    let hash = bench.session.document(shown).expect("shown").file_hash();
    let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    assert!(bench.session.timing_mut().sync_disk(HANG));
    let logged = |of: &dyn Fn(&str) -> bool| -> Vec<Value> {
        let files = std::fs::read_dir(&logs).expect("the logs");
        (files.map(|file| file.expect("a log").path()))
            // Not a log's lock beside it, which Windows lets nobody read while it is held.
            .filter(|path| path.extension().is_some_and(|kind| kind == "jsonl"))
            .filter(|path| {
                of(path
                    .file_stem()
                    .and_then(|name| name.to_str())
                    .unwrap_or(""))
            })
            .flat_map(|path| {
                let text = std::fs::read_to_string(path).expect("a log");
                let lines = text.lines().map(serde_json::from_str);
                lines.collect::<Result<Vec<_>, _>>().expect("its lines")
            })
            .collect()
    };
    let opens = |line: &Value| line["event"] == "job.end" && line["kind"] == "opening";
    let own = logged(&|name| !name.is_empty() && hash.starts_with(name));
    assert_eq!(own.iter().filter(|line| opens(line)).count(), 1);
    let failed = |line: &Value| line["event"] == "document" && line["code"] == "command.window";
    assert!(!own.iter().any(failed));
    let application = logged(&|name| name == "application");
    assert!(application.iter().any(failed));
}

/// An attendant that asks at each turn which of [`ASKED`] are stopped.
struct Asks(Arc<Mutex<Vec<bool>>>);

const ASKED: [&str; 4] = ["tally", "second", "third", "view.tape"];

impl Attendant for Asks {
    fn turn(&mut self, cx: &mut Attending<'_>) -> Turn {
        let stopped = ASKED.map(|id| cx.session().extension_stopped(id));
        *self.0.lock().expect("whole") = stopped.to_vec();
        Turn::default()
    }
}

/// whoever asks the session, an attendant in its turn too, hears of an extension with an
/// attendant and of a guest alone that each is stopped, once a call of it has panicked and to the end
/// of the session, its switch turned off and on; of the others, one switched off among them, that they
/// are not.
#[test]
fn who_is_stopped_is_heard_by_all() {
    let (book, third) = (Shared::default(), Shared::default());
    let asks = Arc::new(Mutex::new(Vec::new()));
    let mut r = attended(&book);
    let mut beside = declaration("second");
    beside.panels.clear();
    beside.texts[0].ftl = "second-name = Second\n".to_string();
    (beside.about.name, beside.about.about) = ("second-name".into(), "second-name".into());
    let guest = Shared::default();
    let own = Asks(Arc::clone(&asks));
    r.guest_module_with(
        Arc::new(move || Box::new(Sheet(beside.clone(), Arc::clone(&guest)))),
        Box::new(move |r| r.attendant(Box::new(own))),
    )
    .expect("the second registers");
    let mut alone = declaration("third");
    alone.texts[0].ftl = "third-name = Third\npanel-third-sheet = Third\n".to_string();
    (alone.about.name, alone.about.about) = ("third-name".into(), "third-name".into());
    alone.panels[0].id = "third.sheet".to_string();
    alone.panels[0].title = "panel-third-sheet".to_string();
    let guest = Arc::clone(&third);
    r.guest_module(Arc::new(move || {
        Box::new(Sheet(alone.clone(), Arc::clone(&guest)))
    }))
    .expect("the third registers");
    let mut bench = bench(r);
    let heard = |bench: &mut Bench, what: &str| {
        bench.session.attendants_focus(bench.window);
        bench.poll();
        let own = ASKED.map(|id| bench.session.extension_stopped(id));
        let heard = asks.lock().expect("whole").clone();
        assert_eq!(heard, own, "{what}: inside a call and outside of one");
        own
    };
    assert_eq!(heard(&mut bench, "all well"), [false; 4]);
    let turn = |bench: &mut Bench, id: &str, on: bool| {
        let switch = json!({ "id": id, "on": on });
        bench.run("app.extension", switch).expect("it switches");
    };
    turn(&mut bench, "view.tape", false);
    assert!(!bench.session.extension_on("view.tape"));
    assert_eq!(heard(&mut bench, "one switched off"), [false; 4]);

    open(&book).fault = Some("attendant.turn");
    bench.session.attendants_focus(bench.window);
    bench.poll();
    let first = [true, false, false, false];
    assert_eq!(heard(&mut bench, "an attendant's panic"), first);
    assert!(bench.session.extension_on("tally"), "on, though stopped");

    open(&third).fault = Some("guest.panel");
    let panel = bench.r.find_panel("third.sheet").expect("its panel");
    panel.content(&PanelView::new(&bench.session, bench.window));
    assert!(bench.session.extension_stopped("third"), "at once");
    let both = [true, false, true, false];
    assert_eq!(heard(&mut bench, "a guest's panic"), both);

    for on in [false, true] {
        turn(&mut bench, "tally", on);
        turn(&mut bench, "third", on);
        assert_eq!(heard(&mut bench, "switched"), both, "{on}");
    }
}

/// an extension that goes off, by its switch or because it cannot be used, has its jobs stopped
/// and is told their ends and that it is off, and then nothing, asks for no time and keeps nothing
/// busy; on again it is told what changed meanwhile, its state as it was.
#[test]
fn an_extension_off_is_left_alone_until_it_is_on() {
    for held in [false, true] {
        let (book, answers) = (Shared::default(), Shared::default());
        let mut r = attended(&book);
        r.availability(Arc::new(Found(Arc::clone(&answers))))
            .expect("the first");
        let mut bench = bench(r);
        let second = bench.session.open_window();
        bench.session.set_area(second, 200.0, 200.0, 1.0);
        let document = bench.open(bench.window, &file("stays", 1));
        let gone = bench.open(second, &file("goes", 1));
        bench.run("tally.add", json!({})).expect("its command");
        open(&book).turn = Turn {
            busy: true,
            wake_at: Some(Instant::now() + HANG),
            ..Turn::default()
        };
        let count = ("count", JobOf::Document(document), JobWhen::Beside);
        let gate = bench.start(&book, count, counts);
        gate.reached();
        let turn = |bench: &mut Bench, on: bool| {
            if held {
                open(&answers).held = if on { Vec::new() } else { vec!["tally"] };
            } else {
                let switch = json!({ "id": "tally", "on": on });
                bench.run("app.extension", switch).expect("it switches");
            }
        };
        {
            let mut book = open(&book);
            book.told();
            book.called();
            let of = JobOf::Document(document);
            let late = Job::new(|_| counts());
            book.follows = Some(("late", of, JobWhen::Beside, late));
        }
        turn(&mut bench, false);
        bench.poll();
        let calls = open(&book).called();
        assert_eq!(calls, ["attendant.ended", "attendant.news"], "held: {held}");
        assert_eq!(open(&book).ended(), [(0, End::Stopped)]);
        assert_eq!(open(&book).told(), [News::Off]);
        assert!(gate.stopped() && bench.session.busy());
        bench.session.close_window(second);
        for _ in 0..3 {
            bench.poll();
        }
        assert_eq!(bench.session.wake_at(), None, "held: {held}");
        bench.finish(&gate);
        bench.poll();
        assert!(!bench.session.busy(), "held: {held}");
        assert_eq!(open(&book).called(), [""; 0], "held: {held}");
        assert_eq!(open(&book).jobs.len(), 2, "one started as it went off");
        assert!(!bench.given("tally.late"), "held: {held}");

        turn(&mut bench, true);
        bench.poll();
        let closed = News::Closed {
            window: second,
            document: gone,
        };
        let expected = [News::On, closed, News::WindowClosed { window: second }];
        assert_eq!(open(&book).told(), expected, "held: {held}");
        assert_eq!(bench.sheet(), counted(1));
    }
}

/// a start of the program with a parameter is told once to a module's attendant and to
/// the program's: after `On` and before the news of its file, and with no file by a poll it causes
/// itself. An attendant that is off then is not told, nor once it is on again.
#[test]
fn a_start_is_told_once_and_before_its_files() {
    let (book, tally) = (Shared::default(), Shared::default());
    let mut r = attended(&tally);
    r.program_attendant("watch", Box::new(Watch(Arc::clone(&book))))
        .expect("an id of its own");
    let mut bench = bench(r);
    let start = |job: &str, files: &[&File], window| {
        let values = Values::new(vec![("job".to_string(), job.to_string())]);
        let files = files.iter().map(|file| file.0.clone()).collect();
        Start::new(values, files, window)
    };
    let job = |job: &str| Some(job.to_string());

    let (window, first) = (bench.window, file("started", 1));
    let path = json!({ "path": first.0.to_str().expect("a path of Unicode") });
    bench.run("file.open", path).expect("it opens");
    (bench.session).started(start("17", &[&first], Some(window)));
    bench.session.settle(&bench.jobs);
    for book in [&book, &tally] {
        let mut book = open(book);
        assert_eq!(book.begun, [(1, job("17"), 1, Some(window))]);
        let news = book.told_opening();
        assert!(
            matches!(news[..], [News::On, News::Opened { .. }, ..]),
            "{news:?}"
        );
        book.begun.clear();
    }

    assert!(!bench.session.busy() && bench.session.wake_at().is_none());
    bench.session.started(start("", &[], None));
    assert!(
        bench.session.wake_at().is_some(),
        "nothing else asks for a poll"
    );
    bench.session.settle(&bench.jobs);
    for book in [&book, &tally] {
        let starts = std::mem::take(&mut open(book).begun);
        assert_eq!(starts, [(0, job(""), 0, None)]);
    }

    for (on, told) in [(false, 1), (true, 0)] {
        let switch = json!({ "id": "tally", "on": on });
        bench.run("app.extension", switch).expect("it switches");
        bench.session.settle(&bench.jobs);
        if !on {
            bench.session.started(start("18", &[], None));
            bench.session.settle(&bench.jobs);
        }
        assert_eq!(open(&book).begun.len(), told, "the program's own");
        open(&book).begun.clear();
        assert_eq!(open(&tally).begun.len(), 0, "off, on: {on}");
    }

    // Before the news of the very same poll: a window's end is one, with no job to wait for.
    for book in [&book, &tally] {
        open(book).told();
    }
    assert!(bench.session.close_window(window));
    bench.session.started(start("19", &[], None));
    bench.session.settle(&bench.jobs);
    for book in [&book, &tally] {
        let mut book = open(book);
        assert_eq!(book.begun, [(0, job("19"), 0, None)]);
        assert!(matches!(book.told()[..], [News::Closed { .. }, ..]));
    }
}

/// a command of an own part holds two files and asks in the same run what a save to
/// them is refused with, its shared state locked all along: `save.open` for both, a third is free.
/// Catches a list asked of the extension, a deadlock, or one that comes only at the next poll.
#[test]
fn a_command_holds_its_files_with_its_state_locked() {
    let book = Shared::default();
    let files = ["held-cad", "held-view", "held-not"].map(|name| file(name, 1));
    let paths = files.iter().map(|file| file.0.clone()).collect();
    let own = Arc::clone(&book);
    let own: OwnPart = Box::new(move |r| r.command(Save(paths, own)));
    let mut bench = bench(register(&[], "tally", &book, own).expect("the module registers"));
    bench.open(bench.window, &file("held", 1));
    bench.run("tally.save", json!({})).expect("it runs");
    let refused = Err("save.open");
    assert_eq!(open(&book).saves, [refused, refused, Ok(())]);
}

/// the files an attendant holds, from the call that names them until their document
/// closes: a job's file as it starts, with an image at its end; each list the whole of one extension
/// for one document, so a shorter one frees the image alone; switched off and stopped they are held
/// still. Catches an append in the place of a replacement, one list for all, a list that goes with
/// the extension's work, one that outlives its document.
#[test]
fn an_attendants_files_are_held_until_their_document_closes() {
    let (book, others) = (Shared::default(), Shared::default());
    let mut r = attended(&book);
    second(&mut r, &others);
    let mut bench = bench(r);
    let elsewhere = bench.session.open_window();
    bench.session.set_area(elsewhere, 200.0, 200.0, 1.0);
    let document = bench.open(bench.window, &file("holds", 1));
    let another = bench.open(elsewhere, &file("holds-elsewhere", 1));
    let files = ["model", "image", "beside", "far"].map(|name| file(name, 1));
    let [model, image, beside, far] = files.each_ref().map(|file| file.0.clone());
    let held = |bench: &Bench| {
        let open = bench.session.open_files();
        (files.each_ref()).map(|file| open.refuse(&file.0).map_err(|error| error.code))
    };
    let (yes, no) = (Err("save.open"), Ok(()));
    assert_eq!(held(&bench), [no, no, no, no], "nothing is held yet");

    open(&book).holds = vec![(document, vec![model.clone()]), (another, vec![far])];
    open(&others).holds = vec![(document, vec![beside])];
    let read = ("read", JobOf::Document(document), JobWhen::Beside);
    let gate = bench.start(&book, read, counts);
    assert_eq!(held(&bench), [yes, no, yes, yes], "as the job starts");
    open(&book).gains = vec![(document, vec![model.clone(), image])];
    bench.finish(&gate);
    bench.poll();
    assert_eq!(held(&bench), [yes, yes, yes, yes], "at the job's end");
    open(&book).holds = vec![(document, vec![model])];
    bench.poll();
    assert_eq!(held(&bench), [yes, no, yes, yes], "a shorter list");

    for on in [false, true] {
        let switch = json!({ "id": "tally", "on": on });
        bench.run("app.extension", switch).expect("it switches");
        bench.poll();
        assert_eq!(held(&bench), [yes, no, yes, yes], "on: {on}");
    }
    open(&book).fault = Some("attendant.turn");
    bench.poll();
    let refused = bench.run("tally.add", json!({})).expect_err("stopped");
    assert_eq!(refused.code, "extension.stopped");
    assert_eq!(held(&bench), [yes, no, yes, yes], "stopped");
    bench.session.close_window(bench.window);
    assert_eq!(held(&bench), [no, no, no, yes], "its document closed");
}

/// attendants' jobs go behind the drawing: one beside it starts while a page is drawn, one at
/// rest once that is done and the windows rest, the last once the searches are done too, and not
/// under memory pressure. The searches wait for none of them. The search is the trial's.
#[test]
fn attendants_jobs_start_in_their_order() {
    let book = Shared::default();
    let mut r = attended(&book);
    let trial = Trial::open("shop.tiles", "tiles");
    (r.guest_module(Arc::new(trial.maker()))).expect("the trial registers");
    let draw = Gate::default();
    let drawn = slow(&mut r, "draws", &Gate::opened(), &draw);
    let mut bench = bench(r);
    bench.session.set_rest(Duration::ZERO);
    let window = bench.window;
    let of = JobOf::Window(window);
    let path = json!({ "path": drawn.0.to_str().expect("a path of Unicode") });
    bench.run("file.open", path).expect("it begins");
    bench.until(|_| draw.is_reached());
    let beside = bench.start(&book, ("beside", of, JobWhen::Beside), counts);
    let rest = bench.start(&book, ("rest", of, JobWhen::AtRest), counts);
    beside.reached();
    for _ in 0..3 {
        bench.poll();
    }
    assert!(!bench.given("tally.rest"), "the page is drawn first");
    draw.open();
    bench.until(|bench| bench.given("tally.rest"));
    rest.reached();
    let ends = bench.places("job.end", "plates");
    let given = bench.places("job", "tally.rest");
    assert!(!ends.is_empty() && ends.iter().all(|end| *end < given[0]));
    beside.open();
    rest.open();
    bench.session.settle(&bench.jobs);

    bench.open(window, &file("searched", 1));
    let long = Duration::from_secs(3600);
    bench.session.set_rest(long);
    let rest = bench.start(&book, ("rests", of, JobWhen::AtRest), counts);
    assert!(!bench.given("tally.rests"), "the windows do not rest");
    let at = bench.session.wake_at().expect("the rest");
    assert!(at <= Instant::now() + long, "waked for it");
    bench.session.set_rest(Duration::ZERO);
    bench.until(|bench| bench.given("tally.rests"));
    rest.reached();

    let before = bench.places("job", "search").len();
    bench.run("tiles.read", json!({})).expect("it searches");
    let last = bench.start(&book, ("last", of, JobWhen::Last), counts);
    bench.until(|bench| bench.given("tally.last"));
    let given = bench.places("job", "tally.last")[0];
    let (begun, ended) = (
        bench.places("job", "search"),
        bench.places("job.end", "search"),
    );
    assert!(begun.len() > before, "a search ran beside a job at rest");
    assert_eq!(begun.len(), ended.len());
    assert!(ended.iter().all(|end| *end < given), "it was the last");
    assert!(!rest.stopped());
    last.open();
    rest.open();
    bench.session.settle(&bench.jobs);

    bench.session.on_pressure(Pressure::Warning);
    let last = bench.start(&book, ("spared", of, JobWhen::Last), counts);
    for _ in 0..3 {
        bench.poll();
    }
    assert!(!bench.given("tally.spared"), "memory is short");
    bench.session.on_pressure(Pressure::Normal);
    bench.until(|bench| bench.given("tally.spared"));
    last.open();
    bench.session.settle(&bench.jobs);
}

/// the jobs of all attendants hold half of the workers at most: in a pool of two a second one
/// waits for the first, also once that is stopped, until its worker is free.
#[test]
fn attendants_jobs_hold_half_of_the_workers_at_most() {
    let (book, other) = (Shared::default(), Shared::default());
    let mut r = attended(&book);
    second(&mut r, &other);
    let mut bench = bench(r);
    (bench.jobs, bench.waked) = pool(2);
    bench.open(bench.window, &file("half", 1));
    let of = JobOf::Window(bench.window);
    let first = bench.start(&book, ("first", of, JobWhen::Beside), counts);
    first.reached();
    let next = bench.start(&other, ("next", of, JobWhen::Beside), counts);
    assert!(
        !bench.given("second.next"),
        "a place is left to the drawing"
    );
    open(&book).stops.push(0);
    for _ in 0..3 {
        bench.poll();
    }
    assert!(first.stopped());
    assert_eq!(open(&book).ended(), [(0, End::Stopped)]);
    assert!(!bench.given("second.next"), "its worker is not free");
    bench.finish(&first);
    bench.poll();
    assert!(bench.given("second.next"));
    next.open();
    bench.session.settle(&bench.jobs);
    assert_eq!(open(&other).ended(), [(0, End::Counted(7))]);
}

/// a picture's frame waits for no other work, in a pool of two and of one, neither the
/// attendants' nor the session's own, which holds back all their other jobs in a pool of one. A
/// document window draws one at a time, whoever asks, and another window beside it. The stop of
/// the drawing, the close of the window and the switch end the one going on and the one waiting; one
/// that panics ends alone.
#[test]
fn a_pictures_frames_go_beside_all_other_work() {
    for workers in [2, 1] {
        let (book, other) = (Shared::default(), Shared::default());
        let mut r = attended(&book);
        second(&mut r, &other);
        let draw = Gate::default();
        let page = slow(&mut r, "frames", &Gate::opened(), &draw);
        let mut bench = bench(r);
        (bench.jobs, bench.waked) = pool(workers);
        bench.session.set_picture_wake(Some(bench.jobs.waker()));
        let first = bench.window;
        let beside = bench.session.open_window();
        let frame = |window| ("frame", JobOf::Window(window), JobWhen::Picture);

        let of = JobOf::Window(beside);
        let held = bench.start(&book, ("held", of, JobWhen::Beside), counts);
        held.reached();
        let waits = bench.start(&other, ("waits", of, JobWhen::Beside), counts);
        assert!(!bench.given("second.waits"), "the half is held");
        let drawn = bench.start(&book, frame(first), counts);
        drawn.reached();
        let next = bench.start(&other, frame(first), counts);
        let apart = bench.start(&book, frame(beside), counts);
        apart.reached();
        assert!(!next.is_reached(), "{workers}: one at a time in a window");
        assert!(!bench.given("second.waits"), "a frame frees no place");
        bench.finish(&drawn);
        next.reached();
        bench.poll();
        assert_eq!(open(&book).ended(), [(1, End::Counted(7))]);
        // No place of the half was the frames': the one held is still the only one.
        bench.finish(&held);
        bench.poll();
        assert!(bench.given("second.waits"), "the frames count for none");
        bench.finish(&waits);
        bench.poll();
        assert_eq!(open(&book).ended(), [(0, End::Counted(7))]);
        assert_eq!(open(&other).ended(), [(0, End::Counted(7))]);

        // `next` goes on and `queued` waits for it: both end at each of the three stops.
        let queued = bench.start(&other, frame(first), counts);
        bench.run("view.draw.stop", json!({})).expect("it stops");
        bench.poll();
        let ends = [(1, End::Stopped), (2, End::Stopped)];
        assert_eq!(open(&other).ended(), ends, "the stop of the drawing");
        assert!(next.stopped() && !apart.stopped());
        next.open();
        let shut = bench.start(&other, frame(first), counts);
        shut.reached();
        let queued = [queued, bench.start(&other, frame(first), counts)];
        assert!(bench.session.close_window(first));
        bench.poll();
        let ends = [(3, End::Stopped), (4, End::Stopped)];
        assert_eq!(open(&other).ended(), ends, "the window's close");
        assert!(shut.stopped() && !apart.stopped());
        shut.open();
        apart.open();
        bench.session.settle(&bench.jobs);
        assert_eq!(open(&book).ended(), [(2, End::Counted(7))]);

        let off = bench.start(&other, frame(beside), counts);
        off.reached();
        let queued = [
            &queued[0],
            &queued[1],
            &bench.start(&other, frame(beside), counts),
        ];
        let switch = json!({ "id": "second", "on": false });
        (bench.run_in(beside, "app.extension", switch)).expect("it switches");
        bench.poll();
        let ends = [(5, End::Stopped), (6, End::Stopped)];
        assert_eq!(open(&other).ended(), ends, "the switch");
        assert!(off.stopped());
        off.open();
        let ends: [fn() -> JobResult; 2] = [|| panic!("the ink is dry"), counts];
        let gates = ends.map(|end| bench.start(&book, frame(beside), end));
        gates.iter().for_each(Gate::open);
        bench.session.settle(&bench.jobs);
        let ends = [(3, End::Panicked), (4, End::Counted(7))];
        assert_eq!(open(&book).ended(), ends);
        assert!(!queued.iter().any(|gate| gate.is_reached()), "none ran");

        // A page is drawn: the session's own work, on the one worker of the pool of one.
        let path = json!({ "path": page.0.to_str().expect("a path of Unicode") });
        bench.session.set_area(beside, 200.0, 200.0, 1.0);
        (bench.run_in(beside, "file.open", path)).expect("it begins");
        bench.until(|_| draw.is_reached());
        let over = ("over", JobOf::Window(beside), JobWhen::Picture);
        let over = bench.start(&book, over, counts);
        assert!(bench.given("tally.over"), "{workers}: beside the page");
        over.reached();
        assert!(bench.session.busy_but_map());
        bench.finish(&over);
        bench.poll();
        assert_eq!(open(&book).ended(), [(5, End::Counted(7))]);
        draw.open();
        bench.session.settle(&bench.jobs);
    }
}

/// What the easel's attendant heard and how it answers the next act.
#[derive(Default)]
struct Easel {
    /// The window, the panel, the picture, whether in the own window, and the act, of each call.
    acts: Vec<(WindowId, String, String, bool, PictureDo)>,
    turns: usize,
    ended: usize,
    /// Answered by the next act.
    run: Option<Invocation>,
    /// The next act starts a job and asks this of the Window; it panics after both.
    ask: Option<WindowRequest>,
    panics: bool,
}

/// The attendant of an extension with a picture; its state is the test's too.
struct Painter(Arc<Mutex<Easel>>);

impl Attendant for Painter {
    fn picture(&mut self, cx: &mut Attending<'_>, act: PictureAct<'_>) -> Option<Invocation> {
        let mut easel = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (panel, picture) = (act.panel.to_string(), act.picture.to_string());
        (easel.acts).push((act.window, panel, picture, act.own_window, act.act));
        if let Some(request) = easel.ask.take() {
            let of = JobOf::Window(act.window);
            cx.start("easel.frame", of, JobWhen::Beside, Job::new(|_| counts()));
            cx.request(request);
        }
        assert!(!easel.panics, "{SECRET}");
        easel.run.take()
    }

    fn ended(&mut self, _: &mut Attending<'_>, _: JobId, _: JobResult) {
        self.0.lock().expect("its state").ended += 1;
    }

    fn turn(&mut self, _: &mut Attending<'_>) -> Turn {
        self.0.lock().expect("its state").turns += 1;
        Turn::default()
    }
}

/// Registers an extension `id` with one panel `<id>.sheet` and a painter; its state.
fn easel(r: &mut Registrar, id: &'static str) -> Arc<Mutex<Easel>> {
    let mut declared = declaration(id);
    declared.panels[0].id = format!("{id}.sheet");
    declared.panels[0].title = format!("panel-{id}-sheet");
    let opens = if id == "easel" {
        "easel.open"
    } else {
        "other.open"
    };
    let command = opens.to_string();
    declared.panels[0].window = Some(wire::OwnWindow { command });
    declared.texts[0].ftl =
        format!("{id}-name = Easel\npanel-{id}-sheet = Easel\ncommand-{id}-open = Open\n");
    declared.about.name = format!("{id}-name");
    declared.about.about = format!("{id}-name");
    let state = Arc::new(Mutex::new(Easel::default()));
    let own = Arc::clone(&state);
    let guest = Shared::default();
    r.guest_module_with(
        Arc::new(move || Box::new(Sheet(declared.clone(), Arc::clone(&guest)))),
        Box::new(move |r| {
            r.command(Add(opens, Shared::default()))?;
            r.attendant(Box::new(Painter(own)))
        }),
    )
    .expect("the easel registers");
    state
}





#[test]
fn the_acts_on_a_picture() {
    let mut r = Registrar::new();
    r.add(&ViewWithout(&[])).expect("View registers");
    let (first, other) = (easel(&mut r, "easel"), easel(&mut r, "other"));
    let state = Shared::default();
    r.availability(Arc::new(Found(Arc::clone(&state))))
        .expect("it answers for the extensions");
    let mut bench = bench(r);
    let window = bench.window;
    let second = bench.session.open_window();
    let sized = |side: u32| PictureDo::Size {
        size: [side, side + 1],
        scale: 2.0,
        behind: [0x80; 3],
    };
    let on = |panel: &'static str, window: WindowId, own_window: bool, act: PictureDo| PictureAct {
        window,
        panel,
        picture: "canvas",
        own_window,
        act,
        image: None,
    };
    let acts = |easel: &Arc<Mutex<Easel>>| {
        std::mem::take(&mut easel.lock().unwrap_or_else(PoisonError::into_inner).acts)
    };
    let at = |bench: &Bench, panel: &str| {
        let size = bench.session.picture_size(window, panel, "canvas");
        size.map(|size| (size.size[0], size.own_window))
    };

    // Before `On`: the size alone is kept.
    assert_eq!(
        bench
            .session
            .picture_act(on("other.sheet", window, false, sized(10))),
        None
    );
    assert_eq!(
        (acts(&other).len(), at(&bench, "other.sheet")),
        (0, Some((10, false)))
    );
    bench.poll();

    let given = [
        sized(20),
        PictureDo::Drag {
            step: [1.5, -2.0],
            from: Some([8.0, 9.0]),
            button: Button::Middle,
            shift: true,
        },
        PictureDo::Click {
            at: [3.0, 4.0],
            button: Button::Primary,
            shift: false,
        },
        PictureDo::Double { at: [5.0, 6.0] },
        PictureDo::Wheel {
            by: -7.0,
            at: [0.25, 0.75],
        },
        PictureDo::Pinch {
            by: 0.125,
            at: [0.5, 1.0],
        },
        PictureDo::Drag {
            step: [0.5, 1.0],
            from: None,
            button: Button::Primary,
            shift: false,
        },
    ];
    let run = Invocation {
        id: "other.turn".to_string(),
        settings: json!({ "by": 1 }),
    };
    for (place, act) in given.into_iter().enumerate() {
        let (to, own_window) = ([window, second][place % 2], place % 3 == 0);
        other.lock().expect("its state").run = Some(run.clone());
        let answer = bench
            .session
            .picture_act(on("other.sheet", to, own_window, act));
        assert_eq!(answer.as_ref(), Some(&run), "{act:?}");
        let heard = ("other.sheet".to_string(), "canvas".to_string());
        assert_eq!(acts(&other), [(to, heard.0, heard.1, own_window, act)]);
    }
    assert!(
        acts(&first).is_empty(),
        "an act of another extension's panel"
    );
    // The own window gave 20, but none is open: the section's stands.
    assert_eq!(at(&bench, "other.sheet"), Some((10, false)));
    // Open, the section's until it gives one of its own; closed, the section's again.
    let own = |bench: &mut Bench, on: bool| {
        let panel = "other.sheet";
        let mut cx = RunContext::new(&mut bench.session, Some(window), &bench.jobs);
        cx.request(WindowRequest::PanelWindow { window, panel, on });
        assert_eq!(cx.take_requests().len(), 1, "{on}");
    };
    own(&mut bench, true);
    let mut sizes = vec![at(&bench, "other.sheet")];
    (bench.session).picture_act(on("other.sheet", window, true, sized(50)));
    sizes.push(at(&bench, "other.sheet"));
    own(&mut bench, false);
    sizes.push(at(&bench, "other.sheet"));
    own(&mut bench, true);
    sizes.push(at(&bench, "other.sheet"));
    own(&mut bench, false);
    let section = Some((10, false));
    assert_eq!(sizes, [section, Some((50, true)), section, section]);
    acts(&other);
    assert_eq!(
        bench.session.picture_size(second, "other.sheet", "canvas"),
        None
    );
    let nobodys = on("nobody.sheet", window, false, given[3]);
    assert_eq!(bench.session.picture_act(nobodys), None);

    // Answered by none: the next poll has its turn; what the call asked for is done.
    let turns = other.lock().expect("its state").turns;
    other.lock().expect("its state").ask = Some(WindowRequest::Minimize(second));
    let answer = bench
        .session
        .picture_act(on("other.sheet", window, false, given[3]));
    assert_eq!(answer, None);
    bench.session.settle(&bench.jobs);
    let mut cx = RunContext::new(&mut bench.session, None, &bench.jobs);
    bench.r.registry().run_asked(&mut cx);
    assert_eq!(cx.take_requests(), [WindowRequest::Minimize(second)]);
    {
        let easel = other.lock().expect("its state");
        assert!(
            easel.turns > turns && easel.ended == 1,
            "{} {}",
            easel.turns,
            easel.ended
        );
    }
    acts(&other);

    // Switched off, then held back: not called, the size kept all the same.
    let switch = |bench: &mut Bench, on: bool| {
        bench
            .run("app.extension", json!({ "id": "other", "on": on }))
            .expect("it switches");
        bench.poll();
    };
    switch(&mut bench, false);
    assert_eq!(
        bench
            .session
            .picture_act(on("other.sheet", window, false, sized(30))),
        None
    );
    switch(&mut bench, true);
    state.lock().expect("its state").held.push("other");
    bench.poll();
    assert_eq!(
        bench
            .session
            .picture_act(on("other.sheet", window, false, sized(40))),
        None
    );
    assert_eq!(
        (acts(&other).len(), at(&bench, "other.sheet")),
        (0, Some((40, false)))
    );
    state.lock().expect("its state").held.clear();
    bench.poll();

    // A panic: what the call asked for is not done, its extension alone is stopped.
    {
        let mut easel = other.lock().expect("its state");
        (easel.ask, easel.panics) = (Some(WindowRequest::Minimize(window)), true);
    }
    assert_eq!(
        bench
            .session
            .picture_act(on("other.sheet", window, false, given[3])),
        None
    );
    bench.session.settle(&bench.jobs);
    let mut cx = RunContext::new(&mut bench.session, None, &bench.jobs);
    bench.r.registry().run_asked(&mut cx);
    assert_eq!(cx.take_requests(), []);
    assert_eq!(
        other.lock().unwrap_or_else(PoisonError::into_inner).ended,
        1
    );
    // Told in the front window.
    let message = bench
        .session
        .view(second)
        .and_then(|view| view.message().cloned());
    assert_eq!(message.map(|error| error.code), Some("extension.stopped"));
    acts(&other);
    assert_eq!(
        bench
            .session
            .picture_act(on("other.sheet", window, false, given[3])),
        None
    );
    first.lock().expect("its state").run = Some(run.clone());
    let answer = bench
        .session
        .picture_act(on("easel.sheet", window, false, given[3]));
    assert_eq!((acts(&other).len(), answer), (0, Some(run)));
}

/// a file an attendant asks for goes to the document shown as it asked, with another one in
/// the window by the time the request is handed on.
#[test]
fn an_attendants_file_is_asked_over_the_document_shown_then() {
    let mut r = Registrar::new();
    r.add(&ViewWithout(&[])).expect("View registers");
    let easel = easel(&mut r, "easel");
    let mut bench = bench(r);
    let window = bench.window;
    let [one, two] = ["asked-over-one", "asked-over-two"].map(|name| file(name, 1));
    let first = bench.open(window, &one);
    let path = json!({ "path": two.0.to_str().expect("a path of Unicode") });
    bench.run("file.open", path).expect("it begins");
    easel.lock().expect("its state").ask = Some(WindowRequest::SaveFile {
        window,
        invocation: Invocation::bare("easel.open"),
        key: "path",
        name: "sheet.txt".to_string(),
    });
    bench.session.picture_act(PictureAct {
        window,
        panel: "easel.sheet",
        picture: "canvas",
        own_window: false,
        act: PictureDo::Double { at: [1.0, 1.0] },
        image: None,
    });
    let asked = bench.session.asked_over(window, "easel.open");
    assert_eq!(asked, Some(Source::Path(one.0.clone())));
    bench.session.settle(&bench.jobs);
    let shown = bench.session.view(window).expect("its view").document();
    assert_ne!(shown, Some(first), "the second one came");
    let mut cx = RunContext::new(&mut bench.session, None, &bench.jobs);
    bench.r.registry().run_asked(&mut cx);
    assert_eq!(cx.take_requests().len(), 1);
    assert_eq!(bench.session.asked_over(window, "easel.open"), asked);
}

/// the news of a tab of the Settings window comes to the attendant of the extension
/// whose tab it is and to nobody else, the tab left before the one shown and both before the
/// extension is off; a tab opened and left between two polls is none. The Color tab is told as the
/// page an extension has on it.
#[test]
fn a_settings_tab_is_told_to_its_own_attendant() {
    let books: [Shared; 3] = std::array::from_fn(|_| Shared::default());
    let mut tally = declaration("tally");
    let title = tally.about.name.clone();
    tally.settings_tabs = vec![tab("tally.one", &title), tab("tally.two", &title)];
    tally.settings_tabs.push(wire::SettingsTabDecl {
        place: wire::SettingsPlace::Color,
        ..tab("tally.color", &title)
    });
    let own = Arc::clone(&books[0]);
    let own: OwnPart = Box::new(move |r| r.attendant(Box::new(Watch(own))));
    let mut r = register_as(&[], tally, &books[0], own).expect("the module registers");
    second(&mut r, &books[1]);
    let program = Box::new(Watch(Arc::clone(&books[2])));
    r.program_attendant("watch", program)
        .expect("the program's");
    let mut bench = bench(r);
    bench.session.poll(&bench.jobs);
    let told = || {
        let [first, second, program] = books.each_ref().map(|book| open(book).told());
        assert!(
            !program
                .iter()
                .any(|news| matches!(news, News::SettingsTab { .. })),
            "{program:?}"
        );
        (first, second)
    };
    told();

    let on = |tab| News::SettingsTab { tab, on: true };
    let off = |tab| News::SettingsTab { tab, on: false };
    let switch = |bench: &mut Bench, on: bool| {
        (bench.run("app.extension", json!({ "id": "tally", "on": on }))).expect("the switch");
    };
    let show = |bench: &mut Bench, tab| bench.session.set_settings_shown(tab);
    let module = |tab| Some(SettingsTab::Module(tab));
    type Step<'a> = (&'a str, &'a dyn Fn(&mut Bench), Vec<News>, Vec<News>);
    let steps: [Step<'_>; 13] = [
        (
            "the first",
            &|b| show(b, module("tally.one")),
            vec![on("tally.one")],
            vec![],
        ),
        (
            "the same",
            &|b| show(b, module("tally.one")),
            vec![],
            vec![],
        ),
        (
            "the second",
            &|b| show(b, module("tally.two")),
            vec![off("tally.one"), on("tally.two")],
            vec![],
        ),
        (
            "another's",
            &|b| show(b, module("second.tab")),
            vec![off("tally.two")],
            vec![on("second.tab")],
        ),
        (
            "View's own",
            &|b| show(b, Some(SettingsTab::Memory)),
            vec![],
            vec![off("second.tab")],
        ),
        (
            "opened and left",
            &|b| {
                show(b, module("tally.one"));
                show(b, Some(SettingsTab::View));
            },
            vec![],
            vec![],
        ),
        (
            "again",
            &|b| show(b, module("tally.one")),
            vec![on("tally.one")],
            vec![],
        ),
        (
            "the Color tab",
            &|b| show(b, Some(SettingsTab::Color)),
            vec![off("tally.one"), on("tally.color")],
            vec![],
        ),
        (
            "the Color tab left",
            &|b| show(b, Some(SettingsTab::Memory)),
            vec![off("tally.color")],
            vec![],
        ),
        (
            "the first once more",
            &|b| show(b, module("tally.one")),
            vec![on("tally.one")],
            vec![],
        ),
        (
            "off while it shows",
            &|b| switch(b, false),
            vec![off("tally.one"), News::Off],
            vec![],
        ),
        (
            "on again",
            &|b| switch(b, true),
            vec![News::On, on("tally.one")],
            vec![],
        ),
        ("closed", &|b| show(b, None), vec![off("tally.one")], vec![]),
    ];
    for (step, does, first, second) in steps {
        does(&mut bench);
        let waits = (bench.session.wake_at()).is_some_and(|at| at <= Instant::now());
        assert_eq!(
            waits,
            !(first.is_empty() && second.is_empty()),
            "{step}: a poll"
        );
        bench.session.poll(&bench.jobs);
        assert_eq!(told(), (first, second), "{step}");
    }
}

/// an attendant takes back the message it told, and no other: not a command's, a
/// failed opening's nor another attendant's told after it, though they say the same. For a window that is
/// gone, and a second time, nothing happens.
#[test]
fn a_message_is_taken_back_by_who_told_it() {
    let books: [Shared; 2] = std::array::from_fn(|_| Shared::default());
    let mut r = attended(&books[0]);
    second(&mut r, &books[1]);
    let mut bench = bench(r);
    let window = bench.window;
    let error = || {
        Error::new("open.pdf")
            .arg("name", "a.pdf")
            .arg("reason", "none")
    };
    let told = |bench: &mut Bench, who: usize, does: Result<&'static str, Error>| {
        open(&books[who]).says.push((window, does));
        bench.session.poll(&bench.jobs);
        (bench.session.view(window)).and_then(|view| view.message().cloned())
    };
    let back = || Ok("open.pdf");
    assert_eq!(told(&mut bench, 0, Err(error())), Some(error()));
    assert_eq!(
        told(&mut bench, 0, Ok("open.empty")),
        Some(error()),
        "another code"
    );
    assert_eq!(
        told(&mut bench, 1, back()),
        Some(error()),
        "another attendant"
    );
    assert_eq!(told(&mut bench, 0, back()), None);

    // What came after stays, though it says the same.
    told(&mut bench, 0, Err(error()));
    bench.session.refuse(window, error());
    assert_eq!(told(&mut bench, 0, back()), Some(error()), "a command's");
    told(&mut bench, 0, Err(error()));
    told(&mut bench, 1, Err(error()));
    assert_eq!(told(&mut bench, 0, back()), Some(error()), "the second's");
    assert_eq!(told(&mut bench, 1, back()), None, "by the second itself");
    assert_eq!(told(&mut bench, 1, back()), None, "a second time");
    let broken = file("broken", 1);
    std::fs::write(&broken.0, b"%PDF-1.7\nbroken").expect("the file is written");
    let fails = |bench: &mut Bench| {
        let path = json!({ "path": broken.0.to_str().expect("a path of Unicode") });
        bench.run("file.open", path).expect("it begins");
        bench.session.settle(&bench.jobs);
        bench.message(window).expect("why it does not open")
    };
    let why = fails(&mut bench);
    assert_eq!(why.code, "open.pdf");
    told(&mut bench, 0, Err(why.clone()));
    assert_eq!(fails(&mut bench), why, "the same again");
    assert_eq!(told(&mut bench, 0, back()), Some(why), "the opening's");

    // Within one turn, in its order.
    let says = [Err(error()), back(), Err(error())];
    (open(&books[0]).says).extend(says.map(|does| (window, does)));
    bench.session.poll(&bench.jobs);
    let message = (bench.session.view(window)).and_then(|view| view.message().cloned());
    assert_eq!(message, Some(error()));
    bench.session.close_window(window);
    assert_eq!(told(&mut bench, 0, back()), None);
    assert_eq!(open(&books[0]).turns, open(&books[1]).turns, "both go on");
}

/// the end of an extension's own save is a window's save's end like View's: View's save
/// after it takes its error back, and its success is the window's last save.
#[test]
fn an_attendants_save_ends_as_views_does() {
    let book = Shared::default();
    let mut bench = bench(attended(&book));
    let window = bench.window;
    let error = Error::new("log.write").arg("reason", "none");
    open(&book).own_saves.push((window, Err(error.clone())));
    bench.session.poll(&bench.jobs);
    assert_eq!(bench.message(window), Some(error));

    let log = std::env::temp_dir().join(format!("152-attendant-{}.jsonl", std::process::id()));
    let path = json!({ "path": log.to_str().expect("a path of Unicode") });
    bench.run("log.save", path).expect("it begins");
    bench.until(|bench| !bench.session.saving());
    let _ = std::fs::remove_file(&log);
    assert_eq!(bench.message(window), None, "View's save after it");

    let name = || Ok("export.txt".to_string());
    open(&book).own_saves.push((window, name()));
    bench.session.poll(&bench.jobs);
    assert_eq!(bench.session.last_save(window), Some(&name()));
}

/// what an extension hears of the answer about its unsaved work, and when the question comes
/// again. Catches a draft thrown away though its document stayed, a question without end and a window
/// that cannot be left.
#[test]
fn the_answers_about_unsaved_work() {
    let book = Shared::default();
    let mut bench = bench(attended(&book));
    let window = bench.window;
    let (one, two) = (file("answers-one", 1), file("answers-two", 1));
    let shown = |bench: &Bench| {
        let view = bench.session.view(window).expect("its view");
        view.document().expect("its document")
    };
    // The answers it heard since the last look.
    let heard = |book: &Shared| -> Vec<(DocumentId, Answer)> {
        let of = |news| match news {
            News::Unsaved {
                document, answer, ..
            } => Some((document, answer)),
            _ => None,
        };
        open(book).told().into_iter().filter_map(of).collect()
    };
    let first = bench.open(window, &one);
    open(&book).unsaved = Some("1 mark");
    let words = |bench: &Bench| -> Vec<Vec<Text>> {
        let unsaved = bench.session.unsaved(Some(window)).into_iter();
        unsaved.map(|unsaved| unsaved.what).collect()
    };
    let named = vec![vec![Text::Plain("1 mark".to_string())]];

    // Saved: told once. A save that fails, or that does not take place, leaves the document.
    assert!(bench.asks(&two).is_some());
    assert_eq!((shown(&bench), words(&bench)), (first, named.clone()));
    for fails in [true, false] {
        assert_eq!(heard(&book), [], "nothing is answered");
        bench.session.answer_unsaved(Some(window), true);
        assert!(bench.session.saves_unsaved(Some(window)));
        match fails {
            true => (open(&book).own_saves).push((window, Err(Error::new("log.write")))),
            false => open(&book).stays.push(window),
        }
        bench.poll();
        let failed = bench.session.take_failed_save_of(window).is_some();
        let stays = bench.session.take_stay(Some(window));
        assert_eq!((failed, stays), (fails, !fails));
        bench.session.called_off();
        bench.session.called_off();
        bench.poll();
        assert_eq!(heard(&book), [(first, Answer::Save), (first, Answer::Stay)]);
    }
    // One that ends with nothing left lets the document go, and nothing was given up.
    bench.session.answer_unsaved(Some(window), true);
    open(&book)
        .own_saves
        .push((window, Ok("one.pdf".to_string())));
    bench.poll();
    assert!(!bench.session.saves_unsaved(Some(window)));
    assert_eq!(words(&bench), named, "work left is asked about again");
    bench.session.answer_unsaved(Some(window), true);
    open(&book).unsaved = None;
    assert!(!bench.session.saves_unsaved(Some(window)));
    let second = bench.open(window, &two);
    assert_eq!(heard(&book), [(first, Answer::Save); 2]);

    // Given up: told only as the document goes, and not where that is called off.
    open(&book).unsaved = Some("1 mark");
    let then = bench.asks(&one).expect("it asks");
    bench.session.answer_unsaved(Some(window), false);
    assert_eq!((words(&bench), heard(&book)), (Vec::new(), Vec::new()));
    bench.session.called_off();
    assert_eq!(heard(&book), [(second, Answer::Stay)]);
    assert_eq!(words(&bench), named);
    bench.session.answer_unsaved(Some(window), false);
    bench.goes(then);
    let third = shown(&bench);
    assert_ne!(third, second);
    assert_eq!(heard(&book), [(second, Answer::Drop)]);

    // The other file does not open: the document stays, and the next one is asked about.
    let gone = File(std::env::temp_dir().join("ifpdf-view-answers-gone.pdf"));
    let then = bench.asks(&gone).expect("it asks");
    bench.session.answer_unsaved(Some(window), false);
    bench.goes(then);
    assert_eq!((shown(&bench), words(&bench)), (third, named.clone()));
    assert_eq!(heard(&book), [(third, Answer::Stay)]);

    // Work begun while the other file is made.
    open(&book).unsaved = None;
    assert_eq!(bench.asks(&two), None);
    open(&book).unsaved = Some("1 mark");
    bench.session.settle(&bench.jobs);
    assert_eq!(shown(&bench), third);
    let mut cx = RunContext::new(&mut bench.session, Some(window), &bench.jobs);
    bench.r.registry().run_asked(&mut cx);
    let then = leave_of(cx.take_requests()).expect("it asks with the same file");
    bench.session.answer_unsaved(Some(window), false);
    bench.goes(then);
    let fourth = shown(&bench);
    assert_ne!(fourth, third);
    assert_eq!(heard(&book), [(third, Answer::Drop)]);

    // A reload asked for by hand, then the window's close.
    let reload = Invocation::bare("file.reload");
    assert_eq!(bench.asks_by(reload.clone()), Some(reload));
    bench.session.answer_unsaved(Some(window), false);
    bench.session.close_window(window);
    assert_eq!(heard(&book), [(fourth, Answer::Drop)]);

    // One that panics in the question has nothing unsaved: its window can be left.
    bench.window = bench.session.open_window();
    let window = bench.window;
    bench.open(window, &one);
    open(&book).fault = Some("attendant.unsaved");
    assert_eq!(bench.asks(&two), None);
}

/// What the tally's arrangement hides: a drawer and a section of View's.
const HIDES: [&str; 2] = [PAGES, INKS];

/// The tally with an arrangement of the panels, a section and three drawers of its own, one of them
/// standing by its tool and one by its guest's answer, and behind it a second extension with an arrangement and a drawer.
fn arranged(book: &Shared, other: &Shared) -> Bench {
    // The last is no panel of anybody's.
    let hidden = [HIDES[0], HIDES[1], "view.nowhere"];
    bench(arranged_as(book, other, &hidden, &|_| {
        wire::PanelPlace::Drawer(wire::Icon::default())
    }))
}

/// [`arranged`] by what its arrangement hides and by the place of each of the four drawers.
fn arranged_as(
    book: &Shared,
    other: &Shared,
    hidden: &[&str],
    place: &dyn Fn(&str) -> wire::PanelPlace,
) -> Registrar {
    let drawer = |id: &str, title: &str, contexts| wire::PanelDecl {
        id: id.to_string(),
        place: place(id),
        contexts,
        full_mode: false,
        title: title.to_string(),
        window: None,
    };
    let arrangement = |id: &str, hidden: &[&str]| wire::ArrangementDecl {
        id: id.to_string(),
        hidden: hidden.iter().map(|id| id.to_string()).collect(),
    };
    let mut tally = declaration("tally");
    tally.texts[0].ftl +=
        "panel-tally-tray = Tray\npanel-tally-well = Well\npanel-tally-ask = Ask\n";
    let by_tool = vec![wire::PanelContext::Tool("tally.mark".to_string())];
    tally
        .panels
        .push(drawer("tally.tray", "panel-tally-tray", Vec::new()));
    tally
        .panels
        .push(drawer("tally.well", "panel-tally-well", by_tool));
    let asked = vec![wire::PanelContext::Asked];
    tally
        .panels
        .push(drawer("tally.ask", "panel-tally-ask", asked));
    tally.arrangements = vec![arrangement("tally.view", hidden)];
    let own = Arc::clone(book);
    let own: OwnPart = Box::new(move |r| {
        r.attendant(Box::new(Watch(own.clone())))?;
        r.tool(Box::new(move || Box::new(Mark("tally.mark", own.clone()))))
    });
    let mut r = register_as(&[], tally, book, own).expect("the module registers");
    let mut beside = declaration("second");
    beside.panels = vec![drawer("second.tray", "panel-second-tray", Vec::new())];
    beside.texts[0].ftl = "second-name = Second\npanel-second-tray = Tray\n".to_string();
    beside.about.name = "second-name".to_string();
    beside.about.about = "second-name".to_string();
    beside.arrangements = vec![arrangement("second.view", &["tally.tray"])];
    let (guest, own) = (Arc::clone(other), Arc::clone(other));
    r.guest_module_with(
        Arc::new(move || Box::new(Sheet(beside.clone(), Arc::clone(&guest)))),
        Box::new(move |r| r.attendant(Box::new(Watch(own)))),
    )
    .expect("the second registers");
    open(book).offered = true;
    r
}

impl Bench {
    /// The attendant of `book` says the arrangement of `window`; whether the poll has news of it.
    fn says(&mut self, book: &Shared, window: WindowId, word: Option<&'static str>) -> bool {
        open(book).arranges.push((window, word));
        self.poll()
    }

    /// A turn to another tab, its picture on the screen: no poll works before.
    fn turn(&mut self, tab: WindowId) {
        self.session.turn(tab);
        self.session.refreshed();
    }

    fn layout(&self, window: WindowId) -> PanelLayout {
        self.session.layout(window).expect("its layout").clone()
    }

    /// Of the drawer and the section the tally hides and of the other extension's drawer, which are
    /// shown in `window`.
    fn shows(&self, window: WindowId) -> [bool; 3] {
        let section = self.layout(window).section(HIDES[1]).expect("it").open;
        let drawer = |id| self.session.drawer_shown(window, id);
        [drawer(HIDES[0]), section, drawer("second.tray")]
    }

    /// Whether the panels of `window` are in the tally's arrangement.
    fn of_tally(&self, window: WindowId) -> bool {
        !self.shows(window)[0]
    }

    /// Changes each part of the layout in effect for `window` by its commands.
    fn changes(&mut self, window: WindowId, width: f64, closes: &str, drawer: &str) {
        for (id, settings) in [
            ("window.width", json!({ "place": "side", "width": width })),
            ("window.section.move", json!({ "id": NAVIGATOR, "by": 1 })),
            ("window.section", json!({ "id": closes, "open": false })),
            ("window.drawer", json!({ "id": drawer, "open": true })),
        ] {
            self.run_in(window, id, settings)
                .expect("the panels change");
        }
    }
}

/// An arrangement of the panels by name is of the tab it was said of, and apart from the usual one
/// whatever a person changes in either.
#[test]
fn an_arrangement_by_name_is_apart_from_the_usual_one() {
    let (book, other) = (Shared::default(), Shared::default());
    let mut bench = arranged(&book, &other);
    let (one, two) = (file("arranged-one", 1), file("arranged-two", 1));
    let a = bench.window;
    let b = bench.session.open_tab(a);
    bench.open(a, &one);
    bench.open(b, &two);
    let usual = bench.layout(a);
    assert!(
        bench.says(&book, a, Some("tally.view")),
        "the window is drawn"
    );
    assert_eq!(bench.shows(a), [false, false, true]);
    bench.turn(b);
    assert_eq!(
        (bench.layout(b), bench.shows(b)),
        (usual.clone(), [true; 3])
    );

    // Each is changed on its own, the one not shown too.
    bench.changes(a, 300.0, "view.quality", "tally.tray");
    let named = bench.layout(a);
    assert_eq!(bench.layout(b), usual);
    bench.changes(b, 350.0, INKS, MESSAGES);
    let usual = bench.layout(b);
    assert_eq!(bench.layout(a), named);
    bench.turn(a);
    assert_eq!(bench.layout(a), named);
    assert!(named.drawer != usual.drawer && named.side_width != usual.side_width);

    // The word said last stands, and only its own extension takes it back.
    bench.says(&other, a, Some("second.view"));
    let second = |bench: &Bench| !bench.session.drawer_shown(a, "tally.tray");
    assert!(second(&bench));
    bench.says(&book, a, None);
    assert!(second(&bench), "a word of another is taken back");
    bench.says(&other, a, None);
    assert_eq!(bench.layout(a), usual);

    // No word at all: a name of another or of nobody's, the tab Differences.
    bench.says(&book, a, Some("second.view"));
    bench.says(&book, a, Some("tally.none"));
    assert_eq!(bench.layout(a), usual);
    bench.says(&book, a, Some("tally.view"));
    (bench.run_in(a, "view.link", json!({ "window": b.0 }))).expect("linked");
    (bench.run_in(a, "window.tab.differences", json!({}))).expect("compared");
    let tab = bench.session.shown_tab(a).expect("its tab");
    assert!(bench.session.is_differences(tab));
    bench.says(&book, tab, Some("tally.view"));
    assert_eq!(bench.layout(tab), usual);
    bench.turn(a);

    // Another document in the tab.
    bench.open(a, &two);
    assert_eq!(bench.layout(a), named);

    // The drawer by the tool, open in the tab hidden now, does not open by itself with the tool.
    let pick = |bench: &mut Bench, tab, id: &str| {
        (bench.run_in(tab, "tool.pick", json!({ "id": id }))).expect("its tool");
    };
    pick(&mut bench, a, "tally.mark");
    // One its guest offers in that tab alone is asked about there, not in the tab of the pick.
    open(&book).asked_in = Some(a);
    for drawer in ["tally.well", "tally.ask"] {
        bench.turn(a);
        let opens = json!({ "id": drawer, "open": true });
        (bench.run_in(a, "window.drawer", opens)).expect("open");
        bench.turn(b);
        pick(&mut bench, b, HAND);
        pick(&mut bench, b, "tally.mark");
        assert_eq!(bench.layout(a).drawer, None, "{drawer}");
        let start = &bench.session.start_arrangement().arrangements["tally.view"];
        let again = &start.layout.drawer;
        assert_eq!(*again, None, "a new window would open {drawer}");
    }
}

/// What a new window starts with is the last form of each arrangement, whichever window it came from.
#[test]
fn two_windows_hand_on_each_arrangement_alone() {
    let (book, other) = (Shared::default(), Shared::default());
    let mut bench = arranged(&book, &other);
    let (first, second) = (bench.window, bench.session.open_window());
    bench.says(&book, first, Some("tally.view"));
    bench.changes(first, 300.0, "view.quality", "tally.tray");
    bench.changes(second, 350.0, INKS, MESSAGES);
    let (named, usual) = (bench.layout(first), bench.layout(second));
    let starts = |bench: &Bench| {
        let start = bench.session.start_arrangement();
        let entry = start.arrangements["tally.view"].layout.clone();
        (start.toolbar, start.layout.clone(), entry)
    };
    assert_eq!(starts(&bench), (true, usual.clone(), named.clone()));
    let third = bench.session.open_window();
    assert_eq!(bench.layout(third), usual);
    bench.says(&book, third, Some("tally.view"));
    assert_eq!(bench.layout(third), named);

    (bench.run_in(first, "window.toolbar", json!({ "shown": false }))).expect("put away");
    assert_eq!(starts(&bench), (false, usual, named));
}

/// An extension that is off or stopped leaves the window View's own panels.
#[test]
fn an_arrangement_goes_with_its_extension() {
    let (book, other) = (Shared::default(), Shared::default());
    let mut bench = arranged(&book, &other);
    let window = bench.window;
    let usual = bench.layout(window);
    // With no arrangement declared the help does not list a command that could never run.
    let lists = |bench: &Bench| bench.session.offer().lists(DRAWER_SHOWN.as_str());
    let alone = crate::bench(attended(&Shared::default()));
    assert_eq!((lists(&bench), lists(&alone)), (true, false));
    bench.says(&book, window, Some("tally.view"));
    bench.changes(window, 300.0, "view.quality", "tally.tray");
    let named = bench.layout(window);
    let switch = |bench: &mut Bench, on: bool| {
        (bench.run("app.extension", json!({ "id": "tally", "on": on }))).expect("its switch");
    };
    switch(&mut bench, false);
    assert_eq!(bench.layout(window), usual, "before any poll");
    switch(&mut bench, true);
    bench.poll();
    assert_eq!(bench.layout(window), usual, "a word from before");
    bench.says(&book, window, Some("tally.view"));
    assert_eq!(bench.layout(window), named);

    open(&book).fault = Some("attendant.turn");
    bench.poll();
    assert!(bench.session.extension_stopped("tally"));
    assert_eq!(bench.layout(window), usual);
}

/// The stored forms of the arrangements by name, each read alone and brought to today's panels and
/// declarations.
#[test]
fn a_stored_arrangement_is_brought_to_its_declaration() {
    let (book, other) = (Shared::default(), Shared::default());
    let mut bench = arranged(&book, &other);
    let untouched = serde_json::to_value(bench.session.start_arrangement()).expect("JSON");
    assert_eq!(untouched.get("arrangements"), None, "an entry nobody made");

    // The layout in effect in a window opened after the store was read with `entry` in it.
    let window = bench.window;
    bench.says(&book, window, Some("tally.view"));
    let declared = serde_json::to_value(bench.layout(window)).expect("JSON");
    let strange = json!({ "side": false, "drawer": "shop.shelf", "drawer_width": 9000.0,
        "side_width": 250.0, "sections": [], "chosen": { "shop.shelf": true } });
    let mut read = |change: &dyn Fn(&mut Value)| {
        let mut entry = declared.clone();
        change(&mut entry);
        let mut stored = untouched.clone();
        stored["drawer"] = json!(MESSAGES);
        stored["debug_panel"] = json!(true);
        stored["arrangements"] =
            json!({ "broken": [1], "shop.view": strange, "tally.view": entry });
        let stored = serde_json::from_value(stored).expect("one bad entry spoils no other");
        bench.session.set_start_arrangement(stored);
        let start = bench.session.start_arrangement();
        assert_eq!(start.layout.drawer.as_deref(), Some(MESSAGES));
        assert!(start.debug_panel, "a setting of the application");
        let written = serde_json::to_value(start).expect("JSON");
        assert_eq!(written["arrangements"].get("broken"), None);
        assert_eq!(written["arrangements"]["shop.view"], strange);
        let window = bench.session.open_window();
        bench.says(&book, window, Some("tally.view"));
        bench.layout(window)
    };
    let open = |layout: &PanelLayout, id: &str| layout.section(id).expect("its section").open;
    fn sections(entry: &mut Value) -> &mut Vec<Value> {
        entry["sections"].as_array_mut().expect("its sections")
    }
    fn hidden(entry: &mut Value) {
        entry["drawer"] = json!(PAGES);
        let inks = sections(entry).iter_mut().find(|s| s["id"] == INKS);
        inks.expect("its section")["open"] = json!(true);
    }

    let fewer = read(&|entry| {
        sections(entry).retain(|s| s["id"] != INKS && s["id"] != "view.quality");
    });
    let new = [INKS, "view.quality"].map(|id| open(&fewer, id));
    assert_eq!(new, [false, true], "sections new since");
    let newer = read(&hidden);
    assert_eq!((newer.drawer.as_deref(), open(&newer, INKS)), (None, false));
    let chosen = read(&|entry| {
        hidden(entry);
        entry["chosen"] = json!({ PAGES: true, INKS: true });
    });
    let kept = (chosen.drawer.as_deref(), open(&chosen, INKS));
    assert_eq!(kept, (Some(PAGES), true), "the person's choice");
    let wide = read(&|entry| entry["side_width"] = json!(9000.0));
    let bounds = |side_width| PanelLayout {
        side_width,
        ..wide.clone()
    };
    assert!(bounds(9000.0) != wide && wide.side_width > 300.0);
}

/// Which tab the panels of a window go by, on each path that changes its panes.
#[test]
fn the_panels_follow_the_tab_they_are_of() {
    let (book, other) = (Shared::default(), Shared::default());
    // The tabs of one window: the first is in the arrangement and shown.
    let begin = |tabs: usize| {
        let mut bench = arranged(&book, &other);
        let mut all = vec![bench.window];
        for _ in 1..tabs {
            let last = all.last().copied().expect("a tab");
            all.push(bench.session.open_tab(last));
        }
        bench.says(&book, all[0], Some("tally.view"));
        (bench, all)
    };
    let panes = |bench: &mut Bench, count: usize| {
        let shown = bench.session.shown_tab(bench.window).expect("a tab");
        (bench.run_in(shown, "window.panes", json!({ "count": count }))).expect("its panes");
    };
    type Way<'a> = &'a dyn Fn(&mut Bench, WindowId, WindowId);
    let ways: [(&str, Way<'_>); 4] = [
        ("its tab closes", &|bench, a, _| {
            _ = bench.session.close_window(a)
        }),
        ("its pane closes", &|bench, a, _| {
            (bench.run_in(a, "window.pane.close", json!({ "tab": a.0 }))).expect("closed");
        }),
        ("one pane", &|bench, _, b| {
            (bench.run_in(b, "window.panes", json!({ "count": 1 }))).expect("one");
        }),
        ("it moves out", &|bench, a, _| {
            assert!(bench.session.move_tab(a, None, None));
        }),
    ];
    for (way, goes) in ways {
        let (mut bench, tabs) = begin(2);
        let (a, b) = (tabs[0], tabs[1]);
        // With a word of its own: the word of a tab that closed goes with it, so without one the
        // panels would be the usual ones whomever they go by.
        bench.says(&other, b, Some("second.view"));
        let own = |bench: &Bench| !bench.session.drawer_shown(b, "tally.tray");
        panes(&mut bench, 2);
        bench.turn(b);
        assert!(
            bench.of_tally(b),
            "{way}: a press in the other pane moves the panels"
        );
        goes(&mut bench, a, b);
        assert!(own(&bench), "{way}: the panels of a tab nobody sees");
        if bench.session.view(a).is_some() {
            assert!(bench.of_tally(a), "{way}: its own word is lost");
        }
    }

    let (mut bench, tabs) = begin(1);
    let comes = bench.session.open_window();
    bench.says(&other, comes, Some("second.view"));
    assert!(bench.session.move_tab(comes, Some(tabs[0]), None));
    assert!(
        !bench.session.drawer_shown(comes, "tally.tray"),
        "a tab from another window comes without its panels"
    );

    let (mut bench, tabs) = begin(2);
    let (a, b) = (tabs[0], tabs[1]);
    let (one, two) = (file("panels-one", 1), file("panels-two", 1));
    bench.open(a, &one);
    bench.open(b, &two);
    bench.says(&book, b, Some("tally.view"));
    (bench.run_in(a, "view.link", json!({ "window": b.0 }))).expect("linked");
    bench.turn(b);
    bench.turn(a);
    (bench.run_in(a, "window.tab.differences", json!({}))).expect("compared");
    let tab = bench.session.shown_tab(a).expect("its tab");
    assert!(bench.session.is_differences(tab) && !bench.of_tally(tab));
    (bench.run_in(tab, "window.tab.differences", json!({}))).expect("back");
    assert_eq!(bench.session.shown_tab(a), Some(a));
    assert!(bench.of_tally(a));

    // The tab Differences in a pane beside the active one.
    panes(&mut bench, 2);
    (bench.run_in(a, "window.tab.differences", json!({}))).expect("compared");
    let tab = bench.session.shown_tab(a).expect("its tab");
    let beside = bench.session.panes(tab).iter().find(|pane| **pane != tab);
    let beside = *beside.expect("its other pane");
    bench.turn(beside);
    assert!(!bench.of_tally(beside), "the panels of the case");
    (bench.run_in(beside, "window.tab.differences", json!({ "on": false }))).expect("put away");
    assert!(bench.session.hidden(tab) && bench.session.shown_tab(a) == Some(beside));
    assert!(
        bench.of_tally(beside),
        "the panels of a comparison put away"
    );

    let (mut bench, tabs) = begin(4);
    let (a, b, c, d) = (tabs[0], tabs[1], tabs[2], tabs[3]);
    panes(&mut bench, 2);
    let beside = bench.session.panes(a)[1];
    bench.turn(beside);
    bench.session.glance(c);
    bench.session.glance(a);
    bench.session.glance(b);
    assert_eq!(bench.session.panes(b), [b, c], "the panes of the case");
    assert!(bench.of_tally(b), "a glance moves the panels");
    bench.turn(c);
    assert!(bench.of_tally(c), "a turn to a pane does");
    bench.session.close_window(d);
    assert!(bench.of_tally(c), "a hidden tab that closes does");
}

/// Every drawer of View's own.
fn drawers_of_view() -> Vec<&'static str> {
    let bench = bench(attended(&Shared::default()));
    let drawers = (bench.session.panels().iter()).filter(|panel| panel.is_drawer());
    drawers.map(|panel| panel.id).collect()
}

/// A panel to work in for those of `works`, a list to pick from for the others; `wide` is read in a
/// wide column.
fn faces(works: &'static [&'static str], wide: &'static str) -> impl Fn(&str) -> wire::PanelPlace {
    move |id| {
        let face = wire::PanelFace {
            wide: id == wide,
            ..Default::default()
        };
        match works.contains(&id) {
            true => wire::PanelPlace::Work(face),
            false => wire::PanelPlace::Source(face),
        }
    }
}

const TRAY: &str = "tally.tray";
const WELL: &str = "tally.well";
const ASK: &str = "tally.ask";

/// where the column is, by the arrangement and what belongs to it alone.
#[test]
fn the_column_is_in_an_arrangement_with_a_panel_to_work_in() {
    let (book, other) = (Shared::default(), Shared::default());
    let arranged = |works, hidden: &[&str]| {
        let mut bench = bench(arranged_as(&book, &other, hidden, &faces(works, "")));
        bench.says(&book, bench.window, Some("tally.view"));
        bench
    };
    let column = |bench: &Bench| bench.session.column(bench.window);
    assert!(!column(&arranged(&[], &[])), "lists to pick from alone");
    assert!(
        !column(&arranged(&["second.tray"], &["second.tray"])),
        "hidden by the declaration"
    );
    let asked = arranged(&[ASK], &[]);
    let offered = asked.session.drawers_offered(asked.window);
    assert!(offered.iter().all(|panel| panel.id != ASK));
    assert!(column(&asked), "its guest offers it nowhere");

    // Of the other extension.
    let mut bench = arranged(&["second.tray"], &[]);
    assert!(column(&bench));
    for on in [false, true] {
        (bench.run("app.extension", json!({ "id": "second", "on": on }))).expect("its switch");
        assert_eq!(column(&bench), on);
    }
    let away = json!({ "id": "second.tray", "shown": false });
    (bench.run("window.drawer.shown", away)).expect("put away");
    assert!(column(&bench), "by the person");
    bench.says(&book, bench.window, None);
    assert!(!column(&bench), "the usual arrangement");
}

/// which drawer stands in the column, and that only what somebody opened is stored.
#[test]
fn one_drawer_always_stands_in_the_column() {
    let (book, other) = (Shared::default(), Shared::default());
    let view = drawers_of_view();
    let all = || {
        bench(arranged_as(
            &book,
            &other,
            &view,
            &faces(&[TRAY, WELL, ASK], ""),
        ))
    };
    let (one, two) = (file("stands-one", 1), file("stands-two", 1));
    let mut bench = all();
    let a = bench.window;
    let b = bench.session.open_tab(a);
    bench.open(a, &one);
    bench.open(b, &two);
    bench.says(&book, a, Some("tally.view"));
    let stands = |bench: &Bench| bench.session.open_drawer(a).map(str::to_string);
    let stored = |bench: &Bench| {
        let entries = &bench.session.start_arrangement().arrangements;
        (entries.get("tally.view")).map(|entry| entry.layout.drawer.clone())
    };
    let run = |bench: &mut Bench, tab, id: &str, settings| {
        bench.run_in(tab, id, settings).expect("it runs");
        bench.poll();
    };
    let opens = |bench: &mut Bench, id: &str| {
        run(bench, a, "window.drawer", json!({ "id": id, "open": true }));
    };
    let pick = |bench: &mut Bench, tab, id: &str| run(bench, tab, "tool.pick", json!({ "id": id }));
    let some = |id: &str| Some(id.to_string());

    // Nobody chose: the first, and nothing is written for it, nor by what asks to shut it.
    assert_eq!((stands(&bench), stored(&bench)), (some(TRAY), None));
    for (id, settings) in [
        ("window.drawer", json!({ "id": TRAY })),
        ("window.drawer", json!({ "id": TRAY, "open": false })),
        ("panel.show", json!({ "id": TRAY, "shown": false })),
    ] {
        run(&mut bench, a, id, settings);
        assert_eq!((stands(&bench), stored(&bench)), (some(TRAY), None), "{id}");
    }

    // One its guest offers, then no more, then again.
    pick(&mut bench, a, "tally.mark");
    open(&book).asked_in = Some(a);
    bench.poll();
    opens(&mut bench, ASK);
    assert_eq!(
        (stands(&bench), stored(&bench)),
        (some(ASK), Some(some(ASK)))
    );
    for (offers, now) in [(None, TRAY), (Some(a), ASK)] {
        open(&book).asked_in = offers;
        bench.poll();
        assert_eq!(
            (stands(&bench), stored(&bench)),
            (some(now), Some(some(ASK)))
        );
    }

    // One by a tool, which is put down in this tab, then in the other one, in the usual arrangement.
    for drawer in [WELL, ASK] {
        opens(&mut bench, drawer);
        for by in [a, b] {
            bench.turn(by);
            pick(&mut bench, by, HAND);
            bench.turn(a);
            bench.poll();
            assert_eq!(
                (stands(&bench), stored(&bench)),
                (some(TRAY), Some(some(drawer)))
            );
            bench.turn(by);
            pick(&mut bench, by, "tally.mark");
            bench.turn(a);
            bench.poll();
            assert_eq!(stands(&bench), some(drawer), "back with its tool");
        }
    }
    // Put away while another one stands for it, it is stored no more.
    pick(&mut bench, a, HAND);
    run(
        &mut bench,
        a,
        "panel.show",
        json!({ "id": ASK, "shown": false }),
    );
    assert_eq!((stands(&bench), stored(&bench)), (some(TRAY), None));

    // View's Pages ticked takes no place, whether nothing is stored or what is stored waits.
    pick(&mut bench, a, "tally.mark");
    for waits in [None, Some(WELL)] {
        if let Some(waits) = waits {
            opens(&mut bench, waits);
            pick(&mut bench, a, HAND);
        }
        let ticks = |on: bool| json!({ "id": PAGES, "shown": on });
        run(&mut bench, a, "window.drawer.shown", ticks(true));
        let at_hand = bench.session.drawers_at_hand(a);
        assert_eq!(at_hand[0].id, PAGES, "its tab is the first");
        assert_eq!(
            (stands(&bench), stored(&bench)),
            (some(TRAY), Some(waits.map(str::to_string)))
        );
        run(&mut bench, a, "window.drawer.shown", ticks(false));
    }
    // The one that stands taken away: the first of the rest.
    run(
        &mut bench,
        a,
        "window.drawer.shown",
        json!({ "id": TRAY, "shown": false }),
    );
    assert_eq!(stands(&bench), some("second.tray"));

    // A hidden one goes with its tab once another is opened.
    let at_hand = |bench: &Bench| {
        let drawers = bench.session.drawers_at_hand(a).into_iter();
        drawers.map(|drawer| drawer.id).collect::<Vec<_>>()
    };
    opens(&mut bench, PAGES);
    assert_eq!(
        (stands(&bench), at_hand(&bench)),
        (some(PAGES), vec![PAGES, "second.tray"])
    );
    opens(&mut bench, "second.tray");
    assert_eq!(at_hand(&bench), ["second.tray"]);

    // A command said in the very turn that says the arrangement.
    let mut bench = all();
    let window = bench.window;
    let run = Invocation {
        id: "window.drawer".to_string(),
        settings: json!({ "id": "second.tray", "open": true }),
    };
    let run = WindowRequest::Run {
        window: Some(window),
        run,
    };
    open(&book).asks.push(run);
    bench.says(&book, window, Some("tally.view"));
    let mut cx = RunContext::new(&mut bench.session, None, &bench.jobs);
    assert!(bench.r.registry().run_asked(&mut cx));
    bench.poll();
    assert_eq!(bench.session.open_drawer(window), Some("second.tray"));
}



#[test]
fn a_column_with_no_tab_gives_the_rail_back() {
    let (book, other) = (Shared::default(), Shared::default());
    let ids = |drawers: Vec<&PanelSpec>| drawers.iter().map(|panel| panel.id).collect::<Vec<_>>();
    let looks = |bench: &Bench, tab: WindowId| {
        let session = &bench.session;
        let drawers = session.drawers_at_hand(tab);
        let stands = session.stands_among(tab, &drawers);
        assert_eq!(stands, session.open_drawer(tab));
        let width = session.drawer_width(tab);
        (session.column(tab), ids(drawers), stands, width)
    };
    let mut hidden = drawers_of_view();
    hidden.extend([TRAY, WELL, "second.tray"]);
    let gate = Gate::default();
    let mut r = arranged_as(&book, &other, &hidden, &faces(&[ASK], ""));
    let sheet = slow(&mut r, "railed", &gate, &Gate::opened());
    let mut bench = bench(r);
    let (one, two) = (file("rails-one", 1), file("rails-two", 1));
    let a = bench.window;
    let b = bench.session.open_tab(a);
    bench.open(a, &one);
    bench.open(b, &two);
    bench.turn(a);
    bench
        .run("tool.pick", json!({ "id": "tally.mark" }))
        .expect("the tool of its panel");
    bench.poll();
    let (_, usual, _, left) = looks(&bench, a);
    assert!(usual.contains(&PAGES) && !usual.contains(&ASK));
    for tab in [a, b] {
        bench.says(&book, tab, Some("tally.view"));
    }
    let entry = |bench: &Bench| {
        let forms = &bench.session.start_arrangement().arrangements;
        forms.get("tally.view").cloned()
    };

    // No panel offered: nothing stands open, as in the usual arrangement, and nothing is written.
    assert_eq!(looks(&bench, a), (false, usual.clone(), None, left));
    assert_eq!(entry(&bench), None);

    // Offered: the column, where the person opens it and gives it a width.
    open(&book).asked_in = Some(a);
    bench.poll();
    let opens = |id: &str| json!({ "id": id, "open": true });
    let wide = |width: f64| json!({ "place": "drawer", "width": width });
    bench.run("window.drawer", opens(ASK)).expect("open");
    bench.run("window.width", wide(333.0)).expect("wide");
    bench.poll();
    let column = (true, vec![ASK], Some(ASK), 333.0);
    assert_eq!(looks(&bench, a), column);
    let kept = entry(&bench);

    // A file it is not offered for: the rail, and a drawer opened there is the usual arrangement's.
    bench.turn(b);
    bench.poll();
    assert_eq!(looks(&bench, b), (false, usual.clone(), None, left));
    bench
        .run_in(b, "window.drawer", opens(PAGES))
        .expect("open");
    bench.run_in(b, "window.width", wide(222.0)).expect("wide");
    bench.poll();
    assert_eq!(looks(&bench, b), (false, usual.clone(), Some(PAGES), 222.0));
    let start = &bench.session.start_arrangement().layout;
    let now = (start.drawer.as_deref(), start.drawer_width);
    assert_eq!(now, (Some(PAGES), 222.0));
    assert_eq!(entry(&bench), kept, "nothing of the column is stored over");

    // Reset Arrangement there is of the rail's drawers; the column waits with what it had.
    bench
        .run_in(b, "window.arrangement.reset", json!({}))
        .expect("reset");
    bench.poll();
    let begins = PanelLayout::defaults(bench.session.panels());
    assert_ne!(
        (Some(PAGES), 222.0),
        (begins.drawer.as_deref(), begins.drawer_width)
    );
    let reset = (begins.drawer.as_deref(), begins.drawer_width);
    let (rail, _, stands, width) = looks(&bench, b);
    assert_eq!((rail, (stands, width)), (false, reset));
    bench
        .run_in(b, "window.drawer", opens(PAGES))
        .expect("open");

    // And one after it for which it is offered.
    bench.turn(a);
    bench.poll();
    assert_eq!(looks(&bench, a), column);

    // While a file opens in its tab, what was before stays; the rail comes with the file.
    let path = json!({ "path": sheet.0.to_str().expect("a path of Unicode") });
    bench.run("file.open", path).expect("it opens");
    gate.reached();
    open(&book).asked_in = None;
    bench.poll();
    assert!(bench.session.view(a).expect("its view").opening());
    assert!(bench.session.column(a), "no blink of the rail");
    gate.open();
    bench.session.settle(&bench.jobs);
    let (column_now, _, stands, _) = looks(&bench, a);
    assert_eq!((column_now, stands), (false, Some(PAGES)));
    open(&book).asked_in = Some(a);
    bench.poll();
    assert_eq!(looks(&bench, a), column);

    // Its guest fails: the usual arrangement, as before.
    open(&book).fault = Some("guest.panel");
    _ = bench.sheet_in(a);
    bench.poll();
    assert!(bench.session.extension_stopped("tally"));
    assert!(!bench.session.column(a));
    assert!(
        bench
            .session
            .drawers_at_hand(a)
            .iter()
            .any(|panel| panel.id == PAGES)
    );
}



#[test]
fn the_panels_go_back_with_the_pane() {
    let (book, other) = (Shared::default(), Shared::default());
    let mut bench = bench(arranged_as(&book, &other, &[TRAY], &faces(&[], "")));
    let (one, two) = (file("back-one", 1), file("back-two", 1));
    let a = bench.window;
    let b = bench.session.open_tab(a);
    bench.open(a, &one);
    bench.open(b, &two);
    bench.turn(a);
    bench.session.set_panes(a, 2);
    bench.session.refreshed();
    bench.says(&book, a, Some("tally.view"));
    let usual = |bench: &Bench| bench.session.drawer_shown(b, TRAY);
    assert!(!usual(&bench), "the arrangement of the left pane's file");

    let tab = bench.session.open_tab(a);
    bench.turn(tab);
    let gone =
        std::env::temp_dir().join(format!("ifpdf-view-back-gone-{}.pdf", std::process::id()));
    let path = json!({ "path": gone.to_str().expect("a path of Unicode") });
    bench.run_in(tab, "file.open", path).expect("it begins");
    bench.session.settle(&bench.jobs);
    bench.turn(b);
    assert!(usual(&bench), "the tab that came has the usual one");
    bench.session.close_window(tab);
    assert_eq!(bench.session.panes(b), [a, b]);
    assert!(!usual(&bench));
}



#[test]
fn a_column_goes_with_its_last_tab() {
    let (book, other) = (Shared::default(), Shared::default());
    let mut hidden = drawers_of_view();
    hidden.extend([TRAY, WELL]);
    let works = faces(&["second.tray", ASK], "");
    let mut bench = bench(arranged_as(&book, &other, &hidden, &works));
    let window = bench.window;
    bench.says(&book, window, Some("tally.view"));
    let at_hand = |bench: &Bench| {
        let drawers = bench.session.drawers_at_hand(window);
        drawers.iter().map(|panel| panel.id).collect::<Vec<_>>()
    };
    assert!(bench.session.column(window), "one of two");
    assert_eq!(at_hand(&bench), ["second.tray"]);
    for shown in [false, true] {
        let away = json!({ "id": "second.tray", "shown": shown });
        bench.run("window.drawer.shown", away).expect("put away");
        bench.poll();
        assert_eq!(bench.session.column(window), shown);
        assert_eq!(at_hand(&bench).contains(&PAGES), !shown);
    }

    // The arrangement of the second, its column with the panel of the first alone.
    let works = faces(&[ASK], "");
    let mut bench = crate::bench(arranged_as(&book, &other, &[], &works));
    let window = bench.window;
    bench
        .run("tool.pick", json!({ "id": "tally.mark" }))
        .expect("the tool of its panel");
    open(&book).asked_in = Some(window);
    bench.says(&other, window, Some("second.view"));
    let drawers = at_hand(&bench);
    for id in drawers.iter().filter(|id| **id != ASK) {
        let away = json!({ "id": id, "shown": false });
        bench.run("window.drawer.shown", away).expect("put away");
    }
    bench.poll();
    assert_eq!(
        (bench.session.column(window), at_hand(&bench)),
        (true, vec![ASK])
    );
    open(&book).fault = Some("guest.panel");
    _ = bench.sheet_in(window);
    bench.poll();
    assert!(bench.session.extension_stopped("tally"));
    assert!(!bench.session.column(window));
    assert!(at_hand(&bench).contains(&PAGES));
}

/// on the tab Differences a drawer of an extension that waits for nothing stays open
/// as a tool is taken; and the first drawer is one with something for the kind of the file.
#[test]
fn a_drawer_stays_on_the_differences_and_goes_by_the_kind() {
    let (book, other) = (Shared::default(), Shared::default());
    let mut bench = arranged(&book, &other);
    let (one, two) = (file("compares-one", 1), file("compares-two", 1));
    let a = bench.window;
    let b = bench.session.open_tab(a);
    bench.open(a, &one);
    bench.open(b, &two);
    (bench.run_in(a, "window.drawer", json!({ "id": "second.tray" }))).expect("open");
    (bench.run_in(a, "view.link", json!({ "window": b.0 }))).expect("linked");
    (bench.run_in(a, "window.tab.differences", json!({}))).expect("compared");
    let tab = bench.session.shown_tab(a).expect("its tab");
    assert_eq!(bench.session.panes(tab), [tab], "the only pane");
    for tool in [ifpdf_view_commands::METER, HAND] {
        (bench.run_in(tab, "tool.pick", json!({ "id": tool }))).expect("its tool");
        let drawers = [
            bench.layout(tab).drawer,
            bench.session.start_arrangement().layout.drawer.clone(),
        ];
        assert_eq!(drawers, ["second.tray"; 2].map(|id| Some(id.to_string())));
    }

    let mut r = arranged_as(&book, &other, &[], &faces(&[TRAY], ""));
    let gate = Gate::opened();
    let sheet = slow(&mut r, "kind", &gate, &gate);
    let mut bench = crate::bench(r);
    let window = bench.window;
    bench.says(&book, window, Some("tally.view"));
    let first = bench.session.open_drawer(window).map(str::to_string);
    let first = first.expect("with no document the first of all");
    bench.open(window, &sheet);
    let now = bench.session.open_drawer(window).expect("one stands");
    assert!(now != first && !bench.session.drawer_has(window, &first));
}

/// what an attendant goes by is the drawer that stands, and it is called once more
/// after another one does.
#[test]
fn an_attendant_hears_which_drawer_stands() {
    let (book, other) = (Shared::default(), Shared::default());
    let mut hidden = drawers_of_view();
    hidden.extend([TRAY, WELL]);
    let places = faces(&[ASK, "second.tray"], "");
    let mut bench = bench(arranged_as(&book, &other, &hidden, &places));
    let window = bench.window;
    bench.session.settle(&bench.jobs);
    bench.says(&book, window, Some("tally.view"));
    let sees = |bench: &Bench, id| bench.session.in_sight(window, id);
    assert_eq!(
        [ASK, "second.tray"].map(|id| sees(&bench, id)),
        [false, true]
    );
    assert_eq!(open(&book).sees, [], "called before it was settled");
    let due = bench.session.wake_at_but_map();
    assert!(due.is_some_and(|at| at <= Instant::now()), "one round more");
    bench.session.settle(&bench.jobs);
    assert_eq!(open(&book).sees, [window]);
    let due = bench.session.wake_at_but_map();
    assert!(due.is_none_or(|at| at > Instant::now()), "and no more");

    // The one stored is asked once a round, and no other.
    let opens = json!({ "id": ASK, "open": true });
    bench
        .run("tool.pick", json!({ "id": "tally.mark" }))
        .expect("its tool");
    bench.run("window.drawer", opens).expect("open");
    open(&book).asked_in = Some(window);
    bench.session.settle(&bench.jobs);
    open(&book).offers.clear();
    bench.poll();
    assert_eq!(open(&book).offers, [(ASK.to_string(), window.0)]);

    // Offered no more and then put away, it takes nothing from the one that stands.
    open(&book).asked_in = None;
    bench.session.settle(&bench.jobs);
    assert_eq!(open(&book).sees, [window]);
    let away = json!({ "id": ASK, "shown": false });
    bench.run("panel.show", away).expect("put away");
    bench.poll();
    assert_eq!(open(&book).sees, [window], "it never left");

    // Settled in one go, the round more is in it.
    let (book, other) = (Shared::default(), Shared::default());
    let mut bench = crate::bench(arranged_as(&book, &other, &hidden, &places));
    bench.session.settle(&bench.jobs);
    let said = (bench.window, Some("tally.view"));
    open(&book).arranges.push(said);
    bench.session.settle(&bench.jobs);
    assert_eq!(open(&book).sees, [bench.window]);
}

/// the column has a width of its own, the first by its panels, then the person's.
#[test]
fn the_column_has_a_width_of_its_own() {
    let (book, other) = (Shared::default(), Shared::default());
    let places = faces(&[TRAY], "second.tray");
    let mut bench = bench(arranged_as(&book, &other, &[], &places));
    let declared = serde_json::to_value(bench.session.start_arrangement()).expect("JSON");
    let window = bench.window;
    bench.says(&book, window, Some("tally.view"));
    // An entry a person's change left before the column had a width.
    let entry = serde_json::to_value(NamedLayout {
        layout: PanelLayout {
            side_width: 300.0,
            ..bench.layout(window)
        },
        column_width: None,
        chosen: Default::default(),
    });
    let entry = entry.expect("JSON");
    assert_eq!(
        (entry["drawer_width"].as_f64(), entry.get("column_width")),
        (Some(240.0), None)
    );
    let mut stored = declared;
    stored["arrangements"] = json!({ "tally.view": entry });
    let stored = serde_json::from_value(stored).expect("the stored form");
    bench.session.set_start_arrangement(stored);
    let window = bench.session.open_window();
    bench.window = window;
    bench.says(&book, window, Some("tally.view"));
    assert_eq!(bench.layout(window).side_width, 300.0, "the entry");

    let width = |bench: &Bench| bench.session.drawer_width(window);
    assert_eq!(width(&bench), 360.0, "a panel is read in a wide column");
    for (on, now) in [(false, 240.0), (true, 360.0)] {
        (bench.run("app.extension", json!({ "id": "second", "on": on }))).expect("its switch");
        assert_eq!(width(&bench), now);
    }
    let sets = |bench: &mut Bench, width: f64| {
        let settings = json!({ "place": "drawer", "width": width });
        bench.run("window.width", settings).expect("a width");
    };
    let [_, _, most] = COLUMN_WIDTH;
    for (asked, now) in [(400.0, 400.0), (9000.0, most)] {
        sets(&mut bench, asked);
        assert_eq!(
            (width(&bench), bench.layout(window).drawer_width),
            (now, 240.0)
        );
    }
    let start = bench.session.start_arrangement();
    let written = serde_json::to_string(start).expect("JSON");
    assert_eq!(
        serde_json::from_str::<Arrangement>(&written).expect("read"),
        *start
    );
    assert_eq!(start.arrangements["tally.view"].column_width, Some(most));

    (bench.run("window.arrangement.reset", json!({}))).expect("back");
    let entries = |bench: &Bench| bench.session.start_arrangement().arrangements.len();
    assert_eq!((width(&bench), entries(&bench)), (360.0, 0));
    sets(&mut bench, 400.0);
    assert_eq!(
        (width(&bench), entries(&bench)),
        (400.0, 1),
        "this width alone"
    );

    bench.says(&book, window, None);
    let [_, _, most] = DRAWER_WIDTH;
    for (asked, now) in [(400.0, 400.0), (9000.0, most)] {
        sets(&mut bench, asked);
        assert_eq!(width(&bench), now, "at the left");
    }
}

/// Tells the files given to it in its turn, which says that nothing changed.
struct Opens(Arc<Mutex<Vec<PathBuf>>>);

impl Attendant for Opens {
    fn turn(&mut self, cx: &mut Attending<'_>) -> Turn {
        let opened = std::mem::take(&mut *self.0.lock().expect("whole"));
        for path in opened {
            cx.file_opened(path);
        }
        Turn::default()
    }
}

/// a file an attendant tells goes first in the recent files, and the
/// poll answers that something shown changed though its turn does not; one that the window's command of
/// files does not take is passed by, and the poll answers that nothing did.
#[test]
fn a_file_told_is_recent() {
    let opened = Arc::new(Mutex::new(Vec::new()));
    let mut r = Registrar::new();
    r.add(&ViewWithout(&[])).expect("View registers");
    r.program_attendant("opens", Box::new(Opens(Arc::clone(&opened))))
        .expect("an id of its own");
    r.edges(Edges {
        files: Some(Files {
            command: "file.open".to_string(),
            extensions: vec!["txt".to_string()],
        }),
        ..Edges::default()
    });
    let mut bench = bench(r);
    bench.session.settle(&bench.jobs);
    let [basil, mint, other] =
        ["basil.txt", "mint.TXT", "notes.md"].map(|name| std::env::temp_dir().join(name));
    let mut tell = |files: &[&PathBuf]| {
        *opened.lock().expect("whole") = files.iter().copied().cloned().collect();
        let shown = bench.poll();
        (shown, bench.session.recent().files().to_vec())
    };
    let listed = [&mint, &basil].map(|path| path.to_str().expect("Unicode").to_string());
    assert_eq!(tell(&[&basil, &other, &mint]), (true, listed.to_vec()));
    assert_eq!(tell(&[&other]), (false, listed.to_vec()));
}
