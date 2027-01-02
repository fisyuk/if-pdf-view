//! The strip over the document that tells of its file, and the one that tells
//! of a profile that is not the file's.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ifpdf_view_commands::{
    Button, FileStatus, HAND, Invocation, Periods, Registrar, ViewExtension,
};
use ifpdf_view_document::testing::{cmyk_profile, fields_for_pdf, pages_pdf, pale_cmyk_profile};
use ifpdf_view_drawing::EngineRender;
use ifpdf_view_extension as wire;
use masonry::core::WidgetTag;
use masonry::kurbo::{Point, Rect, Vec2};
use serde_json::json;

use crate::app::LEAST;
use crate::frame::tests::tooltip;
use crate::frame::{CENTER, NOTICE, OPTIONS, OPTIONS_ROW, PROFILE_NOTICE, ZOOM};
use crate::shell::Input;
use crate::testing::{self, Bench, rect};
use crate::view::Tree;
use crate::widgets::notice::Notice;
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

/// Gives the profile Press by this name as its command runs.
struct Proof(&'static str);

impl wire::Guest for Proof {
    fn declare(&self) -> wire::Declaration {
        let ftl = "proof-name = Proof\ncommand-proof-give = Give\n    .description = Gives.\n";
        wire::Declaration {
            about: wire::About {
                id: "proof".to_string(),
                name: "proof-name".to_string(),
                ..Default::default()
            },
            commands: vec![wire::CommandDecl {
                id: "proof.give".to_string(),
                settings: json!({ "type": "object" }),
                output: json!({ "type": "object" }),
                ..Default::default()
            }],
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: ftl.to_string(),
            }],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        let wire::Request::Run { .. } = request else {
            return Ok(wire::Response::Done);
        };
        let given = Some(wire::ProfileFile {
            name: self.0.to_string(),
            icc: cmyk_profile("Press").into(),
        });
        Ok(wire::Response::Ran {
            output: json!({}),
            effects: vec![wire::Effect::SimulationProfile { given }],
        })
    }
}

/// A window that shows `file`, of RGB and CMYK by the profile called `own`, through the one an
/// extension gave as `given`.
fn proofed(file: &File, size: (u32, u32), own: &str, given: &'static str) -> Bench {
    let own = pale_cmyk_profile(own);
    let field: &[&str] = &["0.2 0.5 0.8 rg", "0.7 0.4 0 0 k"];
    file.write(&fields_for_pdf(Some(&own), &[], &[field]));
    let mut registrar = Registrar::new();
    registrar.add(&ViewExtension).expect("View registers");
    let make = Arc::new(move || Box::new(Proof(given)) as Box<dyn wire::Guest>);
    registrar.guest_module(make).expect("the module registers");
    let render = Arc::new(EngineRender);
    let mut bench = testing::bench_at("ifPDF View", registrar, render, size, 1.0, None);
    bench.open(&file.0);
    bench.run("proof.give", json!({}));
    bench.settle();
    bench
}

/// Of the strips of the file and of the profile the file's goes first; the later press of a double click
/// on its cross does not close the other one, unread, which comes under the pointer; and the button of
/// that one takes the profile back. The page stands where it stood throughout.
#[test]
fn two_strips_take_turns() {
    let file = File::new("turns", 1);
    let mut bench = proofed(&file, (900, 520), "Shop", "Proof");
    let stand = |bench: &Bench| {
        [NOTICE, PROFILE_NOTICE].map(|tag| !bench.harness.get_widget(tag).ctx().is_stashed())
    };
    let place = |bench: &Bench| {
        let view = bench.session().view(bench.window()).expect("the window");
        let center = rect(bench, bench.harness.get_widget(CENTER).id());
        (view.area(), view.origin(), view.ppi(), center)
    };
    // The triangle at the page is seen under either strip.
    let sign_clear = |bench: &Bench, tag: WidgetTag<Notice>| {
        let strip = rect(bench, bench.harness.get_widget(tag).id());
        assert!(!strip.overlaps(triangle(bench, 0)), "{strip:?}");
    };
    let before = place(&bench);
    assert_eq!(stand(&bench), [false, true], "of the profile");
    sign_clear(&bench, PROFILE_NOTICE);
    file.write(BROKEN);
    bench.run("file.reload", json!({}));
    assert_eq!(stand(&bench), [true, false], "of the file first");
    sign_clear(&bench, NOTICE);

    let [_, close] = bench.harness.get_widget(NOTICE).inner().buttons();
    let at = rect(&bench, close).center();
    bench.harness.mouse_move(at);
    for count in [1, 2] {
        testing::press_at(&mut bench.harness, at, Button::Primary, false, count);
        bench.settle();
        assert_eq!(stand(&bench), [false, true], "press {count}");
        assert_eq!(place(&bench), before);
    }
    let notice = bench.harness.get_widget(PROFILE_NOTICE);
    let [own, close] = notice.inner().buttons();
    assert!(rect(&bench, close).contains(at), "under the pointer");

    testing::press(&mut bench, own);
    bench.settle();
    assert_eq!(stand(&bench), [false, false]);
    let session = bench.session();
    assert!(session.simulation_status(bench.window()).is_none());
    assert_eq!(place(&bench), before);
}

/// The triangle at the page in the pane `at`, in the window.
fn triangle(bench: &Bench, at: usize) -> Rect {
    let session = bench.session();
    let document = session.panes(bench.window()).get(at).copied();
    let [sign, _] = session.signs(document.unwrap_or(bench.window()));
    let [left, top, right, bottom] = sign.expect("the triangle").at;
    let surface = rect(bench, bench.state.bodies()[at].surface);
    Rect::new(left, top, right, bottom) + surface.origin().to_vec2()
}

/// In the corner of the area the triangle stands 8 below the last thing over the page's top: the rows of
/// the options bar, the strip, a pane's head, which itself goes down under them; so with nothing there it
/// does not move, in one pane or two. Outside the page's corner it stays unless it is covered there. A
/// press on it below the strip is its own.
#[test]
fn the_triangle_stands_below_what_lies_over_the_page() {
    let file = File::new("triangle", 1);
    for (count, tool) in [(1, HAND), (1, "view.gauge"), (2, HAND), (2, "view.gauge")] {
        let mut bench = proofed(&file, (720, 480), "Shop", "Proof");
        if count == 2 {
            bench.open_tab(&file.0);
            bench.run("proof.give", json!({}));
            bench.run("window.panes", json!({ "count": count }));
        }
        bench.run("tool.pick", json!({ "id": tool }));
        // Past every side of the area, so that the triangle is in its corner.
        for at in 0..count {
            let pane =
                (bench.session().panes(bench.window()).get(at).copied()).unwrap_or(bench.window());
            let settings = json!({ "scale": 6.0 });
            let id = "view.zoom.set".to_string();
            bench.shell.run(pane, Invocation { id, settings });
        }
        bench.settle();
        let stands = |bench: &Bench, strip: bool| {
            let (mut last, rows) = options(bench);
            assert_eq!(rows > 0, tool != HAND, "{count} {tool}: rows over the page");
            if strip {
                let at = rect(bench, bench.harness.get_widget(PROFILE_NOTICE).id());
                assert_eq!(at.y0, last);
                last = at.y1;
            }
            for at in 0..count {
                let panes = bench.harness.get_widget(crate::view::PANES);
                let head = panes.inner().heads().get(at).copied();
                let over = head.map_or(last, |head| {
                    let head = rect(bench, head);
                    assert_eq!(head.y0, last, "{count} {tool}");
                    head.y1
                });
                let place = triangle(bench, at);
                assert_eq!(place.y0 - over, 8.0, "{count} {tool} {strip}: pane {at}");
            }
        };
        stands(&bench, true);
        let window = bench.window();
        if (count, tool) == (1, HAND) {
            let at = triangle(&bench, 0).center();
            bench.harness.mouse_move(at);
            testing::press_at(&mut bench.harness, at, Button::Primary, false, 1);
            bench.settle();
            let drawer = bench.session().open_drawer(window);
            assert_eq!(drawer, Some("view.messages"), "the press is its own");
        }
        bench.shell.input(window, Input::CloseProfile);
        bench.settle();
        stands(&bench, false);
    }

    // Room outside the page's corner: at `above` the area's top, under the strip and free of it.
    for (above, moves) in [(18.0, true), (60.0, false)] {
        let mut bench = proofed(&file, (1280, 480), "Shop", "Proof");
        let window = bench.window();
        let view = bench.session().view(window).expect("the window");
        let [_, high] = view.page_size().expect("a page");
        // The page is in the middle of the area; the triangle, 16 high, ends 6 above it.
        let scale = (view.area().height - 2.0 * (above + 22.0)) / high;
        bench.run("view.zoom.set", json!({ "scale": scale }));
        let under = triangle(&bench, 0);
        bench.shell.input(window, Input::CloseProfile);
        bench.settle();
        let free = triangle(&bench, 0);
        let top = rect(&bench, bench.harness.get_widget(CENTER).id()).y0;
        assert!((free.y0 - top - above).abs() < 1.0, "{free:?}");
        assert_eq!(under != free, moves, "{under:?} {free:?}");
        assert!(under.y0 >= top + OPTIONS, "{under:?}");
    }

    // The strip of a tab that came while another one, with a strip too, was shown.
    let mut bench = proofed(&file, (720, 480), "Shop", "Proof");
    let first = bench.window();
    bench.open_tab(&file.0);
    let second = bench.window();
    bench.shell.session_mut().turn(first);
    bench.settle();
    bench.shell.run(second, Invocation::bare("proof.give"));
    bench.settle();
    bench.shell.session_mut().turn(second);
    bench.settle();
    let strip = rect(&bench, bench.harness.get_widget(PROFILE_NOTICE).id());
    assert!(triangle(&bench, 0).y0 >= strip.y1, "{strip:?}");
}

/// The strip of the profile: wide, in English; in Russian, the longer, with long names and both side
/// columns open.
#[test]
fn pictures_of_the_strip_of_the_profile() {
    let file = File::new("profile-pictures", 1);
    let long = "Offset, coated board, 330 % total";
    let drawer = json!({ "id": "view.document", "open": true });
    for (language, own, given, size) in [
        ("en", "Shop", "Coated board", (1100, 600)),
        ("ru", "Offset, coated paper, 300 % total", long, (1280, 720)),
    ] {
        let mut bench = proofed(&file, size, own, given);
        (bench.shell.session_mut()).set_platform(ifpdf_view_commands::Platform::Linux);
        bench.run("app.language", json!({ "language": language }));
        if language == "ru" {
            bench.run("window.drawer", drawer.clone());
        }
        let name = format!("notice_profile_{language}");
        bench.compare(env!("CARGO_MANIFEST_DIR"), &name);
    }
}
