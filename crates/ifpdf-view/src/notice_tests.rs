//! The strip over the document that tells of its file.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use ifpdf_view_commands::{FileStatus, HAND, Periods};
use ifpdf_view_document::testing::pages_pdf;
use masonry::kurbo::{Point, Rect, Vec2};
use serde_json::json;

use crate::app::LEAST;
use crate::frame::tests::tooltip;
use crate::frame::{CENTER, NOTICE, OPTIONS, OPTIONS_ROW, ZOOM};
use crate::testing::{self, Bench, rect};
use crate::view::Tree;
use crate::widgets::options::Ground;
use crate::{App, Identity};

/// A file of an open document, in a folder of its own.
struct File(PathBuf);

impl File {
    /// `pages` pages of one color, a document of them.
    fn new(name: &str, pages: usize) -> File {
        let process = std::process::id();
        let folder = std::env::temp_dir().join(format!("ifpdf-view-notice-{process}-{name}"));
        std::fs::create_dir_all(&folder).expect("a scratch folder");
        let file = File(folder.join("Label 40x60.pdf"));
        file.save(pages);
        file
    }

    fn save(&self, pages: usize) {
        let page = (
            "<< >>".to_string(),
            b"0.1 0.5 0 0 k 60 60 280 380 re f".to_vec(),
        );
        self.write(&pages_pdf(400.0, 500.0, &vec![page; pages]));
    }

    fn write(&self, bytes: &[u8]) {
        std::fs::write(&self.0, bytes).expect("the file is written");
    }
}

impl Drop for File {
    fn drop(&mut self) {
        if let Some(folder) = self.0.parent() {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

/// A PDF with its end and nothing to open.
const BROKEN: &[u8] = b"%PDF-1.7\nno objects\n%%EOF\n";

/// A window that shows `file`.
fn shows(file: &File, size: (u32, u32)) -> Bench {
    let mut bench = Bench::new(App::new(Identity::view()), size, 1.0);
    bench.open(&file.0);
    bench
}

/// The file is looked at all the time, and at rest at once.
fn look_often(bench: &mut Bench) {
    let quick = Duration::from_millis(5);
    let periods = Periods {
        idle: quick,
        close: quick,
        short: 4 * quick,
        long: 4 * quick,
    };
    bench.shell.session_mut().watch_files(periods);
}

fn until(bench: &mut Bench, what: &str, done: impl Fn(&Bench) -> bool) {
    let start = Instant::now();
    while !done(bench) {
        bench.settle();
        assert!(start.elapsed() < Duration::from_secs(60), "{what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn strip(bench: &Bench) -> Rect {
    rect(bench, bench.harness.get_widget(NOTICE).id())
}

/// Where the last row of the options bar ends, and how many rows lie over the document.
fn options(bench: &Bench) -> (f64, usize) {
    let bar = bench.harness.get_widget(OPTIONS_ROW);
    let rows = bar
        .children()
        .into_iter()
        .filter(|child| child.downcast::<Ground>().is_some() && !child.ctx().is_stashed());
    let rows: Vec<_> = rows.map(|row| rect(bench, row.id()).y1).collect();
    let first = rect(bench, bar.id()).y0 + OPTIONS;
    (rows.iter().copied().fold(first, f64::max), rows.len())
}

/// Presses at `at`, moves by `by` and lets go; how far the page went.
fn pan(bench: &mut Bench, at: Point, by: Vec2) -> [f64; 2] {
    let origin = |bench: &Bench| {
        let view = bench.session().view(bench.window());
        view.expect("the window").origin()
    };
    let before = origin(bench);
    bench.harness.mouse_move(at);
    testing::drag_from(&mut bench.harness, at, by);
    bench.settle();
    let after = origin(bench);
    [after[0] - before[0], after[1] - before[1]]
}

/// Test 15: the strip comes over the document right under the last row of the options bar and moves
/// nothing; a press on it stays with it, one beside it is the page's; its cross takes it away, and no
/// tooltip comes for the cross that is gone.
#[test]
fn the_strip_lies_over_the_document() {
    let file = File::new("over", 2);
    for (tool, over) in [(HAND, false), ("view.gauge", true)] {
        file.save(2);
        let mut bench = shows(&file, (720, 480));
        bench.run("tool.pick", json!({ "id": tool }));
        let area = |bench: &Bench| {
            let view = bench.session().view(bench.window()).expect("the window");
            (view.area(), view.origin(), view.ppi())
        };
        let before = (
            area(&bench),
            rect(&bench, bench.harness.get_widget(CENTER).id()),
        );
        assert!(bench.harness.get_widget(NOTICE).ctx().is_stashed());

        file.write(BROKEN);
        bench.run("file.reload", json!({}));
        assert!(!bench.harness.get_widget(NOTICE).ctx().is_stashed());
        let after = (
            area(&bench),
            rect(&bench, bench.harness.get_widget(CENTER).id()),
        );
        assert_eq!(after, before, "nothing moved");
        let (bottom, rows) = options(&bench);
        assert_eq!(rows > 0, over, "{tool}: rows over the document");
        let (at, center) = (strip(&bench), after.1);
        assert_eq!((at.y0, at.height()), (bottom, OPTIONS), "{tool}");
        assert_eq!((at.x0, at.x1), (center.x0, center.x1), "{tool}");
        let [button, close] = bench.harness.get_widget(NOTICE).inner().buttons();
        for part in [button, close] {
            assert!(at.contains_rect(rect(&bench, part)), "{tool}: whole");
        }

        if tool == HAND {
            bench.run("view.zoom.set", json!({ "scale": 3.0 }));
            let by = Vec2::new(-20.0, -30.0);
            let text = Point::new(at.x0 + 40.0, at.center().y);
            assert_eq!(pan(&mut bench, text, by), [0.0, 0.0]);
            let beside = Point::new(text.x, at.y1 + 4.0);
            assert_ne!(pan(&mut bench, beside, by), [0.0, 0.0]);
        }
        // The toolkit counts the rest from a move inside the widget, not from the one onto it.
        let cross = rect(&bench, close).center();
        for left in [4.0, 0.0] {
            (bench.harness).mouse_move(cross - Vec2::new(left, 0.0));
        }
        testing::press(&mut bench, close);
        bench.settle();
        assert!(bench.harness.get_widget(NOTICE).ctx().is_stashed());
        assert_eq!(bench.session().file_strip(bench.window()), None);
        bench.harness.advance_time(Duration::from_millis(600));
        assert_eq!(tooltip(&mut bench, close), None);
    }
}

/// Test 11: a field with the focus and nothing typed does not hold a new version back, a text half
/// typed does, until its window loses the system's focus; the text stays in its field.
#[test]
fn a_text_half_typed_holds_a_version_back() {
    let file = File::new("typed", 1);
    let mut bench = shows(&file, (800, 520));
    look_often(&mut bench);
    bench.run("app.changed", json!({ "do": "reload" }));
    let window = bench.window();
    bench.go_to(window);
    let pages = |bench: &Bench| {
        let view = bench.session().view(bench.window()).expect("the window");
        view.pages()
    };
    let field = bench.harness.get_widget(ZOOM);
    let field = field.inner().text_area().expect("the field's text");
    assert!(bench.harness.focus_text(field));
    bench.settle();
    file.save(2);
    until(&mut bench, "it comes to a focused field", |bench| {
        pages(bench) == 2
    });

    assert!(bench.harness.focus_text(field));
    bench.harness.keyboard_type_chars("5");
    let typing = |bench: &Bench| bench.harness.get_widget(ZOOM).inner().typing();
    assert!(typing(&bench));
    // The session hears of the hands in a round of the window; until then the new version would come.
    bench.settle();
    file.save(3);
    until(&mut bench, "the change is told", |bench| {
        bench.session().file_status(window) == Some(FileStatus::Changed)
    });
    for _ in 0..20 {
        bench.settle();
    }
    assert_eq!(pages(&bench), 2);
    bench.shell.focus_lost(window);
    until(&mut bench, "it comes to a window left", |bench| {
        pages(bench) == 3
    });
    assert!(typing(&bench), "the text stays");
}

/// The strip in both languages: of a changed file and of a version that does not open, over a page with
/// the tool's options; and in the narrowest window, its text cut and its buttons whole.
#[test]
fn pictures_of_the_strip() {
    let file = File::new("pictures", 1);
    let least = (LEAST.width as u32, LEAST.height as u32);
    for language in ["en", "ru"] {
        for (name, size) in [("wide", (1000, 600)), ("narrow", least)] {
            file.save(1);
            let mut bench = shows(&file, size);
            (bench.shell.session_mut()).set_platform(ifpdf_view_commands::Platform::Linux);
            bench.run("app.language", json!({ "language": language }));
            bench.run("tool.pick", json!({ "id": "view.gauge" }));
            look_often(&mut bench);
            let window = bench.window();
            bench.go_to(window);
            file.save(2);
            until(&mut bench, "the change is told", |bench| {
                bench.session().file_status(window) == Some(FileStatus::Changed)
            });
            let changed = format!("notice_changed_{name}_{language}");
            bench.compare(env!("CARGO_MANIFEST_DIR"), &changed);
            file.write(BROKEN);
            bench.run("file.reload", json!({}));
            let name = format!("notice_failed_{name}_{language}");
            bench.compare(env!("CARGO_MANIFEST_DIR"), &name);
        }
        let mut bench = Bench::new(App::new(Identity::view()), (640, 400), 1.0);
        bench.run("app.language", json!({ "language": language }));
        bench.run("app.settings", json!({ "tab": "view" }));
        bench.ran();
        let mut settings = bench.settings().expect("it is open");
        let name = format!("notice_settings_{language}");
        settings.compare(env!("CARGO_MANIFEST_DIR"), &name);
    }
}
