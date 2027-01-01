//! The painted widths of a page's strokes. The
//! engine's geometry tells where a stroke lies and not how wide it is, so the page is walked by its
//! interpreter once more, and each stroke of that walk is paired with an object of the geometry.
//!
//! The walk is set as `ifpdf_geometry::PageGeometry::new` sets its own. That the two number the
//! strokes alike is no promise of the engine: where the pairs do not agree, the page has no widths,
//! never a wrong one.

use ifpdf_content::{
    AnnotationChoice, Color, ColorSpace, Flow, GState, Interpreter, Omitted, Options, Paint,
    PaintKind, Scope, Segment, Sink,
};
use ifpdf_geometry::{Kind, Object};
use ifpdf_host::Cancel;
use ifpdf_view_document::Document;

use crate::{DrawError, PaintNames, Painted, canceled, engine_of, page_of, refused};

/// How much more a matrix may scale one way than the other for a stroke to have one width.
const EVEN: f64 = 1.01;

/// How far a box may stick out of the walk's own by rounding, in points.
const ROUNDING: f64 = 1e-3;

/// The box round the origin of a glyph its outline lies in, in ems: the walk reads no outline.
const GLYPH: [f64; 4] = [-3.0, -3.0, 4.0, 4.0];

/// The widths of a page's strokes in points, by their objects ([`crate::PaintedEdge::object`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Widths(Vec<(u32, Option<f64>)>);

impl Widths {
    /// How many strokes have one width.
    pub fn known(&self) -> usize {
        self.0.iter().filter(|(_, width)| width.is_some()).count()
    }

    /// The width of the stroke of `object`, 0 for a hairline; none where the object has no stroke,
    /// and where its matrix scales one way more than the other, so that the stroke has not one
    /// width.
    pub fn of(&self, object: u32) -> Option<f64> {
        let at = self.0.binary_search_by_key(&object, |(index, _)| *index);
        self.0.get(at.ok()?)?.1
    }
}

/// A stroke of the walk.
#[derive(Clone, Copy, Debug)]
struct Stroke {
    kind: Kind,
    width: Option<f64>,
    /// What the stroke lies in: left, bottom, right, top.
    within: [f64; 4],
}

impl Painted {
    /// How many objects of the page have a stroke.
    pub fn stroked(&self) -> usize {
        let objects = self.engine().objects().iter();
        objects.filter(|object| object.stroke.is_some()).count()
    }

    /// The widths of the strokes of `page` of `document`, which this is the geometry of; none where
    /// the walk does not find the strokes the geometry has.
    pub fn widths(
        &self,
        document: &Document,
        page: usize,
        cancel: &Cancel,
    ) -> Result<Option<Widths>, DrawError> {
        let strokes = strokes(document, page, self.stroked(), self.left_out(), cancel)?;
        Ok(paired(self.engine().objects(), &strokes))
    }
}

/// The strokes of `page` in paint order without those of `left_out`, no more than one past `most`.
fn strokes(
    document: &Document,
    page: usize,
    most: usize,
    left_out: &PaintNames,
    cancel: &Cancel,
) -> Result<Vec<Stroke>, DrawError> {
    let page = page_of(document, page)?;
    let engine = engine_of(document)?;
    let options = Options {
        annotations: AnnotationChoice::WithoutMarkup,
        ..Options::default()
    };
    let mut interpreter = Interpreter::with_layers(engine, engine.layers_ignored(), options);
    interpreter.set_gs_reading(true);
    interpreter.set_viewer_appearances(true);
    interpreter.set_cancel(cancel.clone());
    interpreter.set_left_out(left_out.clone());
    let mut walk = Walk {
        most,
        strokes: Vec::new(),
    };
    let outcome = interpreter.run(&page, &mut walk);
    if canceled(cancel) {
        return Err(DrawError::Canceled);
    }
    outcome.map_err(|error| refused(error.code(), error))?;
    Ok(walk.strokes)
}

/// The widths by the objects, where the strokes of the walk are those of the objects: as many, each
/// of its object's kind, each object in its stroke's box or clipped away.
fn paired(objects: &[Object], strokes: &[Stroke]) -> Option<Widths> {
    let stroked = || objects.iter().filter(|object| object.stroke.is_some());
    if stroked().count() != strokes.len() {
        return None;
    }
    (stroked().zip(strokes))
        .map(|(object, stroke)| {
            let [left, bottom, right, top] = object.bounds;
            let [l, b, r, t] = stroke.within;
            let empty = left > right || bottom > top;
            let inside = left >= l - ROUNDING
                && bottom >= b - ROUNDING
                && right <= r + ROUNDING
                && top <= t + ROUNDING;
            (object.kind == stroke.kind && (empty || inside))
                .then_some((object.index, stroke.width))
        })
        .collect::<Option<_>>()
        .map(Widths)
}

struct Walk {
    most: usize,
    strokes: Vec<Stroke>,
}

impl Walk {
    fn add(
        &mut self,
        kind: Kind,
        state: &GState<'_>,
        points: impl Iterator<Item = [f64; 2]>,
    ) -> Flow {
        let [larger, smaller] = scales(&state.ctm.exact);
        let line = &state.line;
        // How far a stroke reaches past its path: ISO 32000-2, 8.4.3.3 to 8.4.3.5.
        let corner = if line.join == 0 {
            line.miter.max(std::f64::consts::SQRT_2)
        } else {
            std::f64::consts::SQRT_2
        };
        let reach = line.width / 2.0 * larger * corner;
        let [left, bottom, right, top] = around(points);
        let within = [left - reach, bottom - reach, right + reach, top + reach];
        // The geometry has no object of a stroke it cannot place.
        if !reach.is_finite() || within.iter().any(|side| side.is_nan()) {
            return Flow::Continue;
        }
        let width = if line.width == 0.0 {
            Some(0.0)
        } else {
            // The mean of the two, for an even one its scale.
            (larger <= smaller * EVEN).then(|| line.width * (larger * smaller).sqrt())
        };
        self.strokes.push(Stroke {
            kind,
            width,
            within,
        });
        if self.strokes.len() > self.most {
            Flow::Stop
        } else {
            Flow::Continue
        }
    }
}

impl Sink for Walk {
    fn omitted(&mut self, _: Omitted) {}

    /// As the geometry's walk.
    fn draws_broken_cmaps(&self) -> bool {
        true
    }

    fn enter(&mut self, scope: &Scope<'_>) -> Flow {
        match scope {
            // No object of the geometry lies in either.
            Scope::SoftMask { .. } | Scope::Pattern { .. } => Flow::Skip,
            // A glyph procedure shown in mode 3 or 7 is not rendered (ISO 32000-2, 9.3.6, Table 104).
            Scope::Glyph { render: 3 | 7, .. } => Flow::Skip,
            // Left out of the geometry: its place hangs on the sheet.
            Scope::Annotation { annotation, .. } if annotation.pending().fixed_print => Flow::Skip,
            _ => Flow::Continue,
        }
    }

    fn paint(&mut self, paint: &Paint<'_>) -> Flow {
        let state = paint.state;
        if !paint.visible || !inks(&state.stroke) {
            return Flow::Continue;
        }
        let ctm = &state.ctm.exact;
        match &paint.kind {
            PaintKind::Path {
                path, stroke: true, ..
            } => {
                let points = path.segments.iter().flat_map(points).flatten();
                self.add(Kind::Path, state, points.map(|point| apply(ctm, point)))
            }
            PaintKind::Text { font, glyphs }
                if font.type3.is_none()
                    && !glyphs.is_empty()
                    && matches!(state.text.render, 1 | 2 | 5 | 6) =>
            {
                let [left, bottom, right, top] = GLYPH;
                let corners = [[left, bottom], [right, bottom], [right, top], [left, top]];
                let points = (glyphs.iter())
                    .filter_map(|glyph| glyph.matrix.as_ref())
                    .flat_map(|matrix| corners.map(|corner| apply(&matrix.exact, corner)));
                self.add(Kind::Text, state, points)
            }
            _ => Flow::Continue,
        }
    }
}

/// Whether the color paints: a Pattern space without a pattern and a Separation `None` do not.
fn inks(color: &Color<'_>) -> bool {
    match &color.pattern {
        Some(pattern) if pattern.tiling => !pattern.uncolored || !no_ink(&color.space),
        Some(pattern) => (pattern.shading.as_ref()).is_none_or(|(space, _)| !no_ink(space)),
        None => !matches!(*color.space, ColorSpace::Pattern { .. }) && !no_ink(&color.space),
    }
}

fn no_ink(space: &ColorSpace) -> bool {
    match space {
        ColorSpace::Separation { name, cut, .. } => name.as_bytes() == b"None" && !cut,
        ColorSpace::Indexed { base, .. } | ColorSpace::Pattern { base: Some(base) } => no_ink(base),
        _ => false,
    }
}

/// The control points of a segment.
fn points(segment: &Segment) -> [Option<[f64; 2]>; 4] {
    match *segment {
        Segment::Move(x, y) | Segment::Line(x, y) => [Some([x, y]), None, None, None],
        Segment::Curve(ax, ay, bx, by, x, y) => {
            [Some([ax, ay]), Some([bx, by]), Some([x, y]), None]
        }
        Segment::Rect(x, y, w, h) => [[x, y], [x + w, y], [x + w, y + h], [x, y + h]].map(Some),
        Segment::Close => [None; 4],
    }
}

fn apply([a, b, c, d, e, f]: &[f64; 6], [x, y]: [f64; 2]) -> [f64; 2] {
    [a * x + c * y + e, b * x + d * y + f]
}

/// The box round the points; an inverted one round none.
fn around(points: impl Iterator<Item = [f64; 2]>) -> [f64; 4] {
    let none = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    points.fold(none, |[left, bottom, right, top], [x, y]| {
        [left.min(x), bottom.min(y), right.max(x), top.max(y)]
    })
}

/// How much a matrix scales the way it scales most and the way it scales least: its singular
/// values.
fn scales([a, b, c, d, ..]: &[f64; 6]) -> [f64; 2] {
    // The sum and the difference of the two, each a length: no square root of a difference.
    let sum = (a + d).hypot(b - c);
    let difference = (a - d).hypot(b + c);
    [(sum + difference) / 2.0, (sum - difference).abs() / 2.0]
}

#[cfg(test)]
mod tests {
    use ifpdf_view_document::testing::{form, objects_pages_pdf, stream};

    use super::*;
    use crate::LayerChoice;

    /// the widths by the objects, and none at all where the
    /// strokes are not the geometry's.
    #[test]
    fn the_widths_of_the_strokes_by_their_objects() {
        let objects = vec![
            form("", "<< >>", "5 w 10 10 m 60 10 l S"),
            stream(
                "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 10 10] \
                 /XStep 10 /YStep 10 /Resources << >>",
                b"7 w 0 5 m 10 5 l S",
            ),
            form(
                "/Group << /S /Transparency /CS /DeviceGray >>",
                "<< >>",
                "1 g 0 0 200 100 re f 9 w 0 50 m 200 50 l S",
            ),
            stream("", b"1000 0 d0 100 w 0 0 m 1000 0 l S"),
        ];
        let resources = "<< /XObject << /F 3 0 R >> /Pattern << /P 4 0 R >> /Font << /T << /Type \
                         /Font /Subtype /Type1 /BaseFont /Helvetica >> /D << /Type /Font \
                         /Subtype /Type3 /FontBBox [0 0 0 0] /FontMatrix [.001 0 0 .001 0 0] \
                         /CharProcs << /line 6 0 R >> /Encoding << /Differences [97 /line] >> \
                         /FirstChar 97 /LastChar 97 /Widths [1000] /Resources << >> >> >> \
                         /ExtGState << /M << /SMask << /Type /Mask /S /Luminosity /G 5 0 R >> \
                         >> >> >>";
        // What a stroke is painted by, and the width it has.
        let rows: &[(&str, &[Option<f64>])] = &[
            ("1 w 10 10 m 60 10 l S", &[Some(1.0)]),
            ("20 w 10 40 m 60 40 l S", &[Some(20.0)]),
            ("2 0 0 2 0 0 cm 3 w 10 10 m 60 10 l S", &[Some(6.0)]),
            ("BT /T 24 Tf 1 Tr 0.5 w 10 60 Td (Wide) Tj ET", &[Some(0.5)]),
            ("2 0 0 1 0 0 cm 4 w 10 10 m 60 60 l S", &[None]),
            ("/F Do 1 0 0 1 60 30 cm /F Do", &[Some(5.0), Some(5.0)]),
            ("/Pattern cs /P scn 100 0 50 50 re f", &[]),
            ("/M gs 2 w 10 80 m 60 80 l S", &[Some(2.0)]),
            // The procedures of a Type 3 font in mode 3 are not rendered: no stroke of theirs.
            ("BT /D 20 Tf 3 Tr 10 20 Td (a) Tj ET", &[]),
            ("3 w 10 90 m 60 90 l S", &[Some(3.0)]),
        ];
        let content: String = (rows.iter())
            .map(|(content, _)| format!("q {content} Q\n"))
            .collect();
        let pages = [[String::new(), resources.to_owned(), content]];
        let document = Document::open(objects_pages_pdf("", objects, &pages)).expect("a page");
        let cancel = Cancel::new();
        let painted =
            Painted::new(&document, 1, &LayerChoice::Document, &cancel).expect("the geometry");
        let widths = painted.widths(&document, 1, &cancel).expect("a walk");
        let widths = widths.expect("the strokes are the geometry's");
        let objects = painted.engine().objects();
        let found: Vec<_> = (objects.iter())
            .filter(|object| object.stroke.is_some())
            .map(|object| widths.of(object.index))
            .collect();
        let expected: Vec<_> = rows.iter().flat_map(|(_, widths)| *widths).collect();
        assert_eq!(found.len(), expected.len());
        for (at, (found, expected)) in found.iter().zip(expected).enumerate() {
            let near = match (found, expected) {
                (Some(found), Some(expected)) => (found - expected).abs() < 1e-9,
                (found, expected) => found == expected,
            };
            assert!(near, "stroke {at}: {found:?}, not {expected:?}");
        }

        let mut strokes =
            strokes(&document, 1, painted.stroked(), painted.left_out(), &cancel).expect("a walk");
        strokes.remove(1);
        assert_eq!(paired(objects, &strokes), None);
    }
}
