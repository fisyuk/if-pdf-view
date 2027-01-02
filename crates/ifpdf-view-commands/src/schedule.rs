//! The session's tiles, composites and images: one
//! plates job per window in flight under the picture generation; the held
//! tiles without a composite at the composite generation go to one composite job per window in
//! flight, split across the cores; the composites are copied into one image of the need's asked
//! region, which stays drawn until its replacement is complete. During a trial the composite
//! job composes the trial's bases, and an apply job draws the trial's color over them. With the
//! places a quality control tool finds marked, the marking is the
//! last step of both jobs; with the highlights printed, the
//! print is the composite job's first, and before it, with the inks shifted,
//! the shift. A shifted cell reads its neighbors: it is
//! shown at once in the part whose neighbors are held, and made again as they come ([`Parts`]).
//! Over them all, until a cell's own tile is drawn, lies its stand-in, made by a composite job
//! from finer tiles in memory.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ifpdf_host::Cancel;
use ifpdf_view_document::{Document, InkKind, PROCESS, Tilt};
use ifpdf_view_drawing::{
    AreaCell, AreaPlanes, Beneath, Composite, Covered, Cut, DrawError, Field, Finer, GAP,
    LineWeight, Look, OVERLAP, Offsets, OwnColor, Part, Plate, PlatesRequest, ROUGH_K, Region,
    Render, ShownInks, Substrate, TILE_SIDE, Tile, TileCache, TileKey, TrialLevels, ViewImage,
    WideColor, apply_levels, apply_trial, area_layer, area_planes, cells_area, center_out, cover,
    even_covered, fade_over, faults, fetch, finer, ground_ppi, in_memory, lines_over, lookup,
    mark_over, most_spots, moved, next_window, on_substrate, outline_over, part, picked_tints,
    print, printed, printed_cells, quick_first, render_around, render_awaiting, render_level,
    render_map, simulate, tile_cells, tile_region, trial_levels, trial_split,
    work::{Budget, Strips, with_call_want, with_strips},
};

use super::comment_pass::Over;
use super::geometry::{AreaWork, AreasLaid, Wire};
use super::timing::{CallLog, FullK, RingLog, Value};
use super::trial::{Fold, FoldAreas, FoldPlanes, GroundBase};
use super::{DocumentId, Kind, Running, Session, WindowId, draw_error, guarded, refuse};
use crate::Error;
use crate::around::{
    AROUND_DISK_SHARE, AROUND_KEPT_BYTES, Around, RestOrder, SharpCost, plan, sharp_first,
    sharp_seconds,
};
use crate::info::InfoState;
use crate::inks::{ListedInk, shade_of};
use crate::jobs::{Job, JobError, JobResult, Jobs, panic_message};
use crate::map::{MAP_KEPT_BYTES, MAP_PIN_BYTES, MAP_SIDE, map_plan, nearest_cells, nearest_first};
use crate::prepare::{Ended, PREPARE_DISK_SHARE, PREPARE_KEPT_BYTES, Prepare};
use crate::split::{CallMark, MarkBy, Pass};
use crate::substrate::ViewSubstrate;
use crate::view::{
    COMPOSITES_KEPT_BYTES, DrawState, GroundTiles, Held, Need, Partial, PictureOf, Printed,
    Standing, Swatch, Treatment, View, contains, ppi_of,
};

/// The most tiles a composite job takes while the view has a partial: the
/// next job chooses again by the need then current.
pub(super) const COMPOSITE_BATCH: usize = 32;

/// What a composite job composes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Purpose {
    /// The shown inks: the view's composites.
    Shown,
    /// A trial's base.
    Base,
    /// The base of a trial that leaves the ink tried no color: all the inks, this one uncolored.
    Own,
    /// The ground's tiles at the shown inks.
    Ground,
    /// Stand-ins made from finer tiles in memory, at the shown inks.
    Stand,
}

impl Purpose {
    /// A base of a trial: the move finishes it.
    fn keeps(self) -> bool {
        matches!(self, Purpose::Base | Purpose::Own)
    }

    /// Its code in the timing log.
    pub(crate) fn code(self) -> &'static str {
        match self {
            Purpose::Shown => "shown",
            Purpose::Base => "base",
            Purpose::Own => "own",
            Purpose::Ground => "ground",
            Purpose::Stand => "stand",
        }
    }
}

/// What the shown image holds.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum What {
    /// The composites at a composite generation.
    Shown(u64),
    /// A trial's picture: composite and trial generations, the ink tried.
    Trial(u64, u64, Tried),
}

/// What the ink tried has in the list of a trial's picture: with
/// a color it is folded over the trial's `bases`, without one it is in the sum of its `owns`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Tried {
    color: Option<WideColor>,
    opacity: u8,
}

/// The shown image's key: its need and what it holds.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ShownKey {
    pub page: usize,
    pub ppi: u32,
    /// The weight of the lines in it.
    pub weight: LineWeight,
    /// What the image stands on.
    pub field: Field,
    pub region: ifpdf_view_drawing::Region,
    pub k: u8,
    pub what: What,
    /// The inks it is in: [`View::ink_generation`].
    pub inks: u64,
    /// The angle the page stands at in it.
    pub tilt: Tilt,
}

impl ShownKey {
    /// Whether the image is of that page, ppi, weight of lines and angle.
    pub(crate) fn is_of(&self, of: PictureOf) -> bool {
        (self.page, self.ppi, self.weight, self.tilt) == of
    }
}

/// What a plates job gives: one engine call's tiles, and for a need's first job the tiles
/// found and the pass's remaining cells.
struct Fetched {
    tiles: Vec<Arc<Tile>>,
    quick: bool,
    /// A need's first job: its tiles start the held pass.
    first: bool,
    /// The first job's missing cells not in its call, center-out.
    remaining: Vec<(u32, u32)>,
    /// The call's cells and its `Render::plates` time; none when nothing was missing, or the tiles next
    /// to the file ended it.
    call: Option<(Vec<(u32, u32)>, Duration)>,
    /// The cells a later job has done with: its tiles' and its call's.
    done: Vec<(u32, u32)>,
    /// The strips the call went in.
    strips: Option<Strips>,
    took: Duration,
    /// The job's start: a call's time to View runs to the poll that takes its result.
    started: Instant,
    /// The call's pass, and whether it is a step of the pass's probe.
    pass: Pass,
    probe: bool,
    /// The pixels the call asked; the need's visible region and raster at its start.
    area: u64,
    visible: Region,
    raster: (u32, u32),
    /// A quick pass going screen first ends with its visible cells: their box.
    scope: Option<Region>,
    /// What the job measured.
    log: CallLog,
    /// A full call's page, ppi, layers and the k of its first tile.
    full: Option<FullK>,
    /// A need's first job: of the visible cells it lacked at its start (not held, not in
    /// memory at k 1), those whose k 1 tile came from the disk, and their count.
    around: Option<(usize, usize)>,
}

/// What a ground job gives.
struct GroundFetched {
    tiles: Vec<Arc<Tile>>,
    field: Field,
    log: CallLog,
}

/// What a ring job gives, stopped or not: its document,
/// its call (none when a stop ended the engine call), the growth of the document's kept store
/// over the call, read whatever its outcome, and whether a stop ended it.
struct AroundDone {
    document: DocumentId,
    call: ifpdf_view_drawing::AroundCall,
    grown: u64,
    stopped: bool,
    log: CallLog,
}

/// What a level call did: its block's cells, its call, its
/// growth of the kept store, whether a stop ended it and whether it ran at rest (the budget at
/// rest counts those only). A failed call is done too, its cells unwritten.
struct PrepareDone {
    document: DocumentId,
    cells: usize,
    call: ifpdf_view_drawing::AroundCall,
    grown: u64,
    stopped: bool,
    rest: bool,
    log: CallLog,
}

/// The pointer's place in the raster at the map's `ppi`, on the sheet's grid: the part
/// of the field its pixel reads; `None` with the pointer outside the area or the field.
fn map_toward(view: &View, field: &Field, ppi: u32) -> Option<(f64, f64)> {
    let (at, _) = view.pointer_at?;
    let per = f64::from(ppi) / 72.0 / view.scale();
    let [x, y] = view.origin();
    let [x, y] = [((at[0] - x) * per).floor(), ((at[1] - y) * per).floor()];
    let pixel = view.region_in(field, [[x, x + 1.0], [y, y + 1.0]])?;
    let part = field.parts(pixel, 0).into_iter().next()?;
    Some((f64::from(part.x) + 0.5, f64::from(part.y) + 0.5))
}

/// What a map job gives: its call, the kept store's growth over it, whether it was
/// stopped.
struct MapDone {
    document: DocumentId,
    call: ifpdf_view_drawing::MapCall,
    grown: u64,
    stopped: bool,
    log: CallLog,
}

/// What a composite job gives.
pub(super) struct Composed {
    purpose: Purpose,
    /// Each with whether it is whole and at its own tile's k: such a one alone is kept across
    /// needs.
    pub composites: Vec<(Composite, bool)>,
    /// What a base job gives in place of them: the words the apply goes on with.
    bases: Vec<Composite<u16>>,
    /// The first of a stand-in job's cells that it looked at.
    looked: usize,
    /// What a base job keeps of each tile for the apply.
    folds: Vec<(TileKey, Fold)>,
    /// The first refused query of a cell's outlines: that cell is made
    /// without them, and the window's message carries it.
    pub refused: Option<Error>,
    took: Duration,
    log: CallLog,
}

/// What an apply job gives: the image and its key.
struct Applied {
    image: ViewImage,
    key: ShownKey,
}

/// What a job's result measured for the timing log, and a full call's k.
pub(super) fn call_log(value: &(dyn std::any::Any + Send)) -> Option<(CallLog, Option<FullK>)> {
    if let Some(fetched) = value.downcast_ref::<Fetched>() {
        return Some((fetched.log.clone(), fetched.full.clone()));
    }
    if let Some(ground) = value.downcast_ref::<GroundFetched>() {
        return Some((ground.log.clone(), None));
    }
    if let Some(comments) = value.downcast_ref::<super::comment_pass::CommentsDone>() {
        return Some((comments.log.clone(), None));
    }
    if let Some(deeper) = value.downcast_ref::<super::deeper::DeeperDone>() {
        return Some((deeper.log.clone(), None));
    }
    if let Some(around) = value.downcast_ref::<AroundDone>() {
        return Some((around.log.clone(), None));
    }
    if let Some(map) = value.downcast_ref::<MapDone>() {
        return Some((map.log.clone(), None));
    }
    if let Some(level) = value.downcast_ref::<PrepareDone>() {
        return Some((level.log.clone(), None));
    }
    let differences = || super::differences::call_log(value);
    let pass = super::pass::call_log(value).or_else(|| super::sums::call_log(value));
    if let Some(log) = pass.or_else(differences) {
        return Some((log, None));
    }
    value
        .downcast_ref::<Composed>()
        .map(|composed| (composed.log.clone(), None))
}

/// Raises the picture generation, and with it the composite generation; the composites kept
/// across needs stay, and so do the tile pictures and the ground's
/// image, a bridged one too: they are right till better ones come, and may be all that lies under
/// a pan.
pub(crate) fn raise_picture(view: &mut View) {
    view.picture_generation += 1;
    raise_generation(view);
}

/// Raises the composite generation for new inks, and their own number: also the composites kept
/// across needs go, the tile pictures, which are of the old inks, and the stand-ins, to be made
/// again. The ground's image stays, in the old inks, until its new one is made: any picture goes
/// before paper; a bridged one that nothing will replace goes in `refresh_ground`.
pub(crate) fn raise_composite(view: &mut View) {
    raise_generation(view);
    view.ink_generation += 1;
    if let Some(partial) = &mut view.partial {
        partial.pictures.clear();
        partial.own.clear();
        partial.stands.clear();
        partial.looked.clear();
    }
    view.composites_kept.clear();
    view.deeper.new_inks();
}

/// Raises the composite generation: the composites, the ground's too, and a trial's bases are
/// dropped; a job in flight is dropped when it returns. No picture on the screen goes here, for
/// the inks may be the same: what new inks take away, [`raise_composite`] does.
fn raise_generation(view: &mut View) {
    view.stands = false;
    view.composite_generation += 1;
    view.composites.clear();
    view.ground.composites.clear();
    if let Some(trial) = &mut view.trial {
        trial.bases.clear();
        trial.folds.clear();
        trial.owns.clear();
        trial.own_folds.clear();
    }
}

/// Raises the composite generation for some cells of the same inks, whose comments came or went:
/// their composites, tile pictures and a trial's bases go, and the pictures of the deeper zoom. The
/// image on the screen stands under them until its next one is made.
pub(crate) fn raise_cells(view: &mut View, keys: &HashSet<TileKey>) {
    view.composite_generation += 1;
    // A cell goes at every k of its tile.
    let cell = |key: &TileKey| TileKey { k: 0, ..*key };
    let cells: HashSet<TileKey> = keys.iter().map(cell).collect();
    let stays = |key: &TileKey| !cells.contains(&cell(key));
    view.composites.retain(|key, _| stays(key));
    view.ground.composites.retain(|key, _| stays(key));
    view.composites_kept.retain_pinned(stays);
    if let Some(trial) = &mut view.trial {
        trial.bases.retain(|key, _| stays(key));
        trial.folds.retain(|key, _| stays(key));
        trial.owns.retain(|key, _| stays(key));
        trial.own_folds.retain(|key, _| stays(key));
    }
    if let Some(partial) = &mut view.partial {
        let need = &partial.need;
        let of = |key: &&TileKey| {
            (key.page, key.ppi, key.options) == (need.page, need.ppi, need.drawn.options())
        };
        for key in keys.iter().filter(of) {
            partial.pictures.remove(&(key.column, key.row));
        }
    }
    view.deeper.new_inks();
}

/// The CMYK equivalent of the file information (0–1) in the composite's units (32760 at 100 %).
/// The plates request of a page region: the one builder of the plates job and the meter job,
/// so every option matches; its `max_k` and the smoothing ceiling it is asked under.
///
pub(crate) fn plates_request(
    page: usize,
    ppi: u32,
    region: ifpdf_view_drawing::Region,
    (max_k, ceiling): (u8, u8),
    kept: &ifpdf_view_drawing::Kept,
    drawn: ifpdf_view_drawing::Drawn,
    cancel: Cancel,
) -> PlatesRequest {
    PlatesRequest {
        page,
        ppi,
        region,
        max_k,
        kept: Some(kept.clone()),
        cancel,
        drawn,
        spots: None,
        ceiling,
        rough: false,
    }
}

/// A page's spot ceiling from the session's census: its count once the census
/// is `Ready`, else `None`, the engine's own ceiling. It changes no output and enters no key.
pub(crate) fn census_spots(census: Option<&InfoState>, page: usize) -> Option<usize> {
    match census {
        Some(InfoState::Ready(info)) => info.spot_planes(page),
        Some(InfoState::Reading | InfoState::Failed(_)) | None => None,
    }
}

/// The plates a page may have at `ppi`: four and its spot colors where the census has them
/// (`spots`), at most the engine's; else the engine's most, for the page may draw inks the window
/// does not know.
pub(super) fn plates_at(spots: Option<usize>, ppi: u32) -> usize {
    let engine = most_spots(ppi);
    4 + spots.map_or(engine, |spots| spots.min(engine))
}

fn units(equivalent: [f64; 4]) -> [u16; 4] {
    equivalent.map(|v| (v.clamp(0.0, 1.0) * 32760.0).round() as u16)
}

impl Session {
    /// Starts a need's first job: its tile pictures start with the held ones it
    /// shares; its cells whose tile at the ppi's k is in memory and whose composite is kept are
    /// held and placed at once, and with all found the need completes here; the job
    /// looks up the other cells in memory and on disk and returns, the missing ones center-out
    /// left to the held pass's calls. Its quick k = 1 tiles come first when no tile of the
    /// ppi's k is in memory or on disk; else the tiles at that k stay and its other cells,
    /// those found at neither k, get a quick pass first, on every page.
    pub(super) fn start_plates(&mut self, window: WindowId, need: Need, jobs: &Jobs) {
        let rule = self.call_rule;
        if self.timing().on() {
            self.need_line(window, &need);
        }
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        let Some(open) = view.document.and_then(|id| self.documents.get(&id)) else {
            return;
        };
        if let Some(held) = &mut view.held
            && !held.need.same(&need)
            && !contains(held.need.region, need.visible)
        {
            // The view left the held need: its cells not yet asked are forgotten.
            held.remaining.clear();
        }
        let ceiling = view.ceiling();
        let mut request = plates_request(
            need.page,
            need.ppi,
            need.region,
            (need.max_k, ceiling),
            &open.kept,
            need.drawn.clone(),
            Cancel::new(),
        );
        request.rough = need.rough;
        let census = view.document.and_then(|id| self.info.get(&id));
        request.spots = census_spots(census, need.page);
        let marks = open.marks.clone();
        let (page, ppi, field) = (need.page, need.ppi, need.field);
        let raster = field.sheet;
        let (visible, region) = (need.visible, need.region);
        let (cells, screen) = (need.cells(), need.cells_of(visible));
        let document = view.picture_document(&open.document).clone();
        let render = Arc::clone(&self.render);
        let cache = self.cache.clone();
        view.flight_call = Arc::new(Mutex::new(None));
        seed_partial(view, &need);
        view.state = DrawState::Drawing;
        let found = hold_found(view, &cache, &document, &need, ceiling);
        if found.as_ref().is_none_or(|found| !found.is_empty()) {
            // Before the composites of these tiles; no job may come after them.
            self.refresh_inks(window);
        }
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        if found.is_none() {
            // Every cell found: the need is complete, its image made at this poll.
            view.in_flight = None;
            // No job follows to tell the full k: the tiles came with a quick pass, from
            // next to the file.
            let full = (view.held.as_ref())
                .and_then(|held| held.tiles.first())
                .map(|tile| (page, ppi, need.drawn, ceiling, tile.key.k));
            if let Some(full) = full {
                self.record_full_k(window, full);
            }
            return;
        }
        let found = found.unwrap_or_default();
        let detail = vec![
            (
                "pass",
                Value::Code(if need.quick(ceiling) { "quick" } else { "full" }),
            ),
            ("page", need.page.into()),
            ("ppi", need.ppi.into()),
            ("max_k", need.max_k.into()),
            ("cells", Value::Cells(cells.clone())),
        ];
        view.in_flight = Some(need);
        let generation = view.picture_generation;
        // A Piece Size redraw's filter: the first job's lookups take only its tiles.
        let fresh = view.fresh.clone();
        let handle = jobs.spawn(Job::new(move |stop| {
            let cancel = request.cancel.clone();
            stop.on_stop(move || cancel.cancel());
            let started = Instant::now();
            let reads = || cache.store().map_or(0, |store| store.reads());
            let read_before = reads();
            let failed = |error: DrawError| match error {
                DrawError::Canceled => JobError::Stopped,
                error => JobError::Failed(draw_error(&error)),
            };
            let render = render.as_ref();
            let mut request = request;
            // Those in sight first: a look-up may draw one for the colors of the inks.
            let cells = field.order(&cells, visible);
            // The visible cells lacking at the start: not held, not in memory at k 1.
            let (hash, options) = (document.hash(), request.drawn.options());
            let lacking: Vec<(u32, u32)> = (screen.iter().copied())
                .filter(|&(column, row)| {
                    let key = TileKey {
                        hash,
                        options,
                        page,
                        ppi,
                        k: 1,
                        column,
                        row,
                    };
                    !found.contains(&(column, row)) && !cache.contains(&key)
                })
                .collect();
            let (asked_quick, rough) = (request.quick(), request.rough);
            let quick =
                asked_quick && quick_first(&cache, &document, &request, &cells, fresh.as_ref());
            // A lookup at the full k finds its tiles at the ppi's k, the one the engine took:
            // the full k when no call follows.
            let mut full = None;
            let (tiles, missing, quick) = if quick {
                let (found, missing) =
                    lookup(&cache, render, &document, &request, &cells, fresh.as_ref())
                        .map_err(failed)?;
                (found, missing, true)
            } else {
                (request.max_k, request.rough) = (ceiling, false);
                let (found, missing) =
                    lookup(&cache, render, &document, &request, &cells, fresh.as_ref())
                        .map_err(failed)?;
                full = found
                    .first()
                    .map(|tile| (page, ppi, request.drawn.clone(), ceiling, tile.key.k));
                if asked_quick && !missing.is_empty() {
                    // A pan over drawn tiles: its new cells at k = 1 first, the ring's found;
                    // with Off only a rough need is quick.
                    (request.max_k, request.rough) = (1, rough);
                    let (quick, missing) = lookup(
                        &cache,
                        render,
                        &document,
                        &request,
                        &missing,
                        fresh.as_ref(),
                    )
                    .map_err(failed)?;
                    let mut tiles = found;
                    tiles.extend(quick);
                    (tiles, missing, true)
                } else {
                    (found, missing, false)
                }
            };
            let ones: HashSet<(u32, u32)> = tiles
                .iter()
                .filter(|tile| tile.key.k == 1)
                .map(|tile| (tile.key.column, tile.key.row))
                .collect();
            let served = lacking.iter().filter(|cell| ones.contains(cell)).count();
            let lookup = started.elapsed();
            let found_count = tiles.len();
            let disk = reads().saturating_sub(read_before);
            let missing_region = cells_region(&missing, raster);
            // The cells held first stay the interface's.
            let tiles: Vec<Arc<Tile>> = tiles
                .into_iter()
                .filter(|tile| !found.contains(&(tile.key.column, tile.key.row)))
                .collect();
            let mut remaining = field.order(&missing, visible);
            let kind = match (quick, rough) {
                (true, true) => ROUGH_K,
                (true, false) => 1,
                (false, _) => ceiling,
            };
            let pass = (page, kind, ppi);
            // A quick pass going screen first ends with its visible cells, a rough one
            // always: the exact pass draws the margin.
            let scope = (quick
                && (rough || marks.screen_first(rule, pass, region, visible, field.raster)))
            .then(|| {
                remaining.retain(|cell| screen.contains(cell));
                // The cells of a repeat may lie far apart: its box is the visible region.
                if field.repeats() {
                    Some(visible)
                } else {
                    cells_region(&screen, raster)
                }
            })
            .flatten();
            // What memory and the disk hold comes back before any engine call: the
            // calls follow as the held pass's.
            let log = CallLog {
                start: Some(started),
                end: Some(Instant::now()),
                lookup: Some(lookup),
                found: found_count,
                disk,
                around: Some(served),
                missing: Some(missing.len()),
                missing_area: Some(
                    missing_region.map_or(0, |r| u64::from(r.width) * u64::from(r.height)),
                ),
                ..CallLog::default()
            };
            Ok(Box::new(Fetched {
                tiles,
                quick,
                first: true,
                remaining,
                area: 0,
                call: None,
                done: Vec::new(),
                strips: None,
                took: started.elapsed(),
                started,
                pass,
                probe: false,
                visible,
                raster,
                scope,
                log,
                full,
                around: Some((served, lacking.len())),
            }))
        }));
        let log = self.job_spawned(Some(window), "plates", detail);
        self.running.push(Running {
            window,
            kind: Kind::Plates,
            generation,
            trial: 0,
            handle,
            log,
        });
    }

    /// Starts the held pass's next call: its remaining cells sorted center-out from
    /// the visible region now, the split rule's count of them. A full pass's call beside a level
    /// call of its window asks its share of the threads, any other all of them.
    ///
    /// The job of a pass above k 1 narrows the call to the window of its cells that the engine
    /// draws in one pass: the others stay the held pass's, and
    /// its next call follows. Such a window with no cell in sight is a margin strip, so that the
    /// screen never waits for it.
    pub(super) fn start_next(&mut self, window: WindowId, visible: Region, jobs: &Jobs) {
        let (rule, strips) = (self.call_rule, self.strips);
        let shared = (self.prepare_flying(Some(window)) > 0).then(|| self.prepare_beside().1);
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        let Some(open) = view.document.and_then(|id| self.documents.get(&id)) else {
            return;
        };
        let ceiling = view.ceiling();
        let Some(held) = &mut view.held else {
            return;
        };
        held.need.visible = visible;
        held.remaining = held.need.field.order(&held.remaining, visible);
        let need = &held.need;
        // A call asks the box round its cells, so it never crosses two parts of the sheet:
        // the part of the first cell is asked alone.
        let (region, seen) = call_part(need, held.remaining.first().copied());
        let missing: Vec<(u32, u32)> = (held.remaining.iter().copied())
            .filter(|&(column, row)| meets(tile_region(column, row, need.field.sheet), region))
            .collect();
        let whole = region == need.field.shown();
        let pass = need.pass();
        let next = open.marks.next(
            rule,
            pass,
            &missing,
            region,
            seen,
            need.field.sheet,
            whole,
            !held.calls.is_empty(),
        );
        let most = if open.marks.in_strips(pass) {
            strips
        } else {
            1
        };
        let (cells, probe, raster) = (next.cells, next.probe, need.field.sheet);
        let flight = Arc::new(Mutex::new(Some((cells.clone(), next.strip))));
        view.flight_call = Arc::clone(&flight);
        // The k the pass is drawn at, by the tiles it has: a page the engine draws at k 1 is not cut.
        let k = (held.tiles.iter().map(|tile| tile.key.k)).max();
        let k = k.unwrap_or(need.max_k).min(need.max_k);
        let in_sight = need.cells_of(visible);
        // A fresh set is drawn anew, whatever lies next to the file.
        let awaited = if view.fresh.is_some() {
            Vec::new()
        } else {
            held.remaining.clone()
        };
        let mut request = plates_request(
            need.page,
            need.ppi,
            need.region,
            (need.max_k, ceiling),
            &open.kept,
            need.drawn.clone(),
            Cancel::new(),
        );
        request.rough = need.rough;
        let census = view.document.and_then(|id| self.info.get(&id));
        request.spots = census_spots(census, need.page);
        let quick = held.quick;
        let detail = vec![
            ("pass", Value::Code(if quick { "quick" } else { "full" })),
            ("page", need.page.into()),
            ("ppi", need.ppi.into()),
            ("max_k", need.max_k.into()),
            ("cells", Value::Cells(cells.clone())),
        ];
        let (page, ppi, drawn) = (need.page, need.ppi, need.drawn.clone());
        let want = shared
            .filter(|_| !need.quick(ceiling))
            .unwrap_or(usize::MAX);
        let document = (view.tilted.as_ref()).unwrap_or(&open.document).clone();
        let render = Arc::clone(&self.render);
        let cache = self.cache.clone();
        let timed = self.timing.on();
        view.in_flight = Some(held.need.clone());
        view.state = DrawState::Drawing;
        let generation = view.picture_generation;
        let handle = jobs.spawn(Job::new(move |stop| {
            let cancel = request.cancel.clone();
            stop.on_stop(move || cancel.cancel());
            let started = Instant::now();
            let cells = if k >= 2 {
                let window = next_window(&cells, raster, |region| {
                    let asked = PlatesRequest {
                        region,
                        max_k: k,
                        ..request.clone()
                    };
                    render.one_pass(&document, &asked)
                });
                let strip = next.strip || !window.iter().any(|cell| in_sight.contains(cell));
                *flight.lock().unwrap_or_else(|e| e.into_inner()) = Some((window.clone(), strip));
                window
            } else {
                cells
            };
            // The kept store's counts for the log alone: none with the log off.
            let stats = || {
                request
                    .kept
                    .as_ref()
                    .filter(|_| timed)
                    .map(ifpdf_view_drawing::Kept::stats)
            };
            let before = stats();
            let call_start = Instant::now();
            let (answer, strips) = with_call_want(want, || {
                with_strips(most, || {
                    let render = render.as_ref();
                    render_awaiting(&cache, render, &document, &request, &cells, &awaited)
                })
            });
            let drew = answer.map_err(|error| match error {
                DrawError::Canceled => JobError::Stopped,
                error => JobError::Failed(draw_error(&error)),
            })?;
            let grant = ifpdf_view_drawing::work::last_grant();
            let (tiles, time) = (drew.tiles, drew.took);
            let strips = strips.filter(|_| drew.call.is_some());
            let mut done: Vec<(u32, u32)> = (tiles.iter())
                .map(|tile| (tile.key.column, tile.key.row))
                .collect();
            done.extend(drew.call.iter().flatten());
            // What the engine was asked, by a call the tiles ended too.
            let asked = (drew.call.clone())
                .or_else(|| drew.ended.then_some(cells))
                .unwrap_or_default();
            let region = cells_region(&asked, raster);
            let boxed = region
                .and_then(|region| tile_cells(region, raster).ok())
                .map_or(asked.len(), |boxed| boxed.len());
            let k = tiles.first().map(|tile| tile.key.k);
            let megapixels = tiles
                .iter()
                .take(tiles.len().saturating_sub(drew.came))
                .map(|tile| {
                    let k = f64::from(tile.key.k.max(1));
                    f64::from(tile.region.width) * f64::from(tile.region.height) * k * k / 1e6
                })
                .sum();
            let log = CallLog {
                start: Some(started),
                end: Some(Instant::now()),
                missing: Some(asked.len()),
                missing_area: region.map(|r| u64::from(r.width) * u64::from(r.height)),
                call_start: (!asked.is_empty()).then_some(call_start),
                engine: (!asked.is_empty()).then_some(time),
                k,
                region,
                kept: Some(tiles.len()),
                dropped: Some(boxed.saturating_sub(asked.len())),
                came: (drew.came > 0).then_some(drew.came),
                ended: drew.ended,
                record_k: drew.ks.map(|(_, record)| record),
                megapixels,
                store: before.zip(stats()),
                grant,
                strips: strips.map(|strips| strips.count),
                ..CallLog::default()
            };
            // Every full call, Off's k 1 ones included.
            let full = (!request.quick())
                .then_some(k)
                .flatten()
                .map(|k| (page, ppi, drawn, request.ceiling, k));
            Ok(Box::new(Fetched {
                tiles,
                quick,
                first: false,
                remaining: Vec::new(),
                area: cells_area(&asked, raster),
                call: drew.call.map(|cells| (cells, time)),
                done,
                strips,
                took: started.elapsed(),
                started,
                pass,
                probe,
                visible: seen,
                raster,
                scope: None,
                log,
                full,
                around: None,
            }))
        }));
        let log = self.job_spawned(Some(window), "plates", detail);
        self.running.push(Running {
            window,
            kind: Kind::Plates,
            generation,
            trial: 0,
            handle,
            log,
        });
    }

    /// Applies a finished plates job of the window's current picture generation: a first job's
    /// tiles start the held pass (the composites of tiles no longer held are let go); a later
    /// job's extend it while it is the held need. After the probe's second call the page's mark
    /// is set.
    pub(super) fn apply_plates(
        &mut self,
        window: WindowId,
        generation: u64,
        result: JobResult,
    ) -> bool {
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        if generation != view.picture_generation {
            return false;
        }
        let asked = view.in_flight.take();
        let fetched = match result {
            Ok(value) => match value.downcast::<Fetched>() {
                Ok(fetched) => *fetched,
                Err(_) => {
                    refuse(view, Error::new("job.panicked").arg("message", "not tiles"));
                    return true;
                }
            },
            Err(JobError::Stopped) => return false,
            Err(error) => {
                refuse(view, error.to_error());
                return true;
            }
        };
        if let Some(fresh) = &mut view.fresh {
            fresh.extend(fetched.tiles.iter().map(|tile| tile.key));
        }
        if let Some((served, lacking)) = fetched.around
            && let Some(pan) = &mut view.around.pan
            && (pan.0, pan.1) == (fetched.pass.0, fetched.pass.2)
        {
            pan.2 += served;
            pan.3 += lacking;
        }
        if fetched.call.is_some()
            && let Some(open) = view.document.and_then(|id| self.documents.get_mut(&id))
        {
            // Every call counts, under any call rule, also when its need was left;
            // its time runs from its job's start to this poll. A job that made
            // none (a lookup) teaches nothing.
            let call = (fetched.area, fetched.started.elapsed());
            let (visible, raster) = (fetched.visible, fetched.raster);
            let engine = fetched.call.as_ref().map(|(_, time)| *time);
            let strips = fetched.strips.zip(engine);
            open.marks
                .record(fetched.pass, call, strips, fetched.probe, visible, raster);
        }
        let Some(need) = asked else {
            return false;
        };
        let call = fetched
            .call
            .as_ref()
            .map(|(cells, time)| (cells.len(), *time));
        if fetched.first {
            // The tiles held first on the interface thread join the job's.
            let mut tiles = fetched.tiles;
            let mut under = None;
            if let Some(mut first) = view.held.take() {
                let of = &first.need;
                if first.lookup
                    && (of.page, of.ppi, of.region, &of.drawn, of.field)
                        == (need.page, need.ppi, need.region, &need.drawn, need.field)
                {
                    tiles.append(&mut first.tiles);
                }
                under = first.stays_under(&need);
            }
            view.plates_time = Some(fetched.took);
            let max_k = if fetched.quick { 1 } else { view.ceiling() };
            let rough = fetched.quick && need.rough;
            // The pass the job found: a need asked quick may be a full pass.
            if let Some(partial) = &mut view.partial
                && partial.need.same(&need)
            {
                (partial.need.max_k, partial.need.rough) = (max_k, rough);
            }
            view.held = Some(Held {
                need: Need {
                    max_k,
                    rough,
                    ..need
                },
                ceiling: view.ceiling(),
                tiles,
                quick: fetched.quick,
                remaining: fetched.remaining,
                calls: call.into_iter().collect(),
                scope: fetched.scope,
                lookup: false,
                since: Instant::now(),
                under,
            });
            keep_held(view);
        } else {
            let Some(held) = view.held.as_mut().filter(|held| held.need.same(&need)) else {
                // A call of a need left: its tiles wait in the cache.
                return false;
            };
            held.remaining.retain(|cell| !fetched.done.contains(cell));
            held.tiles.extend(fetched.tiles);
            held.calls.extend(call);
            if held.under.is_some() && held.complete() {
                keep_held(view);
            }
            view.plates_time = Some(view.plates_time.unwrap_or_default() + fetched.took);
        }
        if view
            .message
            .as_ref()
            .is_some_and(|m| m.code.starts_with("draw."))
        {
            view.message = None;
        }
        self.refresh_inks(window);
        true
    }

    /// Whether a window's ring may start its next call now but for the session's rest:
    /// the setting not Off, a disk store that takes the document's tiles, memory pressure `Normal`,
    /// no Piece Size redraw's filter, the document's ring budget and disk cap not spent; no call of
    /// the window in flight; the held need's pass complete with its image shown; the ring not done
    /// for the view's rest.
    pub(super) fn around_ready(&self, window: WindowId) -> bool {
        if self.around == Around::Off || self.pressure != super::Pressure::Normal {
            return false;
        }
        let Some(view) = self.views.get(&window) else {
            return false;
        };
        if view.fresh.is_some()
            || view.hidden
            || view.comes()
            || view.in_flight.is_some()
            || view.ground.in_flight.is_some()
            || view.around.in_flight
            || self.map_flying()
            || self.search_in_flight()
            || self.check_flying()
            || self.tool_reads()
            || matches!(view.state, DrawState::Stopped | DrawState::Refused(_))
            || self.level_first(window)
        {
            return false;
        }
        // The deeper zoom's call goes first, one in flight or one that may start now, and nothing
        // else of it is waited for.
        if self.deeper_goes(window) || self.comments_go(window) {
            return false;
        }
        let Some(open) = view.document.and_then(|id| self.documents.get(&id)) else {
            return false;
        };
        if open.around_grown >= AROUND_KEPT_BYTES || open.around_capped || !self.takes(open) {
            return false;
        }
        if !Self::whole_held(view) {
            return false;
        }
        let done = view.around.key.is_some()
            && view.around.key == self.move_key(window)
            && view.around.pieces.is_empty();
        // With a measuring tool the map goes first: the ring once it is done or
        // unable to run. A composite in flight holds the map back but waits for nothing,
        // so the ring takes no such gap.
        !done && !(self.measuring(window) && self.map_may(window, false))
    }

    /// Whether the held pass of what a view shows is complete and its image shown: what work at
    /// rest waits for.
    pub(super) fn whole_held(view: &View) -> bool {
        Self::held_now(view).is_some_and(|held| {
            let shown = (view.shown_key.as_ref())
                .is_some_and(|key| key.is_of(held.need.of()) && key.region == view.imaged(held));
            held.remaining.is_empty() && held.complete() && shown
        })
    }

    /// Whether the ring goes before the held need's sharp pass: it has a call in flight, or
    /// work at this rest once the session is at rest at `now` (`None`: as at rest), and the
    /// order setting (Auto by the sharp pass's estimate) puts it first. While another window
    /// moves, a window at its rest asks its sharp pass.
    pub(super) fn around_first(&self, window: WindowId, held: &Held, now: Option<Instant>) -> bool {
        let Some(view) = self.views.get(&window) else {
            return false;
        };
        let rests = now.is_none_or(|now| self.session_rest().is_none_or(|at| now >= at));
        if !(view.around.in_flight || (rests && self.around_ready(window))) {
            return false;
        }
        let estimate = (self.rest_order == RestOrder::Auto)
            .then(|| self.sharp_estimate(view, held))
            .flatten();
        !sharp_first(self.rest_order, estimate)
    }

    /// The held need's sharp pass's estimate in seconds, from the split rule's estimates of
    /// the document, over the need's cells not yet at the full k (after a pan the quick pass
    /// holds the cells found at the ppi's k at that k); none left, 0.
    pub(super) fn sharp_estimate(&self, view: &View, held: &Held) -> Option<f64> {
        let open = view.document.and_then(|id| self.documents.get(&id))?;
        let ceiling = view.ceiling();
        let need = &held.need;
        let octave = crate::split::octave(need.ppi);
        let estimates = open.marks.estimates();
        let at = |max_k: u8| {
            estimates
                .iter()
                .find(|e| (e.page, e.max_k, e.octave) == (need.page, max_k, octave))
                .map(|e| (e.fixed, e.cell))
        };
        // The cells and what is seen of a part; the calls made are counted once.
        let mut calls: Duration = held.calls.iter().map(|(_, took)| *took).sum();
        let full: HashSet<(u32, u32)> = (held.tiles.iter())
            .filter(|tile| held.own(&tile.key))
            .map(|tile| (tile.key.column, tile.key.row))
            .collect();
        let parts = need.field.parts(need.region, need.past);
        let seconds = parts.into_iter().map(|part| {
            let mut cells = tile_cells(part, need.field.sheet).ok()?;
            cells.retain(|cell| !full.contains(cell));
            let calls = std::mem::take(&mut calls);
            if cells.is_empty() {
                return Some(0.0);
            }
            let (_, visible) = call_part(need, cells.first().copied());
            sharp_seconds(&SharpCost {
                full: at(ceiling),
                quick: at(1).or_else(|| at(ROUGH_K)),
                calls,
                ceiling,
                cells: &cells,
                visible,
                raster: need.field.sheet,
            })
        });
        seconds.sum()
    }

    /// Starts a window's next ring call at the session's rest: plans the ring at a new
    /// rest (the pieces of [`plan`] from the visible region then, the pan since the last rest at
    /// its page and ppi), then spawns its first piece left. `false` when none starts, as while the
    /// view's own need is due at the same instant: the rest may have come since the poll asked it.
    pub(super) fn start_around(&mut self, window: WindowId, jobs: &Jobs) -> bool {
        let now = Instant::now();
        if !self.around_ready(window)
            || self.session_rest().is_some_and(|at| now < at)
            || !matches!(self.need_at(window, Some(now)), Ok(None))
        {
            return false;
        }
        let Some(key) = self.move_key(window) else {
            return false;
        };
        let around = self.around;
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        let Some((id, open)) = view
            .document
            .and_then(|id| Some((id, self.documents.get(&id)?)))
        else {
            return false;
        };
        let Some(need) = Self::held_now(view).map(|held| held.need.clone()) else {
            return false;
        };
        let raster = need.field.sheet;
        let (page, ppi, drawn, ceiling, visible, _) = key.clone();
        if view.around.key.as_ref() != Some(&key) {
            let pan = view
                .around
                .rested
                .filter(|(p, q, _)| (*p, *q) == (page, ppi))
                .map(|(_, _, last)| {
                    (
                        i64::from(visible.x) - i64::from(last.x),
                        i64::from(visible.y) - i64::from(last.y),
                    )
                });
            view.around.pieces = ring_pieces(&need, visible, around, pan);
            view.around.key = Some(key);
            view.around.rested = Some((page, ppi, visible));
            view.around.last = Some((0, Duration::ZERO));
        }
        if view.around.pieces.is_empty() {
            return false;
        }
        let cells = view.around.pieces.remove(0);
        let plates = Self::held_now(view)
            .and_then(|held| held.tiles.first())
            .map_or(4, |tile| tile.planes());
        let cap = self
            .cache
            .store()
            .map_or(0, |store| store.bound() / AROUND_DISK_SHARE);
        let room = cap.saturating_sub(open.around_bytes);
        let mut request = plates_request(
            page,
            ppi,
            Region {
                x: 0,
                y: 0,
                width: raster.0,
                height: raster.1,
            },
            (1, ceiling),
            &open.kept,
            drawn,
            Cancel::new(),
        );
        let census = view.document.and_then(|id| self.info.get(&id));
        request.spots = census_spots(census, page);
        let document = view.picture_document(&open.document).clone();
        let render = Arc::clone(&self.render);
        let cache = self.cache.clone();
        view.around.in_flight = true;
        view.state = DrawState::Drawing;
        let generation = view.around.generation;
        let count = cells.len();
        let handle = jobs.spawn(Job::new(move |stop| {
            let cancel = request.cancel.clone();
            stop.on_stop(move || cancel.cancel());
            let started = Instant::now();
            // The kept store's growth whatever the call's outcome: a stopped call's
            // growth counts as a finished one's.
            let held = || {
                request
                    .kept
                    .as_ref()
                    .map_or(0, ifpdf_view_drawing::Kept::store_held)
            };
            let before = held();
            let outcome = render_around(
                &cache,
                render.as_ref(),
                &document,
                &request,
                &cells,
                (plates, room),
            );
            let grown = held().saturating_sub(before);
            let (call, stopped) = match outcome {
                Ok(call) => (call, ifpdf_view_drawing::canceled(&request.cancel)),
                Err(DrawError::Canceled) => (ifpdf_view_drawing::AroundCall::default(), true),
                Err(error) => return Err(JobError::Failed(draw_error(&error))),
            };
            let log = CallLog {
                start: Some(started),
                end: Some(Instant::now()),
                grant: ifpdf_view_drawing::work::last_grant(),
                ring: Some(RingLog {
                    written: call.written,
                    unwritten: call.unwritten,
                    capped: call.capped,
                    bytes: call.bytes,
                    engine: (call.asked > 0 && !call.capped).then_some(call.engine),
                    write_wait: None,
                }),
                ..CallLog::default()
            };
            Ok(Box::new(AroundDone {
                document: id,
                call,
                grown,
                stopped,
                log,
            }))
        }));
        let detail = vec![
            ("pass", Value::Code("around")),
            ("page", page.into()),
            ("ppi", ppi.into()),
            ("max_k", 1_u8.into()),
            ("cells", count.into()),
        ];
        let log = self.job_spawned(Some(window), "around", detail);
        self.running.push(Running {
            window,
            kind: Kind::Around,
            generation,
            trial: 0,
            handle,
            log,
        });
        true
    }

    /// Applies a ring job: its kept growth and bytes on its document whatever its
    /// generation, stopped or not (its tiles stay queued, its growth stays kept); a finished job
    /// of the window's current ring generation, its calls and engine time on the view, a cap
    /// stop on the document. A failed call ends the ring for this rest. Nothing shown changes.
    pub(super) fn apply_around(
        &mut self,
        window: WindowId,
        generation: u64,
        result: JobResult,
    ) -> bool {
        let done = result.map(|value| value.downcast::<AroundDone>());
        if let Ok(Ok(done)) = &done
            && let Some(open) = self.documents.get_mut(&done.document)
        {
            open.around_grown = open.around_grown.saturating_add(done.grown);
            open.around_bytes = open.around_bytes.saturating_add(done.call.bytes);
        }
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        if generation != view.around.generation {
            return false;
        }
        view.around.in_flight = false;
        let done = match done {
            Ok(Ok(done)) if done.stopped => return false,
            Ok(Ok(done)) => done,
            Err(JobError::Stopped) => return false,
            _ => {
                view.around.pieces.clear();
                return false;
            }
        };
        let call = done.call;
        if call.asked > 0
            && !call.capped
            && let Some((calls, engine)) = &mut view.around.last
        {
            *calls += 1;
            *engine += call.engine;
        }
        if let Some(open) = self.documents.get_mut(&done.document) {
            open.around_capped |= call.capped;
        }
        false
    }

    /// Whether the disk takes the tiles of the document `open` now: there is a store, and another copy
    /// of the program does not have the folder they go to.
    pub(super) fn takes(&self, open: &super::Open) -> bool {
        self.cache.taking(&open.document.hash()).is_some()
    }

    /// Whether a window's level may run but for the order and the room: not `Off`, a disk
    /// store that takes the document's tiles, memory pressure `Normal`, a page shown upright
    /// (the tiles of a turned one stay in memory) and not stopped nor refused, no Piece Size redraw's filter, the document's disk share not reached,
    /// at rest its budget not spent.
    pub(super) fn prepare_may(&self, window: WindowId) -> bool {
        if self.prepare == Prepare::Off || self.pressure != super::Pressure::Normal {
            return false;
        }
        let Some(view) = self.views.get(&window) else {
            return false;
        };
        if view.fresh.is_some()
            || view.comes()
            || view.size.is_none()
            || view.tilt != Tilt::NONE
            || matches!(view.state, DrawState::Stopped | DrawState::Refused(_))
        {
            return false;
        }
        let Some(open) = view.document.and_then(|id| self.documents.get(&id)) else {
            return false;
        };
        !open.prepare_capped
            && self.takes(open)
            && (view.prepare.waits.is_some() || open.prepare_grown < PREPARE_KEPT_BYTES)
    }

    /// The device ppis of `L` and 2`L` of a view's page.
    pub(super) fn level_ppis(view: &View) -> Option<(u32, u32)> {
        let natural = view.scale_of(crate::view::Zoom::Natural(None))?;
        let fit = view.scale_of(crate::view::Zoom::Fit)?;
        Some(crate::prepare::levels(
            natural,
            fit,
            view.area().scale,
            view.lines,
        ))
    }

    /// `L` of another page of a view's document: by the fit of its own `size`.
    fn page_low(view: &View, size: [f64; 2]) -> Option<u32> {
        let natural = view.scale_of(crate::view::Zoom::Natural(None))?;
        let fit = view.fit_of(size)?;
        Some(crate::prepare::levels(natural, fit, view.area().scale, view.lines).0)
    }

    /// A window's next level not done, (page, ppi): the one in hand; else while it
    /// waits `L` of its page; at rest `L`, 2`L`, then `L` of the following pages and of the
    /// preceding ones, each page's own (`low_of`; a page with none is passed over).
    fn prepare_next(view: &View, low_of: impl Fn(usize) -> Option<u32>) -> Option<(usize, u32)> {
        if let Some((page, ppi, _)) = view.prepare.level {
            return Some((page, ppi));
        }
        let (low, high) = Self::level_ppis(view)?;
        let (page, rest) = (view.page, view.prepare.waits.is_none());
        let others = (page + 1..=view.pages).chain((1..page).rev());
        std::iter::once((page, low))
            .chain(rest.then_some((page, high)))
            .chain(
                others
                    .filter(|_| rest)
                    .filter_map(|p| Some((p, low_of(p)?))),
            )
            .find(|level| !view.prepare.done.contains(level))
    }

    /// Whether a window's level goes before its ring and the map: it waits, or its next
    /// level is `L` of its page with the view's ppi below it.
    pub(super) fn level_first(&self, window: WindowId) -> bool {
        if !self.prepare_may(window) {
            return false;
        }
        let Some(view) = self.views.get(&window) else {
            return false;
        };
        if view.prepare.waits.is_some() {
            return true;
        }
        // The other pages come after the shown page's `L`: none is needed to tell it is next.
        let (Some(next), Some((low, _))) =
            (Self::prepare_next(view, |_| None), Self::level_ppis(view))
        else {
            return false;
        };
        next == (view.page, low) && view.window_ppi() < low
    }

    /// The level calls in flight not stopped, of `window` or of the session.
    fn prepare_flying(&self, window: Option<WindowId>) -> usize {
        (self.running.iter())
            .filter(|job| job.kind == Kind::Prepare && job.log.stop.is_none())
            .filter(|job| window.is_none_or(|window| job.window == window))
            .count()
    }

    /// The views' own passes in flight not stopped, of any window.
    fn passes_flying(&self) -> usize {
        (self.running.iter())
            .filter(|job| job.kind == Kind::Plates && job.log.stop.is_none())
            .count()
    }

    /// Whether the full pass of a waiting window flies, the level's blocks going beside it:
    /// its first picture shown, and the need in flight of its page and not quick. After a resize
    /// the old picture stands while the new first one is drawn: that need is quick.
    fn full_flies(view: &View) -> bool {
        view.prepare.waits.is_some()
            && view.shown_quick
            && (view.in_flight.as_ref())
                .is_some_and(|need| need.page == view.page && !need.quick(view.ceiling()))
    }

    /// Whether a window's level may start a call now but for the session's rest:
    /// it may run; the view asks nothing and shows its pass complete at its ceiling, or while it
    /// waits its full pass flies; no deeper zoom goes first; no call of the total coverage's check
    /// flies; at rest no window waits, no tool's search is due or runs, and that check, the ring
    /// and the map are done unless the level goes first; fewer than `N` calls in flight, and with
    /// the views' own passes fewer than the pool less one worker and the level's memory hold.
    ///
    pub(super) fn prepare_ready(&self, window: WindowId) -> bool {
        if self.hidden(window) {
            return false;
        }
        if !self.prepare_may(window) || self.check_flying() {
            return false;
        }
        let Some(view) = self.views.get(&window) else {
            return false;
        };
        let whole = || {
            matches!(self.need(window), Ok(None))
                && Self::held_now(view).is_some_and(|held| !held.quick)
                && Self::whole_held(view)
        };
        if !(Self::full_flies(view) || whole())
            || self.deeper_goes(window)
            || self.comments_go(window)
        {
            return false;
        }
        if view.prepare.waits.is_none() {
            let waiting = |other: &WindowId| {
                (self.views.get(other))
                    .is_some_and(|view| view.prepare.waits.is_some() && !view.hidden)
                    && self.prepare_may(*other)
            };
            if self.windows.iter().any(waiting)
                || self.search_in_flight()
                || self.tool_reads()
                || self.windows.iter().any(|other| self.search_due(*other))
            {
                return false;
            }
            if !self.level_first(window)
                && (self.check_waited()
                    || view.around.in_flight
                    || self.around_ready(window)
                    || self.map_flying()
                    || self.walk_goes()
                    || self.map_ready(window))
            {
                return false;
            }
        }
        let blocks = self.prepare_flying(None);
        blocks < self.prepare_n() && blocks + self.passes_flying() < self.prepare_beside().0
    }

    /// Starts a window's level calls at the session's rest, up to `N` in the
    /// session: plans its next level where none is in hand, then spawns its blocks in order. A
    /// wait whose level can no longer run ends first. A waiting window's level is planned as soon
    /// as a picture of its page is shown, whatever holds its calls back (a rest, another window's
    /// calls): from then on its mark says why the page ignores the hand. `false` when none starts.
    pub(super) fn start_prepare(&mut self, window: WindowId, jobs: &Jobs) -> bool {
        // Here and not in `prepare_may`, by which the wait would end as done.
        if self.hidden(window) {
            return false;
        }
        let waits = (self.views.get(&window)).is_some_and(|view| view.prepare.waits.is_some());
        if waits && !self.prepare_may(window) {
            let capped = (self.views.get(&window))
                .and_then(|view| view.document)
                .and_then(|id| self.documents.get(&id))
                .is_some_and(|open| open.prepare_capped);
            self.end_wait(window, if capped { Ended::Capped } else { Ended::Done });
            return false;
        }
        let pictured = (self.views.get(&window)).is_some_and(|view| {
            view.prepare.planned == 0
                && (view.shown_key.as_ref()).is_some_and(|key| key.page == view.page)
        });
        if waits && pictured {
            self.prepare_plan(window);
        }
        let now = Instant::now();
        if self.session_rest().is_some_and(|at| now < at) {
            return false;
        }
        let mut started = false;
        while self.prepare_ready(window) && self.prepare_plan(window) {
            if !self.prepare_spawn(window, jobs) {
                break;
            }
            started = true;
        }
        started
    }

    /// Ends a window's level once its blocks are done and none is in flight: the level
    /// done, the document's level ended at the share, the wait over when it was the wait's.
    fn prepare_settle(&mut self, window: WindowId) {
        let flying = self.prepare_flying(Some(window));
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        let Some((page, ppi, _)) = view.prepare.level else {
            return;
        };
        if !view.prepare.blocks.is_empty() || flying > 0 {
            return;
        }
        let capped = view.prepare.capped;
        view.prepare.done.insert((page, ppi));
        view.prepare.level = None;
        view.prepare.capped = false;
        view.prepare.left = 0;
        let document = view.document;
        if capped && let Some(open) = document.and_then(|id| self.documents.get_mut(&id)) {
            open.prepare_capped = true;
        }
        self.end_wait(window, if capped { Ended::Capped } else { Ended::Done });
    }

    /// Puts a window's next level in hand where it has none: its blocks from the store's
    /// index of its cells at k 1, center-out from the page's center while it waits and on
    /// another page, from the view's center at rest, within the document's disk share. A level
    /// with no block is done at once and the next one planned. Whether a block waits to start.
    fn prepare_plan(&mut self, window: WindowId) -> bool {
        // As many levels as a window has, and one more: each turn ends one or returns.
        for _ in 0..=self.views.get(&window).map_or(0, |view| view.pages + 2) {
            let Some(view) = self.views.get(&window) else {
                return false;
            };
            if !view.prepare.blocks.is_empty() {
                return true;
            }
            if view.prepare.level.is_some() {
                if self.prepare_flying(Some(window)) > 0 {
                    return false;
                }
                self.prepare_settle(window);
                if !self.prepare_ready(window) {
                    return false;
                }
                continue;
            }
            let Some(open) = view.document.and_then(|id| self.documents.get(&id)) else {
                return false;
            };
            let low_of = |p: usize| {
                let size = guarded(|| self.render.size(&open.document, p)).ok()?;
                Self::page_low(view, size)
            };
            let (Some((page, ppi)), Some(store)) =
                (Self::prepare_next(view, low_of), self.cache.store())
            else {
                return false;
            };
            let Ok(raster) = guarded(|| self.render.raster(&open.document, page, ppi)) else {
                // A page the engine cannot size has no level: done. While the window waits it
                // was the wait's level, the only one offered: the wait ends.
                let waits = view.prepare.waits.is_some();
                if let Some(view) = self.views.get_mut(&window) {
                    view.prepare.done.insert((page, ppi));
                }
                if waits {
                    self.end_wait(window, Ended::Done);
                    return false;
                }
                continue;
            };
            let waits = view.prepare.waits.is_some();
            let center = match (page == view.page && !waits, self.move_key(window)) {
                (true, Some((_, shown, _, _, visible, _))) if shown > 0 => {
                    let per = f64::from(ppi) / f64::from(shown);
                    (
                        (f64::from(visible.x) + f64::from(visible.width) / 2.0) * per,
                        (f64::from(visible.y) + f64::from(visible.height) / 2.0) * per,
                    )
                }
                _ => (f64::from(raster.0) / 2.0, f64::from(raster.1) / 2.0),
            };
            let held = store.cells_k1(&ifpdf_view_drawing::StoredLevel {
                hash: open.document.hash(),
                options: view.drawn_whole().options(),
                page,
                ppi,
            });
            let plates = Self::held_now(view)
                .and_then(|held| held.tiles.first())
                .map_or(4, |tile| tile.planes());
            let side = u64::from(TILE_SIDE);
            let cell_bytes = side * side * u64::try_from(plates.max(1)).unwrap_or(1);
            let room = (store.bound() / PREPARE_DISK_SHARE).saturating_sub(open.prepare_bytes);
            let plan =
                crate::prepare::plan(raster, self.prepare_side, center, &held, cell_bytes, room);
            let cells: usize = plan.blocks.iter().map(|block| block.cells.len()).sum();
            let pictured = Self::held_now(view).map_or(0, |held| held.need.cells().len());
            let Some(view) = self.views.get_mut(&window) else {
                return false;
            };
            if waits {
                if view.prepare.planned == 0 {
                    (view.prepare.planned, view.prepare.pictured) = (cells, pictured);
                }
                view.prepare.left = cells;
            }
            view.prepare.level = Some((page, ppi, !waits));
            view.prepare.blocks = plan.blocks;
            view.prepare.capped = plan.capped;
        }
        false
    }

    /// Spawns a window's next block call: one `Render::plates` at `max_k` 1 over the
    /// block's cells not on disk at k 1 ([`render_level`]), its tiles to the disk store only,
    /// its engine call asking ⌈B / N⌉ threads, or its share beside the window's full pass.
    /// `false` when none starts.
    fn prepare_spawn(&mut self, window: WindowId, jobs: &Jobs) -> bool {
        let (n, shared) = (self.prepare_n(), self.prepare_beside().1);
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        let Some((page, ppi, _)) = view.prepare.level else {
            return false;
        };
        let Some((id, open)) = view
            .document
            .and_then(|id| Some((id, self.documents.get(&id)?)))
        else {
            return false;
        };
        if view.prepare.blocks.is_empty() {
            return false;
        }
        let block = view.prepare.blocks.remove(0);
        let rest = view.prepare.waits.is_none();
        let plates = Self::held_now(view)
            .and_then(|held| held.tiles.first())
            .map_or(4, |tile| tile.planes());
        let cap = (self.cache.store()).map_or(0, |store| store.bound() / PREPARE_DISK_SHARE);
        let room = cap.saturating_sub(open.prepare_bytes);
        let Ok(raster) = guarded(|| self.render.raster(&open.document, page, ppi)) else {
            return false;
        };
        let mut request = plates_request(
            page,
            ppi,
            Region {
                x: 0,
                y: 0,
                width: raster.0,
                height: raster.1,
            },
            (1, view.ceiling()),
            &open.kept,
            view.drawn_whole(),
            Cancel::new(),
        );
        let census = view.document.and_then(|id| self.info.get(&id));
        request.spots = census_spots(census, page);
        let document = open.document.clone();
        let render = Arc::clone(&self.render);
        let cache = self.cache.clone();
        let generation = view.prepare.generation;
        let want = if Self::full_flies(view) {
            shared
        } else {
            Budget::process().threads().div_ceil(n)
        };
        let cells = block.cells;
        let count = cells.len();
        let at = block.at;
        let handle = jobs.spawn(Job::new(move |stop| {
            let started = Instant::now();
            let cancel = request.cancel.clone();
            stop.on_stop(move || cancel.cancel());
            let held = || {
                request
                    .kept
                    .as_ref()
                    .map_or(0, ifpdf_view_drawing::Kept::store_held)
            };
            let before = held();
            let outcome = with_call_want(want, || {
                render_level(
                    &cache,
                    render.as_ref(),
                    &document,
                    &request,
                    &cells,
                    (plates, room),
                )
            });
            let grown = held().saturating_sub(before);
            let (call, stopped) = match outcome {
                Ok(call) => (call, ifpdf_view_drawing::canceled(&request.cancel)),
                Err(DrawError::Canceled) => (ifpdf_view_drawing::AroundCall::default(), true),
                Err(error) => {
                    // A failed block is done, its cells unwritten: the wait never hangs
                    // on it.
                    tracing::info!(%error, "a level call failed");
                    let call = ifpdf_view_drawing::AroundCall {
                        unwritten: count,
                        ..ifpdf_view_drawing::AroundCall::default()
                    };
                    (call, false)
                }
            };
            // As the ring's: the call's time in `ring`, none in `engine`, so that it stays
            // out of the action's calls.
            let log = CallLog {
                start: Some(started),
                end: Some(Instant::now()),
                grant: ifpdf_view_drawing::work::last_grant(),
                ring: Some(RingLog {
                    written: call.written,
                    unwritten: call.unwritten,
                    capped: call.capped,
                    bytes: call.bytes,
                    engine: (call.asked > 0 && !call.capped).then_some(call.engine),
                    write_wait: Some(call.write_wait),
                }),
                ..CallLog::default()
            };
            Ok(Box::new(PrepareDone {
                document: id,
                cells: count,
                call,
                grown,
                stopped,
                rest,
                log,
            }))
        }));
        let detail = vec![
            ("pass", Value::Code("prepare")),
            ("page", page.into()),
            ("ppi", ppi.into()),
            ("max_k", 1_u8.into()),
            ("cells", count.into()),
            ("block", Value::Ints(vec![at.0.into(), at.1.into()])),
        ];
        let log = self.job_spawned(Some(window), "prepare", detail);
        self.running.push(Running {
            window,
            kind: Kind::Prepare,
            generation,
            trial: 0,
            handle,
            log,
        });
        true
    }

    /// Applies a level job: its bytes, and at rest its kept growth, on its document
    /// whatever its generation; a job of the window's current level generation, its cells done
    /// (written or failed), a share stop ending the level's plan; the level settled once its
    /// last block is done, ending the wait at this poll. Nothing shown changes.
    pub(super) fn apply_prepare(
        &mut self,
        window: WindowId,
        generation: u64,
        result: JobResult,
    ) -> bool {
        let done = result.map(|value| value.downcast::<PrepareDone>());
        if let Ok(Ok(done)) = &done
            && let Some(open) = self.documents.get_mut(&done.document)
        {
            open.prepare_bytes = open.prepare_bytes.saturating_add(done.call.bytes);
            if done.rest {
                open.prepare_grown = open.prepare_grown.saturating_add(done.grown);
            }
        }
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        if generation != view.prepare.generation {
            return false;
        }
        match done {
            Ok(Ok(done)) if done.stopped => return false,
            Ok(Ok(done)) => {
                view.prepare.left = view.prepare.left.saturating_sub(done.cells);
                if done.call.capped {
                    view.prepare.blocks.clear();
                    view.prepare.capped = true;
                }
            }
            Err(JobError::Stopped) => return false,
            // A job that panicked or whose result is not a level's: its block is done.
            _ => {}
        }
        self.prepare_settle(window);
        false
    }

    /// Whether a map call is in flight in the session.
    pub(super) fn map_flying(&self) -> bool {
        self.views.values().any(|view| view.map.in_flight)
    }

    /// A window's map ppi: the lens's, `ppi_of(level · n)`; `None` where no `n` fits.
    fn map_ppi(&self, window: WindowId) -> Option<u32> {
        let times = self.deeper_times(window)?;
        let view = self.views.get(&window)?;
        Some(ppi_of(view.level() * f64::from(times), view.lines))
    }

    /// The pins' room left: a quarter of the cache's bound, the session's, at most
    /// [`MAP_PIN_BYTES`], less the pins of every window's map.
    fn pin_room(&self) -> u64 {
        (self.cache.bound() / 4)
            .min(MAP_PIN_BYTES)
            .saturating_sub(self.map_pinned)
    }

    /// Whether a window's own state lets its map go on: the setting on, memory
    /// pressure `Normal`, a lens's `n` that fits; nothing of the view in flight, not stopped or
    /// refused; its held pass complete, full and shown, looked at before its need; no
    /// need and nothing for its lens; the document's kept growth and the largest growth of one
    /// map call so far within the map's bound; not done at the view's key; room on disk or for a
    /// pin. With `composites` false a composite in flight is not counted.
    pub(super) fn map_own(&self, window: WindowId, composites: bool) -> bool {
        if !self.map || self.pressure != super::Pressure::Normal {
            return false;
        }
        let Some(view) = self.views.get(&window) else {
            return false;
        };
        if view.fresh.is_some()
            || view.hidden
            || view.comes()
            || view.in_flight.is_some()
            || (composites && view.composing.is_some())
            || view.ground.in_flight.is_some()
            || matches!(view.state, DrawState::Stopped | DrawState::Refused(_))
        {
            return false;
        }
        let full = Self::held_now(view).is_some_and(|held| !held.quick);
        if !full || !Self::whole_held(view) {
            return false;
        }
        if !matches!(self.need(window), Ok(None)) || self.deeper_goes(window) {
            return false;
        }
        let Some(open) = view.document.and_then(|id| self.documents.get(&id)) else {
            return false;
        };
        let Some(ppi) = self.map_ppi(window) else {
            return false;
        };
        if open.map_grown.saturating_add(open.map_grown_most) > MAP_KEPT_BYTES {
            return false;
        }
        let takes = self.takes(open);
        let planned = self.move_key(window).map(|key| (key, ppi, takes));
        if view.map.key.is_some() && view.map.key == planned && view.map.pieces.is_empty() {
            return false;
        }
        let disk = takes && !open.map_capped;
        disk || self.pin_room() >= u64::from(TILE_SIDE * TILE_SIDE)
    }

    /// Whether a window's map may start its next call now but for the session's rest:
    /// its own state lets it; no window with work of its own (an ask, a call or a composite in
    /// flight, an image still to be made, its lens's), no ring or map call in flight, no tool's
    /// search and no check of the total coverage due or in flight, no tool's reading, no walk for the
    /// warnings of colors ([`Session::walk_holds_map`]); with a measuring tool before the ring, else
    /// once the ring is done or unable to run; no window further in front whose map may go.
    pub(super) fn map_ready(&self, window: WindowId) -> bool {
        self.map_may(window, true)
    }

    /// [`Session::map_ready`], with `composites` false but for the composites in flight: what the
    /// ring waits for with a measuring tool.
    fn map_may(&self, window: WindowId, composites: bool) -> bool {
        if !self.map_own(window, composites) || self.level_first(window) || self.walk_holds_map() {
            return false;
        }
        let works = |other: &WindowId| {
            self.views.get(other).is_some_and(|view| {
                view.in_flight.is_some()
                    || (composites && view.composing.is_some())
                    || view.ground.in_flight.is_some()
                    || view.around.in_flight
                    || view.map.in_flight
            }) || !matches!(self.need(*other), Ok(None))
                || self.picture_comes(*other)
                || self.deeper_goes(*other)
                || self.comments_go(*other)
        };
        if self.search_in_flight()
            || self.check_waited()
            || self.tool_reads()
            || self.windows.iter().any(|other| self.search_due(*other))
            || self.windows.iter().any(works)
        {
            return false;
        }
        if !self.measuring(window) && self.around_ready(window) {
            return false;
        }
        let place = |of: &WindowId| self.front.iter().position(|front| front == of);
        let mine = place(&window);
        !(self.windows.iter()).any(|other| {
            *other != window && place(other) > mine && self.map_own(*other, composites)
        })
    }

    /// Starts the map's next call at the session's rest: plans it at a new key (the view's
    /// page, ppi, layers, ceiling and region read, and the map's ppi), releasing the pins out of
    /// the plan, else sorts the pieces left anew from the pointer; then spawns the first piece's
    /// call, its cells nearest the pointer first. `false` when none starts.
    pub(super) fn start_map(&mut self, window: WindowId, jobs: &Jobs) -> bool {
        let now = Instant::now();
        if !self.map_ready(window) || self.session_rest().is_some_and(|at| now < at) {
            return false;
        }
        let (Some(key), Some(ppi)) = (self.move_key(window), self.map_ppi(window)) else {
            return false;
        };
        let pin = self.pin_room();
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        let Some((id, open)) = view
            .document
            .and_then(|id| Some((id, self.documents.get(&id)?)))
        else {
            return false;
        };
        let page = view.page;
        let document = view.picture_document(&open.document);
        let Ok(sheet) = guarded(|| self.render.raster(document, page, ppi)) else {
            return false;
        };
        let field = view.field(sheet, ppi);
        let Some(visible) = view.reads(&field, ppi) else {
            return false;
        };
        let toward = map_toward(view, &field, ppi);
        let ceiling = view.ceiling();
        let mut request = plates_request(
            page,
            ppi,
            Region {
                x: 0,
                y: 0,
                width: sheet.0,
                height: sheet.1,
            },
            (ceiling, ceiling),
            &open.kept,
            view.drawn(),
            Cancel::new(),
        );
        let census = self.info.get(&id);
        request.spots = census_spots(census, page);
        let hash = open.document.hash();
        let options = request.drawn.options();
        let takes = self.cache.taking(&hash).is_some();
        let planned = Some((key, ppi, takes));
        let mut released = 0;
        if view.map.key != planned {
            let parts = field.parts(visible, view.past(&field, ppi));
            let pieces = map_plan(&parts, field.sheet, MAP_SIDE, toward);
            let cells: HashSet<(u32, u32)> = pieces.iter().flatten().copied().collect();
            // The pins of another document, layers, page, ppi or cell than the plan's are
            // released; another ceiling released them all at its move.
            view.map.pins.retain(|cell, tile| {
                let key = &tile.key;
                let keep = cells.contains(cell)
                    && (key.hash, key.options, key.page, key.ppi) == (hash, options, page, ppi);
                if !keep {
                    released += tile.bytes();
                }
                keep
            });
            view.map.pieces = pieces;
            view.map.key = planned;
        } else {
            nearest_first(&mut view.map.pieces, toward, visible, field.sheet);
        }
        self.map_pinned = self.map_pinned.saturating_sub(released);
        if view.map.pieces.is_empty() {
            return false;
        }
        let mut cells = view.map.pieces.remove(0);
        nearest_cells(&mut cells, toward, visible);
        let plates = Self::held_now(view)
            .and_then(|held| held.tiles.first())
            .map_or(4, |tile| tile.planes());
        let cap = self
            .cache
            .store()
            .map_or(0, |store| store.bound() / AROUND_DISK_SHARE);
        let room = if open.map_capped {
            0
        } else {
            cap.saturating_sub(open.map_bytes)
        };
        let document = view.picture_document(&open.document).clone();
        let render = Arc::clone(&self.render);
        let cache = self.cache.clone();
        // No state of the view's: the status line never hears of the map.
        view.map.in_flight = true;
        let generation = view.map.generation;
        let count = cells.len();
        let handle = jobs.spawn(Job::new(move |stop| {
            let cancel = request.cancel.clone();
            stop.on_stop(move || cancel.cancel());
            let started = Instant::now();
            // The kept store's growth whatever the call's outcome.
            let held = || {
                request
                    .kept
                    .as_ref()
                    .map_or(0, ifpdf_view_drawing::Kept::store_held)
            };
            let before = held();
            let outcome = render_map(
                &cache,
                render.as_ref(),
                &document,
                &request,
                &cells,
                (plates, pin, room),
            );
            let grown = held().saturating_sub(before);
            let (call, stopped) = match outcome {
                Ok(call) => (call, ifpdf_view_drawing::canceled(&request.cancel)),
                Err(DrawError::Canceled) => (ifpdf_view_drawing::MapCall::default(), true),
                Err(error) => return Err(JobError::Failed(draw_error(&error))),
            };
            let log = CallLog {
                start: Some(started),
                end: Some(Instant::now()),
                grant: ifpdf_view_drawing::work::last_grant(),
                ring: Some(RingLog {
                    written: call.written,
                    unwritten: call.unwritten,
                    capped: call.capped,
                    bytes: call.bytes,
                    engine: (call.asked > 0 && !call.capped).then_some(call.engine),
                    write_wait: None,
                }),
                ..CallLog::default()
            };
            Ok(Box::new(MapDone {
                document: id,
                call,
                grown,
                stopped,
                log,
            }))
        }));
        let detail = vec![
            ("pass", Value::Code("map")),
            ("page", page.into()),
            ("ppi", ppi.into()),
            ("max_k", ceiling.into()),
            ("cells", count.into()),
        ];
        let log = self.job_spawned(Some(window), "map", detail);
        self.running.push(Running {
            window,
            kind: Kind::Map,
            generation,
            trial: 0,
            handle,
            log,
        });
        true
    }

    /// Applies a map job: its disk bytes and kept growth on its document whatever
    /// its generation; a finished job of the window's current map generation, its tiles pinned,
    /// and a call that fit neither the pins nor the disk ends the plan and the disk share, the plan
    /// alone where no store took its tiles: one may later, and the plan is made anew. A
    /// failed call ends the plan. Nothing shown changes.
    pub(super) fn apply_map(
        &mut self,
        window: WindowId,
        generation: u64,
        result: JobResult,
    ) -> bool {
        let done = result.map(|value| value.downcast::<MapDone>());
        if let Ok(Ok(done)) = &done
            && let Some(open) = self.documents.get_mut(&done.document)
        {
            open.map_grown = open.map_grown.saturating_add(done.grown);
            open.map_grown_most = open.map_grown_most.max(done.grown);
            open.map_bytes = open.map_bytes.saturating_add(done.call.bytes);
        }
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        if generation != view.map.generation {
            return false;
        }
        view.map.in_flight = false;
        let done = match done {
            Ok(Ok(done)) if done.stopped => return false,
            Ok(Ok(done)) => done,
            Err(JobError::Stopped) => return false,
            _ => {
                view.map.pieces.clear();
                return false;
            }
        };
        let (mut added, mut dropped) = (0, 0);
        for tile in done.call.pinned {
            added += tile.bytes();
            if let Some(old) = view.map.pins.insert((tile.key.column, tile.key.row), tile) {
                dropped += old.bytes();
            }
        }
        self.map_pinned = self
            .map_pinned
            .saturating_add(added)
            .saturating_sub(dropped);
        if done.call.capped {
            view.map.pieces.clear();
            if !done.call.nowhere
                && let Some(open) = self.documents.get_mut(&done.document)
            {
                open.map_capped = true;
            }
        }
        false
    }

    /// Computes the ground's ppi cap of the window's page once per page.
    pub(super) fn ground_cap(&mut self, window: WindowId) {
        let Some(view) = self.views.get(&window) else {
            return;
        };
        let (page, frame) = (view.page, view.repetition());
        let known = (view.ground.cap.as_ref()).is_some_and(|of| (of.0, &of.1) == (page, &frame));
        if known || view.size.is_none() {
            return;
        }
        let Some(open) = view.document.and_then(|id| self.documents.get(&id)) else {
            return;
        };
        let document = view.picture_document(&open.document);
        let cap = guarded(|| ground_ppi(self.render.as_ref(), document, page, frame.as_ref())).ok();
        if let Some(view) = self.views.get_mut(&window) {
            view.ground.cap = Some((page, frame, cap));
        }
    }

    /// The ground's ppi when the window asks it now: the view shows part of its raster, no
    /// trial changes the inks, and no ground of its page, ppi and layers is held or in flight.
    pub(super) fn ground_due(&self, view: &View, field: &Field, visible: Region) -> Option<u32> {
        if !self.ground || !matches!(Self::want(view), What::Shown(_)) {
            return None;
        }
        if visible == field.whole() {
            return None;
        }
        let (page, frame) = (view.page, view.repetition());
        let cap = (view.ground.cap.as_ref())
            .filter(|of| (of.0, &of.1) == (page, &frame))?
            .2?;
        let ppi = cap.min(view.ppi());
        let wanted = (page, ppi, view.drawn_at(ppi), frame.clone());
        let held = view.ground.held.as_ref().is_some_and(|held| {
            (held.page, held.ppi, &held.drawn) == (page, ppi, &wanted.2)
                && held.field.repeats() == frame.is_some()
        });
        let asked = view.ground.in_flight.as_ref() == Some(&wanted);
        let refused = view.ground.refused.as_ref() == Some(&wanted);
        (!held && !asked && !refused).then_some(ppi)
    }

    /// Starts the ground's job: one plates request over the whole raster at `ppi`, k = 1.
    pub(super) fn start_ground(&mut self, window: WindowId, ppi: u32, jobs: &Jobs) {
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        let Some(open) = view.document.and_then(|id| self.documents.get(&id)) else {
            return;
        };
        let page = view.page;
        let drawn = view.drawn_at(ppi);
        let of = (page, ppi, drawn.clone(), view.repetition());
        let document = view.picture_document(&open.document);
        let Ok(raster) = guarded(|| self.render.raster(document, page, ppi)) else {
            view.ground.refused = Some(of);
            return;
        };
        // The cells the frame touches: one part of the sheet.
        let field = view.field(raster, ppi);
        let whole = field.shown();
        let mut request =
            plates_request(page, ppi, whole, (1, 4), &open.kept, drawn, Cancel::new());
        let census = view.document.and_then(|id| self.info.get(&id));
        request.spots = census_spots(census, page);
        let document = view.picture_document(&open.document).clone();
        let render = Arc::clone(&self.render);
        let cache = self.cache.clone();
        view.ground.in_flight = Some(of);
        view.state = DrawState::Drawing;
        let generation = view.ground.generation;
        let handle = jobs.spawn(Job::new(move |stop| {
            let cancel = request.cancel.clone();
            stop.on_stop(move || cancel.cancel());
            let started = Instant::now();
            let tiles =
                fetch(&cache, render.as_ref(), &document, &request).map_err(
                    |error| match error {
                        DrawError::Canceled => JobError::Stopped,
                        error => JobError::Failed(draw_error(&error)),
                    },
                )?;
            let log = CallLog {
                start: Some(started),
                end: Some(Instant::now()),
                kept: Some(tiles.len()),
                grant: ifpdf_view_drawing::work::last_grant(),
                ..CallLog::default()
            };
            Ok(Box::new(GroundFetched { tiles, field, log }))
        }));
        let detail = vec![
            ("pass", Value::Code("ground")),
            ("page", page.into()),
            ("ppi", ppi.into()),
            ("max_k", 1_u8.into()),
        ];
        let log = self.job_spawned(Some(window), "ground", detail);
        self.running.push(Running {
            window,
            kind: Kind::Ground,
            generation,
            trial: 0,
            handle,
            log,
        });
    }

    /// Applies a finished ground job of the window's current ground generation: its tiles are
    /// held until a new ppi's come; the old image stays until the new one is made. A refused
    /// ground is not asked again; the page is not refused for it.
    pub(super) fn apply_ground(
        &mut self,
        window: WindowId,
        generation: u64,
        result: JobResult,
    ) -> bool {
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        if generation != view.ground.generation {
            return false;
        }
        let Some((page, ppi, drawn, frame)) = view.ground.in_flight.take() else {
            return false;
        };
        let fetched = match result.map(|value| value.downcast::<GroundFetched>()) {
            Ok(Ok(fetched)) => *fetched,
            Err(JobError::Stopped) => return false,
            _ => {
                view.ground.refused = Some((page, ppi, drawn, frame));
                return false;
            }
        };
        if page != view.page || drawn != view.drawn_at(ppi) || frame != view.repetition() {
            return false;
        }
        view.ground.composites.clear();
        view.ground.made = None;
        view.ground.held = Some(GroundTiles {
            page,
            ppi,
            field: fetched.field,
            drawn,
            tiles: fetched.tiles,
        });
        true
    }

    /// The held tiles of the window's current page, ppi, layer choice and stage, if any.
    ///
    pub(super) fn held_now(view: &View) -> Option<&Held> {
        view.held.as_ref().filter(|held| {
            let need = &held.need;
            need.page == view.page
                && need.ppi == view.ppi()
                && need.drawn == view.picture_drawn()
                && need.field == view.field(need.field.sheet, need.ppi)
        })
    }

    /// The pass the window's image is of now: the held one once it is complete, till then the quick
    /// one under it, where there is one. [`Parts::of`] the held one has its cells.
    pub(super) fn shown_pass(view: &View) -> Option<&Held> {
        let held = Self::held_now(view)?;
        Some(if held.complete() {
            held
        } else {
            view.under(held).unwrap_or(held)
        })
    }

    /// The cells of the window's newest need to look at for a stand-in, center-out:
    /// those that meet its visible region, and its margin's. Those neither drawn nor held as their
    /// own, nor looked at; none where no finer tile was ever in memory, none before the page's inks
    /// are listed (an opening), and none where the window's tool needs samples or cuts a cell from
    /// several tiles.
    fn stand_cells(&self, view: &View, document: &Document) -> [Vec<(u32, u32)>; 2] {
        let none = [Vec::new(), Vec::new()];
        let Some(partial) = &view.partial else {
            return none;
        };
        let need = &partial.need;
        let shift = (view.treatment.as_deref()).and_then(|treatment| treatment.shift.as_ref());
        if (need.page, need.ppi, &need.drawn) != (view.page, view.ppi(), &view.picture_drawn())
            || !matches!(Self::want(view), What::Shown(_))
            || view.inks.every().is_empty()
            || view.fresh.is_some()
            || view.samples()
            || need.field.repeats()
            || shift.is_some_and(|shift| shift.offsets(need.ppi).is_some())
            || self.cache.finest(document, need.page, &view.drawn()) <= Some(need.ppi)
        {
            return none;
        }
        let own: HashSet<(u32, u32)> = (Self::held_now(view).into_iter())
            .flat_map(|held| held.tiles.iter().filter(|tile| held.own(&tile.key)))
            .map(|tile| (tile.key.column, tile.key.row))
            .collect();
        let mut cells = need.cells();
        cells.retain(|cell| {
            !(partial.own.contains(cell) || partial.looked.contains(cell) || own.contains(cell))
        });
        let raster = need.field.raster;
        let seen =
            |&(column, row): &(u32, u32)| meets(tile_region(column, row, raster), need.visible);
        let (seen, margin) = center_out(&cells, need.visible).into_iter().partition(seen);
        [seen, margin]
    }

    /// Starts the composite job the window's held tiles need, if none is in flight: during a
    /// trial its bases, those the wanted picture goes over first, and the shown ones where the
    /// trial shows them. The stand-ins of what is seen go after the own tiles and before the quick ones, for they are
    /// nearer the own ones; the margin's after both.
    pub(super) fn schedule_composites(&mut self, window: WindowId, jobs: &Jobs) -> bool {
        let Some(view) = self.views.get(&window) else {
            return false;
        };
        if view.composing.is_some()
            || view.asks_nothing()
            || matches!(view.state, DrawState::Stopped | DrawState::Refused(_))
        {
            return false;
        }
        if view.document.is_none() {
            return false;
        }
        // a window in a mode composes once its page's geometry is there.
        let Some(wire) = self.wire_of(window) else {
            return false;
        };
        let Some(view) = self.views.get(&window) else {
            return false;
        };
        let Some(open) = view.document.and_then(|id| self.documents.get(&id)) else {
            return false;
        };
        let shown = view.shown_inks();
        let held = Self::held_now(view);
        let parts = held.map(|held| Parts::of(view, held));
        // Composites follow the view: with a partial, only the held tiles meeting its
        // need's region (the window's latest), center-out from its visible region, a batch a
        // job; a need of another page, ppi or layers takes none of them.
        let latest = view.partial.as_ref().map(|partial| {
            held.is_some_and(|held| {
                let (held, asked) = (&held.need, &partial.need);
                (held.page, held.ppi, &held.drawn, held.field)
                    == (asked.page, asked.ppi, &asked.drawn, asked.field)
            })
            .then_some((partial.need.region, partial.need.visible))
        });
        let owed = |due: &dyn Fn(&Parts, &PictureCell) -> bool, own: bool| -> Vec<PictureCell> {
            let of = |parts: &Parts, key: &TileKey| {
                held.is_some_and(|held| held.own(key)) && !parts.low.contains(key)
            };
            let tiles = (parts.iter()).flat_map(|parts| {
                let cells = parts.cells.iter().filter(|cell| due(parts, cell));
                cells.filter(move |cell| !own || of(parts, &cell.key))
            });
            let Some(latest) = latest else {
                return tiles.cloned().collect();
            };
            let Some((region, visible)) = latest else {
                return Vec::new();
            };
            let mut by_cell: HashMap<(u32, u32), Vec<&PictureCell>> = HashMap::new();
            for tile in tiles.filter(|tile| meets(tile.region, region)) {
                by_cell
                    .entry((tile.key.column, tile.key.row))
                    .or_default()
                    .push(tile);
            }
            let cells: Vec<(u32, u32)> = by_cell.keys().copied().collect();
            center_out(&cells, visible)
                .into_iter()
                .take(COMPOSITE_BATCH)
                .flat_map(|cell| by_cell.remove(&cell).unwrap_or_default())
                .cloned()
                .collect()
        };
        let due = |parts: &Parts, cell: &PictureCell| parts.owed(cell, &view.composites);
        let shown_next = || -> Option<Wanted> {
            let [seen, margin] = self.stand_cells(view, view.picture_document(&open.document));
            let (tiles, stands) = if seen.is_empty() {
                (owed(&due, false), margin)
            } else {
                (owed(&due, true), seen)
            };
            let (purpose, asked) = if !tiles.is_empty() {
                (Purpose::Shown, Asked::Held(tiles))
            } else if !stands.is_empty() {
                (Purpose::Stand, Asked::Stand(stands))
            } else {
                return None;
            };
            Some((purpose, shown.clone(), shown.clone(), asked, Vec::new()))
        };
        let mut wanted: Option<Wanted> = if let Some(trial) = &view.trial
            && let Some((tried, shaded)) = view.tried_inks()
            && let Some((base, fold)) = trial_split(&tried, &trial.ink)
        {
            let bases = || {
                let due = |parts: &Parts, cell: &PictureCell| parts.owed(cell, &trial.bases);
                let tiles = Some(owed(&due, false)).filter(|tiles| !tiles.is_empty())?;
                let (base, fold) = (base.clone(), fold.clone());
                Some((Purpose::Base, tried.clone(), base, Asked::Held(tiles), fold))
            };
            let owns = || {
                let due = |parts: &Parts, cell: &PictureCell| parts.owed(cell, &trial.owns);
                let tiles = Some(owed(&due, false)).filter(|tiles| !tiles.is_empty())?;
                let mut own = tried.clone();
                for ink in own.inks.iter_mut().filter(|ink| ink.name == trial.ink) {
                    ink.color = None;
                }
                let tiles = Asked::Held(tiles);
                Some((Purpose::Own, own.clone(), own, tiles, Vec::new()))
            };
            // Both kinds are made for a kind or a number of an ink without a shade alone: one with
            // a shade has a color at every value.
            let both = trial.value.is_some() && !shaded;
            match Self::want(view) {
                What::Trial(_, _, Tried { color: None, .. }) if both => owns().or_else(bases),
                What::Trial(_, _, Tried { color: None, .. }) => bases().or_else(owns),
                What::Trial(..) => bases(),
                What::Shown(_) => bases().or_else(shown_next),
            }
            .or_else(|| both.then(owns).flatten())
        } else {
            shown_next()
        };
        // Then the ground's tiles, at the shown inks only.
        if wanted.is_none()
            && matches!(Self::want(view), What::Shown(_))
            && let Some(ground) = view
                .ground
                .held
                .as_ref()
                .filter(|ground| ground.page == view.page)
        {
            let mut tiles = picture_cells(&ground.tiles, &ground.field, ground.field.whole());
            tiles.retain(|cell| !view.ground.composites.contains_key(&cell.key));
            if !tiles.is_empty() {
                let inks = view.shown_inks();
                let tiles = Asked::Held(tiles);
                wanted = Some((Purpose::Ground, inks.clone(), inks, tiles, Vec::new()));
            }
        }
        let Some((purpose, covering, inks, asked, fold)) = wanted else {
            return false;
        };
        if self.waits_for_inks(window) {
            if let Some(view) = self.views.get_mut(&window) {
                view.held_back = true;
                view.state = DrawState::Drawing;
            }
            return false;
        }
        let (count, cells, moves, standing) = match asked {
            Asked::Held(tiles) => {
                let parts = match (&view.ground.held, purpose) {
                    (Some(ground), Purpose::Ground) => Some(Parts::of_ground(view, ground)),
                    _ => parts,
                };
                let Some(parts) = parts else { return false };
                let cells: Vec<(PictureCell, Part)> = (tiles.into_iter())
                    .filter_map(|cell| parts.part(&cell).map(|part| (cell, part)))
                    .collect();
                (cells.len(), Cells::Held(cells), parts.moves, None)
            }
            Asked::Stand(cells) => {
                let drawn = view.drawn();
                let standing = Standing {
                    of: (view.page, view.ppi(), drawn, view.ceiling()),
                    rough: !view.exact_only(),
                    cells,
                };
                let cells = Cells::Stand(self.cache.clone(), standing.clone());
                (standing.cells.len(), cells, None, Some(standing))
            }
        };
        let document = view.picture_document(&open.document).clone();
        let render = Arc::clone(&self.render);
        let ppi = match (purpose, held) {
            (Purpose::Ground, _) => view.ground.held.as_ref().map(|ground| ground.ppi),
            (Purpose::Stand, _) => None,
            (_, held) => held.map(|held| held.need.ppi),
        };
        // Of the ground by its own tiles, of a stand-in by the finer ones it is made of.
        let weight = match (purpose, held) {
            (Purpose::Ground, _) => view.ground.held.as_ref().map(|ground| &ground.drawn),
            (Purpose::Stand, _) => None,
            (_, held) => held.map(|held| &held.need.drawn),
        };
        let weight = weight.map_or_else(|| view.drawn().lines, |drawn| drawn.lines);
        let comments = Self::comments_over(view, ppi.unwrap_or_else(|| view.ppi()), false);
        let generation = view.composite_generation;
        let trial = if matches!(purpose, Purpose::Shown | Purpose::Ground | Purpose::Stand) {
            0
        } else {
            view.trial_generation
        };
        let detail = vec![
            ("purpose", Value::Code(purpose.code())),
            ("tiles", count.into()),
        ];
        let handle = jobs.spawn(composite_job(
            render,
            document,
            cells,
            moves,
            Shown {
                covering,
                composed: inks,
                fold,
                treatment: view.treatment.clone(),
                printing: view.printing(),
                areas: AreaWork::of(view),
                wire,
                comments,
                weight,
            },
            purpose,
            self.timing.on(),
        ));
        if let Some(view) = self.views.get_mut(&window) {
            view.composing = Some((generation, trial));
            view.standing = standing;
            view.state = DrawState::Drawing;
        }
        let log = self.job_spawned(Some(window), "composite", detail);
        self.running.push(Running {
            window,
            kind: Kind::Composite,
            generation,
            trial,
            handle,
            log,
        });
        true
    }

    /// Applies a finished composite job: kept when of the current composite generation (and,
    /// for a trial's, of the current trial generation), for the tiles still held. A job of
    /// stand-ins that fails stops nothing: the page is drawn without them.
    pub(super) fn apply_composite(
        &mut self,
        window: WindowId,
        generation: u64,
        trial_generation: u64,
        result: JobResult,
    ) -> bool {
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        if view.composing == Some((generation, trial_generation)) {
            view.composing = None;
        }
        if generation != view.composite_generation {
            return false;
        }
        let mut composed = match result {
            Ok(value) => match value.downcast::<Composed>() {
                Ok(composed) => *composed,
                Err(_) => {
                    refuse(
                        view,
                        Error::new("job.panicked").arg("message", "not composites"),
                    );
                    return true;
                }
            },
            Err(JobError::Stopped) => return false,
            Err(error) => {
                if let Some(standing) = view.standing.take() {
                    if let Some(partial) = stood(view, &standing) {
                        partial.looked.extend(standing.cells);
                    }
                    return false;
                }
                refuse(view, error.to_error());
                return true;
            }
        };
        view.composed_time += composed.took;
        // a cell's outlines refused are told, never a white page alone.
        if let Some(error) = composed.refused.take() {
            view.message = Some(error);
        }
        if composed.purpose == Purpose::Stand {
            return self.apply_stands(window, composed);
        }
        let held: HashSet<TileKey> = if composed.purpose == Purpose::Ground {
            (view.ground.held.iter())
                .flat_map(|of| picture_cells(&of.tiles, &of.field, of.field.whole()))
                .map(|cell| cell.key)
                .collect()
        } else {
            held_keys(view)
        };
        let map = match composed.purpose {
            Purpose::Stand => return false,
            Purpose::Ground => &mut view.ground.composites,
            Purpose::Shown => {
                view.composite_time = Some(composed.took);
                &mut view.composites
            }
            Purpose::Base | Purpose::Own => {
                if trial_generation != view.trial_generation {
                    return false;
                }
                let Some(trial) = &mut view.trial else {
                    return false;
                };
                if composed.purpose == Purpose::Base {
                    trial.base_time = Some(composed.took);
                }
                let (map, folds) = if composed.purpose == Purpose::Base {
                    (&mut trial.bases, &mut trial.folds)
                } else {
                    (&mut trial.owns, &mut trial.own_folds)
                };
                let kept = composed.folds.into_iter();
                folds.extend(
                    kept.filter(|(key, _)| held.contains(key))
                        .map(|(key, fold)| (key, Arc::new(fold))),
                );
                let bases = composed.bases.into_iter();
                map.extend(
                    bases
                        .filter(|base| held.contains(&base.key))
                        .map(|base| (base.key, Arc::new(base))),
                );
                return true;
            }
        };
        let shown = composed.purpose == Purpose::Shown;
        let mut made = Vec::new();
        for (composite, whole) in composed.composites {
            let composite = Arc::new(composite);
            if held.contains(&composite.key) {
                map.insert(composite.key, Arc::clone(&composite));
            }
            if shown && whole && composite.k != ROUGH_K {
                made.push(composite);
            }
        }
        // Every composite at the shown inks is kept across needs, the held need's pinned: of
        // a shifted one only the whole, for what is taken back stands for the whole cell; none of a
        // rough tile, for what is taken back is a full pass's.
        for composite in made {
            let pinned = &view.composites;
            view.composites_kept.insert(
                composite,
                |key| pinned.contains_key(key),
                COMPOSITES_KEPT_BYTES,
            );
        }
        true
    }

    /// Places a job's stand-ins where the window's newest need is still of their page,
    /// ppi and layers and has their cells, not yet drawn by their own tiles: a new need may have
    /// come at the same composite generation.
    fn apply_stands(&mut self, window: WindowId, composed: Composed) -> bool {
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        let Some(standing) = view.standing.take() else {
            return false;
        };
        let Some(partial) = stood(view, &standing) else {
            return false;
        };
        let looked = standing.cells.iter().take(composed.looked);
        partial.looked.extend(looked.copied());
        let (mut made, mut bytes) = (0, 0);
        for (composite, _) in composed.composites {
            let (cell, region) = ((composite.key.column, composite.key.row), composite.region);
            if partial.own.contains(&cell) || !meets(region, partial.need.region) {
                continue;
            }
            let picture = ViewImage::of_finer(partial.need.field, &composite);
            let picture = picture.at(partial.need.drawn.tilt);
            partial.stands.insert(cell, Arc::new(picture));
            made += 1;
            bytes += u64::from(region.width) * u64::from(region.height) * 4;
        }
        if made > 0 {
            self.stages.placed += made;
            self.stages.placed_bytes += bytes;
            if self.timing().on() {
                self.placed_line(window, made, made, 0);
            }
        }
        true
    }

    /// What the window's image should hold now: the shown composites, or during a trial whose list
    /// of inks is another than the page's the trial's picture.
    pub(super) fn want(view: &View) -> What {
        let shown = What::Shown(view.composite_generation);
        let Some(trial) = &view.trial else {
            return shown;
        };
        if trial.color.is_none() && trial.value.is_none() {
            return shown;
        }
        let Some((tried, _)) = view.tried_inks() else {
            return shown;
        };
        if trial_split(&tried, &trial.ink).is_none() || tried == view.shown_inks() {
            return shown;
        }
        let ink = tried.inks.iter().find(|ink| ink.name == trial.ink);
        ink.map_or(shown, |ink| {
            let tried = Tried {
                color: ink.color,
                opacity: ink.opacity,
            };
            What::Trial(view.composite_generation, view.trial_generation, tried)
        })
    }

    /// The image the held tiles have still to give the window, every cell's tile there: none for
    /// one shown already.
    pub(super) fn image_due(view: &View) -> Option<ShownKey> {
        let held = Self::shown_pass(view)?;
        let key = ShownKey {
            page: held.need.page,
            ppi: held.need.ppi,
            weight: held.need.drawn.lines,
            field: held.need.field,
            region: view.imaged(held),
            k: held.k(),
            what: Self::want(view),
            inks: view.ink_generation,
            tilt: held.need.drawn.tilt,
        };
        // No image, and no apply job, for a need the view left: their shared cells
        // come as the new need's tile pictures.
        let left = view
            .reads(&held.need.field, held.need.ppi)
            .is_some_and(|reads| !contains(held.need.region, reads));
        (!left && view.shown_key.as_ref() != Some(&key) && held.complete()).then_some(key)
    }

    /// Whether a picture of the window's view is on its way:
    /// its tiles are there, its image not shown, and nothing holds it. Not by the
    /// job in flight: a zoomed view's picture takes several.
    pub(super) fn picture_comes(&self, window: WindowId) -> bool {
        self.views.get(&window).is_some_and(|view| {
            !view.asks_nothing()
                && !matches!(view.state, DrawState::Stopped | DrawState::Refused(_))
                && Self::image_due(view).is_some()
        })
    }

    /// Makes the window's pictures what they should hold: the ground's image once
    /// its composites are in; a tile picture per new composite of the partial's cells; and,
    /// when every cell of the held need has its tile and composite, the image of the need,
    /// the composites copied into one image here (a trial's color by an apply job). The partial
    /// of that need is then dropped for a need over its whole raster; a
    /// quick pass's, or a need's smaller than its raster, stays drawn over the image.
    pub(super) fn refresh_image(&mut self, window: WindowId, jobs: &Jobs) -> bool {
        let mut changed = self.refresh_ground(window);
        let Some(view) = self.views.get(&window) else {
            return changed;
        };
        let Some(held) = Self::shown_pass(view) else {
            return changed;
        };
        let due = Self::image_due(view);
        let map = match Self::want(view) {
            What::Shown(_) => &view.composites,
            What::Trial(_, _, tried) => {
                let Some(key) = due else {
                    return changed;
                };
                return self.start_apply(window, key, tried, jobs) || changed;
            }
        };
        if let Some(key) = due
            && let Some(parts) = Self::held_now(view).map(|held| Parts::of(view, held))
            && parts.done(map)
        {
            let image_start = Instant::now();
            let image = ViewImage::new(key.page, key.ppi, held.need.field, key.region);
            let mut image = image.at(key.tilt);
            for composite in parts.shown().filter_map(|cell| map.get(&cell.key)) {
                image.place(composite);
            }
            let quick = held.quick;
            let need = held.need.clone();
            let Some(view) = self.views.get_mut(&window) else {
                return changed;
            };
            if let Some(partial) = view.partial.as_mut().filter(|p| p.need.same(&need)) {
                // A quick pass's pictures stay to seed its full pass, and a need's smaller
                // than its raster stay drawn over its image: the same pictures, so the
                // window cuts and uploads none of them again and the next need is seeded with
                // them. A need over its whole raster lets them go for its image.
                let whole = need.region == need.field.whole();
                if quick || !whole {
                    partial.done = true;
                } else {
                    view.partial = None;
                }
            }
            let bytes = u64::from(key.region.width) * u64::from(key.region.height) * 4;
            show(view, image, key, quick);
            if !quick {
                // The view is sharp: a Piece Size redraw's filter ends. It ends here,
                // where `quick` is the pass's own, and where a trial's image of a full pass
                // shows (`apply_applied`), never at a trial's image of the quick pass.
                view.fresh = None;
            }
            self.stages.image += image_start.elapsed();
            self.stages.image_bytes += bytes;
            changed = true;
        }
        let Some(view) = self.views.get_mut(&window) else {
            return changed;
        };
        let (made, bytes, k) = place_pictures(view);
        if made > 0 {
            self.stages.placed += made;
            self.stages.placed_bytes += bytes;
            if self.timing().on() {
                self.placed_line(window, made, made, k);
            }
        }
        changed | (made > 0)
    }

    /// Makes the ground's image when every ground tile has its composite at the composite
    /// generation; the old image stays until then, but for a bridge in other inks than the
    /// view's with no ground to come in its place: it would stand in them for good. Asked at every
    /// poll, for the ground may be refused before the inks change or after.
    fn refresh_ground(&mut self, window: WindowId) -> bool {
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        let goes = view.ground.bridged
            && view.ground.inks != view.ink_generation
            && !view.whole_page_comes();
        if goes {
            view.ground.image = None;
            view.ground.bridged = false;
        }
        let generation = view.composite_generation;
        let Some(ground) = &view.ground.held else {
            return goes;
        };
        if view.ground.made == Some(generation) || ground.page != view.page {
            return goes;
        }
        let whole = ground.field.whole();
        let cells = picture_cells(&ground.tiles, &ground.field, whole);
        let made = |cell: &PictureCell| view.ground.composites.get(&cell.key);
        if cells.iter().any(|cell| made(cell).is_none()) {
            return goes;
        }
        // The ground held is of the view's own angle: a step of it takes the ground away.
        let image = ViewImage::new(ground.page, ground.ppi, ground.field, whole);
        let mut image = image.at(view.tilt);
        for composite in cells.iter().filter_map(made) {
            image.place(composite);
        }
        view.ground.image = Some(Arc::new(image));
        view.ground.bridged = false;
        view.ground.made = Some(generation);
        view.ground.inks = view.ink_generation;
        true
    }

    /// The pictures of a window, bottom first: the shown image alone when it is on
    /// screen with no partial, or during a trial that changes inks; else, of the current page,
    /// the ground, the shown image unless the partial lies wholly over it or it gives way to the
    /// ground ([`View::shown_gives_way`]), the partial's tile pictures and over them its stand-ins. A quick pass's partial kept for its full
    /// pass is drawn too, so its pictures stay the window's through the ground's call and
    /// are never cut again; so is a completed need's smaller than its raster, over its image.
    /// Where the page has no ground yet, its thumbnail lies at the bottom ([`Session::bridge`]).
    pub fn pictures(&self, window: WindowId) -> Vec<Arc<ViewImage>> {
        self.stack(window, true)
    }

    /// [`Session::pictures`] but for the thumbnail: those drawn for the view, which the log counts.
    pub(crate) fn own_pictures(&self, window: WindowId) -> Vec<Arc<ViewImage>> {
        self.stack(window, false)
    }

    fn stack(&self, window: WindowId, bridged: bool) -> Vec<Arc<ViewImage>> {
        let Some(view) = self.views.get(&window) else {
            return Vec::new();
        };
        let shown: Vec<Arc<ViewImage>> = view.shown.iter().cloned().collect();
        if !matches!(Self::want(view), What::Shown(_))
            || (view.partial.is_none() && self.on_screen(window))
        {
            return shown;
        }
        let mut stack = Vec::new();
        let ground = view.ground.image.as_ref().filter(|i| i.page == view.page);
        let bridge = || self.bridge(view).filter(|_| bridged);
        stack.extend(ground.or_else(bridge).cloned());
        let partial = view
            .partial
            .as_ref()
            .filter(|partial| partial.need.page == view.page);
        if let Some(image) = view.shown.as_ref().filter(|i| i.page == view.page)
            && !partial.is_some_and(|partial| lies_under(partial, image))
            && !view.shown_gives_way()
        {
            stack.push(Arc::clone(image));
        }
        if let Some(partial) = partial {
            let mut cells: Vec<_> = partial.pictures.iter().collect();
            cells.sort_by_key(|((column, row), _)| (*row, *column));
            stack.extend(cells.into_iter().map(|(_, image)| Arc::clone(image)));
            let mut stands: Vec<_> = partial.stands.iter().collect();
            stands.sort_by_key(|((column, row), _)| (*row, *column));
            stack.extend(stands.into_iter().map(|(_, image)| Arc::clone(image)));
        }
        stack
    }

    /// Whether the window's pictures cover its visible region:
    /// every cell of the view's grid meeting it lies, its visible part mapped by the ppi ratio,
    /// inside the region of some picture of the page. Every picture is opaque over its region.
    pub fn covered(&self, window: WindowId) -> bool {
        let Some(view) = self.views.get(&window) else {
            return false;
        };
        let Some(open) = view.document.and_then(|id| self.documents.get(&id)) else {
            return false;
        };
        let ppi = view.ppi();
        let document = view.picture_document(&open.document);
        let Ok(raster) = guarded(|| self.render.raster(document, view.page, ppi)) else {
            return false;
        };
        let field = view.field(raster, ppi);
        let Some(visible) = view.visible(&field, ppi) else {
            return false;
        };
        let raster = field.raster;
        let pictures = self.pictures(window);
        let Ok(cells) = tile_cells(visible, raster) else {
            return false;
        };
        cells.into_iter().all(|(column, row)| {
            let cell = tile_region(column, row, raster);
            let (x0, y0) = (cell.x.max(visible.x), cell.y.max(visible.y));
            let x1 = (cell.x + cell.width).min(visible.x + visible.width);
            let y1 = (cell.y + cell.height).min(visible.y + visible.height);
            pictures.iter().any(|picture| {
                let ratio = f64::from(picture.ppi) / f64::from(ppi);
                // From one field to the other over the sheet: their corners stand apart on it.
                let on = |v: u32, axis: usize| {
                    let at = |corner: [i64; 2]| corner.get(axis).map_or(0.0, |side| *side as f64);
                    (f64::from(v) + at(field.corner)) * ratio - at(picture.corner)
                };
                let end = |v: u32, axis, side: u32| on(v, axis).ceil().min(f64::from(side));
                // A field's corner is rounded out, at each ppi by itself.
                let start = |v: u32, axis| match v {
                    0 => 0.0,
                    _ => on(v, axis).floor().max(0.0),
                };
                let region = picture.region;
                (picture.page, picture.tilt) == (view.page, view.tilt)
                    && start(x0, 0) >= f64::from(region.x)
                    && start(y0, 1) >= f64::from(region.y)
                    && end(x1, 0, picture.raster.0) <= f64::from(region.x + region.width)
                    && end(y1, 1, picture.raster.1) <= f64::from(region.y + region.height)
            })
        })
    }

    /// Starts the apply job of a trial's picture when every held tile has its base of the kind the
    /// ink `tried` goes over and none is in flight: it draws into the trial's image not shown.
    fn start_apply(&mut self, window: WindowId, key: ShownKey, tried: Tried, jobs: &Jobs) -> bool {
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        let Some(open) = view.document.and_then(|id| self.documents.get(&id)) else {
            return false;
        };
        let document = view.picture_document(&open.document).clone();
        let Some((shown, _)) = view.tried_inks() else {
            return false;
        };
        let colors: Vec<(String, WideColor)> = shown
            .inks
            .iter()
            .filter_map(|ink| ink.color.map(|color| (ink.name.clone(), color)))
            .collect();
        let Some(held) = Self::held_now(view).cloned() else {
            return false;
        };
        let generation = view.composite_generation;
        let trial_generation = view.trial_generation;
        let parts = Parts::of(view, &held);
        let Some(trial) = &mut view.trial else {
            return false;
        };
        let (bases, folds, fold) = if tried.color.is_some() {
            let Some((_, fold)) = trial_split(&shown, &trial.ink) else {
                return false;
            };
            (&trial.bases, &trial.folds, fold)
        } else {
            (&trial.owns, &trial.own_folds, Vec::new())
        };
        if trial.applying || !parts.done(bases) {
            return false;
        }
        let (substrate, back) = (shown.substrate, shown.back);
        let opacities: Vec<(String, u8)> = (shown.inks.into_iter())
            .map(|ink| (ink.name, ink.opacity))
            .collect();
        // A cell of which nothing can be shown has no base; a base always has its fold.
        let pair = |cell: &PictureCell| {
            let (fold, base) = (folds.get(&cell.key)?, bases.get(&cell.key)?);
            Some((Arc::clone(fold), Arc::clone(base)))
        };
        let pairs: Vec<_> = parts.shown().filter_map(pair).collect();
        let fold: Vec<(String, WideColor)> = fold
            .into_iter()
            .map(|name| {
                let own = colors.iter().find(|(ink, _)| *ink == name);
                let white = || WideColor::from_srgb([255; 3]);
                let color = own.map_or_else(white, |(_, color)| *color);
                (name, color)
            })
            .collect();
        let image = match trial.spare.take() {
            Some(mut image) if image.region == key.region && image.rgba.len() == pixels(&key) => {
                image.page = key.page;
                image.ppi = key.ppi;
                let Field {
                    sheet,
                    raster,
                    corner,
                    ..
                } = held.need.field;
                (image.sheet, image.raster, image.corner) = (sheet, raster, corner);
                image
            }
            _ => ViewImage::new(key.page, key.ppi, held.need.field, key.region),
        };
        let image = image.at(key.tilt);
        trial.applying = true;
        let render = Arc::clone(&self.render);
        let handle = jobs.spawn(Job::new(move |_| {
            let mut image = image;
            let fold: Vec<(&str, OwnColor)> = (fold.iter())
                .map(|(name, color)| {
                    // Every tile of a page has one color for an ink: the first with its plate.
                    let plate = pairs.iter().find_map(|(kept, _)| {
                        let plates = &kept.planes.tile().plates;
                        plates.iter().find(|plate| plate.name == *name)
                    });
                    let tints = guarded(|| picked_tints(&*render, &document, plate, *color));
                    // Refused, OK is refused by the same call: a move does not repeat it for ever.
                    let tints = tints.unwrap_or_else(|_| OwnColor::straight(*color));
                    (name.as_str(), tints)
                })
                .collect();
            apply_bands(&mut image, &pairs, fold, &opacities, &substrate, back);
            Ok(Box::new(Applied { image, key }))
        }));
        let log = self.job_spawned(Some(window), "apply", Vec::new());
        self.running.push(Running {
            window,
            kind: Kind::Apply,
            generation,
            trial: trial_generation,
            handle,
            log,
        });
        true
    }

    /// Applies a finished apply job: its image is shown when its key is still what the window
    /// should hold; else it goes back as the trial's spare image.
    pub(super) fn apply_applied(&mut self, window: WindowId, result: JobResult) -> bool {
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        if let Some(trial) = &mut view.trial {
            trial.applying = false;
        }
        let Ok(value) = result else {
            return false;
        };
        let Ok(applied) = value.downcast::<Applied>() else {
            return false;
        };
        let Applied { image, key } = *applied;
        // The pass the image is of, when it is still the view's: its `quick`.
        let current = Self::shown_pass(view)
            .filter(|held| (view.imaged(held), held.k()) == (key.region, key.k))
            .map(|held| held.quick);
        let wanted = view.trial.is_some() && current.is_some() && Self::want(view) == key.what;
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        if !wanted {
            if let Some(trial) = &mut view.trial {
                trial.spare = Some(image);
            }
            return false;
        }
        let old = show(view, image, key, false);
        if current == Some(false) {
            // A trial's image of the full pass: the view is sharp, a Piece Size redraw's
            // filter ends.
            view.fresh = None;
        }
        if let (Some(trial), Some(old)) = (&mut view.trial, old) {
            trial.spare = Arc::try_unwrap(old).ok();
        }
        true
    }

    /// Lists the view's inks: the document's from the file information when ready, the
    /// four process inks always among them, listed only where the document has them; else the
    /// current page's plates, all in use; a plate no ink matches appended. Each swatch is the solid
    /// of the color the file gives the ink on this page, by the plates held; until they come, and
    /// without such a color, the first definition's equivalent through the render's link, else the
    /// plate's. It is computed anew only where it changes, and its shade with it.
    pub(crate) fn refresh_inks(&mut self, window: WindowId) {
        let Some(view) = self.views.get(&window) else {
            return;
        };
        let Some(id) = view.document else {
            return;
        };
        let Some(open) = self.documents.get(&id) else {
            return;
        };
        let page = view.page;
        type Known = (String, Option<[u16; 4]>, Option<WideColor>);
        let plates: Vec<Known> = view
            .held
            .as_ref()
            .filter(|held| held.need.page == page)
            .and_then(|held| held.tiles.first())
            .map(|tile| {
                tile.plates
                    .iter()
                    .map(|plate| {
                        let own = plate.own().map(OwnColor::solid);
                        (plate.name.clone(), plate.equivalent, own)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let gathered = match self.info.get(&id) {
            Some(InfoState::Ready(info)) => info.inks().ok().map(|_| info.document_inks.clone()),
            _ => None,
        };
        // The file's values once the information has arrived: none from a refusal.
        let file = match self.info.get(&id) {
            Some(InfoState::Ready(info)) => Some(info.values().clone()),
            Some(InfoState::Failed(_)) => Some(ifpdf_view_document::FileValues::default()),
            _ => None,
        };
        let (told, all) = (gathered.is_some(), self.start.process);
        // Name, spot, listed and on the page, the equivalent of the information.
        type Row = (String, bool, [bool; 2], Option<[u16; 4]>);
        let mut rows: Vec<Row> = Vec::new();
        match gathered {
            Some(inks) => {
                for ink in inks {
                    let on_page = ink.on_page(page);
                    let spot = ink.kind == InkKind::Spot;
                    let equivalent = ink.equivalent.map(units);
                    let listed = ink.declared || (all && !spot);
                    rows.push((ink.name, spot, [listed, on_page], equivalent));
                }
            }
            None => {
                for (name, ..) in &plates {
                    let process = PROCESS.contains(&name.as_str());
                    rows.push((name.clone(), !process, [true; 2], None));
                }
            }
        }
        for (name, ..) in &plates {
            if !rows.iter().any(|row| row.0 == *name) {
                rows.push((name.clone(), true, [true; 2], None));
            }
        }
        let document = open.document.clone();
        let render = Arc::clone(&self.render);
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        let substrate = view.substrate.drawn();
        let mut list = Vec::with_capacity(rows.len());
        for (name, spot, [listed, on_page], equivalent) in rows {
            let plate = plates.iter().find(|(plate, ..)| *plate == name);
            let known = view.swatches.get(&name);
            let found = match (plate.and_then(|(.., own)| *own), known) {
                (Some(color), Some(known)) if known.own && known.color == color => None,
                (Some(color), _) => Some((color, true)),
                (None, Some(_)) => None,
                (None, None) => equivalent
                    .or_else(|| plate.and_then(|(_, equivalent, _)| *equivalent))
                    .and_then(|cmyk| guarded(|| render.tints(&document, cmyk)).ok())
                    .map(|tints| (tints.solid(), false)),
            };
            if let Some((color, own)) = found
                && let Ok(lab) = guarded(|| render.to_lab(color))
            {
                let swatch = Swatch { color, lab, own };
                view.swatches.insert(name.clone(), swatch);
                view.shades.remove(&name);
                if let Some(shade) = shade_of(color.srgb(), &substrate)
                    && let Ok(lab) = guarded(|| render.to_lab(WideColor::from_srgb(shade)))
                {
                    view.shades.insert(name.clone(), (shade, lab));
                }
            }
            let known = view.swatches.get(&name);
            list.push(ListedInk {
                swatch: known.map(|swatch| swatch.color.srgb()),
                lab: known.map(|swatch| swatch.lab),
                shade: view.shades.get(&name).copied(),
                name,
                spot,
                listed,
                on_page,
            });
        }
        // An ink alone that the document does not have would leave its page empty, with no row to
        // undo it: once the information comes, or when the ink goes from the list. One that a linked
        // window gave since stays: it is alone there.
        let unlisted =
            |inks: &crate::inks::Inks| (inks.alone()).is_some_and(|ink| inks.known(ink).is_err());
        let given = view.inks.file.is_some() && unlisted(&view.inks);
        view.inks.file = file;
        view.inks.relist(list);
        if told && !given && unlisted(&view.inks) {
            view.inks.alone = None;
        }
    }

    /// Whether the window's image holds every visible tile of its current need at the current
    /// composite generation, and during a trial its newest color.
    pub fn on_screen(&self, window: WindowId) -> bool {
        let Some(view) = self.views.get(&window) else {
            return false;
        };
        (view.shown_key.as_ref()).is_some_and(|key| key.what == Self::want(view))
            && self.shows_visible(view)
    }

    /// Whether the window's image shows its visible region checked by its tool:
    /// the image is of the present layers and came
    /// with the window's present marks. Not by the composite generation, as
    /// [`Session::on_screen`]: Stop Drawing raises it under a finished picture.
    pub fn checked(&self, window: WindowId) -> bool {
        self.views.get(&window).is_some_and(|view| {
            // Areas mark where they can be laid: elsewhere the picture is without them.
            let marks = (view.treatment.as_deref()).is_some_and(|of| of.marking.is_some())
                || view.laid_areas().is_some();
            marks && view.shown_treatment == view.treatment && self.shows_visible(view)
        })
    }

    /// What the print the window's image shows goes by over its whole visible region:
    /// not those asked, which a drag runs ahead with
    /// and a Stop Drawing leaves undrawn. `None` while the image holds no print or is of other
    /// layers.
    pub(crate) fn shown_print(&self, window: WindowId) -> Option<&Printed> {
        let view = self.views.get(&window)?;
        let printed = view.shown_treatment.as_deref()?.print.as_ref()?;
        self.shows_visible(view).then_some(printed)
    }

    /// Whether a view's image is of its page, ppi and weight of lines and holds its whole visible region.
    pub(super) fn shows_visible(&self, view: &View) -> bool {
        let (Some(key), Some(_)) = (&view.shown_key, &view.shown) else {
            return false;
        };
        if !key.is_of(view.picture_of()) {
            return false;
        }
        let ppi = view.ppi();
        let Some(open) = view.document.and_then(|id| self.documents.get(&id)) else {
            return false;
        };
        let document = view.picture_document(&open.document);
        let Ok(raster) = guarded(|| self.render.raster(document, view.page, ppi)) else {
            return false;
        };
        let field = view.field(raster, ppi);
        key.field == field
            && (view.visible(&field, ppi)).is_some_and(|visible| contains(key.region, visible))
    }

    /// The inks a window's composite shows now.
    pub fn shown_inks(&self, window: WindowId) -> ShownInks {
        self.views
            .get(&window)
            .map(View::shown_inks)
            .unwrap_or_default()
    }

    /// A Lab color by the render; `None` in a window without a document or by a refusal.
    pub fn from_lab(&self, window: WindowId, lab: [f32; 3]) -> Option<WideColor> {
        self.document_of(window)?;
        guarded(|| self.render.from_lab(lab)).ok()
    }

    /// The Lab of a color of sRGB, as [`Session::from_lab`].
    pub fn to_lab(&self, window: WindowId, rgb: [u8; 3]) -> Option<[f32; 3]> {
        self.document_of(window)?;
        guarded(|| self.render.to_lab(WideColor::from_srgb(rgb))).ok()
    }

    /// How long the window's document's hash took in its opening.
    pub fn hash_time(&self, window: WindowId) -> Option<Duration> {
        self.document_of(window).map(Document::hash_time)
    }

    fn document_of(&self, window: WindowId) -> Option<&Document> {
        let id = self.views.get(&window)?.document?;
        self.documents.get(&id).map(|open| &open.document)
    }

    /// The inks of a window with a document, taken for an ink command.
    pub(crate) fn take_inks(&mut self, window: WindowId) -> Option<crate::inks::Inks> {
        let view = self.views.get_mut(&window)?;
        view.document?;
        Some(std::mem::take(&mut view.inks))
    }

    /// The inks back after an ink command; a command that changed them raises the composite
    /// generation, so its composites are composed again and nothing else. One that changed
    /// nothing, as a digit with no ink at its place, leaves a stopped drawing stopped.
    pub(crate) fn put_inks(&mut self, window: WindowId, inks: crate::inks::Inks, changed: bool) {
        if let Some(view) = self.views.get_mut(&window) {
            view.inks = inks;
            if changed {
                raise_composite(view);
                if matches!(view.state, DrawState::Stopped) {
                    view.state = DrawState::Idle;
                }
            }
        }
    }

    /// The substrate of a window with a document, for a substrate command.
    pub(crate) fn substrate_of(&self, window: WindowId) -> Option<ViewSubstrate> {
        let view = self.views.get(&window)?;
        view.document?;
        Some(view.substrate)
    }

    /// Sets a window's substrate. A change raises the composite generation only, as
    /// an ink command does, and recomputes every listed ink's shade near the new substrate.
    pub(crate) fn set_substrate(&mut self, window: WindowId, substrate: ViewSubstrate) {
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        if view.substrate == substrate {
            return;
        }
        view.substrate = substrate;
        raise_composite(view);
        if matches!(view.state, DrawState::Stopped) {
            view.state = DrawState::Idle;
        }
        self.reshade(window);
    }

    /// The shades of every known swatch near the view's substrate, and the listed inks' shades.
    fn reshade(&mut self, window: WindowId) {
        let Some(view) = self.views.get(&window) else {
            return;
        };
        let substrate = view.substrate.drawn();
        let render = Arc::clone(&self.render);
        let shades = view
            .swatches
            .iter()
            .filter_map(|(name, swatch)| {
                let shade = shade_of(swatch.color.srgb(), &substrate)?;
                let lab = guarded(|| render.to_lab(WideColor::from_srgb(shade))).ok()?;
                Some((name.clone(), (shade, lab)))
            })
            .collect();
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        view.shades = shades;
        view.inks.reshade(&view.shades);
    }

    /// The session's tile cache, shared by its windows.
    pub fn tile_cache(&self) -> &TileCache {
        &self.cache
    }
}

impl View {
    /// Whether the shown image gives way to the ground: it is in other inks than the
    /// view's, or in a trial's color, and of another ppi, so nothing new of it comes, while the
    /// ground's image is in the present inks. The right inks go before sharpness; without such a
    /// ground the image stays, for the only other choice is white. One of the view's own ppi stays
    /// too: its tiles are held and its new composites come at once.
    pub(crate) fn shown_gives_way(&self) -> bool {
        let Some(key) = &self.shown_key else {
            return false;
        };
        let other = key.inks != self.ink_generation || matches!(key.what, What::Trial(..));
        let ground = self.ground.image.as_ref();
        other
            && !key.is_of(self.picture_of())
            && self.ground.inks == self.ink_generation
            && ground.is_some_and(|image| image.page == self.page)
    }

    /// Whether the window still draws what it shows: a call or a job is in flight
    /// ([`DrawState::Drawing`], the scheduler's word) and a visible cell is not yet drawn as the
    /// full pass draws it, in the present inks. What is drawn past the window's edges, or under
    /// a finished picture, is none of the window's.
    pub(crate) fn drawing(&self) -> bool {
        self.state == DrawState::Drawing && !self.finished()
    }

    /// The held pass of now and, of each cell the window shows, the k of its exact tile there and
    /// of that in the quick pass under it ([`Held::under`]). A rough tile is none: the notes of its
    /// call are dropped (`render_missing`). `None` with no held pass of now, no cell where the
    /// window shows nothing of the page.
    fn seen(&self) -> Option<(&Held, Vec<[Option<u8>; 2]>)> {
        let held = Session::held_now(self)?;
        let exact = |pass: Option<&Held>| -> HashMap<(u32, u32), u8> {
            (pass.iter())
                .flat_map(|pass| &pass.tiles)
                .filter(|tile| tile.key.k != ROUGH_K)
                .map(|tile| ((tile.key.column, tile.key.row), tile.key.k))
                .collect()
        };
        let passes = [exact(Some(held)), exact(held.under.as_deref())];
        let need = &held.need;
        let cells = (self.visible(&need.field, need.ppi))
            .map_or_else(Vec::new, |visible| need.cells_of(visible));
        let ks = (cells.iter())
            .map(|cell| passes.each_ref().map(|pass| pass.get(cell).copied()))
            .collect();
        Some((held, ks))
    }

    /// The lowest k of what the window shows, where the engine had to draw it lower than the
    /// window's smoothing asks: its limits grow with the resolution, and past one it draws
    /// at a smaller k. By the tiles there are, for one tells it already, whatever becomes of the
    /// rest; none of a quick pass, which is at k 1 for a moment alone.
    pub fn smoothing_lowered(&self) -> Option<u8> {
        let (held, ks) = self.seen()?;
        let lowest = ks.iter().filter_map(|[own, _]| *own).min()?;
        (!held.quick && lowest < held.ceiling).then_some(lowest)
    }

    /// Whether an exact call at the present resolution looked at every place the window shows, so
    /// that the page's notes tell of it: only then are no notes there a "None". Not
    /// [`View::finished`], which wants the full pass and the present inks: a quick call has looked
    /// at the place as well.
    pub(crate) fn processed(&self) -> bool {
        (self.seen()).is_some_and(|(_, ks)| ks.iter().all(|[own, under]| own.or(*under).is_some()))
    }

    /// Whether every visible cell is drawn as the full pass draws it, in the present inks: by the
    /// shown image, or by the tile pictures of the newest need.
    pub(crate) fn finished(&self) -> bool {
        let Some(held) = Session::held_now(self) else {
            return false;
        };
        let need = &held.need;
        let Some(visible) = self.visible(&need.field, need.ppi) else {
            return false;
        };
        let want = Session::want(self);
        // By the held pass too, not by the image alone: a switch of smoothing keeps the image and
        // the composite generation, so the former mode's differs in its k alone, and from Off its
        // k is the new quick pass's as well.
        let image = !held.quick
            && !self.shown_quick
            && self.shown_k == held.k()
            && self.shown_key.as_ref().is_some_and(|key| {
                key.what == want
                    && key.is_of(need.of())
                    && key.field == need.field
                    && contains(key.region, visible)
            });
        if image {
            return true;
        }
        let Some(partial) = (self.partial.as_ref()).filter(|_| matches!(want, What::Shown(_)))
        else {
            return false;
        };
        let of = &partial.need;
        if (of.page, of.ppi, &of.drawn, of.field) != (need.page, need.ppi, &need.drawn, need.field)
        {
            return false;
        }
        // The field's cells, as the partial's keys are: with a repeat the need's are the sheet's.
        let raster = need.field.raster;
        tile_cells(visible, raster).is_ok_and(|cells| {
            cells.iter().all(|cell| {
                // A shifted cell may have only a part of its own.
                let seen = common(tile_region(cell.0, cell.1, raster), visible);
                partial.own.contains(cell)
                    && (partial.pictures.get(cell).zip(seen))
                        .is_some_and(|(picture, seen)| contains(picture.region, seen))
            })
        })
    }
}

/// Shows `image` with its key; the old image is given back.
fn show(view: &mut View, image: ViewImage, key: ShownKey, quick: bool) -> Option<Arc<ViewImage>> {
    // The bridge: a replaced image of the whole page stands as the ground until the
    // ground's own comes, when the new image shows less than the whole page.
    let whole = |image: &ViewImage| {
        (image.region.x, image.region.y) == (0, 0)
            && (image.region.width, image.region.height) == image.raster
    };
    if let (Some(old), Some(old_key)) = (&view.shown, &view.shown_key)
        && matches!(old_key.what, What::Shown(_))
        && view.of_stage()
        && whole(old)
        && !whole(&image)
        && !(view
            .ground
            .image
            .as_ref()
            .is_some_and(|g| g.page == view.page)
            && !view.ground.bridged)
    {
        view.ground.image = Some(Arc::clone(old));
        view.ground.bridged = true;
        view.ground.made = None;
        view.ground.inks = old_key.inks;
    }
    view.shown_quick = quick;
    view.stands = false;
    view.shown_k = key.k;
    view.shown_key = Some(key);
    view.shown_of = None;
    view.shown_treatment = view.treatment.clone();
    if view.in_flight.is_none()
        && view.composing.is_none()
        && view.ground.in_flight.is_none()
        && !view.held_back
        && view.state == DrawState::Drawing
    {
        view.state = DrawState::Idle;
    }
    view.shown.replace(Arc::new(image))
}

/// Holds the need's cells whose tile at the ppi's k is in memory and whose composite is kept,
/// on the interface thread: their composites become the held ones, their pictures are
/// placed. `None` when every cell is found (the need is complete); else the found cells, which
/// the first job leaves to the held pass.
fn hold_found(
    view: &mut View,
    cache: &TileCache,
    document: &Document,
    need: &Need,
    ceiling: u8,
) -> Option<HashSet<(u32, u32)>> {
    let cells = need.cells();
    let repeats = need.field.repeats();
    let kept = &view.composites_kept;
    let fresh = view.fresh.as_ref();
    let tiles = in_memory(
        cache,
        document,
        (need.page, need.ppi),
        ceiling,
        &need.drawn,
        &cells,
        // A repeat's composites are of its own cells: all its tiles there are held, and what has
        // no composite is owed one, with no plates job.
        |key| (repeats || kept.contains(key)) && fresh.is_none_or(|fresh| fresh.contains(key)),
    );
    if tiles.is_empty() {
        return Some(HashSet::new());
    }
    let mut composites = HashMap::with_capacity(tiles.len());
    for cell in picture_cells(&tiles, &need.field, need.region) {
        if let Some(composite) = view.composites_kept.get(&cell.key) {
            composites.insert(cell.key, composite);
        }
    }
    let found: HashSet<(u32, u32)> = tiles
        .iter()
        .map(|tile| (tile.key.column, tile.key.row))
        .collect();
    if let Some(partial) = &mut view.partial
        && partial.need.same(need)
    {
        (partial.need.max_k, partial.need.rough) = (ceiling, false);
    }
    view.composites.extend(composites);
    let complete = found.len() == cells.len();
    let under = view.held.take().and_then(|held| held.stays_under(need));
    view.held = Some(Held {
        need: Need {
            max_k: ceiling,
            rough: false,
            ..need.clone()
        },
        ceiling,
        tiles,
        quick: false,
        remaining: Vec::new(),
        calls: Vec::new(),
        scope: None,
        lookup: !complete,
        since: Instant::now(),
        under,
    });
    keep_held(view);
    place_pictures(view);
    (!complete).then_some(found)
}

/// The tiles a held pass's pictures are made of: its own, and for a cell it has none of yet that
/// of the quick pass under it, with the keys of those that are not the cell's own
/// ([`Held::own`]).
fn layered<'a>(view: &View, held: &'a Held) -> (Cow<'a, [Arc<Tile>]>, HashSet<TileKey>) {
    let Some(under) = view.under(held) else {
        return (Cow::Borrowed(&held.tiles), HashSet::new());
    };
    let cell = |tile: &Arc<Tile>| (tile.key.column, tile.key.row);
    let has: HashSet<(u32, u32)> = held.tiles.iter().map(cell).collect();
    let lent = (under.tiles.iter()).filter(|tile| !has.contains(&cell(tile)));
    let low = (lent.clone().map(|tile| tile.key)).filter(|key| !under.own(key));
    let low = low.collect();
    (held.tiles.iter().chain(lent).cloned().collect(), low)
}

/// The keys of the cells the held pass has composites of.
fn held_keys(view: &View) -> HashSet<TileKey> {
    let cells = view.held.iter().flat_map(|held| {
        let (tiles, _) = layered(view, held);
        picture_cells(&tiles, &held.need.field, held.need.region)
    });
    cells.map(|cell| cell.key).collect()
}

/// Lets go what the held pass no longer needs: the quick pass under it once it has every cell,
/// then the composites, and a trial's, of other cells. A repeat's cells go by the
/// greatest k of the tiles: with a tile of a higher one come, what is made of them stays, and is
/// owed only what that tile brings ([`Parts::owed`]).
fn keep_held(view: &mut View) {
    if let Some(held) = &mut view.held
        && held.complete()
    {
        held.under = None;
    }
    let held = held_keys(view);
    let repeats = (view.held.as_ref()).is_some_and(|held| held.need.field.repeats());
    let k = held.iter().next().map(|key| key.k).filter(|_| repeats);
    fn keep<T>(map: &mut HashMap<TileKey, T>, held: &HashSet<TileKey>, k: Option<u8>) {
        if let Some(k) = k {
            let of = |(key, made)| (TileKey { k, ..key }, made);
            *map = std::mem::take(map).into_iter().map(of).collect();
        }
        map.retain(|key, _| held.contains(key));
    }
    keep(&mut view.composites, &held, k);
    if let Some(trial) = &mut view.trial {
        keep(&mut trial.bases, &held, k);
        keep(&mut trial.folds, &held, k);
        keep(&mut trial.owns, &held, k);
        keep(&mut trial.own_folds, &held, k);
    }
}

/// Starts a need's partial with the pictures of the cells it shares with the held
/// need, whatever their k: the old partial's, else made from the held composites; with them its
/// stand-ins, and which cells have their own or were looked at. None during a trial that changes
/// inks.
fn seed_partial(view: &mut View, need: &Need) {
    if !matches!(Session::want(view), What::Shown(_)) {
        view.partial = None;
        return;
    }
    let shares = |other: &Need| {
        other.page == need.page
            && other.ppi == need.ppi
            && other.drawn == need.drawn
            && other.field == need.field
    };
    let meets = |region: Region| {
        region.x < need.region.x + need.region.width
            && need.region.x < region.x + region.width
            && region.y < need.region.y + need.region.height
            && need.region.y < region.y + region.height
    };
    let mut partial = Partial {
        need: need.clone(),
        pictures: HashMap::new(),
        own: HashSet::new(),
        stands: HashMap::new(),
        looked: HashSet::new(),
        done: false,
    };
    if let Some(mut old) = view.partial.take().filter(|old| shares(&old.need)) {
        let raster = need.field.raster;
        let stays = |&(column, row): &(u32, u32)| meets(tile_region(column, row, raster));
        old.pictures.retain(|_, picture| meets(picture.region));
        old.stands.retain(|_, picture| meets(picture.region));
        old.own.retain(stays);
        old.looked.retain(stays);
        partial = Partial {
            need: partial.need,
            done: false,
            ..old
        };
    }
    view.partial = Some(partial);
    if view.held.as_ref().is_some_and(|held| shares(&held.need)) {
        place_pictures(view);
    }
}

/// Makes a tile picture for each held tile of the partial's need with a composite, where the
/// picture of its cell is none, or of a lower k than the composite, or does not hold its region;
///
/// how many were made, their bytes and their largest k. A cell's own tile takes its
/// stand-in away.
fn place_pictures(view: &mut View) -> (usize, u64, u8) {
    let Some(held) = &view.held else {
        return (0, 0, 0);
    };
    let (tiles, low) = layered(view, held);
    let cells = picture_cells(&tiles, &held.need.field, held.need.region);
    let Some(partial) = &mut view.partial else {
        return (0, 0, 0);
    };
    let need = &partial.need;
    let now = &held.need;
    if (now.page, now.ppi, &now.drawn, now.field) != (need.page, need.ppi, &need.drawn, need.field)
    {
        return (0, 0, 0);
    }
    let (mut made, mut bytes, mut most) = (0, 0, 0);
    for cell in cells {
        let Some(composite) = view.composites.get(&cell.key) else {
            continue;
        };
        let region = composite.region;
        let own = held.own(&cell.key) && !low.contains(&cell.key);
        let cell = (cell.key.column, cell.key.row);
        if own && meets(region, need.region) {
            partial.own.insert(cell);
            partial.stands.remove(&cell);
        }
        let wanted = (partial.pictures.get(&cell))
            .is_none_or(|old| old.k() < composite.k || !contains(old.region, region));
        if !meets(region, need.region) || !wanted {
            continue;
        }
        let picture = ViewImage::of_cell(now.field, composite).at(now.drawn.tilt);
        partial.pictures.insert(cell, Arc::new(picture));
        made += 1;
        bytes += u64::from(region.width) * u64::from(region.height) * 4;
        most = most.max(composite.k);
    }
    (made, bytes, most)
}

/// The window's partial, if it is still of the page, ppi, look and ceiling of a stand-in job: the job
/// has the look, whose tiles it looks for, the partial that of its picture ([`View::drawn_at`]).
fn stood<'a>(view: &'a mut View, standing: &Standing) -> Option<&'a mut Partial> {
    let (page, ppi, drawn, ceiling) = &standing.of;
    let same = view.ceiling() == *ceiling && view.drawn() == *drawn;
    let pictured = view.drawn_at(*ppi);
    let of = |need: &Need| (need.page, need.ppi, &need.drawn) == (*page, *ppi, &pictured);
    view.partial
        .as_mut()
        .filter(|partial| same && of(&partial.need))
}

/// Whether the partial's pictures hold all of `image`'s region at its page and ppi: the image
/// would lie wholly under them. A picture of a part of its cell leaves what lies under the rest.
pub(super) fn lies_under(partial: &Partial, image: &ViewImage) -> bool {
    let over = |&(column, row): &(u32, u32)| {
        let cell = tile_region(column, row, image.raster);
        (partial.pictures.get(&(column, row))).is_some_and(|picture| {
            picture.region == cell
                || common(cell, image.region).is_some_and(|part| contains(picture.region, part))
        })
    };
    let field = &partial.need.field;
    (partial.need.page, partial.need.drawn.tilt) == (image.page, image.tilt)
        && partial.need.ppi == image.ppi
        && (field.raster, field.corner) == (image.raster, image.corner)
        && tile_cells(image.region, image.raster).is_ok_and(|cells| cells.iter().all(over))
}

/// The pixels two regions of a raster share.
fn common(a: Region, b: Region) -> Option<Region> {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let (right, bottom) = (
        (a.x + a.width).min(b.x + b.width),
        (a.y + a.height).min(b.y + b.height),
    );
    (x < right && y < bottom).then(|| Region {
        x,
        y,
        width: right - x,
        height: bottom - y,
    })
}

/// A cell of the picture: what its composite goes by, and its rectangle of the field.
#[derive(Clone, Debug)]
pub(super) struct PictureCell {
    pub key: TileKey,
    pub region: Region,
    from: From,
}

/// What a cell's plates are.
#[derive(Clone, Debug)]
enum From {
    /// Its own tile's, without a repeat.
    Tile(Arc<Tile>),
    /// Cut from the field's tiles ([`Moves`]).
    Field,
    /// Reduced from finer ones: a stand-in's.
    Finer(Box<Finer>),
}

/// The cells of the pictures made from `tiles` over `region` of the field: the tiles' own, or
/// with a repeat the field's, keyed by their place in it and by the greatest k of the tiles, so
/// that one read from a quick tile among sharp ones is not kept for a sharp one.
pub(super) fn picture_cells(
    tiles: &[Arc<Tile>],
    field: &Field,
    region: Region,
) -> Vec<PictureCell> {
    if !field.repeats() {
        let own = |tile: &Arc<Tile>| PictureCell {
            key: tile.key,
            region: tile.region,
            from: From::Tile(Arc::clone(tile)),
        };
        return tiles.iter().map(own).collect();
    }
    let Some(key) = tiles.iter().map(|tile| tile.key).max_by_key(|key| key.k) else {
        return Vec::new();
    };
    let cells = tile_cells(region, field.raster).unwrap_or_default();
    let cell = |(column, row)| PictureCell {
        key: TileKey { column, row, ..key },
        region: tile_region(column, row, field.raster),
        from: From::Field,
    };
    cells.into_iter().map(cell).collect()
}

/// The part of the sheet the next call of a need keeps to, the one that holds the cell `first`,
/// and what the screen shows of it; the part itself where it shows none.
fn call_part(need: &Need, first: Option<(u32, u32)>) -> (Region, Region) {
    let field = &need.field;
    if !field.repeats() {
        return (need.region, need.visible);
    }
    let cell = first.map(|(column, row)| tile_region(column, row, field.sheet));
    let parts = field.parts(need.region, need.past).into_iter();
    let region = parts
        .clone()
        .find(|part| cell.is_some_and(|cell| meets(cell, *part)))
        .or_else(|| parts.clone().next())
        .unwrap_or_else(|| field.shown());
    let seen = field.parts(need.visible, need.past).into_iter();
    let seen = seen.filter_map(|seen| common(seen, region)).reduce(around);
    (region, seen.unwrap_or(region))
}

/// The box round two regions.
fn around(a: Region, b: Region) -> Region {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Region {
        x,
        y,
        width: (a.x + a.width).max(b.x + b.width) - x,
        height: (a.y + a.height).max(b.y + b.height) - y,
    }
}

/// The ring's pieces: [`plan`] round what is seen of each part of the sheet, a piece
/// of each in turn, less the cells the need has and those that do not meet the frame.
fn ring_pieces(
    need: &Need,
    visible: Region,
    around: Around,
    pan: Option<(i64, i64)>,
) -> Vec<Vec<(u32, u32)>> {
    let field = &need.field;
    if !field.repeats() {
        return plan(visible, field.sheet, around, pan);
    }
    let shown = field.shown();
    let mut had: HashSet<(u32, u32)> = need.cells().into_iter().collect();
    let parts = field.parts(visible, need.past).into_iter();
    let mut rings: Vec<_> = parts
        .map(|part| plan(part, field.sheet, around, pan).into_iter())
        .collect();
    let mut pieces = Vec::new();
    loop {
        let mut left = false;
        for ring in &mut rings {
            let Some(mut piece) = ring.next() else {
                continue;
            };
            left = true;
            piece.retain(|&(column, row)| {
                meets(tile_region(column, row, field.sheet), shown) && had.insert((column, row))
            });
            if !piece.is_empty() {
                pieces.push(piece);
            }
        }
        if !left {
            return pieces;
        }
    }
}

/// The tiles the field's cells are read from where a cell is not its own tile: how far a shift
/// moves the inks at their ppi, and the tile of each cell of the sheet.
pub(super) struct Moves {
    offsets: Offsets,
    field: Field,
    /// The staggered cut the field stands on.
    cut: Option<Arc<Cut>>,
    tiles: HashMap<(u32, u32), Arc<Tile>>,
}

impl Moves {
    /// The shown inks over `part` of the cell of `key` as they stand on the print.
    fn tile(&self, key: TileKey, part: &Part, shown: &ShownInks) -> Tile {
        let tile = |cell: (u32, u32)| self.tiles.get(&cell).map(|tile| &**tile);
        moved(
            key,
            part.region,
            shown,
            &self.offsets,
            (&self.field, self.cut.as_deref()),
            &tile,
        )
    }

    /// The layout's faults over `part`, a byte a place, judged by `printing` on the
    /// field before any shift.
    fn faults(&self, part: &Part, printing: &[String]) -> Vec<u8> {
        let tile = |cell: (u32, u32)| self.tiles.get(&cell).map(|tile| &**tile);
        let region = part.region;
        let at = [i64::from(region.x), i64::from(region.y)];
        let size = (region.width, region.height);
        faults(
            at,
            size,
            printing,
            (&self.field, self.cut.as_deref()),
            &tile,
        )
    }

    /// The held cells of the page's raster the field reads for `parts`, each once.
    fn read(&self, parts: impl Iterator<Item = Region>) -> Vec<&Arc<Tile>> {
        let mut wanted: Vec<&Arc<Tile>> = Vec::new();
        let mut seen = HashSet::new();
        for region in parts {
            let at = [i64::from(region.x), i64::from(region.y)];
            for cell in printed_cells(at, (region.width, region.height), &self.field) {
                if seen.insert(cell)
                    && let Some(tile) = self.tiles.get(&cell)
                {
                    wanted.push(tile);
                }
            }
        }
        wanted
    }

    /// The outlines' masks of the held page raster cells the field reads for `parts`, each made
    /// once, split by scoped threads (`threads`), as one-plane tiles.
    fn masks(
        &self,
        parts: impl Iterator<Item = Region>,
        of: (&Wire, &dyn Render, &Document),
        (threads, cancel): (usize, &Cancel),
        refused: &Mutex<Option<Error>>,
    ) -> Result<HashMap<(u32, u32), Tile>, JobError> {
        let wanted = self.read(parts);
        let per = wanted.len().div_ceil(threads.max(1)).max(1);
        type Made = Result<Vec<((u32, u32), Tile)>, JobError>;
        let made: Vec<Made> = std::thread::scope(|scope| {
            let handles: Vec<_> = (wanted.chunks(per))
                .map(|chunk| {
                    scope.spawn(move || {
                        let mut out = Vec::with_capacity(chunk.len());
                        for tile in chunk {
                            let (key, region) = (tile.key, tile.region);
                            let Some(mask) = outline_mask(of, (key, region), cancel, refused)?
                            else {
                                continue;
                            };
                            let mask = vec![(OUTLINES.to_owned(), mask)];
                            out.push(((key.column, key.row), tile_of(tile, mask)));
                        }
                        Ok(out)
                    })
                })
                .collect();
            (handles.into_iter())
                .map(|handle| {
                    handle.join().unwrap_or_else(|payload| {
                        Err(JobError::Panicked(panic_message(payload.as_ref())))
                    })
                })
                .collect()
        });
        let mut masks = HashMap::new();
        for chunk in made {
            masks.extend(chunk?);
        }
        Ok(masks)
    }

    /// The planes `names` over `part`: those of the page raster cells, `made`
    /// for them, read through the field and the cut as the inks are, never shifted.
    fn planes(
        &self,
        part: &Part,
        names: &[String],
        made: &HashMap<(u32, u32), Tile>,
    ) -> Vec<Vec<u8>> {
        let tile = |cell: (u32, u32)| made.get(&cell);
        let region = part.region;
        let at = [i64::from(region.x), i64::from(region.y)];
        let field = (&self.field, self.cut.as_deref());
        printed(at, (region.width, region.height), names, field, &tile)
    }
}

/// `planes`, by their names, as a tile in the place of `tile`: the field reads them as it does inks.
fn tile_of(tile: &Tile, planes: Vec<(String, Vec<u8>)>) -> Tile {
    let plate = |(name, samples): (String, Vec<u8>)| Plate::new(name, None, samples);
    Tile {
        key: tile.key,
        region: tile.region,
        plates: planes.into_iter().map(plate).collect(),
        lines: None,
        ring: None,
        free: false,
    }
}

/// The planes of an extension's areas for the cells of a composite job, filled before any of them
/// is composed.
enum Filled {
    /// Each cell's own, in the cells' order.
    Cells(Vec<AreaPlanes>),
    /// Under a repeat those of the page raster cells the field reads, a plate a group, and the
    /// groups there.
    Field(Vec<(usize, String)>, HashMap<(u32, u32), Tile>),
}

impl Filled {
    /// Fills the areas over `cells`, whose keys are all of one page and ppi, on up to `threads`
    /// threads.
    fn of(
        laid: &AreasLaid,
        (render, document): (&dyn Render, &Document),
        cells: &[(PictureCell, Part)],
        moves: Option<&Moves>,
        (threads, cancel): (usize, &Cancel),
    ) -> Result<Filled, JobError> {
        let Some((first, _)) = cells.first() else {
            return Ok(Filled::Cells(Vec::new()));
        };
        let TileKey { page, ppi, .. } = first.key;
        let (_, rows) = render.raster(document, page, ppi).map_err(refused_tile)?;
        let cell = |region: Region| -> AreaCell {
            let origin = [f64::from(region.x), f64::from(region.y)];
            let size = [region.width as usize, region.height as usize];
            (laid.place.matrix(ppi, rows, origin), size)
        };
        let fill = |cells: Vec<AreaCell>| {
            area_planes(&laid.areas(), &cells, threads, cancel).map_err(refused_tile)
        };
        let regions = cells.iter().map(|(_, part)| part.region);
        let Some(moves) = moves.filter(|moves| moves.field.repeats()) else {
            return fill(regions.map(cell).collect()).map(Filled::Cells);
        };
        let read = moves.read(regions);
        let planes = fill(read.iter().map(|tile| cell(tile.region)).collect())?;
        let groups: BTreeSet<usize> = planes.iter().flatten().map(|(group, _)| *group).collect();
        let made = read.iter().zip(planes).map(|(tile, planes)| {
            let planes = planes.into_iter();
            let planes = planes.map(|(group, plane)| (group.to_string(), plane));
            let tile = tile_of(tile, planes.collect());
            ((tile.key.column, tile.key.row), tile)
        });
        let made = made.collect();
        let named = groups.into_iter().map(|group| (group, group.to_string()));
        Ok(Filled::Field(named.collect(), made))
    }

    /// The layer of the job's cell at the place `at`, over its `part`; `None` where no area is.
    fn layer(
        &self,
        laid: &AreasLaid,
        at: usize,
        part: &Part,
        moves: Option<&Moves>,
    ) -> Option<Vec<u8>> {
        let read: AreaPlanes;
        let planes = match self {
            Filled::Cells(cells) => cells.get(at)?,
            Filled::Field(groups, made) => {
                let names: Vec<String> = groups.iter().map(|(_, name)| name.clone()).collect();
                let planes = moves?.planes(part, &names, made);
                read = (groups.iter().zip(planes))
                    .map(|((group, _), plane)| (*group, plane))
                    .collect();
                &read
            }
        };
        area_layer(planes, &laid.looks, part.region, laid.stripe)
    }
}

/// The one plane of the outlines' masks under a repeat ([`Moves::masks`]); their tiles hold it
/// alone.
const OUTLINES: &str = "outlines";

/// A cell's outlines: the mask over `region` of the page raster at `key`'s
/// page and ppi; `None` for a refused query, the first refusal's error kept in `refused` for the
/// window's message, the cell made without them, and for a refused walk.
fn outline_mask(
    (wire, render, document): (&Wire, &dyn Render, &Document),
    (key, region): (TileKey, Region),
    cancel: &Cancel,
    refused: &Mutex<Option<Error>>,
) -> Result<Option<Vec<u8>>, JobError> {
    if !wire.walked() {
        return Ok(None);
    }
    let raster = render.raster(document, key.page, key.ppi);
    let rows = raster
        .map_err(|error| JobError::Failed(draw_error(&error)))?
        .1;
    let Region {
        x,
        y,
        width,
        height,
    } = region;
    let matrix = (wire.place).matrix(key.ppi, rows, [f64::from(x), f64::from(y)]);
    match wire.mask(matrix, key.ppi, [width, height], cancel) {
        Ok(mask) => Ok(Some(mask)),
        Err(DrawError::Canceled) => Err(JobError::Stopped),
        Err(error) => {
            let mut first = (refused.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
            first.get_or_insert_with(|| draw_error(&error));
            Ok(None)
        }
    }
}

/// What of each cell of a pass can be shown: without a repeat
/// and a shift, or with a shift under a pixel at its ppi, every held cell whole.
pub(super) struct Parts {
    pub cells: Vec<PictureCell>,
    pub(super) moves: Option<Moves>,
    /// The cells whose tile is the quick pass's under the held one, not their own ([`layered`]).
    low: HashSet<TileKey>,
    /// Where pictures can be made, and what the window's image covers.
    within: Region,
    image: Region,
}

impl Parts {
    /// Of a view's held pass, over the quick one under it: the image is that one's until the held
    /// pass is complete.
    pub(super) fn of(view: &View, held: &Held) -> Parts {
        let Need {
            region, field, ppi, ..
        } = held.need;
        let within = view.pictured(region, &field, ppi);
        let (tiles, low) = layered(view, held);
        let cells = picture_cells(&tiles, &field, region);
        let image = view.imaged(view.under(held).unwrap_or(held));
        let parts = Parts::new(view, &tiles, (field, ppi), cells, [within, image]);
        Parts { low, ..parts }
    }

    /// Of its ground, which has every tile of its raster.
    fn of_ground(view: &View, ground: &GroundTiles) -> Parts {
        let whole = ground.field.whole();
        let cells = picture_cells(&ground.tiles, &ground.field, whole);
        let of = (ground.field, ground.ppi);
        Parts::new(view, &ground.tiles, of, cells, [whole; 2])
    }

    fn new(
        view: &View,
        tiles: &[Arc<Tile>],
        (field, ppi): (Field, u32),
        cells: Vec<PictureCell>,
        [within, image]: [Region; 2],
    ) -> Parts {
        let shift = (view.treatment.as_deref()).and_then(|treatment| treatment.shift.as_ref());
        let offsets = shift.and_then(|shift| shift.offsets(ppi));
        let moves = (field.repeats() || offsets.is_some()).then(|| {
            let mut by_cell: HashMap<(u32, u32), Arc<Tile>> = HashMap::with_capacity(tiles.len());
            for tile in tiles {
                let cell = (tile.key.column, tile.key.row);
                if by_cell.get(&cell).is_none_or(|old| old.key.k < tile.key.k) {
                    by_cell.insert(cell, Arc::clone(tile));
                }
            }
            // The treatment's cut where the field stands on it: the ground's field may be another.
            let cut = (view.repetition().and_then(|repeat| repeat.cut))
                .filter(|cut| field.cut().is_some_and(|(id, _)| id == cut.id()));
            Moves {
                offsets: offsets.unwrap_or_default(),
                field,
                cut,
                tiles: by_cell,
            }
        });
        Parts {
            cells,
            moves,
            low: HashSet::new(),
            within,
            image,
        }
    }

    /// The cells the window's image is made of.
    pub(super) fn shown(&self) -> impl Iterator<Item = &PictureCell> {
        (self.cells.iter()).filter(|cell| meets(cell.region, self.image))
    }

    /// The part of a cell a composite is made of now, `None` while nothing of it can be shown.
    pub(super) fn part(&self, cell: &PictureCell) -> Option<Part> {
        let Some(moves) = &self.moves else {
            return Some(Part {
                region: cell.region,
                k: cell.key.k,
            });
        };
        // A field on a cut the treatment no longer holds (Staggered cut off, another die ink) is
        // not recomposed: without its cut the copies would overlap by the die's reach. Its
        // pictures stand until the new pass comes.
        if moves.field.cut().is_some() && moves.cut.is_none() {
            return None;
        }
        let held = |cell: (u32, u32)| moves.tiles.get(&cell).map(|tile| tile.key.k);
        let Moves { offsets, field, .. } = moves;
        part(cell.region, self.within, self.image, offsets, field, &held)
    }

    /// Whether a held cell's composite is still to be made: it has none, or one that does not hold
    /// the part there is now, for a neighbor came, or one of a lower k, for a sharp neighbor took a
    /// quick one's place. One that holds more than the part stands.
    pub(super) fn owed<T>(
        &self,
        tile: &PictureCell,
        map: &HashMap<TileKey, Arc<Composite<T>>>,
    ) -> bool {
        let made = map.get(&tile.key);
        if made.is_some_and(|made| (made.region, made.k) == (tile.region, tile.key.k)) {
            return false;
        }
        self.part(tile).is_some_and(|part| {
            made.is_none_or(|made| made.k < part.k || !contains(made.region, part.region))
        })
    }

    /// Whether none of the image's cells is owed a composite. An image made before would have white
    /// strips, and would never be made again, its key being the same.
    pub(super) fn done<T>(&self, map: &HashMap<TileKey, Arc<Composite<T>>>) -> bool {
        !self.shown().any(|cell| self.owed(cell, map))
    }
}

fn pixels(key: &ShownKey) -> usize {
    key.region.width as usize * key.region.height as usize * 4
}

/// A composite job to start: the purpose, the inks covering, the inks composed, the cells, the
/// fold kept.
type Wanted = (Purpose, ShownInks, ShownInks, Asked, Vec<String>);

/// The cells of a composite job to start: held ones, or those to look at for a stand-in.
enum Asked {
    Held(Vec<PictureCell>),
    Stand(Vec<(u32, u32)>),
}

/// The cells of a composite job: held ones, each with the part made, or those it looks at itself
/// for a stand-in among the finer tiles in memory, which no interface thread lists.
pub(super) enum Cells {
    Held(Vec<(PictureCell, Part)>),
    Stand(TileCache, Standing),
}

impl std::convert::From<Vec<(PictureCell, Part)>> for Cells {
    fn from(cells: Vec<(PictureCell, Part)>) -> Cells {
        Cells::Held(cells)
    }
}

impl Cells {
    /// The cells to compose, and how many were looked at for them.
    fn taken(
        self,
        render: &dyn Render,
        document: &Document,
    ) -> Result<(Vec<(PictureCell, Part)>, usize), DrawError> {
        let (cache, Standing { of, rough, cells }) = match self {
            Cells::Held(cells) => return Ok((cells, 0)),
            Cells::Stand(cache, standing) => (cache, standing),
        };
        let (page, ppi, drawn, ceiling) = of;
        let asked = (cells.as_slice(), COMPOSITE_BATCH);
        let (found, looked) = finer(
            &cache,
            render,
            document,
            (page, ppi),
            &drawn,
            (ceiling, rough),
            asked,
        )?;
        let cell = |finer: Finer| {
            let (key, region) = (finer.key(), finer.region());
            let from = From::Finer(Box::new(finer));
            (PictureCell { key, region, from }, Part { region, k: key.k })
        };
        Ok((found.into_iter().map(cell).collect(), looked))
    }
}

/// The inks of a composite job: the list covering the tiles, the set composed from
/// the covered tiles, for a base job the fold whose covered planes it keeps, and what the
/// window's tool makes of them: the shift, the print, the marks.
pub(super) struct Shown {
    pub covering: ShownInks,
    pub composed: ShownInks,
    pub fold: Vec<String>,
    pub treatment: Option<Arc<Treatment>>,
    /// The inks that judge a place drawn for the layout's faults:
    /// the page's but the technical ones, shown or hidden. They change only with an ink's kind, which
    /// raises the composite generation.
    pub printing: Vec<String>,
    /// An extension's areas, over the marking.
    pub areas: Option<AreaWork>,
    /// The outlines of a window in a mode, laid last.
    pub wire: Option<Arc<Wire>>,
    /// The page's comments, right over the artwork; none where none is drawn.
    pub comments: Option<Arc<Over>>,
    /// The weight of lines the cells' tiles were asked with.
    pub weight: LineWeight,
}

/// The look of the layout's faults: an overlap in the seam lines' color, a gap in its
/// half tint, each channel halfway to white; every other pixel as it is.
fn fault_look(color: [u8; 3]) -> Look {
    let mut colors = [None; 256];
    let half = color.map(|c| c + (255 - c) / 2);
    for (byte, color) in [(OVERLAP, color), (GAP, half)] {
        if let Some(slot) = colors.get_mut(usize::from(byte)) {
            *slot = Some(color);
        }
    }
    Look::table(colors, 100)
}

/// Whether two regions of a raster share a pixel.
pub(super) fn meets(a: Region, b: Region) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

/// The box of cells as a region of the raster.
fn cells_region(cells: &[(u32, u32)], raster: (u32, u32)) -> Option<Region> {
    let low = cells.iter().copied().min_by_key(|&(c, r)| (r, c))?;
    let (c0, r0) = cells
        .iter()
        .fold(low, |(c0, r0), &(c, r)| (c0.min(c), r0.min(r)));
    let (c1, r1) = cells
        .iter()
        .fold((c0, r0), |(c1, r1), &(c, r)| (c1.max(c), r1.max(r)));
    let (from, to) = (tile_region(c0, r0, raster), tile_region(c1, r1, raster));
    Some(Region {
        x: from.x,
        y: from.y,
        width: to.x + to.width - from.x,
        height: to.y + to.height - from.y,
    })
}

/// The end of a composite job at a tile refused.
pub(super) fn refused_tile(error: DrawError) -> JobError {
    match error {
        DrawError::Canceled => JobError::Stopped,
        error => JobError::Failed(draw_error(&error)),
    }
}

/// One tile as the page shows it, in the window, in small or in an extension's
/// picture: on the substrate, by `simulate` where the Simulation mode mixes its levels,
/// else covered by `covering` and composed of `composed`. One ink in black does not lay, and has no
/// levels here. A smoothed tile is composed with its ring and cropped, so that an edge at its border
/// is as in one piece. All of that is in the words of the wide RGB; then the tile goes
/// to sRGB, once, and last the lines of a page of lines alone are mixed with the ground's color,
/// as those of the `weight` the tile was asked with: its file does not tell it.
pub(super) fn compose_lined(
    render: &dyn Render,
    document: &Document,
    printed: &Tile,
    inks: (&ShownInks, &ShownInks),
    weight: LineWeight,
) -> Result<Composite, JobError> {
    let covering = inks.0;
    let lays = !covering.black;
    let words = match lays.then(|| printed.with_ring(covering)).flatten() {
        Some(larger) => {
            let (words, _) = compose_whole(render, document, &larger, inks, lays)?;
            // First, so that no pixel of the ring goes to sRGB.
            words.crop(printed)
        }
        None => compose_whole(render, document, printed, inks, lays)?.0,
    };
    let mut composite = words.srgb();
    if let Some(lines) = &printed.lines {
        let mut grounds = Vec::with_capacity(2);
        for ground in printed.grounds(covering.substrate.kind) {
            let (ground, _) = compose_whole(render, document, &ground, inks, lays)?;
            grounds.extend(ground.srgb().rgba.first_chunk().copied());
        }
        let Region { x, y, width, .. } = printed.region;
        let (rgba, share) = (&mut composite.rgba, &lines.share);
        lines_over(printed.region, share, &grounds, rgba, (x, y), width, weight);
    }
    Ok(composite)
}

/// [`compose_lined`] of a tile whose weight of lines is not scaled: of any picture but the view's own
/// and its ground.
pub(super) fn compose_tile(
    render: &dyn Render,
    document: &Document,
    printed: &Tile,
    inks: (&ShownInks, &ShownInks),
) -> Result<Composite, JobError> {
    compose_lined(render, document, printed, inks, LineWeight::default())
}

/// A tile as [`compose_tile`] has it, the lines in their whole inks, in words of the wide RGB; and
/// the covered tile, where anything covers. A trial's base does not lay either (`lays`).
fn compose_whole(
    render: &dyn Render,
    document: &Document,
    printed: &Tile,
    (covering, composed): (&ShownInks, &ShownInks),
    lays: bool,
) -> Result<(Composite<u16>, Option<Covered>), JobError> {
    if lays
        && let Some(composite) =
            simulate(render, document, printed, covering).map_err(refused_tile)?
    {
        return Ok((composite, None));
    }
    let covered = cover(printed, covering);
    let laid = covered.as_ref().map_or(printed, |c| c.tile());
    let mut composite = (render.composite(document, laid, composed)).map_err(refused_tile)?;
    if lays {
        let beneath = Beneath {
            share: covered.as_ref().and_then(Covered::share),
            substrate: &covering.substrate,
            back: covering.back,
        };
        on_substrate(&mut composite.rgba, printed.region, &beneath);
        even_covered(&mut composite.rgba, printed, covered.as_ref(), covering);
    }
    Ok((composite, covered))
}

/// A trial's base of a tile: its composite in words, the planes the apply lays over it, and in the
/// Simulation mode the levels, where the tile has a need of them.
pub(super) fn trial_base(
    render: &dyn Render,
    document: &Document,
    printed: Arc<Tile>,
    (covering, composed): (&ShownInks, &ShownInks),
    fold: &[String],
) -> Result<(Composite<u16>, FoldPlanes, Option<TrialLevels>), JobError> {
    let levels =
        trial_levels(render, document, &printed, covering, composed, fold).map_err(refused_tile)?;
    let (composite, covered, levels) = match levels {
        Some((last, covered, levels)) => (last, covered, Some(levels)),
        None => {
            let inks = (covering, composed);
            let (composite, covered) = compose_whole(render, document, &printed, inks, false)?;
            (composite, covered, None)
        }
    };
    let planes = match covered {
        Some(covered) => {
            let fold: Vec<&str> = fold.iter().map(String::as_str).collect();
            FoldPlanes::Covered(covered.keep(&fold))
        }
        None => FoldPlanes::Tile(printed),
    };
    Ok((composite, planes, levels))
}

/// The bases of the grounds of a tile with lines, by the code of its own.
pub(super) fn ground_bases(
    render: &dyn Render,
    document: &Document,
    printed: &Tile,
    inks: (&ShownInks, &ShownInks),
    fold: &[String],
) -> Result<Vec<GroundBase>, JobError> {
    let grounds = printed.grounds(inks.0.substrate.kind).into_iter();
    let one = |ground| {
        let (base, planes, levels) = trial_base(render, document, Arc::new(ground), inks, fold)?;
        Ok(GroundBase {
            base,
            planes,
            levels,
        })
    };
    grounds.map(one).collect()
}

/// What a trial's move lays over a base: the colors of the fold's inks by their tints and, in the Simulation
/// mode, the opacities, on the substrate by the tile's share.
pub(super) struct Move<'a> {
    pub fold: Vec<(&'a str, OwnColor)>,
    pub opacities: Vec<(&'a str, u8)>,
    pub substrate: &'a Substrate,
    pub back: bool,
}

impl Move<'_> {
    /// The move over one tile's base, in a band `width` pixels wide from `at`.
    fn lay(
        &self,
        base: &Composite<u16>,
        (planes, levels): (&FoldPlanes, Option<&TrialLevels>),
        band: &mut [u8],
        at: (u32, u32),
        width: u32,
    ) {
        let (fold, tile) = (self.fold.as_slice(), planes.tile());
        let beneath = Beneath {
            share: planes.share(),
            substrate: self.substrate,
            back: self.back,
        };
        match levels {
            Some(levels) => {
                let opacities = &self.opacities;
                apply_levels(
                    base, levels, tile, fold, opacities, &beneath, band, at, width,
                );
            }
            None => apply_trial(base, tile, fold, &beneath, band, at, width),
        }
    }

    /// The ground's colors under the move, in the order of [`Tile::grounds`].
    pub(super) fn grounds(&self, bases: &[GroundBase]) -> Vec<[u8; 3]> {
        let one = |ground: &GroundBase| {
            let mut pixel = [u8::MAX; 4];
            let Region { x, y, .. } = ground.base.region;
            let of = (&ground.planes, ground.levels.as_ref());
            self.lay(&ground.base, of, &mut pixel, (x, y), 1);
            let [r, g, b, _] = pixel;
            [r, g, b]
        };
        bases.iter().map(one).collect()
    }

    /// The move over the base of one tile, its lines mixed with `grounds` as those
    /// of the weight the tile was asked with.
    pub(super) fn over(
        &self,
        base: &Composite<u16>,
        (planes, levels): (&FoldPlanes, Option<&TrialLevels>),
        (grounds, weight): (&[[u8; 3]], LineWeight),
        band: &mut [u8],
        at: (u32, u32),
        width: u32,
    ) {
        self.lay(base, (planes, levels), band, at, width);
        let tile = planes.tile();
        if let Some(lines) = &tile.lines {
            let share = &lines.share;
            lines_over(tile.region, share, grounds, band, at, width, weight);
        }
    }
}

/// The composite job: the part of each cell with its inks where they stand, where the window's tool
/// shifts them by `moves`, else the tile itself, or for a stand-in, chosen here, the finer
/// tiles reduced; as the print has it, where the tool prints;
/// `render.composite` of it covered by `cover` (or of the tile itself when nothing is
/// covered), then the substrate laid under it by the covered tile's share,
/// both by `simulate` where the
/// Simulation mode mixes the tile's levels, and with a marking its
/// places, by the tile's own planes, marked last, the tiles split by
/// scoped threads over the job's grant from the process's budget; a stop is seen between
/// tiles. A base job keeps each tile's fold planes, with their share, beside its base, and the
/// tile's mask, its base left unmarked for the apply to mark; so are an extension's areas, filled
/// before the cells are composed, and the layout's faults. In a mode with outlines they
/// are laid last, a base keeping them for the apply; a refused query
/// of a cell's leaves it without them, told. With the timing log on (`timed`),
/// its threads read their priority classes until the log's `threads` line is written.
///
pub(super) fn composite_job(
    render: Arc<dyn Render>,
    document: Document,
    cells: impl Into<Cells>,
    moves: Option<Moves>,
    shown: Shown,
    purpose: Purpose,
    timed: bool,
) -> Job {
    let cells = cells.into();
    Job::new(move |stop| {
        let started = Instant::now();
        let cancel = Cancel::new();
        let flag = cancel.clone();
        stop.on_stop(move || flag.cancel());
        let cancel = &cancel;
        let taken = cells.taken(render.as_ref(), &document);
        let (cells, looked) = taken.map_err(|error| match error {
            DrawError::Canceled => JobError::Stopped,
            error => JobError::Failed(draw_error(&error)),
        })?;
        let budget = Budget::process();
        let grant = budget.job(budget.threads());
        let taken = ifpdf_view_drawing::work::last_grant();
        let per = cells.len().div_ceil(grant.threads().max(1)).max(1);
        let keep = purpose.keeps();
        // under a repeat, the outlines of each page raster cell the field reads,
        // made once over the job's grant, then read through the field as the planes are.
        let refused = Mutex::new(None);
        let field_masks = match (&shown.wire, moves.as_ref()) {
            (Some(wire), Some(moves)) if moves.field.repeats() => {
                let parts = cells.iter().map(|(_, part)| part.region);
                let of = (&**wire, render.as_ref(), &document);
                moves.masks(parts, of, (grant.threads(), cancel), &refused)?
            }
            _ => HashMap::new(),
        };
        let laid = shown.areas.as_ref().and_then(|areas| areas.laid.as_ref());
        let filled = (laid)
            .map(|laid| {
                let of = (render.as_ref(), &document);
                let filled =
                    Filled::of(laid, of, &cells, moves.as_ref(), (grant.threads(), cancel));
                filled.map(|filled| (laid, filled))
            })
            .transpose()?;
        /// A cell's picture, with whether it is whole, at its own tile's k and with the comments it
        /// is to have; or its base with what
        /// the apply takes.
        enum Made {
            Shown(Composite, bool),
            Base(Composite<u16>, Box<Fold>),
        }
        type Chunk = Result<Vec<Made>, JobError>;
        // The threads' priority classes, for the log's `threads` line.
        let read_classes = timed && crate::timing::classes_wanted();
        let classes = std::sync::Mutex::new(Vec::new());
        let chunks: Vec<Chunk> = std::thread::scope(|scope| {
            let handles: Vec<_> = cells
                .chunks(per)
                .zip((0..).step_by(per))
                .map(|(chunk, start)| {
                    let (render, document, shown) = (&render, &document, &shown);
                    let (refused, field_masks, filled) = (&refused, &field_masks, &filled);
                    let moves = moves.as_ref();
                    let classes = &classes;
                    scope.spawn(move || {
                        if read_classes && let Some(class) = crate::timing::thread_class() {
                            classes
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .push(class);
                        }
                        let mut out = Vec::with_capacity(chunk.len());
                        for ((held, part), at) in chunk.iter().zip(start..) {
                            if stop.is_stopped() {
                                return Err(JobError::Stopped);
                            }
                            let tile = match (moves, &held.from) {
                                (_, From::Finer(finer)) => Arc::new(finer.reduce()),
                                (Some(moves), _) => {
                                    Arc::new(moves.tile(held.key, part, &shown.covering))
                                }
                                (None, From::Tile(tile)) => Arc::clone(tile),
                                (None, From::Field) => continue,
                            };
                            let tile = &tile;
                            let treatment = shown.treatment.as_deref();
                            let printed = treatment
                                .and_then(|treatment| treatment.print.as_ref())
                                .and_then(|by| print(tile, &shown.covering, &by.print))
                                .map_or_else(|| Arc::clone(tile), Arc::new);
                            let inks = (&shown.covering, &shown.composed);
                            let (render, fold) = (&**render, shown.fold.as_slice());
                            let (mut composite, kept) = if keep {
                                let grounds = ground_bases(render, document, &printed, inks, fold)?;
                                let (composite, planes, levels) =
                                    trial_base(render, document, printed, inks, fold)?;
                                (None, Some((composite, planes, levels, grounds)))
                            } else {
                                let weight = shown.weight;
                                let made = compose_lined(render, document, &printed, inks, weight)?;
                                (Some(made), None)
                            };
                            // The page's comments, right over the artwork; a base keeps them for
                            // the apply. A composite without a cell's own layer is not its last.
                            let (comments, settled) = (shown.comments.as_ref())
                                .map_or((None, true), |over| over.cell(&held.key));
                            if let Some(composite) = &mut composite
                                && let Some(comments) = &comments
                            {
                                let Region { x, y, width, .. } = tile.region;
                                comments.lay(tile.region, &mut composite.rgba, (x, y), width);
                            }
                            // the artwork faded under View's marks,
                            // with or without the outlines; a base keeps it for the apply.
                            let fade = (shown.wire.as_deref()).map(|wire| wire.artwork);
                            if let Some(composite) = &mut composite
                                && let Some(artwork) = fade
                            {
                                let Region { x, y, width, .. } = tile.region;
                                let rgba = &mut composite.rgba;
                                fade_over(tile.region, artwork, rgba, (x, y), width);
                            }
                            let marked = treatment
                                .and_then(|treatment| treatment.marking.as_ref())
                                .map(|marking| (marking.marks.mask(tile), marking.look));
                            if let Some(composite) = &mut composite
                                && let Some((mask, look)) = &marked
                            {
                                let Region { x, y, width, .. } = tile.region;
                                mark_over(
                                    tile.region,
                                    mask,
                                    look,
                                    &mut composite.rgba,
                                    (x, y),
                                    width,
                                );
                            }
                            // an extension's areas over the marking, the
                            // artwork faded on any page; a base keeps them for the apply.
                            let areas = shown.areas.as_ref().map(|areas| FoldAreas {
                                artwork: areas.artwork,
                                layer: (filled.as_ref())
                                    .and_then(|(laid, filled)| filled.layer(laid, at, part, moves)),
                            });
                            if let Some(composite) = &mut composite
                                && let Some(areas) = &areas
                            {
                                let Region { x, y, width, .. } = tile.region;
                                areas.lay(tile.region, &mut composite.rgba, (x, y), width);
                            }
                            // The layout's faults over the check's marking, while they are shown.
                            //
                            let faulty = (treatment.and_then(|of| of.repeat.as_ref()))
                                .and_then(|repeat| repeat.faults)
                                .zip(moves);
                            let faults = faulty
                                .map(|(color, moves)| {
                                    (moves.faults(part, &shown.printing), fault_look(color))
                                })
                                .filter(|(mask, _)| mask.iter().any(|byte| *byte != 0));
                            if let Some(composite) = &mut composite
                                && let Some((mask, look)) = &faults
                            {
                                let Region { x, y, width, .. } = tile.region;
                                let rgba = &mut composite.rgba;
                                mark_over(tile.region, mask, look, rgba, (x, y), width);
                            }
                            // the outlines over all, in the page raster's
                            // pixels; a base keeps them for the apply.
                            let outlines = match (&shown.wire, moves) {
                                (None, _) => None,
                                (Some(_), Some(moves)) if moves.field.repeats() => {
                                    let names = [OUTLINES.to_owned()];
                                    let mut read = moves.planes(part, &names, field_masks);
                                    Some(read.pop().unwrap_or_default())
                                }
                                (Some(wire), _) => {
                                    let of = (&**wire, render, document);
                                    let at = (held.key, tile.region);
                                    outline_mask(of, at, cancel, refused)?
                                }
                            };
                            if let Some(composite) = &mut composite
                                && let Some(mask) = &outlines
                            {
                                let Region { x, y, width, .. } = tile.region;
                                let rgba = &mut composite.rgba;
                                outline_over(tile.region, mask, rgba, (x, y), width);
                            }
                            if let Some(mut composite) = composite {
                                composite.k = part.k;
                                let whole = settled
                                    && (composite.region, composite.k) == (held.region, held.key.k);
                                out.push(Made::Shown(composite, whole));
                            }
                            if let Some((mut base, planes, levels, grounds)) = kept {
                                base.k = part.k;
                                let fold = Fold {
                                    planes,
                                    levels,
                                    grounds,
                                    comments,
                                    marked,
                                    areas,
                                    faults,
                                    fade,
                                    outlines,
                                    weight: shown.weight,
                                };
                                out.push(Made::Base(base, Box::new(fold)));
                            }
                        }
                        Ok(out)
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| {
                    handle.join().unwrap_or_else(|payload| {
                        Err(JobError::Panicked(panic_message(payload.as_ref())))
                    })
                })
                .collect()
        });
        drop(grant);
        let mut composites = Vec::with_capacity(cells.len());
        let (mut bases, mut folds) = (Vec::new(), Vec::new());
        for chunk in chunks {
            for made in chunk? {
                match made {
                    Made::Shown(composite, whole) => composites.push((composite, whole)),
                    Made::Base(base, fold) => {
                        folds.push((base.key, *fold));
                        bases.push(base);
                    }
                }
            }
        }
        let log = CallLog {
            start: Some(started),
            end: Some(Instant::now()),
            grant: taken,
            composites: Some(composites.len() + bases.len()),
            took: Some(started.elapsed()),
            classes: Some(
                classes
                    .into_inner()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            )
            .filter(|classes| !classes.is_empty()),
            ..CallLog::default()
        };
        let refused = refused
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(Box::new(Composed {
            purpose,
            composites,
            bases,
            looked,
            folds,
            refused,
            took: started.elapsed(),
            log,
        }))
    })
}

/// A trial's move into `image`: its rows split into bands of one tile row each, the bands
/// split by scoped threads over the job's grant from the process's budget, each band
/// the `apply_trial` of every tile meeting it, or of one with levels their `apply_levels` by the
/// `opacities` of the inks, on `substrate` by each tile's share,
/// its lines mixed with the ground's color under the same move,
/// then, with a marking, the tile's places marked over it, an extension's areas,
/// the layout's faults,
/// and in a mode its outlines.
fn apply_bands(
    image: &mut ViewImage,
    pairs: &[(Arc<Fold>, Arc<Composite<u16>>)],
    fold: Vec<(&str, OwnColor)>,
    opacities: &[(String, u8)],
    substrate: &Substrate,
    back: bool,
) {
    let width = image.region.width;
    let origin = (image.region.x, image.region.y);
    let band_bytes = (TILE_SIDE as usize * width as usize * 4).max(4);
    let made = Move {
        fold,
        opacities: (opacities.iter())
            .map(|(name, opacity)| (name.as_str(), *opacity))
            .collect(),
        substrate,
        back,
    };
    let pairs: Vec<_> = (pairs.iter())
        .map(|(kept, base)| (kept, base, made.grounds(&kept.grounds)))
        .collect();
    let budget = Budget::process();
    let grant = budget.job(budget.threads());
    let mut bands: Vec<(usize, &mut [u8])> =
        image.rgba.chunks_mut(band_bytes).enumerate().collect();
    let per = bands.len().div_ceil(grant.threads().max(1)).max(1);
    std::thread::scope(|scope| {
        for group in bands.chunks_mut(per) {
            let (made, pairs) = (&made, &pairs);
            scope.spawn(move || {
                for (index, band) in group.iter_mut() {
                    let top = origin.1 + TILE_SIDE * *index as u32;
                    let rows = (band.len() / (width.max(1) as usize * 4)) as u32;
                    for (kept, base, grounds) in pairs {
                        let region = kept.planes.tile().region;
                        if region.y >= top + rows || region.y + region.height <= top {
                            continue;
                        }
                        let of = (&kept.planes, kept.levels.as_ref());
                        let grounds = (grounds.as_slice(), kept.weight);
                        made.over(base, of, grounds, band, (origin.0, top), width);
                        if let Some(comments) = &kept.comments {
                            comments.lay(region, band, (origin.0, top), width);
                        }
                        // the order of the composite job, the fading under the marks.
                        if let Some(artwork) = kept.fade {
                            fade_over(region, artwork, band, (origin.0, top), width);
                        }
                        if let Some((mask, look)) = &kept.marked {
                            mark_over(region, mask, look, band, (origin.0, top), width);
                        }
                        if let Some(areas) = &kept.areas {
                            areas.lay(region, band, (origin.0, top), width);
                        }
                        if let Some((mask, look)) = &kept.faults {
                            mark_over(region, mask, look, band, (origin.0, top), width);
                        }
                        // the outlines last, as the composite job lays them.
                        if let Some(mask) = &kept.outlines {
                            outline_over(region, mask, band, (origin.0, top), width);
                        }
                    }
                }
            });
        }
    });
    drop(grant);
}

impl Session {
    /// A need's first job is about to be asked: its `need`
    /// line, with why it was asked against the held need.
    fn need_line(&mut self, window: WindowId, need: &Need) {
        let Some(view) = self.views.get(&window) else {
            return;
        };
        let why = match &view.held {
            None => "start",
            Some(held) if held.need.page != need.page => "page",
            Some(held) if held.need.ppi != need.ppi => "ppi",
            Some(held) if held.need.drawn != need.drawn => "layers",
            Some(held) if !contains(held.need.region, need.visible) => "region",
            Some(held) if held.quick && !need.quick(view.ceiling()) => "full",
            Some(_) => "lost",
        };
        let call = view
            .document
            .and_then(|id| self.documents.get(&id))
            .and_then(|open| {
                open.marks
                    .mark(self.call_rule, need.pass(), need.visible, need.field.raster)
            });
        // What the mark rests on: under a fixed rule nothing is said.
        let by = match call {
            Some((_, MarkBy::Own)) => Some("own"),
            Some((_, MarkBy::Carried)) => Some("carried"),
            Some((_, MarkBy::Rule)) | None => None,
        };
        let call = call.map(|(mark, _)| mark);
        let mark = call.map(|mark| match mark {
            CallMark::Whole => Value::Code("whole"),
            CallMark::Blocks(side) => side.into(),
        });
        let quick = need.quick(view.ceiling());
        let mut detail = vec![
            ("page", need.page.into()),
            ("ppi", need.ppi.into()),
            ("quick", quick.into()),
            ("max_k", need.max_k.into()),
            ("region", need.region.into()),
            ("visible", need.visible.into()),
            ("raster", need.field.raster.into()),
        ];
        if need.rough {
            detail.push(("rough", true.into()));
        }
        if let Some(mark) = mark {
            detail.push(("mark", mark));
        }
        if let Some(by) = by {
            detail.push(("mark_by", Value::Code(by)));
        }
        self.need_started(window, why, detail, (quick, call));
    }
}

#[cfg(test)]
#[path = "mix_tests.rs"]
mod mix_tests;
