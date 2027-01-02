//! A file that goes to a command, by public items alone: a
//! module's extension whose format takes `.plan` and gives it to the module's own command; and the
//! same ending with two uses, its formats in extensions of their own.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use ifpdf_view_commands::jobs::Jobs;
use ifpdf_view_commands::{
    AbsentRow, Availability, Error, GuestMaker, Origin, Recent, Registrar, RunContext, Session,
    Source, Text, Unavailable, ViewExtension, WaitingFile, WindowId,
};
use ifpdf_view_document::testing::info_pdf;
use ifpdf_view_extension as wire;
use serde_json::{Value, json};

mod wrapped;

const PLANS: &str = "works.plans";
/// The extensions of [`two_uses`]: the format of the command, and the two that open.
const LOADS: &str = "loads";
const FIRST: &str = "first";
const SECOND: &str = "second";

/// The name of the formats of [`Uses`] that open.
const PLAN_PAGES: &str = "Plan as pages";

/// The files the command was given: each one's name and the document shown then.
type Ran = Arc<Mutex<Vec<(String, Option<String>)>>>;

/// The module's guest: `works.load` notes its file and refuses it with no document to load it on.
/// Its format too, where it `declares` it.
struct Plans {
    ran: Ran,
    declares: bool,
}

/// The format of `.plan` whose files go to `works.load`.
fn to_command() -> wire::FormatDecl {
    wire::FormatDecl {
        id: "works.plan".to_string(),
        name: "Plan".to_string(),
        extensions: vec!["plan".to_string()],
        starts: Vec::new(),
        gives: wire::Gives::Command {
            id: "works.load".to_string(),
            several: false,
        },
        turns: false,
    }
}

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
            formats: self.declares.then(to_command).into_iter().collect(),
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
        (self.ran.lock().unwrap()).push((file.into_owned(), shown));
        match none {
            true => Err(wire::Failure::new("works.none")),
            false => Ok(wire::Response::Output(json!({ "of": "no one" }))),
        }
    }
}

/// An extension with a format of `.plan` that opens, its one page empty, or, [`LOADS`], with the
/// module's format and `loads.break`, which panics.
struct Uses(&'static str);

impl wire::Guest for Uses {
    fn declare(&self) -> wire::Declaration {
        let loads = self.0 == LOADS;
        let start = wire::Start {
            at: 0,
            bytes: b"a plan".to_vec(),
        };
        let opens = wire::FormatDecl {
            id: format!("{}.plan", self.0),
            name: PLAN_PAGES.to_string(),
            starts: (self.0 == FIRST).then_some(start).into_iter().collect(),
            gives: wire::Gives::Pages,
            ..to_command()
        };
        let breaks = wire::CommandDecl {
            id: "loads.break".to_string(),
            settings: json!({ "type": "object", "properties": {} }),
            output: json!({ "type": "object" }),
            ..Default::default()
        };
        wire::Declaration {
            about: wire::About {
                id: self.0.to_string(),
                version: "1.0".to_string(),
                ..Default::default()
            },
            commands: loads.then_some(breaks).into_iter().collect(),
            formats: vec![if loads { to_command() } else { opens }],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        match request {
            wire::Request::Run { .. } => panic!("the command breaks"),
            wire::Request::Describe { .. } => {
                let page = wire::Sheet {
                    name: None,
                    size: [4.0; 2],
                    bleed: None,
                    trim: None,
                    inks: vec![0],
                    anchor: [0.0; 2],
                };
                let ink = wire::SheetInk {
                    name: "Black".to_string(),
                    cmyk: None,
                };
                Ok(wire::Response::Described(wire::Described::Pages(
                    wire::Sheets {
                        pages: vec![page],
                        inks: vec![ink],
                        about: None,
                    },
                )))
            }
            _ => Ok(wire::Response::Done),
        }
    }
}

/// What the program lacks, whether it leaves the module's command out and which formats it leaves
/// out, as the test says.
#[derive(Default)]
struct Lacks(
    Mutex<Option<&'static str>>,
    AtomicU64,
    AtomicBool,
    Mutex<Vec<&'static str>>,
);

impl Lacks {
    fn set(&self, id: Option<&'static str>) {
        *self.0.lock().unwrap() = id;
        self.1.fetch_add(1, Ordering::SeqCst);
    }

    fn leave_out(&self) {
        self.2.store(true, Ordering::SeqCst);
        self.1.fetch_add(1, Ordering::SeqCst);
    }

    fn leave_formats(&self, ids: &[&'static str]) {
        *self.3.lock().unwrap() = ids.to_vec();
        self.1.fetch_add(1, Ordering::SeqCst);
    }
}

impl Availability for Lacks {
    fn unavailable(&self, id: &str) -> Option<Unavailable> {
        (*self.0.lock().unwrap() == Some(id)).then(|| Unavailable {
            reason: Text::Plain("not here".to_string()),
            more: None,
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

    fn withheld_formats(&self) -> Vec<&'static str> {
        self.3.lock().unwrap().clone()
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
            more: None,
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

    fn withheld_formats(&self) -> Vec<&'static str> {
        self.note("withheld_formats");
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

/// View with the module's extension and who says whether it can be used, or without both.
fn bench_by(name: &str, by: Option<Arc<dyn Availability>>) -> Bench {
    bench_of(name, |r, ran| {
        if let Some(by) = by {
            let of = Arc::clone(ran);
            let make: GuestMaker = Arc::new(move || {
                let (ran, declares) = (Arc::clone(&of), true);
                Box::new(Plans { ran, declares })
            });
            r.guest_module(make).expect("the module registers");
            r.availability(by).expect("the first");
        }
    })
}

/// View where `.plan` has two uses, each part in an extension of its own: the module with its command
/// alone, the format that gives to it, and two that open, of which the first is also told by the
/// bytes `a.plan` begins with.
fn two_uses(name: &str) -> Bench {
    bench_of(name, |r, ran| add_two_uses(r, ran, Origin::BuiltIn))
}

/// The extensions of [`two_uses`], those of [`Uses`] registered as `origin` says.
fn add_two_uses(r: &mut Registrar, ran: &Ran, origin: Origin) {
    let of = Arc::clone(ran);
    let make: GuestMaker = Arc::new(move || {
        let (ran, declares) = (Arc::clone(&of), false);
        Box::new(Plans { ran, declares })
    });
    r.guest_module(make).expect("the module registers");
    for id in [LOADS, FIRST, SECOND] {
        add_uses(r, id, origin);
    }
}

/// The extension of [`Uses`] `id`, registered as `origin` says.
fn add_uses(r: &mut Registrar, id: &'static str, origin: Origin) {
    (r.guest_made(origin, Arc::new(move || Box::new(Uses(id))))).expect("the extension registers");
}

/// [`bench_of`], with [`Lacks`] to say what the program leaves out: from its first answer the
/// formats `out`.
fn bench_lacking(
    name: &str,
    out: &[&'static str],
    add: impl FnOnce(&mut Registrar, &Ran),
) -> Bench {
    let lacks = Arc::<Lacks>::default();
    lacks.leave_formats(out);
    let by = lacks.clone();
    let mut it = bench_of(name, |r, ran| {
        add(r, ran);
        r.availability(by).expect("the first");
    });
    it.lacks = lacks;
    it
}

/// View with what `add` registers, and a folder with two PDFs, a broken one, two plans and the file
/// `kept`; it is the settings folder too.
fn bench_of(name: &str, add: impl FnOnce(&mut Registrar, &Ran)) -> Bench {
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
    add(&mut r, &ran);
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

    /// Whether the open dialog lists the format `name`.
    fn lists(&self, name: &str) -> bool {
        self.session.formats().any(|(listed, _)| listed == name)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    fn give(&mut self, name: &str) -> Result<Value, Error> {
        let path = self.path(name);
        self.run("file.open", json!({ "path": path.to_str().unwrap() }))
    }

    /// Switches extensions.
    fn switch(&mut self, ids: &[&str], on: bool) {
        for id in ids {
            (self.run("app.extension", json!({ "id": id, "on": on }))).expect("the switch");
        }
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
    // One that a format opens too, on or off, is a document's.
    let mut it = two_uses("recent-two");
    for on in [true, false] {
        it.switch(&[FIRST, SECOND], on);
        let stored = Recent::from_json(&stored).expect("the list reads");
        it.session.set_recent(stored);
        assert_eq!(it.recent(), ["a.plan", "b.pdf"], "on: {on}");
    }
}

/// The settings each run of `sheets.add` had.
type Told = Arc<Mutex<Vec<Value>>>;

/// Two formats, `.sheet` and `.roll`, whose files go to `sheets.add` all together; it refuses more
/// than three.
struct Sheets(Told);

impl wire::Guest for Sheets {
    fn declare(&self) -> wire::Declaration {
        let format = |extension: &str| wire::FormatDecl {
            id: format!("sheets.{extension}"),
            extensions: vec![extension.to_string()],
            gives: wire::Gives::Command {
                id: "sheets.add".to_string(),
                several: true,
            },
            ..to_command()
        };
        wire::Declaration {
            about: wire::About {
                id: "sheets".to_string(),
                version: "1.0".to_string(),
                ..Default::default()
            },
            commands: vec![wire::CommandDecl {
                id: "sheets.add".to_string(),
                settings: json!({ "type": "object", "properties": { "path": {} } }),
                output: json!({ "type": "object" }),
                ..Default::default()
            }],
            formats: vec![format("sheet"), format("roll")],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        let wire::Request::Run { settings, .. } = request else {
            return Ok(wire::Response::Done);
        };
        let many = settings["path"].as_array().is_some_and(|all| all.len() > 3);
        self.0.lock().unwrap().push(settings);
        match many {
            true => Err(wire::Failure::new("sheets.many")),
            false => Ok(wire::Response::Output(json!({}))),
        }
    }
}

/// files that come together to a command that asks for all are one run of it, `path`
/// an array in their order, for one file too; on the document shown, and once one that opens shows.
#[test]
fn files_that_come_together_are_one_run() {
    let told = Told::default();
    let mut it = bench_of("together", |r, ran| {
        let (told, ran) = (Arc::clone(&told), Arc::clone(ran));
        let sheets: GuestMaker = Arc::new(move || Box::new(Sheets(Arc::clone(&told))));
        r.guest_made(Origin::Module, sheets).expect("it registers");
        let plans: GuestMaker = Arc::new(move || {
            let ran = Arc::clone(&ran);
            Box::new(Plans {
                ran,
                declares: true,
            })
        });
        r.guest_made(Origin::Module, plans).expect("it registers");
    });
    for (one, other, together) in [
        ("a.sheet", "b.SHEET", true),
        ("a.sheet", "b.roll", true),
        ("a.sheet", "a.plan", false),
        ("a.plan", "b.plan", false),
        ("a.sheet", "a.pdf", false),
    ] {
        assert_eq!(
            it.session.go_together(one, other),
            together,
            "{one}, {other}"
        );
        assert_eq!(
            it.session.go_together(other, one),
            together,
            "{other}, {one}"
        );
    }
    let paths = |it: &Bench, names: &[&str]| -> Vec<String> {
        let path = |name: &&str| it.path(name).to_str().unwrap().to_string();
        names.iter().map(path).collect()
    };
    // There on the disk: a file that is not there is open to nobody.
    for name in ["b.sheet", "a.roll", "c.sheet", "d.sheet"] {
        std::fs::write(it.path(name), "sheet").expect("the file is written");
    }
    let runs = || std::mem::take(&mut *told.lock().unwrap());
    let rows: [&[&str]; 3] = [
        &["b.sheet"],
        &["b.sheet", "a.roll", "c.sheet"],
        &["b.sheet", "a.roll", "c.sheet", "d.sheet"],
    ];
    for opens in [false, true] {
        for names in rows {
            let all = paths(&it, names);
            let refused = names.len() > 3;
            let watch = it.session.watch(it.window);
            it.give("one.pdf").expect("the PDF opens");
            if !opens {
                it.settle();
            }
            it.session.bring_with(it.window, all[1..].to_vec());
            let given = it.give(names[0]);
            if opens {
                assert_eq!(it.session.file_watched(watch), WaitingFile::Waits);
                assert_eq!(runs(), Vec::<Value>::new(), "not before the document shows");
                let open = it.session.open_files();
                let holds = |path: &String| open.refuse(Path::new(path)).is_err();
                assert!(all.iter().all(holds), "each is open while it waits");
                it.settle();
            }
            assert_eq!(runs(), [json!({ "path": all })], "{opens}, {names:?}");
            let of_wait = it.session.file_watched(watch);
            match (opens, refused) {
                (false, _) => assert_eq!(given.is_err(), refused, "{names:?}"),
                (true, true) => assert!(matches!(of_wait, WaitingFile::Refused(_))),
                (true, false) => assert_eq!(of_wait, WaitingFile::Over),
            }
            it.session.unwatch(watch);
        }
    }
    // What came with one file is not kept for the next, nor given to a command that takes one.
    it.give("b.sheet").expect("the command runs");
    let others = paths(&it, &["c.sheet"]);
    it.session.bring_with(it.window, others);
    it.give("a.plan").expect("the command runs");
    it.give("b.sheet").expect("the command runs");
    let one = json!({ "path": paths(&it, &["b.sheet"]) });
    assert_eq!(runs(), [one.clone(), one]);
    assert_eq!(it.ran().len(), 1);
}

/// where one format gives `.plan` to a command and others open it, the way the file comes
/// and the switches, as they are when it comes, say which: with a document shown, brought to it
/// (`onto_document`) and by itself. The last state is a fault, not a switch: a file brought to a
/// document never takes its place for it.
#[test]
fn an_ending_with_two_uses_goes_by_its_way_and_the_switches() {
    #[derive(Clone, Copy, Debug)]
    enum Goes {
        Command,
        Opens,
        /// The error and the extension it names.
        Refused(&'static str, &'static str),
    }
    use Goes::{Command, Opens, Refused};
    const EVERY: [&str; 4] = [PLANS, LOADS, FIRST, SECOND];
    let off = |id| Refused("extension.off", id);
    // What is off, and where the file goes brought to the document, then by itself.
    let rows: [(&[&str], Option<Goes>, Goes); 6] = [
        (&[], Some(Command), Opens),
        (&[FIRST, SECOND], Some(Command), Command),
        (&[LOADS], Some(Opens), Opens),
        (&[PLANS], Some(Opens), Opens),
        (&[FIRST, SECOND, LOADS], Some(off(LOADS)), off(FIRST)),
        (&[FIRST], None, Opens),
    ];
    let mut it = two_uses("table");
    let comes = |it: &mut Bench, onto: bool, goes: Goes, row: &str| {
        it.give("one.pdf").expect("the PDF opens");
        it.settle();
        assert_eq!((it.shown(), it.message()), (Some("one.pdf"), None), "{row}");
        let path = it.path("a.plan");
        let mut settings = json!({ "path": path.to_str().unwrap() });
        if onto {
            settings["onto_document"] = json!(true);
        }
        let given = it.run("file.open", settings);
        it.settle();
        let refused = given.err().or(it.message());
        let refused = refused.map(|e| (e.code, e.get("id").map(str::to_string)));
        let on_one = ("a.plan".to_string(), Some("one.pdf".to_string()));
        let (shown, ran, error) = match goes {
            Command => ("one.pdf", vec![on_one], None),
            Opens => ("a.plan", vec![], None),
            Refused(code, id) => ("one.pdf", vec![], Some((code, Some(id.to_string())))),
        };
        assert_eq!(refused, error, "{row}");
        assert_eq!((it.shown(), it.ran()), (Some(shown), ran), "{row}");
    };
    for (out, onto, by_itself) in rows {
        it.switch(&EVERY, true);
        it.switch(out, false);
        if let Some(goes) = onto {
            comes(&mut it, true, goes, &format!("{out:?} off, onto"));
        }
        comes(
            &mut it,
            false,
            by_itself,
            &format!("{out:?} off, by itself"),
        );
    }

    it.switch(&EVERY, true);
    it.run("loads.break", json!({})).expect_err("it panics");
    let stopped = Refused("extension.stopped", LOADS);
    comes(&mut it, true, stopped, "stopped, onto");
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

    // A host's file with two uses is a document: refused, where it is, by a format that opens.
    let mut it = two_uses("handle");
    let handle = (it.session.disk().handle(&it.path("a.plan"))).expect("a handle");
    for (on, shown, refused) in [
        (true, Some("a.plan"), None),
        (false, Some("a.plan"), Some(("extension.off", Some(FIRST)))),
    ] {
        it.switch(&[FIRST, SECOND], on);
        (it.run("file.open", json!({ "handle": handle.as_str() }))).expect("an opening begins");
        it.settle();
        let message = it.message();
        let message = message.as_ref().map(|error| (error.code, error.get("id")));
        assert_eq!(message, refused, "on: {on}");
        assert_eq!((it.shown(), it.ran()), (shown, vec![]), "on: {on}");
    }

    let mut it = bench("none", false);
    it.give("a.plan").expect("a file View does not know opens");
    it.settle();
    assert_eq!(it.message().map(|error| error.code), Some("open.pdf"));
}

/// a file given while a PDF is made waits for that document; the one still shown is
/// not what its command runs on.
#[test]
fn a_file_waits_for_a_pdf_being_made() {
    let switches: Arc<wrapped::Switches> = Arc::default();
    let returns: Arc<AtomicBool> = Arc::default();
    let (may_return, pdf) = (Arc::clone(&returns), info_pdf());
    let source = wrapped::wrap(&pdf);
    switches.makes(move |reach| {
        while !may_return.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        wrapped::give(reach, &pdf, Vec::new())
    });
    let mut it = bench_of("waits-making", |r, ran| {
        let of = Arc::clone(ran);
        let make: GuestMaker = Arc::new(move || {
            let (ran, declares) = (Arc::clone(&of), true);
            Box::new(Plans { ran, declares })
        });
        r.guest_module(make).expect("the module registers");
        (r.guest_made(Origin::Module, wrapped::maker(&switches))).expect("the toy registers");
    });
    std::fs::write(it.path("b.wrapped"), source).expect("the file is written");
    it.give("one.pdf").expect("the PDF opens");
    it.settle();
    it.give("b.wrapped").expect("an opening begins");
    let start = std::time::Instant::now();
    while switches.made.load(Ordering::SeqCst) == 0 {
        it.session.poll(&it.jobs);
        assert!(start.elapsed().as_secs() < 60, "the making begins");
    }
    it.give("a.plan").expect("the file waits");
    it.asked();
    assert_eq!((it.shown(), it.ran()), (Some("one.pdf"), vec![]));
    returns.store(true, Ordering::SeqCst);
    it.settle();
    let ran = ("a.plan".to_string(), Some("b.wrapped".to_string()));
    assert_eq!(it.ran(), [ran]);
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

/// a format that opens files and is left out, told by its extension or by its leading
/// bytes, makes its file one View does not know, its extension on or unavailable; the next revision
/// without the name gives it back. One is named in the first answer, one at a later revision.
#[test]
fn a_format_left_out_is_one_view_does_not_know() {
    for (id, format, file, first) in [
        (FIRST, "first.plan", "a.bin", true),
        (SECOND, "second.plan", "a.plan", false),
    ] {
        let out: &[&str] = if first { &[format] } else { &[] };
        let mut it = bench_lacking(&format!("format-{id}"), out, |r, _| {
            add_uses(r, id, Origin::Module)
        });
        std::fs::write(it.path("a.bin"), b"a plan").expect("the file is written");
        if !first {
            it.lacks.leave_formats(&[format]);
            it.session.poll(&it.jobs);
        }
        assert!(!it.lists(PLAN_PAGES), "{id}");
        for unavailable in [None, Some(id)] {
            it.lacks.set(unavailable);
            it.session.poll(&it.jobs);
            it.give(file).expect("an opening begins");
            it.settle();
            let message = it.message().map(|error| error.code);
            assert_eq!(message, Some("open.pdf"), "{id}, {unavailable:?}");
            assert_eq!(it.shown(), None, "{id}, {unavailable:?}");
        }
        it.lacks.set(None);
        it.lacks.leave_formats(&[]);
        it.session.poll(&it.jobs);
        assert!(it.lists(PLAN_PAGES), "{id}");
        it.give(file).expect("an opening begins");
        it.settle();
        assert_eq!((it.shown(), it.message()), (Some(file), None), "{id}");
    }
}

/// of an ending with two uses, either side can be left out, and the other has the file both
/// ways it comes: brought to the document (`onto_document`) and by itself.
#[test]
fn either_use_of_an_ending_can_be_left_out() {
    let mut it = bench_lacking("uses-left-out", &[], |r, ran| {
        add_two_uses(r, ran, Origin::Module)
    });
    let on_one = ("a.plan".to_string(), Some("one.pdf".to_string()));
    for (out, goes) in [
        (&["first.plan", "second.plan"][..], true),
        (&["works.plan"], false),
    ] {
        it.lacks.leave_formats(out);
        it.session.poll(&it.jobs);
        assert_eq!(it.session.goes_to_command("a.plan"), goes, "{out:?}");
        for onto in [true, false] {
            it.give("one.pdf").expect("the PDF opens");
            it.settle();
            let path = it.path("a.plan");
            let mut settings = json!({ "path": path.to_str().unwrap() });
            if onto {
                settings["onto_document"] = json!(true);
            }
            it.run("file.open", settings).expect("the file is taken");
            it.settle();
            let (shown, ran) = match goes {
                true => ("one.pdf", vec![on_one.clone()]),
                false => ("a.plan", vec![]),
            };
            assert_eq!(it.message(), None, "{out:?}, {onto}");
            assert_eq!(
                (it.shown(), it.ran()),
                (Some(shown), ran),
                "{out:?}, {onto}"
            );
        }
    }
}

/// a name of nobody and the format of a built-in extension are passed by.
#[test]
fn a_name_of_nobody_and_a_built_in_format_stay() {
    let mut it = bench_lacking("built-in-format", &[], |r, _| {
        add_uses(r, SECOND, Origin::BuiltIn)
    });
    it.lacks.leave_formats(&["second.plan", "nobody.plan"]);
    it.session.poll(&it.jobs);
    assert!(it.lists(PLAN_PAGES));
    it.give("a.plan").expect("an opening begins");
    it.settle();
    assert_eq!((it.shown(), it.message()), (Some("a.plan"), None));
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
        "withheld_formats",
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
