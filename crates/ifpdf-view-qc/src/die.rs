//! The inside of a die line: the faces the lines of one technical ink bound on a page, read through
//! the engine's painted geometry and found by the plane graph of lines of `ifpdf_view_shapes`.
//!
//!
//! - Every ring the ink paints, a fill's outline and holes and a stroke's path, open or closed, is
//!   a line of one graph, and all of them are plain: one ink may carry creases with the cuts, so
//!   no line of it is told from another.
//! - Faces join across every edge; a joined set none of whose edges has the unbounded outside on
//!   its other side is no part of the cut. A side the graph names nothing on does not lead out.
//! - A face's outline is its ring, its holes are the outer rings of the components in it. A
//!   component is no carton by itself.
//! - A window's own face is dropped, for a plotter cuts every ring it is given: a face with no
//!   hole whose outline is a hole of another. A ring that holds other faces is no window, and the
//!   faces in it are kept.
//! - A face that encloses every other one and holds more than windows is the sheet's, the sheet's
//!   edge being drawn in the ink, or the die's own, a window of it holding a line of its own. The
//!   area tells: with over half of its outline in its holes it is the sheet's and is dropped, so
//!   that the cut follows the cartons on the sheet; else it is the cut, alone, and what stands in
//!   its holes goes with them.

use std::fmt;

use ifpdf_host::Cancel;
use ifpdf_view_drawing::{DrawError, Painted};
use ifpdf_view_shapes::geom::{Bbox, UnionFind, point_in_ring, signed_area};
use ifpdf_view_shapes::{Graph, Path, Point, Polygon, Segment, ShapeError, Side};

/// The tolerance the die's curves are flattened to, in points: a third of a pixel at 4608 ppi.
pub const DIE_TOLERANCE: f64 = 0.005;

/// The inside of a die line on one page: its faces, in the page's default user space (points,
/// y up), neither the sheet's face nor a window's own face. The cut is their union, each outline
/// less its holes.
#[derive(Clone, Debug, PartialEq)]
pub struct DieCut {
    pub faces: Vec<DieFace>,
    /// The box of every point of every ring the ink paints, a fill's outlines and holes and a
    /// stroke's paths, `[x0, y0, x1, y1]` in default user space; `None` where it paints none. A
    /// stroke's width is not in it.
    pub bounds: Option<[f64; 4]>,
}

/// A face the lines of a die bound: its outline, counterclockwise, and the holes in it, clockwise.
#[derive(Clone, Debug, PartialEq)]
pub struct DieFace {
    pub outline: Polygon,
    pub holes: Vec<Polygon>,
}

/// Why a die line could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DieError {
    /// The cancel flag was set.
    Canceled,
    /// The painted geometry's refusal (`geometry.*`), or the document model's (`pdf.*`): its code
    /// and its text.
    Engine { code: &'static str, text: String },
    /// No page of this number.
    Page(usize),
    /// A name that is no PDF name's spelling: the refusal's text.
    Name(String),
    /// The refusal of the plane graph of the ink's lines.
    Shapes(ShapeError),
}

impl fmt::Display for DieError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DieError::Canceled => f.write_str("the reading is canceled"),
            DieError::Engine { code, text } => write!(f, "{text} ({code})"),
            DieError::Page(page) => write!(f, "there is no page {page}"),
            DieError::Name(text) => f.write_str(text),
            DieError::Shapes(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for DieError {}

impl DieError {
    /// The refusal of the walk of `page`.
    pub fn of_walk(error: DrawError, page: usize) -> DieError {
        match error {
            DrawError::Refused {
                code: "draw.page", ..
            } => DieError::Page(page),
            error => error.into(),
        }
    }
}

impl From<DrawError> for DieError {
    fn from(error: DrawError) -> DieError {
        match error {
            DrawError::Canceled => DieError::Canceled,
            DrawError::Refused { code, message } => DieError::Engine {
                code,
                text: message,
            },
            // A walk is of a PDF: no other reader answers it.
            error => DieError::Engine {
                code: "draw.page",
                text: error.to_string(),
            },
        }
    }
}

/// The die line of `ink` (the View's name of an ink, `#xx` escapes read back to bytes) on the walked
/// page `painted`: every path painted in it, its optional content off included, so the layers of the
/// walk are any; its text, images and shadings skipped. With `shape` false its box alone: no graph
/// is built, and no face comes.
pub fn die_cut(
    painted: &Painted,
    ink: &str,
    shape: bool,
    cancel: &Cancel,
) -> Result<DieCut, DieError> {
    let bytes = ifpdf_info::name_bytes(ink).map_err(DieError::Name)?;
    let rings = painted.ink_rings(&bytes, DIE_TOLERANCE, cancel)?;
    let mut bounds: Option<[f64; 4]> = None;
    let mut lines = Vec::new();
    for (points, closed) in &rings {
        for &[x, y] in points {
            bounds = Some(bounds.map_or([x, y, x, y], |[l, b, r, t]| {
                [l.min(x), b.min(y), r.max(x), t.max(y)]
            }));
        }
        if shape {
            lines.push(path_of(points, *closed));
        }
    }
    if crate::stopped(cancel) {
        return Err(DieError::Canceled);
    }
    if !shape {
        return Ok(DieCut {
            faces: Vec::new(),
            bounds,
        });
    }
    let graph = graph_of(&lines, cancel)?;
    if crate::stopped(cancel) {
        return Err(DieError::Canceled);
    }
    Ok(DieCut {
        faces: drop_windows(faces_of(graph)),
        bounds,
    })
}

/// A ring as a path.
fn path_of(points: &[[f64; 2]], closed: bool) -> Path {
    let mut segments = Vec::with_capacity(points.len() + 1);
    for (index, &[x, y]) in points.iter().enumerate() {
        let point = Point { x, y };
        segments.push(if index == 0 {
            Segment::MoveTo(point)
        } else {
            Segment::LineTo(point)
        });
    }
    if closed {
        segments.push(Segment::Close);
    }
    Path(segments)
}

/// The plane graph of an ink's lines, all of them plain.
fn graph_of(lines: &[Path], cancel: &Cancel) -> Result<Graph, DieError> {
    let lines = lines.iter().map(|line| (line, 0));
    let graph = Graph::new(lines, &|| crate::stopped(cancel)).map_err(DieError::Shapes)?;
    graph.ok_or(DieError::Canceled)
}

/// The faces of the graph an edge leads out of, straight or through their neighbors, each with the
/// outer rings of its components for holes.
fn faces_of(graph: Graph) -> Vec<DieFace> {
    let mut joined = UnionFind::new(graph.faces.len());
    let mut on_outside = vec![false; graph.faces.len()];
    for edge in &graph.edges {
        match (edge.left, edge.right) {
            (Side::Face(a), Side::Face(b)) => joined.union(a, b),
            (Side::Face(a), Side::Outside) | (Side::Outside, Side::Face(a)) => {
                if let Some(slot) = on_outside.get_mut(a) {
                    *slot = true;
                }
            }
            _ => {}
        }
    }
    let mut kept = vec![false; graph.faces.len()];
    for (index, _) in on_outside.iter().enumerate().filter(|(_, out)| **out) {
        if let Some(slot) = kept.get_mut(joined.find(index)) {
            *slot = true;
        }
    }
    // A component lies in one face at most, so its ring is moved, not copied.
    let mut rings: Vec<Option<Polygon>> = (graph.components.into_iter())
        .map(|component| Some(component.ring))
        .collect();
    // The joined sets no edge leads out of are dropped, needless as it looks: on a clean drawing
    // every face reaches the outside, but rings that overlap within the snap leave faces with no
    // way to it, and artwork drawn in the ink has such rings.
    (graph.faces.into_iter().enumerate())
        .filter(|(index, _)| kept.get(joined.find(*index)).copied().unwrap_or(false))
        .map(|(_, face)| DieFace {
            outline: face.ring,
            holes: (face.components.iter())
                .filter_map(|&index| rings.get_mut(index).and_then(Option::take))
                .collect(),
        })
        .collect()
}

/// The faces less the sheet's face and each window's own face; a die's face around all the others
/// alone, where they stand in its windows.
fn drop_windows(faces: Vec<DieFace>) -> Vec<DieFace> {
    let boxed: Vec<(&DieFace, Bbox)> = (faces.iter())
        .map(|face| (face, Bbox::of_points(&face.outline.0)))
        .collect();
    // A hole's own face: a face with no hole whose outline has the hole's points and their count.
    let own = |hole: &Polygon| -> Option<usize> {
        let around = Bbox::of_points(&hole.0);
        boxed.iter().position(|(face, own)| {
            *own == around
                && face.holes.is_empty()
                && face.outline.0.len() == hole.0.len()
                && face.outline.0.iter().all(|point| hole.0.contains(point))
        })
    };
    let encloses = |index: usize, face: &DieFace| {
        let holes: Vec<(&Polygon, Bbox)> = (face.holes.iter())
            .map(|hole| (hole, Bbox::of_points(&hole.0)))
            .collect();
        (boxed.iter().enumerate())
            .filter(|(other, _)| *other != index)
            .all(|(_, (other, inner))| {
                (holes.iter())
                    .any(|(hole, around)| around.contains(inner) && in_hole(&other.outline, hole))
            })
    };
    let sheet = (boxed.iter().enumerate()).position(|(index, (face, _))| {
        face.holes.iter().any(|hole| own(hole).is_none()) && encloses(index, face)
    });
    if let Some((face, _)) = sheet.and_then(|index| boxed.get(index)) {
        let area = |ring: &Polygon| signed_area(&ring.0).abs();
        let holes: f64 = face.holes.iter().map(area).sum();
        if 2.0 * holes <= area(&face.outline) {
            return vec![(*face).clone()];
        }
    }
    let mut dropped: Vec<usize> = sheet.into_iter().collect();
    for (index, (face, _)) in boxed.iter().enumerate() {
        if Some(index) != sheet {
            dropped.extend(face.holes.iter().filter_map(own));
        }
    }
    (faces.into_iter().enumerate())
        .filter_map(|(index, face)| (!dropped.contains(&index)).then_some(face))
        .collect()
}

/// Whether `outline` lies in `hole`: a point of it that is no point of the hole decides by
/// crossing count, for components do not cross; with none, the outline is the hole's own face.
fn in_hole(outline: &Polygon, hole: &Polygon) -> bool {
    match (outline.0.iter()).find(|point| !hole.0.contains(point)) {
        Some(point) => point_in_ring(*point, &hole.0),
        None => true,
    }
}

#[cfg(test)]
mod tests {
    //! the die of `staggered_pdf()` through the engine's walk,
    //! `ink` and the faces of the graph.

    use super::*;
    use ifpdf_view_document::Document;
    use ifpdf_view_document::testing::{
        STAGGERED_DIE, STAGGERED_PAGE, STAGGERED_TRIM, STAGGERED_WINDOW, staggered_pdf,
    };
    use ifpdf_view_drawing::LayerChoice;
    use ifpdf_view_shapes::model::pt;

    fn read(page: usize, ink: &str) -> Result<DieCut, DieError> {
        let painted = walked(page).map_err(|error| DieError::of_walk(error, page))?;
        die_cut(&painted, ink, true, &Cancel::new())
    }

    /// The walk of the sample's `page` under the file's own layers.
    fn walked(page: usize) -> Result<Painted, DrawError> {
        let document = Document::open(staggered_pdf()).expect("the sample opens");
        Painted::new(&document, page, &LayerChoice::Document, &Cancel::new())
    }

    /// Page 1's die outline's box, (12, 12, 72, 60.65) mm from the page's top left, in default
    /// user space: as the sample writes each number, six decimals, and the engine reads it, a
    /// 32-bit float.
    fn die_box() -> [f64; 4] {
        let (a, b) = (user(12.0, 60.65), user(72.0, 12.0));
        let read = |at: f64| f64::from(format!("{at:.6}").parse::<f32>().expect("a number"));
        [a.x, a.y, b.x, b.y].map(read)
    }

    fn near(bounds: Option<[f64; 4]>, expected: [f64; 4]) -> bool {
        bounds.is_some_and(|got| got.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-6))
    }

    /// page 1's die read for its box alone: no face, the box of its outline,
    /// the stroke's width not in it, y up.
    #[test]
    fn the_box_alone_builds_no_graph() {
        let painted = walked(1).expect("page 1");
        let cut = die_cut(&painted, "Die cut", false, &Cancel::new());
        let cut = cut.expect("page 1 reads");
        assert!(cut.faces.is_empty(), "{cut:?}");
        assert!(near(cut.bounds, die_box()), "{:?}", cut.bounds);
    }

    /// A place in mm from the page's top left, in default user space.
    fn user(x: f64, y: f64) -> Point {
        let pt = |mm: f64| mm * 72.0 / 25.4;
        Point {
            x: pt(x),
            y: pt(STAGGERED_PAGE[1] - y),
        }
    }

    /// Whether the cut holds `point`: a face's outline does and none of its holes.
    fn holds(cut: &DieCut, point: Point) -> bool {
        (cut.faces.iter()).any(|face| {
            point_in_ring(point, &face.outline.0)
                && !face.holes.iter().any(|hole| point_in_ring(point, &hole.0))
        })
    }

    /// Page 1's die less its window, by the sample's numbers in mm.
    fn expected(x: f64, y: f64) -> bool {
        let tops = [
            (STAGGERED_DIE[1][0], STAGGERED_DIE[0][1]),
            (STAGGERED_DIE[3][0], STAGGERED_DIE[2][1]),
            (STAGGERED_TRIM[2], STAGGERED_DIE[4][1]),
        ];
        let mut from = STAGGERED_TRIM[0];
        let mut die = false;
        for (until, top) in tops {
            let height = STAGGERED_TRIM[3] - STAGGERED_TRIM[1];
            die |= x >= from && x < until && y >= top && y < top + height;
            from = until;
        }
        let [l, t, r, b] = STAGGERED_WINDOW;
        die && !(x > l && x < r && y > t && y < b)
    }

    /// The 0.5 mm grid offset by 0.25 mm over the page, then 1000 seeded places.
    fn places() -> Vec<(f64, f64)> {
        let [width, height] = STAGGERED_PAGE;
        let mut out = Vec::new();
        let mut y = 0.25;
        while y < height {
            let mut x = 0.25;
            while x < width {
                out.push((x, y));
                x += 0.5;
            }
            y += 0.5;
        }
        let mut state: u64 = 0x5eed_0042;
        let mut next = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 11) as f64 / (1u64 << 53) as f64
        };
        for _ in 0..1000 {
            out.push((next() * width, next() * height));
        }
        out
    }

    fn compare(cut: &DieCut, page: usize) {
        for (x, y) in places() {
            assert_eq!(
                holds(cut, user(x, y)),
                expected(x, y),
                "page {page} at ({x}, {y}) mm"
            );
        }
    }

    fn area(ring: &Polygon) -> f64 {
        let count = ring.0.len();
        (0..count)
            .map(|i| {
                let (a, b) = (ring.0[i], ring.0[(i + 1) % count]);
                a.x * b.y - b.x * a.y
            })
            .sum::<f64>()
            .abs()
            / 2.0
    }

    #[test]
    fn one_closed_path_in_a_hidden_layer_cuts_with_its_window_out() {
        let cut = read(1, "Die cut").expect("page 1 reads");
        assert_eq!(cut.faces.len(), 1, "{cut:?}");
        assert_eq!(cut.faces[0].holes.len(), 1, "the window");
        assert!(near(cut.bounds, die_box()), "the box: {:?}", cut.bounds);
        compare(&cut, 1);
        let escaped = read(1, "Die#20cut").expect("the escaped name reads");
        assert_eq!(escaped, cut, "`#20` is a space's byte");
    }

    #[test]
    fn loose_doubled_pieces_with_a_dot_and_a_slit_cut_as_one_path() {
        let cut = read(2, "Die cut").expect("page 2 reads");
        compare(&cut, 2);
    }

    #[test]
    fn an_open_die_leaves_only_the_small_rings_beside_it() {
        let cut = read(3, "Die cut").expect("page 3 reads");
        let [l, t, r, b] = STAGGERED_TRIM;
        let (a, c) = (user(l, t), user(r, b));
        let frame = ((c.x - a.x) * (a.y - c.y)).abs();
        let outlines: f64 = cut.faces.iter().map(|f| area(&f.outline)).sum();
        assert!(!cut.faces.is_empty(), "the strip, the square, the window");
        assert!(outlines < frame / 10.0, "{outlines} of {frame}");
    }

    /// A closed rectangle of the ink, in points.
    fn rectangle(l: f64, b: f64, r: f64, t: f64) -> Path {
        let at = |x, y| Point { x, y };
        Path(vec![
            Segment::MoveTo(at(l, b)),
            Segment::LineTo(at(r, b)),
            Segment::LineTo(at(r, t)),
            Segment::LineTo(at(l, t)),
            Segment::Close,
        ])
    }

    #[test]
    fn a_sheet_around_two_cartons_is_not_cut_and_the_cartons_are_kept() {
        let (sheet, a, b, window) = (
            [0.0, 0.0, 400.0, 300.0],
            [20.0, 20.0, 180.0, 280.0],
            [220.0, 20.0, 380.0, 280.0],
            [280.0, 120.0, 320.0, 160.0],
        );
        let lines = [sheet, a, b, window].map(|[l, b, r, t]| rectangle(l, b, r, t));
        let graph = graph_of(&lines, &Cancel::new()).expect("the lines bound faces");
        let cut = DieCut {
            faces: drop_windows(faces_of(graph)),
            bounds: None,
        };
        let inside = |[l, b, r, t]: [f64; 4], x: f64, y: f64| x > l && x < r && y > b && y < t;
        for step in 0..80 {
            for row in 0..60 {
                let (x, y) = (2.5 + 5.0 * f64::from(step), 2.5 + 5.0 * f64::from(row));
                let carton = inside(a, x, y) || (inside(b, x, y) && !inside(window, x, y));
                assert_eq!(holds(&cut, Point { x, y }), carton, "at ({x}, {y})");
            }
        }
        let corners = [sheet[0], sheet[2]];
        assert!(
            (cut.faces.iter()).all(|face| face.outline.0.iter().all(|p| !corners.contains(&p.x))),
            "the sheet's ring is no outline: {cut:?}"
        );
    }

    /// a label whose window holds a ring is no sheet, with one window and with two.
    #[test]
    fn a_label_whose_window_holds_a_ring_is_cut_with_its_windows_out() {
        let (label, ring) = ([0.0, 0.0, 170.0, 113.0], [58.0, 48.0, 62.0, 52.0]);
        let windows = [[50.0, 40.0, 70.0, 60.0], [100.0, 40.0, 120.0, 60.0]];
        for count in [1, 2] {
            let windows = &windows[..count];
            let lines: Vec<Path> = [label, ring]
                .iter()
                .chain(windows)
                .map(|&[l, b, r, t]| rectangle(l, b, r, t))
                .collect();
            let graph = graph_of(&lines, &Cancel::new()).expect("the lines bound faces");
            let cut = DieCut {
                faces: drop_windows(faces_of(graph)),
                bounds: None,
            };
            assert_eq!(cut.faces.len(), 1, "{count}: {cut:?}");
            let outline = area(&cut.faces[0].outline);
            assert!((outline - 170.0 * 113.0).abs() < 1e-6, "{count}: {outline}");
            let at = |x, y| holds(&cut, Point { x, y });
            assert!(!at(60.0, 50.0), "{count}: the ring's middle");
            assert!(!at(54.0, 50.0), "{count}: between the ring and the window");
            assert!(at(45.0, 50.0), "{count}: beside the window");
            for &[l, b, r, t] in windows {
                let middle = [f64::midpoint(l, r), f64::midpoint(b, t)];
                assert!(!at(middle[0], middle[1]), "{count}: a window's middle");
            }
        }
    }

    /// A line and a triangle that pass each other nearer than the snap: their rings overlap, and
    /// the one face the graph has lies within them with no edge on the outside.
    #[test]
    fn a_face_no_edge_leads_out_of_is_not_cut() {
        let at = |x, y| Point { x: pt(x), y: pt(y) };
        let lines = [
            Path(vec![
                Segment::MoveTo(at(0.21, 0.08)),
                Segment::LineTo(at(0.35, 0.37)),
            ]),
            Path(vec![
                Segment::MoveTo(at(0.31, 0.21)),
                Segment::LineTo(at(0.47, 0.42)),
                Segment::LineTo(at(0.01, 0.0)),
                Segment::Close,
            ]),
        ];
        let graph = graph_of(&lines, &Cancel::new()).expect("the lines make a graph");
        assert_eq!(graph.faces.len(), 1, "{graph:?}");
        assert_eq!(faces_of(graph), []);
    }

    #[test]
    fn an_ink_not_painted_gives_no_face_and_a_set_cancel_stops() {
        let none = DieCut {
            faces: Vec::new(),
            bounds: None,
        };
        assert_eq!(read(1, "Yellow"), Ok(none));
        let painted = walked(1).expect("page 1");
        let cancel = Cancel::new();
        cancel.cancel();
        assert_eq!(
            die_cut(&painted, "Die cut", true, &cancel),
            Err(DieError::Canceled)
        );
        assert_eq!(read(4, "Die cut"), Err(DieError::Page(4)));
    }

    /// A stop ends the reading of 1,000 rings, one in another and of 400 points each: told once the
    /// graph is begun, the search does not go through every ring.
    #[test]
    fn a_stop_ends_the_reading_of_a_thousand_rings() {
        let ring = |index: u32| {
            let radius = 10.0 + f64::from(index);
            let turn = std::f64::consts::TAU / 400.0;
            let points: Vec<[f64; 2]> = (0..400)
                .map(|step| f64::from(step) * turn)
                .map(|angle| [radius * angle.cos(), radius * angle.sin()])
                .collect();
            path_of(&points, true)
        };
        let lines: Vec<Path> = (0..1000).map(ring).collect();
        let cancel = Cancel::new();
        let (began, begins) = std::sync::mpsc::channel();
        let read = std::thread::scope(|scope| {
            let reading = scope.spawn(|| {
                began.send(()).expect("the test waits");
                graph_of(&lines, &cancel).map(|graph| graph.faces.len())
            });
            begins.recv().expect("the reading begins");
            cancel.cancel();
            reading.join().expect("no panic")
        });
        assert_eq!(read, Err(DieError::Canceled));
    }
}
