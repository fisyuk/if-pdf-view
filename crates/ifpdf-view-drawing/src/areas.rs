//! The areas an extension fills over the page: groups of objects in
//! default user space into a plane of coverage a group over each cell ([`area_planes`]), the planes
//! into one layer of the groups' colors ([`area_layer`]), the layer over the picture
//! ([`area_over`]). Where groups overlap, the picture is hatched in their colors.
//!
//! The inside of an object goes by winding numbers on sample lines, [`LINES`] to a pixel row, each
//! span exact across. Signed areas summed in a pixel would cancel two outlines of opposite
//! directions wherever they lie in it.

use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};

use ifpdf_host::Cancel;

use crate::compose::overlap;
use crate::{DrawError, Region, canceled};

/// The sample lines of a pixel row.
const LINES: usize = 4;

/// The height, pixels, under which an object has one line of its own: it could lie between two
/// sample lines.
const THIN: f64 = 1.0 / LINES as f64;

/// How far past a cell's side a box must lie to be skipped, pixels: a box and its points go through
/// the matrix by different sums, and a point the box puts past a line must not be on it.
const SLACK: f64 = 1e-6;

/// Shapes laid out for the filler. A box is left, bottom, right, top.
#[derive(Clone, Copy, Debug)]
pub struct Areas<'a> {
    /// Each group whether its rule is even-odd (else nonzero), and its range of `objects`.
    pub groups: &'a [(bool, Range<u32>)],
    /// Each object its box and its range of `runs`.
    pub objects: &'a [([f64; 4], Range<u32>)],
    /// Each run of segments its box and its range of `points`; the last of them is the next run's
    /// first. Every outline is closed.
    pub runs: &'a [([f64; 4], Range<u32>)],
    pub points: &'a [[f64; 2]],
}

/// A cell to fill: the matrix from default user space to its pixels, its top left at the origin, and
/// its columns and rows.
pub type AreaCell = ([f64; 6], [usize; 2]);

/// The planes of a cell: of each group present there its place among the groups and its coverage of
/// each pixel, 0 to 255, row by row.
pub type AreaPlanes = Vec<(usize, Vec<u8>)>;

/// The items of a range, none past the end.
fn ranged<'a, T>(items: &'a [T], range: &Range<u32>) -> &'a [T] {
    (items.get(range.start as usize..range.end as usize)).unwrap_or_default()
}

/// The planes of `cells`, in their order, on up to `threads` threads, which take the cells one at a
/// time: objects gathered in one place of the page fall to all of them. A stop is
/// looked at between objects.
pub fn area_planes(
    areas: &Areas<'_>,
    cells: &[AreaCell],
    threads: usize,
    cancel: &Cancel,
) -> Result<Vec<AreaPlanes>, DrawError> {
    let next = AtomicUsize::new(0);
    let work = || {
        let mut filler = Filler::default();
        let mut made = Vec::new();
        loop {
            let place = next.fetch_add(1, Ordering::Relaxed);
            let Some((matrix, size)) = cells.get(place) else {
                return Ok(made);
            };
            made.push((place, filler.cell(areas, *matrix, *size, cancel)?));
        }
    };
    let made: Vec<Result<Vec<(usize, AreaPlanes)>, DrawError>> = std::thread::scope(|scope| {
        let others = 1..threads.min(cells.len());
        let others: Vec<_> = others.map(|_| scope.spawn(work)).collect();
        let first = work();
        // All joined before a panic goes on, so that it is the filler's own.
        let others: Vec<_> = others.into_iter().map(|other| other.join()).collect();
        let others = (others.into_iter())
            .map(|other| other.unwrap_or_else(|payload| std::panic::resume_unwind(payload)));
        std::iter::once(first).chain(others).collect()
    });
    let mut planes = vec![AreaPlanes::new(); cells.len()];
    for made in made {
        for (place, cell) in made? {
            if let Some(slot) = planes.get_mut(place) {
                *slot = cell;
            }
        }
    }
    Ok(planes)
}

/// Where the sample lines of an object lie: line k at `(k + first) / per` pixels, `count` of them,
/// each worth `weight` of the coverage of a pixel in it, in the row `row` or, with none, a row for
/// every [`LINES`].
struct Sampling {
    per: f64,
    first: f64,
    count: usize,
    weight: f64,
    row: Option<usize>,
}

/// What a thread fills cells with, kept from one to the next.
#[derive(Default)]
struct Filler {
    /// Of each sample line the crossings of the object within the cell: where, and which way.
    crossings: Vec<Vec<(f32, i32)>>,
    /// Of each sample line the winding number at the cell's left side.
    left: Vec<i32>,
    /// Of each pixel, and one more a row, how much more of it than of the one before it is covered:
    /// the sum of a group's objects.
    steps: Vec<f64>,
}

impl Filler {
    fn cell(
        &mut self,
        areas: &Areas<'_>,
        matrix: [f64; 6],
        [columns, rows]: [usize; 2],
        cancel: &Cancel,
    ) -> Result<AreaPlanes, DrawError> {
        let mut planes = AreaPlanes::new();
        if columns == 0 || rows == 0 {
            return Ok(planes);
        }
        let stride = columns + 1;
        self.crossings.resize_with(rows * LINES, Vec::new);
        self.left.resize(rows * LINES, 0);
        self.steps.clear();
        self.steps.resize(stride * rows, 0.0);
        for (group, (even_odd, objects)) in areas.groups.iter().enumerate() {
            if canceled(cancel) {
                return Err(DrawError::Canceled);
            }
            let mut full = false;
            // The rows a group's object touches.
            let mut touched = rows..0;
            for (bounds, runs) in ranged(areas.objects, objects) {
                let [x0, y0, x1, y1] = placed(matrix, *bounds);
                // A number past what the matrix can carry is past every cell.
                let meets = x1 > 0.0 && x0 < columns as f64 && y1 > 0.0 && y0 < rows as f64;
                if !meets {
                    continue;
                }
                if canceled(cancel) {
                    return Err(DrawError::Canceled);
                }
                let lines = if y1 - y0 < THIN {
                    let middle = (y0 + y1) / 2.0;
                    if middle < 0.0 || middle >= rows as f64 {
                        continue;
                    }
                    Sampling {
                        per: 1.0,
                        first: middle,
                        count: 1,
                        weight: y1 - y0,
                        row: Some(middle as usize),
                    }
                } else {
                    Sampling {
                        per: LINES as f64,
                        first: 0.5,
                        count: rows * LINES,
                        weight: THIN,
                        row: None,
                    }
                };
                // The lines the object's box holds, one more each way for its rounding.
                let line = |y: f64| (y * lines.per - lines.first).clamp(-1.0, lines.count as f64);
                let from = (line(y0).ceil() - 1.0).max(0.0) as usize;
                let to = ((line(y1).ceil() + 1.0) as usize).min(lines.count);
                for (bounds, points) in ranged(areas.runs, runs) {
                    self.run(
                        matrix,
                        *bounds,
                        ranged(areas.points, points),
                        &lines,
                        columns,
                    );
                }
                full = self.cover(&lines, from..to, *even_odd, stride) && lines.row.is_none();
                if full {
                    break;
                }
                let of = |line: usize| lines.row.unwrap_or(line / LINES);
                touched.start = touched.start.min(of(from));
                touched.end = touched.end.max(of(to.max(1) - 1) + 1);
            }
            let plane = if full {
                self.steps.fill(0.0);
                Some(vec![u8::MAX; columns * rows])
            } else {
                self.summed(touched, [columns, rows])
            };
            planes.extend(plane.map(|plane| (group, plane)));
        }
        Ok(planes)
    }

    /// Counts the crossings of a run's segments with the sample lines.
    fn run(
        &mut self,
        matrix: [f64; 6],
        bounds: [f64; 4],
        points: &[[f64; 2]],
        lines: &Sampling,
        columns: usize,
    ) {
        let [x0, y0, x1, y1] = placed(matrix, bounds);
        let line = |y: f64| y * lines.per - lines.first;
        if line(y1) < -SLACK
            || line(y0) > (lines.count - 1) as f64 + SLACK
            || x0 > columns as f64 + SLACK
        {
            return;
        }
        let [a, b, c, d, e, f] = matrix;
        let place = |[x, y]: [f64; 2]| [a * x + c * y + e, line(b * x + d * y + f)];
        if x1 < -SLACK {
            // On every line the sum of the crossings of its segments is that of the one from its
            // first point to its last.
            if let [first, .., last] = points {
                self.segment(place(*first), place(*last), columns);
            }
            return;
        }
        let mut points = points.iter().map(|point| place(*point));
        let Some(mut from) = points.next() else {
            return;
        };
        for to in points {
            self.segment(from, to, columns);
            from = to;
        }
    }

    /// The crossings of a segment, its ends in pixels across and in sample lines down: a line at the
    /// upper end is crossed, one at the lower is not, so that two segments that meet on a line cross
    /// it once.
    fn segment(&mut self, p: [f64; 2], q: [f64; 2], columns: usize) {
        let (upper, lower, way) = if p[1] < q[1] { (p, q, 1) } else { (q, p, -1) };
        let count = self.left.len();
        let place = |line: f64| line.ceil().clamp(0.0, count as f64) as usize;
        let (from, to) = (place(upper[1]), place(lower[1]));
        if from >= to {
            return;
        }
        let slope = (lower[0] - upper[0]) / (lower[1] - upper[1]);
        let (Some(crossings), Some(left)) = (
            self.crossings.get_mut(from..to),
            self.left.get_mut(from..to),
        ) else {
            return;
        };
        for ((crossings, left), line) in crossings.iter_mut().zip(left).zip(from..) {
            let x = upper[0] + (line as f64 - upper[1]) * slope;
            if x >= columns as f64 {
                continue;
            }
            if x > 0.0 {
                crossings.push((x as f32, way));
            } else {
                *left += way;
            }
        }
    }

    /// Adds the object whose crossings are counted on the lines `on` to the group's, and forgets
    /// them. Whether it covers the cell whole, each line crossed at the cell's left side alone.
    fn cover(&mut self, lines: &Sampling, on: Range<usize>, even_odd: bool, stride: usize) -> bool {
        let inside = |winding: i32| {
            if even_odd {
                winding & 1 != 0
            } else {
                winding != 0
            }
        };
        let mut whole = on == (0..lines.count);
        let (Some(crossings), Some(left)) = (
            self.crossings.get_mut(on.clone()),
            self.left.get_mut(on.clone()),
        ) else {
            return false;
        };
        for ((crossings, left), line) in crossings.iter_mut().zip(left).zip(on) {
            let mut winding = std::mem::take(left);
            let mut within = inside(winding);
            whole &= within && crossings.is_empty();
            if !within && crossings.is_empty() {
                continue;
            }
            let row = lines.row.unwrap_or(line / LINES) * stride;
            let Some(steps) = self.steps.get_mut(row..row + stride) else {
                crossings.clear();
                continue;
            };
            if within && let Some(first) = steps.first_mut() {
                *first += lines.weight;
            }
            crossings.sort_unstable_by(|(x, _), (y, _)| x.total_cmp(y));
            for (x, way) in crossings.drain(..) {
                winding += way;
                if inside(winding) == within {
                    continue;
                }
                within = !within;
                let weight = if within { lines.weight } else { -lines.weight };
                // The rest of its pixel, then every pixel after it.
                let part = weight * f64::from(x.fract());
                let at = x as usize;
                if let Some(step) = steps.get_mut(at) {
                    *step += weight - part;
                }
                if let Some(step) = steps.get_mut(at + 1) {
                    *step += part;
                }
            }
        }
        whole
    }

    /// The group's plane from the sums of the rows `touched`, which go back to nothing: the
    /// coverages of its objects add up to full, rounded once. `None` where nothing is covered.
    fn summed(&mut self, touched: Range<usize>, [columns, rows]: [usize; 2]) -> Option<Vec<u8>> {
        if touched.is_empty() {
            return None;
        }
        let stride = columns + 1;
        let mut plane = vec![0u8; columns * rows];
        let mut any = 0;
        let steps = self.steps.chunks_mut(stride);
        for (steps, plane) in (steps.zip(plane.chunks_mut(columns)))
            .take(touched.end)
            .skip(touched.start)
        {
            let mut covered = 0.0;
            for (step, pixel) in steps.iter().zip(plane) {
                covered += step;
                *pixel = (covered.min(1.0) * 255.0 + 0.5) as u8;
                any |= *pixel;
            }
            steps.fill(0.0);
        }
        (any > 0).then_some(plane)
    }
}

/// A box through `matrix`: left, top, right, bottom.
fn placed([a, b, c, d, e, f]: [f64; 6], [x0, y0, x1, y1]: [f64; 4]) -> [f64; 4] {
    let (x, y) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let (w, h) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
    let (across, down) = (a * x + c * y + e, b * x + d * y + f);
    let (w, h) = (a.abs() * w + c.abs() * h, b.abs() * w + d.abs() * h);
    [across - w, down - h, across + w, down + h]
}

/// The layer of a cell: RGBA over `region` of the picture's raster, each
/// pixel the sum of the groups' colors and the sum of their shares, both by the groups' opacities.
/// `looks` is of each group its color (the display's sRGB) and its opacity in percent; one of 0 is
/// not there. Of the groups that cover a pixel, the one whose stripe it lies in takes its coverage
/// first, the others what is left, in their order; the stripes, `stripe` pixels wide, go by the
/// raster, so they run on from cell to cell. `None` where no group is shown.
pub fn area_layer(
    planes: &[(usize, Vec<u8>)],
    looks: &[([u8; 3], u32)],
    region: Region,
    stripe: u32,
) -> Option<Vec<u8>> {
    let shown: Vec<(&[u8], [u32; 3], u32)> = (planes.iter())
        .filter_map(|(group, plane)| {
            let (color, opacity) = looks.get(*group)?;
            (*opacity > 0).then(|| (plane.as_slice(), color.map(u32::from), (*opacity).min(100)))
        })
        .collect();
    if shown.is_empty() {
        return None;
    }
    let stripe = u64::from(stripe.max(1));
    let (columns, rows) = (region.width as usize, region.height as usize);
    let mut layer = vec![0u8; columns * rows * 4];
    // The groups that cover the pixel: their coverage, color and opacity.
    let mut here: Vec<(u32, [u32; 3], u32)> = Vec::with_capacity(shown.len());
    let mut any = false;
    for (at, pixel) in layer.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        here.clear();
        here.extend(shown.iter().filter_map(|(plane, color, opacity)| {
            let covered = plane.get(at).copied().filter(|covered| *covered > 0)?;
            Some((u32::from(covered), *color, *opacity))
        }));
        let first = match here.len() {
            0 => continue,
            1 => 0,
            many => {
                let x = u64::from(region.x) + (at % columns.max(1)) as u64;
                let y = u64::from(region.y) + (at / columns.max(1)) as u64;
                ((x + y) / stripe % many as u64) as usize
            }
        };
        let (mut left, mut opaque, mut sums) = (255, 0, [0; 3]);
        let others = (here.iter().enumerate()).filter(|(place, _)| *place != first);
        let others = others.map(|(_, group)| group);
        for (covered, color, opacity) in here.get(first).into_iter().chain(others) {
            let share = left.min(*covered);
            left -= share;
            let weight = share * opacity;
            opaque += weight;
            for (sum, color) in sums.iter_mut().zip(color) {
                *sum += weight * color;
            }
        }
        let [r, g, b] = sums.map(|sum| ((sum + 12_750) / 25_500) as u8);
        *pixel = [r, g, b, ((opaque + 50) / 100) as u8];
        any = true;
    }
    any.then_some(layer)
}

/// Lays a layer of [`area_layer`] over `rgba`, rows of `width` pixels whose top left is `origin`,
/// clipped: each pixel of `region` keeps what the groups' shares leave of it, and takes their
/// colors. Alpha stays.
pub fn area_over(region: Region, layer: &[u8], rgba: &mut [u8], origin: (u32, u32), width: u32) {
    let rows = u32::try_from(rgba.len() / (width.max(1) as usize * 4)).unwrap_or(u32::MAX);
    let Some((left, right, top, bottom)) = overlap(origin, width, rows, region) else {
        return;
    };
    let span = (right - left) as usize * 4;
    for y in top..bottom {
        let from =
            ((y - region.y) as usize * region.width as usize + (left - region.x) as usize) * 4;
        let to = ((y - origin.1) as usize * width as usize + (left - origin.0) as usize) * 4;
        let (Some(layer), Some(row)) = (layer.get(from..from + span), rgba.get_mut(to..to + span))
        else {
            continue;
        };
        let layer = layer.as_chunks::<4>().0;
        for (pixel, [r, g, b, opaque]) in row.as_chunks_mut::<4>().0.iter_mut().zip(layer) {
            if *opaque == 0 {
                continue;
            }
            let keep = 255 - u32::from(*opaque);
            for (channel, color) in pixel.iter_mut().zip([r, g, b]) {
                let under = (u32::from(*channel) * keep + 127) / 255;
                *channel = color.saturating_add(under as u8);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use ifpdf_view_extension::{AreaGroup, AreaShapes, FillRule};

    use super::*;

    const SAME: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

    /// The planes of `groups` over `cells`, as the job asks for them.
    fn planes(groups: Vec<AreaGroup>, cells: &[AreaCell]) -> Vec<AreaPlanes> {
        let shapes = AreaShapes::new(groups).expect("the shapes");
        let rule = |(rule, objects): &(FillRule, Range<u32>)| {
            (*rule == FillRule::EvenOdd, objects.clone())
        };
        let groups: Vec<_> = shapes.groups().iter().map(rule).collect();
        let areas = Areas {
            groups: &groups,
            objects: shapes.objects(),
            runs: shapes.runs(),
            points: shapes.points(),
        };
        area_planes(&areas, cells, 2, &Cancel::new()).expect("the planes")
    }

    /// The one plane of a group of `objects` over 16 × 16 pixels.
    fn plane(rule: FillRule, objects: Vec<Vec<Vec<[f64; 2]>>>) -> Vec<u8> {
        let mut planes = planes(vec![AreaGroup { rule, objects }], &[(SAME, [16, 16])]);
        let (group, plane) = planes.remove(0).pop().expect("the group is there");
        assert_eq!(group, 0);
        plane
    }

    fn block([left, top, right, bottom]: [f64; 4]) -> Vec<[f64; 2]> {
        vec![[left, top], [right, top], [right, bottom], [left, bottom]]
    }

    fn turned(mut outline: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
        outline.reverse();
        outline
    }

    fn at(plane: &[u8], x: usize, y: usize) -> u8 {
        plane[y * 16 + x]
    }




    #[test]
    fn areas_by_their_rule() {
        use FillRule::{EvenOdd, NonZero};
        // A square in a square: the ring, and what the rule makes of the middle.
        let (outer, inner) = (block([2.0, 2.0, 14.0, 14.0]), block([6.0, 6.0, 10.0, 10.0]));
        for (rule, inner, middle) in [
            (NonZero, inner.clone(), 255),
            (NonZero, turned(inner.clone()), 0),
            (EvenOdd, inner.clone(), 0),
            (EvenOdd, turned(inner), 0),
        ] {
            let plane = plane(rule, vec![vec![outer.clone(), inner]]);
            let found = [at(&plane, 4, 4), at(&plane, 8, 8), at(&plane, 0, 0)];
            assert_eq!(found, [255, middle, 0], "{rule:?}");
        }
        for rule in [NonZero, EvenOdd] {
            // Two dots of opposite directions in one pixel, an eighth of it each.
            let dots = vec![
                block([3.125, 3.0, 3.375, 3.5]),
                turned(block([3.5, 3.0, 3.75, 3.5])),
            ];
            assert_eq!(at(&plane(rule, vec![dots]), 3, 3), 64, "{rule:?}");
            // Two objects of one group over each other: no hole.
            let over = [[2.0, 2.0, 9.0, 9.0], [5.0, 5.0, 12.0, 12.0]].map(|of| vec![block(of)]);
            assert_eq!(at(&plane(rule, over.to_vec()), 7, 7), 255, "{rule:?}");
            // Two that share an edge at half a pixel, upright and level: full across it.
            for (one, other) in [
                ([2.0, 2.0, 5.5, 12.0], [5.5, 2.0, 12.0, 12.0]),
                ([2.0, 2.0, 12.0, 5.5], [2.0, 5.5, 12.0, 12.0]),
            ] {
                let plane = plane(rule, vec![vec![block(one)], vec![block(other)]]);
                let across = (2..12).flat_map(|y| (2..12).map(move |x| (x, y)));
                for (x, y) in across {
                    assert_eq!(at(&plane, x, y), 255, "{rule:?}: {x}, {y}");
                }
            }
            // A bar a tenth of a pixel high covers a tenth, wherever it lies.
            for tenth in 0..10 {
                let top = 3.0 + f64::from(tenth) / 10.0;
                let plane = plane(rule, vec![vec![block([2.0, top, 12.0, top + 0.1])]]);
                let share = at(&plane, 6, 3);
                assert!((25..=26).contains(&share), "{rule:?}, at {top}: {share}");
                assert_eq!([at(&plane, 6, 2), at(&plane, 6, 4)], [0, 0], "at {top}");
            }
        }
    }



    #[test]
    fn a_cell_is_a_piece_of_the_whole() {
        const CELL: usize = 64;
        const COUNT: usize = 1000;
        let outline = (0..COUNT).map(|at| {
            let turn = at as f64 / COUNT as f64 * std::f64::consts::TAU;
            let far = 40.0 + 8.0 * (turn * 25.0).sin();
            [far * turn.cos(), far * turn.sin()]
        });
        let group = AreaGroup {
            rule: FillRule::NonZero,
            objects: vec![vec![outline.collect()]],
        };
        // Turned by 30 degrees, twice as large, its middle in the middle cell.
        let (sin, cos) = 30f64.to_radians().sin_cos();
        let matrix = |x: usize, y: usize| {
            let middle = 1.5 * CELL as f64;
            let [x, y] = [x, y].map(|cell| middle - (cell * CELL) as f64);
            [2.0 * cos, 2.0 * sin, -2.0 * sin, 2.0 * cos, x, y]
        };
        let mut cells = vec![(matrix(0, 0), [3 * CELL; 2])];
        let places = || (0..3).flat_map(|y| (0..3).map(move |x| (x, y)));
        cells.extend(places().map(|(x, y)| (matrix(x, y), [CELL; 2])));
        let planes = planes(vec![group], &cells);
        let (whole, cells) = planes.split_first().expect("the whole and its cells");
        let whole = &whole[0].1;
        for ((column, row), cell) in places().zip(cells) {
            for y in 0..CELL {
                for x in 0..CELL {
                    let expected = whole[(row * CELL + y) * 3 * CELL + column * CELL + x];
                    let found = cell.first().map_or(0, |(_, plane)| plane[y * CELL + x]);
                    let off = expected.abs_diff(found);
                    assert!(off <= 2, "{column}, {row} at {x}, {y}: {found}, {expected}");
                }
            }
        }
    }

    const RED: [u8; 3] = [220, 10, 40];
    const BLUE: [u8; 3] = [20, 60, 250];

    /// The planes of two groups over `region`, each full from its first column to before its last,
    /// laid over artwork of the one gray `under`: the color of each pixel.
    fn laid(
        [red, blue]: [[f64; 2]; 2],
        opacities: [u32; 2],
        region: Region,
        stripe: u32,
        under: u8,
    ) -> Vec<[u8; 3]> {
        let group = |[left, right]: [f64; 2]| AreaGroup {
            rule: FillRule::NonZero,
            objects: vec![vec![block([left, -10.0, right, 1000.0])]],
        };
        let matrix = [
            1.0,
            0.0,
            0.0,
            1.0,
            -f64::from(region.x),
            -f64::from(region.y),
        ];
        let size = [region.width as usize, region.height as usize];
        let planes = planes(vec![group(red), group(blue)], &[(matrix, size)]);
        let looks = [(RED, opacities[0]), (BLUE, opacities[1])];
        let layer = area_layer(&planes[0], &looks, region, stripe).expect("a layer");
        let mut rgba = [under, under, under, 255].repeat(size[0] * size[1]);
        let origin = (region.x, region.y);
        area_over(region, &layer, &mut rgba, origin, region.width);
        rgba.as_chunks::<4>()
            .0
            .iter()
            .map(|[r, g, b, _]| [*r, *g, *b])
            .collect()
    }




    #[test]
    fn areas_share_a_pixel() {
        const SIDE: u32 = crate::TILE_SIDE;
        const STRIPE: u32 = 5;
        let region = |x, y, width, height| Region {
            x,
            y,
            width,
            height,
        };
        // Side by side in the pixel 5: a quarter of it red, the rest blue.
        for under in [0, 255] {
            let row = region(0, 0, 16, 1);
            let row = laid([[0.0, 5.25], [5.25, 16.0]], [100; 2], row, STRIPE, under);
            assert_eq!([row[4], row[6]], [RED, BLUE]);
            for channel in 0..3 {
                let [red, blue] = [RED, BLUE].map(|of| f64::from(of[channel]));
                let off = f64::from(row[5][channel]) - (red * 0.25 + blue * 0.75);
                assert!(off.abs() <= 1.0, "{:?} over {under}", row[5]);
            }
        }
        // Over each other, along a row and along a column of two cells.
        let both = [[-10.0, 1000.0]; 2];
        let cells = |right: bool| {
            let cell = |x, y| laid(both, [100; 2], region(x, y, SIDE, SIDE), STRIPE, 0);
            let next = if right { cell(SIDE, 0) } else { cell(0, SIDE) };
            let step = if right { 1 } else { SIDE as usize };
            let line = |cell: Vec<[u8; 3]>| {
                let line = cell.into_iter().step_by(step).take(SIDE as usize);
                line.collect::<Vec<_>>()
            };
            [line(cell(0, 0)), line(next)].concat()
        };
        for right in [true, false] {
            let line = cells(right);
            assert!(line.iter().all(|color| [RED, BLUE].contains(color)));
            let runs: Vec<&[[u8; 3]]> = line.chunk_by(|one, next| one == next).collect();
            let (last, runs) = runs.split_last().expect("the stripes");
            assert!(last.len() <= STRIPE as usize, "right: {right}");
            let whole = runs.iter().all(|run| run.len() == STRIPE as usize);
            assert!(whole && runs.len() > 2, "right: {right}: broken stripes");
        }
        // The edge of blue over red hides the artwork as each of them does.
        let edge = |under| {
            let row = region(0, 0, 16, 1);
            laid([[-10.0, 100.0], [4.5, 9.5]], [100; 2], row, STRIPE, under)
        };
        assert_eq!(edge(0), edge(255));
        // A hidden group hatches nothing.
        let alone = laid(both, [0, 100], region(0, 0, 64, 1), STRIPE, 0);
        assert!(alone.iter().all(|color| *color == BLUE));
    }
}
