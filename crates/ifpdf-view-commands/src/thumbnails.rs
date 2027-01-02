//! The pages of a document in small, the grid of the Pages drawer:
//! what it shows ([`Thumbnails`]), as data alone, what the grid tells back ([`Near`]).

use std::collections::{BTreeMap, HashMap};
use std::ops::RangeInclusive;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use ifpdf_host::Cancel;
use ifpdf_view_document::Document;
use ifpdf_view_drawing::work::{Budget, with_call_want};
use ifpdf_view_drawing::{
    CUT_PAGE_BYTES, Drawn, Field, InkKind, Kept, Overlay, PlatesRequest, Render, ShownInk,
    ShownInks, Tile, ViewImage, output_key,
};
use ifpdf_view_extension::Level;

use super::schedule::{compose_tile, plates_request, refused_tile};
use super::timing::{CallLog, JobLog};
use super::{Kind, Pressure, Session, guarded, omitted};
use crate::info::InfoState;
use crate::jobs::{Job, JobError, JobHandle, Jobs};
use crate::view::{DocumentId, View};
use crate::{Icon, PAGES, Text, WindowId};

/// What a document's pictures take at most, and its store of the engine's.
const PICTURES_BYTES: usize = 64 << 20;
const STORE_BYTES: u64 = 64 << 20;
/// The bytes and the side past which a raster is not drawn in small: a page of meters is large
/// already at 1 ppi, and a long narrow one takes a place of the atlas every 256 pixels.
const PICTURE_BYTES: usize = 4 << 20;
const SIDE: u32 = 4096;
/// The most pictures drawn at once, for the working memory of their calls.
const CALLS: usize = 8;
/// The smoothing of a picture.
const K: u8 = 4;

/// The pages whose sides the interface thread reads itself, about 5 ms; a job reads those after them.
///
pub(super) const AT_ONCE: usize = 4096;
/// How long the pictures wait for the file information, from the document's coming.
const PATIENCE: Duration = Duration::from_secs(1);

/// The sides of a page whose size is refused with no page before it: an A4 page, points.
const PLAIN: [f64; 2] = [595.0, 842.0];

/// Each page's sides as shown, points, page 1 first.
#[derive(Debug, PartialEq)]
pub struct Shapes(pub Vec<[f64; 2]>);

/// What is known of the shapes of a document's pages.
#[derive(Default)]
pub(super) struct Sides {
    /// Made when Pages first shows the document; made anew once, whole, where a job read the rest.
    shapes: OnceLock<Arc<Shapes>>,
    /// The job is over: every page has its own shape. Till then the pages after [`AT_ONCE`] are taken
    /// to have the shape of the last one read.
    rest_read: bool,
}

impl Sides {
    /// Whether the shape of `page` is its own.
    fn knows(&self, page: usize) -> bool {
        page <= AT_ONCE || self.rest_read
    }
}

/// The sides of `pages`; one refused has those of the page before it, the first those of `last`.
fn sides(
    render: &dyn Render,
    document: &Document,
    pages: RangeInclusive<usize>,
    last: &mut [f64; 2],
) -> Vec<[f64; 2]> {
    let sides = |page| {
        *last = guarded(|| render.size(document, page)).unwrap_or(*last);
        *last
    };
    pages.map(sides).collect()
}

/// The job that reads the sides of the pages after those of `first`, `chunk` between two looks at its
/// stop: the shapes of all.
fn reading(render: Arc<dyn Render>, document: Document, first: Arc<Shapes>, chunk: usize) -> Job {
    Job::new(move |stop| {
        let count = document.page_count();
        let mut all = first.0.get(..AT_ONCE).unwrap_or(&first.0).to_vec();
        let mut last = all.last().copied().unwrap_or(PLAIN);
        all.reserve_exact(count - all.len());
        while all.len() < count {
            if stop.is_stopped() {
                return Err(JobError::Stopped);
            }
            let pages = all.len() + 1..=(all.len() + chunk).min(count);
            all.extend(sides(render.as_ref(), &document, pages, &mut last));
        }
        Ok(Box::new(Arc::new(Shapes(all))))
    })
}

/// The signs at a page: the icons with their names and how bad what they
/// stand for is, their color, and the tooltip that says which stand there.
#[derive(Clone, Debug, PartialEq)]
pub struct Signs {
    pub marks: Vec<(Icon, Text, Level)>,
    pub tip: Text,
}

/// The content of the grid ([`crate::ViewKind::Thumbnails`]), compared by the frame at every refresh
/// and set in place. The frame tells by a blank one, without shapes and a page, whether the widget
/// stays: another document's is another grid, the same one's with other shapes is not.
#[derive(Clone, Debug)]
pub struct Thumbnails {
    pub document: DocumentId,
    /// Read once a document, those of a very long one once more by a job; compared by pointer.
    pub shapes: Arc<Shapes>,
    /// The width of a picture, logical pixels: the setting.
    pub size: f64,
    /// The page the window shows, from 1.
    pub page: usize,
    /// The signs at that page.
    pub signs: Option<Signs>,
    /// The pictures at hand of the pages the grid has cells for ([`Near::cells`]), of no other.
    pub pictures: Vec<(usize, Arc<ViewImage>)>,
}

impl PartialEq for Thumbnails {
    fn eq(&self, other: &Self) -> bool {
        self.document == other.document
            && self.page == other.page
            && Arc::ptr_eq(&self.shapes, &other.shapes)
            && self.size == other.size
            && self.signs == other.signs
            && self.pictures.len() == other.pictures.len()
            && (self.pictures.iter().zip(&other.pictures))
                .all(|((a, one), (b, two))| a == b && Arc::ptr_eq(one, two))
    }
}

/// What the grid tells the session.
#[derive(Clone, Debug, PartialEq)]
pub struct Near {
    /// The pages whose rows meet the view, from 1.
    pub pages: RangeInclusive<usize>,
    /// The pages of the rows it has cells for: a row more above and below.
    pub cells: RangeInclusive<usize>,
    /// The display's scale.
    pub scale: f64,
}

impl Session {
    /// The sides of every page of a document: the first [`AT_ONCE`] read here, once, the others
    /// taken to be as the last of them until the job has read them.
    fn shapes(&self, document: DocumentId) -> Option<Arc<Shapes>> {
        let open = self.documents.get(&document)?;
        let shapes = open.sides.shapes.get_or_init(|| {
            let count = open.document.page_count();
            let (render, mut last) = (self.render.as_ref(), PLAIN);
            let mut shapes = sides(render, &open.document, 1..=count.min(AT_ONCE), &mut last);
            shapes.resize(count, last);
            Arc::new(Shapes(shapes))
        });
        Some(Arc::clone(shapes))
    }

    /// The pages of the window's document in small; `None` without a document.
    pub(crate) fn thumbnails(&self, window: WindowId) -> Option<Thumbnails> {
        let view = self.view(window)?;
        let document = view.document()?;
        let signs = self.omitted(window).and_then(|omitted| {
            let repaired = self.repaired(window);
            let file = crate::remarks::worst(self.remarks(window));
            let converted = self.converted_on(window, view.page());
            let kept_off = self.kept_off_here(window);
            omitted::marked_page(file, &omitted, repaired.as_deref(), converted, kept_off)
        });
        Some(Thumbnails {
            document,
            shapes: self.shapes(document)?,
            size: self.arrangement(window)?.thumbnail_size,
            page: view.page(),
            signs,
            pictures: self.pictures_near(window, document),
        })
    }

    /// What the grid of the window's Pages drawer has in view.
    pub fn set_near(&mut self, window: WindowId, near: Near) {
        self.near.insert(window, near);
    }
}

/// A page drawn in small.
pub(super) struct Picture {
    pub(super) image: Arc<ViewImage>,
    /// The mode of Ink Opacity its inks were read by.
    overlay: Overlay,
    /// Begun before the file information: every ink as a Normal one.
    early: bool,
}

impl Picture {
    /// Whether it is as the file has the page, read by the mode `overlay` of Ink Opacity: not where it
    /// was begun before the file information, which has come (`facts`) and gives some ink a kind that is
    /// not Normal (`special`).
    fn good(&self, overlay: Overlay, facts: bool, special: impl FnOnce() -> bool) -> bool {
        self.overlay == overlay && !(facts && self.early && special())
    }
}

/// Whether the file gives some ink of `inks` ([`Inks::filed`](crate::inks::Inks::filed)) a kind that
/// is not Normal.
fn has_special(inks: &ShownInks) -> bool {
    inks.inks.iter().any(|ink| ink.kind != InkKind::Normal)
}

/// How a page of `document` is drawn in small: with the file's own layers and the profiles of its
/// objects, by the document's simulation profile and area.
fn filed(document: &Document) -> Drawn {
    Drawn {
        output: output_key(document),
        media: document.shows_media(),
        ..Drawn::default()
    }
}

/// A document's pages in small.
#[derive(Default)]
pub(super) struct Small {
    pub(super) at_hand: BTreeMap<usize, Picture>,
    /// The pages refused, and whether each was under pressure, with no store and so under the
    /// engine's own limits: such a one is asked again once the pressure is over, another no more.
    pub(super) refused: HashMap<usize, bool>,
    /// The engine's store of these calls alone, never the view's.
    store: Option<Kept>,
}

impl Small {
    pub(super) fn take_store(&mut self) -> Option<Kept> {
        self.store.take()
    }

    /// The bytes the store holds.
    pub(super) fn held(&self) -> u64 {
        self.store.as_ref().map_or(0, Kept::held)
    }

    /// The bytes of the pictures.
    pub(super) fn bytes(&self) -> usize {
        let pictures = self.at_hand.values();
        pictures.map(|one| one.image.rgba.len()).sum()
    }
}

/// A picture being drawn.
struct Flying {
    document: DocumentId,
    page: usize,
    /// What its picture will take.
    bytes: usize,
    overlay: Overlay,
    early: bool,
    /// Whether it was asked under pressure.
    pressed: bool,
    /// The [`output_key`] it is drawn under: one of another than the document's present one is no
    /// picture of it.
    output: Option<[u8; 32]>,
    handle: JobHandle,
    log: JobLog,
    stopped: bool,
}

/// The reading of the shapes of a very long document.
struct Reading {
    document: DocumentId,
    handle: JobHandle,
    log: JobLog,
    /// A worker of its own, or it would hold back every picture where theirs is one thread. It goes
    /// with the job; the drop stops it.
    _worker: Jobs,
}

/// The drawing of the pages in small, the session's one.
pub(super) struct Thumbnailing {
    /// How many are drawn at once.
    calls: usize,
    /// What a document's pictures take at most.
    pub(super) bytes: usize,
    workers: Option<(usize, Jobs)>,
    flying: Vec<Flying>,
    readings: Vec<Reading>,
    /// How many pages a reading goes over before it looks at its stop.
    pub(super) chunk: usize,
    /// How long the pictures wait for the file information.
    pub(super) patience: Duration,
    /// Each window's size and scale, and when they were last other.
    sized: HashMap<WindowId, ([f64; 2], Instant)>,
}

impl Default for Thumbnailing {
    fn default() -> Thumbnailing {
        Thumbnailing {
            calls: (Budget::process().threads() / 2).clamp(1, CALLS),
            bytes: PICTURES_BYTES,
            workers: None,
            flying: Vec::new(),
            readings: Vec::new(),
            chunk: AT_ONCE,
            patience: PATIENCE,
            sized: HashMap::new(),
        }
    }
}

impl Thumbnailing {
    #[cfg(test)]
    pub(super) fn running(&self) -> usize {
        self.flying.len()
    }

    pub(super) fn runs(&self) -> bool {
        !self.flying.is_empty() || !self.readings.is_empty()
    }

    /// Stops the reading of the shapes of a document that is not `shown` any more.
    pub(super) fn stop_readings(&self, shown: &[DocumentId]) {
        for one in &self.readings {
            if !shown.contains(&one.document) {
                one.handle.stop();
            }
        }
    }
}

/// A picture to draw.
struct Wanted {
    window: WindowId,
    document: DocumentId,
    page: usize,
    ppi: u32,
    raster: (u32, u32),
    /// Another one shows until it comes.
    again: bool,
}

/// What a picture of these sides takes.
fn raster_bytes((width, height): (u32, u32)) -> usize {
    width as usize * height as usize * 4
}

/// How far a page is from a range, 0 within it.
fn away(page: usize, near: &RangeInclusive<usize>) -> usize {
    near.start().saturating_sub(page) + page.saturating_sub(*near.end())
}

/// The least whole ppi at which the page is at least `place` pixels wide, with its raster there;
/// `None` where the raster is not drawn.
fn sharp(
    render: &dyn Render,
    document: &Document,
    page: usize,
    place: f64,
) -> Option<(u32, (u32, u32))> {
    let [width, _] = guarded(|| render.size(document, page)).ok()?;
    let raster = |ppi: u32| guarded(|| render.raster(document, page, ppi)).ok();
    // A side is rounded, so the least is this one, the one before or one after.
    let about = (place * 72.0 / width.max(1e-3)).ceil().clamp(1.0, 4800.0) as u32;
    let mut ppi = about.saturating_sub(1).max(1);
    let mut sides = raster(ppi)?;
    while f64::from(sides.0) < place {
        ppi += 1;
        if ppi > about + 2 {
            return None;
        }
        sides = raster(ppi)?;
    }
    let drawn = sides.0.max(sides.1) <= SIDE && raster_bytes(sides) <= PICTURE_BYTES;
    drawn.then_some((ppi, sides))
}

/// The inks of a tile: the file's, and last a plate their list lacks.
fn with_every_plate(inks: &ShownInks, tile: &Tile) -> ShownInks {
    let mut inks = inks.clone();
    for plate in &tile.plates {
        if !inks.inks.iter().any(|ink| ink.name == plate.name) {
            inks.inks.push(ShownInk {
                name: plate.name.clone(),
                color: None,
                kind: InkKind::Normal,
                opacity: InkKind::Normal.opacity(),
            });
        }
    }
    inks
}

/// The job of one picture: one engine call for the whole page, its tiles composed as the page's own
/// are.
fn drawing(
    render: Arc<dyn Render>,
    document: Document,
    request: PlatesRequest,
    raster: (u32, u32),
    inks: ShownInks,
) -> Job {
    Job::new(move |stop| {
        let cancel = request.cancel.clone();
        stop.on_stop(move || cancel.cancel());
        // The cores are taken by pages side by side, not by the threads of one.
        let tiles = with_call_want(1, || guarded(|| render.plates(&document, &request)));
        let field = Field::page(raster);
        let whole = field.whole();
        let mut image = ViewImage::new(request.page, request.ppi, field, whole);
        for tile in tiles.map_err(refused_tile)? {
            if stop.is_stopped() {
                return Err(JobError::Stopped);
            }
            let inks = with_every_plate(&inks, &tile);
            let composite = compose_tile(render.as_ref(), &document, &tile, (&inks, &inks))?;
            image.place(&composite);
        }
        Ok(Box::new(Arc::new(image)))
    })
}

impl View {
    /// Whether the window shows its page as the file has it, which is how a page is drawn in small of
    /// the view's document, `document`: every ink as the file gives it, on white, from the front, with
    /// the file's layers and profiles, no object left out, and nothing made of the picture. The weight
    /// of lines is a look and does not count.
    fn as_filed(&self, document: &Document) -> bool {
        if self.treatment.is_some()
            || self.trial.is_some()
            || self.repeats()
            || self.measured_as() != filed(document)
        {
            return false;
        }
        // While no ink is listed the lists are alike whatever the person chose.
        if self.inks.every().is_empty() && !self.inks.untouched() {
            return false;
        }
        self.shown_inks() == self.inks.filed()
    }
}

impl Session {
    /// The page of `view` in small, where it is at hand and of the state the window shows: what stands
    /// in the window from a turn to the page until its first pictures.
    /// In another state the page is paper, which cannot be taken for an answer. It is no picture
    /// of the view's: it is asked at each drawing and written nowhere.
    pub(super) fn bridge(&self, view: &View) -> Option<&Arc<ViewImage>> {
        let id = view.document()?;
        let open = self.documents.get(&id)?;
        let one = open.small.at_hand.get(&view.page())?;
        let special = || has_special(&view.inks.filed());
        let good = one.good(view.inks().overlay(), self.facts_came(id), special);
        (good && view.as_filed(&open.document)).then_some(&one.image)
    }

    /// Sets how many pages are drawn in small at once (`tile_time`'s `--thumbnail-calls`).
    pub fn set_thumbnail_calls(&mut self, calls: usize) {
        self.thumbnailing.calls = calls.max(1);
    }

    /// Whether the window's open drawer is Pages.
    pub(super) fn pages_open(&self, window: WindowId) -> bool {
        self.open_drawer(window) == Some(PAGES)
    }

    fn pictures_near(
        &self,
        window: WindowId,
        document: DocumentId,
    ) -> Vec<(usize, Arc<ViewImage>)> {
        let (Some(near), Some(open)) = (self.near.get(&window), self.documents.get(&document))
        else {
            return Vec::new();
        };
        let near = open.small.at_hand.range(near.cells.clone());
        near.map(|(page, one)| (*page, Arc::clone(&one.image)))
            .collect()
    }

    /// The pages in view of the windows whose Pages is open, with their document, the front window's
    /// first.
    pub(super) fn nears(&self) -> Vec<(WindowId, DocumentId, &Near)> {
        let mut windows = self.windows.clone();
        windows.sort_by_key(|window| {
            std::cmp::Reverse(self.front.iter().rposition(|front| front == window))
        });
        let near = |window: WindowId| {
            let asks = !self.hidden(window) && self.pages_open(window);
            let near = self.near.get(&window).filter(|_| asks)?;
            Some((window, self.view(window)?.document()?, near))
        };
        windows.into_iter().filter_map(near).collect()
    }

    /// Whether the file information of a document has come, or cannot.
    fn facts_came(&self, document: DocumentId) -> bool {
        matches!(
            self.info.get(&document),
            Some(InfoState::Ready(_) | InfoState::Failed(_))
        )
    }

    /// When the pictures of a document wait for its facts no longer; `None` once these came.
    fn patience_ends(&self, document: DocumentId) -> Option<Instant> {
        let came = self.documents.get(&document)?.came;
        (!self.facts_came(document)).then(|| came + self.thumbnailing.patience)
    }

    /// The pictures lacking, in the order they are to be drawn; not those in flight.
    fn thumbnails_wanted(&self, now: Instant) -> Vec<Wanted> {
        let mut wanted: Vec<Wanted> = Vec::new();
        let pressed = self.pressure != Pressure::Normal;
        for (window, id, near) in self.nears() {
            let (Some(open), Some(shapes), Some(arrangement), Some(view)) = (
                self.documents.get(&id),
                self.shapes(id),
                self.arrangement(window),
                self.view(window),
            ) else {
                continue;
            };
            if self.patience_ends(id).is_some_and(|at| at > now) {
                continue;
            }
            // Drawn before the facts, a picture is another with an ink that is not Normal.
            let facts = self.facts_came(id);
            let mut specials: Option<bool> = None;
            let middle = near.pages.start() + near.pages.end();
            let mut pages: Vec<usize> = near.pages.clone().collect();
            pages.sort_by_key(|page| ((2 * page).abs_diff(middle), *page));
            for page in pages {
                let refused = open.small.refused.get(&page);
                let taken = refused.is_some_and(|under| pressed || !under)
                    || !open.sides.knows(page)
                    || (self.thumbnailing.flying.iter())
                        .any(|one| !one.stopped && (one.document, one.page) == (id, page))
                    || wanted
                        .iter()
                        .any(|one| (one.document, one.page) == (id, page));
                let Some([width, height]) = shapes.0.get(page - 1).copied().filter(|_| !taken)
                else {
                    continue;
                };
                // As the grid fits it: at most twice as high as the size.
                let size = arrangement.thumbnail_size;
                let across = size.min(2.0 * size * width / height.max(1e-3));
                let place = (across * near.scale).round().max(1.0);
                let shown = open.small.at_hand.get(&page);
                // Read by the other mode of Ink Opacity, or by none of the kinds the file gives its
                // inks, it is due whatever its width.
                let mut special =
                    || *specials.get_or_insert_with(|| has_special(&view.inks.filed()));
                let good = shown.filter(|one| one.good(view.inks().overlay(), facts, &mut special));
                let good = good.map(|one| &one.image);
                let wide = good.map(|image| f64::from(image.raster.0));
                if wide.is_some_and(|wide| (place..=2.0 * place).contains(&wide)) {
                    continue;
                }
                let sharp = sharp(self.render.as_ref(), &open.document, page, place);
                let Some((ppi, raster)) = sharp else { continue };
                if good.is_some_and(|image| image.ppi == ppi) {
                    continue;
                }
                wanted.push(Wanted {
                    window,
                    document: id,
                    page,
                    ppi,
                    raster,
                    again: shown.is_some(),
                });
            }
        }
        wanted
    }

    /// When a window's size and scale have stood still for the rest.
    fn size_rest(&self, window: WindowId) -> Option<Instant> {
        let (_, at) = self.thumbnailing.sized.get(&window)?;
        Some(*at + self.rest)
    }

    /// When the next picture that waits for a rest alone, or for the file information, may be drawn,
    /// where the last poll, at `polled`, came before it.
    pub(super) fn thumbnails_wake(&self, polled: Instant) -> Option<Instant> {
        let nears = self.nears();
        if nears.is_empty() {
            return None;
        }
        let patience = (nears.iter())
            .filter_map(|(_, document, _)| self.patience_ends(*document))
            .filter(|at| *at > polled);
        let session = self.session_rest();
        let due = |one: Wanted| {
            let size = one.again.then(|| self.size_rest(one.window)).flatten();
            session.max(size).filter(|at| *at > polled)
        };
        let wanted = self.thumbnails_wanted(polled).into_iter().filter_map(due);
        wanted.chain(patience).min()
    }

    /// Starts the reading of the shapes of the documents that Pages shows and whose first pages alone
    /// were read, and takes those that have come; whether any has.
    fn read_shapes(&mut self) -> bool {
        let mut came = false;
        for one in std::mem::take(&mut self.thumbnailing.readings) {
            let Some(result) = one.handle.try_result() else {
                self.thumbnailing.readings.push(one);
                continue;
            };
            let outcome = match &result {
                Ok(_) => "finished",
                Err(JobError::Stopped) => "stopped",
                Err(_) => "failed",
            };
            let now = Instant::now();
            self.job_ended(None, "shapes", &one.log, (outcome, None), None, now);
            let Some(open) = self.documents.get_mut(&one.document) else {
                continue;
            };
            match result.map(|value| value.downcast::<Arc<Shapes>>()) {
                Ok(Ok(shapes)) => {
                    open.sides.shapes = OnceLock::from(*shapes);
                    open.sides.rest_read = true;
                    came = true;
                }
                Err(JobError::Stopped) => {}
                // The shapes taken stay.
                Ok(Err(_)) | Err(_) => open.sides.rest_read = true,
            }
        }
        for window in self.windows.clone() {
            let document = self.view(window).and_then(|view| view.document());
            let Some(id) = document.filter(|_| !self.hidden(window) && self.pages_open(window))
            else {
                continue;
            };
            let readings = &self.thumbnailing.readings;
            let Some(open) = self.documents.get(&id).filter(|open| {
                !open.sides.knows(open.document.page_count())
                    && readings.iter().all(|one| one.document != id)
            }) else {
                continue;
            };
            let document = open.document.clone();
            let Some(first) = self.shapes(id) else {
                continue;
            };
            let worker = self.pictures.workers(1);
            let chunk = self.thumbnailing.chunk;
            let handle = worker.spawn(reading(Arc::clone(&self.render), document, first, chunk));
            let log = self.job_spawned(None, "shapes", Vec::new());
            self.thumbnailing.readings.push(Reading {
                document: id,
                handle,
                log,
                _worker: worker,
            });
        }
        came
    }

    /// Stops the pictures in flight `of` a document and a page; they are asked again by the same
    /// rules.
    pub(super) fn stop_thumbnails(&mut self, of: impl Fn(DocumentId, usize) -> bool) {
        for one in &mut self.thumbnailing.flying {
            if !one.stopped && of(one.document, one.page) {
                one.stopped = true;
                one.log.stop = Some(Instant::now());
                one.handle.stop();
            }
        }
    }

    /// Takes the pictures that have come; whether any is new.
    fn take_thumbnails(&mut self) -> bool {
        let mut came = false;
        for one in std::mem::take(&mut self.thumbnailing.flying) {
            let Some(result) = one.handle.try_result() else {
                self.thumbnailing.flying.push(one);
                continue;
            };
            let outcome = match &result {
                _ if one.stopped => "stopped",
                Ok(_) => "finished",
                Err(JobError::Stopped) => "stopped",
                Err(_) => "failed",
            };
            let now = Instant::now();
            let ran = CallLog::ran(&one.handle, outcome);
            self.job_ended(
                None,
                "thumbnail",
                &one.log,
                (outcome, None),
                ran.as_ref(),
                now,
            );
            let Some(open) = self.documents.get_mut(&one.document) else {
                continue;
            };
            // A stopped job that had ended gives its picture all the same.
            if one.output != output_key(&open.document) {
                continue;
            }
            match result.map(|value| value.downcast::<Arc<ViewImage>>()) {
                Ok(Ok(image)) => {
                    let picture = Picture {
                        image: *image,
                        overlay: one.overlay,
                        early: one.early,
                    };
                    open.small.at_hand.insert(one.page, picture);
                    came = true;
                }
                Err(JobError::Stopped) => {}
                Ok(Err(_)) | Err(_) => {
                    open.small.refused.insert(one.page, one.pressed);
                }
            }
        }
        came
    }

    /// Makes room for one more picture: whether it fits in its document's bound with those at
    /// hand and in flight, a page counted once, by its larger. Those out of view go for it, the
    /// farthest first, and none where that is not enough.
    fn room_for(&mut self, one: &Wanted) -> bool {
        let nears: Vec<RangeInclusive<usize>> = (self.nears().into_iter())
            .filter(|(_, document, _)| *document == one.document)
            .map(|(_, _, near)| near.pages.clone())
            .collect();
        let Some(open) = self.documents.get_mut(&one.document) else {
            return false;
        };
        let at_hand = &mut open.small.at_hand;
        let flying = (self.thumbnailing.flying.iter())
            .filter(|flying| flying.document == one.document)
            .map(|flying| (flying.page, flying.bytes));
        let mut coming: BTreeMap<usize, usize> = BTreeMap::new();
        for (page, bytes) in flying.chain([(one.page, raster_bytes(one.raster))]) {
            let most = coming.entry(page).or_default();
            *most = bytes.max(*most);
        }
        let mut sum: usize = coming.values().sum();
        let mut out = Vec::new();
        for (page, picture) in at_hand.iter() {
            let bytes = picture.image.rgba.len();
            let Some(to_come) = coming.get(page) else {
                sum += bytes;
                let away = nears.iter().map(|near| away(*page, near)).min();
                if away != Some(0) {
                    out.push((away.unwrap_or(usize::MAX), *page, bytes));
                }
                continue;
            };
            sum += bytes.saturating_sub(*to_come);
        }
        out.sort_unstable();
        let mut gone = Vec::new();
        while sum > self.thumbnailing.bytes {
            let Some((_, page, bytes)) = out.pop() else {
                return false;
            };
            sum -= bytes;
            gone.push(page);
        }
        for page in gone {
            at_hand.remove(&page);
        }
        true
    }

    /// Under pressure keeps the pictures in view alone. The store goes with the drawer.
    fn trim_thumbnails(&mut self) {
        let nears: Vec<(DocumentId, RangeInclusive<usize>)> = (self.nears().into_iter())
            .map(|(_, document, near)| (document, near.pages.clone()))
            .collect();
        let pressed = self.pressure != Pressure::Normal;
        let mut stores = Vec::new();
        for (id, open) in &mut self.documents {
            let nears = nears.iter().filter(|(document, _)| document == id);
            let away = |page: usize| nears.clone().map(|(_, near)| away(page, near)).min();
            let small = &mut open.small;
            if nears.clone().next().is_none() {
                stores.extend(small.take_store());
            }
            if pressed {
                small.at_hand.retain(|page, _| away(*page) == Some(0));
            }
        }
        if !stores.is_empty() {
            self.drop_and_reclaim(stores, true);
        }
    }

    /// Draws the pages in view in small: takes those that have
    /// come, stops those gone from view, starts the next while every view has its page and the
    /// session is at rest. Reads the shapes of a very long document beside them.
    pub(super) fn schedule_thumbnails(&mut self) -> bool {
        let came = self.read_shapes() | self.take_thumbnails();
        let now = Instant::now();
        let nears: Vec<(DocumentId, RangeInclusive<usize>)> = (self.nears().into_iter())
            .map(|(_, document, near)| (document, near.pages.clone()))
            .collect();
        self.stop_thumbnails(|document, page| {
            !(nears.iter()).any(|(id, near)| *id == document && near.contains(&page))
        });
        for window in self.windows.clone() {
            let Some(near) = self.near.get(&window) else {
                self.thumbnailing.sized.remove(&window);
                continue;
            };
            let Some(arrangement) = self.arrangement(window) else {
                continue;
            };
            let size = [arrangement.thumbnail_size, near.scale];
            let sized = &mut self.thumbnailing.sized;
            if sized.get(&window).is_none_or(|(last, _)| *last != size) {
                sized.insert(window, (size, now));
            }
        }
        self.trim_thumbnails();
        if nears.is_empty() {
            return came;
        }
        let pressed = self.pressure != Pressure::Normal;
        let most = if pressed { 1 } else { self.thumbnailing.calls };
        let mut free = most.saturating_sub(self.thumbnailing.flying.len());
        let drawn = |job: &super::Running| {
            matches!(
                job.kind,
                Kind::Opening | Kind::Plates | Kind::Ground | Kind::Composite
            )
        };
        let asks = |window: &WindowId| matches!(self.need(*window), Ok(Some(_)));
        if free == 0
            || self.session_rest().is_some_and(|at| at > now)
            || self.running.iter().any(drawn)
            || self.windows.iter().any(asks)
        {
            return came;
        }
        let mut wanted = self.thumbnails_wanted(now);
        wanted.retain(|one| !one.again || self.size_rest(one.window).is_none_or(|at| at <= now));
        for one in wanted {
            if free == 0 {
                break;
            }
            // One that does not fit stays white and holds back none that does.
            if self.room_for(&one) {
                self.start_thumbnail(&one, pressed);
                free -= 1;
            }
        }
        came
    }

    fn start_thumbnail(&mut self, one: &Wanted, pressed: bool) {
        let Some(inks) = self.view(one.window).map(|view| view.inks.filed()) else {
            return;
        };
        let render = Arc::clone(&self.render);
        let early = !self.facts_came(one.document);
        let Some(open) = self.documents.get_mut(&one.document) else {
            return;
        };
        let document = open.document.clone();
        let drawn = filed(&document);
        let output = drawn.output;
        let kept = (!pressed).then(|| {
            // The walk of a page of lines alone is the window's, and so is the limit on an image.
            let made = || {
                Kept::with_cut_pages(&document, STORE_BYTES, CUT_PAGE_BYTES)
                    .with_walks_of(&open.kept)
                    .with_image_limit_of(&open.kept)
            };
            open.small.store.get_or_insert_with(made).clone()
        });
        let whole = Field::page(one.raster).whole();
        // A page of lines alone at one sample to a pixel, as its view is: a smoothed line would be
        // spread over its pixels first and shrunk after.
        let lines = document.made().is_some_and(|made| made.lines);
        let k = if lines { 1 } else { K };
        let request = PlatesRequest {
            kept,
            ..plates_request(
                one.page,
                one.ppi,
                whole,
                (k, k),
                &open.kept,
                drawn,
                Cancel::new(),
            )
        };
        let overlay = inks.overlay;
        let job = drawing(render, document, request, one.raster, inks);
        let calls = self.thumbnailing.calls;
        if (self.thumbnailing.workers.as_ref()).is_none_or(|(made, _)| *made != calls) {
            self.thumbnailing.workers = Some((calls, self.pictures.workers(calls)));
        }
        let Some((_, workers)) = &self.thumbnailing.workers else {
            return;
        };
        let handle = workers.spawn(job);
        let detail = vec![("page", one.page.into()), ("ppi", one.ppi.into())];
        let log = self.job_spawned(None, "thumbnail", detail);
        self.thumbnailing.flying.push(Flying {
            document: one.document,
            page: one.page,
            bytes: raster_bytes(one.raster),
            overlay,
            early,
            pressed,
            output,
            handle,
            log,
            stopped: false,
        });
    }
}
