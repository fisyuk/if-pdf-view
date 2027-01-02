//! What is compared with what: the pages as placed, cut into zones, and the job of one zone.
//!
//! The frame of all rectangles here is the first page's raster; the second page lies in it by whole pixels.

use std::sync::Arc;

use crate::align::whole_shift;
use crate::kept::{Cut, Kept, tiles_under};
use crate::kernel::{Kernel, Tested, margin};
use crate::lab::strength_of_print;
use crate::pair::Pair;
use crate::place::{Placement, Turn, check_grid, moved};
use crate::settings::{Settings, of_delta, of_percent};
use crate::sheet::{Fault, Sheet, Side, TILE, tiles_of};
use crate::unlike::{Marks, ZoneUnlike};

/// A shift this near to whole pixels is one, in pixels.
const WHOLE: f64 = 0.01;
/// The side of a cell of the differences, in pixels.
pub const CELL: i64 = 8;
pub(crate) const ZONE: i64 = TILE as i64;

/// What is compared.
#[derive(Debug, Clone, PartialEq)]
pub enum Mode {
    /// Plate by plate, by the pairs of inks; a sheet has a plate an ink.
    Inks(Vec<Pair>),
    /// The pages as they look: a sheet has three plates, Lab as ICC.1 encodes PCSLAB in 8 bits, L* 0 to 100 as 0 to
    /// 255, a* and b* with 128 added. For every ink of both files a word whether the planes show it.
    Color([Vec<InPlanes>; 2]),
}

/// Whether the three planes show an ink.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InPlanes {
    Shown,
    LeftOut,
    /// Not in them, but its whole plate was seen and has no print.
    Empty,
}

/// A comparison of two pages, fixed: which zones there are and what each needs.
#[derive(Debug, Clone)]
pub struct Plan {
    pub(crate) core: Arc<Core>,
}

#[derive(Debug)]
pub(crate) struct Core {
    pub first: Sheet,
    pub second: Sheet,
    pub mode: Mode,
    pub settings: Settings,
    pub placement: Placement,
    /// The strength under which nothing is a difference, and a sample under which nothing is print.
    pub floor: u8,
    /// Where the second page's corner lies, turned.
    base: [i64; 2],
    /// What the whole pixels leave of the shift, in pixels.
    pub rest: [f64; 2],
    /// The pages in the frame, and what both have.
    pages: [[i64; 4]; 2],
    pub common: [i64; 4],
    /// The common part without the strip at its edge that two unlike grids cut apart.
    compared: [i64; 4],
    /// The first column and row of zones, and how many.
    corner: [i64; 2],
    zones: [usize; 2],
}

fn meet(a: [i64; 4], b: [i64; 4]) -> Option<[i64; 4]> {
    let both = [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ];
    (both[0] < both[2] && both[1] < both[3]).then_some(both)
}

/// The least rectangle round both, each as left, top, right, bottom.
pub fn join(a: [i64; 4], b: [i64; 4]) -> [i64; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

fn grown([x0, y0, x1, y1]: [i64; 4], by: i64) -> [i64; 4] {
    [x0 - by, y0 - by, x1 + by, y1 + by]
}

/// Checks the pairs or the words on inks against the sheets.
fn check_mode(mode: &Mode, sheets: [&Sheet; 2]) -> Result<(), Fault> {
    let counts = sheets.map(|s| s.inks.len());
    if counts == [0, 0] {
        return Err(Fault::NoInks);
    }
    match mode {
        Mode::Color(words) if words.each_ref().map(Vec::len) == counts => Ok(()),
        Mode::Color(_) => Err(Fault::Count),
        Mode::Inks(pairs) if pairs.is_empty() => Err(Fault::NoPair),
        Mode::Inks(pairs) => {
            let sides: [fn(&Pair) -> Option<usize>; 2] = [Pair::first, Pair::second];
            let once = counts.iter().zip(sides).all(|(&count, ink)| {
                let mut used = vec![false; count];
                let mut inks = pairs.iter().filter_map(ink);
                inks.all(|n| {
                    used.get_mut(n)
                        .is_some_and(|used| !std::mem::replace(used, true))
                })
            });
            // The cells of the differences name a pair in two bytes.
            if once && pairs.len() <= usize::from(u16::MAX) {
                Ok(())
            } else {
                Err(Fault::Count)
            }
        }
    }
}

impl Plan {
    pub fn new(
        first: &Sheet,
        second: &Sheet,
        mode: Mode,
        placement: Placement,
        settings: &Settings,
    ) -> Result<Self, Fault> {
        first.check()?;
        second.check()?;
        settings.check()?;
        check_mode(&mode, [first, second])?;
        check_grid(
            first.ppi,
            second.ppi,
            placement.ratio,
            second.raster.0.max(second.raster.1),
        )?;
        let base = whole_shift(&placement, first.step())?;
        let left = |n: usize| placement.shift.get(n).map_or(0.0, |v| v / first.step());
        let rest = [left(0) - base[0] as f64, left(1) - base[1] as f64];
        let page = |(w, h): (u32, u32), turn: Turn| {
            let [w, h] = turn.size([i64::from(w), i64::from(h)]);
            [0, 0, w, h]
        };
        let pages = [
            page(first.raster, Turn::None),
            moved(page(second.raster, placement.turn), base),
        ];
        let common = meet(pages[0], pages[1]).ok_or(Fault::Apart)?;
        // A pattern that runs over the page's edge is cut there by two unlike grids.
        let strip = if rest.iter().all(|v| v.abs() < WHOLE) {
            0
        } else {
            i64::from(settings.tolerance) + 1
        };
        let compared = meet(grown(common, -strip), common).ok_or(Fault::Apart)?;
        let [x0, y0, x1, y1] = join(pages[0], pages[1]);
        let corner = [x0.div_euclid(ZONE), y0.div_euclid(ZONE)];
        let count = |from: i64, to: i64| (-(-to).div_euclid(ZONE) - from).max(0) as usize;
        let floor = match mode {
            Mode::Inks(_) => of_percent(settings.floor_percent),
            Mode::Color(_) => of_delta(settings.floor_delta),
        };
        Ok(Self {
            core: Arc::new(Core {
                first: first.clone(),
                second: second.clone(),
                mode,
                settings: *settings,
                placement,
                floor,
                base,
                rest,
                pages,
                common,
                compared,
                corner,
                zones: [count(corner[0], x1), count(corner[1], y1)],
            }),
        })
    }

    pub fn zones(&self) -> usize {
        self.core.zones()
    }

    /// The rectangle of each file's raster (left, top, right, bottom) a zone reads; none where it reads nothing of it.
    pub fn needs(&self, zone: usize) -> [Option<[u32; 4]>; 2] {
        self.core.needs(zone)
    }

    /// The job of a zone, holding the tiles it reads; none while one of them is missing.
    pub fn job(&self, zone: usize, first: &Kept, second: &Kept) -> Result<Option<ZoneJob>, Fault> {
        self.core.check_kept(first, second)?;
        if zone >= self.zones() {
            return Err(Fault::Stale);
        }
        let mut cuts = [None, None];
        for ((cut, need), kept) in cuts.iter_mut().zip(self.needs(zone)).zip([first, second]) {
            if let Some(rect) = need {
                *cut = kept.cut(rect);
                if cut.is_none() {
                    return Ok(None);
                }
            }
        }
        Ok(Some(ZoneJob {
            core: Arc::clone(&self.core),
            zone,
            cuts,
        }))
    }

    /// Lets go of the tiles of the second file that none of the zones `untaken`, those still to be run, needs; a zone
    /// that is not there is refused, and then nothing is let go.
    pub fn release(
        &self,
        untaken: impl IntoIterator<Item = usize>,
        second: &mut Kept,
    ) -> Result<(), Fault> {
        if second.raster() != self.core.second.raster {
            return Err(Fault::Stale);
        }
        let (columns, rows) = tiles_of(second.raster());
        let mut needed = vec![false; columns * rows];
        for zone in untaken {
            if zone >= self.zones() {
                return Err(Fault::Stale);
            }
            if let Some(rect) = self.needs(zone)[1] {
                let ([left, top], [right, bottom]) = tiles_under(rect);
                for row in needed.chunks_exact_mut(columns).take(bottom).skip(top) {
                    row.iter_mut()
                        .take(right)
                        .skip(left)
                        .for_each(|tile| *tile = true);
                }
            }
        }
        second.release(&needed);
        Ok(())
    }

    /// The sheet of a file, as the plan was made with it.
    pub fn sheet(&self, side: Side) -> &Sheet {
        self.core.sheet(side)
    }

    /// What is compared.
    pub fn mode(&self) -> &Mode {
        &self.core.mode
    }

    /// The settings it was made with.
    pub fn settings(&self) -> &Settings {
        &self.core.settings
    }

    /// Where the second page lies on the first.
    pub fn placement(&self) -> &Placement {
        &self.core.placement
    }

    /// The strength under which nothing is a difference, and a sample under which nothing is print.
    pub fn floor(&self) -> u8 {
        self.core.floor
    }

    /// What the whole pixels leave of the shift, in pixels.
    pub fn rest(&self) -> [f64; 2] {
        self.core.rest
    }

    /// The part that both pages have: left, top, right, bottom in pixels of the first page's raster.
    pub fn common(&self) -> [i64; 4] {
        self.core.common
    }

    /// A rectangle in pixels of the first page's raster, in the default user space of a file.
    pub fn on_page(&self, side: Side, rect: [i64; 4]) -> [f64; 4] {
        self.core.on_page(side, rect)
    }

    /// Refuses a `Kept` of another page or count of plates.
    pub fn check_kept(&self, first: &Kept, second: &Kept) -> Result<(), Fault> {
        self.core.check_kept(first, second)
    }
}

impl Core {
    pub fn zones(&self) -> usize {
        self.zones[0] * self.zones[1]
    }

    /// Refuses a `Kept` of another page or count of plates.
    pub fn check_kept(&self, first: &Kept, second: &Kept) -> Result<(), Fault> {
        let fits = |sheet: &Sheet, kept: &Kept| {
            let plates = match self.mode {
                Mode::Inks(_) => sheet.inks.len(),
                Mode::Color(_) => 3,
            };
            kept.raster() == sheet.raster && kept.plates() == plates
        };
        if fits(&self.first, first) && fits(&self.second, second) {
            Ok(())
        } else {
            Err(Fault::Stale)
        }
    }

    pub fn zone(&self, zone: usize) -> [i64; 4] {
        let columns = self.zones[0].max(1);
        let x = (self.corner[0] + (zone % columns) as i64) * ZONE;
        let y = (self.corner[1] + (zone / columns) as i64) * ZONE;
        [x, y, x + ZONE, y + ZONE]
    }

    /// The zones that a rectangle of the frame meets.
    pub fn zones_under(&self, [x0, y0, x1, y1]: [i64; 4]) -> impl Iterator<Item = usize> + use<> {
        let [columns, rows] = self.zones;
        let along = |from: i64, to: i64, corner: i64, count: usize| {
            let at = |v: i64| (v - corner).clamp(0, count as i64) as usize;
            at(from.div_euclid(ZONE))..at(-(-to).div_euclid(ZONE))
        };
        let across = along(x0, x1, self.corner[0], columns);
        along(y0, y1, self.corner[1], rows)
            .flat_map(move |row| across.clone().map(move |column| row * columns + column))
    }

    fn margin(&self) -> i64 {
        margin(self.settings.tolerance as usize) as i64
    }

    fn needs(&self, zone: usize) -> [Option<[u32; 4]>; 2] {
        if zone >= self.zones() {
            return [None, None];
        }
        let zone = self.zone(zone);
        let window = meet(zone, self.compared).map(|part| grown(part, self.margin()));
        let [first, second] = self.pages.map(|page| {
            let own = meet(zone, page);
            match (window.and_then(|window| meet(window, page)), own) {
                (Some(window), Some(own)) => Some(join(window, own)),
                (window, own) => window.or(own),
            }
        });
        let raster = |rect: [i64; 4]| rect.map(|v| v as u32);
        [
            first.map(raster),
            second.map(|rect| raster(self.in_second(rect))),
        ]
    }

    /// A rectangle of the frame in the second file's raster.
    fn in_second(&self, rect: [i64; 4]) -> [i64; 4] {
        let [w, h] = [
            i64::from(self.second.raster.0),
            i64::from(self.second.raster.1),
        ];
        let turn = self.placement.turn;
        turn.back()
            .rect(moved(rect, self.base.map(|v| -v)), turn.size([w, h]))
    }

    /// A rectangle of the frame in a file's raster.
    pub fn in_own(&self, side: Side, rect: [i64; 4]) -> [i64; 4] {
        match side {
            Side::First => rect,
            Side::Second => self.in_second(rect),
        }
    }

    /// A rectangle of a file's raster in the frame.
    pub fn in_frame(&self, side: Side, rect: [i64; 4]) -> [i64; 4] {
        match side {
            Side::First => rect,
            Side::Second => {
                let (w, h) = self.second.raster;
                let turned = self.placement.turn.rect(rect, [w.into(), h.into()]);
                moved(turned, self.base)
            }
        }
    }

    /// A rectangle of the frame in the default user space of a file.
    pub fn on_page(&self, side: Side, rect: [i64; 4]) -> [f64; 4] {
        self.sheet(side).on_page(self.in_own(side, rect))
    }

    pub fn sheet(&self, side: Side) -> &Sheet {
        match side {
            Side::First => &self.first,
            Side::Second => &self.second,
        }
    }

    /// The samples of a rectangle of the frame, which may reach beyond the page: its last pixels are repeated there.
    /// No ink gives an empty plate.
    fn read(
        &self,
        side: Side,
        cut: Option<&Cut>,
        plate: Option<usize>,
        rect: [i64; 4],
        room: &mut Room,
    ) -> Vec<u8> {
        let mut out = std::mem::take(&mut room.spare);
        out.clear();
        let size = |[x0, y0, x1, y1]: [i64; 4]| ((x1 - x0) as usize, (y1 - y0) as usize);
        let (own, turn) = match side {
            Side::First => (rect, Turn::None),
            Side::Second => (self.in_second(rect), self.placement.turn),
        };
        let (w, h) = size(own);
        out.resize(w * h, 0);
        let raster = self.sheet(side).raster;
        let inside = meet(own, [0, 0, i64::from(raster.0), i64::from(raster.1)]);
        let (Some(plate), Some(inside)) = (plate, inside) else {
            return out;
        };
        let Some(cut) = cut else {
            room.failed = Some(Fault::Tile);
            return out;
        };
        let (left, top) = ((inside[0] - own[0]) as usize, (inside[1] - own[1]) as usize);
        let (right, bottom) = ((inside[2] - own[0]) as usize, (inside[3] - own[1]) as usize);
        cut.read(plate, inside.map(|v| v as u32), &mut out, w, top * w + left);
        if (w, h) != (right - left, bottom - top) {
            for row in out.chunks_exact_mut(w).take(bottom).skip(top) {
                let (first, last) = (row.get(left).copied(), row.get(right - 1).copied());
                row.iter_mut()
                    .take(left)
                    .for_each(|v| *v = first.unwrap_or(0));
                row.iter_mut()
                    .skip(right)
                    .for_each(|v| *v = last.unwrap_or(0));
            }
            for y in 0..top {
                out.copy_within(top * w..(top + 1) * w, y * w);
            }
            for y in bottom..h {
                out.copy_within((bottom - 1) * w..bottom * w, y * w);
            }
        }
        if turn != Turn::None {
            turn.samples(&out, w, &mut room.turned);
            std::mem::swap(&mut out, &mut room.turned);
        }
        out
    }
}

/// Memory used again from plate to plate.
#[derive(Default)]
struct Room {
    spare: Vec<u8>,
    turned: Vec<u8>,
    /// The pixels that differ, where they are asked for.
    marks: Option<Marks>,
    /// Something could not be read or tested: the zone then counts as not taken.
    failed: Option<Fault>,
}

/// The comparison of one zone. Pure, and it owns what it reads.
#[derive(Debug)]
pub struct ZoneJob {
    core: Arc<Core>,
    zone: usize,
    cuts: [Option<Cut>; 2],
}

/// What a zone gave.
#[derive(Debug)]
pub struct ZoneFound {
    pub(crate) core: Arc<Core>,
    pub(crate) zone: usize,
    pub(crate) cells: Vec<Cell>,
    pub(crate) forgiven: u64,
    /// The box of what each file has printed outside the other, in the frame.
    pub(crate) outside: [Option<[i64; 4]>; 2],
    pub(crate) failed: Option<Fault>,
}

/// The differences of one pair in a cell of [`CELL`] pixels square.
#[derive(Debug, Clone, Copy)]
pub struct Cell {
    /// Its row and column in the frame, 16 bits each.
    at: u32,
    pair: u16,
    /// The box of its pixels at the floor or over: left, top, right, bottom, the last ones included, 3 bits each.
    bounds: u16,
    /// Where the second file has less, and where it has more. By color everything is in the latter.
    less: Half,
    more: Half,
}

/// The pixels of one direction in a cell.
#[derive(Debug, Clone, Copy, Default)]
pub struct Half {
    count: u8,
    strength: u8,
    /// The two values at the strongest pixel; 0 by color.
    before: u8,
    after: u8,
}

const _: () = assert!(size_of::<Cell>() == 16);

impl Half {
    /// How many pixels differ in this direction.
    pub fn count(&self) -> u8 {
        self.count
    }

    /// The greatest strength of one of them.
    pub fn strength(&self) -> u8 {
        self.strength
    }

    /// The first file's value at the strongest pixel; 0 by color.
    pub fn before(&self) -> u8 {
        self.before
    }

    /// The second file's value there; 0 by color.
    pub fn after(&self) -> u8 {
        self.after
    }
}

impl Cell {
    /// Its row and column in the grid of cells of the first page's raster: the row in the upper 16 bits, the column in
    /// the lower.
    pub fn at(&self) -> u32 {
        self.at
    }

    /// The pixels where the second file has less.
    pub fn less(&self) -> Half {
        self.less
    }

    /// The pixels where the second file has more; by color, all that differ.
    pub fn more(&self) -> Half {
        self.more
    }

    /// The greatest strength of a pixel of it: by inks 255 is a solid of ink, by color a step is half a Delta E.
    pub fn strength(&self) -> u8 {
        self.less.strength.max(self.more.strength)
    }

    /// The place of its pair in the list of [`Mode::Inks`] that the plan was made with; 0 by color.
    pub fn pair(&self) -> usize {
        usize::from(self.pair)
    }

    /// How many of its pixels differ.
    pub fn count(&self) -> u32 {
        u32::from(self.less.count) + u32::from(self.more.count)
    }

    /// The box of its pixels that differ, in pixels of the first page's raster: left, top, right, bottom, the last two
    /// past the box.
    // Inlined for the callers in other crates, which join the boxes of a great many cells.
    #[inline]
    pub fn bounds(&self) -> [i64; 4] {
        let (x, y) = (
            i64::from(self.at & 0xffff) * CELL,
            i64::from(self.at >> 16) * CELL,
        );
        let [x0, y0, x1, y1] = [0, 3, 6, 9].map(|by| i64::from(self.bounds >> by & 7));
        [x + x0, y + y0, x + x1 + 1, y + y1 + 1]
    }

    /// Adds a pixel at (x, y) of the cell.
    fn add(&mut self, (x, y): (u16, u16), strength: u8, before: u8, after: u8) {
        let [x0, y0, x1, y1] = [0, 3, 6, 9].map(|by| self.bounds >> by & 7);
        self.bounds = if self.count() == 0 {
            x | y << 3 | x << 6 | y << 9
        } else {
            x0.min(x) | y0.min(y) << 3 | x1.max(x) << 6 | y1.max(y) << 9
        };
        let half = match more_in(before, after) {
            Side::First => &mut self.less,
            Side::Second => &mut self.more,
        };
        half.count += 1;
        if strength > half.strength {
            (half.strength, half.before, half.after) = (strength, before, after);
        }
    }
}

/// The file with more at a pixel that differs; by color, where both values are 0, the second.
fn more_in(before: u8, after: u8) -> Side {
    if before > after {
        Side::First
    } else {
        Side::Second
    }
}

/// The parts of a rectangle outside another one.
fn around(rect: [i64; 4], hole: [i64; 4]) -> Vec<[i64; 4]> {
    let Some([left, top, right, bottom]) = meet(rect, hole) else {
        return vec![rect];
    };
    let [x0, y0, x1, y1] = rect;
    let parts = [
        [x0, y0, x1, top],
        [x0, bottom, x1, y1],
        [x0, top, left, bottom],
        [right, top, x1, bottom],
    ];
    parts
        .into_iter()
        .filter(|p| p[0] < p[2] && p[1] < p[3])
        .collect()
}

impl ZoneFound {
    /// The zone it was run for.
    pub fn zone(&self) -> usize {
        self.zone
    }

    /// The cells with differences, those of a pair together.
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    /// The same cells, taken without a copy.
    pub fn into_cells(self) -> Vec<Cell> {
        self.cells
    }

    /// The pixels whose two values differ by the floor or more while their strength is under it.
    pub fn forgiven(&self) -> u64 {
        self.forgiven
    }

    /// The box of what each file has printed outside the other, in pixels of the first page's raster.
    pub fn outside(&self) -> [Option<[i64; 4]>; 2] {
        self.outside
    }

    /// Why something could not be read or tested: the zone then counts as not taken.
    pub fn failed(&self) -> Option<Fault> {
        self.failed
    }

    /// Refuses what a zone of another plan gave.
    pub fn check_plan(&self, plan: &Plan) -> Result<(), Fault> {
        if Arc::ptr_eq(&self.core, &plan.core) {
            Ok(())
        } else {
            Err(Fault::Stale)
        }
    }
}

impl ZoneJob {
    pub fn run(self) -> ZoneFound {
        self.find(&mut Room::default())
    }

    /// [`run`](Self::run), with the pixels that differ.
    pub fn run_unlike(self) -> (ZoneFound, ZoneUnlike) {
        let mut room = Room {
            marks: Some(Marks::new(self.core.zone(self.zone))),
            ..Room::default()
        };
        let found = self.find(&mut room);
        let unlike = ZoneUnlike::new(&found, room.marks);
        (found, unlike)
    }

    fn find(self, room: &mut Room) -> ZoneFound {
        let mut found = ZoneFound {
            core: Arc::clone(&self.core),
            zone: self.zone,
            cells: Vec::new(),
            forgiven: 0,
            outside: [None, None],
            failed: None,
        };
        let mut kernel = match Kernel::new(self.core.settings.tolerance) {
            Ok(kernel) => kernel,
            Err(fault) => {
                found.failed = Some(fault);
                return found;
            }
        };
        if let Some(part) = meet(self.core.zone(self.zone), self.core.compared) {
            match &self.core.mode {
                Mode::Inks(pairs) => {
                    for (n, pair) in (0..).zip(pairs) {
                        let plates = [[pair.first()], [pair.second()]];
                        self.compare(n, part, plates, &mut kernel, room, &mut found);
                    }
                }
                Mode::Color(_) => {
                    let planes = [0, 1, 2].map(Some);
                    self.compare(0, part, [planes; 2], &mut kernel, room, &mut found);
                }
            }
        }
        for (side, (outside, page)) in [Side::First, Side::Second]
            .into_iter()
            .zip(found.outside.iter_mut().zip(self.core.pages))
        {
            if let Some(own) = meet(self.core.zone(self.zone), page) {
                // Rounding alone can leave one pixel outside.
                for part in around(own, grown(self.core.common, 1)) {
                    if let Some(print) = self.print(side, part, room) {
                        *outside = Some(outside.map_or(print, |all| join(all, print)));
                    }
                }
            }
        }
        found.failed = room.failed;
        found
    }

    fn cut(&self, side: Side) -> Option<&Cut> {
        let [first, second] = &self.cuts;
        match side {
            Side::First => first.as_ref(),
            Side::Second => second.as_ref(),
        }
    }

    /// Compares one plate with one, or three planes with three, and adds the cells.
    fn compare<const N: usize>(
        &self,
        pair: u16,
        part: [i64; 4],
        plates: [[Option<usize>; N]; 2],
        kernel: &mut Kernel,
        room: &mut Room,
        found: &mut ZoneFound,
    ) {
        let core = &*self.core;
        let margin = kernel.margin();
        let window = grown(part, margin as i64);
        let [first, second] = plates;
        let mut read = |side, plate| core.read(side, self.cut(side), plate, window, room);
        let first = first.map(|plate| read(Side::First, plate));
        let second = second.map(|plate| read(Side::Second, plate));
        let (w, h) = ((part[2] - part[0]) as usize, (part[3] - part[1]) as usize);
        let tested = match (first.as_slice(), second.as_slice()) {
            ([a], [b]) => kernel.test(a, b, (w, h), core.floor),
            ([a0, a1, a2], [b0, b1, b2]) => {
                kernel.test_color([a0, a1, a2], [b0, b1, b2], (w, h), core.floor)
            }
            _ => Err(Fault::Count),
        };
        let Tested {
            strengths,
            forgiven,
        } = match tested {
            Ok(tested) => tested,
            Err(fault) => {
                room.failed = Some(fault);
                return;
            }
        };
        found.forgiven += u64::from(forgiven);
        let Some(strengths) = strengths else {
            return;
        };
        let by_color = N > 1;
        let width = w + 2 * margin;
        let across = (ZONE / CELL) as usize + 1;
        let mut cells: Vec<Option<Cell>> = vec![None; across];
        let row_of = |window: &[u8], y: usize| -> Vec<u8> {
            let start = (y + margin) * width + margin;
            window.get(start..start + w).unwrap_or(&[]).to_vec()
        };
        for (y, line) in strengths.chunks_exact(w).enumerate() {
            let at_y = part[1] + y as i64;
            if y > 0 && at_y % CELL == 0 {
                found
                    .cells
                    .extend(cells.iter_mut().filter_map(Option::take));
            }
            if line.iter().all(|&s| s < core.floor) {
                continue;
            }
            let (a, b) = match (first.first(), second.first()) {
                (Some(a), Some(b)) if !by_color => (row_of(a, y), row_of(b, y)),
                _ => (vec![0; w], vec![0; w]),
            };
            for (at_x, ((&strength, &before), &after)) in
                (part[0]..).zip(line.iter().zip(&a).zip(&b))
            {
                if strength < core.floor {
                    continue;
                }
                let Some(cell) = cells.get_mut((at_x / CELL - part[0] / CELL) as usize) else {
                    continue;
                };
                let cell = cell.get_or_insert(Cell {
                    at: ((at_y / CELL) as u32) << 16 | (at_x / CELL) as u32,
                    pair,
                    bounds: 0,
                    less: Half::default(),
                    more: Half::default(),
                });
                cell.add(
                    ((at_x % CELL) as u16, (at_y % CELL) as u16),
                    strength,
                    before,
                    after,
                );
                if let Some(marks) = &mut room.marks {
                    let more = before.abs_diff(after);
                    marks.add_common(more_in(before, after), [at_x, at_y], more);
                }
            }
        }
        if let Some(marks) = &mut room.marks {
            marks.close(pair, true);
        }
        found
            .cells
            .extend(cells.iter_mut().filter_map(Option::take));
        room.spare = first.into_iter().next().unwrap_or_default();
    }

    /// The box of what a file has printed in a part of the frame.
    fn print(&self, side: Side, part: [i64; 4], room: &mut Room) -> Option<[i64; 4]> {
        let core = &*self.core;
        let read =
            |plate, room: &mut Room| core.read(side, self.cut(side), Some(plate), part, room);
        let width = part[2] - part[0];
        let pixel = |n: i64| [part[0] + n % width, part[1] + n / width];
        let printed: Vec<bool> = match &core.mode {
            Mode::Inks(pairs) => {
                let ink = match side {
                    Side::First => Pair::first,
                    Side::Second => Pair::second,
                };
                let mut printed = vec![false; (width * (part[3] - part[1])) as usize];
                for plate in 0..core.sheet(side).inks.len() {
                    let print = read(plate, room).into_iter().map(|v| v >= core.floor);
                    let pair = (0..).zip(pairs).find(|(_, pair)| ink(pair) == Some(plate));
                    match (&mut room.marks, pair) {
                        (Some(marks), Some((pair, _))) => {
                            for ((n, p), print) in (0..).zip(&mut printed).zip(print) {
                                if print {
                                    *p = true;
                                    marks.add(side, pixel(n));
                                }
                            }
                            marks.close(pair, false);
                        }
                        _ => printed.iter_mut().zip(print).for_each(|(p, v)| *p |= v),
                    }
                }
                printed
            }
            Mode::Color(_) => {
                let [l, a, b] = [0, 1, 2].map(|plane| read(plane, room));
                let color = l.into_iter().zip(a).zip(b);
                let printed: Vec<bool> = color
                    .map(|((l, a), b)| strength_of_print([l, a, b]) >= core.floor)
                    .collect();
                if let Some(marks) = &mut room.marks {
                    let all = (0..).zip(&printed).filter(|(_, printed)| **printed);
                    all.for_each(|(n, _)| marks.add(side, pixel(n)));
                    marks.close(0, false);
                }
                printed
            }
        };
        let boxes = (0..)
            .zip(printed)
            .filter(|(_, printed)| *printed)
            .map(|(n, _)| {
                let [x, y] = pixel(n);
                [x, y, x + 1, y + 1]
            });
        boxes.reduce(join)
    }
}
