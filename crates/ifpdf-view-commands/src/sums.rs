//! The check of a whole page's total coverage at the measurement resolution,
//! for the marking of Total Ink Coverage by its own setting: the
//! page in blocks at the session's rest, a few engine calls at once, each block's sums kept and its
//! plates not. Until the page is whole the view's tiles mark; then its sums take their place at
//! once, at a rest, never while something moves.
//!

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use std::time::Instant;

use ifpdf_host::Cancel;
use ifpdf_view_drawing::{
    DrawError, Drawn, Region, TILE_SIDE,
    work::{Budget, last_grant, with_call_want},
};
use ifpdf_view_marks::ask::{PageCheck, PageState};
use ifpdf_view_marks::{COVERAGE, CoverageSettings};
use ifpdf_view_qc::{Marks, PageSums, Sums, block_sums, cell_for, sums_bytes};

use super::barcodes::{User, bound};
use super::meter::meter_inks;
use super::schedule::{census_spots, plates_request};
use super::timing::{CallLog, Value};
use super::{DocumentId, Kind, Pressure, Running, Session, WindowId, draw_error, guarded};
use crate::info::InfoState;
use crate::jobs::{Job, JobError, JobResult, Jobs};
use crate::view::{DrawState, Treatment};

/// A block's side in pixels: 8 tiles, the level ahead's.
const SIDE: u32 = crate::prepare::PREPARE_SIDE * TILE_SIDE;
/// The most a page's sums take in bytes: over it their cells grow.
const PAGE_BYTES: u64 = 64 << 20;
/// The most the sums of all pages take; the pages shown stay whatever they take.
const ALL_BYTES: u64 = 256 << 20;

/// What a page of sums is of: one of another key is another page. The names left
/// out and not those counted: a list that grows with an ordinary ink spoils nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Key {
    document: DocumentId,
    page: usize,
    how: Drawn,
    ppi: u32,
    /// The listed inks of the kind Technical.
    left_out: BTreeSet<String>,
}

/// A page checked or being checked.
struct Page {
    key: Key,
    raster: (u32, u32),
    side: u32,
    cell: u32,
    /// The blocks' sums, row by row; `None` until a block lands.
    blocks: Vec<Option<Arc<[u16]>>>,
    /// A block failed or the page is refused: nothing of it is asked again.
    failed: bool,
    whole: Option<PageSums>,
    /// Its sums mark: put so at a rest alone.
    used: bool,
}

impl Page {
    fn bytes(&self) -> u64 {
        match self.failed {
            true => 0,
            false => sums_bytes(self.raster, self.side, self.cell),
        }
    }

    /// The share of its blocks landed, in percent, 99 at most: the last percent is the picture's.
    fn percent(&self) -> u32 {
        let landed = self.blocks.iter().flatten().count();
        u32::try_from(landed * 100 / self.blocks.len().max(1)).map_or(99, |part| part.min(99))
    }

    /// Ends its check; its sums go.
    fn fail(&mut self) {
        self.failed = true;
        self.blocks = Vec::new();
        self.whole = None;
    }

    /// Takes a block's sums; the last one makes the page whole.
    fn land(&mut self, block: usize, sums: Arc<[u16]>) {
        let Some(place) = self.blocks.get_mut(block) else {
            return;
        };
        place.get_or_insert(sums);
        let blocks: Option<Vec<_>> = self.blocks.iter().cloned().collect();
        let Some(blocks) = blocks.filter(|_| self.whole.is_none()) else {
            return;
        };
        let of = (self.key.page, self.key.ppi);
        match Sums::new(of, self.raster, self.side, self.cell, blocks) {
            Some(sums) => self.whole = Some(PageSums(Arc::new(sums))),
            None => self.fail(),
        }
    }
}

/// A call in flight that was not let go.
struct Flight {
    /// Its job's generation.
    number: u64,
    window: WindowId,
    key: Key,
    block: usize,
}

/// The pages checked in the session, and the calls that check one.
pub(crate) struct Coverage {
    /// A block's side in pixels, whole tiles; the most bytes of a page's sums and of all pages'.
    side: u32,
    most: [u64; 2],
    /// The page longest unseen first.
    pages: Vec<Page>,
    /// The document through whose finders' store the calls draw: a whole page in the document's own
    /// would push out what the window draws from.
    store: Option<DocumentId>,
    flights: Vec<Flight>,
    number: u64,
}

impl Coverage {
    pub(crate) fn new() -> Coverage {
        Coverage {
            side: SIDE,
            most: [PAGE_BYTES, ALL_BYTES],
            pages: Vec::new(),
            store: None,
            flights: Vec::new(),
            number: 0,
        }
    }

    fn page(&self, key: &Key) -> Option<&Page> {
        self.pages.iter().find(|page| page.key == *key)
    }
}

/// What a call gives: a block's sums.
struct Checked {
    key: Key,
    block: usize,
    sums: Arc<[u16]>,
    log: CallLog,
}

/// What a call measured for the timing log.
pub(super) fn call_log(value: &(dyn std::any::Any + Send)) -> Option<CallLog> {
    let checked = value.downcast_ref::<Checked>()?;
    Some(checked.log.clone())
}

/// The sums a treatment's marking reads.
fn sums_of(treatment: Option<&Treatment>) -> Option<&PageSums> {
    match &treatment?.marking.as_ref()?.marks {
        Marks::Over(over) => over.sums.as_ref(),
        Marks::Weak(_) | Marks::Overlap(_) | Marks::Differ(_) => None,
    }
}

/// `treatment` with its marking by the view's tiles.
fn by_tiles(treatment: &Treatment) -> Treatment {
    let mut treatment = treatment.clone();
    if let Some(marking) = &mut treatment.marking
        && let Marks::Over(over) = &mut marking.marks
    {
        over.sums = None;
    }
    treatment
}

impl Session {
    /// Total Ink Coverage's own setting, kept in its entry: the marking at the measurement
    /// resolution.
    fn measured(&self) -> bool {
        let entry = self.start.extension_settings.get(COVERAGE);
        entry.is_some_and(|entry| CoverageSettings::read(entry).measured)
    }

    /// The key of the page a window shows, whatever its tool.
    fn check_key(&self, window: WindowId) -> Option<Key> {
        let view = self.views.get(&window)?;
        let left_out = meter_inks(view).into_iter().filter(|ink| !ink.counted);
        Some(Key {
            document: view.document?,
            page: view.page,
            how: view.measured_as(),
            ppi: self.meter_ppi(window),
            left_out: left_out.map(|ink| ink.name).collect(),
        })
    }

    /// Whether the check of a window's page is left to do: its tool Total Ink Coverage, on,
    /// with its setting on and no repeat; a page shown, not stopped nor refused, in a window
    /// whose document does not stand still; the file information read or failed, for before it the
    /// kinds are not known; blocks left and none failed.
    pub(crate) fn check_due(&self, window: WindowId) -> bool {
        let Some(view) = self.views.get(&window) else {
            return false;
        };
        if view.check != Some(COVERAGE)
            || view.repeats()
            || view.asks_nothing()
            || view.size.is_none()
            || matches!(view.state, DrawState::Stopped | DrawState::Refused(_))
            || !self.measured()
            || !self.extension_on(COVERAGE)
        {
            return false;
        }
        let info = view.document.and_then(|id| self.info.get(&id));
        if matches!(info, None | Some(InfoState::Reading)) {
            return false;
        }
        self.check_key(window).is_some_and(|key| {
            (self.coverage.page(&key)).is_none_or(|page| !page.failed && page.whole.is_none())
        })
    }

    /// Whether a call of the check, or of a comparison of two pages, flies that was not let go.
    pub(crate) fn check_flying(&self) -> bool {
        !self.coverage.flights.is_empty() || self.differences_flying()
    }

    /// Whether the work after the check waits for it, or for a comparison: one is due in a window or
    /// flies.
    pub(crate) fn check_waited(&self) -> bool {
        self.check_flying()
            || (self.windows.iter()).any(|window| self.check_due(*window))
            || self.differences_waited()
    }

    /// Whether the check goes before the comparison of the tab `tab`: one flies, or is due in a window
    /// not behind it.
    pub(super) fn check_before(&self, tab: WindowId) -> bool {
        !self.coverage.flights.is_empty()
            || (self.windows.iter()).any(|window| {
                self.check_due(*window) && self.front_place(*window) >= self.front_place(tab)
            })
    }

    /// Lets go and stops every call of the check: its block is asked again at the next rest.
    pub(crate) fn stop_check(&mut self) {
        for window in self.windows.clone() {
            self.stop_check_in(window);
        }
    }

    /// [`Session::stop_check`] for one window.
    pub(crate) fn stop_check_in(&mut self, window: WindowId) {
        let flights = self.coverage.flights.len();
        (self.coverage.flights).retain(|flight| flight.window != window);
        if self.coverage.flights.len() < flights {
            self.stop_jobs(window, Some(Kind::Coverage));
        }
    }

    /// What the check holds of documents no window shows goes.
    pub(crate) fn check_left_behind(&mut self) {
        let (documents, held) = (&self.documents, &mut self.coverage);
        held.flights
            .retain(|flight| documents.contains_key(&flight.key.document));
        let shown = |page: &mut Page| !documents.contains_key(&page.key.document);
        let pages: Vec<Page> = held.pages.extract_if(.., shown).collect();
        // Its store went with the document.
        held.store.take_if(|id| !documents.contains_key(id));
        self.drop_sums(pages);
    }

    /// Rising memory pressure: the calls and the pages not shown go; the finders' stores went.
    pub(crate) fn check_pressed(&mut self) {
        self.stop_check();
        let shown = self.checks_shown();
        let hidden = |page: &mut Page| !page.failed && !shown.contains(&page.key);
        let pages: Vec<Page> = self.coverage.pages.extract_if(.., hidden).collect();
        self.check_leaves_store();
        self.drop_sums(pages);
    }

    /// The bytes of the pages checked.
    pub(crate) fn check_bytes(&self) -> u64 {
        self.coverage.pages.iter().map(Page::bytes).sum()
    }

    /// Drops sums away from the interface's thread: they may be large.
    fn drop_sums(&self, pages: Vec<Page>) {
        if !pages.is_empty() {
            self.drop_and_reclaim(pages, true);
        }
    }

    /// The check draws through the finders' store no more.
    fn check_leaves_store(&mut self) {
        if let Some(id) = self.coverage.store.take() {
            self.leave_store(id, User::Check);
        }
    }

    /// The keys of the pages the windows show.
    fn checks_shown(&self) -> Vec<Key> {
        let windows = self.windows.iter();
        windows.filter_map(|w| self.check_key(*w)).collect()
    }

    /// What the picture depends on, before this poll's treatments are made: with the
    /// setting or the extension off all goes; else the pages are kept within their bound, the
    /// calls no window's page needs any more are let go, and at the session's rest every whole page
    /// is in use.
    pub(crate) fn settle_check(&mut self) {
        if !(self.measured() && self.extension_on(COVERAGE)) {
            self.stop_check();
            let pages = std::mem::take(&mut self.coverage.pages);
            self.check_leaves_store();
            self.drop_sums(pages);
            return;
        }
        let needed = |flight: &Flight| {
            self.check_due(flight.window)
                && self.check_key(flight.window) == Some(flight.key.clone())
        };
        if !self.coverage.flights.iter().all(needed) {
            self.stop_check();
        }
        let shown = self.checks_shown();
        let pages = &mut self.coverage.pages;
        // The pages shown are the last seen.
        pages.sort_by_key(|page| shown.contains(&page.key));
        let mut held: u64 = pages.iter().map(Page::bytes).sum();
        let mut gone = Vec::new();
        while held > self.coverage.most[1]
            && let Some(at) =
                (pages.iter()).position(|page| page.bytes() > 0 && !shown.contains(&page.key))
        {
            let page = pages.remove(at);
            held -= page.bytes();
            gone.push(page);
        }
        if self.search_rests() {
            for page in &mut self.coverage.pages {
                page.used = page.whole.is_some();
            }
        }
        if !self.check_waited() {
            self.check_leaves_store();
        }
        self.drop_sums(gone);
    }

    /// The sums the marking of a window's page reads: those of its page in use.
    /// `None`, the view's tiles mark: with none, as with the setting off, with a repeat, whose tiles are the field's,
    /// and after Stop Drawing where the drawing stopped had none, for a new marking would start it.
    pub(crate) fn page_sums(&self, window: WindowId) -> Option<PageSums> {
        let view = self.views.get(&window)?;
        if view.repeats() {
            return None;
        }
        let page = self.coverage.page(&self.check_key(window)?)?;
        let sums = page.whole.as_ref().filter(|_| page.used)?;
        let stopped = matches!(view.state, DrawState::Stopped);
        let stays = !stopped || sums_of(view.treatment.as_deref()) == Some(sums);
        stays.then(|| sums.clone())
    }

    /// When the loop wakes for the check: at the session's rest while one is due or a whole page is
    /// not in use, past already where that rest came since the last poll, at `polled`.
    pub(crate) fn check_wake(&self, polled: Instant) -> Option<Instant> {
        let rest = self.session_rest();
        if (self.coverage.pages.iter()).any(|page| page.whole.is_some() && !page.used) {
            return Some(rest.map_or(polled, |at| at.max(polled)));
        }
        rest.filter(|at| *at > polled && (self.windows.iter()).any(|w| self.check_due(*w)))
    }

    /// How far the check of a window's page is, by the picture shown: `None` with the setting off
    /// or no document. A picture that does not carry the marking asked is said of nothing, but where
    /// the two differ by the sums alone: the words do not blink between the two pictures.
    pub(crate) fn page_check(&self, window: WindowId) -> Option<PageCheck> {
        let view = self.views.get(&window)?;
        if !self.measured() || view.document.is_none() {
            return None;
        }
        let (asked, shown) = (view.treatment.as_deref(), view.shown_treatment.as_deref());
        let page = (self.check_key(window)).and_then(|key| self.coverage.page(&key));
        let checking = PageState::Checking {
            percent: page.map_or(0, Page::percent),
        };
        let state = if self.checked(window) {
            let stopped = matches!(view.state, DrawState::Stopped | DrawState::Refused(_));
            let left = page.is_none_or(|page| page.whole.is_none());
            if sums_of(shown).is_some() {
                PageState::Shown
            } else if view.repeats() {
                PageState::Repeat
            } else if stopped
                || page.is_some_and(|page| page.failed)
                || (left && self.pressure != Pressure::Normal)
            {
                PageState::Not
            } else {
                checking
            }
        } else if self.shows_visible(view)
            && asked.zip(shown).is_some_and(|(asked, shown)| {
                sums_of(Some(asked)) != sums_of(Some(shown)) && by_tiles(asked) == by_tiles(shown)
            })
        {
            checking
        } else {
            PageState::Wait
        };
        let ppi = self.meter_ppi(window);
        Some(PageCheck { ppi, state })
    }

    /// The window whose page is checked next: the front one's with a check due. One page at a
    /// time: while the calls of another fly, none.
    fn check_next(&self) -> Option<(WindowId, Key)> {
        let place = |of: &WindowId| self.front.iter().position(|front| front == of);
        let due = (self.windows.iter().copied()).filter(|window| self.check_due(*window));
        let window = due.max_by_key(place)?;
        if self.differences_before(window) {
            return None;
        }
        let key = self.check_key(window)?;
        let flies = |flight: &Flight| flight.key == key;
        (self.coverage.flights.iter().all(flies)).then_some((window, key))
    }

    /// Whether a call of the check may start now: all that a search waits for ([`Session::at_last`])
    /// but the check itself, of whose calls, the stopped ones that still run counted, the level
    /// ahead's number run at once; and no window waits for its level, nor has one that goes first
    /// and may start.
    fn check_may(&self) -> bool {
        let calls = (self.running.iter()).filter(|job| job.kind == Kind::Coverage);
        calls.count() < self.prepare_n()
            && self.at_last(|kind| kind != Kind::Coverage)
            && !self.level_comes()
    }

    /// Whether a window waits for its level, or has one that goes first and may start.
    pub(super) fn level_comes(&self) -> bool {
        let mut shown = (self.windows.iter()).filter(|window| !self.hidden(**window));
        shown.any(|window| {
            self.waiting(*window) || (self.level_first(*window) && self.prepare_ready(*window))
        })
    }

    /// Starts the calls of the check that may start, and nothing else.
    pub(crate) fn schedule_check(&mut self, jobs: &Jobs) {
        while let Some((window, key)) = self.check_next()
            && self.check_may()
            && self.start_check(window, key, jobs)
        {}
    }

    /// Starts the next block of a window's page, from the view's center outward, one engine call at
    /// the measurement resolution with the file's own filter of images; a page the engine refuses
    /// is failed. `false` where every block left is in flight.
    fn start_check(&mut self, window: WindowId, key: Key, jobs: &Jobs) -> bool {
        let n = self.prepare_n();
        let most = bound(self.search_store);
        let Some(open) = self.documents.get(&key.document) else {
            return false;
        };
        if self.coverage.page(&key).is_none() {
            let raster = guarded(|| self.render.raster(&open.document, key.page, key.ppi));
            let raster = raster.unwrap_or_default();
            let side = self.coverage.side;
            let blocks = raster.0.div_ceil(side) as usize * raster.1.div_ceil(side) as usize;
            self.coverage.pages.push(Page {
                key: key.clone(),
                raster,
                side,
                cell: cell_for(raster, side, self.coverage.most[0]),
                blocks: vec![None; blocks],
                failed: blocks == 0,
                whole: None,
                used: false,
            });
        }
        let Some(page) = self.coverage.page(&key) else {
            return false;
        };
        if page.failed {
            return true;
        }
        let (raster, side, cell) = (page.raster, page.side, page.cell);
        let center = match self.move_key(window) {
            Some((_, shown, _, _, visible, _)) if shown > 0 => {
                let per = f64::from(key.ppi) / f64::from(shown);
                (
                    (f64::from(visible.x) + f64::from(visible.width) / 2.0) * per,
                    (f64::from(visible.y) + f64::from(visible.height) / 2.0) * per,
                )
            }
            _ => (f64::from(raster.0) / 2.0, f64::from(raster.1) / 2.0),
        };
        let tiles = side / TILE_SIDE;
        let order = crate::prepare::plan(raster, tiles, center, &HashSet::new(), 0, u64::MAX);
        let across = raster.0.div_ceil(side) as usize;
        let next = order.blocks.iter().map(|block| block.at).find(|at| {
            let index = at.1 as usize * across + at.0 as usize;
            page.blocks.get(index).is_some_and(Option::is_none)
                && !(self.coverage.flights.iter()).any(|flight| flight.block == index)
        });
        let Some((column, row)) = next else {
            return false;
        };
        let block = row as usize * across + column as usize;
        let (x, y) = (column * side, row * side);
        let region = Region {
            x,
            y,
            width: side.min(raster.0 - x),
            height: side.min(raster.1 - y),
        };
        let document = open.document.clone();
        if self.coverage.store.is_some_and(|id| id != key.document) {
            self.check_leaves_store();
        }
        self.coverage.store = Some(key.document);
        let Some(open) = self.documents.get_mut(&key.document) else {
            return false;
        };
        let kept = (open.codes).own_store(User::Check, &document, most);
        let drawn = key.how.clone();
        let mut request = plates_request(
            key.page,
            key.ppi,
            region,
            (1, 4),
            &kept,
            drawn,
            Cancel::new(),
        );
        request.spots = census_spots(self.info.get(&key.document), key.page);
        let render = Arc::clone(&self.render);
        let want = Budget::process().threads().div_ceil(n);
        self.coverage.number += 1;
        let number = self.coverage.number;
        self.coverage.flights.push(Flight {
            number,
            window,
            key: key.clone(),
            block,
        });
        let detail = vec![
            ("page", key.page.into()),
            ("ppi", key.ppi.into()),
            ("block", Value::Ints(vec![column.into(), row.into()])),
        ];
        let handle = jobs.spawn(Job::new(move |stop| {
            // Held while the call runs: the store is not let go under it.
            let _kept = kept;
            let cancel = request.cancel.clone();
            stop.on_stop(move || cancel.cancel());
            let start = Instant::now();
            let tiles = with_call_want(want, || guarded(|| render.plates(&document, &request)));
            let engine = start.elapsed();
            let tiles = tiles.map_err(|error| match error {
                DrawError::Canceled => JobError::Stopped,
                error => JobError::Failed(draw_error(&error)),
            })?;
            let grant = last_grant();
            let sums = block_sums(&tiles, region, cell, &key.left_out);
            let log = CallLog {
                start: Some(start),
                end: Some(Instant::now()),
                engine: Some(engine),
                megapixels: f64::from(region.width) * f64::from(region.height) / 1e6,
                grant,
                ..CallLog::default()
            };
            Ok(Box::new(Checked {
                key,
                block,
                sums,
                log,
            }))
        }));
        let log = self.job_spawned(Some(window), "coverage", detail);
        self.running.push(Running {
            window,
            kind: Kind::Coverage,
            generation: number,
            trial: 0,
            handle,
            log,
        });
        true
    }

    /// Takes a call's result: its block's sums into its page, whether the call was let go or not; a
    /// failed one ends its page's check until the key changes. Whether the words may have changed.
    pub(super) fn apply_check(&mut self, number: u64, result: JobResult) -> bool {
        let flights = &mut self.coverage.flights;
        let at = flights.iter().position(|flight| flight.number == number);
        let flight = at.map(|at| flights.remove(at));
        let failed = match result.map(|value| value.downcast::<Checked>()) {
            Ok(Ok(checked)) => {
                let pages = &mut self.coverage.pages;
                let page = pages.iter_mut().find(|page| page.key == checked.key);
                let landed = page.filter(|page| !page.failed).map(|page| {
                    page.land(checked.block, checked.sums);
                });
                return landed.is_some();
            }
            Ok(Err(_)) => None,
            Err(JobError::Stopped) => return false,
            Err(error) => Some(error.to_error()),
        };
        let Some(Flight { key, .. }) = flight else {
            return false;
        };
        tracing::warn!(error = ?failed, page = key.page, "the check of the total ink coverage failed");
        if let Some(page) = self.coverage.pages.iter_mut().find(|page| page.key == key) {
            page.fail();
        }
        self.stop_check();
        true
    }

    /// The number, the cell and the bytes of each page held, the longest unseen first, and
    /// whether a store is: for the tests of this crate.
    #[cfg(test)]
    pub(crate) fn check_held(&self) -> (Vec<(usize, u32, u64)>, bool) {
        let pages = self.coverage.pages.iter();
        let pages = pages.map(|page| (page.key.page, page.cell, page.bytes()));
        (pages.collect(), self.coverage.store.is_some())
    }

    /// The cells of a window's page checked, block by block: for the tests of this crate.
    #[cfg(test)]
    pub(crate) fn check_cells(&self, window: WindowId) -> Vec<u16> {
        let page = (self.check_key(window)).and_then(|key| self.coverage.page(&key));
        let blocks = page
            .into_iter()
            .flat_map(|page| page.blocks.iter().flatten());
        blocks.flat_map(|cells| cells.iter().copied()).collect()
    }

    /// Small blocks and small bounds: for the tests of this crate.
    #[cfg(test)]
    pub(crate) fn set_check_blocks(&mut self, side: u32, most: [u64; 2]) {
        (self.coverage.side, self.coverage.most) = (side, most);
    }
}
