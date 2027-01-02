//! The files beside the opened one: a made reader of
//! forms, a page of one ink a form, whose tint is the file's first byte, and a maker of a PDF in the
//! same extension.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

use ifpdf_view_document::Tilt;
use ifpdf_view_document::testing::pages_pdf;
use ifpdf_view_drawing::{EngineRender, TileCache, TileStore, ViewImage};
use ifpdf_view_extension as wire;
use ifpdf_view_host::Stop;
use ifpdf_view_host::watch::Periods;
use serde_json::{Value, json};

use super::changed::FileStatus;
use super::changed::thread::{Asked, Looker, Ops};
use crate::Orientation;
use crate::jobs::Jobs;
use crate::view::{Coming, Keep, apply};
use crate::{
    Attendant, Attending, Error, News, Origin, Registrar, RunContext, Session, Turn, ViewExtension,
    WindowId, WindowRequest, Zoom,
};

type Answer = Result<wire::Response, wire::Failure>;

/// Where a call of the extension is.
#[derive(Clone, Copy, Debug)]
enum At<'a> {
    /// A `Describe`, before its first question.
    Describe,
    /// The file is looked at, none of its bytes read.
    Read(&'a str),
    Draw,
    Make,
}

type Hook = Arc<dyn Fn(&mut dyn wire::Reach, At<'_>) -> Result<(), wire::Failure> + Send + Sync>;

/// What the test and all instances of the extension share.
#[derive(Default)]
struct Desk {
    hook: Mutex<Option<Hook>>,
    /// How many inks more it describes, of the opened file, or fewer, the last ones.
    inks: AtomicIsize,
    /// It takes no neighbor that was not added.
    added_alone: AtomicBool,
    /// What came, in its order: each call's name with the answer it was told; and each answer of View.
    log: Mutex<Vec<(&'static str, Value)>>,
    made: AtomicUsize,
    /// What it reads of the document at each `Opened`, with `again`.
    opened: Mutex<Vec<(Value, bool)>>,
    /// The attendant found the extension to know the document its news was of.
    told: Mutex<Vec<bool>>,
}

impl Desk {
    fn hook(
        &self,
        hook: impl Fn(&mut dyn wire::Reach, At<'_>) -> Result<(), wire::Failure> + Send + Sync + 'static,
    ) {
        *self.hook.lock().unwrap() = Some(Arc::new(hook));
    }

    fn at(&self, reach: &mut dyn wire::Reach, at: At<'_>) -> Result<(), wire::Failure> {
        let hook = self.hook.lock().unwrap().clone();
        hook.map_or(Ok(()), |hook| hook(reach, at))
    }

    fn write(&self, what: &'static str, value: Value) {
        self.log.lock().unwrap().push((what, value));
    }

    /// What was written of `what` since the last time the log was taken, in its order.
    fn of(&self, what: &str) -> Vec<Value> {
        let log = self.log.lock().unwrap();
        let of = log.iter().filter(|(name, _)| *name == what);
        of.map(|(_, value)| value.clone()).collect()
    }

    fn clear(&self) {
        self.log.lock().unwrap().clear();
    }
}

struct Forms {
    desk: Arc<Desk>,
    /// The numbers of the files its inks are of.
    files: Vec<u32>,
    shift: u8,
}

/// The first byte of a file, the whole of it read.
fn tint(reach: &mut dyn wire::Reach, file: u32, length: u64) -> Result<u8, wire::Failure> {
    let bytes = reach.read(file, 0, u32::try_from(length).expect("a short file"))?;
    Ok(bytes[0])
}

fn list(reach: &mut dyn wire::Reach) -> Result<wire::FilesBeside, wire::Failure> {
    match reach.ask(wire::Query::FilesBeside)? {
        wire::Answer::FilesBeside(list) => Ok(list),
        other => panic!("{other:?}"),
    }
}

fn file(
    reach: &mut dyn wire::Reach,
    query: wire::Query,
) -> Result<wire::FileBeside, wire::Failure> {
    match reach.ask(query)? {
        wire::Answer::FileBeside(file) => Ok(file),
        other => panic!("{other:?}"),
    }
}

impl Forms {
    fn describe(
        &mut self,
        reach: &mut dyn wire::Reach,
        length: u64,
        answer: Option<Value>,
    ) -> Result<wire::Sheets, wire::Failure> {
        self.desk.at(reach, At::Describe)?;
        let list = list(reach)?;
        self.desk.write("list", json!(list));
        self.files.clear();
        let mut inks = Vec::new();
        let alone = self.desk.added_alone.load(Ordering::SeqCst);
        for one in &list.files {
            if alone && one.file != 0 && !one.added {
                continue;
            }
            let told = file(reach, wire::Query::FileOf { file: one.file })?;
            self.desk.write("file", json!([one.name, told]));
            let wire::FileBeside::There { length, .. } = told else {
                continue;
            };
            let read = (self.desk.at(reach, At::Read(&one.name)))
                .and_then(|()| tint(reach, one.file, length));
            match read {
                Ok(_) => {
                    self.files.push(one.file);
                    inks.push(wire::SheetInk {
                        name: one.name.clone(),
                        cmyk: None,
                    });
                }
                Err(failure) if failure.key == wire::ENDED => return Err(failure),
                Err(failure) => self.desk.write("lost", json!([one.name, failure.key])),
            }
        }
        let more = self.desk.inks.load(Ordering::SeqCst);
        for _ in 0..more {
            self.files.push(0);
            inks.push(wire::SheetInk {
                name: "more.tif".to_string(),
                cmyk: None,
            });
        }
        inks.truncate(inks.len() - usize::try_from(-more).unwrap_or(0));
        self.files.truncate(inks.len());
        let of = |name: &str| (answer.as_ref()).and_then(|answer| answer[name].as_f64());
        let side = |name: &str| of(name).unwrap_or(0.0);
        self.shift = side("tint") as u8;
        let names: Vec<_> = list.files.iter().map(|one| one.name.clone()).collect();
        Ok(wire::Sheets {
            pages: vec![wire::Sheet {
                name: None,
                size: [200.0 + side("left") + side("right"), 300.0 + side("top")],
                bleed: None,
                trim: None,
                inks: (0..inks.len() as u32).collect(),
                anchor: [side("left"), side("top")],
            }],
            inks,
            about: Some(json!({ "answer": answer, "length": length, "names": names })),
        })
    }

    fn draw(&mut self, reach: &mut dyn wire::Reach, region: [u32; 4]) -> Result<(), wire::Failure> {
        self.desk.at(reach, At::Draw)?;
        let [left, top, right, bottom] = region;
        let samples = (right - left) as usize * (bottom - top) as usize;
        for (ink, of) in self.files.iter().enumerate() {
            let tint = tint(reach, *of, 1)?;
            reach.plate(ink as u32, vec![tint + self.shift; samples])?;
        }
        Ok(())
    }
}

const MAKER: &str = "forms.made";

impl wire::Guest for Forms {
    fn declare(&self) -> wire::Declaration {
        let format = |id: &str, ending: &str, gives| wire::FormatDecl {
            id: id.to_string(),
            name: format!("Form {ending}"),
            extensions: vec![ending.to_string()],
            starts: Vec::new(),
            gives,
            turns: true,
        };
        let command = |id: &str| wire::CommandDecl {
            id: id.to_string(),
            settings: json!({ "type": "object", "properties": { "effects": {} } }),
            output: json!({ "type": "object" }),
            ..Default::default()
        };
        wire::Declaration {
            about: wire::About {
                id: "forms".to_string(),
                version: "1.0.0".to_string(),
                ..Default::default()
            },
            formats: vec![
                format("forms.form", "tif", wire::Gives::Pages),
                format(
                    MAKER,
                    "made",
                    wire::Gives::Pdf {
                        from_pdf: false,
                        lines: false,
                    },
                ),
            ],
            commands: vec![command("forms.do")],
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: "command-forms-do = Do\n    .description = Does what it is told.\n"
                    .to_string(),
            }],
            ..Default::default()
        }
    }

    fn handle(&mut self, reach: &mut dyn wire::Reach, request: wire::Request) -> Answer {
        let about =
            |reach: &mut dyn wire::Reach, window| match reach.ask(wire::Query::About { window })? {
                wire::Answer::About(about) => Ok(about.unwrap_or_default()),
                other => panic!("{other:?}"),
            };
        match request {
            wire::Request::Describe { length, answer, .. } => {
                self.desk.write("describe", json!(answer));
                let sheets = self.describe(reach, length, answer)?;
                Ok(wire::Response::Described(wire::Described::Pages(sheets)))
            }
            wire::Request::Draw { region, .. } => {
                self.desk.write("draw", json!(self.shift));
                self.draw(reach, region)?;
                Ok(wire::Response::Done)
            }
            wire::Request::Make { .. } => {
                self.desk.at(reach, At::Make)?;
                reach.give(&pages_pdf(
                    200.0,
                    300.0,
                    &[("<< >>".to_string(), Vec::new())],
                ))?;
                Ok(wire::Response::Made {
                    remarks: Vec::new(),
                    about: None,
                })
            }
            wire::Request::Opened { window, again } => {
                let about = about(reach, window)?;
                self.desk.opened.lock().unwrap().push((about, again));
                Ok(wire::Response::Done)
            }
            wire::Request::Run {
                window, settings, ..
            } => {
                let about = about(reach, window.expect("a window"))?;
                let effects = settings.get("effects").cloned().unwrap_or(json!([]));
                Ok(wire::Response::Ran {
                    output: json!({ "about": about }),
                    effects: serde_json::from_value(effects).expect("effects"),
                })
            }
            _ => Ok(wire::Response::Done),
        }
    }
}

struct Hears(Arc<Desk>);

impl Attendant for Hears {
    fn news(&mut self, _: &mut Attending<'_>, news: News) {
        if matches!(news, News::Opened { .. }) {
            // The guests have heard of each document told here.
            let heard = self.0.opened.lock().unwrap().len();
            let mut told = self.0.told.lock().unwrap();
            let more = told.len() < heard;
            told.push(more);
        }
    }

    fn turn(&mut self, _: &mut Attending<'_>) -> Turn {
        Turn::default()
    }
}

struct Bench {
    desk: Arc<Desk>,
    registrar: Registrar,
    session: Session,
    jobs: Jobs,
    window: WindowId,
    folder: PathBuf,
    /// The seconds of a file's last time: each save has a later one, on every file system.
    time: u64,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Bench {
    /// A window of 800 × 600, `files` in a folder of its own, each of 10 bytes of its tint.
    fn new(name: &str, files: &[(&str, u8)]) -> Bench {
        let desk = Arc::new(Desk::default());
        let mut registrar = Registrar::new();
        (registrar.add(&ViewExtension)).expect("View's extension registers");
        let of = Arc::clone(&desk);
        let make = Arc::new(move || {
            of.made.fetch_add(1, Ordering::SeqCst);
            Box::new(Forms {
                desk: Arc::clone(&of),
                files: Vec::new(),
                shift: 0,
            }) as Box<dyn wire::Guest>
        });
        (registrar.guest_made(Origin::Module, make)).expect("the forms register");
        (registrar.program_attendant("hears", Box::new(Hears(Arc::clone(&desk)))))
            .expect("the attendant registers");
        let mut session = Session::new(Arc::new(EngineRender));
        (registrar.give_points(&mut session)).expect("the points hold");
        desk.made.store(0, Ordering::SeqCst);
        static BENCHES: AtomicUsize = AtomicUsize::new(0);
        let (process, count) = (std::process::id(), BENCHES.fetch_add(1, Ordering::Relaxed));
        let folder =
            std::env::temp_dir().join(format!("ifpdf-view-beside-{process}-{count}-{name}"));
        std::fs::create_dir_all(&folder).expect("a scratch folder");
        let window = session.open_window();
        session.set_area(window, 800.0, 600.0, 1.0);
        let mut bench = Bench {
            desk,
            registrar,
            session,
            jobs: Jobs::new(2, None),
            window,
            folder,
            time: 1_700_000_000,
        };
        for (name, tint) in files {
            bench.save(name, *tint, 10);
        }
        bench
    }

    fn save(&mut self, name: &str, tint: u8, length: usize) -> PathBuf {
        let path = self.folder.join(name);
        std::fs::write(&path, vec![tint; length]).expect("the file is written");
        self.time += 10;
        dated(&path, self.time);
        path
    }

    fn run(&mut self, id: &str, settings: Value) -> Result<Value, Error> {
        let mut cx = RunContext::new(&mut self.session, Some(self.window), &self.jobs);
        self.registrar.registry().run_json(&mut cx, id, settings)
    }

    /// Has the extension's command end with `effects`, and gives what it knew of its document before.
    fn effects(&mut self, effects: &[wire::Effect]) -> Value {
        let ran = self.run("forms.do", json!({ "effects": effects }));
        ran.expect("the command runs")["about"].clone()
    }

    fn answer(&mut self, answer: Value) -> Value {
        self.effects(&[wire::Effect::RemakeFile { answer }])
    }

    fn start(&mut self, name: &str) {
        let path = self.folder.join(name);
        (self.run("file.open", json!({ "path": path }))).expect("it is opened");
    }

    fn open(&mut self, name: &str) {
        self.start(name);
        self.settle();
    }

    fn reload(&mut self) {
        (self.run("file.reload", json!({}))).expect("it is reloaded");
        self.settle();
    }

    fn until(&mut self, what: &str, done: impl Fn(&Session) -> bool) {
        let start = Instant::now();
        while !done(&self.session) {
            self.session.poll(&self.jobs);
            assert!(start.elapsed() < Duration::from_secs(60), "{what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn settle(&mut self) {
        self.session.poll(&self.jobs);
        self.until("nothing runs", |session| !session.busy());
    }

    fn hash(&self) -> [u8; 32] {
        let shown = self.session.shown(self.window).expect("a document");
        shown.document.hash()
    }

    fn id(&self) -> crate::DocumentId {
        let view = self.session.view(self.window).expect("the window");
        view.document().expect("a document")
    }

    /// Lets the instances go and looks at the page at `ppi`: a new one describes the file, and draws.
    fn draws_anew(&mut self, ppi: f64) {
        self.session.readers.rest_all();
        (self.session).set_zoom(self.window, Zoom::Pixels(ppi), None);
        self.settle();
    }

    /// The session's tiles on the disk, in the folder's `tiles`; whether a document has any there.
    fn stores(&mut self) {
        let store = TileStore::open(&self.folder.join("tiles"), 1 << 30).expect("a store");
        (self.session).set_tile_cache(TileCache::new(1 << 30, Some(store)));
    }

    fn stored(&self, hash: [u8; 32]) -> bool {
        self.session.cache.store().expect("a store").settle();
        let name: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
        let mut folders = vec![self.folder.join("tiles")];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).expect("a folder") {
                let path = entry.expect("an entry").path();
                if path.to_string_lossy().contains(&name) {
                    return true;
                }
                if path.is_dir() {
                    folders.push(path);
                }
            }
        }
        false
    }

    fn message(&self) -> Option<Error> {
        self.session.view(self.window)?.message().cloned()
    }

    /// Each ink with its tint in the picture.
    #[track_caller]
    fn tints(&self) -> BTreeMap<String, u8> {
        let view = self.session.view(self.window).expect("the window");
        assert_eq!(*view.state(), crate::DrawState::Idle);
        let tiles = view.held_tiles();
        let tile = (tiles.iter())
            .find(|tile| tile.key.ppi == view.ppi())
            .expect("the page is drawn");
        let of = tile.plates.iter();
        of.map(|plate| (plate.name.to_string(), plate.samples[0]))
            .filter(|(name, _)| name.to_lowercase().ends_with(".tif"))
            .collect()
    }

    /// The names of the last list, `+` before an added one, with the numbers.
    fn listed(&self) -> Vec<(u64, String)> {
        let list = self.desk.of("list").pop().expect("a list was asked");
        let files = list["files"].as_array().expect("its files").iter();
        let name = |one: &Value| {
            let added = if one["added"] == json!(true) { "+" } else { "" };
            format!("{added}{}", one["name"].as_str().expect("a name"))
        };
        files
            .map(|one| (one["file"].as_u64().expect("a number"), name(one)))
            .collect()
    }

    /// Gives the session what a look finds at the opened file now.
    fn notice(&mut self, name: &str) {
        let path = self.folder.join(name);
        let mut asked = Asked {
            at_once: true,
            ..Asked::default()
        };
        let open = self.session.shown(self.window).expect("a document");
        self.session.asks(self.window, open, &mut asked);
        asked.looks = Some(Periods::default());
        (asked.seen, asked.beside) = (true, false);
        let mut looker = Looker::new(path.clone(), Arc::new(Ops::default()));
        let mut now = Instant::now();
        for _ in 0..40 {
            let (slept, taken) = looker.turn(&asked, now, &Stop::new());
            if let Some(taken) = taken {
                self.session.file_taken(&path, &taken);
                return;
            }
            now += slept;
        }
        panic!("no version at rest");
    }
}

fn dated(path: &Path, seconds: u64) {
    let file = std::fs::File::options().write(true).open(path);
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
    file.and_then(|file| file.set_modified(time))
        .expect("its time is set");
}

fn listed(names: &[(u64, &str)]) -> Vec<(u64, String)> {
    (names.iter())
        .map(|(file, name)| (*file, name.to_string()))
        .collect()
}

fn tints(of: &[(&str, u8)]) -> BTreeMap<String, u8> {
    of.iter()
        .map(|(name, tint)| (name.to_string(), *tint))
        .collect()
}

/// a reader of pages is told the files of its endings beside the opened one, what they are, and
/// their bytes, a draw those that were looked at; it asks for none by a name. A maker of a PDF asks by
/// a name alone.
#[test]
fn a_format_reads_the_files_beside_its_own() {
    let forms = [("job_C.tif", 10), ("job_M.TIF", 20)];
    let mut bench = Bench::new("list", &forms);
    for other in ["._job_C.tif", "notes.txt"] {
        bench.save(other, 90, 10);
    }
    std::fs::create_dir(bench.folder.join("x.tif")).expect("a subfolder");
    let time = bench.time;
    dated(&bench.folder.join("job_M.TIF"), time);
    bench.desk.hook(|reach, at| {
        match at {
            At::Describe => {
                let named = wire::Query::FileNamed {
                    name: "job_M.TIF".to_string(),
                };
                assert!(reach.ask(named).is_err(), "a reader of pages guesses");
            }
            At::Draw => {
                let other = reach.ask(wire::Query::FileOf { file: 7 });
                assert!(other.is_err() && reach.read(7, 0, 1).is_err());
            }
            _ => {}
        }
        Ok(())
    });
    bench.open("job_C.tif");
    assert_eq!(
        bench.listed(),
        listed(&[(0, "job_C.tif"), (1, "job_M.TIF")])
    );
    let told = wire::FileBeside::There {
        file: 1,
        length: 10,
        modified: Some(time * 1_000_000_000),
    };
    assert_eq!(bench.desk.of("file")[1], json!(["job_M.TIF", told]));
    assert_eq!(bench.tints(), tints(&forms));

    for more in ["a.tif", "b.tif", "z.tif"] {
        bench.save(more, 30, 10);
    }
    bench.session.set_beside(3, 15);
    bench.open("job_C.tif");
    let names: Vec<_> = bench.listed().into_iter().map(|(_, name)| name).collect();
    assert_eq!(names, ["b.tif", "job_C.tif", "job_M.TIF"]);
    assert_eq!(bench.desk.of("list").pop().unwrap()["more"], json!(true));
    if bench.folder.join("JOB_c.tif").exists() {
        bench.open("JOB_c.tif");
        let own = |(file, _): &&(u64, String)| *file == 0;
        let list = bench.listed();
        assert_eq!((list.len(), list.iter().filter(own).count()), (3, 1));
    }

    bench.save("long.bin", 1, 30);
    bench.save("job.made", 1, 10);
    let answers: Arc<Mutex<Vec<Value>>> = Arc::default();
    let heard = Arc::clone(&answers);
    bench.desk.hook(move |reach, at| {
        if matches!(at, At::Make) {
            for name in ["job_M.TIF", "none.tif", "long.bin"] {
                let name = name.to_string();
                let told = file(reach, wire::Query::FileNamed { name })?;
                if let wire::FileBeside::There { file, length, .. } = told {
                    assert_eq!(tint(reach, file, length)?, 20);
                }
                heard.lock().unwrap().push(json!(told));
            }
            assert!(list(reach).is_err(), "a maker lists the folder");
        }
        Ok(())
    });
    bench.open("job.made");
    assert_eq!(bench.message(), None);
    assert!(bench.session.shown(bench.window).is_some());
    let answers = answers.lock().unwrap();
    assert!(answers[0].get("there").is_some(), "{answers:?}");
    assert_eq!(answers[1], json!(wire::FileBeside::Absent));
    assert_eq!(answers[2], json!(wire::FileBeside::Large { length: 30 }));
}

/// A door a test holds: who comes waits before it, counted.
#[derive(Default)]
struct Door {
    shut: Mutex<bool>,
    opens: Condvar,
    came: AtomicUsize,
    left: AtomicBool,
}

impl Door {
    fn shut(&self) {
        *self.shut.lock().unwrap() = true;
    }

    fn open(&self) {
        *self.shut.lock().unwrap() = false;
        self.opens.notify_all();
    }

    fn pass(&self) {
        self.came.fetch_add(1, Ordering::SeqCst);
        let limit = Duration::from_secs(60);
        let shut = self.shut.lock().unwrap();
        let waited = (self.opens.wait_timeout_while(shut, limit, |shut| *shut)).unwrap();
        if waited.1.timed_out() {
            self.left.store(true, Ordering::SeqCst);
        }
    }

    fn came(&self) -> usize {
        self.came.load(Ordering::SeqCst)
    }
}

/// a folder that is silent holds no window: the opening is stopped, the next one waits for the same
/// call and has the whole list, and a reload stopped there leaves the document shown.
#[test]
fn a_silent_folder_holds_no_window() {
    let forms = [("job_C.tif", 10), ("job_M.tif", 20)];
    let mut bench = Bench::new("silent", &forms);
    let door = Arc::new(Door::default());
    let held = Arc::clone(&door);
    bench.session.folders.hooked(move || held.pass());
    door.shut();
    bench.start("job_C.tif");
    bench.until("the folder is listed", |_| door.came() == 1);
    bench.session.stop_drawing(bench.window);
    bench.settle();
    assert!(bench.session.shown(bench.window).is_none());

    bench.start("job_C.tif");
    let waits = Instant::now();
    while waits.elapsed() < Duration::from_millis(100) {
        bench.session.poll(&bench.jobs);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(bench.session.busy());
    assert_eq!(door.came(), 1, "no listing but the one left behind");
    door.open();
    bench.settle();
    assert_eq!(bench.tints(), tints(&forms));
    assert_eq!(bench.desk.of("list").pop().unwrap()["closed"], Value::Null);

    door.shut();
    let (came, hash) = (door.came(), bench.hash());
    (bench.run("file.reload", json!({}))).expect("it is reloaded");
    bench.until("the folder is compared", |_| door.came() > came);
    bench.session.stop_drawing(bench.window);
    bench.settle();
    assert_eq!((bench.hash(), bench.message()), (hash, None));
    door.open();
    assert!(
        !door.left.load(Ordering::SeqCst),
        "the door was held too long"
    );
}

/// a reload looks at the files beside too: another version of one, one more, one gone make a new
/// document, what the format does not read makes none. And the pictures are kept by the description.
#[test]
fn the_pictures_follow_the_files_beside() {
    let mut bench = Bench::new("key", &[("a.tif", 10), ("b.tif", 20)]);
    bench.open("a.tif");
    assert_eq!(bench.tints(), tints(&[("a.tif", 10), ("b.tif", 20)]));
    let first = bench.hash();
    bench.save("b.tif", 40, 10);
    bench.reload();
    assert_ne!(bench.hash(), first);
    assert_eq!(bench.tints(), tints(&[("a.tif", 10), ("b.tif", 40)]));
    bench.save("c.tif", 50, 10);
    bench.reload();
    let all = [("a.tif", 10), ("b.tif", 40), ("c.tif", 50)];
    assert_eq!(bench.tints(), tints(&all));
    std::fs::remove_file(bench.folder.join("b.tif")).expect("it goes");
    bench.reload();
    assert_eq!(bench.listed(), listed(&[(0, "a.tif"), (2, "c.tif")]));
    assert_eq!(bench.tints(), tints(&[("a.tif", 10), ("c.tif", 50)]));
    let same = bench.id();
    bench.reload();
    assert_eq!(bench.id(), same, "nothing changed");
    bench.save("notes.txt", 1, 10);
    bench.reload();
    assert_eq!(bench.id(), same, "a file the format does not read");

    let mut bench = Bench::new("alone", &[("a.tif", 10)]);
    bench.open("a.tif");
    assert_eq!(bench.tints(), tints(&[("a.tif", 10)]));
    let first = bench.hash();
    bench.desk.inks.store(1, Ordering::SeqCst);
    bench.open("a.tif");
    assert_ne!(bench.hash(), first);
    assert_eq!(bench.tints(), tints(&[("a.tif", 10), ("more.tif", 10)]));
}

/// a file beside that is another by now is no fault of the reader's: the drawing says which, and
/// the reload it sends to brings the new picture. One that fails while the document is described for
/// the first time is the reader's to leave out. An instance that describes other inks draws nothing.
#[test]
fn a_file_lost_on_the_way_breaks_no_document() {
    let mut bench = Bench::new("lost", &[("a.tif", 10), ("b.tif", 20)]);
    let (other, time) = (bench.folder.join("b.tif"), bench.time + 100);
    let changes = AtomicBool::new(true);
    bench.desk.hook(move |_, at| {
        if matches!(at, At::Draw) && changes.swap(false, Ordering::SeqCst) {
            std::fs::write(&other, [30; 10]).expect("it is written");
            dated(&other, time);
        }
        Ok(())
    });
    bench.open("a.tif");
    let told = |code| Some(Error::new(code));
    let lost = told("beside.changed").map(|error| error.arg("name", "b.tif"));
    assert_eq!(bench.message(), lost);
    bench.reload();
    assert_eq!(bench.tints(), tints(&[("a.tif", 10), ("b.tif", 30)]));

    let files = [("a.tif", 10), ("b.tif", 20), ("c.tif", 30), ("d.tif", 40)];
    let mut bench = Bench::new("written", &files);
    let (folder, time) = (bench.folder.clone(), bench.time + 100);
    bench.desk.hook(move |_, at| {
        let At::Read(name) = at else {
            return Ok(());
        };
        let path = folder.join(name);
        match name {
            "b.tif" => {
                std::fs::write(&path, [25; 10]).expect("it is written");
                dated(&path, time);
            }
            "c.tif" => std::fs::remove_file(&path).expect("it goes"),
            // No file there, for a moment.
            "d.tif" => {
                std::fs::rename(&path, folder.join("d.bak")).expect("it is put aside");
                std::fs::create_dir(&path).expect("a folder in its place");
            }
            _ => {}
        }
        Ok(())
    });
    bench.open("a.tif");
    let heard = [
        json!(["b.tif", wire::CHANGED]),
        json!(["c.tif", wire::GONE]),
        json!(["d.tif", wire::REFUSED]),
    ];
    assert_eq!(bench.desk.of("lost"), heard);
    assert_eq!(bench.tints(), tints(&[("a.tif", 10)]));
    bench.desk.hook(|_, _| Ok(()));
    std::fs::remove_dir(bench.folder.join("d.tif")).expect("the folder goes");
    let (aside, back) = (bench.folder.join("d.bak"), bench.folder.join("d.tif"));
    std::fs::rename(aside, back).expect("the file is back");
    bench.draws_anew(100.0);
    assert_eq!(bench.desk.made.load(Ordering::SeqCst), 2);
    assert_eq!(bench.desk.of("lost").len(), 6, "the other hears the same");
    assert_eq!(bench.tints(), tints(&[("a.tif", 10)]));
    bench.reload();
    let all = [("a.tif", 10), ("b.tif", 25), ("d.tif", 40)];
    assert_eq!(bench.tints(), tints(&all));

    bench.desk.inks.store(-1, Ordering::SeqCst);
    bench.draws_anew(110.0);
    assert_eq!(bench.message(), told("format.differs"));
    bench.desk.inks.store(0, Ordering::SeqCst);
    bench.draws_anew(120.0);
    assert_eq!(bench.tints(), tints(&all));
    bench.desk.inks.store(-1, Ordering::SeqCst);
    bench.draws_anew(130.0);
    assert_eq!(bench.message(), told("format.differs"));
    bench.reload();
    assert_eq!(bench.tints(), tints(&all[..2]));
}

/// new settings read nothing: the file is gone from the disk, and the one instance is told each
/// answer. A newer version of the file stays told, and is described by the last answer. What the
/// reader says of its document is there as anybody hears of it. No picture by an answer is stored.
#[test]
fn new_settings_read_no_file() {
    let mut bench = Bench::new("numbers", &[("a.tif", 10), ("b.tif", 20)]);
    bench.session.set_kept_limit(0);
    bench.stores();
    bench.open("a.tif");
    let first = bench.hash();
    assert!(bench.stored(first), "the store takes one without an answer");
    std::fs::remove_file(bench.folder.join("a.tif")).expect("it goes");
    let about = |tint: Option<u8>, length: usize| {
        let answer = tint.map(|tint| json!({ "tint": tint }));
        json!({ "answer": answer, "length": length, "names": ["a.tif", "b.tif"] })
    };
    let mut abouts = vec![about(None, 10)];
    for tint in [1, 2, 3] {
        assert_eq!(
            bench.answer(json!({ "tint": tint })),
            abouts[abouts.len() - 1]
        );
        bench.settle();
        assert_eq!(
            bench.tints(),
            tints(&[("a.tif", 10 + tint), ("b.tif", 20 + tint)])
        );
        abouts.push(about(Some(tint), 10));
        assert!(!bench.stored(bench.hash()));
    }
    assert_eq!(bench.desk.made.load(Ordering::SeqCst), 1);
    let told = [1, 2, 3].map(|tint| json!({ "tint": tint }));
    let told: Vec<_> = std::iter::once(Value::Null).chain(told).collect();
    assert_eq!(bench.desk.of("describe"), told);
    assert_eq!(bench.message(), None);

    bench.save("a.tif", 60, 14);
    bench.notice("a.tif");
    let status = |bench: &Bench| bench.session.file_status(bench.window);
    assert_eq!(status(&bench), Some(FileStatus::Changed));
    bench.answer(json!({ "tint": 4 }));
    bench.settle();
    abouts.push(about(Some(4), 10));
    assert_eq!(bench.tints(), tints(&[("a.tif", 14), ("b.tif", 24)]));
    assert_eq!(status(&bench), Some(FileStatus::Changed));
    bench.reload();
    abouts.push(about(Some(4), 14));
    assert_eq!(bench.tints(), tints(&[("a.tif", 64), ("b.tif", 24)]));
    assert_eq!(status(&bench), None);
    assert!(!bench.stored(bench.hash()));
    assert_eq!(bench.effects(&[]), abouts[abouts.len() - 1]);
    let opened = bench.desk.opened.lock().unwrap();
    let heard: Vec<_> = opened.iter().map(|(about, _)| about.clone()).collect();
    assert_eq!(heard, abouts);
    let again: Vec<_> = opened.iter().map(|(_, again)| *again).collect();
    assert_eq!(again, [false, true, true, true, true, false]);
    let told = bench.desk.told.lock().unwrap();
    assert_eq!(*told, vec![true; abouts.len()]);
    drop((opened, told));

    // An answer may be longer than one about a made PDF, and where another file opens it is nothing.
    let long = json!({ "tint": 5, "more": "x".repeat(wire::ABOUT_MAX) });
    bench.answer(long.clone());
    bench.settle();
    assert_eq!(bench.tints(), tints(&[("a.tif", 65), ("b.tif", 25)]));
    bench.start("b.tif");
    bench.answer(long);
    bench.settle();
    assert_eq!(bench.tints(), tints(&[("a.tif", 60), ("b.tif", 20)]));
}

/// An answer the reader cannot draw breaks the document by that answer alone: the next one draws, and so
/// does a reload, with nothing changed on the disk.
#[test]
fn an_answer_that_cannot_be_drawn_breaks_no_document() {
    let mut bench = Bench::new("undrawn", &[("a.tif", 10)]);
    let fails = Arc::new(AtomicBool::new(false));
    let now = Arc::clone(&fails);
    bench.desk.hook(
        move |_, at| match matches!(at, At::Draw) && now.load(Ordering::SeqCst) {
            true => Err(wire::Failure::new("no such tint")),
            false => Ok(()),
        },
    );
    bench.open("a.tif");
    let undrawn = |bench: &mut Bench, tint: u8| {
        fails.store(true, Ordering::SeqCst);
        bench.answer(json!({ "tint": tint }));
        bench.settle();
        assert_eq!(bench.message().expect("a message").code, "format.failed");
        fails.store(false, Ordering::SeqCst);
    };
    undrawn(&mut bench, 1);
    bench.answer(json!({ "tint": 2 }));
    bench.settle();
    assert_eq!(bench.message(), None);
    assert_eq!(bench.tints(), tints(&[("a.tif", 12)]));
    undrawn(&mut bench, 3);
    bench.reload();
    assert_eq!(bench.message(), None);
    assert_eq!(bench.tints(), tints(&[("a.tif", 13)]));
}

/// with one instance for all, a new answer stops the drawing by the former one, and is described
/// before the document shown draws again.
#[test]
fn a_new_answer_comes_before_the_drawing() {
    let mut bench = Bench::new("order", &[("a.tif", 10)]);
    bench.session.set_kept_limit(0);
    bench.open("a.tif");
    bench.session.set_reading(Duration::ZERO);
    let (draws, goes) = (
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicBool::new(false)),
    );
    let (came, go) = (Arc::clone(&draws), Arc::clone(&goes));
    bench.desk.hook(move |reach, at| {
        if !matches!(at, At::Draw) || go.load(Ordering::SeqCst) {
            return Ok(());
        }
        came.fetch_add(1, Ordering::SeqCst);
        let start = Instant::now();
        // A question of a stopped call fails.
        let canceled = |reach: &mut dyn wire::Reach| {
            !matches!(
                reach.ask(wire::Query::Canceled),
                Ok(wire::Answer::Canceled(false))
            )
        };
        while !(canceled(reach) && go.load(Ordering::SeqCst)) {
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "the drawing is not stopped"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        Err(wire::Failure::new(wire::ENDED))
    });
    bench.answer(json!({ "tint": 1 }));
    bench.until("the first answer draws", |_| {
        draws.load(Ordering::SeqCst) == 1
    });
    bench.answer(json!({ "tint": 2 }));
    // A call that waits looks up every 20 ms and then stands behind the others: half of that between
    // the two, and a little more before the place is free, has the drawing stand in front.
    let start = Instant::now();
    while bench.session.readers.waiting() == 0 {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "the description waits"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    std::thread::sleep(Duration::from_millis(10));
    let window = bench.window;
    bench.until("the description and the drawing wait", |session| {
        session.view(window).expect("the window").coming == Coming::Makes
            && session.readers.waiting() == 2
    });
    std::thread::sleep(Duration::from_millis(13));
    bench.desk.clear();
    goes.store(true, Ordering::SeqCst);
    bench.settle();
    let next = bench.desk.of("describe");
    assert_eq!(next[0], json!({ "tint": 2 }), "{next:?}");
    assert_eq!(bench.tints(), tints(&[("a.tif", 12)]));
}

/// a page that grows stays where it was: its anchor at the same point of the window, the picture
/// of the page before over that place until the first of the new one, an own frame of the repeat on the
/// artwork. So it is at an angle, where nothing is repeated.
#[test]
fn a_page_that_grows_stays_at_its_place() {
    let near = |a: [f64; 2], b: [f64; 2]| (0..2).all(|at| (a[at] - b[at]).abs() < 0.1);
    let angle = Tilt::of(10_000).expect("an angle");
    let turns = [
        ("upright", Orientation::default(), Tilt::NONE),
        ("turned", Orientation::default().turned(1), Tilt::NONE),
        ("mirrored", Orientation::default().mirror(), Tilt::NONE),
        ("at an angle", Orientation::default().turned(1), angle),
    ];
    for (name, turn, tilt) in turns {
        let mut bench = Bench::new(name, &[("a.tif", 10)]);
        let window = bench.window;
        bench.session.set_area(window, 150.0, 180.0, 1.0);
        bench.open("a.tif");
        bench.session.set_zoom(window, Zoom::Scale(1.0), None);
        let view = bench.session.views.get_mut(&window).expect("the window");
        view.orientation = turn;
        view.relayout(Keep::Place);
        bench.session.look(window, None, |turn, _| (turn, tilt));
        bench.settle();
        let upright = tilt == Tilt::NONE;
        if upright {
            let own = json!({ "rect": { "page": 1, "left": 40, "bottom": 60, "right": 160, "top": 260 } });
            (bench.run("repeat.own", own)).expect("an own frame");
            bench.settle();
        }
        let view = |bench: &Bench| bench.session.view(window).expect("the window").clone();
        let frame = |bench: &Bench| bench.session.own_frame(&view(bench));
        let (first, drawn) = (frame(&bench), bench.desk.of("draw").len());
        let anchored = |bench: &Bench| {
            let view = view(bench);
            let anchor = view.anchor().expect("an anchor");
            view.area_point(apply(tilt.affine(view.upright.expect("a page")), anchor))
                .expect("a page")
        };
        let stood = anchored(&bench);
        // No picture of the first answer's page is ever made.
        let held = Arc::new(AtomicBool::new(true));
        let holds = Arc::clone(&held);
        bench.desk.hook(move |reach, at| {
            while matches!(at, At::Draw) && holds.load(Ordering::SeqCst) {
                reach.ask(wire::Query::Canceled)?;
                std::thread::sleep(Duration::from_millis(1));
            }
            Ok(())
        });
        let old = Arc::clone(view(&bench).shown().expect("a picture"));
        let corner = |bench: &Bench, image: &Arc<ViewImage>| {
            let view = view(bench);
            let (shown, by) = view.shown_apart().expect("the picture of another page");
            assert!(Arc::ptr_eq(shown, image));
            let size = [200.0, 300.0];
            let top_left = apply(tilt.affine(size), [0.0, 0.0]);
            let [x, y] = apply(view.orientation().affine(tilt.size(size)), top_left);
            let origin = view.origin();
            [
                origin[0] + (x + by[0]) * view.scale(),
                origin[1] + (y + by[1]) * view.scale(),
            ]
        };
        for (answer, wide) in [
            (json!({ "left": 30.0, "top": 30.0 }), 230.0),
            (json!({ "left": 30.0, "top": 30.0, "right": 50.0 }), 280.0),
        ] {
            let before = bench.desk.opened.lock().unwrap().len();
            bench.answer(answer);
            let desk = Arc::clone(&bench.desk);
            bench.until("the page is described", |session| {
                assert!(
                    session
                        .view(window)
                        .is_some_and(|view| view.shown().is_some())
                );
                desk.opened.lock().unwrap().len() > before
            });
            let size = tilt.size([wide, 330.0]);
            assert_eq!(view(&bench).page_size(), Some(size), "{name}");
            let now = anchored(&bench);
            assert!(near(stood, now), "{name}: {stood:?}, then {now:?}");
            let now = corner(&bench, &old);
            assert!(
                near(stood, now),
                "{name}: the picture {stood:?}, then {now:?}"
            );
            let moved = first.map(|frame| frame.map(|side| side + 30.0));
            assert_eq!((frame(&bench), moved.is_some()), (moved, upright), "{name}");
        }
        held.store(false, Ordering::SeqCst);
        bench.until("its own picture", |session| {
            let view = session.view(window).expect("the window");
            assert!(view.shown().is_some());
            !session.busy()
        });
        assert!(view(&bench).shown_apart().is_none());
        assert!(!Arc::ptr_eq(view(&bench).shown().expect("a picture"), &old));
        assert!(near(stood, anchored(&bench)), "{name}");
        assert!(bench.desk.of("draw").len() > drawn);
        let again: Vec<_> = (bench.desk.opened.lock().unwrap().iter())
            .map(|(_, again)| *again)
            .collect();
        assert_eq!(again, [false; 3], "{name}");

        // Fit becomes the scale it had.
        bench.session.set_zoom(window, Zoom::Fit, None);
        bench.settle();
        let scale = view(&bench).scale();
        bench.answer(json!({ "left": 90.0, "top": 90.0 }));
        bench.settle();
        assert_eq!(view(&bench).scale(), scale, "{name}");
    }
}

/// a file the person adds to the document stands last in its list, marked, by a number of its own
/// through reloads and new settings; taken away it goes, or is a neighbor again; none is added to
/// another document.
#[test]
fn a_file_is_added_by_hand() {
    let mut bench = Bench::new("added", &[("a.tif", 10), ("b.tif", 20)]);
    bench.session.set_kept_limit(0);
    bench.desk.added_alone.store(true, Ordering::SeqCst);
    std::fs::create_dir(bench.folder.join("other")).expect("another folder");
    let far = bench.save("other/far.tif", 30, 10);
    let next = bench.save("other/next.tif", 40, 10);
    let wrong = bench.save("other/far.pdf", 50, 10);
    bench.open("a.tif");
    let window = bench.window;
    let source = |bench: &Bench| {
        bench
            .session
            .shown(window)
            .expect("a document")
            .source
            .clone()
    };
    // At each `Opened` since the last look, what the document tells is of the new description.
    let looked = AtomicUsize::new(0);
    let told = |bench: &Bench, tint: Option<u8>, names: &[&str]| {
        let opened = bench.desk.opened.lock().unwrap();
        let before = looked.swap(opened.len(), Ordering::SeqCst);
        assert!(opened.len() > before, "nothing was opened");
        let answer = tint.map(|tint| json!({ "tint": tint }));
        let about = json!({ "answer": answer, "length": 10, "names": names });
        for (heard, _) in &opened[before..] {
            assert_eq!(*heard, about);
        }
    };
    told(&bench, None, &["a.tif", "b.tif"]);
    let first = source(&bench);
    bench.answer(json!({ "tint": 1 }));
    bench.settle();
    told(&bench, Some(1), &["a.tif", "b.tif"]);
    assert_eq!(bench.tints(), tints(&[("a.tif", 11)]));
    assert_eq!(bench.listed(), listed(&[(0, "a.tif"), (1, "b.tif")]));

    // The command ends with the question to the person, over this document.
    let mut cx = RunContext::new(&mut bench.session, Some(window), &bench.jobs);
    let effects = json!({ "effects": [wire::Effect::AddFile, wire::Effect::AddFile] });
    (bench
        .registrar
        .registry()
        .run_json(&mut cx, "forms.do", effects))
    .expect("it runs");
    let asked = cx.take_requests();
    let [
        WindowRequest::AddFile {
            document,
            extensions,
            ..
        },
    ] = &asked[..]
    else {
        panic!("{asked:?}");
    };
    assert_eq!(
        (document, &extensions[..]),
        (&first, &["tif".to_string()][..])
    );

    let add = |bench: &mut Bench, path: &Path| {
        (bench.session).add_file(window, &first, path.to_path_buf(), &bench.jobs)
    };
    // While the added file is read a command hears of the document shown, and a number given joins it.
    let held = Arc::new(AtomicBool::new(true));
    let reads = Arc::new(AtomicUsize::new(0));
    let (holds, came) = (Arc::clone(&held), Arc::clone(&reads));
    bench.desk.hook(move |reach, at| {
        if matches!(at, At::Read("far.tif")) {
            came.fetch_add(1, Ordering::SeqCst);
            let start = Instant::now();
            while holds.load(Ordering::SeqCst) {
                let asked = reach.ask(wire::Query::Canceled);
                if !matches!(asked, Ok(wire::Answer::Canceled(false))) {
                    return Err(wire::Failure::new(wire::ENDED));
                }
                assert!(start.elapsed() < Duration::from_secs(60), "it is read");
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        Ok(())
    });
    add(&mut bench, &far).expect("it is taken");
    bench.until("it is read", |_| reads.load(Ordering::SeqCst) > 0);
    let heard = bench.answer(json!({ "tint": 2 }));
    assert_eq!(heard["names"], json!(["a.tif", "b.tif"]));
    held.store(false, Ordering::SeqCst);
    bench.settle();
    let both = listed(&[(0, "a.tif"), (1, "b.tif"), (2, "+far.tif")]);
    assert_eq!(bench.listed(), both);
    told(&bench, Some(2), &["a.tif", "b.tif", "far.tif"]);
    assert_eq!(bench.tints(), tints(&[("a.tif", 12), ("far.tif", 32)]));
    bench.reload();
    assert_eq!(bench.listed(), both);
    assert_eq!(bench.tints(), tints(&[("a.tif", 12), ("far.tif", 32)]));

    // A number of no file added changes nothing.
    bench.desk.clear();
    bench.effects(&[wire::Effect::RemoveFile { file: 1 }]);
    bench.settle();
    assert!(bench.desk.of("describe").is_empty());
    bench.effects(&[wire::Effect::RemoveFile { file: 2 }]);
    bench.settle();
    assert_eq!(bench.listed(), listed(&[(0, "a.tif"), (1, "b.tif")]));
    told(&bench, Some(2), &["a.tif", "b.tif"]);
    assert_eq!(bench.tints(), tints(&[("a.tif", 12)]));
    add(&mut bench, &next).expect("it is taken");
    bench.settle();
    let after = listed(&[(0, "a.tif"), (1, "b.tif"), (3, "+next.tif")]);
    assert_eq!(bench.listed(), after);
    told(&bench, Some(2), &["a.tif", "b.tif", "next.tif"]);

    // A neighbor of the list, picked: once, last, by its number.
    let beside = bench.folder.join("b.tif");
    add(&mut bench, &beside).expect("it is taken");
    bench.settle();
    let after = listed(&[(0, "a.tif"), (3, "+next.tif"), (1, "+b.tif")]);
    let plates = tints(&[("a.tif", 12), ("next.tif", 42), ("b.tif", 22)]);
    assert_eq!(bench.listed(), after);
    assert_eq!(bench.tints(), plates);
    told(&bench, Some(2), &["a.tif", "next.tif", "b.tif"]);
    bench.reload();
    assert_eq!((bench.listed(), bench.tints()), (after.clone(), plates));
    // With an answer of the same run it makes one document.
    bench.desk.clear();
    let removed = [
        wire::Effect::RemoveFile { file: 1 },
        wire::Effect::RemakeFile {
            answer: json!({ "tint": 3 }),
        },
    ];
    bench.effects(&removed);
    bench.settle();
    let after = listed(&[(0, "a.tif"), (1, "b.tif"), (3, "+next.tif")]);
    assert_eq!(bench.listed(), after);
    assert_eq!(bench.tints(), tints(&[("a.tif", 13), ("next.tif", 43)]));
    let answers = bench.desk.of("describe");
    let same = answers.iter().all(|one| *one == json!({ "tint": 3 }));
    assert!(same, "{answers:?}");
    told(&bench, Some(3), &["a.tif", "b.tif", "next.tif"]);

    // Refused, each in its words, and the document stays as it is.
    let refused = add(&mut bench, &wrong).expect_err("another ending");
    assert_eq!(refused.code, "beside.kind");
    for path in [bench.folder.join("a.tif"), next.clone()] {
        add(&mut bench, &path).expect("the disk is asked");
        bench.settle();
        assert_eq!(bench.message().expect("a message").code, "beside.open");
        assert_eq!(bench.tints(), tints(&[("a.tif", 13), ("next.tif", 43)]));
    }
    bench.answer(json!({ "tint": 4 }));
    bench.settle();
    assert_eq!((bench.listed(), bench.message()), (after, None));
    told(&bench, Some(4), &["a.tif", "b.tif", "next.tif"]);

    // The windows of the next start have the opened file, and nothing of the others.
    let kept = bench.session.windows_to_reopen(0);
    let files: Vec<_> = kept.windows.iter().map(|kept| kept.file.clone()).collect();
    assert_eq!(files, [Some(bench.folder.join("a.tif"))]);
    let kept = serde_json::to_string(&kept).expect("its text");
    assert!(!kept.contains("next.tif") && !kept.contains("b.tif"));

    // With the opened one a document has 128 files and no more. Those here give no ink.
    bench.desk.hook(|_, at| match at {
        At::Read(name) if name.starts_with("more") => Err(wire::Failure::new("no ink")),
        _ => Ok(()),
    });
    for at in 0..126 {
        let more = bench.save(&format!("other/more{at}.tif"), 50, 10);
        add(&mut bench, &more).expect("it is taken");
    }
    bench.settle();
    let plates = tints(&[("a.tif", 14), ("next.tif", 44)]);
    let full = bench.listed();
    assert_eq!((full.len(), bench.message()), (129, None));
    add(&mut bench, &far).expect("it is taken");
    bench.settle();
    let many = Error::new("beside.many").arg("number", 128);
    assert_eq!(bench.message(), Some(many));
    assert_eq!((bench.listed(), bench.tints()), (full, plates));

    bench.open("b.tif");
    let refused = add(&mut bench, &far).expect_err("another document");
    assert_eq!(refused.code, "window.another");
    bench.settle();
    assert_eq!(bench.listed(), listed(&[(1, "a.tif"), (0, "b.tif")]));

    // The opened file by the disk's letters, where the disk took others for them.
    if bench.folder.join("B.tif").exists() {
        bench.open("B.tif");
        let (own, opened) = (bench.folder.join("b.tif"), source(&bench));
        let added = (bench.session).add_file(window, &opened, own, &bench.jobs);
        added.expect("the disk is asked");
        bench.settle();
        assert_eq!(bench.message().expect("a message").code, "beside.open");
    }
}
