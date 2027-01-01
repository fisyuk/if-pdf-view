//! View's reading of the codes in a frame, for Barcodes:
//! the frame's region, drawn and read, the red light a measure
//! reads and the one store of a document's finders. What is made of the answers is the guest's
//! ([`ifpdf_view_codes::barcodes`]): it plans the region ([`wire::Reader::Codes`]) and is handed what
//! is read ([`Handed`]). A page whole is a pass of the guest's (`pass.rs`).

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread::JoinHandle;
use std::time::Instant;

use ifpdf_host::Cancel;
use ifpdf_view_barcodes::{Answer, Bits, Page, read, read_turned};
use ifpdf_view_codes::barcodes::guest::{BARCODES_ASIDE, BARCODES_HELD, CodesHeld};
use ifpdf_view_codes::barcodes::{
    AROUND, Found, FrameAt, FrameRead, Handed, MM, PPI, both, holds, meet, middle,
};
use ifpdf_view_document::Document;
use ifpdf_view_drawing::{
    DrawError, Drawn, InkKind, Kept, Overlay, Region, Render, ShownInk, ShownInks, TILE_SIDE, Tile,
    tile_region, work::Budget,
};
use ifpdf_view_extension as wire;

use super::held_frame::{Calls, Finder, FrameState, HeldFrame, InkLook, PieceRead};
use super::schedule::{census_spots, plates_at, plates_request};
use super::{DocumentId, Kind, Pressure, Running, Session, WindowId, draw_error, guarded};
use crate::Error;
use crate::info::InfoState;
use crate::jobs::{Job, JobError, JobStop, Jobs};
use crate::registry::CommandId;
use crate::view::{View, invert};

/// The tool Barcodes.
pub const BARCODES: &str = "view.barcodes";
/// `barcodes.list`: the codes found so far, as data.
pub const BARCODES_LIST: CommandId = CommandId::new("barcodes.list");
/// `barcodes.show`: opens a row and goes to its first code, of the open one to its
/// current code, or to the one before or after it.
pub const BARCODES_SHOW: CommandId = CommandId::new("barcodes.show");
/// `barcodes.rows`: all rows of the list, or the first ones.
pub const BARCODES_ROWS: CommandId = CommandId::new("barcodes.rows");
/// `barcodes.copy`: a row's content on the clipboard.
pub const BARCODES_COPY: CommandId = CommandId::new("barcodes.copy");
/// The pop-ups on the page, or not.
pub const BARCODES_POPUPS: CommandId = CommandId::new("barcodes.popups");

/// The bound of a frame's bits, at most an eighth of the memory.
pub(super) const BITS: u64 = 1 << 30;

/// The bound of the finders' kept stores of all documents together, at most an eighth of the memory:
/// with 512 MiB one of twenty production files took nine times as long.
///
pub(super) const KEPT: u64 = 2048 << 20;

/// The tiles of a block, a side.
pub(super) const BLOCK: u32 = 4;

/// Whether the bytes fit into `limit`, or into an eighth of the machine's memory if that is less.
pub(super) fn bound(limit: u64) -> u64 {
    bound_in(limit, ifpdf_host::physical_memory())
}

/// [`bound`] on a machine of `memory` bytes; the limit alone where they are not known.
pub(super) fn bound_in(limit: u64, memory: Option<u64>) -> u64 {
    memory.map_or(limit, |bytes| limit.min(bytes / 8))
}

/// What the finders draw through in an open document, beside its own store, and the bounds of a
/// piece's memory.
#[derive(Default)]
pub(crate) struct Codes {
    /// One store for all of them: 551 blocks in the document's would push out what the window draws
    /// from. A call holds it while it runs.
    kept: Option<Arc<Kept>>,
    /// Who draws through it: it goes with the last. One let go by its bound or by the memory's
    /// pressure leaves them here, and the next piece makes it anew.
    users: HashSet<User>,
    /// When a call last asked for it.
    used: Option<Instant>,
    /// The bound of a measure's bits: [`BITS`]
    /// where none is set.
    pub(super) measure_bits: Option<u64>,
    /// The bound of a look's, the same way.
    pub(super) look_bits: Option<u64>,
}

impl Codes {
    /// The store, for a call of `user`; made where there is none, of at most `most` bytes.
    pub(super) fn own_store(&mut self, user: User, document: &Document, most: u64) -> Arc<Kept> {
        self.users.insert(user);
        self.used = Some(Instant::now());
        let made = || Arc::new(Kept::new(document, most));
        Arc::clone(self.kept.get_or_insert_with(made))
    }

    /// `user` draws through the store no more; the store, where it was the last.
    fn leave(&mut self, user: User) -> Option<Arc<Kept>> {
        self.users.remove(&user);
        self.kept.take_if(|_| self.users.is_empty())
    }

    /// The store, out of the document, whoever draws through it.
    pub(super) fn take_store(&mut self) -> Option<Arc<Kept>> {
        self.kept.take()
    }

    /// The bytes the store holds.
    pub(super) fn held(&self) -> u64 {
        self.kept.as_ref().map_or(0, |kept| kept.held())
    }

    /// Whether there is a store: for the tests of this crate.
    #[cfg(test)]
    pub(super) fn has_store(&self) -> bool {
        self.kept.is_some()
    }

    /// The finders that draw through the store.
    pub(super) fn finders(&self) -> Vec<Finder> {
        let finder = |user: &User| match user {
            User::Finder(finder) => Some(*finder),
            User::Check | User::Compare => None,
        };
        self.users.iter().filter_map(finder).collect()
    }
}

/// Who draws through the finders' store of a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum User {
    /// A finder, by its pass or its frame.
    Finder(Finder),
    /// The check of the total coverage.
    Check,
    /// The comparison of two pages.
    Compare,
}

/// The threads that free the finders' stores let go: dropped, it waits for them.
#[derive(Default)]
pub(super) struct Going(Vec<JoinHandle<()>>);

impl Drop for Going {
    fn drop(&mut self) {
        for thread in self.0.drain(..) {
            let _ = thread.join();
        }
    }
}

impl Session {
    /// The bytes the finders' stores of the open documents hold.
    pub(crate) fn finders_held(&self) -> u64 {
        self.documents.values().map(|open| open.codes.held()).sum()
    }

    /// `user` draws through the finders' store of a document no more: the store goes with the last.
    pub(super) fn leave_store(&mut self, id: DocumentId, user: User) {
        let open = self.documents.get_mut(&id);
        let store = open.and_then(|open| open.codes.leave(user));
        self.let_store_go(store);
    }

    /// Frees a finders' store on a thread of its own, up to 2 GiB of it. No reclaim follows here: at
    /// a page's end it would purge the memory the next page's store takes again;
    /// [`Session::reclaim_stores`] makes up for it.
    pub(super) fn let_store_go(&mut self, store: Option<Arc<Kept>>) {
        let Some(store) = store else {
            return;
        };
        #[cfg(test)]
        let slow = self.stores_freed.clone();
        // Where no thread starts, the store is freed here with the closure.
        let freed = std::thread::Builder::new().name("store freed".to_string());
        let freed = freed.spawn(move || {
            #[cfg(test)]
            if slow.is_some() {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            drop(store);
            #[cfg(test)]
            if let Some(freed) = slow {
                freed.fetch_add(1, Ordering::SeqCst);
            }
        });
        let going = &mut self.stores_going.get_or_insert_default().0;
        going.retain(|thread| !thread.is_finished());
        going.extend(freed);
    }

    /// Keeps the finders' stores of all documents within the bound of one: while they are over it, the
    /// store longest unused goes, but for one a call draws through. One that stands alone keeps to the
    /// bound by itself. At every poll.
    pub(super) fn keep_finders_within(&mut self) {
        let most = bound(self.search_store);
        let mut held = self.finders_held();
        while held > most {
            let stores = (self.documents.values_mut())
                .map(|open| &mut open.codes)
                .filter(|codes| codes.kept.is_some());
            let mut stores: Vec<&mut Codes> = stores.collect();
            stores.sort_by_key(|codes| codes.used);
            let alone = stores.len() < 2;
            let quiet = |codes: &&mut Codes| {
                (codes.kept.as_ref()).is_some_and(|kept| Arc::strong_count(kept) == 1)
            };
            let Some(codes) = stores.into_iter().find(quiet).filter(|_| !alone) else {
                break;
            };
            held -= codes.held();
            let store = codes.take_store();
            self.let_store_go(store);
        }
    }

    /// The reclaim for the finders' stores let go, once, after they are freed: when no finder has a
    /// page in work, no call of theirs or of the check runs, a stopped one counted, and no check is
    /// waited for. In the poll, after [`Session::keep_finders_within`].
    pub(super) fn reclaim_stores(&mut self) {
        let draws = |job: &Running| {
            matches!(
                job.kind,
                Kind::Search | Kind::Frame | Kind::Codes | Kind::Coverage | Kind::Differences
            )
        };
        if self.stores_going.is_some()
            && !self.passes_work()
            && !self.running.iter().any(draws)
            && !self.check_waited()
        {
            let going = self.stores_going.take();
            self.drop_and_reclaim(going, true);
        }
    }
}

/// What an area gives read straight and turned, as one answer, on `page`; `None`: stopped.
fn read_both(
    bits: &Bits,
    page: Page<'_>,
    area: [u32; 4],
    ppi: f64,
    stop: &dyn Fn() -> bool,
) -> Option<Answer> {
    let mut straight = read(bits, page, area, ppi, stop)?;
    let zones = std::mem::take(&mut straight.turned);
    let turned = read_turned(bits, page, area, ppi, &zones, &straight.codes, stop)?;
    Some(both(straight, turned))
}

/// The inks of the composite a measure reads its tone from,
/// with each ink's kind: each ink but the Technical ones, whatever its eye, in
/// print order with its color and opacity; the front side; the substrate. Of a measure, those of
/// its plates.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Lit {
    kinds: Vec<(String, InkKind)>,
    shown: ShownInks,
}

impl Lit {


    pub(crate) fn of(view: &View) -> Lit {
        let kinds: Vec<(String, InkKind)> = (view.inks.every().iter())
            .map(|ink| {
                (
                    ink.name.clone(),
                    view.inks.kind_in(&ink.name, Overlay::Simple),
                )
            })
            .collect();
        let inks = (kinds.iter())
            .filter(|(_, kind)| *kind != InkKind::Technical)
            .map(|(name, kind)| ShownInk {
                name: name.clone(),
                color: view.inks.shown_color(name, Overlay::Simple),
                kind: *kind,
                opacity: kind.opacity(),
            })
            .collect();
        let shown = ShownInks {
            inks,
            black: false,
            back: false,
            substrate: view.substrate.drawn(),
            overlay: Overlay::Simple,
        };
        Lit { kinds, shown }
    }

    /// The inks of the composite a measure reads its tone from.
    pub(super) fn composite(&self) -> &ShownInks {
        &self.shown
    }

    /// The composite's inks of the plates of `kinds`: those it lists, in its print order with
    /// their colors and opacities, then those it does not list, but the Technical ones, in their
    /// own colors (a page's plates drawn before its inks are listed).
    fn shown_of(&self, kinds: &[(String, InkKind)]) -> ShownInks {
        let named = |ink: &&ShownInk| kinds.iter().any(|(name, _)| *name == ink.name);
        let mut inks: Vec<ShownInk> = self.shown.inks.iter().filter(named).cloned().collect();
        let listed = |name: &str| self.kinds.iter().any(|(listed, _)| listed == name);
        let unlisted =
            (kinds.iter()).filter(|(name, kind)| *kind != InkKind::Technical && !listed(name));
        inks.extend(unlisted.map(|(name, kind)| ShownInk {
            name: name.clone(),
            color: None,
            kind: *kind,
            opacity: kind.opacity(),
        }));
        ShownInks {
            inks,
            black: self.shown.black,
            back: self.shown.back,
            substrate: self.shown.substrate,
            overlay: self.shown.overlay,
        }
    }

    pub(super) fn kind(&self, ink: &str) -> InkKind {
        (self.kinds.iter())
            .find(|(name, _)| name == ink)
            .map_or(InkKind::Normal, |(_, kind)| *kind)
    }

    /// A measure's, of its plates by their names.
    pub(super) fn of_plates<'a>(&self, names: impl Iterator<Item = &'a str>) -> Lit {
        let kinds: Vec<(String, InkKind)> = names
            .map(|name| (name.to_string(), self.kind(name)))
            .collect();
        let shown = self.shown_of(&kinds);
        Lit { kinds, shown }
    }
}

/// From the points of `page` as shown to its default user space, of a page drawn at `ppi` into
/// `raster` pixels.
pub(super) fn to_page(
    render: &dyn Render,
    document: &Document,
    (page, ppi, raster): (usize, u32, (u32, u32)),
) -> [f64; 6] {
    let high = f64::from(raster.1) * 72.0 / f64::from(ppi);
    guarded(|| render.boxes(document, page))
        .ok()
        .and_then(|boxes| invert(boxes.device))
        .unwrap_or([1.0, 0.0, 0.0, -1.0, 0.0, high])
}

/// The widest rectangle of whole tiles of `raster` around `rect` pixels, as the engine asks it.
pub(super) fn tiles_around([x0, y0, x1, y1]: [f64; 4], raster: (u32, u32)) -> Region {
    let side = |from: f64, to: f64, size: u32| {
        let from = (from.max(0.0) as u32).min(size.saturating_sub(1)) / TILE_SIDE * TILE_SIDE;
        let to = (to.max(0.0).ceil() as u32).max(from + 1);
        let to = to.div_ceil(TILE_SIDE).saturating_mul(TILE_SIDE).min(size);
        (from, to - from)
    };
    let ((x, width), (y, height)) = (side(x0, x1, raster.0), side(y0, y1, raster.1));
    Region {
        x,
        y,
        width,
        height,
    }
}

/// The trim box of a page in points of it as shown.
pub(super) fn trim(render: &dyn Render, document: &Document, page: usize) -> Option<[f64; 4]> {
    let boxes = guarded(|| render.boxes(document, page)).ok()?;
    let rect = boxes.trim.rect;
    Some([rect.left, rect.top, rect.right, rect.bottom])
}

impl Session {
    /// Where the frame held stands on its page, at the ppi its region is read at; none for one that
    /// waits or is refused.
    pub(crate) fn code_frame_at(&self, window: WindowId) -> Option<FrameAt> {
        let view = self.views.get(&window)?;
        let frame = self.held_frame(window, Finder::BARCODES)?;
        let plan = self.frame_plan(view, frame).ok()??;
        let open = self.documents.get(&frame.document)?;
        Some(FrameAt {
            ppi: plan.ppi,
            within: plan.within,
            trim: trim(self.render.as_ref(), &open.document, view.page),
        })
    }

    /// The pixels a frame reads, by the planes its page may have. `None`: it waits for the census,
    /// for the fewest planes and the most take it at different ppi, and one that began at one would
    /// go on at another.
    fn frame_plan(&self, view: &View, frame: &HeldFrame) -> Result<Option<FramePlan>, Error> {
        let of = |spots| self.frame_plan_of(view.page, frame, spots);
        match self.info.get(&frame.document) {
            Some(InfoState::Ready(info)) => of(info.spot_planes(view.page)).map(Some),
            Some(InfoState::Failed(_)) => of(None).map(Some),
            Some(InfoState::Reading) | None => {
                let least = of(Some(0))?;
                let most = of(None).is_ok_and(|most| most.ppi == least.ppi);
                Ok(most.then_some(least))
            }
        }
    }

    /// The pixels a frame reads at the first ppi whose bits fit the bound with the tile it may
    /// grow by, of a page of `spots` spot planes, the engine's most by default: its region, the
    /// frame within, and whether the region is one call.
    fn frame_plan_of(
        &self,
        page: usize,
        frame: &HeldFrame,
        spots: Option<usize>,
    ) -> Result<FramePlan, Error> {
        let open = self
            .documents
            .get(&frame.document)
            .ok_or_else(|| Error::new("barcodes.outside"))?;
        let limit = bound(BITS);
        for ppi in PPI {
            let raster = guarded(|| self.render.raster(&open.document, page, ppi))
                .map_err(|error| draw_error(&error))?;
            let plates = plates_at(spots, ppi) as u64;
            let within = frame.home.map(|side| side * f64::from(ppi) / 72.0);
            let more = AROUND * f64::from(ppi) / MM;
            let [x0, y0, x1, y1] = within;
            let region = tiles_around([x0 - more, y0 - more, x1 + more, y1 + more], raster);
            let grown = |side: u32, most: u32| (side + 2 * TILE_SIDE).min(most);
            let most = Bits::most(
                grown(region.width, raster.0),
                grown(region.height, raster.1),
            );
            if most.saturating_mul(plates) <= limit {
                let side = BLOCK * TILE_SIDE;
                return Ok(FramePlan {
                    ppi,
                    raster,
                    area: [
                        region.x,
                        region.y,
                        region.x + region.width,
                        region.y + region.height,
                    ],
                    within,
                    one_call: region.width <= side && region.height <= side,
                });
            }
        }
        Err(Error::new("barcodes.frame-large"))
    }

    /// The inks the frame held is measured from, as its window has them now: other ones read it
    /// again. Whether they are others than at the last piece planned.
    pub(crate) fn frame_measured(&mut self, window: WindowId) -> bool {
        let mut others = false;
        self.with_view(window, |view| {
            let own = InkLook::of(view);
            if let Some(frame) = &mut view.held_frame.frame {
                others = frame.inks != own;
                frame.inks = own;
            }
        });
        others
    }

    /// Starts the reading of the region of the frame held: what else draws or searches lets its
    /// calls go, in any window.
    pub(super) fn start_code_frame(
        &mut self,
        window: WindowId,
        piece: wire::Piece,
        jobs: &Jobs,
    ) -> Result<bool, Error> {
        let Some(view) = self.views.get(&window) else {
            return Ok(false);
        };
        let Some(frame) = view.held_frame.frame.clone() else {
            return Ok(false);
        };
        let plan = self.frame_plan(view, &frame)?;
        let normal = self.pressure == Pressure::Normal;
        let Some(plan) = plan.filter(|plan| plan.one_call || normal) else {
            let waits = matches!(frame.state, FrameState::Waiting);
            self.set_frame_state(window, FrameState::Waiting);
            return Ok(!waits);
        };
        let page = view.page;
        let generation = view.held_frame.generation;
        let spots = census_spots(self.info.get(&frame.document), page);
        let most = bound(self.search_store);
        let Some(open) = self.documents.get_mut(&frame.document) else {
            return Ok(false);
        };
        let document = open.document.clone();
        // One call goes through the document's store, which the view has just drawn from; more
        // through the search's own, or they would push out what the window draws from.
        let kept = match plan.one_call {
            true => Arc::new(open.kept.clone()),
            false => (open.codes).own_store(User::Finder(frame.finder), &document, most),
        };
        let calls: Arc<Calls> = Arc::default();
        let input = FrameInput {
            document,
            page,
            ppi: plan.ppi,
            raster: plan.raster,
            area: plan.area,
            within: plan.within,
            kept,
            how: frame.how.clone(),
            spots,
            calls: Arc::clone(&calls),
        };
        self.stop_searches();
        self.stop_around_all();
        for other in self.windows.clone() {
            self.stop_deeper(other);
        }
        let render = Arc::clone(&self.render);
        let (of, layers) = (frame.document.0, frame.how.options());
        let handle = jobs.spawn(Job::new(move |stop| {
            let handed = Handed {
                document: of,
                layers,
                read: read_frame(input, render.as_ref(), stop)?,
            };
            let output = wire::Output::Codes(wire::Native::new(handed));
            Ok(Box::new(PieceRead { piece, output }))
        }));
        let log = self.job_spawned(Some(window), "frame", vec![("page", page.into())]);
        self.with_view(window, |view| {
            view.held_frame.in_flight = true;
            if let Some(frame) = &mut view.held_frame.frame {
                frame.own_store = !plan.one_call;
                frame.calls = calls;
                if !matches!(frame.state, FrameState::Reading { .. }) {
                    frame.state = FrameState::Reading {
                        since: Instant::now(),
                    };
                }
            }
        });
        self.running.push(Running {
            window,
            kind: Kind::Frame,
            generation,
            trial: 0,
            handle,
            log,
        });
        Ok(true)
    }
}

/// An error of the engine in a job.
pub(super) fn drawing(error: DrawError) -> JobError {
    match error {
        DrawError::Canceled => JobError::Stopped,
        error => JobError::Failed(draw_error(&error)),
    }
}

/// Puts the plates of `tiles` of a page of `raster` pixels into their bits, every plate: a
/// Pharmacode stands clear on all of them.
fn put_tiles(tiles: &[Tile], raster: (u32, u32), bits: &mut Vec<(String, Bits)>) {
    for tile in tiles {
        let (column, row) = (tile.region.x / TILE_SIDE, tile.region.y / TILE_SIDE);
        let wide = tile_region(column, row, raster).width as usize;
        for plate in &tile.plates {
            let at = bits.iter().position(|(name, _)| *name == plate.name);
            let at = at.unwrap_or_else(|| {
                bits.push((plate.name.clone(), Bits::new(raster.0, raster.1)));
                bits.len() - 1
            });
            if let Some((_, bits)) = bits.get_mut(at) {
                bits.set_tile(column, row, &plate.samples, wide);
            }
        }
    }
}

/// What a frame's job is given.
struct FrameInput {
    document: Document,
    page: usize,
    ppi: u32,
    raster: (u32, u32),
    /// The frame and `AROUND`, whole tiles.
    area: [u32; 4],
    within: [f64; 4],
    kept: Arc<Kept>,
    how: Drawn,
    spots: Option<usize>,
    calls: Arc<Calls>,
}

/// Draws a region of a frame's page into the bits.
type Draw<'a> = dyn Fn(Region, &mut Vec<(String, Bits)>) -> Result<(), JobError> + 'a;
/// The page's reflectance in red light over `region`: the red channel of the
/// composite of `tiles` by `shown`, as the screen shows it, decoded from sRGB to linear
/// light (IEC 61966-2-1), 255 a reflectance of 1. The tiles are composited on the threads of
/// a composite job's grant, in runs of neighbors,
/// and laid in their order, so the bytes are those of one thread; the
/// first tile refused, in their order, is the error.
pub(super) fn red_light(
    tiles: &[Tile],
    region: Region,
    document: &Document,
    shown: &ShownInks,
    render: &dyn Render,
) -> Result<Vec<u8>, DrawError> {
    let linear: [u8; 256] = std::array::from_fn(|sample| {
        let encoded = sample as f64 / 255.0;
        let light = match encoded <= 0.04045 {
            true => encoded / 12.92,
            false => ((encoded + 0.055) / 1.055).powf(2.4),
        };
        (light * 255.0).round() as u8
    });
    // Each tile's composite as its region and its red channel, linear: a quarter of its bytes.
    type Reds = Result<Vec<(Region, Vec<u8>)>, DrawError>;
    let budget = Budget::process();
    let grant = budget.job(budget.threads());
    let per = tiles.len().div_ceil(grant.threads().max(1)).max(1);
    let runs: Vec<Reds> = std::thread::scope(|scope| {
        let handles: Vec<_> = (tiles.chunks(per))
            .map(|run| {
                scope.spawn(move || {
                    let mut out = Vec::with_capacity(run.len());
                    for tile in run {
                        let composite = guarded(|| render.composite(document, tile, shown))?.srgb();
                        let reds = composite.rgba.as_chunks::<4>().0.iter();
                        // Every byte has its place in `linear`: the 255 is never taken.
                        let light = |red: &u8| linear.get(usize::from(*red)).copied();
                        let reds = reds.map(|[red, ..]| light(red).unwrap_or(255)).collect();
                        out.push((composite.region, reds));
                    }
                    Ok(out)
                })
            })
            .collect();
        (handles.into_iter())
            .map(|handle| {
                handle.join().unwrap_or_else(|_| {
                    Err(DrawError::Refused {
                        code: "draw.page",
                        message: "panicked: the red light's composite".to_string(),
                    })
                })
            })
            .collect()
    });
    drop(grant);
    let (width, height) = (region.width as usize, region.height as usize);
    let mut samples = vec![255; width * height];
    for run in runs {
        for (area, reds) in run? {
            let wide = (area.width as usize).max(1);
            for (row, line) in reds.chunks_exact(wide).enumerate() {
                let y = (area.y as usize + row).checked_sub(region.y as usize);
                let Some(y) = y.filter(|y| *y < height) else {
                    continue;
                };
                for (column, light) in line.iter().enumerate() {
                    let x = (area.x as usize + column).checked_sub(region.x as usize);
                    let Some(x) = x.filter(|x| *x < width) else {
                        continue;
                    };
                    if let Some(sample) = samples.get_mut(y * width + x) {
                        *sample = *light;
                    }
                }
            }
        }
    }
    Ok(samples)
}

/// The calls of a region: at most 4 tiles a side each, from its own corner.
fn calls_of([x0, y0, x1, y1]: [u32; 4]) -> Vec<Region> {
    let side = BLOCK * TILE_SIDE;
    let mut out = Vec::new();
    for y in (y0..y1).step_by(side as usize) {
        for x in (x0..x1).step_by(side as usize) {
            out.push(Region {
                x,
                y,
                width: side.min(x1 - x),
                height: side.min(y1 - y),
            });
        }
    }
    out
}

/// The strips by which `wider` is more than `area`.
fn strips(area: [u32; 4], wider: [u32; 4]) -> Vec<[u32; 4]> {
    let ([x0, y0, x1, y1], [u0, v0, u1, v1]) = (area, wider);
    [
        [u0, v0, u1, y0],
        [u0, y1, u1, v1],
        [u0, y0, x0, y1],
        [x1, y0, u1, y1],
    ]
    .into_iter()
    .filter(|[a, b, c, d]| a < c && b < d)
    .collect()
}

/// Draws a frame's region and reads it; grows it once by a tile on every side where something
/// cut meets the frame or nothing counts in it, only the new strips drawn, and reads it again.
fn read_region(
    (area, within): ([u32; 4], [f64; 4]),
    raster: (u32, u32),
    calls: &Calls,
    draw: &Draw<'_>,
    read_all: &ReadAll<'_>,
) -> Result<Answers, JobError> {
    let mut bits = Vec::new();
    // One more is kept for what comes after the region, so that its end is not told as the whole's.
    let first = calls_of(area).len();
    calls.more(first + usize::from(first > 1));
    for region in calls_of(area) {
        draw(region, &mut bits)?;
    }
    let mut answers = read_all(&bits, area)?;
    let counts = |rect: [f64; 4]| holds(within, middle(rect));
    let cut =
        (answers.iter()).any(|(_, answer)| answer.cut.iter().any(|cut| meet(cut.rect, within)));
    let found = answers.iter().any(|(_, answer)| {
        answer.codes.iter().any(|code| counts(code.rect()))
            || answer.places.iter().any(|place| counts(place.rect))
    });
    if cut || !found {
        let [x0, y0, x1, y1] = area;
        let wider = [
            x0.saturating_sub(TILE_SIDE),
            y0.saturating_sub(TILE_SIDE),
            (x1 + TILE_SIDE).min(raster.0),
            (y1 + TILE_SIDE).min(raster.1),
        ];
        if wider != area {
            let strips = strips(area, wider);
            let more = strips
                .iter()
                .map(|strip| calls_of(*strip).len())
                .sum::<usize>();
            calls.more(more + usize::from(first == 1));
            for strip in strips {
                for region in calls_of(strip) {
                    draw(region, &mut bits)?;
                }
            }
            answers = read_all(&bits, wider)?;
        }
    }
    Ok(answers)
}

/// Where and how a frame is read.
struct FramePlan {
    ppi: u32,
    raster: (u32, u32),
    area: [u32; 4],
    within: [f64; 4],
    one_call: bool,
}

/// Reads an area of the bits of each plate.
type ReadAll<'a> = dyn Fn(&[(String, Bits)], [u32; 4]) -> Result<Answers, JobError> + 'a;

/// The answers of a frame's plates.
type Answers = Vec<(String, Answer)>;

/// Reads a frame's region: drawn by calls of at most 16 tiles, read; grown once by a
/// tile on every side where something cut meets the frame or nothing counts in it, only the new
/// strips drawn.
fn read_frame(
    input: FrameInput,
    render: &dyn Render,
    job: &JobStop,
) -> Result<FrameRead, JobError> {
    let stop = &|| job.is_stopped();
    let (page, ppi, raster, within) = (input.page, input.ppi, input.raster, input.within);
    let draw = |region: Region, bits: &mut Vec<(String, Bits)>| {
        // A flag of its own for each call: the engine may keep the one it was given.
        let cancel = Cancel::new();
        let flag = cancel.clone();
        job.on_stop(move || flag.cancel());
        // As the command's search: the file's filter of images, whatever the window's tool.
        let drawn = input.how.clone();
        let mut request = plates_request(page, ppi, region, (1, 4), &input.kept, drawn, cancel);
        request.spots = input.spots;
        let tiles = guarded(|| render.plates(&input.document, &request)).map_err(drawing)?;
        input.calls.done.fetch_add(1, Ordering::Relaxed);
        put_tiles(&tiles, raster, bits);
        Ok::<(), JobError>(())
    };
    // Straight and turned: what is cut and what is found is judged on both.
    let read_all = |bits: &[(String, Bits)], area: [u32; 4]| {
        let plates: Vec<Bits> = bits.iter().map(|(_, bits)| bits.clone()).collect();
        // A frame: a Pharmacode's bars as high as PG's least with two sensor heads.
        let on = Page {
            plates: &plates,
            frame: true,
        };
        let read = |(name, bits): &(String, Bits)| {
            let answer =
                read_both(bits, on, area, f64::from(ppi), stop).ok_or(JobError::Stopped)?;
            Ok::<_, JobError>((name.clone(), answer))
        };
        bits.iter().map(read).collect::<Result<Vec<_>, _>>()
    };
    let area = (input.area, within);
    let answers = read_region(area, raster, &input.calls, &draw, &read_all)?;
    Ok(FrameRead {
        ppi,
        to_page: to_page(render, &input.document, (page, ppi, raster)),
        within,
        answers,
        looks: Vec::new(),
        looked: 0,
    })
}

/// Whether Barcodes' pop-ups stand on the page, by the settings the guest keeps.
pub(crate) fn popups(a: &crate::arrangement::Arrangement) -> bool {
    let entry = a.extension_settings.get(BARCODES);
    let on = entry.and_then(|entry| entry.get("popups"));
    on.and_then(serde_json::Value::as_bool).unwrap_or(true)
}

/// Barcodes' settings read from the key the core kept before it became an extension: the pop-ups;
/// none where it holds the default.
pub(crate) fn before(a: &crate::arrangement::Arrangement) -> Option<serde_json::Value> {
    let kept = ifpdf_view_codes::barcodes::guest::Kept {
        popups: a.barcode_popups,
        ..Default::default()
    };
    let value = serde_json::to_value(kept).ok()?;
    let any = value.as_object().is_some_and(|of| !of.is_empty());
    any.then_some(value)
}

impl Session {
    /// The status line's part that no check says: the frame's state where the
    /// pop-ups are off, and what else the guest has to say where its list is not the check on. The
    /// words are the guest's ([`BARCODES_ASIDE`]).
    pub fn codes_status(&self, window: WindowId) -> Option<crate::Text> {
        let listed = self.check(window).is_some_and(|c| c.spec().id == BARCODES);
        if listed && self.section_aside(window) {
            return None;
        }
        let request = wire::Request::Run {
            window: Some(window.0),
            command: BARCODES_ASIDE.to_string(),
            settings: serde_json::json!({ "listed": listed }),
        };
        self.find(Finder::BARCODES)?.said(self, request)
    }
}

/// What Barcodes holds, for the tests, the window's tests and `tile_time`.
impl Session {
    /// What it answers natively to `command`, declared nowhere, of a page of a window, as `read`
    /// takes it; none with no document's page.
    pub fn codes_held<H: std::any::Any + Send + Sync, T>(
        &self,
        window: WindowId,
        command: &str,
        page: Option<usize>,
        read: impl FnOnce(&H) -> T,
    ) -> Option<T> {
        let request = wire::Request::Run {
            window: Some(window.0),
            command: command.to_string(),
            settings: serde_json::json!({ "page": page }),
        };
        match self.find(Finder::BARCODES)?.ask(self, request)? {
            wire::Response::Native(held) => held.of::<H>().map(read),
            _ => None,
        }
    }

    /// The resolution a page is looked at, and the engine's error its search ended with.
    pub fn codes_drawn(&self, window: WindowId, page: usize) -> (u32, Option<&Error>) {
        let [first, ..] = PPI;
        let view = self.views.get(&window);
        let of = view.and_then(|view| self.page_run(view, Finder::BARCODES, page));
        of.map_or((first, None), |of| (of.ppi, of.error()))
    }

    /// Every ink a window lists, and what they are printed on: its codes' measures are shown by
    /// them.
    pub fn listed_inks(&self, window: WindowId) -> (Vec<wire::ListedInk>, wire::Substrate) {
        let view = self.views.get(&window);
        view.map(crate::guest::listed_inks).unwrap_or_default()
    }

    /// The frame a window holds, how far its reading is, and what it found.
    pub fn code_frame(&self, window: WindowId) -> Option<(&HeldFrame, Arc<Found>)> {
        let frame = self.held_frame(window, Finder::BARCODES)?;
        let read = |held: &CodesHeld| held.frame.clone();
        let found = self.codes_held(window, BARCODES_HELD, None, read)??;
        Some((frame, found))
    }
}

#[cfg(test)]
#[path = "barcode_tests.rs"]
mod tests;
