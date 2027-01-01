//! The profile an extension gives for the document in a window:
//! made pages drawn by the engine. What a window shows under a given profile is held against
//! what it shows of the same page with that profile as its output intent.

use std::sync::atomic::AtomicBool;

use ifpdf_view_document::testing::{
    WIDE_INKS, cmyk_profile, fields_for_pdf, icc_stream, made_csv, objects_pages_pdf,
    pale_cmyk_profile, printed_pdf, profile_of, profile_of_black, separation, wide_profile,
};
use ifpdf_view_document::{ColorWalk, FileInfo, WalkEnd, WalkStop};
use ifpdf_view_drawing::{
    Drawn, EngineRender, OwnColor, PageBoxes, PageNotes, WideColor, output_key, output_profile,
    tile_cells,
};
use ifpdf_view_extension as wire;

use super::inks::{Latch, points};
use super::over::pick;
use super::profiles::hold;
use super::*;

use crate::session::object_profiles::{APP_PROFILES, PROFILES_USED};
use crate::{Invocation, Near, Origin, PAGES, WindowRequest};

/// the objects of a page an extension leaves out, by the hand and the engine of these tests.
#[path = "paints_out_tests.rs"]
mod paints_out;

/// The extension the tests give by where no guest is asked.
const GIVER: &str = "giver";

/// What an [`Engine`] holds at its latch.
#[derive(Clone, Copy, Default, PartialEq)]
enum Held {
    #[default]
    Nothing,
    /// The gathering of the information.
    Info,
    /// The walk of the pages.
    Walk,
    /// The first composite of page 2, the last of its picture in small.
    Small,
}

/// The engine: the profile of each call for a picture, the pages walked, and what is held.
#[derive(Default)]
struct Engine {
    /// The [`output_key`] of the calls for plates, composites and tints.
    asked: Mutex<Vec<Option<[u8; 32]>>>,
    /// The page of each call for plates, and how it is drawn.
    drawn: Mutex<Vec<(usize, Drawn)>>,
    plates: AtomicUsize,
    /// The cells of each call for plates.
    cells: Mutex<Vec<usize>>,
    /// How often the information was gathered.
    gathered: AtomicUsize,
    walked: Mutex<Vec<u32>>,
    held: Mutex<Held>,
    /// Something waits at the latch, or did.
    entered: AtomicBool,
    latch: Latch,
}

impl Engine {
    fn holding(held: Held) -> Arc<Engine> {
        let engine = Engine::default();
        engine.hold(held);
        Arc::new(engine)
    }

    fn hold(&self, held: Held) {
        *self.held.lock().unwrap() = held;
    }

    fn passes(&self, held: Held) {
        if *self.held.lock().unwrap() == held {
            self.entered.store(true, Ordering::SeqCst);
            self.latch.wait();
        }
    }

    fn entered(&self) -> bool {
        self.entered.load(Ordering::SeqCst)
    }

    fn notes(&self, output: Option<[u8; 32]>) {
        self.asked.lock().unwrap().push(output);
    }

    fn plates_asked(&self) -> usize {
        self.plates.load(Ordering::SeqCst)
    }

    /// The cells of each call for plates since the last look.
    fn cells_asked(&self) -> Vec<usize> {
        std::mem::take(&mut self.cells.lock().unwrap())
    }

    /// The pages walked, in order.
    fn walks(&self) -> Vec<u32> {
        let mut walked = self.walked.lock().unwrap().clone();
        walked.sort_unstable();
        walked
    }
}

/// Lets go what an engine holds, a failed test's too: it goes before the bench.
struct LetGo(Arc<Engine>);

impl Drop for LetGo {
    fn drop(&mut self) {
        self.0.latch.open();
    }
}

impl Render for Engine {
    fn plates(&self, document: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        Ok(self.plates_noted(document, request)?.0)
    }

    fn plates_noted(
        &self,
        document: &Document,
        request: &PlatesRequest,
    ) -> Result<(Vec<Tile>, PageNotes), DrawError> {
        self.plates.fetch_add(1, Ordering::SeqCst);
        self.notes(request.drawn.output);
        (self.drawn.lock().unwrap()).push((request.page, request.drawn.clone()));
        let raster = self.raster(document, request.page, request.ppi)?;
        let cells = tile_cells(request.region, raster)?.len();
        self.cells.lock().unwrap().push(cells);
        EngineRender.plates_noted(document, request)
    }

    fn composite(
        &self,
        d: &Document,
        t: &Tile,
        s: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        self.notes(output_key(d));
        let composite = EngineRender.composite(d, t, s);
        if t.key.page == 2 && !self.entered() {
            self.passes(Held::Small);
        }
        composite
    }

    fn tints(&self, d: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
        self.notes(output_key(d));
        EngineRender.tints(d, equivalent)
    }

    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
        EngineRender.from_lab(lab)
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        EngineRender.to_lab(color)
    }

    fn size(&self, d: &Document, page: usize) -> Result<[f64; 2], DrawError> {
        EngineRender.size(d, page)
    }

    fn raster(&self, d: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        EngineRender.raster(d, page, ppi)
    }

    fn boxes(&self, d: &Document, page: usize) -> Result<PageBoxes, DrawError> {
        EngineRender.boxes(d, page)
    }

    fn info(&self, document: &Document, cancel: &Cancel) -> FileInfo {
        self.gathered.fetch_add(1, Ordering::SeqCst);
        let info = document.info_for(output_profile(document), cancel);
        self.passes(Held::Info);
        info
    }

    fn color_walk(
        &self,
        walk: &ColorWalk,
        pages: &[u32],
        stop: &WalkStop,
        ended: &(dyn Fn(u32, WalkEnd) + Sync),
    ) {
        self.passes(Held::Walk);
        let told = |page, end| {
            self.walked.lock().unwrap().push(page);
            ended(page, end);
        };
        EngineRender.color_walk(walk, pages, stop, &told);
    }
}

/// The given profile, the file's own, and one that is neither.
fn profiles() -> [Vec<u8>; 3] {
    [
        cmyk_profile("Press"),
        pale_cmyk_profile("File"),
        profile_of_black("Other", 0.5),
    ]
}

/// Two pages for print by `intent`, whose bytes alone tell one such file from another. Page 1 has
/// fields side by side: an object with the profile Press, one with Other, RGB, the spot ink "Spot" on
/// a layer, and DeviceCMYK. Page 2 has the one with Press, without black, beside a white in RGB, so that black is in
/// use there only where that object is converted. The pages are cut by a crop box.
fn sheet(intent: &[u8]) -> Vec<u8> {
    let [press, _, other] = profiles();
    let catalog = "/OutputIntents [<< /Type /OutputIntent /S /GTS_PDFX \
                   /OutputConditionIdentifier (Custom) /DestOutputProfile 3 0 R >>] \
                   /OCProperties << /OCGs [6 0 R] /D << /Order [6 0 R] >> >>";
    let objects = vec![
        icc_stream(intent),
        icc_stream(&press),
        icc_stream(&other),
        b"<< /Type /OCG /Name (Extra) >>".to_vec(),
    ];
    let resources = format!(
        "<< /ColorSpace << /P0 [/ICCBased 4 0 R] /P1 [/ICCBased 5 0 R] /S {} >> \
         /Properties << /L 6 0 R >> >>",
        separation("Spot", [0.0, 0.6, 0.9, 0.0])
    );
    let first = "/P0 cs 0.2 0.4 0.6 0 sc 0 0 40 100 re f /P1 cs 0.3 0.1 0.5 0.1 sc 40 0 40 100 re f \
                 0.2 0.5 0.8 rg 80 0 40 100 re f /OC /L BDC /S cs 0.7 sc 120 0 40 100 re f EMC \
                 0.1 0.2 0.3 0.4 k 160 0 40 100 re f";
    let second = "/P0 cs 0.6 0.4 0.2 0 sc 0 0 200 100 re f 1 1 1 rg 0 0 20 20 re f";
    let page = |content: &str| {
        let crop = "/CropBox [0 0 200 90]".to_string();
        [crop, resources.clone(), content.to_string()]
    };
    objects_pages_pdf(catalog, objects, &[page(first), page(second)])
}

/// What a guest of these tests is told to do and heard.
#[derive(Default)]
struct Desk {
    /// What its command gives; nothing takes back.
    gives: Option<wire::ProfileFile>,
    /// What its next command answers with in place of that.
    on_open: Option<wire::Effect>,
    panics: bool,
    /// The news of a profile, each with the answer to the query asked within it.
    news: Vec<(wire::Request, Option<wire::SimulationProfile>)>,
    /// Whose profile it was at each news of a document opened.
    opened: Vec<Option<wire::Giver>>,
}

/// An extension with the command `<id>.give` alone.
struct Hand(&'static str, Arc<Mutex<Desk>>);

impl wire::Guest for Hand {
    fn declare(&self) -> wire::Declaration {
        let id = self.0;
        wire::Declaration {
            about: wire::About {
                id: id.to_string(),
                name: format!("{id}-name"),
                version: "1.0.0".to_string(),
                author: "Test".to_string(),
                ..Default::default()
            },
            commands: vec![wire::CommandDecl {
                id: format!("{id}.give"),
                settings: json!({ "type": "object" }),
                output: json!({ "type": "object" }),
                ..Default::default()
            }],
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: format!(
                    "{id}-name = Giver\ncommand-{id}-give = Give\n    .description = Gives.\n"
                ),
            }],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        match &request {
            wire::Request::Run { .. } => {
                let mut desk = self.1.lock().unwrap();
                if desk.panics {
                    drop(desk);
                    panic!("the guest breaks");
                }
                let given = desk.gives.clone();
                let on_open = desk.on_open.take();
                Ok(wire::Response::Ran {
                    output: json!({}),
                    effects: vec![on_open.unwrap_or(wire::Effect::SimulationProfile { given })],
                })
            }
            wire::Request::Opened { window, .. } => {
                let told = match reach.ask(wire::Query::SimulationProfile { window: *window })? {
                    wire::Answer::SimulationProfile(told) => told.expect("a document"),
                    other => panic!("{other:?}"),
                };
                self.1.lock().unwrap().opened.push(told.given);
                Ok(wire::Response::Done)
            }
            wire::Request::SimulationOnOpenRefused { .. } => {
                self.1.lock().unwrap().news.push((request, None));
                Ok(wire::Response::Done)
            }
            wire::Request::Simulation { window }
            | wire::Request::SimulationRefused { window, .. } => {
                let told = match reach.ask(wire::Query::SimulationProfile { window: *window })? {
                    wire::Answer::SimulationProfile(told) => told,
                    other => panic!("{other:?}"),
                };
                self.1.lock().unwrap().news.push((request, told));
                Ok(wire::Response::Done)
            }
            _ => Ok(wire::Response::Done),
        }
    }
}

fn hand(bench: &mut Bench, origin: Origin, id: &'static str) -> Arc<Mutex<Desk>> {
    let desk: Arc<Mutex<Desk>> = Arc::default();
    let of = Arc::clone(&desk);
    let make: crate::GuestMaker = Arc::new(move || Box::new(Hand(id, Arc::clone(&of))));
    (bench.registrar.guest_made(origin, make)).expect("the guest registers");
    desk
}

/// The attendant of a [`Hand`]: as it hears that its extension is on, it asks for the command of this
/// id in no window.
struct Asks(Option<&'static str>);

impl crate::Attendant for Asks {
    fn news(&mut self, cx: &mut crate::Attending<'_>, news: crate::News) {
        if let (crate::News::On, Some(id)) = (news, self.0) {
            let run = Invocation {
                id: id.to_string(),
                settings: json!({}),
            };
            cx.request(WindowRequest::Run { window: None, run });
        }
    }

    fn turn(&mut self, _: &mut crate::Attending<'_>) -> crate::Turn {
        crate::Turn::default()
    }
}

/// [`hand`] of a module with the attendant [`Asks`].
fn attended(bench: &mut Bench, id: &'static str, asks: Option<&'static str>) -> Arc<Mutex<Desk>> {
    let desk: Arc<Mutex<Desk>> = Arc::default();
    let of = Arc::clone(&desk);
    let make: crate::GuestMaker = Arc::new(move || Box::new(Hand(id, Arc::clone(&of))));
    let own = Box::new(move |r: &mut crate::Registrar| r.attendant(Box::new(Asks(asks))));
    (bench.registrar.guest_module_with(make, own)).expect("the module registers");
    points(bench);
    desk
}

/// Runs the command of the guest `id`, which gives `gives`; the gift is read.
fn gives(bench: &mut Bench, id: &str, desk: &Mutex<Desk>, gives: Option<(&str, &[u8])>) {
    desk.lock().unwrap().gives = gives.map(|(name, icc)| wire::ProfileFile {
        name: name.to_string(),
        icc: icc.into(),
    });
    bench.run(&format!("{id}.give"), json!({}));
    bench.session.settle(&bench.jobs);
}

/// Runs the command of the guest `id` in no window, which gives `gives` for the files opened; the
/// gift is read.
fn gives_on_open(
    bench: &mut Bench,
    id: &str,
    desk: &Mutex<Desk>,
    gives: Option<(&str, &[u8])>,
    files: wire::OpenedFiles,
) {
    asks_on_open(bench, id, desk, gives, files);
    bench.session.settle(&bench.jobs);
}

/// [`gives_on_open`], the gift due.
fn asks_on_open(
    bench: &mut Bench,
    id: &str,
    desk: &Mutex<Desk>,
    gives: Option<(&str, &[u8])>,
    files: wire::OpenedFiles,
) {
    desk.lock().unwrap().on_open = Some(on_open(gives, files));
    let mut cx = RunContext::new(&mut bench.session, None, &bench.jobs);
    let registry = bench.registrar.registry();
    let ran = registry.run_json(&mut cx, &format!("{id}.give"), json!({}));
    ran.expect("it runs in no window");
}

fn on_open(gives: Option<(&str, &[u8])>, files: wire::OpenedFiles) -> wire::Effect {
    let given = gives.map(|(name, icc)| wire::ProfileFile {
        name: name.to_string(),
        icc: icc.into(),
    });
    wire::Effect::SimulationOnOpen { given, files }
}

fn window_of(render: &Arc<Engine>) -> Bench {
    let mut bench = Bench::new(Arc::clone(render) as Arc<dyn Render>, 2);
    bench.session.set_rest(Duration::ZERO);
    bench.session.set_area(bench.window, 400.0, 300.0, 1.0);
    bench
}

/// A bench of `render` with `pdf` open, which may be held.
fn opens(render: &Arc<Engine>, folder: &Folder, pdf: &[u8]) -> Bench {
    let mut bench = window_of(render);
    points(&mut bench);
    bench.open(&folder.file("sheet.pdf", pdf));
    bench.first_picture(bench.window);
    bench
}

fn opened(render: &Arc<Engine>, folder: &Folder, pdf: &[u8]) -> Bench {
    let mut bench = opens(render, folder, pdf);
    bench.session.settle(&bench.jobs);
    bench
}

/// [`GIVER`] gives `profile` for the bench's window, and it comes in force.
fn give(bench: &mut Bench, profile: &[u8]) {
    let window = bench.window;
    (bench.session).give_profile(window, GIVER, String::new(), profile.into());
    bench.poll_until(|session| !session.reads_gift(window, GIVER));
    assert_eq!(in_force(bench).1, Some(wire::Giver::Another));
}

fn take_back(bench: &mut Bench) {
    bench.session.take_back_profile(bench.window, GIVER);
}

/// The name of the profile in force in the bench's window, and who gave one.
fn in_force(bench: &Bench) -> (String, Option<wire::Giver>) {
    in_force_in(bench, bench.window)
}

fn in_force_in(bench: &Bench, window: WindowId) -> (String, Option<wire::Giver>) {
    let query = wire::Query::SimulationProfile { window: window.0 };
    let wire::Answer::SimulationProfile(Some(told)) = bench.session.answer_for_test(query) else {
        panic!("a document is shown");
    };
    let name = match told.simulation {
        wire::Simulation::Own { description } => description.expect("a name"),
        wire::Simulation::Given { name, .. } => name,
        wire::Simulation::BuiltIn { .. } => "built-in".to_string(),
    };
    (name, told.given)
}

fn output(profile: &[u8]) -> Option<[u8; 32]> {
    let given = ifpdf_view_drawing::given("", profile.into()).expect("a profile");
    let plain = Document::open(fields_for_pdf(None, &[], &[])).expect("it opens");
    output_key(&plain.under(Some(given)))
}

/// The end state of what comes late: which inks are in use on which pages, the profiles that convert,
/// with their black, and what is said of the colors.
fn late(bench: &Bench) -> [String; 3] {
    let (session, window) = (&bench.session, bench.window);
    let id = bench.view().document().expect("a document");
    let Some(crate::InfoState::Ready(info)) = session.file_info(id) else {
        panic!("the information is read");
    };
    let texts = bench.registrar.text_tables();
    let mut said: Vec<String> = (session.remarks(window).iter())
        .chain(&session.profile_remarks(window))
        .map(|remark| remark.text.words(Some(texts), &crate::Language::ENGLISH))
        .collect();
    said.sort();
    [
        format!("{:?}", info.document_inks),
        format!("{:?}", session.converting(window)),
        said.join("\n"),
    ]
}

fn picture(bench: &Bench) -> Vec<u8> {
    bench.view().shown().expect("a picture").rgba.to_vec()
}

fn small(session: &Session, window: WindowId) -> Vec<(usize, Arc<ViewImage>)> {
    let id = session.view(window).and_then(View::document);
    let small = &session.documents[&id.expect("a document")].small;
    (small.at_hand.iter())
        .map(|(page, one)| (*page, Arc::clone(&one.image)))
        .collect()
}

/// The names of the readings of [`readings`] in order.
const READINGS: [&str; 5] = [
    "the picture",
    "the point",
    "the check",
    "the swatches",
    "the pages in small",
];

fn readings(bench: &Bench) -> [String; 5] {
    let view = bench.view();
    let mut swatches: Vec<_> = (view.swatches.iter())
        .map(|(ink, of)| {
            format!(
                "{ink} {:?} {:?} {:?}",
                of.color,
                of.lab,
                view.shades.get(ink)
            )
        })
        .collect();
    swatches.sort();
    let small: Vec<_> = (small(&bench.session, bench.window).iter())
        .map(|(page, image)| (*page, image.rgba.to_vec()))
        .collect();
    let [first, ..] = view.meter().readings.as_slice() else {
        panic!("a held point");
    };
    [
        format!("{:?}", picture(bench)),
        format!("{:?}", first.sums),
        format!("{:?}", bench.session.check_cells(bench.window)),
        format!("{swatches:?}"),
        format!("{small:?}"),
    ]
}

/// Opens `pdf` with a held point, the check of the coverage and the pages in small there, one held by
/// `render` apart.
fn read(render: &Arc<Engine>, folder: &Folder, pdf: &[u8]) -> Bench {
    let mut bench = opens(render, folder, pdf);
    let window = bench.window;
    bench.session.set_thumbnail_calls(2);
    bench.run("coverage.measured", json!({ "on": true }));
    bench.run("check.pick", pick(crate::COVERAGE, true));
    hold(&mut bench, 1, 5, false);
    // Both wait for the pages in small.
    bench.poll_until(|session| session.walked(window) && !session.check_cells(window).is_empty());
    bench.run("window.drawer", json!({ "id": PAGES, "open": true }));
    let near = Near {
        pages: 1..=2,
        cells: 1..=2,
        scale: 1.0,
    };
    bench.session.set_near(window, near);
    let held = *render.held.lock().unwrap() == Held::Small;
    let there = |session: &Session| {
        let drawn = small(session, window).len();
        drawn == 2 || held && render.entered() && drawn == 1
    };
    bench.poll_until(there);
    bench
}

/// Check 5: every reading of the page and of the document follows the given profile, one of the profile
/// before that comes after it apart; and so does the print Simulate Flexo makes of it by a curve.
#[test]
fn every_reading_follows_the_given_profile() {
    let folder = Folder::new("simulation-readings");
    let [press, own, _] = profiles();
    let mut of_file = read(&Engine::holding(Held::Nothing), &folder, &sheet(&press));
    of_file.session.settle(&of_file.jobs);

    let render = Engine::holding(Held::Small);
    let mut bench = read(&render, &folder, &sheet(&own));
    let _let_go = LetGo(Arc::clone(&render));
    let window = bench.window;
    let key = |bench: &Bench| {
        let query = wire::Query::Layers { window: window.0 };
        match bench.session.answer_for_test(query) {
            wire::Answer::Layers(Some(layers)) => layers.key,
            other => panic!("{other:?}"),
        }
    };
    let before = (readings(&bench), late(&bench), key(&bench));

    give(&mut bench, &press);
    bench.poll_until(|session| small(session, window).iter().any(|(page, _)| *page == 2));
    render.latch.open();
    bench.session.settle(&bench.jobs);

    let of_file_readings = readings(&of_file);
    let after = readings(&bench);
    for (at, name) in READINGS.into_iter().enumerate() {
        assert!(after[at] == of_file_readings[at], "{name}");
        assert!(after[at] != before.0[at], "{name}: nothing is shown by it");
    }
    assert_eq!(late(&bench), late(&of_file));
    let [inks, converting, _] = &before.1;
    let [inks_after, converting_after, _] = &late(&bench);
    assert!(inks != inks_after && converting != converting_after);
    assert_ne!(key(&bench), before.2);

    let csv = folder.file("press.csv", &made_csv());
    let plain = picture(&bench);
    for bench in [&mut bench, &mut of_file] {
        bench.run("check.pick", pick(crate::FLEXO, true));
        bench.run("flexo.curve", json!({ "path": csv }));
        bench.session.settle(&bench.jobs);
    }
    assert!(picture(&bench) == picture(&of_file), "the print");
    assert!(picture(&bench) != plain, "the print is another picture");
}



#[test]
fn a_profile_of_six_inks_changes_the_picture_alone() {
    let folder = Folder::new("simulation-six-inks");
    let [_, own, _] = profiles();
    let mut inks = WIDE_INKS;
    let wide = wide_profile("Six inks", &inks, true);
    inks[5].1 = [55.0, 70.0, 5.0];
    let two_magentas = wide_profile("Two magentas", &inks, false);
    let render = Engine::holding(Held::Nothing);
    let mut bench = window_of(&render);
    let desk = hand(&mut bench, Origin::BuiltIn, "one");
    points(&mut bench);
    bench.open(&folder.file("sheet.pdf", &sheet(&own)));
    bench.session.settle(&bench.jobs);
    bench.run("tool.pick", json!({ "id": crate::METER }));
    hold(&mut bench, 0, 1, false);
    let read = |bench: &Bench| {
        let of = crate::ToolView::new(&bench.session, bench.window);
        let inkspector = bench.registrar.make_tool(crate::METER).expect("the tool");
        let rows = inkspector.popup(&of).expect("a pop-up").rows;
        let popup = crate::panels::lines(bench.registrar.text_tables(), &rows);
        let gathered = render.gathered.load(Ordering::SeqCst);
        (late(bench), popup, (gathered, render.walks()))
    };
    let (first, before) = (picture(&bench), read(&bench));

    gives(&mut bench, "one", &desk, Some(("Press W", &wide)));
    let under = picture(&bench);
    assert!(under != first, "the picture");
    let after = read(&bench);
    assert_eq!(after.2, before.2, "nothing is read again");
    assert_eq!(after.1, before.1, "the Inkspector");
    assert_eq!(after.0, before.0);
    assert_eq!(in_force(&bench).0, "Press W");
    let status = bench.session.simulation_status(bench.window);
    let status = status.expect("said in the status line");
    let texts = bench.registrar.text_tables();
    let status = status.words(Some(texts), &crate::Language::ENGLISH);
    assert!(status.contains("Press W"), "{status}");
    let news = std::mem::take(&mut desk.lock().unwrap().news);
    let [(wire::Request::Simulation { .. }, Some(told))] = news.as_slice() else {
        panic!("one news of one gift: {news:?}");
    };
    let digest = |profile: &[u8]| -> String {
        let digest = <sha2::Sha256 as sha2::Digest>::digest(profile);
        digest.iter().map(|byte| format!("{byte:02x}")).collect()
    };
    assert_eq!(
        [&told.sha256, &told.file_sha256],
        [&digest(&wide), &digest(&own)]
    );
    assert!(told.picture_alone);

    gives(
        &mut bench,
        "one",
        &desk,
        Some(("Two magentas", &two_magentas)),
    );
    let news = std::mem::take(&mut desk.lock().unwrap().news);
    let refused = wire::Request::SimulationRefused {
        window: bench.window.0,
        name: "Two magentas".to_string(),
        reason: wire::ProfileRefused::UnknownInks(6),
    };
    assert_eq!(
        news.iter().map(|(news, _)| news).collect::<Vec<_>>(),
        [&refused]
    );
    assert_eq!(in_force(&bench).0, "Press W");
    assert!(picture(&bench) == under);

    gives(&mut bench, "one", &desk, None);
    assert!(picture(&bench) == first, "taken back");
}

/// Check 6: a profile given again and one taken back draw nothing, the pages are walked once whatever
/// is given, and another window on the file keeps its own.
#[test]
fn a_profile_given_again_draws_nothing() {
    let folder = Folder::new("simulation-again");
    let [press, own, other] = profiles();
    let render = Engine::holding(Held::Nothing);
    let mut bench = opened(&render, &folder, &sheet(&own));
    let two = bench.session.open_window();
    bench.session.set_area(two, 400.0, 300.0, 1.0);
    let path = Folder::path("simulation-again").join("sheet.pdf");
    bench.run_in(two, "file.open", json!({ "path": path.to_str().unwrap() }));
    bench.session.settle(&bench.jobs);
    let beside = |bench: &Bench| {
        let view = bench.session.view(two).expect("the window");
        let query = wire::Query::Layers { window: two.0 };
        let key = format!("{:?}", bench.session.answer_for_test(query));
        (Arc::clone(view.shown().expect("a picture")), key)
    };
    let (kept, walked, first) = (beside(&bench), render.walks(), picture(&bench));
    assert!(!walked.is_empty(), "the pages are walked");

    let drawn = |bench: &mut Bench, profile: Option<&[u8]>| {
        match profile {
            Some(profile) => give(bench, profile),
            None => take_back(bench),
        }
        bench.session.settle(&bench.jobs);
        (picture(bench), render.plates_asked())
    };
    let (under_press, _) = drawn(&mut bench, Some(&press));
    let (under_other, there) = drawn(&mut bench, Some(&other));
    assert!(first != under_press && under_press != under_other);
    assert!(drawn(&mut bench, Some(&press)) == (under_press, there));
    assert!(drawn(&mut bench, None) == (first, there));
    assert_eq!(render.walks(), walked);
    let now = beside(&bench);
    assert!(Arc::ptr_eq(&now.0, &kept.0) && now.1 == kept.1);
}



#[test]
fn a_given_profile_asks_for_one_tile_of_a_page_it_does_not_touch() {
    let folder = Folder::new("simulation-untouched");
    let [press, own, _] = profiles();
    let zoomed = |intent: &[u8]| {
        let paints: [&[&str]; 2] = [&["0.1 0.2 0.3 0.4 k"], &["/S cs 0.7 sc"]];
        let render = Engine::holding(Held::Nothing);
        let pdf = fields_for_pdf(Some(intent), &[], &paints);
        let mut bench = opened(&render, &folder, &pdf);
        // The first picture here is a rough one: it leaves no tile of k 1.
        bench.run("view.zoom.set", json!({ "scale": 8.0 }));
        bench.session.settle(&bench.jobs);
        let shown = bench.view().shown().expect("a picture");
        let cells = tile_cells(shown.region, shown.raster).expect("its cells");
        let (part, whole) = (shown.region, shown.raster);
        assert!(cells.len() >= 4 && (part.width, part.height) != whole);
        (render, bench)
    };
    let (_, of_file) = zoomed(&press);
    let (render, mut bench) = zoomed(&own);
    let first = picture(&bench);
    render.cells_asked();

    give(&mut bench, &press);
    bench.session.settle(&bench.jobs);
    assert_eq!(render.cells_asked(), [1]);
    assert!(picture(&bench) == picture(&of_file), "the picture");
    assert!(picture(&bench) != first, "nothing is shown by it");

    take_back(&mut bench);
    bench.session.settle(&bench.jobs);
    assert!(picture(&bench) == first, "taken back");
    assert_eq!(render.cells_asked(), [0; 0]);
}

/// An extension whose format `.sheet` is a PDF behind eight bytes.
struct Sheets;

const SHEET: [u8; 8] = *b"SHEETS1\n";

impl wire::Guest for Sheets {
    fn declare(&self) -> wire::Declaration {
        wire::Declaration {
            about: wire::About {
                id: "sheets".to_string(),
                version: "1.0.0".to_string(),
                author: "Test".to_string(),
                ..Default::default()
            },
            formats: vec![wire::FormatDecl {
                id: "sheets.sheet".to_string(),
                name: "Sheet".to_string(),
                extensions: vec!["sheet".to_string()],
                starts: vec![wire::Start {
                    at: 0,
                    bytes: SHEET.to_vec(),
                }],
                gives: wire::Gives::Pdf {
                    from_pdf: false,
                    lines: false,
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
        let wire::Request::Make { length, .. } = request else {
            return Ok(wire::Response::Done);
        };
        let mut at = SHEET.len() as u64;
        while at < length {
            let part = u32::try_from((length - at).min(64 << 10)).expect("a part's length");
            let bytes: Vec<u8> = reach.read(0, at, part)?.iter().map(|byte| !byte).collect();
            at += bytes.len() as u64;
            reach.give(&bytes)?;
        }
        Ok(wire::Response::Made {
            remarks: Vec::new(),
            about: None,
        })
    }
}

/// Check 7: what brings another document into the window by the same file, the file changed on the
/// disk, a made document's new settings, the whole media box, brings it seen through the given profile
/// from its first call on; another file opened has its own.
#[test]
fn the_given_profile_is_there_before_the_first_picture() {
    let folder = Folder::new("simulation-first");
    let [press, own, _] = profiles();
    let (pdf, under) = (sheet(&own), output(&press));
    let inverted = pdf.iter().map(|byte| !byte);
    let wrapped: Vec<u8> = SHEET.into_iter().chain(inverted).collect();
    let more = [&pdf[..], b"\n"].concat();
    type Change<'a> = &'a dyn Fn(&mut Bench, &Path);
    let changes: [(&str, &[u8], Change<'_>); 3] = [
        ("changed.pdf", &pdf, &|bench, path| {
            std::fs::write(path, &more).expect("the file is written");
            bench.run("file.reload", json!({}));
        }),
        ("made.sheet", &wrapped, &|bench, _| {
            bench.session.remake("sheets", &bench.jobs);
        }),
        ("whole.pdf", &pdf, &|bench, _| {
            bench.run("view.media", json!({ "shown": true }));
        }),
    ];
    for (name, bytes, change) in changes {
        let render = Engine::holding(Held::Nothing);
        let mut bench = window_of(&render);
        let make: crate::GuestMaker = Arc::new(|| Box::new(Sheets));
        (bench.registrar.guest_module(make)).expect("the maker registers");
        points(&mut bench);
        let path = folder.file(name, bytes);
        bench.open(&path);
        bench.session.settle(&bench.jobs);
        give(&mut bench, &press);
        bench.session.settle(&bench.jobs);
        let (before, seen) = (bench.view().document(), picture(&bench));
        render.asked.lock().unwrap().clear();
        change(&mut bench, &path);
        bench.session.settle(&bench.jobs);
        assert_ne!(bench.view().document(), before, "{name}: another document");
        let asked = std::mem::take(&mut *render.asked.lock().unwrap());
        assert!(!asked.is_empty(), "{name}");
        assert!(asked.iter().all(|output| *output == under), "{name}");
        assert_eq!(in_force(&bench).0, "Press", "{name}");
        if name != "whole.pdf" {
            assert!(picture(&bench) == seen, "{name}");
        }

        bench.open(&folder.file("another.pdf", &pdf));
        bench.session.settle(&bench.jobs);
        assert_eq!(in_force(&bench), ("File".to_string(), None), "{name}");
    }
}

/// a turn of Show Whole Media Box opens and reads nothing: the document's store goes on, both
/// areas' pictures are there at the turn back, the information is not gathered nor a page walked again,
/// and the given profile stays in force.
#[test]
fn the_area_turned_there_and_back_is_drawn_once() {
    let folder = Folder::new("simulation-area");
    let [press, own, _] = profiles();
    let render = Engine::holding(Held::Nothing);
    let mut bench = opened(&render, &folder, &sheet(&own));
    give(&mut bench, &press);
    bench.session.settle(&bench.jobs);
    let kept = |bench: &Bench| {
        let id = bench.view().document().expect("a document");
        bench.session.documents[&id].kept.held()
    };
    let read = |render: &Engine| (render.gathered.load(Ordering::SeqCst), render.walks());
    let before = read(&render);
    let turn = |bench: &mut Bench, on: bool| {
        let held = kept(bench);
        assert!(held > 0);
        bench.run("view.media", json!({ "shown": on }));
        assert_eq!(kept(bench), held, "the store, {on}");
        bench.session.settle(&bench.jobs);
        assert_eq!(in_force(bench).0, "Press", "{on}");
        assert_eq!(read(&render), before, "{on}");
        (render.plates_asked(), picture(bench))
    };
    let off = (render.plates_asked(), picture(&bench));
    let on = turn(&mut bench, true);
    assert!(on.0 > off.0, "the other area is drawn");
    assert!(on.1 != off.1);
    assert!(turn(&mut bench, false) == (on.0, off.1), "back");
    assert!(turn(&mut bench, true) == on, "there again");
}

/// Check 7, what is late: the information and the walk of the pages that a change of the profile, of
/// the document or of both overtakes end as they would have been read under the profile then in force,
/// and each page is walked once.
#[test]
fn what_is_late_is_of_the_profile_in_force() {
    let [press, own, other] = profiles();
    let whole = |bench: &mut Bench| bench.run("view.media", json!({ "shown": true }));
    let layer = |bench: &mut Bench| {
        bench.run("layer.visible", json!({ "layer": "6 0", "on": false }));
        bench.session.settle(&bench.jobs);
    };
    // What the window would show of the file by `intent` after `change`.
    let expected = |intent: &[u8], change: &dyn Fn(&mut Bench)| {
        let folder = Folder::new("simulation-late-file");
        let mut bench = opened(&Engine::holding(Held::Nothing), &folder, &sheet(intent));
        change(&mut bench);
        bench.session.settle(&bench.jobs);
        late(&bench)
    };
    let folder = Folder::new("simulation-late");
    let held = |held: Held| {
        let render = Engine::holding(held);
        let mut bench = opens(&render, &folder, &sheet(&own));
        bench.poll_until(|_| render.entered());
        let let_go = LetGo(Arc::clone(&render));
        (render, bench, let_go)
    };
    let ends = |render: &Engine, bench: &mut Bench| {
        render.latch.open();
        bench.session.settle(&bench.jobs);
        late(bench)
    };

    // (a) The whole media box, while the information is held.
    let (render, mut bench, _let_go) = held(Held::Info);
    let shown = bench.view().document();
    give(&mut bench, &press);
    whole(&mut bench);
    let window = bench.window;
    bench.poll_until(|session| session.view(window).and_then(View::document) != shown);
    assert_eq!(ends(&render, &mut bench), expected(&press, &whole), "(a)");
    assert_eq!(render.walks(), [1, 2], "(a)");

    // (b) A reload that gathers first, for a layer is not as printed, and another profile meanwhile.
    let render = Engine::holding(Held::Nothing);
    let mut bench = opened(&render, &folder, &sheet(&own));
    let _let_go = LetGo(Arc::clone(&render));
    give(&mut bench, &press);
    layer(&mut bench);
    let shown = bench.view().document();
    render.walked.lock().unwrap().clear();
    render.hold(Held::Info);
    let changed = [&sheet(&own)[..], b"\n"].concat();
    folder.file("sheet.pdf", &changed);
    bench.run("file.reload", json!({}));
    bench.poll_until(|_| render.entered());
    give(&mut bench, &other);
    assert_eq!(bench.view().document(), shown, "the version before");
    let found = ends(&render, &mut bench);
    assert_ne!(bench.view().document(), shown);
    assert_eq!(in_force(&bench).0, "Other");
    assert_eq!(found, expected(&other, &layer), "(b)");
    assert_eq!(render.walks(), [1, 2], "(b)");
    // The next version with nothing given meanwhile: what was gathered before it is shown stands.
    render.hold(Held::Nothing);
    render.gathered.store(0, Ordering::SeqCst);
    folder.file("sheet.pdf", &[&changed[..], b"\n"].concat());
    bench.run("file.reload", json!({}));
    bench.session.settle(&bench.jobs);
    assert_eq!(late(&bench), found, "(b), again");
    assert_eq!(render.gathered.load(Ordering::SeqCst), 1, "(b), again");

    // (c) While the walk runs.
    let (render, mut bench, _let_go) = held(Held::Walk);
    give(&mut bench, &press);
    assert_eq!(ends(&render, &mut bench), expected(&press, &|_| ()), "(c)");
    assert_eq!(render.walks(), [1, 2], "(c)");

    // (d) Given and taken back before the information came.
    let (render, mut bench, _let_go) = held(Held::Info);
    give(&mut bench, &press);
    take_back(&mut bench);
    assert_eq!(ends(&render, &mut bench), expected(&own, &|_| ()), "(d)");
    assert_eq!(render.walks(), [1, 2], "(d)");
}

/// Check 8: a gift is its giver's: a refused one leaves the one before and is told to the giver alone,
/// a second one ends the reading of the first with no news, nobody else takes it back, and it goes
/// with the giver, switched off or stopped, which has no other part in the window.
#[test]
fn a_gift_goes_with_its_giver() {
    let folder = Folder::new("simulation-giver");
    let [press, own, other] = profiles();
    let bench_of = || {
        let mut bench = window_of(&Engine::holding(Held::Nothing));
        let desks = ["one", "two"].map(|id| hand(&mut bench, Origin::Module, id));
        points(&mut bench);
        bench.open(&folder.file("sheet.pdf", &sheet(&own)));
        bench.session.settle(&bench.jobs);
        (bench, desks)
    };
    let news = |desk: &Mutex<Desk>| std::mem::take(&mut desk.lock().unwrap().news);
    let name = |bench: &Bench| in_force(bench).0;

    let (mut bench, [one, two]) = bench_of();
    let window = bench.window.0;
    gives(&mut bench, "one", &one, Some(("", &press)));
    assert_eq!((news(&one).len(), news(&two).len()), (1, 1));
    let rgb = profile_of("Screen", b"RGB ");
    gives(&mut bench, "one", &one, Some(("Screen", &rgb)));
    assert_eq!(name(&bench), "Press");
    let refused = wire::Request::SimulationRefused {
        window,
        name: "Screen".to_string(),
        reason: wire::ProfileRefused::NotCmyk("RGB".to_string()),
    };
    let told: Vec<_> = news(&one).into_iter().map(|(news, _)| news).collect();
    assert_eq!((told, news(&two).len()), (vec![refused], 0));

    // The first is not read yet when the second is given.
    one.lock().unwrap().gives = Some(wire::ProfileFile {
        name: "Screen".to_string(),
        icc: rgb.as_slice().into(),
    });
    bench.run("one.give", json!({}));
    gives(&mut bench, "two", &two, Some(("", &other)));
    assert_eq!(name(&bench), "Other");
    let told: Vec<_> = news(&one).into_iter().map(|(news, _)| news).collect();
    assert_eq!(told, [wire::Request::Simulation { window }]);
    gives(&mut bench, "one", &one, None);
    assert_eq!(name(&bench), "Other", "it is not its own to take back");

    (bench.session.set_extension("two", false)).expect("it is switched");
    bench.session.settle(&bench.jobs);
    assert_eq!(in_force(&bench), ("File".to_string(), None), "switched off");
    (bench.session.set_extension("two", true)).expect("it is switched");
    bench.session.settle(&bench.jobs);

    // For the files opened: the one refused takes the files it was for with it.
    let path = folder.file("sheet.pdf", &sheet(&own));
    let opens = |bench: &mut Bench| {
        bench.open(&path);
        bench.session.settle(&bench.jobs);
        name(bench)
    };
    let (every, without) = (wire::OpenedFiles::Every, wire::OpenedFiles::WithoutOwn);
    gives_on_open(&mut bench, "one", &one, Some(("", &press)), every);
    let _ = (news(&one), news(&two));
    gives_on_open(&mut bench, "one", &one, Some(("Screen", &rgb)), without);
    let refused = wire::Request::SimulationOnOpenRefused {
        name: "Screen".to_string(),
        reason: wire::ProfileRefused::NotCmyk("RGB".to_string()),
    };
    let told: Vec<_> = news(&one).into_iter().map(|(news, _)| news).collect();
    assert_eq!((told, news(&two).len()), (vec![refused], 0));
    assert_eq!(opens(&mut bench), "Press", "the one before stands");
    gives_on_open(&mut bench, "two", &two, None, every);
    assert_eq!(opens(&mut bench), "Press", "it is not its own to take back");
    // Its own goes, in force and still being read.
    asks_on_open(&mut bench, "one", &one, Some(("", &press)), every);
    gives_on_open(&mut bench, "one", &one, None, every);
    assert_eq!(opens(&mut bench), "File", "taken back as it is read");

    // No window is under a gift of the one that breaks.
    let (mut bench, [one, two]) = bench_of();
    gives_on_open(&mut bench, "one", &one, Some(("", &press)), every);
    assert_eq!(name(&bench), "File");
    one.lock().unwrap().panics = true;
    (bench.try_run("one.give", json!({}))).expect_err("it breaks");
    bench.session.settle(&bench.jobs);
    two.lock().unwrap().opened.clear();
    assert_eq!(opens(&mut bench), "File", "stopped");
    // Not under it for a moment, till the end of its giver takes it back.
    assert_eq!(two.lock().unwrap().opened, [None]);

    let (mut bench, [one, _]) = bench_of();
    gives(&mut bench, "one", &one, Some(("", &press)));
    assert_eq!(name(&bench), "Press");
    one.lock().unwrap().panics = true;
    let ran = bench.try_run("one.give", json!({}));
    assert_eq!(ran.expect_err("it breaks").code, "extension.stopped");
    bench.session.settle(&bench.jobs);
    assert_eq!(in_force(&bench), ("File".to_string(), None), "stopped");
}

/// Check 9: under a given profile neither its objects nor those of the file's own are told as
/// converted; taken back, those of the other one are, with their black. A space of the file's own with
/// a range of its own is converted under the given profile, and is told.
#[test]
fn the_warnings_follow_the_given_profile() {
    let folder = Folder::new("simulation-warnings");
    let [press, own, _] = profiles();
    let color = "0.2 0.4 0.6 0.2 sc";
    let (first, second) = (format!("/P0 cs {color}"), format!("/P1 cs {color}"));
    let told = |bench: &Bench| {
        let of: Vec<_> = (bench.session.converting(bench.window).iter())
            .map(|of| {
                (
                    of.description.clone().unwrap_or_default(),
                    of.black.is_some(),
                )
            })
            .collect();
        assert_eq!(
            bench.session.profile_remarks(bench.window).is_empty(),
            of.is_empty()
        );
        of
    };
    let named = |name: &str| vec![(name.to_string(), true)];
    for (range, under) in [("", vec![]), ("/Range [0 0.9 0 1 0 1 0 1]", named("File"))] {
        let pdf = fields_for_pdf(
            Some(&own),
            &[(&own, range), (&press, "")],
            &[&[&first], &[&second]],
        );
        let mut bench = opened(&Engine::holding(Held::Nothing), &folder, &pdf);
        assert_eq!(told(&bench), named("Press"), "{range}");
        give(&mut bench, &press);
        bench.session.settle(&bench.jobs);
        assert_eq!(told(&bench), under, "{range}");
        take_back(&mut bench);
        bench.session.settle(&bench.jobs);
        assert_eq!(told(&bench), named("Press"), "{range}");
    }
}

/// Check 10: a built-in extension gives a profile by the effect of its command, hears once that it is
/// in force and reads which one within that news, and the end of each reading is a change; an outside
/// one that asks for it is stopped.
#[test]
fn an_extension_gives_a_profile_and_hears_of_it() {
    let folder = Folder::new("simulation-effect");
    let [press, own, _] = profiles();
    let every = wire::OpenedFiles::Every;
    for (origin, opening) in [
        (Origin::BuiltIn, None),
        (Origin::Outside, None),
        (Origin::Outside, Some(on_open(None, every))),
        (Origin::Outside, Some(paints_out::left_out(0, 1, None))),
    ] {
        let mut bench = window_of(&Engine::holding(Held::Nothing));
        let desk = hand(&mut bench, origin, "one");
        points(&mut bench);
        bench.open(&folder.file("sheet.pdf", &sheet(&own)));
        bench.session.settle(&bench.jobs);
        desk.lock().unwrap().gives = Some(wire::ProfileFile {
            name: " Proof ".to_string(),
            icc: press.as_slice().into(),
        });
        if origin == Origin::Outside {
            desk.lock().unwrap().on_open = opening;
            let ran = bench.try_run("one.give", json!({}));
            assert_eq!(ran.expect_err("it is stopped").code, "extension.stopped");
            assert_eq!(in_force(&bench), ("File".to_string(), None));
            continue;
        }
        for again in [false, true] {
            bench.run("one.give", json!({}));
            let (mut start, mut changed) = (crate::hang_tests::start(), false);
            while bench.session.reads_gift(bench.window, "one") {
                changed = bench.session.poll(&bench.jobs);
                start.polled(&bench.session, "the gift is read");
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(changed, "the end of the reading is told, again: {again}");
            bench.session.settle(&bench.jobs);
        }
        let news = std::mem::take(&mut desk.lock().unwrap().news);
        let [(news, Some(told))] = news.as_slice() else {
            panic!("one news of one gift: {news:?}");
        };
        let window = bench.window.0;
        assert_eq!(*news, wire::Request::Simulation { window });
        let file = wire::Simulation::Own {
            description: Some("File".to_string()),
        };
        let given = wire::Simulation::Given {
            name: "Proof".to_string(),
            file: Box::new(file),
        };
        assert_eq!(
            (&told.simulation, told.given),
            (&given, Some(wire::Giver::Asking))
        );
        assert!(!told.reading && told.sha256 != told.file_sha256);
    }
}

/// an extension is told whether the window's picture uses the
/// profiles embedded in objects, by the window's own choice and not by the setting, and hears once of
/// a choice that changes it.
#[test]
fn an_extension_hears_whether_the_profiles_of_objects_are_used() {
    let folder = Folder::new("simulation-objects");
    let [_, own, _] = profiles();
    let mut bench = window_of(&Engine::holding(Held::Nothing));
    let desk = hand(&mut bench, Origin::BuiltIn, "one");
    points(&mut bench);
    bench.run(APP_PROFILES.as_str(), json!({ "on": false }));
    bench.open(&folder.file("sheet.pdf", &sheet(&own)));
    bench.session.settle(&bench.jobs);
    let window = bench.window.0;
    let query = wire::Query::SimulationProfile { window };
    let told = match bench.session.answer_for_test(query) {
        wire::Answer::SimulationProfile(told) => told.expect("a document"),
        other => panic!("{other:?}"),
    };
    assert!(!told.object_profiles, "as the file opens");
    assert!(desk.lock().unwrap().news.is_empty(), "nothing changed yet");

    let after = wire::SimulationProfile {
        object_profiles: true,
        ..told
    };
    let news = (wire::Request::Simulation { window }, Some(after));
    for wanted in [vec![news], vec![]] {
        bench.run(PROFILES_USED.as_str(), json!({ "on": true }));
        assert_eq!(std::mem::take(&mut desk.lock().unwrap().news), wanted);
    }
}

/// Check 11: the words of Document, of the Inkspector and of Messages name the given profile, and what
/// it stands in place of; with nothing given none of them do.
#[test]
fn the_words_name_the_given_profile() {
    let folder = Folder::new("simulation-words");
    let [press, _, other] = profiles();
    let field = "/P0 cs 0.2 0.4 0.6 0.2 sc";
    let file = |intent: Option<&[u8]>| fields_for_pdf(intent, &[(&other, "")], &[&[field]]);
    let (own, rgb) = (cmyk_profile("Shop CMYK"), profile_of("Screen", b"RGB "));
    let popup = |bench: &Bench| {
        let of = crate::ToolView::new(&bench.session, bench.window);
        let inkspector = bench.registrar.make_tool(crate::METER).expect("the tool");
        let rows = inkspector.popup(&of).expect("a pop-up").rows;
        crate::panels::lines(bench.registrar.text_tables(), &rows)
    };
    let given = |bench: &mut Bench, name: &str, profile: &[u8]| {
        let window = bench.window;
        (bench.session).give_profile(window, GIVER, name.to_string(), profile.into());
        bench.session.settle(&bench.jobs);
    };
    const LINE: &str = "Simulation profile: Press 7, coated";
    for (intent, rows) in [
        (
            Some(&own),
            &["in place of the output intent: Shop CMYK"][..],
        ),
        (
            Some(&rgb),
            &[
                "in place of ISO Coated v2 (built-in)",
                "Output intent not used: RGB, not CMYK",
            ],
        ),
        (None, &["in place of ISO Coated v2 (built-in)"]),
    ] {
        let pdf = file(intent.map(Vec::as_slice));
        let mut bench = opened(&Engine::holding(Held::Nothing), &folder, &pdf);
        bench.run("tool.pick", json!({ "id": crate::METER }));
        hold(&mut bench, 0, 1, false);
        let before = popup(&bench);
        given(&mut bench, "Press 7, coated", &press);
        let mut wanted = vec!["Simulation profile", "-", "  Press 7, coated"];
        wanted.extend(rows);
        let document = bench.document(bench.window).0;
        assert!(holds(&document, &wanted), "{document:#?}");
        let under = popup(&bench);
        assert_eq!(under.last().map(|line| line.trim()), Some(LINE));
        assert!(
            !before
                .iter()
                .any(|line| line.contains("Simulation profile"))
        );

        // Of the very name of the object's own.
        given(&mut bench, "Other", &press);
        let [_, _, said] = late(&bench);
        let same = "converted to Other, another profile of the same name";
        assert!(said.contains(same), "{said}");
    }
}




#[test]
fn a_profile_for_the_files_opened_is_there_before_their_first_picture() {
    let folder = Folder::new("simulation-on-open");
    let [press, own, _] = profiles();
    let (every, without) = (wire::OpenedFiles::Every, wire::OpenedFiles::WithoutOwn);
    let render = Engine::holding(Held::Nothing);
    let mut bench = window_of(&render);
    let one = hand(&mut bench, Origin::Module, "one");
    points(&mut bench);
    let (first, second) = (bench.window, bench.session.open_window());
    bench.session.set_area(second, 400.0, 300.0, 1.0);
    let of_file = printed_pdf(Some(own));
    let file = folder.file("file.pdf", &of_file);
    let plain = folder.file("plain.pdf", &printed_pdf(None));
    let under = output(&press);
    let asked = || std::mem::take(&mut *render.asked.lock().unwrap());
    let opens = |bench: &mut Bench, path: &Path| {
        bench.run_in(
            second,
            "file.open",
            json!({ "path": path.to_str().unwrap() }),
        );
        bench.session.settle(&bench.jobs);
    };
    let both = |bench: &Bench| [first, second].map(|window| in_force_in(bench, window).0);

    bench.open(&file);
    bench.session.settle(&bench.jobs);
    asked();
    gives_on_open(&mut bench, "one", &one, Some(("", &press)), every);
    assert_eq!(in_force(&bench), ("File".to_string(), None), "set");
    assert_eq!(asked(), [], "set");
    one.lock().unwrap().opened.clear();

    opens(&mut bench, &file);
    assert_eq!(both(&bench), ["File", "Press"], "opened");
    let of_press = asked();
    assert!(!of_press.is_empty() && of_press.iter().all(|output| *output == under));
    assert_eq!(one.lock().unwrap().opened, [Some(wire::Giver::Asking)]);

    one.lock().unwrap().gives = None;
    bench.run_in(second, "one.give", json!({}));
    bench.session.settle(&bench.jobs);
    assert_eq!(both(&bench), ["File", "File"], "none for the window");
    std::fs::write(&file, [&of_file[..], b"\n"].concat()).expect("the file is written");
    let before = bench.session.view(second).and_then(View::document);
    bench.run_in(second, "file.reload", json!({}));
    bench.session.settle(&bench.jobs);
    assert_ne!(bench.session.view(second).and_then(View::document), before);
    assert_eq!(both(&bench), ["File", "File"], "read again");
    opens(&mut bench, &file);
    assert_eq!(both(&bench), ["File", "Press"], "opened again");

    gives_on_open(&mut bench, "one", &one, Some(("", &press)), without);
    asked();
    opens(&mut bench, &file);
    assert_eq!(both(&bench), ["File", "File"], "it has its own");
    assert!(
        asked().iter().all(|output| *output != under),
        "it has its own"
    );
    for again in [false, true] {
        opens(&mut bench, &plain);
        assert_eq!(both(&bench), ["File", "Press"], "without its own, {again}");
        let asked = asked();
        assert!(again || !asked.is_empty());
        assert!(asked.iter().all(|output| *output == under), "{again}");
    }

    gives_on_open(&mut bench, "one", &one, None, every);
    assert_eq!(both(&bench), ["File", "Press"], "taken back");
    assert_eq!(asked(), [], "taken back");
    opens(&mut bench, &plain);
    assert_eq!(both(&bench), ["File", "built-in"], "opened after that");
}

/// Opens the file at `path` and waits until its document is sent, no poll having taken it.
fn opens_unpolled(bench: &mut Bench, path: &Path) {
    bench.open(path);
    let start = crate::hang_tests::start();
    while (bench.woken.load(Ordering::SeqCst) as u64) < bench.jobs.given() {
        start.check("every job given tells");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Whether the session asks for a poll at once.
fn wakes_now(bench: &Bench) -> bool {
    let at = bench.session.wake_at();
    at.is_some_and(|at| at <= Instant::now())
}



#[test]
fn a_file_opened_waits_for_the_profile_that_comes() {
    let folder = Folder::new("simulation-door");
    let [press, own, _] = profiles();
    let (every, without) = (wire::OpenedFiles::Every, wire::OpenedFiles::WithoutOwn);
    let plain = folder.file("plain.pdf", &printed_pdf(None));
    let after = folder.file("after.pdf", &printed_pdf(None));
    let of_own = folder.file("own.pdf", &printed_pdf(Some(own)));
    let under = output(&press);
    let ends_by_press_alone = |bench: &Bench, render: &Engine| {
        // Its opening is over: nothing of it is kept.
        let opens = bench.session.opening_path(bench.window);
        assert!(!bench.view().being_opened() && opens.is_none(), "{opens:?}");
        let asked = render.asked.lock().unwrap();
        assert!(!asked.is_empty() && asked.iter().all(|output| *output == under));
    };
    // The file at `path` is read, then the profile given, then comes the first poll.
    let due = |path: &Path| {
        let render = Engine::holding(Held::Nothing);
        let mut bench = window_of(&render);
        let one = attended(&mut bench, "one", None);
        bench.session.settle(&bench.jobs);
        opens_unpolled(&mut bench, path);
        asks_on_open(&mut bench, "one", &one, Some(("", &press)), without);
        bench.session.poll(&bench.jobs);
        (render, bench, one)
    };

    // The profile is read: the loop sleeps, and another file opened takes the place of the first.
    let (render, mut bench, one) = due(&plain);
    assert!(bench.view().being_opened() && bench.view().document().is_none());
    assert!(!wakes_now(&bench), "a poll without a pause");
    bench.open(&after);
    bench.session.settle(&bench.jobs);
    assert_eq!(bench.view().document_name(), Some("after.pdf"));
    assert_eq!(one.lock().unwrap().opened, [Some(wire::Giver::Asking)]);
    ends_by_press_alone(&bench, &render);

    // An extension gives it as it hears that it is on.
    let render = Engine::holding(Held::Nothing);
    let mut bench = window_of(&render);
    bench.session.set_reading(Duration::ZERO);
    let one = attended(&mut bench, "one", Some("one.give"));
    one.lock().unwrap().on_open = Some(on_open(Some(("", &press)), every));
    opens_unpolled(&mut bench, &plain);
    bench.session.poll(&bench.jobs);
    let view = bench.view();
    assert!(view.being_opened() && !view.stands_still(), "it waits");
    let mut cx = RunContext::new(&mut bench.session, None, &bench.jobs);
    assert!(bench.registrar.registry().run_asked(&mut cx));
    bench.session.settle(&bench.jobs);
    assert_eq!(one.lock().unwrap().opened, [Some(wire::Giver::Asking)]);
    ends_by_press_alone(&bench, &render);

    // It is not for a file with a profile of its own.
    let (render, mut bench, _) = due(&of_own);
    assert!(bench.view().document().is_some(), "nothing to wait for");
    bench.session.settle(&bench.jobs);
    assert_eq!(in_force(&bench), ("File".to_string(), None));
    let asked = render.asked.lock().unwrap();
    assert!(asked.iter().all(|output| *output != under));

    // One stands while the next is read, and either alone is for this file.
    for (stands, comes, by) in [(every, without, "File"), (without, every, "Press")] {
        let mut bench = window_of(&Engine::holding(Held::Nothing));
        let one = attended(&mut bench, "one", None);
        gives_on_open(&mut bench, "one", &one, Some(("", &press)), stands);
        opens_unpolled(&mut bench, &of_own);
        asks_on_open(&mut bench, "one", &one, Some(("", &press)), comes);
        bench.session.poll(&bench.jobs);
        assert!(bench.view().being_opened(), "{by}: it waits");
        bench.session.settle(&bench.jobs);
        assert_eq!(in_force(&bench).0, by);
    }
}



#[test]
fn a_file_that_waited_for_nothing_wakes_the_loop() {
    let folder = Folder::new("simulation-door-wakes");
    let mut bench = window_of(&Engine::holding(Held::Nothing));
    attended(&mut bench, "one", None);
    opens_unpolled(&mut bench, &folder.file("plain.pdf", &printed_pdf(None)));
    bench.session.poll(&bench.jobs);
    assert!(bench.view().document().is_none(), "it waits");
    assert!(bench.session.busy() && wakes_now(&bench));
    bench.session.poll(&bench.jobs);
    assert!(bench.view().document().is_some());
}
