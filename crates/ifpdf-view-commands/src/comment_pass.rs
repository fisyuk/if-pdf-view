//! The comments drawn over the page: one more pass in a window's
//! one engine slot, once its own full picture is shown. It has the engine draw the cells the
//! comments touch a second time, with them, and makes a layer of each ([`CommentLayer`]); the
//! composite job lays it on the artwork. A page without comments starts nothing, and holds nothing.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use ifpdf_host::Cancel;
use ifpdf_view_browse::{COMMENTS, CommentsRefused, comments_on_page};
use ifpdf_view_document::Document;
use ifpdf_view_document::comments::{Comments, OnPage};
use ifpdf_view_drawing::work::Budget;
use ifpdf_view_drawing::{
    CommentArea, CommentLayer, DrawError, Drawn, Kept, MARGIN, PlatesRequest, ROUGH_K, Region,
    Render, ShownInks, Tile, TileCache, TileKey, center_out, comment_regions, lookup,
    render_missing, tile_cells, tile_region,
};

use super::comments::CommentsState;
use super::schedule::{
    COMPOSITE_BATCH, compose_tile, plates_request, raise_cells, raise_composite,
};
use super::timing::CallLog;
use super::{Kind, Running, Session, View, WindowId, draw_error, guarded};
use crate::error::Error;
use crate::jobs::{Job, JobError, JobResult, Jobs, panic_message};
use crate::view::{COMPOSITES_KEPT_BYTES, DocumentId, DrawState};

/// The bytes of a view's layers over which those of no cell it shows go.
pub(crate) const COMMENT_LAYER_BYTES: u64 = 64 << 20;

/// The places of a page's comments at one ppi.
#[derive(Clone, Debug)]
struct Places {
    raster: (u32, u32),
    regions: Arc<Vec<Region>>,
    /// The cells they touch.
    cells: Arc<HashSet<(u32, u32)>>,
}

/// The comments over what a view shows. All of it is of one page, and goes with it.
#[derive(Clone, Debug, Default)]
pub(crate) struct CommentLayers {
    of: Option<(DocumentId, usize)>,
    /// The comments are shown and read.
    on: bool,
    /// Where the page has them, as its reader says; none while they are not shown.
    on_page: Option<Arc<OnPage>>,
    /// They are, and the page as it is shown takes some.
    laid: bool,
    /// By ppi; none before the engine told where the comments are.
    places: HashMap<u32, Places>,
    /// The layers of the cells, by the key of the tile without comments.
    own: HashMap<TileKey, Arc<CommentLayer>>,
    /// The layers of all the page's cells at one ppi: stretched, they stand in for a cell's own.
    set: Option<Vec<Arc<CommentLayer>>>,
    /// The page with its comments was refused, drawn so ([`Drawn::options`]), and why.
    refused: Option<(u64, CommentsRefused)>,
    pub generation: u64,
    pub in_flight: bool,
}

impl CommentLayers {
    /// One with nothing in it, whose number goes on from `old`'s: a job of that one is dropped.
    pub(crate) fn after(old: &CommentLayers) -> CommentLayers {
        CommentLayers {
            generation: old.generation + 1,
            ..CommentLayers::default()
        }
    }

    /// Its job's result, if one is in flight, is to be thrown away.
    pub(crate) fn stop(&mut self) {
        self.generation += 1;
        self.in_flight = false;
    }

    /// The page is shown at another angle: what lies by its raster goes.
    pub(crate) fn turn(&mut self) {
        self.places.clear();
        self.set = None;
    }

    /// The layers held.
    pub(crate) fn layers(&self) -> impl Iterator<Item = &Arc<CommentLayer>> {
        self.own.values().chain(self.set.iter().flatten())
    }

    /// The cells with a layer of their own at `ppi`.
    #[cfg(test)]
    pub(crate) fn cells(&self, ppi: u32) -> HashSet<(u32, u32)> {
        let of_ppi = self.own.keys().filter(|key| key.ppi == ppi);
        of_ppi.map(|key| (key.column, key.row)).collect()
    }

    fn holds(&self) -> bool {
        self.set.is_some() || !self.own.is_empty()
    }

    fn lays(&self, options: u64) -> bool {
        let refused = (self.refused.as_ref()).is_some_and(|(drawn, _)| *drawn == options);
        self.laid && !refused
    }

    /// Whether the composite of a cell made now is its last: its own layer is there, or no comment
    /// touches it.
    fn settled(&self, key: &TileKey) -> bool {
        self.own.contains_key(key)
            || (self.places.get(&key.ppi))
                .is_some_and(|places| !places.cells.contains(&(key.column, key.row)))
    }

    /// Lets go of the layers of no cell of `pinned`, the farthest from `visible` first, while all
    /// together are over `limit`. The page's whole set stays.
    fn trim(&mut self, pinned: &HashSet<TileKey>, visible: Region, limit: u64) {
        let set: HashSet<_> = (self.set.iter().flatten()).map(Arc::as_ptr).collect();
        let alone = |layer: &Arc<CommentLayer>| !set.contains(&Arc::as_ptr(layer));
        let of_set: u64 = self.set.iter().flatten().map(|layer| layer.bytes()).sum();
        let own = self.own.values().filter(|layer| alone(layer));
        let mut held = of_set + own.map(|layer| layer.bytes()).sum::<u64>();
        if held <= limit {
            return;
        }
        let apart = |from: u32, side: u32, other: u32, length: u32| {
            let after = from.saturating_sub(other.saturating_add(length));
            u64::from(after.max(other.saturating_sub(from.saturating_add(side))))
        };
        let mut others: Vec<(u64, TileKey)> = (self.own.iter())
            .filter(|(key, layer)| !pinned.contains(key) && alone(layer) && !layer.is_empty())
            .filter_map(|(key, _)| {
                let raster = self.places.get(&key.ppi)?.raster;
                let cell = tile_region(key.column, key.row, raster);
                let x = apart(cell.x, cell.width, visible.x, visible.width);
                let y = apart(cell.y, cell.height, visible.y, visible.height);
                Some((x * x + y * y, *key))
            })
            .collect();
        others.sort_by_key(|(far, key)| (*far, key.row, key.column));
        while held > limit
            && let Some((_, key)) = others.pop()
        {
            held -= self.own.remove(&key).map_or(0, |layer| layer.bytes());
        }
    }
}

/// The layers a composite job lays: a cell's own, else what stands in for it.
#[derive(Debug)]
pub(crate) struct Over {
    /// None while the engine has not told where the comments are.
    places: Option<Places>,
    own: HashMap<TileKey, Arc<CommentLayer>>,
    stretched: Vec<Arc<CommentLayer>>,
}

/// The layers over one cell.
#[derive(Debug)]
pub(crate) struct FoldComments {
    raster: (u32, u32),
    layers: Vec<Arc<CommentLayer>>,
}

impl FoldComments {
    /// Lays them on `region` of `rgba`, rows of `width` pixels whose top left is `origin`.
    pub fn lay(&self, region: Region, rgba: &mut [u8], origin: (u32, u32), width: u32) {
        for layer in &self.layers {
            layer.lay(region, self.raster, rgba, origin, width);
        }
    }
}

impl Over {
    /// What lies over the cell `key`, none where nothing does; and whether that is the last there is
    /// to come.
    pub fn cell(&self, key: &TileKey) -> (Option<FoldComments>, bool) {
        let Some(places) = &self.places else {
            return (None, false);
        };
        if !places.cells.contains(&(key.column, key.row)) {
            return (None, true);
        }
        let over = |layers: Vec<Arc<CommentLayer>>| {
            let layers: Vec<_> = layers.into_iter().filter(|of| !of.is_empty()).collect();
            let raster = places.raster;
            (!layers.is_empty()).then_some(FoldComments { raster, layers })
        };
        if let Some(own) = self.own.get(key) {
            return (over(vec![Arc::clone(own)]), true);
        }
        let near = (1..=4).find_map(|k| self.own.get(&TileKey { k, ..*key }));
        let layers = near.map_or_else(|| self.stretched.clone(), |own| vec![Arc::clone(own)]);
        (over(layers), false)
    }

    /// One layer over the cell of `key`, for the tests.
    #[cfg(test)]
    pub(crate) fn testing(raster: (u32, u32), key: TileKey, layer: CommentLayer) -> Over {
        Over {
            places: Some(Places {
                raster,
                regions: Arc::default(),
                cells: Arc::new([(key.column, key.row)].into()),
            }),
            own: [(key, Arc::new(layer))].into(),
            stretched: Vec::new(),
        }
    }
}

/// Where the engine's answer puts the comments of a page in its raster at `ppi`: the places of the
/// comments where it names no boxes, and the whole page where these are not all known.
fn places(
    document: &Document,
    (page, ppi, raster): (usize, u32, (u32, u32)),
    area: &CommentArea,
    on_page: &OnPage,
) -> Places {
    let grown = |places: &[[f64; 4]]| -> Vec<[f64; 4]> {
        let grow = |&[left, bottom, right, top]: &[f64; 4]| {
            [left - MARGIN, bottom - MARGIN, right + MARGIN, top + MARGIN]
        };
        places.iter().map(grow).collect()
    };
    let boxes = match (area, on_page) {
        (CommentArea::Boxes(boxes), _) => Some(boxes.clone()),
        (CommentArea::Page, OnPage::Places(places)) => Some(grown(places)),
        (CommentArea::Page, OnPage::None) => Some(Vec::new()),
        (CommentArea::Page, OnPage::NotWhole) => None,
    };
    let whole = Region {
        x: 0,
        y: 0,
        width: raster.0,
        height: raster.1,
    };
    let regions = boxes
        .and_then(|boxes| guarded(|| comment_regions(document, page, ppi, raster, &boxes)).ok())
        .unwrap_or_else(|| vec![whole]);
    let cells = regions
        .iter()
        .filter_map(|region| tile_cells(*region, raster).ok());
    let cells = cells.flatten().collect();
    Places {
        raster,
        regions: Arc::new(regions),
        cells: Arc::new(cells),
    }
}

/// The tiles without comments of one ppi that lack a layer, in the order they are wanted.
struct Lacking {
    ppi: u32,
    raster: (u32, u32),
    tiles: Vec<Arc<Tile>>,
}

/// What a job of the pass brings.
pub(super) struct CommentsDone {
    document: DocumentId,
    page: usize,
    /// Where the comments are, where the job had to ask.
    area: Option<CommentArea>,
    layers: Vec<(TileKey, Arc<CommentLayer>)>,
    /// Why the page with its comments was refused.
    refused: Option<CommentsRefused>,
    pub log: CallLog,
}

impl Session {
    /// Whether the comments of `document` are shown: the extension and its switch on, the comments
    /// read.
    fn comments_shown(&self, document: DocumentId) -> Option<&Arc<Comments>> {
        let kept = self.start_arrangement().extension_settings.get(COMMENTS);
        if !self.extension_on(COMMENTS) || !comments_on_page(kept) {
            return None;
        }
        match self.comments(document)? {
            CommentsState::Ready(comments) => Some(comments),
            _ => None,
        }
    }

    /// Why the comments of the page `window` shows are not drawn.
    pub(crate) fn comments_refused(&self, window: WindowId) -> Option<CommentsRefused> {
        let view = self.view(window)?;
        let layers = &view.comment_layers;
        let (options, reason) = layers.refused.as_ref()?;
        let same = layers.of == view.document.zip(Some(view.page));
        (same && layers.laid && *options == view.drawn().options()).then(|| reason.clone())
    }

    /// Brings what a view holds of comments in line with what it shows now, before anything of it is
    /// asked: another page takes the layers away; the switch raises the picture they are in.
    pub(super) fn settle_comments(&mut self, window: WindowId) {
        let Some(view) = self.views.get(&window) else {
            return;
        };
        let of = view.document.zip(Some(view.page));
        let shown = view.document.and_then(|id| self.comments_shown(id));
        let old = &view.comment_layers;
        let (flies, moved) = (old.in_flight, old.of != of);
        if !moved && shown.is_none() && !old.on {
            return;
        }
        let (on, turned) = (shown.is_some(), old.on != shown.is_some());
        let on_page = if moved || turned {
            shown.map(|comments| Arc::new(comments.on_page(view.page)))
        } else {
            old.on_page.clone()
        };
        let some = (on_page.as_deref()).is_some_and(|on_page| *on_page != OnPage::None);
        let laid = some && !view.lines && view.repetition().is_none();
        let changes = turned || (!moved && old.laid != laid);
        // The composites kept of pages with comments were made without them, or with them.
        let mut bare = HashSet::new();
        if turned
            && let Some(CommentsState::Ready(comments)) =
                view.document.and_then(|id| self.comments(id))
        {
            let pages: HashSet<usize> = view.composites_kept.iter().map(|of| of.key.page).collect();
            bare.extend(
                pages
                    .into_iter()
                    .filter(|page| comments.on_page(*page) == OnPage::None),
            );
        }
        if flies && (moved || !laid) {
            self.stop_comment_layers(window);
        }
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        let layers = &mut view.comment_layers;
        if moved {
            *layers = CommentLayers {
                of,
                generation: layers.generation,
                ..CommentLayers::default()
            };
        }
        (layers.on, layers.laid, layers.on_page) = (on, laid, on_page.clone());
        if changes {
            if layers.holds() {
                raise_composite(view);
            } else {
                view.composites_kept
                    .retain_pinned(|key| bare.contains(&key.page));
            }
        }
        if !laid {
            return;
        }
        let Some((id, page)) = of else {
            return;
        };
        let options = view.drawn().options();
        let mut ppis = vec![view.ppi()];
        ppis.extend(view.ground.held.as_ref().map(|ground| ground.ppi));
        ppis.extend(view.held.as_ref().map(|held| held.need.ppi));
        let layers = &mut view.comment_layers;
        (layers.own).retain(|key, _| key.options == options && ppis.contains(&key.ppi));
        if (layers.refused.as_ref()).is_some_and(|(drawn, _)| *drawn != options) {
            layers.refused = None;
        }
        ppis.extend(view.deeper.ppi());
        let tilted = view.tilted.clone();
        let layers = &mut view.comment_layers;
        layers.places.retain(|ppi, _| ppis.contains(ppi));
        let (Some(area), Some(on_page)) = (self.comments.area(id, page), on_page) else {
            return;
        };
        let Some(open) = self.documents.get(&id) else {
            return;
        };
        let document = tilted.as_ref().unwrap_or(&open.document);
        for ppi in ppis {
            if layers.places.contains_key(&ppi) {
                continue;
            }
            if let Ok(raster) = guarded(|| self.render.raster(document, page, ppi)) {
                let of = (page, ppi, raster);
                let at = places(document, of, area, &on_page);
                layers.places.insert(ppi, at);
            }
        }
    }

    /// Stops the pass of a window: its view asks, or what it draws is not wanted.
    pub(super) fn stop_comment_layers(&mut self, window: WindowId) {
        if let Some(view) = self.views.get_mut(&window)
            && view.comment_layers.in_flight
        {
            view.comment_layers.stop();
            self.stop_jobs(window, Some(Kind::CommentLayers));
        }
    }

    /// What a composite job lays over the artwork at `ppi`; `None` where no comment is drawn. The
    /// deeper zoom takes the window's layers, stretched.
    pub(super) fn comments_over(view: &View, ppi: u32, deeper: bool) -> Option<Arc<Over>> {
        let layers = &view.comment_layers;
        if !layers.lays(view.drawn().options()) {
            return None;
        }
        let whole = || {
            let places = layers.places.get(&view.ppi())?;
            let held = Self::held_now(view)?;
            let mut own = Vec::new();
            for tile in &held.tiles {
                match layers.own.get(&tile.key) {
                    Some(layer) => own.push(Arc::clone(layer)),
                    None if places.cells.contains(&(tile.key.column, tile.key.row)) => return None,
                    None => {}
                }
            }
            Some(own)
        };
        let own = if deeper {
            HashMap::new()
        } else {
            let of_ppi = layers.own.iter().filter(|(key, _)| key.ppi == ppi);
            of_ppi
                .map(|(key, layer)| (*key, Arc::clone(layer)))
                .collect()
        };
        let stretched = (deeper.then(whole).flatten()).or_else(|| layers.set.clone());
        Some(Arc::new(Over {
            places: layers.places.get(&ppi).cloned(),
            own,
            stretched: stretched.unwrap_or_default(),
        }))
    }

    /// Whether the pass goes before the work at rest: it is in flight or may start now.
    pub(super) fn comments_go(&self, window: WindowId) -> bool {
        (self.views.get(&window)).is_some_and(|view| view.comment_layers.in_flight)
            || self.comments_lacking(window, false).is_some()
    }

    /// What the pass would ask now: the tiles that lack a layer, the ground's first, then the held
    /// need's from the middle of what is seen; `None` where nothing is lacking or the view has work of
    /// its own. Unless asked `now`, a picture still to be made is no such work: what goes after the
    /// pass waits for both.
    fn comments_lacking(&self, window: WindowId, now: bool) -> Option<Vec<Lacking>> {
        let view = self.views.get(&window)?;
        let (layers, drawn) = (&view.comment_layers, view.drawn());
        // The pass is looked at before the view's need, as for the deeper zoom
        // ([`Session::deeper_may`]).
        if !layers.lays(drawn.options())
            || layers.in_flight
            || view.fresh.is_some()
            || view.asks_nothing()
            || view.in_flight.is_some()
            || view.ground.in_flight.is_some()
            || (now && (view.composing.is_some() || Self::image_due(view).is_some()))
            || matches!(view.state, DrawState::Stopped | DrawState::Refused(_))
            || !Self::whole_held(view)
        {
            return None;
        }
        let held = Self::held_now(view).filter(|held| !held.quick)?;
        let known = self.comments.area(view.document?, view.page).is_some();
        let lacks = |tile: &&Arc<Tile>| {
            let key = &tile.key;
            let touched = (layers.places.get(&key.ppi))
                .is_none_or(|places| places.cells.contains(&(key.column, key.row)));
            key.k != ROUGH_K && touched && !layers.own.contains_key(key)
        };
        let mut lacking = Vec::new();
        let ground = view.ground.held.as_ref().filter(|ground| {
            ground.page == view.page && ground.drawn == drawn && !ground.field.repeats()
        });
        if let Some(ground) = ground {
            lacking.push(Lacking {
                ppi: ground.ppi,
                raster: ground.field.sheet,
                tiles: ground.tiles.iter().filter(lacks).cloned().collect(),
            });
        }
        let mut by_cell: HashMap<(u32, u32), &Arc<Tile>> = (held.tiles.iter())
            .filter(lacks)
            .map(|tile| ((tile.key.column, tile.key.row), tile))
            .collect();
        let cells: Vec<_> = by_cell.keys().copied().collect();
        let tiles = center_out(&cells, held.need.visible).into_iter();
        lacking.push(Lacking {
            ppi: held.need.ppi,
            raster: held.need.field.sheet,
            tiles: tiles
                .filter_map(|cell| by_cell.remove(&cell).cloned())
                .collect(),
        });
        lacking.retain(|of| !of.tiles.is_empty());
        if known && lacking.is_empty() {
            return None;
        }
        let quiet = !self.deeper_goes(window) && matches!(self.need(window), Ok(None));
        quiet.then_some(lacking)
    }

    /// Starts the window's next job of the pass; `false` when none starts. Like the box's of the
    /// deeper zoom it stops what is drawn ahead at rest.
    pub(super) fn start_comment_layers(&mut self, window: WindowId, jobs: &Jobs) -> bool {
        let Some(lacking) = self.comments_lacking(window, true) else {
            return false;
        };
        self.stop_searches();
        if self.map_flying() {
            self.stop_maps();
        }
        if let Some(view) = self.views.get_mut(&window)
            && view.around.in_flight
        {
            view.around.stop();
            self.stop_jobs(window, Some(Kind::Around));
        }
        let Some(view) = self.views.get(&window) else {
            return false;
        };
        let Some((id, open)) = (view.document).and_then(|id| Some((id, self.documents.get(&id)?)))
        else {
            return false;
        };
        let Some(on_page) = view.comment_layers.on_page.clone() else {
            return false;
        };
        let (page, drawn) = (view.page, view.drawn());
        let known = self.comments.area(id, page).cloned();
        let document = view.picture_document(&open.document).clone();
        let kept = open.kept.clone();
        let (render, cache) = (Arc::clone(&self.render), self.cache.clone());
        let detail = vec![
            ("page", page.into()),
            ("ppi", view.ppi().into()),
            (
                "cells",
                lacking
                    .iter()
                    .map(|of| of.tiles.len())
                    .sum::<usize>()
                    .into(),
            ),
        ];
        let handle = jobs.spawn(Job::new(move |stop| {
            let cancel = Cancel::new();
            let flag = cancel.clone();
            stop.on_stop(move || flag.cancel());
            let started = Instant::now();
            let mut done = CommentsDone {
                document: id,
                page,
                area: None,
                layers: Vec::new(),
                refused: None,
                log: CallLog::default(),
            };
            let area = match known {
                Some(area) => area,
                None => {
                    let area = match render.comment_area(&document, page, &cancel) {
                        Err(DrawError::Canceled) => return Err(JobError::Stopped),
                        // Its places are known all the same.
                        Err(_) => CommentArea::Page,
                        Ok(area) => area,
                    };
                    done.area = Some(area.clone());
                    area
                }
            };
            let work = Work {
                render: render.as_ref(),
                cache: &cache,
                document: &document,
                kept: &kept,
                drawn: Drawn {
                    comments: true,
                    ..drawn
                },
                cancel: &cancel,
            };
            for of in &lacking {
                let at = places(&document, (page, of.ppi, of.raster), &area, &on_page);
                let touched = (of.tiles.iter())
                    .filter(|tile| at.cells.contains(&(tile.key.column, tile.key.row)))
                    .take(COMPOSITE_BATCH);
                let tiles: Vec<_> = touched.cloned().collect();
                if tiles.is_empty() {
                    continue;
                }
                match work.layers(&tiles, &at) {
                    Ok(layers) => done.layers = layers,
                    Err(DrawError::Canceled) => return Err(JobError::Stopped),
                    Err(error) => done.refused = Some(reason(&draw_error(&error))),
                }
                break;
            }
            done.log = CallLog {
                start: Some(started),
                end: Some(Instant::now()),
                ..CallLog::default()
            };
            Ok(Box::new(done))
        }));
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        view.comment_layers.in_flight = true;
        view.state = DrawState::Drawing;
        let generation = view.comment_layers.generation;
        let log = self.job_spawned(Some(window), "comment-layers", detail);
        self.running.push(Running {
            window,
            kind: Kind::CommentLayers,
            generation,
            trial: 0,
            handle,
            log,
        });
        true
    }

    /// Takes a job of the pass: its layers go over their cells, whose pictures are made again; a
    /// refusal takes away what comments there are.
    pub(super) fn apply_comment_layers(
        &mut self,
        window: WindowId,
        generation: u64,
        result: JobResult,
    ) -> bool {
        let done = result.map(|value| value.downcast::<CommentsDone>());
        if let Ok(Ok(done)) = &done
            && let Some(area) = &done.area
        {
            self.comments
                .set_area(done.document, done.page, area.clone());
        }
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        if generation != view.comment_layers.generation {
            return false;
        }
        view.comment_layers.in_flight = false;
        let refused = match done {
            Ok(Ok(done)) => match done.refused {
                Some(reason) => reason,
                None => {
                    self.settle_comments(window);
                    self.lay_comments(window, (done.document, done.page), done.layers);
                    return true;
                }
            },
            Err(JobError::Stopped) => return false,
            Err(error) => reason(&error.to_error()),
            Ok(Err(_)) => CommentsRefused::default(),
        };
        let was = (self.views.get(&window)).and_then(|view| view.comment_layers.of);
        self.settle_comments(window);
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        if view.comment_layers.of != was {
            return false;
        }
        let (page, options) = (view.page, view.drawn().options());
        let layers = &mut view.comment_layers;
        let held = layers.holds();
        layers.own.clear();
        layers.set = None;
        layers.refused = Some((options, refused));
        if held {
            let touched = |key: &TileKey| !view.comment_layers.settled(key);
            let keys = (view.composites.keys().chain(view.ground.composites.keys()))
                .filter(|key| touched(key));
            let keys: HashSet<TileKey> = keys.copied().collect();
            raise_cells(view, &keys);
            // Those kept of the page may have the comments.
            let other = |key: &TileKey| key.page != page || key.options != options;
            view.composites_kept.retain_pinned(other);
        }
        keep_settled(view, |_| true);
        true
    }

    /// Puts layers that arrived over their cells, and has these cells alone composed again.
    fn lay_comments(
        &mut self,
        window: WindowId,
        of: (DocumentId, usize),
        arrived: Vec<(TileKey, Arc<CommentLayer>)>,
    ) {
        let limit = self.comment_layer_bytes;
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        if !view.comment_layers.laid || view.comment_layers.of != Some(of) {
            return;
        }
        let options = view.drawn().options();
        let mut raised = HashSet::new();
        for (key, layer) in arrived {
            // The view may have moved on since, to another ppi or way of drawing.
            if key.options != options || !view.comment_layers.places.contains_key(&key.ppi) {
                continue;
            }
            let layers = &mut view.comment_layers;
            let other = |k| layers.own.contains_key(&TileKey { k, ..key });
            let stood = layers.set.is_some() || (1..=4).any(other);
            // A picture that has the comments already stays, and so does one with none to come.
            if (stood || !layer.is_empty()) && !view.composites_kept.contains(&key) {
                raised.insert(key);
            }
            layers.own.insert(key, layer);
        }
        let mut pinned: HashSet<TileKey> = HashSet::new();
        let mut visible = None;
        // The page whole: its ground, or what a view that needs none shows.
        let ground = (view.ground.held.as_ref()).filter(|ground| ground.page == view.page);
        let mut of_page = ground.map(|ground| &ground.tiles[..]);
        pinned.extend(of_page.into_iter().flatten().map(|tile| tile.key));
        if let Some(held) = Self::held_now(view) {
            visible = Some(held.need.visible);
            pinned.extend(held.tiles.iter().map(|tile| tile.key));
            if of_page.is_none() && held.need.region == held.need.field.whole() {
                of_page = Some(&held.tiles);
            }
        }
        let layers = &view.comment_layers;
        let set = of_page.and_then(|tiles| {
            let settled = tiles.iter().all(|tile| layers.settled(&tile.key));
            let of = tiles.iter().filter_map(|tile| layers.own.get(&tile.key));
            settled.then(|| of.cloned().collect())
        });
        if set.is_some() {
            view.comment_layers.set = set;
        }
        if let Some(visible) = visible {
            view.comment_layers.trim(&pinned, visible, limit);
        }
        if !raised.is_empty() {
            raise_cells(view, &raised);
        }
        let settled = view.comment_layers.clone();
        keep_settled(view, |key| settled.settled(key));
    }

    /// Lets go of every layer of no cell a view shows (critical memory pressure).
    pub(super) fn drop_far_comments(view: &mut View) {
        let Some(held) = Self::held_now(view) else {
            return;
        };
        let visible = held.need.visible;
        let ground = view.ground.held.iter().flat_map(|ground| &ground.tiles);
        let pinned = held
            .tiles
            .iter()
            .chain(ground)
            .map(|tile| tile.key)
            .collect();
        view.comment_layers.trim(&pinned, visible, 0);
    }

    /// The most bytes of the layers of comments a view holds beside those of what it shows.
    #[cfg(test)]
    pub(crate) fn set_comment_layer_bytes(&mut self, bytes: u64) {
        self.comment_layer_bytes = bytes;
    }
}

/// Keeps across needs those of the view's composites that turned out to be the last of their cells.
fn keep_settled(view: &mut View, settled: impl Fn(&TileKey) -> bool) {
    let Some(places) = view.comment_layers.places.get(&view.ppi()) else {
        return;
    };
    let raster = places.raster;
    let whole = (view.composites.iter()).filter(|(key, composite)| {
        composite.k != ROUGH_K
            && (composite.region, composite.k) == (tile_region(key.column, key.row, raster), key.k)
            && settled(key)
            && !view.composites_kept.contains(key)
    });
    let whole: Vec<_> = whole.map(|(_, composite)| Arc::clone(composite)).collect();
    for composite in whole {
        let pinned = &view.composites;
        let pinned = |key: &TileKey| pinned.contains_key(key);
        (view.composites_kept).insert(composite, pinned, COMPOSITES_KEPT_BYTES);
    }
}

/// A refusal's own words, and the one the texts choose the sentence by.
fn reason(error: &Error) -> CommentsRefused {
    CommentsRefused {
        reason: error.get("message").unwrap_or(error.code).to_string(),
        why: error.get("why").map(str::to_string),
    }
}

/// What a job of the pass draws with.
struct Work<'a> {
    render: &'a dyn Render,
    cache: &'a TileCache,
    document: &'a Document,
    kept: &'a Kept,
    /// With comments.
    drawn: Drawn,
    cancel: &'a Cancel,
}

impl Work<'_> {
    /// The layers over `tiles`, those without comments of one ppi.
    fn layers(
        &self,
        tiles: &[Arc<Tile>],
        places: &Places,
    ) -> Result<Vec<(TileKey, Arc<CommentLayer>)>, DrawError> {
        let mut pairs = Vec::with_capacity(tiles.len());
        for group in groups(tiles) {
            let cells: Vec<_> = group.iter().map(|tile| cell(tile)).collect();
            let Some(first) = group.first() else { continue };
            let k = first.key.k;
            let with = self.fetch(first.key, &cells, k, places, true)?;
            let other = with
                .values()
                .find(|tile| tile.key.k != k)
                .map(|of| of.key.k);
            // At two k every even edge of the artwork would be taken for ink of a comment.
            let without = match other {
                Some(k) => self.fetch(first.key, &cells, k, places, false)?,
                None => HashMap::new(),
            };
            for tile in group {
                let at = cell(&tile);
                // Without it the cell would be asked for ever.
                let with = with.get(&at).ok_or_else(|| DrawError::Refused {
                    code: "draw.page",
                    message: format!("no tile at column {}, row {}", at.0, at.1),
                })?;
                let without = without.get(&at).unwrap_or(&tile);
                pairs.push((tile.key, Arc::clone(without), Arc::clone(with)));
            }
        }
        let budget = Budget::process();
        let grant = budget.job(budget.threads());
        let per = pairs.len().div_ceil(grant.threads().max(1)).max(1);
        let compose = |tile: &Tile, shown: &ShownInks| {
            compose_tile(self.render, self.document, tile, (shown, shown))
        };
        let one = |(key, without, with): &(TileKey, Arc<Tile>, Arc<Tile>)| {
            if self.cancel.is_cancelled() {
                return Err(JobError::Stopped);
            }
            let raster = places.raster;
            let layer = CommentLayer::new(without, with, &places.regions, raster, compose)?;
            Ok((*key, Arc::new(layer)))
        };
        let made: Vec<Result<Vec<_>, JobError>> = std::thread::scope(|scope| {
            let chunks = pairs.chunks(per);
            let handles: Vec<_> = chunks
                .map(|chunk| scope.spawn(|| chunk.iter().map(one).collect()))
                .collect();
            (handles.into_iter())
                .map(|handle| {
                    handle.join().unwrap_or_else(|payload| {
                        Err(JobError::Panicked(panic_message(payload.as_ref())))
                    })
                })
                .collect()
        });
        drop(grant);
        let mut layers = Vec::with_capacity(pairs.len());
        for made in made {
            layers.extend(made.map_err(|error| match error {
                JobError::Stopped => DrawError::Canceled,
                error => {
                    let error = error.to_error();
                    let message = error.args.iter().find(|(name, _)| *name == "message");
                    DrawError::Refused {
                        code: "draw.page",
                        message: message.map_or_else(String::new, |(_, message)| message.clone()),
                    }
                }
            })?);
        }
        Ok(layers)
    }

    /// The tiles of `cells` with or without the comments, from memory, the disk or the engine, by
    /// their cell.
    fn fetch(
        &self,
        of: TileKey,
        cells: &[(u32, u32)],
        k: u8,
        places: &Places,
        comments: bool,
    ) -> Result<HashMap<(u32, u32), Arc<Tile>>, DrawError> {
        let drawn = Drawn {
            comments,
            ..self.drawn.clone()
        };
        let whole = Region {
            x: 0,
            y: 0,
            width: places.raster.0,
            height: places.raster.1,
        };
        // The census is of the page without comments: the request takes none.
        let cancel = self.cancel.clone();
        let request: PlatesRequest =
            plates_request(of.page, of.ppi, whole, (k, k), self.kept, drawn, cancel);
        let (found, missing) = lookup(
            self.cache,
            self.render,
            self.document,
            &request,
            cells,
            None,
        )?;
        let (made, _) = render_missing(self.cache, self.render, self.document, &request, &missing)?;
        let tiles = found.into_iter().chain(made);
        Ok(tiles.map(|tile| (cell(&tile), tile)).collect())
    }
}

fn cell(tile: &Tile) -> (u32, u32) {
    (tile.key.column, tile.key.row)
}

/// The tiles in groups whose cells touch each other and have one k: a call draws the box round its
/// cells, so two comments in far corners ask for no page between them.
fn groups(tiles: &[Arc<Tile>]) -> Vec<Vec<Arc<Tile>>> {
    let mut left: HashMap<(u32, u32), &Arc<Tile>> =
        tiles.iter().map(|tile| (cell(tile), tile)).collect();
    let mut groups = Vec::new();
    for tile in tiles {
        let Some(first) = left.remove(&cell(tile)) else {
            continue;
        };
        let mut group = vec![Arc::clone(first)];
        let mut next = 0;
        while let Some(of) = group.get(next).cloned() {
            let (column, row) = cell(&of);
            let sides = [
                (column.wrapping_sub(1), row),
                (column + 1, row),
                (column, row.wrapping_sub(1)),
                (column, row + 1),
            ];
            for side in sides {
                if left.get(&side).is_some_and(|near| near.key.k == of.key.k)
                    && let Some(near) = left.remove(&side)
                {
                    group.push(Arc::clone(near));
                }
            }
            next += 1;
        }
        groups.push(group);
    }
    groups
}
