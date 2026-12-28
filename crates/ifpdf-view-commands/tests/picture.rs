//! the picture of a page or of its part, asked by an
//! extension of View's own.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ifpdf_host::Cancel;
use ifpdf_view_commands::jobs::{JobError, Jobs};
use ifpdf_view_commands::{
    PagePicture, PictureOf, Registrar, RunContext, Session, ViewExtension, WindowId,
};
use ifpdf_view_document::Document;
use ifpdf_view_document::testing::{boxed_pages_pdf, separation};
use ifpdf_view_drawing::{
    Composite, DrawError, EngineRender, InkKind, Overlay, OwnColor, PlatesRequest, Render,
    ShownInk, ShownInks, Substrate, SubstrateKind, Tile, WideColor, canceled, testing,
};
use serde_json::json;

/// How long a wait for another thread lasts before the test fails: a guard, no measure.
const HANG: Duration = Duration::from_secs(60);

/// The page's crop box, off the origin of its user space.
const CROP: [f64; 4] = [20.0, -30.0, 220.0, 300.0];
const FIELD: [u8; 3] = [0, 40, 200];
const MARK: [u8; 3] = [210, 0, 30];
const WHITE: [u8; 3] = [255; 3];
/// The field's and the mark's colors of the covering tests: every channel of each is 0 or 255, so
/// printed as Normal inks they give [0, 0, 255], neither of them.
const AQUA: [u8; 3] = [0, 255, 255];
const PINK: [u8; 3] = [255, 0, 255];
/// The place of the mark of the covering tests, and its center.
const MARKED: [f64; 4] = [30.0, 275.0, 50.0, 285.0];
const CENTER: [f64; 2] = [40.0, 280.0];

/// The engine, that waits in a drawing while it is held, until it is told to stop.
#[derive(Default)]
struct Held {
    hold: AtomicBool,
    reached: AtomicBool,
    /// Whether the drawing held was told.
    told: Mutex<Option<bool>>,
}

impl Render for Held {
    fn plates(&self, document: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        if self.hold.load(Ordering::SeqCst) {
            self.reached.store(true, Ordering::SeqCst);
            let start = Instant::now();
            while !canceled(&request.cancel) && start.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(1));
            }
            *self.told.lock().expect("the held drawing") = Some(canceled(&request.cancel));
        }
        EngineRender.plates(document, request)
    }

    fn composite(
        &self,
        document: &Document,
        tile: &Tile,
        shown: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        EngineRender.composite(document, tile, shown)
    }

    fn tints(&self, document: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
        EngineRender.tints(document, equivalent)
    }

    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
        EngineRender.from_lab(lab)
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        EngineRender.to_lab(color)
    }

    fn size(&self, document: &Document, page: usize) -> Result<[f64; 2], DrawError> {
        EngineRender.size(document, page)
    }

    fn raster(&self, document: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        EngineRender.raster(document, page, ppi)
    }

    fn info(&self, document: &Document, cancel: &Cancel) -> ifpdf_view_document::FileInfo {
        EngineRender.info(document, cancel)
    }
}

/// A session with one window, and its pool.
struct Bench {
    registrar: Registrar,
    session: Session,
    jobs: Jobs,
    window: WindowId,
    render: Arc<Held>,
    file: Option<std::path::PathBuf>,
}

impl Drop for Bench {
    fn drop(&mut self) {
        if let Some(file) = &self.file {
            let _ = std::fs::remove_file(file);
        }
    }
}

impl Bench {
    fn new() -> Bench {
        let mut registrar = Registrar::new();
        registrar.add(&ViewExtension).expect("View's own registers");
        let render = Arc::new(Held::default());
        let mut session = Session::new(Arc::clone(&render) as Arc<dyn Render>);
        let window = session.open_window();
        session.set_area(window, 800.0, 600.0, 1.0);
        let jobs = Jobs::new(2, None);
        Bench {
            registrar,
            session,
            jobs,
            window,
            render,
            file: None,
        }
    }

    /// Asks for a page of the field, in Cyan, with a mark of its own ink over `mark`, turned by
    /// `rotate`; the document still opens.
    fn ask(&mut self, name: &str, rotate: u32, mark: [f64; 4]) {
        self.ask_page(name, rotate, false, mark);
    }

    /// As [`Bench::ask`]; a mark that overprints keeps the field under it.
    fn ask_page(&mut self, name: &str, rotate: u32, overprint: bool, [x0, y0, x1, y1]: [f64; 4]) {
        let [left, bottom, right, top] = CROP;
        let boxes = format!(
            "/MediaBox [0 -50 400 400] /CropBox [{left} {bottom} {right} {top}] /Rotate {rotate}"
        );
        let mark = separation("Mark", [0.0, 1.0, 0.0, 0.0]);
        let state = if overprint { "/O gs " } else { "" };
        let content = format!(
            "1 0 0 0 k 0 -50 400 450 re f {state}/M cs 1 scn {x0} {y0} {} {} re f",
            x1 - x0,
            y1 - y0
        );
        let resources = format!(
            "<< /ColorSpace << /M {mark} >> /ExtGState << /O << /OP true /op true >> >> >>"
        );
        let bytes = boxed_pages_pdf(&[(boxes, resources, content.into_bytes())]);
        let file = format!("ifpdf-view-picture-{}-{name}.pdf", std::process::id());
        let path = std::env::temp_dir().join(file);
        std::fs::write(&path, bytes).expect("the file is written");
        let mut cx = RunContext::new(&mut self.session, Some(self.window), &self.jobs);
        let settings = json!({ "path": path });
        self.file = Some(path);
        (self
            .registrar
            .registry()
            .run_json(&mut cx, "file.open", settings))
        .expect("it opens");
    }

    fn settle(&mut self) {
        let start = Instant::now();
        self.session.poll(&self.jobs);
        while self.session.busy() {
            assert!(start.elapsed() < HANG, "nothing runs");
            std::thread::sleep(Duration::from_millis(1));
            self.session.poll(&self.jobs);
        }
    }

    fn picture(&self, area: [f64; 4], longest: u32, inks: ShownInks) -> PagePicture {
        let of = PictureOf {
            area,
            longest,
            inks,
        };
        let job = (self.session.page_picture(self.window, of)).expect("the picture is asked");
        let picture = self.jobs.spawn(job).wait();
        let picture = picture.unwrap_or_else(|error| panic!("{error:?}"));
        *picture.downcast::<PagePicture>().expect("a page's picture")
    }

    fn refused(&self, area: [f64; 4], longest: u32) -> Option<&'static str> {
        let inks = both();
        let of = PictureOf {
            area,
            longest,
            inks,
        };
        (self.session.page_picture(self.window, of).err()).map(|error| error.code)
    }
}

fn inks(shown: &[(&str, [u8; 3])]) -> ShownInks {
    let ink = |(name, color): &(&str, [u8; 3])| ShownInk {
        name: name.to_string(),
        color: Some(WideColor::from_srgb(*color)),
        kind: InkKind::Normal,
        opacity: 0,
    };
    ShownInks {
        inks: shown.iter().map(ink).collect(),
        ..ShownInks::default()
    }
}

fn both() -> ShownInks {
    inks(&[("Cyan", FIELD), ("Mark", MARK)])
}

fn onto(picture: &PagePicture, [x, y]: [f64; 2]) -> [f64; 2] {
    let [a, b, c, d, e, f] = picture.to_image;
    [a * x + c * y + e, b * x + d * y + f]
}

/// The color under a point of the page's user space.
fn color(picture: &PagePicture, at: [f64; 2]) -> [u8; 3] {
    let [x, y] = onto(picture, at).map(|v| v as usize);
    let image = &picture.image;
    let at = (y * image.width() as usize + x) * 4;
    let [r, g, b, alpha] = image.rgba()[at..at + 4] else {
        panic!("a pixel");
    };
    assert_eq!(alpha, 255, "opaque");
    [r, g, b]
}

fn close(a: [f64; 2], b: [f64; 2]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
}

/// the corner of a page that shows at its top left, with a mark beside it, unturned and turned
/// by 90° clockwise (ISO 32000-2:2020, Table 31, `Rotate`: the bottom left corner comes there).
#[test]
fn a_pages_picture_is_of_its_area_in_its_inks() {
    let [left, bottom, _, top] = CROP;
    // The mark 10 pt from the corner along x and 15 pt along y, 20 × 10 pt.
    let cases = [
        (0, [left, top], [30.0, 275.0, 50.0, 285.0], -1.0),
        (90, [left, bottom], [30.0, -15.0, 50.0, -5.0], 1.0),
    ];
    for (rotate, [x, y], mark, inward) in cases {
        let mut bench = Bench::new();
        bench.ask(&format!("turned-{rotate}"), rotate, mark);
        bench.settle();
        let far = y + inward * 60.0;
        let area = [x, y.min(far), x + 40.0, y.max(far)];
        let center = [(mark[0] + mark[2]) / 2.0, (mark[1] + mark[3]) / 2.0];
        let beside = [center[0] + 15.0, center[1]];

        let picture = bench.picture(area, 101, both());
        assert_eq!(color(&picture, center), MARK, "/Rotate {rotate}");
        assert_eq!(color(&picture, beside), FIELD, "/Rotate {rotate}");
        let corner = onto(&picture, [x, y]);
        assert!(close(corner, [0.0, 0.0]), "/Rotate {rotate}: {corner:?}");
        let sides = [picture.image.width(), picture.image.height()];
        let (long, short) = (sides[0].max(sides[1]), sides[0].min(sides[1]));
        assert_eq!(sides[0] > sides[1], rotate == 90, "{sides:?}");
        let most = 101.0 + 60.0 / 72.0 + 2.0;
        assert!((101.0..most).contains(&f64::from(long)), "{sides:?}");
        assert!(f64::from(short) >= f64::from(long) * 40.0 / 60.0 - 2.0);

        let field = bench.picture(area, 101, inks(&[("Cyan", FIELD)]));
        assert_eq!(color(&field, center), WHITE, "the mark's ink left out");
        assert_eq!(color(&field, beside), FIELD);

        // Half of it off the page: what is on it alone, from the page's edge.
        let half = [x - 40.0, area[1], x + 40.0, area[3]];
        let cut = bench.picture(half, 101, both());
        assert_eq!(cut.to_image, picture.to_image);
        assert_eq!([cut.image.width(), cut.image.height()], sides);
        assert!(cut.image.rgba() == picture.image.rgba(), "the same pixels");
    }
}

/// a side of 72 pt, whose ends go through the device matrix with a last digit over, asked at 256
/// pixels is drawn at 256 ppi.
#[test]
fn a_last_digit_does_not_raise_the_resolution() {
    let mut bench = Bench::new();
    bench.ask("digit", 0, [30.0, 275.0, 50.0, 285.0]);
    bench.settle();
    let picture = bench.picture([100.0, 0.1, 136.0, 72.1], 256, both());
    let scale = picture.to_image[0];
    assert!((scale - 256.0 / 72.0).abs() < 1e-9, "{} ppi", scale * 72.0);
}

/// a picture with nothing to draw is refused before any job.
#[test]
fn a_picture_of_no_page_is_refused() {
    let refused = Some("page.picture");
    let on = [100.0, 100.0, 140.0, 160.0];
    let mut bench = Bench::new();
    assert_eq!(bench.refused(on, 100), refused, "no document");
    bench.ask("refused", 0, [30.0, 275.0, 50.0, 285.0]);
    assert_eq!(bench.refused(on, 100), refused, "it still opens");
    bench.settle();
    assert_eq!(bench.refused(on, 100), None);
    assert_eq!(bench.refused(on, 4096), None);
    let off = [0.0, -45.0, 15.0, -35.0];
    assert_eq!(bench.refused(off, 100), refused, "off the crop box");
    assert_eq!(bench.refused(on, 0), refused);
    assert_eq!(bench.refused(on, 4097), refused);
}

/// a job stopped while the page is drawn tells the drawing, and ends as stopped.
#[test]
fn a_stop_reaches_the_drawing() {
    let mut bench = Bench::new();
    bench.ask("stopped", 0, [30.0, 275.0, 50.0, 285.0]);
    bench.settle();
    let of = PictureOf {
        area: [100.0, 100.0, 140.0, 160.0],
        longest: 300,
        inks: both(),
    };
    let job = (bench.session.page_picture(bench.window, of)).expect("the picture is asked");
    bench.render.hold.store(true, Ordering::SeqCst);
    let run = bench.jobs.spawn(job);
    let start = Instant::now();
    while !bench.render.reached.load(Ordering::SeqCst) {
        assert!(start.elapsed() < HANG, "the drawing begins");
        std::thread::sleep(Duration::from_millis(1));
    }
    run.stop();
    assert!(matches!(run.wait(), Err(JobError::Stopped)));
    assert_eq!(*bench.render.told.lock().expect("a drawing"), Some(true));
}

/// The field's ink and the mark's, the mark's of `kind` and `opacity`, mixed as `overlay` says.
fn covering(kind: InkKind, opacity: u8, overlay: Overlay) -> ShownInks {
    let mut shown = inks(&[("Cyan", AQUA), ("Mark", PINK)]);
    (shown.inks[1].kind, shown.inks[1].opacity) = (kind, opacity);
    shown.overlay = overlay;
    shown
}

/// A session with the page of the covering tests open: the mark overprints the field.
fn overprinted(name: &str) -> Bench {
    let mut bench = Bench::new();
    bench.ask_page(name, 0, true, MARKED);
    bench.settle();
    bench
}

/// The mark's color over the field's.
fn both_printed() -> [u8; 3] {
    testing::overprinted(&[(AQUA, 255), (PINK, 255)])
}

/// The picture of the mark and of the field around it.
fn marked(bench: &Bench, shown: ShownInks) -> PagePicture {
    bench.picture([20.0, 260.0, 60.0, 300.0], 100, shown)
}

/// an Opaque ink of the inks asked hides the field's ink under it.
#[test]
fn an_opaque_ink_covers_in_the_picture() {
    let bench = overprinted("opaque");
    let printed = marked(&bench, covering(InkKind::Normal, 0, Overlay::Simple));
    assert_eq!(
        color(&printed, CENTER),
        both_printed(),
        "the field is under"
    );
    let covered = marked(&bench, covering(InkKind::Opaque, 255, Overlay::Simple));
    assert_eq!(color(&covered, CENTER), PINK);
}

/// a Semi-opaque ink of 50 % in Simulation is mixed as light with what it covers.
///
///
/// 50 % is the opacity 128 of 255, so at a solid it hides a = 128 · 255 = 32640 of 65025 of
/// the pixel. Its level, the mark alone, has that weight; the last level, the mark over the field,
/// the rest. Both are mixed as light (IEC 61966-2-1) in the wide RGB.
#[test]
fn a_semi_opaque_ink_is_mixed_in_the_picture() {
    let bench = overprinted("semi-opaque");
    let picture = marked(&bench, covering(InkKind::Opaque, 128, Overlay::Simulation));
    let light = |word: f64| match word / 65535.0 {
        low if low <= 0.04045 => low / 12.92,
        high => ((high + 0.055) / 1.055).powf(2.4),
    };
    let word = |light: f64| {
        let encoded = match light <= 0.003_130_8 {
            true => 12.92 * light,
            false => 1.055 * light.powf(1.0 / 2.4) - 0.055,
        };
        (encoded * 65535.0 + 0.5) as u16
    };
    let [mark, field] = [PINK, AQUA].map(|color| WideColor::from_srgb(color).words());
    let hides = 32640.0 / 65025.0;
    let mixed = [0, 1, 2].map(|c| {
        let [mark, field] = [mark[c], field[c]].map(f64::from);
        word(hides * light(mark) + (1.0 - hides) * light(mark * field / 65535.0))
    });
    let [ours, want] = [color(&picture, CENTER), WideColor::new(mixed).srgb()];
    for (one, other) in ours.into_iter().zip(want) {
        assert!(one.abs_diff(other) <= 1, "{ours:?}, not {want:?}");
    }
}

/// the picture is over white, whatever substrate the inks asked name.
#[test]
fn a_substrate_is_not_laid_in_the_picture() {
    let bench = overprinted("substrate");
    let over_white = covering(InkKind::Opaque, 128, Overlay::Simulation);
    let mut over_board = over_white.clone();
    over_board.substrate = Substrate {
        kind: SubstrateKind::Paper,
        color: [190, 150, 100],
    };
    let [white, board] = [over_white, over_board].map(|shown| marked(&bench, shown));
    assert!(white.image.rgba() == board.image.rgba(), "the same pixels");
}
