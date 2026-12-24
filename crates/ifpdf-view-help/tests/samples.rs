//! The sample documents of the help's pictures:
//! each built here, compared byte for byte with the committed
//! `samples/<name>.pdf`, and opened through `ifpdf-view-document` to find its inks: a seam check
//! of our generator. `IFPDF_HELP_SAMPLES=write` writes the files instead. Our own content and ink
//! names only.

use std::path::Path;

use ifpdf_host::Cancel;
use ifpdf_view_barcodes::Type;
use ifpdf_view_barcodes::testing::{Modules, codes};
use ifpdf_view_document::testing::{boxed_pages_pdf, mm, separation};
use ifpdf_view_document::{Document, inks};

/// The graphics state that overprints (`/OP`, `/op`, `/OPM 1`; ISO 32000-2:2020, 8.6.7).
const OVERPRINT: &str = "/OP1 << /Type /ExtGState /OP true /op true /OPM 1 >>";

/// `x y w h re` of a rectangle given in mm as left, bottom, width, height.
fn re([x, y, w, h]: [f32; 4]) -> String {
    format!("{} {} {} {} re", mm(x), mm(y), mm(w), mm(h))
}

/// The page boxes of a page of `trim` mm with `bleed` mm around it and `margin` mm beyond.
fn boxes([width, height]: [f32; 2], bleed: f32, margin: f32) -> String {
    let edge = bleed + margin;
    let [mw, mh] = [width + 2.0 * edge, height + 2.0 * edge].map(mm);
    let [b0, b1] = [margin, margin].map(mm);
    let [b2, b3] = [width + bleed * 2.0 + margin, height + bleed * 2.0 + margin].map(mm);
    let [t0, t1, t2, t3] = [edge, edge, edge + width, edge + height].map(mm);
    format!(
        "/MediaBox [0 0 {mw} {mh}] /BleedBox [{b0} {b1} {b2} {b3}] /TrimBox [{t0} {t1} {t2} {t3}]"
    )
}

/// A label of 100 × 70 mm with 3 mm bleed: a White underprint, CMYK artwork, the spots
/// "Label Orange" and "Label Green", an area of 370 % total ink and a spot "Varnish" over it.
fn label() -> Vec<u8> {
    let at = 9.0; // the trim box's corner: 3 mm bleed and 6 mm margin
    let r = |x: f32, y: f32, w: f32, h: f32| re([at + x, at + y, w, h]);
    let mut c = String::new();
    c.push_str(&format!(
        "/OP1 gs /W cs 1 scn {} f\n",
        r(-3.0, -3.0, 106.0, 76.0)
    ));
    c.push_str(&format!(
        "0.15 0.02 0 0 k {} f\n",
        r(-3.0, -3.0, 106.0, 76.0)
    ));
    c.push_str(&format!("/O cs 1 scn {} f\n", r(-3.0, 48.0, 106.0, 25.0)));
    c.push_str(&format!("/G cs 1 scn {} f\n", r(8.0, 8.0, 30.0, 30.0)));
    c.push_str(&format!("/G cs 0.4 scn {} f\n", r(42.0, 8.0, 16.0, 30.0)));
    c.push_str(&format!("1 0.9 0.9 0.9 k {} f\n", r(64.0, 8.0, 28.0, 30.0)));
    c.push_str(&format!("0 0 0 1 k {} f\n", r(8.0, 42.0, 84.0, 2.0)));
    c.push_str(&format!("/V cs 1 scn {} f\n", r(60.0, 4.0, 36.0, 38.0)));
    let resources = format!(
        "<< /ColorSpace << /W {} /O {} /G {} /V {} >> /ExtGState << {OVERPRINT} >> >>",
        separation("White", [0.0, 0.0, 0.0, 0.0]),
        separation("Label#20Orange", [0.0, 0.6, 1.0, 0.0]),
        separation("Label#20Green", [0.8, 0.0, 0.9, 0.1]),
        separation("Varnish", [0.0, 0.0, 0.1, 0.0]),
    );
    boxed_pages_pdf(&[(boxes([100.0, 70.0], 3.0, 6.0), resources, c.into_bytes())])
}

/// A flat carton of 200 × 150 mm: CMYK panels and its die line, a stroke in the spot "Die Cut"
/// that overprints.
fn carton() -> Vec<u8> {
    let at = 9.0;
    let r = |x: f32, y: f32, w: f32, h: f32| re([at + x, at + y, w, h]);
    let mut c = String::new();
    let panels = [
        ("0.7 0.1 0 0 k", [20.0, 40.0, 50.0, 70.0]),
        ("0 0.5 0.9 0 k", [70.0, 40.0, 40.0, 70.0]),
        ("0.7 0.1 0 0 k", [110.0, 40.0, 50.0, 70.0]),
        ("0 0.5 0.9 0 k", [160.0, 40.0, 40.0, 70.0]),
        ("0.1 0 0.6 0 k", [70.0, 0.0, 40.0, 40.0]),
        ("0.1 0 0.6 0 k", [70.0, 110.0, 40.0, 40.0]),
        ("0 0 0 0.8 k", [30.0, 60.0, 30.0, 8.0]),
    ];
    for (paint, [x, y, w, h]) in panels {
        c.push_str(&format!(
            "{paint} {} f\n",
            r(x - 3.0, y - 3.0, w + 6.0, h + 6.0)
        ));
    }
    let outline = [
        [20.0, 40.0],
        [70.0, 40.0],
        [70.0, 0.0],
        [110.0, 0.0],
        [110.0, 40.0],
        [200.0, 40.0],
        [200.0, 110.0],
        [110.0, 110.0],
        [110.0, 150.0],
        [70.0, 150.0],
        [70.0, 110.0],
        [20.0, 110.0],
        [0.0, 100.0],
        [0.0, 50.0],
    ];
    c.push_str("/OP1 gs /D CS 1 SCN 0.5 w\n");
    for (i, [x, y]) in outline.iter().enumerate() {
        let op = if i == 0 { "m" } else { "l" };
        c.push_str(&format!("{} {} {op}\n", mm(at + x), mm(at + y)));
    }
    c.push_str("h S\n");
    let resources = format!(
        "<< /ColorSpace << /D {} >> /ExtGState << {OVERPRINT} >> >>",
        separation("Die#20Cut", [0.0, 1.0, 0.0, 0.0]),
    );
    let page = boxes([200.0, 150.0], 3.0, 6.0);
    boxed_pages_pdf(&[(page, resources, c.into_bytes())])
}



fn barcodes() -> Vec<u8> {
    let all = codes();
    let find = |kind: Type, text: &str| {
        all.iter()
            .find(|s| {
                s.kind == kind
                    && s.text == text
                    && !matches!(s.verdict, ifpdf_view_barcodes::Verdict::Wrong { .. })
            })
            .unwrap_or_else(|| panic!("no {kind:?} {text} in codes.txt"))
    };
    let linear = [
        (find(Type::Ean13, "4006381333931"), 0.33),
        (find(Type::UpcA, "036000291452"), 0.33),
        (find(Type::Itf14, "15400141288763"), 0.4),
        (find(Type::Code128, "LOT-12345"), 0.3),
        (
            find(
                Type::Gs1_128,
                "0104006381333931310300125010LOT-7\u{1d}17270331",
            ),
            0.25,
        ),
        (find(Type::Code39, "0123456789ABCDEFGHIJ"), 0.2),
    ];
    let matrix = [
        (find(Type::Qr, "IFPDF VIEW 1"), 0.6),
        (find(Type::DataMatrix, "LOT 12345"), 0.6),
    ];
    let (width, bar) = (120.0f32, 15.0f32);
    let mut c = String::from("0 0 0 1 k\n");
    let mut y = 10.0f32;
    for (sample, module) in linear.iter().rev() {
        let Modules::Bars(bars) = &sample.modules else {
            panic!("{:?} is linear", sample.kind);
        };
        let mut x = 15.0f32;
        for (i, element) in bars.iter().enumerate() {
            let w = *element as f32 * module;
            if i % 2 == 0 {
                c.push_str(&format!("{}\n", re([x, y, w, bar])));
            }
            x += w;
        }
        c.push_str("f\n");
        y += bar + 10.0;
    }
    let mut x = 15.0f32;
    let mut top = y;
    for (sample, module) in matrix {
        let Modules::Cells(rows) = &sample.modules else {
            panic!("{:?} is a matrix", sample.kind);
        };
        let side = rows.len() as f32 * module;
        for (row, cells) in rows.iter().enumerate() {
            let cy = y + side - (row as f32 + 1.0) * module;
            for (col, dark) in cells.iter().enumerate() {
                if *dark {
                    c.push_str(&format!(
                        "{}\n",
                        re([x + col as f32 * module, cy, module, module])
                    ));
                }
            }
        }
        c.push_str("f\n");
        x += side + 20.0;
        top = top.max(y + side);
    }
    let height = top + 10.0;
    let page = format!("/MediaBox [0 0 {} {}]", mm(width), mm(height));
    boxed_pages_pdf(&[(page, "<< >>".to_string(), c.into_bytes())])
}

/// A pattern of 100 × 100 mm whose opposite edges meet: every shape that leaves the trim box on
/// one side comes in on the other, clipped to the trim box.
fn seamless() -> Vec<u8> {
    let (at, side) = (3.0f32, 100.0f32);
    let mut c = format!(
        "q {} W n\n0.05 0 0.1 0 k {} f\n",
        re([at, at, side, side]),
        re([at, at, side, side])
    );
    let shapes = [
        ("0.8 0.2 0 0 k", [80.0, 60.0, 35.0, 20.0]),
        ("0 0.7 0.3 0 k", [30.0, 85.0, 20.0, 30.0]),
        ("0.6 0 0.8 0 k", [90.0, 92.0, 22.0, 18.0]),
        ("0 0 0 0.7 k", [10.0, 20.0, 25.0, 12.0]),
    ];
    for (paint, [x, y, w, h]) in shapes {
        for dx in [-side, 0.0, side] {
            for dy in [-side, 0.0, side] {
                c.push_str(&format!(
                    "{paint} {} f\n",
                    re([at + x + dx, at + y + dy, w, h])
                ));
            }
        }
    }
    c.push_str("Q\n");
    let [m, t0, t1] = [side + 2.0 * at, at, at + side].map(mm);
    let page = format!("/MediaBox [0 0 {m} {m}] /TrimBox [{t0} {t0} {t1} {t1}]");
    boxed_pages_pdf(&[(page, "<< >>".to_string(), c.into_bytes())])
}

/// The tints of the flexo vignette, in percent: the highlights in fine steps.
const FLEXO_STEPS: [u32; 16] = [0, 1, 2, 3, 4, 5, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100];

/// A vignette of [`FLEXO_STEPS`] in the spot "Flexo Blue" and, under it, in Black.
fn flexo() -> Vec<u8> {
    let (step, tall, margin) = (10.0f32, 20.0f32, 10.0f32);
    let mut c = String::new();
    for (row, paint) in [(1usize, "/B cs {t} scn"), (0, "0 0 0 {t} k")] {
        for (i, percent) in FLEXO_STEPS.iter().enumerate() {
            let t = format!("{:.2}", *percent as f32 / 100.0);
            let x = margin + i as f32 * step;
            let y = margin + row as f32 * (tall + 5.0);
            c.push_str(&format!(
                "{} {} f\n",
                paint.replace("{t}", &t),
                re([x, y, step, tall])
            ));
        }
    }
    let width = 2.0 * margin + FLEXO_STEPS.len() as f32 * step;
    let height = 2.0 * margin + 2.0 * tall + 5.0;
    let page = format!("/MediaBox [0 0 {} {}]", mm(width), mm(height));
    let resources = format!(
        "<< /ColorSpace << /B {} >> >>",
        separation("Flexo#20Blue", [1.0, 0.45, 0.0, 0.05])
    );
    boxed_pages_pdf(&[(page, resources, c.into_bytes())])
}

/// the generator is deterministic and the committed samples are its output; each opens
/// and holds the inks named.
#[test]
fn samples() {
    let samples: [(&str, Vec<u8>, &[&str]); 5] = [
        (
            "label",
            label(),
            &[
                "Label Orange",
                "Label Green",
                "White",
                "Varnish",
                "Cyan",
                "Black",
            ],
        ),
        ("carton", carton(), &["Die Cut", "Cyan", "Black"]),
        ("barcodes", barcodes(), &["Black"]),
        ("seamless", seamless(), &["Cyan", "Magenta", "Black"]),
        ("flexo", flexo(), &["Flexo Blue", "Black"]),
    ];
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples");
    let write = std::env::var("IFPDF_HELP_SAMPLES").as_deref() == Ok("write");
    for (name, bytes, named) in samples {
        let path = dir.join(format!("{name}.pdf"));
        assert!(bytes.len() < 200 * 1024, "{name}: {} bytes", bytes.len());
        if write {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(&path, &bytes).unwrap();
        } else {
            let stored = std::fs::read(&path).unwrap_or_default();
            assert!(
                stored == bytes,
                "{name}: the generator's output is not {}",
                path.display()
            );
            assert_eq!(
                ifpdf_view_help::sample(name),
                Some(&stored[..]),
                "{name} compiled in"
            );
        }
        let info = Document::open(bytes).unwrap().info(&Cancel::new());
        let listed = inks(info.inks().unwrap());
        let names: Vec<&str> = listed.iter().map(|ink| ink.name.as_str()).collect();
        for ink in named {
            assert!(names.contains(ink), "{name}: no ink {ink} in {names:?}");
        }
    }
}
