//! The page's boxes as shown, through the engine's geometry.

use ifpdf_view_document::Document;
use ifpdf_view_document::testing::{crop_rotated_pdf, huge_media_pdf, info_pdf, wide_media_pdf};
use ifpdf_view_drawing::{DrawError, EngineRender, Render, ShownBox};

fn near(got: ShownBox, want: [f64; 4]) -> bool {
    let r = got.rect;
    [r.left, r.top, r.right, r.bottom]
        .iter()
        .zip(want)
        .all(|(a, b)| (a - b).abs() <= 0.01)
}

/// page 1 of `info_pdf` (MediaBox `[0 0 300 200]`, BleedBox `[10 10 290 190]`, TrimBox
/// `[20 30 280 180]`, `/Rotate 90`, `/UserUnit 2`). By ISO 32000-2:2020 (7.7.3.3: `Rotate`
/// turns the page clockwise as shown; `UserUnit` scales the 1/72 inch unit), a quarter turn
/// clockwise brings the left edge to the top: a page point (x, y) stands at (2y, 2x) from the
/// shown top left, so media shows as 400 × 600, the trim as `60, 40, 360, 560` and the bleed as
/// `20, 20, 380, 580` (left, top, right, bottom); crop and art are not declared and equal media.
#[test]
fn boxes_read_as_shown() {
    let document = Document::open(info_pdf()).expect("info_pdf opens");
    let boxes = EngineRender.boxes(&document, 1).expect("page 1's boxes");
    assert_eq!(boxes.rotate, 90);
    assert_eq!(boxes.user_unit, 2.0);
    let media = [0.0, 0.0, 400.0, 600.0];
    assert!(near(boxes.media, media), "{:?}", boxes.media);
    assert!(boxes.media.declared);
    assert!(
        near(boxes.trim, [60.0, 40.0, 360.0, 560.0]),
        "{:?}",
        boxes.trim
    );
    assert!(boxes.trim.declared);
    assert!(
        near(boxes.bleed, [20.0, 20.0, 380.0, 580.0]),
        "{:?}",
        boxes.bleed
    );
    assert!(boxes.bleed.declared);
    for shown in [boxes.crop, boxes.art] {
        assert!(!shown.declared, "{shown:?}");
        assert!(near(shown, media), "{shown:?}");
    }
}

/// Files whose box numbers and `/UserUnit` are each finite but whose media shows past `f64`'s
/// range are refused as `draw.boxes`, not shown as boxes: corners past it
/// (`huge_media_pdf`), and finite corners whose width is past it (`wide_media_pdf`).
#[test]
fn boxes_past_the_range_are_refused() {
    for (name, file) in [("huge", huge_media_pdf()), ("wide", wide_media_pdf())] {
        let document = Document::open(file).expect("the file opens");
        match EngineRender.boxes(&document, 1) {
            Err(DrawError::Refused { code, .. }) => assert_eq!(code, "draw.boxes", "{name}"),
            other => panic!("{name}: not refused as draw.boxes: {other:?}"),
        }
    }
}

/// `device` is the frame the page is shown in. On a page of MediaBox
/// `[0 0 300 200]`, CropBox `[20 30 280 180]` and `/Rotate 90`, the crop box's four corners
/// through `device` land on the four corners of `[0, w] × [0, h]`, `[w, h]` the page's `size`
/// (the frame `View::page_point` gives), each once.
#[test]
fn device_maps_the_crop_box_onto_the_shown_page() {
    let document = Document::open(crop_rotated_pdf()).expect("the file opens");
    let boxes = EngineRender.boxes(&document, 1).expect("page 1's boxes");
    let [w, h] = EngineRender.size(&document, 1).expect("page 1's size");
    let [a, b, c, d, e, f] = boxes.device;
    let mut want = vec![[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]];
    for [x, y] in [[20.0, 30.0], [280.0, 30.0], [280.0, 180.0], [20.0, 180.0]] {
        let shown = [a * x + c * y + e, b * x + d * y + f];
        let at = want
            .iter()
            .position(|corner| {
                (corner[0] - shown[0]).abs() <= 1e-6 && (corner[1] - shown[1]).abs() <= 1e-6
            })
            .unwrap_or_else(|| {
                panic!("({x}, {y}) shows at {shown:?}, no corner of {w} × {h} left: {want:?}")
            });
        want.remove(at);
    }
}
