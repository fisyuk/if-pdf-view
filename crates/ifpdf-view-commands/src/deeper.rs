//! The deeper zoom: a box beside the pointer shows the artwork around
//! the exact point of the window's tool ([`crate::Aim`]) a few times closer than the view. The shell
//! says where the point is ([`Session::set_deeper`]) and draws what [`Session::deeper`] gives. Which
//! tools have it on and how many times closer it shows are the application's, remembered.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ifpdf_host::Cancel;
use ifpdf_program::settings::Setting;
use ifpdf_view_document::Tilt;
use ifpdf_view_drawing::{
    Composite, DrawError, Region, TILE_SIDE, Tile, TileKey, ViewImage, in_memory, lacking_near,
    lookup, render_missing, tile_cells, tile_region,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::geometry::AreaWork;
use super::quality::{key, run};
use super::schedule::{
    Composed, Parts, PictureCell, Purpose, Shown, census_spots, composite_job, meets,
    plates_request,
};
use super::timing::{CallLog, Value};
use super::{Ask, Kind, PageSheet, RunContext, Running, Session, WindowId, draw_error, guarded};
use crate::extension::{PagePoint, Text};
use crate::jobs::{Job, JobError, JobResult, Jobs};
use crate::registry::{Command, CommandId, Icon, NoOutput, Spec};
use crate::units::Units;
use crate::view::{COMPOSITES_KEPT_BYTES, DocumentId, DrawState, Held, Need, View, apply, ppi_of};
use crate::{Error, Registrar};

/// `tool.deeper`: the deeper zoom of a tool, shown all the time the tool is picked.
pub const TOOL_DEEPER: CommandId = CommandId::new("tool.deeper");
/// `app.deeper`: how many times closer than the view it shows.
pub const APP_DEEPER: CommandId = CommandId::new("app.deeper");
/// `app.deeper.reticle`: what marks a tool's point in it.
pub const APP_DEEPER_RETICLE: CommandId = CommandId::new("app.deeper.reticle");

/// The switch's icon in a tool's options: a point in a frame, drawn out of a small place below.
pub const DEEPER_ICON: Icon =
    Icon("M9 3H21V15H9ZM15 5.5V7.6M15 10.4V12.5M11.5 9H13.6M16.4 9H18.5M3 21L8 16M3 16.5V21H7.5");

/// The box's side, logical pixels.
pub const DEEPER_SIDE: f64 = 180.0;

/// The times it can show, the first one the greatest: the view's own steps, so that its tiles
/// are those of the view zoomed in there.
pub(crate) const DEEPER_TIMES: [u8; 3] = [8, 4, 2];

/// What marks a tool's point in the deeper zoom: chevrons with a curve of type sizes, or a
/// cross; both with a true scale at the sides. A tool's line is drawn over either.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Reticle {
    #[default]
    #[serde(rename = "chevron")]
    Chevron,
    #[serde(rename = "crosshair")]
    Crosshair,
}

impl Reticle {
    /// The choices in the Settings window's order.
    pub const ALL: [Reticle; 2] = [Reticle::Chevron, Reticle::Crosshair];

    /// The stored and the settings' name.
    pub fn name(self) -> &'static str {
        match self {
            Reticle::Chevron => "chevron",
            Reticle::Crosshair => "crosshair",
        }
    }

    /// The choice of a stored name; any other is the default.
    pub fn of(name: &str) -> Reticle {
        Reticle::ALL
            .into_iter()
            .find(|reticle| reticle.name() == name)
            .unwrap_or_default()
    }
}

/// The sides of a page's raster at a ppi and an angle.
type Sheet = ((DocumentId, usize, u32, Tilt), (u32, u32));

/// A window's deeper zoom: the point it shows, none while there is no box, and the pictures around
/// it. Nothing of it is the view's: the view's generation, need, state and status line never hear
/// of it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Deeper {
    /// The tool's exact point, whether it is a line's and its angle as seen, and the times.
    aim: Option<(PagePoint, Option<f64>, u8)>,
    /// When the point last changed, for its rest.
    moved: Option<Instant>,
    /// The sides of the page's raster there, asked of the engine once a page and ppi.
    sheet: Option<Sheet>,
    /// The cells wanted now, as a need of the view's.
    need: Option<(DocumentId, Need)>,
    /// The tiles held, by cell of the sheet, each with whether it is of the smoothing in effect.
    tiles: HashMap<(u32, u32), (Arc<Tile>, bool)>,
    composites: HashMap<TileKey, Arc<Composite>>,
    /// The pictures, by cell of the field.
    images: HashMap<(u32, u32), Arc<ViewImage>>,
    /// Raised by every stop: a job of an older one is dropped.
    generation: u64,
    /// The cells of the job in flight.
    in_flight: Option<Vec<(u32, u32)>>,
    /// Whether that job is a composites' one: it is made with the inks, the tiles are not.
    composing: bool,
    /// A call for these cells failed: they are not asked again.
    failed: bool,
}

impl Deeper {
    /// One with nothing in it, whose number goes on from `old`'s: a job of that one is dropped.
    pub(crate) fn after(old: &Deeper) -> Deeper {
        Deeper {
            generation: old.generation + 1,
            ..Deeper::default()
        }
    }

    /// The composites held.
    pub(crate) fn composites(&self) -> impl Iterator<Item = &Arc<Composite>> {
        self.composites.values()
    }

    /// The pictures held.
    pub(crate) fn images(&self) -> impl Iterator<Item = &Arc<ViewImage>> {
        self.images.values()
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    /// The ppi of the cells wanted.
    pub(crate) fn ppi(&self) -> Option<u32> {
        self.need.as_ref().map(|(_, need)| need.ppi)
    }

    /// Its job's result, if one is in flight, is to be thrown away.
    pub(crate) fn stop(&mut self) {
        self.generation += 1;
        self.in_flight = None;
    }

    /// The inks, or what a tool makes of them, changed: the pictures are of the former ones, and so
    /// are those of a job in flight. The tiles are not: their call goes on, as the view's own does;
    /// dropped here, it would run on uncanceled beside the next one of the same cells.
    pub(crate) fn new_inks(&mut self) {
        self.composites.clear();
        self.images.clear();
        if self.composing {
            self.stop();
        }
    }

    /// The tiles held as a pass of the view's, whole and full.
    fn held(&self) -> Option<Held> {
        let (_, need) = self.need.as_ref()?;
        Some(Held {
            need: need.clone(),
            ceiling: need.max_k,
            tiles: self
                .tiles
                .values()
                .map(|(tile, _)| Arc::clone(tile))
                .collect(),
            quick: false,
            remaining: Vec::new(),
            calls: Vec::new(),
            scope: None,
            lookup: false,
            since: Instant::now(),
            under: None,
        })
    }
}

/// What the window draws in the box, in its device pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct DeeperShown {
    /// The ppi of its pictures, and how many times closer than the view it is.
    pub ppi: u32,
    pub times: u8,
    /// The page's sheet at that ppi, as [`Session::sheet`] is the view's; `None` where the engine
    /// gave no raster.
    pub sheet: Option<PageSheet>,
    /// Where the top left corner of the page as shown stands, from the box's.
    pub corner: [i64; 2],
    /// The middle of the pixel the tool's exact point is in, from the box's corner.
    pub aim: [f64; 2],
    /// Where that point shows in the document area, and where the pointer stood last: logical
    /// pixels, not the box's.
    pub at: [f64; 2],
    pub pointer: Option<[f64; 2]>,
    /// The point is a line's: its angle as seen, degrees counterclockwise from the level, 0 up to
    /// 180.
    pub line: Option<f64>,
    /// The window's unit, for the scale's numbers, and what marks a point.
    pub units: Units,
    pub reticle: Reticle,
    /// Its own pictures, by rows, over the view's stretched ones ([`Session::pictures`]).
    pub pictures: Vec<Arc<ViewImage>>,
}

/// What the box's next job does.
enum Work {
    /// The composites of these cells.
    Compose(Vec<PictureCell>),
    /// The tiles of these cells, in the smoothing in effect when `full`, else at k 1.
    Fetch(Vec<(u32, u32)>, bool),
}

/// What a tiles' job gives: each tile with whether it is of the smoothing in effect.
pub(super) struct DeeperDone {
    tiles: Vec<(Arc<Tile>, bool)>,
    pub(super) log: CallLog,
}

impl View {
    /// The times the deeper zoom shows where `most` are asked: the largest whose level is one
    /// the view itself can have; `None` where not even 2 are.
    fn deeper_times(&self, most: u8) -> Option<u8> {
        let [_, greatest] = self.levels();
        let fits = |times: &u8| *times <= most && self.level() * f64::from(*times) <= greatest;
        DEEPER_TIMES.into_iter().find(fits)
    }

    /// The box's side and the column and row of its middle pixel, device pixels.
    fn deeper_side(&self) -> (f64, f64) {
        let side = (DEEPER_SIDE * self.area.scale).round();
        (side, (side / 2.0).floor())
    }

    /// The pixel of the page's raster at `ppi`, turned and mirrored as shown, `point` is in: turned
    /// about the raster's own sides, as its pictures and the marks are.
    fn deeper_pixel(&self, point: PagePoint, ppi: u32, sheet: (u32, u32)) -> Option<[f64; 2]> {
        let at = self.shown_point(point.x, point.y)?;
        let sides = [f64::from(sheet.0), f64::from(sheet.1)];
        let on_sheet = at.map(|side| side * f64::from(ppi) / 72.0);
        Some(apply(self.orientation.affine(sides), on_sheet).map(f64::floor))
    }
}

/// `region` rounded out to whole cells of `raster`: it changes only where the cells do.
fn whole_cells(region: Region, raster: (u32, u32)) -> Region {
    let side = |start: u32, length: u32, size: u32| {
        let from = start / TILE_SIDE * TILE_SIDE;
        let end = start.saturating_add(length).div_ceil(TILE_SIDE);
        (
            from,
            end.saturating_mul(TILE_SIDE).min(size).saturating_sub(from),
        )
    };
    let (x, width) = side(region.x, region.width, raster.0);
    let (y, height) = side(region.y, region.height, raster.1);
    Region {
        x,
        y,
        width,
        height,
    }
}

impl Session {
    /// Whether the tool's deeper zoom is shown all the time it is picked.
    pub fn deeper_on(&self, tool: &str) -> bool {
        self.start.deeper_tools.iter().any(|id| id == tool)
    }

    /// The message `hint` of a tool's options, or while its deeper zoom is off the one that names
    /// the key in its place; the primary key by its name on this system.
    pub(crate) fn deeper_hint(&self, tool: &str, hint: &str) -> Text {
        if self.deeper_on(tool) {
            self.with_primary(hint)
        } else {
            self.with_primary(&format!("{hint}-deeper"))
        }
    }

    /// The setting of the magnification, each choice its text and `app.deeper`.
    pub(crate) fn deeper_setting(&self) -> Setting {
        let option = |times: &u8| {
            let run = run(APP_DEEPER, json!({ "times": times }));
            (Text::Plain(format!("{times}×")), run)
        };
        let times: Vec<u8> = DEEPER_TIMES.into_iter().rev().collect();
        let options = times.iter().map(option).collect();
        let chosen = times.iter().position(|times| *times == self.start.deeper);
        Setting::one_of(APP_DEEPER, "settings-deeper", options, chosen).about("deeper-zoom-note")
    }

    /// The setting of the reticle, each choice its text and `app.deeper.reticle`.
    pub(crate) fn reticle_setting(&self) -> Setting {
        let option = |reticle: &Reticle| {
            let run = run(APP_DEEPER_RETICLE, json!({ "reticle": reticle.name() }));
            (key(&format!("reticle-{}", reticle.name())), run)
        };
        let options = Reticle::ALL.iter().map(option).collect();
        let chosen = Reticle::of(&self.start.deeper_reticle);
        let chosen = Reticle::ALL.iter().position(|reticle| *reticle == chosen);
        Setting::one_of(APP_DEEPER_RETICLE, "settings-reticle", options, chosen)
            .about("reticle-note")
    }

    /// How many times closer than the view the deeper zoom shows, as set.
    pub fn deeper_set(&self) -> u8 {
        self.start.deeper
    }

    /// The times a window's deeper zoom can show now, the greatest not above the one set; `None`
    /// at the top of the zoom.
    pub fn deeper_times(&self, window: WindowId) -> Option<u8> {
        self.views.get(&window)?.deeper_times(self.start.deeper)
    }

    /// The box's point, a line's angle as seen for a line's, and its times; `None`: no box. Called by the
    /// shell and the timing drivers; only memory is read. Whether the wanted cells changed: then a
    /// `poll` is due.
    pub fn set_deeper(
        &mut self,
        window: WindowId,
        to: Option<(PagePoint, Option<f64>, u8)>,
    ) -> bool {
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        if view.deeper.aim != to {
            view.deeper.aim = to;
            view.deeper.moved = to.map(|_| Instant::now());
        }
        let need = self.deeper_need(window);
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        let deeper = &mut view.deeper;
        let alike = match (&deeper.need, &need) {
            (None, None) => return false,
            (Some((was, held)), Some((is, asked))) if was == is => {
                if held.same(asked) {
                    return false;
                }
                // The same raster: what is held of the cells still wanted stays.
                (held.page, held.ppi, held.max_k) == (asked.page, asked.ppi, asked.max_k)
                    && (&held.drawn, held.field) == (&asked.drawn, asked.field)
            }
            _ => false,
        };
        let cells = (need.as_ref()).map_or_else(Vec::new, |(_, need)| need.cells());
        if alike {
            deeper.tiles.retain(|cell, _| cells.contains(cell));
        } else {
            deeper.tiles.clear();
            deeper.composites.clear();
            deeper.images.clear();
        }
        // A job goes on while one of its cells is wanted.
        let left = (deeper.in_flight.as_ref())
            .is_some_and(|flight| !alike || !flight.iter().any(|cell| cells.contains(cell)));
        deeper.need = need;
        deeper.failed = false;
        if left {
            self.stop_deeper(window);
        }
        self.deeper_found(window);
        self.deeper_images(window);
        true
    }

    /// The cells the box wants, those of its square whole; the sides of the raster are asked of the
    /// engine only at a new page or ppi.
    fn deeper_need(&mut self, window: WindowId) -> Option<(DocumentId, Need)> {
        let view = self.views.get(&window)?;
        let (point, _, times) = view.deeper.aim?;
        let id = view.document?;
        let open = self.documents.get(&id)?;
        let page = view.page;
        let ppi = ppi_of(view.level() * f64::from(times), view.lines);
        let at = (id, page, ppi, view.tilt);
        let sheet = match view.deeper.sheet {
            Some((of, sheet)) if of == at => sheet,
            _ => {
                let document = view.picture_document(&open.document);
                guarded(|| self.render.raster(document, page, ppi)).ok()?
            }
        };
        let field = view.field(sheet, ppi);
        let (side, middle) = view.deeper_side();
        let shown = view
            .deeper_pixel(point, ppi, sheet)?
            .map(|pixel| [pixel - middle, pixel - middle + side]);
        let visible = view.region_in(&field, shown)?;
        let need = Need {
            page,
            ppi,
            region: whole_cells(view.read_by(visible, &field, ppi), field.raster),
            max_k: view.ceiling(),
            rough: false,
            field,
            past: view.past(&field, ppi),
            drawn: view.drawn(),
            visible,
        };
        if let Some(view) = self.views.get_mut(&window) {
            view.deeper.sheet = Some((at, sheet));
        }
        Some((id, need))
    }

    /// Takes what memory holds of the wanted cells: in the smoothing in effect, else at k 1.
    fn deeper_found(&mut self, window: WindowId) {
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        let deeper = &mut view.deeper;
        let Some((id, need)) = &deeper.need else {
            return;
        };
        let Some(open) = self.documents.get(id) else {
            return;
        };
        let document = view.tilted.as_ref().unwrap_or(&open.document);
        let cells = need.cells();
        for (ceiling, full) in [(need.max_k, true), (1, false)] {
            let lacking: Vec<(u32, u32)> = (cells.iter().copied())
                .filter(|cell| match deeper.tiles.get(cell) {
                    Some((_, sharp)) => full && !sharp,
                    None => true,
                })
                .collect();
            let of = (need.page, need.ppi);
            let drawn = &need.drawn;
            let found = in_memory(&self.cache, document, of, ceiling, drawn, &lacking, |_| {
                true
            });
            for tile in found {
                let cell = (tile.key.column, tile.key.row);
                deeper.tiles.insert(cell, (tile, full));
            }
        }
    }

    /// Makes the pictures of the composites there are, those kept from the view's needs too. A
    /// cell's former picture stays until the next one is there.
    fn deeper_images(&mut self, window: WindowId) -> bool {
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        let Some(held) = view.deeper.held() else {
            return false;
        };
        let parts = Parts::of(view, &held);
        let field = held.need.field;
        let mut changed = false;
        for cell in &parts.cells {
            if !view.deeper.composites.contains_key(&cell.key)
                && let Some(kept) = (view.composites.get(&cell.key).cloned())
                    .filter(|kept| (kept.region, kept.k) == (cell.region, cell.key.k))
                    .or_else(|| view.composites_kept.get(&cell.key))
            {
                view.deeper.composites.insert(cell.key, kept);
            }
            let Some(composite) = view.deeper.composites.get(&cell.key) else {
                continue;
            };
            let place = (cell.key.column, cell.key.row);
            let images = &mut view.deeper.images;
            let stands = images
                .get(&place)
                .is_some_and(|image| (image.region, image.k()) == (composite.region, composite.k));
            if !stands {
                let image = ViewImage::of_cell(field, composite).at(held.need.drawn.tilt);
                images.insert(place, Arc::new(image));
                changed = true;
            }
        }
        let keys: Vec<TileKey> = parts.cells.iter().map(|cell| cell.key).collect();
        view.deeper.composites.retain(|key, _| keys.contains(key));
        let cells = tile_cells(held.need.region, field.raster).unwrap_or_default();
        view.deeper.images.retain(|cell, _| cells.contains(cell));
        changed
    }

    /// What a window's box would do next once the view lets it; its sharp tiles only once its point
    /// has rested before `now` (`None`: as at rest).
    fn deeper_work(&self, window: WindowId, now: Option<Instant>) -> Option<Work> {
        let view = self.views.get(&window)?;
        let deeper = &view.deeper;
        let held = deeper
            .held()
            .filter(|_| deeper.in_flight.is_none() && !deeper.failed)?;
        let parts = Parts::of(view, &held);
        let owed = |cell: &&PictureCell| parts.owed(cell, &deeper.composites);
        let owed: Vec<PictureCell> = parts.cells.iter().filter(owed).cloned().collect();
        let cells = held.need.cells();
        let work = if owed.is_empty() {
            let lacks = |sharp: bool| -> Vec<(u32, u32)> {
                let lacks = |cell: &(u32, u32)| match deeper.tiles.get(cell) {
                    Some((_, full)) => sharp && !full,
                    None => true,
                };
                cells.iter().copied().filter(lacks).collect()
            };
            let (first, rest) = (lacks(false), lacks(true));
            let rests = now
                .zip(deeper.moved)
                .is_none_or(|(now, moved)| now >= moved + self.rest);
            if !first.is_empty() {
                Work::Fetch(first, held.need.max_k <= 1)
            } else if !rest.is_empty() && rests {
                Work::Fetch(rest, true)
            } else {
                return None;
            }
        } else {
            Work::Compose(owed)
        };
        self.deeper_may(window, view).then_some(work)
    }

    /// Whether the view itself asks for nothing, now or later at this place: no file
    /// being read in its place, nothing in flight, and the pass it holds complete and its full one.
    /// Between the quick plates and the sharp pass a call begun here would be stopped and made
    /// twice. The pass is looked at before the view's need: with a quick one the need asks the
    /// ring, and the ring asks here again ([`Session::deeper_goes`]), without end.
    pub(super) fn deeper_may(&self, window: WindowId, view: &View) -> bool {
        let quiet = !view.asks_nothing()
            && !self.tool_reads()
            && view.in_flight.is_none()
            && view.composing.is_none()
            && view.ground.in_flight.is_none()
            && !matches!(view.state, DrawState::Stopped | DrawState::Refused(_));
        let full = Self::held_now(view)
            .is_some_and(|held| !held.quick && held.remaining.is_empty() && held.complete());
        quiet && full && matches!(self.need(window), Ok(None::<Ask>))
    }

    /// Whether the box's call goes before the ring: one is in flight or may start now.
    pub(super) fn deeper_goes(&self, window: WindowId) -> bool {
        let flies = |view: &View| view.deeper.in_flight.is_some();
        self.views.get(&window).is_some_and(flies)
            || self.deeper_work(window, Some(Instant::now())).is_some()
    }

    /// When a box waiting for its point's rest alone may go on, where the last poll, at `polled`, came
    /// before it.
    pub(super) fn deeper_wakes(&self, polled: Instant) -> Option<Instant> {
        let of = |window: &WindowId| {
            let at = self.views.get(window)?.deeper.moved? + self.rest;
            let waits = at > polled
                && self.deeper_work(*window, Some(polled)).is_none()
                && self.deeper_work(*window, None).is_some();
            waits.then_some(at)
        };
        self.windows.iter().filter_map(of).min()
    }

    /// Stops the box's job in flight: the view asks, or none of its cells is wanted.
    pub(super) fn stop_deeper(&mut self, window: WindowId) {
        if let Some(view) = self.views.get_mut(&window)
            && view.deeper.in_flight.is_some()
        {
            view.deeper.stop();
            self.stop_jobs(window, Some(Kind::Deeper));
        }
    }

    /// Whether the box's call over `cells` would ask the engine: one of them has no tile at its
    /// ppi's full k in memory or on disk, as far as memory knows: no disk is asked on this
    /// thread. It errs towards lacking, which stops the map once; the box's job looks at the disk.
    fn lens_lacks(&self, window: WindowId, cells: &[(u32, u32)]) -> bool {
        let Some((id, need)) = self
            .views
            .get(&window)
            .and_then(|view| view.deeper.need.as_ref())
        else {
            return false;
        };
        let Some(open) = self.documents.get(id) else {
            return false;
        };
        let request = plates_request(
            need.page,
            need.ppi,
            need.region,
            (need.max_k, need.max_k),
            &open.kept,
            need.drawn.clone(),
            Cancel::new(),
        );
        !lacking_near(&self.cache, &open.document, &request, cells).is_empty()
    }

    /// Starts the box's next job, one at a time; a ring's call in flight gives way, and the ring
    /// goes on once the box has its cells.
    pub(super) fn start_deeper(&mut self, window: WindowId, jobs: &Jobs) {
        let Some(work) = self.deeper_work(window, Some(Instant::now())) else {
            return;
        };
        // in a mode the box's composites wait for the page's geometry too.
        let wire = match work {
            Work::Compose(_) => match self.wire_of(window) {
                Some(wire) => wire,
                None => return,
            },
            Work::Fetch(..) => None,
        };
        // The search over the page is the last of all.
        self.stop_searches();
        // The map's call gives way only to the engine's: its composites and its reads from
        // memory or disk wait for none.
        if let Work::Fetch(cells, _) = &work
            && (self.map_flying() || self.walk_whole())
            && self.lens_lacks(window, cells)
        {
            self.stop_maps();
        }
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        if view.around.in_flight {
            view.around.stop();
            self.stop_jobs(window, Some(Kind::Around));
        }
        self.stop_comment_layers(window);
        self.settle_comments(window);
        let Some(view) = self.views.get(&window) else {
            return;
        };
        let Some((held, (id, need))) = view.deeper.held().zip(view.deeper.need.clone()) else {
            return;
        };
        let Some(open) = self.documents.get(&id) else {
            return;
        };
        let document = view.picture_document(&open.document).clone();
        let render = Arc::clone(&self.render);
        let composing = matches!(work, Work::Compose(_));
        let (cells, job, detail) = match work {
            Work::Compose(owed) => {
                let parts = Parts::of(view, &held);
                let cells: Vec<_> = (owed.into_iter())
                    .filter_map(|cell| parts.part(&cell).map(|part| (cell, part)))
                    .collect();
                let inks = view.shown_inks();
                let shown = Shown {
                    covering: inks.clone(),
                    composed: inks,
                    fold: Vec::new(),
                    treatment: view.treatment.clone(),
                    printing: view.printing(),
                    areas: AreaWork::of(view),
                    wire,
                    comments: Self::comments_over(view, need.ppi, true),
                    weight: need.drawn.lines,
                };
                let detail = vec![
                    ("purpose", Value::Code(Purpose::Shown.code())),
                    ("tiles", cells.len().into()),
                ];
                let timed = self.timing.on();
                let purpose = Purpose::Shown;
                let job =
                    composite_job(render, document, cells, parts.moves, shown, purpose, timed);
                (need.cells(), job, detail)
            }
            Work::Fetch(cells, full) => {
                let mut request = plates_request(
                    need.page,
                    need.ppi,
                    need.region,
                    (need.max_k, need.max_k),
                    &open.kept,
                    need.drawn.clone(),
                    Cancel::new(),
                );
                request.spots = census_spots(self.info.get(&id), need.page);
                let detail = vec![
                    ("pass", Value::Code(if full { "full" } else { "quick" })),
                    ("page", need.page.into()),
                    ("ppi", need.ppi.into()),
                    ("cells", Value::Cells(cells.clone())),
                ];
                let cache = self.cache.clone();
                let asked = cells.clone();
                let job = Job::new(move |stop| {
                    let cancel = request.cancel.clone();
                    stop.on_stop(move || cancel.cancel());
                    let started = Instant::now();
                    let failed = |error: DrawError| match error {
                        DrawError::Canceled => JobError::Stopped,
                        error => JobError::Failed(draw_error(&error)),
                    };
                    let render = render.as_ref();
                    let found = lookup(&cache, render, &document, &request, &asked, None);
                    let (sharp, mut missing) = found.map_err(failed)?;
                    let mut tiles: Vec<_> = sharp.into_iter().map(|tile| (tile, true)).collect();
                    if !full {
                        request.max_k = 1;
                        let found = lookup(&cache, render, &document, &request, &missing, None);
                        let (quick, left) = found.map_err(failed)?;
                        tiles.extend(quick.into_iter().map(|tile| (tile, false)));
                        missing = left;
                    }
                    // A call asks the box round its cells, so it never crosses two parts of the
                    // sheet a repeat reads.
                    let mut engine = Duration::ZERO;
                    for part in need.field.parts(need.region, need.past) {
                        let within = |&(column, row): &(u32, u32)| {
                            meets(tile_region(column, row, need.field.sheet), part)
                        };
                        let (cells, left) = missing.into_iter().partition::<Vec<_>, _>(within);
                        missing = left;
                        let made = render_missing(&cache, render, &document, &request, &cells);
                        let (made, took) = made.map_err(failed)?;
                        engine += took;
                        tiles.extend(made.into_iter().map(|tile| (tile, full)));
                    }
                    let log = CallLog {
                        start: Some(started),
                        end: Some(Instant::now()),
                        engine: (!engine.is_zero()).then_some(engine),
                        ..CallLog::default()
                    };
                    Ok(Box::new(DeeperDone { tiles, log }))
                });
                (cells, job, detail)
            }
        };
        let handle = jobs.spawn(job);
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        view.deeper.in_flight = Some(cells);
        view.deeper.composing = composing;
        let generation = view.deeper.generation;
        let log = self.job_spawned(Some(window), "deeper", detail);
        self.running.push(Running {
            window,
            kind: Kind::Deeper,
            generation,
            trial: 0,
            handle,
            log,
        });
    }

    /// Applies a job of the box: the tiles of the cells still wanted, or their composites, kept for
    /// a later zoom there. A failed one leaves the stretched picture, and shows no error.
    pub(super) fn apply_deeper(
        &mut self,
        window: WindowId,
        generation: u64,
        result: JobResult,
    ) -> bool {
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        let deeper = &mut view.deeper;
        if generation != deeper.generation {
            return false;
        }
        let asked = deeper.in_flight.take().unwrap_or_default();
        let value = match result {
            Ok(value) => value,
            Err(JobError::Stopped) => return false,
            Err(_) => {
                deeper.failed = true;
                return false;
            }
        };
        match value.downcast::<DeeperDone>() {
            Ok(done) => {
                let wanted = (deeper.need.as_ref()).map_or_else(Vec::new, |(_, need)| need.cells());
                let came = |cell: &(u32, u32)| {
                    let mut tiles = done.tiles.iter();
                    tiles.any(|(tile, _)| (tile.key.column, tile.key.row) == *cell)
                };
                // A cell that did not come would be asked for ever.
                deeper.failed = !asked.iter().all(came);
                for (tile, full) in done.tiles {
                    let cell = (tile.key.column, tile.key.row);
                    let better = deeper.tiles.get(&cell).is_none_or(|(_, sharp)| !sharp);
                    if better && wanted.contains(&cell) {
                        deeper.tiles.insert(cell, (tile, full));
                    }
                }
            }
            Err(value) => {
                let Ok(mut composed) = value.downcast::<Composed>() else {
                    deeper.failed = true;
                    return false;
                };
                // a cell's outlines refused are told.
                if let Some(error) = composed.refused.take() {
                    view.message = Some(error);
                }
                for (composite, whole) in composed.composites {
                    let composite = Arc::new(composite);
                    (view.deeper.composites).insert(composite.key, Arc::clone(&composite));
                    if whole {
                        let pinned = &view.composites;
                        view.composites_kept.insert(
                            composite,
                            |key| pinned.contains_key(key),
                            COMPOSITES_KEPT_BYTES,
                        );
                    }
                }
            }
        }
        self.deeper_images(window)
    }

    /// What a window's box shows; `None` while it has none.
    pub fn deeper(&self, window: WindowId) -> Option<DeeperShown> {
        let view = self.views.get(&window)?;
        let (point, line, times) = view.deeper.aim?;
        let ppi = ppi_of(view.level() * f64::from(times), view.lines);
        let (_, middle) = view.deeper_side();
        let at = (view.document?, view.page, ppi, view.tilt);
        let sheet = view.deeper.sheet.filter(|(of, _)| *of == at);
        let open = self.documents.get(&at.0)?;
        let given =
            sheet.map(|(_, sides)| PageSheet::of(view.picture_document(&open.document), sides));
        // None where the engine gave no raster: the page's own sides, rounded.
        let sheet = sheet.map(|(_, sheet)| sheet).or_else(|| {
            let sides = view.size?.map(|side| side * f64::from(ppi) / 72.0);
            Some((sides[0].round() as u32, sides[1].round() as u32))
        })?;
        let pixel = view.deeper_pixel(point, ppi, sheet)?;
        let images = &view.deeper.images;
        let mut cells: Vec<&(u32, u32)> = images.keys().collect();
        cells.sort_by_key(|(column, row)| (*row, *column));
        Some(DeeperShown {
            ppi,
            times,
            sheet: given,
            corner: pixel.map(|pixel| (middle - pixel) as i64),
            aim: [middle + 0.5; 2],
            at: view.area_point(view.shown_point(point.x, point.y)?)?,
            pointer: view.pointer_at().map(|(at, _)| at),
            line,
            units: view.units(),
            reticle: Reticle::of(&self.start.deeper_reticle),
            pictures: (cells.into_iter())
                .filter_map(|cell| images.get(cell).cloned())
                .collect(),
        })
    }
}

/// The settings of `tool.deeper`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolDeeperSettings {
    /// The tool's id; the window's current tool when absent.
    #[serde(default)]
    pub tool: Option<String>,
    /// Shown or not; the other state when absent.
    #[serde(default)]
    pub on: Option<bool>,
}

struct ToolDeeper;

impl Command for ToolDeeper {
    type Settings = ToolDeeperSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(TOOL_DEEPER)
    }

    fn run(&self, cx: &mut RunContext<'_>, s: ToolDeeperSettings) -> Result<NoOutput, Error> {
        let window = cx.window();
        let session = cx.session();
        let current = || {
            window
                .and_then(|window| session.tool(window))
                .map(str::to_string)
        };
        let Some(tool) = s.tool.or_else(current) else {
            return Ok(NoOutput {});
        };
        if !session.tools().iter().any(|id| *id == tool) {
            return Err(Error::new("tool.unknown").arg("id", tool));
        }
        let on = s.on.unwrap_or(!session.deeper_on(&tool));
        session.set_application(|arrangement| {
            arrangement.deeper_tools.retain(|id| *id != tool);
            if on {
                arrangement.deeper_tools.push(tool.clone());
            }
        });
        Ok(NoOutput {})
    }
}

/// The settings of `app.deeper`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeeperSettings {
    /// 2, 4 or 8 times the view's zoom; another number is the default, 4.
    pub times: u8,
}

struct SetDeeper;

impl Command for SetDeeper {
    type Settings = DeeperSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_DEEPER)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: DeeperSettings) -> Result<NoOutput, Error> {
        let times = crate::arrangement::deeper_of(settings.times);
        cx.session()
            .set_application(|arrangement| arrangement.deeper = times);
        Ok(NoOutput {})
    }
}

/// The settings of `app.deeper.reticle`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReticleSettings {
    /// `chevron` or `crosshair`.
    pub reticle: Reticle,
}

struct SetReticle;

impl Command for SetReticle {
    type Settings = ReticleSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_DEEPER_RETICLE)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: ReticleSettings) -> Result<NoOutput, Error> {
        let name = settings.reticle.name();
        cx.session()
            .set_application(|arrangement| arrangement.deeper_reticle = name.to_string());
        Ok(NoOutput {})
    }
}

/// Registers the commands of the deeper zoom.
pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(ToolDeeper)?;
    r.command(SetDeeper)?;
    r.command(SetReticle)
}
