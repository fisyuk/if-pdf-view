//! The DXF reader on texts written here: drawing units in mm unless a test says another, compared
//! in points.

use std::alloc::{GlobalAlloc, Layout, System};
use std::fmt::Display;
use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use ifpdf_view_dxf::{
    DxfDrawing, DxfError, DxfLayer, DxfNote, DxfUnit, LineGroup, name_of, read_dxf,
};
use ifpdf_view_shapes::{POINTS_PER_MM, Path, Point, Segment};

/// The system's allocator, keeping the largest block asked for (no allocation sized by a count the
/// file declares).
struct Watch;

static LARGEST: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every call goes to the system allocator unchanged.
unsafe impl GlobalAlloc for Watch {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LARGEST.fetch_max(layout.size(), Ordering::Relaxed);
        // SAFETY: the caller's contract, passed on.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the caller's contract, passed on.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        LARGEST.fetch_max(new_size, Ordering::Relaxed);
        // SAFETY: the caller's contract, passed on.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Watch = Watch;

/// Group code and value pairs as a DXF writes them.
fn pairs(list: &[(i32, &dyn Display)]) -> String {
    list.iter().map(|(c, v)| format!("{c}\n{v}\n")).collect()
}

/// A whole file: the header's pairs, a TABLES section when given, blocks and entities.
fn file(header: &str, tables: Option<&str>, blocks: &str, entities: &str) -> Vec<u8> {
    let mut s = String::new();
    s += &format!("0\nSECTION\n2\nHEADER\n{header}0\nENDSEC\n");
    if let Some(t) = tables {
        s += &format!("0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n{t}0\nENDTAB\n0\nENDSEC\n");
    }
    s += &format!("0\nSECTION\n2\nBLOCKS\n{blocks}0\nENDSEC\n");
    s += &format!("0\nSECTION\n2\nENTITIES\n{entities}0\nENDSEC\n0\nEOF\n");
    s.into_bytes()
}

/// A file with these bytes at every `#` of its text.
fn with_bytes(file: Vec<u8>, bytes: &[u8]) -> Vec<u8> {
    let parts: Vec<&[u8]> = file.split(|&b| b == b'#').collect();
    parts.join(bytes)
}

fn code_page(name: &str) -> String {
    pairs(&[(9, &"$DWGCODEPAGE"), (3, &name)])
}

fn mm_header() -> String {
    pairs(&[(9, &"$INSUNITS"), (70, &4)])
}

fn line_e(layer: &str, a: (f64, f64), b: (f64, f64)) -> String {
    pairs(&[
        (0, &"LINE"),
        (8, &layer),
        (10, &a.0),
        (20, &a.1),
        (11, &b.0),
        (21, &b.1),
    ])
}

fn layer_e(name: &str, color: i32, flags: i32) -> String {
    pairs(&[
        (0, &"LAYER"),
        (2, &name),
        (70, &flags),
        (62, &color),
        (6, &"CONTINUOUS"),
    ])
}

fn mm(x: f64, y: f64) -> Point {
    Point {
        x: x * POINTS_PER_MM,
        y: y * POINTS_PER_MM,
    }
}

fn dist(a: Point, b: Point) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

/// A path of a drawing with its layer.
#[derive(Clone, Debug, PartialEq)]
struct Line {
    path: Path,
    layer: String,
}

fn lines(d: &DxfDrawing, unit: DxfUnit, scale: f64) -> Vec<Line> {
    let paths = d.paths(unit, scale).unwrap();
    let groups = d.line_groups();
    assert_eq!(paths.len(), groups.len());
    (paths.into_iter().zip(groups))
        .map(|(path, group)| Line {
            path,
            layer: d.groups[group].layer.clone(),
        })
        .collect()
}

fn mm_lines(d: &DxfDrawing) -> Vec<Line> {
    lines(d, DxfUnit::Millimeters, 1.0)
}

fn cubic(p0: Point, p1: Point, p2: Point, p3: Point, t: f64) -> Point {
    let s = 1.0 - t;
    let (a, b, c, d) = (s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t);
    Point {
        x: a * p0.x + b * p1.x + c * p2.x + d * p3.x,
        y: a * p0.y + b * p1.y + c * p2.y + d * p3.y,
    }
}

/// Points along the line: every end, and 400 points of every cubic.
fn trace(line: &Line) -> Vec<Point> {
    let mut out = Vec::new();
    let mut at = Point { x: 0.0, y: 0.0 };
    let mut start = at;
    for s in &line.path.0 {
        match *s {
            Segment::MoveTo(p) => {
                at = p;
                start = p;
                out.push(p);
            }
            Segment::LineTo(p) => {
                for i in 1..=400 {
                    let t = f64::from(i) / 400.0;
                    out.push(Point {
                        x: at.x + (p.x - at.x) * t,
                        y: at.y + (p.y - at.y) * t,
                    });
                }
                at = p;
            }
            Segment::CurveTo(a, b, c) => {
                for i in 1..=400 {
                    out.push(cubic(at, a, b, c, f64::from(i) / 400.0));
                }
                at = c;
            }
            Segment::Close => at = start,
        }
    }
    out
}

fn first(line: &Line) -> Point {
    match line.path.0.first() {
        Some(Segment::MoveTo(p)) => *p,
        other => panic!("{other:?}"),
    }
}

fn last(line: &Line) -> Point {
    let mut at = first(line);
    for s in &line.path.0 {
        match *s {
            Segment::MoveTo(p) | Segment::LineTo(p) | Segment::CurveTo(_, _, p) => at = p,
            Segment::Close => at = first(line),
        }
    }
    at
}

/// The distance from `q` to the nearest traced point of the line.
fn near(line: &Line, q: Point) -> f64 {
    trace(line)
        .into_iter()
        .map(|p| dist(p, q))
        .fold(f64::INFINITY, f64::min)
}

fn by_layer<'a>(lines: &'a [Line], layer: &str) -> Vec<&'a Line> {
    lines.iter().filter(|l| l.layer == layer).collect()
}

const TOL: f64 = 0.001 * POINTS_PER_MM;

/// the unit from `$INSUNITS` alone, the version, the unit and scale applied once.
#[test]
fn d1_units() {
    let one_line = line_e("0", (0.0, 0.0), (10.0, 0.0));
    let unit_of = |header: String| read_dxf(&file(&header, None, "", &one_line)).unwrap().unit;
    let ins = |code: i32| pairs(&[(9, &"$INSUNITS"), (70, &code)]);
    assert_eq!(unit_of(ins(4)), Some(DxfUnit::Millimeters));
    assert_eq!(unit_of(ins(1)), Some(DxfUnit::Inches));
    assert_eq!(unit_of(ins(21)), Some(DxfUnit::SurveyFeet));
    assert_eq!(unit_of(ins(0)), None);
    assert_eq!(unit_of(ins(25)), None);
    assert_eq!(unit_of(String::new()), None);
    let measurement = pairs(&[(9, &"$MEASUREMENT"), (70, &0)]);
    assert_eq!(unit_of(measurement.clone()), None);

    let header = pairs(&[(9, &"$ACADVER"), (1, &"AC1015")]) + &measurement;
    let d = read_dxf(&file(&header, None, "", &one_line)).unwrap();
    assert_eq!(d.version.as_deref(), Some("AC1015"));
    assert_eq!(d.unit, None);
    let inches = lines(&d, DxfUnit::Inches, 0.5);
    let l = &inches[0];
    assert!((dist(first(l), last(l)) - 127.0 * POINTS_PER_MM).abs() < 1e-9);
    let d = read_dxf(&file(
        &ins(21),
        None,
        "",
        &line_e("0", (0.0, 0.0), (3937.0, 0.0)),
    ))
    .unwrap();
    assert_eq!(d.unit, Some(DxfUnit::SurveyFeet));
    let l = &lines(&d, DxfUnit::SurveyFeet, 1.0)[0];
    assert!((dist(first(l), last(l)) - 1_200_000.0 * POINTS_PER_MM).abs() < 1e-6);
}


fn d2_text() -> Vec<u8> {
    let mut e = String::new();
    e += &line_e("LINE", (0.0, 0.0), (10.0, 0.0));
    e += &pairs(&[
        (0, &"ARC"),
        (8, &"ARC"),
        (10, &100.0),
        (20, &0.0),
        (40, &10.0),
        (50, &350.0),
        (51, &10.0),
    ]);
    e += &pairs(&[
        (0, &"CIRCLE"),
        (8, &"CIRCLE"),
        (10, &0.0),
        (20, &3000.0),
        (40, &1000.0),
    ]);
    e += &pairs(&[
        (0, &"LWPOLYLINE"),
        (8, &"LW"),
        (90, &4),
        (70, &1),
        (10, &0.0),
        (20, &100.0),
        (42, &1.0),
        (10, &20.0),
        (20, &100.0),
        (10, &20.0),
        (20, &120.0),
        (42, &-0.5),
        (10, &0.0),
        (20, &120.0),
    ]);
    let vertex = |x: f64, y: f64, bulge: f64, flags: i32| {
        pairs(&[
            (0, &"VERTEX"),
            (8, &"0"),
            (10, &x),
            (20, &y),
            (42, &bulge),
            (70, &flags),
        ])
    };
    e += &pairs(&[(0, &"POLYLINE"), (8, &"PL"), (66, &1), (70, &0)]);
    e += &vertex(200.0, 0.0, 1.0, 0);
    e += &vertex(220.0, 0.0, 0.0, 0);
    e += &pairs(&[(0, &"SEQEND")]);
    e += &pairs(&[(0, &"POLYLINE"), (8, &"FIT"), (66, &1), (70, &4)]);
    e += &vertex(300.0, 0.0, 0.0, 8);
    e += &vertex(300.0, 50.0, 0.0, 16);
    e += &vertex(310.0, 0.0, 0.0, 8);
    e += &pairs(&[(0, &"SEQEND")]);
    let ellipse = |layer: &str, cx: f64, z: f64| {
        pairs(&[
            (0, &"ELLIPSE"),
            (8, &layer),
            (10, &cx),
            (20, &0.0),
            (11, &20.0),
            (21, &0.0),
            (210, &0.0),
            (220, &0.0),
            (230, &z),
            (40, &0.5),
            (41, &(3.0 * std::f64::consts::FRAC_PI_2)),
            (42, &std::f64::consts::FRAC_PI_2),
        ])
    };
    e += &ellipse("ELL", 400.0, 1.0);
    e += &ellipse("ELLZ", 500.0, -1.0);
    e += &pairs(&[
        (0, &"ARC"),
        (8, &"ARCZ"),
        (10, &600.0),
        (20, &0.0),
        (40, &10.0),
        (50, &0.0),
        (51, &90.0),
        (210, &0.0),
        (220, &0.0),
        (230, &-1.0),
    ]);
    e += &pairs(&[
        (0, &"CIRCLE"),
        (8, &"SIDE"),
        (10, &0.0),
        (20, &0.0),
        (40, &5.0),
        (210, &1.0),
        (220, &0.0),
        (230, &0.0),
    ]);
    e += &line_e("ZERO", (7.0, 7.0), (7.0, 7.0));
    file(&mm_header(), None, "", &e)
}

/// each entity's ends and middle where the reference puts them.
#[test]
fn d2_entities() {
    let d = read_dxf(&d2_text()).unwrap();
    assert!(d.notes.contains(&DxfNote::OffPlane(1)), "{:?}", d.notes);
    assert!(d.notes.contains(&DxfNote::ZeroLength(1)), "{:?}", d.notes);
    let lines = mm_lines(&d);
    let one = |layer: &str| {
        let v = by_layer(&lines, layer);
        assert_eq!(v.len(), 1, "{layer}");
        v[0].clone()
    };
    let at = |l: &Line, x: f64, y: f64| near(l, mm(x, y)) <= TOL;

    let l = one("LINE");
    assert!(dist(first(&l), mm(0.0, 0.0)) <= TOL && dist(last(&l), mm(10.0, 0.0)) <= TOL);

    let a = one("ARC");
    let (s, c) = 350f64.to_radians().sin_cos();
    assert!(dist(first(&a), mm(100.0 + 10.0 * c, 10.0 * s)) <= TOL);
    assert!(dist(last(&a), mm(100.0 + 10.0 * c, -10.0 * s)) <= TOL);
    assert!(
        at(&a, 110.0, 0.0),
        "the arc runs counterclockwise across 0°"
    );
    assert!(!at(&a, 90.0, 0.0));

    let circle = one("CIRCLE");
    for p in trace(&circle) {
        assert!((dist(p, mm(0.0, 3000.0)) - 1000.0 * POINTS_PER_MM).abs() <= TOL);
    }

    let lw = one("LW");
    assert!(
        at(&lw, 10.0, 90.0),
        "bulge 1: counterclockwise, below the chord"
    );
    assert!(
        at(&lw, 10.0, 115.0),
        "bulge -0.5: clockwise, a sagitta of 5"
    );
    assert!(at(&lw, 0.0, 110.0), "the closing step");
    assert_eq!(lw.path.0.last(), Some(&Segment::Close));

    let pl = one("PL");
    assert!(at(&pl, 210.0, -10.0));
    assert!(dist(last(&pl), mm(220.0, 0.0)) <= TOL);

    for l in &lines {
        assert!(near(l, mm(300.0, 50.0)) > 1.0, "a frame point on a path");
    }
    let fit = one("FIT");
    assert!(dist(first(&fit), mm(300.0, 0.0)) <= TOL && dist(last(&fit), mm(310.0, 0.0)) <= TOL);

    let e = one("ELL");
    assert!(dist(first(&e), mm(400.0, -10.0)) <= TOL);
    assert!(dist(last(&e), mm(400.0, 10.0)) <= TOL);
    assert!(at(&e, 420.0, 0.0));
    let ez = one("ELLZ");
    assert!(dist(first(&ez), mm(500.0, 10.0)) <= TOL);
    assert!(dist(last(&ez), mm(500.0, -10.0)) <= TOL);
    assert!(at(&ez, 520.0, 0.0));

    let az = one("ARCZ");
    assert!(dist(first(&az), mm(-610.0, 0.0)) <= TOL);
    assert!(dist(last(&az), mm(-600.0, 10.0)) <= TOL);
    let h = 10.0 * std::f64::consts::FRAC_1_SQRT_2;
    assert!(at(&az, -600.0 - h, h));

    assert!(by_layer(&lines, "SIDE").is_empty() && by_layer(&lines, "ZERO").is_empty());
}

/// A nearly straight bulged step is a line within range, however far its circle's center; a whole
/// ellipse whose 2π is written rounded upward is drawn whole.
#[test]
#[allow(clippy::approx_constant)] // 2π rounded upward as a writer prints it: the case itself.
fn d2_near_straight_steps_and_rounded_turns() {
    let step = |layer: &str, y: f64, len: f64, bulge: f64| {
        pairs(&[
            (0, &"LWPOLYLINE"),
            (8, &layer),
            (90, &2),
            (70, &0),
            (10, &0.0),
            (20, &y),
            (42, &bulge),
            (10, &len),
            (20, &y),
        ])
    };
    let whole = |layer: &str, cx: f64, end: f64| {
        pairs(&[
            (0, &"ELLIPSE"),
            (8, &layer),
            (10, &cx),
            (20, &300.0),
            (11, &50.0),
            (21, &0.0),
            (210, &0.0),
            (220, &0.0),
            (230, &1.0),
            (40, &0.5),
            (41, &0.0),
            (42, &end),
        ])
    };
    let e = step("B9", 0.0, 10.0, 1.0e-310)
        + &step("B4", 100.0, 1000.0, 1.0e-4)
        + &whole("E15", 0.0, 6.28318530717959)
        + &whole("E5", 200.0, 6.2832);
    let d = read_dxf(&file(&mm_header(), None, "", &e)).unwrap();
    let lines = mm_lines(&d);
    let one = |layer: &str| {
        let v = by_layer(&lines, layer);
        assert_eq!(v.len(), 1, "{layer}");
        v[0].clone()
    };
    let b9 = one("B9");
    assert!(dist(first(&b9), mm(0.0, 0.0)) <= TOL && dist(last(&b9), mm(10.0, 0.0)) <= TOL);
    let b4 = one("B4");
    assert!(dist(first(&b4), mm(0.0, 100.0)) <= TOL);
    assert!(dist(last(&b4), mm(1000.0, 100.0)) <= TOL);
    // A bulge is twice the sagitta over the chord; counterclockwise, the arc runs below.
    assert!(near(&b4, mm(500.0, 100.0 - 1.0e-4 * 1000.0 / 2.0)) <= TOL);
    for (layer, cx) in [("E15", 0.0), ("E5", 200.0)] {
        let e = one(layer);
        for (x, y) in [
            (cx + 50.0, 300.0),
            (cx, 325.0),
            (cx - 50.0, 300.0),
            (cx, 275.0),
        ] {
            assert!(near(&e, mm(x, y)) <= TOL, "{layer} at ({x}, {y})");
        }
    }
}

/// Entities of paper space (group code 67 = 1) are skipped and counted, never part of the drawing: a
/// border and a title block on a layer of the drawing add nothing to it; 67 = 0 is model space.
#[test]
fn d2_paper_space() {
    let edge = |layer: &str, space: i32, a: (f64, f64), b: (f64, f64)| {
        pairs(&[(0, &"LINE"), (8, &layer), (67, &space)])
            + &pairs(&[(10, &a.0), (20, &a.1), (11, &b.0), (21, &b.1)])
    };
    // The drawing: a 100 × 50 mm rectangle, one line across it at x = 50.
    let edges = edge("EDGE", 0, (0.0, 0.0), (100.0, 0.0))
        + &line_e("EDGE", (100.0, 0.0), (100.0, 50.0))
        + &line_e("EDGE", (100.0, 50.0), (0.0, 50.0))
        + &line_e("EDGE", (0.0, 50.0), (0.0, 0.0));
    let middle = line_e("MIDDLE", (50.0, 0.0), (50.0, 50.0));
    // Paper space: a border around it all, a 2D POLYLINE across the drawing at x = 25 (its vertices
    // taken with it), and an insert of a title block whose line crosses it at x = 75.
    let border = pairs(&[
        (0, &"LWPOLYLINE"),
        (8, &"EDGE"),
        (67, &1),
        (90, &4),
        (70, &1),
        (10, &-100.0),
        (20, &-100.0),
        (10, &400.0),
        (20, &-100.0),
        (10, &400.0),
        (20, &300.0),
        (10, &-100.0),
        (20, &300.0),
    ]);
    let across = pairs(&[(0, &"POLYLINE"), (8, &"EDGE"), (67, &1), (66, &1), (70, &0)])
        + &pairs(&[(0, &"VERTEX"), (8, &"EDGE"), (10, &25.0), (20, &-10.0)])
        + &pairs(&[(0, &"VERTEX"), (8, &"EDGE"), (10, &25.0), (20, &60.0)])
        + &pairs(&[(0, &"SEQEND"), (8, &"EDGE")]);
    let title = pairs(&[(0, &"BLOCK"), (8, &"0"), (2, &"TITLE"), (70, &0)])
        + &pairs(&[(10, &0.0), (20, &0.0)])
        + &edge("EDGE", 0, (75.0, -10.0), (75.0, 60.0))
        + &pairs(&[(0, &"ENDBLK")]);
    let stamp = pairs(&[(0, &"INSERT"), (8, &"EDGE"), (67, &1), (2, &"TITLE")]);
    let without = read_dxf(&file(
        &mm_header(),
        None,
        &title,
        &(edges.clone() + &middle),
    ))
    .unwrap();
    let with = read_dxf(&file(
        &mm_header(),
        None,
        &title,
        &(edges + &border + &across + &middle + &stamp),
    ))
    .unwrap();
    assert_eq!(with.notes, vec![DxfNote::PaperSpace(3)]);
    assert!(without.notes.is_empty(), "{:?}", without.notes);
    assert_eq!(with.groups, without.groups);
    assert_eq!(with.layers, without.layers);
    assert_eq!(mm_lines(&with), mm_lines(&without));
}

fn spline_e(layer: &str, degree: i32, knots: &[f64], ctrl: &[(f64, f64)], w: &[f64]) -> String {
    let mut s = pairs(&[(0, &"SPLINE"), (8, &layer), (70, &8), (71, &degree)]);
    for k in knots {
        s += &pairs(&[(40, k)]);
    }
    for w in w {
        s += &pairs(&[(41, w)]);
    }
    for (x, y) in ctrl {
        s += &pairs(&[(10, x), (20, y)]);
    }
    s
}

/// a rational spline on its circle; splines that do not hold together are skipped.
#[test]
fn d3_splines() {
    let h = std::f64::consts::FRAC_1_SQRT_2;
    let quarter = [(100.0, 0.0), (100.0, 100.0), (0.0, 100.0)];
    let mut e = spline_e(
        "Q",
        2,
        &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        &quarter,
        &[1.0, h, 1.0],
    );
    e += &pairs(&[
        (0, &"SPLINE"),
        (8, &"FIT"),
        (71, &3),
        (11, &0.0),
        (21, &0.0),
        (11, &5.0),
        (21, &5.0),
    ]);
    e += &spline_e("K", 2, &[0.0, 0.0, 0.0, 1.0, 1.0], &quarter, &[]);
    e += &spline_e(
        "W",
        2,
        &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        &quarter,
        &[1.0, 1.0],
    );
    e += &spline_e("D", 3, &[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0], &quarter, &[]);
    let d = read_dxf(&file(&mm_header(), None, "", &e)).unwrap();
    assert!(
        d.notes.contains(&DxfNote::FitPointsOnly(1)),
        "{:?}",
        d.notes
    );
    assert!(d.notes.contains(&DxfNote::BadSpline(3)), "{:?}", d.notes);
    let lines = mm_lines(&d);
    assert_eq!(lines.len(), 1);
    let q = &lines[0];
    assert!(dist(first(q), mm(100.0, 0.0)) < 1e-9);
    assert!(dist(last(q), mm(0.0, 100.0)) < 1e-9);
    let r = 100.0 * POINTS_PER_MM;
    for p in trace(q) {
        assert!((dist(p, mm(0.0, 0.0)) - r).abs() <= 0.01 * POINTS_PER_MM);
    }
}

/// blocks inserted, scaled, turned, in an array, nested; colors by block; cycles, missing
/// blocks and a flag the reference ignores.
#[test]
fn d4_blocks() {
    let block = |name: &str, flags: i32, base: (f64, f64), body: &str| {
        pairs(&[
            (0, &"BLOCK"),
            (8, &"0"),
            (2, &name),
            (70, &flags),
            (10, &base.0),
            (20, &base.1),
        ]) + body
            + &pairs(&[(0, &"ENDBLK")])
    };
    let insert = |name: &str, layer: &str, color: i32, extra: &[(i32, &dyn Display)]| {
        let mut s = pairs(&[(0, &"INSERT"), (8, &layer), (62, &color), (2, &name)]);
        s += &pairs(extra);
        s
    };
    let b_body = pairs(&[
        (0, &"LINE"),
        (8, &"0"),
        (62, &0),
        (10, &5.0),
        (20, &5.0),
        (11, &15.0),
        (21, &5.0),
        (0, &"ARC"),
        (8, &"0"),
        (62, &0),
        (10, &5.0),
        (20, &5.0),
        (40, &10.0),
        (50, &0.0),
        (51, &90.0),
    ]);
    let mut blocks = block("B", 0, (5.0, 5.0), &b_body);
    blocks += &block("C", 0, (0.0, 0.0), &insert("B", "0", 0, &[(41, &1.0)]));
    blocks += &block(
        "R",
        64,
        (0.0, 0.0),
        &pairs(&[
            (0, &"LINE"),
            (8, &"0"),
            (62, &1),
            (10, &0.0),
            (20, &0.0),
            (11, &1.0),
            (21, &0.0),
        ]),
    );
    blocks += &block(
        "S",
        0,
        (0.0, 0.0),
        &(line_e("SELF", (0.0, 500.0), (1.0, 500.0)) + &insert("S", "0", 1, &[])),
    );
    let mut e = insert(
        "B",
        "Part",
        3,
        &[
            (10, &100.0),
            (20, &100.0),
            (41, &2.0),
            (42, &-1.0),
            (50, &90.0),
            (70, &2),
            (44, &30.0),
        ],
    );
    e += &insert("C", "0", 5, &[(10, &-100.0), (20, &-100.0)]);
    e += &insert("R", "0", 1, &[(10, &300.0), (20, &300.0)]);
    e += &insert("S", "0", 1, &[]);
    e += &insert("NOPE", "0", 1, &[]);
    let d = read_dxf(&file(&mm_header(), None, &blocks, &e)).unwrap();
    assert!(
        d.notes.contains(&DxfNote::BlockCycle("S".into())),
        "{:?}",
        d.notes
    );
    assert!(d.notes.contains(&DxfNote::MissingBlock("NOPE".into())));
    let g3 = d
        .groups
        .iter()
        .position(|g| (g.layer.as_str(), g.color) == ("0", Some(3)))
        .expect("the group by block");
    assert_eq!(d.groups[g3].line_type, "CONTINUOUS");
    assert_eq!(d.groups[g3].count, 4);
    let lines = mm_lines(&d);
    let at = |x: f64, y: f64| lines.iter().any(|l| near(l, mm(x, y)) <= TOL);
    let h = 10.0 * std::f64::consts::FRAC_1_SQRT_2;
    for col in [0.0, 30.0] {
        assert!(
            at(100.0, 100.0 + col) && at(100.0, 120.0 + col),
            "the line, column {col}"
        );
        assert!(at(110.0, 100.0 + col), "the arc's end, column {col}");
        assert!(
            at(100.0 + h, 100.0 + 2.0 * h + col),
            "the arc's middle, column {col}"
        );
    }
    assert!(
        at(-100.0, -100.0) && at(-90.0, -100.0),
        "an insert of an insert"
    );
    assert!(
        d.groups
            .iter()
            .any(|g| g.layer == "0" && g.color == Some(5))
    );
    assert!(at(300.0, 300.0) && at(301.0, 300.0), "flag 64 read");
    assert!(at(0.0, 500.0), "the cycle's block read once");
}

/// groups by layer, color and line type; the layers, off by a negative color or frozen.
#[test]
fn d5_groups_and_layers() {
    let mut t = String::new();
    for (name, color, flags) in [
        ("Walls", 1, 0),
        ("doors", 2, 0),
        ("Pipes", 3, 0),
        ("Hidden_Pipes", 4, 0),
        ("Notes", 7, 0),
        ("Hidden", -5, 0),
        ("Frozen", 6, 1),
    ] {
        t += &layer_e(name, color, flags);
    }
    let colored = |layer: &str, color: i32, x: f64| {
        pairs(&[
            (0, &"LINE"),
            (8, &layer),
            (62, &color),
            (10, &x),
            (20, &0.0),
            (11, &x),
            (21, &10.0),
        ])
    };
    let mut e = line_e("Walls", (0.0, 0.0), (10.0, 0.0));
    e += &colored("doors", 256, 1.0);
    e += &colored("Pipes", 5, 2.0);
    e += &line_e("Hidden_Pipes", (0.0, 1.0), (5.0, 1.0));
    e += &colored("Notes", 1, 3.0);
    e += &colored("Notes", 2, 4.0);
    e += &line_e("Walls", (0.0, 2.0), (20.0, 2.0));
    e += &line_e("Hidden", (0.0, 3.0), (1.0, 3.0));
    let d = read_dxf(&file(&mm_header(), Some(&t), "", &e)).unwrap();
    let g = |layer: &str, color: u8, count: usize, length: f64| LineGroup {
        layer: layer.into(),
        color: Some(color),
        line_type: "CONTINUOUS".into(),
        count,
        length,
    };
    assert_eq!(
        d.groups,
        vec![
            g("Walls", 1, 2, 30.0),
            g("doors", 2, 1, 10.0),
            g("Pipes", 5, 1, 10.0),
            g("Hidden_Pipes", 4, 1, 5.0),
            g("Notes", 1, 1, 10.0),
            g("Notes", 2, 1, 10.0),
            g("Hidden", 5, 1, 1.0),
        ]
    );
    let layer = |name: &str, off: bool| DxfLayer {
        name: name.into(),
        off,
    };
    assert_eq!(
        d.layers,
        vec![
            layer("Walls", false),
            layer("doors", false),
            layer("Pipes", false),
            layer("Hidden_Pipes", false),
            layer("Notes", false),
            layer("Hidden", true),
            layer("Frozen", true),
        ]
    );

    let d = read_dxf(&file(
        &mm_header(),
        None,
        "",
        &line_e("X", (0.0, 0.0), (1.0, 0.0)),
    ))
    .unwrap();
    assert_eq!(d.groups[0].color, None);
    assert_eq!(d.groups[0].line_type, "CONTINUOUS");
    assert_eq!(d.layers, vec![layer("X", false)]);
}

/// what the page alone shows, a dimension with its block and the
/// layers in it, and one whose block is not there, reaches no one who reads a drawing: the groups, the
/// layers, the notes and the paths are those of the lines, and a dimension is told of as skipped.
#[test]
fn a_dimension_is_its_block() {
    let blocks = pairs(&[(0, &"BLOCK"), (2, &"*D1")])
        + &line_e("0", (0.0, 30.0), (100.0, 30.0))
        + &line_e("Deep", (0.0, 0.0), (0.0, 40.0))
        + &pairs(&[
            (0, &"SOLID"),
            (8, &"0"),
            (10, &0),
            (20, &0),
            (11, &1),
            (21, &0),
        ])
        + &pairs(&[(12, &0), (22, &1), (0, &"POINT"), (8, &"0"), (0, &"ENDBLK")]);
    let dimension = |block: &str| {
        pairs(&[
            (0, &"DIMENSION"),
            (8, &"Dims"),
            (62, &3),
            (2, &block),
            (70, &32),
        ])
    };
    let entities = dimension("*D1")
        + &line_e("Cut", (0.0, 0.0), (10.0, 0.0))
        + &dimension("*D3")
        + &pairs(&[(0, &"SOLID"), (8, &"Cut"), (10, &"abc")]);
    let table = layer_e("Cut", 1, 0);
    let d = read_dxf(&file(&mm_header(), Some(&table), &blocks, &entities)).unwrap();
    let skipped = |entity: &str, count: usize| DxfNote::Skipped {
        entity: entity.into(),
        count,
    };
    assert_eq!(d.notes, [skipped("DIMENSION", 2), skipped("SOLID", 1)]);
    let layer = |name: &str| DxfLayer {
        name: name.into(),
        off: false,
    };
    assert_eq!(d.layers, [layer("Cut"), layer("Dims")]);
    let group = LineGroup {
        layer: "Cut".into(),
        color: Some(1),
        line_type: "CONTINUOUS".into(),
        count: 1,
        length: 10.0,
    };
    assert_eq!(d.groups, [group]);
    let path = Path(vec![
        Segment::MoveTo(mm(0.0, 0.0)),
        Segment::LineTo(mm(10.0, 0.0)),
    ]);
    assert_eq!(d.paths(DxfUnit::Millimeters, 1.0).unwrap(), [path]);
}

/// a hatch, one spoiled and one off the drawing's plane reach no
/// one who reads a drawing, but as skipped, each of the inserts of a block anew.
#[test]
fn a_hatch_is_told_as_skipped() {
    let hatch = |layer: &str, x: &str, z: i32| {
        pairs(&[
            (0, &"HATCH"),
            (8, &layer),
            (10, &0),
            (20, &0),
            (30, &0),
            (210, &(1 - z)),
            (220, &0),
            (230, &z),
            (2, &"SOLID"),
            (70, &1),
            (71, &0),
            (91, &1),
            (92, &2),
            (72, &0),
            (73, &1),
            (93, &3),
            (10, &x),
            (20, &0),
            (10, &10),
            (20, &0),
            (10, &0),
            (20, &10),
            (97, &0),
            (75, &0),
            (76, &1),
            (98, &0),
        ])
    };
    let blocks = pairs(&[(0, &"BLOCK"), (2, &"B")])
        + &hatch("0", "0", 1)
        + &hatch("Deep", "x", 1)
        + &pairs(&[(0, &"ENDBLK")]);
    let insert = pairs(&[(0, &"INSERT"), (8, &"Cut"), (2, &"B"), (70, &2), (44, &20)]);
    let entities = hatch("Flap", "0", 1)
        + &hatch("Cut", "nan", 1)
        + &line_e("Cut", (0.0, 0.0), (10.0, 0.0))
        + &hatch("Cut", "0", 0)
        + &insert;
    let table = layer_e("Cut", 1, 0);
    let d = read_dxf(&file(&mm_header(), Some(&table), &blocks, &entities)).unwrap();
    let skipped = DxfNote::Skipped {
        entity: "HATCH".into(),
        count: 7,
    };
    assert_eq!(d.notes, [skipped]);
    let names: Vec<&str> = d.layers.iter().map(|layer| layer.name.as_str()).collect();
    assert_eq!(names, ["Cut", "Flap", "0", "Deep"]);
    let group = LineGroup {
        layer: "Cut".into(),
        color: Some(1),
        line_type: "CONTINUOUS".into(),
        count: 1,
        length: 10.0,
    };
    assert_eq!(d.groups, [group]);
    let path = Path(vec![
        Segment::MoveTo(mm(0.0, 0.0)),
        Segment::LineTo(mm(10.0, 0.0)),
    ]);
    assert_eq!(d.paths(DxfUnit::Millimeters, 1.0).unwrap(), [path]);
}

/// Runs `f` on a thread, failing at the hang guard of 15 min: its time is the speed run's, not this
/// test's; the guard ends unbounded work. One helper and one test use it, so the binary needs no
/// hang flag.
fn within_the_guard<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(Duration::from_secs(15 * 60))
        .expect("no end within the hang guard of 15 min")
}

/// broken and bomb-like input: an error or a drawing, never a panic or unbounded work.
#[test]
fn d6_broken() {
    assert_eq!(
        read_dxf(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n1 0 obj\n"),
        Err(DxfError::NotDxf)
    );
    let bad_code = b"0\nSECTION\n2\nENTITIES\nxx\nLINE\n0\nENDSEC\n0\nEOF\n";
    assert_eq!(read_dxf(bad_code), Err(DxfError::Broken { line: 5 }));
    for bad in ["1e400", "nan"] {
        let text = format!("0\nSECTION\n2\nENTITIES\n0\nLINE\n10\n{bad}\n0\nENDSEC\n0\nEOF\n");
        assert_eq!(read_dxf(text.as_bytes()), Err(DxfError::Broken { line: 8 }));
    }
    assert!(matches!(
        read_dxf(b"0\nSECTION\n2\nENTITIES\n0\nENDSEC\n"),
        Err(DxfError::Broken { .. })
    ));

    let ten: String = (0..10)
        .map(|i| line_e("0", (0.0, f64::from(i)), (1.0, f64::from(i))))
        .collect();
    let blocks = pairs(&[(0, &"BLOCK"), (2, &"T"), (70, &0)]) + &ten + "0\nENDBLK\n";
    let array = pairs(&[
        (0, &"INSERT"),
        (2, &"T"),
        (70, &32767),
        (71, &32767),
        (44, &1.0),
        (45, &1.0),
    ]);
    assert_eq!(
        read_dxf(&file("", None, &blocks, &array)),
        Err(DxfError::TooLarge)
    );

    let mut chain = String::new();
    for k in 0..16 {
        chain += &pairs(&[(0, &"BLOCK"), (2, &format!("K{k}")), (70, &0)]);
        if k == 15 {
            chain += &pairs(&[(0, &"TEXT"), (1, &"x")]);
        } else {
            for _ in 0..100 {
                chain += &pairs(&[(0, &"INSERT"), (2, &format!("K{}", k + 1))]);
            }
        }
        chain += "0\nENDBLK\n";
    }
    let top = pairs(&[(0, &"INSERT"), (2, &"K0")]);
    let text = file("", None, &chain, &top);
    assert_eq!(
        within_the_guard(move || read_dxf(&text)),
        Err(DxfError::TooLarge)
    );

    let lw = pairs(&[
        (0, &"LWPOLYLINE"),
        (90, &1_000_000_000),
        (10, &0.0),
        (20, &0.0),
        (10, &5.0),
        (20, &0.0),
    ]);
    let d = read_dxf(&file(&mm_header(), None, "", &lw)).unwrap();
    assert!(
        LARGEST.load(Ordering::Relaxed) < 1 << 30,
        "a block of {} bytes",
        LARGEST.load(Ordering::Relaxed)
    );
    let lines = mm_lines(&d);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].path.0.len(), 2);

    let far = pairs(&[
        (0, &"ARC"),
        (8, &"A"),
        (40, &10.0),
        (50, &1.0e20),
        (51, &0.0),
        (0, &"ELLIPSE"),
        (8, &"E"),
        (11, &10.0),
        (21, &0.0),
        (40, &0.5),
        (41, &0.0),
        (42, &1.0e20),
    ]);
    let text = file(&mm_header(), None, "", &far);
    let lines = within_the_guard(move || {
        let d = read_dxf(&text).unwrap();
        mm_lines(&d)
    });
    assert_eq!(lines.len(), 2);

    // A block of one spline of 500 control points inserted 600 times: the lengths of all the
    // splines of a reading share one bound of 10⁶ pieces, so the 1.2·10⁶ pieces they would take
    // (each spline 2 000, far under a bound of its own) are refused.
    let c: u32 = 500;
    let ctrl: Vec<(f64, f64)> = (0..c)
        .map(|i| (f64::from(i % 2) * 1000.0, f64::from(i)))
        .collect();
    let knots: Vec<f64> = (0..c + 3).map(|i| f64::from(i.clamp(2, c) - 2)).collect();
    let blocks = pairs(&[(0, &"BLOCK"), (2, &"Z"), (70, &0)])
        + &spline_e("S", 2, &knots, &ctrl, &[])
        + "0\nENDBLK\n";
    let array = pairs(&[(0, &"INSERT"), (2, &"Z"), (70, &600), (44, &2000.0)]);
    let text = file(&mm_header(), None, &blocks, &array);
    assert_eq!(read_dxf(&text), Err(DxfError::TooLarge));
}

/// The type of a value of a binary DXF.
#[derive(Clone, Copy)]
enum Type {
    /// Its bytes and a NUL.
    Text,
    Double,
    /// An integer of so many bytes.
    Int(usize),
    /// Its length in a byte, and its bytes, in hexadecimal in the text form.
    Chunk,
}

/// The types by the group codes.
///
const TYPES: [(RangeInclusive<i32>, Type); 31] = [
    (0..=9, Type::Text),
    (100..=102, Type::Text),
    (105..=105, Type::Text),
    (300..=309, Type::Text),
    (320..=369, Type::Text),
    (390..=399, Type::Text),
    (410..=419, Type::Text),
    (430..=439, Type::Text),
    (470..=481, Type::Text),
    (999..=1003, Type::Text),
    (1005..=1009, Type::Text),
    (10..=59, Type::Double),
    (110..=149, Type::Double),
    (210..=239, Type::Double),
    (460..=469, Type::Double),
    (1010..=1059, Type::Double),
    (60..=79, Type::Int(2)),
    (170..=179, Type::Int(2)),
    (270..=289, Type::Int(2)),
    (370..=389, Type::Int(2)),
    (400..=409, Type::Int(2)),
    (1060..=1070, Type::Int(2)),
    (1072..=1079, Type::Int(2)),
    (90..=99, Type::Int(4)),
    (420..=429, Type::Int(4)),
    (440..=459, Type::Int(4)),
    (1071..=1071, Type::Int(4)),
    (160..=169, Type::Int(8)),
    (290..=299, Type::Int(1)),
    (310..=319, Type::Chunk),
    (1004..=1004, Type::Chunk),
];

/// The binary form of the text of a DXF, a group code in two bytes where `wide`, else in the older
/// layout; and the place of each of its pairs. A code of no type gets an integer of two bytes.
fn binary(text: &[u8], wide: bool) -> (Vec<u8>, Vec<usize>) {
    let mut out = b"AutoCAD Binary DXF\r\n\x1a\x00".to_vec();
    let mut starts = Vec::new();
    let lines: Vec<&[u8]> = text.split(|&b| b == b'\n').collect();
    for &[code, value] in lines.as_chunks().0 {
        let number = |bytes| std::str::from_utf8(bytes).unwrap();
        let code: i32 = number(code).parse().unwrap();
        starts.push(out.len());
        match u8::try_from(code) {
            Ok(code @ 0..=254) if !wide => out.push(code),
            _ => {
                if !wide {
                    out.push(255);
                }
                out.extend(u16::try_from(code).unwrap().to_le_bytes());
            }
        }
        let found = TYPES.iter().find(|(codes, _)| codes.contains(&code));
        match found.map_or(Type::Int(2), |found| found.1) {
            Type::Text => {
                out.extend(value);
                out.push(0);
            }
            Type::Double => out.extend(number(value).parse::<f64>().unwrap().to_le_bytes()),
            Type::Int(bytes) => {
                let number: i64 = number(value).parse().unwrap();
                out.extend(&number.to_le_bytes()[..bytes]);
            }
            Type::Chunk => {
                let hex = number(value);
                out.push(u8::try_from(hex.len() / 2).unwrap());
                let bytes = (0..hex.len()).step_by(2);
                out.extend(bytes.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()));
            }
        }
    }
    (out, starts)
}

/// A drawing with what [`d2_text`] lacks: the header's values, line types, colors, a block, a spline,
/// names in a code page and between blanks, and a value of each type and range of group codes.
fn rich_text() -> Vec<u8> {
    let header = pairs(&[(9, &"$ACADVER"), (1, &"AC1015")])
        + &code_page("ANSI_1251")
        + &pairs(&[(9, &"$LTSCALE"), (40, &2.5), (9, &"$INSUNITS"), (70, &1)]);
    let tables = pairs(&[(0, &"LTYPE"), (2, &"DASHED"), (49, &0.5), (49, &-0.25)])
        + &pairs(&[(0, &"LTYPE"), (2, &"BAD"), (49, &"nan")])
        + &layer_e("OFF", -7, 0)
        + &layer_e("TRUE", 3, 0)
        + &pairs(&[(420, &0x12_34_56)])
        + &layer_e("#", 5, 1)
        + &layer_e("  Blank ", 1, 0);
    let ends = pairs(&[(10, &1.5), (20, &-2.25), (11, &9.0), (21, &1.0e-3)]);
    let on = |layer: &str, more: &str| pairs(&[(0, &"LINE"), (8, &layer)]) + more + &ends;
    let blocks = pairs(&[(0, &"BLOCK"), (2, &"B"), (70, &0), (10, &3.0), (20, &4.0)])
        + &on("0", "")
        + "0\nENDBLK\n";
    // No value here changes the line but by a length that is wrong.
    let ranges = pairs(&[
        (5, &"1F"),
        (100, &"AcDbEntity"),
        (105, &"2F"),
        (300, &"text"),
        (330, &"1A"),
        (390, &"F"),
        (410, &"Model"),
        (430, &"BOOK$RED"),
        (470, &"text"),
        (999, &"a comment"),
        (1001, &"NAME"),
        (1005, &"3F"),
        (39, &0.5),
        (110, &1.0),
        (230, &1.0),
        (460, &2.0),
        (1010, &3.0),
        (1040, &"inf"),
        (48, &"nan"),
        (60, &0),
        (170, &1),
        (270, &2),
        (370, &-1),
        (400, &3),
        (1070, &-4),
        (1072, &5),
        (90, &-6),
        (421, &7),
        (440, &8),
        (450, &9),
        (1071, &999_999),
        (160, &-10),
        (290, &1),
        (310, &"4100FF"),
        (1004, &"00"),
    ]);
    let entities = on("OFF", &pairs(&[(6, &"DASHED")]))
        + &on("TRUE", &pairs(&[(6, &"BAD")]))
        + &on("#", "")
        + &on("Blank", &ranges)
        + &pairs(&[(0, &"INSERT"), (8, &"TRUE"), (2, &"B")])
        + &pairs(&[(70, &3), (71, &2), (44, &20.0), (45, &30.0)])
        + &spline_e(
            "S",
            2,
            &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            &[(0.0, 0.0), (5.0, 9.0), (10.0, 0.0)],
            &[1.0, 0.5, 1.0],
        );
    let text = file(&header, Some(&tables), &blocks, &entities);
    with_bytes(text, b"\xD1\xF2\xE5\xED\xFB")
}

/// A drawing is the same in its three forms: ASCII, and binary in both layouts.
#[test]
fn a_binary_drawing_is_the_same() {
    // The reference's own example of a value of extended data in the older layout.
    assert_eq!(
        binary(b"1071\n999999\n", false).0[22..],
        [0xFF, 0x2F, 0x04, 0x3F, 0x42, 0x0F, 0x00]
    );
    for (name, text) in [("d2", d2_text()), ("rich", rich_text())] {
        let drawing = read_dxf(&text).unwrap();
        for wide in [true, false] {
            let read = read_dxf(&binary(&text, wide).0);
            assert_eq!(read.as_ref(), Ok(&drawing), "{name}, wide {wide}");
        }
    }
}

/// A binary drawing cut anywhere, or with a pair that cannot be read, is refused at the first byte of
/// that pair; one with no first pair is no drawing.
#[test]
fn a_binary_drawing_cut_or_damaged_is_refused() {
    for wide in [true, false] {
        let (whole, starts) = binary(&rich_text(), wide);
        for cut in 0..whole.len() {
            let refused = match starts.iter().rev().find(|&&start| start <= cut) {
                Some(&byte) if cut >= starts[1] => DxfError::BrokenAt { byte },
                _ => DxfError::NotDxf,
            };
            let read = read_dxf(&whole[..cut]);
            assert_eq!(read, Err(refused), "wide {wide}, cut at {cut}");
        }
        for (code, value) in [(80, "1"), (10, "nan"), (10, "inf")] {
            let text = file("", None, "", &pairs(&[(0, &"LINE"), (code, &value)]));
            let at = text.windows(5).position(|part| part == b"LINE\n").unwrap() + 5;
            let before = text[..at].iter().filter(|&&b| b == b'\n').count() / 2;
            let (damaged, starts) = binary(&text, wide);
            let refused = DxfError::BrokenAt {
                byte: starts[before],
            };
            let read = read_dxf(&damaged);
            assert_eq!(read, Err(refused), "wide {wide}, {code} {value}");
        }
    }
}

/// A name has at most 255 characters, however many bytes they take, wherever a layer, a line type
/// or a block is named, and so has the type of an entity; no other text is bounded.
#[test]
fn names_have_a_bound() {
    let line = pairs(&[(10, &0.0), (20, &0.0), (11, &1.0), (21, &0.0)]);
    let read = |name: &[u8], at: usize| {
        let of = |place: usize| if place == at { "#" } else { "N" };
        let table = pairs(&[(0, &"LAYER"), (2, &of(0)), (6, &of(1))]);
        let blocks = pairs(&[(0, &"BLOCK"), (2, &of(2)), (0, &"ENDBLK")]);
        let ents = pairs(&[(0, &"LINE"), (8, &of(3)), (6, &of(4))])
            + &line
            + &pairs(&[(0, &"INSERT"), (2, &of(5))])
            + &pairs(&[(0, &of(6))])
            + &pairs(&[(0, &"TEXT"), (1, &"x".repeat(100_000))]);
        // The page of the last row; the other names are UTF-8.
        let header = mm_header()
            + &code_page("ANSI_936")
            + &pairs(&[(9, &"$PROJECTNAME"), (1, &"x".repeat(1000))]);
        read_dxf(&with_bytes(
            file(&header, Some(&table), &blocks, &ents),
            name,
        ))
    };
    for (written, sign, place) in [
        ("Ж".as_bytes(), "Ж", 0),
        ("Ж".as_bytes(), "Ж", 1),
        ("Ж".as_bytes(), "Ж", 2),
        ("Ж".as_bytes(), "Ж", 3),
        ("Ж".as_bytes(), "Ж", 4),
        ("Ж".as_bytes(), "Ж", 5),
        ("Ж".as_bytes(), "Ж", 6),
        (br"\U+0416", r"\U+0416", 3),
        (br"\M+5BCFE", r"\M+5BCFE", 3),
        (b"\xBC\xFE", "件", 3),
    ] {
        let d = read(&written.repeat(255), place).unwrap();
        assert_eq!(d.groups.len(), 1, "{sign} at {place}");
        assert!(place != 3 || d.groups[0].layer == sign.repeat(255));
        assert_eq!(
            read(&written.repeat(256), place),
            Err(DxfError::TooLarge),
            "{sign} at {place}"
        );
    }
}

/// A name of a layer, a line type or a block that is not UTF-8 is read in the drawing's code page;
/// with no page, one not known or one that does not decode it whole, byte by byte. Names are looked
/// for as they are read. The page is told where the names were read by it, and with it the bytes of a
/// name give the name again.
#[test]
fn names_follow_the_code_page() {
    let walls = b"\xD1\xF2\xE5\xED\xFB";
    let high: Vec<u8> = (0x80..=0xFF).collect();
    let by_byte = |bytes: &[u8]| -> String { bytes.iter().map(|&b| char::from(b)).collect() };
    // The line type once by the layer, once the line's own: one group.
    let table = pairs(&[(0, &"LAYER"), (2, &"#"), (6, &"#")]);
    let ents = line_e("#", (0.0, 1.0), (1.0, 1.0))
        + &line_e("#", (0.0, 0.0), (1.0, 0.0))
        + &pairs(&[(6, &"#")])
        + &pairs(&[(0, &"INSERT"), (8, &"#"), (2, &"#")]);
    for (page, known, bytes, name) in [
        (Some("ANSI_1251"), true, &walls[..], "Стены".to_string()),
        (Some("ansi_1251"), true, walls, "Стены".to_string()),
        (
            Some("ANSI_1251"),
            true,
            "Стены".as_bytes(),
            "Стены".to_string(),
        ),
        (None, false, walls, by_byte(walls)),
        (None, false, &high, by_byte(&high)),
        (Some("ANSI_1361"), false, walls, by_byte(walls)),
        (
            Some("dos852"),
            true,
            b"\x9D\xA2d",
            "\u{0141}\u{00F3}d".to_string(),
        ),
        (Some("ANSI_932"), true, b"A\x83", by_byte(b"A\x83")),
    ] {
        let header = mm_header() + &page.map(code_page).unwrap_or_default();
        let d = read_dxf(&with_bytes(file(&header, Some(&table), "", &ents), bytes)).unwrap();
        let layers: Vec<&String> = d.layers.iter().map(|l| &l.name).collect();
        assert_eq!(layers, [&name], "{page:?}");
        assert_eq!(d.groups.len(), 1);
        let group = &d.groups[0];
        assert_eq!((&group.layer, &group.line_type), (&name, &name), "{page:?}");
        assert_eq!(d.code_page.as_deref(), page.filter(|_| known));
        assert_eq!(name_of(bytes, d.code_page.as_deref()), name, "{page:?}");
        assert_eq!(d.notes, [DxfNote::MissingBlock(name)], "{page:?}");
    }

    // Two names whose second bytes are the two cases of one letter.
    let block = |name: &str, y: f64| {
        pairs(&[(0, &"BLOCK"), (2, &name)]) + &line_e("0", (0.0, y), (1.0, y)) + "0\nENDBLK\n"
    };
    let blocks = block("#A", 1.0) + &block("#a", 2.0);
    let inserts = pairs(&[(0, &"INSERT"), (2, &"#A"), (0, &"INSERT"), (2, &"#a")]);
    let header = mm_header() + &code_page("ANSI_932");
    let d = read_dxf(&with_bytes(file(&header, None, &blocks, &inserts), b"\x83")).unwrap();
    let starts: Vec<Point> = mm_lines(&d).iter().map(first).collect();
    assert_eq!(starts, [mm(0.0, 1.0), mm(0.0, 2.0)]);
}
