



#[path = "../src/problem/zip_tests.rs"]
mod zip_tests;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The hang guard of this test binary's waits: the clock stays only so that a
/// real hang still ends the run; the first wait that reaches it marks the binary, and every later
/// wait then fails at once.
mod hang {
    use std::fmt::Display;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use ifpdf_view_commands::Session;

    /// The hang guard of every wait in this binary, not a speed check.
    pub const HANG: Duration = Duration::from_secs(15 * 60);

    static HUNG: AtomicBool = AtomicBool::new(false);

    /// A wait's start.
    pub struct Wait {
        start: Instant,
        /// The polls in a row that showed no work.
        idle: u32,
    }

    pub fn start() -> Wait {
        Wait {
            start: Instant::now(),
            idle: 0,
        }
    }

    impl Wait {
        /// Fails with `what` once the wait reached [`HANG`] (and marks the binary), or at once
        /// when another wait of the binary already did.
        #[track_caller]
        pub fn check(&self, what: impl Display) {
            assert!(
                !HUNG.load(Ordering::SeqCst),
                "{what}: a hang already seen in this test binary"
            );
            if self.start.elapsed() >= HANG {
                HUNG.store(true, Ordering::SeqCst);
                panic!("{what}: no end within the hang guard of {HANG:?}");
            }
        }

        /// After a poll of `session` that did not bring the state: [`Wait::check`], and a failure
        /// at once when this poll and the one before showed no job running and no wake armed: two,
        /// for a wake that came due after a poll is started by the next.
        #[track_caller]
        pub fn polled(&mut self, session: &Session, what: impl Display) {
            self.check(&what);
            let waits = session.busy() || session.wake_at().is_some();
            self.idle = if waits { 0 } else { self.idle + 1 };
            assert!(
                self.idle < 2,
                "{what}: no job runs and no wake is armed, and the state has not come"
            );
        }
    }
}

use ifpdf_view_commands::jobs::Jobs;
use ifpdf_view_commands::timing::Graphics;
use ifpdf_view_commands::{Arrangement, Registrar, RunContext, Session, ViewExtension, WindowId};
use ifpdf_view_drawing::{EngineRender, TILE_CACHE_BYTES, TILE_DISK_BYTES, TileCache};
use serde_json::{Value, json};


const FIELDS: &[(&str, &[&str])] = &[
    (
        "log",
        &[
            "wall",
            "app",
            "version",
            "commit",
            "engine",
            "profile",
            "system",
            "system_name",
            "arch",
            "cores",
            "workers",
            "budget",
            "memory_mib",
            "adapter",
            "adapter_kind",
            "backend",
            "renderer",
            "keep",
            "lost",
        ],
    ),
    ("threads", &["interface", "workers", "composite"]),
    ("window", &["w", "state"]),
    ("area", &["w", "a", "width", "height", "scale", "device"]),
    ("action", &["w", "a", "command", "settings"]),
    (
        "view",
        &[
            "w", "a", "kind", "doc", "page", "ppi", "zoom", "turn", "smooth", "piece", "visible",
            "raster", "inks", "layers",
        ],
    ),
    ("refused", &["w", "a", "code", "cause"]),
    ("prepared", &["w", "a", "ms", "cause"]),
    (
        "document",
        &[
            "w",
            "a",
            "doc",
            "hash",
            "bytes",
            "pages",
            "hash_ms",
            "code",
            "cause",
            "made",
            "made_bytes",
            "make_ms",
            "remark_errors",
            "remark_warnings",
            "remark_notes",
        ],
    ),
    (
        "need",
        &[
            "w",
            "a",
            "why",
            "page",
            "ppi",
            "quick",
            "max_k",
            "region",
            "visible",
            "raster",
            "rough",
            "mark",
            "mark_by",
            "probe",
            "pan",
            "wanted",
            "blocked",
            "blocked_ms",
        ],
    ),
    (
        "job",
        &[
            "w", "a", "id", "kind", "pass", "page", "ppi", "max_k", "cells", "block", "purpose",
            "tiles",
        ],
    ),
    (
        "job.end",
        &[
            "w",
            "a",
            "id",
            "kind",
            "outcome",
            "code",
            "start",
            "queue_ms",
            "job_ms",
            "poll_wait_ms",
            "stop_ms",
            "threads",
            "threads_busy",
            "strips",
            "lookup_ms",
            "memory",
            "disk",
            "around",
            "missing",
            "missing_area",
            "call_start",
            "engine_ms",
            "k",
            "region",
            "kept",
            "dropped",
            "megapixels",
            "store",
            "in_flight",
            "written",
            "unwritten",
            "capped",
            "bytes",
            "write_ms",
            "ms",
            "tiles",
            "inks",
            "layers",
        ],
    ),
    (
        "poll",
        &[
            "ms",
            "apply_ms",
            "schedule_ms",
            "image_ms",
            "image_bytes",
            "placed",
            "placed_bytes",
            "cache",
            "kept_held",
            "walks",
            "composites_kept",
            "composite_bytes",
            "picture_bytes",
            "window_bytes",
            "finder_bytes",
            "small_bytes",
            "resident_mib",
            "idle",
        ],
    ),
    (
        "pointer",
        &["w", "a", "kind", "woke_ms", "handler_ms", "moves"],
    ),
    (
        "refresh",
        &["w", "ms", "shown_ms", "set_ms", "cut", "cut_bytes"],
    ),
    ("placed", &["w", "a", "pictures", "cells", "k"]),
    ("milestone", &["w", "a", "name", "ms", "k"]),
    (
        "frame",
        &[
            "w",
            "a",
            "began",
            "event_ms",
            "frame_ms",
            "scene_ms",
            "draw_ms",
            "screen_ms",
            "nodes",
            "told_ms",
            "refused",
            "surface",
            "paint_ms",
            "pieces",
            "culled",
            "fresh",
            "fresh_bytes",
            "pictures",
            "atlas",
            "uploads",
            "evicted",
        ],
    ),
    (
        "action.end",
        &[
            "w",
            "a",
            "outcome",
            "by",
            "calls",
            "engine_ms",
            "around_calls",
            "around_ms",
            "megapixels",
            "composites",
            "frames",
            "log_ms",
            "log_max_ms",
        ],
    ),
    ("pressure", &["level"]),
    ("extension", &["ext", "call"]),
    ("held", &["ext", "bytes"]),
    ("renderer", &["renderer", "was", "why", "os_error"]),
    (
        "report.end",
        &[
            "outcome", "number", "stopped", "status", "error", "reason", "code",
        ],
    ),
    (
        "report.pdf.end",
        &[
            "number", "outcome", "status", "error", "reason", "code", "given_up",
        ],
    ),
    ("dropped", &["lines"]),
];

struct Bench {
    session: Session,
    registrar: Registrar,
    jobs: Jobs,
    window: WindowId,
}

impl Bench {
    fn new() -> Bench {
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let mut session = Session::new(Arc::new(EngineRender));
        registrar
            .give_points(&mut session)
            .expect("the points register");
        let window = session.open_window();
        session.set_area(window, 800.0, 600.0, 1.0);
        Bench {
            session,
            registrar,
            jobs: Jobs::new(2, None),
            window,
        }
    }

    fn run(&mut self, id: &str, settings: Value) -> Result<Value, ifpdf_view_commands::Error> {
        let mut cx = RunContext::new(&mut self.session, Some(self.window), &self.jobs);
        self.registrar.registry().run_json(&mut cx, id, settings)
    }

    /// Runs a command, then polls until no job and no save runs, on the guard alone: that idleness is
    /// what `Wait::polled` fails at.
    fn settle(&mut self, id: &str, settings: Value) {
        self.run(id, settings)
            .unwrap_or_else(|error| panic!("{id}: {error}"));
        let start = hang::start();
        loop {
            self.session.poll(&self.jobs);
            if !self.session.busy() && !self.session.saving() {
                return;
            }
            start.check(format_args!("{id} settles"));
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Waits until the disk logs' writer wrote out every line sent.
fn sync(bench: &mut Bench) {
    let start = hang::start();
    if !bench.session.timing_mut().sync_disk(hang::HANG) {
        start.check("the writer answers");
        panic!("the writer answers");
    }
}

/// The disk logs' files in `logs` and their bytes, by name. The bytes come from a handle opened
/// on each file, not from the folder's listing: on Windows a listing gives the size NTFS copies
/// into the directory entry when the file's last handle closes, stale for a log the writer holds
/// open (https://devblogs.microsoft.com/oldnewthing/20111226-00/?p=8813).
fn disk_logs(logs: &Path) -> Vec<(String, u64)> {
    let mut listed: Vec<(String, u64)> = std::fs::read_dir(logs)
        .unwrap()
        .filter_map(|entry| {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            if !name.ends_with(".jsonl") {
                return None;
            }
            let file = std::fs::File::open(entry.path()).unwrap();
            Some((name, file.metadata().unwrap().len()))
        })
        .collect();
    listed.sort();
    listed
}

/// A fresh folder under the system's temporary one, removed at the test's end, a failed one's too.
/// Declared before the bench, it outlives what the session has open in it. Its name is one the
/// sweep of the package's own tests knows (`folder_tests.rs`): what a killed run left goes there.
struct Folder(PathBuf);

impl std::ops::Deref for Folder {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn folder(name: &str) -> Folder {
    let name = format!("ifpdf-view-{name}-{}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    Folder(folder)
}

/// The file's lines as JSON objects, each with its top-level keys in the line's order (the
/// parsed map sorts them; a top-level key's first `"key":` in the line is its place).
fn lines(path: &Path) -> Vec<(serde_json::Map<String, Value>, Vec<String>)> {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|line| match serde_json::from_str(line) {
            Ok(Value::Object(map)) => {
                let mut keys: Vec<String> = map.keys().cloned().collect();
                keys.sort_by_key(|key| line.find(&format!("\"{key}\":")));
                (map, keys)
            }
            other => panic!("not a JSON object: {line} ({other:?})"),
        })
        .collect()
}

/// the saved log's form.
#[test]
fn the_saved_log_is_well_formed() {
    let started = Instant::now();
    let dir = folder("16-t-e1");
    let pdf = dir.join("t-e1.pdf");
    std::fs::write(&pdf, ifpdf_view_document::testing::marked_pdf("TE1")).unwrap();
    let mut bench = Bench::new();
    let (system, source) = ("Some System 12.3", "0123456789ab-dirty");
    (bench.session.timing_mut()).set_program(system.into(), Some(source.into()));
    // One render a call: the test counts the store's hits.
    bench.session.set_strips(1);
    // the ring on, over a disk store, so that its calls log as the ring's.
    let store = ifpdf_view_drawing::TileStore::open(&dir.join("tiles"), TILE_DISK_BYTES)
        .expect("a tile store");
    bench
        .session
        .set_tile_cache(TileCache::new(TILE_CACHE_BYTES, Some(store)));
    bench.session.set_around(ifpdf_view_commands::Around::One);
    // the opening waits for the level, so that its calls log as the level's
    // within the opening's action; those at rest come once it has settled, in none.
    bench
        .session
        .set_prepare(ifpdf_view_commands::Prepare::Open);
    bench.settle("file.open", json!({ "path": pdf.to_str().unwrap() }));
    bench.settle("view.zoom.set", json!({ "scale": 6.0 }));
    bench.settle("view.pan", json!({ "dx": 64.0 }));
    bench.settle("view.page.next", json!({}));
    bench.settle("view.page.previous", json!({}));
    let ink = bench.session.view(bench.window).unwrap().inks().list()[4]
        .name
        .clone();
    bench.settle("ink.visible", json!({ "ink": ink, "on": false }));
    // a ring needs a raster wider than the need's margins; unsmoothed, so cheap.
    bench.settle("view.smoothing.set", json!({ "mode": "off" }));
    bench.settle("view.zoom.set", json!({ "scale": 20.0 }));
    let saved = dir.join("saved.jsonl");
    bench.settle("log.save", json!({ "path": saved.to_str().unwrap() }));
    let ordered = lines(&saved);
    let lines: Vec<_> = ordered.iter().map(|(line, _)| line.clone()).collect();
    assert_eq!(lines[0].get("event"), Some(&json!("log")), "the first line");
    assert_eq!(lines[0]["system_name"], system);
    let given = option_env!("IFPDF_VIEW_COMMIT").filter(|commit| !commit.is_empty());
    assert_eq!(lines[0]["commit"], given.unwrap_or(source));
    let budget = lines[0]["budget"].as_u64().unwrap();
    assert!(budget >= 1);
    let mut last = 0.0;
    // The grants checked: of finished plates calls and finished composite jobs.
    let (mut plates, mut composites) = (0, 0);
    // The calls' `prepared_hits`, renders served from a prepared page.
    let mut prepared = Vec::new();
    for (line, keys) in &ordered {
        let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
        assert_eq!(keys[..2], ["t", "event"], "{line:?}");
        let t = line["t"].as_f64().unwrap();
        assert!(t >= last, "t never decreases: {line:?}");
        last = t;
        let event = line["event"].as_str().unwrap();
        let fields = FIELDS
            .iter()
            .find(|(name, _)| *name == event)
            .unwrap_or_else(|| panic!("a known event: {event}"))
            .1;
        let mut at = 0;
        for key in &keys[2..] {
            let found = fields[at..].iter().position(|field| field == key);
            assert!(
                found.is_some(),
                "{event}: {key} in the log's order: {line:?}"
            );
            at += found.unwrap() + 1;
            assert!(!line[*key].is_null(), "{event}: {key} not null");
        }
        prepared.extend(
            line.get("store")
                .map(|store| store["prepared_hits"].as_u64()),
        );
        let threads = line.get("threads").and_then(Value::as_u64);
        let kind = line.get("kind").and_then(Value::as_str);
        if event == "job.end"
            && line.get("outcome") == Some(&json!("finished"))
            && (kind == Some("composite")
                || (matches!(kind, Some("plates" | "ground")) && line.contains_key("engine_ms")))
        {
            assert!(
                threads.is_some_and(|t| (1..=budget.max(2)).contains(&t))
                    && line.contains_key("threads_busy"),
                "a job's grant: {line:?}"
            );
            plates += usize::from(kind == Some("plates"));
            composites += usize::from(kind == Some("composite"));
        }
    }
    assert!(
        plates > 0 && composites > 0,
        "grants checked: {plates} plates calls, {composites} composite jobs"
    );
    // A call is one render: its difference is 0 or 1, the store's sum passes 1 at the second.
    assert!(
        prepared.iter().all(|hits| matches!(hits, Some(0 | 1)))
            && prepared.iter().filter(|hits| **hits == Some(1)).count() >= 2,
        "the calls' prepared hits: {prepared:?}"
    );
    // a ring call logs its kind `around`; it is in its action's `around_calls`, not in
    // its `calls` (the screen's, the Debug drawer's line 5). a level call
    // logs its kind `prepare` and is in neither.
    let (mut ring, mut level) = (0, 0);
    for end in lines.iter().filter(|l| l["event"] == "action.end") {
        let of = |kinds: &[&str]| {
            lines
                .iter()
                .filter(|l| {
                    l["event"] == "job.end"
                        && l.get("a") == end.get("a")
                        && l.contains_key("engine_ms")
                        && kinds.iter().any(|kind| l["kind"] == *kind)
                })
                .count() as u64
        };
        let screen = lines
            .iter()
            .filter(|l| {
                l["event"] == "job.end"
                    && l.get("a") == end.get("a")
                    && l.contains_key("engine_ms")
                    && l["kind"] != "around"
                    && l["kind"] != "prepare"
            })
            .count() as u64;
        let count = |key: &str| end.get(key).and_then(Value::as_u64).unwrap_or(0);
        assert_eq!(count("calls"), screen, "the screen's: {end:?}");
        assert_eq!(
            count("around_calls"),
            of(&["around"]),
            "the ring's: {end:?}"
        );
        ring += of(&["around"]);
        level += of(&["prepare"]);
    }
    assert!(ring > 0, "a ring call logged");
    assert!(level > 0, "a level call logged");
    for command in [
        "file.open",
        "view.zoom.set",
        "view.pan",
        "view.page.next",
        "ink.visible",
    ] {
        let a = lines
            .iter()
            .find(|l| l["event"] == "action" && l["command"] == command)
            .and_then(|l| l["a"].as_u64())
            .unwrap_or_else(|| panic!("{command}'s action"));
        for event in ["view", "action.end"] {
            assert!(
                lines.iter().any(|l| l["event"] == event && l["a"] == a),
                "{command}: its {event}"
            );
        }
    }
    // An opening's lines know no inks and no layers; the information's end tells them:
    // `marked_pdf` has the four process inks and its Separation, and one optional content group.
    let of = |event: &str| lines.iter().find(|l| l["event"] == event).unwrap();
    let opened = of("document");
    assert!(
        !opened.contains_key("inks") && !opened.contains_key("layers"),
        "{opened:?}"
    );
    assert_eq!(of("view")["kind"], "open");
    assert!(!of("view").contains_key("inks"), "{:?}", of("view"));
    let ended = |kind: &str| {
        (lines.iter())
            .find(|l| l["event"] == "job.end" && l["kind"] == kind)
            .unwrap_or_else(|| panic!("the end of {kind}"))
    };
    let info = ended("info");
    assert_eq!((&info["inks"], &info["layers"]), (&json!(5), &json!(1)));
    let last = lines.iter().rfind(|l| l["event"] == "view").unwrap();
    assert_eq!(
        last["inks"],
        json!([1, 2, 3, 4]),
        "gathered, the spot hidden"
    );
    // The pool's own times, where the result brings none.
    for kind in ["opening", "info", "host"] {
        let end = ended(kind);
        for key in ["start", "queue_ms", "job_ms", "poll_wait_ms"] {
            assert!(end.contains_key(key), "{kind}: {key}: {end:?}");
        }
    }
    eprintln!("t-e1: {:.1} s", started.elapsed().as_secs_f64());
}

/// no personal data in the saved log, the disk logs and a report made without the file.
#[test]
fn the_saved_log_holds_no_personal_data() {
    let marker = "Qz7mk";
    let dir = folder(&format!("16-{marker}-folder"));
    let pdf = dir.join(format!("{marker}-file.pdf"));
    std::fs::write(&pdf, ifpdf_view_document::testing::marked_pdf(marker)).unwrap();
    let out = folder("16-t-p1-out");
    let logs = out.join("logs");
    let mut bench = Bench::new();
    bench.session.set_log_folder(Some(logs.clone()));
    bench.settle("file.open", json!({ "path": pdf.to_str().unwrap() }));
    bench.settle("view.zoom.set", json!({ "scale": 2.0 }));
    bench.settle(
        "ink.visible",
        json!({ "ink": format!("{marker}Ink"), "on": false }),
    );
    // The layer's eye: the layer commands take the layer by its id, `marked_pdf`'s object 7.
    bench.settle("layer.visible", json!({ "layer": "7 0", "on": false }));
    let missing = dir.join(format!("{marker}-missing.pdf"));
    let _ = bench.run("file.open", json!({ "path": missing.to_str().unwrap() }));
    let start = hang::start();
    while bench.session.busy() {
        bench.session.poll(&bench.jobs);
        start.check("the jobs end");
    }
    // The path is in the session's hands: the recent files list it while the log is saved and
    // the report made, then forget it, the clearing's line reaching the disk logs.
    let listed = std::path::absolute(&pdf).unwrap();
    assert_eq!(
        bench.session.recent().files(),
        [listed.to_str().unwrap()],
        "the PDF opened is listed, the missing file not"
    );
    let saved = out.join("saved.jsonl");
    bench.settle("log.save", json!({ "path": saved.to_str().unwrap() }));
    let report = out.join("report.zip");
    bench.settle("log.report", json!({ "path": report.to_str().unwrap() }));
    bench.settle("file.recent.clear", json!({}));
    assert!(bench.session.recent().is_empty());
    sync(&mut bench);
    let (report, _) = unpacked(&report);
    // The saved log, the report's files, then the disk logs: `application.jsonl` and the
    // document's.
    let mut outputs = vec![saved];
    outputs
        .extend(["file-log.jsonl", "session-log.jsonl", "about.txt"].map(|name| report.join(name)));
    let disk = disk_logs(&logs);
    assert!(
        disk.iter().any(|(name, _)| name == "application.jsonl")
            && disk.iter().any(|(name, _)| name != "application.jsonl"),
        "the application's log and the document's: {disk:?}"
    );
    outputs.extend(disk.iter().map(|(name, _)| logs.join(name)));
    let mut forbidden = vec![marker.to_string(), dir.to_string_lossy().into_owned()];
    for name in ["HOME", "USERPROFILE"] {
        if let Some(home) = std::env::var_os(name) {
            forbidden.push(home.to_string_lossy().into_owned());
        }
    }
    for output in &outputs {
        let bytes = std::fs::read_to_string(output).unwrap();
        for text in &forbidden {
            let escaped = serde_json::to_string(text).unwrap();
            let escaped = escaped.trim_matches('"');
            assert!(
                !bytes.contains(text) && !bytes.contains(escaped),
                "{} holds {text}",
                output.display()
            );
        }
    }
    let listed: Vec<_> = std::fs::read_dir(&*dir).unwrap().collect();
    assert_eq!(listed.len(), 1, "the PDF's folder lists the PDF alone");
}

/// the setting "Keep Timing Logs of Files": on in a stored arrangement that does not name
/// it; off, no document's log is begun or grows and the menu's check is off; on again, lines; a
/// stored off holds from the start.
#[test]
fn the_setting_keeps_the_disk_logs() {
    let mut stored: Value = serde_json::from_str(&Arrangement::defaults(&[]).to_json()).unwrap();
    stored.as_object_mut().unwrap().remove("keep_logs");
    let read = Arrangement::from_json(&stored.to_string()).unwrap();
    assert!(read.keep_logs, "an older stored form reads on");

    let dir = folder("16-t-d3");
    let logs = dir.join("logs");
    let (first, second) = (dir.join("first.pdf"), dir.join("second.pdf"));
    std::fs::write(&first, ifpdf_view_document::testing::marked_pdf("TDA")).unwrap();
    std::fs::write(&second, ifpdf_view_document::testing::marked_pdf("TDB")).unwrap();
    let mut bench = Bench::new();
    bench.session.set_log_folder(Some(logs.clone()));
    bench.settle("file.open", json!({ "path": first.to_str().unwrap() }));
    sync(&mut bench);
    let checked = |bench: &Bench| {
        bench
            .registrar
            .registry()
            .checked("log.keep", &bench.session, bench.window)
    };
    assert_eq!(checked(&bench), Some(true));
    let documents = |logs: &Path| -> Vec<(String, u64)> {
        disk_logs(logs)
            .into_iter()
            .filter(|(name, _)| !name.starts_with("application"))
            .collect()
    };
    let begun = documents(&logs);
    assert_eq!(begun.len(), 1, "the first document's log");
    let name = begun[0].0.clone();
    let bytes_of = |listed: &[(String, u64)]| {
        listed
            .iter()
            .find(|(listed, _)| *listed == name)
            .map(|(_, bytes)| *bytes)
    };

    bench.settle("log.keep", json!({ "on": false }));
    assert_eq!(checked(&bench), Some(false), "the menu's check off");
    sync(&mut bench);
    let off = disk_logs(&logs);
    let window = bench.window;
    bench.window = bench.session.open_window();
    bench.settle("file.open", json!({ "path": second.to_str().unwrap() }));
    bench.window = window;
    bench.settle("view.zoom.set", json!({ "scale": 2.0 }));
    sync(&mut bench);
    assert_eq!(
        disk_logs(&logs),
        off,
        "no log begun, none grown with the setting off"
    );

    bench.settle("log.keep", json!({ "on": true }));
    assert_eq!(checked(&bench), Some(true), "the menu's check on");
    bench.settle("view.zoom.set", json!({ "scale": 3.0 }));
    // The writer writes on its own thread: the logs are read until they grow.
    let (before, start) = (bytes_of(&off), hang::start());
    loop {
        sync(&mut bench);
        let after = bytes_of(&disk_logs(&logs));
        if after.unwrap() > before.unwrap() {
            break;
        }
        start.check(format_args!("lines again: {before:?} to {after:?}"));
        bench.session.poll(&bench.jobs);
        std::thread::sleep(Duration::from_millis(5));
    }

    // A stored off, in the order of the application's start: the start arrangement, the log
    // folder, then the window.
    let logs = dir.join("logs-off");
    let mut bench = Bench::new();
    let mut stored_off = Arrangement::defaults(&[]);
    stored_off.keep_logs = false;
    bench.session.set_start_arrangement(stored_off);
    bench.session.set_log_folder(Some(logs.clone()));
    bench.window = bench.session.open_window();
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    bench.settle("file.open", json!({ "path": first.to_str().unwrap() }));
    sync(&mut bench);
    assert_eq!(documents(&logs), [], "no document's log with a stored off");
    assert_eq!(
        checked(&bench),
        Some(false),
        "the menu's check off from the start"
    );
}

/// a file's log begun after the adapter is known names it, its kind, the
/// graphics interface and the renderer in its first line; one begun before has none of them.
#[test]
fn the_log_names_what_draws() {
    let dir = folder("137-t-4-names");
    let logs = dir.join("logs");
    let mut bench = Bench::new();
    bench.session.set_log_folder(Some(logs.clone()));
    let mut seen: Vec<String> = Vec::new();
    for known in [false, true] {
        if known {
            (bench.session.timing_mut()).set_graphics(Graphics {
                adapter: "Some Adapter 5".to_string(),
                kind: "cpu",
                backend: "dx12",
                renderer: "processor",
            });
        }
        let pdf = dir.join(format!("{known}.pdf"));
        let marker = if known { "T4B" } else { "T4A" };
        std::fs::write(&pdf, ifpdf_view_document::testing::marked_pdf(marker)).unwrap();
        bench.settle("file.open", json!({ "path": pdf.to_str().unwrap() }));
        sync(&mut bench);
        let name = disk_logs(&logs)
            .into_iter()
            .map(|(name, _)| name)
            .find(|name| !name.starts_with("application") && !seen.contains(name))
            .expect("the file's log");
        let (head, _) = lines(&logs.join(&name)).swap_remove(0);
        seen.push(name);
        assert_eq!(head["event"], json!("log"));
        let fields = ["adapter", "adapter_kind", "backend", "renderer"].map(|key| head.get(key));
        let named = ["Some Adapter 5", "cpu", "dx12", "processor"].map(|word| json!(word));
        match known {
            true => assert_eq!(fields, named.each_ref().map(Some)),
            false => assert_eq!(fields, [None; 4]),
        }
    }
}




#[test]
fn an_open_log_names_the_new_renderer() {
    let dir = folder("137-p2-row5");
    let logs = dir.join("logs");
    let mut bench = Bench::new();
    bench.session.set_log_folder(Some(logs.clone()));
    (bench.session.timing_mut()).set_graphics(Graphics {
        adapter: "Some Adapter 5".to_string(),
        kind: "cpu",
        backend: "dx12",
        renderer: "window",
    });
    let mut open = |marker: &str| {
        let pdf = dir.join(format!("{marker}.pdf"));
        std::fs::write(&pdf, ifpdf_view_document::testing::marked_pdf(marker)).unwrap();
        bench.settle("file.open", json!({ "path": pdf.to_str().unwrap() }));
        if marker == "R5A" {
            (bench.session.timing_mut()).change_renderer("processor", "SetDIBitsToDevice", Some(8));
        }
        sync(&mut bench);
    };
    // The renderers a log's heads name, and its lines of a change, their keys in order.
    let read = |name: &str| {
        let (mut heads, mut changes) = (Vec::new(), Vec::new());
        for (line, keys) in lines(&logs.join(name)) {
            match line["event"].as_str() {
                Some("log") => heads.push(line["renderer"].as_str().unwrap().to_string()),
                Some("renderer") => {
                    changes.push(keys[2..].iter().map(|k| line[k].clone()).collect())
                }
                _ => {}
            }
        }
        (heads, changes)
    };
    let documents = || -> Vec<String> {
        let names = disk_logs(&logs).into_iter().map(|(name, _)| name);
        names.filter(|name| name != "application.jsonl").collect()
    };
    let change: Vec<Value> = vec![
        json!("processor"),
        json!("window"),
        json!("SetDIBitsToDevice"),
        json!(8),
    ];
    open("R5A");
    let first = documents().swap_remove(0);
    let told = (vec!["window".to_string()], vec![change]);
    assert_eq!(read(&first), told, "the open file's log");
    assert_eq!(read("application.jsonl"), told, "the application's");
    open("R5B");
    let later = documents().into_iter().find(|name| *name != first);
    let head = (vec!["processor".to_string()], Vec::new());
    assert_eq!(read(&later.expect("the second file's log")), head);
}

/// The names in a folder, sorted.
fn listing(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// A report's zip unpacked by the system's own reader into a new folder beside it, `<name>.files`;
/// with it, the entries' names in the zip's order.
fn unpacked(zip: &Path) -> (PathBuf, Vec<String>) {
    let folder = zip.with_extension("files");
    std::fs::create_dir(&folder).unwrap();
    let names = zip_tests::system_list(zip);
    for name in &names {
        std::fs::write(folder.join(name), zip_tests::system_unzip(zip, name)).unwrap();
    }
    (folder, names)
}

/// the report: its entries, `attach`
/// with the file as opened and changed since, the ring's file log with the setting off, two windows
/// apart, a folder at its target refused untouched, its end in the drawer.
#[test]
fn the_report_is_one_zip() {
    use ifpdf_view_commands::{Content, Language, PanelView, TIMING, Text};
    let dir = folder("16-t-b1");
    let logs = dir.join("logs");
    let (first, second) = (dir.join("first.pdf"), dir.join("second.pdf"));
    std::fs::write(&first, ifpdf_view_document::testing::marked_pdf("TBA")).unwrap();
    std::fs::write(&second, ifpdf_view_document::testing::marked_pdf("TBB")).unwrap();
    let mut bench = Bench::new();
    bench.session.set_log_folder(Some(logs.clone()));
    bench.settle("file.open", json!({ "path": first.to_str().unwrap() }));
    let one = bench.window;
    bench.window = bench.session.open_window();
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    let two = bench.window;
    bench.settle("file.open", json!({ "path": second.to_str().unwrap() }));
    bench.settle("view.zoom.set", json!({ "scale": 2.0 }));
    bench.window = one;
    bench.settle("view.zoom.set", json!({ "scale": 3.0 }));
    let hash_of = |bench: &Bench, window: WindowId| {
        let w = i64::try_from(window.0).unwrap();
        let events = bench.session.timing().events();
        let document = events
            .iter()
            .find(|e| e.name == "document" && e.int("w") == Some(w))
            .expect("the window's document line");
        document.text("hash").unwrap().to_string()
    };
    let (own_hash, other_hash) = (hash_of(&bench, one), hash_of(&bench, two));
    let other_w = i64::try_from(two.0).unwrap();
    let report = |bench: &mut Bench, path: &Path, attach: bool| {
        bench.settle(
            "log.report",
            json!({ "path": path.to_str().unwrap(), "attach": attach }),
        );
    };
    let logs_alone = ["about.txt", "file-log.jsonl", "session-log.jsonl"];
    // Without the file: its three texts, no PDF, nothing else left beside it; its name after the
    // drawer's intro.
    let mut beside = listing(&dir);
    beside.push("without.zip".to_string());
    beside.sort();
    report(&mut bench, &dir.join("without.zip"), false);
    assert_eq!(listing(&dir), beside, "the zip alone is new");
    let (without, names) = unpacked(&dir.join("without.zip"));
    assert_eq!(names, logs_alone);
    let content = bench
        .registrar
        .find_panel(TIMING)
        .unwrap()
        .content(&PanelView::new(&bench.session, one));
    let Content::List(items) = &content else {
        panic!("a list: {content:?}")
    };
    let Some(Content::Label(Text::Message { key, args })) = items.get(1) else {
        panic!("a line after the intro: {items:?}")
    };
    let texts = bench.registrar.text_tables();
    assert_eq!(
        texts.get(&Language::ENGLISH, key, args).as_deref(),
        Some("Saved: without.zip"),
        "the drawer's line after the intro"
    );
    // The disk log copied: the document's log on disk begins with the report's file log.
    // The writer writes on its own thread: the files are read until they agree.
    let start = hang::start();
    loop {
        sync(&mut bench);
        let file_log = std::fs::read_to_string(without.join("file-log.jsonl")).unwrap();
        let disk = std::fs::read_to_string(logs.join(format!("{own_hash}.jsonl"))).unwrap();
        if !file_log.is_empty() && disk.starts_with(&file_log) {
            break;
        }
        start.check("the file log is the document's disk log");
        bench.session.poll(&bench.jobs);
        std::thread::sleep(Duration::from_millis(5));
    }
    // Neither file holds an event of the other window or the other document's hash.
    for name in ["file-log.jsonl", "session-log.jsonl"] {
        for (line, _) in lines(&without.join(name)) {
            assert_ne!(line.get("w"), Some(&json!(other_w)), "{name}: {line:?}");
            assert!(
                !serde_json::to_string(&line).unwrap().contains(&other_hash),
                "{name}: {line:?}"
            );
        }
    }

    // With the file: the PDF first and byte-identical, its hash said to match.
    report(&mut bench, &dir.join("with.zip"), true);
    let (with, names) = unpacked(&dir.join("with.zip"));
    assert_eq!(names, [&["document.pdf"], &logs_alone[..]].concat());
    assert_eq!(
        std::fs::read(with.join("document.pdf")).unwrap(),
        std::fs::read(&first).unwrap()
    );
    let about = std::fs::read_to_string(with.join("about.txt")).unwrap();
    assert!(
        about.contains("document.pdf: attached, its SHA-256 matches"),
        "{about}"
    );

    // The setting off: the file log is the ring's events of the windows showing the document.
    bench.settle("log.keep", json!({ "on": false }));
    report(&mut bench, &dir.join("off.zip"), false);
    let (off, _) = unpacked(&dir.join("off.zip"));
    let w = i64::try_from(one.0).unwrap();
    let ring: Vec<String> = bench
        .session
        .timing()
        .events()
        .iter()
        .filter(|e| e.int("w") == Some(w))
        .map(|e| {
            let mut line = String::new();
            e.write(&mut line);
            line
        })
        .collect();
    let read = std::fs::read_to_string(off.join("file-log.jsonl")).unwrap();
    let mut read = read.lines();
    assert!(
        read.next().unwrap().contains("\"event\":\"log\""),
        "the log line"
    );
    let read: Vec<&str> = read.collect();
    assert!(
        read.len() > 1 && read.iter().zip(&ring).all(|(a, b)| *a == b.trim_end()),
        "the ring's events of the document's window: {read:?}"
    );

    // The file changed on the disk since it was opened: the report takes what is there and says so.
    let changed = ifpdf_view_document::testing::marked_pdf("TBC");
    std::fs::write(dir.join("changed.pdf"), &changed).unwrap();
    std::fs::rename(dir.join("changed.pdf"), &first).unwrap();
    report(&mut bench, &dir.join("differs.zip"), true);
    let (differs, _) = unpacked(&dir.join("differs.zip"));
    assert_eq!(
        std::fs::read(differs.join("document.pdf")).unwrap(),
        changed
    );
    let about = std::fs::read_to_string(differs.join("about.txt")).unwrap();
    assert!(
        about.contains("document.pdf: attached, its SHA-256 differs"),
        "{about}"
    );

    // A folder at the target: `report.write`, untouched, and nothing left beside it.
    let taken = dir.join("taken");
    std::fs::create_dir(&taken).unwrap();
    std::fs::write(taken.join("mine.txt"), "mine").unwrap();
    let before = listing(&dir);
    report(&mut bench, &taken, true);
    assert_eq!(
        bench
            .session
            .last_save(one)
            .map(|end| end.as_ref().map_err(|e| e.code)),
        Some(Err("report.write"))
    );
    assert_eq!(listing(&taken), ["mine.txt"]);
    assert_eq!(
        std::fs::read_to_string(taken.join("mine.txt")).unwrap(),
        "mine"
    );
    assert_eq!(listing(&dir), before, "nothing made");
}

/// a save that succeeds takes back the message of the save that failed before it, the
/// refusal of a report before its job too, as Help's item runs it, and no other message.
#[test]
fn the_last_save_wins() {
    let dir = folder("152-last-save");
    let pdf = dir.join("open.pdf");
    std::fs::write(&pdf, ifpdf_view_document::testing::marked_pdf("V152")).unwrap();
    let mut bench = Bench::new();
    let message = |bench: &Bench| {
        let view = bench.session.view(bench.window).expect("the window");
        view.message().map(|error| error.code)
    };
    let save = |bench: &mut Bench, to: &Path| {
        bench.settle("log.save", json!({ "path": to.to_str().unwrap() }));
    };
    let saved = |bench: &Bench, name: &str| {
        let name = Ok(name.to_string());
        assert_eq!(bench.session.last_save(bench.window), Some(&name));
    };

    // A window without a document has no file to attach.
    let refused = bench.run("log.report", json!({ "attach": true }));
    let refused = refused.expect_err("nothing is attached");
    assert_eq!(refused.code, "report.attach");
    for (tag, sentence) in [
        ("en", "Nothing to attach: no document is open."),
        ("ru", "Приложить нечего: документ не открыт."),
    ] {
        let language = ifpdf_view_commands::Language::new(tag);
        let words = bench.registrar.text_tables().error(&language, &refused);
        assert_eq!(words, sentence);
    }
    assert_eq!(message(&bench), Some("report.attach"));
    save(&mut bench, &dir.join("one.jsonl"));
    assert_eq!(message(&bench), None, "after a report refused");
    saved(&bench, "one.jsonl");

    bench.settle("file.open", json!({ "path": pdf.to_str().unwrap() }));
    save(&mut bench, &pdf);
    assert_eq!(message(&bench), Some("save.open"));
    save(&mut bench, &dir.join("two.jsonl"));
    assert_eq!(message(&bench), None, "after a save refused");
    saved(&bench, "two.jsonl");

    save(&mut bench, &pdf);
    let other = ifpdf_view_commands::Error::new("open.path");
    bench.session.refuse(bench.window, other);
    save(&mut bench, &dir.join("three.jsonl"));
    assert_eq!(message(&bench), Some("open.path"), "another's message");
    saved(&bench, "three.jsonl");
}

/// The ordinal of the last action of `command` in `window`.
fn last_action(bench: &Bench, window: WindowId, command: &str) -> i64 {
    let w = i64::try_from(window.0).unwrap();
    bench
        .session
        .timing()
        .events()
        .iter()
        .rev()
        .find(|e| e.name == "action" && e.int("w") == Some(w) && e.text("command") == Some(command))
        .and_then(|e| e.int("a"))
        .unwrap_or_else(|| panic!("an action of {command}"))
}

/// The first event `name` of action `a`, if any.
fn event_of(bench: &Bench, name: &str, a: i64) -> Option<Arc<ifpdf_view_commands::timing::Event>> {
    bench
        .session
        .timing()
        .events()
        .into_iter()
        .find(|e| e.name == name && e.int("a") == Some(a))
}

/// Action `a`'s milestone `name`: its ms and its k.
fn milestone(bench: &Bench, a: i64, name: &str) -> Option<(f64, Option<i64>)> {
    bench
        .session
        .timing()
        .events()
        .into_iter()
        .find(|e| e.name == "milestone" && e.int("a") == Some(a) && e.text("name") == Some(name))
        .map(|e| (e.ms("ms").unwrap_or(f64::NAN), e.int("k")))
}

/// Polls until action `a` ends; its outcome.
fn outcome(bench: &mut Bench, a: i64) -> String {
    let mut start = hang::start();
    loop {
        bench.session.poll(&bench.jobs);
        if let Some(end) = event_of(bench, "action.end", a) {
            return end.text("outcome").unwrap_or_default().to_string();
        }
        start.polled(&bench.session, format_args!("action {a} ends"));
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// with Off an opening's `sharp` is its `screen`, at k 1, and the
/// action ends; a zoom's `screen` is its rough picture and its `sharp`, later, the exact
/// one at k 1. A switch's action is of kind `smoothing` and reaches `sharp` at the new mode's
/// k, and so does a zoom back to a ppi drawn Off before, at its k 4 tiles, not Off's k 1 ones
/// in memory (the full k is kept per ceiling).
#[test]
fn each_mode_reaches_sharp() {
    let dir = folder("21-t-l1");
    let one = dir.join("one.pdf");
    std::fs::write(&one, ifpdf_view_document::testing::marked_pdf("TL1")).unwrap();
    let mut bench = Bench::new();
    let w = bench.window;
    // The grid the switch turns on is the stored one, 4: said here, the default is
    // 2 × 2.
    bench.settle("app.smoothing", json!({ "mode": "4x4" }));
    bench.settle("view.smoothing.set", json!({ "mode": "off" }));
    bench.settle("file.open", json!({ "path": one.to_str().unwrap() }));
    let opening = last_action(&bench, w, "file.open");
    let sharp = milestone(&bench, opening, "sharp").expect("Off reaches sharp");
    assert_eq!(sharp.1, Some(1), "at k 1");
    let screen = milestone(&bench, opening, "screen").expect("screen");
    assert_eq!(sharp.0, screen.0, "sharp is screen");
    assert_eq!(outcome(&mut bench, opening), "done");
    bench.settle("view.zoom.set", json!({ "scale": 4.0 }));
    let zoom = last_action(&bench, w, "view.zoom.set");
    let screen = milestone(&bench, zoom, "screen").expect("the zoom's screen");
    assert_eq!(screen.1, Some(0), "the screen a rough picture");
    let sharp = milestone(&bench, zoom, "sharp").expect("the zoom reaches sharp Off");
    assert_eq!(sharp.1, Some(1), "at k 1 too");
    assert!(sharp.0 > screen.0, "sharp after screen");
    bench.settle("view.zoom.fit", json!({}));

    bench.settle("view.smoothing", json!({}));
    let switch = last_action(&bench, w, "view.smoothing");
    let view = event_of(&bench, "view", switch).expect("the switch's view line");
    assert_eq!(view.text("kind"), Some("smoothing"));
    assert_eq!(view.int("smooth"), Some(4));
    let sharp = milestone(&bench, switch, "sharp").expect("the switch reaches sharp");
    assert_eq!(sharp.1, Some(4), "at the new mode's k");
    assert_eq!(outcome(&mut bench, switch), "done");
    // Back at the ppi drawn Off: the k 1 tiles in memory show first; `sharp` waits for k 4.
    bench.settle("view.zoom.set", json!({ "scale": 4.0 }));
    let zoom = last_action(&bench, w, "view.zoom.set");
    let sharp = milestone(&bench, zoom, "sharp").expect("the zoom reaches sharp");
    assert_eq!(sharp.1, Some(4), "at its own k 4, not Off's k 1");
}

/// `app.piece` in a window zoomed in is an action of kind
/// `piece` whose `view` line has the size, reaching `first`, `screen` and `sharp`; its engine
/// calls are its `plates` jobs' `job.end` lines with `engine_ms`, as many as `action.end`'s
/// `calls`; Auto is `"auto"`.
#[test]
fn a_piece_choice_is_an_action() {
    let dir = folder("21-t-l2");
    let one = dir.join("one.pdf");
    std::fs::write(&one, ifpdf_view_document::testing::marked_pdf("TL2")).unwrap();
    let mut bench = Bench::new();
    let w = bench.window;
    bench.settle("file.open", json!({ "path": one.to_str().unwrap() }));
    bench.settle("view.zoom.set", json!({ "scale": 4.0 }));
    bench.settle("app.piece", json!({ "size": "256" }));
    let a = last_action(&bench, w, "app.piece");
    let view = event_of(&bench, "view", a).expect("its view line");
    assert_eq!(view.text("kind"), Some("piece"));
    assert_eq!(view.int("piece"), Some(256));
    for name in ["first", "screen", "sharp"] {
        assert!(milestone(&bench, a, name).is_some(), "{name}");
    }
    assert_eq!(outcome(&mut bench, a), "done");
    let calls = bench
        .session
        .timing()
        .events()
        .iter()
        .filter(|e| {
            e.name == "job.end"
                && e.int("a") == Some(a)
                && e.text("kind") == Some("plates")
                && e.get("engine_ms").is_some()
        })
        .count();
    let end = event_of(&bench, "action.end", a).expect("its end");
    assert_eq!(end.int("calls"), Some(i64::try_from(calls).unwrap()));
    assert!(calls >= 2, "{calls}");
    bench.settle("app.piece", json!({ "size": "auto" }));
    let a = last_action(&bench, w, "app.piece");
    let view = event_of(&bench, "view", a).expect("its view line");
    assert_eq!(view.text("piece"), Some("auto"));
}
