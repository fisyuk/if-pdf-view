//! The session's views, openings and pictures, headless. Inside
//! the crate, since the openings' part applies finished jobs by the session's own function.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use ifpdf_host::Cancel;
use ifpdf_view_document::testing::{inks_pdf, layers_pdf, pages_pdf};
use ifpdf_view_document::{Document, Tilt};
use ifpdf_view_drawing::{
    Composite, DrawError, EngineRender, Field, GROUND_PIXELS, GROUND_SIDE, KEPT_BYTES, Kept,
    OVERVIEW, OwnColor, PageBoxes, PlatesRequest, Region, Render, ShownBox, ShownInks, ShownRect,
    TILE_SIDE, Tile, TileKey, ViewImage, WideColor, center_out, overview, testing, tile_cells,
    tile_region,
};
use ifpdf_view_extension as wire;
use ifpdf_view_host::HostError;
use serde_json::{Value, json};

#[cfg(unix)]
use super::FilePermission;
use super::{Kind, Opened, Session, WindowId};
use crate::folder_tests::Folder;
use crate::info::InfoState;
use crate::jobs::{JobError, JobStop, Jobs};
use crate::navigator::NAVIGATOR;
use crate::view::{Coming, DrawState, MAX_LEVEL, MIN_LEVEL, Orientation, View, Zoom};
use crate::{Registrar, RunContext, SettingNote, ViewWithout};

/// A PDF of pages with the media boxes `pages`: header, body, cross-reference table and trailer
/// (ISO 32000-1, 7.5); the offsets of the table are counted from the bytes written.
pub(crate) fn pdf(pages: &[[u32; 2]]) -> Vec<u8> {
    let kids: Vec<String> = (0..pages.len()).map(|i| format!("{} 0 R", i + 3)).collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            kids.join(" "),
            pages.len()
        ),
    ];
    let contents = 3 + pages.len();
    for [width, height] in pages {
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /Resources << >> /MediaBox [0 0 {width} {height}] \
             /Contents {contents} 0 R >>"
        ));
    }
    let paint = "1 1 1 1 k 0 0 9 9 re f";
    let length = paint.len();
    objects.push(format!(
        "<< /Length {length} >>\nstream\n{paint}\nendstream"
    ));
    assembled(&objects)
}

/// A PDF of the objects given, from 1 on, the first its catalog.
fn assembled(objects: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    let xref = out.len();
    let size = objects.len() + 1;
    out.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    out
}

/// A call of `plates` the stub records.
struct Call {
    page: usize,
    ppi: u32,
    region: Region,
    cancel: Cancel,
    gate: Arc<(Mutex<bool>, Condvar)>,
    /// The request's layers.
    layers: ifpdf_view_drawing::LayerChoice,
    /// The request's `max_k`.
    max_k: u8,
    /// The request's spot ceiling.
    spots: Option<usize>,
    /// Whether the request is rough.
    rough: bool,
    /// The store it came with.
    kept: Option<ifpdf_view_drawing::Kept>,
    /// Whether it has the layers as the file has them.
    plain: bool,
    /// How thick it draws the lines of a page of lines.
    lines: ifpdf_view_drawing::LineWeight,
    /// The angle its document's pages are turned by, and the one it asks.
    tilts: [Tilt; 2],
    /// The most strips the call may go in.
    strips: usize,
    /// The threads the call may ask of a budget without end: its job's share, at least a call's
    /// least grant of 2.
    want: usize,
    /// The pool's worker the call holds: the next result it sends is the call's job's.
    worker: std::thread::ThreadId,
}

/// The threads an engine call of this thread may ask of a budget without end; the thread's last
/// grant, which the job reads after its call, is left unset, as the stub takes none.
fn want_now(cancel: &Cancel) -> usize {
    let budget = ifpdf_view_drawing::work::Budget::new(usize::MAX);
    let want = budget.call(usize::MAX, cancel).threads();
    let _ = ifpdf_view_drawing::work::last_grant();
    want
}

/// A call of `composite` the stub records: the shown inks.
struct Composed {
    shown: ShownInks,
    key: TileKey,
    /// The thread it was made on.
    thread: std::thread::ThreadId,
    gate: Arc<(Mutex<bool>, Condvar)>,
}











struct Stub {
    size: [f64; 2],
    /// Page 1's boxes.
    boxes: PageBoxes,
    gated: bool,
    numbered: bool,
    composites_gated: std::sync::atomic::AtomicBool,
    /// The `raster` calls so far.
    rasters: AtomicUsize,
    mode: AtomicU8,
    refused: AtomicU32,
    lower: AtomicU8,
    rows: AtomicU32,
    questions: Mutex<Vec<u8>>,
    calls: Mutex<Vec<Call>>,
    numbers: Mutex<std::collections::HashMap<TileKey, u8>>,
    composed: Mutex<Vec<Composed>>,
}

thread_local! {
    /// The stubs made on this test's thread: a bench dropped, at the test's end or at its
    /// failure, opens their gates, so that no call is left holding a worker.
    static MADE: std::cell::RefCell<Vec<std::sync::Weak<Stub>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

impl Stub {
    fn new(size: [f64; 2], gated: bool) -> Arc<Stub> {
        Stub::known(Stub {
            size,
            boxes: STUB_BOXES,
            gated,
            numbered: true,
            composites_gated: std::sync::atomic::AtomicBool::new(false),
            rasters: AtomicUsize::new(0),
            mode: AtomicU8::new(0),
            refused: AtomicU32::new(0),
            lower: AtomicU8::new(0),
            rows: AtomicU32::new(0),
            questions: Mutex::new(Vec::new()),
            calls: Mutex::new(Vec::new()),
            numbers: Mutex::new(std::collections::HashMap::new()),
            composed: Mutex::new(Vec::new()),
        })
    }

    /// `stub`, its gates opened by [`Bench::drop`]. A stub taken out of its `Arc` and changed is
    /// another to [`MADE`]: it comes here again.
    fn known(stub: Stub) -> Arc<Stub> {
        let stub = Arc::new(stub);
        MADE.with(|made| made.borrow_mut().push(Arc::downgrade(&stub)));
        stub
    }

    /// Lets every call go: no gate closes again, and every gate so far opens.
    fn release(&self) {
        self.composites_gated.store(false, Ordering::SeqCst);
        for call in self.calls.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            *call.gate.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
            call.gate.1.notify_all();
        }
        for call in self
            .composed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
        {
            *call.gate.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
            call.gate.1.notify_all();
        }
    }


    fn inks() -> Arc<Stub> {
        Stub::known(Stub {
            numbered: false,
            ..Arc::into_inner(Stub::new(A4, false)).unwrap()
        })
    }

    /// The `composite` calls so far.
    fn composites(&self) -> usize {
        self.composed.lock().unwrap().len()
    }

    /// The tiles of the `composite` calls from `from`: their keys and whether their gates are
    /// open.
    fn composed_keys(&self, from: usize) -> Vec<(TileKey, bool)> {
        self.composed.lock().unwrap()[from..]
            .iter()
            .map(|call| (call.key, *call.gate.0.lock().unwrap()))
            .collect()
    }

    /// Opens the gate of every `composite` call so far.
    fn open_composites(&self) {
        for call in self.composed.lock().unwrap().iter() {
            *call.gate.0.lock().unwrap() = true;
            call.gate.1.notify_all();
        }
    }

    fn calls(&self) -> usize {
        self.calls.lock().unwrap().len()
    }

    /// The request of call `index` (from 0): page, ppi, region.
    fn call(&self, index: usize) -> (usize, u32, Region) {
        let calls = self.calls.lock().unwrap();
        let call = &calls[index];
        (call.page, call.ppi, call.region)
    }

    /// The `max_k` of call `index`.
    fn max_k(&self, index: usize) -> u8 {
        self.calls.lock().unwrap()[index].max_k
    }

    /// The spot ceiling of call `index`.
    fn spots(&self, index: usize) -> Option<usize> {
        self.calls.lock().unwrap()[index].spots
    }

    /// Whether call `index` is rough.
    fn rough(&self, index: usize) -> bool {
        self.calls.lock().unwrap()[index].rough
    }

    /// The most strips call `index` may go in.
    fn strips(&self, index: usize) -> usize {
        self.calls.lock().unwrap()[index].strips
    }

    /// The threads call `index` may ask ([`want_now`]).
    fn want(&self, index: usize) -> usize {
        self.calls.lock().unwrap()[index].want
    }

    /// The pool's worker call `index` holds.
    fn worker(&self, index: usize) -> std::thread::ThreadId {
        self.calls.lock().unwrap()[index].worker
    }

    fn canceled(&self, index: usize) -> bool {
        self.calls.lock().unwrap()[index].cancel.is_cancelled()
    }

    /// Whether call `index`'s gate is still shut.
    fn shut(&self, index: usize) -> bool {
        let gate = Arc::clone(&self.calls.lock().unwrap()[index].gate);
        !*gate.0.lock().unwrap()
    }

    fn open(&self, index: usize) {
        let gate = Arc::clone(&self.calls.lock().unwrap()[index].gate);
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
    }

    fn open_all(&self) {
        for index in 0..self.calls() {
            self.open(index);
        }
        self.open_composites();
    }

    fn page_size(&self, page: usize) -> [f64; 2] {
        let [w, h] = self.size;
        if page.is_multiple_of(2) {
            [h, w]
        } else {
            [w, h]
        }
    }
}

impl Render for Stub {
    fn one_pass(&self, _: &Document, request: &PlatesRequest) -> bool {
        self.questions.lock().unwrap().push(request.max_k);
        let most = self.rows.load(Ordering::SeqCst);
        most == 0 || request.region.height <= most * TILE_SIDE
    }

    fn plates(&self, document: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        if self.mode.load(Ordering::SeqCst) == 2 {
            panic!("the stub panics");
        }
        let gate = Arc::new((Mutex::new(!self.gated), Condvar::new()));
        let number = {
            let mut calls = self.calls.lock().unwrap();
            calls.push(Call {
                page: request.page,
                ppi: request.ppi,
                region: request.region,
                cancel: request.cancel.clone(),
                gate: Arc::clone(&gate),
                layers: request.drawn.layers.clone(),
                max_k: request.max_k,
                spots: request.spots,
                rough: request.rough,
                kept: request.kept.clone(),
                plain: request.drawn == ifpdf_view_drawing::Drawn::default(),
                lines: request.drawn.lines,
                tilts: [document.tilt(), request.drawn.tilt],
                strips: ifpdf_view_drawing::work::strips_most(),
                want: want_now(&request.cancel),
                worker: std::thread::current().id(),
            });
            calls.len() as u8
        };
        let mut open = gate.0.lock().unwrap();
        while !*open {
            open = gate.1.wait(open).unwrap();
        }
        drop(open);
        if self.mode.load(Ordering::SeqCst) == 5 && request.cancel.is_cancelled() {
            return Err(DrawError::Canceled);
        }
        // Mode 6: a call let through fails.
        if self.mode.load(Ordering::SeqCst) == 6 {
            return Err(DrawError::Refused {
                code: "draw.page",
                message: "the stub fails".into(),
            });
        }
        let raster = self.raster(document, request.page, request.ppi)?;
        let k = match self.lower.load(Ordering::SeqCst) {
            0 => request.max_k,
            lower => request.max_k.min(lower),
        };
        // Mode 7: every call misses the fine details, as a rough one does.
        let missing = PlatesRequest {
            max_k: k,
            rough: request.rough || self.mode.load(Ordering::SeqCst) == 7,
            ..request.clone()
        };
        let tiles = testing::plates(document.hash(), raster, &missing)?;
        let mut numbers = self.numbers.lock().unwrap();
        for tile in &tiles {
            numbers.insert(tile.key, number);
        }
        Ok(tiles)
    }

    fn composite(
        &self,
        _: &Document,
        tile: &Tile,
        shown: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        let gate = Arc::new((
            Mutex::new(!self.composites_gated.load(Ordering::SeqCst)),
            Condvar::new(),
        ));
        self.composed.lock().unwrap().push(Composed {
            shown: shown.clone(),
            key: tile.key,
            thread: std::thread::current().id(),
            gate: Arc::clone(&gate),
        });
        let mut open = gate.0.lock().unwrap();
        while !*open {
            open = gate.1.wait(open).unwrap();
        }
        drop(open);
        if self.numbered {
            let number = self
                .numbers
                .lock()
                .unwrap()
                .get(&tile.key)
                .copied()
                .unwrap_or(0);
            let pixels = (tile.region.width * tile.region.height) as usize;
            return Ok(Composite::of(
                tile,
                vec![u16::from(number) * 257; pixels * 4],
            ));
        }
        Ok(testing::composite(tile, shown))
    }

    fn tints(&self, _: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
        Ok(testing::tints(equivalent))
    }

    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
        Ok(testing::from_lab(lab))
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        Ok(testing::to_lab(color))
    }

    fn size(&self, document: &Document, page: usize) -> Result<[f64; 2], DrawError> {
        assert!(
            self.mode.load(Ordering::SeqCst) != 3,
            "the stub panics in size"
        );
        if self.mode.load(Ordering::SeqCst) == 1 {
            return Err(DrawError::Refused {
                code: "draw.empty",
                message: "a stub's empty page".to_string(),
            });
        }
        Ok(document.tilt().size(self.page_size(page)))
    }

    /// The stub's own boxes for page 1, the refusal `draw.boxes` for every other.
    fn boxes(&self, _: &Document, page: usize) -> Result<PageBoxes, DrawError> {
        if page == 1 {
            Ok(self.boxes)
        } else {
            Err(DrawError::Refused {
                code: "draw.boxes",
                message: "a stub's page without boxes".to_string(),
            })
        }
    }

    fn raster(&self, document: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        assert!(
            self.mode.load(Ordering::SeqCst) != 4,
            "the stub panics in raster"
        );
        if self.refused.load(Ordering::SeqCst) == ppi {
            return Err(DrawError::Refused {
                code: "draw.empty",
                message: "a stub's raster refused".to_string(),
            });
        }
        self.rasters.fetch_add(1, Ordering::SeqCst);
        let [w, h] = document.tilt().size(self.page_size(page));
        let side = |pt: f64| (pt * f64::from(ppi) / 72.0).ceil() as u32;
        Ok((side(w), side(h)))
    }
}

const fn shown(declared: bool, [left, top, right, bottom]: [f64; 4]) -> ShownBox {
    ShownBox {
        rect: ShownRect {
            left,
            top,
            right,
            bottom,
        },
        declared,
    }
}

/// The stub's boxes of page 1: an A4 media, bleed equal to it, a trim 8.5 pt inside on each
/// side; crop and art not declared.
const STUB_BOXES: PageBoxes = PageBoxes {
    media: shown(true, [0.0, 0.0, 595.0, 842.0]),
    crop: shown(false, [0.0, 0.0, 595.0, 842.0]),
    bleed: shown(true, [0.0, 0.0, 595.0, 842.0]),
    trim: shown(true, [8.5, 8.5, 586.5, 833.5]),
    art: shown(false, [0.0, 0.0, 595.0, 842.0]),
    shown: shown(false, [0.0, 0.0, 595.0, 842.0]).rect,
    rotate: 0,
    user_unit: 1.0,
    device: [1.0, 0.0, 0.0, -1.0, 0.0, 842.0],
};

/// A session, its registrar, a pool and one window.
struct Bench {
    session: Session,
    registrar: Registrar,
    jobs: Jobs,
    window: WindowId,
    /// Results sent, by the pool's worker that sent them.
    sent: Arc<Mutex<std::collections::HashMap<std::thread::ThreadId, usize>>>,
    /// Results sent by the pool's workers.
    woken: Arc<AtomicUsize>,
    /// The wakes of the files' threads, which tell of no job.
    told: Arc<AtomicUsize>,
    /// The folder of a bench's disk store, last: removed after the session and its store's
    /// writer.
    folder: Option<Folder>,
}

impl Drop for Bench {
    /// A failed test's calls held by the stub's gates go: no thread is left in
    /// the process's work budget to stall the next tests.
    fn drop(&mut self) {
        let made = MADE.with(|made| {
            made.borrow()
                .iter()
                .filter_map(std::sync::Weak::upgrade)
                .collect::<Vec<_>>()
        });
        for stub in made {
            stub.release();
        }
    }
}

impl Bench {
    fn new(render: Arc<dyn Render>, workers: usize) -> Bench {
        Bench::without(&[], render, workers)
    }

    /// [`Bench::new`] with the built-in extensions `left` out.
    fn without(left: &'static [&'static str], render: Arc<dyn Render>, workers: usize) -> Bench {
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewWithout(left))
            .expect("View's extension registers");
        let mut session = Session::new(render);

        session.set_call_rule(crate::CallRule::Whole);
        // On a slow machine no document of a test comes alive under a reading.
        session.set_reading(Duration::from_secs(3600));
        let window = session.open_window();
        let mut bench = Bench {
            session,
            registrar,
            jobs: Jobs::new(1, None),
            window,
            sent: Arc::default(),
            woken: Arc::default(),
            told: Arc::default(),
            folder: None,
        };
        bench.pool_of(workers);
        bench.near(window, 0..u32::MAX);
        bench
    }

    /// The long list of `window` has places for the rows `rows`: a panel makes those alone.
    fn near(&mut self, window: WindowId, rows: std::ops::Range<u32>) {
        let near = crate::RowsNear {
            panel: crate::panels::OBJECTS.to_string(),
            id: crate::panels::TREE.to_string(),
            ranges: vec![rows],
        };
        self.session.set_rows_near(window, near);
    }

    /// Puts a pool of `workers` in place, before any job runs, whose wake counts the results as
    /// [`Bench::release`] reads them.
    fn pool_of(&mut self, workers: usize) {
        let (by, wake) = (Arc::clone(&self.sent), Arc::clone(&self.woken));
        let told = Arc::clone(&self.told);
        self.jobs = Jobs::new(
            workers,
            Some(Arc::new(move || {
                if std::thread::current().name() == Some("file") {
                    told.fetch_add(1, Ordering::SeqCst);
                    return;
                }
                let mut sent = by.lock().unwrap_or_else(|e| e.into_inner());
                *sent.entry(std::thread::current().id()).or_insert(0) += 1;
                drop(sent);
                wake.fetch_add(1, Ordering::SeqCst);
            })),
        );
    }

    /// Opens the gate of the stub's call `index`, shut, and waits until its job's result is sent.
    /// It waits for that job's own result, the next one its worker sends; a result of any other
    /// job does not end the wait. No poll: no poll brings what it waits for.
    fn returned(&self, stub: &Stub, index: usize) {
        let worker = stub.worker(index);
        let sent = |bench: &Bench| bench.sent.lock().unwrap().get(&worker).copied();
        let before = sent(self);
        stub.open(index);
        let start = crate::hang_tests::start();
        while sent(self) == before {
            start.check("the job returns");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// [`Bench::returned`], then one poll: the result is applied or dropped.
    fn release(&mut self, stub: &Stub, index: usize) {
        self.returned(stub, index);
        self.session.poll(&self.jobs);
    }

    /// Opens the composites' gates until every job given has told: its result is sent, the wake
    /// counted. That is the end, for a job is given by a poll or a command alone, and none runs
    /// here; a wake of an earlier job, counted late, does not end the wait. No plates call may be
    /// held at its gate.
    fn all_sent(&self, stub: &Stub) {
        let start = crate::hang_tests::start();
        while (self.woken.load(Ordering::SeqCst) as u64) < self.jobs.given() {
            stub.open_composites();
            start.check("every job given tells");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn run(&mut self, id: &str, settings: Value) {
        self.try_run(id, settings)
            .unwrap_or_else(|error| panic!("{id} runs: {error}"));
    }

    fn try_run(&mut self, id: &str, settings: Value) -> Result<Value, crate::Error> {
        let mut cx = RunContext::new(&mut self.session, Some(self.window), &self.jobs);
        self.registrar.registry().run_json(&mut cx, id, settings)
    }

    fn open(&mut self, path: &Path) {
        self.run("file.open", json!({ "path": path.to_str().unwrap() }));
    }

    /// Puts a job of `kind` and `generation` among the running of the bench's window: its stop,
    /// and what holds it until dropped.
    fn hold(&mut self, kind: Kind, generation: u64) -> (JobStop, std::sync::mpsc::Sender<()>) {
        let (stop, hold, _) = self.hold_told(kind, generation);
        (stop, hold)
    }

    /// [`Bench::hold`] of each of the pool's `workers`, none at work, and returns once every one is
    /// held: a job no worker has begun never runs once it is stopped, as an opening stops the
    /// window's, and its worker goes on to the next.
    fn hold_workers(&mut self, workers: usize) -> Vec<std::sync::mpsc::Sender<()>> {
        let held: Vec<_> = (0..workers)
            .map(|_| self.hold_told(Kind::Search, u64::MAX))
            .collect();
        (held.into_iter())
            .map(|(_, hold, began)| {
                crate::hang_tests::recv(&began, "a worker takes the job that holds it");
                hold
            })
            .collect()
    }

    /// [`Bench::hold`], and what tells that a worker has begun the job.
    fn hold_told(
        &mut self,
        kind: Kind,
        generation: u64,
    ) -> (
        JobStop,
        std::sync::mpsc::Sender<()>,
        std::sync::mpsc::Receiver<()>,
    ) {
        let (hold, held) = std::sync::mpsc::channel::<()>();
        let (begin, began) = std::sync::mpsc::channel::<()>();
        let handle = self.jobs.spawn(crate::jobs::Job::new(move |_| {
            let _ = begin.send(());
            let _ = held.recv();
            Ok(Box::new(()))
        }));
        let stop = handle.stopper();
        let log = (self.session).job_spawned(Some(self.window), "held", Vec::new());
        self.session.running.push(super::Running {
            window: self.window,
            kind,
            generation,
            trial: 0,
            handle,
            log,
        });
        (stop, hold, began)
    }

    /// Takes every place of the lane of the readings: the next file given waits until what is
    /// returned is dropped.
    fn hold_readings(&self) -> Vec<std::sync::mpsc::Sender<()>> {
        let hold = |_| {
            let (hold, held) = std::sync::mpsc::channel::<()>();
            self.jobs.spawn_reading(crate::jobs::Job::new(move |_| {
                let _ = held.recv();
                Ok(Box::new(()))
            }));
            hold
        };
        (0..self.jobs.workers()).map(hold).collect()
    }

    fn view(&self) -> &crate::View {
        self.session
            .view(self.window)
            .expect("the window has a view")
    }

    fn message(&self) -> Option<&'static str> {
        self.view().message().map(|error| error.code)
    }

    /// Polls until no job runs, opening every gate of `stub` on the way. The guard alone: its end is
    /// the idleness that `Wait::polled` fails at.
    fn drain(&mut self, stub: &Stub) {
        let start = crate::hang_tests::start();
        loop {
            stub.open_all();
            self.session.poll(&self.jobs);
            if !self.session.busy() {
                return;
            }
            start.check("the jobs end");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Polls until `done` holds; fails at once when no job runs and no wake is armed.
    fn poll_until(&mut self, done: impl Fn(&Session) -> bool) {
        let mut start = crate::hang_tests::start();
        loop {
            self.session.poll(&self.jobs);
            if done(&self.session) {
                return;
            }
            start.polled(&self.session, "the state comes");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Whether a call was told to stop.
pub(super) fn canceled(cancel: &Cancel) -> bool {
    cancel.is_cancelled()
}

/// Pans until a corner of the stage as shown stands at the area's: along each axis the far edge
/// at the area's where `far`, else the near one.
pub(super) fn to_corner(session: &mut Session, window: WindowId, far: [bool; 2]) {
    let view = session.view(window).expect("the window has a view");
    let [left, top, right, bottom] = view.shown_stage().expect("a page");
    let (area, scale, [x, y]) = (view.area(), view.scale(), view.origin());
    let by = |far: bool, area: f64, [low, high]: [f64; 2], origin: f64| {
        let edge = if far {
            area - high * scale
        } else {
            -low * scale
        };
        edge - origin
    };
    let dx = by(far[0], area.width, [left, right], x);
    let dy = by(far[1], area.height, [top, bottom], y);
    session.pan(window, dx, dy);
}

const A4: [f64; 2] = [595.0, 842.0];

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// Fit's scale where `room` is the most that the area lets, on a display of `display`: its ppi
/// rounded down.
fn whole(room: f64, display: f64) -> f64 {
    (72.0 * room * display).floor() / 72.0 / display
}

/// the zoom arithmetic over display scales 1 and 2, on a portrait page and the same page
/// turned.
#[test]
fn zoom_modes_over_display_scales() {
    let folder = Folder::new("t-s1");
    let path = folder.file("two.pdf", &pdf(&[[595, 842], [842, 595]]));
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 2);
    let w = bench.window;
    for display in [1.0, 2.0] {
        bench.session.set_area(w, 800.0, 600.0, display);
        bench.open(&path);
        bench.drain(&stub);
        for page in [1, 2] {
            bench.run("view.page.first", json!({}));
            if page == 2 {
                bench.run("view.page.next", json!({}));
            }
            bench.run("view.zoom.fit", json!({}));
            let view = bench.view();
            let [pw, ph] = stub.page_size(page);
            let (width, height) = (pw * view.scale(), ph * view.scale());
            let [x, y] = view.origin();
            assert!(
                close(view.scale(), whole((800.0 / pw).min(600.0 / ph), display))
                    && close(x, (800.0 - width) / 2.0)
                    && close(y, (600.0 - height) / 2.0),
                "fit, page {page}, display {display}: {width} × {height} at {x}, {y}"
            );
            assert!(width <= 800.0 + 1e-9 && height <= 600.0 + 1e-9);
        }
        bench.run("view.page.first", json!({}));
        bench.run("view.zoom.natural", json!({ "ppi": 96 }));
        assert!(
            close(A4[0] * bench.view().scale(), A4[0] * 96.0 / 72.0),
            "natural size at 96 ppi, display {display}"
        );
        bench.run("view.zoom.pixels", json!({}));
        assert!(
            close(bench.view().level(), 1.0),
            "pixel for pixel at 72 ppi, display {display}"
        );
    }

    // The display's scale changes from 2 to 1: pixel for pixel keeps one device pixel per
    // point, natural size its logical width.
    bench.session.set_area(w, 800.0, 600.0, 2.0);
    bench.run("view.zoom.pixels", json!({}));
    bench.session.set_area(w, 800.0, 600.0, 1.0);
    assert!(close(bench.view().level(), 1.0), "pixel for pixel stays");
    bench.session.set_area(w, 800.0, 600.0, 2.0);
    bench.run("view.zoom.natural", json!({}));
    bench.session.set_area(w, 800.0, 600.0, 1.0);
    assert!(
        close(A4[0] * bench.view().scale(), A4[0]),
        "natural size stays"
    );

    // Zoom in keeps the page point at the area's center and doubles the scale.
    let view = bench.view();
    let (scale, [x, y]) = (view.scale(), view.origin());
    let center = [(400.0 - x) / scale, (300.0 - y) / scale];
    bench.run("view.zoom.in", json!({}));
    let view = bench.view();
    assert!(close(view.scale(), 2.0 * scale));
    let [x, y] = view.origin();
    assert!(close((400.0 - x) / view.scale(), center[0]));
    assert!(close((300.0 - y) / view.scale(), center[1]));

    // The level stops at 64.
    bench.run("view.zoom.set", json!({ "scale": 1000.0 }));
    assert!(close(bench.view().level(), MAX_LEVEL));

    // A pan past the page's edge stops with the page's corner in the area's middle.
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    bench.run("view.pan", json!({ "dx": 1.0e6, "dy": 1.0e6 }));
    assert_eq!(bench.view().origin(), [400.0, 300.0]);
    bench.run("view.pan", json!({ "dx": -1.0e6, "dy": -1.0e6 }));
    let [x, y] = bench.view().origin();
    assert!(close(x, 400.0 - A4[0] * 2.0) && close(y, 300.0 - A4[1] * 2.0));
    bench.drain(&stub);
}

/// a page that fits is centered and no pan moves it, also where rounding makes Fit's own
/// side come out over the area: at Fit, and at the fixed scale of a zoom in and back.
#[test]
fn a_page_that_fits_stays_centered() {
    let folder = Folder::new("112-fit");
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 2);
    let w = bench.window;
    bench.session.set_area(w, 1600.0, 500.0, 1.5);
    bench.open(&folder.file("a4.pdf", &pdf(&[[595, 842]])));
    bench.drain(&stub);
    let factor = 1.005_f64.powi(40);
    for height in 500..=700 {
        bench.session.set_area(w, 1600.0, f64::from(height), 1.5);
        bench.session.set_zoom(w, Zoom::Fit, None);
        let fit = bench.view().origin();
        for at in ["Fit", "a zoom in and back"] {
            if at != "Fit" {
                bench.session.zoom_by(w, factor);
                bench.session.zoom_by(w, 1.0 / factor);
            }
            for by in [1.0e6, -1.0e6] {
                bench.session.pan(w, by, by);
                let [x, y] = bench.view().origin();
                assert!(
                    close(x, fit[0]) && close(y, fit[1]),
                    "{at}, height {height}, a pan by {by}: {x}, {y}, not {fit:?}"
                );
            }
        }
    }
}

/// Fit's scale is of a whole ppi, rounded down, on displays of every scale: the page is
/// inside the room and less than one ppi smaller than the room lets it be; under 24 ppi it is what
/// the room gives. The scale a page prepared ahead is given is the shown one's. Defects: a picture
/// stretched at Fit, a page out of the window, another key for the page prepared ahead.
#[test]
fn fit_is_of_a_whole_ppi() {
    let folder = Folder::new("256-fit");
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 2);
    let w = bench.window;
    bench.open(&folder.file("a4.pdf", &pdf(&[[595, 842]])));
    bench.drain(&stub);
    let (mut whole, mut small) = (0, 0);
    for display in [1.0, 1.25, 1.5, 2.0] {
        for side in (90..1400).step_by(7).map(f64::from) {
            let area = [side * 0.8, side];
            bench.session.set_area(w, area[0], area[1], display);
            bench.session.set_zoom(w, Zoom::Fit, None);
            let view = bench.view();
            let room = (area[0] / A4[0]).min(area[1] / A4[1]);
            let [most, ppi] = [room, view.scale()].map(|scale| scale * display * 72.0);
            let at = format!("{area:?} on {display}: {ppi} of {most}");
            if most < 24.0 {
                assert!(close(view.scale(), room), "{at}");
                small += 1;
            } else {
                assert!((ppi - ppi.round()).abs() < 1e-6, "{at}");
                assert!(ppi <= most + 1e-6 && most - ppi < 1.0, "{at}");
                assert_eq!(f64::from(view.ppi()), ppi.round(), "{at}");
                whole += 1;
            }
            assert_eq!(view.fit_of(A4), Some(view.scale()), "{at}");
        }
    }
    assert!(whole > 0 && small > 0);
}

/// The view's angle set to `thousandths` of a degree, its orientation left.
fn lean(bench: &mut Bench, thousandths: i32) {
    let tilt = Tilt::of(thousandths).expect("within 45 degrees");
    (bench.session).look(bench.window, None, |orientation, _| (orientation, tilt));
}

/// a page turned by an angle keeps the point in the middle, Fit holds
/// the whole box about it, another page keeps the angle, Back and Reset give the upright page, and
/// what is drawn is asked of the turned document under its angle. Defects: the page thrown aside by a
/// step of the angle; a corner out of the window; an upright tile under a turned one's key.
#[test]
fn a_page_at_an_angle_keeps_its_place() {
    let (mut bench, stub, _folder) = tiles_bench("page-at-an-angle", &[[595, 842], [842, 595]]);
    let w = bench.window;
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    bench.run("view.pan", json!({ "dx": -120.0, "dy": 150.0 }));
    bench.drain(&stub);
    let middle = |bench: &Bench| {
        let view = bench.view();
        let at = view.user_point(view.center()).expect("on the page");
        [at.x, at.y]
    };
    let same = |one: [f64; 2], other: [f64; 2]| {
        assert!(
            close(one[0], other[0]) && close(one[1], other[1]),
            "{one:?}, not {other:?}"
        );
    };
    let settle = |bench: &mut Bench| {
        bench.session.with_view(w, |view| view.history.settle());
    };
    let (upright, from) = (middle(&bench), stub.calls());
    assert!(bench.view().tilted.is_none(), "an upright page");

    settle(&mut bench);
    lean(&mut bench, 30_000);
    let tilt = Tilt::of(30_000).expect("within 45 degrees");
    same(middle(&bench), upright);
    assert_eq!(bench.view().page_size(), Some(tilt.size(A4)));
    bench.drain(&stub);
    let calls = stub.calls();
    assert!(calls > from, "another picture");
    for call in &stub.calls.lock().unwrap()[from..] {
        assert_eq!(call.tilts, [tilt; 2], "the turned document, by its angle");
    }
    assert!(bench.session.covered(w));

    // Steps of one second are one.
    settle(&mut bench);
    for thousandths in [30_100, 30_200, 30_300] {
        lean(&mut bench, thousandths);
    }
    same(middle(&bench), upright);
    for (back, due) in [(true, tilt), (true, Tilt::NONE), (false, tilt)] {
        bench.session.step_view(w, back);
        assert_eq!(bench.view().tilt, due, "back: {back}");
        assert_eq!(bench.view().tilted.is_some(), due != Tilt::NONE);
        same(middle(&bench), upright);
    }

    bench.session.set_zoom(w, Zoom::Fit, None);
    for page in [1, 2] {
        bench.session.go_to_page(w, |_, _| page);
        let view = bench.view();
        let sides = stub.page_size(page);
        assert_eq!(
            (view.tilt, view.page_size()),
            (tilt, Some(tilt.size(sides)))
        );
        let [width, height] = sides;
        for corner in [[0.0, 0.0], [width, 0.0], [width, height], [0.0, height]] {
            let at = crate::view::apply(tilt.affine(sides), corner);
            let [x, y] = view.area_point(at).expect("a page");
            let within = |at: f64, room: f64| (-1e-6..=room + 1e-6).contains(&at);
            assert!(
                within(x, 800.0) && within(y, 600.0),
                "page {page}: {x}, {y}"
            );
        }
    }
    bench.run("view.orientation.reset", json!({}));
    assert_eq!(bench.view().tilt, Tilt::NONE);
    assert!(bench.view().tilted.is_none());
    assert_eq!(bench.view().page_size(), Some(stub.page_size(2)));
}

/// an angle of none asked of an upright page is no change: the engine's calls are those
/// of the same turn without it, in number and arguments.
#[test]
fn no_angle_asks_nothing() {
    let way = |leans: bool| {
        let name = format!("no-angle-{leans}");
        let (mut bench, stub, _folder) = tiles_bench(&name, &[[595, 842]]);
        for _ in 0..3 {
            (bench.session).orient(bench.window, |orientation| orientation.turned(1));
            if leans {
                lean(&mut bench, 0);
            }
            bench.drain(&stub);
        }
        assert!(bench.view().tilted.is_none());
        let calls = stub.calls.lock().unwrap();
        let of = |call: &Call| {
            let r = call.region;
            let region = (r.x, r.y, r.width, r.height);
            (
                call.page, call.ppi, region, call.max_k, call.rough, call.tilts,
            )
        };
        calls.iter().map(of).collect::<Vec<_>>()
    };
    assert_eq!(way(true), way(false));
}

/// a reduction begun before a step of the angle is not taken after it, and
/// the small picture of the page before the step goes. Defect: the small picture of an upright page
/// beside a turned one.
#[test]
fn a_reduction_of_another_angle_is_not_taken() {
    let (mut bench, stub, _folder) = small_bench("reduction-at-an-angle", &pdf(&[[595, 842]]));
    let w = bench.window;
    let section = json!({ "id": NAVIGATOR, "open": true });
    bench.run("window.section", section);
    bench.drain(&stub);
    assert_small(&bench, bench.view().shown(), "upright");

    // Another picture of the whole page, whose reduction is under way as the angle changes.
    bench
        .session
        .restart_picture(w, |view| view.overview = None);
    bench.session.poll(&bench.jobs);
    assert!(small(&bench).1, "a reduction runs");
    lean(&mut bench, 300);
    assert!(small(&bench).0.is_none());
    bench.poll_until(|session| !session.overview_jobs.contains_key(&w));
    assert!(small(&bench).0.is_none(), "of the upright page");
    bench.drain(&stub);
    assert_small(&bench, bench.view().shown(), "at the angle");
}

/// One zoom by `factor` about `at`, as the wheel tells it.
fn zoom_factor(bench: &mut Bench, factor: f64, [x, y]: [f64; 2]) {
    let settings = json!({ "factor": factor, "at": { "x": x, "y": y } });
    bench.run("view.zoom.set", settings);
}

/// a page 50 m long is seen whole and goes in as far as the engine draws it.
/// Defects: a level clamped as an ordinary page's at either end; tiles asked anew at each step of
/// zoom for the same pixels; "0 %" in the Navigator.
#[test]
fn a_page_of_50_m_is_seen_whole() {
    const SIDES: [f64; 2] = [4_535.43, 141_732.28];
    let folder = Folder::new("long-page");
    let stub = Stub::new(SIDES, false);
    let mut bench = Bench::new(stub.clone(), 2);
    let w = bench.window;
    bench.session.set_area(w, 1900.0, 900.0, 1.0);
    bench.open(&folder.file("long.pdf", &pdf(&[[595, 842]])));
    bench.drain(&stub);

    let fit = bench.view().scale();
    assert!(close(SIDES[1] * fit, 900.0), "all of it: {fit}");
    let mut panels = bench.registrar.panels();
    let (_, panel) =
        (panels.find(|(_, panel)| panel.spec().id == crate::NAVIGATOR)).expect("the navigator");
    let content = panel.content(&crate::PanelView::new(&bench.session, w));
    let crate::Content::List(items) = content else {
        panic!("a list: {content:?}");
    };
    let last = items.last().and_then(|item| match item {
        crate::Content::Own(own) => crate::ViewKind::of(own),
        _ => None,
    });
    let Some(crate::ViewKind::ZoomRow { text, .. }) = last else {
        panic!("the zoom row: {items:?}");
    };
    let crate::extension::Text::Message { args, .. } = text else {
        panic!("the percent: {text:?}");
    };
    // 900 pixels of 141,732.28, a point a pixel at 100 % here: 0.635 %.
    assert_eq!(args[..], [("percent", "0.6".to_string())]);
    drop(panels);

    let picture = bench.view().picture_of();
    bench.run("view.zoom.out", json!({}));
    assert_eq!(bench.view().scale(), fit, "no further out");
    bench.run("view.zoom.in", json!({}));
    assert!(bench.view().scale() > 1.5 * fit && 72.0 * bench.view().level() < 1.0);
    assert_eq!(bench.view().picture_of(), picture, "one set of tiles");
    bench.run("view.zoom.set", json!({ "scale": 1000.0 }));
    assert_eq!(bench.view().ppi(), 4228);
    bench.drain(&stub);
}

/// a zoom neither stops the call that decodes an image over the engine's limit
/// nor asks beside it; it ends, its picture shows, and the last zoom is asked. A turn of the page
/// stops it. Defects: a decode of half a minute lost at each step of the wheel; the page left behind
/// that holds the window.
#[test]
fn a_zoom_lets_the_decode_of_a_large_image_end() {
    let folder = Folder::new("large-image");
    let file = folder.file("a.pdf", &pdf(&[[595, 842], [595, 842]]));
    let opened = || {
        let stub = Stub::new(A4, true);
        let mut bench = Bench::new(stub.clone(), 2);
        bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
        bench.open(&file);
        bench.poll_until(|_| stub.calls() > 0);
        let kept = stub.calls.lock().unwrap()[0].kept.clone();
        (bench, stub, kept.expect("the document's store"))
    };
    let polls = |bench: &mut Bench| {
        for _ in 0..20 {
            bench.session.poll(&bench.jobs);
            std::thread::sleep(Duration::from_millis(1));
        }
    };

    let (mut bench, stub, kept) = opened();
    let turn = ifpdf_view_drawing::testing::alone(&kept, 1);
    for _ in 0..3 {
        zoom_factor(&mut bench, 1.5, [400.0, 300.0]);
        polls(&mut bench);
    }
    assert_eq!(stub.calls(), 1, "nothing beside it");
    assert!(!stub.canceled(0), "it goes on");
    drop(turn);
    polls(&mut bench);
    assert!(stub.calls() == 1 && !stub.canceled(0), "to its very end");
    bench.release(&stub, 0);
    let window = bench.window;
    bench.poll_until(|session| {
        let mut pictures = session.own_pictures(window).into_iter();
        stub.calls() > 1 && pictures.any(|picture| picture.ppi == stub.call(0).1)
    });
    let (page, ppi, _) = stub.call(1);
    assert_eq!((page, ppi), (1, bench.view().ppi()), "the last zoom");
    polls(&mut bench);
    assert_eq!(stub.calls(), 2, "one call follows");
    bench.drain(&stub);

    let (mut bench, stub, kept) = opened();
    let turn = ifpdf_view_drawing::testing::alone(&kept, 1);
    bench.run("view.page.next", json!({}));
    polls(&mut bench);
    assert!(stub.canceled(0), "another page");
    drop(turn);
    bench.drain(&stub);
}

/// a step of zoom from 24 ppi up ends where its picture stands pixel for pixel,
/// and a step back gives the first ppi and place; parts of a step come to where the whole one does.
/// Defects: the scale rounded in place of the level; where the steps came to lost, or kept past the
/// limits; a level that sticks; a typed percent rounded.
#[test]
fn a_step_of_zoom_ends_whole_and_comes_back() {
    const AREA: [f64; 2] = [800.0, 600.0];
    const AT: [f64; 2] = [310.0, 170.0];
    // Here a rounded scale and a rounded level differ.
    const DISPLAY: f64 = 1.5;
    let folder = Folder::new("zoom-step");
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 2);
    let w = bench.window;
    bench.session.set_area(w, AREA[0], AREA[1], DISPLAY);
    bench.open(&folder.file("a4.pdf", &pdf(&[[595, 842]])));
    bench.drain(&stub);
    let notch = 1.005_f64.powi(40);
    let ppi = |bench: &Bench| 72.0 * bench.view().level();
    // The page's middle in the area's, at a ppi told exactly.
    let start = |bench: &mut Bench, ppi: f64| {
        bench.session.set_zoom(w, Zoom::Fit, None);
        let scale = ppi / 72.0 / DISPLAY;
        bench.session.set_zoom(w, Zoom::Scale(scale), None);
    };
    let covers = |[x, y]: [f64; 2], scale: f64| {
        let [right, bottom] = [x + A4[0] * scale, y + A4[1] * scale];
        x <= 0.0 && y <= 0.0 && right >= AREA[0] && bottom >= AREA[1]
    };

    // While the page covers the area about the point, with no pan limit at work, the point stays.
    let mut held = 0;
    let mut step = |bench: &mut Bench, factor: f64, covered: bool, what: &str| {
        let point = bench.view().page_point(AT).expect("a page");
        zoom_factor(bench, factor, AT);
        let (view, now) = (bench.view(), ppi(bench));
        if now > 24.0 - 1e-6 {
            assert!((now - now.round()).abs() < 1e-6, "{what}: {now} ppi");
            assert_eq!(f64::from(view.ppi()), now.round(), "{what}");
        }
        let origin = [0, 1].map(|axis: usize| AT[axis] - point[axis] * view.scale());
        let covered = covered && covers(origin, view.scale());
        if covered {
            let [x, y] = view.area_point(point).expect("a page");
            let near = (x - AT[0]).abs() < 1e-6 && (y - AT[1]).abs() < 1e-6;
            assert!(near, "{what}: the point at {x}, {y}");
            held += 1;
        }
        covered
    };
    let (out, back) = ([1.0 / notch; 3], [notch; 3]);
    for first in 24..=240_u32 {
        for (name, out, back) in [
            ("by 2", &[0.5][..], &[2.0][..]),
            ("a notch", &out[..1], &back[..1]),
            ("three notches", &out[..], &back[..]),
        ] {
            let what = format!("{name} from {first} ppi");
            start(&mut bench, f64::from(first));
            let (origin, scale) = (bench.view().origin(), bench.view().scale());
            let mut covered = covers(origin, scale);
            for factor in out.iter().chain(back) {
                covered = step(&mut bench, *factor, covered, &what);
            }
            assert_eq!(bench.view().ppi(), first, "{what}: back");
            let [x, y] = bench.view().origin();
            let near = (x - origin[0]).abs() < 1e-6 && (y - origin[1]).abs() < 1e-6;
            assert!(near, "{what}: back at {x}, {y}, not {origin:?}");
        }
    }
    // A step out from an odd ppi comes to the half way between two.
    for first in (49..=479_u32).step_by(2) {
        let what = format!("half of {first} ppi");
        start(&mut bench, f64::from(first));
        step(&mut bench, 0.5, false, &what);
        let half = bench.view().ppi();
        step(&mut bench, notch, false, &what);
        step(&mut bench, 1.0 / notch, false, &what);
        assert_eq!(bench.view().ppi(), half, "{what}: a notch there and back");
    }
    assert!(held > 0, "a page that covers the area");

    // Parts of a notch, each at rest before the next one.
    for first in [100.0, 10.0] {
        start(&mut bench, first);
        zoom_factor(&mut bench, notch, AT);
        let whole = ppi(&bench);
        start(&mut bench, first);
        for _ in 0..120 {
            zoom_factor(&mut bench, notch.powf(1.0 / 120.0), AT);
            bench.session.poll(&bench.jobs);
        }
        let parts = ppi(&bench);
        assert!(
            (parts - whole).abs() < 1e-6,
            "{first}: {parts}, not {whole}"
        );
    }
    bench.drain(&stub);

    // Notches past a limit gather nothing: the first one back leaves it.
    for (limit, outward) in [(MAX_LEVEL, notch), (MIN_LEVEL, 1.0 / notch)] {
        let limit = 72.0 * limit;
        start(&mut bench, limit);
        for _ in 0..3 {
            zoom_factor(&mut bench, outward, AT);
            assert!((ppi(&bench) - limit).abs() < 1e-6, "held at {limit}");
        }
        zoom_factor(&mut bench, 1.0 / outward, AT);
        let asked = limit / outward;
        let asked = if asked < 24.0 { asked } else { asked.round() };
        let now = ppi(&bench);
        assert!((now - asked).abs() < 1e-6, "{now} back from {limit}");
    }
    // Nor does a limit that came nearer with a display of another scale.
    let most = 72.0 * MAX_LEVEL;
    start(&mut bench, most / 2.0);
    zoom_factor(&mut bench, 2.0, AT);
    let set_display = |bench: &mut Bench, display: f64| {
        bench.session.set_area(w, AREA[0], AREA[1], display);
    };
    set_display(&mut bench, 2.0 * DISPLAY);
    assert!((ppi(&bench) - most).abs() < 1e-6, "the limit there");
    zoom_factor(&mut bench, 0.5, AT);
    assert!((ppi(&bench) - most / 2.0).abs() < 1e-6, "the first out");
    set_display(&mut bench, DISPLAY);

    // What a person typed stays, at rest too.
    bench.run("view.zoom.set", json!({ "percent": 114.0 }));
    bench.drain(&stub);
    assert!(close(bench.view().percent(), 114.0));
    bench.run("view.zoom.set", json!({ "scale": 1.3 }));
    bench.drain(&stub);
    assert_eq!(bench.view().scale(), 1.3);
}

/// a movement of zoom is exact until the view rests; then the page goes over to the
/// whole ppi its picture is drawn at, and that is no move. Defects: a landing taken for a move, so
/// that the sharp picture comes a rest later; a window never waked; a picture drawn twice; a stopped
/// drawing begun again; a zoom in that begins by shrinking the page; a page landed beside the ppi its
/// picture is drawn at.
#[test]
fn a_movement_of_zoom_lands_at_rest() {
    const REST: Duration = Duration::from_secs(30);
    let folder = Folder::new("zoom-movement");
    let path = folder.file("a4.pdf", &pdf(&[[595, 842]]));
    // The area, the pointer, the ppi the movement comes to and the one it lands at, whether the page is
    // of lines alone and whether the drawing is stopped. In the second the page fits in width where it
    // lands and at the event before the last, and there the pointer is over the gray beside it.
    for (name, area, at, comes, lands, lines, stopped) in [
        (
            "up",
            [800.0, 600.0],
            [310.0, 170.0],
            150.7,
            151,
            false,
            false,
        ),
        ("down", [794.0, 600.0], [4.0, 170.0], 96.3, 96, false, false),
        (
            "lines",
            [800.0, 600.0],
            [310.0, 170.0],
            150.7,
            150,
            true,
            false,
        ),
        (
            "stopped",
            [800.0, 600.0],
            [310.0, 170.0],
            150.7,
            151,
            false,
            true,
        ),
    ] {
        let stub = Stub::new(A4, false);
        let mut bench = Bench::new(stub.clone(), 2);
        let w = bench.window;
        bench.session.set_around(crate::Around::Off);
        bench.session.set_area(w, area[0], area[1], 1.0);
        bench.open(&path);
        bench.drain(&stub);
        bench.session.with_view(w, |view| view.lines = lines);
        let aim = comes / 72.0;
        let start = aim / 1.02_f64.powi(10);
        bench.session.set_zoom(w, Zoom::Scale(start), None);
        bench.drain(&stub);

        bench.session.set_rest(REST);
        for _ in 0..10 {
            zoom_factor(&mut bench, 1.02, at);
            bench.session.poll(&bench.jobs);
        }
        bench.drain(&stub);
        let scale = bench.view().scale();
        assert!(close(scale, aim), "{name}: {scale} in movement, not {aim}");
        if stopped {
            bench.run("view.draw.stop", json!({}));
        }
        let moved = |bench: &Bench| bench.view().moved.as_ref().expect("a move").1;
        let last = moved(&bench);
        let wake = bench.session.wake_at_but_map().expect("a wake");
        assert!(wake >= last + REST, "{name}: waked before the rest");

        // The landing.
        let (ppi, calls) = (bench.view().ppi(), stub.calls());
        let point = bench.view().page_point(at).expect("a page");
        bench.session.set_rest(Duration::ZERO);
        assert!(bench.session.poll(&bench.jobs), "{name}: the scale changed");
        let view = bench.view();
        let scale = view.scale();
        assert!(close(scale, f64::from(lands) / 72.0), "{name}: {scale}");
        assert_eq!((view.ppi(), ppi), (lands, lands), "{name}");
        let (origin, now) = (view.origin(), view.area_point(point).expect("a page"));
        for axis in [0, 1] {
            let gray = area[axis] - A4[axis] * scale;
            let (is, should) = if gray < 0.0 {
                (now[axis], at[axis])
            } else {
                (origin[axis], gray / 2.0)
            };
            assert!((is - should).abs() < 1e-6, "{name}: {is}, not {should}");
        }
        let still = matches!(view.state(), DrawState::Stopped);
        assert_eq!(still, stopped, "{name}: the drawing");
        bench.drain(&stub);
        assert_eq!(moved(&bench), last, "{name}: no move");
        for call in calls..stub.calls() {
            let again = stub.call(call).1 == ppi && stub.max_k(call) == 1;
            assert!(!again, "{name}: the quick picture asked again");
        }

        // The next movement never begins against the hand.
        let wake = bench.session.wake_at_but_map();
        zoom_factor(&mut bench, 1.0, at);
        assert_eq!(bench.view().scale(), scale, "{name}: no zoom");
        assert_eq!(bench.session.wake_at_but_map(), wake, "{name}: no zoom");
        zoom_factor(&mut bench, 1.001, at);
        assert!(bench.view().scale() >= scale, "{name}: in begins by out");
        bench.drain(&stub);
        assert!(close(bench.view().scale(), scale), "{name}: landed again");
        zoom_factor(&mut bench, 1.0 / 1.001, at);
        assert!(bench.view().scale() <= scale, "{name}: out begins by in");
        bench.drain(&stub);

        // A notch goes on from the place shown.
        if name == "down" {
            let point = bench.view().page_point(at).expect("a page");
            zoom_factor(&mut bench, 1.005_f64.powi(40), at);
            let [x, y] = bench.view().area_point(point).expect("a page");
            let near = (x - at[0]).abs() < 1e-6 && (y - at[1]).abs() < 1e-6;
            assert!(near, "a notch after it: {x}, {y}, not {at:?}");
        }
        bench.drain(&stub);
    }
}

/// a zoom out and a wider window add no gray where the page's near or far corner stood in
/// the area's; from the edge in the middle, a zoom out closes the gray evenly, and while the page is much
/// larger than the area the edge stays in the middle.
#[test]
fn a_zoom_out_and_a_wider_window_add_no_gray() {
    let folder = Folder::new("112-gray");
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 2);
    let w = bench.window;
    bench.session.set_area(w, 1600.0, 900.0, 2.0);
    bench.open(&folder.file("a4.pdf", &pdf(&[[595, 842]])));
    bench.drain(&stub);
    let fit = bench.view().scale();
    let scale = |bench: &mut Bench, scale: f64| {
        bench.session.set_zoom(w, Zoom::Scale(scale), None);
    };
    // The page's near or far corner in the area's, or its near edges in the middle.
    let corner = |bench: &mut Bench, far: bool| {
        scale(bench, 4.0);
        to_corner(&mut bench.session, w, [far, far]);
    };
    let edge = |bench: &mut Bench| {
        scale(bench, 8.0);
        bench.session.pan(w, 1.0e6, 1.0e6);
        assert_eq!(bench.view().origin(), [800.0, 450.0], "the edge");
    };
    let at = |bench: &Bench, want: [f64; 2], what: &str| {
        let [x, y] = bench.view().origin();
        let near = close(x, want[0]) && close(y, want[1]);
        assert!(near, "{what}: {x}, {y}, not {want:?}");
    };

    for (far, name) in [(false, "near"), (true, "far")] {
        // The origin with that corner of the page in the area's.
        let stays = |width: f64, scale: f64| {
            if far {
                [width - A4[0] * scale, 900.0 - A4[1] * scale]
            } else {
                [0.0, 0.0]
            }
        };
        corner(&mut bench, far);
        bench.session.set_area(w, 1860.0, 900.0, 2.0);
        let what = format!("the {name} corner, a wider window");
        at(&bench, stays(1860.0, 4.0), &what);
        bench.session.set_area(w, 1600.0, 900.0, 2.0);
        corner(&mut bench, far);
        scale(&mut bench, 3.0);
        let what = format!("the {name} corner, a zoom out");
        at(&bench, stays(1600.0, 3.0), &what);
    }

    edge(&mut bench);
    while bench.view().scale() > fit {
        let ([x, y], from) = (bench.view().origin(), bench.view().scale());
        scale(&mut bench, (from / 1.005).max(fit));
        let to = bench.view().origin();
        assert!(
            (to[0] - x).abs() < 20.0 && (to[1] - y).abs() < 20.0,
            "a step from {from}: {x}, {y} to {to:?}"
        );
    }

    edge(&mut bench);
    bench.session.set_area(w, 1860.0, 900.0, 2.0);
    at(&bench, [930.0, 450.0], "the edge, a wider window");
    bench.session.set_area(w, 1600.0, 900.0, 2.0);
    edge(&mut bench);
    scale(&mut bench, 6.4);
    at(&bench, [800.0, 450.0], "the edge, a zoom out");
}



fn region_check(bench: &mut Bench, stub: &Stub, on: usize, at: &str) {
    bench.drain(stub);
    let view = bench.view();
    let shown = view.shown().expect("a picture is shown");
    let per = f64::from(shown.ppi) / 72.0;
    let region = shown.region;
    let mut found = 0;
    for corner in [[1.0, 1.0], [799.0, 1.0], [1.0, 599.0], [799.0, 599.0]] {
        let [x, y] = view.page_point(corner).expect("the view has a page");
        if !((0.0..=A4[0]).contains(&x) && (0.0..=A4[1]).contains(&y)) {
            continue;
        }
        found += 1;
        let (px, py) = ((x * per).floor() as u32, (y * per).floor() as u32);
        assert!(
            px >= region.x
                && px < region.x + region.width
                && py >= region.y
                && py < region.y + region.height,
            "{at}, {corner:?}: the raster pixel {px}, {py} in the shown region {region:?}"
        );
    }
    assert_eq!(found, on, "{at}: the area's corners on the page");
}




#[test]
fn orientation_keeps_the_center() {
    let folder = Folder::new("t-r2");
    let path = folder.file("two.pdf", &pdf(&[[595, 842], [842, 595]]));
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 2);
    let w = bench.window;
    bench.session.set_area(w, 800.0, 600.0, 1.0);
    bench.open(&path);
    bench.drain(&stub);

    // Page 1 turned clockwise at Fit stands as page 2, landscape, upright.
    bench.run("view.page.next", json!({}));
    let (scale, [x, y]) = (bench.view().scale(), bench.view().origin());
    bench.run("view.page.first", json!({}));
    bench.session.orient(w, |o| o.turned(1));
    let [tx, ty] = bench.view().origin();
    assert!(close(bench.view().scale(), scale), "fit on the shown sides");
    assert!(close(tx, x) && close(ty, y), "{tx}, {ty} against {x}, {y}");

    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    bench.run("view.pan", json!({ "dx": -150.0, "dy": -100.0 }));
    let center = [400.0, 300.0];
    let point = bench.view().page_point(center).expect("a page");
    type Step = fn(Orientation) -> Orientation;
    let steps: [(&str, Step); 5] = [
        ("clockwise", |o| o.turned(1)),
        ("mirror", Orientation::mirror),
        ("back", Orientation::turn_over),
        ("clockwise", |o| o.turned(1)),
        ("reset", |_| Orientation::default()),
    ];
    for (name, step) in steps {
        bench.session.orient(w, step);
        let view = bench.view();
        let [px, py] = view.page_point(center).expect("a page");
        assert!(close(view.scale(), 2.0), "{name}: the scale stays");
        assert!(
            close(px, point[0]) && close(py, point[1]),
            "{name}: {px}, {py} under the center, not {point:?}"
        );
    }

    bench.session.orient(w, |o| o.turned(1));
    region_check(&mut bench, &stub, 4, "off the center");
    bench.run("view.pan", json!({ "dx": 1.0e6, "dy": 1.0e6 }));
    assert_eq!(bench.view().origin(), center);
    region_check(&mut bench, &stub, 1, "the near limit");
    bench.run("view.pan", json!({ "dx": -1.0e6, "dy": -1.0e6 }));
    let [x, y] = bench.view().origin();
    assert!(
        close(x, center[0] - A4[1] * 2.0) && close(y, center[1] - A4[0] * 2.0),
        "the far limit on the shown sides: {x}, {y}"
    );
    region_check(&mut bench, &stub, 1, "the far limit");

    bench.run("view.page.next", json!({}));
    let turned = Orientation::default().turned(1);
    assert_eq!(bench.view().orientation(), turned, "a page change keeps it");
    bench.open(&path);
    bench.drain(&stub);
    assert_eq!(
        bench.view().orientation(),
        Orientation::default(),
        "an opening resets it"
    );
}

/// Previous and Next View over a rectangle in the page's corner, a turn, a pan to the
/// turned page's limit, a zoom out, the turn back, the next page, a fixed zoom and three pans made
/// at once: each stop comes back as it was, and an end is an end. Then, in a smaller area, a fixed
/// zoom keeps its middle and Fit fits.
#[test]
fn the_view_goes_back_and_forward() {
    let folder = Folder::new("t-h2");
    let path = folder.file("two.pdf", &pdf(&[[595, 842], [842, 595]]));
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 2);
    let w = bench.window;
    bench.session.set_area(w, 800.0, 600.0, 1.0);
    bench.open(&path);
    bench.drain(&stub);

    type Stop = (usize, Orientation, f64, [f64; 2]);
    let stop = |bench: &Bench| -> Stop {
        let view = bench.view();
        (view.page(), view.orientation(), view.scale(), view.origin())
    };
    let same = |a: Stop, b: Stop| {
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        (a.0, a.1) == (b.0, b.1) && near(a.2, b.2) && near(a.3[0], b.3[0]) && near(a.3[1], b.3[1])
    };
    // The page's top left at Fit is at 188 along: 200 × 150 of it fills the area at its corner.
    // At 1.2 the turned page moves both ways, but upright it is 714 wide in 800 and does not move
    // across: the turned page's place is one the pan limits of the upright page do not hold.
    let corner = json!({ "left": 188.0, "top": 0.0, "right": 388.0, "bottom": 150.0 });
    let mut stops = vec![stop(&bench)];
    for (id, settings) in [
        ("view.zoom.rect", corner),
        ("view.turn.clockwise", json!({})),
        ("view.pan", json!({ "dx": 1.0e6, "dy": 1.0e6 })),
        ("view.zoom.set", json!({ "scale": 1.2 })),
        ("view.turn.counterclockwise", json!({})),
        ("view.page.next", json!({})),
        ("view.zoom.set", json!({ "scale": 2.0 })),
    ] {
        bench.run(id, settings);
        stops.push(stop(&bench));
        bench.session.with_view(w, |view| view.history.settle());
    }
    let middle = bench.view().page_point([400.0, 300.0]).expect("a page");
    for _ in 0..3 {
        bench.run("view.pan", json!({ "dx": -40.0, "dy": -30.0 }));
    }
    stops.push(stop(&bench));

    let last = stops.len() - 1;
    let back = (0..last).rev().chain([0]);
    let there = (1..=last).chain([last]);
    for (id, at) in
        (back.map(|at| ("view.place.previous", at))).chain(there.map(|at| ("view.place.next", at)))
    {
        bench.run(id, json!({}));
        let (here, want) = (stop(&bench), stops[at]);
        assert!(same(here, want), "{id} to {at}: {here:?}, not {want:?}");
    }

    bench.session.set_area(w, 500.0, 400.0, 1.0);
    bench.run("view.place.previous", json!({}));
    let kept = bench.view().page_point([250.0, 200.0]).expect("a page");
    assert!(
        close(kept[0], middle[0]) && close(kept[1], middle[1]),
        "{kept:?}, not {middle:?}"
    );
    for _ in 1..last {
        bench.run("view.place.previous", json!({}));
    }
    let (page, _, scale, _) = stop(&bench);
    let fit = whole(400.0 / A4[1], 1.0);
    assert!(page == 1 && close(scale, fit), "{page}, {scale}");
}

/// broken inputs through `file.open` leave their code in the window's message and the
/// session usable.
#[test]
fn broken_inputs_are_messages() {
    let folder = Folder::new("t-s2");
    let three = pdf(&[[200, 150], [150, 200], [100, 100]]);
    let truncated = folder.file("truncated.pdf", &three[..three.len() / 2]);
    let empty = folder.file("empty.pdf", &pdf(&[]));
    let three = folder.file("three.pdf", &three);

    let mut bench = Bench::new(Arc::new(EngineRender), 2);
    bench.session.set_area(bench.window, 200.0, 150.0, 1.0);
    bench.open(&folder.0.join("missing.pdf"));
    bench.session.settle(&bench.jobs);
    assert_eq!(bench.message(), Some("open.host"));
    bench.open(&truncated);
    bench.session.settle(&bench.jobs);
    assert_eq!(bench.message(), Some("open.pdf"));
    // The engine's code is the log's, not the person's.
    let error = bench.view().message().expect("refused").clone();
    for language in [crate::Language::ENGLISH, crate::Language::RUSSIAN] {
        let words = bench.registrar.text_tables().error(&language, &error);
        let (before, after) = words.split_once("truncated.pdf").expect("the file's name");
        assert!(
            !before.contains("pdf.") && !after.contains("pdf."),
            "{words}"
        );
    }
    let told = log(&bench);
    let told = told.iter().rfind(|event| event.name == "document");
    assert_eq!(told.and_then(|e| e.text("cause")), Some("pdf.malformed"));
    bench.open(&three);
    bench.session.settle(&bench.jobs);
    assert_eq!(bench.message(), None);
    assert_eq!((bench.view().page(), bench.view().pages()), (1, 3));
    assert!(bench.view().shown().is_some(), "page 1 is drawn");
    // The engine opens a page tree with no pages: the refusal is View's, and the
    // document shown before stays.
    let before = bench.view().document();
    bench.open(&empty);
    bench.session.settle(&bench.jobs);
    assert_eq!(bench.message(), Some("open.empty"));
    assert_eq!((bench.view().document(), bench.view().pages()), (before, 3));
    assert!(bench.view().shown().is_some(), "page 1 still shows");

    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 2);
    bench.session.set_area(bench.window, 200.0, 150.0, 1.0);
    stub.mode.store(1, Ordering::SeqCst);
    bench.open(&three);
    bench.session.settle(&bench.jobs);
    assert_eq!(stub.calls(), 0, "no picture is asked");
    assert_eq!(bench.message(), Some("draw.empty"));
    assert!(matches!(bench.view().state(), DrawState::Refused(_)));
    assert!(bench.view().scale().is_finite());
    stub.mode.store(2, Ordering::SeqCst);
    bench.open(&three);
    bench.session.settle(&bench.jobs);
    assert_eq!(bench.message(), Some("job.panicked"));
    // `size` and `raster` run on the calling thread: a panic there is a refusal of the page.
    for mode in [3, 4] {
        stub.mode.store(mode, Ordering::SeqCst);
        bench.open(&three);
        bench.session.settle(&bench.jobs);
        assert_eq!(bench.message(), Some("draw.page"), "mode {mode}");
    }
    stub.mode.store(0, Ordering::SeqCst);
    bench.open(&three);
    bench.session.settle(&bench.jobs);
    assert_eq!(bench.message(), None);
    assert!(bench.view().shown().is_some(), "the next opening draws");
}

/// The page shown's picture: the number of the stub's call that drew it.
fn shown_call(bench: &Bench) -> Option<u8> {
    bench.view().shown().map(|picture| picture.rgba[0])
}

/// the scheduler of pictures and openings with a gated stub and two workers.
#[test]
fn pictures_and_openings_are_scheduled() {
    let folder = Folder::new("t-s3");
    let a = folder.file("a.pdf", &pdf(&[[595, 842]]));
    let stub = Stub::new(A4, true);
    let mut bench = Bench::new(stub.clone(), 2);
    bench.session.set_rough(false);
    let w = bench.window;
    bench.session.set_area(w, 800.0, 600.0, 1.0);
    bench.open(&a);
    bench.poll_until(|s| s.view(w).and_then(|v| v.document()).is_some());
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    bench.drain(&stub);
    let shown = bench.view().shown().expect("a picture is shown").region;

    // A pan inside the shown region asks for no picture.
    let calls = stub.calls();
    bench.run("view.pan", json!({ "dx": -10.0, "dy": -10.0 }));
    bench.session.poll(&bench.jobs);
    assert_eq!(stub.calls(), calls, "a pan inside asks nothing");
    assert!(!bench.session.busy());

    // A pan outside while a picture is in flight stops it when it holds no cell of the new
    // screen, and the new region is asked at once; the stopped call's return
    // changes no picture, the new one is shown when it returns.
    bench.run("view.pan", json!({ "dy": -1500.0 }));
    bench.poll_until(|_| stub.calls() == calls + 1);
    let first = calls;
    assert!(stub.call(first).2 != shown);
    bench.run("view.pan", json!({ "dy": -1500.0 }));
    bench.poll_until(|_| stub.calls() == first + 2);
    assert!(
        stub.canceled(first),
        "a pan stops a picture that left the screen"
    );
    assert!(
        stub.call(first + 1).2 != stub.call(first).2,
        "the new region is asked"
    );
    stub.open(first);
    for _ in 0..20 {
        bench.session.poll(&bench.jobs);
    }
    assert!(
        !holds_call(&bench.session, w, first),
        "the stopped call's return changes no picture"
    );
    stub.open(first + 1);
    // The returned tiles are composed by a job of their own before they show.
    bench.poll_until(|s| {
        s.view(w).and_then(|v| v.shown()).map(|p| p.rgba[0]) == Some(first as u8 + 2)
    });
    assert_eq!(
        shown_call(&bench),
        Some(first as u8 + 2),
        "the returned picture is shown"
    );
    bench.drain(&stub);

    // A zoom while a picture is in flight stops it and asks the new one; the old one returning
    // first is not shown.
    bench.run("view.pan", json!({ "dy": 1500.0 }));
    bench.poll_until(|_| stub.calls() > 0 && bench_in_flight(&stub));
    let old = stub.calls() - 1;
    bench.run("view.zoom.in", json!({}));
    bench.poll_until(|_| stub.calls() == old + 2);
    assert!(stub.canceled(old), "the zoom stops the picture in flight");
    let new = old + 1;
    assert!(stub.call(new).1 > stub.call(old).1, "the new ppi is asked");
    let before = shown_call(&bench);
    bench.release(&stub, old);
    assert_eq!(
        shown_call(&bench),
        before,
        "the stopped picture is not shown"
    );
    stub.open(new);
    bench.poll_until(|s| {
        s.view(w)
            .and_then(|v| v.shown())
            .is_some_and(|p| p.rgba[0] == new as u8 + 1)
    });
    bench.drain(&stub);

    // `view.draw.stop` stops the picture in flight; the next pan draws again.
    bench.run("view.pan", json!({ "dy": -1500.0 }));
    bench.poll_until(|_| bench_in_flight(&stub));
    let stopped = stub.calls() - 1;
    bench.run("view.draw.stop", json!({}));
    assert!(stub.canceled(stopped));
    assert_eq!(bench.view().state(), &DrawState::Stopped);
    stub.open(stopped);
    bench.poll_until(|s| !s.busy());
    bench.run("view.pan", json!({ "dy": -1500.0 }));
    bench.poll_until(|_| stub.calls() == stopped + 2);

    // Closing the window stops the picture in flight.
    let last = stub.calls() - 1;
    bench.session.close_window(w);
    assert!(stub.canceled(last), "closing stops the picture");
    stub.open_all();
}

/// Whether the stub's last call waits at its gate.
fn bench_in_flight(stub: &Stub) -> bool {
    let calls = stub.calls.lock().unwrap();
    calls
        .last()
        .is_some_and(|call| !*call.gate.0.lock().unwrap())
}

/// The opened document of `path`, as an opening job gives it.
fn opened(path: &Path, name: &str) -> Box<Opened> {
    let document = Document::open(std::fs::read(path).unwrap()).unwrap();
    let kept = Kept::new(&document, KEPT_BYTES);
    let hold = super::FileShares::default().take_unweighed(document.bytes(), None);
    Box::new(Opened {
        hold,
        name: name.to_string(),
        handle: ifpdf_view_host::Handle::new(name),
        version: ifpdf_view_host::watch::look(path).unwrap(),
        document,
        picture: ifpdf_view_drawing::PictureProfile::BuiltIn(None),
        kept,
        beside: None,
        remarks: Vec::new(),
        answer: None,
        about: None,
        reader: None,
    })
}




#[test]
fn openings_are_scheduled() {
    let folder = Folder::new("t-s3-open");
    let a = folder.file("a.pdf", &pdf(&[[595, 842]]));
    let b = folder.file("b.pdf", &pdf(&[[595, 842]]));
    let stub = Stub::new(A4, true);
    let mut bench = Bench::new(stub.clone(), 2);
    bench.session.set_rough(false);
    let w = bench.window;
    bench.session.set_area(w, 800.0, 600.0, 1.0);

    bench.open(&a);
    let first = bench.session.stops(w, Kind::Opening);
    bench.open(&b);
    assert!(
        first.iter().all(|stop| stop.is_stopped()),
        "the first opening is stopped"
    );
    let newer = bench.session.views[&w].opening_generation;
    assert!(bench.session.apply_opening(w, newer, Ok(opened(&b, "b"))));
    assert!(
        !bench
            .session
            .apply_opening(w, newer - 1, Ok(opened(&a, "a")))
    );
    assert_eq!(bench.view().document_name(), Some("b"));
    bench.session.running.clear();
    bench.session.stop_drawing(w);

    // A shown at fit with its picture in flight; B, with A's size, applied.
    let stub = Stub::new(A4, true);
    let mut bench = Bench::new(stub.clone(), 2);
    bench.session.set_rough(false);
    let w = bench.window;
    bench.session.set_area(w, 800.0, 600.0, 1.0);
    bench.open(&a);
    bench.poll_until(|_| stub.calls() == 1);
    let current = bench.session.views[&w].opening_generation;
    assert!(bench.session.apply_opening(w, current, Ok(opened(&b, "b"))));
    assert!(stub.canceled(0), "A's picture is stopped");
    bench.poll_until(|_| stub.calls() == 2);
    assert_eq!(
        stub.call(1),
        stub.call(0),
        "B's first need is A's picture's"
    );
    bench.release(&stub, 0);
    assert!(
        bench.view().shown().is_none(),
        "A's picture is not shown on B"
    );
    stub.open(1);
    bench.poll_until(|s| s.view(w).and_then(|v| v.shown()).is_some());
    assert_eq!(shown_call(&bench), Some(2), "B's picture is shown");
    bench.drain(&stub);

    // A's picture in flight, `file.open` of B: nothing is asked until B's opening applies. The held
    // lane of the readings keeps B's opening queued.
    let stub = Stub::new(A4, true);
    let mut bench = Bench::new(stub.clone(), 1);
    bench.session.set_rough(false);
    let w = bench.window;
    bench.session.set_area(w, 800.0, 600.0, 1.0);
    bench.open(&a);
    bench.poll_until(|_| stub.calls() == 1);
    let readings = bench.hold_readings();
    bench.open(&b);
    bench.session.poll(&bench.jobs);
    assert!(
        bench.session.views[&w].in_flight.is_none(),
        "no picture is asked while B opens"
    );
    assert_ne!(
        bench.view().state(),
        &DrawState::Drawing,
        "nothing draws while B opens"
    );
    stub.open(0);
    drop(readings);
    bench.poll_until(|_| stub.calls() == 2);
    assert_eq!(bench.view().document_name(), Some("b.pdf"));
    bench.drain(&stub);
}

/// once a file has been read for its first 100 ms the document shown lives again, though
/// nobody touches the window: it is drawn and searched until the other one comes, or stays where the
/// person ends the opening. A reading ended within that time holds back no work past it either.
#[test]
fn a_long_reading_leaves_the_document_shown_alive() {
    let folder = Folder::new("long-reading");
    let a = folder.file("a.pdf", &pdf(&[[595, 842]]));
    let b = folder.file("b.pdf", &pdf(&[[595, 842]]));
    let hour = Duration::from_secs(3600);
    // B's reading held, under A, which is at rest.
    let begun = || {
        let stub = Stub::new(A4, false);
        let mut bench = Bench::new(stub.clone(), 2);
        bench.session.set_rest(Duration::ZERO);
        bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
        bench.open(&a);
        bench.drain(&stub);
        let readings = bench.hold_readings();
        bench.open(&b);
        (bench, stub, readings)
    };
    for ended in [true, false] {
        let (mut bench, stub, readings) = begun();
        let w = bench.window;
        bench.session.poll(&bench.jobs);
        let spawned = bench.session.running.last().expect("B's").log.spawned;
        assert_eq!(bench.session.wake_at(), Some(spawned + hour));
        let calls = stub.calls();
        bench.run("view.zoom.set", json!({ "scale": 3 }));
        polls(&mut bench);
        assert!(bench.view().stands_still());
        assert_eq!(
            stub.calls(),
            calls,
            "a picture asked beside a short reading"
        );

        bench.session.set_reading(Duration::ZERO);
        let wake = bench.session.wake_at().expect("the end of the time");
        assert!(wake <= Instant::now(), "an end already past");
        bench.session.poll(&bench.jobs);
        assert!(!bench.view().stands_still() && bench.view().being_opened());
        let ppi = bench.view().ppi();
        bench.poll_until(|s| {
            let shown = s.view(w).and_then(|view| view.shown());
            shown.is_some_and(|image| image.ppi == ppi)
        });
        bench.poll_until(Session::search_ready);
        assert!(bench.view().being_opened(), "B is still read");

        if ended {
            bench.run("view.draw.stop", json!({}));
        }
        drop(readings);
        bench.drain(&stub);
        let name = if ended { "a.pdf" } else { "b.pdf" };
        assert_eq!(bench.view().document_name(), Some(name));
    }

    let (mut bench, _, _readings) = begun();
    bench.run("view.draw.stop", json!({}));
    polls(&mut bench);
    assert!(!bench.session.search_ready(), "within the time");
    bench.session.set_reading(Duration::ZERO);
    bench.session.poll(&bench.jobs);
    assert!(bench.session.search_ready(), "the reading runs on, ended");
}

/// Some more polls: what is not to come would.
fn polls(bench: &mut Bench) {
    for _ in 0..30 {
        bench.session.poll(&bench.jobs);
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Tells the thread it is dropped on.
struct Tells(std::sync::mpsc::Sender<std::thread::ThreadId>);

impl Drop for Tells {
    fn drop(&mut self) {
        let _ = self.0.send(std::thread::current().id());
    }
}

/// a result nobody takes any more, the last holder of a document of gigabytes perhaps, is
/// not freed on the interface's thread.
#[test]
fn a_result_out_of_date_is_freed_off_the_thread() {
    let folder = Folder::new("out-of-date");
    let a = folder.file("a.pdf", &pdf(&[[595, 842]]));
    let bench_of = |open: bool| {
        let stub = Stub::new(A4, false);
        let mut bench = Bench::new(stub.clone(), 2);
        if open {
            bench.open(&a);
            bench.drain(&stub);
        }
        (bench, stub)
    };
    // A job of the bench whose result has been sent, and where that tells.
    let sent = |bench: &mut Bench, stub: &Stub| {
        let (tells, told) = std::sync::mpsc::channel();
        let job = crate::jobs::Job::new(move |_| Ok(Box::new(Tells(tells))));
        let handle = bench.jobs.spawn(job);
        let log = (bench.session).job_spawned(Some(bench.window), "sent", Vec::new());
        bench.all_sent(stub);
        (handle, log, told)
    };
    let off = |told: std::sync::mpsc::Receiver<_>, what: &str| {
        let thread = told.recv_timeout(Duration::from_secs(60)).expect("freed");
        assert_ne!(thread, std::thread::current().id(), "{what}");
    };
    let opening = |bench: &mut Bench, stub: &Stub, generation| {
        let (handle, log, told) = sent(bench, stub);
        bench.session.running.push(super::Running {
            window: bench.window,
            kind: Kind::Opening,
            generation,
            trial: 0,
            handle,
            log,
        });
        told
    };

    let (mut bench, stub) = bench_of(true);
    let old = bench.view().opening_generation - 1;
    let told = opening(&mut bench, &stub, old);
    bench.session.poll(&bench.jobs);
    off(told, "an opening replaced");

    let (tells, told) = std::sync::mpsc::channel();
    let window = bench.window;
    (bench.session).apply_reload(window, u64::MAX, Ok(Box::new(Tells(tells))));
    off(told, "a reload replaced");

    let shown = bench.view().document().expect("a document");
    let gone = crate::DocumentId(u64::MAX);
    for (document, what) in [(gone, "a document gone"), (shown, "another profile")] {
        let (handle, log, told) = sent(&mut bench, &stub);
        bench.session.info_job = Some(super::InfoJob {
            document,
            output: Some([7; 32]),
            handle,
            log,
        });
        bench.session.poll(&bench.jobs);
        off(told, what);
    }

    let (mut bench, stub) = bench_of(false);
    let present = bench.view().opening_generation;
    let told = opening(&mut bench, &stub, present);
    bench.session.close_window(bench.window);
    off(told, "a window closed over its first opening");
}

/// a document installed over one at work stops its jobs, and no answer of theirs
/// that was ready is taken for the new one's.
#[test]
fn no_answer_of_the_old_document_comes_to_the_new_one() {
    let folder = Folder::new("install-over");
    let a = folder.file("a.pdf", &pdf(&[[595, 842]]));
    let b = folder.file("b.pdf", &pdf(&[[595, 842]]));
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 2);
    let w = bench.window;
    bench.session.set_area(w, 800.0, 600.0, 1.0);
    bench.open(&a);
    bench.drain(&stub);

    let numbers = |bench: &Bench| {
        let view = bench.view();
        [
            view.geometry.generation,
            view.letters.generation,
            view.held_frame.generation,
            view.deeper.generation(),
            view.map.generation,
        ]
    };
    let before = numbers(&bench);
    bench.session.views.get_mut(&w).unwrap().die_generation = 3;
    let (walk, _hold) = bench.hold(Kind::Geometry, before[0]);
    let current = bench.view().opening_generation;
    assert!(bench.session.apply_opening(w, current, Ok(opened(&b, "b"))));
    assert!(walk.is_stopped(), "the walk of the old page");
    let after = numbers(&bench);
    assert!(
        before.iter().zip(&after).all(|(old, new)| new > old),
        "{before:?}, then {after:?}"
    );
    assert_eq!(bench.view().die_generation, 3);
    // In a mode a refused walk is told: the old page's is not.
    bench.session.views.get_mut(&w).unwrap().mode = crate::Mode::Of("view.wireframe");
    let refused = JobError::Failed(crate::Error::new("draw.page"));
    (bench.session).apply_geometry(w, before[0], Err(refused));
    assert_eq!(bench.message(), None);
}

/// a document made again holds back no search.
#[test]
fn a_reload_leaves_the_search_free() {
    let folder = Folder::new("reload-search");
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 2);
    let w = bench.window;
    bench.session.set_area(w, 800.0, 600.0, 1.0);
    bench.open(&folder.file("a.pdf", &pdf(&[[595, 842]])));
    bench.drain(&stub);
    assert!(bench.session.search_ready(), "at rest");
    let _held = bench.hold(Kind::Reload, 1);
    assert!(bench.session.search_ready(), "beside a reload");
}

/// the frame's commands on a window, at their edges.
#[test]
fn frame_commands_at_their_edges() {


    struct Full;
    impl crate::Panel for Full {
        fn spec(&self) -> crate::PanelSpec {
            crate::PanelSpec::drawer("test.full", crate::Icon::NONE).with_full_mode()
        }
        fn content(&self, _cx: &crate::PanelView<'_>) -> crate::Content {
            crate::Content::List(Vec::new())
        }
    }
    struct FullExtension;
    impl crate::Extension for FullExtension {
        fn name(&self) -> &'static str {
            "test"
        }
        fn register(&self, r: &mut Registrar) -> Result<(), crate::Error> {
            r.panel(Box::new(Full))
        }
    }

    let folder = Folder::new("t-p4");
    let three = folder.file("three.pdf", &pdf(&[[200, 150], [150, 200], [100, 100]]));
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 1);
    bench
        .registrar
        .add(&FullExtension)
        .expect("the test drawer registers");
    bench
        .registrar
        .give_points(&mut bench.session)
        .expect("View's points hold");
    let w = bench.window;
    bench.session.set_area(w, 800.0, 600.0, 1.0);
    bench.open(&three);
    bench.drain(&stub);
    let arrangement = |bench: &Bench| {
        bench
            .session
            .arrangement(w)
            .expect("the window has a frame")
            .clone()
    };
    let order = |bench: &Bench| -> Vec<String> {
        arrangement(bench)
            .layout
            .sections
            .iter()
            .map(|section| section.id.clone())
            .collect()
    };

    bench.run("window.drawer", json!({ "id": "view.objects" }));
    bench.run("window.drawer", json!({ "id": "view.pages" }));
    assert_eq!(
        arrangement(&bench).layout.drawer.as_deref(),
        Some("view.pages")
    );
    bench.run("window.drawer", json!({ "id": "view.pages" }));
    assert_eq!(arrangement(&bench).layout.drawer, None);

    // A drawing of lines, which has its layers in a section.
    bench.open(&folder.file("a.dxf", LINE_DRAWING.as_bytes()));
    bench.drain(&stub);
    let first = order(&bench);
    // The last is the test drawer's entry, no section: never moved, never stepped past.
    assert_eq!(
        first,
        [
            "view.navigator",
            "view.quality",
            "view.inks",
            "view.differences",
            "view.layers",
            "test.full"
        ]
    );
    let by = |by: i64| json!({ "id": "view.navigator", "by": by });
    bench.run("window.section.move", by(-1));
    assert_eq!(order(&bench), first);
    bench.run("window.section.move", by(1));
    assert_eq!(
        order(&bench),
        [
            "view.quality",
            "view.navigator",
            "view.inks",
            "view.differences",
            "view.layers",
            "test.full"
        ]
    );
    bench.run("window.section.move", by(99));
    assert_eq!(
        order(&bench),
        [
            "view.quality",
            "view.inks",
            "view.differences",
            "view.layers",
            "view.navigator",
            "test.full"
        ]
    );
    // A closed section is stepped over: Layers moves above Quality Control, past the closed Inks.
    bench.run("window.arrangement.reset", json!({}));
    bench.run(
        "window.section",
        json!({ "id": "view.inks", "open": false }),
    );
    bench.run(
        "window.section.move",
        json!({ "id": "view.layers", "by": -1 }),
    );
    assert_eq!(
        order(&bench),
        [
            "view.navigator",
            "view.layers",
            "view.quality",
            "view.inks",
            "view.differences",
            "test.full"
        ]
    );

    bench.run("window.width", json!({ "place": "side", "width": 50.0 }));
    assert_eq!(arrangement(&bench).layout.side_width, 200.0);

    for _ in 0..2 {
        bench.run("window.toolbar", json!({}));
    }
    assert!(arrangement(&bench).toolbar);
    for _ in 0..2 {
        bench.run("window.toolbar", json!({ "shown": false }));
    }
    assert!(!arrangement(&bench).toolbar);

    let refused = |bench: &mut Bench, id: &str, settings: Value| {
        bench.try_run(id, settings).expect_err("refused").code
    };
    let pages = json!({ "id": "view.pages" });
    assert_eq!(
        refused(&mut bench, "window.section", pages),
        "panel.unknown"
    );
    let nope = json!({ "id": "nope" });
    assert_eq!(refused(&mut bench, "tool.pick", nope), "tool.unknown");

    bench.open(&three);
    bench.drain(&stub);
    bench.run("view.page.go", json!({ "page": 3 }));
    assert_eq!(bench.view().page(), 3);
    for page in [0, 4] {
        let refused =
            (bench.try_run("view.page.go", json!({ "page": page }))).expect_err("refused");
        assert_eq!(refused.code, "command.settings");
        let reason = (refused.args.iter()).find(|(name, _)| *name == "reason");
        assert_eq!(reason.map(|(_, text)| text.as_str()), Some("page is 1–3"));
        assert_eq!(bench.view().page(), 3);
    }
}

/// A stub `Render` of the gathering: pictures, sizes and rasters by `Stub`;
/// `info` sends an entry, waits on a latch the test releases (once released, every later call
/// passes) and returns the engine's information, but panics on its third call.
struct Gathering {
    stub: Arc<Stub>,
    calls: AtomicUsize,
    entries: Mutex<std::sync::mpsc::Sender<()>>,
    latch: (Mutex<bool>, Condvar),
}

impl Gathering {
    fn release(&self) {
        *self.latch.0.lock().unwrap() = true;
        self.latch.1.notify_all();
    }
}

impl Render for Gathering {
    fn plates(&self, document: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        self.stub.plates(document, request)
    }

    fn composite(
        &self,
        document: &Document,
        tile: &Tile,
        shown: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        self.stub.composite(document, tile, shown)
    }

    fn tints(&self, document: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
        self.stub.tints(document, equivalent)
    }

    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
        self.stub.from_lab(lab)
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        self.stub.to_lab(color)
    }

    fn size(&self, document: &Document, page: usize) -> Result<[f64; 2], DrawError> {
        self.stub.size(document, page)
    }

    fn raster(&self, document: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        self.stub.raster(document, page, ppi)
    }

    /// Never reads `cancel`: it stands for an engine step that is not polled.
    fn info(&self, document: &Document, cancel: &Cancel) -> ifpdf_view_document::FileInfo {
        let call = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        assert!(call != 3, "the stub's third gathering panics");
        let _ = self.entries.lock().unwrap().send(());
        let mut open = self.latch.0.lock().unwrap();
        while !*open {
            open = self.latch.1.wait(open).unwrap();
        }
        drop(open);
        document.info(cancel)
    }
}

impl Bench {
    /// The English lines of the panel `id` in `window`.
    fn panel(&self, window: WindowId, id: &str) -> Vec<String> {
        let panel = self
            .registrar
            .find_panel(id)
            .expect("the panel is registered");
        let content = panel.content(&crate::PanelView::new(&self.session, window).of(id));
        crate::panels::lines(self.registrar.text_tables(), &content)
    }

    /// The lines of the Document and Fonts drawers in `window`.
    fn document(&self, window: WindowId) -> (Vec<String>, Vec<String>) {
        (
            self.panel(window, crate::DOCUMENT),
            self.panel(window, crate::FONTS),
        )
    }

    fn run_in(&mut self, window: WindowId, id: &str, settings: Value) {
        let mut cx = RunContext::new(&mut self.session, Some(window), &self.jobs);
        self.registrar
            .registry()
            .run_json(&mut cx, id, settings)
            .unwrap_or_else(|error| panic!("{id} runs: {error}"));
    }

    /// Polls until the view of `window` shows its document's first picture.
    fn first_picture(&mut self, window: WindowId) {
        self.poll_until(|session| {
            session
                .view(window)
                .is_some_and(|view| view.document.is_some() && view.shown.is_some())
        });
    }
}

/// Polls `bench` until an entry comes; fails at once with `what` when no job runs
/// and no wake is armed.
fn entry_comes(bench: &mut Bench, entries: &std::sync::mpsc::Receiver<()>, what: &str) {
    let mut start = crate::hang_tests::start();
    loop {
        bench.session.poll(&bench.jobs);
        if entries.try_recv().is_ok() {
            return;
        }
        start.polled(&bench.session, what);
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Polls `bench` for `wait` and whether an entry came meanwhile: a check that none comes.
fn entry_within(
    bench: &mut Bench,
    entries: &std::sync::mpsc::Receiver<()>,
    wait: Duration,
) -> bool {
    let start = Instant::now();
    while start.elapsed() < wait {
        bench.session.poll(&bench.jobs);
        if entries.try_recv().is_ok() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    false
}

/// one gathering at a time with its queue; a forgotten
/// document's gathering never runs or is dropped; the next starts only when the stopped one's
/// result arrives; a panicking gathering is `Failed`.
#[test]
fn gatherings_queue_one_at_a_time() {
    let folder = Folder::new("t-s2-info");
    let path = folder.file("info.pdf", &ifpdf_view_document::testing::info_pdf());
    let (sender, entries) = std::sync::mpsc::channel();
    let stub = Arc::new(Gathering {
        stub: Stub::new(A4, false),
        calls: AtomicUsize::new(0),
        entries: Mutex::new(sender),
        latch: (Mutex::new(false), Condvar::new()),
    });
    let mut bench = Bench::new(stub.clone(), 2);
    bench
        .registrar
        .give_points(&mut bench.session)
        .expect("View's points hold");
    let one = bench.window;
    bench.session.set_area(one, 800.0, 600.0, 1.0);
    let open = json!({ "path": path.to_str().unwrap() });

    bench.run_in(one, "file.open", open.clone());
    entry_comes(&mut bench, &entries, "A gathers");
    let a = bench.view().document().expect("A is open");

    let two = bench.session.open_window();
    bench.session.set_area(two, 800.0, 600.0, 1.0);
    bench.run_in(two, "file.open", open.clone());
    bench.first_picture(two);
    assert!(
        !entry_within(&mut bench, &entries, Duration::from_millis(200)),
        "B waits for A"
    );
    let b = bench
        .session
        .view(two)
        .and_then(View::document)
        .expect("B is open");
    assert_eq!(bench.session.file_info(b), Some(&InfoState::Reading));

    bench.session.close_window(two);
    bench.run_in(one, "file.open", open.clone());
    bench.poll_until(|session| session.view(one).and_then(View::document) != Some(a));
    bench.first_picture(one);
    assert!(
        !entry_within(&mut bench, &entries, Duration::from_millis(200)),
        "C waits for A's result"
    );

    stub.release();
    bench.session.settle(&bench.jobs);
    // A's entry came before B opened; the rest come now.
    let mut count = 1;
    while entries.try_recv().is_ok() {
        count += 1;
    }
    assert_eq!(count, 2, "A and C gathered, never B");
    let c = bench.view().document().expect("C is open");
    assert!(matches!(
        bench.session.file_info(c),
        Some(InfoState::Ready(_))
    ));
    assert_eq!(bench.session.file_info(a), None);
    assert_eq!(bench.session.file_info(b), None);

    bench.run_in(one, "file.open", open);
    bench.session.settle(&bench.jobs);
    let d = bench.view().document().expect("D is open");
    assert_ne!(d, c);
    let failed = match bench.session.file_info(d) {
        Some(InfoState::Failed(error)) => error.clone(),
        other => panic!("D is not Failed: {other:?}"),
    };
    assert_eq!(failed.code, "info.read");
    let said = bench
        .registrar
        .text_tables()
        .error(&crate::Language::ENGLISH, &failed);
    let (document, fonts) = bench.document(one);
    for lines in [document, fonts] {
        assert!(lines.contains(&said), "{lines:?}");
        assert!(
            lines.iter().all(|line| !line.contains("Reading")),
            "{lines:?}"
        );
    }
}

/// A stub `Render` of the stopped gathering: pictures, sizes
/// and rasters by `Stub`; `info` sends an entry, and on its first call waits until its `cancel`
/// is set or 5 s pass, recording which; every call returns the engine's information.
struct Stopping {
    stub: Arc<Stub>,
    calls: AtomicUsize,
    entries: Mutex<std::sync::mpsc::Sender<()>>,
    /// The first call's flag was set within its wait.
    canceled: Mutex<Option<bool>>,
}

impl Render for Stopping {
    fn plates(&self, document: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        self.stub.plates(document, request)
    }

    fn composite(
        &self,
        document: &Document,
        tile: &Tile,
        shown: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        self.stub.composite(document, tile, shown)
    }

    fn tints(&self, document: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
        self.stub.tints(document, equivalent)
    }

    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
        self.stub.from_lab(lab)
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        self.stub.to_lab(color)
    }

    fn size(&self, document: &Document, page: usize) -> Result<[f64; 2], DrawError> {
        self.stub.size(document, page)
    }

    fn raster(&self, document: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        self.stub.raster(document, page, ppi)
    }

    fn info(&self, document: &Document, cancel: &Cancel) -> ifpdf_view_document::FileInfo {
        let call = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = self.entries.lock().unwrap().send(());
        if call == 1 {
            let start = crate::hang_tests::start();
            while !cancel.is_cancelled() {
                start.check("the first info call is stopped");
                std::thread::sleep(Duration::from_millis(1));
            }
            *self.canceled.lock().unwrap() = Some(cancel.is_cancelled());
        }
        document.info(cancel)
    }
}

/// a plates request's spot ceiling is `None` while the census reads, and
/// the census's count of its page once the census is `Ready`, on every call of the page: the
/// held pass's (quick and full, `max_k` > 1), the ground's and the meter's.
///
///
///
#[test]
fn the_census_fills_the_spot_ceiling() {
    let folder = Folder::new("t-s3-spots");
    let path = folder.file("info.pdf", &ifpdf_view_document::testing::info_pdf());
    let (sender, _entries) = std::sync::mpsc::channel();
    let stub = Arc::new(Gathering {
        stub: Stub::new(A4, false),
        calls: AtomicUsize::new(0),
        entries: Mutex::new(sender),
        latch: (Mutex::new(false), Condvar::new()),
    });
    let mut bench = Bench::new(stub.clone(), 2);
    let one = bench.window;
    bench.session.set_area(one, 800.0, 600.0, 1.0);
    bench.open(&path);
    bench.first_picture(one);
    let document = bench.view().document().expect("the file is open");
    assert_eq!(bench.session.file_info(document), Some(&InfoState::Reading));
    let before = stub.stub.calls();
    assert!(before > 0, "the first picture's calls");
    assert!(
        (0..before).all(|index| stub.stub.spots(index).is_none()),
        "no ceiling before the census"
    );

    stub.release();
    bench.poll_until(|session| matches!(session.file_info(document), Some(InfoState::Ready(_))));
    let Some(InfoState::Ready(info)) = bench.session.file_info(document) else {
        unreachable!("the census is ready");
    };
    let count = info.spot_planes(2);
    assert!(count.is_some(), "page 2's count");
    bench.run("view.page.go", json!({ "page": 2 }));
    // Zoomed in, the view shows part of the page: the ground is asked.
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    let ground = a4_ground();
    let calls = Arc::clone(&stub);
    bench.poll_until(move |_| {
        let page_2 = |index: usize| calls.stub.call(index).0 == 2;
        let all = before..calls.stub.calls();
        all.clone()
            .any(|index| page_2(index) && calls.stub.max_k(index) > 1)
            && all
                .into_iter()
                .any(|index| page_2(index) && calls.stub.call(index).1 == ground)
    });
    bench.drain(&stub.stub);
    let drawn = stub.stub.calls();
    bench.run("meter.point", json!({ "page": 2, "x": 100.0, "y": 100.0 }));
    bench.drain(&stub.stub);
    assert!(
        (drawn..stub.stub.calls()).any(|index| stub.stub.call(index).0 == 2),
        "the meter's call"
    );
    let page_2: Vec<(u32, u8, Option<usize>)> = (before..stub.stub.calls())
        .filter(|&index| stub.stub.call(index).0 == 2)
        .map(|index| {
            let (_, ppi, _) = stub.stub.call(index);
            (ppi, stub.stub.max_k(index), stub.stub.spots(index))
        })
        .collect();
    assert!(
        page_2.iter().all(|(_, _, spots)| *spots == count),
        "page 2's calls (ppi, max_k, spots) after the census: {page_2:?}, count {count:?}"
    );
}

/// closing the window of a document whose gathering runs
/// stops it, so the next queued gathering starts soon, not when the engine ends.
#[test]
fn a_closed_documents_gathering_stops() {
    let folder = Folder::new("t-s4-info");
    let path = folder.file("info.pdf", &ifpdf_view_document::testing::info_pdf());
    let (sender, entries) = std::sync::mpsc::channel();
    let stub = Arc::new(Stopping {
        stub: Stub::new(A4, false),
        calls: AtomicUsize::new(0),
        entries: Mutex::new(sender),
        canceled: Mutex::new(None),
    });
    let mut bench = Bench::new(stub.clone(), 2);
    let one = bench.window;
    bench.session.set_area(one, 800.0, 600.0, 1.0);
    let open = json!({ "path": path.to_str().unwrap() });

    bench.run_in(one, "file.open", open.clone());
    entry_comes(&mut bench, &entries, "A gathers");
    let two = bench.session.open_window();
    bench.session.set_area(two, 800.0, 600.0, 1.0);
    bench.run_in(two, "file.open", open);
    bench.first_picture(two);
    let b = bench
        .session
        .view(two)
        .and_then(View::document)
        .expect("B is open");
    assert_eq!(bench.session.file_info(b), Some(&InfoState::Reading));

    bench.session.close_window(one);
    entry_comes(&mut bench, &entries, "B gathers after A's close");
    bench.session.settle(&bench.jobs);
    assert!(matches!(
        bench.session.file_info(b),
        Some(InfoState::Ready(_))
    ));
    assert_eq!(
        *stub.canceled.lock().unwrap(),
        Some(true),
        "A's flag was set"
    );
}

/// A stub `Render` of the reading of comments: all else by `Stub`;
/// `comments` sends an entry, and its first call waits until its `cancel` is set; every call gives
/// what the reader gives.
struct Commenting {
    stub: Arc<Stub>,
    calls: AtomicUsize,
    entries: Mutex<std::sync::mpsc::Sender<()>>,
}

impl Render for Commenting {
    fn plates(&self, document: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        self.stub.plates(document, request)
    }

    fn composite(
        &self,
        document: &Document,
        tile: &Tile,
        shown: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        self.stub.composite(document, tile, shown)
    }

    fn tints(&self, document: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
        self.stub.tints(document, equivalent)
    }

    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
        self.stub.from_lab(lab)
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        self.stub.to_lab(color)
    }

    fn size(&self, document: &Document, page: usize) -> Result<[f64; 2], DrawError> {
        self.stub.size(document, page)
    }

    fn raster(&self, document: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        self.stub.raster(document, page, ppi)
    }

    fn comments(
        &self,
        document: &Document,
        cancel: &Cancel,
    ) -> Result<ifpdf_view_document::comments::Comments, ifpdf_view_document::comments::Stopped>
    {
        let call = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = self.entries.lock().unwrap().send(());
        if call == 1 {
            let start = crate::hang_tests::start();
            while !cancel.is_cancelled() {
                start.check("the first reading of comments is stopped");
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        ifpdf_view_document::comments::read(document, cancel)
    }
}

/// How many comments the session has read of `document`; `None` while it has not.
fn commented(session: &Session, document: Option<super::DocumentId>) -> Option<usize> {
    match session.comments(document?) {
        Some(crate::CommentsState::Ready(comments)) => Some(comments.items.len()),
        _ => None,
    }
}

/// a closed document's reading stops and the next one's begins; a reload shows the new
/// version's comments; with the extension off nothing is read, and switched on it reads what is
/// open; a comment whose `/Rect` lies far off gives its marks and stops no extension. What the
/// commands refuse comes as View's own error, and the drawer's line on what prints agrees with its
/// number in both languages.
#[test]
fn comments_are_read_of_the_documents_shown() {
    let folder = Folder::new("comments-of-the-shown");
    let commented_pdf = ifpdf_view_document::testing::comments_pdf();
    let path = folder.file("comments.pdf", &commented_pdf);
    let bare = pdf(&[[400, 300], [400, 300], [400, 300]]);
    let (sender, entries) = std::sync::mpsc::channel();
    let stub = Arc::new(Commenting {
        stub: Stub::new([400.0, 300.0], false),
        calls: AtomicUsize::new(0),
        entries: Mutex::new(sender),
    });
    let mut bench = Bench::new(stub.clone(), 2);
    (bench.registrar)
        .give_points(&mut bench.session)
        .expect("View's points hold");
    let one = bench.window;
    bench.session.set_area(one, 800.0, 600.0, 1.0);
    let open = json!({ "path": path.to_str().unwrap() });
    let shown = |session: &Session, window| session.view(window).and_then(View::document);
    let refused = |bench: &mut Bench, settings: Value| {
        let shown = bench.try_run("comments.show", settings);
        shown.expect_err("no such comment").code
    };

    assert_eq!(refused(&mut bench, json!({})), "view.empty");
    bench.run_in(one, "file.open", open.clone());
    entry_comes(
        &mut bench,
        &entries,
        "the first document's comments are read",
    );
    assert_eq!(refused(&mut bench, json!({})), "comments.reading");
    let two = bench.session.open_window();
    bench.session.set_area(two, 800.0, 600.0, 1.0);
    bench.run_in(two, "file.open", open);
    bench.first_picture(two);
    bench.session.close_window(one);
    bench.window = two;
    entry_comes(&mut bench, &entries, "the second's are, the first closed");
    bench.session.settle(&bench.jobs);
    let old = shown(&bench.session, two);
    assert_eq!(commented(&bench.session, old), Some(9));
    let said = |bench: &Bench| {
        let part = bench.session.comments_status(two)?;
        let tables = bench.registrar.text_tables();
        Some(part.words(Some(tables), &crate::Language::ENGLISH))
    };
    assert_eq!(said(&bench).as_deref(), Some("Annotations: 9"));
    assert_eq!(refused(&mut bench, json!({ "n": 99 })), "comments.number");

    // Page 2 has the place with a side of 1e9.
    bench.run_in(two, "view.page.go", json!({ "page": 2 }));
    bench.session.settle(&bench.jobs);
    let mut overlay = crate::Overlay::default();
    bench.session.guest_marks(two, &mut overlay);
    let numbers = |overlay: &crate::Overlay| -> Vec<u16> {
        (overlay.marks.iter())
            .filter_map(|mark| match mark.shape {
                crate::Shape::Number { n, .. } => Some(n),
                _ => None,
            })
            .collect()
    };
    assert_eq!(numbers(&overlay), [5, 6, 7, 8, 9]);
    assert_eq!(bench.session.stopped("view.comments"), None);

    folder.file("comments.pdf", &bare);
    bench.run_in(two, "file.reload", json!({}));
    bench.session.settle(&bench.jobs);
    let new = shown(&bench.session, two);
    assert_ne!(new, old);
    assert_eq!(commented(&bench.session, new), Some(0));
    assert_eq!(commented(&bench.session, old), None);
    assert_eq!(said(&bench), None);
    assert_eq!(refused(&mut bench, json!({})), "comments.none");

    let calls = stub.calls.load(Ordering::SeqCst);
    let switch = |on: bool| json!({ "id": "view.comments", "on": on });
    bench.run_in(two, "app.extension", switch(false));
    folder.file("comments.pdf", &commented_pdf);
    bench.run_in(two, "file.reload", json!({}));
    bench.session.settle(&bench.jobs);
    assert_eq!(
        stub.calls.load(Ordering::SeqCst),
        calls,
        "off, none is read"
    );
    assert_eq!(said(&bench), None);
    bench.run_in(two, "app.extension", switch(true));
    bench.session.settle(&bench.jobs);
    let last = shown(&bench.session, two);
    assert_eq!(commented(&bench.session, last), Some(9));

    let english = [
        "is set to print: a RIP may output it. Ink readings here leave annotations out.",
        "are set to print: a RIP may output them. Ink readings here leave annotations out.",
    ];
    let russian = [
        "стоит отметка «Печатать»: RIP может вывести её на печать. В замеры красок \
         аннотации не входят.",
        "стоит отметка «Печатать»: RIP может вывести их на печать. В замеры красок \
         аннотации не входят.",
    ];
    for (print, all, en, ru) in [
        (1, 3, ("1 of 3 annotations", 0), ("У 1 аннотации из 3", 0)),
        (
            21,
            30,
            ("21 of 30 annotations", 1),
            ("У 21 аннотации из 30", 1),
        ),
        (1, 1, ("The annotation", 0), ("У аннотации", 0)),
    ] {
        folder.file("comments.pdf", &printing_pdf(print, all));
        bench.run_in(two, "file.reload", json!({}));
        bench.session.settle(&bench.jobs);
        let notes = |language: &crate::Language| comments_notes(&bench, language);
        for (notes, want) in [
            (
                notes(&crate::Language::ENGLISH),
                format!("{} {}", en.0, english[en.1]),
            ),
            (
                notes(&crate::Language::RUSSIAN),
                format!("{} {}", ru.0, russian[ru.1]),
            ),
        ] {
            assert!(notes.contains(&want), "{want:?} in {notes:#?}");
        }
    }
}

/// A page of `all` rectangles, the first `print` of them with the Print flag (ISO 32000-1, 12.5.3).
fn printing_pdf(print: usize, all: usize) -> Vec<u8> {
    let refs: Vec<String> = (0..all).map(|i| format!("{} 0 R", i + 4)).collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!(
            "<< /Type /Page /Parent 2 0 R /Resources << >> /MediaBox [0 0 400 300] /Annots [{}] >>",
            refs.join(" ")
        ),
    ];
    objects.extend((0..all).map(|i| {
        let flags = if i < print { 4 } else { 0 };
        format!("<< /Type /Annot /Subtype /Square /Rect [10 10 50 50] /F {flags} >>")
    }));
    assembled(&objects)
}

/// The gray lines of the Comments drawer in `language`.
fn comments_notes(bench: &Bench, language: &crate::Language) -> Vec<String> {
    use crate::Content;
    let id = "view.comments";
    let panel = bench.registrar.find_panel(id).expect("registered");
    let of = crate::PanelView::new(&bench.session, bench.window).of(id);
    let Content::List(rows) = panel.content(&of) else {
        panic!("the drawer is a list");
    };
    let tables = bench.registrar.text_tables();
    (rows.iter())
        .filter_map(|row| match row {
            Content::Note(text) => Some(text.words(Some(tables), language)),
            _ => None,
        })
        .collect()
}

/// The consecutive lines `want` stand somewhere in `lines`.
fn holds(lines: &[String], want: &[&str]) -> bool {
    lines
        .windows(want.len())
        .any(|run| run.iter().zip(want).all(|(a, b)| a == b))
}

/// The lines of the block `name` of Ink Details' `lines`, its head left out: up to the next
/// hairline.
fn block(lines: &[String], name: &str) -> Vec<String> {
    let head = format!("# {name}");
    let at = (lines.iter())
        .position(|line| line == &head || line.starts_with(&format!("{head} | ")))
        .unwrap_or_else(|| panic!("{name} in {lines:#?}"));
    (lines[at + 1..].iter())
        .take_while(|line| *line != "----")
        .map(|line| line.trim().to_string())
        .collect()
}

/// an ink that a page paints with zeros alone, dimmed in the
/// list and with no page in Ink Details. Defects: the line by the paintings, and the row and the
/// line by different facts.
#[test]
fn an_ink_at_zero_is_on_no_page() {
    let folder = Folder::new("an-ink-at-zero");
    let pdf = pages_pdf(
        200.0,
        100.0,
        &[("<< >>".into(), "0 0 0 1 k 10 10 50 50 re f".into())],
    );
    let mut bench = Bench::new(Stub::new(A4, false), 2);
    let one = bench.window;
    bench.session.set_area(one, 800.0, 600.0, 1.0);
    bench.open(&folder.file("black.pdf", &pdf));
    bench.session.settle(&bench.jobs);
    let lines = bench.panel(one, crate::INK_DETAILS);
    let listed = bench.session.view(one).expect("the page").inks().list();
    for (name, on_page, pages) in [
        ("Cyan", false, "Pages: not painted"),
        ("Black", true, "Pages: 1"),
    ] {
        let row = listed.iter().find(|ink| ink.name == name).expect(name);
        assert_eq!(row.on_page, on_page, "{name}");
        let said = block(&lines, name);
        assert!(said.contains(&pages.to_string()), "{name}: {said:#?}");
    }
}

/// what the status line says of the display's colors in each
/// state, and in yellow where they are not the page's. Defects: a profile called applied where nothing
/// was, another display's state left untold, and a warning at every start.
#[test]
fn the_words_on_the_display_s_colors() {
    use crate::TextKey;
    use crate::display::{ColorStatus, Converts, DisplayColor, DisplayProfile};
    use crate::extension::Text;
    let mut bench = Bench::new(Stub::new(A4, false), 1);
    let one = bench.window;
    assert_eq!(bench.session.color_status(one), None, "no answer yet");
    let system = Converts::System { hdr: false };
    let hdr = Converts::System { hdr: true };
    let measured = Some(("DELL U2412M", false));
    let made = Some(("Color LCD", true));
    let named = || Some(Text::Plain("DELL U2412M".into()));
    let own = || Some(Text::Key(TextKey::message("status-color-own")));
    let color = |converts, profile: Option<(&str, bool)>, applied| DisplayColor {
        converts,
        profile: profile.map(|(name, made)| DisplayProfile {
            name: name.to_string(),
            made,
        }),
        applied,
        among: None,
        beside: vec![],
    };
    for (converts, profile, key, name, yellow) in [
        (hdr, measured, "status-color-hdr", None, true),
        (hdr, None, "status-color-hdr", None, true),
        (Converts::Unknown, None, "status-color-unknown", None, true),
        (
            Converts::Unknown,
            measured,
            "status-color-unknown",
            None,
            true,
        ),
        (Converts::Nobody, None, "status-color-none", None, true),
        (
            Converts::Nobody,
            measured,
            "status-color-unused",
            named(),
            true,
        ),
        (Converts::Nobody, made, "status-color-unused", own(), true),
        (system, None, "status-color-system", None, false),
        (system, made, "status-color-made", None, false),
        (system, measured, "status-color-profile", named(), false),
    ] {
        let color = color(converts, profile, false);
        assert!(bench.session.set_color(one, Some(color.clone())), "{key}");
        assert!(!bench.session.set_color(one, Some(color)), "{key} again");
        let args = name.map(|name| ("name", name)).into_iter().collect();
        let status = ColorStatus { key, args, yellow };
        assert_eq!(bench.session.color_status(one), Some(status));
    }

    let applied = |profile| color(Converts::Nobody, profile, true);
    let shared = |profile| DisplayColor {
        among: Some("LG 27".to_string()),
        ..applied(profile)
    };
    let beside = |others: &[&DisplayColor]| DisplayColor {
        beside: others.iter().map(|other| (*other).clone()).collect(),
        ..applied(measured)
    };
    let right = applied(made);
    let display = || Some(("display", "LG 27"));
    let more = |more| Some(("more", more));
    let status = |bench: &Bench, key, name: Option<Text>, second: Option<(_, &str)>, yellow| {
        let second = second.map(|(name, text)| (name, Text::Plain(text.to_string())));
        let args = name.map(|name| ("name", name)).into_iter().chain(second);
        let args = args.collect();
        let status = ColorStatus { key, args, yellow };
        assert_eq!(bench.session.color_status(one), Some(status));
    };
    const SEVERAL: &str = "status-color-several";
    for (color, key, name, second, yellow) in [
        (
            applied(measured),
            "status-color-profile",
            named(),
            None,
            false,
        ),
        (applied(made), "status-color-made", None, None, false),
        (
            shared(measured),
            "status-color-shared",
            named(),
            display(),
            false,
        ),
        (shared(made), "status-color-shared", own(), display(), false),
        (beside(&[&right]), SEVERAL, named(), more("1"), false),
        (
            beside(&[&right, &color(Converts::Nobody, None, false)]),
            SEVERAL,
            named(),
            more("2"),
            true,
        ),
    ] {
        bench.session.set_color(one, Some(color));
        status(&bench, key, name, second, yellow);
    }
    // The choice, by its command, holds at once.
    bench.session.set_color(one, Some(applied(measured)));
    for (on, key, yellow) in [
        (false, "status-color-unused", true),
        (true, "status-color-profile", false),
    ] {
        bench.run("app.display.profile", json!({ "on": on }));
        status(&bench, key, named(), None, yellow);
    }

    bench.session.set_color(one, None);
    assert_eq!(bench.session.color_status(one), None, "a display not told");
}

/// the words of the status line and the file's facts name the
/// profile the picture goes through: the output intent's where it is fit, else the built-in one
/// (`info_pdf`'s profile is a header and a description). Past the profiles read of a file it has no
/// reason of its own: the entry of the intent says it. In Document the mark of the file's own stands
/// in a gray line of its own under the name.
#[test]
fn the_words_name_the_profile_of_the_picture() {
    use ifpdf_view_document::testing::{Embedded, cmyk_profile, profile_of};
    use ifpdf_view_document::testing::{info_pdf, intents_pdf, printed_pdf};
    use ifpdf_view_extension::{Answer, Info, IntentUnused, Query, Simulation};
    let folder = Folder::new("t5-picture-profile");
    let rgb = |name: String| Embedded::Profile(profile_of(&name, b"RGB "));
    let many: Vec<_> = (1..=16)
        .map(|n| ("GTS_PDFA1", rgb(format!("Screen {n}"))))
        .chain([("GTS_PDFX", rgb("Press".to_string()))])
        .collect();
    let mut scanner = cmyk_profile("Scanner");
    scanner[12..16].copy_from_slice(b"scnr");
    let mut bench = Bench::new(Stub::new(A4, false), 2);
    (bench.registrar.give_points(&mut bench.session)).expect("View's points hold");
    let one = bench.window;
    let own = Simulation::Own {
        description: Some("Newsprint".into()),
    };
    let built_in = Simulation::BuiltIn {
        reason: Some(IntentUnused::Damaged),
    };
    for (name, pdf, status, simulation, rows) in [
        (
            "own.pdf",
            printed_pdf(Some(cmyk_profile("Newsprint"))),
            "status-preview-own",
            own,
            ["Simulation profile", "-", "  Newsprint", "output intent"],
        ),
        (
            "damaged.pdf",
            info_pdf(),
            "status-preview",
            built_in,
            [
                "-",
                "  ISO Coated v2 (built-in)",
                "Output intent not used: profile damaged",
                "----",
            ],
        ),
        (
            "scanner.pdf",
            printed_pdf(Some(scanner)),
            "status-preview",
            Simulation::BuiltIn {
                reason: Some(IntentUnused::Class("scnr".into())),
            },
            [
                "-",
                "  ISO Coated v2 (built-in)",
                "Output intent not used: not an output profile",
                "----",
            ],
        ),
        (
            "many.pdf",
            intents_pdf(&many),
            "status-preview",
            Simulation::BuiltIn { reason: None },
            [
                "Simulation profile",
                "-",
                "  ISO Coated v2 (built-in)",
                "----",
            ],
        ),
    ] {
        bench.open(&folder.file(name, &pdf));
        bench.session.settle(&bench.jobs);
        assert_eq!(bench.session.preview_status(one), status, "{name}");
        let query = Query::Info { window: one.0 };
        let facts = match bench.session.answer_for_test(query) {
            Answer::Info(Some(Info::Ready(facts))) => facts,
            other => panic!("{name}: {other:?}"),
        };
        assert_eq!(facts.simulation, simulation, "{name}");
        let document = bench.document(one).0;
        assert!(holds(&document, &rows), "{name}: {document:#?}");
    }
}

/// the warnings of the colors View converts come with the file's
/// information and not before, in one turn in Messages, in the status line and at the page.
#[test]
fn the_warnings_of_converted_colors_come_with_the_information() {
    let (sent, entries) = std::sync::mpsc::channel();
    let stub = Arc::new(Gathering {
        stub: Stub::new([200.0, 100.0], false),
        calls: AtomicUsize::new(0),
        entries: Mutex::new(sent),
        latch: (Mutex::new(false), Condvar::new()),
    });
    let folder = Folder::new("t3-converted-colors");
    let mut bench = Bench::new(Arc::<Gathering>::clone(&stub), 3);
    let one = bench.window;
    bench.session.set_area(one, 800.0, 600.0, 1.0);
    let pdf = ifpdf_view_document::testing::mixed_colors_pdf();
    bench.open(&folder.file("mixed.pdf", &pdf));
    bench.first_picture(one);
    entries.recv().expect("the gathering has begun");
    let texts = |bench: &Bench| -> Vec<String> {
        let rows = bench.panel(one, "view.messages");
        rows.iter().map(|row| row.trim().to_string()).collect()
    };
    let sign = |bench: &Bench| bench.session.signs(one)[0].as_ref().map(|sign| sign.level);
    assert_eq!(bench.session.remarks_status(one), None);
    assert_eq!(sign(&bench), None);
    assert!(!texts(&bench).iter().any(|row| row.contains("CMYK file")));

    stub.release();
    bench.poll_until(|session| session.remarks_status(one).is_some());
    let status = bench.session.remarks_status(one).expect("the status line");
    let status = crate::panels::lines(
        bench.registrar.text_tables(),
        &crate::Content::Label(status),
    );
    assert_eq!(status, ["Warnings about this file (3): see Messages"]);
    assert_eq!(sign(&bench), Some(ifpdf_view_extension::Level::Warning));
    let rest = "Their ink values are converted to Coated 39; another program may give others.";
    let said: Vec<_> = (texts(&bench).into_iter())
        .filter(|row| row.contains("CMYK file") || row.contains("output intents"))
        .collect();
    assert_eq!(
        said,
        [
            format!("RGB objects in a CMYK file. {rest}"),
            format!("Lab objects in a CMYK file. {rest}"),
            "The output intents differ. Used: Coated 39 (PDF/X). Not used: Newsprint 26 (PDF/A)."
                .to_string(),
        ]
    );
}

/// Document whole at once, its lists under their headings, no ink
/// or font line in it, no full mode; the inks in Ink Details, the fonts in Fonts; the Pages
/// drawer's boxes on `info_pdf` with the stub's boxes and the engine's information; a second
/// window on `info_pdf_broken`, whose intent with `/S 5` the gs reading keeps,
/// shows it and every other part; a third, whose information carries a constructed refusal of
/// the output intents and skipped pages, shows the refusal in its
/// row and "Pages not read" in the three drawers.
#[test]
fn the_file_information_in_the_panels() {
    use crate::units::{Units, file_size, length};
    let folder = Folder::new("t-s1-info");
    let path = folder.file("info.pdf", &ifpdf_view_document::testing::info_pdf());
    let broken = folder.file(
        "broken.pdf",
        &ifpdf_view_document::testing::info_pdf_broken(),
    );
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 2);
    bench
        .registrar
        .give_points(&mut bench.session)
        .expect("View's points hold");
    let one = bench.window;
    bench.session.set_area(one, 800.0, 600.0, 1.0);
    bench.open(&path);
    bench.poll_until(|session| session.view(one).and_then(View::document).is_some());
    for id in [crate::DOCUMENT, crate::INK_DETAILS, crate::FONTS] {
        let lines = bench.panel(one, id);
        assert!(
            lines.contains(&"Reading the file information…".to_string()),
            "{id}: {lines:?}"
        );
    }
    bench.session.settle(&bench.jobs);
    let id = bench.view().document().expect("open");
    let info = match bench.session.file_info(id) {
        Some(InfoState::Ready(info)) => Arc::clone(info),
        other => panic!("not ready: {other:?}"),
    };
    let name = bench.view().document_name().unwrap_or_default().to_string();
    let spaces = info.color_spaces().expect("the spaces").len();
    let english = |text: &crate::Text| {
        crate::panels::lines(
            bench.registrar.text_tables(),
            &crate::Content::Label(text.clone()),
        )
        .join("")
    };
    let document = bench.document(one).0;
    let whole = [
        format!("File: {name}"),
        "Page: 1 / 2".to_string(),
        format!("Size: {}", english(&file_size(info.bytes))),
        format!("PDF version: {}", info.version),
        "PDF/X claim: PDF/X-3:2002".to_string(),
        "----".to_string(),
        "Output intent".to_string(),
        "-".to_string(),
        "  FOGRA39 · PDF/X".to_string(),
        "Profile: Test CMYK".to_string(),
        "CMYK output · ICC 2.1.0".to_string(),
        "Simulation profile".to_string(),
        "-".to_string(),
        "  ISO Coated v2 (built-in)".to_string(),
        "Output intent not used: profile damaged".to_string(),
        "----".to_string(),
        format!("Color spaces ({spaces})"),
    ];
    assert_eq!(document[..whole.len()], whole, "{document:#?}");
    assert!(
        holds(
            &document,
            &[
                "----",
                "Profiles of objects (1)",
                "-",
                "  Test Object CMYK",
                "page 1 · CMYK output · ICC 2.4.0"
            ]
        ),
        "{document:#?}"
    );
    let mut cx = RunContext::new(&mut bench.session, Some(one), &bench.jobs);
    let full = (bench.registrar.registry()).run_json(
        &mut cx,
        "window.section.full",
        json!({ "id": "view.document" }),
    );
    assert_eq!(full.err().map(|error| error.code), Some("panel.unknown"));
    assert_eq!(bench.document(one).0, document, "no other mode");
    // No ink and no font in Document: they are Ink Details' and Fonts'.
    for word in ["Spot Red", "Unused", "Inks", "font", "Font"] {
        assert!(
            document.iter().all(|line| !line.contains(word)),
            "{word}: {document:#?}"
        );
    }
    let inks = bench.panel(one, crate::INK_DETAILS);
    let red = block(&inks, "Spot Red");
    assert!(
        red.contains(&"Alternate: DeviceCMYK\nCMYK 0/100/100/0 %".to_string()),
        "{red:#?}"
    );
    assert!(red.contains(&"Pages: 1".to_string()), "{red:#?}");
    let unused = block(&inks, "Unused");
    assert!(
        unused.contains(&"Pages: not painted".to_string()),
        "{unused:#?}"
    );
    assert_eq!(
        bench.document(one).1.first().map(String::as_str),
        Some("1 font, 1 not embedded")
    );

    let pages = |bench: &Bench, unit: Units| {
        let u = match unit {
            Units::Millimeters => "mm",
            Units::Inches => "in",
            Units::Points => "pt",
        };
        let size = |r: ShownRect| {
            format!(
                "{} × {} {u}",
                length(r.right - r.left, unit),
                length(r.bottom - r.top, unit)
            )
        };
        let b = STUB_BOXES;
        let lines = bench.panel(one, crate::PAGES);
        let want = vec![
            "Page 1 of 2".to_string(),
            format!("Page size: {}", size(b.crop.rect)),
            format!("[Units: {u}]"),
            format!("# Media · {}", size(b.media.rect)),
            "Crop · not set, as Media".to_string(),
            format!("# Bleed · {}", size(b.bleed.rect)),
            format!("# Trim · {}", size(b.trim.rect)),
            "Art · not set, as Crop".to_string(),
            format!("Bleed margins: {} {u} each side", length(8.5, unit)),
        ];
        assert_eq!(lines[..want.len()], want[..], "{lines:#?}");
        lines
    };
    pages(&bench, Units::Millimeters);
    bench.run("view.units", json!({}));
    pages(&bench, Units::Inches);
    bench.run("view.units", json!({ "unit": "pt" }));
    pages(&bench, Units::Points);
    assert!(
        bench
            .try_run("view.units", json!({ "unit": "cm" }))
            .is_err()
    );
    bench.run("view.boxes", json!({}));
    assert!(pages(&bench, Units::Points).contains(&"[x] Show boxes on the page".to_string()));
    bench.run("view.boxes", json!({}));
    assert!(pages(&bench, Units::Points).contains(&"[ ] Show boxes on the page".to_string()));

    bench.run("view.page.go", json!({ "page": 2 }));
    let lines = bench.panel(one, crate::PAGES);
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("The page boxes could not be read: ")),
        "{lines:#?}"
    );
    assert!(lines.iter().all(|line| !line.contains(" · ")), "{lines:#?}");

    let two = bench.session.open_window();
    bench.session.set_area(two, 800.0, 600.0, 1.0);
    bench.run_in(
        two,
        "file.open",
        json!({ "path": broken.to_str().unwrap() }),
    );
    bench.session.settle(&bench.jobs);
    let document = bench.document(two).0;
    assert!(
        document.contains(&"PDF/X claim: PDF/X-3:2002".to_string()),
        "{document:#?}"
    );
    // The gs reading View opens by reads an `/S` that is not a name as no `/S`, the intent
    // kept; no malformed `/OutputIntents` that opens is refused under it,
    // so the refusal below is a constructed one.
    for line in ["  FOGRA39", "Profiles of objects (1)"] {
        assert!(document.contains(&line.to_string()), "{document:#?}");
    }
    let inks = bench.panel(two, crate::INK_DETAILS);
    assert!(block(&inks, "Spot Red").contains(&"Pages: 1".to_string()));
    let fonts = bench.document(two).1;
    assert_eq!(fonts, bench.document(one).1, "{fonts:#?}");
    for lines in [&document, &inks, &fonts] {
        assert!(
            lines.iter().all(|line| !line.contains("Reading")),
            "{lines:#?}"
        );
    }

    let refusing = Arc::new(RefusedIntents(stub));
    let mut bench = Bench::new(refusing, 2);
    bench
        .registrar
        .give_points(&mut bench.session)
        .expect("View's points hold");
    let three = bench.window;
    bench.session.set_area(three, 800.0, 600.0, 1.0);
    bench.open(&broken);
    bench.session.settle(&bench.jobs);
    // The refusal in the intent's row, after its hairline; the skipped pages in every drawer,
    // the rest of each drawer after them.
    let unread = "Pages not read: 2. The lists are incomplete.".to_string();
    let document = bench.document(three).0;
    let labels: Vec<&str> = document
        .iter()
        .take(7)
        .map(|line| line.split(':').next().unwrap_or_default())
        .collect();
    assert_eq!(
        labels,
        [
            "File",
            "Page",
            "Pages not read",
            "Size",
            "PDF version",
            "PDF/X claim",
            "----"
        ]
    );
    assert_eq!(document[5], "PDF/X claim: PDF/X-3:2002", "{document:#?}");
    let refused = "Output intent: could not be read: the data is damaged";
    assert_eq!(document[7], refused, "{document:#?}");
    assert!(
        document.contains(&"Profiles of objects (1)".to_string()),
        "{document:#?}"
    );
    let inks = bench.panel(three, crate::INK_DETAILS);
    assert_eq!(inks[1], unread, "{inks:#?}");
    assert!(inks[2].starts_with("# "), "{inks:#?}");
    let fonts = bench.document(three).1;
    assert_eq!(fonts[..2], [unread, "1 font, 1 not embedded".to_string()]);
}

/// the output intents of pages stand under a heading of their own with their pages, beside
/// the document's, and beside its "none". Defects: a page's set told as the document's; its pages
/// lost; the document's "none" gone.
#[test]
fn the_output_intents_of_pages() {
    use ifpdf_view_document::testing::objects_pages_pdf;
    let intent = |name: &str| {
        format!(
            "/OutputIntents [<< /Type /OutputIntent /S /GTS_PDFX \
             /OutputConditionIdentifier ({name}) >>]"
        )
    };
    let folder = Folder::new("page-intents");
    let shown = |catalog: &str, own: [&str; 3]| {
        let pages = own.map(|entries| [entries.to_string(), "<< >>".into(), String::new()]);
        let mut bench = Bench::new(Stub::new(A4, false), 2);
        bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
        bench.open(&folder.file("a.pdf", &objects_pages_pdf(catalog, Vec::new(), &pages)));
        bench.session.settle(&bench.jobs);
        let lines = bench.document(bench.window).0;
        let lines: Vec<&str> = (lines.iter().map(|line| line.trim()))
            .filter(|line| *line != "-")
            .collect();
        let at = |begins: &str| lines.iter().position(|line| line.starts_with(begins));
        let from = at("Output intent").expect("the intents");
        let to = at("Simulation profile").expect("the profile after them");
        Vec::from_iter(lines[from..to].iter().map(ToString::to_string))
    };
    let own = intent("Page");
    let of_pages = |on: &str| {
        [
            "Output intents of pages (1)",
            "Page · PDF/X",
            on,
            "Profile: none embedded",
        ]
        .map(String::from)
        .to_vec()
    };
    let document = [
        "Output intent",
        "Document · PDF/X",
        "Profile: none embedded",
    ];
    let both = [document.map(String::from).to_vec(), of_pages("pages 2–3")];
    assert_eq!(shown(&intent("Document"), ["", &own, &own]), both.concat());
    let none = vec!["Output intent: none".to_string()];
    assert_eq!(
        shown("", ["", "", &own]),
        [none, of_pages("page 3")].concat()
    );
}

/// a profile that is embedded and could not be read is never told as none, of the
/// document's output intents and of a page's own; one without a profile, or with one outside the file,
/// is told as before.
#[test]
fn an_unread_profile_is_not_told_as_none() {
    use ifpdf_view_document::testing::{objects_pages_pdf, stream};
    let intent = |name: &str, profile: &str| {
        format!(
            "<< /Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier ({name}) {profile} >>"
        )
    };
    let broken = "/DestOutputProfile 3 0 R";
    let list = [
        intent("Broken", broken),
        intent("None", ""),
        intent(
            "Outside",
            "/DestOutputProfileRef << /ProfileName (Elsewhere) >>",
        ),
    ];
    let catalog = format!("/OutputIntents [{}]", list.join(" "));
    let own = format!("/OutputIntents [{}]", intent("Page", broken));
    let objects = vec![stream("/N 4 /Filter /FlateDecode", b"no deflate")];
    let pages = [String::new(), own].map(|own| [own, "<< >>".to_string(), String::new()]);
    let folder = Folder::new("unread-profiles");
    let mut bench = Bench::new(Stub::new(A4, false), 2);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    let file = folder.file("a.pdf", &objects_pages_pdf(&catalog, objects, &pages));
    bench.open(&file);
    bench.session.settle(&bench.jobs);
    let lines = bench.document(bench.window).0;
    let profile = |name: &str| {
        let after = lines
            .iter()
            .skip_while(|line| line.trim() != format!("{name} · PDF/X"));
        let line = after
            .map(|line| line.trim())
            .find(|line| line.starts_with("Profile:"));
        line.unwrap_or_else(|| panic!("{name}: {lines:#?}"))
            .to_string()
    };
    let unread = "Profile: embedded, but could not be read: the data is damaged";
    assert_eq!(profile("Broken"), unread);
    assert_eq!(profile("None"), "Profile: none embedded");
    assert_eq!(profile("Outside"), "Profile: external reference");
    assert_eq!(profile("Page"), unread);
}

/// A stub `Render` whose information is the engine's with a constructed refusal of the output
/// intents, as the model gives one: no malformed
/// `/OutputIntents` that opens is refused under the gs reading; page 2 skipped.
struct RefusedIntents(Arc<Stub>);

impl Render for RefusedIntents {
    fn plates(&self, document: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        self.0.plates(document, request)
    }

    fn composite(
        &self,
        document: &Document,
        tile: &Tile,
        shown: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        self.0.composite(document, tile, shown)
    }

    fn tints(&self, document: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
        self.0.tints(document, equivalent)
    }

    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
        self.0.from_lab(lab)
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        self.0.to_lab(color)
    }

    fn size(&self, document: &Document, page: usize) -> Result<[f64; 2], DrawError> {
        self.0.size(document, page)
    }

    fn boxes(&self, document: &Document, page: usize) -> Result<PageBoxes, DrawError> {
        self.0.boxes(document, page)
    }

    fn raster(&self, document: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        self.0.raster(document, page, ppi)
    }

    fn info(&self, document: &Document, cancel: &Cancel) -> ifpdf_view_document::FileInfo {
        let mut info = ifpdf_view_document::FileInfo {
            intents_refused: Some(ifpdf_view_document::Refused {
                code: String::from("pdf.malformed"),
                message: String::from("/OutputIntents is not an array: a dictionary"),
            }),
            ..self.0.info(document, cancel)
        };
        // Page 2 skipped by the engine.
        if let Ok(report) = &mut info.report {
            report.data.unread = vec![[2, 2]];
        }
        info
    }
}

/// A stub `Render` whose information is the engine's report of `info_pdf` with its output
/// intents, inks, color spaces, profiles of objects and fonts each copied to 101, numbered, the
/// first profile used in the page content, annotations and soft masks.
struct Long(Arc<Stub>);

impl Render for Long {
    fn plates(&self, document: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        self.0.plates(document, request)
    }

    fn composite(
        &self,
        document: &Document,
        tile: &Tile,
        shown: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        self.0.composite(document, tile, shown)
    }

    fn tints(&self, document: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
        self.0.tints(document, equivalent)
    }

    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
        self.0.from_lab(lab)
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        self.0.to_lab(color)
    }

    fn size(&self, document: &Document, page: usize) -> Result<[f64; 2], DrawError> {
        self.0.size(document, page)
    }

    fn raster(&self, document: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        self.0.raster(document, page, ppi)
    }

    fn info(&self, document: &Document, cancel: &Cancel) -> ifpdf_view_document::FileInfo {
        use ifpdf_view_document::info::Context;
        let mut info = document.info(cancel);
        let report = info.report.as_mut().expect("the report stands");
        let data = &mut report.data;
        let intent = data.output_intents[0].clone();
        data.output_intents = (0..101)
            .map(|i| ifpdf_view_document::info::IntentData {
                condition_identifier: Some(format!("Intent {i}")),
                ..intent.clone()
            })
            .collect();
        let ink = (info.document_inks.iter())
            .find(|ink| ink.declared)
            .expect("an ink")
            .clone();
        info.document_inks = (0..101)
            .map(|i| {
                let mut ink = ink.clone();
                ink.name = format!("Ink {i}");
                ink.kind = ifpdf_view_document::InkKind::Spot;
                ink
            })
            .collect();
        let ink = data.inks[0].clone();
        data.inks = (0..101)
            .map(|i| ifpdf_view_document::info::InkData {
                name: format!("Ink {i}"),
                order: i,
                ..ink.clone()
            })
            .collect();
        let space = data.color_spaces[0].clone();
        data.color_spaces = (0..101)
            .map(|i| ifpdf_view_document::info::ColorSpaceData {
                family: format!("Space{i}"),
                ..space.clone()
            })
            .collect();
        let used = data.profiles[0].clone();
        data.profiles = (0..101)
            .map(|i| ifpdf_view_document::info::ProfileUseData {
                profile: ifpdf_view_document::info::ProfileData {
                    description: Some(format!("Profile {i}")),
                    ..used.profile.clone()
                },
                contexts: if i == 0 {
                    vec![Context::Page, Context::Annotation, Context::Smask]
                } else {
                    used.contexts.clone()
                },
                ..used.clone()
            })
            .collect();
        let font = data.fonts[0].clone();
        data.fonts = (0..101)
            .map(|i| ifpdf_view_document::info::FontData {
                name: Some(format!("Font{i}")),
                ..font.clone()
            })
            .collect();
        info
    }
}

/// the Fonts drawer on `info_pdf()`'s font, not embedded, with two
/// embedded ones listed before it, a subset and a whole one, each with the first's substitute:
/// the sum; the font not embedded first, its name and its embedding warned, the font shown in
/// its place; the embedded ones after it in the information's order, with no font shown.
#[test]
fn the_fonts_drawer() {
    let folder = Folder::new("166-t-f1");
    let stub = Stub::new(A4, false);
    let render = Arc::new(inks::Edited {
        stub: stub.clone(),
        edit: Box::new(|file| {
            let fonts = &mut file.report.as_mut().expect("the report").data.fonts;
            let mut subset = fonts[0].clone();
            subset.name = Some("ABCDEF+Subset".to_string());
            (subset.embedded, subset.subset) = (true, true);
            let mut whole = fonts[0].clone();
            whole.name = Some("Whole".to_string());
            (whole.embedded, whole.subset) = (true, false);
            fonts.insert(0, whole);
            fonts.insert(0, subset);
        }),
    });
    let mut bench = Bench::new(render, 2);
    let one = bench.window;
    bench.session.set_area(one, 800.0, 600.0, 1.0);
    bench.open(&folder.file("info.pdf", &ifpdf_view_document::testing::info_pdf()));
    bench.session.settle(&bench.jobs);
    let lines = bench.panel(one, crate::FONTS);
    assert_eq!(lines[0], "3 fonts, 1 not embedded", "{lines:#?}");
    let heads: Vec<&String> = (lines.iter())
        .filter(|line| line.starts_with("# "))
        .collect();
    assert_eq!(heads.len(), 3, "{lines:#?}");
    assert!(heads[0].starts_with("# ! "), "{lines:#?}");
    assert_eq!(heads[1..], ["# Subset", "# Whole"], "{lines:#?}");
    let missing = block(&lines, heads[0].trim_start_matches("# "));
    assert!(
        missing.contains(&"Embedded: ! no".to_string()),
        "{missing:#?}"
    );
    assert!(
        missing.iter().any(|line| line.starts_with("Shown with: ")),
        "{missing:#?}"
    );
    for (name, embedded) in [("Subset", "subset"), ("Whole", "full")] {
        let facts = block(&lines, name);
        assert!(
            facts.contains(&format!("Embedded: {embedded}")),
            "{facts:#?}"
        );
        assert!(
            facts.iter().all(|line| !line.starts_with("Shown with")),
            "{facts:#?}"
        );
    }
}

/// Document's lists and Fonts' blocks in `window`: each list's count of items and the settings
/// of the button after them, bound to `view.info.whole` and saying "… and 51 more" (`Long`'s 101
/// lists, 50 shown).
fn lists(bench: &Bench, window: WindowId) -> Vec<(usize, Option<Value>)> {
    let texts = bench.registrar.text_tables();
    let content = |id: &str| {
        let panel = bench.registrar.find_panel(id).expect("registered");
        panel.content(&crate::PanelView::new(&bench.session, window).of(id))
    };
    let button = |content: &crate::Content| match content {
        crate::Content::Button { label, run, .. } => {
            assert_eq!(run.id, crate::INFO_WHOLE.as_str());
            let said = crate::panels::lines(texts, &crate::Content::Label(label.clone()));
            assert_eq!(said, ["… and 51 more"]);
            Some(run.settings.clone())
        }
        _ => None,
    };
    let mut out = Vec::new();
    let crate::Content::List(rows) = content(crate::DOCUMENT) else {
        panic!("Document is a list");
    };
    // Its entries stand each as a list, those of one heading in a row.
    let entry = |row: &crate::Content| matches!(row, crate::Content::List(_));
    for run in rows.chunk_by(|a, b| entry(a) && !matches!(b, crate::Content::Note(_))) {
        let entries = run.iter().filter(|row| entry(row)).count();
        if entries > 0 {
            out.push((entries, run.last().and_then(button)));
        }
    }
    let crate::Content::List(rows) = content(crate::FONTS) else {
        panic!("Fonts is a list");
    };
    let blocks = (rows.iter())
        .filter(|row| matches!(row, crate::Content::Facts { .. }))
        .count();
    out.push((blocks, rows.iter().find_map(button)));
    out
}

/// Document's three lists and Fonts' blocks
/// hold 50 of `Long`'s 101, then a button "… and 51 more" that shows that list whole in that
/// window; a second window and another document in the first stay capped; a profile's contexts
/// other than the page stand in its gray line; Ink Details is never capped. The simulation
/// profile under its heading is a list too, of one entry.
#[test]
fn long_lists_are_capped() {
    let folder = Folder::new("t-s3-info");
    let path = folder.file("info.pdf", &ifpdf_view_document::testing::info_pdf());
    let stub = Arc::new(Long(Stub::new(A4, false)));
    let mut bench = Bench::new(stub, 2);
    bench
        .registrar
        .give_points(&mut bench.session)
        .expect("View's points hold");
    let one = bench.window;
    bench.session.set_area(one, 800.0, 600.0, 1.0);
    bench.open(&path);
    bench.session.settle(&bench.jobs);
    let document = bench.document(one).0;
    assert!(
        holds(
            &document,
            &[
                "  Profile 0",
                "page 1 · CMYK output · ICC 2.4.0 · annotations · soft masks"
            ]
        ),
        "{document:#?}"
    );
    let capped = |list: &str| (50, Some(json!({ "list": list, "whole": true })));
    let mut all = ["intents", "spaces", "profiles", "fonts"]
        .map(capped)
        .to_vec();
    all.insert(1, (1, None));
    assert_eq!(lists(&bench, one), all);
    let spaces = lists(&bench, one)[2].1.clone().expect("the button");
    bench.run(crate::INFO_WHOLE.as_str(), spaces.clone());
    let mut whole = all.clone();
    whole[2] = (101, None);
    assert_eq!(lists(&bench, one), whole);
    bench.run(crate::INFO_WHOLE.as_str(), spaces);
    assert_eq!(lists(&bench, one), whole, "a second click changes nothing");
    let two = bench.session.open_window();
    bench.session.set_area(two, 800.0, 600.0, 1.0);
    bench.run_in(two, "file.open", json!({ "path": path.to_str().unwrap() }));
    bench.session.settle(&bench.jobs);
    assert_eq!(lists(&bench, two), all, "another window");
    let other = folder.file("other.pdf", &ifpdf_view_document::testing::info_pdf());
    bench.open(&other);
    bench.session.settle(&bench.jobs);
    assert_eq!(bench.view().document_name(), Some("other.pdf"));
    assert_eq!(lists(&bench, one), all, "another document");
    // Ink Details: a block for each ink of the view's list.
    let panel = (bench.registrar.find_panel(crate::INK_DETAILS)).expect("registered");
    let content = panel.content(&crate::PanelView::new(&bench.session, one).of(crate::INK_DETAILS));
    let crate::Content::List(rows) = content else {
        panic!("Ink Details is a list");
    };
    let swatches = (rows.iter())
        .filter(|row| {
            matches!(
                row,
                crate::Content::Facts {
                    lead: crate::Lead::Swatch(_),
                    ..
                }
            )
        })
        .count();
    let listed = bench.view().inks().list().len();
    assert!(listed > crate::TREE_CAP, "{listed}");
    assert_eq!(swatches, listed);
}

#[path = "break_tests.rs"]
mod breaks;
#[path = "comment_pass_tests.rs"]
mod comment_pass;

#[path = "cache_tests.rs"]
mod cache;

#[path = "changed_tests.rs"]
mod changed;
#[path = "curve_tests.rs"]
mod curve;
#[path = "flexo_tests.rs"]
mod flexo;

/// `remarks.list` says whether the information behind View's own
/// warnings is read. Defects: "no remarks" said too early, or of a file that was not read.
#[test]
fn a_list_of_remarks_says_whether_the_file_was_read() {
    let folder = Folder::new("remarks-unread");
    let path = folder.file("unread.pdf", &ifpdf_view_document::testing::info_pdf());
    let flags = |bench: &mut Bench| {
        let list = bench.try_run("remarks.list", json!({})).expect("a list");
        (list["known"].as_bool(), list["failed"].as_bool())
    };
    let opened = |edit: fn(&mut ifpdf_view_document::FileInfo)| {
        let stub = Stub::inks();
        let render = Arc::new(inks::Edited {
            stub: stub.clone(),
            edit: Box::new(edit),
        });
        let mut bench = Bench::new(render, 2);
        bench.open(&path);
        bench.drain(&stub);
        bench
    };
    let mut bench = opened(|_| ());
    assert_eq!(flags(&mut bench), (Some(true), Some(false)));
    let id = bench.view().document().expect("the document");
    bench.session.info.insert(id, InfoState::Reading);
    assert_eq!(flags(&mut bench), (Some(false), Some(false)));

    let failed = (Some(false), Some(true));
    assert_eq!(flags(&mut opened(|_| panic!("a failed gathering"))), failed);
    let mut refused = opened(|info| {
        info.report = Err(ifpdf_view_document::Refused {
            code: "pdf.malformed".to_string(),
            message: "a refused report".to_string(),
        });
    });
    assert_eq!(flags(&mut refused), failed);
}

#[path = "ink_tests.rs"]
mod inks;
#[path = "linked_ink_tests.rs"]
mod linked_inks;
#[path = "profiles_tests.rs"]
mod profiles;
#[path = "simulation_tests.rs"]
mod simulation;

#[path = "layer_tests.rs"]
mod layers;

#[path = "gauge_tests.rs"]
mod gauge;

#[path = "meter_tests.rs"]
mod meter;

#[path = "mode_tests.rs"]
mod modes;

#[path = "misregistration_tests.rs"]
mod misregistration;

#[path = "overlap_tests.rs"]
mod overlaps;

#[path = "navigator_tests.rs"]
mod navigator;

/// the place an extension's command shows.
#[path = "brought_tests.rs"]
mod brought;
#[path = "place_tests.rs"]
mod places;

#[path = "area_tests.rs"]
mod area;
#[path = "askew_tests.rs"]
mod askew;
#[path = "repeat_tests.rs"]
mod repeat;

#[path = "over_tests.rs"]
mod over;

#[path = "rough_tests.rs"]
mod rough;
#[path = "stand_tests.rs"]
mod stands;
#[path = "tape_tests.rs"]
mod tape;



mod magnifier {
    use serde_json::{Value, json};

    use super::{A4, Bench, Folder, Stub, close, pdf};
    use crate::extension::{
        Button, Invocation, KeyEvent, Mark, Overlay, PointerEvent, PointerKind, Reply, Shape,
        Space, Style, SurfacePoint, Tool, ToolContext, ToolView,
    };
    use crate::keys::{Key, Mods};
    use crate::view::{MAX_LEVEL, Zoom};
    use crate::viewing::{MAGNIFIER, ZOOM_RECT, ZOOM_SET};

    fn fit_bench(name: &str, display: f64) -> (Bench, Folder) {
        let folder = Folder::new(name);
        let path = folder.file("a4.pdf", &pdf(&[[595, 842]]));
        let stub = Stub::new(A4, false);
        let mut bench = Bench::new(stub.clone(), 2);
        bench.session.set_area(bench.window, 800.0, 600.0, display);
        bench.open(&path);
        bench.drain(&stub);
        bench.run("view.zoom.fit", json!({}));
        (bench, folder)
    }

    fn rect(left: f64, top: f64, right: f64, bottom: f64) -> Value {
        json!({ "left": left, "top": top, "right": right, "bottom": bottom })
    }

    /// The page point under `from` before, the scale before; runs the rectangle; checks the
    /// scale is `factor` times the old one (the level's limit aside, `level` given), its ppi
    /// rounded down to a whole one, and the point is under the area's center.
    fn check_zoom(bench: &mut Bench, r: [f64; 4], factor: f64, level: Option<f64>) {
        let view = bench.view();
        let (old, display) = (view.scale(), view.level() / view.scale());
        let from = [(r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0];
        let point = view.page_point(from).expect("a page point");
        bench.run(ZOOM_RECT.as_str(), rect(r[0], r[1], r[2], r[3]));
        let view = bench.view();
        let asked = 72.0 * level.unwrap_or(old * factor * display);
        let scale = (asked + 1e-6).floor() / 72.0 / display;
        assert!(
            close(view.scale(), scale),
            "{} against {scale}",
            view.scale()
        );
        assert!(
            matches!(view.zoom(), Zoom::Near(aim) if close(aim, scale)),
            "the next step goes on from there: {:?}",
            view.zoom()
        );
        let center = view.page_point([400.0, 300.0]).expect("a page point");
        for axis in 0..2 {
            assert!(
                (center[axis] - point[axis]).abs() < 1e-9,
                "{r:?}: {center:?} against {point:?}"
            );
        }
    }

    /// `view.zoom.rect`.
    #[test]
    fn zoom_to_a_rectangle() {
        let mut bench = Bench::new(Stub::new(A4, false), 1);
        bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
        let shown = |bench: &Bench| (bench.view().scale(), bench.view().origin());
        let before = shown(&bench);
        bench.run(ZOOM_RECT.as_str(), rect(250.0, 100.0, 450.0, 200.0));
        assert_eq!(shown(&bench), before, "no document: nothing changes");

        let (mut bench, _folder) = fit_bench("t-z1", 1.0);
        let factor = (800.0_f64 / 200.0).min(600.0 / 100.0);
        check_zoom(&mut bench, [250.0, 100.0, 450.0, 200.0], factor, None);

        // 214.74 ppi: rounded to the nearest, the window's edge would cut the rectangle.
        let (mut bench, _folder) = fit_bench("t-z1-down", 1.0);
        let factor = (800.0_f64 / 190.0).min(600.0 / 100.0);
        check_zoom(&mut bench, [305.0, 100.0, 495.0, 200.0], factor, None);
        assert_eq!(bench.view().ppi(), 214);

        let (mut bench, _folder) = fit_bench("t-z1-flat", 1.0);
        check_zoom(
            &mut bench,
            [250.0, 100.0, 450.0, 100.0],
            800.0 / 200.0,
            None,
        );

        let (mut bench, _folder) = fit_bench("t-z1-scale-2", 2.0);
        let factor = (800.0_f64 / 2.0).min(600.0 / 1.0);
        check_zoom(
            &mut bench,
            [399.0, 300.0, 401.0, 301.0],
            factor,
            Some(MAX_LEVEL),
        );
        assert_eq!(bench.view().level(), MAX_LEVEL, "the level exactly 64");

        for bad in [
            rect(450.0, 100.0, 250.0, 200.0),
            json!({ "left": f64::NAN, "top": 100.0, "right": 450.0, "bottom": 200.0 }),
            rect(250.0, 100.0, 250.0, 100.0),
        ] {
            let error = bench
                .try_run(ZOOM_RECT.as_str(), bad.clone())
                .expect_err("refused");
            assert_eq!(error.code, "command.settings", "{bad}");
        }
    }

    fn event(kind: PointerKind, button: Option<Button>, [x, y]: [f64; 2]) -> PointerEvent {
        PointerEvent {
            kind,
            button,
            mods: Mods::NONE,
            surface: SurfacePoint { x, y },
            page: None,
        }
    }

    fn send(bench: &Bench, tool: &mut dyn Tool, e: PointerEvent) -> Reply {
        tool.pointer(&mut ToolContext::new(&bench.session, bench.window), &e)
    }

    fn down(b: &Bench, t: &mut dyn Tool, button: Button, at: [f64; 2]) -> Reply {
        send(b, t, event(PointerKind::Down, Some(button), at))
    }

    fn up(b: &Bench, t: &mut dyn Tool, button: Button, at: [f64; 2]) -> Reply {
        send(b, t, event(PointerKind::Up, Some(button), at))
    }

    fn moved(b: &Bench, t: &mut dyn Tool, at: [f64; 2]) -> Reply {
        send(b, t, event(PointerKind::Move, None, at))
    }

    fn overlay(bench: &Bench, tool: &dyn Tool) -> Vec<Mark> {
        let mut out = Overlay::default();
        tool.overlay(&ToolView::new(&bench.session, bench.window), &mut out);
        out.marks
    }

    fn run(id: &str, settings: Value) -> Reply {
        Reply::Run(Invocation {
            id: id.to_string(),
            settings,
        })
    }

    fn zoom_set(factor: f64, [x, y]: [f64; 2]) -> Reply {
        run(
            ZOOM_SET.as_str(),
            json!({ "factor": factor, "at": { "x": x, "y": y } }),
        )
    }

    /// A left drag from `from` to `to`, released there.
    fn drag(b: &Bench, t: &mut dyn Tool, from: [f64; 2], to: [f64; 2]) -> Reply {
        down(b, t, Button::Primary, from);
        moved(b, t, to);
        up(b, t, Button::Primary, to)
    }

    /// the Magnifier's events.
    #[test]
    fn the_magnifiers_events() {
        let (bench, _folder) = fit_bench("t-z2", 1.0);
        let b = &bench;
        let mut tool = bench.registrar.make_tool(MAGNIFIER).expect("the Magnifier");
        let t = tool.as_mut();
        let (left, right) = (Button::Primary, Button::Secondary);

        assert_eq!(down(b, t, left, [100.0, 100.0]), Reply::Handled);
        moved(b, t, [200.0, 180.0]);
        moved(b, t, [300.0, 250.0]);
        let mark = Mark {
            space: Space::Surface,
            shape: Shape::Rectangle {
                left: 100.0,
                bottom: 250.0,
                right: 300.0,
                top: 100.0,
            },
            style: Style::Selection,
        };
        assert_eq!(overlay(b, t), [mark], "the rectangle during the drag");
        let zoom = run(ZOOM_RECT.as_str(), rect(100.0, 100.0, 300.0, 250.0));
        assert_eq!(up(b, t, left, [300.0, 250.0]), zoom);
        assert_eq!(overlay(b, t), [], "after the release");
        assert_eq!(drag(b, t, [300.0, 250.0], [100.0, 100.0]), zoom, "reversed");
        assert_eq!(
            drag(b, t, [100.0, 100.0], [900.0, -50.0]),
            run(ZOOM_RECT.as_str(), rect(100.0, 0.0, 800.0, 100.0)),
            "clamped to the area"
        );

        let press = [100.0, 100.0];
        down(b, t, left, press);
        assert_eq!(overlay(b, t), [], "a click draws nothing");
        // A hand that slips in a click is still a click.
        moved(b, t, [109.0, 91.0]);
        assert_eq!(overlay(b, t), [], "nor does one that slips");
        assert_eq!(up(b, t, left, [109.0, 91.0]), zoom_set(2.0, press));
        let past = run(ZOOM_RECT.as_str(), rect(100.0, 100.0, 111.0, 100.0));
        assert_eq!(drag(b, t, press, [111.0, 100.0]), past, "past a click");
        down(b, t, right, press);
        assert_eq!(up(b, t, right, [109.0, 91.0]), zoom_set(0.5, press));
        down(b, t, right, press);
        moved(b, t, [200.0, 100.0]);
        assert_eq!(overlay(b, t), [], "a right drag draws nothing");
        assert_eq!(up(b, t, right, [200.0, 100.0]), zoom_set(0.5, press));

        let escape = KeyEvent {
            key: Key::Escape,
            mods: Mods::NONE,
            text: String::new(),
        };
        let key = |t: &mut dyn Tool| t.key(&mut ToolContext::new(&b.session, b.window), &escape);
        down(b, t, left, press);
        moved(b, t, [200.0, 200.0]);
        assert_eq!(key(t), Reply::Handled, "Escape drops the drag");
        assert_eq!(overlay(b, t), []);
        assert_eq!(up(b, t, left, [200.0, 200.0]), Reply::Ignored);
        assert_eq!(key(t), Reply::Ignored, "Escape with no press");
        down(b, t, left, press);
        moved(b, t, [200.0, 200.0]);
        send(b, t, event(PointerKind::Leave, None, [200.0, 200.0]));
        assert_eq!(overlay(b, t), [], "Leave drops the drag");
        assert_eq!(up(b, t, left, [200.0, 200.0]), Reply::Ignored);

        down(b, t, right, press);
        assert_eq!(down(b, t, left, [150.0, 150.0]), Reply::Ignored);
        assert_eq!(up(b, t, left, [150.0, 150.0]), Reply::Ignored);
        assert_eq!(up(b, t, right, press), zoom_set(0.5, press));

        let wheel = event(
            PointerKind::Wheel {
                dx: 0.0,
                dy: 30.0,
                lines: true,
            },
            None,
            press,
        );
        let expected = crate::viewing::wheel(&ToolContext::new(&b.session, b.window), &wheel);
        assert_ne!(expected, Reply::Ignored);
        assert_eq!(send(b, t, wheel), expected, "the Hand's wheel");
    }

    /// Pages turns a page seen whole in height by whole notches, held to the first and
    /// the last, and pans a taller one as Up and Down does. Shift, at first Pages, stands for it.
    #[test]
    fn the_wheel_turns_pages() {
        let paged = |name: &str, size: [f64; 2]| {
            let folder = Folder::new(name);
            let path = folder.file("pages.pdf", &pdf(&[[595, 842]; 5]));
            let stub = Stub::new(size, false);
            let mut bench = Bench::new(stub.clone(), 2);
            bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
            bench.open(&path);
            bench.drain(&stub);
            (bench, folder, stub)
        };
        // Lines turned with Shift, toward the user negative, under one system's rule, `mac`
        // macOS's; what the tool asked, done.
        let turn_on = |bench: &mut Bench, lines: f64, mac: bool| {
            let dy = lines * crate::WHEEL_NOTCH;
            let kind = PointerKind::Wheel {
                dx: 0.0,
                dy,
                lines: true,
            };
            let mut e = event(kind, None, [400.0, 300.0]);
            e.mods = Mods::SHIFT;
            let cx = ToolContext::new(&bench.session, bench.window);
            let reply = crate::viewing::wheel_on(&cx, &e, mac);
            if let Reply::Run(run) = &reply {
                bench.run(&run.id, run.settings.clone());
            }
            reply
        };
        // Windows and Linux, where a notch is a line.
        let turn = |bench: &mut Bench, notches: f64| turn_on(bench, notches, false);
        let page = |bench: &Bench| bench.view().page();
        // A third of a notch as Windows hands it over: 40 of `WHEEL_DELTA`'s 120, in an `f32`.
        let third = f64::from(1.0f32 / 3.0);

        // A page that fits.
        let (mut bench, folder, stub) = paged("wheel-pages", A4);
        bench.run("view.zoom.fit", json!({}));
        assert_eq!(turn(&mut bench, 1.0), Reply::Handled, "the first page");
        assert_eq!(page(&bench), 1);
        turn(&mut bench, -1.0);
        assert_eq!(page(&bench), 2, "toward the user, the next");
        assert_eq!(bench.view().zoom(), Zoom::Fit, "the mode kept");
        assert_eq!(bench.view().moves(), [false; 2], "fit after the turn");
        turn(&mut bench, 1.0);
        assert_eq!(page(&bench), 1, "away, the previous");
        turn(&mut bench, -3.0);
        assert_eq!(page(&bench), 4, "three notches at once");
        turn(&mut bench, -10.0);
        assert_eq!(page(&bench), 5, "held to the last");
        assert_eq!(turn(&mut bench, -1.0), Reply::Handled, "the last page");
        turn(&mut bench, 10.0);
        assert_eq!(page(&bench), 1, "held to the first");
        for now in [1, 1, 2] {
            turn(&mut bench, -third);
            assert_eq!(page(&bench), now, "thirds of a notch");
        }
        turn(&mut bench, -third);
        turn(&mut bench, -third);
        for now in [2, 2, 1] {
            turn(&mut bench, third);
            assert_eq!(page(&bench), now, "a turn back drops the two thirds");
        }

        // The two thirds are dropped by a page gone to another way, and are one window's.
        turn(&mut bench, -third);
        turn(&mut bench, -third);
        bench.run("view.page.next", json!({}));
        bench.run("view.page.previous", json!({}));
        turn(&mut bench, -third);
        assert_eq!(page(&bench), 1, "the page gone and back");
        turn(&mut bench, -third);
        let first = bench.window;
        bench.window = bench.session.open_window();
        bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
        bench.open(&folder.file("other.pdf", &pdf(&[[595, 842]; 5])));
        bench.drain(&stub);
        turn(&mut bench, -third);
        assert_eq!(page(&bench), 1, "another window");
        bench.window = first;

        // macOS: an event is a notch, whatever its acceleration made of it.
        for (lines, now) in [(-0.1, 2), (-3.5, 3), (0.1, 2), (3.5, 1)] {
            turn_on(&mut bench, lines, true);
            assert_eq!(page(&bench), now, "macOS, {lines} of a line");
        }

        // A page taller than the area: it moves, and at the limit stays.
        bench.run("view.zoom.set", json!({ "scale": 1.0 }));
        assert!(bench.view().moves()[1]);
        let pan = run("view.pan", json!({ "dx": 0.0, "dy": -40.0 }));
        assert_eq!(turn(&mut bench, -1.0), pan);
        turn(&mut bench, -100.0);
        let limit = bench.view().origin();
        turn(&mut bench, -1.0);
        assert_eq!((page(&bench), bench.view().origin()), (1, limit));

        // A page wider than the area and seen whole in height turns.
        let (mut bench, _folder, _) = paged("wheel-wide-pages", [2000.0, 300.0]);
        bench.run("view.zoom.set", json!({ "scale": 1.0 }));
        assert_eq!(bench.view().moves(), [true, false]);
        turn(&mut bench, -1.0);
        assert_eq!(page(&bench), 2);
    }

    /// the wheel's rows by what is held, a turn and a tilt, Shift's turn the
    /// larger delta on the three systems, a trackpad as before whatever the rows say, a notch an
    /// event for Zoom on macOS alone, and the rows shown as chosen in Settings.
    #[test]
    fn the_wheel_rows() {
        use crate::session::settings::{SettingsTab, WheelDoes, WheelHeld};
        use crate::{Content, Text, TextKey};

        let (mut bench, _folder) = fit_bench("t-r3", 1.0);
        bench.run("view.zoom.set", json!({ "scale": 1.0 }));
        assert_eq!(bench.view().scale(), 1.0);
        let at = [400.0, 300.0];
        let wheel_on = |bench: &Bench, mods: Mods, [dx, dy]: [f64; 2], lines: bool, mac: bool| {
            let mut e = event(PointerKind::Wheel { dx, dy, lines }, None, at);
            e.mods = mods;
            crate::viewing::wheel_on(&ToolContext::new(&bench.session, bench.window), &e, mac)
        };
        // Windows and Linux, where a notch is a line.
        let wheel = |bench: &Bench, mods: Mods, dx: f64, dy: f64, lines: bool| {
            wheel_on(bench, mods, [dx, dy], lines, false)
        };
        let pan = |dx: f64, dy: f64| run("view.pan", json!({ "dx": dx, "dy": dy }));
        let zoom = |power: f64| zoom_set(1.005f64.powf(power), at);
        let (none, shift, primary) = (Mods::NONE, Mods::SHIFT, Mods::PRIMARY);
        let both = Mods::PRIMARY.with(Mods::SHIFT);
        let set = |bench: &mut Bench, held: &str, does: &str| {
            bench.run("app.wheel", json!({ "held": held, "does": does }));
        };

        // The first values: zoom, with Shift pages, which on this page, taller than the
        // area, is a pan.
        assert_eq!(wheel(&bench, none, 0.0, -120.0, true), zoom(-120.0));
        assert_eq!(
            wheel(&bench, none, 40.0, 0.0, true),
            Reply::Ignored,
            "a tilt does not zoom"
        );
        for (dx, dy) in [(0.0, -120.0), (-120.0, 0.0), (30.0, -120.0)] {
            let got = wheel(&bench, shift, dx, dy, true);
            assert_eq!(got, pan(0.0, -120.0), "Shift with ({dx}, {dy})");
        }
        assert_eq!(wheel(&bench, primary, 0.0, 120.0, true), zoom(120.0));
        assert_eq!(
            wheel(&bench, primary, 40.0, 0.0, true),
            Reply::Ignored,
            "a tilt does not zoom"
        );
        for (dx, dy) in [(0.0, 120.0), (120.0, 0.0)] {
            let got = wheel(&bench, both, dx, dy, true);
            assert_eq!(got, zoom(120.0), "Primary and Shift with ({dx}, {dy})");
        }

        // macOS: a line's event zooms by one notch, whatever its acceleration made of it and
        // whatever is held; a scroll in pixels and a pan keep the system's amounts.
        let notch = crate::WHEEL_NOTCH;
        for lines in [0.1, 3.5] {
            let turn = lines * notch;
            for (held, dx, dy) in [(none, 0.0, turn), (primary, 0.0, turn), (both, turn, 0.0)] {
                let toward = wheel_on(&bench, held, [-dx, -dy], true, true);
                assert_eq!(toward, zoom(-notch), "{lines} of a line");
                let away = wheel_on(&bench, held, [dx, dy], true, true);
                assert_eq!(away, zoom(notch), "{lines} of a line");
            }
            let shifted = wheel_on(&bench, shift, [0.0, turn], true, true);
            assert_eq!(shifted, pan(0.0, turn), "a page taller than the area");
        }
        let pixels = wheel_on(&bench, primary, [0.0, 4.0], false, true);
        assert_eq!(pixels, zoom(4.0), "a trackpad");
        let tilt = wheel_on(&bench, none, [4.0, 0.0], true, true);
        assert_eq!(tilt, Reply::Ignored, "a tilt does not zoom");

        // A trackpad, all three rows at Pages.
        for held in ["none", "shift", "primary"] {
            set(&mut bench, held, "pages");
        }
        assert_eq!(wheel(&bench, none, 10.0, -20.0, false), pan(10.0, -20.0));
        assert_eq!(wheel(&bench, shift, 10.0, -20.0, false), pan(10.0, -20.0));
        assert_eq!(wheel(&bench, primary, 10.0, 20.0, false), zoom(10.0));

        set(&mut bench, "none", "zoom");
        set(&mut bench, "shift", "up-down");
        assert_eq!(wheel(&bench, shift, -120.0, 0.0, true), pan(0.0, -120.0));
        set(&mut bench, "primary", "left-right");
        assert_eq!(wheel(&bench, primary, 0.0, 120.0, true), pan(120.0, 0.0));

        let runs_wheel = |content: &Content| format!("{content:?}").contains("app.wheel");
        let view = bench.session.settings_content(SettingsTab::View, None);
        assert!(!runs_wheel(&view), "the rows stand on Controls alone");
        let content = bench.session.settings_content(SettingsTab::Controls, None);
        let Content::List(rows) = content else {
            panic!("{content:?}");
        };
        let wheel_rows: Vec<_> = rows
            .iter()
            .filter_map(|row| match row {
                Content::Setting { control, .. } => match control.as_ref() {
                    Content::Choice {
                        options, chosen, ..
                    } if options
                        .first()
                        .is_some_and(|(_, run)| run.id == "app.wheel") =>
                    {
                        Some((options.clone(), *chosen))
                    }
                    _ => None,
                },
                _ => None,
            })
            .collect();
        let chosen: Vec<_> = wheel_rows.iter().map(|(_, chosen)| *chosen).collect();
        assert_eq!(chosen, [Some(2), Some(0), Some(1)]);
        for ((options, _), held) in wheel_rows.iter().zip(["none", "shift", "primary"]) {
            let runs: Vec<_> = options
                .iter()
                .map(|(_, run)| run.settings.clone())
                .collect();
            let mut choices = vec!["up-down", "left-right", "zoom", "pages"];
            if held != "none" {
                choices.push("off");
            }
            let words: Vec<_> = choices
                .iter()
                .map(|does| json!({ "held": held, "does": does }))
                .collect();
            assert_eq!(runs, words, "{held}");
            let texts: Vec<_> = options.iter().map(|(text, _)| text.clone()).collect();
            let keys: Vec<_> = choices
                .iter()
                .map(|does| Text::Key(TextKey::message(format!("settings-wheel-{does}"))))
                .collect();
            assert_eq!(texts, keys);
        }

        // Off with Shift, with Primary, with both, which the third row decides. A turn and
        // a tilt are taken and nothing runs; a trackpad as before.
        let turns = [(0.0, -120.0), (-120.0, 0.0), (40.0, 0.0), (30.0, 120.0)];
        let taken = |bench: &Bench, held: Mods| {
            for (dx, dy) in turns {
                let got = wheel(bench, held, dx, dy, true);
                assert_eq!(got, Reply::Handled, "{held:?} ({dx}, {dy})");
            }
        };
        set(&mut bench, "shift", "off");
        set(&mut bench, "primary", "zoom");
        taken(&bench, shift);
        assert_eq!(wheel(&bench, both, 0.0, 120.0, true), zoom(120.0));
        assert_eq!(wheel(&bench, none, 0.0, -120.0, true), zoom(-120.0));
        assert_eq!(wheel(&bench, shift, 10.0, -20.0, false), pan(10.0, -20.0));
        set(&mut bench, "shift", "up-down");
        set(&mut bench, "primary", "off");
        taken(&bench, primary);
        taken(&bench, both);
        assert_eq!(wheel(&bench, shift, 0.0, -120.0, true), pan(0.0, -120.0));
        assert_eq!(wheel(&bench, primary, 10.0, 20.0, false), zoom(10.0));

        // The wheel alone has no Off: refused, the row kept.
        let refused = bench.try_run("app.wheel", json!({ "held": "none", "does": "off" }));
        assert_eq!(refused.expect_err("refused").code, "command.settings");
        assert_eq!(bench.session.wheel_does(WheelHeld::None), WheelDoes::Zoom);
    }
}



fn tiles_bench(name: &str, pages: &[[u32; 2]]) -> (Bench, Arc<Stub>, Folder) {
    tiles_bench_at(name, pages, None)
}

/// [`tiles_bench`] with the window's mode set before the opening (`view.smoothing.set`): the
/// tests that need four samples a pixel say so (`Some("4x4")`), the default is 2 × 2.
fn tiles_bench_at(
    name: &str,
    pages: &[[u32; 2]],
    mode: Option<&str>,
) -> (Bench, Arc<Stub>, Folder) {
    let folder = Folder::new(name);
    let path = folder.file("a.pdf", &pdf(pages));
    let stub = Stub::new(A4, true);
    let mut bench = Bench::new(stub.clone(), 2);
    if let Some(mode) = mode {
        bench.run("view.smoothing.set", json!({ "mode": mode }));
    }
    let w = bench.window;
    bench.session.set_area(w, 800.0, 600.0, 1.0);
    bench.open(&path);
    bench.poll_until(|s| s.view(w).and_then(|v| v.document()).is_some());
    bench.drain(&stub);
    bench.session.set_call_rule(crate::CallRule::Tiles);
    (bench, stub, folder)
}

/// The tile pictures at `ppi` in a window's stack.
fn tile_pictures(session: &Session, window: WindowId, ppi: u32) -> Vec<Arc<ViewImage>> {
    session
        .pictures(window)
        .into_iter()
        .filter(|p| {
            p.ppi == ppi
                && p.region == tile_region(p.region.x / TILE_SIDE, p.region.y / TILE_SIDE, p.raster)
        })
        .collect()
}

/// The cell's region on the raster.
fn cell_region((column, row): (u32, u32), raster: (u32, u32)) -> Region {
    tile_region(column, row, raster)
}

/// The number of the stub call a picture holds: every pixel the opaque gray of it.
fn number(picture: &ViewImage) -> u8 {
    let first = picture.rgba[0];
    let mut pixels = picture.rgba.chunks(4);
    assert!(
        pixels.all(|pixel| pixel == [first, first, first, u8::MAX]),
        "one call's pixels"
    );
    first
}

/// The stub's raster of an A4 page at `ppi`, page 1 portrait.
fn a4_raster(ppi: u32) -> (u32, u32) {
    let side = |pt: f64| (pt * f64::from(ppi) / 72.0).ceil() as u32;
    (side(A4[0]), side(A4[1]))
}


fn a4_ground() -> u32 {
    let mut ppi = (72.0 * (GROUND_PIXELS as f64 / (A4[0] * A4[1])).sqrt()).floor() as u32;
    loop {
        let (w, h) = a4_raster(ppi);
        if u64::from(w) * u64::from(h) <= GROUND_PIXELS && w.max(h) <= GROUND_SIDE {
            return ppi;
        }
        ppi -= 1;
    }
}

/// Opens every gate of the stub's calls at k = 1 of `ppi` until a call matching `stop` waits;
/// its index.
fn release_until(
    bench: &mut Bench,
    stub: &Stub,
    ppi: Option<u32>,
    stop: impl Fn(&Stub, usize) -> bool,
) -> usize {
    let mut start = crate::hang_tests::start();
    let from = stub.calls();
    let mut index = from.saturating_sub(8);
    loop {
        bench.session.poll(&bench.jobs);
        let calls = stub.calls();
        while index < calls {
            if stop(stub, index) {
                return index;
            }
            if stub.max_k(index) <= 1 && ppi.is_none_or(|ppi| stub.call(index).1 == ppi) {
                stub.open(index);
            }
            index += 1;
        }
        index = calls.saturating_sub(8).max(index.min(calls));
        start.polled(&bench.session, "the call comes");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// a tile shows before its set, center-out, following a pan; a dropped need's
/// call completes nothing; no tile picture across an ink change; a full pass shows its k = 4
/// tiles one by one and the meter reads only held tiles; a pan asks its new cells at k = 1
/// first.
#[test]
fn tiles_show_as_they_come() {
    let (mut bench, stub, _folder) = tiles_bench_at("14-t-p1", &[[595, 842]], Some("4x4"));
    bench.session.set_rough(false);
    let w = bench.window;
    let fit = Arc::clone(bench.view().shown().expect("the fit picture"));
    let first = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    bench.poll_until(|_| stub.calls() == first + 1);
    let need = bench.view().in_flight.clone().expect("the need in flight");
    let (raster, ppi) = (need.field.sheet, need.ppi);
    let cells = tile_cells(need.region, raster).unwrap();
    let columns: HashSet<u32> = cells.iter().map(|c| c.0).collect();
    let rows: HashSet<u32> = cells.iter().map(|c| c.1).collect();
    assert!(
        columns.len() >= 3 && rows.len() >= 3,
        "a need of at least 3 × 3 cells"
    );
    let order = center_out(&cells, need.visible);

    // (order)
    assert_eq!(
        stub.call(first).2,
        cell_region(order[0], raster),
        "center-out first"
    );
    assert_ne!(order[0], cells[0], "not the need's top left cell");

    // (first tile)
    bench.release(&stub, first);
    bench.poll_until(|s| !tile_pictures(s, w, ppi).is_empty());
    let tiles = tile_pictures(&bench.session, w, ppi);
    assert_eq!(tiles.len(), 1, "exactly one tile picture");
    assert_eq!(tiles[0].region, cell_region(order[0], raster));
    assert_eq!(number(&tiles[0]), first as u8 + 1, "the call's bytes");
    assert!(!bench.session.on_screen(w));
    assert!(
        Arc::ptr_eq(bench.view().shown().unwrap(), &fit),
        "the fit image stays"
    );
    bench.poll_until(|_| stub.calls() == first + 2);
    assert_eq!(stub.call(first + 1).2, cell_region(order[1], raster));

    // (re-sort)
    let rest = order[2..].to_vec();
    let before = center_out(&rest, need.visible)[0];
    let mut moved = None;
    for (dx, dy) in [(200.0, 0.0), (-200.0, 0.0), (0.0, 200.0), (0.0, -200.0)] {
        bench.run("view.pan", json!({ "dx": dx, "dy": dy }));
        let visible = bench.view().visible(&Field::page(raster), ppi).unwrap();
        if crate::view::contains(need.region, visible) && center_out(&rest, visible)[0] != before {
            moved = Some(visible);
            break;
        }
        bench.run("view.pan", json!({ "dx": -dx, "dy": -dy }));
    }
    let visible = moved.expect("a pan inside the need that changes the order");
    let after = center_out(&rest, visible)[0];
    assert_ne!(after, before, "the orders differ");
    bench.release(&stub, first + 1);
    bench.poll_until(|_| stub.calls() == first + 3);
    assert_eq!(
        stub.call(first + 2).2,
        cell_region(after, raster),
        "the new order's first"
    );

    // (dropped need)
    bench.run("view.pan", json!({ "dy": -1500.0 }));
    bench.release(&stub, first + 2);
    bench.poll_until(|s| {
        let view = s.view(w).unwrap();
        stub.calls() == first + 4
            && view.composing.is_none()
            && view.held.as_ref().is_some_and(|held| {
                held.tiles
                    .iter()
                    .all(|tile| view.composites.contains_key(&tile.key))
            })
    });
    bench.session.poll(&bench.jobs);
    assert!(
        Arc::ptr_eq(bench.view().shown().unwrap(), &fit),
        "a dropped need's call completes nothing"
    );

    // (ink)
    bench.release(&stub, first + 3);
    bench.poll_until(|s| !tile_pictures(s, w, ppi).is_empty());
    stub.composites_gated.store(true, Ordering::SeqCst);
    bench.run("ink.visible", json!({ "ink": "Cyan", "on": false }));
    bench.session.poll(&bench.jobs);
    assert!(
        tile_pictures(&bench.session, w, ppi).is_empty(),
        "no tile picture of the old inks"
    );
    stub.composites_gated.store(false, Ordering::SeqCst);
    stub.open_composites();

    // (full pass): the rest of the quick pass and the ground, then the full pass's first call.
    let ground = a4_ground();
    let full = release_until(&mut bench, &stub, None, |stub, i| {
        i > first && stub.max_k(i) > 1
    });
    bench.poll_until(|s| {
        let view = s.view(w).unwrap();
        view.shown().is_some_and(|shown| shown.ppi == ppi)
            && view.ground.image.as_ref().is_some_and(|g| g.ppi == ground)
    });
    let quick = Arc::clone(bench.view().shown().unwrap());
    bench.release(&stub, full);
    let full_region = stub.call(full).2;
    bench.poll_until(|s| {
        s.pictures(w)
            .iter()
            .any(|p| p.region == full_region && p.rgba[0] == full as u8 + 1)
    });
    let pictures = tile_pictures(&bench.session, w, ppi);
    let held = bench.view().held.clone().expect("the full pass held");
    let mine: Vec<_> = pictures
        .iter()
        .filter(|p| p.region == full_region)
        .collect();
    assert_eq!(mine.len(), 1, "no quick picture of the k = 4 cell");
    assert_eq!(number(mine[0]), full as u8 + 1);
    for cell in tile_cells(held.need.region, raster).unwrap() {
        let region = cell_region(cell, raster);
        if region == full_region {
            continue;
        }
        let picture = pictures.iter().find(|p| p.region == region);
        let picture = picture.unwrap_or_else(|| panic!("a quick picture of {cell:?}"));
        assert_eq!(stub.max_k(usize::from(number(picture)) - 1), 1, "quick");
    }
    assert_eq!(quick.ppi, ppi);
    assert!(
        !bench
            .session
            .pictures(w)
            .iter()
            .any(|p| Arc::ptr_eq(p, &quick)),
        "the partial covers the quick image"
    );
    let at = |bench: &Bench, region: Region| {
        let per = 72.0 / f64::from(ppi);
        let x = (f64::from(region.x) + f64::from(region.width) / 2.0) * per;
        let y = (f64::from(region.y) + f64::from(region.height) / 2.0) * per;
        bench.view().from_shown([x, y]).expect("on the page")
    };
    let point = at(&bench, full_region);
    assert!(
        matches!(bench.session.meter_at(w, point), crate::Live::Ready(_)),
        "a held cell reads"
    );
    let other = tile_cells(held.need.region, raster)
        .unwrap()
        .into_iter()
        .map(|cell| cell_region(cell, raster))
        .find(|region| *region != full_region)
        .unwrap();
    let point = at(&bench, other);
    assert!(
        matches!(bench.session.meter_at(w, point), crate::Live::Wait),
        "a missing cell waits"
    );
    // A completed need smaller than its raster: its tile pictures, one per cell, over its image,
    // which is not drawn.
    let settled = |bench: &Bench| {
        let held = bench.view().held.as_ref().unwrap();
        let cells = tile_cells(held.need.region, raster).unwrap();
        let tiles = tile_pictures(&bench.session, w, ppi);
        assert_eq!(tiles.len(), cells.len(), "a tile picture per cell");
        let shown = bench.view().shown().unwrap();
        assert!(
            !bench
                .session
                .pictures(w)
                .iter()
                .any(|p| Arc::ptr_eq(p, shown)),
            "the shown image under them"
        );
    };

    // (light pan)
    bench.drain(&stub);
    settled(&bench);
    assert!(bench.session.on_screen(w));
    let old = bench.view().held.clone().unwrap();
    let old_cells: HashSet<(u32, u32)> = tile_cells(old.need.region, raster)
        .unwrap()
        .into_iter()
        .collect();
    let calls = stub.calls();
    bench.run("view.pan", json!({ "dx": 800.0 }));
    bench.poll_until(|_| stub.calls() == calls + 1);
    let need = bench.view().in_flight.clone().expect("the pan's need");
    assert!(
        !crate::view::contains(old.need.region, need.visible),
        "the view leaves the need"
    );
    let cells = tile_cells(need.region, raster).unwrap();
    let new: Vec<(u32, u32)> = cells
        .iter()
        .copied()
        .filter(|c| !old_cells.contains(c))
        .collect();
    let shared: Vec<(u32, u32)> = cells
        .iter()
        .copied()
        .filter(|c| old_cells.contains(c))
        .collect();
    assert!(!shared.is_empty(), "the needs share cells");
    assert_eq!(stub.max_k(calls), 1, "a quick call first");
    assert_eq!(
        stub.call(calls).2,
        cell_region(center_out(&new, need.visible)[0], raster)
    );
    let pictures = tile_pictures(&bench.session, w, ppi);
    for cell in &shared {
        let region = cell_region(*cell, raster);
        let picture = pictures.iter().find(|p| p.region == region);
        let picture = picture.unwrap_or_else(|| panic!("a picture of the shared {cell:?}"));
        assert_eq!(stub.max_k(usize::from(number(picture)) - 1), 4, "at k = 4");
    }
    assert_eq!(stub.calls(), calls + 1, "no call for them");
    bench.drain(&stub);
    let new_regions: Vec<Region> = new.iter().map(|c| cell_region(*c, raster)).collect();
    let mut fulls = 0;
    for index in calls..stub.calls() {
        assert!(
            new_regions.contains(&stub.call(index).2),
            "only the new cells"
        );
        if stub.max_k(index) == 4 {
            fulls += 1;
        } else {
            assert_eq!(fulls, 0, "the quick calls first");
        }
    }
    assert_eq!(fulls, new.len(), "then the full calls");
    settled(&bench);
    assert!(bench.session.on_screen(w));
}

/// a quick pass's tile pictures stay the window's drawn pictures once its
/// image is made, through the ground's call and into the full pass: the same `Arc`s, so the
/// window cuts and uploads none of them again; the quick image lies under them, not drawn.
#[test]
fn the_quick_pictures_stay_drawn() {
    let (mut bench, stub, _folder) = tiles_bench("14-t-q1", &[[595, 842]]);
    let w = bench.window;
    let ground = a4_ground();
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    let ppi = bench.view().ppi();
    // The quick pass's calls released; the ground's call, asked once the pass is in, waits.
    let ground_call = release_until(&mut bench, &stub, None, |stub, i| stub.call(i).1 == ground);
    bench.poll_until(|s| {
        s.view(w)
            .unwrap()
            .shown()
            .is_some_and(|shown| shown.ppi == ppi)
    });
    let quick = Arc::clone(bench.view().shown().unwrap());
    let shows_quick = |bench: &Bench| {
        bench
            .session
            .pictures(w)
            .iter()
            .any(|p| Arc::ptr_eq(p, &quick))
    };
    let before = tile_pictures(&bench.session, w, ppi);
    assert!(!before.is_empty(), "the quick tile pictures are drawn");
    assert!(!shows_quick(&bench), "the quick image lies under them");
    bench.release(&stub, ground_call);
    release_until(&mut bench, &stub, None, |stub, i| {
        i > ground_call && stub.max_k(i) > 1
    });
    bench.poll_until(|s| {
        s.view(w)
            .unwrap()
            .ground
            .image
            .as_ref()
            .is_some_and(|g| g.ppi == ground)
    });
    let after = tile_pictures(&bench.session, w, ppi);
    for picture in &before {
        assert!(
            after.iter().any(|p| Arc::ptr_eq(p, picture)),
            "the quick picture of {:?} is the same after the ground",
            picture.region
        );
    }
    assert!(!shows_quick(&bench), "no quick image");
    bench.drain(&stub);
}

/// the probe goes on across needs. Under `Measured` at scale 8, the
/// quick probe's first call (one block of 512) returns after a pan out of its need; the new
/// need's first call is the probe's second (one block), its second the probe's third (the
/// rest of the pass), and the page then holds an estimate at the octave.
#[test]
fn the_probe_goes_on_across_needs() {
    let (mut bench, stub, _folder) = tiles_bench("14-t-p5", &[[595, 842]]);
    bench.session.set_rough(false);
    let w = bench.window;
    bench.session.set_call_rule(crate::CallRule::Measured);
    let first = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    bench.poll_until(|_| stub.calls() == first + 1);
    let ppi = bench.view().ppi();
    let one_block = |region: Region| {
        region.x / 512 == (region.x + region.width - 1) / 512
            && region.y / 512 == (region.y + region.height - 1) / 512
    };
    assert!(
        one_block(stub.call(first).2),
        "the probe's first call, one block"
    );
    // Its result comes after the pan: the old need asks nothing more.
    bench.returned(&stub, first);
    bench.run("view.pan", json!({ "dx": 1500.0 }));
    bench.poll_until(|_| stub.calls() == first + 2);
    let held = bench.view().in_flight.clone().expect("the pan's need");
    assert!(held.max_k <= 1, "the quick pass");
    assert!(one_block(stub.call(first + 1).2), "the probe's second call");
    bench.release(&stub, first + 1);
    bench.poll_until(|_| stub.calls() == first + 3);
    assert!(
        !one_block(stub.call(first + 2).2),
        "the probe's third call, the rest of the pass"
    );
    assert!(bench.session.call_estimates(w).is_empty());
    stub.open(first + 2);
    bench.poll_until(|s| !s.call_estimates(w).is_empty());
    let estimates = bench.session.call_estimates(w);
    assert!(
        estimates
            .iter()
            .any(|e| e.max_k == 1 && e.octave == crate::split::octave(ppi)),
        "an estimate at the octave: {estimates:?}"
    );
    bench.drain(&stub);
}

/// a new octave of a page measured flat elsewhere (f̂ 2 s, ĉ 7 ms at scale 8) takes
/// one plates call for the quick pass, over its whole need, then one for the full pass; the
/// `need` lines say what their mark rests on.
#[test]
fn a_new_octave_takes_one_call() {
    let (mut bench, stub, _folder) = tiles_bench_at("125-t-c1", &[[595, 842]], Some("4x4"));
    bench.session.set_rough(false);
    let w = bench.window;
    bench.session.set_call_rule(crate::CallRule::Measured);
    bench.session.set_estimate(w, (1, 1, 576), 2.0, 0.007);
    let from = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 32.0 }));
    let ppi = bench.view().ppi();
    let raster = a4_raster(ppi);
    let need = crate::view::asked(
        bench.view().visible(&Field::page(raster), ppi).unwrap(),
        raster,
    );
    let here = |stub: &Stub, i: usize| stub.call(i).1 == ppi;
    let quick = release_in_turn(&mut bench, &stub, from, here);
    assert_eq!((stub.max_k(quick), stub.call(quick).2), (1, need), "quick");
    bench.release(&stub, quick);
    let full = release_in_turn(&mut bench, &stub, quick + 1, here);
    assert_eq!((stub.max_k(full), stub.call(full).2), (4, need), "full");
    bench.drain(&stub);
    let calls = (from..stub.calls()).filter(|&i| here(&stub, i)).count();
    assert_eq!(calls, 2, "one call a pass");
    let needs = of(&bench, "need", action_a(&bench, "view.zoom.set"));
    assert!(!needs.is_empty());
    for need in &needs {
        let says = (need.text("mark"), need.text("mark_by"));
        assert_eq!(says, (Some("whole"), Some("carried")), "{need:?}");
    }
}

/// the calls of a fixed rule teach the octave, and a job that made no call does not.
/// With one call a pass and smoothing Off at 576 ppi: the view's call is the first there; a
/// pan's strip is judged; a return whose cells the disk holds leaves no pair; a pan with a strip
/// of three times the first's makes the estimate.
#[test]
fn each_call_is_recorded_and_no_job_without_one() {
    use ifpdf_view_drawing::{TILE_CACHE_BYTES, TILE_DISK_BYTES, TileCache, TileStore};

    let (mut bench, stub, folder) = tiles_bench("125-t-c2", &[[595, 842]]);
    bench.session.set_rough(false);
    let w = bench.window;
    let store = TileStore::open(&folder.0.join("tiles"), TILE_DISK_BYTES).expect("a store");
    let empty = || TileCache::new(TILE_CACHE_BYTES, Some(store.clone()));
    bench.session.set_tile_cache(empty());
    bench.session.set_call_rule(crate::CallRule::Whole);
    bench.run("view.smoothing.set", json!({ "mode": "off" }));
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    bench.drain(&stub);
    let ppi = bench.view().ppi();
    // The cells of each call a pan makes at the ppi: four are a unit.
    let pan = |bench: &mut Bench, dy: f64| -> Vec<usize> {
        let from = stub.calls();
        bench.run("view.pan", json!({ "dy": dy }));
        bench.drain(&stub);
        (from..stub.calls())
            .filter(|&i| stub.call(i).1 == ppi)
            .map(|i| call_cells(&stub, i).len())
            .collect()
    };
    let strip = pan(&mut bench, -512.0);
    assert!(strip.len() == 1 && strip[0] >= 4, "a unit: {strip:?}");
    store.settle();
    bench.session.set_tile_cache(empty());
    let back = pan(&mut bench, 512.0);
    assert!(back.is_empty(), "the disk holds its cells: {back:?}");
    let none = bench.session.call_estimates(w);
    assert!(none.is_empty(), "one judged call: {none:?}");
    let larger = pan(&mut bench, 1536.0);
    assert!(
        larger.len() == 1 && larger[0] >= 2 * strip[0] && larger[0] >= strip[0] + 4,
        "{larger:?} after {strip:?}"
    );
    let made: Vec<_> = bench
        .session
        .call_estimates(w)
        .iter()
        .map(|e| (e.page, e.max_k, e.ppi, e.sound))
        .collect();
    assert_eq!(made, [(1, 1, ppi, true)], "an estimate");
}

/// Asserts that the window's stack covers its visible region at each visible
/// cell's center and the region's corners inset by 1 px, from the pictures' own pixels; where
/// only the ground covers a point its bytes are `ground`'s call; and `Session::covered` agrees.
fn assert_covered(bench: &Bench, at: &str, ground: Option<(u32, u8)>) {
    let view = bench.view();
    let ppi = view.ppi();
    let raster = a4_raster(ppi);
    let visible = view.visible(&Field::page(raster), ppi).unwrap();
    let pictures = bench.session.pictures(bench.window);
    let mut points: Vec<(u32, u32)> = tile_cells(visible, raster)
        .unwrap()
        .into_iter()
        .map(|cell| {
            let r = cell_region(cell, raster);
            let (x0, y0) = (r.x.max(visible.x), r.y.max(visible.y));
            let x1 = (r.x + r.width).min(visible.x + visible.width);
            let y1 = (r.y + r.height).min(visible.y + visible.height);
            ((x0 + x1) / 2, (y0 + y1) / 2)
        })
        .collect();
    let (x0, y0) = (visible.x + 1, visible.y + 1);
    let (x1, y1) = (
        visible.x + visible.width - 2,
        visible.y + visible.height - 2,
    );
    points.extend([(x0, y0), (x1, y0), (x0, y1), (x1, y1)]);
    let place = |picture: &ViewImage, (x, y): (u32, u32)| {
        let ratio = f64::from(picture.ppi) / f64::from(ppi);
        let px = ((f64::from(x) + 0.5) * ratio).floor() as u32;
        let py = ((f64::from(y) + 0.5) * ratio).floor() as u32;
        let r = picture.region;
        (px >= r.x && py >= r.y && px < r.x + r.width && py < r.y + r.height)
            .then(|| (((py - r.y) * r.width + (px - r.x)) * 4) as usize)
    };
    for point in points {
        let under: Vec<_> = pictures
            .iter()
            .filter(|p| place(p, point).is_some())
            .collect();
        let top = under
            .last()
            .unwrap_or_else(|| panic!("{at}: a picture at {point:?}"));
        let index = place(top, point).unwrap();
        assert_ne!(top.rgba[index + 3], 0, "{at}: opaque at {point:?}");
        if let Some((ppi, call)) = ground
            && under.len() == 1
            && top.ppi == ppi
        {
            assert_eq!(top.rgba[index], call, "{at}: the ground's bytes");
        }
    }
    assert!(bench.session.covered(bench.window), "{at}: covered agrees");
}

/// a coarser level under a missing tile, after a pan, a zoom, with the ground in
/// flight during a zoom, across a page change, by the bridge, and none in a trial.
#[test]
fn a_coarser_level_under_missing_tiles() {
    let g = a4_ground();
    let (mut bench, stub, _folder) = tiles_bench("14-t-p2", &[[595, 842], [842, 595]]);
    let w = bench.window;
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    bench.drain(&stub);
    let whole = |ppi: u32| {
        let (width, height) = a4_raster(ppi);
        Region {
            x: 0,
            y: 0,
            width,
            height,
        }
    };
    let call = (0..stub.calls())
        .find(|i| stub.call(*i).1 == g && stub.call(*i).2 == whole(g))
        .map_or(0, |i| i as u8 + 1);

    // (pan)
    bench.run("view.pan", json!({ "dy": -1500.0 }));
    bench.session.poll(&bench.jobs);
    assert_covered(&bench, "pan", Some((g, call)));
    let image = bench.view().ground.image.clone();
    assert!(
        image.is_some_and(|i| i.ppi == g && i.region == whole(g)),
        "the ground is in"
    );

    // (zoom)
    bench.drain(&stub);
    bench.run("view.zoom.out", json!({}));
    bench.session.poll(&bench.jobs);
    assert_covered(&bench, "zoom", Some((g, call)));
    let bottom = bench.session.pictures(w)[0].clone();
    assert_eq!(
        (bottom.ppi, bottom.region),
        (g, whole(g)),
        "the ground at the bottom"
    );

    // (page)
    bench.drain(&stub);
    bench.session.go_to_page(w, |page, _| page + 1);
    bench.session.poll(&bench.jobs);
    assert!(
        bench.session.pictures(w).iter().all(|p| p.page == 2),
        "no picture of page 1"
    );
    assert!(
        bench
            .view()
            .ground
            .image
            .as_ref()
            .is_none_or(|i| i.page == 2),
        "no ground of page 1"
    );

    // (trial)
    bench.drain(&stub);
    assert!(
        bench
            .view()
            .ground
            .image
            .as_ref()
            .is_some_and(|i| i.page == 2)
    );
    bench.session.trial_start(w, "Cyan");
    bench
        .session
        .trial_color(w, crate::DisplayColor::Rgb([0, 255, 0]));
    bench.drain(&stub);
    bench.run("view.pan", json!({ "dy": -1500.0 }));
    bench.session.poll(&bench.jobs);
    let ground = bench.view().ground.image.clone();
    assert!(
        !bench
            .session
            .pictures(w)
            .iter()
            .any(|p| ground.as_ref().is_some_and(|g| Arc::ptr_eq(p, g))),
        "no ground in a trial"
    );
    bench.session.trial_end(w);
    bench.drain(&stub);

    // (zoom during the ground): the zoom leaves the held need with the fit image bridged, so
    // the ground is stopped and asked again at `g`; its own image lands.
    let (mut bench, stub, _folder) = tiles_bench("14-t-p2-zoom", &[[595, 842]]);
    let w = bench.window;
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    let ground = release_until(&mut bench, &stub, Some(576), |stub, i| stub.call(i).1 == g);
    let stops = bench.session.stops(w, Kind::Ground);
    assert!(!stops.is_empty(), "the ground's job runs");
    bench.run("view.zoom.out", json!({}));
    bench.session.poll(&bench.jobs);
    assert!(
        stops.iter().all(JobStop::is_stopped),
        "the zoom stops the ground"
    );
    let again = release_in_turn(&mut bench, &stub, ground + 1, |stub, i| stub.call(i).1 == g);
    stub.open(ground);
    bench.release(&stub, again);
    bench.poll_until(|s| {
        let view = s.view(w).unwrap();
        view.ground.image.as_ref().is_some_and(|i| i.ppi == g) && !view.ground.bridged
    });

    // (bridge)
    let (mut bench, stub, _folder) = tiles_bench("14-t-p2-bridge", &[[595, 842]]);
    let w = bench.window;
    let fit = Arc::clone(bench.view().shown().unwrap());
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    release_until(&mut bench, &stub, Some(576), |stub, i| stub.call(i).1 == g);
    bench.poll_until(|s| s.view(w).unwrap().shown().is_some_and(|i| i.ppi == 576));
    bench.run("view.pan", json!({ "dy": -1500.0 }));
    bench.session.poll(&bench.jobs);
    assert_covered(&bench, "bridge", None);
    assert!(
        bench
            .session
            .pictures(w)
            .iter()
            .any(|p| Arc::ptr_eq(p, &fit)),
        "by the fit image"
    );
    stub.open_all();
}

/// Polls until a call of the stub from `from` on is at `ppi`, `each` asked after every poll; its
/// index. The gates of the calls before `from` are opened after the first poll: a stopped one
/// holds its worker of the pool, and one that the new view still wants is waited for.
fn call_at(
    bench: &mut Bench,
    stub: &Stub,
    (from, ppi): (usize, u32),
    each: impl Fn(&Bench),
) -> usize {
    let mut start = crate::hang_tests::start();
    loop {
        bench.session.poll(&bench.jobs);
        each(bench);
        if let Some(index) = (from..stub.calls()).find(|i| stub.call(*i).1 == ppi) {
            return index;
        }
        for index in 0..from {
            stub.open(index);
        }
        start.polled(&bench.session, "the call comes");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// the bridge stays under every pan while the ground has not come, each pan during the
/// call of the one before, also after an ink change and a switch of smoothing.
#[test]
fn the_bridge_stands_until_the_ground() {
    let g = a4_ground();
    let (mut bench, stub, _folder) = tiles_bench("bridge-stands", &[[595, 842]]);
    let w = bench.window;
    let fit = Arc::clone(bench.view().shown().unwrap());
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    release_until(&mut bench, &stub, Some(576), |stub, i| stub.call(i).1 == g);
    bench.poll_until(|s| s.view(w).unwrap().shown().is_some_and(|i| i.ppi == 576));
    let holds = |at: &'static str| {
        let fit = Arc::clone(&fit);
        move |bench: &Bench| {
            assert!(bench.session.covered(w), "{at}: no paper");
            let pictures = bench.session.pictures(w);
            assert!(pictures.iter().any(|p| Arc::ptr_eq(p, &fit)), "{at}: Fit's");
        }
    };
    let ink = ("ink.visible", json!({ "ink": "Cyan", "on": false }));
    let steps = [
        ("the first pan", None, -1500.0),
        ("the second", None, -1500.0),
        ("the third", None, -800.0),
        ("an ink hidden", Some(ink), -700.0),
        ("smoothing off", Some(("view.smoothing", json!({}))), 700.0),
    ];
    for (at, change, dy) in steps {
        if let Some((id, settings)) = change {
            bench.run(id, settings);
            bench.session.poll(&bench.jobs);
            holds(at)(&bench);
        }
        let from = stub.calls();
        bench.run("view.pan", json!({ "dy": dy }));
        call_at(&mut bench, &stub, (from, 576), holds(at));
    }
    bench.drain(&stub);
    let ground = &bench.view().ground;
    assert!(!ground.bridged && ground.image.as_ref().is_some_and(|i| i.ppi == g));
}

/// the last level's picture gives way to the ground once that one alone is in the
/// present inks, in the window and in the navigator; so does a canceled trial's.
#[test]
fn old_inks_give_way_to_the_ground() {
    let (mut bench, stub, _folder) = tiles_bench("old-inks-give-way", &[[595, 842]]);
    let w = bench.window;
    let zoom = |bench: &mut Bench, scale: f64| {
        bench.run("view.zoom.set", json!({ "scale": scale }));
    };
    let shows = |s: &Session, image: &Arc<ViewImage>| {
        assert!(s.covered(w), "no paper");
        s.pictures(w).iter().any(|p| Arc::ptr_eq(p, image))
    };
    zoom(&mut bench, 8.0);
    bench.drain(&stub);
    bench.run("view.zoom.fit", json!({}));
    bench.drain(&stub);
    let fit = Arc::clone(bench.view().shown().unwrap());
    let ground = bench.view().ground.image.clone().unwrap();
    let from = stub.calls();
    zoom(&mut bench, 4.0);
    call_comes(&mut bench, &stub, from);
    assert!(shows(&bench.session, &fit), "in the present inks");
    bench.run("ink.kind", json!({ "ink": "Cyan", "kind": "technical" }));
    bench.poll_until(|s| {
        assert!(s.covered(w), "no paper");
        let made = s.view(w).unwrap().ground.image.as_ref();
        made.is_some_and(|made| !Arc::ptr_eq(made, &ground))
    });
    assert!(!shows(&bench.session, &fit), "in the old inks");
    let view = bench.view();
    let (whole, made) = (view.whole_page_image(), view.ground.image.as_ref());
    assert!(
        whole
            .zip(made)
            .is_some_and(|(whole, made)| Arc::ptr_eq(whole, made))
    );

    bench.drain(&stub);
    bench.session.trial_start(w, "Magenta");
    bench
        .session
        .trial_color(w, crate::DisplayColor::Rgb([0, 255, 0]));
    bench.drain(&stub);
    let tried = Arc::clone(bench.view().shown().unwrap());
    let from = stub.calls();
    zoom(&mut bench, 6.0);
    call_comes(&mut bench, &stub, from);
    assert!(shows(&bench.session, &tried), "the trial goes on");
    bench.session.trial_end(w);
    for _ in 0..20 {
        assert!(!shows(&bench.session, &tried), "a canceled color");
        bench.session.poll(&bench.jobs);
    }
}

/// Stop Drawing leaves the tiles drawn on the screen.
#[test]
fn a_stop_keeps_the_tiles_drawn() {
    let (mut bench, stub, _folder) = tiles_bench_at("stop-keeps-tiles", &[[595, 842]], Some("4x4"));
    let w = bench.window;
    let from = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    let sharp = |from: usize| move |stub: &Stub, i: usize| i >= from && stub.max_k(i) > 1;
    let first = release_until(&mut bench, &stub, None, sharp(from));
    stub.open(first);
    release_until(&mut bench, &stub, None, sharp(first + 1));
    let drawn = |s: &Session| -> Vec<Arc<ViewImage>> {
        let mut tiles = tile_pictures(s, w, 576);
        tiles.retain(|picture| picture.k() > 1);
        tiles
    };
    bench.poll_until(|s| !drawn(s).is_empty());
    let before = tile_pictures(&bench.session, w, 576);
    bench.run("view.draw.stop", json!({}));
    let after = tile_pictures(&bench.session, w, 576);
    assert!(
        before.len() == after.len() && before.iter().zip(&after).all(|(a, b)| Arc::ptr_eq(a, b)),
        "{} tiles before the stop, {} after it",
        before.len(),
        after.len()
    );
}

/// A page's numbers (f̂, ĉ), s, for [`split_bench`]: f̂ = ĉ / 4.
const QUARTER: (f64, f64) = (0.005, 0.02);

/// f̂ = 20 ĉ.
const TWENTY: (f64, f64) = (0.4, 0.02);

/// A bench at scale 8 (576 ppi) under `Measured`, the page's estimates at both pass kinds of the
/// window's mode, the quick one and its ceiling's, set by the seam before any call of the zoom:
/// `fixed` f̂, `cell` ĉ, s; no time of the stub's calls replaces them. At 800 × 600
/// and f̂ = ĉ/4 the choice is one call: blocks of 256 cost about 12 · 0.25 + 12 · 0.25 = 6 times
/// ĉ (n · f̂ + ĉ · A / 512²), of 512 about 4 · 0.25 + 4 = 5, of 1024 0.25 + 4 = 4.25,
/// against one call's 0.25 + 3 (1024 × 768 of cells); and the margin (the need's 6 × 5 cells
/// against the screen's 4 × 3 or 5 × 4) exceeds the screen's box by at least 2 units of 512²,
/// above s · f̂/ĉ ≤ 4 · 0.25 = 1: screen first. At f̂ = 20 ĉ one call and the margin (at most
/// 7.5 units) under one strip's 20. At ĉ 20 ms no quick call is late by 0.1 s (at most 4 units
/// more than a block), so none goes by a block first.
fn split_bench(name: &str, (fixed, cell): (f64, f64)) -> (Bench, Arc<Stub>, Folder, u32) {
    let (mut bench, stub, folder) = tiles_bench(name, &[[595, 842]]);
    let w = bench.window;
    bench.session.set_call_rule(crate::CallRule::Measured);
    let before = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    let ppi = bench.view().ppi();
    assert_eq!(stub.calls(), before, "the zoom asks at the next poll");
    for max_k in [1, bench.view().ceiling()] {
        bench.session.set_estimate(w, (1, max_k, ppi), fixed, cell);
    }
    (bench, stub, folder, ppi)
}

/// Releases the stub's calls from `from` in turn until one meets `stop` (asked, not released):
/// its index.
fn release_in_turn(
    bench: &mut Bench,
    stub: &Stub,
    from: usize,
    stop: impl Fn(&Stub, usize) -> bool,
) -> usize {
    let mut index = from;
    loop {
        bench.poll_until(|_| stub.calls() > index);
        if stop(stub, index) {
            return index;
        }
        bench.release(stub, index);
        index += 1;
    }
}

/// Whether a picture of the window holds a pixel of the numbered stub's call `index`.
fn holds_call(session: &Session, window: WindowId, index: usize) -> bool {
    let number = u8::try_from(index + 1).expect("a call's number is a byte");
    session
        .pictures(window)
        .iter()
        .any(|picture| picture.rgba.contains(&number))
}

/// Cells of a raster: column, row.
type Cells = Vec<(u32, u32)>;

/// The cells of the view's visible region and of its need, at its ppi on A4.
fn screen_and_need(bench: &Bench) -> (Cells, Cells) {
    let ppi = bench.view().ppi();
    let raster = a4_raster(ppi);
    let visible = bench.view().visible(&Field::page(raster), ppi).unwrap();
    (
        tile_cells(visible, raster).unwrap(),
        tile_cells(crate::view::asked(visible, raster), raster).unwrap(),
    )
}

/// The cells of call `index`.
fn call_cells(stub: &Stub, index: usize) -> Vec<(u32, u32)> {
    let (_, ppi, region) = stub.call(index);
    tile_cells(region, a4_raster(ppi)).unwrap()
}

/// Whether the window draws a tile picture at `ppi` of each of `cells`.
fn tiles_shown(session: &Session, window: WindowId, ppi: u32, cells: &[(u32, u32)]) -> bool {
    let raster = a4_raster(ppi);
    let pictures = tile_pictures(session, window, ppi);
    cells.iter().all(|&cell| {
        pictures
            .iter()
            .any(|p| p.region == cell_region(cell, raster))
    })
}

/// a pan never waits for a call that left the screen; a call still holding the
/// new screen finishes; a margin strip is stopped by a new need, and by a move inside the held
/// need only when it uncovers a missing screen cell outside the strip.
#[test]
fn a_pan_never_waits_for_a_call_that_left() {
    let full = |ppi: u32| move |stub: &Stub, i: usize| stub.call(i).1 == ppi && stub.max_k(i) > 1;
    // The full pass's visible call gated; a pan by the area's width and one tile.
    let (mut bench, stub, _folder, ppi) = split_bench("14-t-c1a", QUARTER);
    let w = bench.window;
    let gated = release_in_turn(&mut bench, &stub, stub.calls(), full(ppi));
    bench.run("view.pan", json!({ "dx": 800.0 + f64::from(TILE_SIDE) }));
    bench.poll_until(|_| stub.calls() > gated + 1);
    assert!(
        stub.canceled(gated),
        "the call that left the screen is stopped"
    );
    // The stub's pixels carry their call's number: none of the stopped call's reaches the
    // screen, once the composites its worker held back are done.
    bench.release(&stub, gated);
    bench.poll_until(|s| s.stops(w, Kind::Composite).is_empty());
    assert!(
        !holds_call(&bench.session, w, gated),
        "the stopped call's release changes no picture"
    );
    // A pan by 64 pixels: the call holds most of the new screen's cells.
    let (mut bench, stub, _folder, ppi) = split_bench("14-t-c1b", QUARTER);
    let gated = release_in_turn(&mut bench, &stub, stub.calls(), full(ppi));
    bench.run("view.pan", json!({ "dx": 64.0 }));
    for _ in 0..20 {
        bench.session.poll(&bench.jobs);
    }
    assert!(
        !stub.canceled(gated),
        "a call holding the new screen finishes"
    );
    bench.release(&stub, gated);
    let cells = call_cells(&stub, gated);
    bench.poll_until(|s| tiles_shown(s, w, ppi, &cells));
    // The first margin strip gated, a pan by 64 pixels inside the held need: the screen's
    // cells stay, all held, so the strip runs on and its tiles show. The next strip gated, a
    // pan uncovering a missing screen cell outside it (column 6 of the left strip) stops it.
    let (mut bench, stub, _folder, ppi) = split_bench("14-t-c1c", QUARTER);
    let (screen, _) = screen_and_need(&bench);
    let margin = |stub: &Stub, i: usize| {
        full(ppi)(stub, i) && call_cells(stub, i).iter().all(|c| !screen.contains(c))
    };
    let strip = release_in_turn(&mut bench, &stub, stub.calls(), margin);
    bench.run("view.pan", json!({ "dx": 64.0 }));
    assert_eq!(screen_and_need(&bench).0, screen, "the screen's cells stay");
    for _ in 0..20 {
        bench.session.poll(&bench.jobs);
    }
    assert!(!stub.canceled(strip), "a strip under a held screen runs on");
    bench.release(&stub, strip);
    let cells = call_cells(&stub, strip);
    bench.poll_until(|s| tiles_shown(s, w, ppi, &cells));
    let next = release_in_turn(&mut bench, &stub, strip + 1, margin);
    bench.run("view.pan", json!({ "dx": 136.0 }));
    let (moved, _) = screen_and_need(&bench);
    let strip_cells = call_cells(&stub, next);
    assert!(
        moved
            .iter()
            .any(|c| !screen.contains(c) && !cells.contains(c) && !strip_cells.contains(c)),
        "the pan uncovers a missing screen cell outside the strip"
    );
    bench.poll_until(|_| stub.canceled(next));
    bench.drain(&stub);

    let (mut bench, stub, _folder, ppi) = split_bench("14-t-c1d", TWENTY);
    let gated = release_in_turn(&mut bench, &stub, stub.calls(), full(ppi));
    let (_, need) = screen_and_need(&bench);
    assert_eq!(
        call_cells(&stub, gated).len(),
        need.len(),
        "one call over the need"
    );
    bench.run("view.pan", json!({ "dx": 64.0 }));
    for _ in 0..20 {
        bench.session.poll(&bench.jobs);
    }
    assert!(!stub.canceled(gated), "the one call over the need finishes");
    bench.release(&stub, gated);
    let cells = call_cells(&stub, gated);
    bench.poll_until(|s| tiles_shown(s, w, ppi, &cells));
    // `CallRule::Tiles`: the first call (the center cell) gated, a pan by 64 pixels.
    let (mut bench, stub, _folder) = tiles_bench("14-t-c1e", &[[595, 842]]);
    let first = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    let ppi = bench.view().ppi();
    bench.poll_until(|_| stub.calls() > first);
    bench.run("view.pan", json!({ "dx": 64.0 }));
    for _ in 0..20 {
        bench.session.poll(&bench.jobs);
    }
    assert!(
        !stub.canceled(first),
        "a cell's call on the new screen finishes"
    );
    bench.release(&stub, first);
    let cells = call_cells(&stub, first);
    bench.poll_until(|s| tiles_shown(s, w, ppi, &cells));
    bench.drain(&stub);
}

/// a drag that leaves the need stops the sharp pass's call, though
/// it holds half of the new screen's cells or more, and the new need's k 1 pass starts at once.
#[test]
fn a_drag_stops_the_sharp_pass() {
    let (mut bench, stub, _folder, ppi) = split_bench("25-t-d1", QUARTER);
    let sharp = release_in_turn(&mut bench, &stub, stub.calls(), |stub, i| {
        stub.call(i).1 == ppi && stub.max_k(i) > 1
    });
    let (before, _) = screen_and_need(&bench);
    let held = bench.view().held.as_ref().unwrap().need.clone();
    let cells = call_cells(&stub, sharp);
    assert!(
        before.iter().all(|c| cells.contains(c)),
        "over the old screen"
    );
    bench.run("view.pan", json!({ "dx": 448.0 }));
    let visible = bench.view().visible(&held.field, ppi).unwrap();
    assert!(
        !crate::view::contains(held.region, visible),
        "the pan leaves the need"
    );
    let (screen, _) = screen_and_need(&bench);
    let hold = screen.iter().filter(|c| cells.contains(c)).count();
    assert!(
        2 * hold >= screen.len(),
        "the call holds {hold} of {} cells",
        screen.len()
    );
    bench.poll_until(|_| stub.calls() > sharp + 1);
    assert!(stub.canceled(sharp), "the sharp call is stopped");
    let next = sharp + 1;
    assert_eq!((stub.call(next).1, stub.max_k(next)), (ppi, 1));
    bench.drain(&stub);
}



#[test]
fn the_screen_comes_before_the_margin() {
    let record = |bench: &mut Bench, stub: &Stub| {
        let mut calls = Vec::new();
        let mut index = stub.calls();
        loop {
            // Asked, or idle at two polls in a row with none: the end `Wait::polled` would fail at.
            let start = crate::hang_tests::start();
            let mut idle = 0;
            while stub.calls() == index && idle < 2 {
                bench.session.poll(&bench.jobs);
                idle = if bench.session.busy() { 0 } else { idle + 1 };
                start.check("the state comes");
                std::thread::sleep(Duration::from_millis(1));
            }
            if stub.calls() == index {
                return calls;
            }
            let (_, ppi, _) = stub.call(index);
            calls.push((ppi, stub.max_k(index), call_cells(stub, index)));
            bench.release(stub, index);
            index += 1;
        }
    };
    let (mut bench, stub, _folder, ppi) = split_bench("14-t-c2a", QUARTER);
    bench.session.set_rough(false);
    let (screen, need) = screen_and_need(&bench);
    let calls = record(&mut bench, &stub);
    let ground = a4_ground();
    let sorted = |mut cells: Vec<(u32, u32)>| {
        cells.sort_unstable();
        cells
    };
    assert_eq!(
        (calls[0].0, calls[0].1, sorted(calls[0].2.clone())),
        (ppi, 1, sorted(screen.clone())),
        "the quick call: the screen's box"
    );
    assert_eq!(calls[1].0, ground, "then the ground");
    assert!(calls[2].0 == ppi && calls[2].1 > 1, "then the full pass");
    assert_eq!(
        sorted(calls[2].2.clone()),
        sorted(screen.clone()),
        "its screen first"
    );
    let strips = &calls[3..];
    assert!(
        (1..=4).contains(&strips.len()),
        "the margin's strips: {}",
        strips.len()
    );
    let mut margin = Vec::new();
    for (strip_ppi, k, cells) in strips {
        assert!(*strip_ppi == ppi && *k > 1, "a strip at the full k");
        assert!(
            cells.iter().all(|c| !screen.contains(c)),
            "no strip holds the screen"
        );
        margin.extend(cells.iter().copied());
    }
    let rest: Vec<_> = need
        .iter()
        .copied()
        .filter(|c| !screen.contains(c))
        .collect();
    assert_eq!(
        sorted(margin),
        sorted(rest),
        "the strips: every other cell of the need"
    );
    // f̂ = 20 ĉ: each pass one call over the need.
    let (mut bench, stub, _folder, ppi) = split_bench("14-t-c2b", TWENTY);
    bench.session.set_rough(false);
    let (_, need) = screen_and_need(&bench);
    let calls = record(&mut bench, &stub);
    let at_ppi: Vec<_> = calls.iter().filter(|c| c.0 == ppi).collect();
    assert_eq!(at_ppi.len(), 2, "one quick and one full call");
    for (_, _, cells) in at_ppi {
        assert_eq!(sorted(cells.clone()), sorted(need.clone()), "over the need");
    }
}

/// a sharp pass whose call the engine would draw in several goes in windows that each
/// fit, the middle of what is seen first, every cell once. A pan inside the held need to a missing
/// cell lets a window in sight go on and stops a band of the margin alone. A page that fell to k 1 is
/// asked nothing and goes whole. Defects: the cells left out never asked, or asked again; the screen
/// waiting for a margin band; a call started anew at every pan; a page at k 1 cut at every pan.
#[test]
fn a_sharp_pass_goes_in_windows() {
    let sorted = |mut cells: Cells| {
        cells.sort_unstable();
        cells
    };
    let rows = |cells: &[(u32, u32)]| {
        let of = cells.iter().map(|cell| cell.1);
        of.clone().max().unwrap() - of.min().unwrap() + 1
    };
    // The estimates ask the pass in one call, which has no flag of a margin strip. With a rough
    // first picture a pan to a missing cell is a new need, which stops any call.
    let windowed = |name: &str, most: Option<u32>| {
        let (mut bench, stub, folder, ppi) = split_bench(name, TWENTY);
        bench.session.set_rough(false);
        let most = most.unwrap_or_else(|| rows(&screen_and_need(&bench).0));
        stub.rows.store(most, Ordering::SeqCst);
        (bench, stub, folder, ppi, most)
    };
    let sharp = |ppi: u32| move |stub: &Stub, i: usize| stub.call(i).1 == ppi && stub.max_k(i) > 1;
    // Pans up or down inside the held need until the window shows a cell of it neither held nor in
    // call `index`.
    let uncover = |bench: &mut Bench, stub: &Stub, index: usize| {
        let ppi = bench.view().ppi();
        let call = call_cells(stub, index);
        for dy in [64.0, -64.0] {
            for step in 0..5 {
                bench.run("view.pan", json!({ "dy": dy }));
                let held = bench.view().held.as_ref().expect("a held pass");
                let visible = bench.view().visible(&held.need.field, ppi).unwrap();
                assert!(crate::view::contains(held.need.region, visible), "inside");
                let has = |cell: &(u32, u32)| {
                    (held.tiles.iter()).any(|tile| (tile.key.column, tile.key.row) == *cell)
                };
                let shown = held.need.cells_of(visible);
                if shown.iter().any(|cell| !call.contains(cell) && !has(cell)) {
                    return;
                }
                if step == 4 {
                    bench.run("view.pan", json!({ "dy": -5.0 * dy }));
                }
            }
        }
        panic!("no missing cell comes in sight");
    };
    let polled = |bench: &mut Bench| {
        for _ in 0..20 {
            bench.session.poll(&bench.jobs);
        }
    };

    // The whole pass, call by call.
    let (mut bench, stub, _folder, ppi, most) = windowed("windows-of-a-pass", None);
    let (screen, need) = screen_and_need(&bench);
    let first = release_in_turn(&mut bench, &stub, stub.calls(), sharp(ppi));
    bench.drain(&stub);
    let calls: Vec<Cells> = (first..stub.calls())
        .filter(|&index| sharp(ppi)(&stub, index))
        .map(|index| call_cells(&stub, index))
        .collect();
    assert!(calls.len() > 1, "the pass is cut");
    assert!(calls.iter().all(|call| rows(call) <= most), "{calls:?}");
    // The bound is the rows of the screen.
    let first = |cell| calls[0].contains(cell);
    assert!(screen.iter().all(first), "the screen first: {calls:?}");
    assert_eq!(sorted(calls.concat()), sorted(need), "every cell once");
    assert!(bench.view().held.as_ref().unwrap().complete());
    assert!(!bench.view().drawing(), "the pass ends");
    assert!(stub.questions.lock().unwrap().iter().all(|&k| k > 1));

    // A window with cells in sight.
    let (mut bench, stub, _folder, ppi, _) = windowed("windows-in-sight", None);
    let gated = release_in_turn(&mut bench, &stub, stub.calls(), sharp(ppi));
    uncover(&mut bench, &stub, gated);
    polled(&mut bench);
    assert!(!stub.canceled(gated), "a window in sight goes on");
    bench.drain(&stub);

    // A band of the margin.
    let (mut bench, stub, _folder, ppi, _) = windowed("windows-of-the-margin", None);
    let (screen, _) = screen_and_need(&bench);
    let gated = release_in_turn(&mut bench, &stub, stub.calls(), |stub, index| {
        let cells = call_cells(stub, index);
        sharp(ppi)(stub, index) && !cells.iter().any(|cell| screen.contains(cell))
    });
    uncover(&mut bench, &stub, gated);
    polled(&mut bench);
    assert!(stub.canceled(gated), "a band of the margin stops");
    bench.drain(&stub);

    // A page the engine draws at k 1: by the first tile held the pass is known not to be cut.
    let (mut bench, stub, _folder, ppi, _) = windowed("windows-at-k-1", Some(1));
    stub.lower.store(1, Ordering::SeqCst);
    let first = release_in_turn(&mut bench, &stub, stub.calls(), sharp(ppi));
    let asked = |stub: &Stub| stub.questions.lock().unwrap().len();
    let (questions, cut) = (asked(&stub), call_cells(&stub, first));
    assert_eq!(rows(&cut), 1, "nothing held: the first call is cut");
    bench.drain(&stub);
    // The tiles' record of the page's k asks these at 1.
    let next = (first + 1..stub.calls()).find(|&index| stub.call(index).1 == ppi);
    assert!(rows(&call_cells(&stub, next.expect("a call"))) > 1, "whole");
    let calls = stub.calls();
    bench.run("view.pan", json!({ "dy": 64.0 }));
    bench.run("view.pan", json!({ "dy": 536.0 }));
    bench.drain(&stub);
    let next = (calls..stub.calls()).find(|&index| stub.call(index).1 == ppi);
    assert!(rows(&call_cells(&stub, next.expect("the pan's call"))) > 1);
    assert_eq!(asked(&stub), questions, "no question at k 1");
}

/// a move stops the ground's call while a whole-page picture stands; with none
/// (a page first shown at a zoom), the move waits for the ground.
#[test]
fn a_move_stops_the_ground() {
    let (mut bench, stub, _folder) = tiles_bench("14-t-a1", &[[595, 842], [595, 842]]);
    let w = bench.window;
    bench.session.set_call_rule(crate::CallRule::Whole);
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    let ppi = bench.view().ppi();
    let ground =
        |page: usize| move |stub: &Stub, i: usize| stub.call(i).0 == page && stub.call(i).1 != ppi;
    let gated = release_in_turn(&mut bench, &stub, stub.calls(), ground(1));
    let stops = bench.session.stops(w, Kind::Ground);
    assert!(!stops.is_empty(), "the ground's job runs");
    bench.run("view.pan", json!({ "dx": 800.0 }));
    bench.poll_until(|_| stub.calls() > gated + 1);
    assert!(
        stops.iter().all(JobStop::is_stopped),
        "the ground's job is stopped"
    );
    bench.drain(&stub);
    // Page 2 at scale 4: no whole-page picture of it.
    bench.run("view.page.next", json!({}));
    let gated = release_in_turn(&mut bench, &stub, stub.calls(), ground(2));
    let held = bench.view().held.as_ref().unwrap().need.clone();
    bench.run("view.pan", json!({ "dx": -800.0 }));
    let ppi = bench.view().ppi();
    let raster = bench.view().held.as_ref().unwrap().need.field.sheet;
    let visible = bench.view().visible(&Field::page(raster), ppi).unwrap();
    assert!(
        held.page == 2 && !crate::view::contains(held.region, visible),
        "the pan leaves the held need"
    );
    for _ in 0..20 {
        bench.session.poll(&bench.jobs);
    }
    assert_eq!(stub.calls(), gated + 1, "no call before the ground");
    assert!(
        !stub.canceled(gated),
        "the page's first ground is not stopped"
    );
    bench.release(&stub, gated);
    bench.poll_until(|_| stub.calls() > gated + 1);
    bench.drain(&stub);
}

/// a diagonal pan's missing cells on the screen, an L around the found ones, go
/// in two strips when cheaper, counted in the sharp pass; else one call over their box.
#[test]
fn a_gap_goes_in_strips() {
    let pan = |name: &str, numbers: (f64, f64)| {
        let (mut bench, stub, folder, ppi) = split_bench(name, numbers);
        bench.session.set_rough(false);
        bench.drain(&stub);
        let raster = a4_raster(ppi);
        let held = bench.view().held.as_ref().unwrap().need.region;
        let found = tile_cells(held, raster).unwrap();
        bench.run("view.pan", json!({ "dx": 600.0, "dy": 600.0 }));
        let (screen, _) = screen_and_need(&bench);
        let missing: Vec<_> = screen
            .iter()
            .copied()
            .filter(|c| !found.contains(c))
            .collect();
        (bench, stub, folder, missing, screen)
    };
    let (mut bench, stub, _folder, mut missing, screen) = pan("14-t-c3a", QUARTER);
    let mut index = stub.calls();
    let mut asked = Vec::new();
    loop {
        // The quick pass's calls go before.
        index = release_in_turn(&mut bench, &stub, index, |stub, i| stub.max_k(i) > 1);
        let cells = call_cells(&stub, index);
        if cells.iter().all(|c| !screen.contains(c)) {
            break;
        }
        asked.push(cells);
        bench.release(&stub, index);
        index += 1;
    }
    assert_eq!(asked.len(), 2, "two rectangles: {asked:?}");
    let mut all: Vec<_> = asked.concat();
    all.sort_unstable();
    missing.sort_unstable();
    assert_eq!(all, missing, "exactly the missing cells of the screen");
    bench.drain(&stub);
    let (mut bench, stub, _folder, missing, _) = pan("14-t-c3b", TWENTY);
    let first = stub.calls();
    bench.poll_until(|_| stub.calls() > first);
    let (c0, r0, c1, r1) = missing
        .iter()
        .fold((u32::MAX, u32::MAX, 0, 0), |(c0, r0, c1, r1), &(c, r)| {
            (c0.min(c), r0.min(r), c1.max(c), r1.max(r))
        });
    let cells = call_cells(&stub, first);
    assert!(
        cells.contains(&(c0, r0)) && cells.contains(&(c1, r1)),
        "one call over the missing cells' box"
    );
    bench.drain(&stub);
}



fn assert_sharp(bench: &Bench, stub: &Stub, at: &str) {
    assert_top(bench, stub, at, |max_k| max_k > 1);
}

/// Asserts that every visible cell's top picture is at the view's ppi, made from a stub call
/// whose `max_k` meets `k`.
fn assert_top(bench: &Bench, stub: &Stub, at: &str, k: impl Fn(u8) -> bool) {
    let view = bench.view();
    let ppi = view.ppi();
    let raster = a4_raster(ppi);
    let visible = view.visible(&Field::page(raster), ppi).unwrap();
    let pictures = bench.session.pictures(bench.window);
    for cell in tile_cells(visible, raster).unwrap() {
        let r = cell_region(cell, raster);
        let x = (r.x.max(visible.x) + (r.x + r.width).min(visible.x + visible.width)) / 2;
        let y = (r.y.max(visible.y) + (r.y + r.height).min(visible.y + visible.height)) / 2;
        let place = |picture: &ViewImage| {
            let ratio = f64::from(picture.ppi) / f64::from(ppi);
            let px = ((f64::from(x) + 0.5) * ratio).floor() as u32;
            let py = ((f64::from(y) + 0.5) * ratio).floor() as u32;
            let p = picture.region;
            (px >= p.x && py >= p.y && px < p.x + p.width && py < p.y + p.height)
                .then(|| (((py - p.y) * p.width + (px - p.x)) * 4) as usize)
        };
        let (top, index) = pictures
            .iter()
            .rev()
            .find_map(|picture| place(picture).map(|index| (picture, index)))
            .unwrap_or_else(|| panic!("{at}: a picture at {cell:?}"));
        assert_eq!(top.ppi, ppi, "{at}: the view's ppi at {cell:?}");
        let call = usize::from(top.rgba[index]) - 1;
        assert!(k(stub.max_k(call)), "{at}: the k at {cell:?}");
    }
}

/// a return to a level or a place seen before is sharp on the first poll, from
/// the tiles in memory and the kept composites, with no plates or composite call.
#[test]
fn a_return_is_sharp_on_the_first_poll() {
    let (mut bench, stub, _folder) = tiles_bench("14-t-r1", &[[595, 842]]);
    let back = |bench: &mut Bench, stub: &Stub, (id, settings): (&str, Value), at: &str| {
        let (plates, composites) = (stub.calls(), stub.composites());
        bench.run(id, settings);
        bench.session.poll(&bench.jobs);
        assert_sharp(bench, stub, at);
        assert_eq!(
            (stub.calls(), stub.composites()),
            (plates, composites),
            "{at}: no plates or composite call"
        );
        bench.drain(stub);
    };
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    bench.drain(&stub);
    back(&mut bench, &stub, ("view.zoom.fit", json!({})), "fit");
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    bench.drain(&stub);
    bench.run("view.pan", json!({ "dx": 800.0 }));
    bench.drain(&stub);
    back(
        &mut bench,
        &stub,
        ("view.pan", json!({ "dx": -800.0 })),
        "pan back",
    );
}

/// the kept stores past their sum and under the system's memory pressure: the
/// background documents' cleared, the least recently in front first, never the front's or one
/// with work in flight; pressure acting only when it rises; critical clearing every store and
/// trimming the caches to what is held.
#[test]
fn the_kept_stores() {
    const MB: u64 = 1_000_000;
    let folder = Folder::new("14-t-k1");
    let stub = Stub::new(A4, true);
    let mut bench = Bench::new(stub.clone(), 2);
    bench.session.set_kept_limit(100 * MB);
    let windows = [
        bench.window,
        bench.session.open_window(),
        bench.session.open_window(),
    ];
    for (index, &window) in windows.iter().enumerate() {
        // Documents of their own: 1, 2 and 3 pages.
        let path = folder.file(&format!("{index}.pdf"), &pdf(&vec![[595, 842]; index + 1]));
        bench.session.set_area(window, 800.0, 600.0, 1.0);
        bench.run_in(
            window,
            "file.open",
            json!({ "path": path.to_str().unwrap() }),
        );
        bench.poll_until(|s| s.view(window).and_then(|v| v.document()).is_some());
        bench.drain(&stub);
    }
    let [a, b, c] = windows;
    let kept = |bench: &Bench, window: WindowId| {
        let id = bench.session.views[&window].document.unwrap();
        bench.session.documents[&id].kept.clone()
    };
    let fill = |bench: &Bench, window: WindowId| {
        ifpdf_view_drawing::testing::fill_kept(&kept(bench, window), 40 * MB);
    };
    let check = |bench: &Bench, expected: [u64; 3], at: &str| {
        let held = windows.map(|window| kept(bench, window).held());
        assert_eq!(held, expected.map(|mb| mb * MB), "{at}");
        assert_eq!(
            bench.session.kept_held(),
            held.iter().sum::<u64>(),
            "{at}: the sum"
        );
    };
    for window in windows {
        fill(&bench, window);
    }
    for window in [c, b, a] {
        bench.session.set_front(window);
    }
    bench.session.poll(&bench.jobs);
    check(
        &bench,
        [40, 40, 0],
        "the sum clears C, the least recently in front",
    );
    // C again, its window at work: a plates call gated.
    fill(&bench, c);
    let calls = stub.calls();
    bench.run_in(c, "view.zoom.set", json!({ "scale": 4.0 }));
    bench.poll_until(|_| stub.calls() > calls);
    check(&bench, [40, 0, 40], "C at work is spared, B cleared");
    bench.drain(&stub);
    check(&bench, [40, 0, 40], "within the sum nothing more");
    fill(&bench, b);
    bench.session.on_pressure(crate::Pressure::Warning);
    check(&bench, [40, 0, 0], "warning clears the background");
    fill(&bench, b);
    bench.session.on_pressure(crate::Pressure::Warning);
    check(&bench, [40, 40, 0], "a repeated warning acts not");
    let pinned = |view: &View| -> usize { view.composites.values().map(|c| c.rgba.len()).sum() };
    let stats = bench.session.tile_cache().stats();
    assert!(stats.bytes > stats.pinned, "tiles no view holds");
    assert!(
        windows.iter().any(|w| {
            let view = &bench.session.views[w];
            view.composites_kept.bytes() > pinned(view)
        }),
        "composites kept beyond the held ones"
    );
    bench.session.on_pressure(crate::Pressure::Critical);
    check(&bench, [0, 0, 0], "critical clears every store");
    let stats = bench.session.tile_cache().stats();
    assert_eq!(stats.bytes, stats.pinned, "the cache: the held tiles alone");
    for window in windows {
        let view = &bench.session.views[&window];
        assert_eq!(
            view.composites_kept.bytes(),
            pinned(view),
            "the kept composites: the held ones alone"
        );
    }
}

/// a walk and the letters that nothing reads go under memory
/// pressure and over the stores' limit, before any store; what a tool, a mode or the engine's notes
/// read stays. Defects: a walk that starts again at every poll; the wrong one dropped; memory freed
/// after the last reclaim.
#[test]
fn the_unread_walk_goes_first() {
    use ifpdf_view_document::testing::{edges_pdf, stray_layers_pdf};
    use ifpdf_view_drawing::Painted;
    const MB: u64 = 1_000_000;
    let folder = Folder::new("unread-walk");
    let shown = |file: &[u8]| {
        let mut bench = Bench::new(Arc::new(EngineRender), 2);
        inks::points(&mut bench);
        (bench.session).set_area(bench.window, 400.0, 300.0, 1.0);
        bench.open(&folder.file("page.pdf", file));
        breaks::settle(&mut bench);
        bench
    };
    // The bytes of the window's walk and of its letters; 0 for one not held.
    let parts = |bench: &Bench| {
        let walk = bench.session.walk_held(bench.view());
        let walk = walk.and_then(|walk| walk.as_ref().ok());
        let walked = walk.map_or(0, |walk| walk.bytes());
        [walked, bench.view().letters.bytes()]
    };
    let stores = |bench: &Bench| -> u64 {
        let open = bench.session.documents.values();
        open.map(|open| open.kept.store_held()).sum()
    };
    let gauge = json!({ "id": crate::gauge::GAUGE });
    // The gauge used and put away, and what each later reclaim finds of the walk: whether it is dead.
    let unread = |bench: &mut Bench| {
        bench.run("tool.pick", gauge.clone());
        breaks::settle(bench);
        bench.run("tool.pick", json!({ "id": crate::HAND }));
        breaks::settle(bench);
        let held = parts(bench);
        assert!(
            held.iter().all(|bytes| *bytes > 0),
            "held at Normal: {held:?}"
        );
        let sum: u64 = held.iter().sum();
        assert_eq!(bench.session.kept_held(), stores(bench) + sum, "counted");
        let walk = bench.session.walk_held(bench.view()).expect("the walk");
        let weak: std::sync::Weak<Painted> = Arc::downgrade(walk.as_ref().unwrap().painted());
        let (sender, found) = std::sync::mpsc::channel();
        let sender = Mutex::new(sender);
        bench.session.set_reclaim(Some(Arc::new(move || {
            let _ = sender.lock().unwrap().send(weak.strong_count() == 0);
        })));
        found
    };
    let gone = |bench: &mut Bench, found: &std::sync::mpsc::Receiver<bool>, at: &str| {
        while found.try_recv().is_ok() {}
        bench.session.poll(&bench.jobs);
        assert_eq!(parts(bench), [0, 0], "{at}");
        assert_eq!(bench.session.kept_held(), stores(bench), "{at}: the count");
        let dead = found.recv_timeout(Duration::from_secs(20));
        assert_eq!(
            dead,
            Ok(true),
            "{at}: the reclaim comes after the walk's end"
        );
    };

    let mut bench = shown(&edges_pdf());
    let found = unread(&mut bench);
    bench.session.on_pressure(crate::Pressure::Warning);
    gone(&mut bench, &found, "warning");

    // Read by a tool, by a mode, by the engine's notes.
    type Reader<'a> = (&'a str, Vec<u8>, &'a dyn Fn(&mut Bench));
    let readers: [Reader; 3] = [
        ("a tool", edges_pdf(), &|bench| {
            bench.run("tool.pick", json!({ "id": crate::gauge::GAUGE }));
        }),
        ("a mode", edges_pdf(), &|bench| {
            bench.run("view.wireframe", json!({}));
        }),
        ("the notes", stray_layers_pdf(), &|bench| {
            let drawer = json!({ "id": crate::MESSAGES, "open": true });
            bench.run("window.drawer", drawer);
            bench.run("omitted.others", json!({ "shown": true }));
        }),
    ];
    for (what, file, read) in readers {
        let mut bench = shown(&file);
        read(&mut bench);
        breaks::settle(&mut bench);
        let started = bench.session.kept_walks_started();
        let held = parts(&bench);
        assert!(
            started == 1 && held[0] > 0,
            "{what}: the walk is in: {started} {held:?}"
        );
        bench.session.on_pressure(crate::Pressure::Critical);
        for _ in 0..3 {
            bench.session.poll(&bench.jobs);
        }
        assert_eq!(parts(&bench), held, "{what}: it stays");
        assert_eq!(bench.session.kept_walks_started(), started, "{what}");
        assert!(bench.session.kept_held() >= held.iter().sum(), "{what}");
    }

    // Over the limit at Normal, the store of a background document beside.
    let mut bench = shown(&edges_pdf());
    let (front, back) = (bench.window, bench.session.open_window());
    let path = folder.file("back.pdf", &pdf(&[[595, 842]]));
    let open = json!({ "path": path.to_str().unwrap() });
    bench.run_in(back, "file.open", open);
    breaks::settle(&mut bench);
    bench.session.set_front(front);
    let found = unread(&mut bench);
    let id = bench.session.views[&back].document.unwrap();
    let kept = bench.session.documents[&id].kept.clone();
    ifpdf_view_drawing::testing::fill_kept(&kept, 40 * MB);
    let limit = bench.session.kept_held() - 1;
    bench.session.set_kept_limit(limit);
    gone(&mut bench, &found, "over the limit");
    assert!(kept.held() >= 40 * MB, "the store stays");
}

/// The cells of a window's held need's tiles at `ppi`.
fn held_cells(bench: &Bench, ppi: u32) -> HashSet<(u32, u32)> {
    bench
        .view()
        .held
        .as_ref()
        .map_or_else(HashSet::new, |held| {
            held.tiles
                .iter()
                .filter(|tile| tile.key.ppi == ppi)
                .map(|tile| (tile.key.column, tile.key.row))
                .collect()
        })
}

/// composites follow the view. A job takes at most 32 held tiles, center-out
/// from the latest need's visible region; after a move, no job holds a cell outside the new
/// need. The move goes far, so the new need shares no cell: a shared cell found in memory makes
/// the new need the held one at once, and the left need's tiles would go unasked.
#[test]
fn composites_follow_the_view() {
    let (mut bench, stub, _folder) = tiles_bench("14-t-a2", &[[595, 842]]);
    let w = bench.window;
    bench.session.set_call_rule(crate::CallRule::Whole);
    bench.session.set_area(w, 1600.0, 1200.0, 1.0);
    bench.drain(&stub);
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    bench.drain(&stub);
    let ppi = bench.view().ppi();
    let raster = a4_raster(ppi);
    // A move to the page's foot: the ground stays, the need's cells are new; their tiles come,
    // and with no composite, no image and no further pass.
    stub.composites_gated.store(true, Ordering::SeqCst);
    let first = stub.calls();
    let composed = stub.composites();
    bench.run("view.pan", json!({ "dy": -2700.0 }));
    let visible = bench.view().visible(&Field::page(raster), ppi).unwrap();
    bench.poll_until(|s| {
        for index in first..stub.calls() {
            stub.open(index);
        }
        let view = s.view(w).unwrap();
        view.in_flight.is_none()
            && view
                .held
                .as_ref()
                .is_some_and(|held| crate::view::contains(held.need.region, visible))
    });
    let old = held_cells(&bench, ppi);
    let old_need = bench.view().held.as_ref().unwrap().need.region;
    assert!(old.len() > 32, "more held cells than a job takes");
    assert!(
        bench.session.running.len() == 1 && bench.session.stops(w, Kind::Composite).len() == 1,
        "the first job alone runs"
    );
    // The first job ends, its result not yet applied.
    bench.all_sent(&stub);
    let job: Vec<(u32, u32)> = stub
        .composed_keys(composed)
        .into_iter()
        .filter(|(key, _)| key.ppi == ppi)
        .map(|(key, _)| (key.column, key.row))
        .collect();
    assert_eq!(job.len(), 32, "the first job holds 32 cells");
    // Center-out: those meeting the visible region first, then by the squared distance of the
    // cell's center from the visible region's center.
    let half = f64::from(TILE_SIDE) / 2.0;
    let order = |&(column, row): &(u32, u32)| {
        let r = cell_region((column, row), raster);
        let meets = r.x < visible.x + visible.width
            && visible.x < r.x + r.width
            && r.y < visible.y + visible.height
            && visible.y < r.y + r.height;
        let dx = f64::from(column * TILE_SIDE) + half
            - (f64::from(visible.x) + f64::from(visible.width) / 2.0);
        let dy = f64::from(row * TILE_SIDE) + half
            - (f64::from(visible.y) + f64::from(visible.height) / 2.0);
        (u8::from(!meets), dx * dx + dy * dy)
    };
    let farthest = job
        .iter()
        .map(order)
        .fold((0, 0.0), |a, b| if b > a { b } else { a });
    for cell in old.iter().filter(|cell| !job.contains(cell)) {
        assert!(
            order(cell) >= farthest,
            "{cell:?} left out is nearer than a cell taken"
        );
    }
    // A move to the page's head: the new need shares no cell with the left one. Its poll
    // applies the first job, asks the new need (its call kept gated) and chooses the next job
    // by it, the left need still held.
    let after = stub.composites();
    bench.run("view.pan", json!({ "dy": 5000.0 }));
    let visible = bench.view().visible(&Field::page(raster), ppi).unwrap();
    let need = crate::view::asked(visible, raster);
    assert!(
        need.y >= old_need.y + old_need.height || need.y + need.height <= old_need.y,
        "the new need lies apart"
    );
    let cells = tile_cells(need, raster).unwrap();
    // The guard alone: a composite job that has not ended is work, so `Wait::polled` would never
    // fail earlier.
    let start = crate::hang_tests::start();
    loop {
        bench.session.poll(&bench.jobs);
        if bench.session.stops(w, Kind::Composite).is_empty() {
            break;
        }
        stub.open_composites();
        start.check("the composite jobs end");
        std::thread::sleep(Duration::from_millis(1));
    }
    for (key, _) in stub.composed_keys(after) {
        assert!(
            key.ppi != ppi || cells.contains(&(key.column, key.row)),
            "({}, {}) outside the new need is composed",
            key.column,
            key.row
        );
    }
    stub.composites_gated.store(false, Ordering::SeqCst);
    stub.open_all();
}

/// no image is made for a need the view left: its last composite job, gated
/// through the move, then applied with the left need held, makes no image of it.
#[test]
fn no_image_for_a_left_need() {
    let (mut bench, stub, _folder) = tiles_bench("14-t-a3", &[[595, 842]]);
    let w = bench.window;
    bench.session.set_call_rule(crate::CallRule::Whole);
    let first = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    let ppi = bench.view().ppi();
    let full = release_in_turn(&mut bench, &stub, first, |stub, index| {
        stub.call(index).1 == ppi && stub.max_k(index) > 1
    });
    bench.poll_until(|s| {
        s.stops(w, Kind::Ground).is_empty() && s.stops(w, Kind::Composite).is_empty()
    });
    stub.composites_gated.store(true, Ordering::SeqCst);
    bench.release(&stub, full);
    let tiles = bench.view().held.as_ref().unwrap().tiles.len();
    let composed = |s: &Session| {
        let view = s.view(w).unwrap();
        let held = view.held.as_ref().unwrap();
        held.tiles
            .iter()
            .filter(|tile| view.composites.contains_key(&tile.key))
            .count()
    };
    // The jobs before the last pass; the last one's gates shut.
    bench.poll_until(|s| {
        if tiles - composed(s) > 32 {
            stub.open_composites();
        }
        tiles - composed(s) <= 32 && s.stops(w, Kind::Composite).len() == 1
    });
    let shown = Arc::clone(bench.view().shown().unwrap());
    let need = bench.view().held.as_ref().unwrap().need.region;
    bench.run("view.pan", json!({ "dx": 2000.0 }));
    let raster = a4_raster(ppi);
    let visible = bench.view().visible(&Field::page(raster), ppi).unwrap();
    assert!(
        !crate::view::contains(need, visible),
        "the view left the need"
    );
    // The last job ends before the next poll, which applies it with the left need held.
    bench.all_sent(&stub);
    for _ in 0..20 {
        bench.session.poll(&bench.jobs);
    }
    assert!(
        Arc::ptr_eq(bench.view().shown().unwrap(), &shown),
        "no image of the left need"
    );
    stub.composites_gated.store(false, Ordering::SeqCst);
    stub.open_all();
}

/// each pixel cut once. A completed need smaller than its raster keeps its tile
/// pictures drawn, one per cell, over its image; a pan out of it seeds the next need with the
/// same pictures; a fit lets them go for its image.
#[test]
fn each_pixel_cut_once() {
    let (mut bench, stub, _folder) = tiles_bench("14-t-e1", &[[595, 842]]);
    let w = bench.window;
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    bench.drain(&stub);
    let ppi = bench.view().ppi();
    let raster = a4_raster(ppi);
    let held = bench.view().held.clone().unwrap();
    let cells = tile_cells(held.need.region, raster).unwrap();
    let pictures = tile_pictures(&bench.session, w, ppi);
    assert_eq!(
        pictures.len(),
        cells.len(),
        "a picture per cell of the need"
    );
    let shown = Arc::clone(bench.view().shown().unwrap());
    assert!(
        !bench
            .session
            .pictures(w)
            .iter()
            .any(|p| Arc::ptr_eq(p, &shown)),
        "not the shown image"
    );
    // A pan out of the need: its first poll keeps the shared cells' pictures.
    bench.run("view.pan", json!({ "dx": 800.0 }));
    let visible = bench.view().visible(&Field::page(raster), ppi).unwrap();
    assert!(
        !crate::view::contains(held.need.region, visible),
        "the view leaves the need"
    );
    let need = tile_cells(crate::view::asked(visible, raster), raster).unwrap();
    bench.session.poll(&bench.jobs);
    let after = tile_pictures(&bench.session, w, ppi);
    let mut shared = 0;
    for picture in &pictures {
        let cell = (picture.region.x / TILE_SIDE, picture.region.y / TILE_SIDE);
        if need.contains(&cell) {
            shared += 1;
            assert!(
                after.iter().any(|p| Arc::ptr_eq(p, picture)),
                "the shared {cell:?} keeps its picture"
            );
        }
    }
    assert!(shared > 0, "the needs share cells");
    // At fit: the image alone.
    bench.run("view.zoom.fit", json!({}));
    bench.drain(&stub);
    let pictures = bench.session.pictures(w);
    assert_eq!(pictures.len(), 1, "the fit's image alone");
    assert!(Arc::ptr_eq(&pictures[0], bench.view().shown().unwrap()));
}

/// a page's refusal says its sentence by the engine's code, which is not in it.
#[test]
fn a_page_not_drawn_is_told_without_the_engines_code() {
    let mut registrar = crate::Registrar::new();
    (registrar.add(&crate::ViewExtension)).expect("View's extension registers");
    let rows = [
        (
            "render.not_ready",
            "not supported yet: (a kind)",
            "This version of the program cannot draw the page: not supported yet: (a kind).",
        ),
        (
            "pdf.malformed",
            "pdf.malformed: no /Kids",
            "The page cannot be drawn: its data is damaged.",
        ),
        (
            "render.limit",
            "render.limit: memory: need 2, limit 1",
            "The page cannot be drawn: it is too large or too complex.",
        ),
        (
            "render.options",
            "render.options: no such depth",
            "The page cannot be drawn: no such depth.",
        ),
    ];
    for (code, message, says) in rows {
        let message = message.to_string();
        let error = super::draw_error(&DrawError::Refused { code, message });
        assert_eq!(error.get("code"), Some(code));
        let words = registrar
            .text_tables()
            .error(&crate::Language::ENGLISH, &error);
        assert_eq!(words, says);
    }
}

/// a part of the file's information that was not read says why in words, in the seven
/// texts of it and both languages; the engine's text only where no word fits. Without a word, as a
/// panic leaves none, it is that case.
#[test]
fn a_refusal_is_told_in_words() {
    let mut registrar = crate::Registrar::new();
    (registrar.add(&crate::ViewExtension)).expect("View's extension registers");
    let engines = "the engine's text";
    let refused = |code: &str| ifpdf_view_document::Refused {
        code: code.to_string(),
        message: engines.to_string(),
    };
    let rows = [
        (
            "pdf.unsupported",
            "it uses a part of PDF that is not supported yet",
            "в файле есть то, что пока не поддерживается",
        ),
        ("pdf.malformed", "the data is damaged", "данные повреждены"),
        (
            "pdf.limit",
            "it is too large or too complex",
            "файл слишком большой или слишком сложный",
        ),
        ("conform.guard", engines, engines),
    ];
    let texts = [
        "error-info-read",
        "info-refused",
        "ink-details-refused",
        "layers-info-refused",
        "layers-refused",
        "pages-boxes-refused",
        "fonts-refused",
        "error-structure-read",
        "error-comments-read",
        "comments-page-refused",
    ];
    let say = |language: &str, text: &str, args: Vec<(&'static str, String)>| {
        let language = crate::Language::new(language);
        (registrar.text_tables())
            .get(&language, &crate::TextKey::message(text), &args)
            .expect("a text")
    };
    for (code, english, russian) in rows {
        for text in texts {
            for (language, words) in [("en", english), ("ru", russian)] {
                let said = say(language, text, crate::error::refused_args(&refused(code)));
                assert!(said.contains(words), "{language}, {text}: {said}");
                let shown = words == engines;
                assert_eq!(said.contains(engines), shown, "{language}, {text}: {said}");
                assert!(!said.contains(code), "{language}, {text}: {said}");
            }
        }
    }
    let not_a_tree = [("reason", engines), ("why", "objects")];
    for language in ["en", "ru"] {
        let args = not_a_tree.map(|(name, value)| (name, value.to_string()));
        let said = say(language, "error-structure-read", args.to_vec());
        assert!(!said.contains(engines), "{language}: {said}");
    }
    let said = say("en", "fonts-refused", vec![("reason", engines.to_string())]);
    assert_eq!(said, format!("The fonts could not be read: {engines}"));
}

/// The timing log's events.
fn log(bench: &Bench) -> Vec<Arc<crate::timing::Event>> {
    bench.session.timing().events()
}

/// The ordinal of the last action of `command`.
fn action_a(bench: &Bench, command: &str) -> i64 {
    log(bench)
        .iter()
        .rev()
        .find(|e| e.name == "action" && e.text("command") == Some(command))
        .and_then(|e| e.int("a"))
        .unwrap_or_else(|| panic!("an action of {command}"))
}

/// The events named `name` of action `a`.
fn of(bench: &Bench, name: &str, a: i64) -> Vec<Arc<crate::timing::Event>> {
    log(bench)
        .into_iter()
        .filter(|e| e.name == name && e.int("a") == Some(a))
        .collect()
}

/// An action's `action.end`: its outcome and `by`.
fn ended(bench: &Bench, a: i64) -> Option<(String, Option<i64>)> {
    of(bench, "action.end", a)
        .first()
        .map(|e| (e.text("outcome").unwrap_or("").to_string(), e.int("by")))
}

/// An action's kind by its `view` line.
fn kind_of(bench: &Bench, a: i64) -> Option<String> {
    of(bench, "view", a)
        .first()
        .and_then(|e| e.text("kind").map(str::to_string))
}

/// An action's milestones: name, `t`, `k`.
fn milestones_of(bench: &Bench, a: i64) -> Vec<(String, f64, Option<i64>)> {
    of(bench, "milestone", a)
        .iter()
        .map(|e| (e.text("name").unwrap_or("").to_string(), e.t, e.int("k")))
        .collect()
}

/// actions and their jobs in the timing log.
#[test]
fn the_timing_log_holds_actions_and_their_jobs() {
    let (mut bench, stub, _folder) = tiles_bench("16-t-l1", &[[595, 842]]);
    bench.session.set_rough(false);
    let w = bench.window;
    // `file.open`, drained: kind `open`, its `view` line after its `document` line.
    let open = action_a(&bench, "file.open");
    let events = log(&bench);
    let at = |name: &str| {
        events
            .iter()
            .position(|e| e.name == name && e.int("a") == Some(open))
    };
    assert_eq!(kind_of(&bench, open).as_deref(), Some("open"));
    assert!(at("document") < at("view") && at("document").is_some());

    // Zoom A gated, zoom B before the release: A overtaken by B; A's gated job ends under A.
    let first = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    let a = action_a(&bench, "view.zoom.set");
    bench.poll_until(|_| stub.calls() > first);
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    let b = action_a(&bench, "view.zoom.set");
    bench.session.poll(&bench.jobs);
    assert_eq!(ended(&bench, a), Some(("overtaken".to_string(), Some(b))));
    let a_jobs: Vec<i64> = of(&bench, "job", a)
        .iter()
        .filter_map(|e| e.int("id"))
        .collect();
    bench.release(&stub, first);
    bench.drain(&stub);
    let gated = log(&bench)
        .into_iter()
        .rev()
        .find(|e| {
            e.name == "job.end"
                && e.get("engine_ms").is_some()
                && e.int("id").is_some_and(|id| a_jobs.contains(&id))
        })
        .expect("the gated job's end");
    assert_eq!(gated.int("a"), Some(a), "the gated job is A's");
    assert!(
        matches!(gated.text("outcome"), Some("stale" | "stopped")),
        "{gated:?}"
    );
    let b_jobs: Vec<i64> = of(&bench, "job", b)
        .iter()
        .filter_map(|e| e.int("id"))
        .collect();
    assert!(!b_jobs.is_empty());
    for end in log(&bench).iter().filter(|e| e.name == "job.end") {
        if end.int("id").is_some_and(|id| b_jobs.contains(&id)) {
            assert_eq!(end.int("a"), Some(b), "B's jobs are B's");
        }
    }
    // B drained: its milestones in order, `screen` at k 1, `sharp` at the full k, each after a
    // `job.end` of B.
    let reached = milestones_of(&bench, b);
    let names: Vec<&str> = reached.iter().map(|(n, _, _)| n.as_str()).collect();
    assert_eq!(names, ["first", "screen", "sharp", "settled"]);
    assert_eq!(reached[1].2, Some(1), "screen at k 1");
    let full_k = of(&bench, "job.end", b)
        .iter()
        .filter_map(|e| e.int("k"))
        .max();
    assert!(full_k > Some(1));
    assert_eq!(reached[2].2, full_k, "sharp at the full k");
    let b_end = of(&bench, "job.end", b)
        .iter()
        .map(|e| e.t)
        .fold(f64::INFINITY, f64::min);
    assert!(reached.iter().all(|(_, t, _)| *t >= b_end));
    assert_eq!(ended(&bench, b).map(|(o, _)| o).as_deref(), Some("done"));

    // Zoom C gated, then a drawer, the area it narrows and a save: each ends at once; C ends
    // done.
    let first = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    let c = action_a(&bench, "view.zoom.set");
    bench.poll_until(|_| stub.calls() > first);
    bench
        .registrar
        .give_points(&mut bench.session)
        .expect("the panels register");
    bench.run("window.drawer", json!({ "id": "view.pages" }));
    let drawer = action_a(&bench, "window.drawer");
    bench
        .session
        .set_area(w, 800.0 - crate::arrangement::DRAWER_WIDTH[0], 600.0, 1.0);
    let area = log(&bench)
        .iter()
        .rev()
        .find(|e| e.name == "area")
        .and_then(|e| e.int("a"))
        .expect("an area action");
    let saved = std::env::temp_dir().join(format!("ifpdf-16-t-l1-{}.jsonl", std::process::id()));
    bench.run("log.save", json!({ "path": saved.to_str().unwrap() }));
    let save = action_a(&bench, "log.save");
    for quick in [drawer, area, save] {
        assert_eq!(
            ended(&bench, quick).map(|(o, _)| o).as_deref(),
            Some("done")
        );
    }
    assert_eq!(ended(&bench, c), None, "C stays open");
    bench.poll_until(|session| !session.saving());
    let _ = std::fs::remove_file(&saved);
    bench.drain(&stub);
    assert!(
        milestones_of(&bench, c)
            .iter()
            .any(|(n, _, _)| n == "sharp")
    );
    assert_eq!(ended(&bench, c).map(|(o, _)| o).as_deref(), Some("done"));

    // The area it has: no action.
    let areas = log(&bench).iter().filter(|e| e.name == "area").count();
    bench
        .session
        .set_area(w, 800.0 - crate::arrangement::DRAWER_WIDTH[0], 600.0, 1.0);
    assert_eq!(
        log(&bench).iter().filter(|e| e.name == "area").count(),
        areas
    );

    // A pan by 64 pixels inside the held need: kind `pan`, no `first`, `screen` before any poll.
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    bench.drain(&stub);
    bench.run("view.pan", json!({ "dx": 64.0 }));
    let pan = action_a(&bench, "view.pan");
    assert_eq!(kind_of(&bench, pan).as_deref(), Some("pan"));
    let events = log(&bench);
    let start = events
        .iter()
        .position(|e| e.name == "action" && e.int("a") == Some(pan))
        .unwrap();
    let screen = events
        .iter()
        .position(|e| e.name == "milestone" && e.int("a") == Some(pan));
    assert!(
        screen.is_some() && events[start..].iter().all(|e| e.name != "poll"),
        "screen at the evaluation after the command"
    );
    assert_eq!(events[screen.unwrap()].text("name"), Some("screen"));
    bench.drain(&stub);
    assert!(
        !milestones_of(&bench, pan)
            .iter()
            .any(|(n, _, _)| n == "first")
    );

    // The second ink off: kind `ink`, `screen` = `sharp`.
    let ink = bench.view().inks().list()[1].name.clone();
    bench.run("ink.visible", json!({ "ink": ink, "on": false }));
    let off = action_a(&bench, "ink.visible");
    bench.drain(&stub);
    assert_eq!(kind_of(&bench, off).as_deref(), Some("ink"));
    let reached = milestones_of(&bench, off);
    let ms = |name: &str| {
        of(&bench, "milestone", off)
            .iter()
            .find(|e| e.text("name") == Some(name))
            .and_then(|e| e.ms("ms"))
    };
    assert!(
        ms("screen").is_some() && ms("screen") == ms("sharp"),
        "{reached:?}"
    );

    // The zoom it has: kind `none`, ended at once, no milestone.
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    let same = action_a(&bench, "view.zoom.set");
    assert_eq!(kind_of(&bench, same), None);
    assert_eq!(ended(&bench, same).map(|(o, _)| o).as_deref(), Some("done"));
    assert!(milestones_of(&bench, same).is_empty());

    // A turned view in a wide area, then a zoom: kind `zoom`, `screen` and `sharp` met over
    // the turned visible region (the unturned one is wider than the need asked).
    bench.session.set_area(w, 1600.0, 200.0, 1.0);
    bench.run("view.turn.clockwise", json!({}));
    bench.drain(&stub);
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    let turned = action_a(&bench, "view.zoom.set");
    bench.drain(&stub);
    assert_eq!(kind_of(&bench, turned).as_deref(), Some("zoom"));
    let names: Vec<String> = milestones_of(&bench, turned)
        .into_iter()
        .map(|(n, _, _)| n)
        .collect();
    assert!(names.contains(&"screen".to_string()) && names.contains(&"sharp".to_string()));
}



#[test]
fn the_timing_log_tells_what_held_a_need() {
    // A new page at a deep zoom: no picture of its whole page, so its ground holds a need.
    let (mut bench, stub, _folder) = tiles_bench("16-t-l1b", &[[595, 842], [595, 842]]);
    bench.session.set_call_rule(crate::CallRule::Whole);
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    bench.drain(&stub);
    bench.run("view.page.next", json!({}));
    let whole = |stub: &Stub, i: usize| {
        let (page, ppi, region) = stub.call(i);
        let side = |pt: f64| (pt * f64::from(ppi) / 72.0).ceil() as u32;
        let [width, height] = stub.page_size(page);
        let raster = (side(width), side(height));
        (region.x, region.y, region.width, region.height) == (0, 0, raster.0, raster.1)
    };
    let ground = release_in_turn(&mut bench, &stub, stub.calls(), whole);
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    bench.session.poll(&bench.jobs);
    // The log counts from the first skip, in the poll above: read after it, the time told is the
    // longer one whatever the machine does.
    let held = Instant::now();
    for _ in 0..4 {
        std::thread::sleep(Duration::from_millis(10));
        bench.session.poll(&bench.jobs);
    }
    let waited = held.elapsed().as_secs_f64() * 1000.0;
    bench.release(&stub, ground);
    bench.drain(&stub);
    let zoom = action_a(&bench, "view.zoom.set");
    let need = of(&bench, "need", zoom)
        .into_iter()
        .next()
        .expect("the zoom's need");
    assert_eq!(need.text("blocked"), Some("ground"));
    assert!(
        need.ms("blocked_ms").unwrap() >= waited,
        "held from the first skip"
    );


    let full = |ppi: u32| move |stub: &Stub, i: usize| stub.call(i).1 == ppi && stub.max_k(i) > 1;
    let (mut bench, stub, _folder, ppi) = split_bench("16-t-l1c", QUARTER);
    let gated = release_in_turn(&mut bench, &stub, stub.calls(), full(ppi));
    let job = log(&bench)
        .iter()
        .rev()
        .find(|e| e.name == "job" && e.text("kind") == Some("plates"))
        .and_then(|e| e.int("id"))
        .unwrap();
    bench.run("view.pan", json!({ "dx": 800.0 + f64::from(TILE_SIDE) }));
    bench.poll_until(|_| stub.canceled(gated));
    // The log counts from the stop, which is over: the time told is the longer one.
    let panned = Instant::now();
    std::thread::sleep(Duration::from_millis(20));
    let held = panned.elapsed().as_secs_f64() * 1000.0;
    bench.release(&stub, gated);
    bench.drain(&stub);
    let end = log(&bench)
        .into_iter()
        .find(|e| e.name == "job.end" && e.int("id") == Some(job))
        .expect("the stopped job's end");
    assert_eq!(end.text("outcome"), Some("stopped"));
    assert!(end.ms("stop_ms").unwrap() >= held);
}




#[test]
fn the_logs_time_never_goes_back_over_one_polls_results() {
    let folder = Folder::new("16-forward");
    let path = folder.file("a.pdf", &pdf(&[[595, 842]]));
    let stub = Stub::new(A4, true);
    // Two composite jobs held at their gates and the plates jobs beside them.
    let mut bench = Bench::new(stub.clone(), 4);
    let windows = [bench.window, bench.session.open_window()];
    for w in windows {
        bench.window = w;
        bench.session.set_area(w, 800.0, 600.0, 1.0);
        bench.open(&path);
    }
    bench.drain(&stub);
    stub.composites_gated.store(true, Ordering::SeqCst);
    for w in windows {
        bench.window = w;
        bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    }
    bench.poll_until(|s| {
        for index in 0..stub.calls() {
            stub.open(index);
        }
        s.running.len() == 2
            && s.running.iter().all(|job| job.kind == Kind::Composite)
            && windows
                .iter()
                .all(|w| s.running.iter().any(|job| job.window == *w))
    });
    let from = log(&bench).len();
    // Both end before the next poll takes them.
    stub.composites_gated.store(false, Ordering::SeqCst);
    bench.all_sent(&stub);
    bench.session.poll(&bench.jobs);
    let events = log(&bench);
    let taken = &events[from..];
    let ends = taken
        .iter()
        .filter(|e| e.name == "job.end" && e.text("kind") == Some("composite"))
        .count();
    assert_eq!(ends, 2, "one poll takes both: {taken:?}");
    assert!(
        taken.iter().any(|e| e.name == "placed"),
        "a result applied places pictures: {taken:?}"
    );
    for pair in events.windows(2) {
        assert!(
            pair[0].t <= pair[1].t,
            "t never decreases: {} at {} then {} at {}",
            pair[0].name,
            pair[0].t,
            pair[1].name,
            pair[1].t
        );
    }
}




#[test]
fn a_depth_from_the_disk_store_meets_sharp() {
    use ifpdf_view_drawing::{TILE_CACHE_BYTES, TILE_DISK_BYTES, TileCache, TileStore};

    let folder = Folder::new("16-store-sharp");
    let path = folder.file("a.pdf", &pdf(&[[595, 842]]));
    let tiles = folder.0.join("tiles");
    // A session over the cache folder, its file open and drawn.
    let session = |stub: &Arc<Stub>| {
        let mut bench = Bench::new(stub.clone(), 2);
        let store = TileStore::open(&tiles, TILE_DISK_BYTES).expect("the store opens");
        // The second session is to find the first one's tiles.
        bench.run("app.cache.free.disk", json!({ "on": false }));
        bench
            .session
            .set_tile_cache(TileCache::new(TILE_CACHE_BYTES, Some(store)));
        let w = bench.window;
        bench.session.set_area(w, 800.0, 600.0, 1.0);
        bench.open(&path);
        bench.drain(stub);
        bench
    };
    let sharp = |bench: &Bench, a: i64| {
        milestones_of(bench, a)
            .iter()
            .any(|(name, _, _)| name == "sharp")
    };
    let stub = Stub::new(A4, false);
    let mut first = session(&stub);
    first.run("view.zoom.set", json!({ "scale": 4.0 }));
    first.drain(&stub);
    let a = action_a(&first, "view.zoom.set");
    assert!(sharp(&first, a), "the depth drawn: sharp");
    first
        .session
        .tile_cache()
        .store()
        .expect("the store")
        .settle();
    drop(first);

    let stub = Stub::new(A4, false);
    let mut second = session(&stub);
    let calls = stub.calls();
    second.run("view.zoom.set", json!({ "scale": 4.0 }));
    second.drain(&stub);
    // The ground's quick tiles never reach the disk: its call is the only one.
    let ppi = second.view().ppi();
    assert!(
        (calls..stub.calls()).all(|index| stub.call(index).1 != ppi),
        "no engine call at the depth: the disk holds it"
    );
    let a = action_a(&second, "view.zoom.set");
    assert!(sharp(&second, a), "the depth from the disk: sharp");
    assert_eq!(
        ended(&second, a).map(|(outcome, _)| outcome).as_deref(),
        Some("done")
    );
}






#[test]
fn the_threads_classes_are_read_until_their_line() {
    static READ: Mutex<Vec<std::thread::ThreadId>> = Mutex::new(Vec::new());
    fn class() -> Option<&'static str> {
        READ.lock().unwrap().push(std::thread::current().id());
        Some("test")
    }
    crate::timing::set_class_reader(class);
    let (mut bench, stub, _folder) = tiles_bench("16-classes", &[[595, 842]]);
    bench
        .session
        .timing_mut()
        .set_classes(Some("interface"), Arc::new(Mutex::new(Vec::new())));
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    bench.drain(&stub);
    let threads: Vec<_> = log(&bench)
        .into_iter()
        .filter(|e| e.name == "threads")
        .collect();
    assert_eq!(threads.len(), 1, "one threads line");
    assert!(threads[0].get("composite").is_some(), "{:?}", threads[0]);
    let read = |composed: std::ops::Range<usize>| {
        let calls = stub.composed.lock().unwrap();
        let read = READ.lock().unwrap();
        (calls[composed].iter()).any(|call| read.contains(&call.thread))
    };
    let composed = stub.composites();
    assert!(read(0..composed), "read before the line");
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    bench.drain(&stub);
    let after = stub.composites();
    assert!(after > composed, "composite jobs ran");
    assert!(!read(composed..after), "no class read after the line");
}



#[test]
fn a_window_with_no_open_action_is_not_evaluated() {
    let (mut bench, stub, _folder) = tiles_bench("16-no-open", &[[595, 842]]);
    let w = bench.window;
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    bench.drain(&stub);
    let a = action_a(&bench, "view.zoom.set");
    assert!(ended(&bench, a).is_some(), "the zoom ended");
    let rasters = stub.rasters.load(Ordering::SeqCst);
    bench.session.evaluate(w, Instant::now());
    assert_eq!(
        stub.rasters.load(Ordering::SeqCst),
        rasters,
        "no raster asked"
    );
}

/// A reload goes beside the document shown: a zoom of that document settles and ends in the
/// meantime.
#[test]
fn a_reload_holds_no_action_open() {
    let (mut bench, stub, _folder) = tiles_bench("reload-action", &[[595, 842]]);
    let held = bench.hold(Kind::Reload, 1);
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    let a = action_a(&bench, "view.zoom.set");
    let start = crate::hang_tests::start();
    let mut alone = 0;
    while ended(&bench, a).is_none() {
        start.check("the zoom ends beside the reload");
        stub.open_all();
        bench.session.poll(&bench.jobs);
        // As `Wait::polled`, for which the held reload is work: two polls with nothing beside it.
        let session = &bench.session;
        let others = session.running.iter().any(|job| job.kind != Kind::Reload);
        let work = others || session.info_job.is_some() || session.wake_at().is_some();
        alone = if work { 0 } else { alone + 1 };
        assert!(alone < 2, "the reload alone runs, and the zoom is open");
        std::thread::sleep(Duration::from_millis(1));
    }
    let running = |job: &super::Running| job.kind == Kind::Reload;
    assert!(bench.session.running.iter().any(running), "still reloading");
    assert_eq!(ended(&bench, a), Some(("done".to_string(), None)));
    drop(held);
}

/// frames and the `shown-*` milestones. A frame begun before the poll that met
/// `screen` shows nothing of it; the next one, begun after, gives `shown-screen` at its end.
/// Frames carry the window's open action; in a window that reports frames the action ends
/// after `shown-sharp`, in one that never does at `settled`.
#[test]
fn frames_show_milestones_met_before_they_began() {
    use crate::timing::{Atlas, Paint, Parts};

    let (mut bench, stub, _folder) = tiles_bench("16-t-f1", &[[595, 842]]);
    let w = bench.window;
    let named = |bench: &Bench, a: i64, name: &str| {
        of(bench, "milestone", a)
            .into_iter()
            .find(|e| e.text("name") == Some(name))
    };
    // No frame reported yet: the zoom ends at `settled`.
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    let plain = action_a(&bench, "view.zoom.set");
    bench.drain(&stub);
    let settled = named(&bench, plain, "settled").expect("settled");
    let end = of(&bench, "action.end", plain);
    assert_eq!(end.first().map(|e| e.t), Some(settled.t), "ends at settled");

    // The window reports frames from now on.
    let now = Instant::now();
    bench
        .session
        .frame_drawn(w, (now, now), Parts::default(), None, Atlas::default());
    let first = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    let a = action_a(&bench, "view.zoom.set");
    bench.poll_until(|_| stub.calls() > first);
    // The poll that meets `screen`, bracketed by two instants around P.
    let mut started = crate::hang_tests::start();
    let (before, after) = loop {
        stub.open_all();
        let before = Instant::now();
        bench.session.poll(&bench.jobs);
        let after = Instant::now();
        if named(&bench, a, "screen").is_some() {
            break (before, after);
        }
        started.polled(&bench.session, "screen is met");
        std::thread::sleep(Duration::from_millis(1));
    };
    let tick = Duration::from_micros(10);
    let paint = Paint {
        pieces: 4,
        ..Paint::default()
    };
    bench.session.frame_drawn(
        w,
        (before - tick, after + tick),
        Parts::default(),
        Some(paint),
        Atlas::default(),
    );
    assert!(
        named(&bench, a, "shown-screen").is_none(),
        "a frame begun before P shows nothing of it"
    );
    let frames = log(&bench);
    let frame = frames.iter().rev().find(|e| e.name == "frame").unwrap();
    assert_eq!(frame.int("a"), Some(a), "the frame carries the open action");
    assert_eq!(frame.int("pieces"), Some(4));
    for field in [
        "event_ms",
        "scene_ms",
        "draw_ms",
        "screen_ms",
        "nodes",
        "told_ms",
    ] {
        assert!(frame.get(field).is_none(), "{field} with nothing drawn");
    }
    // the frame's parts by the renderer's two instants, three lengths.
    let (began, end) = (after + tick, after + 12 * tick);
    let parts = Parts {
        event: Some(began - 2 * tick),
        drawn: Some((began + tick, began + 4 * tick)),
        nodes: Some(5),
        told: Some(9 * tick),
        ..Parts::default()
    };
    bench
        .session
        .frame_drawn(w, (began, end), parts, None, Atlas::default());
    let frames = log(&bench);
    let frame = frames.iter().rev().find(|e| e.name == "frame").unwrap();
    for (field, ticks) in [
        ("event_ms", 2),
        ("scene_ms", 1),
        ("draw_ms", 3),
        ("screen_ms", 7),
        ("told_ms", 9),
    ] {
        let ms = frame.ms(field).expect(field);
        let expected = (ticks * tick).as_secs_f64() * 1000.0;
        assert!((ms - expected).abs() < 0.001, "{field}: {ms}");
    }
    assert_eq!(frame.int("nodes"), Some(5));
    let shown = named(&bench, a, "shown-screen").expect("shown-screen");
    let at = bench.session.timing().ms_at(end);
    assert!((shown.t - at).abs() < 0.001, "at the frame's end");
    // The frame's end was ahead of the present: the log's next lines come after it.
    while Instant::now() <= end {
        std::thread::sleep(Duration::from_micros(10));
    }

    // Drained: settled, but the action stays open until a frame shows `sharp`.
    bench.drain(&stub);
    assert!(named(&bench, a, "settled").is_some());
    assert!(ended(&bench, a).is_none(), "open until shown-sharp");
    let later = Instant::now() + tick;
    bench.session.frame_drawn(
        w,
        (later, later + tick),
        Parts::default(),
        None,
        Atlas::default(),
    );
    let sharp = named(&bench, a, "shown-sharp").expect("shown-sharp");
    let end = of(&bench, "action.end", a);
    assert_eq!(ended(&bench, a).map(|(o, _)| o).as_deref(), Some("done"));
    assert!(end.first().is_some_and(|e| e.t >= sharp.t));
}

/// the Timing Log drawer.
///
///
///
#[test]
fn the_timing_drawer_rows() {
    use crate::extension::{Content, Text};
    use crate::texts::Language;

    let (mut bench, stub, _folder) = tiles_bench("16-t-u1", &[[595, 842]]);
    let w = bench.window;
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    bench.drain(&stub);
    let first = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    let overtaken = action_a(&bench, "view.zoom.set");
    bench.poll_until(|_| stub.calls() > first);
    bench.run("view.zoom.fit", json!({}));
    assert_eq!(
        ended(&bench, overtaken).map(|(o, _)| o).as_deref(),
        Some("overtaken")
    );
    bench.drain(&stub);
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    bench.drain(&stub);
    // A window that reports frames, as in a drag: each pan stays open until a frame shows it,
    // so the next one overtakes it.
    let frame = |bench: &mut Bench| {
        let now = Instant::now();
        let atlas = crate::timing::Atlas::default();
        bench
            .session
            .frame_drawn(w, (now, now), crate::timing::Parts::default(), None, atlas);
    };
    frame(&mut bench);
    for _ in 0..5 {
        bench.run("view.pan", json!({ "dx": 40.0, "dy": 0.0 }));
    }
    let last_pan = action_a(&bench, "view.pan");
    bench.drain(&stub);
    std::thread::sleep(Duration::from_millis(1));
    frame(&mut bench);
    assert_eq!(
        ended(&bench, last_pan).map(|(o, _)| o).as_deref(),
        Some("done")
    );
    let summaries = bench.session.timing().summaries(w);
    let pan = summaries.first().expect("the last pan's row");
    assert_eq!(pan.a, last_pan as u64, "newest first");
    let content = crate::panels::timing(&crate::PanelView::new(&bench.session, w));
    let Content::List(items) = &content else {
        panic!("a list: {content:?}")
    };
    // A summary: no button and no toggle, at any depth.
    fn control(content: &Content) -> bool {
        match content {
            Content::Button { .. } | Content::Toggle { .. } => true,
            Content::List(items) | Content::Row { items, .. } => items.iter().any(control),
            _ => false,
        }
    }
    assert!(!items.iter().any(control), "{items:?}");
    let texts = bench.registrar.text_tables();
    fn resolve(texts: &crate::Texts, language: &Language, text: &Text) -> String {
        match text {
            Text::Key(key) => texts.get(language, key, &[]).expect("a text"),
            Text::Message { key, args } => texts.get(language, key, args).expect("a text"),
            Text::Plain(plain) => plain.clone(),
            Text::Join(parts) => parts.iter().map(|p| resolve(texts, language, p)).collect(),
        }
    }
    let lines = |language: &Language| -> Vec<String> {
        items
            .iter()
            .filter_map(|item| match item {
                Content::Label(text) => Some(resolve(texts, language, text)),
                Content::Button { label, .. } => {
                    Some(format!("[{}]", resolve(texts, language, label)))
                }
                _ => None,
            })
            .collect()
    };
    let seconds =
        |ms: Option<f64>| ms.map_or("—".to_string(), |ms| format!("{:.2}", ms / 1000.0));
    let title = |id: &'static str| {
        let key = crate::texts::TextKey::command_title(crate::CommandId::new(id));
        texts.get(&Language::ENGLISH, &key, &[]).expect("a title")
    };
    let (pan_title, zoom_title) = (title("view.pan"), title("view.zoom.set"));
    let english = lines(&Language::ENGLISH);
    let russian = lines(&Language::RUSSIAN);
    // Intro; the pans' row (title, times, repeated); the fit; the overtaken zoom; the
    // first zoom; the zoom before the pans.
    // The pans ran at the zoom set by `scale` 4: 400 %.
    assert_eq!(pan.zoom, 400.0);
    assert_eq!(
        english[1],
        format!("{pan_title} · 400 % · p. 1"),
        "{english:#?}"
    );
    assert_eq!(
        english[2],
        format!(
            "first {} · screen {} · sharp {} · shown {} s",
            seconds(pan.first),
            seconds(pan.screen),
            seconds(pan.sharp),
            seconds(pan.shown)
        )
    );
    assert_eq!(
        russian[2],
        format!(
            "первый фрагмент {} · всё окно {} · чётко {} · на экране {} с",
            seconds(pan.first),
            seconds(pan.screen),
            seconds(pan.sharp),
            seconds(pan.shown)
        )
        .replace('.', ",")
    );
    assert_eq!(english[3], "repeated: 5");
    assert_eq!(russian[3], "повторов: 5");
    let rows =
        |lines: &[String], title: &str| lines.iter().filter(|l| l.starts_with(title)).count();
    assert_eq!(
        rows(&english, &format!("{pan_title} ·")),
        1,
        "the pans are one row"
    );
    let marked: Vec<usize> = english
        .iter()
        .enumerate()
        .filter(|(_, line)| *line == "interrupted by the next action")
        .map(|(index, _)| index)
        .collect();
    assert_eq!(marked.len(), 1, "{english:#?}");
    assert_eq!(
        english[marked[0] - 2],
        format!("{zoom_title} · 200 % · p. 1"),
        "the overtaken zoom (scale 2) is marked: {english:#?}"
    );
    assert!(russian.contains(&"прервано следующим действием".to_string()));

    // A resize in Fit mode: an area action, its row titled
    // by its own text in both languages.
    bench.run("view.zoom.fit", json!({}));
    bench.drain(&stub);
    bench.session.set_area(w, 400.0, 300.0, 1.0);
    bench.drain(&stub);
    let rows = bench.session.timing().summaries(w);
    assert_eq!(rows.first().map(|row| row.command.clone()), Some(None));
    let content = crate::panels::timing(&crate::PanelView::new(&bench.session, w));
    let Content::List(items) = &content else {
        panic!("a list: {content:?}")
    };
    let Some(Content::Label(title)) = items.get(1) else {
        panic!("the area action's row: {items:?}")
    };
    let texts = bench.registrar.text_tables();
    assert!(
        resolve(texts, &Language::ENGLISH, title).starts_with("View area resized · "),
        "{title:?}"
    );
    assert!(
        resolve(texts, &Language::RUSSIAN, title)
            .starts_with("Изменён размер области просмотра · "),
        "{title:?}"
    );
}




#[test]
fn a_stale_timing_drawer_asks_one_wake_up() {
    let (mut bench, stub, _folder) = tiles_bench("16-wake", &[[595, 842]]);
    let w = bench.window;
    let build = |bench: &Bench| {
        let id = crate::panels::TIMING;
        let panel = bench.registrar.find_panel(id).expect("registered");
        panel.content(&crate::PanelView::new(&bench.session, w).of(id))
    };
    let before = Instant::now();
    build(&bench);
    let after = Instant::now();
    build(&bench);
    assert_eq!(
        bench.session.timing_mut().take_wake(),
        None,
        "content as new as the log"
    );
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    build(&bench);
    build(&bench);
    let wake = bench.session.timing_mut().take_wake().expect("a wake-up");
    let every = Duration::from_millis(250);
    assert!(
        before + every <= wake && wake <= after + every,
        "when 250 ms from the last build end"
    );
    bench.drain(&stub);
}

/// The `max_k` of the stub's calls from `from`.
fn asked_ks(stub: &Stub, from: usize) -> Vec<u8> {
    (from..stub.calls())
        .map(|index| stub.max_k(index))
        .collect()
}

/// Opens `path` in `window` (an area of 800 × 600 at scale 1) and drains.
fn open_in(bench: &mut Bench, stub: &Stub, window: WindowId, path: &Path) {
    bench.session.set_area(window, 800.0, 600.0, 1.0);
    bench.run_in(
        window,
        "file.open",
        json!({ "path": path.to_str().unwrap() }),
    );
    bench.poll_until(|s| s.view(window).and_then(|v| v.document()).is_some());
    bench.drain(stub);
}

/// Off and 2 × 2 through an opening, a pan and a zoom
/// back to a ppi held in memory: no call above the mode's ceiling; with Off no cell asked
/// twice; with 2 × 2 the quick call before the full one; the zoom back placed on its first poll
/// from memory, with no plates job, its held need at the ceiling.
#[test]
fn each_mode_asks_its_own_passes() {
    for (mode, ceiling) in [("off", 1_u8), ("2x2", 2)] {
        let folder = Folder::new(&format!("21-t-s1-{mode}"));
        let path = folder.file("a.pdf", &pdf(&[[595, 842]]));
        let stub = Stub::new(A4, true);
        let mut bench = Bench::new(stub.clone(), 2);
        bench.session.set_rough(false);
        let w = bench.window;
        bench.run("view.smoothing.set", json!({ "mode": mode }));
        open_in(&mut bench, &stub, w, &path);
        bench.session.set_call_rule(crate::CallRule::Tiles);
        let opening = asked_ks(&stub, 0);
        if ceiling == 2 {
            let first = |k: u8| opening.iter().position(|asked| *asked == k);
            assert!(
                matches!((first(1), first(2)), (Some(q), Some(f)) if q < f),
                "{mode}: the quick call before the full one: {opening:?}"
            );
        }
        bench.run("view.zoom.set", json!({ "scale": 4.0 }));
        bench.drain(&stub);
        bench.run("view.pan", json!({ "dx": 800.0 }));
        bench.drain(&stub);
        let asked = asked_ks(&stub, 0);
        assert!(
            asked.iter().all(|k| *k <= ceiling),
            "{mode}: no call above the ceiling: {asked:?}"
        );
        if ceiling == 1 {
            let mut cells = HashSet::new();
            for index in 0..stub.calls() {
                let (page, ppi, region) = stub.call(index);
                let raster = a4_raster(ppi);
                for cell in tile_cells(region, raster).unwrap() {
                    assert!(
                        cells.insert((page, ppi, cell)),
                        "{mode}: {cell:?} asked twice"
                    );
                }
            }
        }
        bench.run("view.zoom.fit", json!({}));
        bench.session.poll(&bench.jobs);
        assert_top(&bench, &stub, mode, |k| k == ceiling);
        assert!(
            !bench
                .session
                .running
                .iter()
                .any(|job| job.window == w && job.kind == Kind::Plates),
            "{mode}: the return waits for no plates job"
        );
        let held = bench.view().held.as_ref().expect("the held need");
        assert_eq!(held.need.max_k, ceiling, "{mode}: the held need");
        bench.drain(&stub);
    }
}

/// the switch draws the page again at the new k, keeping the ground's
/// image and tiles; back on, the k 4 tiles in memory show with no call.
///
#[test]
fn a_switch_draws_again_over_the_ground() {
    let (mut bench, stub, _folder) = tiles_bench_at("21-t-s2", &[[595, 842]], None);
    bench.run("app.smoothing", json!({ "mode": "4x4" }));
    let w = bench.window;
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    bench.drain(&stub);
    assert_eq!(bench.view().shown_k(), 4);
    let ground = bench
        .view()
        .ground
        .image
        .clone()
        .expect("the ground's image");
    assert!(!bench.view().ground.bridged);
    let calls = stub.calls();
    bench.run("view.smoothing", json!({}));
    bench.session.poll(&bench.jobs);
    assert!(
        !bench
            .session
            .running
            .iter()
            .any(|job| job.window == w && job.kind == Kind::Ground),
        "the ground is not asked again"
    );
    bench.drain(&stub);
    assert_eq!(bench.view().shown_k(), 1);
    assert_top(&bench, &stub, "off", |k| k == 1);
    let asked = asked_ks(&stub, calls);
    assert!(asked.iter().all(|k| *k == 1), "{asked:?}");
    let kept = bench
        .view()
        .ground
        .image
        .as_ref()
        .expect("the ground's image");
    assert!(Arc::ptr_eq(kept, &ground), "the same ground image");
    let calls = stub.calls();
    bench.run("view.smoothing", json!({}));
    bench.drain(&stub);
    assert_eq!(bench.view().shown_k(), 4);
    assert_eq!(stub.calls(), calls, "the k 4 tiles from memory");
}

/// the stored setting and the window's mode: a stored form without them
/// reads on, 2 × 2; `view.smoothing.set` sets the window alone,
/// `app.smoothing` the setting and the open windows; the switch the window alone; a new
/// window, an opening in
/// the same window, a mode set in an empty window and a layout reset (a 4 × 4 chosen, as 2 × 2
/// is the default and would read back unchanged).
#[test]
fn the_setting_and_the_windows_mode() {
    use crate::Arrangement;
    // (a)
    let mut stored: Value = serde_json::from_str(&Arrangement::defaults(&[]).to_json()).unwrap();
    let object = stored.as_object_mut().unwrap();
    for key in ["smoothing", "smoothing_grid"] {
        assert!(
            object.remove(key).is_none(),
            "{key}: only a choice is stored"
        );
    }
    let older = Arrangement::from_json(&stored.to_string()).unwrap();
    assert_eq!((older.smoothing, older.smoothing_grid), (true, 2));

    let folder = Folder::new("21-t-s3");
    let path = folder.file("a.pdf", &pdf(&[[595, 842]]));
    let second = folder.file("b.pdf", &pdf(&[[595, 842], [595, 842]]));
    let third = folder.file("c.pdf", &pdf(&[[595, 842], [595, 842], [595, 842]]));
    let stub = Stub::new(A4, true);
    let mut bench = Bench::new(stub.clone(), 2);
    let w = bench.window;
    let stored = |bench: &Bench, window: WindowId| {
        let start = bench.session.start_arrangement();
        let frame = bench.session.arrangement(window).unwrap();
        assert_eq!(
            (start.smoothing, start.smoothing_grid),
            (frame.smoothing, frame.smoothing_grid),
            "the frame's is the start's"
        );
        (start.smoothing, start.smoothing_grid)
    };
    // (b)
    bench.session.take_arrangement_change();
    bench.run("view.smoothing.set", json!({ "mode": "off" }));
    assert_eq!(bench.view().smoothing().ceiling(), 1);
    assert_eq!(stored(&bench, w), (true, 2), "the setting stays");
    assert!(
        bench.session.take_arrangement_change().is_none(),
        "no change"
    );
    // (h): `app.smoothing` sets the setting, for new windows, and the open
    // window's mode.
    let fourth = folder.file(
        "d.pdf",
        &pdf(&[[595, 842], [595, 842], [595, 842], [595, 842]]),
    );
    open_in(&mut bench, &stub, w, &fourth);
    bench.run("app.smoothing", json!({ "mode": "4x4" }));
    bench.drain(&stub);
    assert_eq!(bench.view().smoothing().ceiling(), 4, "it takes the mode");
    assert_eq!(stored(&bench, w), (true, 4));
    assert!(bench.session.take_arrangement_change().is_some(), "marked");
    // Another file: the open window's k 4 tiles of `fourth` are in memory now.
    let fifth = folder.file("e.pdf", &pdf(&[[595, 842]; 5]));
    let new = bench.session.open_window();
    let from = stub.calls();
    open_in(&mut bench, &stub, new, &fifth);
    let asked = asked_ks(&stub, from);
    assert!(
        asked.contains(&4) && asked.iter().all(|k| *k <= 4),
        "{asked:?}"
    );
    // (c)
    bench.session.set_start_arrangement(Arrangement {
        smoothing: false,
        smoothing_grid: 2,
        ..bench.session.start_arrangement().clone()
    });
    bench.session.set_map(false);
    let off = bench.session.open_window();
    assert_eq!(bench.session.view(off).unwrap().smoothing().ceiling(), 1);
    bench.run_in(off, "view.smoothing", json!({}));
    assert_eq!(bench.session.view(off).unwrap().smoothing().ceiling(), 2);
    assert_eq!(
        stored(&bench, off),
        (false, 2),
        "the switch leaves the setting"
    );
    assert!(bench.session.take_arrangement_change().is_none());
    // (d)
    bench.run("app.smoothing", json!({ "mode": "2x2" }));
    let two = bench.session.open_window();
    let from = stub.calls();
    open_in(&mut bench, &stub, two, &path);
    let asked = asked_ks(&stub, from);
    assert!(
        asked.contains(&2) && asked.iter().all(|k| *k <= 2),
        "{asked:?}"
    );
    // (e)
    bench.run_in(two, "view.smoothing", json!({}));
    let from = stub.calls();
    open_in(&mut bench, &stub, two, &second);
    let asked = asked_ks(&stub, from);
    assert!(
        !asked.is_empty() && asked.iter().all(|k| *k == 1),
        "{asked:?}"
    );
    // (f)
    let empty = bench.session.open_window();
    bench.run_in(empty, "view.smoothing.set", json!({ "mode": "2x2" }));
    let from = stub.calls();
    open_in(&mut bench, &stub, empty, &second);
    let asked = asked_ks(&stub, from);
    assert!(
        asked.contains(&2) && asked.iter().all(|k| *k <= 2),
        "{asked:?}"
    );
    // (g)
    bench.run_in(empty, "app.smoothing", json!({ "mode": "4x4" }));
    assert_eq!(stored(&bench, empty), (true, 4));
    bench.run_in(empty, "window.arrangement.reset", json!({}));
    assert_eq!(
        stored(&bench, empty),
        (true, 4),
        "a layout reset keeps the setting"
    );
    let next = bench.session.open_window();
    let from = stub.calls();
    open_in(&mut bench, &stub, next, &third);
    let asked = asked_ks(&stub, from);
    assert!(
        asked.contains(&4) && asked.iter().all(|k| *k <= 4),
        "{asked:?}"
    );
}

/// a new install and an old file with grid 4 (a form without `choices_only_all`)
/// both open a window at 2 × 2, its `max_k` 2, and the Settings window shows 2 × 2; 4 × 4
/// chosen after the old file is the window's 4 and the setting's.
#[test]
fn a_new_install_and_an_old_file_start_at_2x2() {
    use crate::{Arrangement, SettingsTab, SmoothingMode};
    let mut bench = Bench::new(Stub::new(A4, false), 1);
    let shown = |bench: &Bench, window: WindowId| {
        let tab = bench.session.settings_content(SettingsTab::View, None);
        let view = bench.session.view(window).unwrap().smoothing();
        (view.ceiling(), view.mode(), smoothing_chosen(&tab))
    };
    let two = (2, SmoothingMode::Grid2, Some(1));
    assert_eq!(shown(&bench, bench.window), two, "a new install");
    assert_eq!(SmoothingMode::default(), SmoothingMode::Grid2);
    let mut stored: Value = serde_json::from_str(&Arrangement::defaults(&[]).to_json()).unwrap();
    let object = stored.as_object_mut().unwrap();
    assert!(object.remove("choices_only_all").is_some());
    object.insert("smoothing_grid".into(), json!(4));
    let old = Arrangement::from_json(&stored.to_string()).unwrap();
    bench.session.set_start_arrangement(old.merge(&[]));
    let window = bench.session.open_window();
    assert_eq!(shown(&bench, window), two, "an old file with grid 4");
    bench.run("app.smoothing", json!({ "mode": "4x4" }));
    let window = bench.session.open_window();
    assert_eq!(
        shown(&bench, window),
        (4, SmoothingMode::Grid4, Some(2)),
        "4 × 4 chosen"
    );
}

/// Settings' Edge Smoothing reaches an open window: a window drawn at 2 × 2, then
/// `app.smoothing` 4 × 4: its ceiling is 4, its next full pass asks k 4 and no k above, and the
/// picture it ends with is of k 4 (catches: Settings not reaching open windows).
#[test]
fn the_setting_reaches_an_open_window() {
    let (mut bench, stub, _folder) = tiles_bench_at("94-t1", &[[595, 842]], None);
    assert_eq!(bench.view().smoothing().ceiling(), 2);
    assert_eq!(bench.view().shown_k(), 2);
    let from = stub.calls();
    bench.run("app.smoothing", json!({ "mode": "4x4" }));
    assert_eq!(bench.view().smoothing().ceiling(), 4);
    bench.drain(&stub);
    let asked = asked_ks(&stub, from);
    assert!(
        asked.contains(&4) && asked.iter().all(|k| *k <= 4),
        "{asked:?}"
    );
    assert_eq!(bench.view().shown_k(), 4);
}

/// the switch turned on takes the stored grid: the setting 4 × 4, the window set to
/// 2 × 2 from the View menu, switched off and on again, is at 4 × 4 (catches: the switch
/// restoring a stale grid).
#[test]
fn the_switch_turns_on_at_the_stored_grid() {
    use crate::Smoothing;
    let mut bench = Bench::new(Stub::new(A4, false), 1);
    bench.run("app.smoothing", json!({ "mode": "4x4" }));
    bench.run("view.smoothing.set", json!({ "mode": "2x2" }));
    bench.run("view.smoothing", json!({}));
    assert_eq!(bench.view().smoothing().ceiling(), 1, "off");
    bench.run("view.smoothing", json!({}));
    assert_eq!(bench.view().smoothing(), Smoothing { on: true, grid: 4 });
}

/// The cells of stub calls `from..` at `ppi` with `max_k`, each with the index of its first call.
fn cells_asked(
    stub: &Stub,
    from: usize,
    ppi: u32,
    max_k: u8,
    raster: (u32, u32),
) -> std::collections::HashMap<(u32, u32), usize> {
    let mut cells = std::collections::HashMap::new();
    for index in from..stub.calls() {
        let (_, at, region) = stub.call(index);
        if at == ppi && stub.max_k(index) == max_k {
            for cell in tile_cells(region, raster).unwrap() {
                cells.entry(cell).or_insert(index);
            }
        }
    }
    cells
}

/// (a) `app.piece` sets the call rule at once and the stored setting; a stored
/// fixed size sets the rule at start, a stored Auto leaves a rule set before. (b) Off, zoomed in:
/// under 256 every engine call asks one cell; under 1024 every call asks cells of one aligned
/// block of 1024, the first more than 4.
#[test]
fn the_piece_size_sets_the_call_rule() {
    use crate::{Arrangement, CallRule};

    let folder = Folder::new("21-t-p1");
    let path = folder.file("a.pdf", &pdf(&[[595, 842]]));
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 1);
    let w = bench.window;
    // (a)
    bench.session.take_arrangement_change();
    bench.run("app.piece", json!({ "size": "256" }));
    assert_eq!(bench.session.call_rule, CallRule::Blocks(256));
    assert_eq!(bench.session.start_arrangement().piece, 256);
    assert!(bench.session.take_arrangement_change().is_some(), "marked");
    bench.run("app.piece", json!({ "size": "auto" }));
    assert_eq!(bench.session.call_rule, CallRule::Measured);
    assert_eq!(bench.session.start_arrangement().piece, 0);
    let mut stored = Session::new(stub.clone());
    stored.set_start_arrangement(Arrangement {
        piece: 1024,
        ..Arrangement::defaults(&[])
    });
    assert_eq!(stored.call_rule, CallRule::Blocks(1024));
    let mut set = Session::new(stub.clone());
    set.set_call_rule(CallRule::Whole);
    set.set_start_arrangement(Arrangement::defaults(&[]));
    assert_eq!(set.call_rule, CallRule::Whole, "a stored Auto keeps it");
    // (b)
    bench.session.set_area(w, 800.0, 600.0, 1.0);
    bench.run("view.smoothing.set", json!({ "mode": "off" }));
    bench.open(&path);
    bench.drain(&stub);
    bench.run("app.piece", json!({ "size": "256" }));
    bench.drain(&stub);
    let from = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    bench.drain(&stub);
    let ppi = bench.view().ppi();
    let raster = (bench.view().shown_raster()).expect("drawn");
    assert!(
        raster.0 >= 8 * TILE_SIDE && raster.1 >= 8 * TILE_SIDE,
        "{raster:?}"
    );
    let at = |from: usize| -> Vec<Vec<(u32, u32)>> {
        (from..stub.calls())
            .filter(|index| stub.call(*index).1 == ppi)
            .map(|index| tile_cells(stub.call(index).2, raster).unwrap())
            .collect()
    };
    let calls = at(from);
    assert!(calls.len() > 1, "{calls:?}");
    assert!(calls.iter().all(|cells| cells.len() == 1), "{calls:?}");
    let from = stub.calls();
    bench.run("app.piece", json!({ "size": "1024" }));
    bench.drain(&stub);
    let calls = at(from);
    let block = |cells: &Vec<(u32, u32)>| {
        let (c, r) = cells[0];
        cells.iter().all(|(x, y)| (x / 4, y / 4) == (c / 4, r / 4))
    };
    assert!(!calls.is_empty() && calls.iter().all(block), "{calls:?}");
    assert!(calls[0].len() > 4, "{calls:?}");
}

/// A bench of one worker over a disk store, its file open in an area of 800 × 600 at scale 1
/// and drawn.
fn store_bench(
    name: &str,
    gated: bool,
    mode: Option<&str>,
) -> (Bench, Arc<Stub>, Folder, ifpdf_view_drawing::TileStore) {
    use ifpdf_view_drawing::{TILE_CACHE_BYTES, TILE_DISK_BYTES, TileCache, TileStore};

    let folder = Folder::new(name);
    let path = folder.file("a.pdf", &pdf(&[[595, 842]]));
    let stub = Stub::new(A4, gated);
    let mut bench = Bench::new(stub.clone(), 1);
    if let Some(mode) = mode {
        bench.run("view.smoothing.set", json!({ "mode": mode }));
    }
    let store = TileStore::open(&folder.0.join("tiles"), TILE_DISK_BYTES).expect("the store opens");
    bench
        .session
        .set_tile_cache(TileCache::new(TILE_CACHE_BYTES, Some(store.clone())));
    let w = bench.window;
    bench.session.set_area(w, 800.0, 600.0, 1.0);
    bench.open(&path);
    bench.drain(&stub);
    (bench, stub, folder, store)
}

/// In inches, a slanted line across a page near A4.
const LINE_DRAWING: &str = "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n1\n0\nENDSEC\n\
                            0\nSECTION\n2\nENTITIES\n0\nLINE\n8\n0\n10\n0\n20\n0\n11\n8\n21\n11\n\
                            0\nENDSEC\n0\nEOF\n";

/// `app.lineweight` draws a drawing again and no ordinary page, Auto by the display of
/// the window; a point on a drawing is read from the picture shown, again when the zoom, the choice or
/// the display changes it, and an area at the setting's ppi by the thinnest lines. Defects: an ordinary
/// PDF drawn again, or under another key; a window that keeps the old thickness until a zoom; a click on
/// a line that reads the ground; a held point that says ink where the zoom has left the ground.
#[test]
fn the_line_weight_is_of_drawings_alone() {
    let folder = Folder::new("line-weight");
    let drawing = folder.file("a.dxf", LINE_DRAWING.as_bytes());
    let ordinary = folder.file("a.pdf", &pdf(&[[595, 842]]));
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 1);
    (bench.registrar.give_points(&mut bench.session)).expect("View's points hold");
    let w = bench.window;
    open_in(&mut bench, &stub, w, &drawing);
    let opened = stub.call(stub.calls() - 1).1;
    let weights = |stub: &Stub| -> BTreeSet<u32> {
        (stub.calls.lock().unwrap().iter())
            .map(|c| c.lines.pixels())
            .collect()
    };
    assert_eq!(
        (weights(&stub), opened),
        (BTreeSet::from([2]), bench.view().ppi()),
        "Auto at 1"
    );
    let other = bench.session.open_window();
    open_in(&mut bench, &stub, other, &ordinary);
    assert!(bench.view().lines() && !bench.session.views[&other].lines());
    // Runs the command, or gives the area its scale, and tells the ppi and the weight of each call.
    let calls = |bench: &mut Bench, from: usize| -> BTreeSet<(u32, u32)> {
        bench.drain(&stub);
        let calls = stub.calls.lock().unwrap();
        let of = |call: &Call| (call.ppi, call.lines.pixels());
        calls[from..].iter().map(of).collect()
    };
    let run = |bench: &mut Bench, id: &str, settings: Value| {
        let from = stub.calls();
        bench.run(id, settings);
        calls(bench, from)
    };
    let weight = |bench: &mut Bench, width: &str| {
        run(bench, "app.lineweight", json!({ "width": width })) //
    };
    let on_scale = |bench: &mut Bench, scale: f64| {
        let from = stub.calls();
        bench.session.set_area(w, 800.0, 600.0, scale);
        calls(bench, from)
    };
    let zoom = |bench: &mut Bench, scale: f64| {
        run(bench, "view.zoom.set", json!({ "scale": scale })) //
    };
    let ppi = |bench: &Bench| bench.view().ppi();

    let before = bench.session.views[&other].picture_generation;
    let drawn = weight(&mut bench, "4");
    assert_eq!(drawn, BTreeSet::from([(ppi(&bench), 4)]));
    let after = bench.session.views[&other].picture_generation;
    assert_eq!(before, after, "the ordinary page");
    assert_eq!(
        weight(&mut bench, "auto"),
        BTreeSet::new(),
        "from the cache"
    );
    let drawn = on_scale(&mut bench, 2.0);
    assert_eq!(drawn, BTreeSet::from([(ppi(&bench), 4)]), "Auto at 2");
    assert_eq!(on_scale(&mut bench, 1.0), BTreeSet::new(), "from the cache");

    // The held point: the reading of the picture shown, and whether it is another than before.
    weight(&mut bench, "4");
    zoom(&mut bench, 2.0);
    let read = |bench: &Bench, what: &str| {
        let view = bench.view();
        let readings: Vec<u32> = view.meter().readings.iter().map(|r| r.ppi).collect();
        assert_eq!(readings, [view.ppi()], "{what}");
        view.meter_generation
    };
    let point = json!({ "page": 1, "x": 300.0, "y": 400.0, "add": false });
    let drawn = run(&mut bench, "meter.point", point);
    assert_eq!(drawn, BTreeSet::new(), "from the picture's own tile");
    let first = read(&bench, "a click");
    assert_ne!(ppi(&bench), bench.session.meter_ppi(w));
    zoom(&mut bench, 3.0);
    let zoomed = read(&bench, "after a zoom");
    assert!(zoomed > first, "read again after a zoom");
    let at = ppi(&bench);
    assert!(weight(&mut bench, "2").contains(&(at, 2)));
    let chosen = read(&bench, "after a choice");
    assert!(chosen > zoomed, "read again after a choice");
    // Under Auto a display of another scale: with the same pixels of the page, then with others.
    weight(&mut bench, "auto");
    let auto = read(&bench, "under Auto");
    bench.session.set_area(w, 400.0, 300.0, 2.0);
    zoom(&mut bench, 1.5);
    assert_eq!(ppi(&bench), at);
    let moved = read(&bench, "the same ppi");
    assert!(moved > auto, "read again for the weight alone");
    on_scale(&mut bench, 1.0);
    assert_ne!(ppi(&bench), at);
    assert!(read(&bench, "another ppi") > moved);

    weight(&mut bench, "3");
    let area = json!({
        "page": 1, "left": 300.0, "bottom": 400.0, "right": 310.0, "top": 410.0,
    });
    let setting = bench.session.meter_ppi(w);
    let drawn = run(&mut bench, "meter.area", area);
    assert_eq!(drawn, BTreeSet::from([(setting, 1)]), "an area");
}

/// under 24 ppi a drawing is asked up to twice finer than the
/// window's pixels, its lines as much thicker, as many pieces of it as the renderer holds; the ground
/// by its own ppi; the lens, a level ahead and a guest go by the window's pixels. Defects: an ordinary
/// page, a whole ppi or one from 24 up drawn by the new way; a page with holes on a large display; the
/// old thickness told as the finished picture; a weight for each event of a pinch; the page's notes
/// gone at each zoom.
#[test]
fn a_far_drawing_is_drawn_finer() {
    let folder = Folder::new("far-drawing");
    let drawing = "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n1\n0\nENDSEC\n\
                   0\nSECTION\n2\nENTITIES\n0\nLINE\n8\n0\n10\n0\n20\n0\n11\n270\n21\n160\n\
                   0\nENDSEC\n0\nEOF\n";
    let drawing = folder.file("a.dxf", drawing.as_bytes());
    let ordinary = folder.file("a.pdf", &pdf(&[[20_000, 12_000]]));
    let stub = Stub::new([20_000.0, 12_000.0], false);
    let mut bench = Bench::new(stub.clone(), 1);
    (bench.registrar.give_points(&mut bench.session)).expect("View's points hold");
    let empty = |name: &str| {
        let store = ifpdf_view_drawing::TileStore::open(&folder.0.join(name), 1 << 30).unwrap();
        ifpdf_view_drawing::TileCache::new(1 << 30, Some(store))
    };
    bench.session.set_tile_cache(empty("tiles"));
    bench.session.set_prepare(crate::Prepare::Off);
    let w = bench.window;
    open_in(&mut bench, &stub, w, &drawing);
    let (other, page) = (bench.session.open_window(), stub.calls());
    open_in(&mut bench, &stub, other, &ordinary);
    assert!(bench.view().lines() && !bench.session.views[&other].lines());

    // The ppi, the setting's pixels and the 16ths of the ratio of each call from the one numbered so.
    type Asked = BTreeSet<(u32, u32, u32)>;
    let asked = |from: usize| -> Asked {
        let calls = stub.calls.lock().unwrap();
        let of = |call: &Call| {
            let sixteenths = (call.lines.ratio() * 16.0) as u32;
            (call.ppi, call.lines.pixels(), sixteenths)
        };
        calls[from..].iter().map(of).collect()
    };
    let to = |bench: &mut Bench, window: WindowId, ppi: f64| {
        bench.run_in(window, "view.zoom.set", json!({ "scale": ppi / 72.0 }));
    };
    let zoom = |bench: &mut Bench, window: WindowId, ppi: f64| {
        let from = stub.calls();
        to(bench, window, ppi);
        bench.drain(&stub);
        asked(from)
    };
    // Those of the view's own picture alone, not of its ground.
    let own = |calls: Asked, ppi: u32| -> Vec<(u32, u32, u32)> {
        calls.into_iter().filter(|call| call.0 == ppi).collect()
    };

    // Fit and 2.6 are of one ppi there.
    zoom(&mut bench, other, 2.6);
    let ordinary = (asked(page), bench.session.views[&other].ppi());
    assert_eq!(
        ordinary,
        (BTreeSet::from([(3, 1, 16)]), 3),
        "an ordinary page"
    );
    for (ppi, finer, sixteenths) in [
        (2.6, 5, 31),
        (10.0, 10, 16),
        (23.04, 46, 32),
        (24.0, 24, 16),
        (30.5, 30, 16),
    ] {
        let calls = zoom(&mut bench, w, ppi);
        assert_eq!(bench.view().ppi(), finer, "at {ppi}");
        assert_eq!(own(calls, finer), [(finer, 2, sixteenths)], "at {ppi}");
    }

    // A large display: as many pieces as the renderer holds, at any place of the page.
    let sized = |bench: &mut Bench, [width, height]: [f64; 2], ppi: f64| {
        to(bench, w, ppi);
        bench.session.set_area(w, width, height, 1.0);
        let from = stub.calls();
        bench.session.pan(w, -700.0, -500.0);
        bench.drain(&stub);
        (bench.view().ppi(), asked(from))
    };
    let (ppi, calls) = sized(&mut bench, [3456.0, 2160.0], 23.04);
    assert_eq!((ppi, own(calls, ppi)), (29, vec![(29, 2, 20)]));
    let from = stub.calls();
    bench.session.pan(w, -1500.0, -700.0);
    bench.drain(&stub);
    assert_eq!(own(asked(from), 29), [(29, 2, 20)], "after a pan");
    let (ppi, calls) = sized(&mut bench, [6016.0, 3384.0], 10.4);
    assert_eq!((ppi, own(calls, ppi)), (19, vec![(19, 2, 29)]));
    let (ppi, calls) = sized(&mut bench, [6016.0, 3384.0], 23.04);
    assert_eq!((ppi, own(calls, ppi)), (23, vec![(23, 2, 16)]));
    bench.session.set_area(w, 800.0, 600.0, 1.0);

    // Two zooms of one ppi of the picture.
    zoom(&mut bench, w, 2.6);
    assert!(bench.session.on_screen(w));
    let from = stub.calls();
    to(&mut bench, w, 2.7);
    assert_eq!(bench.view().ppi(), 5);
    assert!(!bench.session.on_screen(w), "the old thickness");
    bench.poll_until(|session| session.on_screen(w));
    assert_eq!(asked(from), BTreeSet::from([(5, 2, 30)]));
    let weight = bench.view().shown_key.as_ref().map(|key| key.weight);
    let expected = bench.view().picture_drawn().lines;
    assert_eq!(weight, Some(expected), "of the picture shown");
    bench.drain(&stub);

    // A step there and back has the same tiles.
    zoom(&mut bench, w, 2.6);
    zoom(&mut bench, w, 5.2);
    assert_eq!(zoom(&mut bench, w, 2.6), BTreeSet::new(), "from the cache");

    // A pinch: few weights, each of which stops the call before it.
    let from = stub.calls();
    let mut ppi = 2.5;
    while ppi < 3.0 {
        zoom(&mut bench, w, ppi);
        ppi *= 1.005;
    }
    // The ground, of 4 ppi, apart.
    let pinched: Asked = asked(from).into_iter().filter(|c| c.0 != 4).collect();
    assert!((2..=7).contains(&pinched.len()), "{pinched:?}");

    // Beside the picture: the ground by its own ppi, a guest and the lens by the window's pixels.
    bench.session.set_area(w, 300.0, 200.0, 1.0);
    // Not by the calls: a ground may come from the cache.
    for (ppi, sixteenths, what) in [(2.6, 25, "shrunk"), (5.2, 16, "stretched")] {
        zoom(&mut bench, w, ppi);
        // A picture all from memory starts no job: its ground is asked at the next poll.
        bench.session.poll(&bench.jobs);
        bench.drain(&stub);
        let ground = bench.view().ground.held.as_ref().expect("a ground");
        let lines = ground.drawn.lines;
        assert_eq!(
            (ground.ppi, lines.ratio() * 16.0),
            (4, sixteenths.into()),
            "{what}"
        );
        assert_eq!(lines.pixels(), 2, "{what}");
    }
    // The notes of the page, of a picture and a ground both scaled, at once at the next zoom.
    bench.session.set_tile_cache(empty("other"));
    assert!(bench.session.page_notes(w, 1).is_none());
    let calls = zoom(&mut bench, w, 2.6);
    assert_eq!(calls, BTreeSet::from([(4, 2, 25), (5, 2, 31)]));
    to(&mut bench, w, 2.7);
    assert!(bench.session.page_notes(w, 1).is_some(), "the notes stay");
    bench.drain(&stub);
    zoom(&mut bench, w, 2.6);
    let shows = bench
        .session
        .answer_for_test(wire::Query::Shows { window: w.0 });
    let wire::Answer::Shows(Some(shows)) = shows else {
        panic!("nothing shown");
    };
    assert_eq!(shows.ppi, 2, "the window's pixels");
    let from = stub.calls();
    let at = bench
        .view()
        .user_point([150.0, 100.0])
        .expect("on the page");
    bench.session.set_deeper(w, Some((at, None, 3)));
    bench.drain(&stub);
    assert_eq!(asked(from), BTreeSet::from([(7, 2, 16)]), "the lens");
    bench.session.set_deeper(w, None);
    let (low, _) = level_ppis(&bench);
    let from = stub.calls();
    bench.session.set_prepare(crate::Prepare::Rest);
    bench.poll_until(|_| stub.calls() > from);
    bench.session.set_prepare(crate::Prepare::Off);
    bench.drain(&stub);
    assert_eq!(asked(from), BTreeSet::from([(low, 2, 16)]), "a level ahead");

    // One of 50 m, whose Fit is under 1 ppi, the least the engine draws.
    let stub = Stub::new([4_535.43, 141_732.28], false);
    let mut bench = Bench::new(stub.clone(), 1);
    (bench.registrar.give_points(&mut bench.session)).expect("View's points hold");
    let w = bench.window;
    open_in(&mut bench, &stub, w, &drawing);
    let view = bench.view();
    assert!(view.lines() && 72.0 * view.level() < 0.5);
    assert!(view.finer() && view.ppi() == 1, "shrunk smoothly");
}

/// a Piece Size choice redraws the window from scratch, serving no tile it did
/// not receive since, and ends its filter once sharp or failed; nothing is emptied.
#[test]
fn a_piece_choice_redraws_the_window() {
    let (mut bench, stub, _folder, store) = store_bench("21-t-r1", true, Some("4x4"));
    bench.session.set_rough(false);
    // A second ppi drawn and left; then the depth, a pan right and back.
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    bench.drain(&stub);
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    bench.drain(&stub);
    let ppi = bench.view().ppi();
    let raster = bench.view().shown_raster().expect("drawn");
    bench.run("view.pan", json!({ "dx": -600.0 }));
    bench.drain(&stub);
    bench.run("view.pan", json!({ "dx": 600.0 }));
    bench.drain(&stub);
    store.settle();
    let ground = bench
        .view()
        .ground
        .image
        .clone()
        .expect("the ground's image");
    let redraw = |bench: &mut Bench| {
        let from = stub.calls();
        let reads = store.reads();
        bench.run("app.piece", json!({ "size": "256" }));
        // (b)
        for _ in 0..2 {
            let pictures = bench.session.pictures(bench.window);
            assert!(
                pictures.len() == 1 && Arc::ptr_eq(&pictures[0], &ground),
                "the ground's image alone: {}",
                pictures.len()
            );
            bench.session.poll(&bench.jobs);
        }
        bench.drain(&stub);
        let visible = bench.view().held.as_ref().expect("held").need.visible;
        // (a)
        let quick = cells_asked(&stub, from, ppi, 1, raster);
        let full = cells_asked(&stub, from, ppi, 4, raster);
        for cell in tile_cells(visible, raster).unwrap() {
            assert!(
                matches!((quick.get(&cell), full.get(&cell)), (Some(q), Some(f)) if q < f),
                "{cell:?} asked at 1, then 4"
            );
        }
        assert_eq!(store.reads(), reads, "no disk read");
        let calls: Vec<_> = (from..stub.calls())
            .map(|index| (stub.call(index), stub.max_k(index)))
            .collect();
        calls
    };
    let first = redraw(&mut bench);
    // (e)
    assert_eq!(redraw(&mut bench), first, "again, the same calls");
    // (c) The tiles served; the composites the window kept before the redraw are gone with it:
    // the pan right's cells are composed again.
    let (calls, reads) = (stub.calls(), store.reads());
    let composed = stub.composites();
    let redrawn = bench.view().held.as_ref().expect("held").need.region;
    let redrawn: HashSet<(u32, u32)> = tile_cells(redrawn, raster).unwrap().into_iter().collect();
    bench.run("view.pan", json!({ "dx": -600.0 }));
    bench.drain(&stub);
    let right = bench.view().held.as_ref().expect("held").need.visible;
    let made: HashSet<(u32, u32)> = stub
        .composed_keys(composed)
        .iter()
        .filter(|(key, _)| key.ppi == ppi && key.k == 4)
        .map(|(key, _)| (key.column, key.row))
        .collect();
    let outside: Vec<(u32, u32)> = tile_cells(right, raster)
        .unwrap()
        .into_iter()
        .filter(|cell| !redrawn.contains(cell))
        .collect();
    assert!(!outside.is_empty());
    for cell in outside {
        assert!(made.contains(&cell), "{cell:?} composed again");
    }
    bench.run("view.pan", json!({ "dx": 600.0 }));
    bench.drain(&stub);
    assert_eq!(
        (stub.calls(), store.reads()),
        (calls, reads),
        "sharp: served"
    );
    // (d)
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    bench.drain(&stub);
    assert_eq!(
        (stub.calls(), store.reads()),
        (calls, reads),
        "nothing emptied"
    );
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    bench.drain(&stub);
    assert_eq!((stub.calls(), store.reads()), (calls, reads));
    // (f)
    let from = stub.calls();
    bench.run("app.piece", json!({ "size": "256" }));
    bench.poll_until(|_| stub.calls() > from && bench_in_flight(&stub));
    let stale = stub.calls() - 1;
    let (_, at, region) = stub.call(stale);
    assert_eq!((at, stub.max_k(stale)), (ppi, 1), "the redraw's first call");
    bench.run("app.piece", json!({ "size": "256" }));
    stub.open(stale);
    let number = u8::try_from(stale + 1).unwrap();
    // The guard alone: no poll, the tiles land by the job's own thread.
    let start = crate::hang_tests::start();
    let keys = loop {
        let keys: Vec<TileKey> = stub
            .numbers
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, n)| **n == number)
            .map(|(key, _)| *key)
            .collect();
        if !keys.is_empty()
            && keys
                .iter()
                .all(|key| bench.session.tile_cache().get(key).is_some())
        {
            break keys;
        }
        start.check("the stopped call's tiles land");
        std::thread::sleep(Duration::from_millis(1));
    };
    assert_eq!(keys.len(), tile_cells(region, raster).unwrap().len());
    bench.drain(&stub);
    let again = cells_asked(&stub, stale + 1, ppi, 1, raster);
    for key in &keys {
        assert!(
            again.contains_key(&(key.column, key.row)),
            "{key:?} not served"
        );
    }
    // (g)
    stub.mode.store(2, Ordering::SeqCst);
    bench.run("app.piece", json!({ "size": "256" }));
    bench.drain(&stub);
    assert!(
        matches!(&bench.view().state, DrawState::Refused(error) if error.code == "job.panicked"),
        "{:?}",
        bench.view().state
    );
    stub.mode.store(0, Ordering::SeqCst);
    let (calls, reads) = (stub.calls(), store.reads());
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    bench.drain(&stub);
    assert_eq!(
        (stub.calls(), store.reads()),
        (calls, reads),
        "failed: served"
    );
}





#[test]
fn a_piece_redraw_keeps_its_filter_through_a_trial_and_ends_it_at_a_stop() {
    use super::schedule::What;
    use crate::inks::DisplayColor;

    let (mut bench, stub, _folder, store) = store_bench("21-t-r1-h", true, Some("4x4"));
    let w = bench.window;
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    bench.drain(&stub);
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    bench.drain(&stub);
    let ppi = bench.view().ppi();
    let raster = bench.view().shown_raster().expect("drawn");
    store.settle();
    // (h)
    let (from, reads) = (stub.calls(), store.reads());
    bench.run("app.piece", json!({ "size": "256" }));
    bench.poll_until(|_| stub.calls() > from && bench_in_flight(&stub));
    assert_eq!(stub.max_k(from), 1, "the quick pass");
    bench.session.trial_start(w, "PANTONE 485 C");
    bench.session.trial_color(w, DisplayColor::Rgb([0, 255, 0]));
    bench.drain(&stub);
    let visible = bench.view().held.as_ref().expect("held").need.visible;
    let quick = cells_asked(&stub, from, ppi, 1, raster);
    let full = cells_asked(&stub, from, ppi, 4, raster);
    for cell in tile_cells(visible, raster).unwrap() {
        assert!(
            matches!((quick.get(&cell), full.get(&cell)), (Some(q), Some(f)) if q < f),
            "{cell:?} asked at 1, then 4, under the trial"
        );
    }
    assert_eq!(store.reads(), reads, "no disk read");
    assert!(matches!(
        bench
            .view()
            .shown_key
            .as_ref()
            .map(|key| (key.k, &key.what)),
        Some((4, What::Trial(..)))
    ));
    let calls = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    bench.drain(&stub);
    assert_eq!(
        (stub.calls(), store.reads()),
        (calls, reads),
        "sharp: served"
    );
    bench.session.trial_end(w);
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    bench.drain(&stub);
    // (i)
    let from = stub.calls();
    bench.run("app.piece", json!({ "size": "256" }));
    bench.poll_until(|_| stub.calls() > from && bench_in_flight(&stub));
    bench.session.stop_drawing(w);
    let (calls, reads) = (stub.calls(), store.reads());
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    bench.drain(&stub);
    assert_eq!(
        (stub.calls(), store.reads()),
        (calls, reads),
        "stopped: served"
    );
}



#[test]
fn the_clear_keeps_what_the_windows_show() {
    let (mut bench, stub, _folder, store) = store_bench("21-t-d1", false, None);
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    bench.drain(&stub);
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    bench.drain(&stub);
    store.settle();
    let cache = bench.session.tile_cache().clone();
    let before = cache.stats();
    assert!(
        before.bytes > before.pinned && store.used() > 0,
        "{before:?}"
    );
    let shown = Arc::clone(bench.view().shown.as_ref().expect("shown"));
    let id = bench.view().document().expect("a document");
    let open = bench.session.documents.get_mut(&id).expect("open");
    (open.around_bytes, open.around_capped) = (1, true);
    (open.map_bytes, open.map_capped) = (1, true);
    bench.run("app.cache.clear", json!({}));
    let open = &bench.session.documents[&id];
    // the shares of the ring and of the map begin anew, as the level's.
    assert_eq!((open.around_bytes, open.around_capped), (0, false));
    assert_eq!((open.map_bytes, open.map_capped), (0, false));
    store.settle();
    let after = cache.stats();
    assert!(after.pinned > 0 && after.bytes == after.pinned, "{after:?}");
    assert_eq!(store.used(), 0);
    assert!(Arc::ptr_eq(bench.view().shown.as_ref().unwrap(), &shown));
}

/// The choices of a tab's content: each its options and its chosen place, in their order.
fn choices(content: &crate::Content) -> Vec<(Vec<crate::Invocation>, Option<usize>)> {
    let mut out = Vec::new();
    let crate::Content::List(rows) = content else {
        return out;
    };
    for row in rows {
        let crate::Content::Setting { control, .. } = row else {
            continue;
        };
        match control.as_ref() {
            crate::Content::Choice {
                options, chosen, ..
            } => {
                let runs = options.iter().map(|(_, run)| run.clone());
                out.push((runs.collect(), *chosen));
            }
            crate::Content::Pick {
                options, chosen, ..
            } => {
                let runs = options.iter().map(|option| option.run.clone());
                out.push((runs.collect(), Some(*chosen)));
            }
            _ => {}
        }
    }
    out
}

/// The chosen place of the View tab's Edge Smoothing.
fn smoothing_chosen(view: &crate::Content) -> Option<usize> {
    let of = |(options, _): &(Vec<crate::Invocation>, _)| options[0].id == "app.smoothing";
    choices(view).into_iter().find(of)?.1
}

/// The controls of a tab's rows, in order.
fn controls(content: &crate::Content) -> Vec<crate::Content> {
    match content {
        crate::Content::List(rows) => rows
            .iter()
            .map(|row| match row {
                crate::Content::Setting { control, .. } => control.as_ref().clone(),
                other => panic!("{other:?}"),
            })
            .collect(),
        other => panic!("{other:?}"),
    }
}

/// the tabs in the window's order, by the ids `app.settings` takes.
#[test]
fn the_settings_tabs_in_their_order() {
    let bench = Bench::new(Stub::new(A4, false), 1);
    let ids: Vec<_> = (bench.session.settings_tabs().iter())
        .map(|(tab, _)| tab.id())
        .collect();
    let own = [
        "view",
        "color",
        "tools",
        "controls",
        "log",
        "memory",
        "methods",
        "extensions",
    ];
    assert_eq!(ids[..own.len()], own);
}

/// the rows of the two tabs the settings were sorted between, by their commands and in their order.
/// Defect: a row lost in the move, or standing twice.
#[test]
fn every_setting_stands_on_its_tab() {
    use crate::{Content, SettingsTab};
    let bench = Bench::new(Stub::new(A4, false), 1);
    let ids = |tab| -> Vec<String> {
        let runs = |control| match control {
            Content::Choice { options, .. } => options[0].1.id.clone(),
            Content::Pick { options, .. } => options[0].run.id.clone(),
            Content::Field { run, .. } => run.id,
            // No window is on a display.
            Content::Label(_) => "display".to_string(),
            other => format!("{other:?}"),
        };
        let rows = controls(&bench.session.settings_content(tab, None));
        rows.into_iter().map(runs).collect()
    };
    let view = [
        "app.language",
        "view.units",
        "app.files.new",
        "app.files.outside",
        "app.changed",
        "display",
        "app.smoothing",
        "app.lineweight",
        "app.process",
        "app.piece",
        "app.prepare",
    ];
    assert_eq!(ids(SettingsTab::View), view);
    let tools = [
        "meter.ppi",
        "differences.ppi",
        "app.deeper",
        "app.deeper.reticle",
    ];
    assert_eq!(ids(SettingsTab::Tools), tools);
}

/// (a) every option of every choice of every tab, run through the
/// registry, makes the content built again choose it; (b) a window switched Off leaves Edge
/// Smoothing at the stored 4 × 4; (c) a change made elsewhere is followed: `log.keep` the Log
/// tab's toggle, `meter.ppi` its field, the tab's one field;
/// (d) the in-use line in Russian: under 1 GB whole MB, above
/// it GB with a decimal comma.
#[test]
fn the_settings_tabs_follow_the_session() {
    use crate::session::settings::in_use;
    use crate::{Content, SettingsTab, Text};

    let mut bench = Bench::new(Stub::new(A4, false), 1);
    for tab in SettingsTab::ALL {
        let count = choices(&bench.session.settings_content(tab, None)).len();
        for at in 0..count {
            let (options, _) = choices(&bench.session.settings_content(tab, None))[at].clone();
            for (place, run) in options.iter().enumerate() {
                bench.run(&run.id, run.settings.clone());
                let now = choices(&bench.session.settings_content(tab, None));
                assert_eq!(now[at].1, Some(place), "{tab:?}: {run:?}");
            }
        }
    }
    bench.run("app.language", json!({ "language": "en" }));
    bench.run("app.smoothing", json!({ "mode": "4x4" }));
    // (b)
    bench.run("view.smoothing", json!({ "on": false }));
    let view = bench.session.settings_content(SettingsTab::View, None);
    assert_eq!(smoothing_chosen(&view), Some(2), "the stored 4 × 4");
    // (c)
    bench.run("log.keep", json!({ "on": false }));
    let log = bench.session.settings_content(SettingsTab::Log, None);

    assert!(matches!(
        controls(&log).first(),
        Some(Content::Toggle { on: false, run, .. }) if run.id == "log.keep"
    ));
    bench.run("meter.ppi", json!({ "ppi": 600 }));
    let fields: Vec<(String, Value, String)> =
        controls(&bench.session.settings_content(SettingsTab::Tools, None))
            .into_iter()
            .filter_map(|control| match control {
                Content::Field {
                    value, run, key, ..
                } => Some((run.id, value, key)),
                _ => None,
            })
            .collect();
    let field = |id: &str, value: u32, key: &str| (id.to_string(), json!(value), key.to_string());
    assert_eq!(fields, [field("meter.ppi", 600, "ppi")]);
    // (d)
    bench.run("app.language", json!({ "language": "ru" }));
    let Content::List(rows) = bench.session.settings_content(SettingsTab::Memory, None) else {
        panic!("a list");
    };
    let shown = rows.iter().any(|row| {
        let line = match row {
            Content::Setting { note, .. } => note.as_ref(),
            _ => None,
        };
        line == Some(&SettingNote::InSight(in_use(0, None)))
    });
    assert!(shown, "the in-use line");
    let texts = bench.registrar.text_tables();
    let (small, large) = (812 << 20, 3 << 29);
    for (memory, disk, expected) in [
        (
            large,
            Some(small),
            "Занято: 1,5 ГБ в памяти, 812 МБ на диске.",
        ),
        (
            small,
            Some(large),
            "Занято: 812 МБ в памяти, 1,5 ГБ на диске.",
        ),
        (small, None, "Занято: 812 МБ в памяти, кэша на диске нет."),
    ] {
        let Text::Message { key, args } = in_use(memory, disk) else {
            panic!("a message");
        };
        let line = texts.get(&crate::Language::RUSSIAN, &key, &args);
        assert_eq!(line.as_deref(), Some(expected));
    }
}

/// the setting Show Debug Panel. At the defaults the visible drawers hold neither
/// Timing Summary nor Debug and the Log tab's last row is its toggle, off, running `app.debug` on; that run, Debug
/// stands right after Quality Control, itself after Timing Summary, and the toggle
/// reads on, running it off.
#[test]
fn the_debug_setting() {
    use crate::{Content, SettingsTab};

    let mut bench = Bench::new(Stub::new(A4, false), 1);
    bench.registrar.give_points(&mut bench.session).unwrap();
    let w = bench.window;
    let drawers = |bench: &Bench| -> Vec<&'static str> {
        (bench.session.drawers_offered(w).iter())
            .map(|spec| spec.id)
            .collect()
    };
    let toggle =
        |bench: &Bench| match controls(&bench.session.settings_content(SettingsTab::Log, None))
            .pop()
        {
            Some(Content::Toggle { on, run, .. }) => (on, run),
            other => panic!("the last row's toggle: {other:?}"),
        };
    let shown = drawers(&bench);
    assert!(
        !shown.contains(&crate::DEBUG) && !shown.contains(&crate::TIMING),
        "hidden at the defaults: {shown:?}"
    );
    let (on, run) = toggle(&bench);
    assert!(!on, "off at the defaults");
    assert_eq!(
        (run.id.as_str(), &run.settings),
        ("app.debug", &json!({ "on": true }))
    );
    bench.run(&run.id, run.settings.clone());
    let shown = drawers(&bench);
    let timing = (shown.iter().position(|id| *id == crate::TIMING)).expect("Timing Summary");
    assert_eq!(shown[timing + 1..], [crate::DEBUG], "{shown:?}");
    let (on, run) = toggle(&bench);
    assert!(on, "the toggle follows the setting");
    assert_eq!(run.settings, json!({ "on": false }));
}

/// the Debug drawer's Defaults. At the defaults the button is disabled; each of the
/// choices alone enables it; `app.debug.defaults` sets them all, applied and stored, and redraws
/// the window only to give up a fixed piece size.
#[test]
fn the_debug_defaults() {
    use crate::Content;
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub, 1);
    let w = bench.window;
    bench
        .session
        .set_start_arrangement(crate::Arrangement::defaults(&[]));
    let enabled = |bench: &Bench| {
        let panel = bench.registrar.find_panel(crate::DEBUG).expect("Debug");
        let content = panel.content(&crate::PanelView::new(&bench.session, w).of(crate::DEBUG));
        let Content::List(items) = content else {
            panic!("a list: {content:?}")
        };
        items
            .iter()
            .find_map(|item| match item {
                Content::Button { run, enabled, .. } if run.id == "app.debug.defaults" => {
                    Some(*enabled)
                }
                _ => None,
            })
            .expect("Defaults")
    };
    assert!(!enabled(&bench), "at the defaults");
    let all = [
        ("app.piece", json!({ "size": "256" })),
        ("app.around", json!({ "size": "off" })),
        ("app.around.order", json!({ "order": "auto" })),
        ("app.deeper.map", json!({ "on": false })),
        ("app.guard", json!({ "on": false })),
    ];
    for chosen in [
        &all[..1],
        &all[1..2],
        &all[2..3],
        &all[3..4],
        &all[4..],
        &all[..],
    ] {
        for (id, settings) in chosen {
            bench.run(id, settings.clone());
        }
        assert!(enabled(&bench), "{chosen:?}");
        bench.session.take_arrangement_change();
        let redraws = bench.view().redraws;
        bench.run("app.debug.defaults", json!({}));
        assert!(!enabled(&bench), "after {chosen:?}");
        assert_eq!(bench.session.call_rule, crate::CallRule::Measured);
        assert_eq!(
            bench.session.around(),
            (crate::Around::Half, crate::RestOrder::Sharp)
        );
        assert!(bench.session.map_on(), "the map on again");
        assert!(bench.session.start_arrangement().guard, "protected again");
        let written = bench.session.take_arrangement_change().expect("stored");
        assert_eq!(
            (
                written.piece,
                &*written.around,
                &*written.rest_order,
                written.deeper_map
            ),
            (0, "half", "sharp", true)
        );
        let fixed = chosen.iter().any(|(id, _)| *id == "app.piece");
        assert_eq!(bench.view().redraws - redraws, u64::from(fixed));
    }
}

/// the Debug drawer's readouts. (a) Live: while A's zoom draws, line 5's calls
/// equal the action's `job.end` lines with `engine_ms` so far; (b) drained, the lines are the
/// row's, Timing Summary's and the log's; (c) a window B on the same file, Off and zoomed, reads
/// its own action and mode while A reads A's; (d) the kept readouts read in Russian have the comma.
#[test]
fn the_debug_readouts() {
    use crate::extension::{Content, Text};
    use crate::texts::Language;
    use crate::timing::Value;

    let (mut bench, stub, folder) = tiles_bench_at("126-t-d1", &[[595, 842]], Some("4x4"));
    bench.session.set_rough(false);
    let w = bench.window;
    // The lines' builder, read in English.
    let english = |bench: &Bench, window: WindowId| -> Vec<String> {
        let readouts = crate::session::debug::readouts(&bench.session, window);
        crate::panels::lines(bench.registrar.text_tables(), &Content::List(readouts))
    };
    let engine_calls = |bench: &Bench, a: i64| {
        (of(bench, "job.end", a).iter())
            .filter(|e| e.get("engine_ms").is_some())
            .count()
    };
    // The panel's form of the last `need` line's `mark` per `quick`, from the log alone.
    let pieces = |bench: &Bench, a: i64| -> String {
        let needs = of(bench, "need", a);
        let mark = |quick: bool| {
            let need = (needs.iter().rev()).find(|e| e.get("quick") == Some(&Value::Bool(quick)));
            need.map(|need| match need.get("mark") {
                Some(Value::Int(side)) => side.to_string(),
                Some(Value::Code(code)) => code.to_string(),
                _ => "probing".to_string(),
            })
        };
        let passes: Vec<String> = [(true, "screen"), (false, "sharp")]
            .into_iter()
            .filter_map(|(quick, word)| mark(quick).map(|mark| format!("{word} {mark}")))
            .collect();
        match passes.is_empty() {
            true => "Pieces: —".to_string(),
            false => format!("Pieces: {}", passes.join(" · ")),
        }
    };
    let seconds =
        |ms: Option<f64>| ms.map_or("—".to_string(), |ms| format!("{:.2} s", ms / 1000.0));
    let zoom = {
        let key = crate::texts::TextKey::command_title(crate::ZOOM_SET);
        let texts = bench.registrar.text_tables();
        texts.get(&Language::ENGLISH, &key, &[]).expect("a title")
    };

    // (a) One gated call let through while the zoom's action stays open.
    let first = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    let a = action_a(&bench, "view.zoom.set");
    bench.poll_until(|_| stub.calls() > first);
    bench.release(&stub, first);
    let mut start = crate::hang_tests::start();
    while engine_calls(&bench, a) == 0 {
        bench.session.poll(&bench.jobs);
        if engine_calls(&bench, a) > 0 {
            break;
        }
        start.polled(&bench.session, "the call's job.end");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(ended(&bench, a), None, "the zoom still draws");
    let calls = engine_calls(&bench, a);
    let live = english(&bench, w);
    assert_eq!(live.len(), 8, "eight lines during an action");
    assert!(
        live[4].starts_with(&format!("Calls: {calls} · engine, sum ")),
        "{calls} calls: {live:#?}"
    );

    // (b)
    bench.drain(&stub);
    bench.poll_until(|s| s.timing().last(w).is_some_and(|row| row.outcome.is_some()));
    let row = bench.session.timing().last(w).expect("A's row").clone();
    assert_eq!(row.a, a as u64, "A's zoom");
    assert!(row.engine_ms > 0.0, "the engine time summed, unrounded");
    let lines = english(&bench, w);
    let summary = bench.panel(w, crate::panels::TIMING);
    assert_eq!(lines[0], summary[1], "Timing Summary's action line");
    assert_eq!(lines[0], format!("{zoom} · 400 % · p. 1"));
    assert_eq!(lines[1], format!("First piece: {}", seconds(row.first)));
    assert_eq!(lines[2], format!("Screen: {}", seconds(row.screen)));
    assert_eq!(lines[3], format!("Sharp: {}", seconds(row.sharp)));
    let end = of(&bench, "action.end", a).pop().expect("A's action.end");
    let (end_calls, end_ms) = (end.int("calls").expect("calls"), end.ms("engine_ms"));
    assert_eq!(
        lines[4],
        format!("Calls: {end_calls} · engine, sum {}", seconds(end_ms))
    );
    assert_eq!(lines[5], pieces(&bench, a), "{lines:#?}");
    assert_eq!(lines.len(), 8, "eight lines after it");
    let bare = bench.session.open_window();
    assert_eq!(english(&bench, bare).len(), 8, "eight lines with no row");
    bench.session.close_window(bare);

    // (c) Window B on the same file, its smoothing Off, zoomed to 200 %.
    let b_window = bench.session.open_window();
    bench.session.set_area(b_window, 800.0, 600.0, 1.0);
    let path = folder.0.join("a.pdf");
    let open = json!({ "path": path.to_str().unwrap() });
    bench.run_in(b_window, "file.open", open);
    bench.poll_until(|s| s.view(b_window).and_then(|v| v.document()).is_some());
    bench.drain(&stub);
    bench.run_in(b_window, "view.smoothing.set", json!({ "mode": "off" }));
    bench.run_in(b_window, "view.zoom.set", json!({ "scale": 2.0 }));
    let b = action_a(&bench, "view.zoom.set");
    bench.drain(&stub);
    bench.poll_until(|s| (s.timing().last(b_window)).is_some_and(|row| row.outcome.is_some()));
    let content = |bench: &Bench, window: WindowId| {
        let panel = bench.registrar.find_panel(crate::DEBUG).expect("Debug");
        panel.content(&crate::PanelView::new(&bench.session, window).of(crate::DEBUG))
    };
    let chosen = |bench: &Bench, window: WindowId| match content(bench, window) {
        Content::List(items) => items.iter().find_map(|item| match item {
            Content::Choice { chosen, .. } => Some(*chosen),
            _ => None,
        }),
        other => panic!("a list: {other:?}"),
    };
    assert_eq!(chosen(&bench, w), Some(Some(2)), "A's 4 × 4");
    assert_eq!(chosen(&bench, b_window), Some(Some(0)), "B's Off");
    assert_eq!(english(&bench, w), lines, "A still reads A's action");
    let b_lines = english(&bench, b_window);
    assert_eq!(b_lines[0], format!("{zoom} · 200 % · p. 1"));
    assert_eq!(b_lines[5], pieces(&bench, b), "{b_lines:#?}");
    assert!(
        !b_lines[5].contains("screen"),
        "no quick pass: {b_lines:#?}"
    );

    // (d) The kept readouts, through the panel's content, in Russian with no new action.
    fn resolve(texts: &crate::Texts, language: &Language, text: &Text) -> String {
        match text {
            Text::Key(key) => texts.get(language, key, &[]).expect("a text"),
            Text::Message { key, args } => texts.get(language, key, args).expect("a text"),
            Text::Plain(plain) => plain.clone(),
            Text::Join(parts) => parts.iter().map(|p| resolve(texts, language, p)).collect(),
        }
    }
    let first_piece = |bench: &Bench| match content(bench, w) {
        Content::List(items) => {
            let notes: Vec<&Text> = (items.iter())
                .filter_map(|item| match item {
                    Content::Note(text) => Some(text),
                    _ => None,
                })
                .collect();
            let texts = bench.registrar.text_tables();
            resolve(texts, &Language::RUSSIAN, notes[1])
        }
        other => panic!("a list: {other:?}"),
    };
    let russian = first_piece(&bench);
    assert!(
        russian.contains(',') && !russian.contains('.'),
        "the language's form: {russian}"
    );



    let store = ifpdf_view_drawing::TileStore::open(&folder.0.join("tiles"), 1 << 30).unwrap();
    (bench.session).set_tile_cache(ifpdf_view_drawing::TileCache::new(1 << 30, Some(store)));
    bench.session.set_rest_order(crate::RestOrder::Sharp);
    let ring_lines = |bench: &Bench| {
        let (pan, last) = bench.session.around_readouts(w);
        let pan = pan.map_or("— / —".to_string(), |(s, n)| format!("{s} / {n}"));
        let last = last.map_or("— · —".to_string(), |(calls, engine)| {
            format!("{calls} · {}", seconds(Some(engine.as_secs_f64() * 1000.0)))
        });
        vec![
            format!("Last pan from the ring: pieces {pan}"),
            format!("Ring at rest: calls {last}"),
        ]
    };
    let kept = |bench: &Bench| match content(bench, w) {
        Content::List(items) => {
            let texts = bench.registrar.text_tables();
            (items.iter())
                .filter_map(|item| match item {
                    Content::Note(text) => Some(resolve(texts, &Language::ENGLISH, text)),
                    _ => None,
                })
                .collect::<Vec<String>>()
        }
        other => panic!("a list: {other:?}"),
    };
    // The zoom's action ends with the ring Off; the ring then runs at rest, in no action.
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    bench.drain(&stub);
    std::thread::sleep(Duration::from_millis(260));
    let before = kept(&bench);
    assert_eq!(&before[6..8], &ring_lines(&bench)[..], "no ring yet");
    bench.session.set_around(crate::Around::One);
    bench.drain(&stub);
    assert_eq!(
        &english(&bench, w)[6..],
        &ring_lines(&bench)[..],
        "the session's"
    );
    std::thread::sleep(Duration::from_millis(260));
    let after = kept(&bench);
    assert_eq!(
        &after[6..8],
        &ring_lines(&bench)[..],
        "after the ring: {before:#?}"
    );
    assert_ne!(after[7], before[7], "the ring moved line 8");
    bench.session.pan(w, -300.0, 0.0);
    bench.drain(&stub);
    let lines = english(&bench, w);
    assert_eq!(&lines[6..], &ring_lines(&bench)[..]);
    assert!(!lines[6].contains('—'), "a pan counted: {lines:#?}");


    assert_eq!(&kept(&bench)[8..], ["Drawn by: —", "Adapter: —"]);
    for (renderer, words) in [
        ("processor", "the processor"),
        ("window", "the processor, straight to the window"),
        ("card", "the graphics card"),
    ] {
        (bench.session.timing_mut()).set_graphics(crate::timing::Graphics {
            adapter: "Some Adapter 5".to_string(),
            kind: "virtual",
            backend: "dx12",
            renderer,
        });
        assert_eq!(
            &kept(&bench)[8..],
            [
                format!("Drawn by: {words}"),
                "Adapter: Some Adapter 5 (virtual)".to_string()
            ]
        );
    }
}

/// A bench of one A4 page at scale 8, the ground off, its quick pass's call (one, `Whole`)
/// asked under a rest of an hour.
fn rest_bench(name: &str) -> (Bench, Arc<Stub>, Folder, usize) {
    let folder = Folder::new(name);
    let path = folder.file("a.pdf", &pdf(&[[595, 842]]));
    let stub = Stub::new(A4, true);
    let mut bench = Bench::new(stub.clone(), 2);
    let w = bench.window;
    bench.session.set_ground(false);
    bench.session.set_area(w, 800.0, 600.0, 1.0);
    bench.open(&path);
    bench.poll_until(|s| s.view(w).and_then(|v| v.document()).is_some());
    bench.drain(&stub);
    bench.session.set_rest(Duration::from_secs(3600));
    let before = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    bench.poll_until(|_| stub.calls() > before);
    let quick = stub.calls() - 1;
    assert_eq!(stub.max_k(quick), 1, "the quick pass");
    (bench, stub, folder, quick)
}





#[test]
fn the_sharp_pass_waits_for_the_rest() {
    let (mut bench, stub, _folder, quick) = rest_bench("123-t-s1-a");
    let w = bench.window;
    bench.release(&stub, quick);
    bench.poll_until(|s| s.view(w).unwrap().shown_quick);
    for _ in 0..5 {
        bench.session.poll(&bench.jobs);
    }
    assert_eq!(stub.calls(), quick + 1, "(a) no full call before the rest");
    let moved = bench.view().moved.as_ref().unwrap().1;
    assert_eq!(
        bench.session.wake_at(),
        Some(moved + Duration::from_secs(3600)),
        "(d) the last move plus the rest"
    );

    let rest = Duration::from_millis(30);
    bench.session.set_rest(rest);
    std::thread::sleep(Duration::from_millis(40));
    bench.session.set_area(w, 760.0, 560.0, 1.0);
    bench.session.poll(&bench.jobs);
    assert!(
        bench.view().in_flight.is_none(),
        "(g) a resize inside the need waits again"
    );
    let moved = bench.view().moved.as_ref().unwrap().1;
    assert_eq!(bench.session.wake_at(), Some(moved + rest));

    std::thread::sleep(Duration::from_millis(40));
    bench.poll_until(|_| stub.calls() == quick + 2);
    assert!(stub.max_k(quick + 1) > 1, "(a) the full call at the rest");
    assert_eq!(bench.session.wake_at(), None, "(d) none once it started");
    bench.drain(&stub);
}

/// The session's rest ends now: after the last poll, which held its work back for a rest still
/// ahead, and before anything asks when to wake. The instant of that end.
pub(crate) fn rest_ends(session: &mut Session) -> Instant {
    let moved = session.session_rest().expect("a move") - session.rest;
    let over = Instant::now();
    session.set_rest(over - moved);
    over
}

/// Whether a wake-up is due at once.
pub(crate) fn wakes_now(session: &Session) -> bool {
    (session.wake_at()).is_some_and(|at| at <= Instant::now())
}

/// work that waits for the session's rest alone, which ends after the last poll and before
/// the question when to wake. The wake-up is due, its poll begins the work (`begun`), and then none
/// is due.
pub(crate) fn a_rest_unseen_wakes(
    session: &mut Session,
    jobs: &Jobs,
    begun: impl Fn(&Session) -> bool,
) {
    session.poll(jobs);
    assert!(!begun(session), "held back for the rest");
    let over = rest_ends(session);
    assert_eq!(session.wake_at(), Some(over), "the wake-up is due");
    session.poll(jobs);
    assert!(begun(session), "the work begins");
    assert!(!wakes_now(session), "nothing is due after it");
}

/// the rest ends after the poll that held the sharp pass back for it and before the
/// question when to wake. The wake-up is due; its poll asks the sharp pass, and then none is due.
#[test]
fn a_rest_over_since_the_last_poll_wakes_for_the_sharp_pass() {
    let (mut bench, stub, _folder, quick) = rest_bench("rest-over-sharp");
    let w = bench.window;
    bench.release(&stub, quick);
    bench.poll_until(|s| s.view(w).unwrap().shown_quick);
    let sharp = |session: &Session| {
        let asked = session.views[&w].in_flight.as_ref();
        asked.is_some_and(|need| need.max_k > 1)
    };
    a_rest_unseen_wakes(&mut bench.session, &bench.jobs, sharp);
    bench.drain(&stub);
}

/// The same for the ring and the level drawn ahead, and for the mark of a window that waits, whose
/// time is its own.
#[test]
fn a_time_over_since_the_last_poll_wakes_for_what_is_drawn_ahead() {
    let hour = Duration::from_secs(3600);
    let runs = |kind: Kind| move |s: &Session| s.running.iter().any(|job| job.kind == kind);

    let order = crate::RestOrder::Sharp;
    let (mut bench, stub, _folder, _store) = ring_bench("rest-over-ring", order, 1 << 30);
    bench.session.set_around(crate::Around::Off);
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    bench.drain(&stub);
    bench.session.set_rest(hour);
    bench.session.set_around(crate::Around::One);
    a_rest_unseen_wakes(&mut bench.session, &bench.jobs, runs(Kind::Around));
    bench.drain(&stub);

    let share = (520.0, 64, true);
    let (mut bench, stub, _folder, _store) =
        prepare_bench("rest-over-level", crate::Prepare::Off, share, |_| {});
    bench.drain(&stub);
    bench.session.set_rest(hour);
    bench.session.set_prepare(crate::Prepare::Rest);
    a_rest_unseen_wakes(&mut bench.session, &bench.jobs, runs(Kind::Prepare));
    bench.session.set_prepare(crate::Prepare::Off);
    bench.drain(&stub);

    let (mut bench, stub, _folder, _store) =
        prepare_bench("rest-over-mark", crate::Prepare::Open, share, |_| {});
    bench.session.poll(&bench.jobs);
    let since = bench.view().prepare.waits.expect("the window waits");
    let over = Instant::now();
    bench.session.set_prepare_mark(over - since);
    assert_eq!(bench.session.wake_at(), Some(over), "the mark's time");
    bench.session.poll(&bench.jobs);
    assert!(!wakes_now(&bench.session), "once");
    bench.session.set_prepare(crate::Prepare::Off);
    bench.drain(&stub);
}



#[test]
fn a_move_holds_the_pass_until_the_rest() {
    let (mut bench, stub, _folder, quick) = rest_bench("123-t-s2-b");
    let w = bench.window;
    bench.session.set_call_rule(crate::CallRule::Tiles);
    bench.session.set_rest(Duration::ZERO);
    stub.open(quick);
    let full = release_until(&mut bench, &stub, None, |stub, i| {
        i > quick && stub.max_k(i) > 1
    });
    bench.poll_until(|s| s.view(w).unwrap().held.as_ref().is_some_and(|h| !h.quick));
    bench.session.set_rest(Duration::from_secs(3600));
    bench.run("view.pan", json!({ "dx": -10.0 }));
    bench.session.poll(&bench.jobs);
    let calls = stub.calls();
    assert!(!stub.canceled(full), "the running call finishes");
    bench.release(&stub, full);
    for _ in 0..5 {
        bench.session.poll(&bench.jobs);
    }
    assert!(
        bench
            .view()
            .held
            .as_ref()
            .is_some_and(|held| !held.remaining.is_empty()),
        "the pass has cells left"
    );
    assert_eq!(stub.calls(), calls, "its next call waits for the rest");
    bench.session.set_rest(Duration::ZERO);
    bench.poll_until(|_| stub.calls() > calls);
    bench.drain(&stub);
}

/// a drag right after a zoom whose quick pass began with a block (f̂
/// 60, ĉ 80 ms) never waits for the rest, an hour here, while a cell of the screen misses. A pan
/// inside the need that uncovers no cell: the pass's next call comes and asks the screen; then
/// one that uncovers cells of the margin, which the quick pass, gone screen first, did not bring:
/// they come at k 1.
#[test]
fn a_drag_after_a_zoom_fills_the_screen() {
    let (mut bench, stub, _folder, ppi) = split_bench("25-t-d2", (0.06, 0.08));
    bench.session.set_rough(false);
    bench.session.set_rest(Duration::from_secs(3600));
    let block = stub.calls();
    bench.poll_until(|_| stub.calls() > block);
    let (screen, need) = screen_and_need(&bench);
    assert_eq!(call_cells(&stub, block).len(), 4, "a block of 512 first");
    bench.run("view.pan", json!({ "dx": 64.0 }));
    assert_eq!(
        screen_and_need(&bench),
        (screen.clone(), need),
        "the pan uncovers no cell"
    );
    bench.release(&stub, block);
    bench.poll_until(|_| stub.calls() > block + 1);
    let next = block + 1;
    assert_eq!((stub.call(next).1, stub.max_k(next)), (ppi, 1));
    assert!(
        call_cells(&stub, next).iter().any(|c| screen.contains(c)),
        "the next call asks the screen"
    );
    bench.drain(&stub);
    bench.run("view.pan", json!({ "dx": -128.0 }));
    let (screen, _) = screen_and_need(&bench);
    let held = bench.view().held.as_ref().unwrap();
    assert!(
        held.remaining.is_empty()
            && screen.iter().any(|cell| {
                !held
                    .tiles
                    .iter()
                    .any(|tile| (tile.key.column, tile.key.row) == *cell)
            }),
        "the pan uncovers cells the quick pass left out"
    );
    bench.drain(&stub);
    let held = bench.view().held.as_ref().unwrap();
    for cell in &screen {
        assert!(
            held.tiles
                .iter()
                .any(|tile| (tile.key.column, tile.key.row) == *cell && tile.key.k == 1),
            "the visible {cell:?} held at k 1"
        );
    }
    assert!(
        (block..stub.calls()).all(|i| stub.max_k(i) == 1),
        "no call above k 1 before the rest"
    );
}

/// an overlapping pan over cells whose k = 1 files are on
/// disk, as the ring writes them, one new cell left unseeded; the rest long; by cells (i) and by
/// one call (ii), a heavy page's way. The first job reads the seeded cells from disk and holds
/// their tiles, no engine call asks them, and no call before the rest is above k 1.
#[test]
fn a_pan_reads_the_ring() {
    for (name, rule) in [
        ("123-t-s3-i", crate::CallRule::Tiles),
        ("123-t-s3-ii", crate::CallRule::Whole),
    ] {
        let folder = Folder::new(name);
        let path = folder.file("a.pdf", &pdf(&[[595, 842]]));
        let stub = Stub::new(A4, true);
        let mut bench = Bench::new(stub.clone(), 2);
        bench.session.set_rough(false);
        let w = bench.window;
        let store = ifpdf_view_drawing::TileStore::open(&folder.0.join("tiles"), 1 << 30).unwrap();
        bench
            .session
            .set_tile_cache(ifpdf_view_drawing::TileCache::new(
                1 << 30,
                Some(store.clone()),
            ));
        bench.session.set_ground(false);
        bench.session.set_area(w, 800.0, 600.0, 1.0);
        bench.open(&path);
        bench.poll_until(|s| s.view(w).and_then(|v| v.document()).is_some());
        bench.drain(&stub);
        bench.session.set_call_rule(rule);
        bench.run("view.zoom.set", json!({ "scale": 8.0 }));
        bench.drain(&stub);
        store.settle();
        bench.session.set_rest(Duration::from_secs(3600));

        let ppi = bench.view().ppi();
        let document = bench
            .session
            .documents
            .values()
            .next()
            .unwrap()
            .document
            .clone();
        let raster = stub.raster(&document, 1, ppi).unwrap();
        let held: HashSet<(u32, u32)> =
            tile_cells(bench.view().held.as_ref().unwrap().need.region, raster)
                .unwrap()
                .into_iter()
                .collect();
        bench.session.pan(w, -700.0, 0.0);
        let visible = bench.view().visible(&Field::page(raster), ppi).unwrap();
        let drawn = bench.view().drawn();
        let new: Vec<(u32, u32)> = tile_cells(crate::view::asked(visible, raster), raster)
            .unwrap()
            .into_iter()
            .filter(|cell| !held.contains(cell))
            .collect();
        assert!(new.len() > 1 && new.len() < 60, "{} new cells", new.len());
        let seeded: HashSet<(u32, u32)> = new[..new.len() - 1].iter().copied().collect();
        let seeds: Vec<Arc<Tile>> = seeded
            .iter()
            .flat_map(|&(column, row)| {
                let request = PlatesRequest {
                    page: 1,
                    ppi,
                    region: tile_region(column, row, raster),
                    max_k: 1,
                    kept: None,
                    cancel: Cancel::new(),
                    drawn: drawn.clone(),
                    spots: None,
                    ceiling: 4,
                    rough: false,
                };
                testing::plates(document.hash(), raster, &request).unwrap()
            })
            .map(Arc::new)
            .collect();
        assert_eq!(seeds.len(), seeded.len());
        let queued = store.write_waiting(seeds, &Arc::default(), 1, &Cancel::new());
        assert_eq!(queued.unwritten, 0);
        store.settle();
        let (calls, reads) = (stub.calls(), store.reads());

        let region = crate::view::asked(visible, raster);
        bench.poll_until(|s| {
            s.view(w)
                .unwrap()
                .held
                .as_ref()
                .is_some_and(|held| held.need.region == region && !held.lookup)
        });
        assert_eq!(
            store.reads() - reads,
            seeded.len() as u64,
            "the seeded cells read from disk"
        );
        bench.poll_until(|_| stub.calls() > calls);
        for _ in 0..5 {
            bench.session.poll(&bench.jobs);
        }
        let asked: Vec<(u32, u32)> = (calls..stub.calls())
            .flat_map(|i| tile_cells(stub.call(i).2, raster).unwrap())
            .collect();
        assert!(
            asked.iter().all(|cell| !seeded.contains(cell)),
            "{name}: no call for a seeded cell: {asked:?}"
        );
        let view = bench.view();
        let held = view.held.as_ref().unwrap();
        assert!(held.quick);
        for cell in &seeded {
            assert!(
                held.tiles
                    .iter()
                    .any(|t| (t.key.column, t.key.row) == *cell && t.key.k == 1),
                "{name}: the seeded {cell:?} held"
            );
        }
        bench.drain(&stub);
        assert!(
            (calls..stub.calls()).all(|i| stub.max_k(i) == 1),
            "{name}: no call above k 1 before the rest"
        );
    }
}

/// A bench of one A4 page at fit in 520 × 520 (one screen passes the need's margin of up to 511
/// pixels on every side), the ground off, a disk store of `bound` bytes (none at 0), the ring 1
/// and `order` at a rest of 0.
fn ring_bench(
    name: &str,
    order: crate::RestOrder,
    bound: u64,
) -> (
    Bench,
    Arc<Stub>,
    Folder,
    Option<ifpdf_view_drawing::TileStore>,
) {
    let folder = Folder::new(name);
    let path = folder.file("a.pdf", &pdf(&[[595, 842]]));
    let stub = Stub::new(A4, true);
    let mut bench = Bench::new(stub.clone(), 2);
    let w = bench.window;
    let store = (bound > 0)
        .then(|| ifpdf_view_drawing::TileStore::open(&folder.0.join("tiles"), bound).unwrap());
    bench
        .session
        .set_tile_cache(ifpdf_view_drawing::TileCache::new(1 << 30, store.clone()));
    bench.session.set_ground(false);
    bench.session.set_area(w, 520.0, 520.0, 1.0);
    bench.folder = Some(folder.clone());
    bench.open(&path);
    bench.poll_until(|s| s.view(w).and_then(|v| v.document()).is_some());
    bench.drain(&stub);
    bench.session.set_around(crate::Around::One);
    bench.session.set_rest_order(order);
    (bench, stub, folder, store)
}

/// no work ahead of the document shown runs beside the making of another's PDF.
#[test]
fn nothing_is_made_ahead_beside_a_making() {
    let order = crate::RestOrder::Auto;
    let (mut bench, stub, _folder, _store) = ring_bench("ahead-making", order, 1 << 30);
    let w = bench.window;
    bench.session.set_around(crate::Around::Off);
    bench.session.set_prepare(crate::Prepare::Off);
    bench.session.set_map(false);
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    bench.drain(&stub);
    bench.session.set_around(crate::Around::One);
    bench.session.set_prepare(crate::Prepare::Rest);
    bench.session.set_map(true);
    let may = |bench: &Bench| {
        let session = &bench.session;
        [
            session.around_ready(w),
            session.prepare_may(w),
            session.map_own(w, true),
        ]
    };
    assert_eq!(may(&bench), [true; 3]);
    bench.session.views.get_mut(&w).unwrap().coming = Coming::Makes;
    assert_eq!(may(&bench), [false; 3]);
}

/// after a short pan, with every cell but the new column at the full k,
/// the sharp pass's estimate counts the new column only: less than the whole need's, and none
/// with every cell at the full k.
#[test]
fn the_sharp_estimate_counts_the_cells_left() {
    let (mut bench, _stub, _folder, _store) = ring_bench("123-p2-t-s2", crate::RestOrder::Auto, 0);
    let w = bench.window;
    let view = bench.session.views.get(&w).unwrap();
    let held = view.held.clone().unwrap();
    let id = view.document.unwrap();
    let ceiling = view.ceiling();
    let need = held.need.clone();
    // Three calls at each pass key teach the split rule an estimate with a cost per cell.
    let marks = &mut bench.session.documents.get_mut(&id).unwrap().marks;
    for max_k in [ceiling, 1] {
        for (pixels, ms) in [(1 << 18, 50), (1 << 18, 40), (1 << 21, 200)] {
            let call = (pixels, Duration::from_millis(ms));
            marks.record(
                (need.page, max_k, need.ppi),
                call,
                None,
                false,
                need.region,
                need.field.sheet,
            );
        }
    }
    let cells = need.cells();
    let last = cells.iter().map(|cell| cell.0).max().unwrap();
    assert!(
        cells.iter().any(|cell| cell.0 != last),
        "more than one column"
    );
    let template = held.tiles[0].clone();
    let panned = |left: &dyn Fn((u32, u32)) -> bool| {
        let mut held = held.clone();
        held.quick = true;
        held.tiles = (cells.iter())
            .map(|&(column, row)| {
                let k = if left((column, row)) { 1 } else { 2 };
                let key = TileKey {
                    column,
                    row,
                    k,
                    ..template.key
                };
                Arc::new(Tile {
                    key,
                    ..(*template).clone()
                })
            })
            .collect();
        held
    };
    let view = bench.session.views.get(&w).unwrap();
    let estimate = |held: &crate::view::Held| bench.session.sharp_estimate(view, held).unwrap();
    let column = estimate(&panned(&|cell| cell.0 == last));
    let whole = estimate(&panned(&|_| true));
    assert!(
        column > 0.0 && column < whole,
        "{column} s for the column, {whole} s for all"
    );
    assert_eq!(estimate(&panned(&|_| false)), 0.0, "none left");
}

/// Whether two regions share a pixel.
fn overlap(a: Region, b: Region) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

/// The kind of the stub's call `index` against the held need of `window`: `q` at k 1 meeting
/// the need, `r` at k 1 outside it (the ring's), `s` above k 1.
fn call_kind(bench: &Bench, window: WindowId, stub: &Stub, index: usize) -> char {
    let need = bench.session.view(window).unwrap().held.as_ref().unwrap();
    match stub.max_k(index) {
        1 if overlap(stub.call(index).2, need.need.region) => 'q',
        1 => 'r',
        _ => 's',
    }
}

/// Polls until the stub's call `index` comes; its index.
fn call_comes(bench: &mut Bench, stub: &Stub, index: usize) -> usize {
    bench.poll_until(|_| stub.calls() > index);
    index
}




#[test]
fn the_ring_draws_at_rest() {
    for (order, name) in [
        (crate::RestOrder::Ring, "123-t-s1-b-ring"),
        (crate::RestOrder::Sharp, "123-t-s1-b-sharp"),
    ] {
        let (mut bench, stub, _folder, store) = ring_bench(name, order, 1 << 30);
        let store = store.unwrap();
        let w = bench.window;
        let before = stub.calls();
        bench.run("view.zoom.set", json!({ "scale": 8.0 }));
        bench.drain(&stub);
        store.settle();
        let kinds: String = (before..stub.calls())
            .map(|i| call_kind(&bench, w, &stub, i))
            .collect();
        let ring = kinds.matches('r').count();
        assert!(ring >= 2, "{order:?}: the ring's calls {kinds}");
        let want = match order {
            crate::RestOrder::Ring => format!("q{}s", "r".repeat(ring)),
            _ => format!("qs{}", "r".repeat(ring)),
        };
        assert_eq!(kinds, want, "(b) {order:?}");

        let ppi = bench.view().ppi();
        let document = bench
            .session
            .documents
            .values()
            .next()
            .unwrap()
            .document
            .clone();
        let raster = stub.raster(&document, 1, ppi).unwrap();
        let options = bench.view().layers.choice.options();
        for i in (before..stub.calls()).filter(|&i| call_kind(&bench, w, &stub, i) == 'r') {
            for (column, row) in tile_cells(stub.call(i).2, raster).unwrap() {
                let key = TileKey {
                    hash: document.hash(),
                    options,
                    page: 1,
                    ppi,
                    k: 1,
                    column,
                    row,
                };
                assert!(store.has(&key), "(c) {column},{row} on disk");
                assert!(
                    bench.session.cache.get(&key).is_none(),
                    "(c) {column},{row} not in memory"
                );
            }
        }
    }
}

/// the status line goes by the visible cells, whatever call runs: none over the ring's
/// call or the margin's with the window sharp, "Drawing…" while the window has a quick picture, or
/// one of another smoothing, or a sharp cell to come.
#[test]
fn the_status_goes_by_what_the_window_shows() {
    let drawing = Some("status-drawing");
    for (order, name, status) in [
        (crate::RestOrder::Sharp, "status-ring-sharp", None),
        (crate::RestOrder::Ring, "status-ring-first", drawing),
    ] {
        let (mut bench, stub, _folder, _store) = ring_bench(name, order, 1 << 30);
        let w = bench.window;
        let from = stub.calls();
        bench.run("view.zoom.set", json!({ "scale": 8.0 }));
        for index in from.. {
            call_comes(&mut bench, &stub, index);
            if call_kind(&bench, w, &stub, index) == 'r' {
                break;
            }
            stub.open(index);
        }
        assert!(bench.session.on_screen(w) && bench.session.busy());
        assert_eq!(bench.view().draw_status(), status, "{order:?}");
    }

    // The margin of the sharp pass, after the window's cells.
    let (mut bench, stub, _folder) = tiles_bench_at("status-margin", &[[595, 842]], Some("4x4"));
    let from = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    let ppi = bench.view().ppi();
    let visible = (bench.view().visible(&Field::page(a4_raster(ppi)), ppi)).unwrap();
    for index in from.. {
        call_comes(&mut bench, &stub, index);
        if stub.max_k(index) > 1 {
            if !overlap(stub.call(index).2, visible) {
                break;
            }
            assert_eq!(bench.view().draw_status(), drawing, "a visible cell");
        }
        stub.open(index);
    }
    let w = bench.window;
    bench.poll_until(|s| s.view(w).unwrap().composing.is_none());
    assert_eq!(*bench.view().state(), crate::DrawState::Drawing);
    assert_eq!(bench.view().draw_status(), None, "the margin alone is left");
    bench.run("ink.visible", json!({ "ink": "Cyan", "on": false }));
    bench.session.poll(&bench.jobs);
    assert_eq!(bench.view().draw_status(), drawing, "new inks");

    // Smoothing switched on: the picture there is of the former mode until the sharp one comes.
    let (mut bench, stub, _folder) = tiles_bench_at("status-smoothing", &[[595, 842]], Some("off"));
    let from = stub.calls();
    bench.run("view.smoothing", json!({}));
    bench.poll_until(|s| {
        assert_eq!(s.view(w).unwrap().draw_status(), drawing, "the switch");
        (from..stub.calls()).any(|index| stub.max_k(index) > 1)
    });
    bench.drain(&stub);
    assert_eq!(bench.view().draw_status(), None);
    assert_eq!(bench.view().shown_k(), 2);
}

/// Stop Drawing is told while the window is drawn, and not over a finished picture.
#[test]
fn a_stop_is_told_where_something_was_drawn() {
    let (mut bench, stub, _folder) = tiles_bench_at("status-stop", &[[595, 842]], Some("off"));
    let stop = |bench: &mut Bench| bench.run("view.draw.stop", json!({}));
    stop(&mut bench);
    assert_eq!(bench.view().draw_status(), None, "the page is drawn");

    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    bench.session.poll(&bench.jobs);
    assert_eq!(bench.view().draw_status(), Some("status-drawing"));
    stop(&mut bench);
    assert_eq!(bench.view().draw_status(), Some("status-stopped"));
    stop(&mut bench);
    assert_eq!(bench.view().draw_status(), Some("status-stopped"), "twice");

    bench.run("view.pan", json!({ "dy": -10.0 }));
    bench.drain(&stub);
    stop(&mut bench);
    assert_eq!(bench.view().draw_status(), None, "drawn again");
}

/// the k the engine drew at, where it is lower than the
/// window's smoothing asks, is told of the window's tiles, whatever comes of the margin's; never of
/// a quick picture; the lowest where one pass has two. Defects: a lowered k kept and told nobody;
/// the first tile's taken for the pass's.
#[test]
fn a_lowered_smoothing_is_told() {
    for (mode, drawn, told) in [("4x4", 4, None), ("4x4", 2, Some(2)), ("2x2", 1, Some(1))] {
        let name = format!("lowered-{mode}-{drawn}");
        let (mut bench, stub, _folder) = tiles_bench_at(&name, &[[595, 842]], Some(mode));
        assert_eq!(bench.view().smoothing_lowered(), None, "{name}: at fit");
        stub.lower.store(drawn, Ordering::SeqCst);
        bench.run("view.zoom.set", json!({ "scale": 8.0 }));
        bench.drain(&stub);
        assert_eq!(bench.view().smoothing_lowered(), told, "{name}");
    }

    // The second sharp call of the pass alone lower; then a stop in the margin.
    let (mut bench, stub, _folder) = tiles_bench_at("lowered-later", &[[595, 842]], Some("4x4"));
    let from = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    let ppi = bench.view().ppi();
    let visible = (bench.view().visible(&Field::page(a4_raster(ppi)), ppi)).unwrap();
    let (mut quick, mut sharp) = (false, 0);
    for index in from.. {
        call_comes(&mut bench, &stub, index);
        if stub.max_k(index) > 1 && !overlap(stub.call(index).2, visible) {
            break;
        }
        let told = (sharp > 1).then_some(2);
        let lowered = bench.view().smoothing_lowered();
        assert_eq!(lowered, told, "{sharp} sharp calls");
        if stub.max_k(index) > 1 {
            let k = if sharp == 1 { 2 } else { 0 };
            stub.lower.store(k, Ordering::SeqCst);
            sharp += 1;
        }
        let held = bench.view().held.as_ref().expect("a pass");
        quick |= held.quick && !held.tiles.is_empty();
        stub.open(index);
    }
    assert!(quick, "the tiles of a quick pass on the window");
    assert!(sharp > 1, "two sharp calls of the window's cells");
    bench.run("view.draw.stop", json!({}));
    assert_eq!(*bench.view().state(), crate::DrawState::Stopped);
    assert_eq!(bench.view().smoothing_lowered(), Some(2), "after the stop");
}



#[test]
fn the_ring_keeps_its_guards() {
    ring_guards(&["off", "store", "pressure"]);
}






#[test]
fn the_ring_keeps_its_budgets() {
    ring_guards(&["budget", "fresh", "cap", "budget sum", "cap sum"]);
}



fn ring_guards(cases: &[&str]) {
    use crate::around::{AROUND_DISK_SHARE, AROUND_KEPT_BYTES};
    for &case in cases {
        let bound = match case {
            "store" => 0,
            "cap" => 4 * (u64::from(TILE_SIDE) * u64::from(TILE_SIDE)) - 4,
            _ => 1 << 30,
        };
        let name = format!("123-t-s1-e-{}", case.replace(' ', "-"));
        let (mut bench, stub, _folder, store) = ring_bench(&name, crate::RestOrder::Ring, bound);
        let w = bench.window;
        let spent = match case {
            "budget" => Some(AROUND_KEPT_BYTES),
            "budget sum" => Some(AROUND_KEPT_BYTES - 1),
            _ => None,
        };
        match case {
            "off" => bench.session.set_around(crate::Around::Off),
            "pressure" => bench.session.on_pressure(super::Pressure::Warning),
            "cap sum" => bench.session.set_rest(Duration::from_secs(3600)),
            _ => {}
        }
        if let Some(spent) = spent {
            bench
                .session
                .documents
                .values_mut()
                .for_each(|open| open.around_grown = spent);
        }
        let before = stub.calls();
        bench.run("view.zoom.set", json!({ "scale": 8.0 }));
        match case {
            "fresh" => bench.session.views.get_mut(&w).unwrap().fresh = Some(HashSet::new()),
            "budget sum" => {
                let quick = call_comes(&mut bench, &stub, before);
                stub.open(quick);
                call_comes(&mut bench, &stub, quick + 1);
                let open = bench.session.documents.values().next().unwrap();
                ifpdf_view_drawing::testing::fill_kept(&open.kept, 1);
            }
            "cap sum" => {
                // The quick pass alone under the long rest; the bound set from the ring's plan.
                bench.drain(&stub);
                let view = bench.view();
                let held = view.held.as_ref().unwrap();
                let raster = held.need.field.sheet;
                let visible = view.visible(&Field::page(raster), view.ppi()).unwrap();
                let pieces = crate::around::plan(visible, raster, crate::Around::One, None);
                assert!(
                    pieces.len() > 1 && pieces[1].len() <= pieces[0].len(),
                    "{case}: the second piece no larger: {pieces:?}"
                );
                let first = pieces[0].len() as u64
                    * held.tiles[0].plates.len() as u64
                    * u64::from(TILE_SIDE)
                    * u64::from(TILE_SIDE);
                store.as_ref().unwrap().set_bound(AROUND_DISK_SHARE * first);
                bench.session.set_rest(Duration::ZERO);
            }
            _ => {}
        }
        bench.drain(&stub);
        let kinds: String = (before..stub.calls())
            .map(|i| call_kind(&bench, w, &stub, i))
            .collect();
        if case == "fresh" {
            assert!(kinds.starts_with("qs"), "{case}: {kinds}");
            continue;
        }
        let ring = usize::from(case.ends_with(" sum"));
        assert_eq!(kinds.matches('r').count(), ring, "{case}: {kinds}");
        assert!(
            kinds.contains('s'),
            "{case}: the sharp pass goes on: {kinds}"
        );
        let open = bench.session.documents.values().next().unwrap();
        match case {
            "cap" | "cap sum" => assert!(open.around_capped, "{case}: the cap stop counted"),
            "budget sum" => {}
            _ => assert!(bench.view().around.key.is_none(), "{case}: no ring planned"),
        }
    }
}




#[test]
fn the_ring_goes_first_at_the_session_rest() {
    let (mut bench, stub, folder, _store) =
        ring_bench("123-session-rest", crate::RestOrder::Ring, 1 << 30);
    let w = bench.window;
    let b = bench.session.open_window();
    bench.session.set_area(b, 520.0, 520.0, 1.0);
    let path = folder.0.join("a.pdf");
    bench.run_in(b, "file.open", json!({ "path": path.to_str().unwrap() }));
    bench.poll_until(|s| s.view(b).and_then(|v| v.document()).is_some());
    bench.drain(&stub);
    let rest = Duration::from_secs(30);
    bench.session.set_rest(rest);
    let before = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    let quick = call_comes(&mut bench, &stub, before);
    bench.release(&stub, quick);
    bench.poll_until(|s| s.view(w).unwrap().shown_quick);
    bench.run_in(b, "view.zoom.set", json!({ "scale": 2.0 }));
    bench.session.poll(&bench.jobs);
    // A at its rest, B's move within the rest.
    let moved = &mut bench
        .session
        .views
        .get_mut(&w)
        .unwrap()
        .moved
        .as_mut()
        .unwrap()
        .1;
    *moved = moved.checked_sub(2 * rest).unwrap();
    bench.session.poll(&bench.jobs);
    assert!(
        bench
            .view()
            .in_flight
            .as_ref()
            .is_some_and(|need| need.max_k > 1),
        "A's sharp pass at its rest while B moves"
    );
    bench.drain(&stub);
}

/// The order Sharp holds when the rest comes within a poll, after it asked what the view needs and
/// before it asks the ring: the ring does not
/// start while the sharp pass is due, and the poll asks that pass.
#[test]
fn the_ring_lets_the_sharp_pass_due_go_first() {
    let (mut bench, stub, _folder, _store) =
        ring_bench("108-rest-within", crate::RestOrder::Sharp, 1 << 30);
    let w = bench.window;
    bench.session.set_rest(Duration::from_secs(600));
    let before = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    let quick = call_comes(&mut bench, &stub, before);
    bench.release(&stub, quick);
    bench.poll_until(|s| s.view(w).unwrap().shown_quick);
    bench.session.poll(&bench.jobs);
    assert!(bench.view().in_flight.is_none(), "the sharp pass waits");
    // The rest comes.
    bench.session.set_rest(Duration::ZERO);
    assert!(
        !bench.session.start_around(w, &bench.jobs),
        "the ring before the sharp pass"
    );
    bench.session.poll(&bench.jobs);
    let sharp = |need: &super::Need| need.max_k > 1;
    assert!(bench.view().in_flight.as_ref().is_some_and(sharp));
    bench.drain(&stub);
}



#[test]
fn an_opening_leaves_the_ring_behind() {
    let (mut bench, stub, folder, _store) =
        ring_bench("123-opening", crate::RestOrder::Ring, 1 << 30);
    let w = bench.window;
    let before = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    let quick = call_comes(&mut bench, &stub, before);
    stub.open(quick);
    let ring = call_comes(&mut bench, &stub, quick + 1);
    assert_eq!(call_kind(&bench, w, &stub, ring), 'r');
    let (old, generation) = (bench.view().document, bench.view().around.generation);
    let path = folder.file("b.pdf", &pdf(&[[842, 595]]));
    bench.open(&path);
    bench.poll_until(|s| s.view(w).unwrap().document != old);
    assert!(
        bench.view().around.generation > generation,
        "the ring's generation carried forward"
    );
    bench.drain(&stub);
}

/// a pan while a ring call runs sets its stop flag and starts
/// the new need's job in the same poll; the next rest plans no call for the cells a finished ring
/// call wrote; with two windows, a move in one stops the other's ring call. A stopped ring call's
/// kept growth and the bytes of the tiles it queued count on its document:
/// its engine call returning, its tiles queued after the stop; its engine call ended
/// by the stop.
#[test]
fn a_move_stops_every_ring() {
    const GROWN: u64 = 1 << 20;
    let (mut bench, stub, folder, store) =
        ring_bench("123-t-s2-a", crate::RestOrder::Ring, 1 << 30);
    let store = store.unwrap();
    let w = bench.window;
    let before = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    let quick = call_comes(&mut bench, &stub, before);
    assert_eq!(call_kind(&bench, w, &stub, quick), 'q');
    stub.open(quick);
    let first = call_comes(&mut bench, &stub, quick + 1);
    assert_eq!(call_kind(&bench, w, &stub, first), 'r');
    let written = stub.call(first).2;
    stub.open(first);
    let second = call_comes(&mut bench, &stub, first + 1);
    assert_eq!(call_kind(&bench, w, &stub, second), 'r');
    let id = bench.view().document.unwrap();
    let spent = |bench: &Bench, id| {
        let open = &bench.session.documents[&id];
        (open.around_grown, open.around_bytes)
    };
    let (grown, bytes) = spent(&bench, id);
    ifpdf_view_drawing::testing::fill_kept(&bench.session.documents[&id].kept, GROWN);
    let ppi = bench.view().ppi();
    let document = bench.session.documents[&id].document.clone();
    let raster = stub.raster(&document, 1, ppi).unwrap();
    let options = bench.view().layers.choice.options();
    let unwritten: Vec<TileKey> = tile_cells(stub.call(second).2, raster)
        .unwrap()
        .into_iter()
        .map(|(column, row)| TileKey {
            hash: document.hash(),
            options,
            page: 1,
            ppi,
            k: 1,
            column,
            row,
        })
        .filter(|key| !store.has(key))
        .collect();

    bench.session.set_rest(Duration::from_secs(3600));
    bench.session.pan(w, -700.0, 0.0);
    bench.session.poll(&bench.jobs);
    assert!(
        stub.canceled(second),
        "the ring's stop flag at the pan's poll"
    );
    assert!(
        bench.view().in_flight.is_some(),
        "the new need's job in the same poll"
    );
    bench.drain(&stub);
    store.settle();
    let queued: u64 = unwritten
        .iter()
        .filter_map(|key| store.read(key, raster, 4))
        // The disk is shared out by a byte a pixel of each plane, an empty one too.
        .map(|(tile, _)| {
            let pixels = u64::from(tile.region.width) * u64::from(tile.region.height);
            pixels * tile.planes() as u64
        })
        .sum();
    assert!(queued > 0, "the stopped call's tiles queued");
    let (grown_after, bytes_after) = spent(&bench, id);
    assert_eq!(
        (grown_after - grown, bytes_after - bytes),
        (GROWN, queued),
        "a stopped call's growth and bytes on its document"
    );
    bench.session.pan(w, 700.0, 0.0);
    bench.drain(&stub);
    store.settle();
    bench.session.set_rest(Duration::ZERO);
    let back = stub.calls();
    bench.drain(&stub);
    let again: Vec<usize> = (back..stub.calls())
        .filter(|&i| call_kind(&bench, w, &stub, i) == 'r')
        .collect();
    assert!(!again.is_empty(), "the ring goes on at the next rest");
    for i in again {
        assert!(
            !overlap(stub.call(i).2, written),
            "no call for the written cells"
        );
    }

    let b = bench.session.open_window();
    bench.session.set_area(b, 520.0, 520.0, 1.0);
    let path = folder.0.join("a.pdf");
    bench.run_in(b, "file.open", json!({ "path": path.to_str().unwrap() }));
    bench.poll_until(|s| s.view(b).and_then(|v| v.document()).is_some());
    bench.drain(&stub);
    let before = stub.calls();
    bench.run_in(b, "view.zoom.set", json!({ "scale": 6.0 }));
    let quick = call_comes(&mut bench, &stub, before);
    assert_eq!(call_kind(&bench, b, &stub, quick), 'q');
    stub.open(quick);
    let ring = call_comes(&mut bench, &stub, quick + 1);
    assert_eq!(call_kind(&bench, b, &stub, ring), 'r');
    let id = bench.session.views[&b].document.unwrap();
    let (grown, _) = spent(&bench, id);
    ifpdf_view_drawing::testing::fill_kept(&bench.session.documents[&id].kept, GROWN);
    stub.mode.store(5, Ordering::SeqCst);
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    bench.session.poll(&bench.jobs);
    assert!(stub.canceled(ring), "a move in A stops B's ring call");
    bench.drain(&stub);
    assert_eq!(
        spent(&bench, id).0 - grown,
        GROWN,
        "a ring call ended by the stop: its growth on its document"
    );
}

/// The navigator's picture, and whether a reduction runs.
fn small(bench: &Bench) -> (Option<Arc<ViewImage>>, bool) {
    let running = bench.session.overview_jobs.contains_key(&bench.window);
    (bench.view().overview().cloned(), running)
}

/// The navigator's picture is `whole`, made small.
fn assert_small(bench: &Bench, whole: Option<&Arc<ViewImage>>, at: &str) {
    let whole = whole.unwrap_or_else(|| panic!("{at}: a whole picture"));
    let due = overview(whole, OVERVIEW);
    let (small, running) = small(bench);
    assert!(small.as_deref() == Some(&due), "{at}");
    assert!(!running, "{at}: the reduction has ended");
}

/// A drawn bench of the ink tests' stub, each `plates` call held until opened, with the
/// navigator.
fn small_bench(folder: &str, pdf: &[u8]) -> (Bench, Arc<Stub>, Folder) {
    let folder = Folder::new(folder);
    let stub = Stub::known(Stub {
        numbered: false,
        ..Arc::into_inner(Stub::new(A4, true)).unwrap()
    });
    let mut bench = Bench::new(stub.clone(), 2);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    inks::points(&mut bench);
    bench.open(&folder.file("a.pdf", pdf));
    bench.drain(&stub);
    (bench, stub, folder)
}

/// the navigator asks the engine nothing, and its picture is of its page alone.
#[test]
fn the_small_picture_asks_nothing() {
    // The calls from `from`, in no order: two jobs run at once.
    let calls = |stub: &Stub, from: usize| {
        let call = |i| {
            let (page, ppi, r) = stub.call(i);
            (page, ppi, (r.x, r.y, r.width, r.height), stub.max_k(i))
        };
        let mut calls: Vec<_> = (from..stub.calls()).map(call).collect();
        calls.sort_unstable();
        calls
    };
    let way = |open: bool| {
        let pages = [[595, 842], [842, 595]];
        let name = format!("145-t-n2-{open}");
        let (mut bench, stub, _folder) = tiles_bench(&name, &pages);
        inks::points(&mut bench);
        let section = json!({ "id": NAVIGATOR, "open": open });
        bench.run("window.section", section);
        bench.drain(&stub);
        if open {
            assert_small(&bench, bench.view().shown(), "at Fit");
        }
        bench.session.poll(&bench.jobs);
        bench.drain(&stub);
        let mut asked = vec![calls(&stub, 0)];
        bench.run("view.zoom.set", json!({ "scale": 8.0 }));
        bench.drain(&stub);
        bench.run("view.pan", json!({ "dy": -1500.0 }));
        bench.drain(&stub);
        if open {
            assert_small(&bench, bench.view().ground.image.as_ref(), "zoomed in");
        }
        asked.push(calls(&stub, asked[0].len()));
        bench.session.go_to_page(bench.window, |page, _| page + 1);
        // The guard alone: the end is the idleness that `Wait::polled` fails at.
        let start = crate::hang_tests::start();
        let mut next = stub.calls();
        loop {
            bench.session.poll(&bench.jobs);
            let picture = small(&bench).0;
            let ground = bench.view().ground.image.is_some();
            assert!(
                picture.is_none_or(|p| open && ground && p.page == 2),
                "page 2's, once its ground came"
            );
            if !bench.session.busy() {
                break;
            }
            // One call's gate opened a poll.
            if next < stub.calls() {
                stub.open(next);
                next += 1;
            }
            start.check("the jobs end");
            std::thread::sleep(Duration::from_millis(1));
        }
        if open {
            assert_small(&bench, bench.view().ground.image.as_ref(), "page 2");
        }
        asked.push(calls(&stub, asked[0].len() + asked[1].len()));
        asked
    };
    assert_eq!(way(true), way(false), "the engine's calls, stage by stage");
}

/// what the navigator's picture holds while the inks, the layers and the quality
/// control tool change, at Fit and zoomed in.
#[test]
fn the_small_picture_follows_the_page() {
    let same = |a: &Option<Arc<ViewImage>>, b: &Option<Arc<ViewImage>>| match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    };
    let (mut bench, stub, _folder) = small_bench("145-t-n2-inks", &inks_pdf());
    let w = bench.window;
    let mut seen = Vec::new();
    for (at, scale) in [("at Fit", None), ("zoomed in", Some(8.0))] {
        if let Some(scale) = scale {
            bench.run("view.zoom.set", json!({ "scale": scale }));
        }
        bench.drain(&stub);
        // A trial of a color, then OK.
        let before = small(&bench).0;
        bench.session.trial_start(w, "Cyan");
        bench
            .session
            .trial_color(w, crate::DisplayColor::Rgb([0, 255, 0]));
        bench.drain(&stub);
        assert!(same(&small(&bench).0, &before), "{at}: a trial");
        let shown = bench.view().shown_key.clone().unwrap().what;
        assert!(!matches!(shown, super::schedule::What::Shown(_)), "{at}");
        bench.session.trial_end(w);
        let color = json!({ "ink": "Cyan", "r": 0, "g": 255, "b": 0 });
        bench.run("ink.color.rgb", color);
        bench.drain(&stub);
        let after = small(&bench).0;
        assert!(after.is_some() && after != before, "{at}: the new color");
        let whole = |bench: &Bench| match scale {
            None => bench.view().shown().cloned(),
            Some(_) => bench.view().ground.image.clone(),
        };
        assert_small(&bench, whole(&bench).as_ref(), at);
        bench.run("ink.color.reset", json!({ "ink": "Cyan" }));

        // Total ink coverage on: the marks of the whole picture.
        over::mark_by(&mut bench, &stub, crate::COVERAGE, true);
        let marked = whole(&bench).unwrap();
        assert_small(&bench, Some(&marked), at);
        // A place not drawn yet shows the ground.
        bench.run("view.pan", json!({ "dy": -1500.0 }));
        bench.session.poll(&bench.jobs);
        over::see_marked(&bench, &mut seen, over::COVERED, at);
        let has = seen.iter().any(|picture| Arc::ptr_eq(picture, &marked));
        assert!(has, "{at}: the whole picture is marked");
        bench.drain(&stub);
        seen.clear();
        over::mark_by(&mut bench, &stub, crate::COVERAGE, false);
    }

    // A layer switched while zoomed in: the former picture until the new ground comes.
    let (mut bench, stub, _folder) = small_bench("145-t-n2-layer", &layers_pdf());
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    bench.drain(&stub);
    let before = small(&bench).0;
    let g = a4_ground();
    layers::on_layer(&mut bench, "layer.visible", "Artwork", Some(false)).unwrap();
    let ground = release_until(&mut bench, &stub, None, |stub, i| stub.call(i).1 == g);
    bench.session.poll(&bench.jobs);
    assert!(bench.view().whole_page_image().is_none(), "no source");
    assert!(same(&small(&bench).0, &before), "the former one stays");
    stub.open(ground);
    bench.drain(&stub);
    assert!(!same(&small(&bench).0, &before), "the new layers");
    assert_small(&bench, bench.view().ground.image.as_ref(), "the new layers");
}

/// the ground refused while zoomed in, the bridge's picture stands until it goes:
/// then none, for no other comes. It goes with an ink changed after the refusal or before it.
///
#[test]
fn the_small_picture_goes_with_its_ground() {
    for (name, ink_first) in [("145-t-n2-refused", false), ("145-t-n2-ink-first", true)] {
        let (mut bench, stub, _folder) = small_bench(name, &inks_pdf());
        let (w, g) = (bench.window, a4_ground());
        let hide = |bench: &mut Bench| {
            bench.run("ink.visible", json!({ "ink": "Cyan", "on": false }));
        };
        bench.run("view.zoom.set", json!({ "scale": 8.0 }));
        let ground = release_until(&mut bench, &stub, None, |stub, i| stub.call(i).1 == g);
        if ink_first {
            bench.poll_until(|s| s.view(w).unwrap().ground.bridged);
            hide(&mut bench);
        }
        // Refused by its ppi: a neighbor's job may end, and wake the loop, before the ground's.
        stub.refused.store(g, Ordering::SeqCst);
        stub.open(ground);
        bench.drain(&stub);
        stub.refused.store(0, Ordering::SeqCst);
        let view = bench.view();
        assert!(view.ground.refused.is_some());
        if !ink_first {
            assert!(view.ground.bridged);
            assert_small(&bench, view.ground.image.as_ref(), "the bridge");
            hide(&mut bench);
            bench.drain(&stub);
        }
        assert!(bench.view().ground.image.is_none(), "no bridge in old inks");
        assert_eq!(small(&bench), (None, false), "no other comes");
        bench.run("view.zoom.fit", json!({}));
        bench.drain(&stub);
        assert_small(&bench, bench.view().shown(), "at Fit again");
    }
}

/// no reduction runs while the navigator does not show; shown again, it catches up.
#[test]
fn the_small_picture_rests_while_hidden() {
    let (mut bench, stub, _folder) = small_bench("145-t-n2-hidden", &inks_pdf());
    let section = |key: &str, on: bool| json!({ "id": NAVIGATOR, key: on });
    let ways = [
        (
            "window.section.fold",
            section("folded", true),
            section("folded", false),
        ),
        (
            "window.section",
            section("open", false),
            section("open", true),
        ),
        (
            "window.side",
            json!({ "shown": false }),
            json!({ "shown": true }),
        ),
    ];
    let mut on = false;
    for (id, hide, show) in ways {
        bench.run(id, hide);
        let before = small(&bench).0;
        bench.run("ink.visible", json!({ "ink": "Cyan", "on": on }));
        on = !on;
        // Each state from the change to the drawn view.
        // The guard alone: the end is the idleness that `Wait::polled` fails at.
        let start = crate::hang_tests::start();
        loop {
            bench.session.poll(&bench.jobs);
            assert_eq!(small(&bench), (before.clone(), false), "{id}: no job");
            if !bench.session.busy() {
                break;
            }
            stub.open_all();
            start.check("the jobs end");
        }
        bench.run(id, show);
        bench.session.poll(&bench.jobs);
        assert!(small(&bench).1, "{id}: one job");
        bench.drain(&stub);
        assert_small(&bench, bench.view().shown(), id);
        assert!(small(&bench).0 != before, "{id}: the new picture");
    }
}

/// An ink's square is its solid on the page shown, where the file gives one name another color on
/// each of two pages: after each change of the page, the one back to tiles in memory too, where no
/// job comes that would list the inks again. So with the shade an Opaque ink has near the white of
/// the paper, on the second page alone. Defects: the list kept from the page before, or by the CMYK;
/// the shade not made with a new square, or left after the old one.
///
/// Its Lab is that of its solid, as the file gives it, not the Lab of the square: two Labs outside
/// sRGB have one square, and the list changes with the page between them too.
#[test]
fn an_ink_s_square_is_its_solid_on_the_page_shown() {
    let page = |lab: &str| {
        let space = format!(
            "[/Separation /Spot [/Lab << /WhitePoint [0.9642 1 0.8249] /Range [-128 127 -128 127] >>] \
             << /FunctionType 2 /Domain [0 1] /C0 [100 0 0] /C1 [{lab}] /N 1 >>]"
        );
        let resources = format!("<< /ColorSpace << /S {space} >> >>");
        (resources, b"/S cs 1 scn 0 0 100 100 re f".to_vec())
    };
    let folder = Folder::new("ink-squares");
    let file = folder.file(
        "squares.pdf",
        &pages_pdf(
            100.0,
            100.0,
            &[page("62 65 70"), page("99 0 0"), page("70 79 79")],
        ),
    );
    let mut bench = Bench::new(Arc::new(EngineRender), 2);
    bench.session.set_area(bench.window, 200.0, 200.0, 1.0);
    bench.open(&file);
    bench.session.settle(&bench.jobs);

    let near = |one: [u8; 3], other: [u8; 3], by: u8| {
        (one.iter().zip(other)).all(|(one, other)| one.abs_diff(other) <= by)
    };
    let solid = |bench: &Bench| -> [u8; 3] {
        let image = bench.view().shown().expect("the page is shown");
        let (width, height) = (image.region.width as usize, image.region.height as usize);
        let at = (height / 2 * width + width / 2) * 4;
        image.rgba[at..at + 3].try_into().expect("a pixel")
    };
    let square = |bench: &Bench| {
        let ink = bench.view().inks().find("Spot").expect("the ink");
        ink.swatch.expect("its square")
    };
    let lab = |bench: &Bench| {
        let ink = bench.view().inks().find("Spot").expect("the ink");
        (ink.lab.expect("its Lab")).map(|value| (value * 10.0).round() / 10.0)
    };
    let first = square(&bench);
    assert_eq!(lab(&bench), [62.0, 65.0, 70.0], "page 1");
    assert!(near(first, solid(&bench), 1), "{first:?} on page 1");
    bench.run("view.page.next", json!({}));
    bench.session.settle(&bench.jobs);
    let second = square(&bench);
    assert!(near(second, solid(&bench), 1), "{second:?} on page 2");
    assert_eq!(lab(&bench), [99.0, 0.0, 0.0], "page 2");
    assert!(!near(first, second, 100), "{first:?} and {second:?}");
    bench.run("view.page.previous", json!({}));
    bench.session.poll(&bench.jobs);
    let view = bench.view();
    assert!(
        view.in_flight.is_none() && view.held.as_ref().is_some_and(|held| held.need.page == 1),
        "page 1 is served from memory"
    );
    assert_eq!(square(&bench), first, "back on page 1");
    bench.session.settle(&bench.jobs);
    assert!(near(first, solid(&bench), 1), "back on page 1");
    bench.run("view.page.last", json!({}));
    bench.session.settle(&bench.jobs);
    assert_eq!(square(&bench), first, "one square");
    assert_eq!(lab(&bench), [70.0, 79.0, 79.0], "page 3");
    bench.run("view.page.go", json!({ "page": 1 }));
    bench.session.settle(&bench.jobs);

    bench.run("ink.kind", json!({ "ink": "Spot", "kind": "opaque" }));
    bench.run("view.page.next", json!({}));
    bench.session.settle(&bench.jobs);
    let shade = solid(&bench);
    assert!(near(shade, [232; 3], 2), "{shade:?}, a shade of white");
    bench.run("view.page.previous", json!({}));
    bench.session.settle(&bench.jobs);
    let back = solid(&bench);
    assert!(near(back, first, 2), "{back:?}, its own color on page 1");
}

/// a ruler's length sets the width of its display alone, kept in the
/// arrangement, through a reset and a restart; refused where it gives no sane size.
#[test]
fn a_ruler_length_is_kept_per_display() {
    use crate::display::{Display, Measure};

    let mut bench = Bench::new(Arc::new(ifpdf_view_drawing::EngineRender), 1);
    let (one, two) = (bench.window, bench.session.open_window());
    let wide = Display {
        name: "Wide".to_string(),
        logical: [5120.0, 1440.0],
        reported: Some([1204.1, 338.7]),
        model: None,
    };
    let built_in = Display {
        name: "Built-in".to_string(),
        logical: [1496.0, 967.0],
        reported: Some([345.4, 223.3]),
        model: None,
    };
    bench.session.set_display(one, Some(wide.clone()));
    bench.session.set_display(two, Some(built_in.clone()));
    let ppi = |bench: &Bench, window| bench.session.view(window).unwrap().display_ppi();
    let other = ppi(&bench, two);
    let size = |length: Option<f64>, unit: &str| json!({ "display": wide, "drawn": 100.0, "length": length, "unit": unit });
    bench.run("app.display.size", size(Some(98.0), "mm"));
    let kept = bench.session.kept_displays().to_vec();
    assert_eq!(kept.len(), 1);
    assert_eq!(format!("{:.1}", kept[0].width), "1180.0");
    assert_eq!(format!("{:.1}", ppi(&bench, one)), "110.2");
    assert_eq!(
        bench.session.view(one).unwrap().measure(),
        Some(Measure::Ruler)
    );
    assert_eq!(ppi(&bench, two), other, "the other display stays");
    // On the line drawn at 110.2: 4 in is 101.6 mm.
    bench.run("app.display.size", size(Some(4.0), "in"));
    let kept = bench.session.kept_displays().to_vec();
    assert_eq!(format!("{:.1}", kept[0].width), "1198.9");
    assert_eq!(format!("{:.1}", ppi(&bench, one)), "108.5");
    // Kept in the arrangement, read back, kept by a reset; a width that is no number dropped alone.
    let text = bench.session.start_arrangement().to_json();
    let read = crate::Arrangement::from_json(&text).unwrap().merge(&[]);
    assert_eq!(read.displays, kept);
    bench.run("window.arrangement.reset", json!({}));
    assert_eq!(bench.session.kept_displays(), kept, "kept by a reset");
    let mut stored: Value = serde_json::from_str(&text).unwrap();
    stored["displays"] =
        json!([kept[0], { "name": "Other", "reported": [1.0, 1.0], "width": "wide" }]);
    let read = crate::Arrangement::from_json(&stored.to_string()).unwrap();
    assert_eq!(
        read.displays, kept,
        "the entry that is no width dropped alone"
    );
    let refused = bench
        .try_run("app.display.size", size(Some(3.0), "mm"))
        .unwrap_err();
    assert_eq!(refused.code, "command.settings");
    assert!(
        refused
            .args
            .iter()
            .any(|(_, value)| value == "a length the ruler shows"),
        "{refused:?}"
    );
    bench.run(
        "app.display.size",
        json!({ "display": wide, "drawn": 100.0 }),
    );
    assert_eq!(bench.session.kept_displays(), []);
    assert_eq!(format!("{:.1}", ppi(&bench, one)), "108.0");
}

/// the window's display outlives a document's install: Natural Size after File › Open
/// takes the pixels per inch the display gave before it, not the assumed 72.
#[test]
fn the_display_stays_across_an_opening() {
    use crate::display::Display;

    let folder = Folder::new("display-open");
    let path = folder.file("one.pdf", &pdf(&[[595, 842]]));
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 2);
    let w = bench.window;
    bench.session.set_area(w, 800.0, 600.0, 2.0);
    let built_in = Display {
        name: "Built-in".to_string(),
        logical: [1496.0, 967.0],
        reported: Some([345.4, 223.3]),
        model: None,
    };
    bench.session.set_display(w, Some(built_in.clone()));
    let before = (bench.view().display_ppi(), bench.view().measure());
    assert!(
        before.0 != crate::display::ASSUMED,
        "the display gives its own ppi"
    );
    bench.open(&path);
    bench.drain(&stub);
    assert_eq!(
        (bench.view().display_ppi(), bench.view().measure()),
        before,
        "the display after the opening"
    );
    bench.run("view.zoom.natural", json!({}));
    assert!(
        close(bench.view().scale(), before.0 / 72.0),
        "natural size at the display's ppi: {}",
        bench.view().scale()
    );
}



fn layout_sheet() -> ifpdf_view_document::testing::LayoutSheet {
    use ifpdf_view_qc::layout::keys as k;
    ifpdf_view_document::testing::layout_pdf(&ifpdf_view_document::testing::LayoutKeys {
        layout: k::LAYOUT,
        data: k::DATA,
        class: k::CLASS,
        content_flag: k::CONTENT_FLAG,
        param: k::PARAM,
        param_name: k::PARAM_NAME,
        item: k::ITEM,
        graphic: k::GRAPHIC,
        trim_size: k::TRIM_SIZE,
        margins: k::MARGINS,
        editor: k::EDITOR,
        properties: k::PROPERTIES,
        name: k::NAME,
        alias: k::ALIAS,
        die_shape: k::DIE_SHAPE,
        die_trim: k::DIE_TRIM,
        bleed: k::BLEED,
        page: k::PAGE,
        time_stamp: k::TIME_STAMP,
        object_name: k::OBJECT_NAME,
        grid: k::GRID,
        count: k::COUNT,
        link: k::LINK,
        address: k::ADDRESS,
    })
}

/// The node named `name` among `nodes` and their descendants.
fn named<'a>(
    nodes: &'a [ifpdf_view_qc::layout::Node],
    name: &str,
) -> Option<&'a ifpdf_view_qc::layout::Node> {
    nodes.iter().find_map(|node| {
        if node.name.as_deref() == Some(name) {
            Some(node)
        } else {
            named(&node.children, name)
        }
    })
}

/// the Objects tree's job reads only while Objects is open, for the
/// page shown, and keeps each page's tree; a reading the page left is dropped; the selected
/// turned copy lights its own box, as a Panels row lights its panel.
#[test]
fn the_objects_tree_follows_the_page() {
    use crate::extension::{Mark, Shape, Space, Style};
    let folder = Folder::new("1-91-objects");
    let path = folder.file("sheet.pdf", &layout_sheet().bytes);
    let stub = Stub::new([1000.0, 800.0], false);
    let mut bench = Bench::new(stub, 2);
    bench
        .registrar
        .give_points(&mut bench.session)
        .expect("View's points hold");
    let w = bench.window;
    bench.session.set_area(w, 800.0, 600.0, 1.0);
    bench.open(&path);
    bench.session.settle(&bench.jobs);
    let drawer = |bench: &mut Bench, id: &str| {
        bench.run("window.drawer", json!({ "id": id, "open": true }));
    };
    let go = |bench: &mut Bench, page: usize| bench.run("view.page.go", json!({ "page": page }));
    // Closed, then another drawer open: no reading.
    assert_eq!(bench.session.objects_generation(), 0);
    drawer(&mut bench, crate::panels::PAGES);
    bench.session.settle(&bench.jobs);
    assert_eq!(bench.session.objects_generation(), 0);

    // The reader on the session's own file information and document: the second path.
    let id = bench.view().document().expect("open");
    let info = match bench.session.file_info(id) {
        Some(InfoState::Ready(info)) => Arc::clone(info),
        other => panic!("not ready: {other:?}"),
    };
    let forms = (info.report.as_ref().ok())
        .and_then(|report| report.data.forms.as_deref())
        .expect("the census lists the forms");
    let engine = bench.session.documents[&id].document.clone();
    let direct = |page: u32| {
        ifpdf_view_qc::layout::read_layout(
            engine.engine().expect("a PDF"),
            forms,
            page,
            &Cancel::new(),
        )
        .expect("not canceled")
    };
    let shown = |bench: &Bench| bench.session.objects_layout(w).cloned();

    // Objects open on page 1; page 2 shown before page 1's answer is taken.
    drawer(&mut bench, crate::panels::OBJECTS);
    bench.session.schedule_objects(&bench.jobs);
    assert_eq!(bench.session.objects_generation(), 1);
    go(&mut bench, 2);
    bench.session.schedule_objects(&bench.jobs);
    bench.session.settle(&bench.jobs);
    assert_eq!(shown(&bench), Some(direct(2)));
    let kept = |bench: &Bench| {
        let mut pages: Vec<usize> = bench.session.documents[&id]
            .layouts
            .keys()
            .copied()
            .collect();
        pages.sort_unstable();
        pages
    };
    assert_eq!(kept(&bench), [2], "page 1's late answer dropped");
    go(&mut bench, 1);
    bench.session.settle(&bench.jobs);
    let page_one = direct(1);
    assert!(!page_one.roots.is_empty());
    assert_eq!(shown(&bench), Some(page_one.clone()));
    go(&mut bench, 2);
    bench.session.settle(&bench.jobs);
    go(&mut bench, 1);
    bench.session.settle(&bench.jobs);
    assert_eq!(
        bench.session.objects_generation(),
        3,
        "each page's tree kept"
    );

    // The turned copy selected, no row under the pointer: its box's four edges.
    let copy = named(&page_one.roots, "Column 2").expect("the turned copy");
    let of = json!({ "form": copy.form, "placement": copy.placement });
    bench.run("objects.select", of);
    bench.run("objects.highlight", json!({}));
    let mut out = crate::Overlay::default();
    bench.session.objects_overlay(w, &mut out);
    let c = copy.corners;
    let want: Vec<Mark> = (0..4)
        .map(|i| Mark {
            space: Space::Page(1),
            shape: Shape::Line(c[i], c[(i + 1) % 4]),
            style: Style::Measure,
        })
        .collect();
    assert_eq!(out.marks, want);
    // Another drawer open: the selected copy's box is no longer drawn.
    drawer(&mut bench, crate::panels::PAGES);
    let mut out = crate::Overlay::default();
    bench.session.objects_overlay(w, &mut out);
    assert_eq!(out.marks, Vec::new(), "drawn only while Objects is open");
}

/// A bench of the level ahead: two A4 pages at fit in `side` × `side`, the ground
/// off, a disk store of 1 GiB (none with `store` false), the level in `prepare` with blocks of
/// one cell, its calls' share at `share` × `PREPARE_CALL_BYTES`; `before` runs before the file
/// opens; returned at the install, nothing released.
fn prepare_bench(
    name: &str,
    prepare: crate::Prepare,
    (side, share, store): (f64, u64, bool),
    before: impl FnOnce(&mut Bench),
) -> (
    Bench,
    Arc<Stub>,
    Folder,
    Option<ifpdf_view_drawing::TileStore>,
) {
    let setup = (A4, side, share, store);
    let file = pdf(&[[595, 842], [595, 842]]);
    prepare_sized(name, prepare, setup, &file, |stub| stub, before)
}

/// [`prepare_bench`] with the stub's pages of `size` points, the file `bytes` and the render `make`
/// gives of the stub.
fn prepare_sized(
    name: &str,
    prepare: crate::Prepare,
    (size, side, share, store): ([f64; 2], f64, u64, bool),
    bytes: &[u8],
    make: impl FnOnce(Arc<Stub>) -> Arc<dyn Render>,
    before: impl FnOnce(&mut Bench),
) -> (
    Bench,
    Arc<Stub>,
    Folder,
    Option<ifpdf_view_drawing::TileStore>,
) {
    let folder = Folder::new(name);
    let path = folder.file("a.pdf", bytes);
    let stub = Stub::new(size, true);
    let mut bench = Bench::new(make(stub.clone()), 12);
    bench.folder = Some(folder.clone());
    let w = bench.window;
    let store = store
        .then(|| ifpdf_view_drawing::TileStore::open(&folder.0.join("tiles"), 1 << 30).unwrap());
    bench
        .session
        .set_tile_cache(ifpdf_view_drawing::TileCache::new(1 << 30, store.clone()));
    bench.session.set_ground(false);
    bench.session.set_area(w, side, side, 1.0);
    bench.session.set_prepare(prepare);
    bench
        .session
        .set_prepare_blocks(1, crate::prepare::PREPARE_CALLS);
    bench
        .session
        .set_prepare_memory(share * crate::PREPARE_CALL_BYTES);
    before(&mut bench);
    bench.open(&path);
    bench.poll_until(|s| s.view(w).and_then(|v| v.document()).is_some());
    (bench, stub, folder, store)
}

/// The view's `L` and 2`L`.
fn level_ppis(bench: &Bench) -> (u32, u32) {
    Session::level_ppis(bench.view()).expect("the view has levels")
}

/// The stub's calls at `(page, ppi)`, by index.
fn calls_at(stub: &Stub, (page, ppi): (usize, u32)) -> Vec<usize> {
    (0..stub.calls())
        .filter(|i| (stub.call(*i).0, stub.call(*i).1) == (page, ppi))
        .collect()
}

/// Polls, opening every gate but those of page 1 at `ppi`, until `done` holds.
fn poll_but(bench: &mut Bench, stub: &Stub, ppi: u32, done: impl Fn(&Session, &Stub) -> bool) {
    let mut start = crate::hang_tests::start();
    loop {
        for i in 0..stub.calls() {
            if (stub.call(i).0, stub.call(i).1) != (1, ppi) {
                stub.open(i);
            }
        }
        stub.open_composites();
        bench.session.poll(&bench.jobs);
        if done(&bench.session, stub) {
            return;
        }
        start.polled(&bench.session, "the state comes");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Releases `count` calls of page 1 at `ppi` one at a time as they come, each checked to have
/// at most `most` of them in flight; the window's share after each.
fn release_level(
    bench: &mut Bench,
    stub: &Stub,
    ppi: u32,
    (count, most): (usize, usize),
) -> Vec<Option<f64>> {
    let w = bench.window;
    let mut shares = Vec::new();
    for _ in 0..count {
        let mut start = crate::hang_tests::start();
        let next = loop {
            bench.session.poll(&bench.jobs);
            let shut: Vec<usize> = (calls_at(stub, (1, ppi)).into_iter())
                .filter(|i| stub.shut(*i))
                .collect();
            assert!(shut.len() <= most, "{} level calls at once", shut.len());
            if let Some(&next) = shut.first() {
                break next;
            }
            start.polled(&bench.session, "the next level call comes");
            std::thread::sleep(Duration::from_millis(1));
        };
        bench.release(stub, next);
        shares.push(bench.session.preparing(w));
    }
    shares
}

/// An attendant that starts the job it is given, of `window`, and writes down its news and ends.
struct Starts {
    window: WindowId,
    job: Arc<Mutex<Option<crate::jobs::Job>>>,
    told: Arc<Mutex<Vec<String>>>,
}

impl crate::Attendant for Starts {
    fn news(&mut self, _: &mut crate::Attending<'_>, news: crate::News) {
        self.told.lock().unwrap().push(format!("{news:?}"));
    }

    fn ended(
        &mut self,
        _: &mut crate::Attending<'_>,
        _: crate::JobId,
        result: crate::jobs::JobResult,
    ) {
        let end = if result.is_ok() {
            "a value"
        } else {
            "no value"
        };
        self.told.lock().unwrap().push(end.to_string());
    }

    fn turn(&mut self, cx: &mut crate::Attending<'_>) -> crate::Turn {
        if let Some(job) = self.job.lock().unwrap().take() {
            let of = crate::JobOf::Window(self.window);
            cx.start("beside", of, crate::JobWhen::Beside, job);
        }
        crate::Turn::default()
    }
}





#[test]
fn an_attendants_job_goes_beside_a_level_and_its_wait() {
    let (job, told) = (Arc::default(), Arc::new(Mutex::new(Vec::new())));
    let starts = |window| Starts {
        window,
        job: Arc::clone(&job),
        told: Arc::clone(&told),
    };
    let (mut bench, stub, _folder, _store) = prepare_bench(
        "117-p1-t7",
        crate::Prepare::Open,
        (520.0, 64, true),
        |bench| {
            bench.jobs = Jobs::new(4, None);
            bench.session.set_prepare_mark(Duration::ZERO);
            let starts = Box::new(starts(bench.window));
            (bench.registrar.program_attendant("starts", starts)).expect("an id of its own");
            (bench.registrar.give_points(&mut bench.session)).expect("the points hold");
        },
    );
    let (low, _) = level_ppis(&bench);
    poll_but(&mut bench, &stub, low, |_, stub| {
        calls_at(stub, (1, low)).len() >= 3
    });
    let (begun, begins) = std::sync::mpsc::channel();
    let (opens, gate) = std::sync::mpsc::channel::<()>();
    *job.lock().unwrap() = Some(crate::jobs::Job::new(move |stop| {
        begun.send(()).expect("the test waits");
        gate.recv().expect("the test opens it");
        match stop.is_stopped() {
            true => Err(crate::jobs::JobError::Stopped),
            false => Ok(Box::new(())),
        }
    }));
    bench.session.poll(&bench.jobs);
    let held = (calls_at(&stub, (1, low)).into_iter()).filter(|call| stub.shut(*call));
    assert_eq!(held.count(), 3, "the level's calls at their gates");
    begins
        .recv_timeout(Duration::from_secs(60))
        .expect("the job begins beside them");
    assert!(bench.session.preparing(bench.window).is_some(), "it waits");
    told.lock().unwrap().clear();
    bench.run("view.draw.stop", json!({}));
    assert_eq!(bench.session.preparing(bench.window), None, "no more");
    bench.session.poll(&bench.jobs);
    opens.send(()).expect("the job waits");
    bench.drain(&stub);
    assert_eq!(*told.lock().unwrap(), ["a value"]);
}

/// with "Prepare on Open" the fit's calls come first, then the
/// level's calls at once, `N` = min(`PREPARE_CALLS`, ⌊share / m(S)⌋) of them and never more,
/// each at k 1 over its block; the window waits, its share from the first picture's cells
/// rising with the blocks done; the
/// tiles on disk at k 1 and none in the memory cache; the wait ends at the poll of the last
/// block's result.
#[test]
fn the_level_draws_its_blocks_at_once_while_the_window_waits() {
    let calls = crate::prepare::PREPARE_CALLS;
    for (name, share, most) in [("123-p2-t-l2-a", 64, calls), ("123-p2-t-l2-b", 2, 2)] {
        let (mut bench, stub, _folder, store) =
            prepare_bench(name, crate::Prepare::Open, (520.0, share, true), |bench| {
                bench.session.set_prepare_mark(Duration::ZERO);
            });
        let (store, w) = (store.unwrap(), bench.window);
        let (low, _) = level_ppis(&bench);
        let raster = a4_raster(low);
        let cells = a4_cells(low);
        assert!(cells.len() > calls, "{name}: more blocks than calls");
        assert!(bench.view().opening(), "{name}: the window waits");
        poll_but(&mut bench, &stub, low, |_, stub| {
            calls_at(stub, (1, low)).len() >= most
        });
        std::thread::sleep(Duration::from_millis(20));
        for _ in 0..5 {
            bench.session.poll(&bench.jobs);
        }
        let level = calls_at(&stub, (1, low));
        assert_eq!(level.len(), most, "{name}: the level calls at once");
        assert!(
            level[0] > 0 && stub.call(0).1 == bench.view().ppi(),
            "{name}: the fit's call first"
        );
        for &i in &level {
            assert_eq!(stub.max_k(i), 1, "{name}: at k 1");
            assert_eq!(tile_cells(stub.call(i).2, raster).unwrap().len(), 1);
        }
        assert_eq!(
            bench.session.preparing(w),
            Some(first_share(&bench)),
            "{name}: the first picture alone done yet"
        );
        let shares = release_level(&mut bench, &stub, low, (cells.len(), most));
        let (last, waited) = shares.split_last().unwrap();
        assert!(
            waited.iter().all(Option::is_some),
            "{name}: the window waits until the last"
        );
        assert!(
            waited.windows(2).all(|pair| pair[0] <= pair[1]),
            "{name}: rising"
        );
        assert!(
            waited.last().unwrap().unwrap() > 0.9,
            "{name}: the share near its end"
        );
        assert_eq!(
            *last, None,
            "{name}: the wait ends at the last block's poll"
        );
        assert!(!bench.view().opening(), "{name}: open");
        bench.session.set_prepare(crate::Prepare::Off);
        store.settle();
        let view = bench.view();
        let open = &bench.session.documents[&view.document.unwrap()];
        let (hash, options) = (open.document.hash(), view.drawn().options());
        let level = ifpdf_view_drawing::StoredLevel {
            hash,
            options,
            page: 1,
            ppi: low,
        };
        assert_eq!(
            store.cells_k1(&level).len(),
            cells.len(),
            "{name}: on disk at k 1"
        );
        assert!(
            cells.iter().all(|&(column, row)| {
                let key = TileKey {
                    hash,
                    options,
                    page: 1,
                    ppi: low,
                    k: 1,
                    column,
                    row,
                };
                !bench.session.tile_cache().contains(&key)
            }),
            "{name}: no level tile in memory"
        );
        bench.drain(&stub);
    }
}

/// The cells of the whole A4 page at `ppi`.
fn a4_cells(ppi: u32) -> Vec<(u32, u32)> {
    let raster = a4_raster(ppi);
    let whole = Region {
        x: 0,
        y: 0,
        width: raster.0,
        height: raster.1,
    };
    tile_cells(whole, raster).unwrap()
}

/// The share of a wait whose first picture, of the whole A4 page, is all that is done.
fn first_share(bench: &Bench) -> f64 {
    let pictured = a4_cells(bench.view().ppi()).len();
    let level = a4_cells(level_ppis(bench).0).len();
    pictured as f64 / (pictured + level) as f64
}

/// the level is planned and the mark comes at the poll that shows the first
/// picture, not before, though no block may start: in a rest of an hour, and at a share of one call
/// with the full pass in flight. A page that looks ready and ignores the hand has its mark.
#[test]
fn the_level_is_planned_at_the_first_picture() {
    for (name, share, rest) in [
        ("the-plan-in-a-rest", 64, 3600),
        ("the-plan-with-no-slot", 1, 0),
    ] {
        let (mut bench, stub, _folder, _store) =
            prepare_bench(name, crate::Prepare::Open, (520.0, share, true), |bench| {
                bench.session.set_prepare_mark(Duration::ZERO);
                bench.session.set_rest(Duration::from_secs(rest));
            });
        let (w, (low, _)) = (bench.window, level_ppis(&bench));
        let expected = first_share(&bench);
        assert!(expected > 0.0);
        let mut start = crate::hang_tests::start();
        loop {
            bench.session.poll(&bench.jobs);
            let shown = bench.view().shown().is_some();
            assert_eq!(
                bench.session.preparing(w),
                shown.then_some(expected),
                "{name}: the picture shown: {shown}"
            );
            if shown {
                break;
            }
            (0..stub.calls()).for_each(|i| stub.open(i));
            start.polled(&bench.session, "the first picture is shown");
            std::thread::sleep(Duration::from_millis(1));
        }
        // The full pass reaches the stub from a thread of its own: waited for, not timed.
        let held = |bench: &Bench| match rest {
            0 => (0..stub.calls()).any(|i| stub.max_k(i) > 1 && stub.shut(i)),
            _ => bench
                .session
                .session_rest()
                .is_some_and(|at| at > std::time::Instant::now()),
        };
        let mut start = crate::hang_tests::start();
        while !held(&bench) {
            bench.session.poll(&bench.jobs);
            if held(&bench) {
                break;
            }
            start.polled(&bench.session, "what holds the blocks back stands");
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(20));
        for _ in 0..5 {
            bench.session.poll(&bench.jobs);
        }
        assert!(held(&bench), "{name}: what holds the blocks back stands");
        assert!(calls_at(&stub, (1, low)).is_empty(), "{name}: no block");
        assert_eq!(
            bench.session.preparing(w),
            Some(expected),
            "{name}: it waits"
        );
        bench.session.set_prepare(crate::Prepare::Off);
        bench.session.set_rest(Duration::ZERO);
        bench.drain(&stub);
    }
}

/// Opens the gate of the first picture's plates once they come, polls until `held` says, the
/// pass after it left at its gate; the index of the full pass's call once the picture is shown.
fn first_picture(bench: &mut Bench, stub: &Stub) -> usize {
    let (w, ppi) = (bench.window, bench.view().ppi());
    stub.open_composites();
    bench.poll_until(|_| {
        (0..stub.calls()).for_each(|i| {
            if stub.max_k(i) == 1 && stub.call(i).1 == ppi {
                stub.open(i);
            }
        });
        stub.open_composites();
        (0..stub.calls()).any(|i| stub.max_k(i) > 1)
    });
    assert!(bench.session.view(w).is_some_and(|view| view.shown_quick));
    let full = (0..stub.calls()).find(|i| stub.max_k(*i) > 1);
    let full = full.expect("the full pass's call");
    assert_eq!(stub.call(full).1, ppi, "the fit's");
    full
}

/// a waiting window's level goes beside its full pass, whose gate
/// stays shut throughout. (a) No level call before the first picture is on screen. (b) Then with
/// the pass at most the pool less one worker, and at most what the level's memory holds, each
/// asking its even share of the threads. (c) The
/// wait ends with the last block, the pass still at its gate; it then smooths the picture. (d) After
/// Open Now a zoom stops every call in flight and its own starts though none has returned: a
/// worker was left for it. (e) After a resize no block starts while the old picture stands and the
/// new first one is drawn; the full pass after it asks its even share, a block flying beside it.
#[test]
fn the_level_draws_beside_the_full_pass() {
    let bench_of = |name: &str, workers: usize, share: u64| {
        prepare_bench(name, crate::Prepare::Open, (520.0, share, true), |bench| {
            bench.pool_of(workers);
            bench.session.set_prepare_mark(Duration::ZERO);
        })
    };
    let polls = |bench: &mut Bench| {
        std::thread::sleep(Duration::from_millis(20));
        for _ in 0..5 {
            bench.session.poll(&bench.jobs);
        }
    };
    for (name, workers, share, most) in [
        ("the-level-beside-by-pool", 4, 64, 2),
        ("the-level-beside-by-memory", 5, 2, 1),
    ] {
        let (mut bench, stub, _folder, _store) = bench_of(name, workers, share);
        let (w, (low, _)) = (bench.window, level_ppis(&bench));
        // (a)
        stub.composites_gated.store(true, Ordering::SeqCst);
        bench.poll_until(|_| stub.calls() > 0);
        stub.open(0);
        bench.poll_until(|_| stub.composites() > 0);
        polls(&mut bench);
        assert!(bench.view().shown().is_none(), "(a) {name}: no picture yet");
        assert_eq!(
            calls_at(&stub, (1, low)),
            Vec::<usize>::new(),
            "(a) {name}: no block before the first picture"
        );
        stub.composites_gated.store(false, Ordering::SeqCst);
        let full = first_picture(&mut bench, &stub);
        // (b)
        bench.poll_until(|_| calls_at(&stub, (1, low)).len() >= most);
        polls(&mut bench);
        assert_eq!(
            calls_at(&stub, (1, low)).len(),
            most,
            "(b) {name}: the blocks beside the pass"
        );
        let share = bench.session.prepare_beside().1.max(2);
        for i in calls_at(&stub, (1, low)) {
            assert_eq!(stub.want(i), share, "(b) {name}: block {i}'s threads");
        }
        // (c)
        release_level(&mut bench, &stub, low, (a4_cells(low).len(), most));
        assert!(!bench.view().opening(), "(c) {name}: the wait is over");
        assert!(
            stub.shut(full) && bench.view().shown_quick,
            "(c) {name}: the pass goes on"
        );
        bench.session.set_prepare(crate::Prepare::Off);
        stub.open(full);
        let k = stub.max_k(full);
        bench.poll_until(|s| s.view(w).is_some_and(|v| !v.shown_quick && v.shown_k == k));
        bench.drain(&stub);
    }

    // (d)
    let (mut bench, stub, _folder, _store) = bench_of("the-level-beside-a-zoom", 4, 64);
    let (low, _) = level_ppis(&bench);
    first_picture(&mut bench, &stub);
    bench.poll_until(|_| calls_at(&stub, (1, low)).len() >= 2);
    polls(&mut bench);
    bench.run("view.draw.stop", json!({}));
    assert!(!bench.view().opening(), "(d) Open Now ends the wait");
    let flying: Vec<usize> = (0..stub.calls()).filter(|i| stub.shut(*i)).collect();
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    let before = stub.calls();
    bench.poll_until(|_| stub.calls() > before);
    assert_eq!(stub.call(before).1, bench.view().ppi(), "(d) the zoom's");
    assert!(
        (flying.iter()).all(|i| stub.canceled(*i) && stub.shut(*i)),
        "(d) every call in flight stopped, none returned"
    );
    bench.session.set_prepare(crate::Prepare::Off);
    bench.drain(&stub);

    // (e)
    let (mut bench, stub, _folder, _store) = bench_of("the-level-beside-a-resize", 4, 64);
    let (w, (low, _)) = (bench.window, level_ppis(&bench));
    let full = first_picture(&mut bench, &stub);
    bench.poll_until(|_| calls_at(&stub, (1, low)).len() >= 2);
    let quick = stub.calls();
    bench.session.set_area(w, 500.0, 500.0, 1.0);
    bench.poll_until(|_| stub.calls() > quick);
    assert_eq!(
        (stub.call(quick).1, stub.max_k(quick)),
        (bench.view().ppi(), 1),
        "(e) the next call is the new first picture's, no block before it"
    );
    assert_eq!(level_ppis(&bench).0, low, "(e) the same level");
    bench.release(&stub, full);
    let block = calls_at(&stub, (1, low))[0];
    bench.release(&stub, block);
    polls(&mut bench);
    assert!(bench.view().opening() && bench.view().shown_quick);
    assert_eq!(
        calls_at(&stub, (1, low)).len(),
        2,
        "(e) no block beside the new first picture"
    );
    bench.release(&stub, quick);
    let pass = |stub: &Stub| (quick..stub.calls()).find(|i| stub.max_k(*i) > 1);
    bench.poll_until(|_| pass(&stub).is_some() && calls_at(&stub, (1, low)).len() > 2);
    assert_eq!(
        pass(&stub).map(|i| stub.want(i)),
        Some(bench.session.prepare_beside().1.max(2)),
        "(e) the full pass's threads"
    );
    bench.session.set_prepare(crate::Prepare::Off);
    bench.drain(&stub);
}

/// (c) no share in the mark's first `PREPARE_MARK`, the shell woken
/// then; (e) while the window waits a zoom, a pan and the next page are refused with
/// `view.preparing` and change nothing, and the registry refuses an ink command; (a) Esc while it waits ends the wait and stops no level
/// call, a second stops drawing as before; (b) a failed level call counts its block as done, and
/// a level the engine cannot size ends the wait; (d) `Rest` waits not and draws the level at
/// rest; `Open` with no disk store and `Off` wait not and draw no level.
#[test]
fn the_wait_ends_by_esc_and_a_failed_block_and_refuses_moves() {
    let (mut bench, stub, _folder, _store) = prepare_bench(
        "123-p2-t-l3-a",
        crate::Prepare::Open,
        (520.0, 2, true),
        |_| {},
    );
    let w = bench.window;
    let (low, _) = level_ppis(&bench);
    // (c)
    let since = bench.view().prepare.waits.expect("the window waits");
    assert_eq!(
        bench.session.preparing(w),
        None,
        "(c) no share before the mark"
    );
    assert_eq!(
        bench.session.wake_at(),
        Some(since + crate::prepare::PREPARE_MARK),
        "(c) woken for the mark"
    );
    // (e)
    let place = |bench: &Bench| {
        (
            bench.view().page(),
            bench.view().scale(),
            bench.view().origin(),
        )
    };
    let before = place(&bench);
    for (id, settings) in [
        ("view.zoom.set", json!({ "percent": 400.0 })),
        ("view.pan", json!({ "dx": 40.0, "dy": 40.0 })),
        ("view.page.next", json!({})),
    ] {
        bench.session.views.get_mut(&w).unwrap().message = None;
        bench.run(id, settings);
        assert_eq!(bench.message(), Some("view.preparing"), "(e) {id} refused");
        assert_eq!(place(&bench), before, "(e) {id} changes nothing");
    }
    // (e) the inks and layers shown and the tools' page actions, refused by the registry.
    let error = bench.try_run("ink.black", json!({})).unwrap_err();
    assert_eq!(error.code, "view.preparing", "(e) ink.black refused");
    // (a)
    poll_but(&mut bench, &stub, low, |_, stub| {
        !calls_at(stub, (1, low)).is_empty()
    });
    bench.run("view.draw.stop", json!({}));
    assert!(!bench.view().opening(), "(a) Esc ends the wait");
    // The refusal of a move ends at the next command, as the registry's does.
    assert_eq!(bench.message(), Some("view.preparing"), "(e) it stands");
    bench.session.drop_refusal(w);
    assert_eq!(bench.message(), None, "(e) the next command ends it");
    let level = calls_at(&stub, (1, low));
    assert!(
        level.iter().all(|i| !stub.canceled(*i)),
        "(a) no level call stopped"
    );
    bench.run("view.draw.stop", json!({}));
    assert!(
        matches!(bench.view().state(), DrawState::Stopped),
        "(a) a second stops"
    );
    assert!(
        level.iter().all(|i| stub.canceled(*i)),
        "(a) the level stopped too"
    );
    bench.drain(&stub);

    // (b)
    let (mut bench, stub, _folder, _store) = prepare_bench(
        "123-p2-t-l3-b",
        crate::Prepare::Open,
        (520.0, 2, true),
        |_| {},
    );
    let (low, _) = level_ppis(&bench);
    let raster = a4_raster(low);
    let count = (raster.0.div_ceil(TILE_SIDE) * raster.1.div_ceil(TILE_SIDE)) as usize;
    // The window's own pass flies beside the level's blocks and is let through here: it lands first,
    // or it may meet the failure meant for the block, and a page not drawn ends the wait.
    poll_but(&mut bench, &stub, low, |session, stub| {
        let landed = session.view(w).is_some_and(|view| view.in_flight.is_none());
        landed && !calls_at(stub, (1, low)).is_empty()
    });
    let before = bench.view().prepare.share();
    stub.mode.store(6, Ordering::SeqCst);
    release_level(&mut bench, &stub, low, (1, 2));
    stub.mode.store(0, Ordering::SeqCst);
    assert!(
        bench.view().opening(),
        "(b) the wait goes on after a failed block"
    );
    assert!(
        bench.view().prepare.share() > before,
        "(b) the failed block's cells counted"
    );
    release_level(&mut bench, &stub, low, (count - 2, 2));
    assert!(bench.view().opening(), "(b) one block left");
    release_level(&mut bench, &stub, low, (1, 2));
    assert!(
        !bench.view().opening(),
        "(b) the failed block counted as done"
    );
    bench.session.set_prepare(crate::Prepare::Off);
    bench.drain(&stub);
    // (b) `L`'s raster refused: no block to wait for.
    let (mut bench, stub, _folder, _store) = prepare_bench(
        "123-p2-t-l3-c",
        crate::Prepare::Open,
        (520.0, 2, true),
        |_| {},
    );
    let (w, (low, _)) = (bench.window, level_ppis(&bench));
    stub.refused.store(low, Ordering::SeqCst);
    poll_but(&mut bench, &stub, low, |session, _| {
        session.view(w).is_some_and(|view| !view.opening())
    });
    assert_eq!(
        bench.view().prepare.ended,
        Some(crate::prepare::Ended::Done),
        "(b) a level that cannot be sized ends the wait"
    );
    bench.session.set_prepare(crate::Prepare::Off);
    bench.drain(&stub);

    // (d)
    for (name, prepare, store) in [
        ("123-p2-t-l3-d", crate::Prepare::Rest, true),
        ("123-p2-t-l3-e", crate::Prepare::Open, false),
        ("123-p2-t-l3-f", crate::Prepare::Off, true),
    ] {
        let level = store && prepare != crate::Prepare::Off;
        let (mut bench, stub, _folder, _store) =
            prepare_bench(name, prepare, (520.0, 2, store), |_| {});
        let (low, _) = level_ppis(&bench);
        // No wait began: none ended either.
        //
        assert!(
            !bench.view().opening() && bench.view().prepare.ended.is_none(),
            "(d) {name}: no wait"
        );
        if level {
            poll_but(&mut bench, &stub, low, |_, stub| {
                !calls_at(stub, (1, low)).is_empty()
            });
            let first = calls_at(&stub, (1, low))[0];
            assert!(
                (0..first).any(|i| stub.call(i).1 == bench.view().ppi()),
                "(d) {name}: the level after the fit"
            );
            bench.session.set_prepare(crate::Prepare::Off);
        }
        bench.drain(&stub);
        assert_eq!(
            calls_at(&stub, (1, low)).is_empty(),
            !level,
            "(d) {name}: a level with a store, not `Off`"
        );
    }
}

/// an opening with the default of "Prepare on Open" has no wait; On, chosen, is written
/// to the store, read back on, and an opening with it waits.
#[test]
fn prepare_on_open_waits_only_when_chosen() {
    use crate::Arrangement;

    for (name, chosen) in [("prepare-default", None), ("prepare-chosen", Some(true))] {
        let (mut bench, stub, _folder, _store) = prepare_bench(
            name,
            crate::Prepare::Off,
            (520.0, 2, true),
            |bench| match chosen {
                Some(on) => bench.run("app.prepare", json!({ "on": on })),
                None => bench
                    .session
                    .choose_prepare(Arrangement::defaults(&[]).prepare),
            },
        );
        let stored = bench.session.start_arrangement().to_json();
        let read = Arrangement::from_json(&stored).expect("the store reads back");
        assert_eq!(read.prepare, chosen.is_some(), "{name}: {stored}");
        assert_eq!(bench.view().opening(), chosen.is_some(), "{name}");
        bench.session.set_prepare(crate::Prepare::Off);
        bench.drain(&stub);
    }
}



#[test]
fn the_level_at_rest_goes_first_below_l() {
    rest_order_case("123-p2-t-l4-a", [2000.0, 2000.0], 520.0, 0.85, false);
    // 2L before the next page's L, at the fit of A4 (no ring to draw there). The area is tall,
    // so page 2, turned, fits lower than page 1: its own `L` is the one it has once shown.
    //
    let (mut bench, stub, _folder, _store) = prepare_bench(
        "123-p2-t-l4-n",
        crate::Prepare::Rest,
        (400.0, 64, true),
        |bench| bench.session.set_area(bench.window, 400.0, 900.0, 1.0),
    );
    let (low, high) = level_ppis(&bench);
    bench.drain(&stub);
    let made = stub.calls();
    bench.run("view.page.next", json!({}));
    let (own, _) = level_ppis(&bench);
    assert_ne!(own, low, "the pages' own L differ");
    let next: Vec<usize> = (calls_at(&stub, (2, own)).into_iter())
        .filter(|i| *i < made)
        .collect();
    let l2 = calls_at(&stub, (1, high));
    assert!(
        !l2.is_empty() && !next.is_empty(),
        "(a) 2L and the next page's own L"
    );
    assert!(
        l2.iter().max() < next.iter().min(),
        "(a) 2L before the next page's L"
    );
}


#[test]
fn the_level_at_rest_goes_after_the_ring_above_l() {
    rest_order_case("123-p2-t-l4-b", [2000.0, 2000.0], 520.0, 1.5, false);
}


#[test]
fn the_level_at_rest_keeps_its_budget() {
    rest_order_case("123-p2-t-l4-c", A4, 400.0, 0.85, true);
}




fn rest_order_case(name: &str, size: [f64; 2], side: f64, scale: f64, spent: bool) {
    let sharp = |bench: &mut Bench| bench.session.set_rest_order(crate::RestOrder::Sharp);
    {
        let (off, setup) = (crate::Prepare::Off, (size, side, 64, true));
        let file = pdf(&[[595, 842], [595, 842]]);
        let (mut bench, stub, _folder, _store) =
            prepare_sized(name, off, setup, &file, |stub| stub, sharp);
        let (low, high) = level_ppis(&bench);
        bench.run("view.zoom.set", json!({ "scale": scale }));
        bench.drain(&stub);
        let shown = bench.view().ppi();
        assert_eq!(shown < low, scale < 1.0, "{name}: the view's ppi against L");
        assert!(shown != high, "{name}: the ring's ppi not 2L's");
        if spent {
            for open in bench.session.documents.values_mut() {
                open.prepare_grown = crate::prepare::PREPARE_KEPT_BYTES;
            }
        }
        bench.session.set_around(crate::Around::One);
        bench.session.set_prepare(crate::Prepare::Rest);
        let from = stub.calls();
        bench.run("view.pan", json!({ "dx": 0.0, "dy": 30.0 }));
        // Until 2L's first call, or the end, the idleness that `Wait::polled` fails at.
        let start = crate::hang_tests::start();
        loop {
            stub.open_all();
            bench.session.poll(&bench.jobs);
            if !calls_at(&stub, (1, high)).is_empty() || !bench.session.busy() {
                break;
            }
            start.check(format!("{name}: the level ends"));
            std::thread::sleep(Duration::from_millis(1));
        }
        bench.session.set_prepare(crate::Prepare::Off);
        bench.drain(&stub);
        let sharp = (from..stub.calls())
            .filter(|i| stub.call(*i).1 == shown && stub.max_k(*i) > 1)
            .max();
        let rings: Vec<usize> = (from..stub.calls())
            .filter(|i| stub.call(*i).1 == shown && sharp.is_none_or(|sharp| *i > sharp))
            .collect();
        let (l1, l2) = (calls_at(&stub, (1, low)), calls_at(&stub, (1, high)));
        if spent {
            assert!(
                l1.is_empty() && l2.is_empty(),
                "(c) no level call past the budget"
            );
            return;
        }
        assert!(
            !rings.is_empty() && !l1.is_empty(),
            "{name}: a ring and a level"
        );
        if scale < 1.0 {
            assert!(
                l1.iter().max() < rings.iter().min(),
                "(a) L before the ring"
            );
            assert!(
                rings.iter().max() < l2.iter().min(),
                "(a) 2L after the ring"
            );
        } else {
            assert!(
                rings.iter().max() < l1.iter().min(),
                "(b) the ring first above L"
            );
        }
    }
}



#[test]
fn the_level_at_rest_starts_at_the_full_picture() {
    let off = |bench: &mut Bench| {
        bench.session.set_rough(false);
        bench.run("view.smoothing.set", json!({ "mode": "off" }));
    };
    let (mut bench, stub, _folder, _store) = prepare_bench(
        "123-p2-t-l4-d",
        crate::Prepare::Rest,
        (400.0, 64, true),
        off,
    );
    let mut start = crate::hang_tests::start();
    loop {
        stub.open_all();
        bench.session.poll(&bench.jobs);
        if bench.view().shown().is_some() {
            let w = bench.window;
            assert!(
                (bench.session.running.iter()).any(|job| job.kind == Kind::Prepare),
                "(d) the level starts at the poll of the full picture"
            );
            assert_eq!(
                bench.session.stops(w, Kind::Prepare).len(),
                crate::prepare::PREPARE_CALLS.min(12)
            );
            break;
        }
        start.polled(&bench.session, "(d) the full picture comes");
        std::thread::sleep(Duration::from_millis(1));
    }
    bench.session.set_prepare(crate::Prepare::Off);
    bench.drain(&stub);
}

/// A level done is drawn ahead again after a switch of what its page is drawn with, a layer or the
/// embedded profiles: known by page and ppi alone, it counted as done while no tile of it fitted.
#[test]
fn the_level_at_rest_follows_a_switch() {
    use ifpdf_view_document::testing::{cmyk_profile, fields_pdf, layers_pdf};

    let profile = cmyk_profile("Shop");
    let profiles = fields_pdf(&[(&profile, "")], &[&["/P0 cs 0.2 0.4 0.6 0.1 sc"]]);
    let layer = |bench: &Bench| {
        let layers = bench.session.layers_of(bench.window);
        let [number, generation] = layers.unwrap().unwrap().items[0].id;
        json!({ "layer": format!("{number} {generation}"), "on": false })
    };
    let ignored = |_: &Bench| json!({ "on": false });
    type Settings = fn(&Bench) -> Value;
    let cases: [(&str, &[u8], &str, Settings); 2] = [
        ("level-layer", &layers_pdf(), "layer.visible", layer),
        ("level-profiles", &profiles, "profiles.used", ignored),
    ];
    for (name, file, command, settings) in cases {
        let (rest, setup) = (crate::Prepare::Rest, (A4, 520.0, 64, true));
        let (mut bench, stub, _folder, _store) =
            prepare_sized(name, rest, setup, file, |stub| stub, |_| {});
        let (low, _) = level_ppis(&bench);
        bench.drain(&stub);
        let made = calls_at(&stub, (1, low)).len();
        assert!(made > 0, "{name}: the level is drawn ahead");
        let settings = settings(&bench);
        bench.run(command, settings);
        bench.drain(&stub);
        let again = calls_at(&stub, (1, low)).len() - made;
        assert_eq!(again, made, "{name}: drawn ahead anew");
    }
}




#[test]
fn the_level_at_rest_stops_at_a_move() {
    let (mut bench, stub, _folder, store) = prepare_bench(
        "123-p2-t-l4-e",
        crate::Prepare::Off,
        (520.0, 2, true),
        |_| {},
    );
    let (low, _) = level_ppis(&bench);
    let raster = a4_raster(low);
    // Zoomed to 300 %, so that a pan of 600 pixels leaves the held need.
    bench.run("view.zoom.set", json!({ "scale": 3.0 }));
    bench.drain(&stub);
    bench.session.set_prepare(crate::Prepare::Rest);
    poll_but(&mut bench, &stub, low, |_, stub| {
        calls_at(stub, (1, low)).len() >= 2
    });
    release_level(&mut bench, &stub, low, (2, 2));
    poll_but(&mut bench, &stub, low, |_, stub| {
        (calls_at(stub, (1, low)).into_iter()).any(|i| stub.shut(i))
    });
    let written: HashSet<(u32, u32)> = (calls_at(&stub, (1, low)).into_iter())
        .filter(|i| !stub.shut(*i))
        .flat_map(|i| tile_cells(stub.call(i).2, raster).unwrap())
        .collect();
    let flying: Vec<usize> = (calls_at(&stub, (1, low)).into_iter())
        .filter(|i| stub.shut(*i))
        .collect();
    assert!(!flying.is_empty());
    // The writer's own thread puts a cell into the index the next rest asks: a pan before that
    // may ask a written cell once more, at the cost of drawing it again.
    store.unwrap().settle();
    bench.run("view.pan", json!({ "dx": 0.0, "dy": 600.0 }));
    bench.session.poll(&bench.jobs);
    assert!(
        flying.iter().all(|i| stub.canceled(*i)),
        "(e) the pan stops the level at its poll"
    );
    let w = bench.window;
    assert!(
        !bench.session.stops(w, Kind::Plates).is_empty(),
        "(e) the need's call in that poll"
    );
    let from = stub.calls();
    poll_but(&mut bench, &stub, low, |_, stub| {
        (calls_at(stub, (1, low)).into_iter()).any(|i| i >= from)
    });
    let asked: Vec<(u32, u32)> = (calls_at(&stub, (1, low)).into_iter())
        .filter(|i| *i >= from)
        .flat_map(|i| tile_cells(stub.call(i).2, raster).unwrap())
        .collect();
    assert!(
        asked.iter().all(|cell| !written.contains(cell)),
        "(e) no written cell asked"
    );
    bench.session.set_prepare(crate::Prepare::Off);
    bench.drain(&stub);
    // A waiting window's calls stop at a move (its own area here); its wait goes on.
    let (mut bench, stub, _folder, _store) = prepare_bench(
        "123-p2-t-l4-f",
        crate::Prepare::Open,
        (520.0, 2, true),
        |_| {},
    );
    let (low, _) = level_ppis(&bench);
    poll_but(&mut bench, &stub, low, |_, stub| {
        !calls_at(stub, (1, low)).is_empty()
    });
    let flying = calls_at(&stub, (1, low));
    let w = bench.window;
    bench.session.set_area(w, 520.0, 600.0, 1.0);
    bench.session.poll(&bench.jobs);
    assert!(
        flying.iter().all(|i| stub.canceled(*i)),
        "(e) the waiting window's calls stop"
    );
    assert!(bench.view().opening(), "(e) its wait goes on");
    bench.session.set_prepare(crate::Prepare::Off);
    bench.drain(&stub);
}

/// a ring bench with its folder bound to `_` keeps the
/// folder while it lives; dropped with its store's writer holding tiles queued, its folder is
/// gone.
#[test]
fn a_dropped_bench_leaves_no_folder() {
    let name = "123-p2-t-s3";
    let path = Folder::path(name);
    {
        let (bench, _stub, _, store) = ring_bench(name, crate::RestOrder::Ring, 1 << 30);
        // The test's file, which no writer makes again: the folder's own, not one the store's
        // writer made anew.
        assert!(
            path.join("a.pdf").is_file(),
            "the folder lives with the bench"
        );
        let store = store.unwrap();
        let view = bench.view();
        let open = &bench.session.documents[&view.document.unwrap()];
        let (hash, drawn) = (open.document.hash(), view.drawn());
        let raster = a4_raster(288);
        let tiles: Vec<Arc<Tile>> = tile_cells(
            Region {
                x: 0,
                y: 0,
                width: raster.0,
                height: raster.1,
            },
            raster,
        )
        .unwrap()
        .into_iter()
        .flat_map(|(column, row)| {
            let request = PlatesRequest {
                page: 1,
                ppi: 288,
                region: tile_region(column, row, raster),
                max_k: 1,
                kept: None,
                cancel: Cancel::new(),
                drawn: drawn.clone(),
                spots: None,
                ceiling: 1,
                rough: false,
            };
            testing::plates(hash, raster, &request).unwrap()
        })
        .map(Arc::new)
        .collect();
        // Queued, not waited for: the writer still writes as the bench drops.
        let _ = store.write_waiting(tiles, &Arc::default(), 1, &Cancel::new());
    }
    assert!(!path.exists(), "the folder is gone");
}

/// Flatpak's `/.flatpak-info` of a package `app.test.view` with the permissions `filesystems`.
fn sandbox(filesystems: &str) -> super::Sandbox {
    let given = match filesystems {
        "" => String::new(),
        given => format!("filesystems={given};\n"),
    };
    let info = format!(
        "[Application]\nname=app.test.view\nruntime=runtime/org.test/x86_64/1\n\n[Instance]\n\
         app-path=/a\n\n[Context]\nshared=network;\n{given}\n[Session Bus Policy]\nname=talk\n"
    );
    super::Sandbox::new(info, Some("/home/a person".into()))
}

/// the installation a Flatpak is of, by where it lies.
#[test]
fn a_flatpak_knows_its_installation() {
    for (path, option) in [
        ("app-path=/var/lib/flatpak/app/a/files", Some("--system")),
        (
            "app-path=/home/anna/.local/share/flatpak/app/a/files",
            Some("--user"),
        ),
        ("app-path=/srv/flatpak/app/a/files", None),
        ("branch=stable", None),
    ] {
        let info = format!("[Application]\nname=a\n\n[Instance]\n{path}\n");
        let sandbox = super::Sandbox::new(info, Some("/home/anna".into()));
        assert_eq!(sandbox.installation(), option, "{path}");
    }
}

/// Why a host gave no file, in words: each reason has its own in both languages, with the file's
/// name and the system's message and without a code of the host; the log keeps the host's own.
#[test]
fn a_file_the_host_does_not_give_is_told_in_words() {
    let mut registrar = crate::Registrar::new();
    (registrar.add(&crate::ViewExtension)).expect("View's extension registers");
    let texts = registrar.text_tables();
    let cases = [
        (HostError::NotFound, false),
        (HostError::NotFound, true),
        (HostError::Changed, false),
        (HostError::Expired, false),
        (HostError::Refused("the system's words".to_string()), false),
        (HostError::Io("the system's words".to_string()), false),
        (HostError::Range, false),
    ];
    for language in [crate::Language::ENGLISH, crate::Language::RUSSIAN] {
        let mut told = std::collections::BTreeSet::new();
        for (reason, flatpak) in &cases {
            let sandbox = flatpak.then(|| sandbox(""));
            let path = Some(Path::new("/tmp/a.pdf"));
            let (error, _) = super::host_refused("/tmp/a.pdf", reason, path, sandbox.as_ref());
            assert_eq!(error.get("reason"), Some(reason.to_string().as_str()));
            let words = texts.error(&language, &error);
            assert!(words.contains("/tmp/a.pdf"), "{words}");
            assert!(!words.contains("host."), "{words}");
            let own = matches!(reason, HostError::Refused(_) | HostError::Io(_));
            assert_eq!(words.contains("the system's words"), own, "{words}");
            assert_eq!(words.contains("Flatpak"), *flatpak, "{words}");
            told.insert(words);
        }
        assert_eq!(told.len(), cases.len(), "{told:#?}");
    }
}

/// A path not found in Flatpak lacks the least permission that shows the file, the home folder's for
/// a file there; none where no permission of the two does; and where the permission
/// is there already, or outside Flatpak, the file is just not found.
#[cfg(unix)]
#[test]
fn a_path_not_found_in_flatpak_lacks_the_least_permission() {
    let told = |filesystems: &str, path: &str| {
        let sandbox = sandbox(filesystems);
        let path = Some(Path::new(path));
        let refused = super::host_refused("a.pdf", &HostError::NotFound, path, Some(&sandbox));
        let why = refused.0.get("why").expect("a reason").to_string();
        (why, refused.1)
    };
    let shows = |permission| ("flatpak".to_string(), Some(permission));
    let nothing = ("flatpak".to_string(), None);
    let absent = ("not-found".to_string(), None);
    let home = "/home/a person/jobs/a.pdf";
    for (filesystems, path, expected) in [
        ("", home, shows(FilePermission::Home)),
        ("", "/var/home/a person/a.pdf", shows(FilePermission::Home)),
        (
            "",
            "/mnt/../home/a person/a.pdf",
            shows(FilePermission::Home),
        ),
        (
            "",
            "/home/a person/../another/a.pdf",
            shows(FilePermission::Host),
        ),
        ("", "/mnt/a.pdf", shows(FilePermission::Host)),
        (
            "",
            "/run/media/a person/disk/a.pdf",
            shows(FilePermission::Host),
        ),
        ("", "/tmp/a.pdf", nothing.clone()),
        ("host", "/var/tmp/a.pdf", nothing.clone()),
        ("host", "/run/user/1000/doc/1/a.pdf", nothing.clone()),
        (
            "home",
            "/home/a person/.var/app/another/a.pdf",
            nothing.clone(),
        ),
        ("/tmp:ro", "/tmp/a.pdf", absent.clone()),
        ("/etc:ro", "/etc/a.pdf", nothing),
        ("xdg-download", home, shows(FilePermission::Home)),
        ("home:ro", home, absent.clone()),
        ("home:ro", "/mnt/a.pdf", shows(FilePermission::Host)),
        ("home:ro;host:ro", "/mnt/a.pdf", absent.clone()),
        ("host:ro", home, absent.clone()),
        ("~/jobs", home, absent.clone()),
        ("/mnt/jobs:ro", "/mnt/jobs/a.pdf", absent.clone()),
        ("/mnt/jobs:ro", "/mnt/a.pdf", shows(FilePermission::Host)),
    ] {
        assert_eq!(told(filesystems, path), expected, "{filesystems}: {path}");
    }
    let path = Some(Path::new(home));
    let outside = super::host_refused("a.pdf", &HostError::NotFound, path, None);
    assert_eq!((outside.0.get("why"), outside.1), (Some("not-found"), None));
}

/// A link the sandbox sees leads to the place that counts: with the home folder given, a file behind
/// a link out of it lacks the permission of the link's target.
#[cfg(unix)]
#[test]
fn a_path_through_a_link_in_flatpak_lacks_the_permission_of_its_target() {
    let home = Folder::new("flatpak-link");
    let target = Path::new("/an unseen disk/jobs");
    std::os::unix::fs::symlink(target, home.0.join("jobs")).expect("the link is made");
    let path = home.0.join("jobs/a.pdf");
    for (filesystems, expected) in [
        ("home:ro", ("flatpak", Some(FilePermission::Host))),
        ("host:ro", ("not-found", None)),
        ("~/jobs:ro", ("not-found", None)),
    ] {
        let info = format!("[Context]\nfilesystems={filesystems};\n");
        let sandbox = super::Sandbox::new(info, Some(home.0.clone()));
        let refused =
            super::host_refused("a.pdf", &HostError::NotFound, Some(&path), Some(&sandbox));
        let told = (refused.0.get("why").expect("a reason"), refused.1);
        assert_eq!(told, expected, "{filesystems}");
    }
}

/// The name in `/.flatpak-info` is an id only in the form of a bus name: a person pastes it.
#[test]
fn a_sandbox_names_only_an_application_id() {
    let id = |name: &str| {
        let info = format!("[Application]\nname={name}\n\n[Context]\nname=org.test.Other\n");
        let sandbox = super::Sandbox::new(info, None);
        sandbox.id().map(str::to_string)
    };
    for name in ["app.ifpdf.view", "org.test._a1.View-2"] {
        assert_eq!(id(name).as_deref(), Some(name));
    }
    let long = format!("org.{}", "a".repeat(252));
    for name in [
        "",
        "view",
        "app..view",
        ".app.view",
        "app.view.",
        "app.1view",
        "app.-view",
        "--user.a",
        "app.view; reboot",
        "app.view $(a)",
        "app.v\u{ef}ew",
        &long,
    ] {
        assert_eq!(id(name), None, "{name}");
    }
}

/// a file a byte longer than the bound is refused as such by a
/// job stopped before it began, so nothing of the file was read: the read looks at the stop first.
/// On a machine whose memory lets it in it goes on to its reading, which the stop ends.
#[cfg(unix)]
#[test]
fn a_file_too_long_is_refused_unread() {
    let name = format!("ifpdf-view-long-file-{}.pdf", std::process::id());
    let path = std::env::temp_dir().join(name);
    let file = std::fs::File::create(&path).expect("a file");
    let length = ifpdf_view_document::LONGEST_PDF as u64 + 1;
    file.set_len(length).expect("a sparse file");
    let readers = crate::guest::Readers::new(0, crate::guest::IDLE);
    let stop = JobStop::new();
    stop.stop();
    let beside = super::Beside {
        disk: std::sync::Arc::new(super::DiskHost::new()),
        store: None,
    };
    let opened = |memory| {
        let shows = super::area::Shows {
            limit: 0,
            whole: false,
            given: None,
            weighs: super::Weighs {
                shares: super::FileShares::default(),
                memory: Some(memory),
                own: None,
                beside: true,
            },
        };
        let by = (
            &[][..],
            &readers,
            &super::MakerSettings::default(),
            ifpdf_view_document::Guard::On,
        );
        let source = super::Source::Path(path.clone());
        let lacks = std::sync::OnceLock::new();
        super::open_job(&beside, by, (None, &lacks), source, shows, &stop)
    };
    let (less, enough) = (opened(3 * length - 1), opened(3 * length));
    std::fs::remove_file(&path).expect("the file goes");
    let Err(crate::jobs::JobError::Failed(error)) = less else {
        panic!("refused, not stopped");
    };
    assert_eq!(error.code, "open.pdf");
    assert_eq!(error.get("why"), Some("memory"));
    assert!(matches!(enough, Err(crate::jobs::JobError::Stopped)));
}

/// a file is weighed beside the other files of the session, from its reading to
/// the end of its document. One whose opening is replaced counts no more, nor does the window's own
/// document, and at a reload no other file does.
#[test]
fn the_files_open_are_weighed_together() {
    let folder = Folder::new("files-weighed");
    let small = pdf(&[[595, 842]]);
    let least = small.len() as u64;
    // Longer by a comment behind its end, which tells the versions apart too.
    let long = |mark: u8| {
        let mut bytes = pdf(&[[595, 842]]);
        bytes.extend([b"\n%".as_slice(), &[mark; 400]].concat());
        bytes
    };
    let a = folder.file("a.pdf", &long(b'a'));
    let b = folder.file("b.pdf", &small);
    let c = folder.file("c.pdf", &long(b'c'));
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 2);
    bench.session.file_shares.set_least(least);
    let memory = 3 * long(b'a').len() as u64;
    bench.session.set_machine_memory(Some(memory));
    let w = bench.window;
    let shows = |bench: &Bench, window, name: &str| {
        let view = bench.session.view(window).expect("a view");
        assert_eq!(view.document_name(), Some(name), "{:?}", view.message());
    };

    // Replaced before any poll, its bytes read already.
    bench.open(&a);
    bench.all_sent(&stub);
    bench.open(&c);
    bench.all_sent(&stub);
    bench.session.settle(&bench.jobs);
    shows(&bench, w, "c.pdf");
    // The window's own document goes.
    bench.open(&a);
    bench.session.settle(&bench.jobs);
    shows(&bench, w, "a.pdf");

    let (beside, third) = (bench.session.open_window(), bench.session.open_window());
    let open_in = |bench: &mut Bench, window, path: &Path| {
        bench.run_in(window, "file.open", json!({ "path": path }));
        bench.session.settle(&bench.jobs);
    };
    open_in(&mut bench, beside, &b);
    shows(&bench, beside, "b.pdf");
    open_in(&mut bench, third, &c);
    let refused = bench.session.view(third).and_then(View::message);
    let why = refused.and_then(|error| error.get("why"));
    assert_eq!(why, Some("memory-beside"), "{refused:?}");

    // Another version of it, as long: the small file beside does not count.
    let before = bench.view().document();
    std::fs::write(&a, long(b'n')).expect("the file is written");
    bench.run("file.reload", json!({}));
    bench.session.settle(&bench.jobs);
    assert_ne!(bench.view().document(), before, "it is reloaded");

    bench.session.close_window(beside);
    open_in(&mut bench, w, &c);
    shows(&bench, w, "c.pdf");
}

/// beside a long file the kept stores have what it and the least of the tiles
/// leave of a half of the memory, at most the quarter and at least 1 GiB.
#[test]
fn a_long_file_narrows_the_kept_stores() {
    const GIB: u64 = 1 << 30;
    let stores =
        |memory: u64, long| super::kept_beside(super::kept_limit(Some(memory)), Some(memory), long);
    assert_eq!(stores(16 * GIB, 0), 4 * GIB, "no long file");
    assert_eq!(stores(16 * GIB, 2 * GIB + 1), 4 * GIB, "more is left");
    let longest = 16 * GIB / 3;
    let left = stores(16 * GIB, longest);
    assert_eq!(longest + left + super::settings::TILES_LEAST, 8 * GIB);
    assert_eq!(stores(8 * GIB, 8 * GIB / 3), GIB, "never less");
}

#[path = "differences_tests.rs"]
mod differences;
#[path = "swap_tests.rs"]
mod swap;
#[path = "thumbnails_tests.rs"]
mod thumbnails;
#[path = "turn_tests.rs"]
mod turn;


mod walks {
    use std::collections::BTreeSet;
    use std::sync::MutexGuard;

    use ifpdf_view_document::testing::{ObjectsPage, objects_pages_pdf};
    use ifpdf_view_document::{ColorWalk, FileInfo, MadeOf, Refused, WalkEnd, WalkStop};

    use super::*;

    /// What is done to a file's information.
    type Edit = fn(&mut FileInfo);

    /// What a [`Walker`] was asked and what it is told.
    #[derive(Default)]
    struct Walks {
        /// The information of a file waits.
        info_waits: bool,
        /// The pages each walk was given.
        calls: Vec<Vec<u32>>,
        begun: BTreeSet<u32>,
        /// The pages ended, and whether walked whole.
        ended: Vec<(u32, bool)>,
        /// The pages let go; the others wait.
        open: BTreeSet<u32>,
        panics: bool,
    }

    /// The stub with walks of three threads, each page held until it is let go or stopped.
    struct Walker {
        stub: Arc<Stub>,
        edit: Edit,
        walks: Mutex<Walks>,
    }

    impl Walker {
        fn walks(&self) -> MutexGuard<'_, Walks> {
            self.walks.lock().unwrap_or_else(|e| e.into_inner())
        }

        fn free(&self, pages: impl IntoIterator<Item = u32>) {
            self.walks().open.extend(pages);
        }

        fn whole(&self, page: u32) -> bool {
            self.walks().ended.contains(&(page, true))
        }

        fn stopped(&self, page: u32) -> bool {
            self.walks().ended.contains(&(page, false))
        }

        fn count(&self) -> usize {
            self.walks().calls.len()
        }
    }

    impl Render for Walker {
        fn plates(&self, d: &Document, r: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
            self.stub.plates(d, r)
        }

        fn composite(
            &self,
            d: &Document,
            t: &Tile,
            s: &ShownInks,
        ) -> Result<Composite<u16>, DrawError> {
            self.stub.composite(d, t, s)
        }

        fn tints(&self, d: &Document, e: [u16; 4]) -> Result<OwnColor, DrawError> {
            self.stub.tints(d, e)
        }

        fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
            self.stub.from_lab(lab)
        }

        fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
            self.stub.to_lab(color)
        }

        fn size(&self, d: &Document, page: usize) -> Result<[f64; 2], DrawError> {
            self.stub.size(d, page)
        }

        fn raster(&self, d: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
            self.stub.raster(d, page, ppi)
        }

        fn info(&self, document: &Document, cancel: &Cancel) -> FileInfo {
            while self.walks().info_waits && !cancel.is_cancelled() {
                std::thread::sleep(Duration::from_millis(1));
            }
            let mut info = document.info(cancel);
            (self.edit)(&mut info);
            info
        }

        fn color_walk(
            &self,
            walk: &ColorWalk,
            pages: &[u32],
            stop: &WalkStop,
            ended: &(dyn Fn(u32, WalkEnd) + Sync),
        ) {
            self.walks().calls.push(pages.to_vec());
            assert!(!self.walks().panics, "the walk panics");
            let work = || {
                while let Some(begun) = stop.begin(pages) {
                    self.walks().begun.insert(begun.page);
                    while !begun.cancel.is_cancelled() && !self.walks().open.contains(&begun.page) {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    let end = Mutex::new(WalkEnd::Stopped);
                    if !begun.cancel.is_cancelled() {
                        walk.walk(&[begun.page], 1, &WalkStop::default(), &|_, of| {
                            *end.lock().unwrap() = of;
                        });
                    }
                    stop.done(&begun);
                    let end = end.into_inner().unwrap();
                    let whole = !matches!(end, WalkEnd::Stopped);
                    ended(begun.page, end);
                    self.walks().ended.push((begun.page, whole));
                }
            };
            std::thread::scope(|scope| {
                (0..3).for_each(|_| drop(scope.spawn(work)));
            });
        }
    }

    /// A page of DeviceCMYK and of `paint`.
    fn page(paint: &str) -> ObjectsPage {
        let resources = "<< /ColorSpace << /L [/Lab << /WhitePoint [0.9642 1 0.8249] >>] >> >>";
        let content = format!("0 0 0 1 k 0 0 60 100 re f {paint}");
        [String::new(), resources.to_string(), content]
    }

    fn file(folder: &Folder, name: &str, paints: &[&str]) -> std::path::PathBuf {
        let pages: Vec<ObjectsPage> = paints.iter().map(|paint| page(paint)).collect();
        folder.file(name, &objects_pages_pdf("", Vec::new(), &pages))
    }

    const RGB: &str = "0.8 0.2 0.1 rg 70 0 60 100 re f";
    const RGB_AND_FORM: &str = "0.8 0.2 0.1 rg 70 0 60 100 re f /F Do";
    const LAB: &str = "/L cs 60 40 30 sc 70 0 60 100 re f";

    /// A bench whose renderer is a [`Walker`] over `stub`, at a short rest, the map as `map`.
    fn bench(stub: &Arc<Stub>, edit: Edit, map: bool) -> (Bench, Arc<Walker>) {
        let walker = Arc::new(Walker {
            stub: Arc::clone(stub),
            edit,
            walks: Mutex::default(),
        });
        let mut bench = Bench::new(walker.clone(), 4);
        bench.session.set_rest(Duration::from_millis(20));
        bench.session.set_area(bench.window, 300.0, 300.0, 1.0);
        bench.session.set_map(map);
        (bench, walker)
    }

    fn walked(bench: &Bench) -> bool {
        bench.session.walked(bench.window)
    }

    /// Polls past a rest: what is not to come would.
    fn wait(bench: &mut Bench) {
        for _ in 0..60 {
            bench.session.poll(&bench.jobs);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// `walked` and the texts of `remarks.list`.
    fn told(bench: &mut Bench) -> (bool, Vec<String>) {
        let mut cx = RunContext::new(&mut bench.session, Some(bench.window), &bench.jobs)
            .with_texts(bench.registrar.text_tables());
        let registry = bench.registrar.registry();
        let list = (registry.run_json(&mut cx, "remarks.list", json!({}))).expect("the list");
        let texts = list["remarks"].as_array().expect("a list").iter();
        let first = |text: &str| text.split(". ").next().unwrap_or_default().to_string();
        (
            list["walked"].as_bool().expect("a flag"),
            texts
                .map(|remark| first(remark["text"].as_str().expect("a text")))
                .collect(),
        )
    }



    #[test]
    fn a_rest_over_since_the_last_poll_wakes_for_the_walk() {
        use super::{a_rest_unseen_wakes, rest_ends, wakes_now};
        let folder = Folder::new("rest-over-walk");
        let path = file(&folder, "three.pdf", &[RGB, LAB, RGB]);
        let stub = Stub::new(A4, false);
        let (mut bench, walker) = bench(&stub, |_| (), false);
        bench.open(&path);
        bench.poll_until(|_| walker.walks().begun.len() == 3);
        let hour = Duration::from_secs(3600);
        bench.session.set_rest(hour);
        bench.run("view.zoom.set", json!({ "scale": 2.0 }));
        // The guard alone: a walk is no work that `Wait::polled` counts.
        let start = crate::hang_tests::start();
        while bench.session.walk_job.is_some() {
            bench.session.poll(&bench.jobs);
            if walker.stopped(2) && walker.stopped(3) {
                walker.free(1..=3);
            }
            start.check("the walk gives way");
            std::thread::sleep(Duration::from_millis(1));
        }
        // The sharp pass first: it too waits for the rest. Memory short holds the walk back.
        bench.session.on_pressure(crate::Pressure::Critical);
        bench.session.set_rest(Duration::ZERO);
        bench.drain(&stub);
        let begun = |session: &Session| session.walk_job.is_some();
        assert!(bench.session.walk_due() && !begun(&bench.session));
        bench.session.set_rest(hour);
        bench.session.poll(&bench.jobs);
        let over = rest_ends(&mut bench.session);
        assert_eq!(bench.session.wake_at(), Some(over));
        bench.session.poll(&bench.jobs);
        assert!(!begun(&bench.session) && !wakes_now(&bench.session));

        bench.session.on_pressure(crate::Pressure::Normal);
        bench.session.set_rest(hour);
        a_rest_unseen_wakes(&mut bench.session, &bench.jobs, begun);
        bench.drain(&stub);
    }

    /// The sentence of today until the walk ends, its kinds in the same place then: with the map
    /// off, on, and done before the information came; the map waits while the walk runs.
    #[test]
    fn the_kinds_come_when_the_pages_are_walked() {
        let folder = Folder::new("walk-kinds");
        let path = file(&folder, "kinds.pdf", &[RGB, LAB]);
        for (map, before) in [(false, false), (true, false), (true, true)] {
            let what = format!("the map {map}, before {before}");
            let (mut bench, walker) = bench(&Stub::new(A4, false), |_| (), map);
            let window = bench.window;
            walker.walks().info_waits = before;
            bench.open(&path);
            if before {
                bench.poll_until(|session| {
                    let map = &session.view(window).expect("a view").map;
                    !map.pins.is_empty() && !map.in_flight && !session.map_ready(window)
                });
                assert!(!walked(&bench), "{what}: the information is to come");
                walker.walks().info_waits = false;
            }
            bench.poll_until(|_| walker.walks().begun.len() == 2);
            wait(&mut bench);
            assert!(!bench.view().map.in_flight, "{what}: it waits");
            let pages = [
                "RGB objects in a CMYK file: page 1",
                "Lab objects in a CMYK file: page 2",
            ];
            assert_eq!(
                told(&mut bench),
                (false, pages.map(String::from).to_vec()),
                "{what}"
            );
            walker.free(1..=2);
            bench.poll_until(|session| session.walked(window));
            let kinds = [
                "RGB objects in a CMYK file: fills and strokes (page 1)",
                "Lab objects in a CMYK file: fills and strokes (page 2)",
            ];
            assert_eq!(
                told(&mut bench),
                (true, kinds.map(String::from).to_vec()),
                "{what}"
            );
            assert_eq!(walker.walks().calls, [[1, 2]], "{what}");
            if map {
                bench.poll_until(|session| {
                    !session.view(window).expect("a view").map.pins.is_empty()
                });
            }
        }
    }

    /// A zoom in the middle: the page begun first runs on, the map beside it, and the next rest walks
    /// those left and no other; the one page of a file ends without a second start.
    #[test]
    fn a_walk_gives_way_and_keeps_its_pages() {
        let folder = Folder::new("walk-way");
        let path = file(&folder, "four.pdf", &[RGB; 4]);
        let (mut bench, walker) = bench(&Stub::new(A4, false), |_| (), true);
        let window = bench.window;
        bench.open(&path);
        bench.poll_until(|_| walker.walks().begun.len() == 3);
        bench.run("view.zoom.set", json!({ "scale": 1.6 }));
        bench.poll_until(|_| walker.stopped(2) && walker.stopped(3));
        assert!(!walker.stopped(1), "the first runs on");
        bench.poll_until(|session| session.view(window).expect("a view").map.in_flight);
        wait(&mut bench);
        assert_eq!(walker.count(), 1, "no second walk beside it");
        walker.free([1]);
        bench.poll_until(|_| walker.count() == 2);
        assert!(walker.whole(1));
        assert_eq!(walker.walks().calls[1], [2, 3, 4], "those left");
        assert!(!walked(&bench));
        walker.free(2..=4);
        bench.poll_until(|session| session.walked(window));
        assert_eq!(walker.count(), 2);

        let path = file(&folder, "one.pdf", &[RGB]);
        let (mut bench, walker) = self::bench(&Stub::new(A4, false), |_| (), true);
        bench.open(&path);
        bench.poll_until(|_| !walker.walks().begun.is_empty());
        for scale in [1.6, 0.8] {
            bench.run("view.zoom.set", json!({ "scale": scale }));
            wait(&mut bench);
        }
        walker.free([1]);
        bench.poll_until(|session| session.walked(window));
        assert_eq!(walker.walks().ended, [(1, true)], "one start");
        assert_eq!(walker.count(), 1);
    }

    /// The walk waits for a picture, a search and a page in small in flight, and gives way to the
    /// last two; a page in small without room holds nothing. A document forgotten stops it whole.
    #[test]
    fn the_walk_comes_after_what_a_person_waits_for() {
        let folder = Folder::new("walk-order");
        let path = file(&folder, "three.pdf", &[RGB; 3]);
        let stub = Stub::new(A4, true);
        let (mut bench, walker) = bench(&stub, |_| (), false);
        super::inks::points(&mut bench);
        let window = bench.window;
        bench.open(&path);
        bench.poll_until(|_| stub.calls() > 0);
        let read = |session: &Session| {
            let id = session.view(window).and_then(View::document);
            id.is_some_and(|id| matches!(session.file_info(id), Some(InfoState::Ready(_))))
        };
        bench.poll_until(read);
        wait(&mut bench);
        assert_eq!(walker.count(), 0, "a picture is due");
        let (_, held) = bench.hold(Kind::Search, u64::MAX);
        for _ in 0..60 {
            stub.open_all();
            bench.session.poll(&bench.jobs);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(walker.count(), 0, "a search runs");

        // Pages in small wanted, one at once and none with room.
        bench.session.set_thumbnail_calls(1);
        let room = std::mem::take(&mut bench.session.thumbnailing.bytes);
        bench.run("window.drawer", json!({ "id": crate::PAGES, "open": true }));
        let near = crate::Near {
            cells: 1..=3,
            pages: 1..=3,
            scale: 1.0,
        };
        bench.session.set_near(window, near);
        drop(held);
        let start = crate::hang_tests::start();
        while walker.walks().begun.len() < 3 {
            stub.open_all();
            bench.session.poll(&bench.jobs);
            start.check("the walk begins");
            std::thread::sleep(Duration::from_millis(1));
        }
        // With room for one: its picture is held by the stub. Its thread may come to the stub only
        // after the walk's threads have stopped.
        let calls = stub.calls();
        bench.session.thumbnailing.bytes = room;
        bench.poll_until(|_| walker.stopped(2) && walker.stopped(3) && stub.calls() > calls);
        assert!(!walker.stopped(1), "a page in small");
        walker.free([1]);
        bench.poll_until(|_| walker.whole(1));
        wait(&mut bench);
        assert_eq!(walker.count(), 1, "a page in small is in flight");
        walker.walks().begun.clear();
        while walker.count() < 2 {
            stub.open_all();
            bench.session.poll(&bench.jobs);
            start.check("the walk goes on");
            std::thread::sleep(Duration::from_millis(1));
        }
        bench.poll_until(|_| walker.walks().begun.len() > 1);
        assert_eq!(walker.walks().calls[1], [2, 3]);

        walker.walks().ended.clear();
        bench.run(
            "window.drawer",
            json!({ "id": crate::PAGES, "open": false }),
        );
        bench.open(&file(&folder, "other.pdf", &["0 0 0 0.5 k 9 9 9 9 re f"]));
        while !(walker.stopped(2) && walker.stopped(3)) {
            stub.open_all();
            bench.session.poll(&bench.jobs);
            start.check("a forgotten document's walk stops whole");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// `walked` is true wherever no walk will come, and after one that panicked.
    #[test]
    fn no_walk_to_wait_for() {
        let folder = Folder::new("walk-none");
        let rgb = file(&folder, "rgb.pdf", &[RGB]);
        let cmyk = file(&folder, "cmyk.pdf", &["0 0 0 0.5 k 9 9 9 9 re f"]);
        let refused = |info: &mut FileInfo| {
            info.report = Err(Refused {
                code: "pdf.malformed".to_string(),
                message: "a refused report".to_string(),
            });
        };
        let none: [(&str, _, Edit); 3] = [
            ("no page to walk", &cmyk, |_| ()),
            ("a refused report", &rgb, refused),
            ("failed information", &rgb, |_| panic!("a failed gathering")),
        ];
        for (what, path, edit) in none {
            let (mut bench, walker) = bench(&Stub::new(A4, false), edit, false);
            let window = bench.window;
            bench.open(path);
            bench.poll_until(|session| session.walked(window));
            wait(&mut bench);
            assert_eq!(walker.count(), 0, "{what}");
        }

        let (mut bench, walker) = bench(&Stub::new(A4, false), |_| (), false);
        let window = bench.window;
        walker.walks().panics = true;
        bench.open(&rgb);
        bench.poll_until(|_| walker.count() == 1);
        bench.poll_until(|session| session.walked(window));
        wait(&mut bench);
        let page = vec!["RGB objects in a CMYK file".to_string()];
        assert_eq!(told(&mut bench), (true, page), "as before the walk");
        assert_eq!(walker.count(), 1, "not begun again");

        let (mut bench, walker) = self::bench(&Stub::new(A4, false), |_| (), false);
        walker.walks().info_waits = true;
        bench.open(&rgb);
        bench.first_picture(bench.window);
        assert!(!walked(&bench), "the information is to come");
        let id = bench.view().document().expect("the document");
        let made = MadeOf {
            id: "test.made".to_string(),
            format: "Made".to_string(),
            bytes: 1,
            hash: [1; 32],
            hash_time: Duration::ZERO,
            time: Duration::ZERO,
            lines: false,
        };
        let pdf = std::fs::read(&rgb).expect("the file");
        let open = bench.session.documents.get_mut(&id).expect("open");
        open.document = Document::open_made(pdf, made).expect("it opens");
        assert!(walked(&bench), "a made PDF");
    }

    /// the area shown changes nothing the walk found, begins no
    /// walk again and ends none: one in flight goes on for the document shown.
    #[test]
    fn the_area_shown_leaves_the_walk_alone() {
        use ifpdf_view_document::testing::{cmyk_profile, form, icc_stream};
        let folder = Folder::new("walk-area");
        let group = "/Group << /S /Transparency /I true /CS [/ICCBased 3 0 R] >>";
        let objects = vec![
            icc_stream(&cmyk_profile("Shop")),
            form(group, "<< >>", "0 0 0 1 k 0 0 200 100 re f"),
        ];
        let resources = "<< /ColorSpace << /P0 [/ICCBased 3 0 R] >> /XObject << /F 4 0 R >> >>";
        let page = ["/CropBox [10 10 190 90]", resources, RGB_AND_FORM].map(String::from);
        let pdf = objects_pages_pdf("", objects, &[page.clone(), page.clone(), page]);
        let path = folder.file("group.pdf", &pdf);
        let turn = |bench: &mut Bench, on: bool| {
            bench.run("view.media", json!({ "shown": on }));
            let window = bench.window;
            bench.poll_until(|session| {
                let id = session.view(window).and_then(|view| view.document());
                id.is_some_and(|id| session.documents[&id].document.shows_media() == on)
            });
        };
        let known = |bench: &mut Bench| {
            let profiles = format!("{:?}", bench.session.converting(bench.window));
            (told(bench), profiles)
        };
        let open = || {
            let (mut bench, walker) = bench(&Stub::new(A4, false), |_| (), false);
            bench.open(&path);
            bench.poll_until(|_| walker.walks().begun.len() == 3);
            (bench, walker)
        };

        let (mut bench, walker) = open();
        let window = bench.window;
        let before = known(&mut bench);
        walker.free(1..=3);
        bench.poll_until(|session| session.walked(window));
        let after = known(&mut bench);
        assert_ne!(before, after, "the walk found something");
        assert!(after.1.contains("Shop"), "{after:?}");
        for on in [true, false] {
            turn(&mut bench, on);
            assert_eq!(known(&mut bench), after, "the switch {on}");
            bench.session.settle(&bench.jobs);
            assert_eq!(known(&mut bench), after, "the switch {on}, at rest");
            assert!(!bench.session.walk_due(), "the switch {on}");
        }
        assert_eq!(walker.count(), 1);

        let (mut bench, walker) = open();
        walker.free([1]);
        bench.poll_until(|_| walker.whole(1));
        for on in [true, false, true] {
            turn(&mut bench, on);
            assert!(!walked(&bench), "pages are left");
        }
        walker.free(2..=3);
        let window = bench.window;
        bench.poll_until(|session| session.walked(window));
        bench.session.settle(&bench.jobs);
        assert_eq!(known(&mut bench), after);
        assert!(!bench.session.walk_due());
        let mut whole: Vec<u32> = (walker.walks().ended.iter())
            .filter_map(|(page, whole)| whole.then_some(*page))
            .collect();
        whole.sort_unstable();
        assert_eq!(whole, [1, 2, 3], "each page once");
    }
}

/// the page's sheet right after a zoom, before any poll, is the raster of the new ppi:
/// with the old one's the page would jump there and back; and the engine is asked for it once a page
/// and ppi, not at every move of the pointer.
#[test]
fn the_sheet_is_the_new_ppis_before_a_poll() {
    let (mut bench, stub, _folder) = tiles_bench("sheet", &[[595, 842]]);
    bench.drain(&stub);
    let sides = |bench: &Bench| {
        let ppi = bench.session.view(bench.window).unwrap().ppi();
        let sheet = bench.session.sheet(bench.window).expect("a page's sheet");
        (ppi, sheet.sides)
    };
    let (before, _) = sides(&bench);
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    let asked = stub.rasters.load(Ordering::SeqCst);
    let (ppi, now) = sides(&bench);
    assert_ne!(ppi, before);
    for _ in 0..100 {
        assert_eq!(sides(&bench), (ppi, now));
    }
    assert!(
        stub.rasters.load(Ordering::SeqCst) <= asked + 1,
        "asked once"
    );
    let side = |pt: f64| (pt * f64::from(ppi) / 72.0).ceil() as u32;
    assert_eq!(now, (side(595.0), side(842.0)), "the stub's raster");
}

/// Linked windows.
mod linked {
    use super::*;
    use crate::extension::PageRect;
    use crate::history::Spot;
    use crate::link::{Follow, Place, Stand, follow};
    use crate::session::places::{Opened as Row, Places, Which};
    use crate::{Invocation, RepeatBox};

    const ONE: [f64; 2] = [800.0, 600.0];
    const TWO: [f64; 2] = [500.0, 700.0];
    /// A pan to the limits.
    const FAR: f64 = 1.0e6;

    /// The bench's window and one more, each with a file of its own, drained.
    struct Pair {
        bench: Bench,
        stub: Arc<Stub>,
        folder: Folder,
        one: WindowId,
        two: WindowId,
    }

    impl Pair {
        /// The first window of `areas` first.
        fn new(name: &str, stub: Arc<Stub>, areas: [[f64; 2]; 2]) -> Pair {
            let folder = Folder::new(name);
            let mut bench = Bench::new(stub.clone(), 2);
            let one = bench.window;
            let two = bench.session.open_window();
            let pages = [[595, 842]; 8];
            for (window, name, pages, [width, height]) in [
                (one, "a.pdf", &pages[..], areas[0]),
                (two, "b.pdf", &pages[1..], areas[1]),
            ] {
                bench.session.set_area(window, width, height, 1.0);
                let path = folder.file(name, &pdf(pages));
                bench.run_in(window, "file.open", json!({ "path": path }));
            }
            bench.drain(&stub);
            Pair {
                bench,
                stub,
                folder,
                one,
                two,
            }
        }

        fn plain(name: &str) -> Pair {
            Pair::new(name, Stub::new(A4, false), [ONE, TWO])
        }

        fn run(&mut self, window: WindowId, id: &str, settings: Value) {
            self.bench.run_in(window, id, settings);
        }

        fn view(&self, window: WindowId) -> &View {
            self.bench.session.view(window).expect("the window")
        }

        fn spot(&self, window: WindowId) -> Spot {
            self.view(window).spot().expect("a page")
        }

        fn link(&mut self) {
            let with = json!({ "window": self.two.0 });
            self.run(self.one, "view.link", with);
        }

        /// The scale, and the page's point at the area's middle.
        fn stand(&mut self, window: WindowId, scale: f64, at: [f64; 2]) {
            self.run(window, "view.zoom.set", json!({ "scale": scale }));
            let view = self.view(window);
            let ([x, y], [middle, level]) = (view.area_point(at).expect("a page"), view.center());
            self.bench.session.pan(window, middle - x, level - y);
        }

        /// The next move of either is a step of its own.
        fn settle(&mut self) {
            for window in [self.one, self.two] {
                self.bench
                    .session
                    .with_view(window, |view| view.history.settle());
            }
        }

        fn steps(&self, window: WindowId) -> usize {
            steps(self.view(window))
        }
    }

    /// The places behind a view.
    fn steps(view: &View) -> usize {
        let mut history = view.history.within(usize::MAX);
        let mut here = view.spot().expect("a page");
        let mut steps = 0;
        while let Some(to) = history.step(here, true) {
            here = to;
            steps += 1;
        }
        steps
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    fn same(a: &Spot, b: &Spot) -> bool {
        let centers = a.center.expect("a page").into_iter();
        (a.page, a.orientation) == (b.page, b.orientation)
            && near(a.scale, b.scale)
            && (centers.zip(b.center.expect("a page"))).all(|(a, b)| near(a, b))
    }

    /// Two windows before a move, and how the second stands to the first.
    struct Before {
        own: Place,
        stand: Stand,
        spots: [Spot; 2],
        steps: [usize; 2],
    }

    fn before(session: &Session, [one, two]: [WindowId; 2]) -> Before {
        let of = |window: WindowId| session.view(window).expect("the window");
        let place = |window: WindowId| of(window).place().expect("a page");
        Before {
            own: place(two),
            stand: Stand::read(&place(two), &place(one), false),
            spots: [one, two].map(|window| of(window).spot().expect("a page")),
            steps: [one, two].map(|window| steps(of(window))),
        }
    }

    /// The second window stands where the first asks it to be.
    fn follows(session: &Session, [one, two]: [WindowId; 2], was: &Before, what: &str) {
        let view = session.view(two).expect("the window");
        let place = |window: WindowId| {
            (session.view(window))
                .and_then(View::place)
                .expect("a page")
        };
        let (leader, now) = (place(one), place(two));
        let Follow::To {
            page,
            orientation,
            scale,
            center,
        } = follow(&leader, &was.stand, &was.own, view.pages())
        else {
            panic!("{what}: a page");
        };
        assert_eq!((now.page, now.orientation), (page, orientation), "{what}");
        assert!(near(now.scale, scale), "{what}: {} for {scale}", now.scale);
        for axis in [0, 1] {
            let to = if now.moves[axis] {
                center[axis]
            } else {
                now.middle[axis]
            };
            assert!(near(now.center[axis], to), "{what}: {now:?} for {center:?}");
        }
    }

    /// the follower's place comes of the leader's alone, whatever its own limits forbade on the
    /// way; a page that fits stays in its middle.
    #[test]
    fn a_follower_comes_back() {
        let mut pair = Pair::plain("linked-back");
        let (one, two) = (pair.one, pair.two);
        pair.stand(one, 2.0, [250.0, 300.0]);
        let still = pair.spot(two);
        assert_eq!(pair.view(two).zoom(), Zoom::Fit);
        pair.link();
        pair.run(one, "view.pan", json!({ "dx": -40.0, "dy": 25.0 }));
        assert!(same(&pair.spot(two), &still), "a page at Fit stays");

        pair.run(one, "view.unlink", json!({}));
        pair.stand(one, 2.0, [250.0, 300.0]);
        pair.stand(two, 1.7, [280.0, 420.0]);
        pair.link();
        let [first, start] = [one, two].map(|window| pair.spot(window));
        for far in [-FAR, FAR] {
            pair.run(one, "view.pan", json!({ "dx": far, "dy": far }));
        }
        let [x, y] = pair.spot(two).center.expect("a page");
        assert!(
            near(x, 30.0) && near(y, 120.0),
            "at the leader's corner: {x}, {y}"
        );
        pair.run(one, "view.pan", json!({ "dx": -FAR, "dy": -FAR }));
        let [x, y] = pair.spot(two).center.expect("a page");
        assert!(
            near(x, A4[0]) && near(y, A4[1]),
            "stopped by its own limits"
        );
        for scale in [MAX_LEVEL, MIN_LEVEL] {
            pair.run(one, "view.zoom.set", json!({ "scale": scale }));
        }
        let center = first.center.expect("a page");
        pair.stand(one, 2.0, center);
        assert!(same(&pair.spot(one), &first), "the leader is back");
        let now = pair.spot(two);
        assert!(same(&now, &start), "{now:?} for {start:?}");
    }

    fn rect(page: usize, [left, bottom, right, top]: [f64; 4]) -> PageRect {
        PageRect {
            page,
            left,
            bottom,
            right,
            top,
        }
    }

    /// every way of a move to the lead, and what leads nothing.
    #[test]
    fn every_move_leads_once() {
        type Act = fn(&mut Pair);
        let run: [(&str, Act); 9] = [
            ("a page", |pair| {
                pair.run(pair.one, "view.page.next", json!({}))
            }),
            ("a pan", |pair| {
                pair.run(pair.one, "view.pan", json!({ "dx": -30.0, "dy": -20.0 }));
            }),
            ("a zoom about a point", |pair| {
                let at = json!({ "scale": 2.2, "at": { "x": 300.0, "y": 200.0 } });
                pair.run(pair.one, "view.zoom.set", at);
            }),
            ("a zoomed rectangle", |pair| {
                let sides = json!({ "left": 350.0, "top": 250.0, "right": 650.0, "bottom": 480.0 });
                pair.run(pair.one, "view.zoom.rect", sides);
            }),
            ("a turn", |pair| {
                pair.run(pair.one, "view.turn.clockwise", json!({}));
            }),
            ("the back side", |pair| {
                pair.run(pair.one, "view.back", json!({}))
            }),
            ("a place shown by an extension", |pair| {
                let by = Invocation::bare("view.pan");
                let place = rect(2, [300.0, 200.0, 420.0, 300.0]);
                pair.bench.session.show_place(pair.one, None, place, by);
            }),
            ("a row of Messages", |pair| {
                let places = Places {
                    list: vec![rect(2, [300.0, 200.0, 420.0, 300.0])],
                    more: false,
                };
                let row = Row::Remark(0);
                (pair.bench.session)
                    .show_row(
                        pair.one,
                        2,
                        row,
                        &places,
                        Which::Own,
                        Invocation::bare("view.pan"),
                    )
                    .expect("a place");
            }),
            ("the place before", |pair| {
                pair.run(pair.one, "view.place.previous", json!({}));
            }),
        ];
        for (what, act) in run {
            let mut pair = Pair::plain("linked-moves");
            let both = [pair.one, pair.two];
            pair.stand(pair.one, 1.9, [280.0, 380.0]);
            pair.stand(pair.two, 2.6, [300.0, 430.0]);
            pair.settle();
            if what == "the place before" {
                pair.run(pair.one, "view.pan", json!({ "dx": 60.0, "dy": 35.0 }));
                pair.settle();
            }
            pair.link();
            let was = before(&pair.bench.session, both);
            act(&mut pair);
            assert!(!same(&pair.spot(pair.one), &was.spots[0]), "{what}: moved");
            follows(&pair.bench.session, both, &was, what);
            assert_eq!(
                pair.steps(pair.two),
                was.steps[1] + 1,
                "{what}: the follower's"
            );
            let led = if what == "the place before" {
                was.steps[0] - 1
            } else {
                was.steps[0] + 1
            };
            assert_eq!(pair.steps(pair.one), led, "{what}: the leader's");
        }
    }


    #[test]
    fn a_new_stage_leads() {
        let trimmed = || {
            Stub::known(Stub {
                boxes: PageBoxes {
                    trim: shown(true, [100.0, 100.0, 400.0, 500.0]),
                    ..STUB_BOXES
                },
                ..Arc::into_inner(Stub::new(A4, false)).expect("its own")
            })
        };
        type Act = fn(&mut Pair);
        let acts: [(&str, bool, [usize; 2], Act); 3] = [
            // Every Fit of a page is one place to the history of the window that is switched.
            ("the repeat switched", false, [0, 1], |pair| {
                pair.run(pair.one, "repeat.on", json!({}));
            }),
            ("a resize", false, [0; 2], |pair| {
                pair.bench.session.set_area(pair.one, 620.0, 470.0, 1.0);
            }),
            ("another frame", true, [0; 2], |pair| {
                pair.run(pair.one, "repeat.by", json!({ "frame": RepeatBox::Media }));
                pair.bench.drain(&pair.stub.clone());
            }),
        ];
        for (what, repeats, [led, followed], act) in acts {
            let mut pair = Pair::new("linked-stage", trimmed(), [ONE, TWO]);
            let both = [pair.one, pair.two];
            if repeats {
                pair.run(pair.one, "repeat.on", json!({}));
                pair.bench.drain(&pair.stub.clone());
            }
            pair.stand(pair.two, 1.6, [280.0, 380.0]);
            assert_eq!(pair.view(pair.one).zoom(), Zoom::Fit, "{what}");
            pair.settle();
            pair.link();
            let was = before(&pair.bench.session, both);
            act(&mut pair);
            let now = pair.spot(pair.one);
            assert_eq!(pair.view(pair.one).zoom(), Zoom::Fit, "{what}");
            assert!(!near(now.scale, was.spots[0].scale), "{what}: another Fit");
            follows(&pair.bench.session, both, &was, what);
            let steps = both.map(|window| pair.steps(window));
            assert_eq!(
                steps,
                [was.steps[0] + led, was.steps[1] + followed],
                "{what}"
            );
        }
    }


    #[test]
    fn an_ink_read_leads() {
        use ifpdf_view_document::testing::staggered_pdf;
        let folder = Folder::new("linked-ink");
        let mut bench = Bench::new(Arc::new(ifpdf_view_drawing::EngineRender), 2);
        super::inks::points(&mut bench);
        let path = folder.file("staggered.pdf", &staggered_pdf());
        let both = [bench.window, bench.session.open_window()];
        let [one, two] = both;
        for (window, [width, height]) in [(one, [480.0, 320.0]), (two, [300.0, 380.0])] {
            bench.session.set_area(window, width, height, 1.0);
            bench.run_in(window, "file.open", json!({ "path": path }));
        }
        super::breaks::settle(&mut bench);
        bench.run_in(one, "repeat.on", json!({}));
        super::breaks::settle(&mut bench);
        bench.run_in(two, "view.zoom.set", json!({ "scale": 1.5 }));
        for window in both {
            (bench.session).with_view(window, |view| view.history.settle());
        }
        bench.run_in(one, "view.link", json!({ "window": two.0 }));
        let was = before(&bench.session, both);
        bench.run_in(one, "repeat.by", json!({ "frame": "ink" }));
        let fit = |bench: &Bench| bench.session.view(one).expect("the window").scale();
        super::breaks::settle(&mut bench);
        assert!(!near(fit(&bench), was.spots[0].scale), "another Fit");
        follows(&bench.session, both, &was, "an ink read");
        let steps = both.map(|window| steps(bench.session.view(window).expect("the window")));
        assert_eq!(steps, was.steps);
    }


    #[test]
    fn what_leads_nothing() {
        type Act = fn(&mut Pair);
        let acts: [(&str, Act); 3] = [
            ("a resize at a plain scale", |pair| {
                pair.bench.session.set_area(pair.one, 790.0, 610.0, 1.0);
            }),
            ("a pan against the edge", |pair| {
                pair.run(pair.one, "view.pan", json!({ "dx": FAR, "dy": FAR }));
            }),
            ("a window alone", |pair| {
                pair.run(pair.one, "view.link.alone", json!({}));
                pair.run(pair.one, "view.pan", json!({ "dx": -50.0, "dy": -50.0 }));
            }),
        ];
        for (what, act) in acts {
            let mut pair = Pair::plain("linked-still");
            pair.stand(pair.one, 1.9, [280.0, 380.0]);
            pair.run(pair.one, "view.pan", json!({ "dx": FAR, "dy": FAR }));
            pair.stand(pair.two, 2.6, [300.0, 430.0]);
            pair.settle();
            pair.link();
            let (still, steps) = (pair.spot(pair.two), pair.steps(pair.two));
            act(&mut pair);
            assert_eq!(pair.spot(pair.two), still, "{what}");
            assert_eq!(pair.steps(pair.two), steps, "{what}");
        }

        // A follower that its own limits stop does not pull the leader back.
        let mut pair = Pair::plain("linked-still");
        pair.stand(pair.one, 1.9, [280.0, 380.0]);
        pair.stand(pair.two, 1.7, [150.0, 210.0]);
        pair.link();
        pair.run(pair.one, "view.pan", json!({ "dx": FAR, "dy": FAR }));
        let [x, y] = pair.spot(pair.one).center.expect("a page");
        assert!(near(x, 0.0) && near(y, 0.0), "{x}, {y}");

        // A follower at Fit with no page for the leader's, resized: the leader stays at its page.
        let mut pair = Pair::plain("linked-still");
        pair.link();
        pair.run(pair.one, "view.page.last", json!({}));
        let (still, scale) = (pair.spot(pair.one), pair.view(pair.two).scale());
        pair.bench.session.set_area(pair.two, 390.0, 540.0, 1.0);
        assert_ne!(pair.view(pair.two).scale(), scale, "at Fit another scale");
        assert_eq!(pair.spot(pair.one), still, "no page for the leader's");

        // Three at Fit, the leader at a page the second has not: a resize of any but the leader
        // takes nobody off a page.
        let third = |pair: &mut Pair, name: &str, pages: usize| {
            let three = pair.bench.session.open_window();
            pair.bench.session.set_area(three, 640.0, 480.0, 1.0);
            let path = pair.folder.file(name, &pdf(&[[595, 842]; 8][..pages]));
            pair.run(three, "file.open", json!({ "path": path }));
            pair.bench.drain(&pair.stub.clone());
            three
        };
        type Gone = fn(&mut Pair);
        let gone: [(&str, Gone); 3] = [
            ("closed", |pair| {
                pair.bench.session.close_window(pair.one);
            }),
            ("unlinked", |pair| {
                pair.run(pair.one, "view.unlink", json!({}))
            }),
            ("alone", |pair| {
                pair.run(pair.one, "view.link.alone", json!({}));
            }),
        ];
        for (what, gone) in gone {
            let mut pair = Pair::plain("linked-still");
            let three = third(&mut pair, "c.pdf", 8);
            pair.link();
            pair.run(three, "view.link", json!({ "window": pair.one.0 }));
            pair.run(pair.one, "view.page.last", json!({}));
            gone(&mut pair);
            assert_eq!(pair.spot(three).page, 8, "{what}");
            pair.bench.session.set_area(pair.two, 390.0, 540.0, 1.0);
            assert_eq!(pair.spot(three).page, 8, "the leader {what}");
        }

        // One linked with the follower that has no page for the leader's.
        let mut pair = Pair::plain("linked-still");
        let three = third(&mut pair, "c.pdf", 7);
        pair.link();
        pair.run(pair.one, "view.page.last", json!({}));
        pair.run(three, "view.link", json!({ "window": pair.two.0 }));
        pair.bench.session.set_area(three, 390.0, 540.0, 1.0);
        assert_eq!(pair.spot(pair.one).page, 8, "one linked since");

        // One of no area while the leader went, then with another area than before.
        let mut pair = Pair::plain("linked-still");
        pair.link();
        pair.bench.session.set_area(pair.two, 0.0, 0.0, 1.0);
        pair.run(pair.one, "view.page.last", json!({}));
        pair.bench.session.set_area(pair.two, 390.0, 540.0, 1.0);
        assert_eq!(pair.spot(pair.one).page, 8, "one of no area since");

        // The last leader of no area while the other is resized, then with its area again.
        let mut pair = Pair::plain("linked-still");
        pair.link();
        pair.run(pair.one, "view.page.last", json!({}));
        pair.bench.session.set_area(pair.one, 0.0, 0.0, 1.0);
        pair.bench.session.set_area(pair.two, 390.0, 540.0, 1.0);
        pair.bench.session.set_area(pair.one, ONE[0], ONE[1], 1.0);
        assert_eq!(pair.spot(pair.one).page, 8, "the leader of no area");

        // A follower of no area, and the last leader closed.
        let mut pair = Pair::plain("linked-still");
        let three = third(&mut pair, "c.pdf", 8);
        pair.link();
        pair.run(three, "view.link", json!({ "window": pair.one.0 }));
        pair.run(pair.one, "view.page.last", json!({}));
        pair.bench.session.set_area(three, 0.0, 0.0, 1.0);
        pair.bench.session.close_window(pair.one);
        pair.bench.session.set_area(pair.two, 390.0, 540.0, 1.0);
        pair.bench.session.set_area(three, 640.0, 480.0, 1.0);
        assert_eq!(pair.spot(three).page, 8, "a follower of no area");
    }

    /// what ends a link and what does not.
    #[test]
    fn the_ends_of_a_link() {
        let linked =
            |pair: &Pair| [pair.one, pair.two].map(|window| pair.bench.session.linked(window));
        let start = |name: &str| {
            let mut pair = Pair::plain(name);
            pair.stand(pair.one, 1.9, [280.0, 380.0]);
            pair.stand(pair.two, 2.6, [300.0, 430.0]);
            pair.link();
            pair
        };
        let pan = json!({ "dx": -20.0, "dy": -10.0 });

        // Another file, while it opens and once it stands; one that does not open.
        let mut pair = start("linked-ends");
        let both = [pair.one, pair.two];
        let broken = pair.folder.file("broken.pdf", b"no PDF");
        let other = pair.folder.file("other.pdf", &pdf(&[[595, 842]]));
        for (path, stays) in [(broken, true), (other, false)] {
            pair.run(pair.one, "file.open", json!({ "path": path }));
            assert_eq!(linked(&pair), [true; 2], "while it opens");
            let was = before(&pair.bench.session, both);
            pair.run(pair.one, "view.pan", pan.clone());
            assert!(!same(&pair.spot(pair.two), &was.spots[1]), "it leads");
            follows(&pair.bench.session, both, &was, "while it opens");
            pair.bench.drain(&pair.stub.clone());
            assert_eq!(linked(&pair), [stays; 2], "at the end");
        }

        // The last leader closes: nothing asks for a place any more.
        let mut pair = start("linked-ends");
        pair.run(pair.one, "view.pan", pan.clone());
        pair.bench.session.close_window(pair.one);
        assert!(!pair.bench.session.linked(pair.two));
        let still = pair.spot(pair.two);
        pair.bench.session.set_area(pair.two, 510.0, 690.0, 1.0);
        assert!(same(&pair.spot(pair.two), &still), "nothing moves");
    }


    #[test]
    fn a_closed_leader_leads_nothing() {
        let mut pair = Pair::plain("linked-closed");
        let three = pair.bench.session.open_window();
        pair.bench.session.set_area(three, 640.0, 480.0, 1.0);
        let path = pair.folder.file("c.pdf", &pdf(&[[595, 842]; 3]));
        pair.run(three, "file.open", json!({ "path": path }));
        pair.bench.drain(&pair.stub.clone());
        for (window, scale) in [(pair.one, 1.9), (pair.two, 2.6), (three, 2.1)] {
            pair.stand(window, scale, [290.0, 400.0]);
        }
        pair.link();
        pair.run(three, "view.link", json!({ "window": pair.one.0 }));
        pair.run(pair.one, "view.pan", json!({ "dx": -20.0, "dy": -10.0 }));
        pair.bench.session.close_window(pair.one);
        assert!(pair.bench.session.linked(three), "two are left");
        let still = [pair.two, three].map(|window| pair.spot(window));
        pair.bench.session.set_area(pair.two, 510.0, 690.0, 1.0);
        let now = [pair.two, three].map(|window| pair.spot(window));
        assert!(now.iter().zip(&still).all(|(a, b)| same(a, b)), "{now:?}");
    }


    #[test]
    fn a_reload_keeps_the_link() {
        // Which leads last, and which goes alone first.
        for (reloaded_leads, alone, pages) in
            [(false, false, 3), (true, false, 3), (false, true, 8)]
        {
            let what = format!("{reloaded_leads}, {alone}");
            let mut pair = Pair::plain("linked-reload");
            pair.stand(pair.one, 1.9, [280.0, 380.0]);
            pair.stand(pair.two, 2.6, [300.0, 430.0]);
            pair.link();
            let both = [pair.one, pair.two];
            let was = before(&pair.bench.session, [pair.two, pair.one]);
            let leader = both[usize::from(!reloaded_leads)];
            pair.run(leader, "view.page.go", json!({ "page": 5 }));
            pair.run(leader, "view.pan", json!({ "dx": -20.0, "dy": -10.0 }));
            assert_eq!(pair.spot(pair.one).page, pair.spot(pair.two).page);
            if alone {
                pair.run(pair.one, "view.link.alone", json!({}));
                pair.run(pair.one, "view.pan", json!({ "dx": 35.0, "dy": 25.0 }));
            }
            let still = both.map(|window| pair.spot(window));
            let mut version = pdf(&vec![[595, 842]; pages]);
            version.extend_from_slice(b"% another version\n");
            let path = pair.folder.file("a.pdf", &version);
            let time = std::time::SystemTime::now() + Duration::from_secs(20);
            let file = std::fs::File::options().write(true).open(path);
            file.and_then(|file| file.set_modified(time))
                .expect("its time is set");
            pair.run(pair.one, "file.reload", json!({}));
            pair.bench.session.settle(&pair.bench.jobs);
            let now = both.map(|window| pair.spot(window));
            assert_eq!(pair.view(pair.one).pages(), pages, "{what}: reloaded");
            assert!(
                both.iter().all(|window| pair.bench.session.linked(*window)),
                "{what}"
            );
            if alone {
                assert!(pair.bench.session.linked_alone(pair.one), "{what}");
                assert!(
                    now.iter().zip(&still).all(|(a, b)| same(a, b)),
                    "{what}: {now:?}"
                );
            } else if reloaded_leads {
                assert_eq!((now[0].page, now[1].page), (3, 3), "{what}");
                follows(&pair.bench.session, [pair.two, pair.one], &was, &what);
            } else {
                // The last leader has a page 5, the version has not: it says so and stays.
                assert_eq!((now[0].page, now[1].page), (3, 5), "{what}");
                pair.run(pair.two, "view.page.go", json!({ "page": 2 }));
                follows(&pair.bench.session, [pair.two, pair.one], &was, &what);
            }
        }
    }


    #[test]
    fn a_document_made_anew() {
        let folder = Folder::new("linked-anew");
        let mut bench = Bench::new(Arc::new(ifpdf_view_drawing::EngineRender), 2);
        let path = folder.file("a.pdf", &pdf(&[[595, 842]; 2]));
        let both = [bench.window, bench.session.open_window()];
        let [one, two] = both;
        for window in both {
            bench.session.set_area(window, 800.0, 600.0, 1.0);
            bench.run_in(window, "file.open", json!({ "path": path }));
        }
        bench.session.settle(&bench.jobs);
        let made = |size: [u32; 2]| {
            let of = ifpdf_view_document::MadeOf {
                id: "drawing".to_string(),
                format: "Drawing".to_string(),
                bytes: 1,
                hash: [7; 32],
                hash_time: Duration::ZERO,
                time: Duration::ZERO,
                lines: false,
            };
            let document = Document::open_made(pdf(&[size; 2]), of).expect("a PDF");
            Box::new(Opened {
                document,
                ..*opened(&path, "a")
            })
        };
        let install = |bench: &mut Bench, size: [u32; 2], anew: bool| {
            // An opening with no job of its own, whose document would come after this one.
            let view = bench.session.views.get_mut(&one).expect("a view");
            view.opening_generation += 1;
            let generation = view.opening_generation;
            if anew {
                bench.session.remaking.insert(
                    one,
                    crate::session::Remaking {
                        generation,
                        answer: None,
                        again: crate::guest::Again::default(),
                    },
                );
            }
            assert!((bench.session).apply_opening(one, generation, Ok(made(size))));
        };
        install(&mut bench, [595, 842], false);
        bench.session.settle(&bench.jobs);
        for window in both {
            bench.run_in(window, "view.zoom.set", json!({ "scale": 2.0 }));
        }
        bench.run_in(one, "view.link", json!({ "window": two.0 }));
        bench.run_in(two, "view.pan", json!({ "dx": -25.0, "dy": -15.0 }));
        let still = both.map(|window| {
            bench
                .session
                .view(window)
                .and_then(View::spot)
                .expect("a page")
        });
        install(&mut bench, [595, 842], true);
        assert!(bench.session.linked(one), "made anew alike");
        let now = both.map(|window| {
            bench
                .session
                .view(window)
                .and_then(View::spot)
                .expect("a page")
        });
        assert!(now.iter().zip(&still).all(|(a, b)| same(a, b)), "{now:?}");
        bench.session.settle(&bench.jobs);
        install(&mut bench, [600, 842], true);
        assert!(
            !bench.session.linked(one) && !bench.session.linked(two),
            "another size"
        );
        bench.session.settle(&bench.jobs);
    }

    /// the kind of the zoom goes along where it gives the scale.
    #[test]
    fn the_kind_of_the_zoom() {
        for turned in [false, true] {
            let mut pair = Pair::new("linked-kind", Stub::new(A4, false), [ONE; 2]);
            let zooms = |pair: &Pair| [pair.one, pair.two].map(|window| pair.view(window).zoom());
            pair.link();
            let mut order = [pair.one, pair.two];
            if turned {
                order.reverse();
            }
            for window in order {
                pair.bench.session.set_area(window, 640.0, 480.0, 1.0);
            }
            assert_eq!(zooms(&pair), [Zoom::Fit; 2]);
            pair.run(order[0], "view.zoom.natural", json!({}));
            assert_eq!(zooms(&pair), [Zoom::Natural(None); 2]);

            pair.run(order[0], "view.unlink", json!({}));
            pair.stand(order[1], pair.view(order[0]).scale() / 2.0, [300.0, 400.0]);
            pair.link();
            pair.run(order[0], "view.zoom.fit", json!({}));
            pair.run(order[0], "view.zoom.natural", json!({}));
            let [whole, half] = order.map(|window| pair.view(window));
            assert!(matches!(half.zoom(), Zoom::Scale(_)), "{:?}", half.zoom());
            assert!(near(half.scale(), whole.scale() / 2.0));
        }
    }

    /// the end of a movement of the zoom leads the linked window to the same whole ppi,
    /// and is no move of it. Defects: two compared pages left at two scales; a drawing the person
    /// stopped begun again.
    #[test]
    fn linked_windows_land_together() {
        let mut pair = Pair::new("linked-land", Stub::new(A4, false), [ONE; 2]);
        let (one, two) = (pair.one, pair.two);
        let stub = pair.stub.clone();
        let aim = 150.7 / 72.0;
        for window in [one, two] {
            pair.stand(window, aim / 1.02_f64.powi(10), [280.0, 400.0]);
        }
        pair.link();
        pair.bench.drain(&stub);
        pair.bench.session.set_rest(Duration::from_secs(30));
        for _ in 0..10 {
            let settings = json!({ "factor": 1.02, "at": { "x": 310.0, "y": 170.0 } });
            pair.run(one, "view.zoom.set", settings);
            pair.bench.session.poll(&pair.bench.jobs);
        }
        pair.bench.drain(&stub);
        pair.run(two, "view.draw.stop", json!({}));
        let scales = |pair: &Pair| [one, two].map(|window| pair.view(window).scale());
        let now = scales(&pair);
        assert!(now.iter().all(|scale| near(*scale, aim)), "{now:?}");
        let moved = |pair: &Pair| pair.view(two).moved.as_ref().expect("a move").1;
        let last = moved(&pair);

        pair.bench.session.set_rest(Duration::ZERO);
        pair.bench.session.poll(&pair.bench.jobs);
        let now = scales(&pair);
        let whole = 151.0 / 72.0;
        assert!(now.iter().all(|scale| near(*scale, whole)), "{now:?}");
        assert_eq!(pair.view(two).state(), &DrawState::Stopped);
        pair.bench.session.poll(&pair.bench.jobs);
        assert_eq!(moved(&pair), last, "no move of the one led");
        pair.bench.drain(&stub);
    }

    /// Whether a view has work under way.
    fn works(view: &View) -> bool {
        view.in_flight.is_some() || view.ground.in_flight.is_some() || view.composing.is_some()
    }



    #[test]
    fn the_leader_draws_first() {
        for rest in [Duration::ZERO, Duration::from_secs(3600)] {
            let stub = Stub::new(A4, true);
            // The follower is the first window: the order of opening is not the order of drawing.
            let mut pair = Pair::new("linked-first", stub.clone(), [TWO, ONE]);
            let (leader, follower) = (pair.two, pair.one);
            pair.bench.session.set_rough(false);
            pair.bench.session.set_rest(rest);
            pair.link();
            stub.composites_gated.store(true, Ordering::SeqCst);
            let scale = pair.view(leader).scale() * 1.7;
            pair.run(leader, "view.zoom.set", json!({ "scale": scale }));
            let start = crate::hang_tests::start();
            let mut composed_alone = false;
            loop {
                pair.bench.session.poll(&pair.bench.jobs);
                let (first, second) = (pair.view(leader), pair.view(follower));
                let stands = first
                    .shown_key
                    .as_ref()
                    .is_some_and(|key| key.ppi == first.ppi());
                let done = if rest.is_zero() {
                    stands && !first.shown_quick
                } else {
                    stands && !works(first)
                };
                if done {
                    assert!(!works(first), "{rest:?}: nothing of the leader's is left");
                    assert_eq!(first.shown_quick, !rest.is_zero());
                    assert!(first.ground.image.is_some(), "{rest:?}: its ground");
                    assert!(second.in_flight.is_some(), "{rest:?}: in the same poll");
                    break;
                }
                assert!(!works(second), "{rest:?}: the follower waits");
                assert_eq!(second.draw_status(), Some("status-drawing"), "{rest:?}");
                if first.in_flight.is_none() && first.ground.in_flight.is_none() {
                    // Its composites alone, at their gate: no reason for the follower to begin.
                    composed_alone |= first.composing.is_some();
                    stub.open_composites();
                }
                for index in 0..stub.calls() {
                    stub.open(index);
                }
                start.check("the leader draws");
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(composed_alone, "{rest:?}: its composites were seen alone");
            stub.release();
            pair.bench.drain(&stub);
            assert_eq!(pair.view(follower).draw_status(), None);
        }
    }



    #[test]
    fn an_empty_page_waits_for_nobody() {
        let stub = Stub::new(A4, true);
        let mut pair = Pair::new("linked-page", stub.clone(), [TWO, ONE]);
        let (leader, follower) = (pair.two, pair.one);
        pair.bench.session.set_rough(false);
        pair.bench.session.set_rest(Duration::ZERO);
        pair.bench.session.set_call_rule(crate::CallRule::Tiles);
        pair.stand(leader, 1.9, [300.0, 400.0]);
        pair.stand(follower, 2.6, [300.0, 400.0]);
        pair.bench.drain(&stub);
        pair.link();
        let before = stub.calls();
        pair.run(leader, "view.page.next", json!({}));
        pair.bench.session.poll(&pair.bench.jobs);
        let both = [leader, follower].map(|window| pair.view(window).in_flight.is_some());
        assert_eq!(both, [true; 2], "in one poll");
        let [led, ppi] = [leader, follower].map(|window| pair.view(window).ppi());
        assert_ne!(ppi, led);
        let start = crate::hang_tests::start();
        let shown = |pair: &Pair| {
            let shown = pair.view(follower).shown_key.as_ref();
            shown.is_some_and(|key| key.page == 2)
        };
        while !shown(&pair) {
            pair.bench.session.poll(&pair.bench.jobs);
            for index in before..stub.calls() {
                // The ground's call too: at its gate it would keep the composite from the worker.
                if stub.call(index).1 != led {
                    stub.open(index);
                }
            }
            start.check("the follower's quick picture");
            std::thread::sleep(Duration::from_millis(1));
        }
        let calls = (before..stub.calls()).filter(|index| stub.call(*index).1 == ppi);
        assert!(calls.count() > 1, "a call a tile");
        assert!(
            pair.view(leader).in_flight.is_some(),
            "the leader is at its first call"
        );
        pair.bench.drain(&stub);
    }

    /// a window linked with a follower that has not the last leader's page says at once that
    /// it has none either, and nothing moves; one that has the page is linked as any.
    #[test]
    fn a_window_linked_with_a_follower_off_the_leaders_page() {
        for (pages, says) in [(7, "status-linked-no-page"), (8, "status-linked-many")] {
            let mut pair = Pair::plain(&format!("linked-late-{pages}"));
            let third = pair.bench.session.open_window();
            pair.bench.session.set_area(third, ONE[0], ONE[1], 1.0);
            let path = pair.folder.file("c.pdf", &pdf(&[[595, 842]; 8][..pages]));
            pair.run(third, "file.open", json!({ "path": path }));
            pair.bench.drain(&pair.stub);
            pair.link();
            pair.run(pair.one, "view.page.go", json!({ "page": 8 }));
            let windows = [pair.one, pair.two, third];
            let stood = windows.map(|window| pair.spot(window));
            assert_eq!(stood.each_ref().map(|spot| spot.page), [8, 1, 1]);

            pair.run(pair.two, "view.link", json!({ "window": third.0 }));
            let status = pair.bench.session.linked_status(third, &[]);
            let Some(crate::Text::Message { key, args }) = status else {
                panic!("a status: {status:?}");
            };
            assert_eq!(key.id, says);
            if pages == 7 {
                assert_eq!(args, [("page", "8".to_string())]);
            }
            assert_eq!(windows.map(|window| pair.spot(window)), stood, "none moved");
        }
    }
}
