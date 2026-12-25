//! The order of the plane graph, on a figure worked out by hand. Then broken and piled-up input:
//! the graph of lines and the panels found from rings, on
//! shapes drawn here in mm and converted to points. The staggered cut of Simulate Seamless Print
//! stands on the first; the second is public for the extensions.

use ifpdf_view_shapes::{
    Component, Edge, Face, Graph, Line, LineKind, POINTS_PER_MM, Panel, Path, Point, Polygon,
    Segment, ShapeError, Side, Structure,
};

fn p(x: f64, y: f64) -> Point {
    Point {
        x: x * POINTS_PER_MM,
        y: y * POINTS_PER_MM,
    }
}

fn line(kind: LineKind, path: Vec<Segment>) -> Line {
    Line {
        kind,
        path: Path(path),
        ink: None,
        layer: None,
    }
}

/// A polyline through points in mm.
fn poly(pts: &[(f64, f64)]) -> Vec<Segment> {
    let mut path = Vec::new();
    for (i, &(x, y)) in pts.iter().enumerate() {
        path.push(if i == 0 {
            Segment::MoveTo(p(x, y))
        } else {
            Segment::LineTo(p(x, y))
        });
    }
    path
}

fn ring(pts: &[(f64, f64)]) -> Polygon {
    Polygon(pts.iter().map(|&(x, y)| p(x, y)).collect())
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Polygon {
    ring(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
}

fn panel(outline: Polygon) -> Panel {
    Panel {
        outline,
        holes: Vec::new(),
        allow_bleed: None,
    }
}

/// The graph of one path.
fn graph(path: Vec<Segment>) -> Result<Graph, ShapeError> {
    Graph::new([(&Path(path), 0)])
}

/// The graph keeps the order it promises: points, edges, faces and components, the first point of
/// every ring and its direction, the sides, and the bits of lines that share an edge. The figure
/// is in points; what is expected follows from the promise by hand, not from a run.
#[test]
fn the_graph_keeps_its_order() {
    let at = |&(x, y): &(f64, f64)| Point { x, y };
    let path = |closed: bool, pts: &[(f64, f64)]| {
        let mut steps: Vec<Segment> = pts.iter().map(|q| Segment::LineTo(at(q))).collect();
        steps[0] = Segment::MoveTo(at(&pts[0]));
        if closed {
            steps.push(Segment::Close);
        }
        Path(steps)
    };
    let lines = [
        // The outer ring; a line that makes two faces of it; one over a part of the ring.
        (
            path(true, &[(0.0, 0.0), (40.0, 0.0), (40.0, 30.0), (0.0, 30.0)]),
            1,
        ),
        (path(false, &[(20.0, 30.0), (20.0, 0.0)]), 2),
        (path(false, &[(40.0, 0.0), (20.0, 0.0)]), 4),
        // A plain square in the right face, and a bridge from it to the ring.
        (
            path(
                true,
                &[(25.0, 5.0), (35.0, 5.0), (35.0, 15.0), (25.0, 15.0)],
            ),
            0,
        ),
        (path(false, &[(35.0, 10.0), (40.0, 10.0)]), 8),
        // A free end.
        (path(false, &[(0.0, 15.0), (10.0, 15.0)]), 16),
        // Two triangles in the left face; the second is open, its ends 0.11 pt apart.
        (path(true, &[(12.0, 20.0), (16.0, 20.0), (14.0, 25.0)]), 32),
        (
            path(
                false,
                &[(4.1, 20.05), (8.0, 20.0), (6.0, 25.0), (4.0, 20.0)],
            ),
            64,
        ),
    ];
    let graph = Graph::new(lines.iter().map(|(path, bits)| (path, *bits))).unwrap();

    let points = [
        // The outer ring, with the points other lines put on it.
        (0.0, 0.0),
        (20.0, 0.0),
        (40.0, 0.0),
        (40.0, 10.0),
        (40.0, 30.0),
        (20.0, 30.0),
        (0.0, 30.0),
        (0.0, 15.0),
        // The square, with the bridge's end.
        (25.0, 5.0),
        (35.0, 5.0),
        (35.0, 10.0),
        (35.0, 15.0),
        (25.0, 15.0),
        // The free end, then the triangles.
        (10.0, 15.0),
        (12.0, 20.0),
        (16.0, 20.0),
        (14.0, 25.0),
        (4.0, 20.0),
        (8.0, 20.0),
        (6.0, 25.0),
    ];
    assert_eq!(graph.points, points.iter().map(at).collect::<Vec<_>>());

    use Side::{Face as F, None as N, Outside as O};
    let edges = [
        (0, 1, 1, F(0), O),
        (1, 2, 5, F(1), O),
        (2, 3, 1, F(1), O),
        (3, 4, 1, F(1), O),
        (4, 5, 1, F(1), O),
        (5, 6, 1, F(0), O),
        (6, 7, 1, F(0), O),
        (0, 7, 1, O, F(0)),
        (1, 5, 2, F(0), F(1)),
        (8, 9, 0, F(2), F(1)),
        (9, 10, 0, F(2), F(1)),
        (10, 11, 0, F(2), F(1)),
        (11, 12, 0, F(2), F(1)),
        (8, 12, 0, F(1), F(2)),
        (3, 10, 8, N, N),
        (7, 13, 16, N, N),
        (14, 15, 32, F(3), F(0)),
        (15, 16, 32, F(3), F(0)),
        (14, 16, 32, F(0), F(3)),
        (17, 18, 64, F(4), F(0)),
        (18, 19, 64, F(4), F(0)),
        (17, 19, 64, F(0), F(4)),
    ]
    .map(|(a, b, bits, left, right)| Edge {
        a,
        b,
        bits,
        left,
        right,
    });
    assert_eq!(graph.edges, edges);

    let ring = |ids: &[usize]| Polygon(ids.iter().map(|&i| at(&points[i])).collect());
    let faces = [
        (ring(&[0, 1, 5, 6, 7]), vec![2, 3]),
        (ring(&[1, 2, 3, 4, 5]), vec![1]),
        (ring(&[8, 9, 10, 11, 12]), vec![]),
        (ring(&[14, 15, 16]), vec![]),
        (ring(&[17, 18, 19]), vec![]),
    ]
    .map(|(ring, components)| Face { ring, components });
    assert_eq!(graph.faces, faces);

    let components = [
        (ring(&[1, 0, 7, 6, 5, 4, 3, 2]), None),
        (ring(&[9, 8, 12, 11, 10]), Some(1)),
        (ring(&[15, 14, 16]), Some(0)),
        (ring(&[18, 17, 19]), Some(0)),
    ]
    .map(|(ring, around)| Component { ring, around });
    assert_eq!(graph.components, components);
}

/// broken input gives an error or an answer, never a panic or unbounded work.
#[test]
fn t7_broken_input() {
    for bad in [f64::NAN, f64::INFINITY, 1.0e300] {
        let l = vec![
            Segment::MoveTo(p(0.0, 0.0)),
            Segment::LineTo(Point { x: bad, y: 0.0 }),
        ];
        assert_eq!(graph(l), Err(ShapeError::Coordinate));
        let r = Polygon(vec![p(0.0, 0.0), p(10.0, 0.0), Point { x: 5.0, y: bad }]);
        assert_eq!(
            Panel::from_rings(vec![r.clone()]),
            Err(ShapeError::Coordinate)
        );
        assert_eq!(
            Structure::with_panels(vec![panel(r)], vec![]),
            Err(ShapeError::Coordinate)
        );
    }

    let mut steps = vec![Segment::MoveTo(Point { x: 0.0, y: 0.0 })];
    for i in 1..=1_000_001u32 {
        steps.push(Segment::LineTo(Point {
            x: f64::from(i % 1000),
            y: f64::from(i / 1000),
        }));
    }
    assert!(matches!(graph(steps), Err(ShapeError::TooLarge { .. })));

    let mut curves = Vec::new();
    for _ in 0..100 {
        curves.push(Segment::MoveTo(Point { x: 0.0, y: 0.0 }));
        curves.push(Segment::CurveTo(
            Point { x: 0.0, y: 9.0e6 },
            Point { x: 9.0e6, y: 9.0e6 },
            Point { x: 9.0e6, y: 0.0 },
        ));
    }
    let bomb = line(LineKind::Cutting, curves.clone());
    assert!(matches!(
        Structure::with_panels(vec![], vec![bomb]),
        Err(ShapeError::TooLarge { .. })
    ));
    assert!(matches!(graph(curves), Err(ShapeError::TooLarge { .. })));

    let empty = Graph::new([]).unwrap();
    assert!(empty.points.is_empty() && empty.faces.is_empty());

    let bow = ring(&[(0.0, 0.0), (10.0, 10.0), (10.0, 0.0), (0.0, 10.0)]);
    let two = ring(&[(0.0, 0.0), (10.0, 0.0)]);
    let _ = Panel::from_rings(vec![bow.clone(), two.clone()]).unwrap();
    let _ = Structure::with_panels(vec![panel(bow), panel(two)], vec![]).unwrap();
    let mut drawn = poly(&[(0.0, 0.0), (10.0, 10.0), (10.0, 0.0), (0.0, 10.0)]);
    drawn.push(Segment::Close);
    let _ = graph(drawn).unwrap();
}





#[test]
fn t8_piled_up_input() {
    let mut stack = Vec::new();
    for i in 0..6000 {
        let d = f64::from(i) * 0.1;
        stack.push(Segment::MoveTo(p(d, -d)));
        stack.push(Segment::LineTo(p(d + 1000.0, -d + 1000.0)));
    }
    assert!(matches!(graph(stack), Err(ShapeError::TooLarge { .. })));

    let nested: Vec<Polygon> = (0..4000)
        .map(|i| {
            let r = 1.0 + f64::from(i) * 0.2;
            rect(-r, -r, r, r)
        })
        .collect();
    assert!(matches!(
        Panel::from_rings(nested),
        Err(ShapeError::TooLarge { .. })
    ));
}
