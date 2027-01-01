//! The pass of a finder over a page drawn whole:
//! View keeps the blocks of each page and their order, the drawing through the
//! finder's own store, one reading beside it, the stop and the end of a page. What is made of the
//! tiles, and what is read of it when, is the pass's. The passes of two finders stand apart: each
//! has its pages, its page in work and its store.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::Instant;

use ifpdf_host::Cancel;
use ifpdf_view_codes::barcodes::{meet, middle};
use ifpdf_view_document::Document;
use ifpdf_view_drawing::{Drawn, Region, Render, TILE_SIDE, Tile, tile_region};
use ifpdf_view_extension as wire;

use super::barcodes::{User, bound, drawing, to_page, trim};
use super::held_frame::{Find, Finder, read_error};
use super::schedule::{census_spots, plates_at, plates_request};
use super::timing::{CallLog, Value};
use super::{Kind, Running, Session, WindowId, draw_error, guarded, resume};
use crate::Error;
use crate::info::InfoState;
use crate::jobs::{Job, JobError, JobResult, JobStop, Jobs, panic_message};
use crate::view::{DocumentId, DrawState, View};

/// The most tiles of one block, where a row of the page's tiles has no more: the largest call a
/// search makes.
const MOST_TILES: u32 = 64;

/// The passes over the open documents, each by its document and its finder. They stand apart from
/// the documents: the pages of one that closed are forgotten after it is gone.
#[derive(Default)]
pub(crate) struct Passes {
    runs: HashMap<(DocumentId, Finder), Run>,
    /// The reading last begun: one runs at a time, whoever's it is. None once its pass is let go:
    /// what its job still gives is dropped.
    reading: Option<Reading>,
    /// The page of the piece last begun in each window's search, a block or the extension's own: one
    /// that fails gives no page. None of a piece whose page was in no pass.
    pieces: HashMap<WindowId, PieceOf>,
}

/// The page of a pass a piece in flight is of.
struct PieceOf {
    of: (DocumentId, Finder),
    how: Drawn,
    page: usize,
}

/// The reading of a pass that runs, or ran last.
struct Reading {
    window: WindowId,
    of: (DocumentId, Finder),
    how: Drawn,
    page: usize,
    urgent: bool,
}

/// A finder's pass over a document.
struct Run {
    /// What tells the pass from another of the finder's.
    key: String,
    pass: Arc<dyn wire::TilePass>,
    /// The pages under the present choice of layers and the one before it, the present first:
    /// the other one lets its tiles go.
    choices: Vec<Records>,
    /// The page in work: the one the finder's last plan named.
    work: Option<Work>,
    /// Held by the job of each block till it ends, that of a window closed since too, which the
    /// session no longer counts.
    flies: Arc<()>,
}

/// The page a window's pass is at, under the layers it was planned.
#[derive(Clone, PartialEq)]
struct Work {
    window: WindowId,
    how: Drawn,
    page: usize,
}

/// The pages begun under one choice of layers.
struct Records {
    how: Drawn,
    pages: HashMap<usize, PageRun>,
}

/// Why a page has ended before its end.
#[derive(Clone, Debug)]
enum End {
    Stopped,
    /// A piece failed: what is drawn is read still.
    Failed(Error),
    /// A reading failed: nothing is read again before the page is asked for.
    Broken(Error),
}

/// A page of a pass: its blocks, those drawn and its end.
pub(super) struct PageRun {
    pub(super) ppi: u32,
    raster: (u32, u32),
    /// The pixels of each block, row by row.
    blocks: Arc<[[u32; 4]]>,
    /// By block.
    pub(super) drawn: Vec<bool>,
    order: wire::BlockOrder,
    /// Another each time the tiles go: what tells a block begun before that from one after.
    begun: Arc<()>,
    end: Option<End>,
    /// A Stop ended its reading that is not urgent: none begins before a command of the extension
    /// asks for the page. A page with this mark has ended.
    halted: bool,
    to_page: [f64; 6],
    trim: Option<[f64; 4]>,
}

/// What asking a pass for its next reading came to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Next {
    /// A reading began, or a page ended.
    Went,
    /// Not asked now, or what is due waits for the reading that runs.
    Waits,
    Nothing,
}

/// What a window shows of a page.
#[derive(Default)]
struct Seen {
    blocks: Vec<usize>,
    /// Pixels of the pass.
    rect: Option<[f64; 4]>,
}

/// What a block of a pass gives.
struct BlockDrawn {
    of: (DocumentId, Finder),
    how: Drawn,
    page: usize,
    block: usize,
    /// [`PageRun::begun`] as its job began, and the job's stop.
    begun: Arc<()>,
    stop: JobStop,
    made: wire::Native,
    log: CallLog,
}

/// What a reading of a pass gives.
struct Read {
    of: (DocumentId, Finder),
    how: Drawn,
    page: usize,
    made: wire::Native,
    log: CallLog,
}

pub(super) fn call_log(value: &(dyn std::any::Any + Send)) -> Option<CallLog> {
    let drawn = value
        .downcast_ref::<BlockDrawn>()
        .map(|drawn| drawn.log.clone());
    drawn.or_else(|| value.downcast_ref::<Read>().map(|read| read.log.clone()))
}

fn took(start: Instant) -> CallLog {
    CallLog {
        start: Some(start),
        end: Some(Instant::now()),
        ..CallLog::default()
    }
}

/// A call of a pass: a panic stops its extension, never the window, and is the error given.
fn called<T>(find: &dyn Find, call: impl FnOnce() -> T) -> Result<T, Error> {
    catch_unwind(AssertUnwindSafe(call))
        .map_err(|payload| find.broke(panic_message(payload.as_ref())))
}

/// The blocks of a page raster cut by the shape `tiles` a pass asked for, in tiles across and
/// down: row by row from the top left, each `[x0, y0, x1, y1]` in pixels, the ones at the right and
/// lower edge smaller. A block has at least one tile and at most the page's, and of one of over 64
/// tiles the rows that fit, at least one.
fn blocks_of(raster: (u32, u32), tiles: (u32, u32)) -> Arc<[[u32; 4]]> {
    let page = (raster.0.div_ceil(TILE_SIDE), raster.1.div_ceil(TILE_SIDE));
    let across = tiles.0.min(page.0).max(1);
    let down = tiles.1.min(page.1).min(MOST_TILES / across).max(1);
    let (wide, high) = (across * TILE_SIDE, down * TILE_SIDE);
    (0..raster.1.div_ceil(high))
        .flat_map(|row| (0..raster.0.div_ceil(wide)).map(move |column| (column * wide, row * high)))
        .map(|(x, y)| [x, y, (x + wide).min(raster.0), (y + high).min(raster.1)])
        .collect()
}

/// The pass a piece names, with what tells it from another.
fn pass_of(reader: &wire::Reader) -> Option<(&str, &Arc<dyn wire::TilePass>)> {
    match reader {
        wire::Reader::Pass { key, pass } => Some((key, pass.of()?)),
        _ => None,
    }
}

impl PageRun {
    /// The first resolution of the pass that it says fits a page of `spots` spot plates, the
    /// engine's most by default, and the page's pixels at it.
    fn chosen(
        (render, find): (&dyn Render, &dyn Find),
        pass: &dyn wire::TilePass,
        document: &Document,
        page: usize,
        spots: Option<usize>,
    ) -> Result<(u32, (u32, u32)), Error> {
        let ppis = called(find, || pass.ppis()).unwrap_or_default();
        let none = || Error::new("extension.failed").arg("reason", "a pass at no resolution");
        let mut chosen = Err(none());
        for ppi in ppis.into_iter().filter(|ppi| *ppi > 0) {
            let raster = match guarded(|| render.raster(document, page, ppi)) {
                Ok(raster) => raster,
                Err(error) => {
                    chosen = Err(draw_error(&error));
                    break;
                }
            };
            chosen = match called(find, || pass.fits(raster, plates_at(spots, ppi))) {
                Ok(Ok(())) => Ok((ppi, raster)),
                Ok(Err(refused)) => Err(find.failed(refused)),
                Err(broke) => Err(broke),
            };
            if chosen.is_ok() {
                break;
            }
        }
        chosen
    }

    /// The record of a page at the resolution `chosen` ([`PageRun::chosen`]). Where none fits, or
    /// the page's size cannot be read, it has no blocks and has ended as failed, with no engine
    /// call; the page asked again makes it anew.
    fn new(
        (render, find): (&dyn Render, &dyn Find),
        pass: &dyn wire::TilePass,
        document: &Document,
        page: usize,
        chosen: Result<(u32, (u32, u32)), Error>,
    ) -> Self {
        // The pass names its blocks and their order once, for the resolution chosen.
        let chosen = chosen.and_then(|(ppi, raster)| {
            let page = (raster.0.div_ceil(TILE_SIDE), raster.1.div_ceil(TILE_SIDE));
            let (asked, order) = called(find, || (pass.block_tiles(page), pass.order()))?;
            Ok((ppi, raster, (blocks_of(raster, asked), order)))
        });
        let (ppi, raster, (blocks, order), end) = match chosen {
            Ok((ppi, raster, blocks)) => (ppi, raster, blocks, None),
            Err(error) => {
                let none = (Arc::from([]), wire::BlockOrder::default());
                let ppis = called(find, || pass.ppis()).unwrap_or_default();
                let first = ppis.first().copied().unwrap_or(72);
                (first, (0, 0), none, Some(End::Failed(error)))
            }
        };
        Self {
            ppi,
            raster,
            drawn: vec![false; blocks.len()],
            blocks,
            order,
            begun: Arc::default(),
            end,
            halted: false,
            to_page: to_page(render, document, (page, ppi, raster)),
            trim: trim(render, document, page),
        }
    }

    fn count(&self) -> usize {
        self.drawn.iter().filter(|drawn| **drawn).count()
    }

    /// The pixels of a block, `[x0, y0, x1, y1]`.
    fn block(&self, index: usize) -> [u32; 4] {
        self.blocks.get(index).copied().unwrap_or_default()
    }

    /// The page as its pass is told of it.
    fn told(
        &self,
        document: DocumentId,
        how: &Drawn,
        page: usize,
        shown: Vec<usize>,
    ) -> wire::PassPage {
        wire::PassPage {
            document: document.0,
            layers: how.options(),
            page,
            ppi: self.ppi,
            raster: self.raster,
            to_page: self.to_page,
            trim: self.trim,
            blocks: Arc::clone(&self.blocks),
            drawn: self.drawn.clone(),
            shown,
            ended: self.end.as_ref().map(|end| match end {
                End::Stopped => wire::PassEnd::Stopped,
                End::Failed(_) => wire::PassEnd::Failed,
                End::Broken(_) => wire::PassEnd::Broken,
            }),
        }
    }

    /// The error it ended with.
    pub(super) fn error(&self) -> Option<&Error> {
        match &self.end {
            Some(End::Failed(error) | End::Broken(error)) => Some(error),
            _ => None,
        }
    }

    /// The block to draw next, by the order the pass named: one the window shows, from its middle,
    /// before the others outward, or the lowest; and whether the window shows it.
    fn next_block(&self, seen: &Seen) -> Option<(usize, bool)> {
        let from = seen.rect.map_or([0.0, 0.0], middle);
        let far = |index: &usize| {
            let [x, y] = middle(self.block(*index).map(f64::from));
            let far = (x - from[0]).powi(2) + (y - from[1]).powi(2);
            (!seen.blocks.contains(index), far as u64)
        };
        let missing = self.drawn.iter().enumerate().filter(|(_, drawn)| !**drawn);
        let mut missing = missing.map(|(index, _)| index);
        let block = match self.order {
            wire::BlockOrder::Middle => missing.min_by_key(far)?,
            wire::BlockOrder::Top => missing.next()?,
        };
        Some((block, seen.blocks.contains(&block)))
    }

    /// What a window shows of it.
    fn seen(&self, view: &View, page: usize) -> Seen {
        if view.page != page {
            return Seen::default();
        }
        let field = view.field(self.raster, self.ppi);
        let Some(visible) = view.visible(&field, self.ppi) else {
            return Seen::default();
        };
        let rects: Vec<[f64; 4]> = field
            .parts(visible, 0)
            .into_iter()
            .map(|part| {
                let [x, y, w, h] = [part.x, part.y, part.width, part.height].map(f64::from);
                [x, y, x + w, y + h]
            })
            .collect();
        let blocks = (0..self.drawn.len())
            .filter(|index| {
                let block = self.block(*index).map(f64::from);
                rects.iter().any(|rect| meet(*rect, block))
            })
            .collect();
        let rect = rects.into_iter().reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        });
        Seen { blocks, rect }
    }
}

impl Records {
    /// Lets the tiles of a page go, which it draws anew when it is searched on.
    fn let_go(&mut self, id: DocumentId, page: usize, (find, pass): (&dyn Find, &Pass)) {
        let Some(of) = self.pages.get_mut(&page) else {
            return;
        };
        let told = of.told(id, &self.how, page, Vec::new());
        _ = called(find, || pass.let_tiles_go(&told));
        of.drawn.fill(false);
        of.begun = Arc::default();
    }

    fn forget(&self, id: DocumentId, (find, pass): (&dyn Find, &Pass)) {
        for (page, of) in &self.pages {
            let told = of.told(id, &self.how, *page, Vec::new());
            _ = called(find, || pass.forget(&told));
        }
    }
}

type Pass = dyn wire::TilePass;

impl Run {
    /// The pages under a choice of layers.
    fn of(&self, how: &Drawn) -> Option<&HashMap<usize, PageRun>> {
        let mut records = self.choices.iter();
        (records.find(|records| records.how == *how)).map(|records| &records.pages)
    }

    fn of_mut(&mut self, how: &Drawn) -> Option<&mut HashMap<usize, PageRun>> {
        let mut records = self.choices.iter_mut();
        (records.find(|records| records.how == *how)).map(|records| &mut records.pages)
    }

    /// The pages of a choice of layers that something is read under now: it becomes the present
    /// one; the one before it lets its tiles go, an older one is forgotten.
    fn present(
        &mut self,
        id: DocumentId,
        how: &Drawn,
        find: &dyn Find,
    ) -> Option<&mut HashMap<usize, PageRun>> {
        let at = (self.choices.iter()).position(|records| records.how == *how);
        let records = match at {
            Some(at) => self.choices.remove(at),
            None => Records {
                how: how.clone(),
                pages: HashMap::new(),
            },
        };
        self.choices.insert(0, records);
        let pass = Arc::clone(&self.pass);
        for older in self.choices.drain(self.choices.len().min(2)..) {
            older.forget(id, (find, pass.as_ref()));
        }
        if let Some(before) = self.choices.get_mut(1) {
            let drawn = before.pages.iter().filter(|(_, of)| of.count() > 0);
            let drawn: Vec<usize> = drawn.map(|(page, _)| *page).collect();
            for page in drawn {
                before.let_go(id, page, (find, pass.as_ref()));
            }
        }
        self.choices.first_mut().map(|records| &mut records.pages)
    }

    /// Of the pages left unfinished only `page` keeps its tiles; one that has ended keeps
    /// them until what it reads at once is read. The page `reads`, whose urgent reading runs, is
    /// not asked for the next one: its pass would begin anew under the reading.
    fn let_others_go(
        &mut self,
        id: DocumentId,
        how: &Drawn,
        page: usize,
        reads: Option<usize>,
        find: &dyn Find,
    ) {
        let pass = Arc::clone(&self.pass);
        let of = self.choices.iter_mut().find(|of| of.how == *how);
        let Some(records) = of else { return };
        let left = |(at, of): (&usize, &PageRun)| {
            if *at == page || of.count() == 0 {
                return None;
            }
            let mut told = of.told(id, how, *at, Vec::new());
            let next = |told: &wire::PassPage| {
                if reads == Some(*at) {
                    return Some(true);
                }
                let read = called(find, || pass.next(told)).ok().flatten();
                read.map(|read| read.urgent)
            };
            let closes = told.ended.is_some() && next(&told) == Some(true);
            told.ended = told.ended.filter(|end| *end == wire::PassEnd::Broken);
            let done = told.ended.is_none() && of.count() == of.drawn.len();
            (!closes && !(done && next(&told).is_none())).then_some(*at)
        };
        let left: Vec<usize> = records.pages.iter().filter_map(left).collect();
        for at in left {
            records.let_go(id, at, (find, pass.as_ref()));
        }
    }

    /// Every page forgotten: the document closed, or the finder plans another pass.
    fn forget(&mut self, id: DocumentId, find: &dyn Find) {
        for records in self.choices.drain(..) {
            records.forget(id, (find, self.pass.as_ref()));
        }
    }
}

/// The tiles of a block of a page of `raster` pixels, borrowed.
fn pass_tiles(tiles: &[Tile], raster: (u32, u32)) -> Vec<wire::PassTile<'_>> {
    let tiles = tiles.iter().map(|tile| {
        let (column, row) = (tile.region.x / TILE_SIDE, tile.region.y / TILE_SIDE);
        let region = tile_region(column, row, raster);
        let plates = tile.plates.iter().map(|plate| wire::PassPlate {
            ink: &plate.name,
            samples: &plate.samples,
        });
        wire::PassTile {
            x: region.x,
            y: region.y,
            width: region.width,
            height: region.height,
            plates: plates.collect(),
        }
    });
    tiles.collect()
}

impl Session {
    /// The pass of a finder over the document a window shows.
    fn pass_run(&self, view: &View, finder: Finder) -> Option<&Run> {
        self.passes.runs.get(&(view.document?, finder))
    }

    /// A page of a finder's pass under the layers the view has chosen.
    pub(super) fn page_run(&self, view: &View, finder: Finder, page: usize) -> Option<&PageRun> {
        (self.pass_run(view, finder)?)
            .of(&view.read_as())?
            .get(&page)
    }

    fn page_run_mut(
        &mut self,
        of: (DocumentId, Finder),
        how: &Drawn,
        page: usize,
    ) -> Option<&mut PageRun> {
        (self.passes.runs.get_mut(&of)?).of_mut(how)?.get_mut(&page)
    }

    /// The page in work of a finder's pass in a window, under the layers it shows.
    pub(super) fn in_work(&self, window: WindowId, finder: Finder) -> Option<usize> {
        let view = self.views.get(&window)?;
        let work = self.pass_run(view, finder)?.work.as_ref()?;
        (work.window == window && work.how == view.read_as()).then_some(work.page)
    }

    /// Whether a finder has a page in work by a pass in a window, whatever the layers it shows.
    pub(super) fn passes_in(&self, window: WindowId, finder: Finder) -> bool {
        let view = self.views.get(&window);
        let run = view.and_then(|view| self.pass_run(view, finder));
        run.is_some_and(|run| (run.work.as_ref()).is_some_and(|work| work.window == window))
    }

    /// Whether a finder has its document's pages in a pass.
    fn has_pass(&self, id: Option<DocumentId>, finder: Finder) -> bool {
        id.is_some_and(|id| self.passes.runs.contains_key(&(id, finder)))
    }

    /// How far the pass of a finder is over the pages under a window's layers
    /// ([`wire::Query::Pass`]).
    pub(crate) fn pass_far(&self, window: WindowId, finder: Finder) -> wire::PassFar {
        let Some((view, id)) =
            (self.views.get(&window)).and_then(|view| Some((view, view.document?)))
        else {
            return wire::PassFar::default();
        };
        let how = &view.read_as();
        let pages = (self.pass_run(view, finder)).and_then(|run| run.of(how));
        let mut pages: Vec<wire::PageFar> = (pages.into_iter().flatten())
            .map(|(page, of)| {
                let seen = of.seen(view, *page);
                wire::PageFar {
                    seen: seen.rect,
                    next: of.next_block(&seen).map(|(_, shown)| shown),
                    failed: of.error().map(read_error),
                    page: of.told(id, how, *page, seen.blocks),
                }
            })
            .collect();
        pages.sort_unstable_by_key(|far| far.page.page);
        wire::PassFar {
            pages,
            flies: view.search.in_flight.is_some(),
        }
    }

    /// The pixels of a page of the window's document at a ppi ([`wire::Query::Raster`]).
    pub(crate) fn raster_of(&self, window: WindowId, page: usize, ppi: u32) -> Option<(u32, u32)> {
        let view = self.views.get(&window)?;
        let open = self.documents.get(&view.document?)?;
        if ppi == 0 || !(1..=view.pages).contains(&page) {
            return None;
        }
        guarded(|| self.render.raster(&open.document, page, ppi)).ok()
    }

    /// Whether a finder's search of a page may go on now: with a piece, or, where it has a pass,
    /// with a reading of it beside one.
    pub(crate) fn pass_may_go(&self, window: WindowId, finder: Finder) -> bool {
        if self.search_may_start(window) {
            return true;
        }
        let Some(view) = self.views.get(&window).filter(|view| !view.asks_nothing()) else {
            return false;
        };
        let yields = view.document.is_some_and(|id| {
            let of = self.passes.reading.as_ref();
            of.is_some_and(|reading| reading.of == (id, finder) && !reading.urgent)
        });
        let reads = self.running.iter().any(|job| job.kind == Kind::Codes);
        self.has_pass(view.document, finder) && self.search_rests() && (yields || !reads)
    }

    /// The page `page` is in work in a window as planned, by the pass `given` or by the one the
    /// finder has: another page's store goes. Where it is `asked`, by a command of the finder's
    /// extension, one that had ended goes on, one with no blocks, of a page too large or whose size
    /// could not be read, made anew.
    fn work_on(
        &mut self,
        window: WindowId,
        finder: Finder,
        (page, asked): (usize, bool),
        given: Option<(&str, &Arc<Pass>)>,
    ) {
        let (Some(view), Some(find)) = (self.views.get(&window), self.find(finder)) else {
            return;
        };
        let (Some(id), how) = (view.document, view.read_as()) else {
            return;
        };
        let held = self.frame_holds_store(id, finder);
        let begun = self.passes.runs.get(&(id, finder));
        if given.is_some_and(|(key, _)| begun.is_some_and(|run| run.key != key)) {
            self.let_jobs_go((id, finder));
        }
        if let Some((key, pass)) = given {
            let run = self.passes.runs.entry((id, finder)).or_insert_with(|| Run {
                key: key.to_string(),
                pass: Arc::clone(pass),
                choices: Vec::new(),
                work: None,
                flies: Arc::default(),
            });
            if run.key != key {
                run.forget(id, find.as_ref());
                (run.key, run.pass) = (key.to_string(), Arc::clone(pass));
            }
        }
        let Some(run) = self.passes.runs.get_mut(&(id, finder)) else {
            return;
        };
        let work = Work {
            window,
            how: how.clone(),
            page,
        };
        // A page's end: the store has done its work for it.
        let another = run.work.as_ref() != Some(&work) && run.work.replace(work).is_some();
        let pass = Arc::clone(&run.pass);
        if asked
            && let Some(pages) = run.of_mut(&how)
            && let Some(of) = pages.remove(&page)
        {
            if of.end.is_some() && of.drawn.is_empty() {
                let told = of.told(id, &how, page, Vec::new());
                _ = called(find.as_ref(), || pass.forget(&told));
            } else {
                let goes_on = PageRun {
                    end: None,
                    halted: false,
                    ..of
                };
                pages.insert(page, goes_on);
            }
        }
        if another && !held {
            self.leave_store(id, User::Finder(finder));
        }
    }

    /// After a command of the finder's extension, or its tool shown: `piece` is what its plan names
    /// now, none where nothing is searched. The page in work it no longer names stops.
    pub(crate) fn pass_replanned(
        &mut self,
        window: WindowId,
        finder: Finder,
        piece: Option<&wire::Piece>,
    ) {
        let given = piece.and_then(|piece| pass_of(&piece.reader));
        let id = self.views.get(&window).and_then(|view| view.document);
        // Beside a pass a piece of the extension's own names its page too, whatever its region.
        let page = piece
            .filter(|piece| given.is_none() || piece.region != [0; 4])
            .filter(|_| given.is_some() || self.has_pass(id, finder))
            .map(|piece| piece.page);
        match page {
            Some(page) => {
                if self.in_work(window, finder) != Some(page) {
                    self.with_view(window, resume);
                }
                self.work_on(window, finder, (page, true), given);
            }
            None => self.end_pass(window, finder),
        }
    }

    /// Whether the page a plan of a pass names has ended: it stands until a command of the
    /// extension's asks for it.
    pub(crate) fn pass_stands(
        &self,
        window: WindowId,
        finder: Finder,
        piece: &wire::Piece,
    ) -> bool {
        let view = self.views.get(&window);
        let of = view.and_then(|view| self.page_run(view, finder, piece.page));
        let whole = piece.region != [0; 4] && matches!(piece.reader, wire::Reader::Pass { .. });
        whole && of.is_some_and(|of| of.end.is_some())
    }

    /// A finder's pass goes on by its readings alone ([`wire::Reader::Pass`] with an empty region):
    /// whether anything began or changed, and whether the page has nothing more to ask, its reading
    /// ended by a Stop and nothing else due.
    pub(crate) fn read_on(
        &mut self,
        window: WindowId,
        finder: Finder,
        page: usize,
        jobs: &Jobs,
    ) -> (bool, bool) {
        self.pass_done(window, finder);
        let next = self.start_reading(window, finder, (None, page), jobs);
        let view = self.views.get(&window);
        let of = view.and_then(|view| self.page_run(view, finder, page));
        let over = next == Next::Nothing && of.is_some_and(|of| of.halted);
        (next == Next::Went, over)
    }

    /// A finder's pass goes on as planned: its readings, and its next block.
    pub(super) fn go_on_pass(
        &mut self,
        window: WindowId,
        finder: Finder,
        piece: &wire::Piece,
        jobs: &Jobs,
    ) -> bool {
        let page = piece.page;
        self.work_on(window, finder, (page, false), pass_of(&piece.reader));
        let begun = self.begin_page(window, finder, page);
        let reads = self.start_reading(window, finder, (Some(page), page), jobs) == Next::Went;
        self.start_block(window, finder, page, jobs) || reads || begun
    }

    /// The page in work in a window failed because the extension that reads its file is off: its
    /// guest, asked for a plan, would forget it, and is not until the extension is on
    /// ([`Session::searched_anew`]).
    pub(crate) fn pass_refused(&self, window: WindowId, finder: Finder) -> bool {
        let page = self.in_work(window, finder);
        let view = self.views.get(&window);
        let of = view.and_then(|view| self.page_run(view, finder, page?));
        of.is_some_and(
            |of| matches!(&of.end, Some(End::Failed(error)) if crate::error::of_one_off(error)),
        )
    }

    /// The pages of a document whose pass failed for `of` go on where it stood.
    pub(crate) fn passes_anew(&mut self, id: DocumentId, of: impl Fn(&Error) -> bool) {
        let runs = self.passes.runs.iter_mut();
        let runs = runs.filter(|((document, _), _)| *document == id);
        for page in runs
            .flat_map(|(_, run)| &mut run.choices)
            .flat_map(|records| records.pages.values_mut())
        {
            (page.end).take_if(|end| matches!(end, End::Failed(error) if of(error)));
        }
    }

    /// The record of a page of a pass, made where there is none: whether it was. A page waits for
    /// the census, with no record, where its fewest plates and the most take it at different
    /// resolutions: begun at one, it would go on at it.
    fn begin_page(&mut self, window: WindowId, finder: Finder, page: usize) -> bool {
        let (Some(view), Some(find)) = (self.views.get(&window), self.find(finder)) else {
            return false;
        };
        let (Some(id), how) = (view.document, view.read_as()) else {
            return false;
        };
        let known = self.page_run(view, finder, page).is_some();
        let spots = match self.info.get(&id) {
            Some(InfoState::Ready(info)) => Some(info.spot_planes(page)),
            Some(InfoState::Failed(_)) => Some(None),
            Some(InfoState::Reading) | None => None,
        };
        let runs = self.running.iter().any(|job| job.kind == Kind::Codes);
        let reads = (self.passes.reading.as_ref())
            .filter(|of| runs && of.urgent && of.of == (id, finder) && of.how == how)
            .map(|of| of.page);
        let render = Arc::clone(&self.render);
        let (Some(open), Some(run)) = (
            self.documents.get(&id),
            self.passes.runs.get_mut(&(id, finder)),
        ) else {
            return false;
        };
        if !known {
            let with = (render.as_ref(), find.as_ref());
            let pass = run.pass.as_ref();
            let of = |spots| PageRun::chosen(with, pass, &open.document, page, spots);
            let chosen = match spots {
                Some(spots) => of(spots),
                None => {
                    let least = of(Some(0));
                    let ppi = |of: &Result<(u32, _), Error>| of.as_ref().ok().map(|of| of.0);
                    if least.is_ok() && ppi(&least) != ppi(&of(None)) {
                        return false;
                    }
                    least
                }
            };
            let new = PageRun::new(with, pass, &open.document, page, chosen);
            if let Some(pages) = run.present(id, &how, find.as_ref()) {
                pages.insert(page, new);
            }
        }
        run.let_others_go(id, &how, page, reads, find.as_ref());
        !known
    }

    /// Nothing of a finder's is searched in a window any more: its piece goes, and the store has
    /// done its work.
    pub(crate) fn pass_done(&mut self, window: WindowId, finder: Finder) {
        let Some(id) = self.views.get(&window).and_then(|view| view.document) else {
            return;
        };
        let held = self.frame_holds_store(id, finder);
        let Some(run) = self.passes.runs.get_mut(&(id, finder)) else {
            return;
        };
        if run.work.take_if(|work| work.window == window).is_none() {
            return;
        }
        if !held {
            self.leave_store(id, User::Finder(finder));
        }
        self.stop_finder(window, finder);
    }

    /// The readings beside a piece of the extension's own of a page, and whether that piece may be
    /// drawn now.
    pub(super) fn beside_piece(
        &mut self,
        window: WindowId,
        finder: Finder,
        page: usize,
        jobs: &Jobs,
    ) -> (bool, bool) {
        self.work_on(window, finder, (page, false), None);
        let reads = self.start_reading(window, finder, (Some(page), page), jobs) == Next::Went;
        (
            reads,
            self.search_may_start(window) && self.lets_draw(window),
        )
    }

    /// Whether the picture of a window lets a pass draw: it is whole. A view refused has no picture
    /// to wait for: a file whose first page cannot be drawn would wait for good.
    fn lets_draw(&self, window: WindowId) -> bool {
        self.views.get(&window).is_some_and(|view| {
            let refused = matches!(view.state, DrawState::Refused(_));
            !matches!(view.state, DrawState::Stopped) && (refused || Self::whole_held(view))
        })
    }

    /// Starts the next reading of a pass at the session's rest, if none runs now: of the page
    /// searched, or of one that has ended with something left to read. An urgent one comes first;
    /// one that is not runs of the page `planned` alone, and yields to an urgent one of its finder's:
    /// it is stopped, which stops nothing of the search, and asked for again after it.
    /// Of a page whose reading a Stop ended only an urgent one
    /// runs; where that page is the one planned, the first other that has ended is read.
    fn start_reading(
        &mut self,
        window: WindowId,
        finder: Finder,
        (searched, planned): (Option<usize>, usize),
        jobs: &Jobs,
    ) -> Next {
        let Some((view, find)) = self.views.get(&window).zip(self.find(finder)) else {
            return Next::Waits;
        };
        let (Some(id), how) = (view.document, view.read_as()) else {
            return Next::Waits;
        };
        let reads = self.running.iter().any(|job| job.kind == Kind::Codes);
        let yields = (self.passes.reading.as_ref()).is_some_and(|reading| {
            reading.window == window && reading.of == (id, finder) && !reading.urgent
        });
        if !self.search_rests() || (reads && !yields) {
            return Next::Waits;
        }
        let Some(run) = self.pass_run(view, finder) else {
            return Next::Waits;
        };
        let pass = Arc::clone(&run.pass);
        let halted = |page: usize| {
            let of = run.of(&how).and_then(|pages| pages.get(&page));
            of.is_some_and(|of| of.halted)
        };
        let mut pages: Vec<wire::PassPage> = (run.of(&how).into_iter().flatten())
            .filter(|(page, of)| Some(**page) == searched || of.end.is_some())
            .map(|(page, of)| of.told(id, &how, *page, of.seen(view, *page).blocks))
            .collect();
        pages.sort_unstable_by_key(|told| told.page);
        let (mut next, mut broke) = (None, None);
        for told in pages {
            match called(find.as_ref(), || pass.next(&told)) {
                Ok(Some(read)) if read.urgent => {
                    next = Some((told.page, read));
                    break;
                }
                Ok(Some(_)) if halted(told.page) => {}
                Ok(Some(read)) if told.page == planned || (next.is_none() && halted(planned)) => {
                    next = Some((told.page, read));
                }
                Ok(_) => {}
                Err(error) => broke = Some((told.page, error)),
            }
        }
        if let Some((page, error)) = broke {
            if let Some(of) = self.page_run_mut((id, finder), &how, page) {
                of.end = Some(End::Broken(error));
            }
            return Next::Went;
        }
        let Some((page, wire::PassRead { urgent, run })) = next else {
            return Next::Nothing;
        };
        if reads {
            if urgent {
                self.stop_jobs(window, Some(Kind::Codes));
            }
            return Next::Waits;
        }
        let of = (id, finder);
        self.passes.reading = Some(Reading {
            window,
            of,
            how: how.clone(),
            page,
            urgent,
        });
        let handle = jobs.spawn(Job::new(move |stop| {
            let start = Instant::now();
            let made = called(find.as_ref(), || run(&|| stop.is_stopped()));
            Ok(Box::new(Read {
                of,
                how,
                page,
                made: made.map_err(JobError::Failed)?.ok_or(JobError::Stopped)?,
                log: took(start),
            }))
        }));
        let detail = vec![("page", page.into()), ("turned", (!urgent).into())];
        let log = self.job_spawned(Some(window), "codes", detail);
        self.running.push(Running {
            window,
            kind: Kind::Codes,
            generation: 0,
            trial: 0,
            handle,
            log,
        });
        Next::Went
    }

    /// Starts the next block of a page of a pass once nothing else asks for the engine.
    fn start_block(&mut self, window: WindowId, finder: Finder, page: usize, jobs: &Jobs) -> bool {
        if !self.search_may_start(window) || !self.lets_draw(window) {
            return false;
        }
        let (Some(view), Some(find)) = (self.views.get(&window), self.find(finder)) else {
            return false;
        };
        let (Some(id), how) = (view.document, view.read_as()) else {
            return false;
        };
        let Some(run) = self.pass_run(view, finder) else {
            return false;
        };
        let pass = Arc::clone(&run.pass);
        let pages = run.of(&how);
        let Some(of) = (pages.and_then(|pages| pages.get(&page))).filter(|of| of.end.is_none())
        else {
            return false;
        };
        // A closed window's job is stopped and may still be in the pass: its end wakes the loop.
        if of.order == wire::BlockOrder::Top && Arc::strong_count(&run.flies) > 1 {
            return false;
        }
        let (flies, begun) = (Arc::clone(&run.flies), Arc::clone(&of.begun));
        let seen = of.seen(view, page);
        let Some((block, _)) = of.next_block(&seen) else {
            return false;
        };
        let told = of.told(id, &how, page, seen.blocks);
        let ([x0, y0, x1, y1], ppi) = (of.block(block), of.ppi);
        let generation = view.search.generation;
        let spots = census_spots(self.info.get(&id), page);
        let render = Arc::clone(&self.render);
        let most = bound(self.search_store);
        let Some(open) = self.documents.get_mut(&id) else {
            return false;
        };
        let document = open.document.clone();
        let kept = (open.codes).own_store(User::Finder(finder), &document, most);
        self.piece_begun(window, finder, page);
        let handle = jobs.spawn(Job::new(move |stop| {
            let _flies = flies;
            let start = Instant::now();
            let cancel = Cancel::new();
            let flag = cancel.clone();
            stop.on_stop(move || flag.cancel());
            let region = Region {
                x: x0,
                y: y0,
                width: x1 - x0,
                height: y1 - y0,
            };
            // The page is read as the file draws it, whatever the window's tool: the file's filter
            // of images.
            let mut request = plates_request(page, ppi, region, (1, 4), &kept, how.clone(), cancel);
            request.spots = spots;
            let tiles = render.plates(&document, &request).map_err(drawing)?;
            let made = called(find.as_ref(), || {
                pass.take(&told, block, &pass_tiles(&tiles, told.raster))
            });
            Ok(Box::new(BlockDrawn {
                of: (id, finder),
                how,
                page,
                block,
                begun,
                stop: stop.clone(),
                made: made.map_err(JobError::Failed)?,
                log: took(start),
            }))
        }));
        let detail: Vec<(&'static str, Value)> = vec![
            ("pass", Value::Code("block")),
            ("page", page.into()),
            ("ppi", ppi.into()),
        ];
        let log = self.job_spawned(Some(window), "search", detail);
        self.with_view(window, |view| {
            view.search.in_flight = Some(finder);
            view.search.piece = super::search::Flight::Block;
        });
        self.running.push(Running {
            window,
            kind: Kind::Search,
            generation,
            trial: 0,
            handle,
            log,
        });
        true
    }

    /// A piece of a window's search has begun, of `page`: if it fails, that page ends. One of a
    /// page that is not in work now ends none.
    pub(super) fn piece_begun(&mut self, window: WindowId, finder: Finder, page: usize) {
        let works = self.in_work(window, finder) == Some(page);
        let view = self.views.get(&window).filter(|_| works);
        let piece = view.and_then(|view| {
            Some(PieceOf {
                of: (view.document?, finder),
                how: view.read_as(),
                page,
            })
        });
        match piece {
            Some(piece) => _ = self.passes.pieces.insert(window, piece),
            None => _ = self.passes.pieces.remove(&window),
        }
    }

    /// What a piece of a finder's search gave: a block of its pass is handed to the pass, while its
    /// page is held. An error, but a stop, ends the piece's own page, which the pass may have left
    /// for another meanwhile. Any other result is given back, but the error of a piece whose page was
    /// in no pass where one is in work now: it is no end of that pass.
    pub(crate) fn pass_taken(
        &mut self,
        window: WindowId,
        finder: Finder,
        result: JobResult,
    ) -> Result<JobResult, bool> {
        let piece = (self.passes.pieces.remove(&window)).filter(|piece| piece.of.1 == finder);
        let value = match result {
            Ok(value) => value,
            Err(error) => {
                if piece.is_none() && self.in_work(window, finder).is_none() {
                    return Ok(Err(error));
                }
                if matches!(error, JobError::Stopped) {
                    return Err(false);
                }
                let error = error.to_error();
                let of =
                    piece.and_then(|piece| self.page_run_mut(piece.of, &piece.how, piece.page));
                match of {
                    Some(of) => of.end = Some(End::Failed(error)),
                    None => tracing::warn!(finder = finder.0, %error, "a piece of no page failed"),
                }
                return Err(true);
            }
        };
        let drawn = match value.downcast::<BlockDrawn>() {
            Ok(drawn) => *drawn,
            Err(value) => return Ok(Ok(value)),
        };
        let (id, _) = drawn.of;
        let Some((find, pass)) = (self.find(finder)).and_then(|find| {
            let run = self.passes.runs.get(&drawn.of)?;
            Some((find, Arc::clone(&run.pass)))
        }) else {
            return Err(false);
        };
        let Some(of) = self.page_run_mut(drawn.of, &drawn.how, drawn.page) else {
            return Err(false);
        };
        // From the top no block is told out of its turn: neither one stopped once its page had gone
        // over to another window, nor one begun before the page let its tiles go.
        let stopped = drawn.stop.is_stopped();
        let before = !Arc::ptr_eq(&drawn.begun, &of.begun);
        if of.order == wire::BlockOrder::Top && (stopped || before) {
            return Err(false);
        }
        if let Some(block) = of.drawn.get_mut(drawn.block) {
            *block = true;
        }
        let told = of.told(id, &drawn.how, drawn.page, Vec::new());
        let taken = called(find.as_ref(), || {
            pass.taken(&told, drawn.block, drawn.made);
        });
        if let Err(error) = taken {
            of.end = Some(End::Failed(error));
        }
        Err(true)
    }

    /// Hands over what a reading of a pass made; a stopped one is asked for again by the next poll
    /// at rest, any other error ends its page.
    pub(super) fn apply_reading(&mut self, window: WindowId, result: JobResult) -> bool {
        let value = match result {
            Ok(value) => value,
            Err(JobError::Stopped) => return false,
            Err(error) => {
                let Some(reading) = self.passes.reading.take() else {
                    return false;
                };
                let of = self.page_run_mut(reading.of, &reading.how, reading.page);
                // Of a page let go meanwhile nothing is read.
                if let Some(of) = of.filter(|of| of.count() > 0) {
                    of.end = Some(End::Broken(error.to_error()));
                }
                return true;
            }
        };
        if self.passes.reading.is_none() {
            return false;
        }
        let Ok(read) = value.downcast::<Read>() else {
            return false;
        };
        let finder = read.of.1;
        let Some(find) = self.find(finder) else {
            return false;
        };
        let Some((run, of)) = (self.passes.runs.get(&read.of)).and_then(|run| {
            let of = run.of(&read.how)?.get(&read.page)?;
            (!matches!(of.end, Some(End::Broken(_)))).then_some((run, of))
        }) else {
            return false;
        };
        let reader = wire::Reader::Pass {
            key: run.key.clone(),
            pass: wire::Native::new(Arc::clone(&run.pass)),
        };
        let request = wire::Request::Found {
            window: window.0,
            finder: finder.0.to_string(),
            piece: wire::Piece {
                page: read.page,
                region: [0; 4],
                ppi: of.ppi,
                plates: Vec::new(),
                reader,
                red: false,
            },
            output: wire::Output::Native(read.made),
        };
        find.ask(self, request);
        true
    }

    /// The finder's run in a window let go, as its Stop does: its command `<finder>.stop`, where
    /// it has one.
    fn let_run_go(&self, window: WindowId, finder: Finder) {
        if let Some(find) = self.find(finder) {
            let request = wire::Request::Run {
                window: Some(window.0),
                command: format!("{}.stop", finder.0),
                settings: serde_json::json!({}),
            };
            find.ask(self, request);
        }
    }

    /// Stop Drawing ends a window's passes.
    pub(crate) fn halt_passes(&mut self, window: WindowId) {
        let finders: Vec<Finder> = self.finders.iter().map(|entry| entry.finder).collect();
        for finder in finders {
            let halted = self.halt_reading(window, finder);
            if halted || self.in_work(window, finder).is_some() {
                self.let_run_go(window, finder);
                self.end_pass(window, finder);
            }
        }
    }

    /// A Stop, the search's own or Stop Drawing, ends the reading of a finder's pass that a window
    /// runs, one that is not urgent, for good: its page is marked, and ends where it had not.
    /// Whether one ran, told to stop already or not.
    pub(crate) fn halt_reading(&mut self, window: WindowId, finder: Finder) -> bool {
        let mut running = self.running.iter();
        if !running.any(|job| job.window == window && job.kind == Kind::Codes) {
            return false;
        }
        let of = (self.passes.reading.as_ref())
            .filter(|of| of.window == window && of.of.1 == finder && !of.urgent)
            .map(|of| (of.of, of.how.clone(), of.page));
        let Some((of, how, page)) = of else {
            return false;
        };
        self.stop_jobs(window, Some(Kind::Codes));
        if let Some(of) = self.page_run_mut(of, &how, page) {
            of.halted = true;
            of.end.get_or_insert(End::Stopped);
        }
        true
    }

    /// Stops the reading of a finder's pass that a window runs, if `which` holds of it.
    fn stop_reading(&mut self, window: WindowId, finder: Finder, which: impl Fn(&Reading) -> bool) {
        let own = |of: &Reading| of.window == window && of.of.1 == finder && which(of);
        if self.passes.reading.as_ref().is_some_and(own) {
            self.stop_jobs(window, Some(Kind::Codes));
        }
    }

    /// The pass of a finder over a document is let go: its piece and its reading stop, whichever
    /// window they run in, and nothing they still give is taken.
    fn let_jobs_go(&mut self, (id, finder): (DocumentId, Finder)) {
        let shown = (self.views.iter()).filter(|(_, view)| view.document == Some(id));
        let windows: Vec<WindowId> = shown.map(|(window, _)| *window).collect();
        for window in windows {
            self.stop_finder(window, finder);
        }
        let reading = (self.passes.reading).take_if(|reading| reading.of == (id, finder));
        if let Some(reading) = reading {
            self.stop_jobs(reading.window, Some(Kind::Codes));
        }
    }

    /// Ends a finder's page in work in a window, by its own stop or by Stop Drawing: what is drawn
    /// is read still, and nothing more is drawn until it is asked for.
    fn end_pass(&mut self, window: WindowId, finder: Finder) {
        if let Some(page) = self.in_work(window, finder) {
            // A stop in a reading that is not urgent is a stop of the search: asked for again, the
            // page reads it.
            self.stop_reading(window, finder, |reading| !reading.urgent);
            self.begin_page(window, finder, page);
            let view = self.views.get(&window);
            let of = view.and_then(|view| Some((view.document?, view.read_as())));
            if let Some((id, how)) = of
                && let Some(of) = self.page_run_mut((id, finder), &how, page)
            {
                of.end = Some(End::Stopped);
            }
        }
        self.pass_done(window, finder);
    }

    /// The finder's extension goes off: the window's run and its store go and the reading stops;
    /// what was read stays.
    pub(super) fn pass_ended(&mut self, window: WindowId, finder: Finder) {
        let id = self.views.get(&window).and_then(|view| view.document);
        if self.has_pass(id, finder) {
            self.let_run_go(window, finder);
            self.stop_reading(window, finder, |_| true);
            self.pass_done(window, finder);
        }
        if let Some(id) = id {
            self.leave_store(id, User::Finder(finder));
        }
    }

    /// Whether a finder has a page in work.
    pub(super) fn passes_work(&self) -> bool {
        self.passes.runs.values().any(|run| run.work.is_some())
    }

    /// A window that searched or held a frame closed or shows another document: the store of the
    /// one it left goes, unless another window's search or frame draws through it; the pages of a
    /// document that closed are forgotten.
    pub(super) fn codes_left_behind(&mut self) {
        let views = &self.views;
        (self.passes.pieces).retain(|window, _| views.contains_key(window));
        let keys: Vec<(DocumentId, Finder)> = self.passes.runs.keys().copied().collect();
        for (id, finder) in keys {
            let views = &self.views;
            if let Some(run) = self.passes.runs.get_mut(&(id, finder))
                && self.documents.contains_key(&id)
            {
                (run.work).take_if(|work| {
                    views.get(&work.window).and_then(|view| view.document) != Some(id)
                });
            } else if let Some(mut run) = self.passes.runs.remove(&(id, finder))
                && let Some(find) = self.find(finder)
            {
                run.forget(id, find.as_ref());
            }
        }
        let ids: Vec<DocumentId> = self.documents.keys().copied().collect();
        for id in ids {
            let stores = self.documents.get(&id).map(|open| open.codes.finders());
            for finder in stores.unwrap_or_default() {
                self.frame_store_done(id, finder);
            }
        }
    }

    /// A finder leaves the finders' store with a frame's answer, unless its search or another frame
    /// draws through it.
    pub(crate) fn frame_store_done(&mut self, id: DocumentId, finder: Finder) {
        let run = self.passes.runs.get(&(id, finder));
        let works = run.is_some_and(|run| run.work.is_some());
        if !works && !self.frame_holds_store(id, finder) {
            self.leave_store(id, User::Finder(finder));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// the blocks of a page by the shape a pass asks for, each tile once,
    /// cut at the right and lower edge, at least a tile and at most 64 or a row of the page's tiles.
    #[test]
    fn a_page_is_cut_by_the_blocks_a_pass_asks_for() {
        // Pages of 7 by 5 tiles with a cut last column and row, of 80 by 4 and of 10 by 20.
        let cut = (1575, 1103);
        let wide = (80 * TILE_SIDE, 4 * TILE_SIDE);
        let tall = (10 * TILE_SIDE, 20 * TILE_SIDE);
        // Each block's tiles across and down, in their order.
        let most = (u32::MAX, u32::MAX);
        let rows = [
            (cut, (4, 4), vec![(4, 4), (3, 4), (4, 1), (3, 1)]),
            (cut, (0, 0), vec![(1, 1); 35]),
            (cut, most, vec![(7, 5)]),
            (wide, most, vec![(80, 1); 4]),
            (tall, (10, 20), vec![(10, 6), (10, 6), (10, 6), (10, 2)]),
        ];
        for (raster, asked, sizes) in rows {
            let blocks = blocks_of(raster, asked);
            let size = |[x0, y0, x1, y1]: &[u32; 4]| {
                ((x1 - x0).div_ceil(TILE_SIDE), (y1 - y0).div_ceil(TILE_SIDE))
            };
            assert_eq!(
                blocks.iter().map(size).collect::<Vec<_>>(),
                sizes,
                "{asked:?}"
            );
            let mut seen = BTreeSet::new();
            for &[x0, y0, x1, y1] in blocks.iter() {
                assert!(x1 <= raster.0 && y1 <= raster.1, "{asked:?}: inside");
                for y in (y0..y1).step_by(TILE_SIDE as usize) {
                    for x in (x0..x1).step_by(TILE_SIDE as usize) {
                        assert!(seen.insert((x, y)), "{asked:?}: each tile once");
                    }
                }
            }
            let page = raster.0.div_ceil(TILE_SIDE) * raster.1.div_ceil(TILE_SIDE);
            assert_eq!(seen.len(), page as usize, "{asked:?}: all of them");
        }
    }
}
