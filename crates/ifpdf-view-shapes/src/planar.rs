//! The plane graph of lines: where they meet and cross, the faces they bound, the components those
//! faces hold, and what lies on each side of every edge.

use std::collections::HashMap;

use crate::flatten::{self, Budget};
use crate::geom::{self, Bbox, OverWork, UnionFind, Work, clean_ring};
use crate::model::{
    MAX_EDGES, MAX_SEGMENTS, Path, Point, Polygon, SNAP_MM, ShapeError, check_path, pt,
};

/// The plane graph of a set of lines: the points where they meet,
/// the edges between those points, the faces the edges bound, and the connected components of the
/// edges that bound them.
///
/// **What counts.** Points of the lines within [`SNAP_MM`] of each other are one, a point this
/// near a line splits it, and lines that cross split each other. An edge with one ring on both of
/// its sides, a free end or a bridge between two rings, divides nothing: it stays in `edges`, but
/// the faces, the components and the sides are those of the graph without such edges. So the ring
/// of a face does not run along a free end, and two rings joined by a bridge are two components.
///
/// **The order** is a promise: the same lines in the same order give the same graph, so a caller
/// may keep the index of a point, an edge, a face or a component. Each field states its own. In
/// every ring no point is repeated next to itself, the last and the first included.
#[derive(Debug, Clone, PartialEq)]
pub struct Graph {
    /// The points, in the order the lines, walked as given, first reach them. Each stands at the
    /// least, by x and then by y, of the points it joins, so it does not move when the lines come
    /// in another order. A point may have no edge: a piece of a line whose two ends join leaves
    /// one.
    pub points: Vec<Point>,
    /// The edges, in the order the lines first run along them. Lines that run over one another
    /// share one edge.
    pub edges: Vec<Edge>,
    /// The bounded faces, by the lowest edge of their ring; of two faces with the same lowest
    /// edge, the one on its left comes first.
    pub faces: Vec<Face>,
    /// The connected components, by the lowest edge of their outer ring; of two with the same
    /// lowest edge, the one whose outer ring has it on its left comes first.
    pub components: Vec<Component>,
}

/// An edge of a [`Graph`]: a straight piece between two of its points, not split further. Where
/// points lie about [`SNAP_MM`] apart, a point of the graph may still lie on it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Edge {
    /// The index in [`Graph::points`] of the end the lines reached first; always less than `b`.
    pub a: usize,
    /// The index of the other end.
    pub b: usize,
    /// The bits of every line that runs along the edge, joined; 0 where all of them are plain.
    pub bits: u32,
    /// What lies on the left, going from `a` to `b`.
    pub left: Side,
    /// What lies on the right, going from `a` to `b`.
    pub right: Side,
}

/// What lies on one side of an [`Edge`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Side {
    /// The bounded face of this index in [`Graph::faces`]; on the outer side of a component that
    /// lies in a face, that face.
    Face(usize),
    /// The unbounded outside, and it alone.
    Outside,
    /// Nothing the graph names, by one of two causes. The edge has the same on both of its sides,
    /// being a free end or a bridge: then both sides are `None`. Or a ring lies there that is
    /// neither a face nor the outside of its component: such rings come where lines pass each
    /// other nearer than [`SNAP_MM`], for a crossing that near to an end is not cut and the rings
    /// overlap. Then `None` may stand on one side alone.
    None,
}

/// A bounded face of a [`Graph`].
#[derive(Debug, Clone, PartialEq)]
pub struct Face {
    /// The outline, counterclockwise. It begins with the lowest edge of the ring: from its `a`
    /// where the face is on the edge's left, from its `b` where it is on the right.
    pub ring: Polygon,
    /// The components that lie in the face, by their index in [`Graph::components`], ascending.
    /// Their outer rings are the holes of the face.
    pub components: Vec<usize>,
}

/// A connected component of a [`Graph`]: edges joined to one another, the free ends and the
/// bridges left out.
#[derive(Debug, Clone, PartialEq)]
pub struct Component {
    /// The outer ring, clockwise. It begins with the lowest edge of the ring: from its `a` where
    /// the outside of the component is on the edge's left, from its `b` where it is on the right.
    /// Where points lie about [`SNAP_MM`] apart, the ring may be flat: it has no area, so no
    /// direction, and no face in it.
    pub ring: Polygon,
    /// The face the component lies in, the smallest one around it; `None` in the unbounded
    /// outside.
    pub around: Option<usize>,
}

impl Graph {
    /// The graph of `lines`, each a path and bits of the caller's own, which come back on the
    /// edges the line runs along: the graph gives them no meaning, and a line of bits 0 is a line
    /// like any other. Curves are flattened first.
    ///
    /// **The bounds.** Every coordinate of every line is checked before the first line is
    /// flattened, so lines with both a bad coordinate and too many segments are refused as
    /// [`ShapeError::Coordinate`]. [`ShapeError::TooLarge`] refuses more than [`MAX_SEGMENTS`]
    /// segments after flattening, more than four million edges after splitting, and lines piled
    /// over one another so that the search for the crossings and for the faces around the
    /// components goes over the [`Work`] allowed for that many segments.
    ///
    /// **The stop.** `stopped` is asked again and again, at least once for each ring a search walks;
    /// the graph is `None` once it says so.
    pub fn new<'a>(
        lines: impl IntoIterator<Item = (&'a Path, u32)>,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Option<Graph>, ShapeError> {
        let lines: Vec<(&Path, u32)> = lines.into_iter().collect();
        for (path, _) in &lines {
            check_path(path)?;
        }
        let segs = pieces(&lines)?;
        // One bound on the pairs both searches examine: the pieces' and the faces' (principle 8).
        let mut work = Work::for_items(segs.len());
        let too_large = || ShapeError::TooLarge {
            segments: segs.len(),
        };
        let Some(net) = plane_graph(&segs, pt(SNAP_MM), &mut work, stopped)? else {
            return Ok(None);
        };
        divide(net, &mut work, stopped).map_err(|_| too_large())
    }
}

/// A straight piece of a line, with the line's bits.
struct Seg {
    a: Point,
    b: Point,
    bits: u32,
}

/// The points and the edges as the search finds them: an edge is a pair of points and its bits,
/// for its sides are known only once the faces are.
struct Net {
    points: Vec<Point>,
    edges: Vec<(usize, usize, u32)>,
}

/// The straight pieces of the lines, pieces of no length dropped.
fn pieces(lines: &[(&Path, u32)]) -> Result<Vec<Seg>, ShapeError> {
    let mut budget = Budget::new(MAX_SEGMENTS);
    let mut segs = Vec::new();
    for &(path, bits) in lines {
        flatten::walk(path, &mut budget, &mut |a, b| {
            if a != b {
                segs.push(Seg { a, b, bits });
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
/// `snap` are one, a piece over another is one edge with the bits of both. `None` when `stopped`, asked
/// once for each piece that meets others.
fn plane_graph(
    segs: &[Seg],
    snap: f64,
    work: &mut Work,
    stopped: &dyn Fn() -> bool,
) -> Result<Option<Net>, ShapeError> {
    let too_large = || ShapeError::TooLarge {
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
        return Err(ShapeError::TooLarge { segments: made });
    }
    let boxes: Vec<Bbox> = segs
        .iter()
        .map(|s| Bbox::of_segment(s.a, s.b).expand(snap))
        .collect();
    let mut found: Vec<(bool, f64, At)> = Vec::new();
    let mut over = false;
    let (mut asked, mut ended) = (None, false);
    geom::sweep_one(&boxes, work, |i, j, _| {
        if asked != Some(j) {
            asked = Some(j);
            ended = stopped();
            if ended {
                return false;
            }
        }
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
    if ended {
        return Ok(None);
    }
    if over {
        return Err(ShapeError::TooLarge { segments: made });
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
    // lines, so a point does not move when they come in another order.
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
    let mut edges: Vec<(usize, usize, u32)> = Vec::new();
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
                            edge.2 |= s.bits;
                        }
                    }
                    None => {
                        index.insert(key, edges.len());
                        edges.push((key.0, key.1, s.bits));
                    }
                }
            }
            prev = Some(v);
        }
    }
    Ok(Some(Net {
        points: vertices,
        edges,
    }))
}

/// The cycles of the faces of a plane graph: each half-edge's cycle, each cycle's vertices.
struct Cycles {
    of_half: Vec<usize>,
    rings: Vec<Vec<usize>>,
}

/// Half-edge `2e` runs from an edge's first vertex to its second, `2e + 1` back. Each cycle keeps
/// its face on the left: a bounded face runs counterclockwise, a component's outside clockwise.
fn trace(g: &Net, alive: &[bool]) -> Cycles {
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

/// The faces and the components of the plane graph, and the sides of its edges; an error when the
/// search for the face around each component goes over its work, `None` when `stopped`, asked before
/// each ring that search walks.
fn divide(g: Net, work: &mut Work, stopped: &dyn Fn() -> bool) -> Result<Option<Graph>, OverWork> {
    // Edges with one ring on both sides divide nothing: free ends and bridges.
    let mut alive = vec![true; g.edges.len()];
    let first = trace(&g, &alive);
    for (e, slot) in alive.iter_mut().enumerate() {
        if first.of_half.get(2 * e) == first.of_half.get(2 * e + 1) {
            *slot = false;
        }
    }
    let cycles = trace(&g, &alive);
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
    let mut side_of_cycle: Vec<Side> = vec![Side::None; cycles.rings.len()];
    for (f, &c) in faces.iter().enumerate() {
        if let Some(slot) = side_of_cycle.get_mut(c) {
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
    let mut ended = false;
    geom::sweep_two(&out_boxes, &face_boxes, work, |o, f, work| {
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
        ended = stopped();
        if ended || work.take(ring.len()).is_err() {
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
    })?;
    if ended {
        return Ok(None);
    }
    let ring_of = |c: usize| {
        let ring = cycles.rings.get(c).map_or(&[][..], |r| r);
        Polygon(clean_ring(&ring_points(ring)))
    };
    let mut in_face: Vec<Vec<usize>> = vec![Vec::new(); faces.len()];
    let mut components = Vec::with_capacity(outsides.len());
    for (k, (&c, &around)) in outsides.iter().zip(around.iter()).enumerate() {
        if let Some(list) = around.and_then(|f| in_face.get_mut(f)) {
            list.push(k);
        }
        if let Some(slot) = side_of_cycle.get_mut(c) {
            *slot = around.map_or(Side::Outside, Side::Face);
        }
        components.push(Component {
            ring: ring_of(c),
            around,
        });
    }
    let side = |h: usize| {
        (cycles.of_half.get(h))
            .and_then(|&c| side_of_cycle.get(c))
            .copied()
            .unwrap_or(Side::None)
    };
    // An edge taken out is in no cycle of the second run, so both of its sides are `None`.
    let edges = (g.edges.iter().enumerate())
        .map(|(e, &(a, b, bits))| Edge {
            a,
            b,
            bits,
            left: side(2 * e),
            right: side(2 * e + 1),
        })
        .collect();
    let faces = (faces.iter().zip(in_face))
        .map(|(&c, components)| Face {
            ring: ring_of(c),
            components,
        })
        .collect();
    Ok(Some(Graph {
        points: g.points,
        edges,
        faces,
        components,
    }))
}
