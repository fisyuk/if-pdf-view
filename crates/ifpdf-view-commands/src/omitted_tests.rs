






use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ifpdf_host::Cancel;
use ifpdf_view_document::Document;
use ifpdf_view_drawing::{
    Composite, DrawError, EngineRender, Kind, NOT_DRAWN_YET_CODE, Omission, OwnColor, PageNote,
    PageNotes, PlatesRequest, ROUGH_K, Region, Render, Repair, ShownInks, Tile, WideColor,
    testing as drawn,
};
use serde_json::{Value, json};

use ifpdf_view_extension::{self as wire, Level};

use super::super::places::{page_rect, step};
use super::super::{InfoState, Kind as Job, Session, WindowId};
use super::REPAIRED_ICON;
use crate::folder_tests::Folder;
use crate::jobs::{JobError, Jobs};
use crate::panels::WRONG_ICON;
use crate::remarks::Remark;
use crate::session::tests::{canceled, to_corner};
use crate::view::DrawState;
use crate::{
    Content, Error, Invocation, Language, Mark, Mods, Overlay, PanelView, PointerEvent,
    PointerKind, PointerShape, Registrar, RunContext, Shape, Space, Style, SurfacePoint, Text,
    TextKey, ViewExtension, ViewKind,
};

/// The sides of the stub's pages in points.
const SIDE: f64 = 100.0;

/// A stub whose plates come with sets of our own for some pages: notes by `PageNote::new`,
/// omissions by `Omission::new` and repairs by `Repair::new`; once `turned` is on, those of
/// `later` for its pages instead.
#[derive(Default)]
struct Noted {
    pages: HashMap<usize, PageNotes>,
    later: HashMap<usize, PageNotes>,
    turned: Arc<AtomicBool>,
    /// The page's sides as shown, where not [`SIDE`].
    sheet: Option<[f64; 2]>,
}

impl Noted {
    fn sides(&self) -> [f64; 2] {
        self.sheet.unwrap_or([SIDE, SIDE])
    }

    fn pixels(&self, ppi: u32) -> (u32, u32) {
        let [width, height] = (self.sides()).map(|side| (side * f64::from(ppi) / 72.0).ceil());
        (width as u32, height as u32)
    }
}

impl Render for Noted {
    fn plates_noted(
        &self,
        document: &Document,
        request: &PlatesRequest,
    ) -> Result<(Vec<Tile>, PageNotes), DrawError> {
        let later = (self.later.get(&request.page)).filter(|_| self.turned.load(Ordering::SeqCst));
        let notes = later.or_else(|| self.pages.get(&request.page));
        let notes = notes.cloned().unwrap_or_default();
        Ok((self.plates(document, request)?, notes))
    }

    fn plates(&self, document: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        drawn::plates(document.hash(), self.pixels(request.ppi), request)
    }

    fn composite(
        &self,
        _: &Document,
        tile: &Tile,
        i: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        Ok(drawn::composite(tile, i))
    }

    fn tints(&self, _: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
        Ok(drawn::tints(equivalent))
    }

    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
        Ok(drawn::from_lab(lab))
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        Ok(drawn::to_lab(color))
    }

    fn size(&self, _: &Document, _: usize) -> Result<[f64; 2], DrawError> {
        Ok(self.sides())
    }

    fn raster(&self, _: &Document, _: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        Ok(self.pixels(ppi))
    }
}

/// What a [`Staged`] stub's calls do.
#[derive(Clone, Copy, Default)]
enum Stage {
    #[default]
    Draw,
    /// Wait until they are stopped.
    Wait,
    /// The rough calls draw, the others wait.
    RoughAlone,
    /// The calls above k 1 that miss this region wait, the others draw.
    Seen(Region),
    /// Fail.
    Fail,
    /// The page's size is refused.
    NoSize,
}

/// Pages with nothing left out, whose calls do as the test says.
#[derive(Default)]
struct Staged {
    noted: Noted,
    stage: Mutex<Stage>,
    /// The calls that wait now.
    waiting: AtomicUsize,
}

impl Staged {
    fn stage(&self) -> Stage {
        *self.stage.lock().unwrap()
    }

    fn set(&self, stage: Stage) {
        *self.stage.lock().unwrap() = stage;
    }

    fn waits(&self, request: &PlatesRequest) -> bool {
        match self.stage() {
            Stage::Draw | Stage::Fail | Stage::NoSize => false,
            Stage::Wait => true,
            Stage::RoughAlone => !request.rough,
            Stage::Seen(seen) => {
                let of = request.region;
                let apart = |a: u32, side: u32, b: u32, other: u32| a + side <= b || b + other <= a;
                request.max_k > 1
                    && (apart(of.x, of.width, seen.x, seen.width)
                        || apart(of.y, of.height, seen.y, seen.height))
            }
        }
    }
}

impl Render for Staged {
    fn plates(&self, document: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        if self.waits(request) {
            self.waiting.fetch_add(1, Ordering::SeqCst);
            while self.waits(request) && !canceled(&request.cancel) {
                std::thread::sleep(Duration::from_millis(1));
            }
            self.waiting.fetch_sub(1, Ordering::SeqCst);
        }
        if canceled(&request.cancel) {
            return Err(DrawError::Canceled);
        }
        if matches!(self.stage(), Stage::Fail) {
            return Err(DrawError::Refused {
                code: "draw.page",
                message: "the stub fails".to_string(),
            });
        }
        self.noted.plates(document, request)
    }

    fn composite(
        &self,
        d: &Document,
        tile: &Tile,
        i: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        self.noted.composite(d, tile, i)
    }

    fn tints(&self, document: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
        self.noted.tints(document, equivalent)
    }

    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
        self.noted.from_lab(lab)
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        self.noted.to_lab(color)
    }

    fn size(&self, document: &Document, page: usize) -> Result<[f64; 2], DrawError> {
        if matches!(self.stage(), Stage::NoSize) {
            return Err(DrawError::Refused {
                code: "draw.empty",
                message: "a stub's empty page".to_string(),
            });
        }
        self.noted.size(document, page)
    }

    fn raster(&self, document: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        self.noted.raster(document, page, ppi)
    }
}

struct Bench {
    session: Session,
    registrar: Registrar,
    jobs: Jobs,
    window: WindowId,
}

impl Bench {


    fn new(name: &str, render: Noted) -> Bench {
        let file = ifpdf_view_document::testing::omissions_pdf();
        Bench::of(name, Arc::new(render), &file)
    }

    /// The file `bytes` drawn by `render`, page 1 shown.
    fn of(name: &str, render: Arc<dyn Render>, bytes: &[u8]) -> Bench {
        let mut registrar = Registrar::new();
        registrar.add(&ViewExtension).unwrap();
        let mut session = Session::new(render);
        // The panels known, so that `window.drawer` opens Messages.
        let tools = registrar.tools().map(|(_, spec)| spec.id).collect();
        let panels = (registrar.panels())
            .map(|(source, panel)| (source, panel.spec()))
            .collect();
        session.set_points(tools, panels).expect("the points");
        let window = session.open_window();
        session.set_area(window, 400.0, 300.0, 1.0);
        let mut bench = Bench {
            session,
            registrar,
            jobs: Jobs::new(2, None),
            window,
        };
        let folder = Folder::new(&format!("{name}-omitted"));
        let path = folder.file(&format!("{name}.pdf"), bytes);
        bench.run("file.open", json!({ "path": path.to_str().unwrap() }));
        bench.settle();
        bench
    }

    fn run(&mut self, id: &str, settings: Value) -> Value {
        self.try_run(id, settings)
            .unwrap_or_else(|error| panic!("{id}: {error}"))
    }

    fn try_run(&mut self, id: &str, settings: Value) -> Result<Value, Error> {
        let mut cx = RunContext::new(&mut self.session, Some(self.window), &self.jobs)
            .with_texts(self.registrar.text_tables());
        self.registrar.registry().run_json(&mut cx, id, settings)
    }

    /// The marks of what the engine left out of the page shown.
    fn overlay(&self) -> Vec<Mark> {
        let mut overlay = Overlay::default();
        self.session.omitted_overlay(self.window, &mut overlay);
        overlay.marks
    }

    /// Polls until nothing runs and nothing waits, a poll after each of both.
    fn settle(&mut self) {
        // The guard alone: the end is the idleness that `Wait::polled` fails at.
        let start = crate::hang_tests::start();
        let mut quiet = 0;
        while quiet < 2 {
            start.check("the jobs end");
            self.session.poll(&self.jobs);
            let waits = self.session.busy() || self.session.wake_at().is_some();
            quiet = if waits { 0 } else { quiet + 1 };
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn go(&mut self, page: usize) {
        self.run("view.page.go", json!({ "page": page }));
        self.settle();
    }

    fn content(&self, id: &str) -> Vec<Content> {
        let panel = self.registrar.find_panel(id).expect("the panel");
        match panel.content(&PanelView::new(&self.session, self.window).of(id)) {
            Content::List(items) => items,
            other => vec![other],
        }
    }

    fn say(&self, text: &Text) -> String {
        let texts = self.registrar.text_tables();
        let english = Language::ENGLISH;
        match text {
            Text::Key(key) => texts.get(&english, key, &[]),
            Text::Message { key, args } => texts.get(&english, key, args),
            Text::Plain(plain) => Some(plain.clone()),
            Text::Join(parts) => Some(parts.iter().map(|part| self.say(part)).collect()),
        }
        .unwrap_or_else(|| panic!("no English text for {text:?}"))
    }

    /// Messages as lines: `#` a heading with its right part, `>` a selected row, `!` the
    /// triangle, `~` the wrench, `+`/`-` a fold folded or open, `[…]` a button, `(…)` a note,
    /// `= (…)` a note apart from the one above it. Without the buttons of the open row's place
    /// ([`Bench::place_buttons`]).
    fn messages(&self) -> Vec<String> {
        let item = |content: &Content| match content {
            Content::Label(text) => self.say(text),
            Content::Note(text) => format!("({})", self.say(text)),
            Content::Mark { icon, .. } if *icon == WRONG_ICON => "!".to_string(),
            Content::Mark { icon, .. } if *icon == REPAIRED_ICON => "~".to_string(),
            Content::Fold { folded, .. } => (if *folded == Some(true) { "+" } else { "-" }).into(),
            other => panic!("not in a row: {other:?}"),
        };
        (self.content(crate::MESSAGES).iter())
            .filter(|content| !is_places(content))
            .map(Content::told)
            .map(|content| match content {
                Content::Label(text) | Content::Whole(text) => self.say(text),
                Content::Heading { text, right, .. } => {
                    let right = right
                        .as_ref()
                        .map(|right| format!(" | {}", self.say(right)));
                    format!("# {}{}", self.say(text), right.unwrap_or_default())
                }
                Content::Row {
                    items, selected, ..
                } => {
                    let items: Vec<String> = items.iter().map(item).collect();
                    format!("{}{}", if *selected { ">" } else { "" }, items.join(" "))
                }
                Content::Note(text) => format!("({})", self.say(text)),
                Content::List(items) => match &items[..] {
                    [Content::Note(text)] => format!("= ({})", self.say(text)),
                    other => panic!("not in Messages: {other:?}"),
                },
                Content::Button { label, .. } => format!("[{}]", self.say(label)),
                other => panic!("not in Messages: {other:?}"),
            })
            .collect()
    }

    /// [`Bench::messages`] of `omissions_pdf` without [`KEPT_OFF`], which stand there once.
    fn lists(&self) -> Vec<String> {
        let mut lines = self.messages();
        let stands = |lines: &[String]| lines.windows(KEPT_OFF.len()).position(|of| of == KEPT_OFF);
        let at = stands(&lines).unwrap_or_else(|| panic!("the layer kept off: {lines:?}"));
        lines.drain(at..at + KEPT_OFF.len());
        assert_eq!(stands(&lines), None);
        lines
    }

    /// The buttons of a place in Messages, those of the open row alone, and the line over them.
    fn place_buttons(&self) -> Option<(String, ViewKind)> {
        let content = self.content(crate::MESSAGES);
        assert!(content.iter().filter(|content| is_places(content)).count() <= 1);
        let at = content.iter().position(is_places)?;
        let over = match content[at - 1].told() {
            Content::Note(text) | Content::Whole(text) => self.say(text),
            other => panic!("over the buttons: {other:?}"),
        };
        Some((over, own(&content[at])?.clone()))
    }

    /// Presses Next, or Previous, of the open row; the row then.
    fn turn(&mut self, next: bool) -> String {
        let Some((_, ViewKind::Places { turn, .. })) = self.place_buttons() else {
            panic!("the buttons of the open row");
        };
        let turn = turn.expect("several places");
        let run = if next { turn.next } else { turn.previous };
        self.run(&run.id, run.settings);
        self.settle();
        let lines = self.messages().into_iter();
        let open: Vec<String> = lines.filter(|line| line.starts_with('>')).collect();
        assert_eq!(open.len(), 1, "{open:?}");
        open.concat()
    }
}

/// What Messages says of the file of `omissions_pdf` itself, whose layer "Hidden" is off.
const KEPT_OFF: [&str; 4] = [
    "# About This File",
    "! Warning",
    "This layer does not print: Hidden (page 5). The file itself says so, and it is not shown here.",
    "[Open Objects]",
];

/// The kind of View's own that a content is.
fn own(content: &Content) -> Option<&ViewKind> {
    match content {
        Content::Own(own) => ViewKind::of(own),
        _ => None,
    }
}

fn is_places(content: &Content) -> bool {
    matches!(own(content), Some(ViewKind::Places { .. }))
}

const LOST: &str = "test.lost";
const OTHER: &str = "test.other";
const IMAGE: &str = "an image of this test is not drawn";
const ANNOTATION: &str = "an annotation of this test is drawn without its mask";
const FILL: &str = "a fill of this test is skipped";
const STROKE: &str = "a stroke of this test is lost for a reason not known yet";





fn noted() -> Noted {
    let pages = HashMap::from([
        (
            1,
            PageNotes::new([PageNote::new(
                LOST,
                "a form of this test is not drawn",
                None,
            )]),
        ),
        (
            2,
            PageNotes::new([
                PageNote::new(LOST, IMAGE, Some([12, 0])),
                PageNote::new(LOST, ANNOTATION, None),
                PageNote::new(OTHER, "an entry of this test is read as absent", None),
            ])
            .with_omissions(
                [
                    Omission::new(Kind::Image, "image_dict", LOST, IMAGE)
                        .with_clause("ISO 32000-2 Table 87")
                        .with_bounds([20.0, 30.0, 60.0, 50.0])
                        .with_object([12, 0]),
                    Omission::new(Kind::Annotation, "mask_dropped", LOST, ANNOTATION).in_part(),
                ],
                [],
            ),
        ),
        (
            3,
            PageNotes::new([
                PageNote::new(LOST, FILL, None),
                PageNote::new(LOST, STROKE, None),
            ])
            .with_omissions(
                [
                    Omission::new(Kind::Fill, "operands", LOST, FILL)
                        .with_bounds([-5000.0, -5000.0, 5000.0, 5000.0]),
                    Omission::new(Kind::Stroke, "test_reason_not_known", LOST, STROKE)
                        .with_bounds([10.0, 10.0, 20.0, 20.0]),
                ],
                [],
            ),
        ),
    ]);
    Noted {
        pages,
        ..Noted::default()
    }
}

fn triangles(marks: &[Mark]) -> usize {
    signs(marks)
        .iter()
        .filter(|points| points.len() == 3)
        .count()
}

/// The outlines of the signs at the page: 3 points the triangle's, 21 the wrench's.
fn signs(marks: &[Mark]) -> Vec<&[[f64; 2]]> {
    (marks.iter())
        .filter_map(|mark| match &mark.shape {
            Shape::Polygon(points)
                if mark.space == Space::Surface && matches!(mark.style, Style::Sign(_)) =>
            {
                Some(points.as_slice())
            }
            _ => None,
        })
        .collect()
}

/// The frames of the marks: their page, corners and strength.
fn frames(marks: &[Mark]) -> Vec<(Space, [[f64; 2]; 4], bool)> {
    (marks.iter())
        .filter_map(|mark| match mark.shape {
            Shape::Frame { corners, strong } => {
                assert_eq!(mark.style, Style::Sign(Level::Error));
                Some((mark.space, corners, strong))
            }
            _ => None,
        })
        .collect()
}

/// a page shown at an angle keeps its rows in Messages, those of the
/// upright page with the open one open, and no moment without them. Defects: the rows, or the open one,
/// known by the angle too.
#[test]
fn a_page_at_an_angle_keeps_its_rows() {
    let mut bench = Bench::new("askew", noted());
    bench.go(3);
    bench.run("omitted.show", json!({ "page": 3, "at": 1 }));
    bench.settle();
    let upright = bench.messages();
    assert!(
        upright.iter().any(|row| row.starts_with(">!")),
        "{upright:?}"
    );
    let tilt = ifpdf_view_document::Tilt::of(30_000).expect("within 45 degrees");
    (bench.session).look(bench.window, None, |orientation, _| (orientation, tilt));
    assert_eq!(bench.messages(), upright, "at once");
    bench.settle();
    assert_eq!(bench.messages(), upright, "once it is drawn");
}

/// what the engine left out of the part of the page the window shows, by the window's
/// document and layers: a row per object in Messages under its last message with our reason and
/// the fold of the engine's notes, the marks in Pages, in the status line and at the page, the
/// frames while Messages is open, `omitted.show` and `omitted.list`. Defects: a mark made from the
/// words of notes; frames drawn with Messages closed or past the rows shown; `omitted.show` that
/// does not bring, or brings a box far past the page; a missing fallback text for a reason not
/// known; a row, a note or a Pages mark of a page not shown; the window's last message lost; and
/// a code in the output.
#[test]
fn the_window_tells_what_was_left_out() {
    let mut bench = Bench::new("noted", noted());
    let window = bench.window;
    // Page 1: a note in words of loss, no record: no mark.
    assert_eq!(triangles(&bench.overlay()), 0, "page 1's overlay");
    assert_eq!(bench.session.omitted_status(window), None);

    bench.go(2);
    bench.go(3);
    bench
        .session
        .refuse(window, Error::new("barcodes.page").arg("page", 9));
    assert_eq!(
        bench.lists(),
        [
            "This document has no page 9.",
            "# Not Drawn | 2 objects",
            "! Fill",
            "(The operator's operands are missing or of the wrong type.)",
            "! Stroke",
            &format!("({STROKE})"),
            "+ Engine notes (2)",
        ]
    );
    let mut rows = bench.content(crate::MESSAGES);
    rows.drain(..KEPT_OFF.len());
    let show = rows.iter().find_map(|content| match content {
        Content::Row { items, run, .. } if !matches!(items[0], Content::Fold { .. }) => {
            Some(run.clone().unwrap()).filter(|run| run.settings["page"] == 3)
        }
        _ => None,
    });
    let show = show.expect("page 3's first row");
    assert_eq!(
        (show.id.as_str(), show.settings),
        ("omitted.show", json!({ "page": 3, "at": 1 }))
    );

    bench.run("omitted.others", json!({}));
    let messages = bench.lists();
    assert_eq!(
        messages[6..],
        [
            "- Engine notes (2)",
            "! Not Drawn",
            &format!("({FILL})"),
            "! Not Drawn",
            &format!("({STROKE})"),
        ]
    );

    let pages = bench.content(crate::PAGES);
    let marked: Vec<(String, bool)> = (pages.iter())
        .filter_map(|content| match own(content) {
            Some(ViewKind::Thumbnails(pages)) => Some(pages),
            _ => None,
        })
        .flat_map(|pages| {
            let signs = pages.signs.as_ref().expect("signs at the page shown");
            assert_eq!(
                bench.say(&signs.tip),
                "Drawn with omissions: the objects are in Messages."
            );
            assert_eq!(signs.marks.len(), 1);
            let all = 1..=pages.shapes.0.len();
            all.map(|page| (format!("Page {page}"), page == pages.page))
        })
        .collect();
    let expected: Vec<(String, bool)> = (1..=6)
        .map(|page| (format!("Page {page}"), page == 3))
        .collect();
    assert_eq!(marked, expected);

    let status = bench
        .session
        .omitted_status(window)
        .map(|part| bench.say(&part));
    assert_eq!(
        status.as_deref(),
        Some("Drawn with omissions (2 objects): see Messages")
    );

    // Messages closed: the triangle, no frame. Open: a frame per row of the page shown with
    // bounds.
    let marks = bench.overlay();
    assert_eq!((triangles(&marks), frames(&marks).len()), (1, 0));
    bench.run(
        "window.drawer",
        json!({ "id": crate::MESSAGES, "open": true }),
    );
    let corners = |[l, b, r, t]: [f64; 4]| [[l, b], [r, b], [r, t], [l, t]];
    assert_eq!(
        frames(&bench.overlay()),
        [
            (Space::Page(3), corners([0.0, 0.0, 100.0, 100.0]), false),
            (Space::Page(3), corners([10.0, 10.0, 20.0, 20.0]), false),
        ]
    );

    // `omitted.show` goes to the object, which is whole in sight at the fit, and makes its frame
    // strong.
    let stands = |bench: &Bench| {
        let view = bench.session.view(window).unwrap();
        (view.zoom(), view.scale(), view.origin())
    };
    let fit = stands(&bench);
    bench.run("omitted.show", json!({ "page": 2, "at": 1 }));
    bench.settle();
    assert_eq!(bench.session.view(window).unwrap().page(), 2);
    assert_eq!(stands(&bench), fit);
    assert_eq!(
        frames(&bench.overlay()),
        [(Space::Page(2), corners([20.0, 30.0, 60.0, 50.0]), true)]
    );
    // Its notes: one with a mark and an object, one with a mark alone, one with neither.
    assert_eq!(
        bench.lists()[6..],
        [
            "- Engine notes (3)",
            ">! Object 12 0",
            &format!("({IMAGE})"),
            "! Not Drawn (Place unknown)",
            &format!("({ANNOTATION})"),
            "= (an entry of this test is read as absent)",
        ]
    );
    // The note of the object with a place leads to it, that of the one without runs nothing.
    let runs: Vec<bool> = (bench.content(crate::MESSAGES).iter())
        .skip_while(|content| {
            !matches!(content, Content::Row { items, .. }
                if matches!(items[0], Content::Fold { .. }))
        })
        .skip(1)
        .filter_map(|content| match content {
            Content::Row { run, .. } => Some(run.is_some()),
            _ => None,
        })
        .collect();
    assert_eq!(runs, [true, false]);
    // A box far past the page brings the page, not a few pixels of it.
    bench.run("omitted.show", json!({ "page": 3, "at": 1 }));
    bench.settle();
    let view = bench.session.view(window).unwrap();
    let width = view.page_size().unwrap()[0] * view.scale();
    assert_eq!(view.page(), 3);
    assert!(
        width >= view.area().width / 4.0,
        "page 3 shown {width} wide in {}",
        view.area().width
    );
    // Its row alone of the objects' is selected.
    let messages = bench.lists();
    let rows: Vec<&String> = (messages.iter())
        .take_while(|line| !line.ends_with("Engine notes (2)"))
        .filter(|line| line.trim_start_matches('>').starts_with('!'))
        .collect();
    assert_eq!(rows, [">! Fill", "! Stroke"]);
    let error = bench
        .try_run("omitted.show", json!({ "page": 2, "at": 9 }))
        .expect_err("no object 9");
    assert_eq!(error.code, "omitted.object");

    let listed = bench.run("omitted.list", json!({ "page": 2 }));
    assert_eq!(listed["known"], true);
    for object in listed["objects"].as_array().unwrap() {
        let mut keys: Vec<&str> = (object.as_object().unwrap().keys())
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "bounds",
                "clause",
                "kind",
                "not_drawn_yet",
                "object",
                "reason",
                "text",
                "whole"
            ]
        );
    }
    assert_eq!(listed["objects"][0]["kind"], "image");
    assert_eq!(listed["objects"][0]["reason"], "image-dict");
    let carried: Vec<bool> = (listed["notes"].as_array().unwrap().iter())
        .map(|note| note["not_drawn"].as_bool().unwrap())
        .collect();
    assert_eq!(carried, [true, true, false]);
    assert!(!listed.to_string().contains("\"code\""), "{listed}");
    assert_eq!(
        bench.run("omitted.list", json!({ "page": 4 }))["known"],
        false
    );

    // The layer that is off by default, shown: a choice no page is drawn with yet.
    let layers = bench.session.layers_of(window).unwrap().unwrap();
    let [number, generation] = layers.items[0].id;
    let layer = format!("{number} {generation}");
    bench.run("layer.visible", json!({ "layer": layer, "on": true }));
    let pages = bench.content(crate::PAGES);
    assert!(
        !pages
            .iter()
            .any(|content| matches!(content, Content::Row { .. }))
    );
    let messages = bench.messages();
    assert_eq!(
        messages[1..],
        ["# Not Drawn | Waiting…", "(The page is not drawn yet.)"]
    );
    // The open object belongs to the list of the choice it was opened under: page 3 drawn under
    // the new one has its frames, none strong.
    bench.settle();
    let framed = frames(&bench.overlay());
    assert!(
        !framed.is_empty() && framed.iter().all(|(_, _, strong)| !strong),
        "{framed:?}"
    );
}





#[test]
fn a_list_past_its_bound_has_the_button_for_all() {
    let omissions =
        (1..=26).map(|n| {
            Omission::new(Kind::Fill, "operands", LOST, format!("fill {n} not drawn"))
                .with_bounds([f64::from(n), 10.0, f64::from(n) + 1.0, 20.0])
        });
    let render = Noted {
        pages: HashMap::from([(
            1,
            PageNotes::default().with_omissions(omissions, [("operands".to_string(), 3)]),
        )]),
        ..Noted::default()
    };
    let mut bench = Bench::new("bound", render);
    bench.run(
        "window.drawer",
        json!({ "id": crate::MESSAGES, "open": true }),
    );
    let count = |messages: &[String]| messages.iter().filter(|line| line.starts_with('!')).count();
    let messages = bench.lists();
    assert_eq!(count(&messages), 25);
    assert!(messages.contains(&"[All 27]".to_string()), "{messages:#?}");
    assert_eq!(frames(&bench.overlay()).len(), 25);
    bench.run("omitted.rows", json!({ "all": true }));
    let messages = bench.lists();
    assert_eq!(count(&messages), 27);
    let last = messages.iter().rfind(|line| line.starts_with('!'));
    assert_eq!(last.map(String::as_str), Some("! There may be more"));
    assert!(
        messages.contains(&"[First 25]".to_string()),
        "{messages:#?}"
    );
    assert_eq!(frames(&bench.overlay()).len(), 26);
}

/// page 1 has 1,100 fills left out, more than one call of the engine lists, gathered
/// from the calls for its strips, and the largest count past the list one call gave, 76; at scale 8
/// the bottom right shows 3 of them, the top right none. Page 2 has 3 and 1 there and no
/// such count; page 3 is page 1 with a repair as large as the page. Defects: the count of a call
/// added to the list, which has a part of it already; the plus lost with a part of the list out of
/// sight; the triangle, the mark or "None" by the number alone.
#[test]
fn past_the_engines_list_the_number_has_a_plus() {
    let fill = |n: usize, [left, bottom]: [f64; 2]| {
        Omission::new(Kind::Fill, "operands", LOST, format!("fill {n}")).with_bounds([
            left,
            bottom,
            left + 5.0,
            bottom + 5.0,
        ])
    };
    let (seen, away, above) = ([80.0, 10.0], [10.0, 80.0], [80.0, 80.0]);
    let many = || {
        PageNotes::default().with_omissions(
            (0..1100).map(|n| fill(n, if n < 3 { seen } else { away })),
            [("operands".to_string(), 76)],
        )
    };
    let few = (0..4).map(|n| fill(n, if n < 3 { seen } else { above }));
    let whole = repair(Kind::Fill, "operands", A, 10).with_bounds([0.0, 0.0, 100.0, 100.0]);
    let render = Noted {
        pages: HashMap::from([
            (1, many()),
            (2, PageNotes::default().with_omissions(few, [])),
            (3, many().with_repairs([whole], [])),
        ]),
        ..Noted::default()
    };
    let mut bench = Bench::new("past", render);
    let complete = |bench: &mut Bench, page: usize| {
        bench.run("omitted.list", json!({ "page": page }))["complete"].clone()
    };
    assert_eq!(complete(&mut bench, 2), false, "page 2 is not drawn yet");
    // The heading's right, the status line's part, the triangles and the pages marked: of the
    // whole page, of its bottom right and of its top right.
    let mut told = |page: usize| {
        bench.go(page);
        bench.run("view.zoom.fit", json!({}));
        [None, Some([true, true]), Some([true, false])].map(|corner| {
            if let Some(corner) = corner {
                bench.run("view.zoom.set", json!({ "scale": 8 }));
                to_corner(&mut bench.session, bench.window, corner);
            }
            bench.settle();
            let heading = bench.lists().remove(0);
            let right = heading.split(" | ").nth(1).expect("the right part");
            assert_eq!(
                (triangles(&bench.overlay()), marked_pages(&bench)),
                (1, vec![page as u64]),
                "{heading}"
            );
            (right.to_string(), status(&bench).expect("a status"))
        })
    };
    let alone = |number: &str| {
        let status = format!("Drawn with omissions ({number}): see Messages");
        (number.to_string(), status)
    };
    let unknown = |status: &str| ("Place unknown".to_string(), status.to_string());
    assert_eq!(
        told(1),
        [
            alone("1100+ objects"),
            alone("3+ objects"),
            unknown("Drawn with omissions: see Messages"),
        ]
    );
    assert_eq!(
        told(2),
        [alone("4 objects"), alone("3 objects"), alone("1 object")]
    );
    let both = |number: &str| {
        let status = format!(
            "Drawn with omissions (objects: {number}) and repairs (defects: 1): see Messages"
        );
        (format!("{number} objects"), status)
    };
    assert_eq!(
        told(3),
        [
            both("1100+"),
            both("3+"),
            unknown("Drawn with omissions and repairs (defects: 1): see Messages"),
        ]
    );
    assert_eq!([1, 2].map(|page| complete(&mut bench, page)), [false, true]);
}

/// a font record of the engine's gap, known by the warning born with it,
/// gets the line "not drawn yet"; a font record of a defect of the file keeps the font's line;
/// `omitted.list` tells them apart and keeps View's name of the reason id for both. Defects: the
/// line made from the reason alone (the engine's gap blamed on the file), the field missing from
/// the MCP output.
#[test]
fn a_row_the_engine_does_not_draw_yet_says_so_under_it() {
    const A: &str = "a text of this test is shown with a font the engine does not draw yet";
    const B: &str = "a text of this test has no font to show it with";
    let render = Noted {
        pages: HashMap::from([(
            1,
            PageNotes::new([
                PageNote::new(NOT_DRAWN_YET_CODE, A, None),
                PageNote::new(LOST, B, None),
            ])
            .with_omissions(
                [
                    Omission::new(Kind::Text, "font", NOT_DRAWN_YET_CODE, A),
                    Omission::new(Kind::Text, "font", LOST, B),
                ],
                [],
            ),
        )]),
        ..Noted::default()
    };
    let mut bench = Bench::new("not-yet", render);
    let messages = bench.messages();
    let lines: Vec<&str> = (messages.iter())
        .filter_map(|line| line.strip_prefix('(')?.strip_suffix(')'))
        .take(2)
        .collect();
    let not_yet = bench.say(&Text::Key(TextKey::message("omitted-reason-unmodeled")));
    assert_eq!(
        lines,
        [not_yet.as_str(), "The text has no usable font."],
        "{messages:#?}"
    );
    let listed = bench.run("omitted.list", json!({ "page": 1 }));
    let listed: Vec<(bool, &str)> = (listed["objects"].as_array().unwrap().iter())
        .map(|object| {
            let yet = object["not_drawn_yet"].as_bool().unwrap();
            (yet, object["reason"].as_str().unwrap())
        })
        .collect();
    assert_eq!(listed, [(true, "font"), (false, "font")]);
}

/// The pages Pages marks drawn with omissions.
fn marked_pages(bench: &Bench) -> Vec<u64> {
    (bench.content(crate::PAGES).iter())
        .filter_map(|content| match own(content) {
            Some(ViewKind::Thumbnails(pages)) => pages.signs.as_ref().map(|_| pages.page as u64),
            _ => None,
        })
        .collect()
}

/// The status line's part of the window's notice.
fn status(bench: &Bench) -> Option<String> {
    let part = bench.session.omitted_status(bench.window)?;
    Some(bench.say(&part))
}

/// the notice follows the window. Page 1 holds an Image whose bounds,
/// `[70, 70, 90, 90]` in user space, show at page points x 70 to 90, y 10 to 30 (the page's
/// MediaBox `[0 0 100 100]`); page 2 the same Image and an Annotation without a place. At scale 8
/// the area of 400 by 300 shows 50 by 37.5 points: the bottom right corner, x 50 to 100 and y
/// 62.5 to 100, misses the Image (but by y alone), the top right meets it; the stage's top right
/// corner under Seamless Print shows it only through a copy. Defects: no predicate;
/// bounds met in the wrong space, user y taken for page points' y; "None" while the
/// window draws; a record without bounds dropped; met rows numbered from 1, so
/// a click on a row shows another object; copies not folded in.
#[test]
fn the_notice_follows_the_window() {
    const ANNOTATION: &str = "an annotation of this test is drawn without its mask";
    let image = || {
        Omission::new(Kind::Image, "image_data", LOST, IMAGE).with_bounds([70.0, 70.0, 90.0, 90.0])
    };
    let render = Noted {
        pages: HashMap::from([
            (
                1,
                PageNotes::new([PageNote::new(LOST, IMAGE, None)]).with_omissions([image()], []),
            ),
            (
                2,
                PageNotes::new([
                    PageNote::new(LOST, IMAGE, None),
                    PageNote::new(LOST, ANNOTATION, None),
                ])
                .with_omissions(
                    [
                        image(),
                        Omission::new(Kind::Annotation, "mask_dropped", LOST, ANNOTATION),
                    ],
                    [],
                ),
            ),
        ]),
        ..Noted::default()
    };
    let mut bench = Bench::new("window", render);
    let image_row = [
        "! Image",
        "(The image data does not decode, wholly or in part.)",
    ];
    bench.run(
        "window.drawer",
        json!({ "id": crate::MESSAGES, "open": true }),
    );
    let signs = |bench: &Bench| {
        let marks = bench.overlay();
        (triangles(&marks), frames(&marks).len())
    };

    // 1. The fit: the whole page.
    assert_eq!(signs(&bench), (1, 1));
    let one = Some("Drawn with omissions (1 object): see Messages".to_string());
    assert_eq!(status(&bench), one);
    assert_eq!(marked_pages(&bench), [1]);

    // 2. The bottom right: the Image is past the part shown. While the window draws, not "None".
    let bottom_right = |bench: &mut Bench| {
        bench.run("view.zoom.set", json!({ "scale": 8 }));
        to_corner(&mut bench.session, bench.window, [true, true]);
    };
    bottom_right(&mut bench);
    let drawing =
        |bench: &Bench| *bench.session.view(bench.window).unwrap().state() == DrawState::Drawing;
    if !drawing(&bench) {
        bench.session.poll(&bench.jobs);
    }
    assert!(drawing(&bench), "the window draws after the move");
    assert_eq!(
        bench.lists(),
        [
            "# Not Drawn | Waiting…",
            "(What the window shows is being drawn.)",
            "+ Engine notes (1)",
        ]
    );
    bench.settle();
    assert_eq!(signs(&bench), (0, 0));
    assert_eq!(status(&bench), None);
    assert_eq!(marked_pages(&bench), [0_u64; 0]);
    assert_eq!(
        bench.lists(),
        [
            "# Not Drawn | None",
            "(Everything the window shows is drawn.)",
            "+ Engine notes (1)",
        ]
    );

    // 3. The top right: the Image's place.
    to_corner(&mut bench.session, bench.window, [true, false]);
    bench.settle();
    assert_eq!(signs(&bench), (1, 1));
    assert_eq!(status(&bench), one);
    assert_eq!(marked_pages(&bench), [1]);
    assert_eq!(
        bench.lists(),
        [
            "# Not Drawn | 1 object",
            image_row[0],
            image_row[1],
            "+ Engine notes (1)"
        ]
    );

    // 4. Page 2 at the bottom right: the Annotation, whose place is unknown, alone.
    bench.go(2);
    bottom_right(&mut bench);
    bench.settle();
    assert_eq!(
        bench.lists(),
        [
            "# Not Drawn | 1 object",
            "! Annotation (Place unknown)",
            "(A soft mask or the image's own mask is not applied: the object is drawn without it.)",
            "+ Engine notes (2)",
        ]
    );
    let rows = bench.content(crate::MESSAGES);
    let show = rows.iter().find_map(|content| match content {
        Content::Row { run, tooltip, .. } if tooltip.is_some() => run.clone(),
        _ => None,
    });
    let show = show.expect("the Annotation's row");
    assert_eq!(
        (show.id.as_str(), show.settings),
        ("omitted.show", json!({ "page": 2, "at": 2 }))
    );
    assert_eq!(marked_pages(&bench), [2]);

    // 5. Page 1 under Seamless Print, the stage's top right corner: a copy's Image.
    bench.go(1);
    bench.run("repeat.on", json!({ "on": true }));
    bench.settle();
    let view = bench.session.view(bench.window).unwrap();
    assert!(view.repetition().is_some(), "Seamless Print is on");
    bench.run("view.zoom.set", json!({ "scale": 8 }));
    to_corner(&mut bench.session, bench.window, [true, false]);
    bench.settle();
    assert_eq!(signs(&bench).0, 1);
    assert_eq!(status(&bench), one);
    let home = CORNERS([70.0, 70.0, 90.0, 90.0]);
    let copies = framed_copies(&bench, home, home);
    assert_eq!(copies.len(), 1);
    assert_ne!(copies[0], [0.0, 0.0], "a copy alone is in sight");

    // 6. Two copies in sight; then the row open, its frame bold.
    bench.run("view.zoom.fit", json!({}));
    bench.settle();
    assert!(framed_copies(&bench, home, home).len() >= 2);
    bench.run("omitted.show", json!({ "page": 1, "at": 1 }));
    bench.run("view.zoom.fit", json!({}));
    bench.settle();
    assert!(framed_copies(&bench, home, home).len() >= 2);
    let marks = bench.overlay();
    assert!(frames(&marks).iter().all(|(_, _, strong)| *strong));
}





#[test]
fn the_frames_of_a_turned_page_go_with_its_copies() {
    let object = [280.0, 90.0, 320.0, 110.0];
    let image = Omission::new(Kind::Image, "image_data", LOST, IMAGE).with_bounds(object);
    let notes = PageNotes::new([PageNote::new(LOST, IMAGE, None)]).with_omissions([image], []);
    let render = Noted {
        pages: HashMap::from([(1, notes)]),
        sheet: Some([200.0, 300.0]),
        ..Noted::default()
    };
    let boxes = "/MediaBox [0 0 300 200] /TrimBox [40 50 240 150] /Rotate 90";
    let page = (boxes.to_string(), "<< >>".to_string(), Vec::new());
    let file = ifpdf_view_document::testing::boxed_pages_pdf(&[page]);
    let mut bench = Bench::of("copies-turned", Arc::new(render), &file);
    bench.run(
        "window.drawer",
        json!({ "id": crate::MESSAGES, "open": true }),
    );
    bench.run("repeat.on", json!({ "on": true }));
    bench.settle();
    let on_the_page = CORNERS([280.0, 90.0, 300.0, 110.0]);
    let copies = framed_copies(&bench, CORNERS(object), on_the_page);
    assert!(copies.len() >= 2, "{copies:?}");
    for [x, y] in copies {
        assert_eq!([x % 100.0, y % 200.0], [0.0; 2], "{x}, {y}");
    }

    // the place an extension shows is framed as the bold frame of the object there is.
    bench.run("omitted.show", json!({ "page": 1, "at": 1 }));
    bench.session.set_reduced_motion(|| true);
    let [left, bottom, right, top] = object;
    let place = crate::PageRect {
        page: 1,
        left,
        bottom,
        right,
        top,
    };
    let by = crate::Invocation {
        id: "acme.show".to_string(),
        settings: json!({}),
    };
    let w = bench.window;
    bench.session.show_place(w, None, place, by);
    // Both bring their place near; the whole stage has its copies.
    bench.run("view.zoom.fit", json!({}));
    let mut brought = crate::Overlay::default();
    bench.session.brought_overlay(w, &mut brought);
    let bold = |marks: &[Mark]| -> Vec<[[f64; 2]; 4]> {
        (marks.iter())
            .filter_map(|mark| match mark.shape {
                Shape::Frame { corners, strong } => strong.then_some(corners),
                _ => None,
            })
            .collect()
    };
    let expected = bold(&bench.overlay());
    assert!(expected.len() >= 2, "{expected:?}");
    assert_eq!(bold(&brought.marks), expected);
}

/// The copies whose box, `bounds` of the page in shown points moved by the copy's offset, meets what
/// the area shows.
fn in_sight(bench: &Bench, bounds: [f64; 4]) -> Vec<[f64; 2]> {
    let view = bench.session.view(bench.window).expect("the window");
    let area = view.area();
    let ([left, top], [right, bottom]) = (
        view.page_point([0.0, 0.0]).expect("a page"),
        view.page_point([area.width, area.height]).expect("a page"),
    );
    (view.repetition().expect("Seamless Print is on").offsets())
        .into_iter()
        .filter(|[x, y]| {
            bounds[0] + x <= right
                && bounds[2] + x >= left
                && bounds[1] + y <= bottom
                && bounds[3] + y >= top
        })
        .collect()
}

/// A native extension whose check draws `check`, and that shows `marks` whatever the tool in hand.
struct Marker {
    check: Vec<wire::Mark>,
    marks: Vec<wire::Mark>,
}

impl wire::Guest for Marker {
    fn declare(&self) -> wire::Declaration {
        let text = |of: &str| format!("marker-{of}");
        wire::Declaration {
            about: wire::About {
                id: "marker".to_string(),
                version: "1.0".to_string(),
                author: "Test".to_string(),
                name: text("name"),
                about: text("about"),
            },
            checks: vec![wire::CheckDecl {
                id: "marker.finds".to_string(),
                group: wire::CheckGroup::Find,
                icon: wire::Icon::default(),
                tool: None,
            }],
            marks: true,
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(match request {
            wire::Request::CheckOverlay { .. } => wire::Response::Marks(self.check.clone()),
            wire::Request::Marks { .. } => wire::Response::Marks(self.marks.clone()),
            _ => wire::Response::Done,
        })
    }
}





#[test]
fn the_marks_of_a_check_go_with_the_copies() {
    let boxes = "/MediaBox [0 0 300 200] /TrimBox [40 50 240 150] /Rotate 90";
    let page = (boxes.to_string(), "<< >>".to_string(), Vec::new());
    let file = ifpdf_view_document::testing::boxed_pages_pdf(&[page]);
    let render = Noted {
        sheet: Some([200.0, 300.0]),
        ..Noted::default()
    };
    let mut bench = Bench::of("copies-check", Arc::new(render), &file);

    let on_page = |shape| wire::Mark {
        space: wire::Space::Page(1),
        shape,
        style: wire::Style::Color([200, 0, 0]),
    };
    let frame = |bounds| {
        on_page(wire::Shape::Frame {
            corners: CORNERS(bounds),
            strong: false,
        })
    };
    let lines = wire::Lines::new(vec![[[60.0, 70.0], [80.0, 90.0]]]);
    let marker = Marker {
        check: vec![
            frame([60.0, 70.0, 80.0, 90.0]),
            frame([5.0, 5.0, 20.0, 20.0]),
            on_page(wire::Shape::Lines(lines.clone())),
        ],
        marks: vec![frame([60.0, 70.0, 80.0, 90.0])],
    };
    (bench.registrar)
        .guest(crate::Origin::BuiltIn, Box::new(marker))
        .expect("it registers");
    (bench.registrar.give_points(&mut bench.session)).expect("the points hold");
    bench.run("check.pick", json!({ "id": "marker.finds", "on": true }));
    let drawn = |bench: &Bench| {
        let (session, w) = (&bench.session, bench.window);
        let (mut of_check, mut whatever) = (Overlay::default(), Overlay::default());
        let check = session.check(w).expect("the check in use");
        check.overlay(&PanelView::new(session, w), &mut of_check);
        session.guest_marks(w, &mut whatever);
        assert_eq!(whatever.marks.len(), 1);
        assert_eq!(whatever.marks[0].space, Space::Page(1));
        of_check.marks
    };
    let alone = drawn(&bench);
    assert_eq!(alone.len(), 3);
    assert!(alone.iter().all(|mark| mark.space == Space::Page(1)));

    bench.run("repeat.on", json!({ "on": true }));
    bench.run("view.zoom.fit", json!({}));
    bench.settle();
    let marks = drawn(&bench);
    assert_eq!(marks[..3], alone);
    // The first frame as shown: the page turned by 90° has the user space's y across, x down.
    let near = in_sight(&bench, [70.0, 60.0, 90.0, 80.0]);
    assert!(near.len() >= 3, "{near:?}");
    let all = (bench.session.view(bench.window))
        .and_then(|view| Some(view.repetition()?.offsets()))
        .expect("Seamless Print is on");
    let copies = |mark: &Mark, offsets: Vec<[f64; 2]>| -> Vec<Mark> {
        (offsets.into_iter().filter(|by| *by != [0.0, 0.0]))
            .map(|by| Mark {
                space: Space::Copy { page: 1, by },
                ..mark.clone()
            })
            .collect()
    };
    let mut expected = copies(&alone[0], near);
    expected.extend(copies(&alone[2], all));
    assert_eq!(marks[3..], expected);
    let same = |mark: &&Mark| mark.shape == Shape::Lines(lines.clone());
    assert_eq!(marks.iter().filter(same).count(), 9);

    bench.run("repeat.on", json!({ "on": false }));
    bench.settle();
    assert_eq!(drawn(&bench), alone);
}

/// The copies in which the object whose corners in user space are `bounds` is framed in the window,
/// as offsets in shown points: all four corners of a frame go by one offset from `home`, the
/// object's part on the page. They are the copies whose bounds meet what the area shows, each once.
fn framed_copies(bench: &Bench, bounds: [[f64; 2]; 4], home: [[f64; 2]; 4]) -> Vec<[f64; 2]> {
    let close = |a: f64, b: f64| (a - b).abs() < 1e-6;
    let view = bench.session.view(bench.window).expect("the window");
    let shown = |corners: [[f64; 2]; 4]| {
        corners.map(|[x, y]| view.shown_point(x, y).expect("the page's boxes are read"))
    };
    let of = |corners: [[f64; 2]; 4]| {
        let by = |at: fn(f64, f64) -> f64, side: usize| {
            corners
                .iter()
                .map(|corner| corner[side])
                .reduce(at)
                .unwrap()
        };
        [
            by(f64::min, 0),
            by(f64::min, 1),
            by(f64::max, 0),
            by(f64::max, 1),
        ]
    };
    let (bounds, home) = (of(shown(bounds)), shown(home));
    let mut expected = in_sight(bench, bounds);
    let mut copies: Vec<[f64; 2]> = (frames(&bench.overlay()).into_iter())
        .map(|(space, corners, _)| {
            assert_eq!(space, Space::Page(1));
            let moved = shown(corners);
            let by = [0, 1].map(|side| moved[0][side] - home[0][side]);
            for (corner, home) in moved.iter().zip(home) {
                for side in [0, 1] {
                    assert!(close(corner[side] - home[side], by[side]), "{moved:?}");
                }
            }
            by
        })
        .collect();
    let order = |list: &mut Vec<[f64; 2]>| {
        list.iter_mut().flatten().for_each(|v| *v = v.round() + 0.0);
        list.sort_by(|a, b| a.partial_cmp(b).unwrap());
    };
    order(&mut expected);
    order(&mut copies);
    assert_eq!(copies, expected);
    copies
}

/// Whether each frame of the marks is dashed, as a repair's is, its corners and its strength, in
/// the order drawn.
fn all_frames(marks: &[Mark]) -> Vec<(bool, [[f64; 2]; 4], bool)> {
    (marks.iter())
        .filter_map(|mark| match mark.shape {
            Shape::Frame { corners, strong } => {
                let dashed = mark.style == Style::Sign(Level::Warning);
                assert!(dashed || mark.style == Style::Sign(Level::Error));
                Some((dashed, corners, strong))
            }
            _ => None,
        })
        .collect()
}

const CORNERS: fn([f64; 4]) -> [[f64; 2]; 4] = |[l, b, r, t]| [[l, b], [r, b], [r, t], [l, t]];

/// A repair of `kind` for the engine's `reason` under the text `text`, painted by the operator at
/// `offset`, which is its cause too.
fn repair(kind: Kind, reason: &'static str, text: &'static str, offset: u64) -> Repair {
    Repair::new(kind, reason, FIXED, text)
        .at([9, 0], offset)
        .caused([9, 0], offset)
}

const FIXED: &str = "test.repair";
const A: &str = "a number of this test is read another way";
const B: &str = "a spacing of this test is skipped";
const C: &str = "a font of this test is read in part";
const D: &str = "an image of this test is completed";
const LACKS: &str = "an appearance of this test lacks its box";
const E: &str = "another image of this test is completed";

/// The defect `A`: two fills and a text at `boxes`, the text with two records from two causes.
fn defect_a([one, two, text]: [[f64; 4]; 3]) -> [Repair; 4] {
    let shown = repair(Kind::Text, "operands", A, 30)
        .with_bounds(text)
        .with_object([31, 0]);
    [
        repair(Kind::Fill, "operands", A, 10).with_bounds(one),
        repair(Kind::Fill, "operands", A, 20).with_bounds(two),
        shown.clone(),
        shown.caused([9, 0], 5),
    ]
}

/// The box of the text of `defect_a` on page 1, and those of its objects on page 2.
const TEXT: [f64; 4] = [72.0, 74.0, 96.0, 86.0];
const SECOND: [[f64; 4]; 3] = [
    [20.0, 90.0, 28.0, 96.0],
    [30.0, 90.0, 38.0, 96.0],
    [20.0, 76.0, 44.0, 86.0],
];
/// The boxes of page 2's Image left out, near its top left corner, and of its annotation.
const LEFT_OUT: [f64; 4] = [4.0, 84.0, 16.0, 96.0];
const APPEARANCE: [f64; 4] = [4.0, 64.0, 16.0, 76.0];

/// The boxes of page 2's `C`, 30 texts, and `D`, 128 images: ten of each in the top right quarter
/// that a window of 400 by 300 shows at scale 8 (x from 50, y from 62.5), the rest left of it, all
/// in the upper half and none inside the box of `A` or of the annotation.
fn crowds() -> [Vec<[f64; 4]>; 2] {
    let texts = (0..30).map(|n| match n {
        0..10 => [52.0 + 4.0 * f64::from(n), 70.0, 1.0, 2.0],
        _ => [2.0 * f64::from(n) - 19.0, 60.0, 1.0, 1.0],
    });
    let images = (0..128).map(|n| match n {
        0..10 => [52.0 + 4.0 * f64::from(n), 64.0, 2.0, 2.0],
        _ => {
            let (column, row) = ((n - 10) % 24, (n - 10) / 24);
            [
                2.0 * f64::from(column) + 1.0,
                51.0 + 1.5 * f64::from(row),
                1.0,
                1.0,
            ]
        }
    });
    let sides =
        |[left, bottom, width, height]: [f64; 4]| [left, bottom, left + width, bottom + height];
    [texts.map(sides).collect(), images.map(sides).collect()]
}

/// The notes of the defects of `texts`.
fn fixed_notes(texts: &[&str]) -> PageNotes {
    PageNotes::new(texts.iter().map(|text| PageNote::new(FIXED, *text, None)))
}





fn mended() -> HashMap<usize, PageNotes> {
    let [texts, images] = crowds();
    let annotation = |bounds| {
        repair(Kind::Annotation, "annotation", LACKS, 0)
            .at(None, None)
            .with_bounds(bounds)
            .with_object([40, 0])
    };
    let many = |kind, reason, text, from: u64, boxes: Vec<[f64; 4]>| {
        (from..)
            .zip(boxes)
            .map(move |(offset, bounds)| repair(kind, reason, text, offset).with_bounds(bounds))
    };
    let lost = images.clone();
    let b = repair(Kind::Text, "text_state", B, 30)
        .with_bounds(TEXT)
        .with_object([31, 0]);
    let one = defect_a([[72.0, 90.0, 80.0, 96.0], [84.0, 90.0, 92.0, 96.0], TEXT]);
    HashMap::from([
        (
            1,
            fixed_notes(&[A, B]).with_repairs(one.into_iter().chain([b]), []),
        ),
        (
            2,
            fixed_notes(&[A, C, D, LACKS])
                .with_omissions(
                    [
                        Omission::new(Kind::Image, "image_dict", LOST, IMAGE)
                            .with_bounds(LEFT_OUT)
                            .with_object([12, 0]),
                        Omission::new(Kind::Annotation, "mask_dropped", LOST, ANNOTATION)
                            .with_bounds(APPEARANCE)
                            .with_object([40, 0])
                            .in_part(),
                    ],
                    [],
                )
                .with_repairs(
                    (defect_a(SECOND).into_iter())
                        .chain(many(Kind::Text, "font", C, 1000, texts))
                        .chain(many(Kind::Image, "image_data", D, 2000, images))
                        .chain([annotation(APPEARANCE)]),
                    [("image_data".to_string(), 86)],
                ),
        ),
        (
            3,
            fixed_notes(&[E])
                .with_repairs(
                    many(Kind::Image, "image_data", E, 3000, lost.clone()),
                    [("image_data".to_string(), 22)],
                )
                .with_omissions(
                    (3000..).zip(lost).map(|(offset, bounds)| {
                        Omission::new(Kind::Image, "image_data", LOST, IMAGE)
                            .at([9, 0], offset)
                            .with_bounds(bounds)
                    }),
                    [],
                ),
        ),
    ])
}

/// what the engine drew with a repair in the part of the page the window shows: a row
/// per defect under "Repaired", below what is missing; the status line; the dashed frames;
/// `repaired.show` and `repaired.list`. Defects: repairs that take the place of what is missing;
/// records, or one object of two defects, counted as objects; frames of half a defect, or of
/// hundreds unasked; two rows open at once; the objects past the engine's list passed over in
/// silence; a defect told of whose objects are all missing; the triangle's icon at a repair.
#[test]
fn the_window_tells_what_was_repaired() {
    let mut bench = Bench::new(
        "mended",
        Noted {
            pages: mended(),
            ..Noted::default()
        },
    );
    let read_another = "(An operand is written against the standard and was read another way.)";
    let data = "(The image data is broken; it was completed or read another way, and a part of the \
                image may be wrong.)";
    let unplaced = "(Not all their places are known.)";
    let drawn = |status: &str| Some(format!("Drawn with {status}: see Messages"));

    // Page 1: repairs alone. The text of `A` has two records and is one object.
    assert_eq!(status(&bench), drawn("repairs (2 defects)"));
    assert_eq!(
        bench.lists(),
        [
            "# Not Drawn | None",
            "(Everything the window shows is drawn.)",
            "# Repaired | 2 defects",
            "~ Fill, Text (3 objects)",
            read_another,
            "~ Text (Object 31 0)",
            "(A setting of the text, such as its position or spacing, was skipped; the text may \
             stand or look otherwise in another program.)",
            "+ Engine notes (2)",
        ]
    );

    // Page 2: what is missing first, then the defects in the order found.
    bench.go(2);
    assert_eq!(
        status(&bench),
        drawn("omissions (objects: 2) and repairs (defects: 4)")
    );
    let messages = bench.lists();
    let rows: Vec<&str> = messages.iter().map(String::as_str).collect();
    assert_eq!(
        rows,
        [
            "# Not Drawn | 2 objects",
            "! Image (Object 12 0)",
            "(The image dictionary holds a key or value the standard forbids, or it does not \
             define an image.)",
            "! Annotation (Object 40 0) (In part)",
            "(A soft mask or the image's own mask is not applied: the object is drawn without it.)",
            "# Repaired | 4 defects",
            "~ Fill, Text (3 objects)",
            read_another,
            "~ Text (30 objects)",
            "(The font or its encoding is broken or not known; some letters may be wrong.)",
            "~ Image (128+ objects)",
            data,
            unplaced,
            "~ Annotation (Object 40 0)",
            "(The annotation's appearance lacks a required entry or has it broken; it was drawn all \
             the same.)",
            "+ Engine notes (4)",
        ]
    );

    // The frames: none with Messages closed; open, those of `A` and the annotation, dashed, the
    // missing ones' over them; `C` and `D` are too many.
    assert_eq!(all_frames(&bench.overlay()), []);
    bench.run(
        "window.drawer",
        json!({ "id": crate::MESSAGES, "open": true }),
    );
    let (thin, bold) = (false, true);
    let [one, two, text] = SECOND.map(CORNERS);
    assert_eq!(
        all_frames(&bench.overlay()),
        [
            (true, one, thin),
            (true, two, thin),
            (true, text, thin),
            (true, CORNERS(APPEARANCE), thin),
            (false, CORNERS(LEFT_OUT), thin),
            (false, CORNERS(APPEARANCE), thin),
        ]
    );
    let [texts, _] = crowds();
    let of_c = |bench: &Bench, weight: bool| {
        (all_frames(&bench.overlay()).iter())
            .filter(|(dashed, corners, strong)| {
                let of = texts.iter().any(|bounds| CORNERS(*bounds) == *corners);
                *dashed && of && *strong == weight
            })
            .count()
    };
    let open = |bench: &Bench| {
        let lines = bench.lists().into_iter();
        lines
            .filter(|line| line.starts_with('>'))
            .collect::<Vec<_>>()
    };
    bench.run("repaired.show", json!({ "page": 2, "defect": 2 }));
    bench.settle();
    assert_eq!((of_c(&bench, bold), of_c(&bench, thin)), (1, 29));
    assert_eq!(open(&bench), [">~ Text (1 of 30)"]);
    bench.run("omitted.show", json!({ "page": 2, "at": 1 }));
    bench.settle();
    assert_eq!((of_c(&bench, bold), of_c(&bench, thin)), (0, 0));
    assert_eq!(open(&bench), [">! Image (Object 12 0)"]);

    // Ten objects of `C` and ten of `D` in the window: those of `C`, listed whole, are framed with
    // no click; those of `D` are not, for others of it have no place.
    bench.run("view.zoom.set", json!({ "scale": 8 }));
    to_corner(&mut bench.session, bench.window, [true, false]);
    bench.settle();
    let frames = all_frames(&bench.overlay());
    assert_eq!((frames.len(), of_c(&bench, thin)), (10, 10), "{frames:?}");
    let messages = bench.lists();
    for row in ["~ Text (10 objects)", "~ Image (10+ objects)"] {
        assert!(messages.contains(&row.to_string()), "{messages:#?}");
    }

    // The page's lower half, away from them all: what the engine only counted may be there.
    to_corner(&mut bench.session, bench.window, [true, true]);
    bench.settle();
    assert_eq!(status(&bench), drawn("repairs (1 defect)"));
    assert_eq!(
        bench.lists(),
        [
            "# Not Drawn | None",
            "(Everything the window shows is drawn.)",
            "# Repaired | 1 defect",
            "~ Image (Place unknown)",
            data,
            "+ Engine notes (4)",
        ]
    );

    // `repaired.show` brings the first of the objects of `A`, none of them in the window now.
    bench.run("repaired.show", json!({ "defect": 1 }));
    bench.settle();
    let view = bench.session.view(bench.window).unwrap();
    let middle = view
        .shown_point(24.0, 93.0)
        .and_then(|shown| view.area_point(shown))
        .expect("the middle of the first on the area");
    let center = view.center();
    assert!(
        (middle[0] - center[0]).abs() <= 1.0 && (middle[1] - center[1]).abs() <= 1.0,
        "the middle at {middle:?}, the area's at {center:?}"
    );
    let refused = |bench: &mut Bench, page: usize, defect: usize| {
        let of = json!({ "page": page, "defect": defect });
        (bench.try_run("repaired.show", of))
            .expect_err("no such defect")
            .code
    };
    assert_eq!(refused(&mut bench, 2, 9), "repaired.defect");

    let listed = bench.run("repaired.list", json!({ "page": 2 }));
    let keys = |value: &Value| {
        let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort_unstable();
        keys.join(" ")
    };
    assert_eq!(keys(&listed), "defects known more page");
    assert_eq!(
        listed["more"],
        json!([{ "reason": "image-data", "count": 86 }])
    );
    let defects = listed["defects"].as_array().unwrap();
    for defect in defects {
        assert_eq!(keys(defect), "clause complete defect objects reason text");
        for object in defect["objects"].as_array().unwrap() {
            assert_eq!(keys(object), "bounds kind object");
        }
    }
    let told: Vec<Value> = (defects.iter())
        .map(|defect| {
            let count = defect["objects"].as_array().unwrap().len();
            json!([
                defect["defect"],
                defect["reason"],
                count,
                defect["complete"]
            ])
        })
        .collect();
    assert_eq!(
        told,
        [
            json!([1, "operands", 3, true]),
            json!([2, "font", 30, true]),
            json!([3, "image-data", 128, false]),
            json!([4, "annotation", 1, true]),
        ]
    );

    // Page 3, the whole of it: every object of `E` is missing, so nothing is told of `E`.
    bench.run("view.zoom.set", json!({ "scale": 1 }));
    bench.go(3);
    assert_eq!(status(&bench), drawn("omissions (128 objects)"));
    let messages = bench.lists();
    assert!(
        !(messages.iter()).any(|line| line.contains("Repaired") || line.contains('~')),
        "{messages:#?}"
    );
    assert_eq!(refused(&mut bench, 3, 1), "repaired.defect");
    let listed = bench.run("repaired.list", json!({ "page": 3 }));
    assert_eq!(
        (&listed["known"], &listed["defects"]),
        (&json!(true), &json!([]))
    );

    // From page 3 to a defect of page 2: the lists are page 2's by its window alone, and both its
    // omissions are out of it: near enough, the text shown in the middle.
    bench.run("view.zoom.set", json!({ "scale": 10.5 }));
    bench.run("repaired.show", json!({ "page": 2, "defect": 2 }));
    bench.settle();
    assert_eq!(open(&bench), [">~ Text (1 of 30)"]);
    assert_eq!(
        bench.lists()[..2],
        [
            "# Not Drawn | None",
            "(Everything the window shows is drawn.)"
        ]
    );
}

/// A level and the places of a remark: pages and bounds.
type Placed<'a> = (Level, &'a [(usize, [f64; 4])]);

/// The remarks about the file of `bench`'s window, each with its places.
fn remark(bench: &mut Bench, remarks: &[Placed<'_>]) {
    let open = bench.session.documents.values_mut().next();
    open.expect("the document").remarks = (remarks.iter())
        .map(|(level, places)| Remark {
            level: *level,
            text: Text::Plain("a remark".to_string()),
            places: (places.iter().map(|(page, rect)| page_rect(*page, *rect))).collect(),
            more: false,
            asks: false,
            layers: false,
        })
        .collect();
}

/// the places of a remark, on two pages, in turn: its page, "n
/// of m" and the frames at each step, back too, a click on the open row that stays, the turn begun
/// anew at another row, whatever way it is asked to go, a place named. Defects: all bold at once, a
/// turn that sticks or carries over to another row, a remark that never leaves its page, a click on
/// the open row that goes on.
#[test]
fn a_remark_shows_its_places_in_turn() {
    let mut bench = Bench::new("turn", Noted::default());
    let (one, two) = ([10.0, 10.0, 30.0, 30.0], [50.0, 10.0, 80.0, 40.0]);
    let (third, warned) = ([60.0, 60.0, 80.0, 80.0], [20.0, 20.0, 40.0, 40.0]);
    remark(
        &mut bench,
        &[
            (Level::Error, &[(1, one), (1, two), (2, third)]),
            (Level::Warning, &[(4, one), (2, warned)]),
            (Level::Note, &[]),
        ],
    );
    let drawer = json!({ "id": crate::MESSAGES, "open": true });
    bench.run("window.drawer", drawer);
    // A step: the settings, the page and the row then, the frames of that page, the bold one last.
    let (thin, bold) = (false, true);
    let mut step =
        |settings: Value, page: usize, row: &str, expected: &[(bool, [f64; 4], bool)]| {
            bench.run("remarks.show", settings);
            bench.settle();
            assert_eq!(bench.session.view(bench.window).unwrap().page(), page);
            let selected: Vec<String> = (bench.messages().into_iter())
                .filter(|line| line.starts_with('>'))
                .collect();
            assert_eq!(selected, [row]);
            let expected: Vec<_> = (expected.iter())
                .map(|(dashed, bounds, strong)| (*dashed, CORNERS(*bounds), *strong))
                .collect();
            assert_eq!(all_frames(&bench.overlay()), expected);
        };
    let first = json!({ "remark": 1 });
    let next = json!({ "remark": 1, "go": "next" });
    let previous = json!({ "remark": 1, "go": "previous" });
    let on_two = [(true, warned, thin), (false, third, bold)];
    step(
        first.clone(),
        1,
        ">! Error (1 of 3)",
        &[(false, two, thin), (false, one, bold)],
    );
    for settings in [&next, &first] {
        step(
            settings.clone(),
            1,
            ">! Error (2 of 3)",
            &[(false, one, thin), (false, two, bold)],
        );
    }
    step(next.clone(), 2, ">! Error (3 of 3)", &on_two);
    // The other row: its second place alone is in the window.
    step(
        json!({ "remark": 2, "go": "previous" }),
        2,
        ">! Warning (2 of 2)",
        &[(false, third, thin), (true, warned, bold)],
    );
    step(first.clone(), 2, ">! Error (3 of 3)", &on_two);
    step(
        next.clone(),
        1,
        ">! Error (1 of 3)",
        &[(false, two, thin), (false, one, bold)],
    );
    step(previous, 2, ">! Error (3 of 3)", &on_two);
    step(
        json!({ "remark": 1, "place": 2 }),
        1,
        ">! Error (2 of 3)",
        &[(false, one, thin), (false, two, bold)],
    );
    step(next, 2, ">! Error (3 of 3)", &on_two);
    let mut refused = |settings: Value| {
        (bench.try_run("remarks.show", settings))
            .expect_err("no such place")
            .code
    };
    assert_eq!(
        refused(json!({ "remark": 1, "place": 4 })),
        "messages.place"
    );
    assert_eq!(refused(json!({ "remark": 3 })), "remarks.place");
}

/// the row clicked stays under the pointer.
///
///
///
///
///
#[test]
fn the_row_clicked_stays_where_it_is() {
    let mut bench = Bench::new(
        "stays",
        Noted {
            pages: mended(),
            ..Noted::default()
        },
    );
    bench.run(
        "window.drawer",
        json!({ "id": crate::MESSAGES, "open": true }),
    );
    bench.go(2);
    let line = |bench: &Bench| {
        let reason = |line: &String| line.starts_with("(The font");
        let under = bench.lists().iter().position(reason);
        under.expect("the reason under the row of C")
    };
    // The rows of "Not Drawn", each dimmed or not.
    let dimmed = |bench: &Bench| {
        let rows = bench.content(crate::MESSAGES).into_iter();
        rows.skip(KEPT_OFF.len() + 1)
            .take_while(|content| !matches!(content, Content::Heading { .. }))
            .filter_map(|content| match content {
                Content::Row { dimmed, .. } => Some(dimmed),
                _ => None,
            })
            .collect::<Vec<bool>>()
    };
    // From x 14.5 to 52.6 of the page's 100, its top in sight; not drawn yet as the click comes.
    let scale = 10.5;
    bench.run("view.zoom.set", json!({ "scale": scale }));
    to_corner(&mut bench.session, bench.window, [false, false]);
    bench.session.pan(bench.window, -14.5 * scale, 0.0);
    let stands = line(&bench);
    assert_eq!(dimmed(&bench), [false, false]);
    for turn in 1..=3 {
        let mut settings = json!({ "page": 2, "defect": 2 });
        if turn > 1 {
            settings["go"] = json!("next");
        }
        bench.run("repaired.show", settings);
        assert_eq!(line(&bench), stands, "click {turn}");
        let drawing = |bench: &Bench| {
            *bench.session.view(bench.window).unwrap().state() == DrawState::Drawing
        };
        if !drawing(&bench) {
            bench.session.poll(&bench.jobs);
        }
        assert_eq!(line(&bench), stands, "click {turn}, drawing");
        if turn == 1 {
            assert!(drawing(&bench), "the window draws after the zoom");
            assert_eq!(bench.lists()[0], "# Not Drawn | Waiting…");
        }
        bench.settle();
        assert_eq!(line(&bench), stands, "click {turn}, at rest");
        assert_eq!(dimmed(&bench), [true, true]);
        assert_eq!(bench.lists()[0], "# Not Drawn | None");
        let told = status(&bench).expect("the defects in the window");
        assert!(!told.contains("omissions"), "{told}");
    }
    // The second press of a double click, from the whole page: it brings the object nearer.
    bench.run("view.zoom.fit", json!({}));
    bench.settle();
    let stands = line(&bench);
    assert_eq!(dimmed(&bench), [false, false]);
    let row = Invocation {
        id: "repaired.show".to_string(),
        settings: json!({ "page": 2, "defect": 2 }),
    };
    bench.run(&row.id, row.settings.clone());
    assert_eq!(line(&bench), stands, "the first press");
    let scale = |bench: &Bench| bench.session.view(bench.window).unwrap().scale();
    let whole = scale(&bench);
    for back in [false, true] {
        let Some((_, ViewKind::Places { zoom, near, .. })) = bench.place_buttons() else {
            panic!("the buttons of the open row");
        };
        assert_eq!(near, back);
        bench.run(&zoom.id, zoom.settings);
        bench.settle();
        assert_eq!(scale(&bench) > whole, !back);
        assert_eq!(line(&bench), stands, "the zoom button, back {back}");
        assert_eq!(dimmed(&bench), [!back; 2]);
    }
    assert!(bench.session.bring_nearer(bench.window, &row));
    assert!(scale(&bench) > whole, "nearer");
    assert_eq!(line(&bench), stands, "the second press");
    bench.settle();
    assert_eq!(line(&bench), stands, "the second press, at rest");
    assert_eq!(dimmed(&bench), [true, true]);
    bench.session.pan(bench.window, 5.0, 5.0);
    bench.settle();
    assert_eq!(dimmed(&bench), [false; 0]);
    assert_eq!(bench.lists()[1], "(Everything the window shows is drawn.)");
}

/// the move that brings a place, on a page turned by `/Rotate 90`
/// with its crop box off the origin, the window mirrored. The page shows 150 by 260 points, and user
/// `[x, y]` at `[y - 30, x - 20]`. Defects: a zoom at a click, to a small place too, a page
/// shrunk by a long line, sides compared in the page's own numbers.
#[test]
fn a_place_is_brought_by_as_little_as_shows_it() {
    #[derive(Debug)]
    enum Then {
        /// The view does not move.
        Stays,
        /// It moves with its zoom, the place in the middle.
        Moves,
        /// The place in the middle and, of the area, the zoom that a length of the page in points
        /// fills this part of.
        Zooms([f64; 2], f64),
    }
    let cases: [(&str, [f64; 4], Option<f64>, Then); 8] = [
        (
            "whole in sight",
            [120.0, 110.0, 140.0, 130.0],
            Some(4.0),
            Then::Stays,
        ),
        (
            "past the edge",
            [170.0, 105.0, 200.0, 135.0],
            Some(4.0),
            Then::Moves,
        ),
        ("small", [100.0, 80.0, 104.0, 84.0], None, Then::Stays),
        (
            "small past the edge",
            [195.0, 105.0, 196.0, 106.0],
            Some(4.0),
            Then::Moves,
        ),
        (
            "larger",
            [90.0, 75.0, 200.0, 135.0],
            Some(4.0),
            Then::Zooms([60.0, 110.0], 0.9),
        ),
        ("a point", [100.0, 80.0, 100.0, 80.0], None, Then::Stays),
        (
            "a point near",
            [100.0, 80.0, 100.0, 80.0],
            Some(20.0),
            Then::Moves,
        ),
        (
            "a line past the page",
            [-5000.0, 100.0, 5000.0, 100.0],
            None,
            Then::Stays,
        ),
    ];
    let render = Noted {
        sheet: Some([150.0, 260.0]),
        ..Noted::default()
    };
    let file = ifpdf_view_document::testing::crop_rotated_pdf();
    let mut bench = Bench::of("brought", Arc::new(render), &file);
    bench.run("view.mirror", json!({}));
    let stands = |bench: &Bench| {
        let view = bench.session.view(bench.window).unwrap();
        (view.scale(), view.origin())
    };
    for (what, bounds, zoom, then) in cases {
        bench.run("view.zoom.fit", json!({}));
        if let Some(scale) = zoom {
            bench.run("view.zoom.set", json!({ "scale": scale }));
        }
        remark(&mut bench, &[(Level::Error, &[(1, bounds)])]);
        let before = stands(&bench);
        bench.run("remarks.show", json!({ "remark": 1 }));
        let after = stands(&bench);
        let view = bench.session.view(bench.window).unwrap();
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6 * b.abs().max(1.0);
        let scale = match then {
            Then::Stays => {
                assert_eq!(after, before, "{what}");
                continue;
            }
            Then::Moves => before.0,
            Then::Zooms([width, height], part) => {
                // Of a whole ppi, rounded down: the place stays whole in the window.
                let whole = 72.0 * view.area().scale;
                let scale = part * (view.area().width / width).min(view.area().height / height);
                (whole * scale).floor() / whole
            }
        };
        assert!(near(after.0, scale), "{what}: {} for {scale}", after.0);
        let [left, bottom, right, top] = bounds;
        let middle = view
            .shown_point((left + right) / 2.0, (bottom + top) / 2.0)
            .and_then(|shown| view.area_point(shown))
            .expect("the place's middle on the area");
        let center = view.center();
        assert!(
            (middle[0] - center[0]).abs() <= 1.0 && (middle[1] - center[1]).abs() <= 1.0,
            "{what}: the middle at {middle:?}, the area's at {center:?}"
        );
    }
}

/// the second press of a double click on a row of any list of Messages brings the
/// place of the first one nearer, the turn unmoved; one larger than half the window only goes to the
/// middle. Defects: a second press that goes on to the next object; one that brings the page farther;
/// a row whose command is not the one its click is known by.
#[test]
fn a_second_press_on_a_row_of_messages_brings_its_place_nearer() {
    let scale = |bench: &Bench| bench.session.view(bench.window).expect("the view").scale();
    let turn = |bench: &Bench| -> Vec<String> {
        let lines = bench.messages().into_iter();
        lines.filter(|line| line.starts_with('>')).collect()
    };
    let rows = |bench: &Bench, id: &str| -> Vec<Invocation> {
        let runs =
            (bench.content(crate::MESSAGES).into_iter()).filter_map(|content| match content {
                Content::Row { run, .. } => run.filter(|run| run.id == id),
                _ => None,
            });
        runs.collect()
    };
    let presses = |bench: &mut Bench, id: &str, at: usize, nearer: bool| {
        let row = rows(bench, id).swap_remove(at);
        let other = Invocation::bare(id);
        bench.run("view.zoom.fit", json!({}));
        bench.settle();
        bench.run(&row.id, row.settings.clone());
        bench.settle();
        let (stood, shown) = (scale(bench), turn(bench));
        assert_eq!(shown.len(), 1, "{id}: {shown:?}");
        assert!(!bench.session.bring_nearer(bench.window, &other), "{id}");
        assert!(bench.session.bring_nearer(bench.window, &row), "{id}");
        let by = scale(bench).partial_cmp(&stood);
        assert_eq!(by, Some(nearer.cmp(&false)), "{id}: the zoom");
        bench.settle();
        assert_eq!(turn(bench), shown, "{id}: the same place");
    };

    let pages = mended();
    let mut bench = Bench::new(
        "nearer",
        Noted {
            pages,
            ..Noted::default()
        },
    );
    drawer(&mut bench, true);
    bench.go(2);
    let (small, whole) = ([10.0, 10.0, 14.0, 14.0], [0.0, 0.0, 100.0, 100.0]);
    let both = [(2, small), (2, small)];
    let places: [Placed; 2] = [(Level::Error, &both), (Level::Error, &[(2, whole)])];
    remark(&mut bench, &places);
    presses(&mut bench, "omitted.show", 0, true);
    presses(&mut bench, "repaired.show", 1, true);
    presses(&mut bench, "remarks.show", 0, true);
    presses(&mut bench, "remarks.show", 1, false);

    let file = ifpdf_view_document::testing::stray_layers_pdf();
    let mut bench = engine_bench("nearer_note", &file);
    drawer(&mut bench, true);
    fold(&mut bench, true);
    bench.settle();
    let form = |run: &Invocation| run.settings["note"] == json!(7);
    let at = rows(&bench, "notes.show").iter().position(form);
    presses(&mut bench, "notes.show", at.expect("the form's note"), true);
}

/// under the open row of each list, after its last line, the turn
/// where it has several places, by its own command, with a plus where there may be more, the zoom to
/// the place it is at, and Copy, which gives the row in one line; a row with no place has none.
/// Defects: the buttons over the reason, or under another row; Next that goes by a note's turn; a
/// plus lost; Copy in English in a Russian window, or the engine's words changed; the number of an
/// object with no place, which the turn passes over, copied for another's.
#[test]
fn the_open_row_has_the_buttons_of_its_place() {
    let copied = |bench: &mut Bench| {
        bench.run("messages.copy", json!({}));
        bench.session.take_copy()
    };
    let zoom_to = |bench: &Bench| match bench.place_buttons() {
        Some((over, ViewKind::Places { turn, zoom, .. })) => {
            assert_eq!(zoom.id, "view.zoom.place");
            let sides = ["left", "bottom", "right", "top"];
            let sides = sides.map(|side| zoom.settings[side].as_f64().expect("a side"));
            let turn = turn.map(|turn| bench.say(&turn.note()));
            (over, turn, zoom.settings["page"].clone(), sides)
        }
        other => panic!("no buttons: {other:?}"),
    };
    let [_, images] = crowds();
    let mut bench = Bench::new(
        "buttons",
        Noted {
            pages: mended(),
            ..Noted::default()
        },
    );
    drawer(&mut bench, true);
    assert_eq!(copied(&mut bench), None, "no open row");
    bench.go(2);
    let some = |text: &str| Some(text.to_string());

    // One place: no turn.
    bench.run("omitted.show", json!({ "page": 2, "at": 1 }));
    let reason = bench.say(&Text::Key(TextKey::message("omitted-reason-image-dict")));
    assert_eq!(zoom_to(&bench), (reason.clone(), None, json!(2), LEFT_OUT));
    let line = format!("Page 2 · Image · Object 12 0 · {reason}");
    assert_eq!(copied(&mut bench), Some(line));

    // Several, the text the last of them, with its number.
    bench.run("repaired.show", json!({ "page": 2, "defect": 1 }));
    let reason = bench.say(&Text::Key(TextKey::message("repaired-reason-operands")));
    let at = |n: usize| {
        (
            reason.clone(),
            some(&format!("{n} of 3")),
            json!(2),
            SECOND[n - 1],
        )
    };
    assert_eq!(zoom_to(&bench), at(1));
    assert_eq!(bench.turn(false), ">~ Fill, Text (3 of 3)");
    assert_eq!(zoom_to(&bench), at(3));
    let line = format!("Page 2 · Fill, Text · 3 of 3 · Object 31 0 · {reason}");
    assert_eq!(copied(&mut bench), Some(line));
    assert_eq!(bench.turn(true), ">~ Fill, Text (1 of 3)");
    let line = format!("Page 2 · Fill, Text · 1 of 3 · {reason}");
    assert_eq!(copied(&mut bench), Some(line));

    // More than the engine lists: under the line that says so.
    bench.run("repaired.show", json!({ "page": 2, "defect": 3 }));
    let unplaced = bench.say(&Text::Key(TextKey::message("repaired-unplaced")));
    let first = (unplaced, some("1 of 128+"), json!(2), images[0]);
    assert_eq!(zoom_to(&bench), first);
    assert_eq!(bench.turn(false), ">~ Image (128 of 128+)");

    // A remark, whose place is on another page than the one shown.
    let (one, two) = ([10.0, 10.0, 30.0, 30.0], [60.0, 60.0, 80.0, 80.0]);
    remark(&mut bench, &[(Level::Error, &[(3, one), (1, two)])]);
    bench.run("remarks.show", json!({ "remark": 1 }));
    let words = "a remark".to_string();
    assert_eq!(zoom_to(&bench), (words, some("1 of 2"), json!(3), one));
    bench.turn(true);
    assert_eq!(
        copied(&mut bench),
        some("Page 1 · Error · 2 of 2 · a remark")
    );

    // Its place not known: no buttons.
    let mut bench = Bench::new("no_buttons", noted());
    drawer(&mut bench, true);
    bench.go(2);
    bench.run("omitted.show", json!({ "page": 2, "at": 2 }));
    assert!(bench.messages().iter().any(|line| line.starts_with('>')));
    assert_eq!(bench.place_buttons(), None);

    // The engine's words stay English in a Russian window. A note about objects of a list above has
    // no buttons: the row of its object has, and goes by its own turn.
    let file = ifpdf_view_document::testing::noted_pdf();
    let mut bench = engine_bench("buttons_note", &file);
    drawer(&mut bench, true);
    fold(&mut bench, true);
    bench.run("notes.show", json!({ "note": 1 }));
    assert_eq!(bench.turn(false), ">Fill (3 of 3)");
    let (words, turn, page, sides) = zoom_to(&bench);
    assert_eq!((turn, page), (some("3 of 3"), json!(1)));
    assert_eq!(sides, [100.0, 20.0, 130.0, 50.0]);
    bench.run("app.language", json!({ "language": "ru" }));
    let line = copied(&mut bench).expect("the note");
    assert!(
        line.starts_with("Страница 1 · Заливка · 3 из 3 · "),
        "{line}"
    );
    assert!(line.ends_with(&words) && words.is_ascii(), "{line}");

    let mut bench = Bench::new(
        "buttons_marked",
        Noted {
            pages: mended(),
            ..Noted::default()
        },
    );
    drawer(&mut bench, true);
    fold(&mut bench, true);
    bench.run("repaired.show", json!({ "page": 1, "defect": 1 }));
    let own = bench.place_buttons();
    bench.run("notes.show", json!({ "page": 1, "note": 1 }));
    let of_note = bench.place_buttons();
    let runs = |shown: Option<(String, ViewKind)>| match shown {
        Some((
            over,
            ViewKind::Places {
                turn: Some(turn), ..
            },
        )) => (over, turn.next),
        other => panic!("no turn: {other:?}"),
    };
    assert_eq!(runs(own), runs(of_note));

    // The first object, with a number and no place, is not in the turn: of a defect, of a note.
    let objects = || {
        let one = |n: u32| repair(Kind::Fill, "operands", A, n.into()).with_object([n, 0]);
        let placed = |(n, bounds)| one(n).with_bounds(bounds);
        [one(77)]
            .into_iter()
            .chain([(31, SECOND[0]), (32, SECOND[1])].map(placed))
    };
    let of_note = PageNotes::new([PageNote::new(FIXED, A, Some([4, 0]))])
        .with_noted(objects().map(|one| one.caused([4, 0], 0)), []);
    let of_defect = fixed_notes(&[A]).with_repairs(objects(), []);
    let mut bench = Bench::new(
        "buttons_no_place",
        Noted {
            pages: HashMap::from([(1, of_defect), (2, of_note)]),
            ..Noted::default()
        },
    );
    drawer(&mut bench, true);
    for (page, command, settings) in [
        (1, "repaired.show", json!({ "page": 1, "defect": 1 })),
        (2, "notes.show", json!({ "page": 2, "note": 1 })),
    ] {
        bench.go(page);
        bench.run(command, settings);
        for n in [1, 2] {
            let line = copied(&mut bench).expect("the open row");
            let row = format!("Page {page} · Fill · {n} of 2 · Object {} 0 · ", 30 + n);
            assert!(line.starts_with(&row), "{line}");
            bench.turn(false);
        }
    }
}

/// the steps of the blinking and the wakes they ask for. Defects:
/// a window that keeps drawing after the end; a frame that ends dark because a change fell between
/// the drawing and the ask, or between the asks of two windows; blinking against the system's
/// setting.
#[test]
fn the_bold_frame_blinks_and_ends_lit() {
    let ms = Duration::from_millis;
    for (since, lit, next) in [
        (0, true, Some(350)),
        (349, true, Some(350)),
        (350, false, Some(600)),
        (599, false, Some(600)),
        (600, true, Some(950)),
        (949, true, Some(950)),
        (950, false, Some(1200)),
        (1200, true, Some(1550)),
        (1550, false, Some(1800)),
        (1799, false, Some(1800)),
        (1800, true, None),
        (60_000, true, None),
    ] {
        assert_eq!(step(ms(since)), (lit, next.map(ms)), "at {since} ms");
    }

    let mut bench = Bench::new("blinks", Noted::default());
    remark(
        &mut bench,
        &[(Level::Error, &[(1, [10.0, 10.0, 60.0, 60.0])])],
    );
    let drawer = |open: bool| json!({ "id": crate::MESSAGES, "open": open });
    bench.run("window.drawer", drawer(true));
    // A click set `since` back in time; when it was.
    let click = |bench: &mut Bench, since: Duration| {
        bench.run("remarks.show", json!({ "remark": 1 }));
        let clicked = Instant::now().checked_sub(since).expect("a time");
        let view = bench.session.views.get_mut(&bench.window).unwrap();
        view.omitted.open.as_mut().unwrap().clicked = clicked;
        clicked
    };
    let bold = |bench: &Bench| frames(&bench.overlay()).len() == 1;

    // The session still, as it is until told otherwise.
    click(&mut bench, ms(400));
    assert!(bold(&bench));
    assert_eq!(bench.session.wake_at(), None);

    bench.session.set_reduced_motion(|| false);
    let clicked = click(&mut bench, ms(0));
    assert!(bold(&bench));
    assert_eq!(bench.session.wake_at(), Some(clicked + ms(350)));
    let clicked = click(&mut bench, ms(400));
    assert!(!bold(&bench));
    assert_eq!(bench.session.wake_at(), Some(clicked + ms(600)));
    bench.run("window.drawer", drawer(false));
    assert_eq!(bench.session.wake_at(), None);
    bench.run("window.drawer", drawer(true));
    click(&mut bench, ms(1800));
    assert!(bold(&bench));
    assert_eq!(bench.session.wake_at(), None);

    // The last change falls between the overlay and the ask, then behind another window's overlay.
    let clicked = click(&mut bench, ms(1810));
    let looked = |bench: &Bench, at: Instant| {
        let mut looked = bench.session.looked.lock().unwrap();
        looked.insert(bench.window, at);
    };
    looked(&bench, clicked + ms(1790));
    let due = Some(clicked + ms(1800));
    assert_eq!(bench.session.wake_at(), due);
    let other = bench.session.open_window();
    (bench.session).omitted_overlay(other, &mut Overlay::default());
    assert_eq!(bench.session.wake_at(), due);
    assert!(bold(&bench));
    assert_eq!(bench.session.wake_at(), None);
}






#[test]
fn a_repair_with_no_place_is_told_of() {
    let shared = [20.0, 20.0, 40.0, 40.0];
    let fill = |text, reason, offset| repair(Kind::Fill, reason, text, offset);
    let counted = || [("image_data".to_string(), 5)];
    let few = [
        fill(A, "operands", 10).with_bounds(shared),
        fill(A, "operands", 20).with_bounds(shared),
        fill(C, "font", 30).with_bounds([60.0, 20.0, 80.0, 40.0]),
        repair(Kind::Text, "font", C, 40),
    ];
    let full = (0..1024).map(|offset| fill(A, "operands", offset).with_bounds(shared));
    let pages = HashMap::from([
        (1, fixed_notes(&[A, LACKS]).with_repairs(few, counted())),
        (2, PageNotes::default().with_repairs(full, counted())),
    ]);
    let render = Noted {
        pages,
        ..Noted::default()
    };
    let mut bench = Bench::new("unplaced", render);
    bench.run("omitted.others", json!({ "shown": true }));
    let data = "(The image data is broken; it was completed or read another way, and a part of the \
                image may be wrong.)";
    let messages = bench.lists();
    assert_eq!(
        messages[2..],
        [
            "# Repaired | 3 defects",
            "~ Fill (2 objects)",
            "(An operand is written against the standard and was read another way.)",
            "~ Fill, Text (2 objects)",
            "(The font or its encoding is broken or not known; some letters may be wrong.)",
            "(Not all their places are known.)",
            "~ Place unknown",
            data,
            "- Engine notes (2)",
            "~ Repaired",
            &format!("({A})"),
            &format!("= ({LACKS})"),
        ]
    );
    bench.run(
        "window.drawer",
        json!({ "id": crate::MESSAGES, "open": true }),
    );
    assert_eq!(
        all_frames(&bench.overlay()),
        [(true, CORNERS(shared), false)]
    );

    bench.go(2);
    let messages = bench.lists();
    assert!(
        messages.contains(&"# Repaired | 2+ defects".to_string()),
        "{messages:#?}"
    );
}

/// the wrench at the page and in Pages stands exactly where "Repaired" has a row: in
/// the triangle's place, or beside the triangle, which keeps its own.
///
///
///
///
#[test]
fn the_wrench_stands_where_repaired_has_a_row() {
    const WHOLE: [f64; 4] = [0.0, 0.0, 100.0, 100.0];
    let fill = fixed_notes(&[A]).with_repairs(
        [repair(Kind::Fill, "operands", A, 10).with_bounds(WHOLE)],
        [],
    );
    let lost = Omission::new(Kind::Fill, "operands", LOST, FILL)
        .at([9, 0], 10)
        .with_bounds(WHOLE);
    let turned = Arc::new(AtomicBool::new(false));
    let mut pages = mended();
    pages.insert(4, fill);
    let later = HashMap::from([(4, PageNotes::default().with_omissions([lost], []))]);
    let render = Noted {
        pages,
        later,
        turned: Arc::clone(&turned),
        ..Noted::default()
    };
    let mut bench = Bench::new("wrench", render);
    let window = bench.window;

    // The signs, told by their outlines, each inside a box of 16 named by its top left corner.
    let (triangle, wrench) = (3, 21);
    let stand = |bench: &Bench, expected: &[(usize, [f64; 2])]| {
        let marks = bench.overlay();
        let stood = signs(&marks);
        assert_eq!(stood.len(), expected.len(), "{stood:?}");
        for (points, (count, [left, top])) in stood.iter().zip(expected) {
            assert_eq!(points.len(), *count, "{points:?}");
            let inside = points
                .iter()
                .all(|[x, y]| (*left..=left + 16.0).contains(x) && (*top..=top + 16.0).contains(y));
            assert!(inside, "{points:?} in the box at {left}, {top}");
        }
    };
    // Whether a press at a point is a sign's, and the pointer over it the arrow.
    let press = |bench: &mut Bench, at: [f64; 2]| {
        let event = PointerEvent {
            kind: PointerKind::Move,
            button: None,
            mods: Mods::default(),
            surface: SurfacePoint { x: at[0], y: at[1] },
            page: None,
        };
        bench.session.pointer(window, &event);
        let arrow = bench.session.omitted_shape(window) == Some(PointerShape::default());
        assert_eq!(
            bench.session.omitted_press(window, at).is_some(),
            arrow,
            "at {at:?}"
        );
        arrow
    };
    let middle = |[left, top]: [f64; 2]| [left + 8.0, top + 8.0];
    // The rows of Pages with a mark: the page, its marks and its tooltip.
    let marked = |bench: &Bench| {
        let rows = bench.content(crate::PAGES).into_iter();
        rows.filter_map(|content| match own(&content) {
            Some(ViewKind::Thumbnails(pages)) => {
                let signs = pages.signs.as_ref()?;
                let marks: Vec<&str> = (signs.marks.iter())
                    .filter_map(|(icon, _, _)| match *icon {
                        WRONG_ICON => Some("!"),
                        REPAIRED_ICON => Some("~"),
                        _ => None,
                    })
                    .collect();
                Some((pages.page as u64, marks.join(" "), bench.say(&signs.tip)))
            }
            _ => None,
        })
        .collect::<Vec<_>>()
    };
    let row = |page: u64, marks: &str, tip: &str| vec![(page, marks.to_string(), tip.to_string())];
    let repaired_tip = "Drawn with repairs: the defects are in Messages.";
    let omitted_tip = "Drawn with omissions: the objects are in Messages.";
    let scale = |bench: &mut Bench, scale: u32| {
        bench.run("view.zoom.set", json!({ "scale": scale }));
    };

    // Page 1, repairs alone: the wrench in the triangle's place.
    scale(&mut bench, 1);
    bench.settle();
    stand(&bench, &[(wrench, [256.0, 78.0])]);
    assert!(press(&mut bench, middle([256.0, 78.0])));
    assert_eq!(marked(&bench), row(1, "~", repaired_tip));

    // Page 2, both: the wrench beside the triangle, right of it, left of it where the area ends.
    bench.go(2);
    stand(
        &bench,
        &[(triangle, [256.0, 78.0]), (wrench, [276.0, 78.0])],
    );
    assert!(press(&mut bench, middle([256.0, 78.0])));
    assert!(press(&mut bench, middle([276.0, 78.0])));
    assert!(!press(&mut bench, [274.0, 86.0]), "between the two");
    assert_eq!(
        marked(&bench),
        row(
            2,
            "! ~",
            "Drawn with omissions and repairs: both are in Messages."
        )
    );
    bench.session.set_area(window, 160.0, 300.0, 1.0);
    bench.settle();
    stand(
        &bench,
        &[(triangle, [136.0, 78.0]), (wrench, [116.0, 78.0])],
    );
    bench.session.set_area(window, 400.0, 300.0, 1.0);
    scale(&mut bench, 8);
    to_corner(&mut bench.session, window, [false, false]);
    bench.settle();
    stand(&bench, &[(triangle, [376.0, 8.0]), (wrench, [356.0, 8.0])]);

    // Page 3, every object of its defect missing: the triangle alone, as ever.
    scale(&mut bench, 1);
    bench.go(3);
    stand(&bench, &[(triangle, [256.0, 78.0])]);
    assert_eq!(marked(&bench), row(3, "!", omitted_tip));

    // Page 1 at scale 8: away from the repairs no sign, before the window settles; there again,
    // the wrench inside the area's corner.
    bench.go(1);
    stand(&bench, &[(wrench, [256.0, 78.0])]);
    scale(&mut bench, 8);
    to_corner(&mut bench.session, window, [true, true]);
    stand(&bench, &[]);
    assert!(!press(&mut bench, [384.0, 16.0]));
    assert_eq!(marked(&bench), []);
    to_corner(&mut bench.session, window, [true, false]);
    stand(&bench, &[(wrench, [376.0, 8.0])]);

    // The notice is kept while the page's set and the sight hold, whatever the pointer does.
    let first = bench.session.repaired(window).expect("the notice");
    press(&mut bench, [100.0, 100.0]);
    let second = bench.session.repaired(window).expect("the notice");
    assert!(Arc::ptr_eq(&first, &second), "made anew");

    // Page 4: a call that leaves the Fill out takes its repair's row and the wrench with it.
    scale(&mut bench, 1);
    bench.go(4);
    stand(&bench, &[(wrench, [256.0, 78.0])]);
    turned.store(true, Ordering::SeqCst);
    // No poll here: it would start the call.
    scale(&mut bench, 8);
    stand(&bench, &[(wrench, [376.0, 8.0])]);
    bench.settle();
    stand(&bench, &[(triangle, [376.0, 8.0])]);
    assert_eq!(marked(&bench), row(4, "!", omitted_tip));
    let messages = bench.messages();
    assert!(
        !messages.iter().any(|line| line.contains("Repaired")),
        "{messages:#?}"
    );
}

/// the engine's answer for a membership dictionary
/// with a visibility expression reaches the window's picture, and its note Messages.
#[test]
fn the_window_draws_by_the_visibility_expression() {
    let file = ifpdf_view_document::testing::expression_pdf();
    let mut bench = Bench::of("expression", Arc::new(EngineRender), &file);
    let view = bench.session.view(bench.window).expect("the view");
    let image = view.shown().expect("the picture");
    let [x, y] = [
        image.raster.0 / 2 - image.region.x,
        image.raster.1 / 2 - image.region.y,
    ];
    let at = (y * image.region.width + x) as usize * 4;
    assert!(image.rgba[at] < 128, "the square is not drawn");

    bench.run("omitted.others", json!({ "shown": true }));
    let messages = bench.messages();
    assert!(
        messages.iter().any(|line| line.contains("/VE")),
        "{messages:#?}"
    );
}

/// The engine's own render of `bytes` with Messages closed.
fn engine_bench(name: &str, bytes: &[u8]) -> Bench {
    Bench::of(name, Arc::new(EngineRender), bytes)
}

fn drawer(bench: &mut Bench, open: bool) {
    let of = json!({ "id": crate::MESSAGES, "open": open });
    bench.run("window.drawer", of);
}

fn fold(bench: &mut Bench, shown: bool) {
    bench.run("omitted.others", json!({ "shown": shown }));
}

/// The rows of the engine's notes: the line, its tooltip and the note a click shows.
fn note_rows(bench: &Bench) -> Vec<(String, Option<String>, Option<Value>)> {
    let lines = bench.messages();
    (bench.content(crate::MESSAGES).iter())
        .filter(|content| !is_places(content))
        .zip(lines)
        .skip_while(|(_, line)| !line.starts_with("- Engine notes"))
        .skip(1)
        .filter_map(|(content, line)| match content {
            Content::Row { tooltip, run, .. } => {
                let run = run.as_ref().map(|run| {
                    assert_eq!(run.id, "notes.show");
                    run.settings.clone()
                });
                Some((line, tooltip.as_ref().map(|tip| bench.say(tip)), run))
            }
            _ => None,
        })
        .collect()
}

/// The walks of the window's page in flight, and whether one is held.
fn walks(bench: &Bench) -> (usize, bool) {
    let running = bench.session.running.iter();
    let view = bench.session.view(bench.window).expect("the view");
    (
        running.filter(|job| job.kind == Job::Geometry).count(),
        bench.session.walk_held(view).is_some(),
    )
}

/// Polls until the walk in flight has landed; what the poll it landed in answered.
fn lands(bench: &mut Bench) -> bool {
    // The guard alone: that the walk runs is asserted each turn.
    let start = crate::hang_tests::start();
    loop {
        start.check("the walk lands");
        assert_eq!(walks(bench), (1, false), "one walk");
        let changed = bench.session.poll(&bench.jobs);
        if walks(bench).1 {
            return changed;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The bold frames: whether dashed, and the corners.
fn strong(bench: &Bench) -> Vec<(bool, [[f64; 2]; 4])> {
    (all_frames(&bench.overlay()).into_iter())
        .filter(|(_, _, strong)| *strong)
        .map(|(dashed, corners, _)| (dashed, corners))
        .collect()
}

fn selected_notes(bench: &Bench) -> Vec<String> {
    (note_rows(bench).into_iter())
        .map(|(line, ..)| line)
        .filter(|line| line.starts_with('>'))
        .collect()
}

fn refused_note(bench: &mut Bench, of: Value) {
    let refused = bench.try_run("notes.show", of.clone());
    assert_eq!(refused.expect_err("no place").code, "notes.place", "{of}");
}

/// the rows of the engine's notes and the walk their layers need. Defects: a page
/// walked with nobody to read it; "Waiting…" left standing once the walk is in, whoever asked for it;
/// "Hidden" or "Place unknown" said of what is not known yet; a row that leads nowhere and runs; a
/// form that every layer drawn shows, told as without a place.
#[test]
fn the_notes_rows_say_where_they_lead() {
    let file = ifpdf_view_document::testing::stray_layers_pdf();
    let words = |bench: &Bench| -> Vec<String> {
        let rows = note_rows(bench).into_iter();
        rows.map(|(line, ..)| line).collect()
    };

    // No walk with Messages closed, nor with "Engine notes" folded, nor of a page whose notes are on
    // no layer.
    let mut bench = engine_bench("stray_rows", &file);
    fold(&mut bench, true);
    bench.settle();
    assert_eq!(walks(&bench), (0, false), "Messages closed");
    fold(&mut bench, false);
    drawer(&mut bench, true);
    bench.settle();
    assert_eq!(walks(&bench), (0, false), "folded");
    let other = ifpdf_view_document::testing::devicen_sc_pdf();
    let mut other = engine_bench("no_layers", &other);
    drawer(&mut other, true);
    fold(&mut other, true);
    other.settle();
    assert!(!words(&other).is_empty());
    assert_eq!(walks(&other), (0, false), "no note on a layer");

    // Unfolded: one walk, and till it lands no place of a layer is known.
    fold(&mut bench, true);
    bench.session.poll(&bench.jobs);
    let waiting = note_rows(&bench);
    assert_eq!(waiting.len(), 7);
    for (line, _, run) in &waiting[..6] {
        assert!(line.ends_with("(Waiting…)") && run.is_none(), "{line}");
    }
    assert!(lands(&mut bench), "the landing draws the rows anew");
    bench.settle();
    assert_eq!(walks(&bench), (0, true));
    let stray = ifpdf_view_document::testing::STRAY_NAME;
    let row = |line: &str, tip: Option<&str>, note: Option<usize>| {
        let run = note.map(|note| json!({ "page": 1, "note": note }));
        (line.to_string(), tip.map(str::to_string), run)
    };
    assert_eq!(
        note_rows(&bench),
        [
            row("Layer “Dieline”", Some("Object 5 0"), Some(1)),
            row("Layer “Empty” (Place unknown)", Some("Object 6 0"), None),
            row("Layer “Off” (Hidden)", Some("Object 7 0"), None),
            row("Object 8 0", None, Some(4)),
            row(
                &format!("Layer “{stray}” (Hidden)"),
                Some("Object 10 0"),
                None
            ),
            row("Object 12 0", None, Some(6)),
            row("Form XObject (Object 11 0)", None, Some(7)),
        ]
    );

    // Whether an object is a form only the file information tells.
    let view = bench.session.view(bench.window).expect("the view");
    let id = view.document().expect("a document");
    let known = (bench.session.info.insert(id, InfoState::Reading)).expect("read");
    assert_eq!(
        note_rows(&bench)[6],
        row("Object 11 0 (Waiting…)", Some("Object 11 0"), None)
    );
    bench.session.info.insert(id, known);

    // Page 2: its form stands under a layer that is off; switched on, the form is on the page as
    // shown, though not in print.
    bench.go(2);
    assert_eq!(
        words(&bench),
        ["Layer “Dieline”", "Form XObject (Object 11 0) (Hidden)"]
    );
    bench.run("layer.visible", json!({ "layer": "9 0", "on": true }));
    bench.settle();
    assert_eq!(
        note_rows(&bench)[1],
        (
            "Form XObject (Object 11 0)".to_string(),
            None,
            Some(json!({ "page": 2, "note": 2 }))
        )
    );
    // With every layer drawn it stands on the page, and the engine has no word of the layers.
    bench.run("layer.all", json!({}));
    bench.settle();
    let form = json!({ "page": 2, "note": 1 });
    assert_eq!(
        note_rows(&bench),
        [("Form XObject (Object 11 0)".to_string(), None, Some(form))]
    );

    // The gauge asked for the walk, the fold was opened after: it lands for the rows all the same. A
    // refused one says so in the rows alone.
    let mut bench = engine_bench("stray_gauge", &file);
    (bench.registrar.give_points(&mut bench.session)).expect("what the tools read");
    drawer(&mut bench, true);
    bench.run("tool.pick", json!({ "id": crate::gauge::GAUGE }));
    bench.session.poll(&bench.jobs);
    assert_eq!(walks(&bench), (1, false), "the gauge's walk");
    // Stopped, it waits, but not for the rows.
    bench.run("view.draw.stop", json!({}));
    (bench.session.running).retain(|job| job.kind != Job::Geometry);
    let view = bench.session.view(bench.window).expect("the view");
    let generation = view.geometry.generation;
    let stopped = Err(JobError::Stopped);
    (bench.session).apply_geometry(bench.window, generation, stopped);
    bench.session.poll(&bench.jobs);
    assert_eq!(walks(&bench), (0, false), "stopped");
    fold(&mut bench, true);
    bench.session.poll(&bench.jobs);
    assert!(lands(&mut bench), "the landing draws the rows anew");
    let view = bench.session.view(bench.window).expect("the view");
    let generation = view.geometry.generation;
    let refused = Err(JobError::Failed(Error::new("draw.page")));
    assert!((bench.session).apply_geometry(bench.window, generation, refused));
    assert_eq!(words(&bench)[0], "Layer “Dieline” (Place unknown)");
    let view = bench.session.view(bench.window).expect("the view");
    assert!(view.message().is_none(), "no word in the window's message");
}

/// a click on a note with places of its own. Defects: a placement of a form that is off
/// the page or not drawn in the turn; a frame without its row; the place of a layer on the page shown
/// taken for that on another page.
#[test]
fn a_note_leads_to_its_layer_or_form() {
    let file = ifpdf_view_document::testing::stray_layers_pdf();
    let mut bench = engine_bench("stray_click", &file);
    drawer(&mut bench, true);
    let [one, two] = [
        ("1 of 2", [60.0, 120.0, 100.0, 150.0]),
        ("2 of 2", [120.0, 120.0, 160.0, 150.0]),
    ];
    let (stay, next) = (Value::Null, json!("next"));
    for (go, (turn, bounds)) in [(&next, one), (&stay, one), (&next, two), (&next, one)] {
        bench.run("notes.show", json!({ "note": 7, "go": go }));
        bench.settle();
        assert_eq!(strong(&bench), [(true, CORNERS(bounds))], "{turn}");
        assert_eq!(
            selected_notes(&bench),
            [format!(">Form XObject (Object 11 0) ({turn})")]
        );
    }

    bench.run("notes.show", json!({ "page": 1, "note": 1 }));
    assert_eq!(
        all_frames(&bench.overlay()),
        [(true, CORNERS([20.0, 20.0, 190.0, 180.0]), true)]
    );
    assert_eq!(selected_notes(&bench), [">Layer “Dieline”"]);
    fold(&mut bench, false);
    assert_eq!(all_frames(&bench.overlay()), []);

    fold(&mut bench, true);
    refused_note(&mut bench, json!({ "note": 2 }));
    refused_note(&mut bench, json!({ "note": 8 }));
    bench.go(2);
    refused_note(&mut bench, json!({ "page": 1, "note": 1 }));
}

/// a click on a note with a mark, all of one code and one text. Defects: the note of
/// one stream leading to an object of another; a note's place in its list taken for a record's; a
/// repair counted to the stream it paints in, not to its cause's; the turn standing on the first
/// object, or a defect opened at its first; the objects the engine only counted left out of the turn's
/// number; a click on the note that stays, for its row has no buttons.
#[test]
fn a_marked_note_leads_to_its_own_objects() {
    let one = |stream: u32, offset: u64, left: f64| {
        Omission::new(Kind::Image, "image_data", FIXED, A)
            .at([stream, 0], offset)
            .with_bounds([left, 10.0, left + 8.0, 18.0])
    };
    let mended = |cause: u32, offset: u64, left: f64| {
        Repair::new(Kind::Fill, "operands", FIXED, A)
            .at([8, 0], offset)
            .caused([cause, 0], offset)
            .with_bounds([left, 60.0, left + 8.0, 68.0])
    };
    let notes = [9, 4, 10, 8, 7].map(|object| PageNote::new(FIXED, A, Some([object, 0])));
    let page = PageNotes::new(notes)
        .with_omissions(
            [
                one(7, 1, 10.0),
                one(8, 1, 30.0),
                one(4, 1, 50.0).with_object([10, 0]),
                one(8, 2, 70.0),
            ],
            [],
        )
        .with_repairs([mended(8, 30, 20.0), mended(4, 40, 40.0)], []);
    // Page 2: one defect, with all the objects the engine lists of it and more it only counted.
    let listed = 128;
    let many = PageNotes::new([PageNote::new(FIXED, A, Some([4, 0]))]).with_repairs(
        (0..listed).map(|at| mended(4, at, 40.0)),
        [("operands".to_string(), 5)],
    );
    let render = Noted {
        pages: HashMap::from([(1, page), (2, many)]),
        ..Noted::default()
    };
    let mut bench = Bench::new("marked_notes", render);
    drawer(&mut bench, true);
    fold(&mut bench, true);
    let left_out = |left: f64| (false, CORNERS([left, 10.0, left + 8.0, 18.0]));
    let repaired = |left: f64| (true, CORNERS([left, 60.0, left + 8.0, 68.0]));
    // The note, the object it opens, and its row then.
    for (note, opens, row) in [
        (4, left_out(30.0), "8 0 (1 of 3)"),
        (4, left_out(70.0), "8 0 (2 of 3)"),
        (4, repaired(20.0), "8 0 (3 of 3)"),
        (4, left_out(30.0), "8 0 (1 of 3)"),
        (5, left_out(10.0), "7 0"),
        (3, left_out(50.0), "10 0"),
        (2, repaired(40.0), "4 0"),
        (2, repaired(40.0), "4 0"),
    ] {
        bench.run("notes.show", json!({ "note": note }));
        bench.settle();
        assert_eq!(strong(&bench), [opens], "note {note}, {row}");
        assert_eq!(selected_notes(&bench), [format!(">! ~ Object {row}")]);
    }
    for (go, row) in [("previous", "4 0"), ("next", "4 0")] {
        bench.run("notes.show", json!({ "note": 2, "go": go }));
        assert_eq!(selected_notes(&bench), [format!(">! ~ Object {row}")]);
    }
    bench.run("notes.show", json!({ "note": 4 }));
    bench.run("notes.show", json!({ "note": 4, "go": "previous" }));
    assert_eq!(selected_notes(&bench), [">! ~ Object 8 0 (3 of 3)"]);
    let of_nine = &note_rows(&bench)[0];
    assert_eq!(of_nine.0, "! ~ Object 9 0 (Place unknown)");
    assert!(of_nine.2.is_none());
    refused_note(&mut bench, json!({ "note": 1 }));
    bench.go(2);
    bench.run("notes.show", json!({ "note": 1 }));
    assert_eq!(
        selected_notes(&bench),
        [format!(">~ Object 4 0 (1 of {listed}+)")]
    );

    // A note without an object leads to the record of no note's.
    let mut bench = Bench::new("noted_click", noted());
    drawer(&mut bench, true);
    bench.go(3);
    bench.run("notes.show", json!({ "page": 3, "note": 2 }));
    assert!(bench.messages().contains(&">! Stroke".to_string()));
}

/// the rows of the notes that concern objects drawn as written, and a click on them.
/// Defects: a note told as a repair; the turn stuck; a row named after the content stream; an empty
/// form dropped on the way to the frame; a cut list told as whole.
#[test]
fn a_note_leads_to_the_objects_it_is_about() {
    let file = ifpdf_view_document::testing::noted_pdf();
    let mut bench = engine_bench("noted_objects", &file);
    drawer(&mut bench, true);
    fold(&mut bench, true);
    let row = |page: usize, note: usize, line: &str, stream: &str| {
        let run = json!({ "page": page, "note": note });
        (line.to_string(), Some(stream.to_string()), Some(run))
    };
    // Nothing of them is a repair: no heading, no part of the status line, no sign, no thin frame.
    let clean = |bench: &Bench, page: usize| {
        let messages = bench.messages();
        let told = messages.iter().any(|line| line.contains("Repaired"));
        assert!(!told, "page {page}: {messages:#?}");
        assert_eq!(status(bench), None, "page {page}");
        let marks = bench.overlay();
        assert!(signs(&marks).is_empty(), "page {page}");
        let thin = all_frames(&marks).into_iter().filter(|(.., bold)| !bold);
        assert_eq!(thin.count(), 0, "page {page}");
    };
    // The note clicked, the box its frame then stands round, and its row.
    let click = |bench: &mut Bench, note: usize, bounds: [f64; 4], line: &str| {
        bench.run("notes.show", json!({ "note": note, "go": "next" }));
        bench.settle();
        assert_eq!(strong(bench), [(true, CORNERS(bounds))], "{line}");
        assert_eq!(selected_notes(bench), [line]);
    };

    let rows = [
        row(1, 1, "Fill", "Object 7 0"),
        row(1, 2, "Fill", "Object 11 0"),
    ];
    assert_eq!(note_rows(&bench), rows);
    clean(&bench, 1);
    for (left, turn) in [(20.0, "1 of 3"), (60.0, "2 of 3"), (100.0, "3 of 3")] {
        let bounds = [left, 20.0, left + 30.0, 50.0];
        click(&mut bench, 1, bounds, &format!(">Fill ({turn})"));
    }
    click(&mut bench, 1, [20.0, 20.0, 50.0, 50.0], ">Fill (1 of 3)");
    click(&mut bench, 2, [140.0, 20.0, 170.0, 50.0], ">Fill");
    clean(&bench, 1);

    bench.go(2);
    let rows = [row(2, 1, "Form XObject", "Object 8 0")];
    assert_eq!(note_rows(&bench), rows);
    let line = [60.0, 100.0, 140.0, 100.0];
    click(&mut bench, 1, line, ">Form XObject (1 of 2)");
    click(&mut bench, 1, [30.0; 4], ">Form XObject (2 of 2)");
    clean(&bench, 2);

    bench.go(3);
    let rows = [row(3, 1, "Form XObject (Object 12 0)", "Object 9 0")];
    assert_eq!(note_rows(&bench), rows);
    clean(&bench, 3);

    // As many as the engine lists of one text, and more it only counted.
    let object = |at: u32| {
        let left = f64::from(at % 16) * 5.0;
        repair(Kind::Fill, "test_operator", A, u64::from(at))
            .caused([4, 0], 0)
            .with_bounds([left, 10.0, left + 4.0, 14.0])
    };
    let many = PageNotes::new([PageNote::new(FIXED, A, Some([4, 0]))])
        .with_noted((0..128).map(object), [("test_operator".to_string(), 5)]);
    let render = Noted {
        pages: HashMap::from([(1, many)]),
        ..Noted::default()
    };
    let mut bench = Bench::new("noted_many", render);
    drawer(&mut bench, true);
    bench.run("notes.show", json!({ "note": 1 }));
    assert_eq!(selected_notes(&bench), [">Fill (1 of 128+)"]);
}

/// The heading of "Not Drawn" in Messages and the line under it.
fn not_drawn(bench: &Bench) -> [String; 2] {
    let lines = bench.messages();
    let at = (lines
        .iter()
        .position(|line| line.starts_with("# Not Drawn")))
    .expect("the heading");
    [lines[at].clone(), lines[at + 1].clone()]
}

/// A page's part where nothing is missing, and one no call looked at, after a stop and after a
/// refusal.
const NONE: [&str; 2] = [
    "# Not Drawn | None",
    "(Everything the window shows is drawn.)",
];
const STOPPED: [&str; 2] = [
    "# Not Drawn | Not known",
    "(This part of the page was not drawn at this zoom, so objects may be missing. Move the page \
     or change the zoom to draw it.)",
];
const REFUSED: [&str; 2] = [
    "# Not Drawn | Not known",
    "(This part of the page was not drawn at this zoom, so objects may be missing.)",
];

/// A bench over a [`Staged`] stub, a corner of page 4, which has no notes, drawn at a high zoom.
fn staged(name: &str) -> (Bench, Arc<Staged>) {
    let stub = Arc::new(Staged::default());
    let file = ifpdf_view_document::testing::omissions_pdf();
    let mut bench = Bench::of(name, stub.clone(), &file);
    bench.session.set_call_rule(crate::CallRule::Tiles);
    bench.go(4);
    bench.run("view.zoom.set", json!({ "scale": 32.0 }));
    to_corner(&mut bench.session, bench.window, [false, false]);
    bench.settle();
    (bench, stub)
}

/// Polls until a call of the stub waits and `also` holds.
fn until_waits(bench: &mut Bench, stub: &Staged, also: impl Fn(&crate::View) -> bool) {
    let start = crate::hang_tests::start();
    loop {
        bench.session.poll(&bench.jobs);
        let view = bench.session.view(bench.window).expect("a view");
        if stub.waiting.load(Ordering::SeqCst) > 0 && also(view) {
            return;
        }
        start.check("a call waits");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// after a stop or a refusal "None" is said only of a part of
/// the page a call has looked at. Defects: `Stopped` stands for a finished drawing and for one
/// never made; a page with no notes taken for a clean one, or for one that waits; the words made
/// from the bare state, so that the margin's call silences what the window knows.
#[test]
fn none_is_said_of_a_place_a_call_looked_at() {
    let (mut bench, stub) = staged("looked-at");
    let window = bench.window;
    assert_eq!(not_drawn(&bench), NONE, "drawn");
    bench.run("view.draw.stop", json!({}));
    assert_eq!(
        bench.session.view(window).unwrap().state(),
        &DrawState::Stopped
    );
    assert_eq!(not_drawn(&bench), NONE, "a stop of a finished drawing");

    stub.set(Stage::Wait);
    to_corner(&mut bench.session, window, [true, true]);
    until_waits(&mut bench, &stub, |_| true);
    bench.run("view.draw.stop", json!({}));
    assert_eq!(not_drawn(&bench), STOPPED, "a new part, stopped");

    stub.set(Stage::Fail);
    to_corner(&mut bench.session, window, [true, false]);
    bench.settle();
    let state = bench.session.view(window).unwrap().state().clone();
    assert!(matches!(state, DrawState::Refused(_)), "{state:?}");
    assert_eq!(not_drawn(&bench), REFUSED, "a new part, refused");

    stub.set(Stage::Wait);
    bench.run("view.page.go", json!({ "page": 5 }));
    until_waits(&mut bench, &stub, |_| true);
    bench.run("view.draw.stop", json!({}));
    assert_eq!(not_drawn(&bench), STOPPED, "a page never drawn");

    let stub = Staged::default();
    stub.set(Stage::NoSize);
    let file = ifpdf_view_document::testing::omissions_pdf();
    let bench = Bench::of("no-size", Arc::new(stub), &file);
    assert_eq!(not_drawn(&bench), REFUSED, "a page refused at its size");

    // The margin's call in flight, the window's cells drawn.
    let (mut bench, stub) = staged("margin");
    to_corner(&mut bench.session, window, [true, true]);
    let view = bench.session.view(window).unwrap();
    let side = (SIDE * f64::from(view.ppi()) / 72.0).ceil() as u32;
    let field = ifpdf_view_drawing::Field::page((side, side));
    let seen = view
        .visible(&field, view.ppi())
        .expect("a part of the page");
    stub.set(Stage::Seen(seen));
    until_waits(&mut bench, &stub, |view| !view.drawing());
    let state = bench.session.view(window).unwrap().state();
    assert_eq!(state, &DrawState::Drawing);
    assert_eq!(not_drawn(&bench), NONE, "the margin's call in flight");
    bench.run("view.draw.stop", json!({}));
    assert_eq!(not_drawn(&bench), NONE, "the margin's call stopped");
}

/// a rough picture alone tells nothing of what is missing. Defect:
/// its tiles counted, though the notes of its calls are dropped.
#[test]
fn a_rough_call_has_not_looked() {
    let (mut bench, stub) = staged("rough-alone");
    bench.session.set_rough(true);
    stub.set(Stage::RoughAlone);
    to_corner(&mut bench.session, bench.window, [true, true]);
    until_waits(&mut bench, &stub, |view| view.shown_k() == ROUGH_K);
    bench.run("view.draw.stop", json!({}));
    assert_eq!(not_drawn(&bench), STOPPED);
}

/// Document says that not everything was read, the engine's words
/// in the line's tooltip, and Fonts of the same file says nothing. Defect: the row made in what the
/// two drawers share.
#[test]
fn document_says_what_was_not_read() {
    let undecodable = ifpdf_view_document::testing::Embedded::Undecodable;
    let file = ifpdf_view_document::testing::intents_pdf(&[("GTS_PDFX", undecodable)]);
    let mut bench = Bench::of("partly", Arc::new(Noted::default()), &file);
    let id = bench
        .session
        .view(bench.window)
        .and_then(crate::View::document);
    let Some(InfoState::Ready(info)) = id.and_then(|id| bench.session.file_info(id)) else {
        panic!("the information is read");
    };
    let gaps: Vec<String> = info.gaps().collect();
    let partly = "The file was not read in full";
    let expected = [(partly.to_string(), gaps.join("\n"))];
    assert_eq!(tipped(&bench, crate::DOCUMENT), expected);
    assert_eq!(tipped(&bench, crate::FONTS), []);
    assert_eq!(info_notes(&mut bench), [partly]);
}

/// The notes on the file's information in Messages, which `remarks.list` gives with the same words.
fn info_notes(bench: &mut Bench) -> Vec<String> {
    let list = listed(bench);
    let notes = (list["remarks"].as_array().expect("a list").iter())
        .filter(|remark| remark["level"] == "note")
        .map(|remark| remark["text"].as_str().expect("a text").to_string());
    let notes = Vec::from_iter(notes);
    let rows = bench.content(crate::MESSAGES);
    let shown = rows
        .iter()
        .map(Content::told)
        .filter_map(|row| match row {
            Content::Whole(text) => Some(bench.say(text)),
            _ => None,
        })
        .filter(|text| notes.contains(text));
    let shown = Vec::from_iter(shown);
    assert_eq!(shown, notes, "Messages and the list");
    notes
}

/// Messages and `remarks.list` say why the file's information was not read, or its output intents,
/// and nothing of a file read whole. Defects: a state left out; a note on a clean file.
#[test]
fn messages_say_why_the_information_was_not_read() {
    let file = ifpdf_view_document::testing::info_pdf();
    let mut bench = Bench::of("info-notes", Arc::new(Noted::default()), &file);
    assert_eq!(info_notes(&mut bench), [""; 0], "read whole");
    let id = (bench.session.view(bench.window))
        .and_then(crate::View::document)
        .expect("the document");
    let refused = || ifpdf_view_document::Refused {
        code: "pdf.malformed".to_string(),
        message: "a loop".to_string(),
    };
    let read = |change: fn(&mut ifpdf_view_document::FileInfo, ifpdf_view_document::Refused)| {
        let mut info = (Document::open(file.clone()).expect("the file opens")).info(&Cancel::new());
        change(&mut info, refused());
        InfoState::Ready(Arc::new(info))
    };
    for (state, says) in [
        (
            InfoState::Failed(crate::Error::new("info.read").arg("reason", "a loop")),
            "The file information could not be read: a loop.",
        ),
        (
            read(|info, refused| info.report = Err(refused)),
            "The file information could not be read: the data is damaged.",
        ),
        (
            read(|info, refused| info.intents_refused = Some(refused)),
            "Output intent: could not be read: the data is damaged",
        ),
    ] {
        bench.session.info.insert(id, state);
        assert_eq!(info_notes(&mut bench), [says]);
    }
}

/// The lines of `panel` with a tooltip, each with it.
fn tipped(bench: &Bench, panel: &str) -> Vec<(String, String)> {
    (bench.content(panel).iter())
        .filter_map(|row| match row {
            Content::Tipped { label, tip, .. } => Some((bench.say(label), bench.say(tip))),
            _ => None,
        })
        .collect()
}

/// a refused part says why in words, and the engine's text of it stays in the tooltip of
/// Document's line alone, once, also where a note tells it in more words. Defects: the reason gone
/// from the sentence and nowhere else; a refusal without a note leaves no line.
#[test]
fn document_keeps_the_engines_text_of_a_refusal() {
    let file = ifpdf_view_document::testing::info_pdf();
    let mut bench = Bench::of("refused-parts", Arc::new(Noted::default()), &file);
    let id = (bench.session.view(bench.window))
        .and_then(crate::View::document)
        .expect("the document");
    let read = (Document::open(file).expect("the file opens")).info(&Cancel::new());
    let refused = |message: &str| ifpdf_view_document::Refused {
        code: "pdf.malformed".to_string(),
        message: message.to_string(),
    };
    let partly = "The file was not read in full".to_string();
    let mut show = |info| {
        let info = InfoState::Ready(Arc::new(info));
        bench.session.info.insert(id, info);
        let labels = |panel| {
            let labels = bench
                .content(panel)
                .into_iter()
                .filter_map(|row| match row {
                    Content::Label(label) => Some(bench.say(&label)),
                    Content::Value { label, value } => {
                        Some(format!("{}: {}", bench.say(&label), bench.say(&value)))
                    }
                    _ => None,
                });
            Vec::from_iter(labels)
        };
        let shown = [crate::DOCUMENT, crate::FONTS].map(labels);
        assert_eq!(tipped(&bench, crate::FONTS), []);
        (shown, tipped(&bench, crate::DOCUMENT))
    };

    let mut whole = read.clone();
    whole.claims = Err(refused("a loop"));
    whole.report = Err(refused("a loop"));
    whole.layers = Err(refused("a loop"));
    let ([document, fonts], tip) = show(whole);
    assert_eq!(tip, [(partly.clone(), "a loop".to_string())]);
    let words = "could not be read: the data is damaged";
    for part in [
        "PDF/X claim",
        "Output intent",
        "Color spaces",
        "Profiles of objects",
    ] {
        let line = format!("{part}: {words}");
        assert!(document.contains(&line), "{line}: {document:#?}");
    }
    assert_eq!(fonts, [format!("The fonts {words}")]);

    let mut layers = read;
    layers.layers = Err(refused("no /D"));
    let note = "/OCProperties is refused (no /D): read as absent";
    let report = layers.report.as_mut().expect("the report stands");
    report.notes = vec![ifpdf_view_document::info::Note {
        page: None,
        code: "pdf.malformed".into(),
        text: note.to_string(),
    }];
    assert_eq!(show(layers).1, [(partly, note.to_string())]);
}





#[test]
fn the_pages_not_read_say_why() {
    let file = ifpdf_view_document::testing::info_pdf();
    let mut bench = Bench::of("pages-unread", Arc::new(Noted::default()), &file);
    let texts: Vec<String> = (1..=11).map(|n| format!("the text {n}")).collect();
    let mut info = (Document::open(file).expect("the file opens")).info(&Cancel::new());
    let report = info.report.as_mut().expect("the report stands");
    report.data.unread = vec![[2, 2], [4, 5]];
    report.notes = (texts.iter())
        .map(|text| ifpdf_view_document::info::Note {
            page: Some(2),
            code: "pdf.malformed".into(),
            text: text.clone(),
        })
        .collect();
    let id = (bench.session.view(bench.window))
        .and_then(crate::View::document)
        .expect("the document");
    bench
        .session
        .info
        .insert(id, InfoState::Ready(Arc::new(info)));

    let unread = "Pages not read: 2, 4–5. The lists are incomplete.".to_string();
    let why = format!("{unread}\n{}\n… and 1 more", texts[..10].join("\n"));
    assert_eq!(tipped(&bench, crate::DOCUMENT), [(unread.clone(), why)]);
    let bare = (bench.content(crate::DOCUMENT).iter())
        .any(|row| matches!(row, Content::Label(label) if bench.say(label) == unread));
    assert!(!bare, "the same line twice");
    assert_eq!(info_notes(&mut bench), [unread]);
}

/// `remarks.list` of `bench`, with the texts of its registrar.
fn listed(bench: &mut Bench) -> Value {
    let mut cx = RunContext::new(&mut bench.session, Some(bench.window), &bench.jobs)
        .with_texts(bench.registrar.text_tables());
    let registry = bench.registrar.registry();
    (registry.run_json(&mut cx, "remarks.list", json!({}))).expect("the list")
}

/// the remarks as data, in English and in the order of Messages
/// whatever the window's language, a place `remarks.show` goes to. Defects: the window's language in
/// a program's answer; numbers that do not match.
#[test]
fn the_remarks_are_listed_in_english() {
    use ifpdf_view_document::testing::{Embedded, cmyk_profile, intents_page_pdf};

    let of = |name: &str| Embedded::Profile(cmyk_profile(name));
    let intents = [
        ("GTS_PDFX", "Custom", of("Press")),
        ("GTS_PDFA1", "Custom", of("Shop")),
    ];
    let file = intents_page_pdf(&intents, "<< >>", "0.2 0.5 0.8 rg 0 0 9 9 re f", Vec::new());
    let mut bench = Bench::of("listed", Arc::new(Noted::default()), &file);
    // The texts of Messages under the words of their levels, in English too.
    let shown: Vec<String> = (bench.content(crate::MESSAGES).iter())
        .map(Content::told)
        .filter_map(|row| match row {
            Content::Whole(text) => Some(bench.say(text)),
            _ => None,
        })
        .collect();
    bench.run("app.language", json!({ "language": "ru" }));
    let list = listed(&mut bench);
    assert_eq!(
        (&list["known"], &list["failed"]),
        (&json!(true), &json!(false))
    );
    let remarks = list["remarks"].as_array().expect("a list");
    assert_eq!(remarks.len(), 2, "{list}");
    for (at, remark) in remarks.iter().enumerate() {
        assert_eq!(remark["remark"], at + 1);
        assert_eq!(remark["level"], "warning");
        assert_eq!(remark["text"], shown[at]);
    }

    let mut bench = Bench::new("listed-places", Noted::default());
    let (one, two) = ([10.0, 10.0, 30.0, 30.0], [50.0, 10.0, 80.0, 40.0]);
    let remarks = [
        (Level::Error, &[(1, one)][..]),
        (Level::Warning, &[(4, two)]),
    ];
    remark(&mut bench, &remarks);
    let list = listed(&mut bench);
    let warned = &list["remarks"][1];
    assert_eq!(warned["places"], json!([{ "page": 4, "bounds": two }]));
    bench.run("remarks.show", json!({ "remark": warned["remark"] }));
    bench.settle();
    assert_eq!(bench.session.view(bench.window).unwrap().page(), 4);
}
