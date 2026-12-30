//! the comments of a file beside a PDF through a session, from the disk to
//! `comments.list`, with the looks at the files on, and what the log of it says. The test has a
//! process of its own, for the log is the process's.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use ifpdf_view_commands::jobs::Jobs;
use ifpdf_view_commands::{Registrar, RunContext, Session, ViewExtension, WindowId};
use ifpdf_view_document::testing::{ReviewForm, ReviewRow, review};
use ifpdf_view_drawing::EngineRender;
use ifpdf_view_host::watch::Periods;
use serde_json::{Value, json};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};

/// Ends a real hang, no measure of speed.
const HANG: Duration = Duration::from_secs(15 * 60);

/// All that is written to the log, of every thread.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<String>>);

struct Line<'a>(&'a mut String);

impl Visit for Line<'_> {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let _ = write!(self.0, " {field}={value:?}");
    }
}

impl tracing::Subscriber for Log {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, span: &Attributes<'_>) -> Id {
        span.record(&mut Line(&mut self.0.lock().expect("the log")));
        Id::from_u64(1)
    }
    fn record(&self, _: &Id, values: &Record<'_>) {
        values.record(&mut Line(&mut self.0.lock().expect("the log")));
    }
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        let mut log = self.0.lock().expect("the log");
        event.record(&mut Line(&mut log));
        log.push('\n');
    }
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let name = format!("ifpdf-view-{name}-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).expect("a folder");
        Folder(path)
    }

    /// Writes the file `name`, `time` seconds on.
    fn save(&self, name: &str, bytes: &[u8], time: u64) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).expect("the file is written");
        let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + time);
        let file = std::fs::File::options().write(true).open(&path);
        file.and_then(|file| file.set_modified(time))
            .expect("its time is set");
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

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

    fn run(&mut self, id: &str, settings: Value) -> Value {
        let mut cx = RunContext::new(&mut self.session, Some(self.window), &self.jobs);
        let ran = self.registrar.registry().run_json(&mut cx, id, settings);
        ran.unwrap_or_else(|error| panic!("{id}: {error}"))
    }

    fn open(&mut self, path: &Path) {
        self.run(
            "file.open",
            json!({ "path": path.to_str().expect("a path") }),
        );
        self.session.settle(&self.jobs);
    }

    /// The comments listed: the file of each and its text.
    fn listed(&mut self) -> Vec<(Option<String>, String)> {
        let list = self.run("comments.list", json!({}));
        let text = |value: &Value| value.as_str().map(str::to_string);
        let comments = list["comments"].as_array().expect("a list").iter();
        comments
            .map(|comment| {
                let words = text(&comment["text"]).unwrap_or_default();
                (text(&comment["file"]), words)
            })
            .collect()
    }

    /// Polls until `done`.
    fn until(&mut self, what: &str, done: impl Fn(&mut Bench) -> bool) {
        let start = Instant::now();
        loop {
            self.session.poll(&self.jobs);
            if done(self) {
                return;
            }
            assert!(start.elapsed() < HANG, "{what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[test]
fn a_review_beside_the_file_is_listed_and_followed() {
    let log = Log::default();
    tracing::subscriber::set_global_default(log.clone()).expect("the only one");
    let folder = Folder::new("comments-beside");
    let rows = |text: &str| [ReviewRow::new("Text", text, "Quilliam", text)];
    let made = |form, text: &str| review(form, &rows(text), None);
    let xfdf = |text: &str| made(ReviewForm::Xfdf, text);
    let own = |text: &str| (None, text.to_string());
    let file = |text: &str| (Some("zebra.xfdf".to_string()), text.to_string());

    let pdf = folder.save("zebra.pdf", &made(ReviewForm::Pdf, "wordown"), 0);
    folder.save("zebra.xfdf", &xfdf("wordaaa"), 0);
    let mut bench = Bench::new();
    bench.open(&pdf);
    assert_eq!(bench.listed(), [own("wordown"), file("wordaaa")]);

    // Replaced under the old length and time, only a reload by hand brings it.
    let document = bench
        .session
        .view(bench.window)
        .and_then(|view| view.document());
    folder.save("zebra.xfdf", &xfdf("wordbbb"), 0);
    bench.session.settle(&bench.jobs);
    assert_eq!(bench.listed(), [own("wordown"), file("wordaaa")]);
    bench.run("file.reload", json!({}));
    bench.session.settle(&bench.jobs);
    assert_eq!(bench.listed(), [own("wordown"), file("wordbbb")]);

    let quick = Duration::from_millis(2);
    bench.session.watch_files(Periods {
        idle: quick,
        close: quick,
        short: quick,
        long: quick,
    });
    folder.save("zebra.xfdf", &xfdf("wordccc"), 10);
    let new = [own("wordown"), file("wordccc")];
    bench.until("the new file beside", |bench| bench.listed() == new);
    let still = bench
        .session
        .view(bench.window)
        .and_then(|view| view.document());
    assert_eq!(still, document, "the document stays");

    folder.save("zebra.pdf", &made(ReviewForm::Pdf, "wordnew"), 10);
    bench.run("file.reload", json!({}));
    let new = [own("wordnew"), file("wordccc")];
    bench.until("the reload", |bench| bench.listed() == new);

    // A file cut short gives what stands before the break, and says so.
    let whole = xfdf("wordddd");
    let half = whole.len() / 2;
    folder.save("zebra.xfdf", &whole[..half], 20);
    bench.until("the damaged file", |bench| {
        bench.run("comments.list", json!({}))["files"][0]["reason"] == "damaged"
    });
    let first = bench.listed().into_iter().next();
    assert_eq!(first, Some(own("wordnew")));
    assert!(
        bench
            .session
            .view(bench.window)
            .is_some_and(|view| view.document().is_some())
    );

    drop(bench);
    let log = log.0.lock().expect("the log");
    assert!(log.contains("the comments of a file beside the PDF are read"));
    for secret in ["zebra.xfdf", "Quilliam", "word"] {
        let line = log.lines().find(|line| line.contains(secret));
        assert_eq!(line, None, "{secret}");
    }
}
