//! A save never replaces a file that is open in View: the three commands that write to a
//! path of the caller's. And a page shows the same with every built-in extension off.

use std::path::{Path, PathBuf};

use serde_json::json;

const WRITERS: [&str; 3] = ["report.save", "log.save", "log.report"];

/// A session with View's commands, a pool and one window.
struct Bench {
    session: crate::Session,
    registrar: crate::Registrar,
    jobs: crate::jobs::Jobs,
    window: crate::WindowId,
}

impl Bench {
    fn new() -> Bench {
        let mut registrar = crate::Registrar::new();
        registrar
            .add(&crate::ViewExtension)
            .expect("View's extension registers");
        let mut session =
            crate::Session::new(std::sync::Arc::new(ifpdf_view_drawing::EngineRender));
        let window = session.open_window();
        session.set_area(window, 200.0, 150.0, 1.0);
        Bench {
            session,
            registrar,
            jobs: crate::jobs::Jobs::new(2, None),
            window,
        }
    }

    fn run(
        &mut self,
        id: &str,
        settings: serde_json::Value,
    ) -> Result<serde_json::Value, crate::Error> {
        let mut cx = crate::RunContext::new(&mut self.session, Some(self.window), &self.jobs);
        self.registrar.registry().run_json(&mut cx, id, settings)
    }

    fn open(&mut self, path: &std::path::Path) {
        self.run(
            "file.open",
            serde_json::json!({ "path": path.to_str().unwrap() }),
        )
        .expect("file.open runs");
        self.settle();
    }

    /// Until no job runs and no file waits for its PDF, as the shell does.
    fn settle(&mut self) {
        loop {
            self.session.settle(&self.jobs);
            let mut cx = crate::RunContext::new(&mut self.session, None, &self.jobs);
            if !self.registrar.registry().run_asked(&mut cx) {
                break;
            }
        }
    }

    /// Switches an extension as the Extensions tab does: what the windows are asked for.
    fn switch(&mut self, id: &str, on: bool) -> Vec<crate::session::WindowRequest> {
        let mut cx = crate::RunContext::new(&mut self.session, Some(self.window), &self.jobs);
        let settings = json!({ "id": id, "on": on });
        (self
            .registrar
            .registry()
            .run_json(&mut cx, "app.extension", settings))
        .expect("app.extension runs");
        cx.take_requests()
    }
}

/// A folder of the test's files, removed when dropped. Each folder is its own, even under one
/// name: tests run in parallel in one process, and a shared folder removed by one test's drop
/// takes the files another test still reads.
struct Folder(std::path::PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("ifpdf-view-{name}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&path).expect("the folder is made");
        Folder(path)
    }

    fn file(&self, name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).expect("the file is written");
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A bench that each of [`WRITERS`] can write from: `label.pdf` of `folder` open, and a report
/// begun.
fn bench(folder: &Folder) -> Bench {
    let pdf = folder.file("label.pdf", &ifpdf_view_document::testing::info_pdf());
    let mut bench = Bench::new();
    (bench.registrar.give_points(&mut bench.session)).expect("the points");
    bench.open(&pdf);
    (bench.run("help.report", json!({}))).expect("help.report runs");
    bench
}

/// Runs a writer to `target` and waits for its end: its error, from the answer or, of a job, from
/// where the command tells it.
fn save(bench: &mut Bench, id: &str, target: &Path) -> Option<crate::Error> {
    let settings = json!({ "path": target.to_str().unwrap() });
    if let Err(error) = bench.run(id, settings) {
        return Some(error);
    }
    let start = crate::hang_tests::start();
    bench.settle();
    while bench.session.saving() {
        start.check("the save ends");
        bench.session.poll(&bench.jobs);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    match (id, &bench.session.report_draft().saved) {
        ("report.save", Some(Err(error))) => Some(error.clone()),
        ("report.save", _) => None,
        _ => {
            let view = bench.session.view(bench.window).expect("a view");
            view.message().cloned()
        }
    }
}

/// What a folder holds, by name.
fn listed(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).expect("the folder");
    let mut names: Vec<PathBuf> = entries.map(|e| e.expect("an entry").path()).collect();
    names.sort();
    names
}

/// Every writer refuses `target`, the open file `open` by some spelling, tells its name alone, and
/// leaves its bytes and the folder as they were.
fn refused(folder: &Folder, bench: impl Fn() -> Bench, target: &Path, open: &str) {
    for id in WRITERS {
        let mut bench = bench();
        let before = (std::fs::read(target).expect("it reads"), listed(&folder.0));
        let error = save(&mut bench, id, target);
        let expected = crate::Error::new("save.open").arg("name", open);
        assert_eq!(error, Some(expected), "{id} to {}", target.display());
        let after = (std::fs::read(target).expect("it reads"), listed(&folder.0));
        assert!(before == after, "{id} to {}", target.display());
    }
}

/// The target is the open PDF, by its path and through `..`. Catches a save that replaces it, or
/// that leaves its temporary file beside it, and a comparison by spelling.
#[test]
fn a_save_over_the_open_pdf_is_refused() {
    let folder = Folder::new("save-open");
    std::fs::create_dir(folder.0.join("sub")).expect("a folder");
    for target in ["label.pdf", "sub/../label.pdf"] {
        let target = folder.0.join(target);
        refused(&folder, || bench(&folder), &target, "label.pdf");
    }
}

/// The target is a hard link or a symbolic link to the open PDF. Catches a comparison of the
/// paths, canonical or not.
#[cfg(unix)]
#[test]
fn a_save_over_a_link_to_the_open_pdf_is_refused() {
    let folder = Folder::new("save-link");
    let pdf = folder.file("label.pdf", b"");
    let (hard, symbolic) = (folder.0.join("hard.out"), folder.0.join("symbolic.out"));
    std::fs::hard_link(&pdf, &hard).expect("a hard link");
    std::os::unix::fs::symlink(&pdf, &symbolic).expect("a symbolic link");
    for target in [hard, symbolic] {
        refused(&folder, || bench(&folder), &target, "label.pdf");
    }
}

/// The target is the PDF of another window, opened by its path or by a handle a host program made,
/// or still on its way in by one. Catches a guard that knows the window's own PDF alone, or only
/// what this session opened by a path.
#[test]
fn a_save_over_another_open_file_is_refused() {
    let folder = Folder::new("save-other");
    let other = folder.file("other.pdf", &ifpdf_view_document::testing::info_pdf());
    let with_other = |by_handle: bool, opened: bool| {
        let mut bench = bench(&folder);
        let own = bench.window;
        bench.window = bench.session.open_window();
        bench.session.set_area(bench.window, 200.0, 150.0, 1.0);
        if by_handle {
            let handle = bench.session.disk().handle(&other).expect("a handle");
            let settings = json!({ "handle": handle.as_str() });
            (bench.run("file.open", settings)).expect("file.open runs");
            if opened {
                bench.settle();
            }
        } else {
            bench.open(&other);
        }
        let view = bench.session.view(bench.window).expect("a view");
        assert_eq!(view.name.as_deref(), opened.then_some("other.pdf"));
        bench.window = own;
        bench
    };
    for (by_handle, opened) in [(false, true), (true, true), (true, false)] {
        let bench = || with_other(by_handle, opened);
        refused(&folder, bench, &other, "other.pdf");
    }
}

/// The target is the curve of Simulate Flexo. Catches a guard that knows the documents alone. The
/// files an extension holds are those of `tests/attendant.rs`.
#[test]
fn a_save_over_a_file_read_with_another_is_refused() {
    let folder = Folder::new("save-with");
    let curve = folder.file("press.csv", &ifpdf_view_document::testing::made_csv());
    let held = || {
        let mut bench = bench(&folder);
        (bench.run("flexo.curve", json!({ "path": curve }))).expect("flexo.curve runs");
        bench.settle();
        assert!(bench.session.curve_reading().is_none());
        bench
    };
    refused(&folder, held, &curve, "press.csv");
}

/// A file that is not open is replaced and a new name written. Catches a guard that refuses every
/// file there is.
#[test]
fn a_save_over_a_file_not_open_is_written() {
    let folder = Folder::new("save-free");
    let mut bench = bench(&folder);
    for id in WRITERS {
        let (kept, new) = (folder.file("kept.out", b"old"), folder.0.join("new.out"));
        for target in [&kept, &new] {
            assert_eq!(save(&mut bench, id, target), None, "{id}");
            let bytes = std::fs::read(target).expect("it is written");
            assert!(!bytes.is_empty() && bytes != b"old", "{id}");
        }
        std::fs::remove_file(&new).expect("the new file");
    }
}

/// A save makes a temporary file of its own and leaves none: files that stand at the names a save
/// once wrote to keep their bytes, and one that fails (a folder stands at its target) leaves the
/// folder as it was. Catches a temporary file of a constant name, and one left behind.
#[test]
fn a_save_touches_no_file_but_its_target() {
    let folder = Folder::new("save-beside");
    let codes = ["report.write", "log.write", "report.write"];
    for (id, code) in WRITERS.into_iter().zip(codes) {
        let mut bench = bench(&folder);
        let target = folder.0.join(format!("{id}.out"));
        let beside = [".part", ".partial"].map(|end| {
            let name = format!("{id}.out{end}");
            folder.file(&name, name.as_bytes())
        });
        let mut expected = listed(&folder.0);
        expected.push(target.clone());
        expected.sort();
        assert_eq!(save(&mut bench, id, &target), None, "{id}");
        assert_eq!(listed(&folder.0), expected, "{id}");
        for path in beside {
            let name = path.file_name().expect("a name").to_str().expect("text");
            assert_eq!(std::fs::read(&path).expect("it reads"), name.as_bytes());
        }

        let taken = folder.0.join(format!("{id}.folder"));
        std::fs::create_dir(&taken).expect("a folder");
        let before = listed(&folder.0);
        let error = save(&mut bench, id, &taken).map(|error| error.code);
        assert_eq!(error, Some(code), "{id}");
        assert_eq!(listed(&folder.0), before, "{id}");
    }
}

/// A report whose file fills the zip's limit alone, so that the other entries pass it, is refused by
/// that reason before anything is made: its target's folder does not exist, which a file made first
/// would tell. Catches a file compared alone, and a limit met only while writing.
#[test]
fn a_report_too_large_is_refused_first() {
    let folder = Folder::new("save-large");
    let bench = bench(&folder);
    let limit = std::fs::metadata(folder.0.join("label.pdf")).expect("the file");
    let job = (bench.session.report_job(Some(bench.window), true)).expect("the report");
    let nowhere = folder.0.join("nowhere").join("report.zip");
    let open = bench.session.open_files();
    let stop = crate::jobs::JobStop::new();
    let answer = crate::timing::write_report(&job, &open, &nowhere, limit.len(), &stop);
    let refused = crate::Error::new("report.write").arg("reason", "TooLarge");
    assert_eq!(answer, Err(refused));
}

/// A save that fails in the middle of its stream (an entry that passes the zip's limit, its header
/// already written) leaves the folder as it was. Catches a temporary file left behind by an error
/// before the rename, and a streamed entry that is not held to the limit.
#[test]
fn a_save_that_fails_midway_leaves_no_file() {
    use crate::problem::zip::{Zip, ZipError};
    let folder = Folder::new("save-midway");
    let bench = bench(&folder);
    let before = listed(&folder.0);
    let failed = crate::Error::new("report.write").arg("reason", "TooLarge");
    let answer = crate::session::open_files::write_streamed(
        &bench.session.open_files(),
        &folder.0.join("report.zip"),
        "report.write",
        &crate::jobs::JobStop::new(),
        |out| {
            let mut zip = Zip::over(out, 200, std::time::UNIX_EPOCH);
            let added = zip.add_stored("document.pdf", &mut &[7; 4096][..], |_| {});
            assert_eq!(added, Err(ZipError::TooLarge));
            Err(failed.clone())
        },
    );
    assert_eq!(answer, Err(failed));
    assert_eq!(listed(&folder.0), before);
}

/// a save stopped between two pieces, and one stopped once all is written, leave the file
/// that was there and nothing beside it. Catches a stop not looked at, and a half file renamed.
#[test]
fn a_stopped_save_leaves_the_old_file() {
    use std::io::Write as _;
    let folder = Folder::new("save-stopped");
    let bench = bench(&folder);
    let target = folder.file("log.jsonl", b"the old one");
    let before = listed(&folder.0);
    for between in [true, false] {
        let stop = crate::jobs::JobStop::new();
        let answer = crate::session::open_files::write_streamed(
            &bench.session.open_files(),
            &target,
            "log.write",
            &stop,
            |out| {
                let long = vec![7; 3 << 20];
                let first = out.write(&long).expect("the first piece");
                assert!(first <= 1 << 20, "one piece at most");
                stop.stop();
                assert!(
                    !between || out.write(&long).is_err(),
                    "no piece after the stop"
                );
                Ok(())
            },
        );
        assert_eq!(answer, Err(crate::Error::new("job.stopped")));
        assert_eq!(listed(&folder.0), before);
        assert_eq!(std::fs::read(&target).expect("the target"), b"the old one");
    }
}

/// A save's answer, and the files of its folder after it, by name, with their bytes.
type Saved = (Result<(), crate::Error>, Vec<(String, Vec<u8>)>);

/// A step of a save that syncs its new file.
type Sync = fn(&std::fs::File) -> std::io::Result<bool>;

/// A save over `old` on a disk of the test's.
fn saved_on(of: &str, sync: Sync, rename: fn(&Path, &Path) -> std::io::Result<()>) -> Saved {
    use std::io::Write as _;
    let folder = Folder::new(of);
    let open = Bench::new().session.open_files();
    let target = folder.file("log.jsonl", b"old");
    let disk = crate::session::open_files::Disk { sync, rename };
    let stop = crate::jobs::JobStop::new();
    let write = |out: &mut crate::session::open_files::Pieces<'_>| {
        out.write_all(b"new").expect("the bytes are written");
        Ok(())
    };
    let answer =
        crate::session::open_files::write_on(&disk, &open, &target, "log.write", &stop, write);
    let left = listed(&folder.0).into_iter().map(|path| {
        let name = path.file_name().expect("a name").to_string_lossy();
        (name.into_owned(), std::fs::read(&path).expect("it reads"))
    });
    (answer, left.collect())
}

/// a sync that fails is the save's error, and the old file stays alone; one the file
/// system does not know is none. Catches a rename of bytes that
/// did not arrive, and a network folder nothing can be saved to.
#[test]
fn a_save_that_does_not_sync_leaves_the_old_file() {
    use std::io::ErrorKind;
    let rename = |from: &Path, to: &Path| std::fs::rename(from, to);
    let kept = |bytes: &[u8]| vec![("log.jsonl".to_string(), bytes.to_vec())];
    let error = crate::Error::new("log.write").arg("reason", "StorageFull");
    let lost = (Err(error), kept(b"old"));
    let saved = (Ok(()), kept(b"new"));
    let full: Sync = |_| Err(ErrorKind::StorageFull.into());
    let unknown: Sync = |_| Ok(false);
    for (case, sync, expected) in [("full", full, &lost), ("not known", unknown, &saved)] {
        assert_eq!(&saved_on("save-sync", sync, rename), expected, "{case}");
    }
}

/// a rename that fails with the old file there leaves it alone. Catches a new file kept
/// beside a file that lost nothing.
#[test]
fn a_rename_refused_leaves_the_old_file() {
    use std::io::ErrorKind;
    let refused = |_: &Path, _: &Path| Err(ErrorKind::PermissionDenied.into());
    let (answer, left) = saved_on("save-refused", |_| Ok(true), refused);
    let error = crate::Error::new("log.write").arg("reason", "PermissionDenied");
    assert_eq!(answer, Err(error));
    assert_eq!(left, [("log.jsonl".to_string(), b"old".to_vec())]);
}

/// a rename that took the old file away and then failed leaves the new one whole, and the
/// message names it in both languages. Catches the person's only copy removed.
#[test]
fn a_rename_that_lost_the_old_file_keeps_the_new_one() {
    use std::io::ErrorKind;
    let halfway = |_: &Path, to: &Path| {
        std::fs::remove_file(to)?;
        Err(ErrorKind::TimedOut.into())
    };
    let (answer, left) = saved_on("save-halfway", |_| Ok(true), halfway);
    let [(file, bytes)] = &left[..] else {
        panic!("one file: {left:?}");
    };
    assert_eq!(bytes, b"new");
    let error = answer.expect_err("the save failed");
    let tables = [
        (crate::Language::ENGLISH, crate::ENGLISH_TEXTS),
        (crate::Language::RUSSIAN, crate::RUSSIAN_TEXTS),
    ];
    for (language, table) in tables {
        let mut texts = crate::Texts::new();
        texts.add("view", &language, table).expect("the texts");
        for code in ["log.write", "keys.write", "report.write"] {
            let error = crate::Error {
                code,
                ..error.clone()
            };
            let told = texts.error(&language, &error);
            assert!(told.contains(file.as_str()), "{told}");
            assert!(told.contains("log.jsonl"), "{told}");
        }
    }
}

/// at the program's end a save that ends in time is not told to stop; one that ends only
/// when told is told and waited for. Catches an end that stops the saves at once: a log-out right
/// after Save Zip… would lose the zip.
#[test]
fn the_end_waits_then_stops_the_saves() {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};
    let jobs = crate::jobs::Jobs::new(2, None);
    let (told, hears) = mpsc::channel();
    let saves = [Some(Duration::from_millis(50)), None].map(|ends| {
        let told = told.clone();
        jobs.spawn(crate::jobs::Job::new(move |stop| {
            let start = Instant::now();
            while !stop.is_stopped() && ends.is_none_or(|ends| start.elapsed() < ends) {
                std::thread::sleep(Duration::from_millis(1));
            }
            let _ = told.send((ends.is_some(), stop.is_stopped()));
            Ok(Box::new(()))
        }))
    });
    let deadline = Instant::now() + Duration::from_millis(700);
    crate::jobs::finish(saves.into(), deadline);
    let ends: Vec<(bool, bool)> = hears.try_iter().collect();
    assert_eq!(ends, [(true, false), (false, true)]);
}

/// with every built-in extension off each page of a file shows
/// as with all on. Catches a picture that needs a built-in extension.
#[test]
fn everything_off_shows_the_page() {
    let folder = Folder::new("all-off");
    let page = |content: &str| ("<< >>".to_string(), content.as_bytes().to_vec());
    let pages = [
        page("0 1 1 0 k 20 20 60 40 re f"),
        page("1 0 0 0.2 k 50 70 m 120 70 l 85 120 l f"),
    ];
    let pdf = ifpdf_view_document::testing::pages_pdf(200.0, 150.0, &pages);
    let pdf = folder.file("two.pdf", &pdf);
    let shown = |on: bool| {
        let mut bench = Bench::new();
        (bench.registrar.give_points(&mut bench.session)).expect("the points");
        for extension in crate::BUILT_IN.iter().filter(|_| !on) {
            assert_eq!(bench.switch(extension.id, false), []);
        }
        let picture = |bench: &Bench| {
            let view = bench.session.view(bench.window).expect("a view");
            let shown = view.shown().expect("a picture");
            ((shown.page, shown.ppi, shown.region), shown.rgba.to_vec())
        };
        bench.open(&pdf);
        let first = picture(&bench);
        (bench.run("view.page.go", json!({ "page": 2 }))).expect("view.page.go runs");
        bench.settle();
        [first, picture(&bench)]
    };
    let (on, off) = (shown(true), shown(false));
    for (page, (on, off)) in on.iter().zip(&off).enumerate() {
        assert_eq!((on.0.0, on.0), (page + 1, off.0), "its place");
        assert!(on.1 == off.1, "the picture of page {}", page + 1);
    }
    assert!(on[0].1 != on[1].1, "something is drawn on each");
}
