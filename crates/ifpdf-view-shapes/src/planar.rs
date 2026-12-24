//! Panels from the lines: the plane graph of the lines that cut or fold, its faces,
//! and the pieces they make.

use std::collections::HashMap;

use crate::flatten::{self, Budget};
use crate::geom::{self, Bbox, UnionFind, Work};
use crate::model::{
    Line, LineRole, MAX_EDGES, MAX_SEGMENTS, Panel, Point, Polygon, SNAP_MM, StructureError,
    check_lines, pt,
};
use crate::rings::clean_ring;

/// A straight piece of a dividing line.
struct Seg {
    a: Point,
    b: Point,
    fold: bool,
}

/// The plane graph: vertices, and edges as pairs of vertices with whether a fold line lies on
/// them.
struct Graph {
    points: Vec<Point>,
    edges: Vec<(usize, usize, bool)>,
}

pub(crate) fn panels_from_lines(lines: &[Line]) -> Result<Vec<Panel>, StructureError> {
    check_lines(lines)?;
    let segs = pieces(lines)?;
    // One bound on the pairs both searches examine: the pieces' and the faces' (principle 8).
    let mut work = Work::for_items(segs.len());
    let too_large = || StructureError::TooLarge {
        segments: segs.len(),
    };
    let graph = plane_graph(&segs, pt(SNAP_MM), &mut work)?;
    panels(&graph, &mut work).ok_or_else(too_large)
}

/// The straight pieces of the lines that cut or fold, pieces of no length dropped.
fn pieces(lines: &[Line]) -> Result<Vec<Seg>, StructureError> {
    let mut budget = Budget::new(MAX_SEGMENTS);
    let mut segs = Vec::new();
    for line in lines {
        let fold = match line.kind.role() {
            LineRole::Mark => continue,
            LineRole::Cut => false,
            LineRole::Fold => true,
        };
        flatten::walk(&line.path, &mut budget, &mut |a, b| {
            if a != b {
                segs.push(Seg { a, b, fold });
            }
        })?;
    }
    Ok(segs)
}

/// The cut points of a pair of segments: a crossing inside both, and each end within `snap` of
/// the other segment. Each is `(segment, parameter, point)`, the point either an end's index or
/// a new point.
enum At {
    End(usize),
    New(Point),
}

fn cuts(s: &Seg, t: &Seg, ends: [usize; 4], snap: f64, out: &mut Vec<(bool, f64, At)>) {
    // Ends of one within `snap` of the other, but not of its ends (the snap of points joins them).
    let near = |p: Point, seg: &Seg| {
        let (u, d) = geom::nearest_on_segment(p, seg.a, seg.b);
        (d <= snap && geom::dist(p, seg.a) > snap && geom::dist(p, seg.b) > snap).then_some(u)
    };
    let [sa, sb, ta, tb] = ends;
    for (p, id) in [(t.a, ta), (t.b, tb)] {
        if let Some(u) = near(p, s) {
            out.push((false, u, At::End(id)));
        }
    }
    for (p, id) in [(s.a, sa), (s.b, sb)] {
        if let Some(u) = near(p, t) {
            out.push((true, u, At::End(id)));
        }
    }
    let r = geom::sub(s.b, s.a);
    let q = geom::sub(t.b, t.a);
    let den = geom::cross(r, q);
    if den.abs() <= 1e-12 * geom::len(r) * geom::len(q) {
        return;
    }
    let w = geom::sub(t.a, s.a);
    let u = geom::cross(w, q) / den;
    let v = geom::cross(w, r) / den;
    if u > 0.0 && u < 1.0 && v > 0.0 && v < 1.0 {
        let x = geom::add(s.a, geom::scale(r, u));
        let at_end = [s.a, s.b, t.a, t.b]
            .iter()
            .any(|e| geom::dist(*e, x) <= snap);
        if !at_end {
            out.push((false, u, At::New(x)));
            out.push((true, v, At::New(x)));
        }
    }
}

/// The plane graph of the pieces: crossings and near ends split the pieces, points within
/// `snap` are one, a piece over another is one edge (a fold edge if a fold piece is among them).
fn plane_graph(segs: &[Seg], snap: f64, work: &mut Work) -> Result<Graph, StructureError> {
    let too_large = || StructureError::TooLarge {
        segments: segs.len(),
    };
    let mut points: Vec<Point> = Vec::with_capacity(segs.len() * 2);
    for s in segs {
        points.push(s.a);
        points.push(s.b);
    }
    let mut splits: Vec<Vec<(f64, usize)>> = vec![Vec::new(); segs.len()];
    let mut made = segs.len();
    if made > MAX_EDGES {
        return Err(StructureError::TooLarge { segments: made });
    }
    let boxes: Vec<Bbox> = segs
        .iter()
        .map(|s| Bbox::of_segment(s.a, s.b).expand(snap))
        .collect();
    let mut found: Vec<(bool, f64, At)> = Vec::new();
    let mut over = false;
    geom::sweep_one(&boxes, work, |i, j, _| {
        let (Some(s), Some(t)) = (segs.get(i), segs.get(j)) else {
            return true;
        };
        found.clear();
        cuts(s, t, [2 * i, 2 * i + 1, 2 * j, 2 * j + 1], snap, &mut found);
        let mut new_point: Option<usize> = None;
        for (on_t, u, at) in found.drain(..) {
            let id = match at {
                At::End(id) => id,
                At::New(x) => *new_point.get_or_insert_with(|| {
                    points.push(x);
                    points.len() - 1
                }),
            };
            let k = if on_t { j } else { i };
            if let Some(list) = splits.get_mut(k) {
                list.push((u, id));
            }
            made += 1;
        }
        over = made > MAX_EDGES;
        !over
    })
    .map_err(|_| too_large())?;
    if over {
        return Err(StructureError::TooLarge { segments: made });
    }

    // Points within `snap` are one: a grid of cells `snap` wide, each point against its 3×3.
    let mut uf = UnionFind::new(points.len());
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    let cell = |p: Point| ((p.x / snap).floor() as i64, (p.y / snap).floor() as i64);
    for (i, p) in points.iter().enumerate() {
        let (cx, cy) = cell(*p);
        for dx in -1..=1 {
            for dy in -1..=1 {
                let Some(list) = grid.get(&(cx + dx, cy + dy)) else {
                    continue;
                };
                work.take(list.len()).map_err(|_| too_large())?;
                for &j in list {
                    if points.get(j).is_some_and(|q| geom::dist(*p, *q) <= snap) {
                        uf.union(i, j);
                    }
                }
            }
        }
        grid.entry((cx, cy)).or_default().push(i);
    }
    // Each snapped set stands at its smallest point by (x, y): the same for any order of the
    // lines, so a hinge key does not move when the drawing comes in another order.
    let mut least: HashMap<usize, Point> = HashMap::new();
    for (i, p) in points.iter().enumerate() {
        let root = uf.find(i);
        let slot = least.entry(root).or_insert(*p);
        if p.x.total_cmp(&slot.x).then(p.y.total_cmp(&slot.y)).is_lt() {
            *slot = *p;
        }
    }
    let mut vertex_of: HashMap<usize, usize> = HashMap::new();
    let mut vertices: Vec<Point> = Vec::new();
    let mut vertex = |id: usize, uf: &mut UnionFind| {
        let root = uf.find(id);
        *vertex_of.entry(root).or_insert_with(|| {
            vertices.push(
                least
                    .get(&root)
                    .copied()
                    .unwrap_or(Point { x: 0.0, y: 0.0 }),
            );
            vertices.len() - 1
        })
    };

    let mut index: HashMap<(usize, usize), usize> = HashMap::new();
    let mut edges: Vec<(usize, usize, bool)> = Vec::new();
    for (i, (s, list)) in segs.iter().zip(splits.iter_mut()).enumerate() {
        list.push((0.0, 2 * i));
        list.push((1.0, 2 * i + 1));
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut prev: Option<usize> = None;
        for &(_, id) in list.iter() {
            let v = vertex(id, &mut uf);
            if let Some(p) = prev
                && p != v
            {
                let key = (p.min(v), p.max(v));
                match index.get(&key) {
                    Some(&e) => {
                        if let Some(edge) = edges.get_mut(e) {
                            edge.2 |= s.fold;
                        }
                    }
                    None => {
                        index.insert(key, edges.len());
                        edges.push((key.0, key.1, s.fold));
                    }
                }
            }
            prev = Some(v);
        }
    }
    Ok(Graph {
        points: vertices,
        edges,
    })
}

/// The cycles of the faces of a plane graph: each half-edge's cycle, each cycle's vertices.
struct Cycles {
    of_half: Vec<usize>,
    rings: Vec<Vec<usize>>,
}

/// Half-edge `2e` runs from an edge's first vertex to its second, `2e + 1` back. Each cycle keeps
/// its face on the left: a bounded face runs counterclockwise, a component's outside clockwise.
fn trace(g: &Graph, alive: &[bool]) -> Cycles {
    let n_half = g.edges.len() * 2;
    let ends = |h: usize| -> Option<(usize, usize)> {
        let &(u, v, _) = g.edges.get(h / 2)?;
        Some(if h.is_multiple_of(2) { (u, v) } else { (v, u) })
    };
    let mut out: Vec<Vec<(f64, usize)>> = vec![Vec::new(); g.points.len()];
    for h in 0..n_half {
        if !alive.get(h / 2).copied().unwrap_or(false) {
            continue;
        }
        let Some((o, d)) = ends(h) else { continue };
        let (Some(po), Some(pd)) = (g.points.get(o), g.points.get(d)) else {
            continue;
        };
        if let Some(list) = out.get_mut(o) {
            list.push(((pd.y - po.y).atan2(pd.x - po.x), h));
        }
    }
    let mut pos: Vec<usize> = vec![0; n_half];
    for list in &mut out {
        list.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for (i, &(_, h)) in list.iter().enumerate() {
            if let Some(slot) = pos.get_mut(h) {
                *slot = i;
            }
        }
    }
    // The next half-edge of a face: at the end of `h`, the one just clockwise of `h`'s twin.
    let next = |h: usize| -> Option<usize> {
        let (_, d) = ends(h)?;
        let list = out.get(d)?;
        let i = *pos.get(h ^ 1)?;
        let j = (i + list.len() - 1) % list.len();
        list.get(j).map(|&(_, n)| n)
    };
    let mut of_half = vec![usize::MAX; n_half];
    let mut rings = Vec::new();
    for start in 0..n_half {
        if !alive.get(start / 2).copied().unwrap_or(false)
            || of_half.get(start).is_none_or(|&c| c != usize::MAX)
        {
            continue;
        }
        let id = rings.len();
        let mut ring = Vec::new();
        let mut h = start;
        for _ in 0..n_half {
            if let Some(slot) = of_half.get_mut(h) {
                *slot = id;
            }
            if let Some((o, _)) = ends(h) {
                ring.push(o);
            }
            match next(h) {
                Some(n) if n != start && of_half.get(n) == Some(&usize::MAX) => h = n,
                _ => break,
            }
        }
        rings.push(ring);
    }
    Cycles { of_half, rings }
}

/// What lies on one side of a half-edge.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Face(usize),
    Unbounded,
    None,
}

/// The panels of the plane graph; `None` when the search for the face around each component
/// goes over its work.
fn panels(g: &Graph, work: &mut Work) -> Option<Vec<Panel>> {
    // Edges with one face on both sides divide nothing: free ends and bridges.
    let mut alive = vec![true; g.edges.len()];
    let first = trace(g, &alive);
    for (e, slot) in alive.iter_mut().enumerate() {
        if first.of_half.get(2 * e) == first.of_half.get(2 * e + 1) {
            *slot = false;
        }
    }
    let cycles = trace(g, &alive);
    let ring_points = |ring: &[usize]| -> Vec<Point> {
        ring.iter()
            .filter_map(|&v| g.points.get(v).copied())
            .collect()
    };
    let areas: Vec<f64> = cycles
        .rings
        .iter()
        .map(|r| geom::signed_area(&ring_points(r)))
        .collect();

    // Components, and each one's outside: its cycle of the least signed area.
    let mut comp = UnionFind::new(g.points.len());
    for (e, &(u, v, _)) in g.edges.iter().enumerate() {
        if alive.get(e).copied().unwrap_or(false) {
            comp.union(u, v);
        }
    }
    let comp_of: Vec<usize> = cycles
        .rings
        .iter()
        .map(|r| r.first().map_or(usize::MAX, |&v| comp.find(v)))
        .collect();
    let mut outside: HashMap<usize, usize> = HashMap::new();
    for (c, (&k, &a)) in comp_of.iter().zip(areas.iter()).enumerate() {
        let better = match outside.get(&k) {
            Some(&o) => areas.get(o).is_some_and(|&ao| a < ao),
            None => true,
        };
        if better {
            outside.insert(k, c);
        }
    }
    let is_outside = |c: usize| comp_of.get(c).and_then(|k| outside.get(k)) == Some(&c);
    let faces: Vec<usize> = (0..cycles.rings.len())
        .filter(|&c| !is_outside(c) && areas.get(c).is_some_and(|&a| a > 0.0))
        .collect();
    let mut face_of_cycle: Vec<Side> = vec![Side::None; cycles.rings.len()];
    for (f, &c) in faces.iter().enumerate() {
        if let Some(slot) = face_of_cycle.get_mut(c) {
            *slot = Side::Face(f);
        }
    }

    // Each component placed in the face around it: the smallest face of another component that
    // holds its outside.
    let outsides: Vec<usize> = {
        let mut o: Vec<usize> = outside.values().copied().collect();
        o.sort_unstable();
        o
    };
    let face_boxes: Vec<Bbox> = faces
        .iter()
        .map(|&c| Bbox::of_points(&ring_points(cycles.rings.get(c).map_or(&[][..], |r| r))))
        .collect();
    let out_boxes: Vec<Bbox> = outsides
        .iter()
        .map(|&c| Bbox::of_points(&ring_points(cycles.rings.get(c).map_or(&[][..], |r| r))))
        .collect();
    let mut around: Vec<Option<usize>> = vec![None; outsides.len()];
    let found = geom::sweep_two(&out_boxes, &face_boxes, work, |o, f, work| {
        let (Some(&oc), Some(&fc)) = (outsides.get(o), faces.get(f)) else {
            return true;
        };
        if comp_of.get(oc) == comp_of.get(fc) {
            return true;
        }
        let (Some(ob), Some(fb)) = (out_boxes.get(o), face_boxes.get(f)) else {
            return true;
        };
        if !fb.contains(ob) {
            return true;
        }
        let Some(&v) = cycles.rings.get(oc).and_then(|r| r.first()) else {
            return true;
        };
        let (Some(p), Some(ring)) = (g.points.get(v), cycles.rings.get(fc)) else {
            return true;
        };
        if work.take(ring.len()).is_err() {
            return false;
        }
        if !geom::point_in_ring(*p, &ring_points(ring)) {
            return true;
        }
        let area = |f: usize| {
            faces
                .get(f)
                .and_then(|&c| areas.get(c))
                .copied()
                .unwrap_or(0.0)
        };
        if let Some(slot) = around.get_mut(o) {
            let smaller =
                slot.is_none_or(|cur| area(f) < area(cur) || (area(f) == area(cur) && f < cur));
            if smaller {
                *slot = Some(f);
            }
        }
        true
    });
    if found.is_err() {
        return None;
    }
    let mut holes: Vec<Vec<usize>> = vec![Vec::new(); faces.len()];
    for (o, &oc) in outsides.iter().enumerate() {
        let side = match around.get(o).copied().flatten() {
            Some(f) => {
                if let Some(h) = holes.get_mut(f) {
                    h.push(oc);
                }
                Side::Face(f)
            }
            None => Side::Unbounded,
        };
        if let Some(slot) = face_of_cycle.get_mut(oc) {
            *slot = side;
        }
    }

    // Faces joined across fold edges make a piece; a piece with no edge on the unbounded face
    // is dropped.
    let mut piece = UnionFind::new(faces.len());
    let mut on_outside = vec![false; faces.len()];
    let side = |h: usize| {
        cycles
            .of_half
            .get(h)
            .and_then(|&c| face_of_cycle.get(c))
            .copied()
            .unwrap_or(Side::None)
    };
    for (e, &(_, _, fold)) in g.edges.iter().enumerate() {
        if !alive.get(e).copied().unwrap_or(false) {
            continue;
        }
        match (side(2 * e), side(2 * e + 1)) {
            (Side::Face(a), Side::Face(b)) if fold => piece.union(a, b),
            (Side::Face(a), Side::Unbounded) | (Side::Unbounded, Side::Face(a)) => {
                if let Some(slot) = on_outside.get_mut(a) {
                    *slot = true;
                }
            }
            _ => {}
        }
    }
    let mut kept = vec![false; faces.len()];
    for f in 0..faces.len() {
        if on_outside.get(f).copied().unwrap_or(false) {
            let root = piece.find(f);
            if let Some(slot) = kept.get_mut(root) {
                *slot = true;
            }
        }
    }
    let mut panels = Vec::new();
    for (f, &c) in faces.iter().enumerate() {
        if !kept.get(piece.find(f)).copied().unwrap_or(false) {
            continue;
        }
        let Some(ring) = cycles.rings.get(c) else {
            continue;
        };
        let outline = clean_ring(&ring_points(ring));
        let holes = holes
            .get(f)
            .map(|hs| {
                hs.iter()
                    .filter_map(|&h| cycles.rings.get(h))
                    .map(|r| Polygon(clean_ring(&ring_points(r))))
                    .collect()
            })
            .unwrap_or_default();
        panels.push(Panel {
            outline: Polygon(outline),
            holes,
            allow_bleed: None,
        });
    }
    Some(panels)
}
