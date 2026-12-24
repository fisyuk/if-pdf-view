//! The inside of a die line: the panels the lines of one
//! technical ink bound on a page, read through the engine's painted geometry and found by the
//! planar graph of `ifpdf_view_shapes`.
//!
//! Every ring the ink paints, a fill's outline and holes and a stroke's path, open or closed,
//! becomes a fold line (`LineKind::Creasing`): one ink may carry creases with the cuts, and as cut
//! lines a panel bounded by creases alone would drop out as waste. A fold kind joins a ring nested
//! in a panel to the panel around it, so a window comes back as a panel of its own; a plotter cuts
//! every ring it is given, so a window's own face is dropped here: a panel with no hole whose
//! outline is a hole of another. A ring that holds other panels is no window, and the panels in
//! it are kept; the face of an outer ring that encloses every panel and holds more than windows is
//! the sheet's (the sheet's edge drawn in the ink), dropped, so the cut follows the cartons on it.

use std::fmt;

use ifpdf_geometry::{Options, PageGeometry, Ring};
use ifpdf_host::Cancel;
use ifpdf_view_shapes::{
    Line, LineKind, Panel, Path, Point, Polygon, Segment, Structure, StructureError,
};

/// The tolerance the die's curves are flattened to, in points: a third of a pixel at 4608 ppi.
pub const DIE_TOLERANCE: f64 = 0.005;

/// The inside of a die line on one page: its panels, in the page's default user space (points,
/// y up), neither the sheet's face nor a window's own face. The cut is their union, each outline
/// less its holes.
#[derive(Clone, Debug, PartialEq)]
pub struct DieCut {
    pub panels: Vec<Panel>,
    /// The box of every point of every ring the ink paints, a fill's outlines and holes and a
    /// stroke's paths, `[x0, y0, x1, y1]` in default user space; `None` where it paints none. A
    /// stroke's width is not in it.
    pub bounds: Option<[f64; 4]>,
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
    /// The structure's refusal.
    Structure(StructureError),
}

impl fmt::Display for DieError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DieError::Canceled => f.write_str("the reading is canceled"),
            DieError::Engine { code, text } => write!(f, "{text} ({code})"),
            DieError::Page(page) => write!(f, "there is no page {page}"),
            DieError::Name(text) => f.write_str(text),
            DieError::Structure(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for DieError {}

/// The engine's refusal: the cancel flag set gives [`DieError::Canceled`], for that is the only
/// way the engine stops for it.
fn refused(error: ifpdf_geometry::Error, cancel: &Cancel) -> DieError {
    if crate::stopped(cancel) {
        return DieError::Canceled;
    }
    DieError::Engine {
        code: error.code(),
        text: error.to_string(),
    }
}

/// The die line of `ink` (the View's name of an ink, `#xx` escapes read back to bytes) on `page`
/// (from 1): every path painted in it, its optional content off included, its text, images and
/// shadings skipped. With `shape` false its box alone: no structure is built, and no panel comes.
pub fn die_cut(
    document: &ifpdf_model::Document,
    page: usize,
    ink: &str,
    shape: bool,
    cancel: &Cancel,
) -> Result<DieCut, DieError> {
    let bytes = ifpdf_info::name_bytes(ink).map_err(DieError::Name)?;
    let found = match document.page(page) {
        None => return Err(DieError::Page(page)),
        Some(found) => found.map_err(|error| refused(ifpdf_geometry::Error::Pdf(error), cancel))?,
    };
    let mut options = Options::default();
    options.cancel = cancel.clone();
    let geometry =
        PageGeometry::new(document, &found, &options).map_err(|error| refused(error, cancel))?;
    let paths = (geometry.ink(&bytes, DIE_TOLERANCE, cancel)).map_err(|e| refused(e, cancel))?;
    let rings = (paths.paths.iter()).flat_map(|path| {
        let areas = path.area.iter();
        let areas = areas.flat_map(|area| std::iter::once(&area.outer).chain(&area.holes));
        areas.chain(&path.lines)
    });
    let mut bounds: Option<[f64; 4]> = None;
    let mut lines = Vec::new();
    for ring in rings {
        for &[x, y] in &ring.points {
            bounds = Some(bounds.map_or([x, y, x, y], |[l, b, r, t]| {
                [l.min(x), b.min(y), r.max(x), t.max(y)]
            }));
        }
        if shape {
            lines.push(fold_line(ring));
        }
    }
    if crate::stopped(cancel) {
        return Err(DieError::Canceled);
    }
    if !shape {
        return Ok(DieCut {
            panels: Vec::new(),
            bounds,
        });
    }
    let structure = Structure::from_lines(lines).map_err(DieError::Structure)?;
    if crate::stopped(cancel) {
        return Err(DieError::Canceled);
    }
    Ok(DieCut {
        panels: drop_windows(structure.panels),
        bounds,
    })
}

/// A ring of the engine as a fold line.
fn fold_line(ring: &Ring) -> Line {
    let mut segments = Vec::with_capacity(ring.points.len() + 1);
    for (index, &[x, y]) in ring.points.iter().enumerate() {
        let point = Point { x, y };
        segments.push(if index == 0 {
            Segment::MoveTo(point)
        } else {
            Segment::LineTo(point)
        });
    }
    if ring.closed {
        segments.push(Segment::Close);
    }
    Line {
        kind: LineKind::Creasing,
        path: Path(segments),
        ink: None,
        layer: None,
    }
}

/// The panels less the sheet's face and each window's own face.
fn drop_windows(panels: Vec<Panel>) -> Vec<Panel> {
    let boxed: Vec<(&Panel, [f64; 4])> = (panels.iter())
        .map(|panel| (panel, bounds(&panel.outline)))
        .collect();
    // A hole's own face: a panel with no hole whose outline has the hole's points and their count.
    let own = |hole: &Polygon| -> Option<usize> {
        let around = bounds(hole);
        boxed.iter().position(|(panel, own)| {
            *own == around
                && panel.holes.is_empty()
                && panel.outline.0.len() == hole.0.len()
                && panel.outline.0.iter().all(|point| hole.0.contains(point))
        })
    };
    let encloses = |index: usize, panel: &Panel| {
        let holes: Vec<(&Polygon, [f64; 4])> = panel
            .holes
            .iter()
            .map(|hole| (hole, bounds(hole)))
            .collect();
        (boxed.iter().enumerate())
            .filter(|(other, _)| *other != index)
            .all(|(_, (other, inner))| {
                (holes.iter())
                    .any(|(hole, around)| within(*inner, *around) && in_hole(&other.outline, hole))
            })
    };
    let sheet = (boxed.iter().enumerate()).position(|(index, (panel, _))| {
        panel.holes.iter().any(|hole| own(hole).is_none()) && encloses(index, panel)
    });
    let mut dropped: Vec<usize> = sheet.into_iter().collect();
    for (index, (panel, _)) in boxed.iter().enumerate() {
        if Some(index) != sheet {
            dropped.extend(panel.holes.iter().filter_map(own));
        }
    }
    (panels.into_iter().enumerate())
        .filter_map(|(index, panel)| (!dropped.contains(&index)).then_some(panel))
        .collect()
}

/// Whether `outline` lies in `hole`: a point of it that is no point of the hole decides by
/// crossing count, for components do not cross; with none, the outline is the hole's own face.
fn in_hole(outline: &Polygon, hole: &Polygon) -> bool {
    match (outline.0.iter()).find(|point| !hole.0.contains(point)) {
        Some(point) => crossings(&hole.0, *point),
        None => true,
    }
}

/// Whether `point` lies inside `ring` by the crossing count, half-open.
pub(crate) fn crossings(ring: &[Point], point: Point) -> bool {
    let mut inside = false;
    let count = ring.len();
    for index in 0..count {
        let (Some(a), Some(b)) = (ring.get(index), ring.get((index + 1) % count)) else {
            continue;
        };
        if (a.y > point.y) != (b.y > point.y) {
            let x = a.x + (point.y - a.y) / (b.y - a.y) * (b.x - a.x);
            if point.x < x {
                inside = !inside;
            }
        }
    }
    inside
}

/// A ring's box: left, bottom, right, top.
fn bounds(ring: &Polygon) -> [f64; 4] {
    ring.0.iter().fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |[l, b, r, t], p| [l.min(p.x), b.min(p.y), r.max(p.x), t.max(p.y)],
    )
}

/// Whether box `inner` lies within box `outer`, edges included.
fn within(inner: [f64; 4], outer: [f64; 4]) -> bool {
    inner[0] >= outer[0] && inner[1] >= outer[1] && inner[2] <= outer[2] && inner[3] <= outer[3]
}

#[cfg(test)]
mod tests {
    //! the die of `staggered_pdf()` through the engine's walk,
    //! `ink` and the structure's panels.

    use super::*;
    use ifpdf_view_document::Document;
    use ifpdf_view_document::testing::{
        STAGGERED_DIE, STAGGERED_PAGE, STAGGERED_TRIM, STAGGERED_WINDOW, staggered_pdf,
    };

    fn read(page: usize, ink: &str) -> Result<DieCut, DieError> {
        let document = Document::open(staggered_pdf()).expect("the sample opens");
        die_cut(
            document.engine().expect("a PDF"),
            page,
            ink,
            true,
            &Cancel::new(),
        )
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

    /// page 1's die read for its box alone: no panel, the box of its outline,
    /// the stroke's width not in it, y up.
    #[test]
    fn the_box_alone_builds_no_structure() {
        let document = Document::open(staggered_pdf()).expect("the sample opens");
        let cut = die_cut(
            document.engine().expect("a PDF"),
            1,
            "Die cut",
            false,
            &Cancel::new(),
        );
        let cut = cut.expect("page 1 reads");
        assert!(cut.panels.is_empty(), "{cut:?}");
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

    /// Whether the cut holds `point`: a panel's outline does and none of its holes.
    fn holds(cut: &DieCut, point: Point) -> bool {
        (cut.panels.iter()).any(|panel| {
            crossings(&panel.outline.0, point)
                && !panel.holes.iter().any(|hole| crossings(&hole.0, point))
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
        assert_eq!(cut.panels.len(), 1, "{cut:?}");
        assert_eq!(cut.panels[0].holes.len(), 1, "the window");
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
        let outlines: f64 = cut.panels.iter().map(|p| area(&p.outline)).sum();
        assert!(!cut.panels.is_empty(), "the strip, the square, the window");
        assert!(outlines < frame / 10.0, "{outlines} of {frame}");
    }

    /// A closed rectangle of the ink, in points.
    fn rectangle(l: f64, b: f64, r: f64, t: f64) -> Line {
        let at = |x, y| Point { x, y };
        Line {
            kind: LineKind::Creasing,
            path: Path(vec![
                Segment::MoveTo(at(l, b)),
                Segment::LineTo(at(r, b)),
                Segment::LineTo(at(r, t)),
                Segment::LineTo(at(l, t)),
                Segment::Close,
            ]),
            ink: None,
            layer: None,
        }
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
        let structure = Structure::from_lines(lines.to_vec()).expect("the lines bound panels");
        let cut = DieCut {
            panels: drop_windows(structure.panels),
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
            (cut.panels.iter()).all(|panel| panel
                .outline
                .0
                .iter()
                .all(|p| !corners.contains(&p.x))),
            "the sheet's ring is no outline: {cut:?}"
        );
    }

    #[test]
    fn an_ink_not_painted_gives_no_panel_and_a_set_cancel_stops() {
        let none = DieCut {
            panels: Vec::new(),
            bounds: None,
        };
        assert_eq!(read(1, "Yellow"), Ok(none));
        let document = Document::open(staggered_pdf()).expect("the sample opens");
        let cancel = Cancel::new();
        cancel.cancel();
        assert_eq!(
            die_cut(
                document.engine().expect("a PDF"),
                1,
                "Die cut",
                true,
                &cancel
            ),
            Err(DieError::Canceled)
        );
        assert_eq!(read(4, "Die cut"), Err(DieError::Page(4)));
    }
}
