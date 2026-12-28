//! Pages with something outside their crop box.

use super::{assemble, boxed_pages_pdf, separation};

/// One page object with a crop box smaller than its media box that stands in the page tree twice,
/// and with `more` a second one after them, which stands there once.
pub fn cropped_twice_pdf(more: bool) -> Vec<u8> {
    let page = |rest: &str| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 160] \
             /CropBox [20 10 180 150] /Resources << >> {rest} >>"
        )
        .into_bytes()
    };
    let (kids, count) = match more {
        true => ("3 0 R 3 0 R 4 0 R", 3),
        false => ("3 0 R 3 0 R", 2),
    };
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {count} >>").into_bytes(),
        page(""),
    ];
    if more {
        objects.push(page(""));
    }
    assemble(&objects, "")
}

/// The crop box of each page of [`marked_sheet_pdf`], in default user space.
pub const SHEET_CROPS: [[f64; 4]; 2] = [[60.0, 50.0, 260.0, 190.0], [40.0, 30.0, 240.0, 170.0]];

/// Two pages of 320 × 240 points whose crop box is the trim box, at another offset on each
/// ([`SHEET_CROPS`]): a ground that runs 9 points past it, trim marks and patches of ink outside it.
/// The bleed box is given.
pub fn marked_sheet_pdf() -> Vec<u8> {
    let resources = format!(
        "<< /ColorSpace << /Spot {} >> >>",
        separation("Orange", [0.0, 0.6, 1.0, 0.0])
    );
    let pages = SHEET_CROPS.map(|[x0, y0, x1, y1]| {
        let (bx, by) = (x0 - 9.0, y0 - 9.0);
        let (width, height) = (x1 - x0 + 18.0, y1 - y0 + 18.0);
        let boxes = format!(
            "/MediaBox [0 0 320 240] /CropBox [{x0} {y0} {x1} {y1}] /TrimBox [{x0} {y0} {x1} {y1}] \
             /BleedBox [{bx} {by} {} {}]",
            x1 + 9.0,
            y1 + 9.0
        );
        let mut content = format!(
            "0.7 0.2 0 0 k {bx} {by} {width} {height} re f\n\
             /Spot cs 1 scn {bx} {by} {width} 58 re f\n\
             0 0 0 0 k {} {} 90 44 re f\n0 0 0 1 k {} {} 60 6 re f {} {} 46 6 re f\n\
             0 0 0 1 K 0.5 w\n",
            x0 + 24.0,
            y0 + 74.0,
            x0 + 32.0,
            y0 + 100.0,
            x0 + 32.0,
            y0 + 86.0,
        );
        for x in [x0, x1] {
            content += &format!(
                "{x} {} m {x} {} l S {x} {} m {x} {} l S\n",
                y0 - 12.0,
                y0 - 27.0,
                y1 + 12.0,
                y1 + 27.0
            );
        }
        for y in [y0, y1] {
            content += &format!(
                "{} {y} m {} {y} l S {} {y} m {} {y} l S\n",
                x0 - 12.0,
                x0 - 27.0,
                x1 + 12.0,
                x1 + 27.0
            );
        }
        for (index, ink) in ["1 0 0 0", "0 1 0 0", "0 0 1 0", "0 0 0 1"]
            .iter()
            .enumerate()
        {
            let x = x0 + 50.0 + 14.0 * index as f64;
            content += &format!("{ink} k {x} {} 12 12 re f\n", y1 + 14.0);
        }
        (boxes, resources.clone(), content.into_bytes())
    });
    boxed_pages_pdf(&pages)
}
