//! Plane geometry: boxes, rings, the sweep that finds near pairs, and a union-find.

use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap};

use crate::model::{Point, WORK_FLOOR, WORK_PER_ITEM};

/// A bounding box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bbox {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Bbox {
    pub fn of_points<'a>(points: impl IntoIterator<Item = &'a Point>) -> Bbox {
        let mut b = Bbox {
            x0: f64::INFINITY,
            y0: f64::INFINITY,
            x1: f64::NEG_INFINITY,
            y1: f64::NEG_INFINITY,
        };
        for p in points {
            b.x0 = b.x0.min(p.x);
            b.y0 = b.y0.min(p.y);
            b.x1 = b.x1.max(p.x);
            b.y1 = b.y1.max(p.y);
        }
        b
    }

    /// Callers outside View use it.
    pub fn of_segment(a: Point, b: Point) -> Bbox {
        Bbox::of_points([a, b].iter())
    }

    /// Callers outside View use it.
    pub fn expand(self, d: f64) -> Bbox {
        Bbox {
            x0: self.x0 - d,
            y0: self.y0 - d,
            x1: self.x1 + d,
            y1: self.y1 + d,
        }
    }

    /// Whether this box holds the other one whole.
    pub fn contains(&self, o: &Bbox) -> bool {
        self.x0 <= o.x0 && self.y0 <= o.y0 && self.x1 >= o.x1 && self.y1 >= o.y1
    }
}

/// Callers outside View use it.
pub fn sub(a: Point, b: Point) -> Point {
    Point {
        x: a.x - b.x,
        y: a.y - b.y,
    }
}

/// Callers outside View use it.
pub fn add(a: Point, b: Point) -> Point {
    Point {
        x: a.x + b.x,
        y: a.y + b.y,
    }
}

/// Callers outside View use it.
pub fn scale(a: Point, s: f64) -> Point {
    Point {
        x: a.x * s,
        y: a.y * s,
    }
}

/// Callers outside View use it.
pub fn dot(a: Point, b: Point) -> f64 {
    a.x * b.x + a.y * b.y
}

/// Callers outside View use it.
pub fn cross(a: Point, b: Point) -> f64 {
    a.x * b.y - a.y * b.x
}

/// Callers outside View use it.
pub fn len(a: Point) -> f64 {
    a.x.hypot(a.y)
}

pub fn dist(a: Point, b: Point) -> f64 {
    len(sub(a, b))
}

/// The unit vector of `a`, or none for a vector of no length.
///
/// Callers outside View use it.
pub fn unit(a: Point) -> Option<Point> {
    let l = len(a);
    (l > 0.0 && l.is_finite()).then(|| scale(a, 1.0 / l))
}

/// The vector turned a quarter counterclockwise.
///
/// Callers outside View use it.
pub fn perp(a: Point) -> Point {
    Point { x: -a.y, y: a.x }
}

/// The parameter of the point of segment `a`–`b` nearest to `p`, clamped to the segment, and
/// the distance to it.
pub fn nearest_on_segment(p: Point, a: Point, b: Point) -> (f64, f64) {
    let d = sub(b, a);
    let l2 = dot(d, d);
    let t = if l2 > 0.0 {
        (dot(sub(p, a), d) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (t, dist(p, add(a, scale(d, t))))
}

/// The ring's signed area by the shoelace formula: positive counterclockwise.
///
/// Callers outside View use it.
pub fn signed_area(ring: &[Point]) -> f64 {
    let Some(first) = ring.first() else {
        return 0.0;
    };
    let mut sum = 0.0;
    let mut prev = *first;
    for p in ring.iter().skip(1).chain(std::iter::once(first)) {
        sum += cross(prev, *p);
        prev = *p;
    }
    sum / 2.0
}

/// The ring without a point repeated next to itself, its end included.
///
/// Callers outside View use it.
pub fn clean_ring(ring: &[Point]) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(ring.len());
    for p in ring {
        if out.last() != Some(p) {
            out.push(*p);
        }
    }
    while out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    out
}

/// Whether `p` lies inside the ring, by the crossings of a ray to +x.
pub fn point_in_ring(p: Point, ring: &[Point]) -> bool {
    let Some(last) = ring.last() else {
        return false;
    };
    let mut inside = false;
    let mut a = *last;
    for b in ring {
        if (a.y > p.y) != (b.y > p.y) {
            let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
            if p.x < x {
                inside = !inside;
            }
        }
        a = *b;
    }
    inside
}

/// The order of the boxes by their left edge.
fn by_left(boxes: &[Bbox]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..boxes.len()).collect();
    order.sort_by(|&i, &j| {
        let a = boxes.get(i).map_or(0.0, |b| b.x0);
        let b = boxes.get(j).map_or(0.0, |b| b.x0);
        a.total_cmp(&b).then(i.cmp(&j))
    });
    order
}

/// Whether a box takes part in the sweeps: its edges are numbers, each in order. The callers
/// build boxes from checked finite points; any other box is part of no pair.
fn proper(b: &Bbox) -> bool {
    b.x0 <= b.x1 && b.y0 <= b.y1
}

/// The work a search over pairs may still do (principle 8): pairs of boxes, points and lines
/// examined, against a bound set by the count of items searched.
///
/// Callers outside View use it.
pub struct Work {
    done: usize,
    limit: usize,
}

/// A search went over its [`Work`].
///
/// Callers outside View use it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverWork;

impl Work {
    /// The work allowed to a search over `n` items.
    pub fn for_items(n: usize) -> Work {
        Work {
            done: 0,
            limit: n.saturating_mul(WORK_PER_ITEM).saturating_add(WORK_FLOOR),
        }
    }

    /// Counts `n` more; over the bound, [`OverWork`].
    pub fn take(&mut self, n: usize) -> Result<(), OverWork> {
        self.done = self.done.saturating_add(n);
        self.check()
    }

    /// [`OverWork`] once the bound is passed.
    pub(crate) fn check(&self) -> Result<(), OverWork> {
        if self.done > self.limit {
            Err(OverWork)
        } else {
            Ok(())
        }
    }
}

/// The boxes still open along x in a sweep, indexed across y: an
/// interval tree whose shape is fixed by every y edge of the sweep, each box kept at the highest
/// node whose middle edge it spans, so a box opening examines only the open boxes it meets in
/// y. Boxes are known by their rank in the sweep; a box closes once the sweep passes its right
/// edge.
struct Open {
    /// The y edges of every box of the sweep, ascending, each once.
    ys: Vec<f64>,
    /// Per node (by its middle edge): its boxes by their low edge, `(edge, rank)`...
    lows: Vec<BTreeSet<(usize, usize)>>,
    /// ...and by their high edge.
    highs: Vec<BTreeSet<(usize, usize)>>,
    /// Per node: the open boxes of its subtree.
    held: Vec<usize>,
    /// The open boxes by their right edge, the nearest first: `(x1, rank, low, high)`.
    closing: BinaryHeap<Reverse<(Key, usize, usize, usize)>>,
}

/// An `f64` ordered by `total_cmp`, for the heap of right edges.
#[derive(Debug, Clone, Copy)]
struct Key(f64);

impl PartialEq for Key {
    fn eq(&self, o: &Key) -> bool {
        self.0.total_cmp(&o.0).is_eq()
    }
}

impl Eq for Key {}

impl PartialOrd for Key {
    fn partial_cmp(&self, o: &Key) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}

impl Ord for Key {
    fn cmp(&self, o: &Key) -> std::cmp::Ordering {
        self.0.total_cmp(&o.0)
    }
}

impl Open {
    /// An empty index over the y edges of these boxes.
    fn new<'a>(boxes: impl IntoIterator<Item = &'a Bbox>) -> Open {
        // `+ 0.0` makes -0 and 0 one edge, as `<=` takes them.
        let mut ys: Vec<f64> = boxes
            .into_iter()
            .filter(|b| proper(b))
            .flat_map(|b| [b.y0 + 0.0, b.y1 + 0.0])
            .collect();
        ys.sort_by(f64::total_cmp);
        ys.dedup();
        let n = ys.len();
        Open {
            ys,
            lows: vec![BTreeSet::new(); n],
            highs: vec![BTreeSet::new(); n],
            held: vec![0; n],
            closing: BinaryHeap::new(),
        }
    }

    /// The edges of a box: the index of its low and high y edge in `ys`.
    fn edges(&self, b: &Bbox) -> (usize, usize) {
        let at = |y: f64| self.ys.partition_point(|&v| v < y + 0.0);
        (at(b.y0), at(b.y1))
    }

    /// Opens or closes the box of `rank` with edges `lo`..=`hi`; the nodes stepped through.
    fn place(&mut self, lo: usize, hi: usize, rank: usize, open: bool) -> usize {
        let (mut a, mut b) = (0usize, self.ys.len().saturating_sub(1));
        let mut steps = 0usize;
        loop {
            let m = a + (b - a) / 2;
            steps += 1;
            if let Some(c) = self.held.get_mut(m) {
                *c = if open { *c + 1 } else { c.saturating_sub(1) };
            }
            if hi < m {
                b = m - 1;
            } else if lo > m {
                a = m + 1;
            } else {
                if let (Some(l), Some(h)) = (self.lows.get_mut(m), self.highs.get_mut(m)) {
                    if open {
                        l.insert((lo, rank));
                        h.insert((hi, rank));
                    } else {
                        l.remove(&(lo, rank));
                        h.remove(&(hi, rank));
                    }
                }
                return steps;
            }
        }
    }

    /// Opens the box of `rank`, counting the steps against `work`.
    fn open(&mut self, b: &Bbox, rank: usize, work: &mut Work) -> Result<(), OverWork> {
        if !proper(b) {
            return Ok(());
        }
        let (lo, hi) = self.edges(b);
        let steps = self.place(lo, hi, rank, true);
        self.closing.push(Reverse((Key(b.x1), rank, lo, hi)));
        work.take(steps)
    }

    /// Closes every box whose right edge lies before `x`, counting the steps against `work`.
    fn close_before(&mut self, x: f64, work: &mut Work) -> Result<(), OverWork> {
        while let Some(&Reverse((Key(x1), rank, lo, hi))) = self.closing.peek() {
            if x1 >= x {
                break;
            }
            self.closing.pop();
            let steps = self.place(lo, hi, rank, false);
            work.take(steps)?;
        }
        Ok(())
    }

    /// The ranks of the open boxes that meet `b` in y, ascending, into `out`; the nodes stepped
    /// through and the boxes examined count against `work`.
    fn meeting(&self, b: &Bbox, out: &mut Vec<usize>, work: &mut Work) -> Result<(), OverWork> {
        out.clear();
        if !proper(b) || self.ys.is_empty() {
            return Ok(());
        }
        let (lo, hi) = self.edges(b);
        let mut stack = vec![(0usize, self.ys.len() - 1)];
        let mut steps = 0usize;
        while let Some((a, z)) = stack.pop() {
            let m = a + (z - a) / 2;
            steps += 1;
            if self.held.get(m).is_none_or(|&c| c == 0) {
                continue;
            }
            let (Some(lows), Some(highs)) = (self.lows.get(m), self.highs.get(m)) else {
                continue;
            };
            if hi < m {
                out.extend(lows.range(..=(hi, usize::MAX)).map(|&(_, r)| r));
                if m > a {
                    stack.push((a, m - 1));
                }
            } else if lo > m {
                out.extend(highs.range((lo, 0)..).map(|&(_, r)| r));
                if m < z {
                    stack.push((m + 1, z));
                }
            } else {
                out.extend(lows.iter().map(|&(_, r)| r));
                if m > a {
                    stack.push((a, m - 1));
                }
                if m < z {
                    stack.push((m + 1, z));
                }
            }
        }
        work.take(steps.saturating_add(out.len()))?;
        out.sort_unstable();
        Ok(())
    }
}

/// Every pair of boxes that overlap, by a sweep along x: `f(earlier, later)` in the order of
/// their left edges (the later box's rank, then the earlier's), given `work` to count its own;
/// `f` returns false to stop. The boxes still open along x are indexed across y (`Open`):
/// each step of the index and every box it examines counts against `work`.
///
/// Callers outside View use it.
pub fn sweep_one(
    boxes: &[Bbox],
    work: &mut Work,
    mut f: impl FnMut(usize, usize, &mut Work) -> bool,
) -> Result<(), OverWork> {
    let order = by_left(boxes);
    let mut open = Open::new(boxes);
    let mut met: Vec<usize> = Vec::new();
    for (rank, &i) in order.iter().enumerate() {
        let Some(b) = boxes.get(i) else { continue };
        work.take(1)?;
        open.close_before(b.x0, work)?;
        open.meeting(b, &mut met, work)?;
        for &r in &met {
            if let Some(&j) = order.get(r)
                && !f(j, i, work)
            {
                return work.check();
            }
        }
        open.open(b, rank, work)?;
    }
    Ok(())
}

/// Every pair of a box of `a` and a box of `b` that overlap, by one sweep along x:
/// `f(index in a, index in b)`, given `work` to count its own, which returns false to stop; a
/// box opening meets the other list's open boxes in their order (a box of `a` opens first on a
/// tie). Each list's open boxes are indexed across y (`Open`): each step of the index and
/// every box it examines counts against `work`.
///
/// Callers outside View use it.
pub fn sweep_two(
    a: &[Bbox],
    b: &[Bbox],
    work: &mut Work,
    mut f: impl FnMut(usize, usize, &mut Work) -> bool,
) -> Result<(), OverWork> {
    let oa = by_left(a);
    let ob = by_left(b);
    let mut open_a = Open::new(a.iter().chain(b));
    let mut open_b = Open::new(a.iter().chain(b));
    let mut met: Vec<usize> = Vec::new();
    let (mut ia, mut ib) = (0usize, 0usize);
    loop {
        let na = oa.get(ia).and_then(|&i| a.get(i).map(|bx| (i, *bx)));
        let nb = ob.get(ib).and_then(|&i| b.get(i).map(|bx| (i, *bx)));
        match (na, nb) {
            (None, None) => return Ok(()),
            (Some((i, bx)), other) if other.is_none_or(|(_, o)| bx.x0 <= o.x0) => {
                work.take(1)?;
                open_b.close_before(bx.x0, work)?;
                open_b.meeting(&bx, &mut met, work)?;
                for &r in &met {
                    if let Some(&j) = ob.get(r)
                        && !f(i, j, work)
                    {
                        return work.check();
                    }
                }
                open_a.open(&bx, ia, work)?;
                ia += 1;
            }
            (_, Some((j, bx))) => {
                work.take(1)?;
                open_a.close_before(bx.x0, work)?;
                open_a.meeting(&bx, &mut met, work)?;
                for &r in &met {
                    if let Some(&i) = oa.get(r)
                        && !f(i, j, work)
                    {
                        return work.check();
                    }
                }
                open_b.open(&bx, ib, work)?;
                ib += 1;
            }
            (Some(_), None) => ia += 1,
        }
    }
}

/// Sets of indexes that are joined one pair at a time; the root of a set is its lowest index.
pub struct UnionFind {
    parent: Vec<usize>,
}

impl UnionFind {
    /// The indexes `0..n`, each a set of its own.
    pub fn new(n: usize) -> UnionFind {
        UnionFind {
            parent: (0..n).collect(),
        }
    }

    /// The root of the set `x` is in. An index out of `0..n` is its own.
    pub fn find(&mut self, mut x: usize) -> usize {
        loop {
            let p = self.parent.get(x).copied().unwrap_or(x);
            if p == x {
                return x;
            }
            let gp = self.parent.get(p).copied().unwrap_or(p);
            if let Some(slot) = self.parent.get_mut(x) {
                *slot = gp;
            }
            x = gp;
        }
    }

    /// Joins the sets of `a` and `b`.
    pub fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
        if let Some(slot) = self.parent.get_mut(hi) {
            *slot = lo;
        }
    }
}

/// The total length of a set of intervals, overlaps counted once.
///
/// Callers outside View use it.
pub fn union_length(intervals: &mut [(f64, f64)]) -> f64 {
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut total = 0.0;
    let mut current: Option<(f64, f64)> = None;
    for &(lo, hi) in intervals.iter() {
        if hi <= lo {
            continue;
        }
        match current {
            Some((clo, chi)) if lo <= chi => current = Some((clo, chi.max(hi))),
            Some((clo, chi)) => {
                total += chi - clo;
                current = Some((lo, hi));
            }
            None => current = Some((lo, hi)),
        }
    }
    if let Some((clo, chi)) = current {
        total += chi - clo;
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Boxes on a coarse grid from a fixed generator: many touch at an edge, some have no
    /// height or no width, every fifth repeats the one before.
    fn boxes(n: usize, seed: u64) -> Vec<Bbox> {
        let mut s = seed;
        let mut next = |m: u64| {
            s = s
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((s >> 33) % m) as f64
        };
        let mut out: Vec<Bbox> = Vec::new();
        for k in 0..n {
            let (x0, y0) = (next(40), next(40));
            let w = if k % 7 == 3 { 0.0 } else { next(6) };
            let h = if k % 7 == 5 { 0.0 } else { next(6) };
            let b = Bbox {
                x0,
                y0,
                x1: x0 + w,
                y1: y0 + h,
            };
            out.push(match out.last() {
                Some(&last) if k % 5 == 4 => last,
                _ => b,
            });
        }
        out
    }

    fn meets(a: &Bbox, b: &Bbox) -> bool {
        a.x0 <= b.x1 && b.x0 <= a.x1 && a.y0 <= b.y1 && b.y0 <= a.y1
    }

    fn ranked(boxes: &[Bbox]) -> Vec<usize> {
        let mut order: Vec<usize> = (0..boxes.len()).collect();
        order.sort_by(|&i, &j| boxes[i].x0.total_cmp(&boxes[j].x0).then(i.cmp(&j)));
        order
    }

    fn unbounded() -> Work {
        Work {
            done: 0,
            limit: usize::MAX,
        }
    }

    /// the sweeps give the pairs a check of every pair gives, in
    /// the order of the later box's rank, then the earlier's.
    #[test]
    fn t10_sweeps_against_every_pair() {
        let all = boxes(300, 71);
        let order = ranked(&all);
        let mut want = Vec::new();
        for (l, &later) in order.iter().enumerate() {
            for &earlier in &order[..l] {
                if meets(&all[earlier], &all[later]) {
                    want.push((earlier, later));
                }
            }
        }
        let mut got = Vec::new();
        sweep_one(&all, &mut unbounded(), |i, j, _| {
            got.push((i, j));
            true
        })
        .unwrap();
        assert!(want.len() > 300, "{} pairs", want.len());
        assert_eq!(got, want);

        let (a, b) = all.split_at(150);
        let (oa, ob) = (ranked(a), ranked(b));
        let mut merged: Vec<(bool, usize)> = Vec::new();
        let (mut ia, mut ib) = (0, 0);
        while ia < oa.len() || ib < ob.len() {
            if ib == ob.len() || (ia < oa.len() && a[oa[ia]].x0 <= b[ob[ib]].x0) {
                merged.push((true, oa[ia]));
                ia += 1;
            } else {
                merged.push((false, ob[ib]));
                ib += 1;
            }
        }
        let mut want = Vec::new();
        for (p, &(in_a, later)) in merged.iter().enumerate() {
            for &(earlier_in_a, earlier) in &merged[..p] {
                if earlier_in_a == in_a {
                    continue;
                }
                let (i, j) = if in_a {
                    (later, earlier)
                } else {
                    (earlier, later)
                };
                if meets(&a[i], &b[j]) {
                    want.push((i, j));
                }
            }
        }
        let mut got = Vec::new();
        sweep_two(a, b, &mut unbounded(), |i, j, _| {
            got.push((i, j));
            true
        })
        .unwrap();
        assert!(want.len() > 150, "{} pairs", want.len());
        assert_eq!(got, want);
    }
}
