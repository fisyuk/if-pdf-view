//! A page drawn by its whole media box.

use ifpdf_host::Cancel;
use ifpdf_view_document::Document;
use ifpdf_view_document::testing::{boxed_pages_pdf, cropped_twice_pdf};
use ifpdf_view_drawing::{
    Drawn, EngineRender, KEPT_BYTES, Kept, PageBoxes, PlatesRequest, Region, Render,
};

const MEDIA: [f64; 4] = [0.0, 0.0, 120.0, 90.0];
const CROP: [f64; 4] = [20.0, 10.0, 100.0, 70.0];

/// Marks inside the crop box, one of them with sides between the pixels, and one outside at 4 to 12,
/// 76 to 84.
const MARKS: &str = "0 0 0 1 k 30 20 25 12 re f 60.3 40.6 21.5 17.2 re f 4 76 8 8 re f\n\
                     0 0 0 0.4 k 15 30 30 5 re f";

/// The page of [`MARKS`] with these boxes.
fn marked(boxes: String) -> Document {
    let page = (boxes, "<< >>".to_string(), MARKS.as_bytes().to_vec());
    Document::open(boxed_pages_pdf(&[page])).expect("the file opens")
}

fn list(values: [f64; 4]) -> String {
    values.map(|value| value.to_string()).join(" ")
}

/// The black plate of page 1 at 72 ppi, its width and height, and the page's boxes.
fn black(document: &Document) -> (Vec<u8>, [usize; 2], PageBoxes) {
    black_of(document, 1, None)
}

/// That of `page`, drawn with the store `kept`.
fn black_of(
    document: &Document,
    page: usize,
    kept: Option<&Kept>,
) -> (Vec<u8>, [usize; 2], PageBoxes) {
    let (width, height) = EngineRender.raster(document, page, 72).expect("the raster");
    let request = PlatesRequest {
        page,
        ppi: 72,
        region: Region {
            x: 0,
            y: 0,
            width,
            height,
        },
        max_k: 0,
        kept: kept.cloned(),
        cancel: Cancel::new(),
        drawn: Drawn {
            media: document.shows_media(),
            ..Drawn::default()
        },
        spots: None,
        ceiling: 4,
        rough: false,
    };
    let tiles = EngineRender
        .plates(document, &request)
        .expect("the page renders");
    let plate = (tiles[0].plates.iter()).find(|plate| plate.name == "Black");
    let samples = plate.expect("the black plate").samples.to_vec();
    let boxes = EngineRender.boxes(document, page).expect("the boxes");
    (samples, [width as usize, height as usize], boxes)
}

/// on a turned page the ink outside the crop box is drawn, the pixels inside it are those of the
/// file's own page, moved by the crop box's corner, and the boxes are the file's.
#[test]
fn the_ring_outside_the_crop_box_is_drawn() {
    let file = marked(format!(
        "/MediaBox [{}] /CropBox [{}] /Rotate 90",
        list(MEDIA),
        list(CROP)
    ));
    let whole = file.by_media(true);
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




#[test]
fn the_media_box_is_drawn_as_that_of_a_page_without_a_crop_box() {
    for rest in ["", "/Rotate 90", "/Rotate 270 /UserUnit 1.5", "/UserUnit 2"] {
        let media = format!("/MediaBox [{}]", list([-10.0, 5.0, 120.0, 90.0]));
        let file = marked(format!("{media} /CropBox [{}] {rest}", list(CROP)));
        let whole = file.by_media(true);
        let bare = marked(format!("{media} {rest}"));
        let (told, expected) = (black(&whole), black(&bare));
        assert!(told.0.contains(&255), "{rest}: ink");
        assert!(told.0 == expected.0, "{rest}: the samples");
        assert_eq!(told.1, expected.1, "{rest}: the raster");
        let size = |document| EngineRender.size(document, 1).expect("the size");
        assert_eq!(size(&whole), size(&bare), "{rest}");
        assert_eq!(told.2.device, expected.2.device, "{rest}");
        assert_eq!(told.2.shown, expected.2.shown, "{rest}");

        let cut = black(&file);
        assert_ne!(cut.1, told.1, "{rest}");
        let kept = Kept::new(&file, KEPT_BYTES);
        for _ in 0..2 {
            assert!(black_of(&file, 1, Some(&kept)).0 == cut.0, "{rest}: kept");
            assert!(black_of(&whole, 1, Some(&kept)).0 == told.0, "{rest}: kept");
        }
    }
}

/// A page object that stands in the page tree twice and a page written straight into it show their
/// whole media box as any other.
#[test]
fn every_page_of_the_tree_shows_its_media_box() {
    let file = Document::open(cropped_twice_pdf()).expect("the file opens");
    let whole = file.by_media(true);
    for page in 1..=3 {
        let (samples, size, boxes) = black_of(&whole, page, None);
        assert_eq!(size, [200, 160], "page {page}");
        assert_eq!(boxes.shown, boxes.media.rect, "page {page}");
        assert_eq!(boxes.corner(), [20.0, 20.0], "page {page}");
        assert_eq!(samples[12 * 200 + 8], 255, "page {page}: the mark outside");
        let (_, size, boxes) = black_of(&file, page, None);
        assert_eq!(size, [160, 130], "page {page}");
        assert_eq!(boxes.shown, boxes.crop.rect, "page {page}");
    }
}
