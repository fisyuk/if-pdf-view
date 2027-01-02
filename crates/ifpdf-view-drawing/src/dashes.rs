//! The dashed lines of a page of lines. The page has every
//! line whole, and every fill, in a marked-content level by the rules of the extensions' interface
//! (`ifpdf-view-extension`, "A page of lines") that tells its dashes and may tell its color; here the
//! levels are read, the dashes laid on the lines, and the inks of the colors told drawn: a pixel of
//! such a page has the inks of its line's or its fill's color, told or its own paint's, for in the
//! picture a dashed line covers what its gaps show.

use std::collections::HashMap;
use std::fmt::Write;
use std::sync::Arc;

use ifpdf_geometry::{Edge, Ink, Kind, Marked, Node, Object, PageGeometry, Paint, Properties};
use ifpdf_host::Cancel;
use ifpdf_view_document::{Document, Tilt};
use ifpdf_view_extension::{LINES_COLOR, LINES_CORNERS, LINES_DASH, LINES_TAG};

use crate::colors::plates;
use crate::{DrawError, Region, engine_error, engine_of, page_of, preview_options, refused};

/// A gap shorter than this is not drawn, device pixels: a level dash covers every pixel it touches,
/// so a shorter gap would show on slanted lines alone.
const GAP: f64 = 2.0;
/// The cosine of the greatest turn between two curved pieces that go on in one direction, some 1°,
/// and how far from the other's direction the end of one may lie by the rounding of the numbers
/// alone, points.
const ONWARD: f64 = 0.99985;
const ROUNDED: f64 = 3.0e-4;
/// How much of a period a line may lack and yet have it: the page's numbers have 4 decimals, so of
/// two lines of just so many periods one is a hair shorter.
const LACK: f64 = 1.0e-3;

/// How a line is dashed.
#[derive(Debug, PartialEq)]
pub(crate) struct Pattern {
    /// Points, a dash and a gap in turn.
    pub(crate) lengths: Vec<f64>,
    /// It begins anew at each corner.
    pub(crate) corners: bool,
}

/// How far from the crop box's sides those of the ground may lie, points.
const COVERS: f64 = 0.01;
/// The engine keeps a bounded number of a page's lists, and cuts an object it cannot read.
const CUT: &str = "the list of its level could not be read whole";

/// The level round that of a line of a pattern of a hatch: View's
/// own, written by `ifpdf-view-dxf` alone (`page.rs` there).
const HATCH_TAG: &str = "IFPDFHatch";

/// What that level tells of the lines of a pattern.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Hatch {
    /// The widest line, points, at which they are drawn; none: they always are.
    pub(crate) widest: Option<f64>,
    /// They are the dashes and dots of their lines.
    pub(crate) dashes: bool,
}

/// What the level of a line or a fill tells.
#[derive(Default)]
struct Level {
    /// The operands of `g` or of `rg`; none where the object shows its own paint.
    color: Option<Vec<f64>>,
    pattern: Option<Arc<Pattern>>,
}

/// The color of a line or a fill.
#[derive(Debug)]
pub(crate) enum Color {
    /// Told by the level: the operands of `g` or of `rg`.
    Told(Vec<f64>),
    /// Of the object's own paint: the samples by the plates' names in View.
    Own(Vec<(String, u8)>),
}

/// What tells two colors apart; the list of the inks of a paint is one for all paints like it.
#[derive(PartialEq, Eq, Hash)]
enum Key {
    Told(Vec<u64>),
    Own(*const Ink),
}

/// An object as its level tells it.
#[derive(Debug)]
pub(crate) struct Thing {
    /// The places of the colors of its fill and of its stroke.
    pub(crate) fill: Option<usize>,
    pub(crate) stroke: Option<usize>,
    pub(crate) pattern: Option<Arc<Pattern>>,
}

/// What the page's levels tell of its lines.
#[derive(Debug)]
pub(crate) struct Told {
    /// The colors, each once.
    pub(crate) colors: Vec<Color>,
    /// Every line and every fill but the ground, by its object.
    pub(crate) objects: HashMap<u32, Thing>,
    /// The page has fills beside its ground.
    pub(crate) fills: bool,
}

/// The first object, in paint order, that breaks a rule of a page with levels, and the rule.
#[derive(Debug, PartialEq)]
pub(crate) struct Wrong {
    pub(crate) object: u32,
    pub(crate) reason: &'static str,
}

/// The level is ours by its tag alone, whether its list can be read or not.
fn ours(level: &Marked) -> bool {
    level.tag.as_deref() == Some(LINES_TAG.as_bytes())
}

/// What may be the ground of the page with the crop box `crop`: its first object where that is a filled
/// path in no level of ours that keeps [`rule_of_ground`], and so is visible, for it is in no layer. A
/// page with no ground may begin with a solid of the drawing: on a
/// page with levels [`told`] asks more of it, and of every page [`crate::geometry::Painted`] asks once
/// a walk that it is one rectangle.
pub(crate) fn ground(geometry: &PageGeometry, crop: Option<[f64; 4]>) -> Option<&Object> {
    first_fill(geometry).filter(|first| rule_of_ground(first, crop).is_none())
}

/// The first object of the page where that is a filled path in no level of ours.
fn first_fill(geometry: &PageGeometry) -> Option<&Object> {
    let first = geometry.objects().first()?;
    let level = first
        .marked
        .and_then(|at| geometry.marked().get(at as usize));
    let ground = first.kind == Kind::Path && first.fill.is_some() && !level.is_some_and(ours);
    ground.then_some(first)
}

/// What the object breaks of the rule of the ground, which holds on every page of lines.
fn rule_of_ground(object: &Object, crop: Option<[f64; 4]>) -> Option<&'static str> {
    let [x0, y0, x1, y1] = object.bounds;
    let covers = crop.is_some_and(|[left, bottom, right, top]| {
        x0 <= left + COVERS && y0 <= bottom + COVERS && x1 >= right - COVERS && y1 >= top - COVERS
    });
    if object.stroke.is_some() {
        Some("in no level of lines, and no ground, for it is stroked too")
    } else if !object.oc.is_empty() {
        Some("in no level of lines, and no ground, for it is in a layer")
    } else if !covers {
        Some("in no level of lines, and no ground, for it does not cover the crop box")
    } else {
        None
    }
}

/// The rule the ground of a page with levels breaks: there its inks have to be its own too.
fn no_ground(object: &Object, crop: Option<[f64; 4]>) -> Option<&'static str> {
    let own = object.fill.as_ref().is_some_and(in_own_inks);
    rule_of_ground(object, crop)
        .or_else(|| (!own).then_some("the ground is not painted in inks of its own"))
}

/// The paint is of inks whose samples it tells itself: not converted, no pattern, not `All`, for which
/// there is no plate.
fn in_own_inks(paint: &Paint) -> bool {
    let known = |ink: &Ink| ink.tint.is_some() && ink.name != b"All";
    !paint.converted
        && paint.pattern.is_none()
        && !paint.inks.is_empty()
        && paint.inks.iter().all(known)
}

/// The samples of the inks of a paint by the plates' names in View, without those of a tint that
/// varies.
pub(crate) fn inks_of(paint: &Paint) -> Vec<(String, u8)> {
    (paint.inks.iter())
        .filter_map(|ink| {
            let sample = (ink.tint?.clamp(0.0, 1.0) * 255.0).round() as u8;
            Some((ifpdf_view_document::info::name(&ink.name), sample))
        })
        .collect()
}

/// What the levels of a page with the crop box `crop` tell; none where no object stands in one of
/// ours. A page that has one and breaks a rule of the interface ("A page of lines") is wrong whole.
pub(crate) fn told(geometry: &PageGeometry, crop: Option<[f64; 4]>) -> Result<Option<Told>, Wrong> {
    let levels: Vec<Option<Result<Level, &'static str>>> = (geometry.marked().iter())
        .map(|level| ours(level).then(|| listed(&level.properties)))
        .collect();
    if levels.iter().all(Option::is_none) {
        return Ok(None);
    }
    let mut places: HashMap<Key, usize> = HashMap::new();
    let mut colors = Vec::new();
    let mut objects = HashMap::new();
    let mut fills = false;
    let ground = first_fill(geometry).map(|ground| ground.index);
    for object in geometry.objects() {
        if object.fill.is_none() && object.stroke.is_none() {
            continue;
        }
        let wrong = |reason: &'static str| Wrong {
            object: object.index,
            reason,
        };
        if ground == Some(object.index) {
            match no_ground(object, crop) {
                Some(reason) => return Err(wrong(reason)),
                None => continue,
            }
        }
        if !matches!(object.kind, Kind::Path | Kind::Text) {
            return Err(wrong("an image, an image mask or a shading"));
        }
        let level = object
            .marked
            .and_then(|at| levels.get(at as usize)?.as_ref());
        let level = match level {
            Some(Ok(level)) => level,
            Some(Err(reason)) => return Err(wrong(reason)),
            None => return Err(wrong("in no level of lines")),
        };
        let mut place = |paint: &Paint| {
            if paint.pattern.is_some() {
                return Err(wrong("painted by a pattern"));
            }
            let key = match &level.color {
                Some(color) => Key::Told(color.iter().map(|part| part.to_bits()).collect()),
                None if in_own_inks(paint) => Key::Own(paint.inks.as_ptr()),
                None => {
                    return Err(wrong(
                        "not painted in inks of its own, and its level has no color",
                    ));
                }
            };
            Ok(*places.entry(key).or_insert_with(|| {
                colors.push(match &level.color {
                    Some(color) => Color::Told(color.clone()),
                    None => Color::Own(inks_of(paint)),
                });
                colors.len() - 1
            }))
        };
        fills |= object.fill.is_some();
        let thing = Thing {
            fill: object.fill.as_ref().map(&mut place).transpose()?,
            stroke: object.stroke.as_ref().map(&mut place).transpose()?,
            pattern: level.pattern.clone(),
        };
        objects.insert(object.index, thing);
    }
    Ok(Some(Told {
        colors,
        objects,
        fills,
    }))
}

/// The lines of the patterns of hatches, by their objects: those whose level of ours stands right in
/// one of [`HATCH_TAG`]. A list that does not read has neither key.
pub(crate) fn hatches(geometry: &PageGeometry) -> HashMap<u32, Hatch> {
    let levels = geometry.marked();
    let level = |at: u32| levels.get(at as usize);
    let of = |object: &Object| {
        let own = level(object.marked?).filter(|own| ours(own))?;
        let round = level(own.below?)?;
        (round.tag.as_deref() == Some(HATCH_TAG.as_bytes())).then(|| hatch(&round.properties))
    };
    (geometry.objects().iter())
        .filter_map(|object| Some((object.index, of(object)?)))
        .collect()
}

fn hatch(properties: &Properties) -> Hatch {
    let list = match properties {
        Properties::Inline(list) => list,
        Properties::Named {
            entry: Some(list), ..
        } => list,
        _ => return Hatch::default(),
    };
    let Node::Dict(entries) = &**list else {
        return Hatch::default();
    };
    let mut out = Hatch::default();
    for (key, value) in entries {
        match (&**key, value) {
            (b"Widest", Node::Int(value)) => out.widest = Some(*value as f64),
            (b"Widest", Node::Real(value)) => out.widest = Some(*value),
            (b"Dashes", Node::Bool(value)) => out.dashes = *value,
            _ => {}
        }
    }
    out
}

/// What the property list of a level of ours tells, or the rule it breaks.
fn listed(properties: &Properties) -> Result<Level, &'static str> {
    match properties {
        Properties::Absent => Ok(Level::default()),
        Properties::Inline(list) => read(list),
        Properties::Named {
            entry: Some(list), ..
        } => read(list),
        _ => Err("the list of its level is not in /Properties, or cannot be read"),
    }
}

/// A list as the page writes it, itself direct or a reference: [`LINES_COLOR`] with one number or
/// three, [`LINES_DASH`] for a dashed line, [`LINES_CORNERS`] `true` where its pattern begins anew at
/// corners.
fn read(list: &Node) -> Result<Level, &'static str> {
    let entries = match list {
        Node::Object { node, .. } => &**node,
        list => list,
    };
    let entries = match entries {
        Node::Dict(entries) => entries,
        Node::Cut => return Err(CUT),
        _ => return Err("the list of its level is no dictionary"),
    };
    let numbers = |node: &Node| -> Option<Vec<f64>> {
        let Node::Array(items) = node else {
            return None;
        };
        (items.iter())
            .map(|item| match item {
                Node::Int(value) => Some(*value as f64),
                Node::Real(value) => Some(*value),
                _ => None,
            })
            .map(|value| value.filter(|value| value.is_finite() && *value >= 0.0))
            .collect()
    };
    let (mut color, mut lengths, mut corners) = (None, None, false);
    for (key, value) in entries {
        if *value == Node::Cut {
            return Err(CUT);
        }
        match std::str::from_utf8(key) {
            Ok(LINES_COLOR) => {
                let parts = numbers(value).filter(|parts| {
                    matches!(parts.len(), 1 | 3) && parts.iter().all(|part| *part <= 1.0)
                });
                color = Some(parts.ok_or("/Color is not one or three numbers from 0 to 1")?);
            }
            Ok(LINES_DASH) => {
                let parts = numbers(value)
                    .filter(|parts| parts.len() % 2 == 0 && parts.iter().sum::<f64>() > 0.0);
                lengths = Some(parts.ok_or(
                    "/Dash is not an even number of lengths, none negative, their sum over 0",
                )?);
            }
            Ok(LINES_CORNERS) => {
                let Node::Bool(value) = value else {
                    return Err("/Corners is not a boolean");
                };
                corners = *value;
            }
            _ => return Err("the list of its level has an unknown key"),
        }
    }
    let pattern = lengths.map(|lengths| Arc::new(Pattern { lengths, corners }));
    Ok(Level { color, pattern })
}

/// The samples of each of `colors` by the plates' names in View, as the plates of `document` have
/// them: squares of 3 x 3 pixels side by side on a page made for it, drawn by the options and
/// profiles of the plates, each read in its middle.
pub(crate) fn samples(
    document: &Document,
    colors_of: &[&[f64]],
    cancel: &Cancel,
) -> Result<Vec<Vec<(String, u8)>>, DrawError> {
    const SIDE: usize = 3;
    let across = colors_of.len().isqrt().max(1);
    let down = colors_of.len().div_ceil(across).max(1);
    // From the top left, as the raster goes.
    let corner = |i: usize| [i % across * SIDE, i / across * SIDE];
    let [width, height] = [across * SIDE, down * SIDE];
    let mut content = String::new();
    for (i, color) in colors_of.iter().enumerate() {
        for part in *color {
            let _ = write!(content, "{part} ");
        }
        let fill = if color.len() == 1 { "g" } else { "rg" };
        let [x, y] = corner(i);
        let y = height - y - SIDE;
        let _ = writeln!(content, "{fill} {x} {y} {SIDE} {SIDE} re f");
    }
    let swatches = Document::open(pdf([width, height], "", &content))
        .map_err(|error| refused(error.code(), error))?;
    let side = |value: usize| u32::try_from(value).unwrap_or(u32::MAX);
    let region = Region {
        x: 0,
        y: 0,
        width: side(width),
        height: side(height),
    };
    let profiles = plates(document)?;
    let options = preview_options((false, Tilt::NONE, 72), region, None, cancel, &profiles, 2)?;
    let page = page_of(&swatches, 1)?;
    let preview = ifpdf_preview::preview_plates_max_k(engine_of(&swatches)?, &page, &options, 1)
        .map_err(engine_error)?;
    let plates = preview.plates;
    if (plates.width, plates.height) != (region.width, region.height) {
        return Err(refused("draw.region", "the colors of the lines"));
    }
    let mut out = vec![Vec::new(); colors_of.len()];
    for plane in plates.planes {
        let ifpdf_render::Samples::U8(samples) = plane.samples else {
            return Err(refused("draw.bits", "16-bit plates"));
        };
        let name = ifpdf_view_document::info::name(plane.name.as_bytes());
        for (i, inks) in out.iter_mut().enumerate() {
            let [x, y] = corner(i).map(|v| v + SIDE / 2);
            let sample = samples.get(y * width + x).copied();
            inks.push((name.clone(), sample.unwrap_or(0)));
        }
    }
    Ok(out)
}

/// A PDF of one page of this size with these entries of its resources and this content.
pub(crate) fn pdf([width, height]: [usize; 2], resources: &str, content: &str) -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] /Contents 4 0 R \
             /Resources << {resources} >> >>"
        ),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
    ];
    let mut out = "%PDF-1.7\n".to_owned();
    let mut xref = String::new();
    for (id, object) in (1..).zip(&objects) {
        let _ = writeln!(xref, "{:010} 00000 n ", out.len());
        let _ = writeln!(out, "{id} 0 obj\n{object}\nendobj");
    }
    let (count, start) = (objects.len() + 1, out.len());
    let _ = write!(
        out,
        "xref\n0 {count}\n0000000000 65535 f \n{xref}\
         trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n"
    );
    out.into_bytes()
}

/// A subpath of a dashed line or a part of one, exact: its cubics, a straight piece one with its
/// control points at its thirds.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Track {
    pub(crate) start: [f64; 2],
    pub(crate) pieces: Vec<[[f64; 2]; 3]>,
    pub(crate) closed: bool,
}

impl Track {
    /// The subpath of an edge of a whole page; a closed one goes back to its start.
    pub(crate) fn of(edge: &Edge) -> Option<Track> {
        let (start, mut pieces, closed) = match edge {
            Edge::Curves {
                start,
                segments,
                closed,
            } => (*start, segments.clone(), *closed),
            Edge::Line { points, closed } => (*points.first()?, straights(points), *closed),
            Edge::Hairline { points } => (*points.first()?, straights(points), false),
            _ => return None,
        };
        let end = pieces.last().map_or(start, |piece| piece[2]);
        if closed && end != start {
            pieces.push(straight(end, start));
        }
        Some(Track {
            start,
            pieces,
            closed,
        })
    }

    /// The parts a pattern lies on, each on its own: the whole subpath, or with corners what lies
    /// between them. A straight piece is a part; curved ones that go on in one direction are
    /// one. The only part of a closed subpath with no corner is closed. A subpath of one place is a
    /// part with no pieces.
    pub(crate) fn parts(&self, corners: bool) -> Vec<Track> {
        let mut at = self.start;
        let mut pieces = Vec::new();
        for &piece in &self.pieces {
            if piece.iter().any(|point| *point != at) {
                pieces.push([at, piece[0], piece[1], piece[2]]);
            }
            at = piece[2];
        }
        if pieces.is_empty() {
            return vec![Track {
                start: self.start,
                pieces: Vec::new(),
                closed: false,
            }];
        }
        let corner = |a: &[[f64; 2]; 4], b: &[[f64; 2]; 4]| corners && !onward(a, b);
        let shut = self.closed
            && (pieces.first().zip(pieces.last()))
                .is_some_and(|(first, last)| !corner(last, first))
            && !pieces.array_windows().any(|[a, b]| corner(a, b));
        let parts = pieces.chunk_by(|a, b| !corner(a, b)).map(|part| Track {
            start: part.first().map_or(self.start, |piece| piece[0]),
            pieces: part.iter().map(|[_, a, b, c]| [*a, *b, *c]).collect(),
            closed: shut,
        });
        parts.collect()
    }

    /// Whether the box round its points and control points, which holds all of it, meets `area`.
    fn meets(&self, [x0, y0, x1, y1]: [f64; 4]) -> bool {
        let [x, y] = self.start;
        let mut bounds = [x, y, x, y];
        for &[x, y] in self.pieces.iter().flatten() {
            let [a, b, c, d] = bounds;
            bounds = [a.min(x), b.min(y), c.max(x), d.max(y)];
        }
        let [a, b, c, d] = bounds;
        a <= x1 && c >= x0 && b <= y1 && d >= y0
    }
}

pub(crate) fn straight(a: [f64; 2], b: [f64; 2]) -> [[f64; 2]; 3] {
    let third = |t: f64| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    [third(1.0 / 3.0), third(2.0 / 3.0), b]
}

fn straights(points: &[[f64; 2]]) -> Vec<[[f64; 2]; 3]> {
    let sides = points.array_windows();
    sides.map(|[a, b]| straight(*a, *b)).collect()
}

/// Whether both pieces are curved and `b` goes on in the direction `a` ends in.
fn onward(a: &[[f64; 2]; 4], b: &[[f64; 2]; 4]) -> bool {
    // The engine gives a line its control points at its thirds, to the last digits; a curve of the
    // page has them rounded to 4 decimals.
    let curved = |[p, c, d, q]: &[[f64; 2]; 4]| {
        let [one, two, _] = straight(*p, *q);
        let near = 1.0e-9
            * (p.iter()
                .chain(q)
                .fold(1.0, |most: f64, v| most.max(v.abs())));
        [(c, one), (d, two)].iter().any(|(own, third)| {
            (own[0] - third[0]).abs() > near || (own[1] - third[1]).abs() > near
        })
    };
    let from = |p: &[f64; 2], q: &[f64; 2]| [q[0] - p[0], q[1] - p[1]];
    let some = |ways: [[f64; 2]; 3]| {
        let mut ways = ways.into_iter().map(|way| (way, way[0].hypot(way[1])));
        ways.find(|(_, length)| *length > 0.0)
    };
    let end = some([from(&a[2], &a[3]), from(&a[1], &a[3]), from(&a[0], &a[3])]);
    let begin = some([from(&b[0], &b[1]), from(&b[0], &b[2]), from(&b[0], &b[3])]);
    let (Some((u, l)), Some((v, m))) = (end, begin) else {
        return false;
    };
    let along = u[0] * v[0] + u[1] * v[1];
    let across = (u[0] * v[1] - u[1] * v[0]).abs();
    curved(a)
        && curved(b)
        && along > 0.0
        && (along >= ONWARD * l * m || across <= ROUNDED * (l + m))
}

/// Lays `pattern` on `part`, one of [`Track::parts`], flattened within `tolerance`: the dashes
/// that meet `area` go to `out` as polylines in their order along it, a dot as one point. `pixel` is
/// the length of a device pixel, and `into` how far the round end of a dash of the line's weight
/// reaches past that of the thinnest line: a dash is drawn in by it.
///
pub(crate) fn lay(
    part: &Track,
    pattern: &Pattern,
    [tolerance, pixel, into]: [f64; 3],
    area: [f64; 4],
    out: &mut Vec<Vec<[f64; 2]>>,
) {
    // Most parts of a long line lie outside a tile.
    if !part.meets(area) {
        return;
    }
    // A subpath of one place is a point, which a dash covers.
    if part.pieces.is_empty() {
        out.push(vec![part.start]);
        return;
    }
    let line = Line::of(part, tolerance);
    let least = [GAP * pixel, into];
    let gaps = Gaps::of(&pattern.lengths, line.length(), part.closed, least);
    // Where the last dash given begins: one that meets the area twice is given once.
    let mut given = f64::NEG_INFINITY;
    for [from, to] in line.within(area) {
        let Some(gaps) = &gaps else {
            out.push(line.points);
            break;
        };
        for dash in gaps.dashes(from, to) {
            if dash[0] > given {
                given = dash[0];
                out.push(line.cut(gaps.drawn_in(dash, into)));
            }
        }
    }
}

/// The dash `points` drawn in by `into`, as [`lay`] draws those of a line in.
pub(crate) fn shorter(points: Vec<[f64; 2]>, into: f64) -> Vec<[f64; 2]> {
    let line = Line::through(points);
    line.cut(between([0.0, line.length()], into))
}

/// The dash `from`–`to` drawn in by `into` at both ends, a shorter one to the point in its middle.
fn between([from, to]: [f64; 2], into: f64) -> [f64; 2] {
    if to - from > 2.0 * into {
        [from + into, to - into]
    } else {
        [(from + to) / 2.0; 2]
    }
}

/// A polyline with the length up to each of its points.
struct Line {
    points: Vec<[f64; 2]>,
    lengths: Vec<f64>,
}

impl Line {
    fn of(track: &Track, tolerance: f64) -> Line {
        let mut points = vec![track.start];
        let mut from = track.start;
        for &[one, two, to] in &track.pieces {
            crate::geometry::flatten([from, one, two, to], tolerance, &mut points);
            from = to;
        }
        Line::through(points)
    }

    fn through(points: Vec<[f64; 2]>) -> Line {
        let mut length = 0.0;
        let mut lengths = vec![0.0];
        for [p, q] in points.array_windows() {
            length += (q[0] - p[0]).hypot(q[1] - p[1]);
            lengths.push(length);
        }
        Line { points, lengths }
    }

    fn length(&self) -> f64 {
        self.lengths.last().copied().unwrap_or(0.0)
    }

    /// The stretches of the line within `area`, by the length along it, in order.
    fn within(&self, [x0, y0, x1, y1]: [f64; 4]) -> Vec<[f64; 2]> {
        let mut out: Vec<[f64; 2]> = Vec::new();
        let sides = self
            .points
            .array_windows()
            .zip(self.lengths.array_windows());
        for ([p, q], [from, to]) in sides {
            // The part of the side between the lines through the area's sides.
            let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
            for (p, q, low, high) in [(p[0], q[0], x0, x1), (p[1], q[1], y0, y1)] {
                if p == q {
                    if !(low..=high).contains(&p) {
                        t1 = f64::NEG_INFINITY;
                    }
                } else {
                    let [a, b] = [(low - p) / (q - p), (high - p) / (q - p)];
                    t0 = t0.max(a.min(b));
                    t1 = t1.min(a.max(b));
                }
            }
            if t0 > t1 {
                continue;
            }
            let part = [t0, t1].map(|t| from + (to - from) * t);
            match out.last_mut() {
                Some(last) if last[1] >= part[0] => last[1] = part[1],
                _ => out.push(part),
            }
        }
        out
    }

    /// The point at `length` along the line, on the side that begins at the point `side`.
    fn at(&self, side: usize, length: f64) -> Option<[f64; 2]> {
        let (p, q) = (self.points.get(side)?, self.points.get(side + 1)?);
        let (from, to) = (self.lengths.get(side)?, self.lengths.get(side + 1)?);
        let t = ((length - from) / (to - from).max(f64::MIN_POSITIVE)).clamp(0.0, 1.0);
        Some([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t])
    }

    /// The line from one length to another; one point where they are the same.
    fn cut(&self, [from, to]: [f64; 2]) -> Vec<[f64; 2]> {
        // The first point past the start, and the first not before the end.
        let first = self.lengths.partition_point(|length| *length <= from);
        let end = self.lengths.partition_point(|length| *length < to);
        let last = self.points.len().saturating_sub(2);
        let mut out = Vec::new();
        out.extend(self.at(first.saturating_sub(1).min(last), from));
        if to > from {
            out.extend(self.points.get(first..end).into_iter().flatten());
            out.extend(self.at(end.saturating_sub(1).min(last), to));
        }
        out
    }
}

/// The gaps of a pattern laid on a part, by the length along it.
struct Gaps {
    /// Those of one period, each from the period's start.
    period: Vec<[f64; 2]>,
    /// The length of a period, where the first starts and how many there are.
    length: f64,
    start: f64,
    count: f64,
    /// The length of the part, and whether a gap closes it.
    end: f64,
    shut: bool,
}

impl Gaps {
    /// None where the part is solid: shorter than the pattern, or with less than `least` left of
    /// every gap once the dashes beside it, drawn in by `into`, have reached over it.
    fn of(pattern: &[f64], end: f64, closed: bool, [least, into]: [f64; 2]) -> Option<Gaps> {
        // A dash too short to be drawn in by all of it is a point in its middle.
        let over = |dash: Option<&f64>| (into - dash.copied().unwrap_or(0.0) / 2.0).max(0.0);
        let mut length = 0.0;
        let mut period = Vec::new();
        for (i, part) in pattern.iter().enumerate() {
            let from = length;
            length += part;
            if i % 2 == 0 {
                continue;
            }
            // By the pattern's own lengths: the same on every part of a page.
            let before = over(pattern.get(i - 1));
            let after = over(pattern.get(i + 1).or(pattern.first()));
            if *part - before - after >= least && *part > 0.0 {
                period.push([from, length]);
            }
        }
        let last = period.last()?;
        let whole = (end / length + LACK).floor();
        if whole < 1.0 {
            return None;
        }
        let shut = closed && last[1] == length;
        // A closed part has whole periods, stretched to fit, so that there is no seam.
        let count = if closed {
            (end / length).round()
        } else {
            whole
        };
        let stretch = match end / (count * length) {
            // On an open one the first and the last dash share what the whole periods leave.
            stretch if closed || stretch < 1.0 => stretch,
            _ => 1.0,
        };
        for gap in &mut period {
            *gap = gap.map(|v| v * stretch);
        }
        let length = length * stretch;
        let first = pattern.first()? * stretch;
        Some(Gaps {
            start: match closed {
                true => 0.0,
                false => (end - count * length - first) / 2.0,
            },
            period,
            length,
            count,
            end,
            shut,
        })
    }

    /// The dash `from`–`to` drawn in by `into` at each end that has a gap, a shorter one to the point
    /// in its middle; the ends of the part stay where they are.
    fn drawn_in(&self, [from, to]: [f64; 2], into: f64) -> [f64; 2] {
        match (!self.shut && from <= 0.0, !self.shut && to >= self.end) {
            (true, true) => [from, to],
            (true, false) => [from, (to - into).max(from)],
            (false, true) => [(from + into).min(to), to],
            (false, false) => between([from, to], into),
        }
    }

    /// The dashes that meet the lengths `from` to `to`, those before passed over by division.
    fn dashes(&self, from: f64, to: f64) -> impl Iterator<Item = [f64; 2]> + '_ {
        // The gap `at` places after the first of the period `turn`.
        let gap = move |turn: f64, at: usize| {
            let base = self.start + turn * self.length;
            self.period.get(at).map(|gap| gap.map(|v| base + v))
        };
        let next = move |turn: f64, at: usize| match at + 1 < self.period.len() {
            true => (turn, at + 1),
            false => (turn + 1.0, 0),
        };
        let first = ((from - self.start) / self.length - 1.0).floor();
        let mut place = (first.clamp(0.0, self.count), 0);
        let mut begin = match place.0 > 0.0 {
            true => gap(place.0 - 1.0, self.period.len() - 1).map_or(0.0, |gap| gap[1]),
            false => 0.0,
        };
        let mut over = false;
        std::iter::from_fn(move || {
            while !over && begin <= to {
                let (turn, at) = place;
                let found = gap(turn, at).filter(|_| turn < self.count);
                let dash = [begin, found.map_or(self.end, |gap| gap[0]).max(begin)];
                match found {
                    Some(gap) => (begin, place) = (gap[1], next(turn, at)),
                    None => {
                        over = true;
                        if self.shut {
                            return None;
                        }
                    }
                }
                if dash[1] >= from {
                    return Some(dash);
                }
            }
            None
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [f64; 4] = [-1e12, -1e12, 1e12, 1e12];

    fn open(points: &[[f64; 2]]) -> Track {
        Track {
            start: points[0],
            pieces: straights(points),
            closed: false,
        }
    }

    /// The dashes of `track`, a device pixel `pixel` long, drawn in by `into`.
    fn laid(
        track: &Track,
        lengths: &[f64],
        corners: bool,
        [pixel, into]: [f64; 2],
    ) -> Vec<Vec<[f64; 2]>> {
        let pattern = Pattern {
            lengths: lengths.to_vec(),
            corners,
        };
        let mut out = Vec::new();
        for part in track.parts(corners) {
            lay(&part, &pattern, [1e-4, pixel, into], ALL, &mut out);
        }
        out
    }

    /// Where each dash begins and ends by one coordinate.
    fn ends(dashes: &[Vec<[f64; 2]>], axis: usize) -> Vec<[f64; 2]> {
        (dashes.iter())
            .map(|dash| [dash[0], dash[dash.len() - 1]].map(|point| point[axis]))
            .collect()
    }

    fn near(found: &[[f64; 2]], expected: &[[f64; 2]], what: &str) {
        let same =
            |(a, b): (&[f64; 2], &[f64; 2])| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3);
        assert!(
            found.len() == expected.len() && found.iter().zip(expected).all(same),
            "{what}: {found:?} for {expected:?}"
        );
    }

    /// The arc of a circle of radius 10 round the origin over the eighths `from` to `to` of a turn,
    /// a piece for each two.
    fn arc(from: i32, to: i32) -> Track {
        let at = |eighth: i32| {
            let (y, x) = (f64::from(eighth) * std::f64::consts::FRAC_PI_4).sin_cos();
            [10.0 * x, 10.0 * y]
        };
        let handle = 4.0 / 3.0 * (std::f64::consts::PI / 8.0).tan();
        let piece = |eighth: usize| {
            let eighth = eighth as i32 + from;
            let (a, b) = (at(eighth), at(eighth + 2));
            let one = [a[0] - handle * a[1], a[1] + handle * a[0]];
            let two = [b[0] + handle * b[1], b[1] - handle * b[0]];
            // As the page writes them.
            [one, two, b].map(|point| point.map(|v| (v * 1e4).round() / 1e4))
        };
        Track {
            start: at(from),
            pieces: (0..(to - from) as usize).step_by(2).map(piece).collect(),
            closed: to - from == 8,
        }
    }

    /// An open line has at each end at least half the first dash, one too short for the pattern is
    /// solid, a dash of no length is a point, and a gap under two device pixels is not drawn.
    ///
    ///
    #[test]
    fn a_line_begins_and_ends_with_a_dash() {
        let line = |length: f64| open(&[[0.0, 0.0], [length, 0.0]]);
        type Row<'a> = (f64, &'a [f64], [f64; 2], &'a [[f64; 2]]);
        let four = [2.0, 0.5, 0.0, 1.0];
        let rows: [Row; 12] = [
            (
                10.0,
                &[2.0, 1.0],
                [0.1, 0.0],
                &[[0.0, 1.5], [2.5, 4.5], [5.5, 7.5], [8.5, 10.0]],
            ),
            (2.9, &[2.0, 1.0], [0.1, 0.0], &[[0.0, 2.9]]),
            // Three periods but for the page's rounding.
            (
                8.9999,
                &[2.0, 1.0],
                [0.1, 0.0],
                &[[0.0, 1.0], [2.0, 4.0], [5.0, 7.0], [8.0, 9.0]],
            ),
            (
                5.2,
                &[2.0, 0.5, 0.0, 0.5],
                [0.1, 0.0],
                &[[0.0, 2.1], [2.6, 2.6], [3.1, 5.2]],
            ),
            (
                10.0,
                &four,
                [0.1, 0.0],
                &[[0.0, 2.5], [3.0, 3.0], [4.0, 6.0], [6.5, 6.5], [7.5, 10.0]],
            ),
            (
                10.0,
                &four,
                [0.3, 0.0],
                &[[0.0, 3.0], [4.0, 6.5], [7.5, 10.0]],
            ),
            (10.0, &four, [0.6, 0.0], &[[0.0, 10.0]]),
            // Dots alone, the first and the last at the ends.
            (
                3.0,
                &[0.0, 1.0],
                [0.1, 0.0],
                &[[0.0, 0.0], [1.0, 1.0], [2.0, 2.0], [3.0, 3.0]],
            ),
            // Drawn in: the inner ends alone at the ends of the line.
            (
                10.0,
                &[2.0, 1.0],
                [0.1, 0.4],
                &[[0.0, 1.1], [2.9, 4.1], [5.9, 7.1], [8.9, 10.0]],
            ),
            // Dashes too short for it, half of one at each end of the line: points.
            (
                9.0,
                &[2.0, 1.0],
                [0.1, 1.2],
                &[[0.0, 0.0], [3.0, 3.0], [6.0, 6.0], [9.0, 9.0]],
            ),
            // The dash of 0.5 reaches 0.25 over each gap, that of 2 over none: of the two gaps one has
            // less than two pixels left.
            (
                10.0,
                &[2.0, 0.5, 0.5, 1.0],
                [0.15, 0.5],
                &[[0.0, 2.5], [4.5, 6.5], [8.5, 10.0]],
            ),
            // A dot reaches over the gaps beside it by all of `into`.
            (
                5.4,
                &[2.0, 0.6, 0.0, 0.6],
                [0.1, 0.3],
                &[[0.0, 1.8], [2.7, 2.7], [3.6, 5.4]],
            ),
        ];
        for (length, pattern, pixel, expected) in rows {
            let dashes = laid(&line(length), pattern, false, pixel);
            let what = format!("{pattern:?} on {length}, a pixel and into {pixel:?}");
            near(&ends(&dashes, 0), expected, &what);
            for (dash, [from, to]) in dashes.iter().zip(expected) {
                assert_eq!(dash.len() == 1, from == to, "{what}: {dash:?}");
            }
        }

        // Closed, by the length along a circle of radius 10: a gap at its start, then a dash over it,
        // for its last gap is too short to be drawn.
        let circle = arc(0, 8);
        let around = 10.0 * std::f64::consts::TAU;
        for (pattern, count, gap) in [
            (&[2.0, 1.0][..], 21.0, [2.0, 3.0]),
            (&[2.0, 1.0, 1.0, 0.1], 15.0, [2.0, 3.0]),
        ] {
            let period = around / count;
            let stretch = period / pattern.iter().sum::<f64>();
            let gap = gap.map(|v| v * stretch);
            let shut = pattern.len() == 2;
            let mut expected = vec![[if shut { 0.4 } else { 0.0 }, gap[0] - 0.4]];
            expected.extend((1..count as usize).map(|i| {
                let from = (i - 1) as f64 * period;
                [from + gap[1] + 0.4, from + period + gap[0] - 0.4]
            }));
            if !shut {
                expected.push([around - period + gap[1] + 0.4, around]);
            }
            let dashes = laid(&circle, pattern, false, [0.1, 0.4]);
            let along = |[x, y]: [f64; 2]| (10.0 * y.atan2(x) + 0.1).rem_euclid(around) - 0.1;
            let found: Vec<_> = (dashes.iter())
                .map(|dash| [dash[0], dash[dash.len() - 1]].map(along))
                .map(|[from, to]| [from, if to < from { to + around } else { to }])
                .collect();
            near(&found, &expected, &format!("{pattern:?} on a circle"));
        }
    }

    /// With corners each straight piece is a line of its own and curved pieces that go on in one
    /// direction are one; a closed line with no corner has whole periods, whatever it says of
    /// corners.
    #[test]
    fn a_pattern_begins_anew_at_corners_alone() {
        let legs = open(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]]);
        let one = [[0.0, 1.5], [2.5, 4.5], [5.5, 7.5], [8.5, 10.0]];
        let dashes = laid(&legs, &[2.0, 1.0], true, [0.1, 0.0]);
        near(&ends(&dashes[..4], 0), &one, "the first leg");
        near(&ends(&dashes[4..], 1), &one, "the second leg");
        let dashes = laid(&legs, &[2.0, 1.0], false, [0.1, 0.0]);
        let along = |[x, y]: [f64; 2]| x + y;
        let ends = |dash: &Vec<[f64; 2]>| [dash[0], dash[dash.len() - 1]].map(along);
        let dashes: Vec<_> = dashes.iter().map(ends).collect();
        let six = [
            [0.0, 2.0],
            [3.0, 5.0],
            [6.0, 8.0],
            [9.0, 11.0],
            [12.0, 14.0],
            [15.0, 17.0],
        ];
        near(
            &dashes,
            &[&six[..], &[[18.0, 20.0]]].concat(),
            "one line of 20",
        );

        // 62.83 long: 21 periods.
        let circle = arc(0, 8);
        let turn = std::f64::consts::TAU / 21.0;
        for corners in [false, true] {
            let dashes = laid(&circle, &[2.0, 1.0], corners, [0.1, 0.0]);
            let angle = |[x, y]: [f64; 2]| y.atan2(x).rem_euclid(std::f64::consts::TAU);
            let found: Vec<_> = (dashes.iter())
                .map(|dash| [dash[0], dash[dash.len() - 1]].map(angle))
                .collect();
            let expected: Vec<_> = (0..21)
                .map(|i| [f64::from(i), f64::from(i) + 2.0 / 3.0].map(|v| v * turn))
                .collect();
            near(&found, &expected, "a circle");
        }

        let three = arc(1, 7);
        let [with, without] = [true, false].map(|own| laid(&three, &[2.0, 1.0], own, [0.1, 0.0]));
        assert_eq!(with, without, "an arc of three pieces");
        // A straight piece that touches it is a part of its own.
        let mut longer = three.clone();
        let [x, y] = longer.pieces[2][2];
        longer.pieces.push(straight([x, y], [x + 7.0, y + 7.0]));
        let dashes = laid(&longer, &[2.0, 1.0], true, [0.1, 0.0]);
        assert_eq!(dashes[..with.len()], with);
        assert_eq!(dashes.len(), with.len() + 4);
    }

    /// Of a line of 10^9 periods the dashes about the area alone are made.
    #[test]
    fn the_dashes_before_the_area_are_passed_over() {
        let line = open(&[[0.0, 0.0], [3e9, 0.0]]);
        let pattern = Pattern {
            lengths: vec![2.0, 1.0],
            corners: false,
        };
        let area = [1.5e9, -1.0, 1.5e9 + 300.0, 1.0];
        let mut out = Vec::new();
        lay(&line, &pattern, [0.1, 0.1, 0.0], area, &mut out);
        assert!((100..=102).contains(&out.len()), "{}", out.len());
        for dash in &out {
            assert!(dash[1][0] >= area[0] && dash[0][0] <= area[2], "{dash:?}");
        }
    }
}
