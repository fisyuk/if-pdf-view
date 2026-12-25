//! Panels: from closed rings, outlines and the holes inside them; and from the lines, the faces of
//! their plane graph.

use crate::geom::{self, Bbox, UnionFind, Work, clean_ring};
use crate::model::{
    Line, LineRole, MAX_RING_POINTS, Panel, Point, Polygon, ShapeError, check_lines, coordinate_ok,
};
use crate::planar::{Graph, Side};

/// The bit of a line that joins the panels on its two sides; one that parts them has none.
const JOINS: u32 = 1;

/// The panels the lines bound: the faces of the graph of the lines that cut or fold. Panels joined
/// across fold edges make a piece, and a piece with no edge on the unbounded outside is dropped.
pub(crate) fn panels_from_lines(lines: &[Line]) -> Result<Vec<Panel>, ShapeError> {
    // The marks too, though they are no part of the graph.
    check_lines(lines)?;
    let graph = Graph::new(lines.iter().filter_map(|line| match line.kind.role() {
        LineRole::Mark => None,
        LineRole::Cut => Some((&line.path, 0)),
        LineRole::Fold => Some((&line.path, JOINS)),
    }))?;
    let mut piece = UnionFind::new(graph.faces.len());
    let mut on_outside = vec![false; graph.faces.len()];
    for edge in &graph.edges {
        match (edge.left, edge.right) {
            (Side::Face(a), Side::Face(b)) if edge.bits & JOINS != 0 => piece.union(a, b),
            (Side::Face(a), Side::Outside) | (Side::Outside, Side::Face(a)) => {
                if let Some(slot) = on_outside.get_mut(a) {
                    *slot = true;
                }
            }
            _ => {}
        }
    }
    let mut kept = vec![false; graph.faces.len()];
    for (f, _) in on_outside.iter().enumerate().filter(|(_, out)| **out) {
        if let Some(slot) = kept.get_mut(piece.find(f)) {
            *slot = true;
        }
    }
    let components = &graph.components;
    Ok((graph.faces.iter().enumerate())
        .filter(|(f, _)| kept.get(piece.find(*f)).copied().unwrap_or(false))
        .map(|(_, face)| Panel {
            outline: face.ring.clone(),
            holes: (face.components.iter())
                .filter_map(|&c| components.get(c).map(|c| c.ring.clone()))
                .collect(),
            allow_bleed: None,
        })
        .collect())
}

/// The ring turned to run counterclockwise (`ccw`) or clockwise.
pub(crate) fn oriented(mut ring: Vec<Point>, ccw: bool) -> Vec<Point> {
    if (geom::signed_area(&ring) > 0.0) != ccw {
        ring.reverse();
    }
    ring
}

pub(crate) fn panels_from_rings(rings: Vec<Polygon>) -> Result<Vec<Panel>, ShapeError> {
    if !rings.iter().all(|r| r.0.iter().all(|p| coordinate_ok(*p))) {
        return Err(ShapeError::Coordinate);
    }
    let points = rings
        .iter()
        .fold(0usize, |n, r| n.saturating_add(r.0.len()));
    if points > MAX_RING_POINTS {
        return Err(ShapeError::TooLarge { segments: points });
    }
    let rings: Vec<Vec<Point>> = rings
        .iter()
        .map(|r| clean_ring(&r.0))
        .filter(|r| r.len() >= 3 && geom::signed_area(r) != 0.0)
        .collect();
    let areas: Vec<f64> = rings.iter().map(|r| geom::signed_area(r).abs()).collect();
    let boxes: Vec<Bbox> = rings.iter().map(Bbox::of_points).collect();

    // containers[i]: the rings around ring i.
    let mut containers: Vec<Vec<usize>> = vec![Vec::new(); rings.len()];
    // Whether the search goes on: false once the ring tests go over the work (principle 8).
    let inside = |inner: usize, outer: usize, containers: &mut Vec<Vec<usize>>, work: &mut Work| {
        let (Some(bi), Some(bo)) = (boxes.get(inner), boxes.get(outer)) else {
            return true;
        };
        let (Some(ai), Some(ao)) = (areas.get(inner), areas.get(outer)) else {
            return true;
        };
        if !(bo.contains(bi) && ao > ai) {
            return true;
        }
        let (Some(ri), Some(ro)) = (rings.get(inner), rings.get(outer)) else {
            return true;
        };
        if work.take(ro.len()).is_err() {
            return false;
        }
        if ri.first().is_some_and(|p| geom::point_in_ring(*p, ro))
            && let Some(c) = containers.get_mut(inner)
        {
            c.push(outer);
        }
        true
    };
    let mut work = Work::for_items(points);
    geom::sweep_one(&boxes, &mut work, |i, j, work| {
        inside(i, j, &mut containers, work) && inside(j, i, &mut containers, work)
    })
    .map_err(|_| ShapeError::TooLarge { segments: points })?;

    let outline_of: Vec<Option<usize>> = containers
        .iter()
        .map(|c| {
            c.iter()
                .copied()
                .filter(|&o| containers.get(o).is_some_and(|oc| oc.is_empty()))
                .min_by(|&a, &b| {
                    let aa = areas.get(a).copied().unwrap_or(0.0);
                    let ab = areas.get(b).copied().unwrap_or(0.0);
                    aa.total_cmp(&ab).then(a.cmp(&b))
                })
        })
        .collect();
    let mut panel_of: Vec<Option<usize>> = vec![None; rings.len()];
    let mut panels: Vec<Panel> = Vec::new();
    for (i, ring) in rings.iter().enumerate() {
        if containers.get(i).is_some_and(|c| c.is_empty()) {
            if let Some(slot) = panel_of.get_mut(i) {
                *slot = Some(panels.len());
            }
            panels.push(Panel {
                outline: Polygon(oriented(ring.clone(), true)),
                holes: Vec::new(),
                allow_bleed: None,
            });
        }
    }
    for (i, ring) in rings.iter().enumerate() {
        let Some(Some(o)) = outline_of.get(i) else {
            continue;
        };
        let Some(Some(p)) = panel_of.get(*o) else {
            continue;
        };
        if let Some(panel) = panels.get_mut(*p) {
            panel.holes.push(Polygon(oriented(ring.clone(), false)));
        }
    }
    Ok(panels)
}
