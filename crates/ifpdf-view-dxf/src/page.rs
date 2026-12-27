//! The page of a drawing: one PDF page of the drawing's real
//! size with a margin round it, its lines in their colors on the background, each layer an optional
//! content group. Equal input gives equal bytes: no date, no `/ID`, no compression.

use std::collections::BTreeSet;
use std::fmt::Write;

use ifpdf_view_extension::Stopped;
use ifpdf_view_shapes::geom::Bbox;
use ifpdf_view_shapes::{Path, Point, Segment};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::line_types::Lists;
use crate::names::readable;
use crate::{Color, DxfDrawing, Shown};

/// What a drawing is shown on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Background {
    /// Black, a part of the page, as the programs that draw have it.
    #[default]
    Black,
    /// The bare page.
    White,
    /// The bare page, the light lines on it darkened ([`darkened`]).
    Darkened,
}

/// The greatest relative luminance whose contrast to white, 1.05 / (L + 0.05), is 3: what the
/// parts of a graphic one must see have at least
/// (<https://www.w3.org/TR/WCAG22/#non-text-contrast>).
const LIGHTEST: f64 = 0.3;
/// A separate path under a pixel across and down may mark none (width 0, [`content`]), so one whose
/// box is smaller than this on both sides, points, begins with a point of its own: a pixel at 25 % on
/// a display of scale 1, or this part of the page's longer side where that is more.
const SHORT: f64 = 4.0;
const SHORT_PART: f64 = 1.0 / 256.0;
/// The margin round the drawing: this part of its longer side, and at least so many points.
const MARGIN: f64 = 0.05;
const MARGIN_LEAST: f64 = 1.0;
/// The longest side of a drawing, points: 70 m.
pub(crate) const SIDE_MAX: f64 = 200_000.0;
/// The grays 250 to 254: the published tables differ, these stand until measured.
const GRAYS: [u8; 5] = [51, 91, 132, 173, 214];
/// The stop is looked at once in so many paths.
pub(crate) const PATHS_A_LOOK: usize = 1024;

/// Why there is no page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unpaged {
    /// No path to draw.
    Empty,
    /// A side over [`SIDE_MAX`].
    Far,
    Stopped,
}

/// The PDF of `paths`, made by [`DxfDrawing::paths`] of this `drawing`, on `background`; `lists`, made
/// for the same paths and background, tells how they are dashed. With it the box of the lines, which
/// is the page's `/ArtBox`, where the paths have it.
pub(crate) fn page(
    drawing: &DxfDrawing,
    paths: &[Path],
    background: Background,
    lists: &Lists,
    stopped: &Stopped,
) -> Result<(Vec<u8>, Bbox), Unpaged> {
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
    let (content, used) = content(drawing, paths, background, lists, size, shift, stopped)?;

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
    let mut names: String = (layers.iter())
        .map(|(place, _, id)| format!("/L{place} {id} 0 R "))
        .collect();
    if let Lists::Of { lists, .. } = lists {
        for (i, list) in lists.iter().enumerate() {
            let _ = write!(names, "/D{i} {list} ");
        }
    }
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
        let name: String = (readable(&layer.name).encode_utf16())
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
    Ok((pdf.into_bytes(), b))
}

/// The page's content, and the places of the layers it shows.
fn content(
    drawing: &DxfDrawing,
    paths: &[Path],
    background: Background,
    lists: &Lists,
    [width, height]: [f64; 2],
    shift: Point,
    stopped: &Stopped,
) -> Result<(String, BTreeSet<usize>), Unpaged> {
    let mut out = String::new();
    if background == Background::Black {
        out.push_str("0 g ");
        numbers(&mut out, &[0.0, 0.0, width, height]);
        out.push_str("re f\n");
    }
    // Width 0 is the thinnest line of the device, one pixel at every zoom (ISO 32000-2, 8.4.3.2). The
    // standard advises against it, for it depends on the device: here that is what is wanted, and this
    // PDF is View's alone, never saved.
    out.push_str("0 w 1 j 1 J\n");
    let short = SHORT.max(width.max(height) * SHORT_PART);
    let mut used = BTreeSet::new();
    // What the last path was shown by, and the list of its level.
    let mut last: Option<Shown> = None;
    let mut level = None;
    for (i, (path, drawn)) in paths.iter().zip(drawing.drawn()).enumerate() {
        if i % PATHS_A_LOOK == 0 && stopped.is_set() {
            return Err(Unpaged::Stopped);
        }
        let shown = drawn.shown;
        let list = match lists {
            Lists::Of { of, .. } => of.get(i).copied(),
            Lists::None | Lists::TooLarge => None,
        };
        let same = last.is_some_and(|last| last.layer == shown.layer);
        if level.is_some() && !(same && level == list) {
            out.push_str("EMC\n");
            level = None;
        }
        if !same {
            if last.is_some() {
                out.push_str("EMC\n");
            }
            let _ = writeln!(out, "/OC /L{} BDC", shown.layer);
            used.insert(shown.layer);
        }
        if !same || last.is_some_and(|last| last.color != shown.color) {
            let color = stroke(color_on(background, shown.color));
            numbers(&mut out, &color);
            out.push_str(if color.len() == 1 { "G\n" } else { "RG\n" });
        }
        last = Some(shown);
        // Marked content of View's own, which `ifpdf-view-drawing` finds by this tag (`dashes.rs`
        // there): a PDF reader passes it over (ISO 32000-2, 14.6.1).
        if let Some(list) = list.filter(|_| level.is_none()) {
            let _ = writeln!(out, "/IFPDFLine /D{list} BDC");
            level = Some(list);
        }
        draw(&mut out, path, shift, short);
    }
    if level.is_some() {
        out.push_str("EMC\n");
    }
    if last.is_some() {
        out.push_str("EMC");
    }
    Ok((out, used))
}

/// One path, stroked; one smaller than `short` on both sides with a point at its start, in a subpath
/// of its own before it: the round cap marks the pixel it is in.
fn draw(out: &mut String, path: &Path, shift: Point, short: f64) {
    let mut b = Bbox::of_points([]);
    widen(&mut b, path);
    if let Some(&Segment::MoveTo(p)) = path.0.first()
        && b.x1 - b.x0 < short
        && b.y1 - b.y0 < short
    {
        for operator in ["m ", "l "] {
            numbers(out, &[p.x + shift.x, p.y + shift.y]);
            out.push_str(operator);
        }
    }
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
pub(crate) fn numbers(out: &mut String, values: &[f64]) {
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

/// The operands of the stroking color: one for `G`, for a gray is of black ink alone, else the three
/// of `RG`.
pub(crate) fn stroke(rgb: [u8; 3]) -> Vec<f64> {
    match rgb {
        [r, g, b] if r == g && g == b => vec![part(r)],
        rgb => rgb.map(part).to_vec(),
    }
}

/// The color a line shown by this one has on `background`. Color 7 and a line with no color are the
/// background's opposite; and a line of the very color of the ground would be no line, so it is the
/// opposite too: 255 and a white true color are black on white, a black one is white on black.
pub(crate) fn color_on(background: Background, shown: Option<Color>) -> [u8; 3] {
    const BLACK: [u8; 3] = [0; 3];
    const WHITE: [u8; 3] = [u8::MAX; 3];
    let file = match shown {
        Some(Color::Rgb(rgb)) => rgb,
        Some(Color::Number(number)) => color(Some(number)),
        None => color(None),
    };
    match (background, shown) {
        (Background::Black, _) if file == BLACK => WHITE,
        (Background::White, _) if file == WHITE => BLACK,
        (Background::Darkened, Some(Color::Number(0 | 7)) | None) => BLACK,
        (Background::Darkened, _) => darkened(file),
        _ => file,
    }
}

/// A color lighter than [`LIGHTEST`] brought down to it, its hue kept: the linear channels are
/// scaled together. Rounded down, so the contrast of the numbers to white is never under 3.
fn darkened(rgb: [u8; 3]) -> [u8; 3] {
    let linear = rgb.map(|channel| match part(channel) {
        low if low <= 0.04045 => low / 12.92,
        channel => ((channel + 0.055) / 1.055).powf(2.4),
    });
    let [r, g, b] = linear;
    // The relative luminance (<https://www.w3.org/TR/WCAG22/#dfn-relative-luminance>).
    let luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if luminance <= LIGHTEST {
        return rgb;
    }
    linear.map(|channel| {
        let encoded = match channel * LIGHTEST / luminance {
            low if low <= 0.003_130_8 => low * 12.92,
            channel => 1.055 * channel.powf(1.0 / 2.4) - 0.055,
        };
        (255.0 * encoded).floor() as u8
    })
}

/// The color of a number of group code 62, the
/// white of 7 and of no color for a black background.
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
        Some(0 | 7 | 255) | None => [FULL; 3],
    }
}

/// The least rectangle over the paths.
fn extent(paths: &[Path], stopped: &Stopped) -> Result<Bbox, Unpaged> {
    let mut b = Bbox::of_points([]);
    for (i, path) in paths.iter().enumerate() {
        if i % PATHS_A_LOOK == 0 && stopped.is_set() {
            return Err(Unpaged::Stopped);
        }
        widen(&mut b, path);
    }
    if b.x0 > b.x1 {
        return Err(Unpaged::Empty);
    }
    Ok(b)
}

/// `b` made wide enough for `path`, a curve by its extremes: its control points lie outside it.
fn widen(b: &mut Bbox, path: &Path) {
    let mut take = |p: Point| {
        b.x0 = b.x0.min(p.x);
        b.y0 = b.y0.min(p.y);
        b.x1 = b.x1.max(p.x);
        b.y1 = b.y1.max(p.y);
    };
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
    use crate::line_types::{LISTS, lists};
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

    /// The drawing of these sections.
    fn drawn(sections: [&str; 3]) -> DxfDrawing {
        scaled("1", sections)
    }

    /// The drawing of these sections with this `$LTSCALE`.
    fn scaled(types: &str, [tables, blocks, entities]: [&str; 3]) -> DxfDrawing {
        let section = |name: &str, inside: &str| format!("0 SECTION\n2 {name}\n{inside}0 ENDSEC\n");
        let tables = format!("0 TABLE\n2 LAYER\n{tables}0 ENDTAB\n");
        let text = section("HEADER", &format!("9 $LTSCALE\n40 {types}\n"))
            + &section("TABLES", &tables)
            + &section("BLOCKS", blocks)
            + &section("ENTITIES", entities)
            + "0 EOF\n";
        read_dxf(pairs(&text).as_bytes()).expect("a drawing")
    }

    /// The PDF of a drawing of these sections on `on`, a unit of it `mm` millimeters.
    fn paged(on: Background, sections: [&str; 3], mm: f64) -> Result<Vec<u8>, Unpaged> {
        written(&drawn(sections), on, mm, LISTS)
    }

    /// The PDF of a drawing on `on`, a unit of it `mm` millimeters, its lists no more than `most`.
    fn written(
        drawing: &DxfDrawing,
        on: Background,
        mm: f64,
        most: [usize; 2],
    ) -> Result<Vec<u8>, Unpaged> {
        let (unit, never) = (crate::DxfUnit::Millimeters, Stopped::never());
        let paths = drawing.paths(unit, mm).expect("its paths");
        let lists = lists(drawing, unit, mm, on, most, &never)?;
        Ok(page(drawing, &paths, on, &lists, &never)?.0)
    }

    /// Millimeters in a point.
    const POINT: f64 = 25.4 / 72.0;

    /// The page of a drawing 100 x 40 points: the background, the runs of a layer, the colors, a
    /// block shown by the layer it is inserted on, the groups with the one that is off, the boxes.
    /// On white nothing is written under the lines, and color 7 is black. A layer's name is
    /// written with an escape in the drawing and as it is read in the PDF. Of two lines the one under
    /// 4 points both across and up begins with a point of its own.
    #[test]
    fn the_page_is_written() {
        const WALLS: &str = r"Стен\U+044B";
        let layer = |name: &str, color: i32| format!("0 LAYER\n2 {name}\n70 0\n62 {color}\n");
        let tables = layer("Red", 1) + &layer("Unused", 3) + &layer("Off", -8) + &layer(WALLS, 7);
        let blocks = "0 BLOCK\n2 INNER\n".to_string()
            + &line("0", "", [0.0, 0.0, 10.0, 0.0])
            + "0 ENDBLK\n0 BLOCK\n2 OUTER\n0 INSERT\n8 0\n2 INNER\n0 ENDBLK\n";
        let entities = line("Red", "", [0.0, 0.0, 100.0, 0.0])
            + &line("Red", "62 7", [100.0, 0.0, 100.0, 40.0])
            + &line(WALLS, "", [100.0, 40.0, 0.0, 40.0])
            + &line("Red", "", [0.0, 40.0, 0.0, 0.0])
            + &line("Off", "", [50.0, 0.0, 50.0, 40.0])
            + &line("Red", "", [50.0, 20.0, 53.0, 22.0])
            + &line("Red", "", [50.0, 20.0, 53.0, 25.0])
            + "0 INSERT\n8 Red\n2 INNER\n10 20\n20 10\n"
            + "0 INSERT\n8 Off\n2 OUTER\n10 20\n20 20\n";
        let on_black = "\
0 g 0 0 110 50 re f
0 w 1 j 1 J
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
55 25 m 55 25 l 55 25 m 58 27 l S
55 25 m 58 30 l S
25 15 m 35 15 l S
EMC
/OC /L2 BDC
0.502 G
25 25 m 35 25 l S
EMC
endstream";
        let on_white = (on_black.replace("0 g 0 0 110 50 re f\n", "")).replace("\n1 G", "\n0 G");
        for (background, content) in [
            (Background::Black, on_black),
            (Background::White, &on_white),
            (Background::Darkened, &on_white),
        ] {
            let pdf = paged(background, [&tables, &blocks, &entities], POINT).expect("a page");
            let pdf = String::from_utf8(pdf).expect("text alone");
            let written = pdf.split_once("stream\n").expect("a stream").1;
            let written = written.split_once("\nendobj").expect("its end").0;
            assert_eq!(written, content, "{background:?}");
            for part in [
                "/MediaBox [0 0 110 50] /ArtBox [5 5 105 45] ",
                "/Properties << /L0 5 0 R /L2 6 0 R /L3 7 0 R >>",
                "/OCProperties << /OCGs [5 0 R 6 0 R 7 0 R] \
                 /D << /Order [5 0 R 6 0 R 7 0 R] /OFF [6 0 R] >> >>",
                "5 0 obj\n<< /Type /OCG /Name <FEFF005200650064> >>",
                "6 0 obj\n<< /Type /OCG /Name <FEFF004F00660066> >>",
                "7 0 obj\n<< /Type /OCG /Name <FEFF042104420435043D044B> >>",
            ] {
                assert!(pdf.contains(part), "{background:?}, {part}:\n{pdf}");
            }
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
        let [_, art] = boxes(&paged(Background::Black, ["", "", &ellipse], POINT).expect("a page"));
        let size = [art[2] - art[0], art[3] - art[1]];
        let expected = [
            100.0 * root(3.0) + 50.0,
            50.0 * root(7.0) - 50.0 * root(3.0),
        ];
        for (size, expected) in size.iter().zip(expected) {
            assert!((size - expected).abs() < 0.001, "{size} and {expected}");
        }

        let point = "0 SPLINE\n8 0\n71 1\n40 0\n40 0\n40 1\n40 1\n10 7\n20 7\n10 7\n20 7\n";
        let [media, art] =
            boxes(&paged(Background::Black, ["", "", point], POINT).expect("a page"));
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

    /// Every number on the darkened background: a color whose contrast to white is 3 or more is the
    /// file's; another ends between 3 and 3.05, its linear channels in the file's proportion as
    /// near as the rounding lets them. On white the colors are the file's but for 255.
    #[test]
    fn light_lines_are_darkened() {
        let linear = |channel: f64| match channel / 255.0 {
            low if low <= 0.04045 => low / 12.92,
            channel => ((channel + 0.055) / 1.055).powf(2.4),
        };
        let contrast = |rgb: [u8; 3]| {
            let [r, g, b] = rgb.map(|channel| linear(f64::from(channel)));
            1.05 / (0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05)
        };
        let mut lighter = 0;
        for number in (0..=255).map(Some).chain([None]) {
            let shown = color_on(Background::Darkened, number.map(Color::Number));
            if matches!(number, Some(0 | 7) | None) {
                assert_eq!(shown, [0; 3], "{number:?}");
                continue;
            }
            let file = color(number);
            if contrast(file) >= 3.0 {
                assert_eq!(shown, file, "{number:?}");
                continue;
            }
            lighter += 1;
            let found = contrast(shown);
            assert!((3.0..3.05).contains(&found), "{number:?}: {found}");
            // Each channel was rounded down by less than one: the one factor all three were scaled
            // by lies between those its channel and the next one up would give.
            let factors = file.iter().zip(shown).filter(|(file, _)| **file > 0);
            let (least, most) =
                factors.fold((0.0_f64, f64::MAX), |(least, most), (file, shown)| {
                    let of = |up: f64| linear(f64::from(shown) + up) / linear(f64::from(*file));
                    (least.max(of(0.0)), most.min(of(1.0)))
                });
            assert!(least <= most, "{number:?}: {file:?} and {shown:?}");
            assert!((file.iter().zip(shown)).all(|(file, shown)| *file > 0 || shown == 0));
        }
        assert!(lighter > 0);
        let on = |background, number| color_on(background, Some(Color::Number(number)));
        assert_eq!(on(Background::Darkened, 2), [154, 154, 0]);
        assert_eq!(on(Background::White, 2), color(Some(2)));
        assert_eq!(on(Background::White, 255), [0; 3]);
    }

    /// The color each path of `pdf` is stroked with, in its order.
    fn strokes(pdf: &[u8]) -> Vec<[u8; 3]> {
        let pdf = String::from_utf8_lossy(pdf);
        let written = pdf.split_once("stream\n").expect("a stream").1;
        let mut color = None;
        let mut out = Vec::new();
        for line in written.lines().take_while(|line| *line != "endstream") {
            let channels = |numbers: &str| -> Vec<u8> {
                (numbers.split(' '))
                    .map(|n| (255.0 * n.parse::<f64>().expect("a number")).round() as u8)
                    .collect()
            };
            if let Some(rgb) = line.strip_suffix(" RG") {
                color = channels(rgb).try_into().ok();
            } else if let Some(gray) = line.strip_suffix(" G") {
                color = channels(gray).first().map(|&gray| [gray; 3]);
            } else if line.ends_with(" S") {
                out.push(color.expect("a color before the path"));
            }
        }
        out
    }

    /// A true color of a line, of its layer or of its insert is on the page in place of the number
    /// beside it, one of the ground's own color as its opposite, and a value that is no color
    /// leaves the number. What the reader gives out is that of the drawing without true colors.
    #[test]
    fn true_colors_are_shown() {
        let tables = "0 LAYER\n2 T\n70 0\n62 1\n420 1193046\n0 LAYER\n2 N\n70 0\n62 1\n";
        let at = |y: f64| [0.0, y, 9.0, y];
        let blocks = "0 BLOCK\n2 B\n".to_string()
            + &line("0", "", at(0.0))
            + &line("N", "62 0", at(1.0))
            + "0 ENDBLK\n";
        let entities = line("T", "", at(0.0))
            + &line("T", "62 5", at(1.0))
            + &line("N", "62 3\n420 255", at(2.0))
            + &line("N", "420 0", at(3.0))
            + &line("N", "420 16777215", at(4.0))
            + &line("N", "420 x", at(5.0))
            + &line("N", "420 16777216", at(6.0))
            + "0 INSERT\n8 T\n2 B\n20 7\n"
            + "0 INSERT\n8 N\n2 B\n20 9\n420 65280\n";
        let sections = [tables, &blocks, &entities];

        // 1193046 is 123456 in hexadecimal.
        let (layer, blue, red) = ([0x12, 0x34, 0x56], [0, 0, 255], [255, 0, 0]);
        let number = |n| color_on(Background::Darkened, Some(Color::Number(n)));
        for (background, black, white, green) in [
            (Background::Black, [255; 3], [255; 3], [0, 255, 0]),
            (Background::White, [0; 3], [0; 3], [0, 255, 0]),
            // As the numbers of these colors are.
            (Background::Darkened, [0; 3], number(255), number(3)),
        ] {
            let pdf = paged(background, sections, 1.0).expect("a page");
            let expected = [
                layer, blue, blue, black, white, red, red, // the lines
                layer, layer, // of the block on T
                red, green, // of the block on N
            ];
            assert_eq!(strokes(&pdf), expected, "{background:?}");
        }

        let plain = sections.map(|section| -> String {
            (section.lines().filter(|line| !line.starts_with("420 ")))
                .map(|line| format!("{line}\n"))
                .collect()
        });
        let [with, without] = [drawn(sections), drawn(plain.each_ref().map(String::as_str))];
        assert_eq!(with.groups, without.groups);
        assert_eq!(with.layers, without.layers);
        assert_eq!(with.notes, without.notes);
        assert_eq!(with.line_groups(), without.line_groups());
        let paths = |drawing: &DxfDrawing| drawing.paths(crate::DxfUnit::Millimeters, 1.0);
        assert_eq!(paths(&with), paths(&without));
    }

    /// An entry of the LTYPE table of these elements.
    fn line_type(name: &str, elements: &[&str]) -> String {
        let elements = elements.iter().map(|element| format!("49 {element}\n"));
        format!("0 LTYPE\n2 {name}\n") + &elements.collect::<String>()
    }

    /// The list each path of a page has, in its order; none where it stands in no level of View's.
    fn told(pdf: &[u8]) -> Vec<Option<String>> {
        let pdf = String::from_utf8_lossy(pdf);
        let (before, written) = pdf.split_once("stream\n").expect("a stream");
        let mut open = Vec::new();
        let mut out = Vec::new();
        for line in written.lines().take_while(|line| *line != "endstream") {
            if line.ends_with(" BDC") {
                open.push(line);
            } else if line == "EMC" {
                open.pop().expect("an open level");
            } else if line.ends_with(" S") {
                assert!(
                    open.first()
                        .is_some_and(|level| level.starts_with("/OC /L"))
                );
                out.push(open.get(1).map(|level| {
                    let name = level.strip_prefix("/IFPDFLine ").expect("the tag");
                    let name = name.replace(" BDC", " << ");
                    let list = before.split_once(&name).expect("its list").1;
                    list.split_once(" >>").expect("its end").0.to_string()
                }));
            }
        }
        assert_eq!(open.len(), 0);
        out
    }

    /// The type of a line is its own, its layer's or its insert's, and on layer 0 in a block that of
    /// the insert's layer; its size goes by `$LTSCALE` and group code 48; the elements side by side
    /// of one kind are one, and a dash comes first. A page with a dashed line tells every line's
    /// color, a solid one's too, in one level for lines alike.
    #[test]
    fn lines_tell_how_they_are_dashed() {
        let layer =
            |name: &str, line_type: &str| format!("0 LAYER\n2 {name}\n70 0\n62 1\n6 {line_type}\n");
        let tables = layer("0", "DOT")
            + &layer("S", "CONTINUOUS")
            + &layer("A", "dashed")
            + &line_type("Dashed", &["5", "-2.5"])
            + &line_type("DASHED", &["7", "-7"])
            + &line_type("DOT", &["-0.0", "-2"])
            + &line_type("LETTERS", &["5", "-2", "-2"])
            + &line_type("TURNED", &["-1", "3", "2", "-1"])
            + &line_type("ENDS", &["4", "-1", "2"]);
        let at = |y: f64| [0.0, y, 90.0, y];
        let blocks = "0 BLOCK\n2 B\n".to_string()
            + &line("S", "6 BYBLOCK", at(0.0))
            + &line("0", "", at(1.0))
            + "0 ENDBLK\n";
        let poly = |flags: i32| {
            format!("0 LWPOLYLINE\n8 A\n70 {flags}\n10 0\n20 9\n10 90\n20 9\n10 90\n20 99\n")
        };
        let entities = line("S", "6 dAShed", at(0.0))
            + &line("S", "6 DASHED", at(0.5))
            + &line("A", "", at(1.0))
            + &line("A", "48 0.5", at(2.0))
            + "0 INSERT\n8 A\n2 B\n6 ENDS\n"
            + &line("S", "6 LETTERS", at(3.0))
            + &line("S", "6 TURNED", at(4.0))
            + &poly(0)
            + &poly(128)
            + &line("S", "62 8", at(5.0));
        let drawing = scaled("2", [&tables, &blocks, &entities]);
        let pdf = written(&drawing, Background::White, POINT, LISTS).expect("a page");
        let dashed = "/Color [1 0 0] /Dash [10 5]";
        let corners = format!("{dashed} /Corners true");
        let expected = [
            dashed,
            dashed,
            dashed,
            "/Color [1 0 0] /Dash [5 2.5]",
            "/Color [1 0 0] /Dash [8 2 4 0]",
            dashed,
            "/Color [1 0 0] /Dash [10 8]",
            "/Color [1 0 0] /Dash [10 4]",
            &corners,
            dashed,
            "/Color [0.502]",
        ];
        assert_eq!(told(&pdf), expected.map(|list| Some(list.to_string())));
        let text = String::from_utf8(pdf).expect("text alone");
        let first = "/OC /L1 BDC\n1 0 0 RG\n/IFPDFLine /D0 BDC\n";
        let (_, run) = text.split_once(first).expect("the first level");
        let run = run.split_once("EMC\nEMC\n").expect("its end").0;
        assert_eq!(run.matches(" S\n").count(), 2, "{run}");

        let dot = scaled("1", [&tables, "", &line("0", "", at(0.0))]);
        let pdf = written(&dot, Background::White, POINT, LISTS).expect("a page");
        let expected = Some("/Color [1 0 0] /Dash [0 2]".to_string());
        assert_eq!(told(&pdf), [expected]);

        // For whom the paths are read, line types change nothing.
        let layers = tables.split("0 LTYPE").next().expect("the layers");
        let plain = scaled("2", [layers, &blocks, &entities]);
        assert_eq!(drawing.groups, plain.groups);
        assert_eq!(drawing.layers, plain.layers);
        assert_eq!(drawing.notes, plain.notes);
        assert_eq!(drawing.line_groups(), plain.line_groups());
        let paths = |drawing: &DxfDrawing| drawing.paths(crate::DxfUnit::Millimeters, 1.0);
        assert_eq!(paths(&drawing), paths(&plain));
        let pdf = written(&plain, Background::White, POINT, LISTS).expect("a page");
        assert!(!String::from_utf8_lossy(&pdf).contains("/IFPDFLine"));
    }

    /// No value of a line type refuses a drawing: a scale that is none is 1; a type with an element
    /// that is no number, or longer than any page, is solid, and the page is that of the drawing
    /// without it; an entry with too long a name is passed over.
    #[test]
    fn a_line_type_refuses_no_drawing() {
        let paged = |types: &str, own: &str, tables: &str| {
            let lines = line("0", &format!("6 T\n{own}"), [0.0, 0.0, 90.0, 0.0]);
            let drawing = scaled(types, [tables, "", &lines]);
            written(&drawing, Background::White, POINT, LISTS).expect("a page")
        };
        let good = line_type("T", &["5", "-2.5"]);
        let expected = Some("/Color [0] /Dash [5 2.5]".to_string());
        for (types, own) in [
            ("1", ""),
            ("abc", ""),
            ("1", "48 abc"),
            ("0", "48 -3"),
            ("1e999", ""),
        ] {
            let pdf = paged(types, own, &good);
            assert_eq!(told(&pdf), std::slice::from_ref(&expected), "{types} {own}");
        }
        let long = line_type(&"N".repeat(300), &["1", "-1"]) + &good;
        assert_eq!(told(&paged("1", "", &long)), [expected]);
        let none = paged("2", "", "");
        for elements in [
            ["abc", "-2.5"],
            ["1e308", "-2.5"],
            ["0.0001", "-0.0002"],
            ["5", "0"],
        ] {
            let pdf = paged("2", "", &line_type("T", &elements));
            assert!(pdf == none, "{elements:?}");
        }
    }

    /// Over either bound the page tells nothing of dashes and has all its lines.
    #[test]
    fn too_large_line_types_are_left_out() {
        let tables = line_type("A", &["1", "-1", "2", "-2"]) + &line_type("B", &["3", "-3"]);
        let at = |y: f64| [0.0, y, 90.0, y];
        let lines = line("0", "6 A", at(0.0)) + &line("0", "6 B", at(1.0));
        let drawing = drawn([&tables, "", &lines]);
        let lists = |most| {
            let pdf = written(&drawing, Background::White, POINT, most).expect("a page");
            told(&pdf).iter().map(Option::is_some).collect::<Vec<_>>()
        };
        // Two lists of 8 more than their 4 and 2 numbers.
        assert_eq!(lists([4, 22]), [true; 2]);
        assert_eq!(lists([3, 22]), [false; 2]);
        assert_eq!(lists([4, 21]), [false; 2]);
    }
}
