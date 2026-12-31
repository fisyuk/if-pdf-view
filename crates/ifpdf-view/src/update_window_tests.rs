//! the window of the updates over a session with a source in
//! memory: what stands in it in each state, and what each control asks.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ed25519_dalek::{Signer as _, SigningKey};
use ifpdf_view_commands::jobs::Jobs;
use ifpdf_view_commands::updates::{
    Commits, Desktop, Handed, Portal, Prepared, Refusal, Replaces, Setup, UpdateCommands,
    UpdateState,
};
use ifpdf_view_commands::{
    Invocation, Language, Registrar, RunContext, Sandbox, Session, ViewExtension, WindowId, reopen,
};
use ifpdf_view_drawing::EngineRender;
use ifpdf_view_host::Documents as _;
use ifpdf_view_updates::https::Blocked;
use ifpdf_view_updates::replace::{Own, Reason, Uninstall, Way};
use ifpdf_view_updates::signed::{Description, News, Package, Program, compose, signed_bytes};
use ifpdf_view_updates::{Asked as Told, Newest, Source, SourceError, Stop, System, Take, hex};
use masonry::accesskit::{Action, ActionRequest, TreeId};
use masonry::core::WidgetId;
use masonry::widgets::Flex;
use masonry_testing::{TestHarness, TestHarnessParams, assert_render_snapshot};
use serde_json::json;
use sha2::{Digest as _, Sha256};

use super::{Asked, BUTTONS, Line, MARGIN, SIZE, State, act, in_bundle, of_flatpak, refresh, root};
use crate::menu::{Item, Platform};
use crate::settings_window::WINDOW;
use crate::shell::{Input, OpenFrom, Shell};
use crate::testing::default_property_set;
use crate::view::tests::{File, Stub, three_pages};

const BYTES: &[u8] = b"the package of the update";

/// A source that always answers alike.
#[derive(Clone, Default)]
struct Fixed {
    newest: Option<(&'static str, u32, Option<&'static str>)>,
    /// In place of the newest build, of the line, of the file.
    refused: [Option<SourceError>; 3],
    line: Option<&'static str>,
    /// The file stops after ten bytes and waits for the stop.
    held: bool,
    /// Set: what the next check gets in place of the newest build.
    cut: Arc<Mutex<Option<SourceError>>>,
    /// The way of this copy; none: by hand without a reason.
    way: Option<Way>,
}

fn key() -> SigningKey {
    SigningKey::from_bytes(&[9; 32])
}

fn news(name: &str, number: u32, text: String) -> News {
    News {
        name: name.to_string(),
        dated: (number, "2027-01-10".to_string()),
        text,
    }
}

fn entry(title: &str) -> String {
    format!(
        "---\nkind: new\n---\n\n## en: {title}\n\nWhat {title} does.\n\n## ru: Ж {title}\n\nЧто делает {title}.\n"
    )
}

impl Source for Fixed {
    fn newest(&self, asked: &Told<'_>, _: &Stop) -> Result<Option<Newest>, SourceError> {
        if let Some(error) = self.cut.lock().unwrap().clone() {
            return Err(error);
        }
        if let Some(error) = &self.refused[0] {
            return Err(error.clone());
        }
        let Some((version, number, needs)) = self.newest else {
            return Ok(None);
        };
        let description = Description {
            format: 1,
            product: asked.product.to_string(),
            channel: asked.channel.to_string(),
            system: asked.system.name().to_string(),
            version: version.to_string(),
            number,
            day: "2027-01-14".to_string(),
            needs: needs.map(str::to_string),
            ostree: Some(SIGNED.to_string()),
            file: Package {
                path: format!("test-view/{version}-{number}/package.dmg"),
                size: BYTES.len() as u64,
                sha256: hex(&Sha256::digest(BYTES)),
            },
            program: Program {
                size: BYTES.len() as u64,
                sha256: hex(&Sha256::digest(BYTES)),
            },
            news: vec![
                news("2027/old.md", 100, entry("Old")),
                news("2027/new.md", 101, entry("New")),
                news("2027/broken.md", 102, "no entry".to_string()),
            ],
        };
        let description = serde_json::to_vec(&description).unwrap();
        let signature = key().sign(&signed_bytes(&description)).to_bytes();
        Ok(Some(compose(&signature, &description).into()))
    }

    fn before(
        &self,
        _: &Told<'_>,
        _: &Description,
        _: &Stop,
    ) -> Result<Option<String>, SourceError> {
        match &self.refused[1] {
            Some(error) => Err(error.clone()),
            None => Ok(self.line.map(str::to_string)),
        }
    }

    fn file(
        &self,
        _: &Told<'_>,
        _: &Description,
        from: u64,
        stop: &Stop,
        take: &mut Take<'_>,
    ) -> Result<(), SourceError> {
        if let Some(error) = &self.refused[2] {
            return Err(error.clone());
        }
        let rest = &BYTES[from as usize..];
        if !self.held {
            return take(rest);
        }
        take(&rest[..10])?;
        while !stop.is_stopped() {
            std::thread::sleep(Duration::from_millis(1));
        }
        Err(SourceError::Stopped)
    }

    fn sends(&self, _: &Told<'_>) -> String {
        "It tells the shop your number.".to_string()
    }
}

fn registrar() -> Registrar {
    let mut registrar = Registrar::new();
    registrar.add(&ViewExtension).unwrap();
    registrar.add(&UpdateCommands).unwrap();
    registrar
}

/// A way for every copy, on which nothing can be made ready.
struct Closed(Way);

impl Replaces for Closed {
    fn way(&self, _: &Own<'_>, _: &ifpdf_view_updates::Signed) -> Way {
        self.0.clone()
    }

    fn prepare(
        &self,
        _: &Own<'_>,
        _: &ifpdf_view_updates::signed::Signed,
        _: Option<Uninstall>,
        _: &Stop,
    ) -> Result<Box<dyn Prepared>, ifpdf_view_updates::Error> {
        Err(ifpdf_view_updates::Error::Start("no mark".to_string()))
    }
}

const SIGNED: &str = "1111111111111111111111111111111111111111111111111111111111111111";

/// A system that installs when asked, here once told how it ends.
struct Installer {
    ends: Mutex<Receiver<Result<(), Refusal>>>,
    installed: AtomicBool,
}

impl Portal for Installer {
    fn installed(&self) -> Result<Commits, Refusal> {
        let installed = match self.installed.load(Ordering::Relaxed) {
            true => SIGNED,
            false => "old",
        };
        Ok(Commits {
            running: "old".to_string(),
            installed: installed.to_string(),
        })
    }

    fn update(&self, _: &Stop, part: &mut dyn FnMut(f64)) -> Result<(), Refusal> {
        part(0.4);
        let end = self.ends.lock().unwrap().recv().expect("an end");
        self.installed.store(end.is_ok(), Ordering::Relaxed);
        end
    }

    fn start(&self) -> Result<(), Refusal> {
        Err(Refusal::Absent)
    }
}

/// A program at version 0.1.0, build 100, on macOS 26.4.
fn setup(source: Fixed, system: System, folder: &Path, answer: &Arc<Mutex<Handed>>) -> Setup {
    let way = source.way.clone().unwrap_or(Way::ByHand(None));
    Setup {
        source: Arc::new(source),
        channel: "testers",
        keys: Box::leak(Box::new([key().verifying_key().to_bytes()])),
        name: "Test View".to_string(),
        product: "test-view".to_string(),
        version: "0.1.0".to_string(),
        number: 100,
        system: Some(system),
        system_version: Some("26.4".to_string()),
        clock: |_| None,
        state: Some(folder.join("state")),
        cache: Some(folder.to_path_buf()),
        opener: {
            let answer = answer.clone();
            Arc::new(move |_, _| answer.lock().unwrap().clone())
        },
        file: Some(folder.join("test-view")),
        replaces: Arc::new(Closed(way)),
        portal: None,
    }
}

struct Bench {
    session: Session,
    registrar: Registrar,
    jobs: Jobs,
    harness: TestHarness<Flex>,
    state: State,
    folder: PathBuf,
    /// What the system does with the package.
    answer: Arc<Mutex<Handed>>,
}

impl Drop for Bench {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).ok();
    }
}

impl Bench {
    fn new(source: Fixed) -> Bench {
        Bench::of(source, System::MacosUniversal)
    }

    fn of(source: Fixed, system: System) -> Bench {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("ifpdf-view-update-window-{}-{n}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let answer = Arc::new(Mutex::new(Handed::Opened));
        let registrar = registrar();
        let mut session = Session::new(Arc::new(EngineRender));
        session.set_updates(setup(source, system, &folder, &answer));
        registrar.give_points(&mut session).unwrap();
        session.set_platform(Platform::Linux);
        let (root, state) = root(Instant::now());
        let mut params = TestHarnessParams::default();
        params.window_size = (SIZE.0 as u32, SIZE.1 as u32).into();
        params.background_color = WINDOW;
        params.max_screenshot_size = 96 * TestHarnessParams::KIBIBYTE;
        Bench {
            session,
            registrar,
            jobs: Jobs::new(1, None),
            harness: TestHarness::create_with(default_property_set(), root, params),
            state,
            folder,
            answer,
        }
    }

    fn run(&mut self, run: &Invocation) {
        let mut cx = RunContext::new(&mut self.session, None, &self.jobs);
        let registry = self.registrar.registry();
        let ran = registry.run_json(&mut cx, &run.id, run.settings.clone());
        ran.expect("the command runs");
    }

    fn press(&mut self, id: &str) {
        self.run(&Invocation::bare(id));
    }

    /// Polls until the state is one of `done`, then shows it.
    fn until(&mut self, done: impl Fn(&UpdateState) -> bool) {
        let start = Instant::now();
        loop {
            self.session.poll(&self.jobs);
            if done(self.session.update_state()) {
                break;
            }
            let state = self.session.update_state();
            assert!(start.elapsed() < Duration::from_secs(60), "{state:?}");
            std::thread::sleep(Duration::from_millis(1));
        }
        self.show();
    }

    /// The title typed in the report of a problem.
    fn type_report(&mut self, title: &str) {
        let id = "report.edit".to_string();
        let settings = json!({ "title": title });
        self.run(&Invocation { id, settings });
        self.show();
    }

    /// Polls until the report is saved.
    fn saved(&mut self) {
        let start = Instant::now();
        while self.session.report_draft().saved.is_none() {
            assert!(start.elapsed() < Duration::from_secs(60));
            self.session.poll(&self.jobs);
        }
    }

    fn show(&mut self) {
        let of = (&self.session, &self.registrar);
        refresh(&mut self.harness, &mut self.state, of, 100, Instant::now());
    }

    fn check(&mut self) {
        self.press("app.update.check");
        self.until(|state| *state != UpdateState::Checking);
    }

    fn download(&mut self) {
        self.press("app.update.download");
        self.until(|state| *state != UpdateState::Downloading);
    }

    fn lines(&self) -> &[Line] {
        &self.state.shown.as_ref().expect("shown").lines
    }

    fn head(&self) -> &str {
        self.state.head()
    }

    fn buttons(&mut self) -> Vec<(String, Asked)> {
        pressed(&mut self.harness, &self.state)
    }
}

impl State {
    /// The window's first line, its heading.
    pub(crate) fn head(&self) -> &str {
        match self.shown.as_ref().expect("shown").lines.first() {
            Some(Line::Head(text) | Line::Text(text)) => text,
            other => panic!("{other:?}"),
        }
    }
}

/// The heading and the texts of the window, from the top.
pub(crate) fn told(state: &State) -> Vec<&str> {
    let lines = &state.shown.as_ref().expect("shown").lines;
    let texts = lines.iter().filter_map(|line| match line {
        Line::Head(text) | Line::Text(text) => Some(text.as_str()),
        _ => None,
    });
    texts.collect()
}

/// Every button by the name a screen reader gets with what a screen reader's click on it asks.
pub(crate) fn pressed(harness: &mut TestHarness<Flex>, state: &State) -> Vec<(String, Asked)> {
    let ids: Vec<WidgetId> = state.bound.iter().map(|(id, _)| *id).collect();
    let mut buttons = Vec::new();
    // The tree is told with the picture.
    harness.render();
    let row = harness.access_node(BUTTONS).expect("the row's node");
    let names = row.children().map(|node| node.label().unwrap_or_default());
    let names: Vec<String> = names.collect();
    assert_eq!(names.len(), ids.len());
    for (id, name) in ids.into_iter().zip(names) {
        harness.process_access_event(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: id.to_raw().into(),
            data: None,
        });
        let (action, widget) = harness.pop_action_erased().expect("a press");
        let bounds = harness.get_widget_with_id(id).ctx().bounding_box();
        assert!(
            bounds.x1 <= SIZE.0 - MARGIN,
            "{name} runs out of the window"
        );
        buttons.push((name, act(state, (widget, &action)).expect("bound")));
    }
    buttons
}

fn run(id: &str) -> Asked {
    Asked::Run(Invocation::bare(id))
}

fn button(label: &str, asked: Asked) -> (String, Asked) {
    (label.to_string(), asked)
}

fn network() -> SourceError {
    SourceError::Network("no route".to_string())
}

fn person() -> SourceError {
    SourceError::Person {
        text: "Choose the folder first.".to_string(),
        command: Some("app.settings".to_string()),
    }
}

fn newer() -> Fixed {
    Fixed {
        newest: Some(("0.2.0", 1, None)),
        ..Fixed::default()
    }
}

/// Where a check ends: the head and the buttons of each state it leads to.
#[test]
fn the_window_after_a_check() {
    let (close, later) = (button("Close", Asked::Close), button("Later", Asked::Close));
    let again = button("Try Again", run("app.update.check"));
    let line_again = Invocation {
        id: "app.update.check".to_string(),
        settings: json!({ "line": true }),
    };
    let line_again = button("Try Again", Asked::Run(line_again));
    let own = button("Settings…", run("app.settings"));
    let available = "Version 0.2.0 is available";
    let of = |newest| Fixed {
        newest: Some(newest),
        ..Fixed::default()
    };
    let refused = |at: usize, error: SourceError| {
        let mut source = newer();
        source.refused[at] = Some(error);
        source
    };
    for (source, head, buttons) in [
        (
            Fixed::default(),
            "No newer version has been published for this kind of copy yet.",
            vec![close.clone()],
        ),
        (
            of(("0.1.0", 100, None)),
            "Test View is up to date",
            vec![close.clone()],
        ),
        (of(("0.2.0", 1, Some("27"))), available, vec![close.clone()]),
        (
            of(("0.1.0", 101, None)),
            "Version 0.1.0 (build 101) is available",
            vec![
                later.clone(),
                button("Download", run("app.update.download")),
            ],
        ),
        (
            refused(1, network()),
            available,
            vec![later.clone(), line_again.clone()],
        ),
        (
            refused(0, person()),
            "Test View has not checked for updates yet",
            vec![later.clone(), again.clone(), own.clone()],
        ),
        (
            refused(1, person()),
            available,
            vec![later, line_again, own],
        ),
        (
            refused(0, network()),
            "Could not check for updates",
            vec![close, again],
        ),
    ] {
        let mut bench = Bench::new(source);
        bench.check();
        assert_eq!(bench.head(), head);
        assert_eq!(bench.buttons(), buttons, "{head}");
    }
}

/// the source asks something of the person while a package lies ready: its words and the
/// button of its command stand in the window of that package.
#[test]
fn a_ready_package_with_words_of_the_source() {
    let source = newer();
    let cut = source.cut.clone();
    let mut bench = Bench::new(source);
    bench.check();
    bench.download();
    let before = bench.buttons();
    *cut.lock().unwrap() = Some(person());
    bench.check();
    let words = Line::Note("Choose the folder first.".to_string());
    assert_eq!(bench.lines().last(), Some(&words));
    // In the place of the file's button: the three with it are wider than the window.
    let mut row = before;
    row[1] = button("Settings…", run("app.settings"));
    assert_eq!(bench.buttons(), row);
}

/// Two builds of one version are told by their numbers.
#[test]
fn builds_of_one_version() {
    let more = |number| {
        let mut bench = Bench::new(Fixed {
            newest: Some(("0.1.0", number, None)),
            ..Fixed::default()
        });
        bench.check();
        match &bench.lines()[1] {
            Line::Text(text) => text.clone(),
            other => panic!("{other:?}"),
        }
    };
    let newer = more(101);
    assert!(newer.starts_with("You have build 100. "), "{newer}");
    let same = more(100);
    assert!(same.starts_with("Version 0.1.0, build 100. "), "{same}");
}

/// A package that lies ready is told in the document window's status line and by the menu's
/// item, whose command stays the same.
#[test]
fn a_ready_package_outside_the_window() {
    let folder = std::env::temp_dir().join(format!("ifpdf-view-ready-{}", std::process::id()));
    let answer = Arc::new(Mutex::new(Handed::Opened));
    let mut shell = Shell::new("Test View", registrar(), Arc::new(EngineRender), None, None)
        .expect("the shell starts");
    shell.set_updates(setup(newer(), System::MacosUniversal, &folder, &answer));
    let window = shell.open_window();
    let told = |shell: &Shell| {
        let frame = shell.frame(window, Platform::Linux);
        let items = frame.menus.iter().flat_map(|menu| menu.items.iter());
        let title = items.filter_map(|item| match item {
            Item::Run { title, run, .. } if run.id == "app.update.check" => Some(title.clone()),
            _ => None,
        });
        (title.collect::<Vec<_>>(), frame.status)
    };
    let item = |title: &str| vec![title.to_string()];
    assert_eq!(told(&shell), (item("Check for Updates…"), String::new()));
    for id in ["app.update.check", "app.update.download"] {
        shell.run(window, Invocation::bare(id));
        let start = Instant::now();
        while !matches!(
            shell.session().update_state(),
            UpdateState::Available | UpdateState::Downloaded { .. }
        ) || (id.ends_with("download") && shell.session().update_package().is_none())
        {
            assert!(start.elapsed() < Duration::from_secs(60));
            shell.poll();
        }
    }
    let ready = "Version 0.2.0 is ready".to_string();
    assert_eq!(told(&shell), (item("Update to 0.2.0…"), ready));
    drop(shell);
    std::fs::remove_dir_all(&folder).ok();
}

/// The news dated above the running build, the one that does not parse left out; the source's
/// line stands under them.
#[test]
fn the_news_of_the_offer() {
    let mut bench = Bench::new(Fixed {
        line: Some("Its settings have a new form."),
        ..newer()
    });
    bench.check();
    assert_eq!(
        bench.lines()[2..],
        [
            Line::News("What's New".to_string()),
            Line::Entry("New".to_string(), "What New does.".to_string()),
            Line::Note("Its settings have a new form.".to_string()),
        ]
    );
    bench.run(&Invocation {
        id: "app.language".to_string(),
        settings: json!({ "language": "ru" }),
    });
    bench.until(|state| *state == UpdateState::Available);
    assert_render_snapshot!(bench.harness, "update_window_1_available");
}

/// The way of a download; the bar and the seconds leave the buttons as they are.
#[test]
fn the_window_of_a_download() {
    let cancel = button("Cancel", run("app.update.cancel"));
    let go_on = |label: &str| button(label, run("app.update.download"));
    let mut bench = Bench::new(Fixed {
        held: true,
        ..newer()
    });
    bench.press("app.update.check");
    bench.show();
    let stop = Asked::RunAndClose(Invocation::bare("app.update.cancel"));
    assert_eq!(bench.buttons(), [button("Stop", stop)]);
    bench.until(|state| *state == UpdateState::Available);

    bench.press("app.update.download");
    bench.show();
    let bound = bench.state.bound[0].0;
    while bench.session.update_held() < 10 {
        std::thread::sleep(Duration::from_millis(1));
    }
    bench.show();
    assert_eq!(bench.head(), "Downloading version 0.2.0");
    assert_eq!(bench.lines()[1], Line::Progress(0.4));
    assert_eq!(bench.state.bound[0].0, bound, "the same button");
    assert_render_snapshot!(bench.harness, "update_window_2_downloading");
    let pause = button("Pause", run("app.update.pause"));
    assert_eq!(bench.buttons(), [cancel.clone(), pause]);

    bench.press("app.update.pause");
    bench.show();
    assert_eq!(bench.buttons(), [cancel.clone(), go_on("Continue")]);

    let server = SourceError::Unavailable("the status 503".to_string());
    for (fault, why) in [
        (network(), "The connection was lost."),
        (server, "The update server is temporarily unavailable."),
        (
            SourceError::Blocked(Blocked::ProxyLater),
            "The network's proxy cannot make the connection now.",
        ),
    ] {
        let mut source = newer();
        source.refused[2] = Some(fault);
        let mut bench = Bench::new(source);
        bench.check();
        bench.download();
        let wait = Line::Text(format!("{why} Trying again in 2 seconds."));
        assert_eq!(bench.lines().last(), Some(&wait));
        assert_eq!(bench.buttons(), [cancel.clone(), go_on("Try Now")]);
        assert!(bench.state.second.is_some(), "the seconds run");
    }
}

/// Another copy downloads; the package is there; the next check fails.
#[test]
fn the_window_at_the_end_of_a_download() {
    let source = newer();
    let cut = source.cut.clone();
    let mut bench = Bench::new(source);
    bench.check();
    let updates = bench.folder.join("updates");
    std::fs::create_dir_all(&updates).unwrap();
    let lock = std::fs::File::create(updates.join("updates.lock")).unwrap();
    lock.lock().unwrap();
    bench.download();
    let again = button("Try Again", run("app.update.download"));
    assert_eq!(bench.buttons(), [button("Close", Asked::Close), again]);
    release(lock);

    bench.download();
    assert_eq!(bench.head(), "Version 0.2.0 is downloaded");
    let package = bench.session.update_package().unwrap().to_path_buf();
    let later = button("Later", Asked::Close);
    let show = button("Show the File", Asked::Show(package));
    let install = "Close Test View and Open the Disk Image";
    let install = button(install, installs(json!({})));
    assert_eq!(bench.buttons(), [later, show, install]);

    // The next check without the network: the package stays, the reason stands above its buttons.
    *cut.lock().unwrap() = Some(network());
    let ready = bench.buttons();
    bench.check();
    let why = "Could not check for updates. No connection to the network.".to_string();
    assert_eq!(bench.lines().last(), Some(&Line::Note(why)));
    assert_eq!(bench.buttons(), ready);
}

/// the question with the source's own sentence, not View's; either answer closes it.
#[test]
fn the_window_of_the_question() {
    let mut bench = Bench::new(newer());
    // The second start.
    let again = setup(
        newer(),
        System::MacosUniversal,
        &bench.folder,
        &bench.answer,
    );
    bench.session.set_updates(again);
    let window = bench.session.open_window();
    bench.session.set_area(window, 200.0, 200.0, 1.0);
    let file = bench.folder.join("page.pdf");
    std::fs::write(&file, crate::view::tests::three_pages()).unwrap();
    let file = ifpdf_view_commands::Source::Path(file);
    bench.session.open(window, file, &bench.jobs);
    bench.until(|state| *state == UpdateState::Question);
    let more = "Once a day. A new version is downloaded by itself and installed when you say so. \
                It tells the shop your number. You can change this in Settings.";
    let head = Line::Head("Check for updates automatically?".to_string());
    assert_eq!(bench.lines(), [head, Line::Text(more.to_string())]);
    let answer = |label: &str, checks: &str| {
        let id = "app.update.checks".to_string();
        let settings = json!({ "checks": checks });
        button(label, Asked::RunAndClose(Invocation { id, settings }))
    };
    let answers = [
        answer("Only When I Ask", "manual"),
        answer("Check Automatically", "auto"),
    ];
    assert_eq!(bench.buttons(), answers);
}

/// Lets go of a lock the test held as another copy. The close alone does not: a process another
/// test starts at that moment has the open file too, until its program begins, and the lock with it.
fn release(lock: std::fs::File) {
    lock.unlock().unwrap();
}

fn installs(settings: serde_json::Value) -> Asked {
    let id = "app.update.install".to_string();
    Asked::Run(Invocation { id, settings })
}

/// What holds the press back, each with its way out, on macOS and where the package is a
/// Flatpak's: there the command is shown, on the clipboard by its button.
#[test]
fn the_window_of_the_installation() {
    let later = button("Later", Asked::Close);
    let mut bench = Bench::new(newer());
    bench.check();
    bench.download();
    let save = json!({ "path": bench.folder.join("report.zip") });
    let id = "report.save".to_string();
    bench.run(&Invocation { id, settings: save });
    bench.press("app.update.install");
    bench.show();
    let saving = Line::Note("A file is still being saved.".to_string());
    assert_eq!(bench.lines().last(), Some(&saving));
    let stop = json!({ "stop_work": true, "only_close": false });
    let stop = button("Stop and Close Test View", installs(stop));
    let wait = button("Wait", run("app.update.cancel"));
    assert_eq!(bench.buttons(), [stop, wait.clone()]);
    bench.press("app.update.cancel");

    bench.saved();

    let file = bench.folder.join("page.pdf");
    std::fs::write(&file, b"page").unwrap();
    let ((standing, stands), (go, waits)) = (channel(), channel::<()>());
    let waits = Mutex::new(waits);
    let disk = Arc::clone(bench.session.disk());
    disk.sync_by(move |file| {
        let _ = standing.send(());
        let _ = waits.lock().unwrap().recv();
        file.sync_all()
    });
    let append = std::thread::spawn(move || {
        let doc = disk.handle(&file).unwrap();
        let base = disk.describe(&doc).unwrap().version;
        let stop = ifpdf_view_host::Stop::new();
        disk.append(&doc, &base, b"more", &stop).is_ok()
    });
    stands.recv().unwrap();
    bench.press("app.update.install");
    bench.show();
    let shown = (bench.lines().last().cloned(), bench.buttons());
    drop(go);
    let writing = Line::Note("A document is still being written.".to_string());
    assert_eq!(shown, (Some(writing), vec![wait]));
    assert!(append.join().unwrap());
    bench.press("app.update.cancel");

    let other = std::fs::File::open(bench.folder.join("state/running.lock")).unwrap();
    other.lock_shared().unwrap();
    bench.press("app.update.install");
    bench.show();
    let again = button("Try Again", installs(json!({})));
    assert_eq!(bench.buttons(), [later.clone(), again]);
    release(other);

    *bench.answer.lock().unwrap() = Handed::Refused("no".to_string());
    bench.press("app.update.install");
    bench.show();
    let stop = button("Stop", run("app.update.cancel"));
    assert_eq!(bench.buttons(), [stop]);
    bench.until(|state| *state != UpdateState::Opening);
    assert_eq!(bench.head(), "The disk image did not open");
    let said = Line::Text("The system said: no".to_string());
    assert_eq!(bench.lines().last(), Some(&said));

    let mut bench = Bench::of(newer(), System::LinuxX64Flatpak);
    bench.check();
    bench.download();
    let package = bench
        .session
        .update_package()
        .unwrap()
        .display()
        .to_string();
    // One word of a shell: a path of Windows has signs that are not plain.
    let package = match cfg!(windows) {
        true => format!("'{package}'"),
        false => package,
    };
    let install = "Close Test View and Open the Package";
    let install = button(install, installs(json!({})));
    // The command is for the installation this copy is of: another would get a second one.
    let file = bench.session.update_package().unwrap().to_path_buf();
    let file = button("Show the File", Asked::Show(file));
    assert_eq!(bench.buttons(), [later.clone(), file, install.clone()]);
    let [_, (command, copy)] = [
        ("/home/anna/.local/share", "--user"),
        ("/var/lib", "--system"),
    ]
    .map(|(under, option)| {
        let info = format!("[Instance]\napp-path={under}/flatpak/app/a/files\n");
        let sandbox = Sandbox::new(info, Some("/home/anna".into()));
        bench.session.set_sandbox(Some(sandbox));
        bench.show();
        let command = format!("flatpak install {option} {package}");
        let copy = button("Copy the Command", Asked::Copy(command.clone()));
        let row = [later.clone(), copy.clone(), install.clone()];
        assert_eq!(bench.buttons(), row, "{option}");
        (command, copy)
    });
    *bench.answer.lock().unwrap() = Handed::NoProgram;
    bench.press("app.update.install");
    bench.until(|state| *state != UpdateState::Opening);
    assert_eq!(bench.lines().last(), Some(&Line::Note(command)));
    let close = json!({ "only_close": true });
    let close = button("Close Test View", installs(close));
    assert_eq!(bench.buttons(), [later, copy, close]);
}

/// A copy that replaces itself: ready, held back by work, and its installation failed; and the
/// reason over the steps by hand, in both languages for every one.
#[test]
fn the_window_of_a_program_that_replaces_itself() {
    let of = |way: Way| Fixed {
        way: Some(way),
        ..newer()
    };
    let mut bench = Bench::new(of(Way::Itself(None)));
    bench.check();
    bench.download();
    let later = button("Later", Asked::Close);
    let more = "Test View will close, update and open the same files again.".to_string();
    let head = Line::Head("Version 0.2.0 is ready".to_string());
    assert_eq!(bench.lines(), [head.clone(), Line::Text(more.clone())]);
    // over a list of what is lost the sentence points at it, and promises no more.
    bench.type_report("The page is black");
    let less =
        "Test View will close, update and start again. What will not come back is listed below.";
    let lost = "Not kept:\nthe problem report you have typed";
    let listed = [Line::Text(less.to_string()), Line::Note(lost.to_string())];
    assert_eq!(bench.lines()[1..], listed);
    bench.type_report("");
    assert_eq!(bench.lines(), [head.clone(), Line::Text(more)]);
    let restart = button("Restart and Update", installs(json!({})));
    assert_eq!(bench.buttons(), [later, restart]);
    assert_render_snapshot!(bench.harness, "update_window_3_ready");

    let save = json!({ "path": bench.folder.join("report.zip") });
    let id = "report.save".to_string();
    bench.run(&Invocation { id, settings: save });
    bench.press("app.update.install");
    bench.show();
    let saving = Line::Note("A file is still being saved.".to_string());
    assert_eq!(bench.lines(), [head, saving]);
    let stop = json!({ "stop_work": true, "only_close": false });
    let stop = button("Stop and Update", installs(stop));
    // the way out stands last on Windows, wherever it stands elsewhere.
    let wait = button("Wait", run("app.update.cancel"));
    for platform in [Platform::Windows, Platform::Linux] {
        bench.session.set_platform(platform);
        bench.show();
        assert_eq!(bench.buttons(), [stop.clone(), wait.clone()]);
    }
    bench.press("app.update.cancel");
    bench.saved();

    bench.press("app.update.install");
    bench.until(|state| *state != UpdateState::Opening);
    let package = bench.session.update_package().unwrap().to_path_buf();
    assert_eq!(
        bench.lines(),
        [
            Line::Head("The update did not install".to_string()),
            Line::Text("Your version 0.1.0 is in place, and your files are open.".to_string()),
            Line::Text("The new version did not start.".to_string()),
        ]
    );
    let close = button("Close", Asked::Close);
    let again = button("Try Again", installs(json!({})));
    let show = button("Show the File", Asked::Show(package));
    bench.session.set_platform(Platform::Windows);
    bench.show();
    let row = [again.clone(), show.clone(), close.clone()];
    assert_eq!(bench.buttons(), row);
    bench.session.set_platform(Platform::Linux);
    bench.show();
    assert_eq!(bench.buttons(), [show, close, again]);
    assert_render_snapshot!(bench.harness, "update_window_4_failed");
    // The menu leads to the steps by hand, with the reason of the failure over them.
    bench.check();
    let why = Line::Note("The new version did not start.".to_string());
    assert_eq!(bench.head(), "Version 0.2.0 is downloaded");
    assert_eq!(bench.lines()[1], why);

    let mut told = Vec::new();
    for reason in [
        Reason::Moved,
        Reason::Image,
        Reason::Download,
        Reason::Network,
        Reason::Locks,
        Reason::Installer,
        Reason::Folder,
        Reason::Others,
        Reason::Permissions,
        Reason::Another,
    ] {
        let mut bench = Bench::new(of(Way::ByHand(Some(reason))));
        bench.check();
        bench.download();
        for language in [Language::ENGLISH, Language::RUSSIAN] {
            let settings = json!({ "language": language.tag() });
            let id = "app.language".to_string();
            bench.run(&Invocation { id, settings });
            bench.show();
            let Some(Line::Note(reason)) = bench.lines().get(1) else {
                panic!("{:?}", bench.lines());
            };
            assert!(!reason.is_empty() && !told.contains(reason), "{reason}");
            told.push(reason.clone());
        }
    }
}

/// The window gives the program's name to an error that has it in its sentence, in both languages.
#[test]
fn an_error_names_the_program() {
    let mut source = newer();
    source.refused[0] = Some(SourceError::Blocked(Blocked::Proxy));
    let mut bench = Bench::new(source);
    bench.check();
    for language in [Language::ENGLISH, Language::RUSSIAN] {
        let settings = json!({ "language": language.tag() });
        let id = "app.language".to_string();
        bench.run(&Invocation { id, settings });
        bench.show();
        let Some(Line::Text(why)) = bench.lines().last() else {
            panic!("{:?}", bench.lines());
        };
        assert!(why.contains("Test View") && !why.contains('{'), "{why}");
    }
}

/// where the system installs, each state's lines and
/// buttons, in both languages; the settings and the status line say the same way.
#[test]
fn the_window_where_the_system_installs() {
    for (language, words) in [
        (
            Language::ENGLISH,
            [
                "Later",
                "Update",
                "Cancel",
                "Close",
                "Install by Hand",
                "Try Again",
                "Restart",
            ],
        ),
        (
            Language::RUSSIAN,
            [
                "Позже",
                "Обновить",
                "Отменить",
                "Закрыть",
                "Установить вручную",
                "Повторить",
                "Перезапустить",
            ],
        ),
    ] {
        let [later, update, cancel, close, by_hand, again, restart] = words;
        let later = button(later, Asked::Close);
        let update = button(update, run("app.update.download"));
        let mut bench = Bench::of(newer(), System::LinuxX64Flatpak);
        let (end, ends) = channel();
        let portal = Arc::new(Installer {
            ends: Mutex::new(ends),
            installed: AtomicBool::new(false),
        });
        let source = Fixed {
            way: Some(Way::Portal),
            ..newer()
        };
        let mut setup = setup(
            source,
            System::LinuxX64Flatpak,
            &bench.folder,
            &bench.answer,
        );
        setup.portal = Some(Desktop {
            portal,
            id: "app.ifpdf.view".to_string(),
        });
        bench.session.set_updates(setup);
        let settings = json!({ "language": language.tag() });
        let id = "app.language".to_string();
        bench.run(&Invocation { id, settings });
        assert_eq!(
            bench.session.update_checks_note(),
            "update-checks-note-system"
        );
        bench.check();
        assert_eq!(bench.buttons(), [later.clone(), update.clone()]);
        let first = bench.lines().len();
        let press = |bench: &mut Bench, with: Result<(), Refusal>| {
            let start = Instant::now();
            bench.press("app.update.download");
            while bench.session.update_held() < 10 {
                bench.session.poll(&bench.jobs);
                let state = bench.session.update_state();
                assert!(start.elapsed() < Duration::from_secs(60), "{state:?}");
                // A process that a test beside this one starts holds the folder's lock, let go a
                // moment ago, until it has its own program: then as a person does, once more.
                if *state == UpdateState::Busy {
                    bench.press("app.update.download");
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            bench.show();
            assert_eq!(bench.lines()[1], Line::Progress(0.4));
            let cancel = button(cancel, run("app.update.cancel"));
            assert_eq!(bench.buttons(), [cancel]);
            end.send(with).unwrap();
            bench.until(|state| *state != UpdateState::Installing);
        };

        press(&mut bench, Err(Refusal::NotInFront));
        assert_eq!(bench.buttons(), [later.clone(), update]);
        assert_eq!(bench.lines().len(), first + 1);
        assert!(matches!(bench.lines().last(), Some(Line::Note(_))));
        if language == Language::RUSSIAN {
            assert_render_snapshot!(bench.harness, "update_window_5_by_the_system");
        }

        press(&mut bench, Err(Refusal::Denied));
        let command = "flatpak permission-remove flatpak updates app.ifpdf.view";
        let Some(Line::Text(why)) = bench.lines().last() else {
            panic!("{:?}", bench.lines());
        };
        assert!(why.contains(command), "{why}");
        let settings = json!({ "by_hand": true });
        let id = "app.update.download".to_string();
        let hand = Asked::Run(Invocation { id, settings });
        let buttons = [
            button(close, Asked::Close),
            button(by_hand, hand),
            button(again, run("app.update.download")),
        ];
        assert_eq!(bench.buttons(), buttons);
        if language == Language::RUSSIAN {
            assert_render_snapshot!(bench.harness, "update_window_6_denied");
        }

        press(&mut bench, Ok(()));
        // the sentence of a program with a list of what is lost, and without one.
        let whole = bench.lines()[1].clone();
        bench.type_report("The page is black");
        let ends = match language == Language::RUSSIAN {
            true => "не восстановится то, что указано ниже.",
            false => "what is listed below will not come back.",
        };
        assert!(matches!(&bench.lines()[1], Line::Text(text) if text.ends_with(ends)));
        assert_eq!(bench.lines().len(), 3);
        bench.type_report("");
        assert_eq!(bench.lines()[1..], [whole]);
        assert_eq!(
            bench.buttons(),
            [later, button(restart, installs(json!({})))]
        );
        if language == Language::RUSSIAN {
            assert_render_snapshot!(bench.harness, "update_window_7_installed");
        }
    }
}

/// The package a copy came in, by its path and by the sandbox's file.
#[test]
fn the_kind_of_the_copy() {
    for (path, expected) in [
        (
            "/Applications/ifPDF View.app/Contents/MacOS/ifpdf-view",
            true,
        ),
        ("/work/builds/macos/ifpdf-view", false),
        ("/work/MacOS/ifpdf-view", false),
    ] {
        assert_eq!(in_bundle(path.as_ref()), expected, "{path}");
    }
    let info = "[Application]\nname=org.test.View\nruntime=x\n\n[Instance]\nname=other\n";
    let known = |app_id| crate::Identity {
        app_id,
        ..crate::Identity::new("test-view", "Test View", "0.1.0")
    };
    assert!(of_flatpak(info, &known(Some("org.test.View"))));
    let other = known(Some("other"));
    assert!(!of_flatpak(info, &other), "a name of another section");
    assert!(!of_flatpak(info, &known(None)), "no ID of the system's");
}

/// after Copy the Command an end by hand brings the same
/// files back: windows closed one by one, each at its page and zoom, the last closed last, or all
/// by the program's end, the front one last; not what was closed before one more opening, of a
/// document or of a window; nothing without the copy.
#[test]
fn the_same_files_after_the_command() {
    let one = File::new("command-one", &three_pages());
    let two = File::new("command-two", &three_pages());
    let three = File::new("command-three", &three_pages());
    // The files, with their pages and zooms, that the next start finds after what `ends` does with
    // the windows of `one`, which is in front, and of `two`; an empty window is left out.
    let ended = |copies: bool, ends: &dyn Fn(&mut Shell, [WindowId; 2])| {
        let folder =
            std::env::temp_dir().join(format!("ifpdf-view-command-{}", std::process::id()));
        let answer = Arc::new(Mutex::new(Handed::Opened));
        let mut shell = Shell::new("Test View", registrar(), Arc::new(Stub), None, None)
            .expect("the shell starts");
        let system = System::LinuxX64Flatpak;
        shell.set_updates(setup(newer(), system, &folder, &answer));
        let windows = [(&one, 2), (&two, 3)].map(|(file, page)| {
            let window = shell.open_window();
            let (width, height, scale) = (800.0, 600.0, 1.0);
            shell.input(
                window,
                Input::Area {
                    width,
                    height,
                    scale,
                },
            );
            shell.open_path(window, file.path(), OpenFrom::CommandLine);
            shell.settle();
            for _ in 1..page {
                shell.run(window, Invocation::bare("view.page.next"));
            }
            let id = "view.zoom.set".to_string();
            let settings = json!({ "percent": 100.0 * f64::from(page) });
            shell.run(window, Invocation { id, settings });
            window
        });
        shell.set_front(windows[0]);
        if copies {
            shell.update_command_copied();
        }
        ends(&mut shell, windows);
        shell.quit();
        shell.write_closed();
        let kept = std::fs::read(folder.join("state").join(reopen::FILE)).ok();
        std::fs::remove_dir_all(&folder).ok();
        let kept: serde_json::Value = serde_json::from_slice(&kept?).expect("a list");
        let windows = kept["windows"].as_array().expect("windows").iter();
        let windows = windows.filter_map(|window| {
            let spot = &window["spot"];
            let file = PathBuf::from(window["file"].as_str()?);
            Some((file, spot["page"].clone(), spot["zoom"].clone()))
        });
        Some(windows.collect::<Vec<_>>())
    };
    let at = |file: &File, page: usize| {
        let zoom = json!({ "Scale": page as f64 });
        (file.path().to_path_buf(), json!(page), zoom)
    };
    let one_by_one = |shell: &mut Shell, [one, two]: [WindowId; 2]| {
        shell.close_window(one);
        shell.close_window(two);
    };
    let kept = ended(true, &one_by_one);
    assert_eq!(kept, Some(vec![at(&one, 2), at(&two, 3)]));
    assert_eq!(
        ended(true, &|_, _| ()),
        Some(vec![at(&two, 3), at(&one, 2)])
    );
    let goes_on = |shell: &mut Shell, [one, two]: [WindowId; 2]| {
        shell.close_window(one);
        shell.open_path(two, three.path(), OpenFrom::CommandLine);
        shell.settle();
    };
    let kept = ended(true, &goes_on).expect("a list");
    let files: Vec<_> = kept.iter().map(|(file, ..)| file.as_path()).collect();
    assert_eq!(files, [three.path()]);
    let new_window = |shell: &mut Shell, [one, _]: [WindowId; 2]| {
        shell.close_window(one);
        shell.open_window();
    };
    assert_eq!(ended(true, &new_window), Some(vec![at(&two, 3)]));
    assert_eq!(ended(false, &one_by_one), None);
}
