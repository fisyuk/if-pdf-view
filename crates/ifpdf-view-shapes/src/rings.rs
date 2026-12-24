//! Panels from closed rings: outlines and the holes inside them.

use crate::geom::{self, Bbox, Work};
use crate::model::{MAX_RING_POINTS, Panel, Point, Polygon, StructureError, coordinate_ok};

/// The ring without a point repeated next to itself, its end included.
pub(crate) fn clean_ring(ring: &[Point]) -> Vec<Point> {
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

/// The ring turned to run counterclockwise (`ccw`) or clockwise.
pub(crate) fn oriented(mut ring: Vec<Point>, ccw: bool) -> Vec<Point> {
    if (geom::signed_area(&ring) > 0.0) != ccw {
        ring.reverse();
    }
    ring
}

pub(crate) fn panels_from_rings(rings: Vec<Polygon>) -> Result<Vec<Panel>, StructureError> {
    if !rings.iter().all(|r| r.0.iter().all(|p| coordinate_ok(*p))) {
        return Err(StructureError::Coordinate);
    }
    let points = rings
        .iter()
        .fold(0usize, |n, r| n.saturating_add(r.0.len()));
    if points > MAX_RING_POINTS {
        return Err(StructureError::TooLarge { segments: points });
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
    .map_err(|_| StructureError::TooLarge { segments: points })?;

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
