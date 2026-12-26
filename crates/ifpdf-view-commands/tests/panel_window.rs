//! a panel's own window, its state in the session and the
//! news of it, written with public items alone.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use ifpdf_view_commands::jobs::Jobs;
use ifpdf_view_commands::{
    AbsentRow, Attendant, Attending, Availability, Command, CommandId, Error, News, NoOutput,
    Registrar, RunContext, Session, Spec, Text, Turn, Unavailable, ViewWithout, WindowId,
    WindowRequest,
};
use ifpdf_view_extension as wire;
use serde_json::{Value, json};

/// The panel with a window of its own, and one with none.
const WIDE: &str = "atlas.wide";
const FLAT: &str = "atlas.flat";

/// What a test and an extension's own part share.
#[derive(Default)]
struct Notes {
    news: Vec<News>,
    /// Asked at the next turn.
    asks: Vec<WindowRequest>,
    panics: bool,
    /// The extensions that cannot be used.
    held: Vec<&'static str>,
}

type Shared = Arc<Mutex<Notes>>;

fn open(notes: &Shared) -> MutexGuard<'_, Notes> {
    notes.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The guest of `id`, with the atlas' panels where it is that.
struct Plain(&'static str);

impl wire::Guest for Plain {
    fn declare(&self) -> wire::Declaration {
        let id = self.0;
        let panel = |panel: &str, window: Option<wire::OwnWindow>| wire::PanelDecl {
            id: panel.to_string(),
            place: wire::PanelPlace::Side,
            contexts: Vec::new(),
            full_mode: false,
            title: format!("panel-{}", panel.replace('.', "-")),
            window,
        };
        let command = "atlas.open".to_string();
        let panels = match id {
            "atlas" => vec![
                panel(WIDE, Some(wire::OwnWindow { command })),
                panel(FLAT, None),
            ],
            _ => Vec::new(),
        };
        wire::Declaration {
            about: wire::About {
                id: id.to_string(),
                version: "1.0".to_string(),
                name: format!("{id}-name"),
                about: format!("{id}-name"),
                ..Default::default()
            },
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: format!(
                    "{id}-name = Atlas\npanel-{id}-wide = Wide\npanel-{id}-flat = Flat\n\
                     command-{id}-open = Open\n"
                ),
            }],
            panels,
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        _: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(wire::Response::Done)
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
struct Which {
    on: bool,
}

/// `atlas.open`: its panel in a window of its own, or back.
struct Open;

impl Command for Open {
    type Settings = Which;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(CommandId::new("atlas.open"))
    }

    fn run(&self, cx: &mut RunContext<'_>, Which { on }: Which) -> Result<NoOutput, Error> {
        let window = cx.window().ok_or(Error::new("command.window"))?;
        let panel = WIDE;
        cx.request(WindowRequest::PanelWindow { window, panel, on });
        // The command's own answer sees the state it asked for.
        assert_eq!(cx.session().panel_window(window, WIDE), on);
        Ok(NoOutput {})
    }
}

struct Watch(Shared);

impl Attendant for Watch {
    fn news(&mut self, _: &mut Attending<'_>, news: News) {
        // The focus and the inks are no matter here.
        if !matches!(news, News::Focused { .. } | News::Inks { .. }) {
            open(&self.0).news.push(news);
        }
    }

    fn turn(&mut self, cx: &mut Attending<'_>) -> Turn {
        let (asks, panics) = {
            let mut notes = open(&self.0);
            (std::mem::take(&mut notes.asks), notes.panics)
        };
        assert!(!panics, "a page torn");
        asks.into_iter().for_each(|request| cx.request(request));
        Turn::default()
    }
}

struct Held(Shared);

impl Availability for Held {
    fn unavailable(&self, id: &str) -> Option<Unavailable> {
        (open(&self.0).held.contains(&id)).then(|| Unavailable {
            reason: Text::Plain("out of print".to_string()),
            more: None,
            action: None,
        })
    }

    fn absent(&self) -> Vec<AbsentRow> {
        Vec::new()
    }

    fn revision(&self) -> u64 {
        open(&self.0).held.len() as u64
    }
}

struct Bench {
    r: Registrar,
    session: Session,
    jobs: Jobs,
    window: WindowId,
    atlas: Shared,
    other: Shared,
}

impl Bench {
    /// Two modules, each with an attendant, and a window with the page `page.pdf` told.
    fn new() -> Bench {
        let mut r = Registrar::new();
        r.add(&ViewWithout(&[])).expect("View registers");
        let (atlas, other) = (Shared::default(), Shared::default());
        for (id, notes) in [("atlas", &atlas), ("other", &other)] {
            let own = Arc::clone(notes);
            r.guest_module_with(
                Arc::new(move || Box::new(Plain(id))),
                Box::new(move |r| {
                    if id == "atlas" {
                        r.command(Open)?;
                    }
                    r.attendant(Box::new(Watch(own)))
                }),
            )
            .expect("the module registers");
        }
        r.availability(Arc::new(Held(Arc::clone(&atlas))))
            .expect("it answers for the extensions");
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        r.give_points(&mut session).expect("the points hold");
        let window = session.open_window();
        session.set_area(window, 200.0, 200.0, 1.0);
        let jobs = Jobs::new(2, None);
        let mut bench = Bench {
            r,
            session,
            jobs,
            window,
            atlas,
            other,
        };
        let page = ifpdf_view_document::testing::inks_pdf();
        let path = format!("ifpdf-view-panel-window-{}.pdf", NEXT.next());
        let path = std::env::temp_dir().join(path);
        std::fs::write(&path, page).expect("the file is written");
        bench.run("file.open", json!({ "path": path }));
        let start = Instant::now();
        while bench.session.busy() {
            assert!(start.elapsed() < Duration::from_secs(60), "it opens");
            bench.session.poll(&bench.jobs);
            std::thread::sleep(Duration::from_millis(1));
        }
        let _ = std::fs::remove_file(path);
        bench.heard();
        open(&bench.other).news.clear();
        bench
    }

    /// Runs a command in the window: what the Window is asked.
    fn run(&mut self, id: &str, settings: Value) -> Vec<WindowRequest> {
        let mut cx = RunContext::new(&mut self.session, Some(self.window), &self.jobs);
        (self.r.registry().run_json(&mut cx, id, settings)).expect("the command runs");
        cx.take_requests()
    }

    /// One poll, and what was asked of the Window since.
    fn poll(&mut self) -> Vec<WindowRequest> {
        self.session.poll(&self.jobs);
        let mut cx = RunContext::new(&mut self.session, None, &self.jobs);
        self.r.registry().run_asked(&mut cx);
        cx.take_requests()
    }

    /// The news the atlas was told by the end of the next poll.
    fn heard(&mut self) -> Vec<News> {
        self.session.poll(&self.jobs);
        std::mem::take(&mut open(&self.atlas).news)
    }

    fn shows(&self) -> bool {
        self.session.panel_window(self.window, WIDE)
    }

    fn asks(&self, panel: &'static str, on: bool) -> WindowRequest {
        let window = self.window;
        WindowRequest::PanelWindow { window, panel, on }
    }

    fn news(&self, on: bool) -> News {
        let (window, panel) = (self.window, WIDE);
        News::PanelWindow { window, panel, on }
    }

    /// Opened by the command, and told.
    fn opened(&mut self) {
        let on = self.asks(WIDE, true);
        assert_eq!(self.run("atlas.open", json!({ "on": true })), [on]);
        assert!(self.shows());
        assert_eq!(self.heard(), [self.news(true)]);
    }
}

/// A number for each file of this binary.
struct Next(std::sync::atomic::AtomicU32);
static NEXT: Next = Next(std::sync::atomic::AtomicU32::new(0));

impl Next {
    fn next(&self) -> String {
        let n = self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        format!("{}-{n}", std::process::id())
    }
}

/// however it opens and closes, the session's state is that from the request on, its attendant
/// is told each change once, in order, and no other extension's is.
#[test]
fn a_panels_own_window_and_its_news() {
    let mut it = Bench::new();
    let (on, off) = (it.asks(WIDE, true), it.asks(WIDE, false));
    let window = it.window;

    // By the command; asked again, it is brought to the front and is no news.
    it.opened();
    assert_eq!(
        it.run("atlas.open", json!({ "on": true })),
        std::slice::from_ref(&on)
    );
    assert_eq!((it.shows(), it.heard()), (true, Vec::new()));
    let closed = it.run("atlas.open", json!({ "on": false }));
    assert_eq!((closed, it.shows()), (vec![off.clone()], false));
    assert_eq!(it.heard(), [it.news(false)]);

    // By the attendant; closed by the person.
    open(&it.atlas).asks.push(on.clone());
    assert_eq!((it.poll(), it.shows()), (vec![on.clone()], true));
    assert_eq!(it.heard(), [it.news(true)]);
    let due = |it: &Bench| (it.session.wake_at()).is_some_and(|at| at <= Instant::now());
    assert!(!due(&it));
    it.session.panel_window_closed(window, WIDE);
    assert!(!it.shows());
    // Nothing else brings the poll that tells it.
    assert!(due(&it) && it.session.busy());
    assert_eq!(it.heard(), [it.news(false)]);
    assert!(!due(&it) && !it.session.busy());

    // By the switch: told before `Off`, the Window asked to close it; none opens while it is off.
    it.opened();
    let switch = |on: bool| json!({ "id": "atlas", "on": on });
    assert_eq!(
        it.run("app.extension", switch(false)),
        std::slice::from_ref(&off)
    );
    assert!(!it.shows());
    assert_eq!(it.heard(), [it.news(false), News::Off]);
    let mut cx = RunContext::new(&mut it.session, Some(window), &it.jobs);
    cx.request(on.clone());
    assert_eq!(cx.take_requests(), [], "its extension is off");
    assert!(!it.shows());
    it.run("app.extension", switch(true));
    it.heard();

    // By an answer that it cannot be used.
    it.opened();
    open(&it.atlas).held.push("atlas");
    assert_eq!((it.poll(), it.shows()), (vec![off.clone()], false));
    assert_eq!(it.heard(), [it.news(false), News::Off]);
    open(&it.atlas).held.clear();
    it.poll();
    it.heard();

    // A panel that declares no window, one nobody has, a window that is gone.
    let nobodys = it.asks("nobody.wide", true);
    let gone = WindowRequest::PanelWindow {
        window: WindowId(99),
        panel: WIDE,
        on: true,
    };
    for request in [it.asks(FLAT, true), nobodys, gone] {
        let mut cx = RunContext::new(&mut it.session, Some(window), &it.jobs);
        cx.request(request.clone());
        assert_eq!(cx.take_requests(), [], "{request:?}");
    }
    assert!(!it.session.panel_window(window, FLAT));
    assert_eq!(it.heard(), []);

    // With its document window: told before that is.
    it.opened();
    it.session.open_window();
    let document = (it.session.view(window).and_then(|view| view.document())).expect("a document");
    assert!(it.session.close_window(window));
    assert!(!it.shows());
    let news = [
        it.news(false),
        News::Closed { window, document },
        News::WindowClosed { window },
    ];
    assert_eq!(it.heard(), news);

    let others = std::mem::take(&mut open(&it.other).news);
    let windows = |news: &News| matches!(news, News::PanelWindow { .. });
    assert!(!others.iter().any(windows), "{others:?}");
}

/// a panic of the extension closes its panel's window, and nobody is told.
#[test]
fn a_panic_closes_a_panels_own_window_untold() {
    let mut it = Bench::new();
    it.opened();
    open(&it.atlas).panics = true;
    assert_eq!(it.poll(), [it.asks(WIDE, false)]);
    assert!(!it.shows());
    assert_eq!(it.heard(), []);
    let on = it.asks(WIDE, true);
    let mut cx = RunContext::new(&mut it.session, Some(it.window), &it.jobs);
    cx.request(on);
    assert_eq!(cx.take_requests(), [], "it is stopped");
}
