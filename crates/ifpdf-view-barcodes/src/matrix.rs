//! Matrix codes in quarter turns: QR by its three corners, Data
//! Matrix by its alternating side. A code's fixed patterns are checked here, before its cells go
//! to the library: random cells hold a content now and then.

use crate::bits::Stretch;
use crate::cells::{self, Content};
use crate::find::{Field, PATIENCE, grid, is_linear};
use crate::{Answer, Code, Cut, Place, Type, Verdict, around};

/// Pixels between two lines.
const STEP: f64 = 2.0;
/// The least module in pixels.
const LEAST: f64 = 1.8;
/// Wrong modules of 49 a corner of a QR code may have.
const CORNER: usize = 4;
/// The most corners of a plate and color, and the most threes of them: without a bound a plate of
/// false corners takes a time that grows with their cube.
const CORNERS: usize = 6000;
const THREES: usize = 4000;
/// The resolution of a matrix code's second look.
const AGAIN: f64 = 600.0;
/// Modules from the middle of a QR corner to every side of the rectangle where its code's middle
/// lies, up to version 10.
const REACH: f64 = 25.0;
/// The least runs of two widths in turn, from the second one on, of a Data Matrix side that runs
/// out of the area.
const RUNS_OUT: usize = 7;

/// Where the modules of one color are dark: a code whose bars are left open in the ink is read as
/// its opposite.
#[derive(Clone, Copy)]
struct Ink<'a> {
    field: &'a Field<'a>,
    light: bool,
}

impl Ink<'_> {
    fn dark(&self, x: f64, y: f64) -> bool {
        let pixel = self.field.bits.get(x.floor() as i64, y.floor() as i64);
        pixel.is_some_and(|dark| dark != self.light)
    }

    /// The first run of a stretch that is dark.
    fn first(&self, stretch: &Stretch) -> usize {
        usize::from(stretch.dark == self.light)
    }
}

pub(crate) fn matrix_codes(
    field: &Field<'_>,
    stop: &dyn Fn() -> bool,
    found: &mut Answer,
) -> Option<()> {
    let [x0, y0, x1, y1] = field.area;
    let inks = [false, true].map(|light| Ink { field, light });
    let mut corners = [Corners::default(), Corners::default()];
    for (count, y) in grid(STEP, y0, y1).enumerate() {
        if count % PATIENCE == 0 && stop() {
            return None;
        }
        for stretch in field.bits.line(false, y, x0, x1) {
            for (ink, corners) in inks.iter().zip(&mut corners) {
                ink.corners(&stretch, y, corners);
                ink.sides(&stretch, y, found);
                ink.runs_out(&stretch, false, y, found);
            }
        }
    }
    // The lines down meet the upper and the lower edge.
    if field.open() {
        for (count, x) in grid(STEP, x0, x1).enumerate() {
            if count % PATIENCE == 0 && stop() {
                return None;
            }
            for stretch in field.bits.line(true, x, y0, y1) {
                for ink in &inks {
                    ink.runs_out(&stretch, true, x, found);
                }
            }
        }
    }
    for (ink, corners) in inks.iter().zip(&corners) {
        ink.squares(&corners.all, stop, found)?;
    }
    Some(())
}

/// The middle of a corner of a QR code, and its module.
#[derive(Clone, Copy)]
pub(crate) struct Corner {
    x: f64,
    y: f64,
    module: f64,
}

/// The corners of a plate and color, in the order they were found, and each again by the column of
/// `WIDE` pixels it stands in: a line asks at every 1 : 1 : 3 : 1 : 1 it crosses whether the corner
/// is known, and asked of all 6000 a plate of such bars beside them takes seconds.
#[derive(Default)]
pub(crate) struct Corners {
    all: Vec<Corner>,
    columns: Vec<Vec<Corner>>,
}

const WIDE: f64 = 32.0;

impl Corners {
    fn column(x: f64) -> usize {
        (x.max(0.0) / WIDE) as usize
    }

    /// Those in the columns that come within `reach` of `x`.
    fn beside(&self, x: f64, reach: f64) -> impl Iterator<Item = &Corner> {
        let (from, to) = (Self::column(x - reach), Self::column(x + reach));
        self.columns.iter().take(to + 1).skip(from).flatten()
    }

    fn known(&self, x: f64, y: f64, module: f64) -> bool {
        self.beside(x, 2.0 * module).any(|corner| {
            (corner.x - x).abs() < 2.0 * module && (corner.y - y).abs() < 4.0 * module
        })
    }

    fn put(&mut self, corner: Corner) {
        let column = Self::column(corner.x);
        if self.columns.len() <= column {
            self.columns.resize_with(column + 1, Vec::new);
        }
        if let Some(column) = self.columns.get_mut(column) {
            column.push(corner);
        }
        self.all.push(corner);
    }
}

/// The module and whether five runs are as 1 : 1 : 3 : 1 : 1, the gain taken out of the dark ones.
fn one_three_one(widths: [f64; 5]) -> Option<f64> {
    let [a, b, c, d, e] = widths;
    let (dark, light) = (a + c + e, b + d);
    // Five modules are dark and gain three times, two are light and lose twice.
    let module = (2.0 * dark + 3.0 * light) / 16.0;
    if module < LEAST {
        return None;
    }
    let gain = (dark - 5.0 * module) / 3.0;
    let near = |width: f64, modules: f64| (width - modules * module).abs() < 0.5 * module + 0.3;
    (near(a - gain, 1.0)
        && near(b + gain, 1.0)
        && near(c - gain, 3.0)
        && near(d + gain, 1.0)
        && near(e - gain, 1.0))
    .then_some(module)
}

impl<'a> Ink<'a> {
    /// The corners of QR codes a line crosses.
    fn corners(&self, stretch: &Stretch, y: u32, out: &mut Corners) {
        for runs in stretch
            .edges
            .windows(6)
            .skip(self.first(stretch))
            .step_by(2)
        {
            let &[a, b, c, d, e, f] = runs else { continue };
            let widths = [b - a, c - b, d - c, e - d, f - e].map(f64::from);
            let Some(module) = one_three_one(widths) else {
                continue;
            };
            let (x, y) = (f64::from(c + d) / 2.0, f64::from(y) + 0.5);
            if out.all.len() >= CORNERS || out.known(x, y, module) {
                continue;
            }
            // The same down through its middle, and across again there.
            let corner = self.through(true, x, y, module).and_then(|(y, down)| {
                let (x, across) = self.through(false, y, x, module)?;
                let corner = Corner {
                    x,
                    y,
                    module: (down + across) / 2.0,
                };
                (self.wrong(&corner) <= CORNER).then_some(corner)
            });
            if let Some(corner) = corner {
                out.put(corner);
            }
        }
    }

    /// The line at `at`, down or across, through the middle run of a corner near `near`: that
    /// run's middle and the module.
    fn through(&self, down: bool, at: f64, near: f64, module: f64) -> Option<(f64, f64)> {
        let reach = 7.0 * module + 2.0;
        let (from, to) = ((near - reach).max(0.0) as u32, (near + reach) as u32);
        for stretch in self.field.bits.line(down, at as u32, from, to) {
            for runs in stretch
                .edges
                .windows(6)
                .skip(self.first(&stretch))
                .step_by(2)
            {
                let &[a, b, c, d, e, f] = runs else { continue };
                if f64::from(c) <= near && near <= f64::from(d) {
                    let widths = [b - a, c - b, d - c, e - d, f - e].map(f64::from);
                    return Some((f64::from(c + d) / 2.0, one_three_one(widths)?));
                }
            }
        }
        None
    }

    /// How many of the 49 modules of a corner are wrong.
    fn wrong(&self, corner: &Corner) -> usize {
        let place = |middle: f64, index: i32| middle + f64::from(index) * corner.module;
        (-3..=3)
            .flat_map(|row: i32| (-3..=3).map(move |column: i32| (column, row)))
            .filter(|(column, row)| {
                let ring = column.abs().max(row.abs());
                self.dark(place(corner.x, *column), place(corner.y, *row)) != (ring != 2)
            })
            .count()
    }

    /// The QR codes of these corners, and how many threes were looked at.
    pub(crate) fn squares(
        &self,
        corners: &[Corner],
        stop: &dyn Fn() -> bool,
        found: &mut Answer,
    ) -> Option<usize> {
        let mut used = vec![false; corners.len()];
        let mut threes = 0;
        for (index, middle) in corners.iter().enumerate() {
            if index % PATIENCE == 0 && stop() {
                return None;
            }
            if used.get(index).copied().unwrap_or(true) {
                continue;
            }
            // The corners beside and above or below it, with their distances in modules.
            let reach = |other: &Corner, down: bool| {
                let (x, y) = ((other.x - middle.x).abs(), (other.y - middle.y).abs());
                let (along, across) = if down { (y, x) } else { (x, y) };
                let modules = along / ((other.module + middle.module) / 2.0);
                let alike = other.module.max(middle.module) / other.module.min(middle.module);
                (across <= 0.2 * along && (10.0..=175.0).contains(&modules) && alike <= 1.3)
                    .then_some(along)
            };
            let beside = |down: bool| -> Vec<(usize, f64)> {
                let of = |(index, other)| Some((index, reach(other, down)?));
                corners.iter().enumerate().filter_map(of).collect()
            };
            let (across, down) = (beside(false), beside(true));
            let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
            for (one, width) in &across {
                let square = |(_, height): &&(usize, f64)| {
                    (width - height).abs() <= 0.1 * width.max(*height)
                };
                let with = |(two, height): &(usize, f64)| (width + height, *one, *two);
                pairs.extend(down.iter().filter(square).map(with));
            }
            // A code's own corners are nearer to each other than to its neighbor's.
            pairs.sort_by(|one, other| one.0.total_cmp(&other.0));
            for (_, one, two) in pairs {
                let taken = |index: usize| used.get(index).copied().unwrap_or(true);
                if taken(index) {
                    break;
                }
                let (Some(a), Some(b)) = (corners.get(one), corners.get(two)) else {
                    continue;
                };
                if taken(one) || taken(two) {
                    continue;
                }
                threes += 1;
                if threes > THREES {
                    return Some(THREES);
                }
                if self.square([middle, a, b], found) {
                    for index in [index, one, two] {
                        if let Some(used) = used.get_mut(index) {
                            *used = true;
                        }
                    }
                }
            }
        }
        // A corner no three has taken: the rest of its code lies beyond an edge.
        if self.field.open() {
            let lone = corners.iter().zip(&used).filter(|(_, used)| !**used);
            found.cut.extend(lone.map(|(corner, _)| {
                let reach = REACH * corner.module;
                Cut {
                    rect: [
                        corner.x - reach,
                        corner.y - reach,
                        corner.x + reach,
                        corner.y + reach,
                    ],
                    told: true,
                }
            }));
        }
        Some(threes)
    }

    /// Reads the QR code of three corners, the middle one first; whether there is one.
    fn square(&self, [middle, a, b]: [&Corner; 3], found: &mut Answer) -> bool {
        let way = |to: &Corner| (to.x - middle.x, to.y - middle.y);
        // The second corner is the one at the right of the middle one, when that is above both.
        let (right, down) = {
            let ((ax, ay), (bx, by)) = (way(a), way(b));
            if ax * by - ay * bx > 0.0 {
                ((ax, ay), (bx, by))
            } else {
                ((bx, by), (ax, ay))
            }
        };
        let module = (middle.module + a.module + b.module) / 3.0;
        let between = (right.0.hypot(right.1) + down.0.hypot(down.1)) / 2.0 / module;
        // The middles stand 7 modules less apart than the code is wide, 17 and 4 a version.
        let version = (between - 10.0) / 4.0;
        let near = version.round();
        let next = if version < near {
            near - 1.0
        } else {
            near + 1.0
        };
        let mut seen = None;
        for version in [near, next, 2.0 * near - next] {
            if !(1.0..=40.0).contains(&version) {
                continue;
            }
            let side = 17 + 4 * version as usize;
            let mut square = Square {
                middle,
                right,
                down,
                side,
                bend: (0.0, 0.0),
            };
            // The two timing lines alternate, dark first; each may have one wrong in ten.
            let length = side - 16;
            let wrong = |down: bool| {
                (8..side - 8)
                    .filter(|index| {
                        let cell = if down { (6, *index) } else { (*index, 6) };
                        let (x, y) = square.at(cell);
                        self.dark(x, y) != index.is_multiple_of(2)
                    })
                    .count()
            };
            let worst = wrong(false).max(wrong(true));
            if 10 * worst <= 3 * length {
                seen = seen.or(Some(square.corners()));
            }
            if 10 * worst > length {
                continue;
            }
            if version > 1.0 {
                square.bend = self.far_corner(&square, module);
            }
            let rows: Vec<Vec<bool>> = (0..side)
                .map(|row| {
                    let cell = |column| square.at((column, row));
                    (0..side).map(cell).map(|(x, y)| self.dark(x, y)).collect()
                })
                .collect();
            if let Some(content) = cells::qr(&rows) {
                let kinds = [Type::Qr, Type::Gs1Qr];
                found
                    .codes
                    .push(self.code(content, kinds, square.corners(), module));
                return true;
            }
        }
        found.places.extend(seen.map(place));
        false
    }

    /// How far the alignment pattern near the far corner stands from where the three corners put
    /// it, as the bend of the whole square.
    fn far_corner(&self, square: &Square<'_>, module: f64) -> (f64, f64) {
        let place = square.side - 7;
        let mut best = (0, 0.0, 0.0, 0.0);
        for (dx, dy) in (-6..=6).flat_map(|y: i32| (-6..=6).map(move |x: i32| (x, y))) {
            let (dx, dy) = (f64::from(dx) * module / 4.0, f64::from(dy) * module / 4.0);
            let right = (0..5usize)
                .flat_map(|row| (0..5usize).map(move |column| (column, row)))
                .filter(|(column, row)| {
                    let (x, y) = square.at((place - 2 + column, place - 2 + row));
                    let ring = column.abs_diff(2).max(row.abs_diff(2));
                    self.dark(x + dx, y + dy) == (ring != 1)
                })
                .count();
            // The middle of all places that fit equally well.
            if right > best.0 {
                best = (right, 1.0, dx, dy);
            } else if right == best.0 {
                best = (right, best.1 + 1.0, best.2 + dx, best.3 + dy);
            }
        }
        let (right, places, dx, dy) = best;
        // Three wrong of 25: the pattern is not there, the three corners alone have to do.
        if right < 22 {
            return (0.0, 0.0);
        }
        let part = square.part(place).powi(2);
        (dx / places / part, dy / places / part)
    }

    fn code(
        &self,
        content: Content,
        [plain, gs1]: [Type; 2],
        corners: [[f64; 2]; 4],
        module: f64,
    ) -> Code {
        Code {
            kind: if content.gs1 { gs1 } else { plain },
            text: content.text,
            add_on: None,
            verdict: Verdict::None,
            corners,
            light: self.light,
            module,
            gain: 0.0,
            tight: false,
        }
    }
}

/// A QR code as its three corners place it: the cell (3, 3) at the middle corner, the cell three
/// from the end along each way to the two others.
struct Square<'a> {
    middle: &'a Corner,
    right: (f64, f64),
    down: (f64, f64),
    /// Cells a side.
    side: usize,
    /// What the far corner stands off.
    bend: (f64, f64),
}

impl Square<'_> {
    /// How far a cell is from the middle corner, the other corners at 1.
    fn part(&self, cell: usize) -> f64 {
        self.point(cell as f64 + 0.5)
    }

    fn point(&self, place: f64) -> f64 {
        (place - 3.5) / (self.side as f64 - 7.0)
    }

    /// The pixels of a place along both ways, in parts.
    fn pixel(&self, u: f64, v: f64) -> (f64, f64) {
        (
            self.middle.x + u * self.right.0 + v * self.down.0 + u * v * self.bend.0,
            self.middle.y + u * self.right.1 + v * self.down.1 + u * v * self.bend.1,
        )
    }

    /// The middle of the cell of this column and row.
    fn at(&self, (column, row): (usize, usize)) -> (f64, f64) {
        self.pixel(self.part(column), self.part(row))
    }

    /// Its corners in pixels, from its own lower left, clockwise.
    fn corners(&self) -> [[f64; 2]; 4] {
        let (near, far) = (self.point(0.0), self.point(self.side as f64));
        [(near, far), (near, near), (far, near), (far, far)].map(|(u, v)| {
            let (x, y) = self.pixel(u, v);
            [x, y]
        })
    }
}

/// A code whose fixed patterns stand and whose cells give no content.
fn place(corners: [[f64; 2]; 4]) -> Place {
    Place {
        rect: around(&corners),
        read: None,
        again: AGAIN,
        told: true,
        corners,
        turn: 0.0,
    }
}

// Data Matrix.

/// The other side of a Data Matrix with this side of ECC 200, as far as there is one: the square,
/// and the six rectangles either way round.
fn sides_with(side: usize) -> impl Iterator<Item = usize> {
    const SQUARES: [usize; 24] = [
        10, 12, 14, 16, 18, 20, 22, 24, 26, 32, 36, 40, 44, 48, 52, 64, 72, 80, 88, 96, 104, 120,
        132, 144,
    ];
    const RECTANGLES: [(usize, usize); 6] =
        [(8, 18), (8, 32), (12, 26), (12, 36), (16, 36), (16, 48)];
    let square = SQUARES.into_iter().filter(move |size| *size == side);
    let rest = RECTANGLES
        .into_iter()
        .filter_map(move |(short, long)| match side {
            _ if side == short => Some(long),
            _ if side == long => Some(short),
            _ => None,
        });
    square.chain(rest)
}

/// An alternating side on a line: its ends with the gain taken out, its module, its dark cells.
struct Side {
    left: f64,
    module: f64,
    gain: f64,
    pairs: usize,
}

/// A Data Matrix as it stands on the plate.
struct Block {
    left: f64,
    top: f64,
    /// The module across and down.
    modules: [f64; 2],
    columns: usize,
    rows: usize,
    /// Where its solid corner is.
    solid_right: bool,
    solid_top: bool,
}

impl Block {
    fn at(&self, column: usize, row: usize) -> (f64, f64) {
        let [across, down] = self.modules;
        (
            self.left + (column as f64 + 0.5) * across,
            self.top + (row as f64 + 0.5) * down,
        )
    }

    /// Its corners in pixels, from the solid one, its own lower left, clockwise.
    fn corners(&self) -> [[f64; 2]; 4] {
        let (right, bottom) = (
            self.left + self.columns as f64 * self.modules[0],
            self.top + self.rows as f64 * self.modules[1],
        );
        let mut corners = [
            [self.left, bottom],
            [self.left, self.top],
            [right, self.top],
            [right, bottom],
        ];
        corners.rotate_left(match (self.solid_right, self.solid_top) {
            (false, false) => 0,
            (false, true) => 1,
            (true, true) => 2,
            (true, false) => 3,
        });
        corners
    }
}

impl Ink<'_> {
    /// The Data Matrix codes one of whose alternating sides a line crosses: in every quarter turn
    /// one lies along the rows.
    fn sides(&self, stretch: &Stretch, y: u32, found: &mut Answer) {
        let edges = &stretch.edges;
        let run = |at: usize| match (edges.get(at), edges.get(at + 1)) {
            (Some(from), Some(to)) => f64::from(to - from),
            _ => f64::NAN,
        };
        let mut first = self.first(stretch);
        while first + 1 < edges.len() {
            // As many pairs as have the widths of the first, to a pixel or a quarter.
            let (bar, space) = (run(first), run(first + 1));
            let like = |one: f64, other: f64| (one - other).abs() <= (0.25 * other).max(1.0);
            let mut last = first;
            while like(run(last + 1), space) && like(run(last + 2), bar) {
                last += 2;
            }
            let pairs = (last - first) / 2 + 1;
            let start = edges.get(first).copied().unwrap_or(0);
            let module = edges.get(last).map_or(0.0, |end| f64::from(end - start))
                / (2 * pairs).saturating_sub(2).max(1) as f64;
            if pairs >= 4 && module >= LEAST {
                let bars = (first..=last).step_by(2).map(run).sum::<f64>();
                let gain = bars / pairs as f64 - module;
                if gain.abs() < 0.7 * module {
                    let side = Side {
                        left: f64::from(start) + gain / 2.0,
                        module,
                        gain,
                        pairs,
                    };
                    self.side(&side, f64::from(y) + 0.5, found);
                }
            }
            // The last one may begin the next sequence: what stands before a code as far away as
            // it likes, and is as wide as a module, is not its first bar.
            first = if last > first { last } else { last + 2 };
        }
    }

    fn side(&self, side: &Side, y: f64, found: &mut Answer) {
        let columns = 2 * side.pairs;
        if sides_with(columns).next().is_none() {
            return;
        }
        let middle = side.left + (columns as f64 - 1.0) / 2.0 * side.module;
        let inside = |code: &Code| {
            let [x0, y0, x1, y1] = code.rect();
            !is_linear(code.kind) && x0 < middle && middle < x1 && y0 < y && y < y1
        };
        if found.codes.iter().any(inside) {
            return;
        }
        // Where its dark cells end above and below, the median of those that are not at an end:
        // one of these may belong to the solid side.
        let end = |way: f64| {
            let reach = (1.5 * side.module) as usize + 2;
            let mut ends: Vec<f64> = (1..side.pairs - 1)
                .map(|pair| {
                    let x = side.left + (2.0 * pair as f64 + 0.5) * side.module;
                    let dark = |step: &usize| self.dark(x, y + way * *step as f64);
                    (1..reach).take_while(dark).count() as f64
                })
                .collect();
            ends.sort_by(f64::total_cmp);
            let median = ends.get(ends.len() / 2).copied().unwrap_or(0.0);
            // The edge of that pixel, the gain taken out.
            y + way * (median + 0.5 - side.gain / 2.0)
        };
        let (above, below) = (end(-1.0), end(1.0));
        for rows in sides_with(columns) {
            for (solid_right, solid_top) in
                [(false, false), (true, false), (false, true), (true, true)]
            {
                // The side crossed is the one across from the solid row, and its light end is
                // across from the solid column.
                let left = side.left - if solid_right { side.module } else { 0.0 };
                let solid = if solid_right {
                    columns as f64 - 0.5
                } else {
                    0.5
                };
                let (from, way) = if solid_top {
                    (below, -1.0)
                } else {
                    (above, 1.0)
                };
                // The solid column is dark from end to end and gives the module down: four pairs
                // across know theirs to a sixth of a pixel, 32 rows on that is a whole cell.
                let long = (1.2 * rows as f64 * side.module) as usize;
                let dark =
                    |step: &usize| self.dark(left + solid * side.module, y + way * *step as f64);
                let end = y + way * ((0..long).take_while(dark).count() as f64 - 0.5);
                let down = ((end - from).abs() - side.gain / 2.0) / rows as f64;
                let down = if (down / side.module - 1.0).abs() < 0.1 {
                    down
                } else {
                    side.module
                };
                let block = Block {
                    left,
                    top: if solid_top {
                        below - rows as f64 * down
                    } else {
                        above
                    },
                    modules: [side.module, down],
                    columns,
                    rows,
                    solid_right,
                    solid_top,
                };
                if self.framed(&block) {
                    match self.block(&block) {
                        Some(code) => {
                            found.codes.push(code);
                            return;
                        }
                        None if self.lone(&block) => found.places.push(place(block.corners())),
                        None => {}
                    }
                }
            }
        }
    }

    /// The Data Matrix side a stretch holds where an edge cuts it, at either of its ends: from its
    /// second run on at least [`RUNS_OUT`] of two widths in turn; its dark cells end within a
    /// module and a half on one side, where it is light all along, and beyond the other side
    /// something is dark. Named with the square inward of its length, never told.
    fn runs_out(&self, stretch: &Stretch, down: bool, at: u32, found: &mut Answer) {
        let edges = &stretch.edges;
        let first = self.first(stretch);
        let [from, to] = self.field.cut_ends(down, edges);
        // The runs from the edge inward: where each begins and ends, and whether it is dark.
        let forward = (0..edges.len().saturating_sub(1)).map(|run| {
            let (start, end) = (edges.get(run), edges.get(run + 1));
            let span = (
                f64::from(*start.unwrap_or(&0)),
                f64::from(*end.unwrap_or(&0)),
            );
            (span, run % 2 == first)
        });
        if from.is_some() {
            let runs: Vec<_> = forward.clone().collect();
            self.side_out(&runs, down, at, found);
        }
        if to.is_some() {
            let runs: Vec<_> = forward.rev().map(|((a, b), dark)| ((b, a), dark)).collect();
            self.side_out(&runs, down, at, found);
        }
    }

    /// `runs` from the edge inward, each as where it begins and ends along the line.
    fn side_out(&self, runs: &[((f64, f64), bool)], down: bool, at: u32, found: &mut Answer) {
        let width = |run: &((f64, f64), bool)| (run.0.1 - run.0.0).abs();
        let like = |one: f64, other: f64| (one - other).abs() <= (0.25 * other).max(1.0);
        let (Some(one), Some(two)) = (runs.get(1), runs.get(2)) else {
            return;
        };
        let pair = (width(one), width(two));
        let count = 1
            + (runs.iter().skip(1))
                .enumerate()
                .take_while(|(index, run)| {
                    like(width(run), if index % 2 == 0 { pair.0 } else { pair.1 })
                })
                .count();
        let Some(((edge, _), _)) = runs.first() else {
            return;
        };
        let Some(((_, end), _)) = runs.get(count - 1) else {
            return;
        };
        let side = runs.get(1..count).unwrap_or_default();
        let module = (end - one.0.0).abs() / side.len() as f64;
        let bars: Vec<f64> = (side.iter().filter(|run| run.1)).map(width).collect();
        let gain = bars.iter().sum::<f64>() / bars.len().max(1) as f64 - module;
        if side.len() < RUNS_OUT || module < LEAST || gain.abs() >= 0.7 * module {
            return;
        }
        let across = f64::from(at) + 0.5;
        // A pixel `off` pixels across from the line, `along` it.
        let dark = |along: f64, off: f64| {
            if down {
                self.dark(across + off, along)
            } else {
                self.dark(along, across + off)
            }
        };
        let reach = (1.5 * module).ceil();
        let (low, high) = (edge.min(*end), edge.max(*end));
        let along = || (low as i64..high as i64).map(|at| at as f64 + 0.5);
        // Within a module and a half on one side, the cells but those at its ends.
        let cells = || (side.iter().filter(|run| run.1)).skip(1);
        let ends = |way: f64| {
            cells().all(|((a, b), _)| {
                let middle = (a + b) / 2.0;
                (1..=reach as i64).any(|step| !dark(middle, way * step as f64))
            })
        };
        let out = [-1.0, 1.0].into_iter().find(|way| {
            ends(*way)
                && along().all(|at| !dark(at, way * (reach + 1.0)))
                && along().any(|at| dark(at, -way * (reach + 1.0)))
        });
        let Some(way) = out else { return };
        let length = high - low;
        let (near, far) = (across + way * reach, across - way * length);
        let rect = if down {
            [near.min(far), low, near.max(far), high]
        } else {
            [low, near.min(far), high, near.max(far)]
        };
        found.cut.push(Cut { rect, told: false });
    }

    /// Whether two sides are solid and two alternate, each with at most one wrong in ten.
    fn framed(&self, block: &Block) -> bool {
        let (columns, rows) = (block.columns, block.rows);
        let solid = (
            if block.solid_right { columns - 1 } else { 0 },
            if block.solid_top { 0 } else { rows - 1 },
        );
        let dark = |column: usize, row: usize| {
            let (x, y) = block.at(column, row);
            self.dark(x, y)
        };
        let holds = |length: usize, right: &dyn Fn(usize) -> bool| {
            10 * (0..length).filter(|index| !right(*index)).count() <= length
        };
        holds(rows, &|row| dark(solid.0, row))
            && holds(columns, &|column| dark(column, solid.1))
            && holds(rows, &|row| {
                dark(columns - 1 - solid.0, row) == row.abs_diff(solid.1).is_multiple_of(2)
            })
            && holds(columns, &|column| {
                dark(column, rows - 1 - solid.1) == column.abs_diff(solid.0).is_multiple_of(2)
            })
    }

    /// Whether it is light along the outside of both solid sides, one module wide: the margin of a
    /// code. The fine screen of a picture has such frames everywhere, in its middle.
    fn lone(&self, block: &Block) -> bool {
        let [across, down] = block.modules;
        let (columns, rows) = (block.columns as f64, block.rows as f64);
        let x = block.left
            + across
                * if block.solid_right {
                    columns + 0.5
                } else {
                    -0.5
                };
        let y = block.top + down * if block.solid_top { -0.5 } else { rows + 0.5 };
        let beside = (0..block.rows).filter(|row| self.dark(x, block.at(0, *row).1));
        let along = (0..block.columns).filter(|column| self.dark(block.at(*column, 0).0, y));
        10 * beside.count() <= block.rows && 10 * along.count() <= block.columns
    }

    /// The content of a block, its cells turned until the solid corner is at the lower left. The
    /// frame of a code seen from behind is the same, with its cells across the diagonal.
    fn block(&self, block: &Block) -> Option<Code> {
        let (columns, rows) = (block.columns, block.rows);
        let cell = |up: usize, right: usize, mirrored: bool| {
            // `up` from the solid row along one solid side and `right` along the other. Turned
            // clockwise the code's own right goes down, its own up to the right, and so on.
            let turned = block.solid_right != block.solid_top;
            let (along, across) = if turned != mirrored {
                (up, right)
            } else {
                (right, up)
            };
            let column = if block.solid_right {
                (columns - 1).checked_sub(along)
            } else {
                Some(along)
            };
            let row = if block.solid_top {
                Some(across)
            } else {
                (rows - 1).checked_sub(across)
            };
            let (Some(column), Some(row)) = (column, row) else {
                return false;
            };
            let (x, y) = block.at(column, row);
            self.dark(x, y)
        };
        for mirrored in [false, true] {
            let turned = block.solid_right != block.solid_top;
            let (wide, high) = if turned != mirrored {
                (rows, columns)
            } else {
                (columns, rows)
            };
            // The rectangles lie on their long side.
            if high > wide {
                continue;
            }
            let cells: Vec<Vec<bool>> = (0..high)
                .rev()
                .map(|up| (0..wide).map(|right| cell(up, right, mirrored)).collect())
                .collect();
            if let Some(content) = cells::data_matrix(&cells) {
                let kinds = [Type::DataMatrix, Type::Gs1DataMatrix];
                let module = block.modules.iter().sum::<f64>() / 2.0;
                return Some(self.code(content, kinds, block.corners(), module));
            }
        }
        None
    }
}

/// For the test of the bounds: the corners of one color of a plate, and the threes looked at.
#[cfg(test)]
pub(crate) fn bounds(bits: &crate::Bits) -> (usize, usize) {
    let field = Field {
        bits,
        area: [0, 0, bits.width(), bits.height()],
        mm: 300.0 / 25.4,
    };
    let ink = Ink {
        field: &field,
        light: false,
    };
    let mut corners = Corners::default();
    for y in grid(STEP, 0, bits.height()) {
        for stretch in bits.line(false, y, 0, bits.width()) {
            ink.corners(&stretch, y, &mut corners);
        }
    }
    let threes = ink.squares(&corners.all, &|| false, &mut Answer::default());
    (corners.all.len(), threes.unwrap_or(0))
}

/// The cells along a side of a matrix code read, `side` pixels long as measured and its module
/// about `module` pixels as read: the whole number nearest, for its measure.
///
pub fn cells(side: f64, module: f64) -> f64 {
    (side / module).round().max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_asks_only_the_corners_beside_it() {
        // The most corners a plate keeps, 80 in a row, their modules from 2 to 5 pixels.
        let corners: Vec<Corner> = (0..CORNERS - 1)
            .map(|index| Corner {
                x: 20.5 + 43.0 * (index % 80) as f64,
                y: 20.5 + 43.0 * (index / 80) as f64,
                module: 2.0 + (index % 4) as f64,
            })
            .collect();
        let mut kept = Corners::default();
        corners.iter().for_each(|corner| kept.put(*corner));
        // The places of a field of bars over and below them; what all 5999 say is the answer.
        let (mut asked, mut places, mut known) = (0, 0, 0);
        for (x, y) in (0..250).flat_map(|x| (0..16).map(move |y| (x, y))) {
            let (x, y) = (14.0 * f64::from(x) + 0.5, 240.0 * f64::from(y) + 0.5);
            for module in [2.0, 5.0, 40.0] {
                let all = corners.iter().any(|corner| {
                    (corner.x - x).abs() < 2.0 * module && (corner.y - y).abs() < 4.0 * module
                });
                assert_eq!(kept.known(x, y, module), all, "{x} {y} {module}");
                known += usize::from(all);
            }
            asked += kept.beside(x, 2.0 * 2.0).count();
            places += 1;
        }
        assert!(known > 0);
        // A column holds at most one corner of a row of them, and a place meets two columns.
        assert!(asked <= 2 * 75 * places, "{asked} of {places}");
    }
}
