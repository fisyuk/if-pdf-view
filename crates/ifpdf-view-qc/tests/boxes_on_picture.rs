//! The page boxes stand where the picture has the artwork: the level lines of a
//! box at 4608 ppi, and the pixel the meter reads for a point of the page's user space. The
//! engine draws every ppi's raster on its own whole-pixel height, so a matrix read at 72 ppi
//! has its rows off by up to half a point; here the page is a solid black rectangle exactly on
//! its trim box, read back from the engine's plates.

use std::fmt::Write as _;
use std::ops::Range;

use ifpdf_host::Cancel;
use ifpdf_view_document::Document;
use ifpdf_view_drawing::{Drawn, EngineRender, PlatesRequest, Render, TILE_SIDE, tile_region};
use ifpdf_view_qc::pixel_region;

const PPI: u32 = 4608;
/// Raster pixels per point at [`PPI`].
const PER_POINT: f64 = PPI as f64 / 72.0;

/// A one-page file: MediaBox `[0 0 media]`, TrimBox `trim` (left, bottom, right, top), `/Rotate`,
/// and a solid black rectangle drawn exactly on the trim box (ISO 32000-1, 7.5, 8.5.3.1).
fn solid_pdf(media: [f64; 2], trim: [f64; 4], rotate: u16) -> Vec<u8> {
    let [left, bottom, right, top] = trim;
    let content = format!(
        "0 0 0 1 k {left} {bottom} {} {} re f",
        right - left,
        top - bottom
    );
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!(
            "<< /Type /Page /Parent 2 0 R /Resources << >> /MediaBox [0 0 {} {}] \
             /TrimBox [{left} {bottom} {right} {top}] /Rotate {rotate} /Contents 4 0 R >>",
            media[0], media[1]
        ),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len() + 1
        ),
    ];
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    let xref = pdf.len();
    let size = objects.len() + 1;
    let mut table = format!("xref\n0 {size}\n0000000000 65535 f \n");
    for offset in offsets {
        writeln!(table, "{offset:010} 00000 n ").expect("a string takes text");
    }
    write!(
        table,
        "trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
    )
    .expect("a string takes text");
    pdf.extend_from_slice(table.as_bytes());
    pdf
}

/// The black plate's samples in column `x` of the rows `rows` of the page's raster at [`PPI`],
/// from the engine's plates, a tile at a time.
fn black(document: &Document, raster: (u32, u32), x: u32, rows: Range<u32>) -> Vec<u8> {
    let mut samples = Vec::new();
    for row in rows.start / TILE_SIDE..=(rows.end - 1) / TILE_SIDE {
        let region = tile_region(x / TILE_SIDE, row, raster);
        let request = PlatesRequest {
            page: 1,
            ppi: PPI,
            region,
            max_k: 1,
            kept: None,
            cancel: Cancel::new(),
            drawn: Drawn::default(),
            spots: None,
            ceiling: 1,
            rough: false,
        };
        let tiles = EngineRender
            .plates(document, &request)
            .expect("the tile renders");
        let tile = tiles
            .iter()
            .find(|tile| tile.region == region)
            .expect("the tile asked");
        let plate = tile.plate("Black").expect("a Black plate");
        for y in region.y.max(rows.start)..(region.y + region.height).min(rows.end) {
            let at = (y - region.y) * region.width + (x - region.x);
            samples.push(plate.samples[at as usize]);
        }
    }
    samples
}

/// The rows around `line` (a row coordinate, pixels from the raster's top) the solid's edge is
/// looked for in: far wider than the one pixel asked, so a line off the edge says by how much.
fn window(line: f64, raster: (u32, u32)) -> Range<u32> {
    let start = (line.floor() as i64 - 40).max(0) as u32;
    let end = (line.floor() as i64 + 41).min(i64::from(raster.1)) as u32;
    start..end
}

/// The shown point of `p`, a point of the page's default user space, by the device matrix.
fn shown([a, b, c, d, e, f]: [f64; 6], [x, y]: [f64; 2]) -> [f64; 2] {
    [a * x + c * y + e, b * x + d * y + f]
}

/// (name, MediaBox sides, `/Rotate`): A4 (210 × 297 mm), and a page 297 × 150.5 mm, upright and
/// turned; the sides are fractions of a point, so the engine rounds the raster's height to
/// whole pixels at 72 ppi on either side of a turn.
const PAGES: [(&str, [f64; 2], u16); 5] = [
    ("A4", [595.276, 841.89], 0),
    ("150.5 mm high", [841.89, 426.614], 0),
    ("150.5 mm wide, turned 90", [841.89, 426.614], 90),
    ("150.5 mm high, turned 180", [841.89, 426.614], 180),
    ("150.5 mm wide, turned 270", [841.89, 426.614], 270),
];

/// The trim box of a page of `media` sides, in its user space: off every side by another
/// fraction of a point.
fn trim_of([width, height]: [f64; 2]) -> [f64; 4] {
    [30.25, 40.5, width - 50.125, height - 35.75]
}







#[test]
fn the_trim_boxs_level_lines_stand_on_the_solids_edge() {
    for (name, media, rotate) in PAGES {
        let document = Document::open(solid_pdf(media, trim_of(media), rotate)).expect("opens");
        let boxes = EngineRender.boxes(&document, 1).expect("the boxes");
        let size = EngineRender.size(&document, 1).expect("the size");
        let raster = EngineRender.raster(&document, 1, PPI).expect("the raster");
        let crop = boxes.crop.rect;
        assert!(
            (crop.bottom - size[1]).abs() < 1e-3 && crop.top.abs() < 1e-3,
            "{name}: the crop box stands at {} to {}, the page is {} high",
            crop.top,
            crop.bottom,
            size[1]
        );
        let trim = boxes.trim.rect;
        let x = ((trim.left + trim.right) / 2.0 * PER_POINT) as u32;

        let line = trim.top * PER_POINT;
        let rows = window(line, raster);
        let start = rows.start;
        let ink = black(&document, raster, x, rows);
        let first = ink
            .iter()
            .position(|v| *v > 0)
            .expect("an edge in the window");
        assert!(
            ink[..first].iter().all(|v| *v == 0) && ink[first..].iter().all(|v| *v > 0),
            "{name}: the top edge in rows {start}.. is not one: {ink:?}"
        );
        let edge = f64::from(start) + first as f64 + 0.5;
        assert!(
            (line - edge).abs() <= 1.0,
            "{name}: the trim box's top line is at row {line}, the solid's top row at {edge}"
        );

        let line = trim.bottom * PER_POINT;
        let rows = window(line, raster);
        let start = rows.start;
        let ink = black(&document, raster, x, rows);
        let last = ink
            .iter()
            .rposition(|v| *v > 0)
            .expect("an edge in the window");
        assert!(
            ink[..=last].iter().all(|v| *v > 0) && ink[last + 1..].iter().all(|v| *v == 0),
            "{name}: the bottom edge in rows {start}.. is not one: {ink:?}"
        );
        let edge = f64::from(start) + last as f64 + 0.5;
        assert!(
            (line - edge).abs() <= 1.0,
            "{name}: the trim box's bottom line is at row {line}, the solid's bottom row at {edge}"
        );
    }
}






#[test]
fn the_meters_pixel_for_a_user_point_is_the_one_the_picture_shows() {
    for (name, media, rotate) in PAGES.into_iter().filter(|(_, _, rotate)| *rotate == 0) {
        let trim = trim_of(media);
        let document = Document::open(solid_pdf(media, trim, rotate)).expect("opens");
        let boxes = EngineRender.boxes(&document, 1).expect("the boxes");
        let raster = EngineRender.raster(&document, 1, PPI).expect("the raster");
        let [left, bottom, right, top] = trim;
        let two = 2.0 / PER_POINT;
        let probes = [
            (top - two, true),
            (top + two, false),
            (bottom + two, true),
            (bottom - two, false),
        ];
        for (y, inked) in probes {
            let at = shown(boxes.device, [(left + right) / 2.0, y]);
            let region = pixel_region(at, PPI, raster).expect("on the raster");
            let read = black(&document, raster, region.x, region.y..region.y + 1);
            assert_eq!(
                read[0] > 0,
                inked,
                "{name}: the user point y = {y} reads pixel row {} (black {})",
                region.y,
                read[0]
            );
        }
    }
}
