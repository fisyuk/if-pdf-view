//! a frame read in native pieces by a module's guest of these
//! tests' own. the store its pieces are drawn through.

use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use ifpdf_view_document::Document;
use ifpdf_view_drawing::{
    Composite, DrawError, EngineRender, OwnColor, PageBoxes, PictureProfile, PlatesRequest, Render,
    ShownInks, Tile, WideColor,
};
use serde_json::{Value, json};

use super::*;
use crate::ViewExtension;
use crate::extension::Registrar;
use crate::info::InfoState;
use crate::session::RunContext;

const STRIPS: Finder = Finder("strips");


const PPI: u32 = 300;


const FILL: u64 = 40_000_000;

/// A piece the guest plans: its region, its ppi and its mark for the document's store.
type Strip = ([u32; 4], u32, bool);

/// The pieces a frame is read in, the piece of the page's search asked for, how many of the frame's
/// are read, what [`wire::Query::Held`] told of its percent at each plan, one told again left out,
/// and the region and the plates each piece was worked on with.
#[derive(Default)]
struct Told {
    pieces: Vec<Strip>,
    page: Option<Strip>,
    read: usize,
    percents: Vec<Option<usize>>,
    worked: Vec<([u32; 4], usize)>,
    /// The sum of the plates at each piece's first pixel.
    sums: Vec<u64>,
    /// The news of the document and of its place, in order.
    heard: Vec<&'static str>,
    /// The pieces ask for the red light, and what each was handed is kept.
    red: bool,
    handed: Vec<Vec<wire::Plate>>,
}

/// Whether the region of a piece holds nothing, as given.
fn empty([left, top, right, bottom]: [u32; 4]) -> bool {
    left >= right || top >= bottom
}

/// The native piece of page 1 that `strip` is, `left` with it.
fn piece_of((region, ppi, document_store): Strip, left: usize, waits: bool) -> wire::Piece {
    wire::Piece {
        page: 1,
        region,
        ppi,
        plates: Vec::new(),
        reader: wire::Reader::Native {
            key: String::new(),
            input: wire::Native::new(()),
            left,
            waits,
            document_store,
        },
        red: false,
    }
}

/// The engine, noting of each call at [`PPI`] whether the store it was given holds [`FILL`].
#[derive(Default)]
struct Marked(Mutex<Vec<bool>>);

impl Render for Marked {
    fn plates(&self, document: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        if request.ppi == PPI {
            let held = (request.kept.as_ref()).is_some_and(|kept| kept.held() >= FILL);
            self.0.lock().unwrap().push(held);
        }
        EngineRender.plates(document, request)
    }

    fn composite(
        &self,
        d: &Document,
        tile: &Tile,
        i: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        EngineRender.composite(d, tile, i)
    }

    fn tints(&self, d: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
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
}

/// A finder that reads a frame in strips of the page's left side.
struct Strips(Arc<Mutex<Told>>);

impl wire::Guest for Strips {
    fn declare(&self) -> wire::Declaration {
        let text = "strips-name";
        wire::Declaration {
            about: wire::About {
                id: "strips.shop".to_string(),
                version: "1.0".to_string(),
                author: "The Shop".to_string(),
                name: text.to_string(),
                about: text.to_string(),
            },
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: format!("{text} = Strips\n"),
            }],
            finders: vec![wire::FinderDecl {
                id: STRIPS.0.to_string(),
                ..Default::default()
            }],
            commands: vec![wire::CommandDecl {
                id: "strips.read".to_string(),
                settings: json!({ "type": "object" }),
                output: json!({ "type": "object" }),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        use wire::{Request, Response};
        Ok(match request {
            Request::Plan {
                window,
                finder,
                frame: Some(_),
            } => {
                let wire::Answer::Held(Some(held)) =
                    reach.ask(wire::Query::Held { window, finder })?
                else {
                    panic!("a frame is held")
                };
                let mut told = self.0.lock().unwrap();
                told.percents.push(held.percent);
                told.percents.dedup();
                let left = told.pieces.len() - told.read;
                let next = told.pieces.get(told.read).copied();
                let waits = told.pieces.len() > 1;
                let red = told.red;
                Response::Plan(next.map(|strip| wire::Piece {
                    red,
                    ..piece_of(strip, left, waits && !empty(strip.0))
                }))
            }
            Request::Plan { .. } => {
                let page = self.0.lock().unwrap().page;
                Response::Plan(page.map(|strip| piece_of(strip, 1, false)))
            }
            Request::Run { .. } => Response::Output(json!({})),
            Request::Work { piece, plates, .. } => {
                let worked = (piece.region, plates.len());
                let first =
                    |plate: &wire::Plate| plate.samples.first().copied().map_or(0, u64::from);
                let mut told = self.0.lock().unwrap();
                told.worked.push(worked);
                told.sums.push(plates.iter().map(first).sum());
                if told.red {
                    told.handed.push(plates);
                }
                Response::Native(wire::Native::new(()))
            }
            Request::Found { .. } => {
                let mut told = self.0.lock().unwrap();
                if told.page.take().is_none() {
                    told.read += 1;
                }
                Response::Done
            }
            Request::Opened { again, .. } => {
                let word = if again { "again" } else { "opened" };
                self.0.lock().unwrap().heard.push(word);
                Response::Done
            }
            Request::Frame { .. } => {
                self.0.lock().unwrap().heard.push("frame");
                Response::Done
            }
            _ => Response::Done,
        })
    }
}

struct Bench {
    registrar: Registrar,
    session: Session,
    window: WindowId,
    jobs: Jobs,
    told: Arc<Mutex<Told>>,
}

impl Bench {
    /// View and the guest, a page shown.
    fn new() -> Bench {
        Bench::with(Arc::new(EngineRender))
    }

    /// [`Bench::new`] through `render`.
    fn with(render: Arc<dyn Render>) -> Bench {
        let told = Arc::new(Mutex::new(Told::default()));
        let guest = Arc::clone(&told);
        let make: crate::GuestMaker = Arc::new(move || Box::new(Strips(Arc::clone(&guest))));
        Bench::of(render, told, |registrar| {
            registrar.guest_module(make).unwrap()
        })
    }

    /// View and the guest that `guest` registers, a page shown.
    fn of(
        render: Arc<dyn Render>,
        told: Arc<Mutex<Told>>,
        guest: impl FnOnce(&mut Registrar),
    ) -> Bench {
        Bench::of_file(
            render,
            told,
            guest,
            &ifpdf_view_document::testing::inks_pdf(),
        )
    }

    /// [`Bench::of`] with the file `pdf`.
    fn of_file(
        render: Arc<dyn Render>,
        told: Arc<Mutex<Told>>,
        guest: impl FnOnce(&mut Registrar),
        pdf: &[u8],
    ) -> Bench {
        let mut registrar = Registrar::new();
        registrar.add(&ViewExtension).unwrap();
        guest(&mut registrar);
        let mut session = Session::new(render);
        registrar.give_points(&mut session).unwrap();
        let window = session.open_window();
        session.set_area(window, 400.0, 400.0, 1.0);
        let mut bench = Bench {
            registrar,
            session,
            window,
            jobs: Jobs::new(2, None),
            told,
        };
        // One file each: the tests of one process run side by side.
        static OPENED: AtomicUsize = AtomicUsize::new(0);
        let n = OPENED.fetch_add(1, Ordering::Relaxed);
        let name = format!("ifpdf-119-{}-{n}.pdf", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, pdf).unwrap();
        bench.run("file.open", json!({ "path": path.to_str().unwrap() }));
        bench.until("the page shown", |bench| {
            !bench.session.busy() && bench.session.shown_document(window).is_some()
        });
        std::fs::remove_file(&path).unwrap();
        bench
    }

    fn run(&mut self, id: &str, settings: Value) {
        let mut cx = RunContext::new(&mut self.session, Some(self.window), &self.jobs);
        let ran = self.registrar.registry().run_json(&mut cx, id, settings);
        ran.unwrap_or_else(|error| panic!("{id}: {error}"));
    }

    fn until(&mut self, what: &str, holds: impl Fn(&Bench) -> bool) {
        let mut start = crate::hang_tests::start();
        while !holds(self) {
            self.session.poll(&self.jobs);
            if holds(self) {
                break;
            }
            start.polled(&self.session, what);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// A frame held, to be read in `pieces` strips of the page's left side.
    fn frame(&mut self, pieces: usize) {
        let strip = |x| ([16 * x, 0, 16 * x + 16, 16], 72, false);
        self.frame_of((0..pieces as u32).map(strip).collect());
    }

    /// A frame held, to be read in `pieces`.
    fn frame_of(&mut self, pieces: Vec<Strip>) {
        *self.told.lock().unwrap() = Told {
            pieces,
            ..Default::default()
        };
        let rect = json!({ "page": 1, "left": 9.0, "bottom": 9.0, "right": 90.0, "top": 90.0 });
        self.run("strips.frame", rect);
    }

    fn state(&self) -> &FrameState {
        &self.session.held_frame(self.window, STRIPS).unwrap().state
    }

    /// The frame's read to its end.
    fn read(&self) -> bool {
        matches!(self.state(), FrameState::Read)
    }

    /// The finders with a store of their own.
    fn stores(&self) -> Vec<Finder> {
        let open = self.session.documents.values();
        open.flat_map(|open| open.codes.finders()).collect()
    }
}

/// The percent of a frame goes by the pieces its guest says are left, and the store they are drawn
/// through goes with the frame's end. While the memory is short a frame of one piece is read; one
/// of more, whose guest says that it waits, does so with nothing drawn, and once begun it is read
/// on.
#[test]
fn a_frame_of_native_pieces_goes_by_what_its_guest_says() {
    let mut bench = Bench::new();
    bench.session.on_pressure(Pressure::Warning);
    bench.frame(1);
    bench.until("one piece read", Bench::read);
    assert_eq!(bench.told.lock().unwrap().percents, [None]);

    bench.frame(4);
    bench.until("the frame waits", |bench| {
        !bench.session.busy() && matches!(bench.state(), FrameState::Waiting)
    });
    assert_eq!(bench.told.lock().unwrap().read, 0);
    assert_eq!(bench.stores(), []);

    bench.session.on_pressure(Pressure::Normal);
    bench.until("a piece read", |bench| bench.told.lock().unwrap().read == 1);
    assert_eq!(bench.stores(), [STRIPS]);
    bench.session.on_pressure(Pressure::Warning);
    bench.until("the frame read", Bench::read);
    let part = |done: usize| Some((100 * done / 4).min(99));
    assert_eq!(
        bench.told.lock().unwrap().percents,
        [None, part(1), part(2), part(3), part(4)]
    );
    assert_eq!(bench.stores(), []);
}



#[test]
fn a_switch_of_the_profiles_reads_the_frame_again() {
    use ifpdf_view_document::testing::{cmyk_profile, fields_pdf};
    let mut bench = Bench::new();
    let pdf = fields_pdf(
        &[(&cmyk_profile("Shop"), "")],
        &[&["/P0 cs 0.2 0.4 0.6 0.2 sc"]],
    );
    let name = format!("ifpdf-frame-profiles-{}.pdf", std::process::id());
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, pdf).unwrap();
    bench.run("file.open", json!({ "path": path.to_str().unwrap() }));
    bench.session.settle(&bench.jobs);
    std::fs::remove_file(&path).unwrap();
    bench.frame(1);
    bench.until("the frame read", Bench::read);
    let strip = piece_of(([0, 0, 16, 16], 72, false), 1, false);
    let key = |bench: &Bench| bench.session.piece_key_for_test(bench.window, &strip);
    let before = key(&bench);
    bench.told.lock().unwrap().read = 0;
    bench.run("profiles.used", json!({ "on": false }));
    bench.until("the frame read again", |bench| {
        bench.told.lock().unwrap().sums.len() == 2 && bench.read()
    });
    let sums = bench.told.lock().unwrap().sums.clone();
    assert_ne!(sums[0], 51 + 102 + 153 + 51);
    assert_eq!(sums[1], 51 + 102 + 153 + 51);
    assert_ne!(key(&bench), before);
}

/// a marked piece of at most 4 tiles a side draws through the document's store
/// and leaves no store of its finder's; unmarked, of 5 tiles or of the page it goes through the
/// finder's, and a frame's earlier piece through that store keeps it for the frame's end to drop.
#[test]
fn a_marked_piece_of_a_frame_draws_through_the_documents_store() {
    let render = Arc::new(Marked::default());
    let mut bench = Bench::with(render.clone());
    let document = bench.session.shown_document(bench.window).unwrap();
    let kept = bench.session.documents[&document].kept.clone();
    ifpdf_view_drawing::testing::fill_kept(&kept, FILL);
    assert!(kept.held() >= FILL);
    let small = [0, 0, 16, 16];
    let drawn = |render: &Marked| std::mem::take(&mut *render.0.lock().unwrap());
    for (pieces, held) in [
        (vec![(small, PPI, true)], vec![true]),
        (vec![(small, PPI, false)], vec![false]),
        // Under 1024 px wide, on 5 tiles of a page some 1181 px wide.
        (vec![([200, 0, 1180, 16], PPI, true)], vec![false]),
        (
            vec![(small, PPI, false), ([16, 0, 32, 16], PPI, true)],
            vec![false, true],
        ),
    ] {
        bench.frame_of(pieces.clone());
        bench.until("the frame read", |bench| {
            // With every draw from the document's store no finder's one is ever made.
            assert!(
                held.contains(&false) || bench.stores().is_empty(),
                "{pieces:?}"
            );
            bench.read()
        });
        assert_eq!(bench.stores(), [], "{pieces:?}");
        assert_eq!(drawn(&render), held, "{pieces:?}");
    }
    // A piece of the page's search, marked: its store is kept while the page's pieces are read.
    bench.told.lock().unwrap().page = Some((small, PPI, true));
    bench.run("strips.read", json!({}));
    bench.until("the page's piece read", |bench| {
        bench.told.lock().unwrap().page.is_none()
    });
    assert_eq!(drawn(&render), [false]);
}

/// a piece whose region is empty as given is read with no plate
/// and nothing drawn, and counts into the percent; a region off the page is refused as before. Under
/// a short memory an empty piece read does not let the piece after it be drawn.
#[test]
fn an_empty_piece_of_a_frame_draws_nothing() {
    let render = Arc::new(Marked::default());
    let mut bench = Bench::with(render.clone());
    let drawn = |render: &Marked| std::mem::take(&mut *render.0.lock().unwrap()).len();
    let nothing = ([16, 16, 16, 0], PPI, false);
    let pieces = vec![nothing, ([0, 0, 16, 16], PPI, false)];
    bench.frame_of(pieces.clone());
    bench.until("the frame read", Bench::read);
    assert_eq!(drawn(&render), 1);
    let told = std::mem::take(&mut *bench.told.lock().unwrap());
    assert_eq!(told.worked[0], (nothing.0, 0));
    assert!(told.worked[1].1 > 0, "the plates of the piece drawn");
    assert_eq!(told.percents, [None, Some(50), Some(99)]);

    bench.frame_of(vec![([100_000, 0, 100_016, 16], PPI, false)]);
    bench.until("the frame refused", |bench| {
        matches!(bench.state(), FrameState::Failed(_))
    });
    assert_eq!(drawn(&render), 0);

    bench.session.on_pressure(Pressure::Warning);
    bench.frame_of(pieces);
    bench.until("the frame waits", |bench| {
        !bench.session.busy() && matches!(bench.state(), FrameState::Waiting)
    });
    assert_eq!(bench.told.lock().unwrap().read, 1);
    assert_eq!(drawn(&render), 0);
}

/// The engine, noting the region of each call at [`PPI`]; a spot ink with nothing in a call has no plate
/// in it.
#[derive(Default)]
struct Cut(Mutex<Vec<Region>>);

impl Render for Cut {
    fn plates(&self, document: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        let mut tiles = EngineRender.plates(document, request)?;
        if request.ppi == PPI {
            self.0.lock().unwrap().push(request.region);
            let inked = |plate: &ifpdf_view_drawing::Plate| plate.samples.iter().any(|s| *s != 0);
            let spot = |plate: &ifpdf_view_drawing::Plate| plate.name.starts_with("Spot");
            if !(tiles.iter().flat_map(|tile| &tile.plates))
                .any(|plate| spot(plate) && inked(plate))
            {
                for tile in &mut tiles {
                    tile.plates.retain(|plate| !spot(plate));
                }
            }
        }
        Ok(tiles)
    }

    fn composite(
        &self,
        d: &Document,
        tile: &Tile,
        i: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        EngineRender.composite(d, tile, i)
    }

    fn tints(&self, d: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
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
}

/// A piece whose tiles would take more than a call may is drawn in strips of whole tile rows, none of
/// more rows than fit, and its extension gets the plates of the piece drawn at once, with a spot ink that
/// one strip alone has and with the red light.
#[test]
fn a_piece_in_strips_is_the_piece_drawn_at_once() {
    use ifpdf_view_document::testing::{pages_pdf, separation};
    const ROWS: u32 = 2;
    let resources = format!(
        "<< /ColorSpace << /S0 {} >> >>",
        separation("Spot#201", [0.0, 0.8, 0.9, 0.0])
    );
    // The spot ink on the third row of tiles alone; the gray's lean changes every row of pixels.
    let content =
        "0.5 0.4 0.3 0.2 k 10 10 m 190 60 l 120 690 l f /S0 cs 0.7 scn 40 380 90 40 re f\n";
    let pdf = pages_pdf(200.0, 700.0, &[(resources, content.as_bytes().to_vec())]);
    let render = Arc::new(Cut::default());
    let told = Arc::new(Mutex::new(Told::default()));
    let guest = Arc::clone(&told);
    let make: crate::GuestMaker = Arc::new(move || Box::new(Strips(Arc::clone(&guest))));
    let guest = |registrar: &mut Registrar| registrar.guest_module(make).unwrap();
    let mut bench = Bench::of_file(render.clone(), told, guest, &pdf);
    let id = bench.session.shown_document(bench.window).unwrap();
    bench.until("the census", |bench| {
        matches!(bench.session.info.get(&id), Some(InfoState::Ready(_)))
    });
    let (wide, high) = {
        let document = &bench.session.documents[&id].document;
        EngineRender.raster(document, 1, PPI).unwrap()
    };
    let read = |bench: &mut Bench| {
        bench.frame_of(vec![([0, 0, wide, high], PPI, false)]);
        bench.told.lock().unwrap().red = true;
        bench.until("the frame read", Bench::read);
        let handed = std::mem::take(&mut bench.told.lock().unwrap().handed);
        let calls = std::mem::take(&mut *render.0.lock().unwrap());
        (handed, calls)
    };
    let (whole, calls) = read(&mut bench);
    assert_eq!(calls.len(), 1);
    let plates = plates_at(census_spots(bench.session.info.get(&id), 1), PPI) as u64;
    let row = u64::from(wide) * u64::from(TILE_SIDE) * plates;
    bench.session.search_store = 2 * u64::from(ROWS) * row;
    let (strips, calls) = read(&mut bench);
    assert_eq!(calls.len(), high.div_ceil(ROWS * TILE_SIDE) as usize);
    assert!(calls.len() > 1 && calls.iter().all(|call| call.height <= ROWS * TILE_SIDE));
    let named = |handed: &[Vec<wire::Plate>]| -> Vec<(String, u32, u32, Arc<[u8]>)> {
        assert_eq!(handed.len(), 1);
        let plates = handed[0].iter();
        let mut all: Vec<_> = plates
            .map(|of| (of.ink.clone(), of.width, of.height, of.samples.clone()))
            .collect();
        all.sort();
        all
    };
    let (whole, strips) = (named(&whole), named(&strips));
    for ink in ["", "Spot 1"] {
        let (_, _, _, samples) = whole.iter().find(|plate| plate.0 == ink).unwrap();
        assert!(samples.iter().any(|sample| *sample != samples[0]), "{ink}");
    }
    assert!(whole == strips, "the plates of the strips");
}




#[test]
#[ignore = "a measurement, run in a release build"]
fn piece_peak() {
    use ifpdf_view_document::testing::{pages_pdf, separation};
    const AT: u32 = 1200;
    let mib = std::env::var("IFPDF_PIECE_MIB").expect("IFPDF_PIECE_MIB");
    let most = mib.parse::<u64>().unwrap() << 20;
    let spots = 0..8;
    let spaces: String = (spots.clone())
        .map(|n| {
            format!(
                "/S{n} {} ",
                separation(&format!("Spot#20{n}"), [0.1, 0.2, 0.3, 0.0])
            )
        })
        .collect();
    let all = "0 0 1200 1200 re f\n";
    let mut content = format!("/GS0 gs 0.5 0.4 0.3 0.2 k {all}");
    content.extend(spots.map(|n| format!("/S{n} cs 0.5 scn {all}")));
    let resources = format!(
        "<< /ColorSpace << {spaces}>> /ExtGState << /GS0 << /Type /ExtGState /OP true /op true \
         /OPM 1 >> >> >>"
    );
    let pdf = pages_pdf(1200.0, 1200.0, &[(resources, content.into_bytes())]);
    let told = Arc::new(Mutex::new(Told::default()));
    let guest = Arc::clone(&told);
    let make: crate::GuestMaker = Arc::new(move || Box::new(Strips(Arc::clone(&guest))));
    let guest = |registrar: &mut Registrar| registrar.guest_module(make).unwrap();
    let mut bench = Bench::of_file(Arc::new(EngineRender), told, guest, &pdf);
    let id = bench.session.shown_document(bench.window).unwrap();
    bench.until("the census", |bench| {
        matches!(bench.session.info.get(&id), Some(InfoState::Ready(_)))
    });
    let plates = plates_at(census_spots(bench.session.info.get(&id), 1), AT) as u64;
    let bits = |tiles: u32| Bits::most(tiles * TILE_SIDE, tiles * TILE_SIDE) * plates;
    let tiles = (1..=78)
        .take_while(|tiles| bits(*tiles) <= most)
        .last()
        .unwrap();
    bench
        .session
        .documents
        .get_mut(&id)
        .unwrap()
        .codes
        .look_bits = Some(most);
    let side = tiles * TILE_SIDE;
    bench.frame_of(vec![([0, 0, side, side], AT, false)]);
    bench.until("the frame read", Bench::read);
    let worked = bench.told.lock().unwrap().worked.clone();
    assert_eq!(worked, [([0, 0, side, side], plates as usize)]);
    println!("bits {} plates {plates} side {side}", bits(tiles));
}


const FINDS: Finder = Finder("finds.codes");


const OF_PAGE: u32 = 96;





#[derive(Clone, Copy, Default)]
struct Plan {
    pieces: usize,
    shows: usize,
    empty: usize,
    fails: (usize, bool),
    outside: bool,
    waits: bool,
    pass: bool,
}




#[derive(Default)]
struct Seen {
    worked: usize,
    read: usize,
    finds: Vec<usize>,
    mark: String,
    asked: usize,
    held: Option<wire::Held>,
    planned: Vec<wire::Held>,
    page: bool,
}

/// The guest's state, the gate of its pieces (how many may be read), and whether it answers a plan
/// with `PlanShowing`, the find 0 of a frame known before its pieces are read.
#[derive(Default)]
struct Finds {
    plan: Plan,
    seen: Mutex<Seen>,
    gate: AtomicUsize,
    early: AtomicBool,
}

impl Finds {
    /// Waits for the gate to let `n` through; bounded, so that a test that fails leaves no thread
    /// waiting.
    fn pass(&self, n: usize) {
        let start = Instant::now();
        while self.gate.load(Ordering::SeqCst) < n && start.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn plans(&self, piece: Option<wire::Piece>) -> wire::Response {
        match self.early.load(Ordering::SeqCst) {
            true => wire::Response::PlanShowing(piece),
            false => wire::Response::Plan(piece),
        }
    }
}

/// A pass whose blocks are drawn once the gate is open wide.
struct Blocks(Arc<Finds>);

impl wire::TilePass for Blocks {
    fn ppis(&self) -> Vec<u32> {
        vec![OF_PAGE]
    }

    fn fits(&self, _raster: (u32, u32), _plates: usize) -> Result<(), wire::Failure> {
        Ok(())
    }

    fn take(&self, _: &wire::PassPage, _: usize, _: &[wire::PassTile<'_>]) -> wire::Native {
        self.0.pass(usize::MAX);
        wire::Native::new(())
    }

    fn taken(&self, _page: &wire::PassPage, _block: usize, _made: wire::Native) {}

    fn next(&self, _page: &wire::PassPage) -> Option<wire::PassRead> {
        None
    }

    fn let_tiles_go(&self, _page: &wire::PassPage) {}

    fn forget(&self, _page: &wire::PassPage) {}
}

struct Finding(Arc<Finds>);

impl Finding {
    /// The piece of the frame, or of the page where `page`, that is the next of it.
    fn piece(&self, page: bool, next: usize) -> wire::Piece {
        // A page's piece told by its resolution: a native piece's region is widened to its tiles.
        let ppi = if page { OF_PAGE } else { 72 };
        let x = 16 * next as u32;
        let mut piece = piece_of(([x, 0, x + 16, 16], ppi, false), 1, self.0.plan.waits);
        if page && self.0.plan.pass {
            piece.reader = wire::Reader::Pass {
                key: String::new(),
                pass: wire::Native::new(
                    Arc::new(Blocks(Arc::clone(&self.0))) as Arc<dyn wire::TilePass>
                ),
            };
        } else if self.0.plan.outside {
            piece.reader = wire::Reader::Guest(json!(x));
            piece.plates = vec!["Black".to_string()];
        } else if let wire::Reader::Native { left, .. } = &mut piece.reader {
            *left = self.0.plan.pieces.saturating_sub(next).max(1);
        }
        piece
    }
}

impl wire::Guest for Finding {
    fn declare(&self) -> wire::Declaration {
        let text = "finds-name";
        let command = |id: &str| wire::CommandDecl {
            id: id.to_string(),
            settings: json!({ "type": "object" }),
            output: json!({ "type": "object" }),
            ..Default::default()
        };
        wire::Declaration {
            about: wire::About {
                // An outside guest's names begin with its id.
                id: match self.0.plan.outside {
                    true => "finds".to_string(),
                    false => "finds.shop".to_string(),
                },
                version: "1.0".to_string(),
                author: "The Shop".to_string(),
                name: text.to_string(),
                about: text.to_string(),
            },
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: format!("{text} = Finds\ntool-finds-reader = Finds\n"),
            }],
            finders: vec![wire::FinderDecl {
                id: FINDS.0.to_string(),
                inks: true,
                ..Default::default()
            }],
            tools: vec![wire::ToolDecl {
                id: "finds.reader".to_string(),
                frame: Some(FINDS.0.to_string()),
                shape: wire::PointerShape::Cross,
                ..Default::default()
            }],
            commands: vec![command("finds.mark"), command("finds.page")],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        use wire::{Request, Response};
        let told = &self.0;
        Ok(match request {
            Request::Run { command, .. } => {
                let mut seen = told.seen.lock().unwrap();
                match command.as_str() {
                    "finds.page" => seen.page = true,
                    _ => seen.mark.push('x'),
                }
                Response::Output(json!({}))
            }
            Request::Plan {
                window,
                finder,
                frame: Some(_),
            } => {
                let held = match reach.ask(wire::Query::Held { window, finder })? {
                    wire::Answer::Held(held) => held.expect("a frame is held"),
                    _ => panic!("an answer out of place"),
                };
                let mut seen = told.seen.lock().unwrap();
                seen.planned.push(held);
                if told.early.load(Ordering::SeqCst) && seen.finds.is_empty() {
                    seen.finds.push(0);
                }
                let next = seen.read;
                told.plans((next < told.plan.pieces).then(|| self.piece(false, next)))
            }
            Request::Plan { .. } => {
                let page = told.seen.lock().unwrap().page;
                told.plans(page.then(|| self.piece(true, 0)))
            }
            Request::Work { piece, .. } => {
                let of_page = piece.ppi == OF_PAGE;
                let worked = match of_page {
                    true => 0,
                    false => {
                        let mut seen = told.seen.lock().unwrap();
                        seen.worked += 1;
                        seen.worked
                    }
                };
                told.pass(worked);
                let (fails, stops) = told.plan.fails;
                if fails > 0 && worked == fails {
                    let key = if stops { wire::STOPPED } else { "finds.failed" };
                    return Err(wire::Failure {
                        key: key.to_string(),
                        args: Vec::new(),
                    });
                }
                match told.plan.outside {
                    true => Response::Output(json!({})),
                    false => Response::Native(wire::Native::new(())),
                }
            }
            Request::Found { piece, .. } => {
                let mut seen = told.seen.lock().unwrap();
                if piece.ppi == OF_PAGE {
                    seen.page = false;
                    return Ok(Response::Showing);
                }
                seen.read += 1;
                let read = seen.read;
                if read != told.plan.empty {
                    seen.finds.push(read);
                }
                match read == told.plan.shows {
                    true => Response::Showing,
                    false => Response::Done,
                }
            }
            Request::Tags { window, .. } => {
                let finder = FINDS.0.to_string();
                let held = match reach.ask(wire::Query::Held { window, finder })? {
                    wire::Answer::Held(held) => held,
                    _ => None,
                };
                let mut seen = told.seen.lock().unwrap();
                seen.asked += 1;
                seen.held = held;
                let tag = |find: &usize| {
                    let x = 30.0 * *find as f64;
                    wire::Tag {
                        corners: [[x, 20.0], [x, 30.0], [x + 10.0, 30.0], [x + 10.0, 20.0]],
                        page: 1,
                        rows: wire::Content::List(vec![wire::Content::Label(wire::Text::Plain(
                            format!("find {find}{}", seen.mark),
                        ))]),
                        color: [0, 0, 220],
                        wrong: false,
                        first: false,
                    }
                };
                Response::Tags(seen.finds.iter().map(tag).collect())
            }
            Request::Overlay { .. } => Response::Marks(Vec::new()),
            _ => Response::Done,
        })
    }
}


struct Shows {
    bench: Bench,
    told: Arc<Finds>,
    drag: crate::frame_tool::FrameDrag,
}

impl Shows {
    fn new(plan: Plan) -> Shows {
        let told = Arc::new(Finds {
            plan,
            ..Default::default()
        });
        let guest = Arc::clone(&told);
        let make: crate::GuestMaker = Arc::new(move || Box::new(Finding(Arc::clone(&guest))));
        let origin = match plan.outside {
            true => crate::Origin::Outside,
            false => crate::Origin::Module,
        };
        let mut bench = Bench::of(Arc::new(EngineRender), Arc::default(), |registrar| {
            registrar.guest_made(origin, make).unwrap()
        });
        let rect = json!({ "page": 1, "left": 9.0, "bottom": 9.0, "right": 90.0, "top": 90.0 });
        bench.run("finds.codes.frame", rect);
        Shows {
            bench,
            told,
            drag: crate::frame_tool::FrameDrag::new(FINDS),
        }
    }

    fn frame(&self) -> &HeldFrame {
        let held = self.bench.session.held_frame(self.bench.window, FINDS);
        held.unwrap()
    }

    fn tags(&self) -> Arc<[Tag]> {
        let view = crate::extension::ToolView::new(&self.bench.session, self.bench.window);
        self.drag.tags(&view).expect("the tags")
    }

    /// The pieces up to `n` read, the next one begun and held by the gate.
    fn release(&mut self, n: usize) {
        self.told.gate.store(n, Ordering::SeqCst);
        let told = Arc::clone(&self.told);
        let pieces = told.plan.pieces;
        self.bench.until("the pieces read", |bench| {
            let frame = bench.session.held_frame(bench.window, FINDS).unwrap();
            let seen = told.seen.lock().unwrap();
            match frame.state {
                FrameState::Failed(_) => true,
                FrameState::Read => n >= pieces && seen.read >= n,
                _ => seen.read >= n && seen.worked > n,
            }
        });
    }

    /// The words of each tag, its plain text alone.
    fn words(&self) -> Vec<String> {
        let words = |tag: &Tag| match &tag.rows {
            Content::List(rows) => match rows.first() {
                Some(Content::Label(Text::Plain(words))) => words.clone(),
                _ => "View's words".to_string(),
            },
            _ => "View's words".to_string(),
        };
        self.tags().iter().map(words).collect()
    }

    /// What `Held` told when the guest was last asked for its tags.
    fn held(&self) -> wire::Held {
        let held = self.told.seen.lock().unwrap().held.clone();
        held.expect("asked for its tags")
    }

    /// How often the guest was asked for its tags.
    fn asked(&self) -> usize {
        self.told.seen.lock().unwrap().asked
    }

    /// The guest answers its plans with `PlanShowing` from now, or no more.
    fn early(&self, early: bool) {
        self.told.early.store(early, Ordering::SeqCst);
    }

    /// The frame reads since `since`, whatever the clock of the run says.
    fn reads_since(&mut self, since: Instant) {
        let window = self.bench.window;
        (self.bench.session).set_frame_state(window, FrameState::Reading { since });
    }

    fn wakes(&self) -> Option<Instant> {
        self.bench.session.frame_wakes(Instant::now())
    }

    fn series(&self) -> Vec<bool> {
        self.tags().iter().map(|tag| tag.series).collect()
    }
}

/// With no census to come a piece of an extension from outside counts the engine's most plates, not the
/// window's inks: a page may draw inks the window does not know. With the census the same bound takes
/// the piece.
#[test]
fn an_outside_piece_counts_the_most_plates_with_no_census() {
    for census in [true, false] {
        let mut shows = Shows::new(Plan {
            pieces: 1,
            shows: 1,
            outside: true,
            ..Default::default()
        });
        let bench = &mut shows.bench;
        let id = bench.session.shown_document(bench.window).unwrap();
        bench.until("the census", |bench| {
            matches!(bench.session.info.get(&id), Some(InfoState::Ready(_)))
        });
        let session = &mut bench.session;
        let document = session.documents[&id].document.clone();
        let (wide, high) = session.render.raster(&document, 1, 72).unwrap();
        // The piece's whole tiles: the first one, cut by the page.
        let tile = u64::from(wide.min(TILE_SIDE)) * u64::from(high.min(TILE_SIDE));
        session.search_store = tile * plates_at(None, 72) as u64 - 1;
        if !census {
            let failed = InfoState::Failed(Error::new("info.read"));
            session.info.insert(id, failed);
        }
        // A frame anew: the first one may have been planned before the census.
        let rect = json!({ "page": 1, "left": 9.0, "bottom": 9.0, "right": 90.0, "top": 90.0 });
        bench.run("finds.codes.frame", rect);
        shows.told.gate.store(usize::MAX, Ordering::SeqCst);
        shows.bench.until("the frame's end", |bench| {
            let frame = bench.session.held_frame(bench.window, FINDS).unwrap();
            matches!(frame.state, FrameState::Read | FrameState::Failed(_))
        });
        match &shows.frame().state {
            FrameState::Read => assert!(census, "read with no census"),
            FrameState::Failed(error) => {
                let told = format!("{error:?}");
                assert!(!census && told.contains("too large to render"), "{told}");
            }
            _ => panic!("census {census}: neither read nor refused"),
        }
    }
}

/// the time of "Reading…" and the rest a frame waits for, each over since the last poll, wake
/// for one poll.
#[test]
fn a_time_over_since_the_last_poll_wakes_for_a_frame() {
    use crate::session::tests::{rest_ends, wakes_now};
    let mut shows = Shows::new(Plan {
        pieces: 1,
        shows: 1,
        ..Default::default()
    });
    shows.release(1);
    shows.bench.session.poll(&shows.bench.jobs);
    let over = Instant::now();
    shows.reads_since(over - READING);
    assert_eq!(shows.bench.session.wake_at(), Some(over), "Reading…");
    shows.bench.session.poll(&shows.bench.jobs);
    assert!(!wakes_now(&shows.bench.session), "Reading…, once");

    shows.release(1);
    let (session, window) = (&mut shows.bench.session, shows.bench.window);
    session.set_rest(Duration::from_secs(3600));
    session.poll(&shows.bench.jobs);
    session.set_frame_state(window, FrameState::Waiting);
    let over = rest_ends(session);
    assert_eq!(session.wake_at(), Some(over), "the rest");
    session.poll(&shows.bench.jobs);
    assert!(!wakes_now(session), "the rest, once");
}

/// before the guest shows, the frame is empty and then says "Reading…"; once it does, its
/// tags are the guest's after each piece and each command, a later `Done` takes nothing back, tags
/// equal to those shown are those, and between two pieces nothing is built.
/// the frame late, the guest is asked once more, by a wake of its own;
/// one late already when it begins to show is not.
#[test]
fn a_frame_that_shows_has_its_guests_tags_after_each_piece() {
    let mut shows = Shows::new(Plan {
        pieces: 3,
        shows: 1,
        empty: 2,
        ..Default::default()
    });
    let ahead = Instant::now() + Duration::from_secs(60);
    let late = Instant::now() - READING;
    shows.release(0);
    shows.reads_since(ahead);
    assert_eq!(shows.words(), [""; 0]);
    shows.reads_since(late);
    assert_eq!(shows.words(), ["View's words"]);
    assert!(shows.wakes().is_some());

    shows.reads_since(ahead);
    shows.release(1);
    assert_eq!(shows.words(), ["find 1"]);
    assert_eq!(shows.series(), [true]);
    assert!(!shows.held().late);
    let first = shows.tags();
    let asked = shows.asked();
    assert_eq!(shows.wakes(), Some(ahead + READING));

    shows.reads_since(late);
    assert!(Arc::ptr_eq(&first, &shows.tags()));
    assert!(shows.held().late);
    assert_eq!(shows.wakes(), None);
    assert!(Arc::ptr_eq(&first, &shows.tags()));
    assert_eq!(shows.asked(), asked + 1);

    // The second finds nothing and answers `Done`: asked again, the same boxes.
    shows.release(2);
    assert!(Arc::ptr_eq(&first, &shows.tags()));
    assert_eq!(shows.asked(), asked + 2);
    assert!(matches!(shows.frame().state, FrameState::Reading { .. }));

    shows.bench.run("finds.mark", json!({}));
    assert_eq!(shows.words(), ["find 1x"]);

    shows.release(3);
    assert!(matches!(shows.frame().state, FrameState::Read));
    assert_eq!(shows.words(), ["find 1x", "find 3x"]);
    assert_eq!(shows.series(), [true, true]);
    let seen = shows.told.seen.lock().unwrap();
    assert_eq!((seen.worked, seen.read), (3, 3), "each piece read once");
    drop(seen);

    let mut already = Shows::new(Plan {
        pieces: 2,
        shows: 1,
        ..Default::default()
    });
    already.release(0);
    already.reads_since(late);
    already.release(1);
    assert_eq!(already.words(), ["find 1"]);
    let asked = already.asked();
    assert_eq!(already.wakes(), None);
    assert_eq!(already.words(), ["find 1"]);
    assert_eq!(already.asked(), asked);
}

/// Stop Drawing ends the reading of a frame that shows as a
/// failure its guest learns, and what is shown stays; a frame that does not show yet goes, and so
/// does one that shows when its extension is switched off.
#[test]
fn a_stop_keeps_what_a_frame_shows() {
    let plan = Plan {
        pieces: 3,
        shows: 1,
        ..Default::default()
    };
    let mut shows = Shows::new(plan);
    shows.release(1);
    assert_eq!(shows.words(), ["find 1"]);
    assert_eq!(shows.bench.stores(), [FINDS]);
    let percent = shows.held().percent;
    assert!(percent.is_some());
    shows.bench.run("view.draw.stop", json!({}));
    assert_eq!(shows.words(), ["find 1"]);
    assert_eq!(shows.series(), [true]);
    let held = shows.held();
    assert_eq!(held.state, wire::HeldState::Failed);
    assert_eq!(held.failed.unwrap().key, "frame.stopped");
    assert_eq!(held.percent, percent);
    assert!(!shows.bench.session.tool_reads());
    assert_eq!(shows.bench.stores(), []);
    // The piece stopped returns; the polls after it begin nothing.
    shows.told.gate.store(usize::MAX, Ordering::SeqCst);
    (shows.bench).until("the piece let go", |bench| !bench.session.busy());
    for _ in 0..3 {
        shows.bench.session.poll(&shows.bench.jobs);
        assert!(!shows.bench.session.busy());
    }
    let seen = shows.told.seen.lock().unwrap();
    assert_eq!((seen.worked, seen.read), (2, 1));
    drop(seen);

    let goes = |shown: usize, id: &str, settings: Value| {
        let mut shows = Shows::new(plan);
        shows.release(shown);
        assert_eq!(shows.frame().showing, shown > 0);
        shows.bench.run(id, settings);
        let held = shows.bench.session.held_frame(shows.bench.window, FINDS);
        assert!(held.is_none(), "{id}");
        assert_eq!(shows.bench.stores(), [], "{id}");
        shows.told.gate.store(usize::MAX, Ordering::SeqCst);
    };
    goes(0, "view.draw.stop", json!({}));
    let off = json!({ "id": "finds.shop", "on": false });
    goes(1, "app.extension", off);
}

/// other layers and other inks begin with nothing shown.
#[test]
fn other_layers_and_other_inks_begin_with_nothing_shown() {
    let mut shows = Shows::new(Plan {
        pieces: 2,
        shows: 1,
        ..Default::default()
    });
    let window = shows.bench.window;
    for other in ["layers", "inks"] {
        shows.release(2);
        assert!(shows.frame().showing, "{other}");
        assert_eq!(shows.series(), [true, true], "{other}");
        shows.told.gate.store(0, Ordering::SeqCst);
        *shows.told.seen.lock().unwrap() = Seen::default();
        match other {
            "layers" => shows.bench.session.with_view(window, |view| {
                view.layers.choice = ifpdf_view_drawing::LayerChoice::Absent;
            }),
            _ => shows.bench.run(
                "ink.color.rgb",
                json!({ "ink": "PANTONE 485 C", "r": 200, "g": 220, "b": 240 }),
            ),
        }
        shows.bench.until("the frame begun anew", |bench| {
            let frame = bench.session.held_frame(window, FINDS).unwrap();
            matches!(frame.state, FrameState::Reading { .. })
        });
        assert!(!shows.frame().showing, "{other}");
        assert!(shows.tags().iter().all(|tag| !tag.series), "{other}");
        let told = Arc::clone(&shows.told);
        (shows.bench).until("the frame planned anew", |_| {
            !told.seen.lock().unwrap().planned.is_empty()
        });
        assert!(!told.seen.lock().unwrap().planned[0].showing, "{other}");
    }

    // In the middle of a reading too, by another choice of layers or another frame.
    for other in ["layers", "frame"] {
        let mut shows = Shows::new(Plan {
            pieces: 2,
            shows: 1,
            ..Default::default()
        });
        let window = shows.bench.window;
        shows.release(1);
        assert!(matches!(shows.frame().state, FrameState::Reading { .. }));
        assert_eq!(shows.series(), [true], "{other}");
        match other {
            "layers" => shows.bench.session.with_view(window, |view| {
                view.layers.choice = ifpdf_view_drawing::LayerChoice::Absent;
            }),
            _ => shows.bench.run(
                "finds.codes.frame",
                json!({ "page": 1, "left": 20.0, "bottom": 20.0, "right": 80.0, "top": 80.0 }),
            ),
        }
        shows.bench.until("the frame begun anew", |bench| {
            !bench.session.held_frame(window, FINDS).unwrap().showing
        });
        assert!(shows.tags().iter().all(|tag| !tag.series), "{other}");
        shows.told.gate.store(usize::MAX, Ordering::SeqCst);
    }
}

/// a frame whose plan is answered `PlanShowing` shows
/// before its piece is read, and while it waits for the memory too, which changes it once.
#[test]
fn a_frame_shows_by_its_plan_before_its_piece() {
    let plan = Plan {
        pieces: 2,
        waits: true,
        ..Default::default()
    };
    let mut shows = Shows::new(plan);
    shows.early(true);
    shows.release(0);
    assert_eq!(shows.words(), ["find 0"]);
    assert_eq!(shows.series(), [true]);
    assert!(shows.held().showing);
    assert_eq!(shows.told.seen.lock().unwrap().read, 0);
    shows.told.gate.store(usize::MAX, Ordering::SeqCst);

    let mut waits = Shows::new(plan);
    waits.bench.session.on_pressure(Pressure::Warning);
    waits.bench.until("the frame waits", |bench| {
        let frame = bench.session.held_frame(bench.window, FINDS).unwrap();
        !bench.session.busy() && matches!(frame.state, FrameState::Waiting)
    });
    assert!(!waits.bench.session.poll(&waits.bench.jobs));
    waits.early(true);
    assert!(waits.bench.session.poll(&waits.bench.jobs), "it shows");
    assert_eq!(waits.words(), ["find 0"]);
    let held = waits.held();
    assert_eq!((held.state, held.showing), (wire::HeldState::Waiting, true));
    assert!(!waits.bench.session.poll(&waits.bench.jobs), "it rests");
    assert_eq!(waits.told.seen.lock().unwrap().worked, 0);
}

/// a failure before the guest shows says View's words; one after it keeps the guest's
/// tags and reaches the guest in `Held`; a guest stopped by it leaves View's words.
#[test]
fn a_failure_after_the_guest_shows_leaves_its_tags() {
    let plan = |shows, fails| Plan {
        pieces: 3,
        shows,
        fails,
        ..Default::default()
    };
    let mut before = Shows::new(plan(2, (1, false)));
    before.release(1);
    assert!(matches!(before.frame().state, FrameState::Failed(_)));
    assert_eq!(before.words(), ["View's words"]);
    assert_eq!(before.series(), [false]);

    let mut after = Shows::new(plan(1, (2, false)));
    after.release(1);
    after.release(2);
    assert!(matches!(after.frame().state, FrameState::Failed(_)));
    assert_eq!(after.words(), ["find 1"]);
    assert_eq!(after.series(), [true]);
    let held = after.held();
    assert_eq!(held.state, wire::HeldState::Failed);
    assert!(held.failed.is_some());

    let mut stopped = Shows::new(plan(1, (2, true)));
    stopped.release(1);
    assert_eq!(stopped.words(), ["find 1"]);
    stopped.release(2);
    assert_eq!(stopped.words(), ["View's words"]);
    assert_eq!(stopped.series(), [false]);
}

/// of a piece of a page's search `Showing` is `Done`, and an outside guest may answer it;
/// so it is with `PlanShowing`, which of a page is `Plan`, a page in work by a pass too.
#[test]
fn showing_is_done_of_a_page_and_open_to_an_outside_guest() {
    let mut page = Shows::new(Plan {
        pieces: 1,
        ..Default::default()
    });
    page.release(1);
    page.early(true);
    page.bench.run("finds.page", json!({}));
    let told = Arc::clone(&page.told);
    page.bench
        .until("the page's piece read", |_| !told.seen.lock().unwrap().page);
    assert!(!page.frame().showing);
    assert_eq!(page.words(), ["find 1"], "its guest answers on");
    assert_eq!(page.series(), [false]);

    let mut pass = Shows::new(Plan {
        pieces: 1,
        pass: true,
        ..Default::default()
    });
    pass.release(1);
    pass.early(true);
    pass.bench.run("finds.page", json!({}));
    let work = |bench: &Bench| bench.session.in_work(bench.window, FINDS);
    pass.bench
        .until("the pass at work", |bench| work(bench) == Some(1));
    pass.bench.run("finds.mark", json!({}));
    assert_eq!(work(&pass.bench), Some(1), "planned again by the command");
    pass.told.gate.store(usize::MAX, Ordering::SeqCst);

    let mut outside = Shows::new(Plan {
        pieces: 2,
        shows: 1,
        outside: true,
        ..Default::default()
    });
    outside.release(1);
    assert_eq!(outside.words(), ["find 1"]);
    assert_eq!(outside.series(), [true]);
    outside.release(2);
    assert_eq!(outside.words(), ["find 1", "find 2"]);

    let mut early = Shows::new(Plan {
        pieces: 1,
        outside: true,
        ..Default::default()
    });
    early.early(true);
    early.release(0);
    assert_eq!(early.words(), ["find 0"]);
    early.release(1);
    assert!(matches!(early.frame().state, FrameState::Read));
}

/// a turn of Show Whole Media Box lets go at once of what was found on the document's pages, a
/// held frame with it, though the document stays, and the extensions hear of the document again, whose
/// own findings go then; a piece that was worked on meanwhile comes to nothing.
#[test]
fn a_turn_of_the_area_lets_go_of_what_was_found() {
    let mut bench = Bench::new();
    let name = format!("ifpdf-held-frame-area-{}.pdf", std::process::id());
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, ifpdf_view_document::testing::marked_sheet_pdf()).unwrap();
    let first = bench.session.view(bench.window).unwrap().document();
    bench.run("file.open", json!({ "path": path.to_str().unwrap() }));
    bench.until("the sheet shown", |bench| {
        let shown = bench.session.view(bench.window).unwrap().document();
        !bench.session.busy() && shown != first
    });
    std::fs::remove_file(&path).unwrap();
    for (on, pieces) in [(true, 1), (false, 40)] {
        bench.frame(pieces);
        bench.until("a piece read", |bench| bench.told.lock().unwrap().read > 0);
        assert!(bench.session.held_frame(bench.window, STRIPS).is_some());
        let stores = bench.stores();
        bench.told.lock().unwrap().heard.clear();
        bench.run("view.media", json!({ "shown": on }));
        assert_eq!(bench.told.lock().unwrap().heard, ["again", "frame"], "{on}");
        let none = |bench: &Bench| {
            assert!(
                bench.session.held_frame(bench.window, STRIPS).is_none(),
                "{on}"
            );
            assert_eq!(bench.stores(), [], "{on}, before {stores:?}");
        };
        none(&bench);
        let read = bench.told.lock().unwrap().read;
        bench.until("at rest", |bench| !bench.session.busy());
        none(&bench);
        assert_eq!(bench.told.lock().unwrap().read, read, "{on}");
    }
}

/// What Reopen does not bring back: the profile an extension gave has a line's part of its own, which
/// names the extension; taken back, there is none. Nor is there one for the file's own profile given
/// again: it replaces nothing.
#[test]
fn a_profile_an_extension_gave_is_told_as_not_kept() {
    fn told(texts: &crate::Texts, text: &Text) -> String {
        let get = |key, args: &[_]| texts.get(&crate::Language::ENGLISH, key, args).unwrap();
        match text {
            Text::Key(key) => get(key, &[]),
            Text::Message { key, args } => get(key, args),
            Text::Plain(text) => text.clone(),
            Text::Join(parts) => parts.iter().map(|text| told(texts, text)).collect(),
        }
    }
    let mut bench = Bench::new();
    let window = bench.window;
    assert_eq!(bench.session.not_kept(), []);
    let profile: Arc<[u8]> = ifpdf_view_document::testing::cmyk_profile("Paper").into();
    let shop = |bench: &mut Bench| {
        let (name, icc) = ("Shop".to_string(), Arc::clone(&profile));
        (bench.session).give_profile(window, "strips.shop", name, icc);
    };
    shop(&mut bench);
    bench.until("the profile in force", |bench| {
        bench.session.view(window).unwrap().given().is_some()
    });
    let lines = bench.session.not_kept();
    let [line] = &lines[..] else {
        panic!("one document: {lines:?}")
    };
    let line = told(bench.registrar.text_tables(), line);
    let given = ": the simulation profile “Shop” of the extension Strips";
    assert!(line.ends_with(given), "{line}");
    // One that stands for the files opened, this one among them, is there again as it is opened.
    let on_open = |bench: &mut Bench, files| {
        let (name, icc) = ("Shop".to_string(), Arc::clone(&profile));
        (bench.session).give_on_open("strips.shop", name, icc, files);
        bench.until("the profile stands", |bench| !bench.session.busy());
    };
    on_open(&mut bench, wire::OpenedFiles::Every);
    assert_eq!(bench.session.not_kept(), []);
    bench.session.take_back_on_open("strips.shop");
    assert_eq!(bench.session.not_kept(), lines);
    // Beside it the pages with something left out, by their number.
    let document = bench.session.shown_document(window).expect("a document");
    let names =
        ifpdf_view_drawing::testing::paint_names(&bench.session.documents[&document].document, 1);
    let names: ifpdf_view_drawing::PaintNames = names.into_iter().collect();
    let set = Some((names.clone(), wire::Native::new(names)));
    (bench.session).leave_out(window, "strips.shop", document.0, 1, set);
    let [line] = &bench.session.not_kept()[..] else {
        panic!("one document")
    };
    let line = told(bench.registrar.text_tables(), line);
    assert!(
        line.contains(": 1 page with a hidden part, the simulation"),
        "{line}"
    );
    (bench.session).take_back_left_out(window, "strips.shop", None);
    assert_eq!(bench.session.not_kept(), lines);
    bench.session.take_back_profile(window, "strips.shop");
    assert_eq!(bench.session.not_kept(), []);

    let own = ifpdf_view_document::testing::cmyk_profile("Newsprint");
    let name = format!("ifpdf-own-profile-given-{}.pdf", std::process::id());
    let path = std::env::temp_dir().join(name);
    let pdf = ifpdf_view_document::testing::printed_pdf(Some(own.clone()));
    std::fs::write(&path, pdf).unwrap();
    bench.run("file.open", json!({ "path": path.to_str().unwrap() }));
    bench.until("the file with a profile shown", |bench| {
        let document = bench.session.shown_document(window);
        let picture = document.and_then(|id| bench.session.picture_profile(id));
        !bench.session.busy() && matches!(picture, Some(PictureProfile::Own { .. }))
    });
    (bench.session).give_profile(window, "strips.shop", "Shop".to_string(), own.into());
    bench.until("the file's own profile given", |bench| {
        bench.session.view(window).unwrap().given().is_some()
    });
    assert_eq!(bench.session.not_kept(), []);
    // The file opens again under its own.
    shop(&mut bench);
    on_open(&mut bench, wire::OpenedFiles::WithoutOwn);
    assert_eq!(bench.session.not_kept().len(), 1);
    std::fs::remove_file(&path).unwrap();
}

/// The warnings a thread writes to the log, each by its fields.
#[derive(Default)]
struct Warnings(Arc<Mutex<Vec<String>>>);

impl tracing::Subscriber for Warnings {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        *metadata.level() == tracing::Level::WARN
    }

    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        struct Fields(String);
        impl tracing::field::Visit for Fields {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.0.push_str(&format!("{field} = {value:?}; "));
            }
        }
        let mut fields = Fields(String::new());
        event.record(&mut fields);
        self.0.lock().unwrap().push(fields.0);
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

/// Whether a request is news, answered by [`wire::Response::Done`] and nothing else to do. With no
/// arm for the rest: a request added to the interface is told here, and one that is news stands in
/// [`every_news`] too.
fn is_news(request: &wire::Request) -> bool {
    use wire::Request as R;
    match request {
        R::Opened { .. }
        | R::Page { .. }
        | R::Linked { .. }
        | R::Tabs { .. }
        | R::Frame { .. }
        | R::Simulation { .. }
        | R::SimulationRefused { .. }
        | R::SimulationOnOpenRefused { .. }
        | R::Closed { .. }
        | R::Read { .. }
        | R::Shown { .. }
        | R::SizeTaken { .. } => true,
        R::Run { .. }
        | R::Pointer { .. }
        | R::Key { .. }
        | R::Shape { .. }
        | R::Overlay { .. }
        | R::Options { .. }
        | R::Aim { .. }
        | R::Claims { .. }
        | R::Tags { .. }
        | R::Popup { .. }
        | R::Menu { .. }
        | R::CheckSettings { .. }
        | R::CheckStatus { .. }
        | R::CheckNote { .. }
        | R::CheckOverlay { .. }
        | R::Takes { .. }
        | R::Treatment { .. }
        | R::Marks { .. }
        | R::CommentButtons { .. }
        | R::Panel { .. }
        | R::Rows { .. }
        | R::RowsAt { .. }
        | R::Offered { .. }
        | R::Window { .. }
        | R::SettingsTab { .. }
        | R::Pick { .. }
        | R::Plan { .. }
        | R::Work { .. }
        | R::Found { .. }
        | R::Reads { .. }
        | R::Checked { .. }
        | R::Switch { .. }
        | R::SwitchStatus { .. }
        | R::ModeOptions { .. }
        | R::Sizes
        | R::InkOpacity { .. }
        | R::MethodOpacity { .. }
        | R::Describe { .. }
        | R::Draw { .. }
        | R::TakesPdf { .. }
        | R::Make { .. }
        | R::Question { .. } => false,
    }
}

/// The news of the interface to the extension `id` about `window`, its closing last.
fn every_news(id: &str, window: u64) -> Vec<wire::Request> {
    use wire::Request as R;
    vec![
        R::Opened {
            window,
            again: false,
        },
        R::Opened {
            window,
            again: true,
        },
        R::Page { window },
        R::Linked { window },
        R::Tabs { window },
        R::Frame { window },
        R::Simulation { window },
        R::SimulationRefused {
            window,
            name: "Shop".to_string(),
            reason: wire::ProfileRefused::Damaged,
        },
        R::SimulationOnOpenRefused {
            name: "Shop".to_string(),
            reason: wire::ProfileRefused::Damaged,
        },
        R::Read { window },
        R::Shown {
            window,
            tool: id.to_string(),
        },
        R::SizeTaken { window, id: None },
        R::Closed { window },
    ]
}

/// Each extension of View's own answers every news with `Done`, whether it has a use for it or not:
/// another answer or a refusal is a line of the log that tells of no fault.
#[test]
fn views_own_extensions_take_every_news() {
    let bench = Bench::new();
    let guests = bench.session.listing.guests.iter();
    let own = guests.filter(|hosted| hosted.origin() == crate::Origin::BuiltIn);
    let mut own: Vec<&'static str> = own.map(|hosted| hosted.id()).collect();
    own.sort_unstable();
    let mut listed = crate::BUILT_IN.map(|extension| extension.id);
    listed.sort_unstable();
    assert_eq!(own, listed);

    // While a process has one subscriber, a warning first given on another thread is kept as off
    // for all of them.
    let _second = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
    let warnings = Warnings::default();
    let lines = Arc::clone(&warnings.0);
    let mut failed = Vec::new();
    tracing::subscriber::with_default(warnings, || {
        for id in own {
            for news in every_news(id, bench.window.0) {
                assert!(is_news(&news), "{news:?}");
                let told = format!("{news:?}");
                bench.session.tell_guest(id, news);
                let lines = std::mem::take(&mut *lines.lock().unwrap());
                failed.extend(lines.into_iter().map(|line| format!("{told}: {line}")));
            }
        }
        // An answer out of place is seen here: the guest of these tests gives one to a run.
        let run = wire::Request::Run {
            window: None,
            command: "strips.read".to_string(),
            settings: json!({}),
        };
        bench.session.tell_guest("strips.shop", run);
        let lines = lines.lock().unwrap();
        let told = lines.iter().any(|line| line.contains("news failed"));
        assert!(told, "a line of the log: {lines:#?}");
    });
    assert!(failed.is_empty(), "{failed:#?}");
}
