//! The engine's renderer as View calls it.

use ifpdf_host::Cancel;
use ifpdf_view_document::Document;
use ifpdf_view_drawing::{DrawError, EngineRender, PlatesRequest, Region, Render};

/// A one-page PDF whose page dictionary holds `entries` and, if given, the content stream
/// `content`: header, body, cross-reference table and trailer (ISO 32000-1, 7.5); the offsets of
/// the table are counted from the bytes written.
fn one_page_with(entries: &str, content: Option<&str>) -> Vec<u8> {
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
    ];
    match content {
        Some(content) => {
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /Resources << >> {entries} /Contents 4 0 R >>"
            ));
            objects.push(format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len() + 1
            ));
        }
        None => objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /Resources << >> {entries} >>"
        )),
    }
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    let xref = pdf.len();
    let size = objects.len() + 1;
    pdf.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    pdf
}

/// A one-page PDF whose page has the MediaBox `media` and no content.
fn one_page(media: [i32; 4]) -> Vec<u8> {
    let [left, bottom, right, top] = media;
    one_page_with(&format!("/MediaBox [{left} {bottom} {right} {top}]"), None)
}

/// at 144 ppi a page of 72 × 36 pt gives plates of 144 × 72 pixels, one tile; a request
/// whose cancel flag is set before the call is `Canceled`, not a refused page.
#[test]
fn engine_render_scales_by_level_and_cancels() {
    let document = Document::open(one_page([0, 0, 72, 36])).expect("the document opens");
    let request = PlatesRequest {
        page: 1,
        ppi: 144,
        region: Region {
            x: 0,
            y: 0,
            width: 144,
            height: 72,
        },
        max_k: 1,
        kept: None,
        cancel: Cancel::new(),
        drawn: ifpdf_view_drawing::Drawn::default(),
        spots: None,
        ceiling: 4,
        rough: false,
    };
    let tiles = EngineRender
        .plates(&document, &request)
        .expect("the page renders");
    assert_eq!(tiles.len(), 1);
    let tile = &tiles[0];
    assert_eq!(
        tile.region,
        Region {
            x: 0,
            y: 0,
            width: 144,
            height: 72
        }
    );
    let names: Vec<&str> = tile
        .plates
        .iter()
        .map(|plate| plate.name.as_str())
        .collect();
    assert_eq!(names, ["Cyan", "Magenta", "Yellow", "Black"]);
    assert!(
        tile.plates
            .iter()
            .all(|plate| plate.samples.len() == 144 * 72),
        "every plate has 144 × 72 samples"
    );

    let canceled = PlatesRequest {
        cancel: Cancel::new(),
        ..request
    };
    canceled.cancel.cancel();
    assert_eq!(
        EngineRender.plates(&document, &canceled),
        Err(DrawError::Canceled)
    );
}
