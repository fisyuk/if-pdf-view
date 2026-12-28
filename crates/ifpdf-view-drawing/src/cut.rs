//! The staggered cut by a die line: the union of a die's
//! faces in the view's points, and the class of each sheet pixel against it.
//!
//! Every ring is kept as its edges, less each edge that occurs twice either way (the same two
//! points, in two rings or in one): such an edge lies inside the cut, a crease or a line between
//! faces. It is exact, for the faces' rings are built from one graph's points and mapped by one
//! map. Even-odd over the edges left is the union's inside.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use ifpdf_host::Cancel;

use crate::{DrawError, Region};

/// How far from a multiple of half a pixel a coordinate of the cut is taken as on it, in pixels of
/// the sheet: a die drawn on a 0.1 mm grid puts its
/// steps on pixel middles at 127 ppi, and float rounding of a step and of the step one frame away
/// could leave a row held by no copy.
const HALF_PIXEL: f64 = 1e-6;

/// From how far past each other two edges are taken as crossing, in the view's points: less is the
/// rounding of edges that meet.
const CROSSED: f64 = 1e-6;

/// How far from a pixel the nearest one wholly inside the cut is looked for: the 5 × 5 around it.
pub const CUT_NEAR: u32 = 2;

/// A face of a die in the view's points (x right, y down from the page's top left): its outline
/// and its holes, each a closed ring, the first point not repeated.
#[derive(Clone, Debug, PartialEq)]
pub struct CutFace {
    pub outline: Vec<[f64; 2]>,
    pub holes: Vec<Vec<[f64; 2]>>,
}

/// An edge of the cut, from `a` to `b`, and whether it comes from an outline (the seam lines) or
/// a hole.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CutEdge {
    pub a: [f64; 2],
    pub b: [f64; 2],
    pub outline: bool,
}

/// The union of a die's faces, its inside even-odd over its edges. Two cuts are equal by
/// their [`Cut::id`]: a treatment is compared at every poll, and a die may have thousands of edges.
#[derive(Clone, Debug)]
pub struct Cut {
    /// The edges left, by their least y.
    edges: Vec<CutEdge>,
    /// Over the edges, the largest y span, for the index by rows.
    tallest: f64,
    bounds: [f64; 4],
    area: f64,
    id: u64,
}

/// What a pixel of the sheet is against the cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Its middle lies outside.
    Outside,
    /// Its middle lies inside, and no edge passes through its open square.
    Inside,
    /// Its middle lies inside, and an edge passes through its open square.
    Met,
}

/// Where the view's points stand on the sheet: `x · per` and `y · per + down`, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CutPlace {
    pub per: f64,
    pub down: f64,
}

impl PartialEq for Cut {
    fn eq(&self, other: &Cut) -> bool {
        self.id == other.id
    }
}

impl Cut {
    /// The cut of `faces`; `None` with no edge left, a stop by `cancel` is [`DrawError::Canceled`].
    pub fn new(faces: &[CutFace], cancel: &Cancel) -> Result<Option<Cut>, DrawError> {
        let mut hasher = DefaultHasher::new();
        // By its two points: an edge, how often it occurs, and by how many outlines more it is run
        // from the first of the points to the second than back, each outline taken one way round.
        let mut counted: HashMap<[u64; 4], (CutEdge, u32, i32)> = HashMap::new();
        let mut order: Vec<[u64; 4]> = Vec::new();
        let mut ring = |points: &[[f64; 2]], outline: bool| {
            points.len().hash(&mut hasher);
            for point in points {
                point[0].to_bits().hash(&mut hasher);
                point[1].to_bits().hash(&mut hasher);
            }
            let way = match outline {
                true if signed_area(points) < 0.0 => -1,
                true => 1,
                false => 0,
            };
            for (index, &a) in points.iter().enumerate() {
                let Some(&b) = points.get((index + 1) % points.len()) else {
                    continue;
                };
                if a == b {
                    continue;
                }
                let (low, high) = if (a[0], a[1]) <= (b[0], b[1]) {
                    (a, b)
                } else {
                    (b, a)
                };
                let key = [low[0], low[1], high[0], high[1]].map(f64::to_bits);
                let entry = counted.entry(key).or_insert_with(|| {
                    order.push(key);
                    (CutEdge { a, b, outline }, 0, 0)
                });
                entry.1 += 1;
                entry.2 += if a == low { way } else { -way };
            }
        };
        for face in faces {
            ring(&face.outline, true);
            for hole in &face.holes {
                ring(hole, false);
            }
        }
        let mut edges: Vec<CutEdge> = (order.iter())
            .filter_map(|key| counted.get(key))
            .filter(|(_, count, _)| count % 2 == 1)
            .map(|(edge, ..)| *edge)
            .collect();
        if edges.is_empty() {
            return Ok(None);
        }
        let runs = (order.iter()).filter_map(|key| Some((*key, counted.get(key)?.2)));
        let area = covered(
            runs.map(|([x0, y0, x1, y1], times)| {
                let ends = [[x0, y0], [x1, y1]].map(|end| end.map(f64::from_bits));
                (ends, times)
            })
            .collect(),
            cancel,
        )?;
        edges.sort_by(|p, q| p.a[1].min(p.b[1]).total_cmp(&q.a[1].min(q.b[1])));
        let tallest = (edges.iter())
            .map(|edge| (edge.a[1] - edge.b[1]).abs())
            .fold(0.0, f64::max);
        let bounds = edges.iter().fold(
            [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ],
            |[l, t, r, b], edge| {
                [
                    l.min(edge.a[0]).min(edge.b[0]),
                    t.min(edge.a[1]).min(edge.b[1]),
                    r.max(edge.a[0]).max(edge.b[0]),
                    b.max(edge.a[1]).max(edge.b[1]),
                ]
            },
        );
        Ok(Some(Cut {
            edges,
            tallest,
            bounds,
            area,
            id: hasher.finish(),
        }))
    }

    /// The edges left: the cut's outline and its holes, none inside it.
    pub fn edges(&self) -> &[CutEdge] {
        &self.edges
    }

    /// Left, top, right, bottom of the edges, the view's points.
    pub fn bounds(&self) -> [f64; 4] {
        self.bounds
    }

    /// The area the faces' outlines cover, each place once however many of them it lies in, holes
    /// not taken off, square points.
    pub fn area(&self) -> f64 {
        self.area
    }

    /// A hash of the rings: two cuts of one id are taken as the same.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The class of each pixel of `region` of the sheet, row by row, the cut standing at `place`.
    pub fn mask(&self, region: Region, place: CutPlace) -> Mask {
        self.classes(region, place, true)
    }

    /// [`Cut::mask`] on the outlines alone, the holes filled: a window is its copy's.
    pub fn outlines(&self, region: Region, place: CutPlace) -> Mask {
        self.classes(region, place, false)
    }

    /// The classes of `region`, by the holes' edges too where `holes`: one pass over the edges, each
    /// giving its crossing and the pixels it meets to the rows it spans, then the rows read off.
    fn classes(&self, region: Region, place: CutPlace, holes: bool) -> Mask {
        let snap = |v: f64| {
            let near = (2.0 * v).round() / 2.0;
            if (v - near).abs() <= HALF_PIXEL {
                near
            } else {
                v
            }
        };
        let at = |p: [f64; 2]| [snap(p[0] * place.per), snap(p[1] * place.per + place.down)];
        let (width, height) = (region.width as usize, region.height as usize);
        let (from, first) = (i64::from(region.x), i64::from(region.y));
        let (to, end) = (
            from + i64::from(region.width),
            first + i64::from(region.height),
        );
        let mut crossings: Vec<Vec<f64>> = vec![Vec::new(); height];
        let mut met = vec![false; width * height];
        // The edges whose y span may reach the region, by the index: least y in the view's points.
        let reach = |y: f64| (y - place.down) / place.per;
        let (low, high) = (
            reach(first as f64) - self.tallest - 1.0,
            reach(end as f64) + 1.0,
        );
        let begin = self.edges.partition_point(|e| e.a[1].min(e.b[1]) < low);
        for edge in self.edges.iter().skip(begin) {
            if edge.a[1].min(edge.b[1]) > high {
                break;
            }
            if !(holes || edge.outline) {
                continue;
            }
            let (a, b) = (at(edge.a), at(edge.b));
            let (ymin, ymax) = (a[1].min(b[1]), a[1].max(b[1]));
            for row in (ymin.floor() as i64).max(first)..=(ymax.floor() as i64).min(end - 1) {
                let index = (row - first) as usize;
                let (top, bottom) = (row as f64, row as f64 + 1.0);
                let middle = top + 0.5;
                if (a[1] > middle) != (b[1] > middle)
                    && let Some(line) = crossings.get_mut(index)
                {
                    line.push(a[0] + (middle - a[1]) / (b[1] - a[1]) * (b[0] - a[0]));
                }
                // The edge's part within the row's open band, as an x span.
                let span = if a[1] == b[1] {
                    (a[1] > top && a[1] < bottom).then(|| (a[0].min(b[0]), a[0].max(b[0])))
                } else {
                    let (y0, y1) = (ymin.max(top), ymax.min(bottom));
                    (y0 < y1).then(|| {
                        let x = |y: f64| a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                        let (x0, x1) = (x(y0), x(y1));
                        (x0.min(x1), x0.max(x1))
                    })
                };
                let Some((xa, xb)) = span else {
                    continue;
                };
                // A pixel c is met where xa < c + 1 and xb > c.
                let c0 = (xa.floor() as i64).max(from);
                let c1 = (xb.ceil() as i64 - 1).min(to - 1);
                if c0 <= c1 {
                    let line = index * width;
                    let pixels = line + (c0 - from) as usize..=line + (c1 - from) as usize;
                    if let Some(slots) = met.get_mut(pixels) {
                        slots.fill(true);
                    }
                }
            }
        }
        let mut classes = Vec::with_capacity(width * height);
        for (line, met) in crossings.iter_mut().zip(met.chunks(width.max(1))) {
            line.sort_by(f64::total_cmp);
            let mut left = 0;
            classes.extend((from..to).zip(met).map(|(column, met)| {
                let x = column as f64 + 0.5;
                // Half-open: an edge at the middle's x counts for the pixels left of it alone.
                while line.get(left).is_some_and(|c| *c <= x) {
                    left += 1;
                }
                match ((line.len() - left) % 2 == 1, *met) {
                    (false, _) => Class::Outside,
                    (true, false) => Class::Inside,
                    (true, true) => Class::Met,
                }
            }));
        }
        Mask { region, classes }
    }
}

/// The classes of a region of the sheet, made where they are read, never stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mask {
    pub region: Region,
    classes: Vec<Class>,
}

impl Mask {
    /// The class of the sheet's pixel `(x, y)`; `None` outside the region.
    pub fn class(&self, x: i64, y: i64) -> Option<Class> {
        let (left, top) = (x - i64::from(self.region.x), y - i64::from(self.region.y));
        let inside = (0..i64::from(self.region.width)).contains(&left)
            && (0..i64::from(self.region.height)).contains(&top);
        let at = top * i64::from(self.region.width) + left;
        inside
            .then(|| self.classes.get(at as usize).copied())
            .flatten()
    }

    /// The pixel a place whose home is `(x, y)` reads: `None` where the middle lies outside; the
    /// pixel itself where it is wholly inside; where an edge meets it, the nearest wholly inside
    /// within [`CUT_NEAR`] by the distance of the middles, then row, then column, else itself.
    pub fn reads(&self, x: i64, y: i64) -> Option<(i64, i64)> {
        match self.class(x, y)? {
            Class::Outside => None,
            Class::Inside => Some((x, y)),
            Class::Met => {
                let near = i64::from(CUT_NEAR);
                // (the squared distance, row, column) of the best so far.
                let mut best: Option<[i64; 3]> = None;
                for dy in -near..=near {
                    for dx in -near..=near {
                        if self.class(x + dx, y + dy) != Some(Class::Inside) {
                            continue;
                        }
                        let key = [dx * dx + dy * dy, y + dy, x + dx];
                        if best.is_none_or(|known| key < known) {
                            best = Some(key);
                        }
                    }
                }
                Some(best.map_or((x, y), |[_, row, column]| (column, row)))
            }
        }
    }
}

/// Twice the ring's signed area, halved.
fn signed_area(points: &[[f64; 2]]) -> f64 {
    let count = points.len();
    let twice: f64 = (0..count)
        .filter_map(|i| Some((points.get(i)?, points.get((i + 1) % count)?)))
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum();
    twice / 2.0
}

/// The area within the rings whose edges these are, a place in several of them counted once: each
/// edge with how many rings more run it from its first point to its second than back, all the rings
/// one way round. Between two neighboring heights at which an edge ends or two cross, what a level
/// line has within the rings grows evenly: its length in the middle by the height is the area. `cancel`
/// is looked at once a height.
fn covered(edges: Vec<([[f64; 2]; 2], i32)>, cancel: &Cancel) -> Result<f64, DrawError> {
    // From the top down; a level edge bounds no height, and one run as often back is inside.
    let mut edges: Vec<([[f64; 2]; 2], i32)> = (edges.into_iter())
        .filter(|([a, b], times)| a[1] != b[1] && *times != 0)
        .map(|([a, b], times)| match a[1] < b[1] {
            true => ([a, b], times),
            false => ([b, a], -times),
        })
        .collect();
    edges.sort_by(|([a, _], _), ([b, _], _)| a[1].total_cmp(&b[1]));
    let mut heights: Vec<f64> = (edges.iter())
        .flat_map(|(ends, _)| ends.map(|end| end[1]))
        .collect();
    heights.sort_by(f64::total_cmp);
    heights.dedup();
    let x_at = |([a, b], _): &([[f64; 2]; 2], i32), y: f64| {
        a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
    };
    let mut area = 0.0;
    let mut coming = edges.into_iter().peekable();
    let mut here: Vec<([[f64; 2]; 2], i32)> = Vec::new();
    for &[from, to] in heights.array_windows::<2>() {
        if crate::canceled(cancel) {
            return Err(DrawError::Canceled);
        }
        here.retain(|([_, end], _)| end[1] > from);
        while let Some(edge) = coming.next_if(|([start, _], _)| start[1] <= from) {
            here.push(edge);
        }
        // Where two edges cross: those whose order at the bottom is not that at the top.
        let mut parts = vec![from, to];
        let mut ends: Vec<[f64; 2]> = (here.iter())
            .map(|edge| [x_at(edge, from), x_at(edge, to)])
            .collect();
        ends.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
        let mut ordered: Vec<[f64; 2]> = Vec::with_capacity(ends.len());
        for own in ends {
            let mut at = ordered.len();
            let past = |other: &&[f64; 2]| other[1] > own[1] + CROSSED;
            for other in ordered.iter().rev().take_while(past) {
                let (top, bottom) = (own[0] - other[0], other[1] - own[1]);
                parts.push(from + top / (top + bottom) * (to - from));
                at -= 1;
            }
            ordered.insert(at, own);
        }
        parts.sort_by(f64::total_cmp);
        for &[from, to] in parts.array_windows::<2>() {
            let middle = (from + to) / 2.0;
            let mut line: Vec<(f64, i32)> = (here.iter())
                .map(|edge| (x_at(edge, middle), edge.1))
                .collect();
            line.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (mut round, mut since, mut length) = (0, 0.0, 0.0);
            for (x, times) in line {
                let was = round;
                round += times;
                match (was, round) {
                    (0, 1..) | (0, ..=-1) => since = x,
                    (_, 0) => length += x - since,
                    _ => {}
                }
            }
            area += length * (to - from);
        }
    }
    Ok(area)
}

#[cfg(test)]
mod tests {



    use super::*;

    /// Page 1's die outline in mm from the page's top left, as `staggered_pdf()` draws it.
    const DIE: [[f64; 2]; 12] = [
        [12.0, 12.0],
        [31.9, 12.0],
        [31.9, 16.3],
        [52.1, 16.3],
        [52.1, 20.65],
        [72.0, 20.65],
        [72.0, 60.65],
        [52.1, 60.65],
        [52.1, 56.3],
        [31.9, 56.3],
        [31.9, 52.0],
        [12.0, 52.0],
    ];
    const WINDOW: [[f64; 2]; 4] = [[40.0, 26.0], [44.0, 26.0], [44.0, 30.0], [40.0, 30.0]];

    fn points(ring: &[[f64; 2]], shift: f64) -> Vec<[f64; 2]> {
        let pt = |mm: f64| mm * 72.0 / 25.4;
        ring.iter().map(|&[x, y]| [pt(x) + shift, pt(y)]).collect()
    }

    /// Page 1's ring with its window.
    fn ring(shift: f64) -> Vec<CutFace> {
        vec![CutFace {
            outline: points(&DIE, shift),
            holes: vec![points(&WINDOW, shift)],
        }]
    }

    /// Page 2's faces as the graph gives them: the outline's face with the strip
    /// (x 12 to 15, y 30 to 36) and the square (x 15 to 21) carved out, the strip, the square.
    fn faces(shift: f64) -> Vec<CutFace> {
        let mut face: Vec<[f64; 2]> = DIE.to_vec();
        face.extend([
            [12.0, 36.0],
            [15.0, 36.0],
            [21.0, 36.0],
            [21.0, 30.0],
            [15.0, 30.0],
            [12.0, 30.0],
        ]);
        let strip = [[12.0, 30.0], [15.0, 30.0], [15.0, 36.0], [12.0, 36.0]];
        let square = [[15.0, 30.0], [21.0, 30.0], [21.0, 36.0], [15.0, 36.0]];
        let cut_face = |ring: &[[f64; 2]], holes: Vec<Vec<[f64; 2]>>| CutFace {
            outline: points(ring, shift),
            holes,
        };
        vec![
            cut_face(&face, vec![points(&WINDOW, shift)]),
            cut_face(&strip, Vec::new()),
            cut_face(&square, Vec::new()),
        ]
    }

    /// The reference: the rings in pixels, each coordinate within 1e-6 of a multiple of half a
    /// pixel taken as on it; the middle in or out by crossing count, half-open; "met" where an edge
    /// (each one axis-aligned) passes through the open square.
    fn reference(rings: &[Vec<[f64; 2]>], place: CutPlace, (c, r): (i64, i64)) -> Class {
        let snap = |v: f64| {
            let near = (2.0 * v).round() / 2.0;
            if (v - near).abs() <= 1e-6 { near } else { v }
        };
        let (mx, my) = (c as f64 + 0.5, r as f64 + 0.5);
        let (mut inside, mut met) = (false, false);
        for ring in rings {
            let px: Vec<[f64; 2]> = ring
                .iter()
                .map(|p| [snap(p[0] * place.per), snap(p[1] * place.per + place.down)])
                .collect();
            for (index, a) in px.iter().enumerate() {
                let b = px[(index + 1) % px.len()];
                if (a[1] > my) != (b[1] > my) && a[0] > mx {
                    inside = !inside;
                }
                let (x0, x1) = (a[0].min(b[0]), a[0].max(b[0]));
                let (y0, y1) = (a[1].min(b[1]), a[1].max(b[1]));
                let across = |low: f64, high: f64, cell: f64| {
                    if low == high {
                        low > cell && low < cell + 1.0
                    } else {
                        low.max(cell) < high.min(cell + 1.0)
                    }
                };
                met |= across(x0, x1, c as f64) && across(y0, y1, r as f64);
            }
        }
        match (inside, met) {
            (false, _) => Class::Outside,
            (true, false) => Class::Inside,
            (true, true) => Class::Met,
        }
    }

    /// Every pixel within 6 of a corner of the die, the window, page 2's strip or its square, at
    /// `ppi`, shifted by `dx` and `dy` pixels, classed by the cut of `faces` as by the reference
    /// on page 1's rings.
    fn check(faces: &[CutFace], rings: &[Vec<[f64; 2]>], ppi: f64, [dx, dy]: [f64; 2]) {
        let per = ppi / 72.0;
        let place = CutPlace { per, down: dy };
        let cut = Cut::new(faces, &Cancel::new()).unwrap().expect("edges");
        let carved = [
            [12.0, 30.0],
            [15.0, 30.0],
            [21.0, 30.0],
            [12.0, 36.0],
            [15.0, 36.0],
        ];
        let carved = points(&carved, dx * 72.0 / ppi);
        for corner in rings.iter().flatten().chain(&carved) {
            let (x, y) = (corner[0] * per, corner[1] * per + dy);
            let region = Region {
                x: (x.floor() as u32).saturating_sub(6),
                y: (y.floor() as u32).saturating_sub(6),
                width: 13,
                height: 13,
            };
            let mask = cut.mask(region, place);
            for r in i64::from(region.y)..i64::from(region.y + 13) {
                for c in i64::from(region.x)..i64::from(region.x + 13) {
                    assert_eq!(
                        mask.class(c, r),
                        Some(reference(rings, place, (c, r))),
                        "{ppi} ppi, shifted {dx} {dy}: pixel ({c}, {r})"
                    );
                }
            }
        }
    }

    #[test]
    fn each_pixel_is_classed_as_the_rings_say() {
        let mut placements: Vec<(f64, [f64; 2])> = Vec::new();
        for ppi in [72.0, 127.0] {
            for dx in [0.0, 0.25, 0.5] {
                for dy in [0.0, 0.25, 0.5] {
                    placements.push((ppi, [dx, dy]));
                }
            }
        }
        let mut state: u64 = 0x42_0003;
        let mut next = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 11) as f64 / (1u64 << 53) as f64
        };
        for _ in 0..20 {
            placements.push((20.0 + next() * 280.0, [next() * 3.0, next() * 3.0]));
        }
        for (ppi, [dx, dy]) in placements {
            let shift = dx * 72.0 / ppi;
            let rings: Vec<Vec<[f64; 2]>> = vec![points(&DIE, shift), points(&WINDOW, shift)];
            check(&ring(shift), &rings, ppi, [dx, dy]);
            check(&faces(shift), &rings, ppi, [dx, dy]);
        }
    }

    /// A place in several outlines is counted once: an outline inside another, itself with a hole,
    /// adds nothing, two that overlap are the whole less what they share, two side by side with an
    /// edge of theirs in common or none are their sum. Whichever way round each is drawn, turned
    /// too, where no edge is level.
    #[test]
    fn a_place_in_several_outlines_is_counted_once() {
        let square = |[x, y]: [f64; 2], side: f64| {
            vec![[x, y], [x + side, y], [x + side, y + side], [x, y + side]]
        };
        let rows = [
            ("inside", square([2.0, 3.0], 4.0), 100.0),
            ("on an edge inside", square([0.0, 3.0], 4.0), 100.0),
            ("the same", square([0.0, 0.0], 10.0), 100.0),
            // They share 4 by 7.
            ("over a corner", square([6.0, 3.0], 10.0), 200.0 - 28.0),
            ("side by side", square([10.0, 0.0], 10.0), 200.0),
            ("apart", square([30.0, 3.0], 5.0), 125.0),
        ];
        for (what, other, area) in rows {
            for (back, turn) in [(false, 0.0), (true, 0.0), (false, 0.3), (true, 1.0)] {
                let (sin, cos) = f64::sin_cos(turn);
                let turned = |ring: Vec<[f64; 2]>| -> Vec<[f64; 2]> {
                    ring.iter()
                        .map(|[x, y]| [x * cos - y * sin, x * sin + y * cos])
                        .collect()
                };
                let mut other = other.clone();
                if back {
                    other.reverse();
                }
                let hole = square([3.0, 4.0], 1.0);
                let faces = [
                    CutFace {
                        outline: turned(square([0.0, 0.0], 10.0)),
                        holes: vec![turned(hole)],
                    },
                    CutFace {
                        outline: turned(other),
                        holes: Vec::new(),
                    },
                ];
                // Two outlines that are one leave the hole's edges alone.
                let cut = Cut::new(&faces, &Cancel::new()).unwrap().expect("edges");
                let found = cut.area();
                assert!(
                    (found - area).abs() < 1e-9,
                    "{what}, {back} {turn}: {found}"
                );
            }
        }
    }

    /// A stop ends the making of a cut of 1,000 rings, one in another and of 400 points each: told once
    /// it began, it does not go through every height.
    #[test]
    fn a_stop_ends_the_making() {
        let ring = |index: u32| -> Vec<[f64; 2]> {
            let radius = 10.0 + f64::from(index);
            let turned = |step: u32| f64::from(step) * std::f64::consts::TAU / 400.0;
            (0..400)
                .map(|step| [radius * turned(step).cos(), radius * turned(step).sin()])
                .collect()
        };
        let faces: Vec<CutFace> = (0..1000)
            .map(|index| CutFace {
                outline: ring(index),
                holes: Vec::new(),
            })
            .collect();
        let cancel = Cancel::new();
        let (began, begins) = std::sync::mpsc::channel();
        let made = std::thread::scope(|scope| {
            let making = scope.spawn(|| {
                began.send(()).expect("the test waits");
                Cut::new(&faces, &cancel)
            });
            begins.recv().expect("the making begins");
            cancel.cancel();
            making.join().expect("no panic")
        });
        assert!(
            matches!(made, Err(DrawError::Canceled)),
            "{:?}",
            made.map(|cut| cut.is_some())
        );
    }
}
