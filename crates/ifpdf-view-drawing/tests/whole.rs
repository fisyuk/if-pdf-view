//! A page drawn by its whole media box, from the drawing copy.

use ifpdf_host::Cancel;
use ifpdf_view_document::Document;
use ifpdf_view_document::testing::boxed_pages_pdf;
use ifpdf_view_drawing::{Drawn, EngineRender, PageBoxes, PlatesRequest, Region, Render};

const MEDIA: [f64; 4] = [0.0, 0.0, 120.0, 90.0];
const CROP: [f64; 4] = [20.0, 10.0, 100.0, 70.0];

/// The black plate of the page at 72 ppi, its width and height, and the page's boxes.
fn black(document: &Document) -> (Vec<u8>, [usize; 2], PageBoxes) {
    let (width, height) = EngineRender.raster(document, 1, 72).expect("the raster");
    let request = PlatesRequest {
        page: 1,
        ppi: 72,
        region: Region {
            x: 0,
            y: 0,
            width,
            height,
        },
        max_k: 0,
        kept: None,
        cancel: Cancel::new(),
        drawn: Drawn::default(),
        spots: None,
        ceiling: 4,
        rough: false,
    };
    let tiles = EngineRender
        .plates(document, &request)
        .expect("the page renders");
    let plate = (tiles[0].plates.iter()).find(|plate| plate.name == "Black");
    let samples = plate.expect("the black plate").samples.to_vec();
    let boxes = EngineRender.boxes(document, 1).expect("the boxes");
    (samples, [width as usize, height as usize], boxes)
}

/// on a turned page the ink outside the crop box is drawn, the pixels inside it are those of the
/// file's own page, moved by the crop box's corner, and the boxes are the file's.
#[test]
fn the_ring_outside_the_crop_box_is_drawn() {
    let list = |values: [f64; 4]| values.map(|value| value.to_string()).join(" ");
    let boxes = format!(
        "/MediaBox [{}] /CropBox [{}] /Rotate 90",
        list(MEDIA),
        list(CROP)
    );
    // Marks inside, one of them with sides between the pixels, and one outside at 4 to 12, 76 to 84.
    let content = "0 0 0 1 k 30 20 25 12 re f 60.3 40.6 21.5 17.2 re f 4 76 8 8 re f\n\
                   0 0 0 0.4 k 15 30 30 5 re f"
        .as_bytes()
        .to_vec();
    let file = Document::open(boxed_pages_pdf(&[(boxes, "<< >>".to_string(), content)]));
    let file = file.expect("the file opens");
    let whole = file.whole().expect("opens again").expect("a copy");
    let (cut, [width, height], cut_boxes) = black(&file);
    let (all, [wide, high], boxes) = black(&whole);
    assert_eq!([width, height], [60, 80]);
    assert_eq!([wide, high], [90, 120]);

    let [a, b, c, d, e, f] = boxes.device;
    let at = |x: f64, y: f64| {
        let shown = [a * x + c * y + e, b * x + d * y + f];
        all[shown[1].floor() as usize * wide + shown[0].floor() as usize]
    };
    assert_eq!(at(8.0, 80.0), 255, "the mark outside the crop box");
    assert_eq!(at(8.0, 60.0), 0, "beside it");

    assert_eq!(cut_boxes.corner(), [0.0, 0.0]);
    assert_eq!(cut_boxes.shown, cut_boxes.crop.rect);
    let corner = boxes.corner();
    // Turned by 90°, the page's left side is above: 10 points under the crop box and 20 left of it.
    assert_eq!(corner, [10.0, 20.0]);
    let [left, top] = corner.map(|value| value as usize);
    for row in 0..height {
        let moved = &all[(row + top) * wide + left..][..width];
        assert_eq!(moved, &cut[row * width..][..width], "row {row}");
    }

    assert_eq!(boxes.shown, boxes.media.rect);
    for shown in [boxes.trim, boxes.bleed, boxes.art] {
        assert_eq!(shown.rect, boxes.crop.rect);
        assert!(!shown.declared);
    }
    assert!(boxes.crop.declared);
}
