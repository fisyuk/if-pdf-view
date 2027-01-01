//! A file of an open document that another program changes.
//! But for the last test nothing looks at the files by itself: a test saves a
//! version and gives the session what the looks find ([`notice`]), at times it makes up.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

use ifpdf_view_drawing::LayerChoice;
use ifpdf_view_host::watch::{self, Mark, Periods};
use ifpdf_view_host::{Digest, Documents as _, HostError, Stop, append_rebuilt};
use serde_json::json;

use super::super::Kind;
use super::super::changed::beside::{BesideFile, BesideRead, Closed};
use super::super::changed::thread::{Asked, Looker, Ops};
use super::super::changed::{FileStatus, Hands, Strip, Taken};
use super::inks::{Latch, TestHost, defined, points};
use super::{A4, Bench, Folder, Stub};
use crate::jobs::Job;
use crate::view::Coming;
use crate::{DocumentId, RunContext, View, WindowId, WindowRequest, Zoom};

/// A PDF of `pages` A4 pages, each with a square in each of the `inks` and one in each of the
/// `layers`, whose objects begin after `shift` empty ones. `length` bytes more make another length.
#[derive(Clone)]
struct Version {
    pages: usize,
    inks: Vec<&'static str>,
    layers: Vec<&'static str>,
    /// The names of the configurations besides the default, each with the first layer off.
    configurations: Vec<&'static str>,
    shift: usize,
    length: usize,
}

const FIRST_LAYER: usize = 4;

impl Version {
    fn new(length: usize) -> Version {
        Version {
            pages: 3,
            inks: vec!["Red", "Green", "Blue"],
            layers: vec!["Art", "Notes"],
            configurations: Vec::new(),
            shift: 0,
            length,
        }
    }

    /// The object id of the layer at `index`.
    fn layer(&self, index: usize) -> u32 {
        (FIRST_LAYER + self.shift + index) as u32
    }

    fn bytes(&self) -> Vec<u8> {
        let of = |ids: Vec<u32>| -> String { ids.iter().map(|id| format!("{id} 0 R ")).collect() };
        let layers = of((0..self.layers.len())
            .map(|index| self.layer(index))
            .collect());
        let first = FIRST_LAYER + self.shift + self.layers.len();
        let pages = of((0..self.pages).map(|page| (first + page) as u32).collect());
        let mut content = String::new();
        let (mut spaces, mut properties) = (String::new(), String::new());
        for (at, ink) in self.inks.iter().enumerate() {
            spaces += &format!(
                "/S{at} [/Separation /{ink} /DeviceCMYK << /FunctionType 2 /Domain [0 1] /N 1 \
                 /C0 [0 0 0 0] /C1 [0 1 0 0] >>] "
            );
            content += &format!("/S{at} cs 1 scn {} 100 50 50 re f\n", 100 + 60 * at);
        }
        for at in 0..self.layers.len() {
            properties += &format!("/L{at} {} 0 R ", self.layer(at));
            content += &format!(
                "/OC /L{at} BDC 0 0 0 1 k {} 300 50 50 re f EMC\n",
                100 + 60 * at
            );
        }
        content += &" ".repeat(self.length);
        let configurations = self.configurations.iter();
        let configurations: String = configurations
            .map(|name| format!("<< /Name ({name}) /OFF [{} 0 R] >> ", self.layer(0)))
            .collect();
        let mut objects = vec![
            format!(
                "<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [{layers}] \
                 /D << /Order [{layers}] >> /Configs [{configurations}] >> >>"
            ),
            format!("<< /Type /Pages /Kids [{pages}] /Count {} >>", self.pages),
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ),
        ];
        objects.extend(vec!["null".to_string(); self.shift]);
        let names = self.layers.iter();
        objects.extend(names.map(|name| format!("<< /Type /OCG /Name ({name}) >>")));
        let page = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 3 0 R \
             /Resources << /ColorSpace << {spaces}>> /Properties << {properties}>> >> >>"
        );
        objects.extend(vec![page; self.pages]);
        super::assembled(&objects)
    }
}

/// A file of an open document.
struct File {
    path: PathBuf,
    folder: Folder,
    /// The seconds of its last time: each save has a later one, on every file system.
    time: u64,
}

impl File {
    fn new(name: &str, bytes: &[u8]) -> File {
        let folder = Folder::new(name);
        let path = folder.file("job.pdf", b"");
        let mut file = File {
            path,
            folder,
            time: 1_700_000_000,
        };
        file.save(bytes);
        file
    }

    fn save(&mut self, bytes: &[u8]) {
        std::fs::write(&self.path, bytes).expect("the file is written");
        self.dated_anew();
    }

    /// Another time, as a server gives one after a write; the bytes stay.
    fn dated_anew(&mut self) {
        self.time += 10;
        self.date(SystemTime::UNIX_EPOCH + Duration::from_secs(self.time));
    }

    fn date(&self, time: SystemTime) {
        date(&self.path, time);
    }

    fn dated(&self) -> SystemTime {
        let meta = std::fs::metadata(&self.path);
        meta.and_then(|of| of.modified()).expect("its time")
    }
}

fn date(path: &Path, time: SystemTime) {
    let file = std::fs::File::options().write(true).open(path);
    file.and_then(|file| file.set_modified(time))
        .expect("its time is set");
}

/// How often a file was read whole, and how often compared.
#[derive(Clone, Default)]
struct Counts(Arc<[AtomicUsize; 2]>);

impl Counts {
    /// The disk, counted.
    fn ops(&self) -> Ops {
        let (reads, digests) = (self.clone(), self.clone());
        Ops {
            read: Box::new(move |path, versions, range, stop| {
                reads.0[0].fetch_add(1, Ordering::SeqCst);
                watch::read(path, versions, range, stop)
            }),
            digest: Box::new(move |path, versions, length, stop| {
                digests.0[1].fetch_add(1, Ordering::SeqCst);
                watch::digest(path, versions, length, stop)
            }),
            ..Ops::default()
        }
    }

    /// The readings and the comparisons until now.
    fn now(&self) -> [usize; 2] {
        [0, 1].map(|of: usize| self.0[of].load(Ordering::SeqCst))
    }
}

/// What the looks find at `path` by `ops`, half a second apart, for the windows that show it.
fn looked(bench: &Bench, path: &Path, ops: Ops) -> Option<Taken> {
    let shows = |window: &WindowId| {
        let id = bench.session.views.get(window)?.document?;
        let open = bench.session.documents.get(&id)?;
        let job = open.file.as_deref()?.ends_with("job.pdf");
        job.then_some(open)
    };
    let mut asked = Asked {
        at_once: true,
        ..Asked::default()
    };
    for window in &bench.session.windows {
        if let Some(open) = shows(window) {
            bench.session.asks(*window, open, &mut asked);
        }
    }
    asked.looks = Some(Periods::default());
    (asked.seen, asked.beside) = (true, false);
    let mut looker = Looker::new(path.to_path_buf(), Arc::new(ops));
    let mut now = Instant::now();
    for _ in 0..40 {
        let (slept, taken) = looker.turn(&asked, now, &Stop::new());
        if taken.is_some() {
            return taken;
        }
        now += slept;
    }
    None
}

/// Gives the session what the looks find there now.
fn notice(bench: &mut Bench, file: &File) -> Option<Taken> {
    let taken = looked(bench, &file.path, Ops::default());
    if let Some(taken) = &taken {
        bench.session.file_taken(&file.path, taken);
    }
    taken
}

fn bench_of(file: &File) -> (Bench, Arc<Stub>) {
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 2);
    points(&mut bench);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    bench.open(&file.path);
    bench.session.settle(&bench.jobs);
    (bench, stub)
}

fn reload_at_once(bench: &mut Bench) {
    bench.run("app.changed", json!({ "do": "reload" }));
}

fn shown(bench: &Bench, window: WindowId) -> DocumentId {
    let view = bench.session.view(window).expect("the window");
    view.document().expect("a document")
}

fn pages(bench: &Bench) -> usize {
    bench.view().pages()
}

const CHANGED: Option<Strip> = Some(Strip {
    failed: None,
    reloading: false,
});

/// A door a test holds shut.
#[derive(Clone, Default)]
struct Door(Arc<(Mutex<bool>, Condvar)>);

impl Door {
    fn pass(&self) {
        let mut open = self.0.0.lock().unwrap();
        while !*open {
            open = self.0.1.wait(open).unwrap();
        }
    }

    fn set(&self, open: bool) {
        *self.0.0.lock().unwrap() = open;
        self.0.1.notify_all();
    }
}

/// The disk with the reading of a file whole held by the door given.
fn held_reads(door: &Door) -> Arc<Ops> {
    let door = door.clone();
    Arc::new(Ops {
        read: Box::new(move |path, version, range, stop| {
            door.pass();
            watch::read(path, version, range, stop)
        }),
        ..Ops::default()
    })
}

/// Polls until `done`, under the binary's hang guard alone: a thread of a file is no job.
fn wait(bench: &mut Bench, what: &str, done: impl Fn(&Bench) -> bool) {
    let start = crate::hang_tests::start();
    loop {
        bench.session.poll(&bench.jobs);
        if done(bench) {
            return;
        }
        start.check(what);
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Test 4.
#[test]
fn each_window_is_told_of_a_changed_file() {
    let mut file = File::new("changed-told", &Version::new(0).bytes());
    let (mut bench, _) = bench_of(&file);
    let (one, two) = (bench.window, bench.session.open_window());
    let empty = bench.session.open_window();
    bench.session.set_area(two, 800.0, 600.0, 1.0);
    bench.window = two;
    bench.open(&file.path);
    bench.session.settle(&bench.jobs);
    let old = [shown(&bench, one), shown(&bench, two)];
    assert_eq!(bench.session.file_strip(one), None);

    file.save(&Version::new(5).bytes());
    let unread = Ops {
        digest: Box::new(|_, _, _, _| panic!("the file is read")),
        read: Box::new(|_, _, _, _| panic!("the file is read")),
        ..Ops::default()
    };
    let taken = looked(&bench, &file.path, unread).expect("a version at rest");
    bench.session.file_taken(&file.path, &taken);
    for window in [one, two] {
        assert_eq!(bench.session.file_strip(window), CHANGED);
        assert_eq!(bench.session.file_status(window), Some(FileStatus::Changed));
    }


    for (gone, status) in [(true, FileStatus::Gone), (false, FileStatus::Changed)] {
        bench.session.file_gone(&file.path, gone);
        for window in [one, two] {
            assert_eq!(bench.session.file_status(window), Some(status));
            assert_eq!(bench.session.file_strip(window), CHANGED, "as it was");
        }
        assert_eq!(bench.session.file_status(empty), None);
    }

    // The cross in one, the reload in the other.
    bench.session.close_file_strip(one);
    assert_eq!(bench.session.file_strip(one), None);
    assert_eq!(bench.session.file_status(one), Some(FileStatus::Changed));
    assert_eq!(bench.session.file_strip(two), CHANGED);
    bench.session.file_taken(&file.path, &taken);
    assert_eq!(bench.session.file_strip(one), None, "the same version");
    bench.run("file.reload", json!({}));
    assert!(!bench.session.command_available(two, "file.reload"));
    bench.session.settle(&bench.jobs);
    assert_eq!(bench.session.file_strip(two), None);
    assert_eq!(bench.session.file_status(two), None);
    assert!(shown(&bench, one) == old[0] && shown(&bench, two) != old[1]);

    // A new version tells both again; the first one back is what the first window shows.
    file.save(&Version::new(9).bytes());
    notice(&mut bench, &file);
    assert_eq!(bench.session.file_strip(one), CHANGED);
    assert_eq!(bench.session.file_strip(two), CHANGED);
    file.save(&Version::new(0).bytes());
    let digest = notice(&mut bench, &file).and_then(|taken| taken.digest);
    assert!(digest.is_some(), "as long as a version shown: it is read");
    assert_eq!(bench.session.file_strip(one), None);
    assert_eq!(bench.session.file_status(one), None);
    assert_eq!(bench.session.file_strip(two), CHANGED);

    let gray = |window| !bench.session.command_available(window, "file.reload");
    assert_eq!([gray(one), gray(two), gray(empty)], [false, false, true]);
}

/// Test 5.
#[test]
fn a_touched_file_changes_nothing() {
    for at_once in [false, true] {
        let bytes = Version::new(0).bytes();
        let mut file = File::new("changed-touched", &bytes);
        let (mut bench, stub) = bench_of(&file);
        if at_once {
            reload_at_once(&mut bench);
        }
        let (w, old, drawn) = (bench.window, shown(&bench, bench.window), stub.calls());
        file.save(&bytes);
        let taken = notice(&mut bench, &file).expect("another time");
        assert_eq!(
            taken.digest.is_none(),
            at_once,
            "the reload reads it itself"
        );
        bench.session.settle(&bench.jobs);
        assert_eq!(bench.session.file_strip(w), None);
        assert_eq!(bench.session.file_status(w), None);
        assert_eq!((shown(&bench, w), stub.calls()), (old, drawn));
        assert_eq!(notice(&mut bench, &file), None, "its time is known");
    }
}

/// Sets by hand what a reload keeps: page 3, a place, a zoom, a turn, a mirror; inks, the substrate, a
/// layer, a list, a folded node; the tool, a check, the repeat.
fn set_by_hand(bench: &mut Bench, version: &Version) {
    let w = bench.window;
    for (id, settings) in [
        ("view.page.last", json!({})),
        ("view.turn.clockwise", json!({})),
        ("view.mirror", json!({})),
        ("ink.visible", json!({ "ink": "Red", "on": false })),
        (
            "ink.color.rgb",
            json!({ "ink": "Green", "r": 0, "g": 128, "b": 9 }),
        ),
        ("ink.kind", json!({ "ink": "Blue", "kind": "technical" })),
        ("substrate.color.rgb", json!({ "r": 200, "g": 90, "b": 40 })),
        (
            "layer.visible",
            json!({ "layer": format!("{} 0", version.layer(1)), "on": false }),
        ),
        ("layer.fold", json!({ "node": "0", "folded": false })),
        ("view.info.whole", json!({ "list": "fonts", "whole": true })),
        ("check.pick", json!({ "id": "view.coverage" })),
        ("tool.pick", json!({ "id": "view.magnifier" })),
    ] {
        bench.run(id, settings);
        bench.session.settle(&bench.jobs);
    }
    bench
        .session
        .set_zoom(w, Zoom::Scale(3.0), Some([300.0, 200.0]));
    bench.session.pan(w, -120.0, -210.0);
    bench.session.settle(&bench.jobs);
}

/// What [`set_by_hand`] sets, as the window has it.
fn set_there(bench: &Bench) -> Vec<String> {
    let view: &View = bench.view();
    vec![
        format!("page {}", view.page()),
        format!("{:?}, {}, {:?}", view.zoom(), view.scale(), view.origin()),
        format!("{:?}", view.orientation()),
        format!("{:?}, {:?}", view.inks(), view.substrate()),
        format!("{:?}", view.layers()),
        format!("{:?}", view.whole),
        format!("{:?}", bench.session.tool(bench.window)),
        format!(
            "{:?}",
            bench
                .session
                .check(bench.window)
                .map(|check| check.spec().id)
        ),
    ]
}

/// between the question where to save a report and its answer the window's file changes: read
/// anew it is still the file asked about, and goes as it is now; another file in its window
/// and a window gone refuse the report, and nothing is written.
#[test]
fn a_report_takes_the_file_it_was_asked_about() {
    let (first, second, third) = (Version::new(0), Version::new(40), Version::new(80));
    let mut file = File::new("changed-report", &first.bytes());
    let other = file.folder.file("other.pdf", &third.bytes());
    let (mut bench, _) = bench_of(&file);
    let target = file.folder.0.join("report.zip");
    // The invocation the dialog runs once it is answered.
    let asked = |bench: &mut Bench| {
        let mut cx = RunContext::new(&mut bench.session, Some(bench.window), &bench.jobs);
        let settings = json!({ "attach": true });
        (bench
            .registrar
            .registry()
            .run_json(&mut cx, "log.report", settings))
        .expect("it asks");
        let requests = cx.take_requests();
        let [
            WindowRequest::SaveFile {
                invocation, key, ..
            },
        ] = requests.as_slice()
        else {
            panic!("a save dialog alone: {requests:?}");
        };
        let mut settings = invocation.settings.clone();
        settings[*key] = target.to_str().unwrap().into();
        settings
    };
    // A save is no job that `Bench::poll_until` counts.
    let saved = |bench: &mut Bench| {
        let start = crate::hang_tests::start();
        while bench.session.saving() {
            start.check("the report is saved");
            std::thread::sleep(Duration::from_millis(1));
            bench.session.poll(&bench.jobs);
        }
    };
    let holds = |zip: &[u8], version: &Version| {
        let bytes = version.bytes();
        zip.windows(bytes.len()).any(|part| part == bytes)
    };

    let answer = asked(&mut bench);
    file.save(&second.bytes());
    notice(&mut bench, &file);
    bench.run("file.reload", json!({}));
    bench.session.settle(&bench.jobs);
    bench.run("log.report", answer);
    saved(&mut bench);
    let zip = std::fs::read(&target).expect("the report is written");
    assert!(holds(&zip, &second) && !holds(&zip, &first), "read anew");
    std::fs::remove_file(&target).expect("the report");

    let changed = Err(crate::Error::new("report.attach").arg("reason", "changed"));
    let answer = asked(&mut bench);
    bench.open(&other);
    bench.session.settle(&bench.jobs);
    assert_eq!(bench.try_run("log.report", answer).map(drop), changed);
    assert_eq!(bench.message(), Some("report.attach"));

    let answer = asked(&mut bench);
    bench.session.close_window(bench.window);
    assert_eq!(bench.try_run("log.report", answer).map(drop), changed);
    saved(&mut bench);
    assert!(!target.exists(), "nothing is written");
}

/// Test 6.
#[test]
fn a_reload_keeps_what_was_set() {
    let first = Version::new(0);
    let mut file = File::new("changed-kept", &first.bytes());
    let (mut bench, _) = bench_of(&file);
    let old = shown(&bench, bench.window);
    set_by_hand(&mut bench, &first);
    let before = set_there(&bench);
    file.save(&Version::new(40).bytes());
    notice(&mut bench, &file);
    bench.run("file.reload", json!({}));
    bench.session.settle(&bench.jobs);
    assert_ne!(shown(&bench, bench.window), old);
    assert_eq!(set_there(&bench), before);
    // The places before are still behind.
    let start = crate::hang_tests::start();
    while bench.view().page() == 3 {
        start.check("a place of another page is behind");
        let here = bench.view().spot();
        bench.run("view.place.previous", json!({}));
        assert!(bench.view().spot() != here, "no place is behind");
    }
}

/// Magenta hidden or alone while the information is read, in a document that declares
/// it by the four components of a color alone, with no record of its own, and in one that does not.
/// The first keeps the choice, over the file's next version too; the second has no row to undo it by
/// and shows Magenta.
#[test]
fn a_choice_holds_for_a_listed_ink() {
    // Overprint mode 1 leaves the components at zero of `k` unmarked: no record of Magenta.
    let four = |paint: &str| {
        ifpdf_view_document::testing::page_pdf(
            "",
            "/Resources << /ExtGState << /O << /OP true /op true /OPM 1 >> >> >>",
            &format!("/O gs {paint} 0 0 50 50 re f"),
            &[],
        )
    };
    let cyan = ifpdf_view_document::testing::separation("Cyan", [1.0, 0.0, 0.0, 0.0]);
    let one = ifpdf_view_document::testing::page_pdf(
        "",
        &format!("/Resources << /ColorSpace << /C {cyan} >> >>"),
        "/C cs 1 scn 0 0 50 50 re f",
        &[],
    );
    let magenta = || Some(String::from("Magenta"));
    let hide = ("ink.visible", json!({ "ink": "Magenta", "on": false }));
    let alone = ("ink.alone", json!({ "ink": "Magenta" }));
    for (name, bytes, declared, (command, settings)) in [
        ("hidden-listed", four("1 0 0 0 k"), true, hide.clone()),
        ("alone-listed", four("1 0 0 0 k"), true, alone.clone()),
        ("hidden-not-listed", one.clone(), false, hide),
        ("alone-not-listed", one, false, alone),
    ] {
        let mut file = File::new(name, &bytes);
        let gathering = Arc::new(super::Gathering {
            stub: Stub::inks(),
            calls: AtomicUsize::new(0),
            entries: Mutex::new(std::sync::mpsc::channel().0),
            latch: Default::default(),
        });
        let mut bench = Bench::new(gathering.clone(), 2);
        points(&mut bench);
        bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
        bench.open(&file.path);
        let w = bench.window;
        bench.poll_until(|s| s.view(w).is_some_and(|view| view.shown().is_some()));
        bench.run(command, settings);
        gathering.release();
        bench.session.settle(&bench.jobs);

        let info = bench.session.ready_info(w).expect("the information");
        let recorded = info.inks().expect("inks").iter();
        assert_eq!(
            recorded.filter(|ink| ink.name == "Magenta").count(),
            0,
            "{name}: no record"
        );
        let inks = bench.view().inks();
        let listed = inks.list().iter().any(|ink| ink.name == "Magenta");
        let shown = |bench: &Bench| {
            let shown = bench.session.shown_inks(w);
            shown.inks.iter().any(|ink| ink.name == "Magenta")
        };
        assert_eq!(listed, declared, "{name}");
        if !declared {
            assert_eq!(inks.alone(), None, "{name}");
            assert!(bench.view().inks_status().is_empty(), "{name}: silent");
            assert!(shown(&bench), "{name}");
        } else if command == "ink.visible" {
            assert!(inks.hidden("Magenta") && !shown(&bench), "{name}");
        } else {
            assert_eq!(inks.alone().map(String::from), magenta(), "{name}");
            let old = self::shown(&bench, w);
            file.save(&four("0.5 0 0 0 k"));
            notice(&mut bench, &file);
            bench.run("file.reload", json!({}));
            bench.session.settle(&bench.jobs);
            assert_ne!(self::shown(&bench, w), old, "the next version");
            let still = bench.view().inks().alone().map(String::from);
            assert_eq!(still, magenta(), "{name}: over the next version");
        }
    }
}

/// The warnings of the colors View converts are of the version shown:
/// its information comes with it, not by a job after it.
#[test]
fn a_reload_brings_the_warnings_of_its_version() {
    let plain = Version::new(0);
    let mut file = File::new("changed-warnings", &plain.bytes());
    let (mut bench, _) = bench_of(&file);
    let one = bench.window;
    assert_eq!(bench.session.remarks_status(one), None);
    // A layer hidden by hand has the information gathered before the version is shown.
    set_by_hand(&mut bench, &plain);
    file.save(&ifpdf_view_document::testing::mixed_colors_pdf());
    notice(&mut bench, &file);
    bench.run("file.reload", json!({}));
    bench.session.settle(&bench.jobs);
    assert_eq!(bench.session.remarks(one).len(), 3);
    file.save(&plain.bytes());
    notice(&mut bench, &file);
    bench.run("file.reload", json!({}));
    bench.session.settle(&bench.jobs);
    assert_eq!(bench.session.remarks(one).len(), 0);
}

/// The embedded profiles of CMYK objects are of the version shown too,
/// and the choice about them is the window's: a new version does not take it back.
#[test]
fn a_reload_brings_the_profiles_and_keeps_the_choice() {
    use ifpdf_view_document::testing::{cmyk_profile, fields_pdf};
    let profile = cmyk_profile("Shop");
    let field = |color: &str| fields_pdf(&[(&profile, "")], &[&[&format!("/P0 cs {color} sc")]]);
    let plain = Version::new(0);
    let mut file = File::new("changed-profiles", &plain.bytes());
    let (mut bench, _) = bench_of(&file);
    let one = bench.window;
    let told = |bench: &Bench| {
        let ignored = bench.session.profiles_status(one).is_some();
        (bench.session.profile_remarks(one).len(), ignored)
    };
    assert_eq!(told(&bench), (0, false));
    // A layer hidden by hand has the information gathered before the version is shown.
    set_by_hand(&mut bench, &plain);
    let reload = |bench: &mut Bench, file: &mut File, bytes: &[u8]| {
        file.save(bytes);
        notice(bench, file);
        bench.run("file.reload", json!({}));
        bench.session.settle(&bench.jobs);
    };
    reload(&mut bench, &mut file, &field("0.2 0.4 0.6 0.2"));
    assert_eq!(told(&bench), (1, false));
    bench.run("profiles.used", json!({ "on": false }));
    bench.session.settle(&bench.jobs);
    reload(&mut bench, &mut file, &field("0.6 0.4 0.2 0"));
    assert_eq!(told(&bench), (0, true));
    reload(&mut bench, &mut file, &plain.bytes());
    assert_eq!(told(&bench), (0, false));
}

/// Test 7: what cannot hold falls back.
#[test]
fn a_reload_falls_back_where_the_file_has_less() {
    let first = Version::new(0);
    let reloaded = |bench: &mut Bench, file: &mut File, version: &Version| {
        file.save(&version.bytes());
        bench.run("file.reload", json!({}));
        bench.session.settle(&bench.jobs);
    };

    // Fewer pages: the last one, as Next Page shows it.
    let mut file = File::new("changed-fewer", &first.bytes());
    let (mut bench, _) = bench_of(&file);
    bench.run("view.zoom.set", json!({ "scale": 3.0 }));
    // Places looked at: page 1, the page that goes, page 1, page 2.
    for id in ["view.page.last", "view.page.first", "view.page.next"] {
        let view = bench
            .session
            .views
            .get_mut(&bench.window)
            .expect("the window");
        view.history.settle();
        bench.run(id, json!({}));
    }
    let start = bench.view().origin();
    bench.run("view.page.next", json!({}));
    bench.run("view.pan", json!({ "dx": -90, "dy": -300 }));
    let mut fewer = first.clone();
    fewer.pages = 2;
    reloaded(&mut bench, &mut file, &fewer);
    let view = bench.view();
    assert_eq!((view.page(), view.pages(), view.origin()), (2, 2, start));
    assert!((view.scale() - 3.0).abs() < 1e-9);
    // The places behind lead to the first of all, with no step that goes nowhere: none is left of the
    // page that is gone.
    let guard = crate::hang_tests::start();
    loop {
        guard.check("the places behind end");
        let here = bench.view().spot();
        bench.run("view.place.previous", json!({}));
        if bench.view().spot() == here {
            break;
        }
    }
    assert_eq!((bench.view().page(), bench.view().zoom()), (1, Zoom::Fit));

    // A page of another size: the point in the middle of the area stays there, the one shown, not the
    // one a zoom in would come back to.
    let mut file = File::new("changed-size", &first.bytes());
    let (mut bench, _) = bench_of(&file);
    for (id, settings) in [
        ("view.page.next", json!({})),
        ("view.zoom.set", json!({ "scale": 3.0 })),
        ("view.pan", json!({ "dx": -5000, "dy": -5000 })),
        ("view.zoom.set", json!({ "scale": 1.0 })),
    ] {
        bench.run(id, settings);
    }
    let middle = |bench: &Bench| {
        let at = bench.view().page_point([400.0, 300.0]);
        at.expect("a page is shown").map(f64::round)
    };
    let before = middle(&bench);
    // The stub tells the sizes of the pages: the second lies on its side.
    bench.session.render = Stub::new([A4[0], 2.0 * A4[1]], false);
    reloaded(&mut bench, &mut file, &Version::new(5));
    assert_eq!(bench.view().page_size(), Some([2.0 * A4[1], A4[0]]));
    assert_eq!(middle(&bench), before);

    // Without the ink hidden, and without the one alone.
    let mut without = first.clone();
    without.inks = vec!["Green", "Blue"];
    for (id, settings) in [
        ("ink.visible", json!({ "ink": "Red", "on": false })),
        ("ink.alone", json!({ "ink": "Red" })),
    ] {
        let mut file = File::new("changed-inks", &first.bytes());
        let (mut bench, _) = bench_of(&file);
        bench.run(id, settings);
        bench.session.settle(&bench.jobs);
        reloaded(&mut bench, &mut file, &without);
        let inks = bench.view().inks();
        assert!(inks.is_shown("Green") && inks.is_shown("Blue"), "{id}");
        assert_eq!(inks.alone(), None);
    }

    // A layer off: under other object ids it is off from the first picture on; among layers of other
    // names the file's own state stands.
    let mut moved = first.clone();
    moved.shift = 7;
    let mut others = moved.clone();
    others.layers = vec!["Art", "Texts"];
    // A configuration picked, the same layer off over it: both stay where the file lists the same
    // configurations; else the default is shown, nothing switched. A pick alone, with
    // no layer switched over it, stays too, from the first picture on.
    let [mut listed, mut kept, mut renamed] = [&first, &moved, &moved].map(Version::clone);
    listed.configurations = vec!["Deutsch"];
    kept.configurations = vec!["Deutsch"];
    renamed.configurations = vec!["English"];
    for (before, version, there, switched) in [
        (&first, &moved, true, true),
        (&first, &others, false, true),
        (&listed, &kept, true, true),
        (&listed, &kept, true, false),
        (&listed, &renamed, false, true),
    ] {
        let picked = !before.configurations.is_empty();
        let mut file = File::new("changed-layers", &before.bytes());
        let (mut bench, stub) = bench_of(&file);
        if picked {
            bench.run("layer.configuration", json!({ "configuration": 2 }));
        }
        if switched {
            let layer = format!("{} 0", first.layer(1));
            bench.run("layer.visible", json!({ "layer": layer, "on": false }));
        }
        bench.session.settle(&bench.jobs);
        let drawn = stub.calls();
        reloaded(&mut bench, &mut file, version);
        let choice = match there {
            true => {
                // The configuration prints the first layer off and the second on.
                let given = usize::from(!picked)..2;
                let state = |at| ([version.layer(at), 0], at == 1 && !switched);
                LayerChoice::States(given.map(state).collect())
            }
            false => LayerChoice::Document,
        };
        let calls = stub.calls.lock().unwrap();
        assert!(calls.len() > drawn, "the new version is drawn");
        assert!(calls[drawn..].iter().all(|call| call.layers == choice));
        assert_eq!(bench.view().layers().printed(), !(there && switched));
        let shown = bench.view().layers().configuration();
        assert_eq!(shown, usize::from(picked && there));
        // The choice names the layers by the numbers of their objects in this file.
        let info = bench.session.ready_info(bench.window);
        let crossed = (bench.view().layers()).crossed(info.as_deref(), info.as_deref());
        assert_eq!(crossed.choice, LayerChoice::Document);
    }
}

/// Whether a pan of the page shown far aside draws.
fn pan_draws(bench: &mut Bench, stub: &Stub) {
    bench.run("view.zoom.set", json!({ "scale": 6.0 }));
    let before = stub.calls();
    bench.run("view.pan", json!({ "dx": -900, "dy": -900 }));
    wait(bench, "the page is drawn", |_| stub.calls() > before);
}

/// Test 9.
#[test]
fn a_version_that_does_not_open_leaves_the_old_one() {
    let broken = b"%PDF-1.7\nno objects\n%%EOF\n".to_vec();
    // The engine opens it with 0 pages.
    let empty = Version {
        pages: 0,
        ..Version::new(0)
    };
    let cases = [
        (false, &broken, "open.pdf"),
        (true, &broken, "open.pdf"),
        (false, &empty.bytes(), "open.empty"),
    ];
    for (at_once, bytes, code) in cases {
        let mut file = File::new("changed-broken", &Version::new(0).bytes());
        let (mut bench, stub) = bench_of(&file);
        if at_once {
            reload_at_once(&mut bench);
        }
        let (w, old) = (bench.window, shown(&bench, bench.window));
        file.save(bytes);
        notice(&mut bench, &file);
        if !at_once {
            bench.run("file.reload", json!({}));
        }
        bench.session.settle(&bench.jobs);
        let strip = bench.session.file_strip(w).expect("a strip");
        assert_eq!(strip.failed.map(|error| error.code), Some(code));
        assert!(!strip.reloading);
        assert_eq!((shown(&bench, w), bench.message()), (old, None));
        pan_draws(&mut bench, &stub);
        notice(&mut bench, &file);
        assert!(bench.session.can_reload(w), "nothing starts by itself");

        file.save(&Version::new(3).bytes());
        notice(&mut bench, &file);
        if !at_once {
            assert_eq!(bench.session.file_strip(w), CHANGED);
            bench.run("file.reload", json!({}));
        }
        bench.session.settle(&bench.jobs);
        assert_ne!(shown(&bench, w), old);
        assert_eq!(bench.session.file_strip(w), None);
    }
}

/// The protection against PDF bombs at an opening and a reload:
/// a file that needs it off opens only with it stored off and the Debug panel
/// shown; with the panel hidden the protection is on.
#[test]
fn the_protection_is_off_only_while_the_debug_panel_shows() {
    let bomb = ifpdf_view_document::testing::many_entries_pdf();
    let mut file = File::new("changed-guard", &Version::new(0).bytes());
    let (mut bench, _) = bench_of(&file);
    let w = bench.window;
    bench.run("app.guard", json!({ "on": false }));
    file.save(&bomb);
    for panel in [false, true] {
        bench.run("app.debug", json!({ "on": panel }));
        let old = shown(&bench, w);
        notice(&mut bench, &file);
        bench.run("file.reload", json!({}));
        bench.session.settle(&bench.jobs);
        let failed = bench.session.file_strip(w).and_then(|strip| strip.failed);
        assert_eq!(
            (shown(&bench, w) == old, failed.map(|error| error.code)),
            if panel {
                (false, None)
            } else {
                (true, Some("open.pdf"))
            },
            "a reload, panel shown {panel}"
        );
    }
    for (panel, guard, refused) in [
        (false, false, true),
        (true, true, true),
        (true, false, false),
    ] {
        bench.run("app.debug", json!({ "on": panel }));
        bench.run("app.guard", json!({ "on": guard }));
        let (mut other, _) = bench_of(&File::new("changed-guard-new", &Version::new(0).bytes()));
        let arrangement = bench.session.start_arrangement().clone();
        other.session.set_start_arrangement(arrangement);
        other.open(&file.path);
        other.session.settle(&other.jobs);
        assert_eq!(
            other.message() == Some("open.pdf"),
            refused,
            "an opening, panel shown {panel}, protection on {guard}"
        );
    }
}

/// Test 10: the document shown lives while its file is read anew, and what ends that.
#[test]
fn a_reload_runs_beside_the_document_shown() {
    let mut file = File::new("changed-beside", &Version::new(0).bytes());
    let (mut bench, stub) = bench_of(&file);
    let (w, old) = (bench.window, shown(&bench, bench.window));
    let door = Door::default();
    bench.session.files.ops = held_reads(&door);
    reload_at_once(&mut bench);
    file.save(&Version::new(4).bytes());
    notice(&mut bench, &file);
    bench.session.poll(&bench.jobs);
    assert_eq!(bench.session.file_status(w), Some(FileStatus::Reloading));
    assert_eq!(bench.session.file_strip(w), None);
    pan_draws(&mut bench, &stub);

    bench.run("view.draw.stop", json!({}));
    door.set(true);
    bench.session.settle(&bench.jobs);
    assert_eq!(shown(&bench, w), old);
    assert_eq!(bench.session.file_strip(w), CHANGED);
    notice(&mut bench, &file);
    bench.session.settle(&bench.jobs);
    assert_eq!(
        shown(&bench, w),
        old,
        "stopped, it waits for the next change"
    );

    door.set(false);
    file.save(&Version::new(6).bytes());
    notice(&mut bench, &file);
    bench.session.poll(&bench.jobs);
    assert_eq!(bench.session.file_status(w), Some(FileStatus::Reloading));
    let other = file.folder.file("other.pdf", &Version::new(1).bytes());
    bench.open(&other);
    door.set(true);
    bench.session.settle(&bench.jobs);
    assert_eq!(bench.view().name.as_deref(), Some("other.pdf"));
    assert_eq!(bench.session.file_status(w), None);
}

/// Test 10: a host's ink definitions asked for the old version do not reach the new one.
#[test]
fn what_was_asked_of_the_old_version_is_dropped() {
    let mut file = File::new("changed-host", &Version::new(0).bytes());
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 3);
    let host = |open: bool, inks| {
        let gate = Arc::new(Latch::default());
        if open {
            gate.open();
        }
        TestHost { gate, inks }
    };
    let red = defined("Red", ifpdf_view_host::InkClass::Technical, None, None);
    let slow = host(false, Some(vec![red]));
    let gate = Arc::clone(&slow.gate);
    bench.session.set_resources(Arc::new(slow));
    points(&mut bench);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    bench.open(&file.path);
    wait(&mut bench, "it opens", |bench| pages(bench) == 3);
    bench.session.poll(&bench.jobs);

    bench
        .session
        .set_resources(Arc::new(host(true, Some(Vec::new()))));
    file.save(&Version::new(8).bytes());
    let old = shown(&bench, bench.window);
    bench.run("file.reload", json!({}));
    wait(&mut bench, "another document", |bench| {
        shown(bench, bench.window) != old
    });
    gate.open();
    bench.session.settle(&bench.jobs);
    // One that no stop reached.
    let late = defined("Red", ifpdf_view_host::InkClass::Technical, None, None);
    let w = bench.window;
    assert!(!(bench.session).apply_host(w, old.0, Ok(Box::new(vec![late]))));
    assert_eq!(bench.view().inks().host, Some(Vec::new()));
}

/// Test 10: a reload by hand of a file that is being written waits for its rest.
#[test]
fn a_reload_by_hand_waits_for_the_writing() {
    let mut file = File::new("changed-writing", &Version::new(0).bytes());
    let (mut bench, _) = bench_of(&file);
    let (w, old) = (bench.window, shown(&bench, bench.window));
    let writing = Arc::new(AtomicBool::new(true));
    let is = Arc::clone(&writing);
    bench.session.files.ops = Arc::new(Ops {
        read: Box::new(
            move |path, version, range, stop| match is.load(Ordering::SeqCst) {
                true => Err(HostError::Changed),
                false => watch::read(path, version, range, stop),
            },
        ),
        ..Ops::default()
    });
    // The threads are there, and their looks are the test's.
    let hour = Duration::from_secs(3600);
    bench.session.watch_files(Periods {
        idle: hour,
        close: hour,
        short: hour,
        long: hour,
    });
    for escape in [true, false] {
        file.save(&Version::new(if escape { 4 } else { 8 }).bytes());
        bench.run("file.reload", json!({}));
        wait(&mut bench, "it waits", |bench| {
            bench.session.file_status(w) == Some(FileStatus::Waiting)
        });
        assert!(!bench.session.can_reload(w));
        if escape {
            bench.run("view.draw.stop", json!({}));
        }
        writing.store(false, Ordering::SeqCst);
        notice(&mut bench, &file);
        bench.session.settle(&bench.jobs);
        if escape {
            assert_eq!(shown(&bench, w), old);
            assert_eq!(bench.session.file_status(w), Some(FileStatus::Changed));
            writing.store(true, Ordering::SeqCst);
        }
    }
    assert_ne!(shown(&bench, w), old);
    assert_eq!(bench.session.file_status(w), None);
}

/// Test 11: under Reload at Once nothing changes under the hands.
#[test]
fn no_version_comes_under_the_hands() {
    let version = |pages: usize| {
        let mut version = Version::new(0);
        version.pages = pages;
        version.bytes()
    };
    let mut file = File::new("changed-hands", &version(3));
    let (mut bench, _) = bench_of(&file);
    let w = bench.window;
    reload_at_once(&mut bench);

    for hands in [Hands::Pressing, Hands::Busy] {
        // Not started under them; after a wait the strip tells it.
        bench.session.set_hands(w, hands);
        file.save(&version(4));
        notice(&mut bench, &file);
        bench.session.settle(&bench.jobs);
        assert_eq!(bench.session.file_status(w), Some(FileStatus::Changed));
        assert!(!bench.session.reload_begun(w));
        assert_eq!(bench.session.file_strip(w), None);
        assert!(bench.session.wake_at().is_some(), "the wait has an end");
        bench.session.files.patience = Duration::ZERO;
        bench.session.settle(&bench.jobs);
        assert_eq!(bench.session.file_strip(w), CHANGED);
        assert_eq!(pages(&bench), 3);
        // Asked for by hand it waits for a held button alone.
        bench.run("file.reload", json!({}));
        bench.session.settle(&bench.jobs);
        assert_eq!(pages(&bench) == 4, hands == Hands::Busy);
        bench.session.set_hands(w, Hands::Off);
        bench.session.settle(&bench.jobs);
        assert_eq!(pages(&bench), 4);
        file.save(&version(3));
        notice(&mut bench, &file);
        bench.session.settle(&bench.jobs);
        assert_eq!(pages(&bench), 3);
        bench.session.files.patience = Duration::from_secs(10);
    }

    // Hands put on while it is read: not installed; a newer version takes its place.
    let door = Door::default();
    bench.session.files.ops = held_reads(&door);
    file.save(&version(5));
    notice(&mut bench, &file);
    bench.session.poll(&bench.jobs);
    assert_eq!(bench.session.file_status(w), Some(FileStatus::Reloading));
    bench.session.set_hands(w, Hands::Busy);
    door.set(true);
    bench.session.settle(&bench.jobs);
    assert_eq!(bench.session.file_status(w), Some(FileStatus::Changed));
    assert_eq!(pages(&bench), 3);
    file.save(&version(6));
    notice(&mut bench, &file);
    bench.session.settle(&bench.jobs);
    assert_eq!(pages(&bench), 3);
    bench.session.set_hands(w, Hands::Off);
    bench.session.settle(&bench.jobs);
    assert_eq!(pages(&bench), 6);
    assert_eq!(bench.session.file_status(w), None);

    // A version without its end after one that waits: it comes by hand alone, and the wait ends.
    bench.session.set_hands(w, Hands::Busy);
    file.save(&version(4));
    notice(&mut bench, &file);
    bench.session.settle(&bench.jobs);
    let wakes = |bench: &Bench| bench.session.reload_wakes(Instant::now());
    assert!(wakes(&bench).is_some());
    let whole = version(7);
    file.save(&whole[..whole.len() - 20]);
    let taken = notice(&mut bench, &file).expect("a version at rest");
    assert_eq!(taken.mark, Mark::Unfinished);
    bench.session.settle(&bench.jobs);
    assert_eq!(bench.session.file_strip(w), CHANGED);
    assert_eq!(wakes(&bench), None, "nothing waits for the hands");
}

/// a changed file waits while another's PDF is made in its window, for a reload
/// would end that opening.
#[test]
fn no_reload_kills_a_making() {
    let mut file = File::new("changed-making", &Version::new(0).bytes());
    let (mut bench, _) = bench_of(&file);
    reload_at_once(&mut bench);
    let (w, old) = (bench.window, shown(&bench, bench.window));
    let comes = |bench: &mut Bench, coming| {
        bench.session.views.get_mut(&w).unwrap().coming = coming;
    };
    comes(&mut bench, Coming::Makes);
    file.save(&Version::new(8).bytes());
    assert!(notice(&mut bench, &file).is_some());
    for _ in 0..5 {
        bench.session.poll(&bench.jobs);
        assert!(!bench.session.busy(), "nothing is read");
        assert!(!bench.session.can_reload(w));
    }
    comes(&mut bench, Coming::Nothing);
    wait(&mut bench, "the reload", |bench| shown(bench, w) != old);
}

/// Test 11: the switch to Reload at Once brings what a strip stands for, but no PDF without its end
/// and none that did not open.
#[test]
fn the_switch_brings_what_stands() {
    let whole = Version::new(5).bytes();
    let cut = whole[..whole.len() - 20].to_vec();
    let broken = b"%PDF-1.7\nno objects\n%%EOF\n".to_vec();
    for (bytes, comes) in [(whole, true), (cut, false), (broken, false)] {
        let mut file = File::new("changed-switch", &Version::new(0).bytes());
        let (mut bench, _) = bench_of(&file);
        let (w, old) = (bench.window, shown(&bench, bench.window));
        file.save(&bytes);
        let taken = notice(&mut bench, &file).expect("a version at rest");
        let fails = !comes && taken.mark == Mark::Whole;
        if fails {
            bench.run("file.reload", json!({}));
        }
        bench.session.settle(&bench.jobs);
        assert!(bench.session.file_strip(w).is_some());
        reload_at_once(&mut bench);
        bench.session.settle(&bench.jobs);
        assert_eq!(shown(&bench, w) != old, comes);
        assert_eq!(bench.session.file_strip(w).is_none(), comes);
    }
}

/// Test 13: the threads themselves.
#[test]
fn a_file_is_watched_by_a_thread_of_its_own() {
    let quick = Duration::from_millis(2);
    let periods = Periods {
        idle: quick,
        close: quick,
        short: 3 * quick,
        long: 5 * quick,
    };
    let file = File::new("changed-thread", &Version::new(0).bytes());
    let (mut bench, stub) = bench_of(&file);
    let w = bench.window;
    let looks = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&looks);
    bench.session.files.ops = Arc::new(Ops {
        look: Box::new(move |path| {
            count.fetch_add(1, Ordering::SeqCst);
            watch::look(path)
        }),
        ..Ops::default()
    });
    // A job's wake is counted after its result is taken: none is left to come.
    bench.all_sent(&stub);
    bench.session.watch_files(periods);
    bench.session.settle(&bench.jobs);
    bench.all_sent(&stub);
    let told = bench.told.load(Ordering::SeqCst);
    let start = crate::hang_tests::start();
    while looks.load(Ordering::SeqCst) < 100 {
        start.check("a hundred looks");
        std::thread::sleep(quick);
    }
    assert_eq!(bench.told.load(Ordering::SeqCst), told, "nothing to say");

    let beside = file.folder.file("beside.tmp", &Version::new(7).bytes());
    std::fs::rename(&beside, &file.path).expect("it is replaced");
    while bench.told.load(Ordering::SeqCst) == told {
        start.check("the change is told");
        std::thread::sleep(quick);
    }
    wait(&mut bench, "the strip", |bench| {
        bench.session.file_strip(w) == CHANGED
    });

    // Told already, it is told again after a reload by hand that found it being written.
    let writing = Arc::new(AtomicBool::new(true));
    let is = Arc::clone(&writing);
    bench.session.files.ops = Arc::new(Ops {
        read: Box::new(
            move |path, version, range, stop| match is.load(Ordering::SeqCst) {
                true => Err(HostError::Changed),
                false => watch::read(path, version, range, stop),
            },
        ),
        ..Ops::default()
    });
    let old = shown(&bench, w);
    bench.run("file.reload", json!({}));
    wait(&mut bench, "it waits", |bench| {
        bench.session.file_status(w) == Some(FileStatus::Waiting)
    });
    writing.store(false, Ordering::SeqCst);
    wait(&mut bench, "the file let go", |bench| {
        shown(bench, w) != old
    });

    // A window nobody sees asks for no look, from then on and with no poll; seen again, for one.
    let count = || looks.load(Ordering::SeqCst);
    bench.session.set_seen(w, false);
    std::thread::sleep(10 * quick);
    let still = count();
    std::thread::sleep(20 * quick);
    assert_eq!(count(), still, "no look");
    bench.session.set_seen(w, true);
    while count() == still {
        start.check("a look again");
        std::thread::sleep(quick);
    }

    // Files whose looks, and others whose readings, hang.
    let door = Door::default();
    let (looks, reads) = (door.clone(), door.clone());
    let hangs = |path: &Path, name: &str| {
        path.file_name()
            .is_some_and(|of| of.to_string_lossy().starts_with(name))
    };
    bench.session.files.ops = Arc::new(Ops {
        look: Box::new(move |path| {
            if hangs(path, "look") {
                looks.pass();
            }
            watch::look(path)
        }),
        read: Box::new(move |path, version, range, stop| {
            if hangs(path, "read") {
                reads.pass();
            }
            watch::read(path, version, range, stop)
        }),
        ..Ops::default()
    });
    // Whoever waits for one of them is let go in time to say so.
    let (through, all) = std::sync::mpsc::channel();
    let rescue = std::thread::spawn({
        let door = door.clone();
        move || {
            let waited = all.recv_timeout(Duration::from_secs(20)).is_err();
            door.set(true);
            waited
        }
    });
    let mut gone = Vec::new();
    for name in ["look.pdf", "read1.pdf", "read2.pdf"] {
        let path = file.folder.file(name, &Version::new(1).bytes());
        bench.window = bench.session.open_window();
        gone.push(bench.window);
        bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
        bench.open(&path);
        wait(&mut bench, "it opens", |bench| pages(bench) == 3);
        if name != "look.pdf" {
            bench.run("file.reload", json!({}));
        }
        bench.session.poll(&bench.jobs);
    }
    // The lane of two is free, another file's reload comes, and the windows close.
    let (ended, end) = std::sync::mpsc::channel();
    let _job = bench.jobs.spawn_apart(Job::new(move |_| {
        ended.send(()).expect("the test waits");
        Ok(Box::new(()))
    }));
    crate::hang_tests::recv(&end, "a document is made on the lane apart");
    bench.window = w;
    let old = shown(&bench, w);
    std::fs::write(&file.path, Version::new(9).bytes()).expect("the file is written");
    bench.run("file.reload", json!({}));
    wait(&mut bench, "the reload beside them", |bench| {
        shown(bench, w) != old
    });
    for window in gone {
        bench.session.close_window(window);
    }
    bench.session.poll(&bench.jobs);
    let _ = through.send(());
    assert!(!rescue.join().expect("it ends"), "nobody waits for them");
}

/// A made-up disk: the bytes and the time of each file, and those another program holds.
#[derive(Clone, Default)]
struct Disk(Arc<Mutex<DiskState>>);

#[derive(Default)]
struct DiskState {
    files: std::collections::BTreeMap<String, (&'static str, u64)>,
    held: bool,
    looked: usize,
}

impl Disk {
    /// The file at `path` as text and time; none takes it away.
    fn put(&self, path: &str, file: Option<(&'static str, u64)>) {
        let files = &mut self.0.lock().unwrap().files;
        match file {
            Some(file) => files.insert(path.to_string(), file),
            None => files.remove(path),
        };
    }

    fn ops(&self) -> Arc<Ops> {
        let at = |path: &Path| path.to_str().expect("a name").to_string();
        let (looks, reads) = (self.clone(), self.clone());
        Arc::new(Ops {
            look: Box::new(move |path| {
                let mut disk = looks.0.lock().unwrap();
                disk.looked += 1;
                let (text, time) = disk.files.get(&at(path))?;
                Some(watch::Look {
                    length: text.len() as u64,
                    version: ifpdf_view_host::VersionTag::new(time.to_string()),
                })
            }),
            read: Box::new(move |path, _, _, _| {
                let disk = reads.0.lock().unwrap();
                match disk.files.get(&at(path)) {
                    _ if disk.held => Err(HostError::Changed),
                    Some((text, _)) => Ok(text.as_bytes().to_vec()),
                    None => Err(HostError::NotFound),
                }
            }),
            ..Ops::default()
        })
    }
}

/// when the files with comments beside a PDF are read, and that they stay with it.
#[test]
fn the_files_beside_are_read_at_rest() {
    let disk = Disk::default();
    let mut looker = Looker::new(PathBuf::from("a.pdf"), disk.ops());
    let version = |time: u64| watch::Look {
        length: 3,
        version: ifpdf_view_host::VersionTag::new(time.to_string()),
    };
    let mut asked = Asked {
        looks: Some(Periods::default()),
        seen: true,
        shown: vec![version(1)],
        ..Asked::default()
    };
    let read = |read: Option<BesideRead>| -> Option<Vec<(String, Result<String, Closed>)>> {
        let files = read?.files?;
        let of = |file: &BesideFile| {
            let text = file.bytes.clone();
            let text = text.map(|bytes| String::from_utf8(bytes).expect("a text"));
            (file.name.clone(), text)
        };
        Some(files.iter().map(of).collect())
    };
    let text = |name: &str, text: &str| (name.to_string(), Ok(text.to_string()));
    let closed = |name: &str| (name.to_string(), Err(Closed::Held));
    let look = |looker: &mut Looker, asked: &Asked| {
        looker.turn(asked, Instant::now(), &Stop::new());
        let (slept, told) = looker.beside(asked, &Stop::new());
        (slept == Periods::default().close, read(told))
    };
    let looked = || std::mem::take(&mut disk.0.lock().unwrap().looked);

    disk.put("a.pdf", Some(("PDF", 1)));
    disk.put("a.XFDF", Some(("one", 1)));
    disk.put("a.fdf", Some(("two", 1)));
    disk.put("a.FDF", Some(("no", 1)));
    // Nothing asked of them, nothing looked at but the PDF.
    assert_eq!(look(&mut looker, &asked), (false, None));
    assert_eq!(looked(), 1);
    asked.beside = true;

    let first = looker.read_beside(1, &Stop::new());
    let one = text("a.XFDF", "one");
    let two = text("a.fdf", "two");
    assert_eq!(read(first), Some(vec![one.clone(), two.clone()]));
    assert_eq!(look(&mut looker, &asked), (false, None));

    // Another version, at the second look that finds it.
    disk.put("a.fdf", Some(("new", 2)));
    assert_eq!(look(&mut looker, &asked), (true, None));
    disk.put("a.fdf", Some(("newer", 3)));
    assert_eq!(look(&mut looker, &asked), (true, None));
    let newer = text("a.fdf", "newer");
    let both = Some(vec![one.clone(), newer.clone()]);
    assert_eq!(look(&mut looker, &asked), (false, both));
    assert_eq!(look(&mut looker, &asked), (false, None));

    // The share is gone with the PDF, whoever asks.
    let kept = std::mem::take(&mut disk.0.lock().unwrap().files);
    for _ in 0..3 {
        assert_eq!(look(&mut looker, &asked).1, None);
    }
    let asked_for = looker
        .read_beside(2, &Stop::new())
        .expect("nobody stops it");
    assert_eq!((asked_for.files, asked_for.changed), (None, false));
    disk.0.lock().unwrap().files = kept;
    assert_eq!(look(&mut looker, &asked), (false, None));

    // Gone alone.
    disk.put("a.XFDF", None);
    assert_eq!(look(&mut looker, &asked), (true, None));
    let left = Some(vec![newer.clone()]);
    assert_eq!(look(&mut looker, &asked), (false, left));

    // Held as it is read: told once, and read as it is let go with the same length and time.
    disk.put("a.xfdf", Some(("three", 4)));
    disk.0.lock().unwrap().held = true;
    assert_eq!(look(&mut looker, &asked), (true, None));
    let held = Some(vec![closed("a.xfdf"), closed("a.fdf")]);
    assert_eq!(look(&mut looker, &asked).1, held);
    assert_eq!(look(&mut looker, &asked).1, None);
    disk.0.lock().unwrap().held = false;
    let free = Some(vec![text("a.xfdf", "three"), newer]);
    assert_eq!(look(&mut looker, &asked).1, free);
}

/// a file beside the PDF that hangs at its share holds nothing but itself.
#[test]
fn a_file_beside_holds_no_reload() {
    use ifpdf_view_document::testing::{ReviewForm, ReviewRow, review};
    let rows = |text| [ReviewRow::new("Text", "n1", "Anna", text)];
    let pdf = |text| review(ReviewForm::Pdf, &rows(text), None);
    let mut file = File::new("beside-held", &pdf("one"));
    let beside = review(ReviewForm::Xfdf, &rows("of the file"), None);
    file.folder.file("job.xfdf", &beside);
    let mut bench = Bench::new(Stub::new(A4, false), 2);
    points(&mut bench);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    let entered = Arc::new(AtomicUsize::new(0));
    let enters = Arc::clone(&entered);
    bench.session.files.ops = Arc::new(Ops {
        read: Box::new(move |path, version, range, stop| {
            if path.extension().is_some_and(|name| name == "xfdf") {
                enters.fetch_add(1, Ordering::SeqCst);
                let start = crate::hang_tests::start();
                while !stop.is_stopped() {
                    start.check("the reading is stopped");
                    std::thread::sleep(Duration::from_millis(1));
                }
                return Err(HostError::Stopped);
            }
            watch::read(path, version, range, stop)
        }),
        ..Ops::default()
    });
    bench.open(&file.path);
    let listed = |bench: &mut Bench| bench.try_run("comments.list", json!({}));
    let texts = |list: &serde_json::Value| -> Vec<String> {
        let of = list["comments"].as_array().into_iter().flatten();
        of.map(|comment| comment["text"].as_str().unwrap_or_default().to_string())
            .collect()
    };
    for (text, reload) in [("one", false), ("another", true)] {
        let before = entered.load(Ordering::SeqCst);
        if reload {
            let old = shown(&bench, bench.window);
            file.save(&pdf(text));
            bench.run("file.reload", json!({}));
            wait(&mut bench, "the reload comes", |bench| {
                shown(bench, bench.window) != old
            });
        }
        let start = crate::hang_tests::start();
        let list = loop {
            bench.session.poll(&bench.jobs);
            let list = listed(&mut bench).ok();
            if let Some(list) = list.filter(|list| list["state"] == "ready") {
                break list;
            }
            start.check("the PDF's own comments");
            std::thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(texts(&list), [text]);
        assert_eq!(list["files_state"], "reading");
        wait(&mut bench, "the file beside is read", |_| {
            entered.load(Ordering::SeqCst) > before
        });
        // Other jobs of the page make the session busy too.
        assert!(bench.session.files.reading() && bench.session.busy());
    }
}

/// `bytes` with `objects` added behind them, the update of an incremental save (ISO 32000-2, 7.5.6).
fn updated(bytes: &[u8], objects: &[(u32, String)]) -> Vec<u8> {
    let mut added = Vec::new();
    let mut table = String::new();
    for (id, body) in objects {
        let at = bytes.len() + added.len();
        table += &format!("{id} 1\n{at:010} 00000 n \n");
        added.extend(format!("{id} 0 obj\n{body}\nendobj\n").into_bytes());
    }
    let text = String::from_utf8_lossy(bytes);
    let before = text
        .rsplit("startxref\n")
        .next()
        .and_then(|end| end.lines().next());
    let (before, table_at) = (before.expect("an end"), bytes.len() + added.len());
    added.extend(
        format!(
            "xref\n{table}trailer\n<< /Size 40 /Root 1 0 R /Prev {before} >>\nstartxref\n\
             {table_at}\n%%EOF\n"
        )
        .into_bytes(),
    );
    added
}

/// Adds `objects` to the file of `window`'s document as an extension does.
fn append(bench: &Bench, window: WindowId, objects: &[(u32, String)]) {
    let base = bench.session.base(shown(bench, window)).expect("a file");
    let disk = bench.session.disk();
    let path = bench.session.document_path(shown(bench, window));
    let path = path.expect("a file").to_path_buf();
    let built = append_rebuilt(
        disk.as_ref(),
        &base.handle,
        &base.version,
        1,
        &Stop::new(),
        &mut |_| Ok::<_, HostError>(updated(&std::fs::read(&path).expect("the file"), objects)),
    );
    built.expect("the addition is written");
}

/// A note that changes nothing shown.
fn note() -> [(u32, String); 1] {
    [(30, "<< /Note (seen) >>".to_string())]
}

/// `window` shows what stands at `file` in place of `old`, with no word of it; as the same document
/// where `again`.
#[track_caller]
fn went_over(bench: &Bench, window: WindowId, file: &File, old: DocumentId, again: bool) {
    let new = shown(bench, window);
    assert_ne!(new, old, "the version before");
    let open = &bench.session.documents[&new];
    let bytes = std::fs::read(&file.path).expect("the file");
    assert!(
        open.document.file_hash() == Digest::of(&bytes).0,
        "another version"
    );
    assert_eq!(!open.anew_of.is_empty(), again);
    assert_eq!(bench.session.file_strip(window), None);
    assert_eq!(bench.session.file_status(window), None);
}

/// what this program appends to the file it shows comes as the same document, in every
/// window with it. Catches a strip over our own write, a place or a link that is lost, a window
/// left behind and another layer hidden than the person hid.
#[test]
fn an_own_write_is_the_same_document() {
    let first = Version::new(0);
    let file = File::new("own-write", &first.bytes());
    let (mut bench, _) = bench_of(&file);
    let (one, two) = (bench.window, bench.session.open_window());
    bench.session.set_area(two, 800.0, 600.0, 1.0);
    bench.window = two;
    bench.open(&file.path);
    bench.session.settle(&bench.jobs);
    bench.run("view.link", json!({ "window": one.0 }));
    bench.window = one;
    set_by_hand(&mut bench, &first);
    let before = set_there(&bench);
    let spot = |bench: &Bench, window| bench.session.view(window).and_then(View::spot);
    let (spots, linked) = (
        [spot(&bench, one), spot(&bench, two)],
        bench.session.linked_with(two),
    );
    assert_eq!(linked, [one]);

    // One; two before the first is shown; one with another time set by the server.
    for (appends, dated) in [(1, false), (2, false), (1, true)] {
        let old = [shown(&bench, one), shown(&bench, two)];
        for _ in 0..appends {
            append(&bench, one, &note());
        }
        if dated {
            let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
            let written = std::fs::File::options().write(true).open(&file.path);
            (written.and_then(|file| file.set_modified(time))).expect("its time is set");
        }
        notice(&mut bench, &file).expect("the looks see it");
        assert_eq!(bench.session.file_strip(one), None, "put aside");
        // The picture of the version before stands until the new one is drawn: no empty page.
        while shown(&bench, one) == old[0] {
            bench.session.poll(&bench.jobs);
        }
        let picture = bench.session.view(one).and_then(View::shown);
        assert!(picture.is_some(), "the page is never empty");
        bench.session.settle(&bench.jobs);
        went_over(&bench, one, &file, old[0], true);
        went_over(&bench, two, &file, old[1], true);
        assert_eq!(set_there(&bench), before);
        assert_eq!([spot(&bench, one), spot(&bench, two)], spots);
        assert_eq!(bench.session.linked_with(two), linked);
    }

    // A layer in the first place: the one hidden is the one that was, and the one chosen.
    let old = shown(&bench, one);
    let hidden = first.layer(1);
    let choice = json!({ "layer": format!("{hidden} 0") });
    bench.run("layer.select", choice);
    let listed = format!("31 0 R {} 0 R {hidden} 0 R", first.layer(0));
    let catalog = format!(
        "<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [{listed}] \
         /D << /Order [{listed}] >> >> >>"
    );
    let layer = "<< /Type /OCG /Name (Proof) >>".to_string();
    append(&bench, one, &[(1, catalog), (31, layer)]);
    bench.session.settle(&bench.jobs);
    went_over(&bench, one, &file, old, true);
    let layers = bench.session.layers_of(one);
    let layers = layers.expect("read").expect("layers");
    let hides = |item: &usize| !bench.view().layers().shown(layers, *item);
    let hides: Vec<u32> = (0..layers.items.len())
        .filter(hides)
        .map(|item| layers.items[item].id[0])
        .collect();
    assert_eq!(hides, [hidden]);
    let chosen = bench.view().layers().chosen();
    let chosen = chosen.map(|item| layers.items[item].id[0]);
    assert_eq!(chosen, Some(hidden));

    // A page more: no longer page for page the same.
    let old = shown(&bench, one);
    let page = |at: usize| format!("{} 0 R", FIRST_LAYER + 2 + at);
    let tree = format!(
        "<< /Type /Pages /Kids [{} {} {} 32 0 R] /Count 4 >>",
        page(0),
        page(1),
        page(2)
    );
    let added = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] >>".to_string();
    append(&bench, one, &[(2, tree), (32, added)]);
    bench.session.settle(&bench.jobs);
    went_over(&bench, one, &file, old, false);
    assert_eq!((pages(&bench), bench.view().page()), (4, 3));
}

/// No strip and no status stands in the window.
#[track_caller]
fn no_word(bench: &Bench, what: &str) {
    let w = bench.window;
    let words = (bench.session.file_strip(w), bench.session.file_status(w));
    assert_eq!(words, (None, None), "{what}");
}

/// a server gives an own write another time at once, and the told one back later: the window
/// reads each save once, and the looks compare nothing. Catches a second reading, a word over our own
/// write, a save refused after the window went over, and a reload the person asked for ended by a look
/// that finds the version it reads under its other name.
#[test]
fn an_own_write_under_another_time_is_read_once() {
    for at_once in [false, true] {
        let mut file = File::new("own-write-dated", &Version::new(0).bytes());
        let (mut bench, _) = bench_of(&file);
        if at_once {
            reload_at_once(&mut bench);
        }
        let (w, counts) = (bench.window, Counts::default());
        bench.session.files.ops = Arc::new(counts.ops());
        for save in 1..=2 {
            let old = shown(&bench, w);
            append(&bench, w, &note());
            let told = file.dated();
            file.dated_anew();
            bench.session.settle(&bench.jobs);
            went_over(&bench, w, &file, old, true);
            let other = file.dated();
            for time in [other, told] {
                file.date(time);
                assert_eq!(looked(&bench, &file.path, counts.ops()), None);
            }
            assert_eq!(counts.now(), [2 * save - 1, 0], "at once: {at_once}");

            // A look finds the told time while what was read under the other one is made.
            file.date(other);
            bench.run("file.reload", json!({}));
            wait(&mut bench, "it is made", |bench| {
                let mut running = bench.session.running.iter();
                running.any(|job| job.kind == Kind::Reload)
            });
            file.date(told);
            let found = Taken {
                look: watch::look(&file.path).expect("the file"),
                mark: Mark::Other,
                digest: None,
            };
            bench.session.file_taken(&file.path, &found);
            assert!(bench.session.reload_begun(w), "it is the version read");
            assert_eq!(bench.session.file_strip(w), None);
            bench.session.settle(&bench.jobs);
            no_word(&bench, "settled");
            assert_eq!(counts.now(), [2 * save, 0], "at once: {at_once}");
        }
    }
}

/// the server moves the time once the window has read its own write: a save before any look
/// goes through, a look compares the bytes once and says nothing. Catches a flash of "changed" where
/// the file is reloaded at once, a new name not kept, a host not told what the window shows, and a
/// reading refused that began under another time.
#[test]
fn another_time_after_the_reading_is_no_change() {
    for at_once in [false, true] {
        let mut file = File::new("own-write-redated", &Version::new(0).bytes());
        let (mut bench, _) = bench_of(&file);
        if at_once {
            reload_at_once(&mut bench);
        }
        let (w, counts) = (bench.window, Counts::default());
        bench.session.files.ops = Arc::new(counts.ops());
        for _ in 0..2 {
            // The second meets the time moved before any look at it.
            append(&bench, w, &note());
            bench.session.settle(&bench.jobs);
            file.dated_anew();
        }
        assert_eq!(counts.now(), [2, 0]);

        let old = shown(&bench, w);
        let taken = looked(&bench, &file.path, counts.ops()).expect("another time");
        bench.session.file_taken(&file.path, &taken);
        no_word(&bench, "told");
        bench.session.settle(&bench.jobs);
        no_word(&bench, "settled");
        assert_eq!(looked(&bench, &file.path, counts.ops()), None);
        assert_eq!((counts.now(), shown(&bench, w)), ([2, 1], old));

        // The told time comes back between the look of the reading and its first byte.
        append(&bench, w, &note());
        let told = file.dated();
        file.dated_anew();
        bench.session.files.ops = Arc::new(Ops {
            read: Box::new(move |path, versions, range, stop| {
                date(path, told);
                watch::read(path, versions, range, stop)
            }),
            ..Ops::default()
        });
        bench.session.settle(&bench.jobs);
        went_over(&bench, w, &file, old, true);
    }
}

/// a look in the middle of an append, and a reading that finds the file held, say nothing.
#[test]
fn an_own_write_is_waited_for() {
    let file = File::new("own-write-held", &Version::new(0).bytes());
    let (mut bench, _) = bench_of(&file);
    let (w, old) = (bench.window, shown(&bench, bench.window));
    let (door, (stands, arrived)) = (Door::default(), std::sync::mpsc::channel());
    let disk = Arc::clone(bench.session.disk());
    let held = door.clone();
    disk.sync_by(move |file| {
        let _ = stands.send(());
        held.pass();
        file.sync_all()
    });
    let base = bench.session.base(old).expect("a file");
    let addition = updated(&std::fs::read(&file.path).expect("the file"), &note());
    let write = std::thread::spawn(move || {
        (disk.append(&base.handle, &base.version, &addition, &Stop::new())).map(drop)
    });
    arrived.recv().expect("the append stands");
    let seen = notice(&mut bench, &file).is_some();
    bench.session.settle(&bench.jobs);
    let told = (bench.session.file_strip(w), bench.session.reload_begun(w));
    door.set(true);
    assert_eq!(told, (None, false));
    write.join().expect("the append ends").expect("written");
    // On Windows the lock of the append holds off the look itself (`watch::read`).
    assert_eq!(seen, !cfg!(windows));
    if !seen {
        notice(&mut bench, &file).expect("the looks see it");
    }

    let refused = Arc::new(AtomicBool::new(false));
    let first = Arc::clone(&refused);
    bench.session.files.ops = Arc::new(Ops {
        read: Box::new(move |path, version, range, stop| {
            match first.swap(true, Ordering::Relaxed) {
                false => Err(HostError::Changed),
                true => watch::read(path, version, range, stop),
            }
        }),
        ..Ops::default()
    });
    bench.session.settle(&bench.jobs);
    assert!(refused.load(Ordering::Relaxed), "it is read");
    assert_eq!(bench.session.file_strip(w), None);
    assert_eq!(shown(&bench, w), old);
    notice(&mut bench, &file).expect("at rest");
    bench.session.settle(&bench.jobs);
    went_over(&bench, w, &file, old, true);
}

/// what another program put in the place of our own version, as long and of the same time,
/// is told as any change. Catches a foreign write taken as ours by its tag.
#[test]
fn a_foreign_version_is_not_taken_as_ours() {
    let file = File::new("own-write-foreign", &Version::new(0).bytes());
    let (mut bench, _) = bench_of(&file);
    let (w, old) = (bench.window, shown(&bench, bench.window));
    append(&bench, w, &note());
    let ours = std::fs::read(&file.path).expect("the file");
    let time = std::fs::metadata(&file.path).and_then(|of| of.modified());
    let time = time.expect("its time");
    let foreign = String::from_utf8(ours).expect("text");
    let foreign = foreign.replace("/C1 [0 1 0 0]", "/C1 [1 0 0 0]");
    bench.session.files.ops = Arc::new(Ops {
        read: Box::new(move |path, version, range, stop| {
            std::fs::write(path, &foreign).expect("the file is written");
            let written = std::fs::File::options().write(true).open(path);
            (written.and_then(|file| file.set_modified(time))).expect("its time is set");
            watch::read(path, version, range, stop)
        }),
        ..Ops::default()
    });
    bench.session.settle(&bench.jobs);
    assert_eq!(shown(&bench, w), old);
    notice(&mut bench, &file).expect("a version at rest");
    assert_eq!(bench.session.file_strip(w), CHANGED);
    bench.run("file.reload", json!({}));
    bench.session.settle(&bench.jobs);
    went_over(&bench, w, &file, old, false);
}

/// The readings of a file, counted, of which the first `held` end with another version.
fn changed_reads(held: usize) -> (Arc<Ops>, Arc<AtomicUsize>) {
    let reads = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&reads);
    let ops = Ops {
        read: Box::new(move |path, versions, range, stop| {
            match count.fetch_add(1, Ordering::SeqCst) < held {
                true => Err(HostError::Changed),
                false => watch::read(path, versions, range, stop),
            }
        }),
        ..Ops::default()
    };
    (Arc::new(ops), reads)
}

/// the window goes over to a copy an extension wrote. Catches the old file still watched, and
/// an answer that comes late in the place of what the person opened. a server may give the
/// copy another time while it is read, so it is read once more. Catches a copy that holds the save
/// beside a window left on the old file, and a reading for ever.
#[test]
fn the_window_goes_over_to_a_copy() {
    let first = Version::new(0);
    let bytes = first.bytes();
    let copied = [&bytes[..], &updated(&bytes, &note())].concat();
    let mut file = File::new("over-first", &bytes);
    let mut copy = File::new("over-copy", &copied);
    let (mut bench, _) = bench_of(&file);
    let w = bench.window;
    set_by_hand(&mut bench, &first);
    let (old, before) = (shown(&bench, w), set_there(&bench));
    for (held, message) in [(usize::MAX, Some("open.host")), (1, None)] {
        let (ops, reads) = changed_reads(held);
        bench.session.files.ops = ops;
        bench.session.go_over(w, old, copy.path.clone());
        bench.session.settle(&bench.jobs);
        assert_eq!(reads.load(Ordering::SeqCst), 2, "{message:?}");
        let told = bench.view().message().map(|error| error.code);
        assert_eq!(told, message);
        assert_eq!(shown(&bench, w) == old, message.is_some());
    }
    went_over(&bench, w, &copy, old, true);
    assert_eq!(set_there(&bench), before);
    let path = |bench: &Bench| {
        bench
            .session
            .document_path(shown(bench, w))
            .map(Path::to_path_buf)
    };
    assert_eq!(path(&bench).as_ref(), Some(&copy.path));

    file.save(&Version::new(9).bytes());
    notice(&mut bench, &file).expect("a version at rest");
    assert_eq!(bench.session.file_strip(w), None, "no more its file");
    copy.save(&Version::new(9).bytes());
    notice(&mut bench, &copy).expect("a version at rest");
    assert_eq!(bench.session.file_strip(w), CHANGED);

    // One that does not open.
    let (now, broken) = (shown(&bench, w), File::new("over-broken", b"no PDF"));
    bench.session.go_over(w, now, broken.path.clone());
    bench.session.settle(&bench.jobs);
    assert_eq!(shown(&bench, w), now);
    let message = bench.view().message().map(|error| error.code);
    assert_eq!(message, Some("open.pdf"));
    assert_eq!(bench.session.file_strip(w), CHANGED, "as it was");

    // Another file opened meanwhile: before the copy is asked for, and while it is read.
    let other = File::new("over-other", &Version::new(3).bytes());
    let door = Door::default();
    bench.session.files.ops = held_reads(&door);
    bench.session.go_over(w, now, file.path.clone());
    bench.session.poll(&bench.jobs);
    bench.open(&other.path);
    door.set(true);
    bench.session.settle(&bench.jobs);
    assert_eq!(path(&bench).as_ref(), Some(&other.path));
    bench.session.go_over(w, now, copy.path.clone());
    bench.session.settle(&bench.jobs);
    assert_eq!(path(&bench).as_ref(), Some(&other.path));
}

/// An extension with unsaved work on every document while told so.
struct Drafts(Arc<AtomicBool>);

impl crate::Attendant for Drafts {
    fn turn(&mut self, _: &mut crate::Attending<'_>) -> crate::Turn {
        crate::Turn::default()
    }

    fn unsaved(&self, _: WindowId, _: DocumentId) -> Option<crate::Text> {
        let unsaved = self.0.load(Ordering::Relaxed);
        unsaved.then(|| crate::Text::Plain("1 note".to_string()))
    }
}

/// a file changed by another program does not come over unsaved work by itself, and our own
/// write does. Catches a draft lost with no act of the person's, and a strip over our own write.
#[test]
fn no_reload_comes_by_itself_over_unsaved_work() {
    let mut file = File::new("unsaved-reload", &Version::new(0).bytes());
    let (mut bench, _) = bench_of(&file);
    let (w, old) = (bench.window, shown(&bench, bench.window));
    let unsaved = Arc::new(AtomicBool::new(true));
    let drafts = Box::new(Drafts(Arc::clone(&unsaved)));
    (bench.registrar.program_attendant("test.drafts", drafts)).expect("it registers");
    (bench.registrar.give_points(&mut bench.session)).expect("the points hold");
    reload_at_once(&mut bench);

    // Another time and the same bytes: nothing is told, for no reload is to come that would see it.
    file.save(&Version::new(0).bytes());
    notice(&mut bench, &file).expect("another time");
    assert_eq!(bench.session.file_strip(w), None);
    assert_eq!(bench.session.file_status(w), None);

    // Work before it begins: it is not read at all; without the work it comes.
    let read = Arc::new(AtomicBool::new(false));
    let reads = Arc::clone(&read);
    bench.session.files.ops = Arc::new(Ops {
        read: Box::new(move |path, version, range, stop| {
            reads.store(true, Ordering::Relaxed);
            watch::read(path, version, range, stop)
        }),
        ..Ops::default()
    });
    file.save(&Version::new(5).bytes());
    notice(&mut bench, &file).expect("a version at rest");
    bench.session.settle(&bench.jobs);
    assert!(!read.load(Ordering::Relaxed));
    assert_eq!(shown(&bench, w), old);
    assert_eq!(bench.session.file_strip(w), CHANGED);
    unsaved.store(false, Ordering::Relaxed);
    bench.session.settle(&bench.jobs);
    let old_next = shown(&bench, w);
    assert_ne!(old_next, old);

    // Work begun while it is made.
    let door = Door::default();
    bench.session.files.ops = held_reads(&door);
    file.save(&Version::new(9).bytes());
    notice(&mut bench, &file).expect("a version at rest");
    bench.session.poll(&bench.jobs);
    assert!(bench.session.reload_begun(w));
    unsaved.store(true, Ordering::Relaxed);
    door.set(true);
    bench.session.settle(&bench.jobs);
    assert_eq!(shown(&bench, w), old_next);
    assert_eq!(bench.session.file_strip(w), CHANGED);

    // The person asks for it, and gives the work up; then an own write with work left.
    bench.session.answer_unsaved(Some(w), false);
    bench.run("file.reload", json!({}));
    bench.session.settle(&bench.jobs);
    let old = shown(&bench, w);
    assert_ne!(old, old_next);
    append(&bench, w, &note());
    bench.session.settle(&bench.jobs);
    went_over(&bench, w, &file, old, true);

    // The same bytes again, told while the hands are on the page, and the work comes under them.
    let quick = Duration::from_millis(2);
    unsaved.store(false, Ordering::Relaxed);
    // The version shown is another program's: another time over one of our own is compared, not told.
    file.save(&Version::new(5).bytes());
    notice(&mut bench, &file).expect("a version at rest");
    bench.session.settle(&bench.jobs);
    bench.session.set_hands(w, Hands::Pressing);
    bench.session.watch_files(Periods {
        idle: quick,
        close: quick,
        short: 3 * quick,
        long: 5 * quick,
    });
    file.save(&std::fs::read(&file.path).expect("it is read"));
    let told = |bench: &Bench| bench.session.file_status(w) == Some(FileStatus::Changed);
    wait(&mut bench, "the other time", told);
    unsaved.store(true, Ordering::Relaxed);
    wait(&mut bench, "the same bytes", |bench| !told(bench));
    assert_eq!(bench.session.file_strip(w), None);
}

/// the picture of the version before stands only while the new one's is to come. Catches the
/// old page left as the new document's.
#[test]
fn no_picture_of_the_version_before_is_left() {
    for refused in [false, true] {
        let file = File::new("own-write-ends", &Version::new(0).bytes());
        let (mut bench, stub) = bench_of(&file);
        let (w, old) = (bench.window, shown(&bench, bench.window));
        if refused {
            stub.mode.store(6, Ordering::SeqCst);
        } else {
            stub.composites_gated.store(true, Ordering::SeqCst);
        }
        append(&bench, w, &note());
        wait(&mut bench, "the new version", |bench| {
            shown(bench, w) != old
        });
        if refused {
            wait(&mut bench, "the refusal", |bench| {
                matches!(bench.view().state(), crate::DrawState::Refused(_))
            });
        } else {
            assert!(bench.view().shown().is_some(), "it stands");
            bench.session.stop_drawing(w);
        }
        assert!(bench.view().shown().is_none(), "refused: {refused}");
    }
}
