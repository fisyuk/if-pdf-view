//! The pages of a document in small, the grid of the Pages drawer:
//! what it shows ([`Thumbnails`]), as data alone, what the grid tells back ([`Near`]).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::RangeInclusive;
use std::sync::Arc;
use std::time::Instant;

use ifpdf_host::Cancel;
use ifpdf_view_document::Document;
use ifpdf_view_drawing::work::{Budget, with_call_want};
use ifpdf_view_drawing::{
    CUT_PAGE_BYTES, Drawn, Field, InkKind, Kept, Overlay, PlatesRequest, Render, ShownInk,
    ShownInks, Tile, ViewImage,
};
use ifpdf_view_extension::Level;

use super::schedule::{compose_tile, plates_request, refused_tile};
use super::timing::{CallLog, JobLog};
use super::{Kind, Pressure, Session, guarded, omitted};
use crate::info::InfoState;
use crate::jobs::{Job, JobError, JobHandle, Jobs};
use crate::view::DocumentId;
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

/// The sides of a page whose size is refused with no page before it: an A4 page, points.
const PLAIN: [f64; 2] = [595.0, 842.0];

/// Each page's sides as shown, points, page 1 first.
#[derive(Debug, PartialEq)]
pub struct Shapes(pub Vec<[f64; 2]>);

/// The signs at a page: the icons with their names and how bad what they
/// stand for is, their color, and the tooltip that says which stand there.
#[derive(Clone, Debug, PartialEq)]
pub struct Signs {
    pub marks: Vec<(Icon, Text, Level)>,
    pub tip: Text,
}

/// The content of the grid ([`crate::Content::Thumbnails`]), compared by the frame at every refresh
/// and set in place.
#[derive(Clone, Debug)]
pub struct Thumbnails {
    pub document: DocumentId,
    /// Read once a document, compared by pointer.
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
            && Arc::ptr_eq(&self.shapes, &other.shapes)
            && self.size == other.size
            && self.page == other.page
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
    /// The sides of every page of a document, read once.
    fn shapes(&self, document: DocumentId) -> Option<Arc<Shapes>> {
        let open = self.documents.get(&document)?;
        let shapes = open.shapes.get_or_init(|| {
            let mut last = PLAIN;
            let shape = |page| {
                let size = guarded(|| self.render.size(&open.document, page));
                last = size.unwrap_or(last);
                last
            };
            let pages = 1..=open.document.page_count();
            Arc::new(Shapes(pages.map(shape).collect()))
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
            omitted::marked_page(file, &omitted, repaired.as_deref(), converted)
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
}

/// A document's pages in small.
#[derive(Default)]
pub(super) struct Small {
    pub(super) at_hand: BTreeMap<usize, Picture>,
    /// The pages refused, asked no more.
    pub(super) refused: HashSet<usize>,
    /// The engine's store of these calls alone, never the view's.
    store: Option<Kept>,
}

impl Small {
    pub(super) fn drop_store(&mut self) {
        self.store = None;
    }

    #[cfg(test)]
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
    handle: JobHandle,
    log: JobLog,
    stopped: bool,
}

/// The drawing of the pages in small, the session's one.
pub(super) struct Thumbnailing {
    /// How many are drawn at once.
    calls: usize,
    /// What a document's pictures take at most.
    pub(super) bytes: usize,
    workers: Option<(usize, Jobs)>,
    flying: Vec<Flying>,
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
        !self.flying.is_empty()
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
            let (composite, _) =
                compose_tile(render.as_ref(), &document, &tile, (&inks, &inks), false)?;
            image.place(&composite);
        }
        Ok(Box::new(Arc::new(image)))
    })
}

impl Session {
    /// Sets how many pages are drawn in small at once (`tile_time`'s `--thumbnail-calls`).
    pub fn set_thumbnail_calls(&mut self, calls: usize) {
        self.thumbnailing.calls = calls.max(1);
    }

    /// Whether the window's open drawer is Pages.
    fn pages_open(&self, window: WindowId) -> bool {
        let arrangement = self.arrangement(window);
        arrangement.is_some_and(|a| a.drawer.as_deref() == Some(PAGES))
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
    fn nears(&self) -> Vec<(WindowId, DocumentId, &Near)> {
        let mut windows = self.windows.clone();
        windows.sort_by_key(|window| {
            std::cmp::Reverse(self.front.iter().rposition(|front| front == window))
        });
        let near = |window: WindowId| {
            let near = self.near.get(&window).filter(|_| self.pages_open(window))?;
            Some((window, self.view(window)?.document()?, near))
        };
        windows.into_iter().filter_map(near).collect()
    }

    /// The pictures lacking, in the order they are to be drawn; not those in flight.
    fn thumbnails_wanted(&self) -> Vec<Wanted> {
        let mut wanted: Vec<Wanted> = Vec::new();
        for (window, id, near) in self.nears() {
            let read = matches!(
                self.info.get(&id),
                Some(InfoState::Ready(_) | InfoState::Failed(_))
            );
            let (Some(open), Some(shapes), Some(arrangement), Some(view)) = (
                self.documents.get(&id),
                self.shapes(id),
                self.arrangement(window),
                self.view(window),
            ) else {
                continue;
            };
            if !read {
                continue;
            }
            let middle = near.pages.start() + near.pages.end();
            let mut pages: Vec<usize> = near.pages.clone().collect();
            pages.sort_by_key(|page| ((2 * page).abs_diff(middle), *page));
            for page in pages {
                let taken = open.small.refused.contains(&page)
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
                // Read by the other mode of Ink Opacity, it is due whatever its width.
                let good = shown.filter(|one| one.overlay == view.inks().overlay());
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

    /// When the next picture that waits for a rest alone may be drawn.
    pub(super) fn thumbnails_wake(&self, now: Instant) -> Option<Instant> {
        if self.nears().is_empty() {
            return None;
        }
        let session = self.session_rest();
        let due = |one: Wanted| {
            let size = one.again.then(|| self.size_rest(one.window)).flatten();
            session.max(size).filter(|at| *at > now)
        };
        self.thumbnails_wanted().into_iter().filter_map(due).min()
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
            match result.map(|value| value.downcast::<Arc<ViewImage>>()) {
                Ok(Ok(image)) => {
                    let overlay = one.overlay;
                    let image = *image;
                    open.small
                        .at_hand
                        .insert(one.page, Picture { image, overlay });
                    came = true;
                }
                Err(JobError::Stopped) => {}
                Ok(Err(_)) | Err(_) => {
                    open.small.refused.insert(one.page);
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
                stores.extend(small.store.take());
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
    /// session is at rest.
    pub(super) fn schedule_thumbnails(&mut self) -> bool {
        let came = self.take_thumbnails();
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
        let mut wanted = self.thumbnails_wanted();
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
        let Some(open) = self.documents.get_mut(&one.document) else {
            return;
        };
        let document = open.document.clone();
        let kept = (!pressed).then(|| {
            // The walk of a page of lines alone is the window's.
            let made = || {
                Kept::with_cut_pages(&document, STORE_BYTES, CUT_PAGE_BYTES)
                    .with_walks_of(&open.kept)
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
                Drawn::default(),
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
            handle,
            log,
            stopped: false,
        });
    }
}
