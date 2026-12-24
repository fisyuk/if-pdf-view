//! The model: lines, panels, the structure, and the bounds
//! of its input.

use std::fmt;

use crate::flatten::{self, Budget};
use crate::{geom, planar, rings};

/// Points in a millimeter: a point is 1/72 inch, an inch 25.4 mm.
pub const POINTS_PER_MM: f64 = 72.0 / 25.4;

/// Points within this distance are one point, and a point this near a segment splits it,
/// mm.
pub(crate) const SNAP_MM: f64 = 0.05;
/// Two edges within this distance of each other share a stretch; a line this near a stretch lies
/// on it, mm.
pub const SHARE_MM: f64 = 0.1;
/// A pair's parallel stretches on lines within this distance of each other are one hinge:
/// a crease drawn with a jog, or past a sliver's ends, is one fold.
///
pub const ONE_HINGE_MM: f64 = 1.0;
/// A shared stretch counts from this length, mm.
pub const MIN_STRETCH_MM: f64 = 1.0;
/// A sliver is narrower than this across its hinges, mm.
pub const SLIVER_MM: f64 = 1.0;
/// Curves are flattened to chords within this distance of the curve, mm.
pub const FLATNESS_MM: f64 = 0.01;
/// The step of a hinge key, mm.
pub const KEY_MM: f64 = 0.01;
/// The largest coordinate taken, points (3.5 km): beyond it the input is broken.
pub(crate) const MAX_COORDINATE: f64 = 1.0e7;
/// The most segments after flattening a structure's dividing lines.
pub const MAX_SEGMENTS: usize = 1_000_000;
/// The most edges after splitting the dividing lines at their crossings.
pub(crate) const MAX_EDGES: usize = 4_000_000;
/// The most ring points in one call of [`Panel::from_rings`] or [`Structure::with_panels`].
pub const MAX_RING_POINTS: usize = 1_000_000;
/// The work a search over pairs may do (principle 8), in pairs of boxes, points and lines
/// examined: this many for each item searched (a segment, an edge, a ring point)...
pub const WORK_PER_ITEM: usize = 1024;
/// ...and at least this many: pairs piled up where the input packs thousands of boxes over one
/// another (stacked lines, nested rings) are refused by [`ShapeError::TooLarge`] before they
/// are all examined.
pub const WORK_FLOOR: usize = 1 << 22;

/// Millimeters in points.
pub fn pt(mm: f64) -> f64 {
    mm * POINTS_PER_MM
}

/// A point of the flat space, points, y up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// One step of a path, as in a PDF content stream.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Segment {
    MoveTo(Point),
    LineTo(Point),
    /// A cubic Bézier curve: two control points, then the end.
    CurveTo(Point, Point, Point),
    /// Back to the start of the subpath.
    Close,
}

/// A path as a PDF draws one: straight lines and cubic curves, several subpaths.
#[derive(Debug, Clone, PartialEq)]
pub struct Path(pub Vec<Segment>);

impl Path {
    /// The path as polylines, one per subpath, curves flattened within 0.01 mm; a closed
    /// subpath ends at its first point. Each piece is counted before it is made.
    pub fn polylines(&self) -> Result<Vec<Vec<Point>>, ShapeError> {
        let mut out: Vec<Vec<Point>> = Vec::new();
        let mut budget = Budget::new(MAX_SEGMENTS);
        let mut cur: Vec<Point> = Vec::new();
        let mut start: Option<Point> = None;
        for seg in &self.0 {
            match *seg {
                Segment::MoveTo(p) => {
                    if cur.len() > 1 {
                        out.push(std::mem::take(&mut cur));
                    }
                    cur = vec![p];
                    start = Some(p);
                }
                Segment::LineTo(p) => {
                    budget.take(1)?;
                    if cur.is_empty() {
                        start = Some(p);
                    }
                    cur.push(p);
                }
                Segment::CurveTo(a, b, p) => match cur.last().copied() {
                    Some(p0) => {
                        let one = Path(vec![Segment::MoveTo(p0), Segment::CurveTo(a, b, p)]);
                        flatten::walk(&one, &mut budget, &mut |_, q| cur.push(q))?;
                    }
                    None => {
                        start = Some(p);
                        cur.push(p);
                    }
                },
                Segment::Close => {
                    if let Some(s) = start
                        && !cur.is_empty()
                    {
                        budget.take(1)?;
                        cur.push(s);
                        if cur.len() > 1 {
                            out.push(std::mem::take(&mut cur));
                        }
                        cur = vec![s];
                    }
                }
            }
        }
        if cur.len() > 1 {
            out.push(cur);
        }
        Ok(out)
    }
}

/// A closed ring, its first point not repeated at its end.
#[derive(Debug, Clone, PartialEq)]
pub struct Polygon(pub Vec<Point>);

impl Polygon {
    /// The area inside the ring, square points, whichever way it turns.
    pub fn area(&self) -> f64 {
        geom::signed_area(&self.0).abs()
    }
}

/// What a line of the die does: ISO 19593-1's Structural types, then the groups a die drawing
/// also carries.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum LineKind {
    Cutting,
    PartialCutting,
    ReversePartialCutting,
    Creasing,
    ReverseCreasing,
    CuttingCreasing,
    ReverseCuttingCreasing,
    PartialCuttingCreasing,
    ReversePartialCuttingCreasing,
    Perforating,
    Folding,
    Gluing,
    Bleed,
    VarnishFree,
    InkFree,
    InkVarnishFree,
    Drilling,
    Punching,
    Embossing,
    Debossing,
    FoilStamping,
    ColdFoilStamping,
    Stapling,
    Dimensions,
    Legend,
    /// A kind no rule names, by the source's own name: drawn, never folded.
    Other(String),
}

/// How a line of a kind acts on the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineRole {
    /// Cuts through the board: divides it, never folds.
    Cut,
    /// Folds the board: divides it into panels joined by a hinge.
    Fold,
    /// Marks an area or a place, or nothing: divides nothing.
    Mark,
}


pub const FOLD_KINDS: [LineKind; 10] = [
    LineKind::PartialCutting,
    LineKind::ReversePartialCutting,
    LineKind::Creasing,
    LineKind::ReverseCreasing,
    LineKind::CuttingCreasing,
    LineKind::ReverseCuttingCreasing,
    LineKind::PartialCuttingCreasing,
    LineKind::ReversePartialCuttingCreasing,
    LineKind::Perforating,
    LineKind::Folding,
];

impl LineKind {
    /// Whether a line of this kind cuts the board, folds it, or only marks it.
    pub fn role(&self) -> LineRole {
        match self {
            LineKind::Cutting | LineKind::Drilling | LineKind::Punching => LineRole::Cut,
            LineKind::Creasing
            | LineKind::ReverseCreasing
            | LineKind::CuttingCreasing
            | LineKind::ReverseCuttingCreasing
            | LineKind::PartialCutting
            | LineKind::ReversePartialCutting
            | LineKind::PartialCuttingCreasing
            | LineKind::ReversePartialCuttingCreasing
            | LineKind::Perforating
            | LineKind::Folding => LineRole::Fold,
            LineKind::Gluing
            | LineKind::Bleed
            | LineKind::VarnishFree
            | LineKind::InkFree
            | LineKind::InkVarnishFree
            | LineKind::Embossing
            | LineKind::Debossing
            | LineKind::FoilStamping
            | LineKind::ColdFoilStamping
            | LineKind::Stapling
            | LineKind::Dimensions
            | LineKind::Legend
            | LineKind::Other(_) => LineRole::Mark,
        }
    }

    /// The place of a fold kind in [`FOLD_KINDS`].
    pub fn fold_index(&self) -> Option<usize> {
        FOLD_KINDS.iter().position(|k| k == self)
    }
}


pub const KINDS: [LineKind; 25] = [
    LineKind::Cutting,
    LineKind::PartialCutting,
    LineKind::ReversePartialCutting,
    LineKind::Creasing,
    LineKind::ReverseCreasing,
    LineKind::CuttingCreasing,
    LineKind::ReverseCuttingCreasing,
    LineKind::PartialCuttingCreasing,
    LineKind::ReversePartialCuttingCreasing,
    LineKind::Perforating,
    LineKind::Folding,
    LineKind::Gluing,
    LineKind::Bleed,
    LineKind::VarnishFree,
    LineKind::InkFree,
    LineKind::InkVarnishFree,
    LineKind::Drilling,
    LineKind::Punching,
    LineKind::Embossing,
    LineKind::Debossing,
    LineKind::FoilStamping,
    LineKind::ColdFoilStamping,
    LineKind::Stapling,
    LineKind::Dimensions,
    LineKind::Legend,
];

impl LineKind {
    /// The kind's name in words ("Reverse Creasing"); every `Other` is "Other".
    pub fn name(&self) -> String {
        let word = match self {
            LineKind::Cutting => "Cutting",
            LineKind::PartialCutting => "Partial Cutting",
            LineKind::ReversePartialCutting => "Reverse Partial Cutting",
            LineKind::Creasing => "Creasing",
            LineKind::ReverseCreasing => "Reverse Creasing",
            LineKind::CuttingCreasing => "Cutting Creasing",
            LineKind::ReverseCuttingCreasing => "Reverse Cutting Creasing",
            LineKind::PartialCuttingCreasing => "Partial Cutting Creasing",
            LineKind::ReversePartialCuttingCreasing => "Reverse Partial Cutting Creasing",
            LineKind::Perforating => "Perforating",
            LineKind::Folding => "Folding",
            LineKind::Gluing => "Gluing",
            LineKind::Bleed => "Bleed",
            LineKind::VarnishFree => "Varnish Free",
            LineKind::InkFree => "Ink Free",
            LineKind::InkVarnishFree => "Ink Varnish Free",
            LineKind::Drilling => "Drilling",
            LineKind::Punching => "Punching",
            LineKind::Embossing => "Embossing",
            LineKind::Debossing => "Debossing",
            LineKind::FoilStamping => "Foil Stamping",
            LineKind::ColdFoilStamping => "Cold Foil Stamping",
            LineKind::Stapling => "Stapling",
            LineKind::Dimensions => "Dimensions",
            LineKind::Legend => "Legend",
            LineKind::Other(_) => "Other",
        };
        word.to_string()
    }

    /// The kinds a die file's group may take, but `Other`, in the order of their names' list.
    pub fn named() -> &'static [LineKind] {
        &KINDS
    }

    /// The kind of a name of [`LineKind::name`]; "Other" is `Other(layer)`.
    pub fn by_name(name: &str, layer: &str) -> Option<LineKind> {
        if name == "Other" {
            return Some(LineKind::Other(layer.to_string()));
        }
        KINDS.iter().find(|k| k.name() == name).cloned()
    }
}

/// A line of the die: its kind, its path, and the ink and layer the source drew it in.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub kind: LineKind,
    pub path: Path,
    pub ink: Option<String>,
    pub layer: Option<String>,
}

/// A panel of the board: its outline and the holes inside it. Rings made here run
/// counterclockwise for an outline, clockwise for a hole.
#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    pub outline: Polygon,
    pub holes: Vec<Polygon>,
    /// Whether artwork may bleed past this panel's cut, when the source says.
    pub allow_bleed: Option<bool>,
}

impl Panel {
    /// Panels from closed rings: a ring inside no other is an outline, every other ring a
    /// hole of the smallest outline around it. A ring of fewer than 3 points, or of no area, is
    /// dropped; a point repeated next to itself counts once.
    pub fn from_rings(rings: Vec<Polygon>) -> Result<Vec<Panel>, ShapeError> {
        rings::panels_from_rings(rings)
    }

    /// The panel's area, its holes out, square points.
    pub fn area(&self) -> f64 {
        let holes: f64 = self
            .holes
            .iter()
            .map(|h| geom::signed_area(&h.0).abs())
            .sum();
        geom::signed_area(&self.outline.0).abs() - holes
    }
}

/// Where a structure's panels came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PanelsFrom {
    /// The source gave them (a PDF's private data).
    Given,
    /// Found from the cut and fold lines.
    FoundFromLines,
}

/// An affine matrix in ISO 32000-2's order (8.3.3) `[a b c d e f]`, row vectors:
/// `x' = a·x + c·y + e`, `y' = b·x + d·y + f`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Matrix(pub [f64; 6]);

impl Matrix {
    pub const IDENTITY: Matrix = Matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    /// The point through the matrix.
    pub fn apply(&self, p: Point) -> Point {
        let [a, b, c, d, e, f] = self.0;
        Point {
            x: a * p.x + c * p.y + e,
            y: b * p.x + d * p.y + f,
        }
    }

    /// `self × next`: `self` first, then `next` (as a content stream's `cm` concatenates).
    pub fn then(&self, next: &Matrix) -> Matrix {
        let [a, b, c, d, e, f] = self.0;
        let [p, q, r, s, t, u] = next.0;
        Matrix([
            a * p + b * r,
            a * q + b * s,
            c * p + d * r,
            c * q + d * s,
            e * p + f * r + t,
            e * q + f * s + u,
        ])
    }

    /// The inverse; none when it has no finite one (a degenerate or not finite matrix).
    pub fn inverse(&self) -> Option<Matrix> {
        let [a, b, c, d, e, f] = self.0;
        let det = a * d - b * c;
        if det == 0.0 || !det.is_finite() {
            return None;
        }
        let inverse = Matrix([
            d / det,
            -b / det,
            -c / det,
            a / det,
            (c * f - d * e) / det,
            (b * e - a * f) / det,
        ]);
        inverse.0.iter().all(|v| v.is_finite()).then_some(inverse)
    }
}

/// The side of the board the artwork prints on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PrintSide {
    /// The outside of the box.
    Front,
    /// The inside of the box.
    Back,
    /// The source does not say.
    #[default]
    Unknown,
}

/// A layer's processing step (ISO 19593-1:2018, 6.2), as the file writes it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Step {
    /// `/GTS_ProcStepsGroup`.
    pub group: String,
    /// `/GTS_ProcStepsType`; none without one.
    pub kind: Option<String>,
}

/// What the source says of one kind of line.
#[derive(Debug, Clone, PartialEq)]
pub struct LineProfile {
    /// The kind it describes: its group and type as written, ISO 19593-1's step form; none
    /// without a group.
    pub line: Option<Step>,
    /// The kind `line` gives (ISO 19593-1's Structural types, Dimensions, Legend); none for a
    /// group of no die.
    pub kind: Option<LineKind>,
    /// The layer the source puts such lines on, and its processing step.
    pub layer: Option<String>,
    pub layer_step: Option<Step>,
    /// The ink the source paints them in.
    pub ink: Option<String>,
    /// The ink's alternate color: three numbers, as written.
    pub alternate: Option<[f64; 3]>,
    /// Stroke width, points.
    pub width: Option<f64>,
    /// Dash array, points; empty: solid.
    pub dash: Vec<f64>,
}

/// A checksum of a linked file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Checksum {
    /// MD5 (RFC 1321).
    Md5([u8; 16]),
}

/// The link to the file the structure was drawn in, as the source writes it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CadLink {
    /// The address: a URI or a path, as written (percent-encoding kept); none when unreadable.
    pub address: Option<String>,
    pub second_address: Option<String>,
    pub design_name: Option<String>,
    pub checksum: Option<Checksum>,
    /// The file's size, bytes.
    pub size: Option<u64>,
    /// The file's modification date as written (a PDF date).
    pub modified: Option<String>,
}

/// A structure: its die lines and its panels, and what its source says of them.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Structure {
    pub lines: Vec<Line>,
    pub panels: Vec<Panel>,
    pub panels_from: PanelsFrom,
    /// Flat space to the page's default user space (a PDF).
    pub to_page: Option<Matrix>,
    /// The placements on a sheet, flat space to the page; empty: one, at `to_page`.
    pub stations: Vec<Matrix>,
    pub print_side: PrintSide,
    /// The box's three dimensions (length, width, depth as the source orders them), points.
    pub box_dimensions: Option<[f64; 3]>,
    /// The outer bounds `[left, bottom, right, top]`, points.
    pub bounds: Option<[f64; 4]>,
    /// The whole piece's outline.
    pub outline: Option<Polygon>,
    /// The distance artwork must pass the cut, points.
    pub bleed: Option<f64>,
    /// What the source says of each kind of line, in its order.
    pub profile: Vec<LineProfile>,
    pub cad_link: Option<CadLink>,
    /// Per panel, in the order of `panels`, the motion that takes its flat points to their place
    /// in space, points: three rows, each a row of the turn and then its shift; empty when the
    /// source gives the panels flat alone.
    pub panel_poses: Vec<[[f64; 4]; 3]>,
}

impl Structure {
    /// The structure of a die drawn as lines: the lines that cut or fold divide the
    /// board into panels; every line stays in `lines`.
    pub fn from_lines(lines: Vec<Line>) -> Result<Structure, ShapeError> {
        let panels = planar::panels_from_lines(&lines)?;
        Ok(Structure::new(lines, panels, PanelsFrom::FoundFromLines))
    }

    /// The structure of panels given by the source, with its lines.
    pub fn with_panels(panels: Vec<Panel>, lines: Vec<Line>) -> Result<Structure, ShapeError> {
        check_lines(&lines)?;
        let rings = panels
            .iter()
            .flat_map(|p| std::iter::once(&p.outline).chain(p.holes.iter()));
        let mut points = 0usize;
        for ring in rings.clone() {
            if !ring.0.iter().all(|p| coordinate_ok(*p)) {
                return Err(ShapeError::Coordinate);
            }
        }
        for ring in rings {
            points = points.saturating_add(ring.0.len());
        }
        if points > MAX_RING_POINTS {
            return Err(ShapeError::TooLarge { segments: points });
        }
        let mut budget = Budget::new(MAX_SEGMENTS);
        for line in lines.iter().filter(|l| l.kind.role() != LineRole::Mark) {
            flatten::count(&line.path, &mut budget)?;
        }
        Ok(Structure::new(lines, panels, PanelsFrom::Given))
    }

    /// Lines and panels; every other field empty.
    fn new(lines: Vec<Line>, panels: Vec<Panel>, panels_from: PanelsFrom) -> Structure {
        Structure {
            lines,
            panels,
            panels_from,
            to_page: None,
            stations: Vec::new(),
            print_side: PrintSide::Unknown,
            box_dimensions: None,
            bounds: None,
            outline: None,
            bleed: None,
            profile: Vec::new(),
            cad_link: None,
            panel_poses: Vec::new(),
        }
    }
}

/// Why shapes are refused.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ShapeError {
    /// A coordinate that is not finite or lies beyond ±10⁷ points.
    Coordinate,
    /// More segments, edges or ring points than the bounds take; `segments` is the count reached.
    TooLarge { segments: usize },
}

/// The older name of [`ShapeError`].
pub type StructureError = ShapeError;

impl fmt::Display for ShapeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ShapeError::Coordinate => {
                write!(f, "a coordinate is not a finite number within ±10⁷ points")
            }
            ShapeError::TooLarge { segments } => {
                write!(f, "the shapes are too large: {segments} segments or more")
            }
        }
    }
}

impl std::error::Error for ShapeError {}

/// A coordinate within the bounds.
pub fn coordinate_ok(p: Point) -> bool {
    p.x.is_finite() && p.y.is_finite() && p.x.abs() <= MAX_COORDINATE && p.y.abs() <= MAX_COORDINATE
}

/// Every coordinate of every line within the bounds.
pub(crate) fn check_lines(lines: &[Line]) -> Result<(), ShapeError> {
    for line in lines {
        for seg in &line.path.0 {
            let ok = match *seg {
                Segment::MoveTo(p) | Segment::LineTo(p) => coordinate_ok(p),
                Segment::CurveTo(a, b, c) => {
                    coordinate_ok(a) && coordinate_ok(b) && coordinate_ok(c)
                }
                Segment::Close => true,
            };
            if !ok {
                return Err(ShapeError::Coordinate);
            }
        }
    }
    Ok(())
}
