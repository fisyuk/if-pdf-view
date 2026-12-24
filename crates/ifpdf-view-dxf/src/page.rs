//! The page of a drawing: one PDF page of the drawing's real
//! size with a margin round it, its lines in their colors on the ground, each layer an optional
//! content group. Equal input gives equal bytes: no date, no `/ID`, no compression.

use std::collections::BTreeSet;
use std::fmt::Write;

use ifpdf_view_extension::Stopped;
use ifpdf_view_shapes::geom::Bbox;
use ifpdf_view_shapes::{Path, Point, Segment};

use crate::{DxfDrawing, Shown};

/// The gray of the ground under the drawing: black, as the programs that draw have it.
///
const GROUND: u8 = 0;
/// Color 7, and a line with no color: the ground's opposite.
const OPPOSITE: u8 = 255 - GROUND;
/// The width of a line, points: a line is an axis, and this is its thinnest at full strength.
const WIDTH: f64 = 0.02;
/// The margin round the drawing: this part of its longer side, and at least so many points.
const MARGIN: f64 = 0.05;
const MARGIN_LEAST: f64 = 1.0;
/// The longest side of a drawing, points: 70 m.
const SIDE_MAX: f64 = 200_000.0;
/// The grays 250 to 254: the published tables differ, these stand until measured.
const GRAYS: [u8; 5] = [51, 91, 132, 173, 214];
/// The stop is looked at once in so many paths.
const PATHS_A_LOOK: usize = 1024;

/// Why there is no page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unpaged {
    /// No path to draw.
    Empty,
    /// A side over [`SIDE_MAX`].
    Far,
    Stopped,
}

/// The PDF of `paths`, made by [`DxfDrawing::paths`] of this `drawing`.
pub(crate) fn page(
    drawing: &DxfDrawing,
    paths: &[Path],
    stopped: &Stopped,
) -> Result<Vec<u8>, Unpaged> {
    let b = extent(paths, stopped)?;
    let (w, h) = (b.x1 - b.x0, b.y1 - b.y0);
    if !(w <= SIDE_MAX && h <= SIDE_MAX) {
        return Err(Unpaged::Far);
    }
    let m = (w.max(h) * MARGIN).max(MARGIN_LEAST);
    let size = [w + 2.0 * m, h + 2.0 * m];
    let shift = Point {
        x: m - b.x0,
        y: m - b.y0,
    };
    let (content, used) = content(drawing, paths, size, shift, stopped)?;

    // The catalog, the pages, the page and its content, then a group for each layer.
    const GROUPS: usize = 5;
    let layers: Vec<_> = (drawing.layers.iter().enumerate())
        .filter(|(place, _)| used.contains(place))
        .zip(GROUPS..)
        .map(|((place, layer), id)| (place, layer, id))
        .collect();
    let refs = |off_alone: bool| -> String {
        (layers.iter())
            .filter(|(_, layer, _)| layer.off || !off_alone)
            .map(|(.., id)| format!("{id} 0 R "))
            .collect()
    };
    let names: String = (layers.iter())
        .map(|(place, _, id)| format!("/L{place} {id} 0 R "))
        .collect();
    let [all, off] = [refs(false), refs(true)];
    let [all, off] = [all.trim_end(), off.trim_end()];
    let mut media = String::new();
    numbers(&mut media, &[0.0, 0.0, size[0], size[1]]);
    let mut art = String::new();
    numbers(&mut art, &[m, m, m + w, m + h]);
    let mut objects = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [{all}] \
             /D << /Order [{all}] /OFF [{off}] >> >> >>"
        ),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [{}] /ArtBox [{}] \
             /Resources << /Properties << {names}>> >> /Contents 4 0 R >>",
            media.trim_end(),
            art.trim_end()
        ),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
    ];
    objects.extend(layers.iter().map(|(_, layer, _)| {
        let name: String = (layer.name.encode_utf16())
            .map(|unit| format!("{unit:04X}"))
            .collect();
        format!("<< /Type /OCG /Name <FEFF{name}> >>")
    }));

    let mut pdf = "%PDF-1.7\n".to_string();
    let mut xref = String::new();
    for (id, object) in (1..).zip(&objects) {
        let _ = writeln!(xref, "{:010} 00000 n ", pdf.len());
        let _ = writeln!(pdf, "{id} 0 obj\n{object}\nendobj");
    }
    let (count, start) = (objects.len() + 1, pdf.len());
    let _ = write!(
        pdf,
        "xref\n0 {count}\n0000000000 65535 f \n{xref}\
         trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n"
    );
    Ok(pdf.into_bytes())
}

/// The page's content, and the places of the layers it shows.
fn content(
    drawing: &DxfDrawing,
    paths: &[Path],
    [width, height]: [f64; 2],
    shift: Point,
    stopped: &Stopped,
) -> Result<(String, BTreeSet<usize>), Unpaged> {
    let mut out = String::new();
    numbers(&mut out, &[part(GROUND)]);
    out.push_str("g ");
    numbers(&mut out, &[0.0, 0.0, width, height]);
    out.push_str("re f\n");
    numbers(&mut out, &[WIDTH]);
    out.push_str("w 1 j 1 J\n");
    let mut used = BTreeSet::new();
    // What the last path was shown by.
    let mut last: Option<Shown> = None;
    for (i, (path, shown)) in paths.iter().zip(shown(drawing)).enumerate() {
        if i % PATHS_A_LOOK == 0 && stopped.is_set() {
            return Err(Unpaged::Stopped);
        }
        let same = last.is_some_and(|last| last.layer == shown.layer);
        if !same {
            if last.is_some() {
                out.push_str("EMC\n");
            }
            let _ = writeln!(out, "/OC /L{} BDC", shown.layer);
            used.insert(shown.layer);
        }
        if !same || last.is_some_and(|last| last.color != shown.color) {
            match color(shown.color) {
                // A gray is of black ink alone.
                [r, g, b] if r == g && g == b => {
                    numbers(&mut out, &[part(r)]);
                    out.push_str("G\n");
                }
                rgb => {
                    numbers(&mut out, &rgb.map(part));
                    out.push_str("RG\n");
                }
            }
        }
        last = Some(shown);
        draw(&mut out, path, shift);
    }
    if last.is_some() {
        out.push_str("EMC");
    }
    Ok((out, used))
}

/// What each path of [`DxfDrawing::paths`] is shown by, in its order.
fn shown(drawing: &DxfDrawing) -> impl Iterator<Item = Shown> + '_ {
    (drawing.paths.iter())
        .filter(|path| path.group < drawing.groups.len())
        .map(|path| path.shown)
}

/// One path, stroked.
fn draw(out: &mut String, path: &Path, shift: Point) {
    for segment in &path.0 {
        let (points, operator): (&[Point], _) = match segment {
            Segment::MoveTo(p) => (std::slice::from_ref(p), "m "),
            Segment::LineTo(p) => (std::slice::from_ref(p), "l "),
            Segment::CurveTo(a, b, c) => (&[*a, *b, *c], "c "),
            Segment::Close => (&[], "h "),
        };
        for p in points {
            numbers(out, &[p.x + shift.x, p.y + shift.y]);
        }
        out.push_str(operator);
    }
    out.push_str("S\n");
}

/// Numbers with a space after each, at most 4 decimals (0.00004 mm).
fn numbers(out: &mut String, values: &[f64]) {
    for value in values {
        let start = out.len();
        let _ = write!(out, "{value:.4}");
        let kept = out.trim_end_matches('0').trim_end_matches('.').len();
        out.truncate(kept.max(start));
        if out.get(start..) == Some("-0") {
            out.truncate(start);
            out.push('0');
        }
        out.push(' ');
    }
}

/// A channel of 255 as a PDF has it.
fn part(channel: u8) -> f64 {
    f64::from(channel) / 255.0
}

/// The color of a number of group code 62.
fn color(number: Option<u8>) -> [u8; 3] {
    const FULL: u8 = u8::MAX;
    match number {
        Some(1) => [FULL, 0, 0],
        Some(2) => [FULL, FULL, 0],
        Some(3) => [0, FULL, 0],
        Some(4) => [0, FULL, FULL],
        Some(5) => [0, 0, FULL],
        Some(6) => [FULL, 0, FULL],
        Some(8) => [128; 3],
        Some(9) => [192; 3],
        Some(n @ 10..=249) => {
            // 24 hues by 15 degrees, each at five strengths, pure and pale.
            let strength = match n % 10 / 2 {
                0 => 1.0,
                1 => 0.65,
                2 => 0.5,
                3 => 0.3,
                _ => 0.15,
            };
            let least = if n % 2 == 1 { 0.5 } else { 0.0 };
            // The hue in sixths of the circle, 0 red.
            let hue = f64::from(n / 10 - 1) / 4.0;
            // 1 within a sixth of the channel's own hue, falling to 0 over the next.
            [0.0, 2.0, 4.0].map(|own: f64| {
                let away = (hue - own).abs();
                let pure = (2.0 - away.min(6.0 - away)).clamp(0.0, 1.0);
                (255.0 * strength * (least + (1.0 - least) * pure)).round() as u8
            })
        }
        Some(n @ 250..=254) => [GRAYS.get(usize::from(n - 250)).copied().unwrap_or(FULL); 3],
        Some(255) => [FULL; 3],
        Some(0 | 7) | None => [OPPOSITE; 3],
    }
}

/// The least rectangle over the paths, a curve by its extremes: its control points lie outside it.
fn extent(paths: &[Path], stopped: &Stopped) -> Result<Bbox, Unpaged> {
    let mut b = Bbox::of_points([]);
    let mut take = |p: Point| {
        b.x0 = b.x0.min(p.x);
        b.y0 = b.y0.min(p.y);
        b.x1 = b.x1.max(p.x);
        b.y1 = b.y1.max(p.y);
    };
    for (i, path) in paths.iter().enumerate() {
        if i % PATHS_A_LOOK == 0 && stopped.is_set() {
            return Err(Unpaged::Stopped);
        }
        let mut at = Point { x: 0.0, y: 0.0 };
        for segment in &path.0 {
            match *segment {
                Segment::MoveTo(p) | Segment::LineTo(p) => {
                    take(p);
                    at = p;
                }
                Segment::CurveTo(p1, p2, p3) => {
                    let x = [at.x, p1.x, p2.x, p3.x];
                    let y = [at.y, p1.y, p2.y, p3.y];
                    for t in turns(x).into_iter().chain(turns(y)) {
                        if t > 0.0 && t < 1.0 {
                            take(Point {
                                x: cubic(x, t),
                                y: cubic(y, t),
                            });
                        }
                    }
                    take(p3);
                    at = p3;
                }
                Segment::Close => {}
            }
        }
    }
    if b.x0 > b.x1 {
        return Err(Unpaged::Empty);
    }
    Ok(b)
}

/// The parameters where a cubic of one axis turns: the roots of its derivative, not finite where
/// there is none.
fn turns([p0, p1, p2, p3]: [f64; 4]) -> [f64; 2] {
    let a = p3 - 3.0 * p2 + 3.0 * p1 - p0;
    let b = 2.0 * (p2 - 2.0 * p1 + p0);
    let c = p1 - p0;
    let q = -0.5 * (b + (b * b - 4.0 * a * c).sqrt().copysign(b));
    [q / a, c / q]
}

/// A cubic of one axis at `t`.
fn cubic([p0, p1, p2, p3]: [f64; 4], t: f64) -> f64 {
    let s = 1.0 - t;
    s * s * s * p0 + 3.0 * s * s * t * p1 + 3.0 * s * t * t * p2 + t * t * t * p3
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read_dxf;

    /// The pairs of `text`, written `code value` a line, as a DXF writes them.
    fn pairs(text: &str) -> String {
        (text.lines().map(str::trim).filter(|line| !line.is_empty()))
            .map(|line| {
                let (code, value) = line.split_once(' ').expect("a code and its value");
                format!("{code}\n{value}\n")
            })
            .collect()
    }

    fn line(layer: &str, color: &str, [x0, y0, x1, y1]: [f64; 4]) -> String {
        format!("0 LINE\n8 {layer}\n{color}\n10 {x0}\n20 {y0}\n11 {x1}\n21 {y1}\n")
    }

    /// The PDF of a drawing of these sections, a unit of it `mm` millimeters.
    fn paged(tables: &str, blocks: &str, entities: &str, mm: f64) -> Result<Vec<u8>, Unpaged> {
        let section = |name: &str, inside: &str| format!("0 SECTION\n2 {name}\n{inside}0 ENDSEC\n");
        let tables = format!("0 TABLE\n2 LAYER\n{tables}0 ENDTAB\n");
        let text = section("TABLES", &tables)
            + &section("BLOCKS", blocks)
            + &section("ENTITIES", entities)
            + "0 EOF\n";
        let drawing = read_dxf(pairs(&text).as_bytes()).expect("a drawing");
        let paths = (drawing.paths(crate::DxfUnit::Millimeters, mm)).expect("its paths");
        page(&drawing, &paths, &Stopped::never())
    }

    /// Millimeters in a point.
    const POINT: f64 = 25.4 / 72.0;

    /// The page of a drawing 100 x 40 points: the ground, the runs of a layer, the colors, a block
    /// shown by the layer it is inserted on, the groups with the one that is off, the boxes.
    #[test]
    fn the_page_is_written() {
        let layer = |name: &str, color: i32| format!("0 LAYER\n2 {name}\n70 0\n62 {color}\n");
        let tables = layer("Red", 1) + &layer("Unused", 3) + &layer("Off", -8) + &layer("Стены", 7);
        let blocks = "0 BLOCK\n2 INNER\n".to_string()
            + &line("0", "", [0.0, 0.0, 10.0, 0.0])
            + "0 ENDBLK\n0 BLOCK\n2 OUTER\n0 INSERT\n8 0\n2 INNER\n0 ENDBLK\n";
        let entities = line("Red", "", [0.0, 0.0, 100.0, 0.0])
            + &line("Red", "62 7", [100.0, 0.0, 100.0, 40.0])
            + &line("Стены", "", [100.0, 40.0, 0.0, 40.0])
            + &line("Red", "", [0.0, 40.0, 0.0, 0.0])
            + &line("Off", "", [50.0, 0.0, 50.0, 40.0])
            + "0 INSERT\n8 Red\n2 INNER\n10 20\n20 10\n"
            + "0 INSERT\n8 Off\n2 OUTER\n10 20\n20 20\n";
        let pdf = paged(&tables, &blocks, &entities, POINT).expect("a page");
        let pdf = String::from_utf8(pdf).expect("text alone");
        let content = "\
0 g 0 0 110 50 re f
0.02 w 1 j 1 J
/OC /L0 BDC
1 0 0 RG
5 5 m 105 5 l S
1 G
105 5 m 105 45 l S
EMC
/OC /L3 BDC
1 G
105 45 m 5 45 l S
EMC
/OC /L0 BDC
1 0 0 RG
5 45 m 5 5 l S
EMC
/OC /L2 BDC
0.502 G
55 5 m 55 45 l S
EMC
/OC /L0 BDC
1 0 0 RG
25 15 m 35 15 l S
EMC
/OC /L2 BDC
0.502 G
25 25 m 35 25 l S
EMC
endstream";
        let written = pdf.split_once("stream\n").expect("a stream").1;
        let written = written.split_once("\nendobj").expect("its end").0;
        assert_eq!(written, content);
        for part in [
            "/MediaBox [0 0 110 50] /ArtBox [5 5 105 45] ",
            "/Properties << /L0 5 0 R /L2 6 0 R /L3 7 0 R >>",
            "/OCProperties << /OCGs [5 0 R 6 0 R 7 0 R] \
             /D << /Order [5 0 R 6 0 R 7 0 R] /OFF [6 0 R] >> >>",
            "5 0 obj\n<< /Type /OCG /Name <FEFF005200650064> >>",
            "6 0 obj\n<< /Type /OCG /Name <FEFF004F00660066> >>",
            "7 0 obj\n<< /Type /OCG /Name <FEFF042104420435043D044B> >>",
        ] {
            assert!(pdf.contains(part), "{part}:\n{pdf}");
        }
    }

    /// The boxes of the only page of `pdf`: the page's, then the drawing's.
    fn boxes(pdf: &[u8]) -> [Vec<f64>; 2] {
        let pdf = String::from_utf8_lossy(pdf);
        ["/MediaBox [", "/ArtBox ["].map(|name| {
            let after = pdf.split_once(name).expect("the box").1;
            let inside = after.split_once(']').expect("its end").0;
            (inside.split(' ').map(|n| n.parse().expect("a number"))).collect()
        })
    }

    /// The quarter from the end of the major axis to that of the minor of an ellipse with the half
    /// axes 200 and 100 turned by 30 degrees: x = 200 cos 30° cos t - 100 sin 30° sin t falls from
    /// 100√3 to -50, y = 200 sin 30° cos t + 100 cos 30° sin t rises from 100 to
    /// √(100² + (50√3)²) = 50√7 and falls to 50√3. And a drawing of no size has a page.
    #[test]
    fn the_extent_is_that_of_the_curves() {
        let root = f64::sqrt;
        let (major, quarter) = ([100.0 * root(3.0), 100.0], std::f64::consts::FRAC_PI_2);
        let ellipse = format!(
            "0 ELLIPSE\n8 0\n10 0\n20 0\n11 {}\n21 {}\n40 0.5\n41 0\n42 {quarter}\n",
            major[0], major[1]
        );
        let [_, art] = boxes(&paged("", "", &ellipse, POINT).expect("a page"));
        let size = [art[2] - art[0], art[3] - art[1]];
        let expected = [
            100.0 * root(3.0) + 50.0,
            50.0 * root(7.0) - 50.0 * root(3.0),
        ];
        for (size, expected) in size.iter().zip(expected) {
            assert!((size - expected).abs() < 0.001, "{size} and {expected}");
        }

        let point = "0 SPLINE\n8 0\n71 1\n40 0\n40 0\n40 1\n40 1\n10 7\n20 7\n10 7\n20 7\n";
        let [media, art] = boxes(&paged("", "", point, POINT).expect("a page"));
        assert_eq!(media, [0.0, 0.0, 2.0, 2.0]);
        assert_eq!(art, [1.0; 4]);
    }



    #[test]
    fn colors_follow_the_table() {
        let table = [
            (8, [0x80, 0x80, 0x80]),
            (9, [0xC0, 0xC0, 0xC0]),
            (11, [0xFF, 0x80, 0x80]),
            (22, [0xA6, 0x29, 0x00]),
            (33, [0xA6, 0x7C, 0x53]),
            (44, [0x80, 0x60, 0x00]),
            (66, [0x39, 0x4D, 0x00]),
            (77, [0x39, 0x4D, 0x26]),
            (109, [0x13, 0x26, 0x18]),
            (163, [0x53, 0x68, 0xA6]),
            (200, [0xBF, 0x00, 0xFF]),
            (231, [0xFF, 0x80, 0xBF]),
        ];
        for (number, rgb) in table {
            let found = color(Some(number));
            let near = found.iter().zip(rgb).all(|(a, b)| a.abs_diff(b) <= 1);
            assert!(near, "{number}: {found:?} and {rgb:?}");
        }
    }
}
