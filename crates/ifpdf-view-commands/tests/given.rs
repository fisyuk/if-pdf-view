//! A file that goes to a command, by public items alone: a
//! module's extension whose format takes `.plan` and gives it to the module's own command.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use ifpdf_view_commands::jobs::Jobs;
use ifpdf_view_commands::{
    AbsentRow, Availability, Error, GuestMaker, Recent, Registrar, RunContext, Session, Source,
    Text, Unavailable, ViewExtension, WindowId,
};
use ifpdf_view_document::testing::info_pdf;
use ifpdf_view_extension as wire;
use serde_json::{Value, json};

const PLANS: &str = "works.plans";

/// The files the command was given: each one's name and the document shown then.
type Ran = Arc<Mutex<Vec<(String, Option<String>)>>>;

/// The module's guest: `works.load` notes its file and refuses it with no document to load it on.
struct Plans(Ran);

impl wire::Guest for Plans {
    fn declare(&self) -> wire::Declaration {
        let ftl = "works-name = Plans\nworks-about = Loads plans\nerror-works-none = No document\n";
        let table = |language: &str| wire::TextTable {
            language: language.to_string(),
            ftl: ftl.to_string(),
        };
        wire::Declaration {
            about: wire::About {
                id: PLANS.to_string(),
                version: "1.0".to_string(),
                author: "The Works".to_string(),
                name: "works-name".to_string(),
                about: "works-about".to_string(),
            },
            texts: vec![table("en"), table("ru")],
            commands: vec![wire::CommandDecl {
                id: "works.load".to_string(),
                settings: json!({
                    "type": "object",
                    "properties": { "path": { "type": "string" } },
                }),
                output: json!({ "type": "object" }),
                ..Default::default()
            }],
            formats: vec![wire::FormatDecl {
                id: "works.plan".to_string(),
                name: "Plan".to_string(),
                extensions: vec!["plan".to_string()],
                starts: Vec::new(),
                gives: wire::Gives::Command {
                    id: "works.load".to_string(),
                },
            }],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        let wire::Request::Run {
            window: Some(window),
            settings,
            ..
        } = request
        else {
            return Ok(wire::Response::Done);
        };
        let path = PathBuf::from(settings["path"].as_str().expect("a path"));
        let file = path.file_name().expect("a name").to_string_lossy();
        let wire::Answer::Name(shown) = reach.ask(wire::Query::Name { window })? else {
            panic!("the document's name");
        };
        let none = shown.is_none();
        (self.0.lock().unwrap()).push((file.into_owned(), shown));
        match none {
            true => Err(wire::Failure::new("works.none")),
            false => Ok(wire::Response::Output(json!({ "of": "no one" }))),
        }
    }
}

/// What the program lacks and whether it leaves the module's command out, as the test says.
#[derive(Default)]
struct Lacks(Mutex<Option<&'static str>>, AtomicU64, AtomicBool);

impl Lacks {
    fn set(&self, id: Option<&'static str>) {
        *self.0.lock().unwrap() = id;
        self.1.fetch_add(1, Ordering::SeqCst);
    }

    fn leave_out(&self) {
        self.2.store(true, Ordering::SeqCst);
        self.1.fetch_add(1, Ordering::SeqCst);
    }
}

impl Availability for Lacks {
    fn unavailable(&self, id: &str) -> Option<Unavailable> {
        (*self.0.lock().unwrap() == Some(id)).then(|| Unavailable {
            reason: Text::Plain("not here".to_string()),
            action: None,
        })
    }

    fn absent(&self) -> Vec<AbsentRow> {
        Vec::new()
    }

    fn withheld(&self) -> Vec<&'static str> {
        let out = self.2.load(Ordering::SeqCst);
        out.then_some("works.load").into_iter().collect()
    }

    fn revision(&self) -> u64 {
        self.1.load(Ordering::SeqCst)
    }
}

/// Holds the module's extension back until [`Availability::begins`] found `file` in the settings
/// folder, and keeps what it was asked, in order.
struct Reads {
    file: &'static str,
    found: AtomicBool,
    revision: AtomicU64,
    asked: Mutex<Vec<&'static str>>,
}

impl Reads {
    fn new(file: &'static str) -> Arc<Reads> {
        Arc::new(Reads {
            file,
            found: AtomicBool::new(false),
            revision: AtomicU64::new(0),
            asked: Mutex::default(),
        })
    }

    fn note(&self, question: &'static str) {
        self.asked.lock().unwrap().push(question);
    }

    fn asked(&self) -> Vec<&'static str> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }
}

impl Availability for Reads {
    fn begins(&self, settings_folder: Option<&Path>) {
        self.note("begins");
        let file = settings_folder.expect("a folder").join(self.file);
        (self.found).store(std::fs::read(file).is_ok(), Ordering::SeqCst);
    }

    fn unavailable(&self, id: &str) -> Option<Unavailable> {
        self.note("unavailable");
        (id == PLANS && !self.found.load(Ordering::SeqCst)).then(|| Unavailable {
            reason: Text::Plain("not here".to_string()),
            action: None,
        })
    }

    fn absent(&self) -> Vec<AbsentRow> {
        self.note("absent");
        Vec::new()
    }

    fn withheld(&self) -> Vec<&'static str> {
        self.note("withheld");
        Vec::new()
    }

    fn unlisted(&self) -> Vec<&'static str> {
        self.note("unlisted");
        Vec::new()
    }

    fn pages_of_view(&self) -> Vec<&'static str> {
        self.note("pages_of_view");
        Vec::new()
    }

    fn revision(&self) -> u64 {
        self.note("revision");
        self.revision.load(Ordering::SeqCst)
    }
}

struct Bench {
    r: Registrar,
    session: Session,
    window: WindowId,
    jobs: Jobs,
    folder: PathBuf,
    ran: Ran,
    lacks: Arc<Lacks>,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// View with the module's extension, or without it.
fn bench(name: &str, module: bool) -> Bench {
    let lacks = Arc::<Lacks>::default();
    let mut it = bench_by(name, module.then(|| lacks.clone() as Arc<dyn Availability>));
    it.lacks = lacks;
    it
}

/// View with the module's extension and who says whether it can be used, or without both, and a
/// folder with two PDFs, a broken one, two plans and the file `kept`; it is the settings folder too.
fn bench_by(name: &str, by: Option<Arc<dyn Availability>>) -> Bench {
    let folder =
        std::env::temp_dir().join(format!("ifpdf-view-given-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a scratch folder");
    let pdf = info_pdf();
    let files: [(&str, &[u8]); 6] = [
        ("one.pdf", &pdf),
        ("two.pdf", &pdf),
        ("broken.pdf", b"%PDF-1.7 broken"),
        ("a.plan", b"a plan"),
        ("B.PLAN", b"another"),
        ("kept", b"kept"),
    ];
    for (name, bytes) in files {
        std::fs::write(folder.join(name), bytes).expect("the file is written");
    }
    let mut r = Registrar::new();
    r.add(&ViewExtension).expect("View registers");
    let ran = Ran::default();
    if let Some(by) = by {
        let of = Arc::clone(&ran);
        let make: GuestMaker = Arc::new(move || Box::new(Plans(Arc::clone(&of))));
        r.guest_module(make).expect("the module registers");
        r.availability(by).expect("the first");
    }
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    session.set_settings_folder(Some(folder.clone()));
    r.give_points(&mut session).expect("the points hold");
    let window = session.open_window();
    Bench {
        r,
        session,
        window,
        jobs: Jobs::new(2, None),
        folder,
        ran,
        lacks: Arc::default(),
    }
}

impl Bench {
    fn run(&mut self, id: &str, settings: Value) -> Result<Value, Error> {
        let mut cx = RunContext::new(&mut self.session, Some(self.window), &self.jobs);
        self.r.registry().run_json(&mut cx, id, settings)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    fn give(&mut self, name: &str) -> Result<Value, Error> {
        let path = self.path(name);
        self.run("file.open", json!({ "path": path.to_str().unwrap() }))
    }

    /// What whoever polls the session runs after it.
    fn asked(&mut self) -> bool {
        let mut cx = RunContext::new(&mut self.session, None, &self.jobs);
        self.r.registry().run_asked(&mut cx)
    }

    /// Until no job runs and nothing waits to be run.
    fn settle(&mut self) {
        loop {
            self.session.settle(&self.jobs);
            if !self.asked() {
                break;
            }
        }
    }

    /// The files the command had since the last question, each with the document shown.
    fn ran(&self) -> Vec<(String, Option<String>)> {
        std::mem::take(&mut *self.ran.lock().unwrap())
    }

    fn message(&self) -> Option<Error> {
        self.session.view(self.window)?.message().cloned()
    }

    fn shown(&self) -> Option<&str> {
        self.session.view(self.window)?.document_name()
    }

    /// The recent files changed since the last question, by their names.
    fn recent(&self) -> Vec<String> {
        let files = self.session.recent().files().iter();
        let name = |file: &String| {
            Path::new(file)
                .file_name()
                .map(|n| n.to_string_lossy().into())
        };
        files.filter_map(name).collect()
    }
}

/// a file whose name goes to a command runs it on the document the window shows, once
/// that document shows where one opens, never on another; it is never a document nor a recent file.
#[test]
fn a_file_runs_its_command_on_its_own_document() {
    let on = |file: &str, document: &str| vec![(file.to_string(), Some(document.to_string()))];
    let mut it = bench("way", true);
    assert!(it.session.goes_to_command("/x/a.Plan"));
    assert!(!it.session.goes_to_command("/x/plan"));

    let refused = it.give("a.plan").expect_err("the command's own refusal");
    assert_eq!(refused.code, "works.none");
    assert_eq!(it.ran(), [("a.plan".to_string(), None)]);
    assert!(!it.asked(), "run once");

    it.give("one.pdf").expect("the PDF opens");
    it.settle();
    let output = it.give("B.PLAN").expect("the command runs");
    assert_eq!(output, json!({}), "an answer of `file.open`");
    assert_eq!(it.ran(), on("B.PLAN", "one.pdf"));

    // While a PDF opens: no poll stands between the two.
    it.give("two.pdf").expect("the PDF opens");
    it.give("a.plan").expect("the file waits");
    it.session.settle(&it.jobs);
    assert_eq!((it.shown(), it.ran()), (Some("two.pdf"), vec![]));
    assert!(it.asked());
    assert_eq!(it.ran(), on("a.plan", "two.pdf"));
    assert!(!it.asked(), "run once");
    assert_eq!(it.message(), None);
    assert_eq!(it.recent(), ["two.pdf", "one.pdf"]);

    type Then = fn(&mut Bench);
    let never: [(&str, Then, Option<&str>); 5] = [
        ("broken.pdf", |_| {}, None),
        (
            "one.pdf",
            |it| _ = it.run("view.draw.stop", json!({})),
            None,
        ),
        ("one.pdf", |it| _ = it.give("two.pdf"), Some("two.pdf")),
        ("one.pdf", |it| _ = it.session.close_window(it.window), None),
        (
            "one.pdf",
            |it| {
                it.session.settle(&it.jobs);
                assert_eq!(it.shown(), Some("one.pdf"), "the file is ready");
                _ = it.give("two.pdf");
                assert!(!it.asked(), "another opening has begun");
            },
            Some("two.pdf"),
        ),
    ];
    for (at, (first, then, shown)) in never.into_iter().enumerate() {
        let mut it = bench(&format!("never-{at}"), true);
        it.give(first).expect("the PDF opens");
        it.give("a.plan").expect("the file waits");
        then(&mut it);
        it.settle();
        assert_eq!((it.shown(), it.ran()), (shown, vec![]), "{at}");
        let message = it.message().map(|error| error.code);
        assert_eq!(message, (at == 0).then_some("open.pdf"), "{at}");
    }

    let stored = json!({ "version": 1, "files": ["/x/a.plan", "/x/b.pdf"] }).to_string();
    for (module, listed) in [(true, &["b.pdf"][..]), (false, &["a.plan", "b.pdf"])] {
        let mut it = bench(&format!("recent-{module}"), module);
        let stored = Recent::from_json(&stored).expect("the list reads");
        it.session.set_recent(stored);
        assert_eq!(it.recent(), listed);
    }
}

/// what refuses a file, asked when its command is to run and no sooner: its extension switched
/// off, or held back by the program; and an opening past `file.open`, which has no path to give.
#[test]
fn a_file_is_refused_when_its_command_is_to_run() {
    type Hold = fn(&mut Bench);
    let holds: [(&str, Hold); 2] = [
        ("extension.off", |it| {
            (it.run("app.extension", json!({ "id": PLANS, "on": false }))).expect("the switch");
        }),
        ("extension.unavailable", |it| {
            it.lacks.set(Some(PLANS));
            it.session.poll(&it.jobs);
        }),
    ];
    for (code, hold) in holds {
        let mut it = bench(code, true);
        hold(&mut it);
        let refused = it.give("a.plan").expect_err("refused at once");
        assert_eq!((refused.code, refused.get("id")), (code, Some(PLANS)));
        it.give("one.pdf").expect("the PDF opens");
        it.give("a.plan")
            .expect("the file waits, nothing asked yet");
        it.settle();
        let refused = it.message().expect("refused once the PDF shows");
        assert_eq!((refused.code, refused.get("id")), (code, Some(PLANS)));
        assert_eq!((it.shown(), it.ran()), (Some("one.pdf"), vec![]));
    }

    let mut it = bench("past", true);
    let plan = it.path("a.plan");
    let handle = it.session.disk().handle(&plan).expect("a handle");
    for source in [Source::Path(plan), Source::Handle(handle)] {
        it.session.open(it.window, source, &it.jobs);
        it.settle();
        let refused = it.message().expect("no document");
        assert_eq!(
            (refused.code, refused.get("name")),
            ("open.command", Some("a.plan"))
        );
        assert_eq!((it.shown(), it.ran()), (None, vec![]));
    }

    let mut it = bench("none", false);
    it.give("a.plan").expect("a file View does not know opens");
    it.settle();
    assert_eq!(it.message().map(|error| error.code), Some("open.pdf"));
}

/// a file whose command the program leaves out is one View does not know, so it opens
/// and is refused as a document; one that waited for its document is a run that comes later, refused
/// as one of an unknown command. No message tells of an extension that is on, or of a file's folder.
#[test]
fn a_file_whose_command_is_left_out_is_one_view_does_not_know() {
    let mut it = bench("left-out", true);
    it.lacks.leave_out();
    it.session.poll(&it.jobs);
    assert!(!it.session.goes_to_command("a.plan"));
    it.give("a.plan").expect("an opening begins");
    it.settle();
    assert_eq!(it.message().map(|error| error.code), Some("open.pdf"));
    assert_eq!((it.shown(), it.ran()), (None, vec![]));

    let mut it = bench("left-out-later", true);
    it.give("one.pdf").expect("the PDF opens");
    it.give("a.plan").expect("the file waits");
    it.lacks.leave_out();
    it.settle();
    let refused = it.message().expect("refused once the PDF shows");
    assert_eq!(
        (refused.code, refused.get("id")),
        ("command.unknown", Some("works.load"))
    );
    assert_eq!((it.shown(), it.ran()), (Some("one.pdf"), vec![]));
}

/// the files of the start come before the first poll, so they meet the provider's
/// first answer, which is taken from what it read as it began.
#[test]
fn a_file_of_the_start_meets_what_the_provider_read() {
    for (file, ran, refused) in [
        ("kept", &[("a.plan", "one.pdf")][..], None),
        ("not-kept", &[], Some("extension.unavailable")),
    ] {
        let mut it = bench_by(&format!("start-{file}"), Some(Reads::new(file)));
        it.give("one.pdf").expect("the PDF opens");
        it.give("a.plan").expect("the file waits");
        it.settle();
        let ran: Vec<_> = (ran.iter())
            .map(|(plan, shown)| (plan.to_string(), Some(shown.to_string())))
            .collect();
        assert_eq!((it.shown(), it.ran()), (Some("one.pdf"), ran), "{file}");
        let message = it.message().map(|error| error.code);
        assert_eq!(message, refused, "{file}");
    }
}

/// the provider begins before it is asked anything, and once: given to the
/// session again, or asked again at a new revision, it only answers.
#[test]
fn a_provider_begins_once_and_first() {
    const ANSWERS: [&str; 6] = [
        "revision",
        "unavailable",
        "absent",
        "withheld",
        "unlisted",
        "pages_of_view",
    ];
    let reads = Reads::new("kept");
    let mut it = bench_by("begins", Some(reads.clone()));
    let all = |asked: &[&str]| ANSWERS.iter().all(|answer| asked.contains(answer));

    let asked = reads.asked();
    assert_eq!(asked.first(), Some(&"begins"));
    assert!(!asked[1..].contains(&"begins") && all(&asked), "{asked:?}");

    (it.r.give_points(&mut it.session)).expect("the points hold");
    let asked = reads.asked();
    assert!(!asked.contains(&"begins") && all(&asked), "{asked:?}");

    reads.revision.fetch_add(1, Ordering::SeqCst);
    it.session.poll(&it.jobs);
    let asked = reads.asked();
    assert!(!asked.contains(&"begins") && all(&asked), "{asked:?}");
}
