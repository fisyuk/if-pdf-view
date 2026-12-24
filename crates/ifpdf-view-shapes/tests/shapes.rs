//! Broken and piled-up input: the panels found from lines and
//! from rings, on shapes drawn here in mm and converted to points. The staggered cut of Simulate
//! Seamless Print stands on the first; the second is public for the extensions.

use ifpdf_view_shapes::{
    Line, LineKind, POINTS_PER_MM, Panel, Path, Point, Polygon, Segment, Structure, StructureError,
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
fn poly(kind: LineKind, pts: &[(f64, f64)]) -> Line {
    let mut path = Vec::new();
    for (i, &(x, y)) in pts.iter().enumerate() {
        path.push(if i == 0 {
            Segment::MoveTo(p(x, y))
        } else {
            Segment::LineTo(p(x, y))
        });
    }
    line(kind, path)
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

/// broken input gives an error or a structure, never a panic or unbounded work.
#[test]
fn t7_broken_input() {
    for bad in [f64::NAN, f64::INFINITY, 1.0e300] {
        let l = line(
            LineKind::Cutting,
            vec![
                Segment::MoveTo(p(0.0, 0.0)),
                Segment::LineTo(Point { x: bad, y: 0.0 }),
            ],
        );
        assert_eq!(
            Structure::from_lines(vec![l]),
            Err(StructureError::Coordinate)
        );
        let r = Polygon(vec![p(0.0, 0.0), p(10.0, 0.0), Point { x: 5.0, y: bad }]);
        assert_eq!(
            Panel::from_rings(vec![r.clone()]),
            Err(StructureError::Coordinate)
        );
        assert_eq!(
            Structure::with_panels(vec![panel(r)], vec![]),
            Err(StructureError::Coordinate)
        );
    }

    let mut steps = vec![Segment::MoveTo(Point { x: 0.0, y: 0.0 })];
    for i in 1..=1_000_001u32 {
        steps.push(Segment::LineTo(Point {
            x: f64::from(i % 1000),
            y: f64::from(i / 1000),
        }));
    }
    let many = line(LineKind::Cutting, steps);
    assert!(matches!(
        Structure::from_lines(vec![many]),
        Err(StructureError::TooLarge { .. })
    ));

    let mut curves = Vec::new();
    for _ in 0..100 {
        curves.push(Segment::MoveTo(Point { x: 0.0, y: 0.0 }));
        curves.push(Segment::CurveTo(
            Point { x: 0.0, y: 9.0e6 },
            Point { x: 9.0e6, y: 9.0e6 },
            Point { x: 9.0e6, y: 0.0 },
        ));
    }
    let bomb = line(LineKind::Cutting, curves);
    assert!(matches!(
        Structure::with_panels(vec![], vec![bomb.clone()]),
        Err(StructureError::TooLarge { .. })
    ));
    assert!(matches!(
        Structure::from_lines(vec![bomb]),
        Err(StructureError::TooLarge { .. })
    ));

    let empty = Structure::from_lines(vec![]).unwrap();
    assert!(empty.panels.is_empty());

    let bow = ring(&[(0.0, 0.0), (10.0, 10.0), (10.0, 0.0), (0.0, 10.0)]);
    let two = ring(&[(0.0, 0.0), (10.0, 0.0)]);
    let _ = Panel::from_rings(vec![bow.clone(), two.clone()]).unwrap();
    let _ = Structure::with_panels(vec![panel(bow), panel(two)], vec![]).unwrap();
    let mut drawn = poly(
        LineKind::Cutting,
        &[(0.0, 0.0), (10.0, 10.0), (10.0, 0.0), (0.0, 10.0)],
    );
    drawn.path.0.push(Segment::Close);
    let _ = Structure::from_lines(vec![drawn]).unwrap();
}





#[test]
fn t8_piled_up_input() {
    let mut stack = Vec::new();
    for i in 0..6000 {
        let d = f64::from(i) * 0.1;
        stack.push(Segment::MoveTo(p(d, -d)));
        stack.push(Segment::LineTo(p(d + 1000.0, -d + 1000.0)));
    }
    assert!(matches!(
        Structure::from_lines(vec![line(LineKind::Cutting, stack)]),
        Err(StructureError::TooLarge { .. })
    ));

    let nested: Vec<Polygon> = (0..4000)
        .map(|i| {
            let r = 1.0 + f64::from(i) * 0.2;
            rect(-r, -r, r, r)
        })
        .collect();
    assert!(matches!(
        Panel::from_rings(nested),
        Err(StructureError::TooLarge { .. })
    ));
}
