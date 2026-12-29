//! The sample documents of the help's pictures:
//! each built here, compared byte for byte with the committed
//! `samples/<file>`, a PDF also opened through `ifpdf-view-document` to find its inks: a seam check
//! of our generator. `IFPDF_HELP_SAMPLES=write` writes the files instead. Our own content and ink
//! names only.

use std::path::Path;

use ifpdf_host::Cancel;
use ifpdf_view_barcodes::Type;
use ifpdf_view_barcodes::testing::{Modules, codes, ean};
use ifpdf_view_document::testing::{
    boxed_pages_pdf, cmyk_profile, icc_stream, made_acv, marked_sheet_pdf, mm, separation,
};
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

/// A PDF of `objects` numbered from 1, the first its catalog (ISO 32000-2:2020, 7.5): header, body,
/// cross-reference table and trailer.
fn assembled(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for (index, body) in objects.iter().enumerate() {
        table.push_str(&format!("{:010} 00000 n \n", pdf.len()));
        pdf.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let trailer = format!(
        "{table}trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
        objects.len() + 1,
        pdf.len()
    );
    pdf.extend_from_slice(trailer.as_bytes());
    pdf
}

/// A stream object: the dictionary's entries `dict` with its `/Length`, then the bytes.
fn stream(dict: &str, bytes: &[u8]) -> Vec<u8> {
    let head = format!("<< {dict} /Length {} >>\nstream\n", bytes.len());
    [head.as_bytes(), bytes, b"\nendstream"].concat()
}

/// Lines of text as bars, `tall` mm each at a step of twice that: the first at `top`, down from
/// it, each as wide as `widths` says.
fn lines(c: &mut String, paint: &str, [x, top]: [f32; 2], tall: f32, widths: &[f32]) {
    for (i, width) in widths.iter().enumerate() {
        let y = top - tall - 2.0 * tall * i as f32;
        c.push_str(&format!("{paint} {} f\n", re([x, y, *width, tall])));
    }
}

/// A leaflet of 4 pages, 105 × 148 mm with 3 mm bleed, that differ at a thumbnail's size. Page 1
/// holds the layers: Artwork; English and Deutsch under the heading Languages, one hiding the other;
/// Die Line, a processing step (ISO 19593-1) that is shown and not printed; Varnish. Another layer
/// configuration, "German Edition", shows Deutsch. Page 2 has a field in a CMYK space with an
/// embedded profile of its own; there is no output intent.
fn leaflet() -> Vec<u8> {
    let at = 9.0;
    let size = [105.0, 148.0];
    let r = |x: f32, y: f32, w: f32, h: f32| re([at + x, at + y, w, h]);
    let whole = r(-3.0, -3.0, size[0] + 6.0, size[1] + 6.0);
    let mut cover = format!("/OC /Artwork BDC\n0.75 0.25 0 0 k {whole} f\n");
    cover.push_str(&format!(
        "0.1 0 0.05 0 k {} f\n",
        r(-3.0, -3.0, 111.0, 63.0)
    ));
    cover.push_str(&format!("0 0.55 0.9 0 k {} f\n", r(20.0, 45.0, 65.0, 65.0)));
    cover.push_str(&format!("0 0.1 0.7 0 k {} f\n", r(32.0, 57.0, 41.0, 41.0)));
    cover.push_str("EMC\n/OC /English BDC\n");
    lines(
        &mut cover,
        "0 0 0 0 k",
        [at + 15.0, at + 136.0],
        5.0,
        &[75.0, 48.0],
    );
    lines(
        &mut cover,
        "0 0 0 1 k",
        [at + 15.0, at + 34.0],
        2.0,
        &[70.0, 75.0, 62.0, 30.0],
    );
    cover.push_str("EMC\n/OC /Deutsch BDC\n");
    lines(
        &mut cover,
        "0 0 0 0 k",
        [at + 15.0, at + 136.0],
        5.0,
        &[52.0, 70.0],
    );
    lines(
        &mut cover,
        "0 0 0 1 k",
        [at + 15.0, at + 34.0],
        2.0,
        &[75.0, 58.0, 75.0, 73.0, 44.0],
    );
    cover.push_str("EMC\n/OC /Varnish BDC\n");
    cover.push_str(&format!("/V cs 1 scn {} f\n", r(20.0, 45.0, 65.0, 65.0)));
    cover.push_str("EMC\n/OC /DieLine BDC\n/OP1 gs /D CS 1 SCN 1 w\n");
    cover.push_str(&format!("{} S\n", r(0.0, 0.0, size[0], size[1])));
    cover.push_str(&format!("{} S\nEMC\n", r(42.5, 141.0, 20.0, 3.0)));

    let mut profiled = format!("0.05 0 0.1 0 k {whole} f\n");
    profiled.push_str(&format!(
        "/P cs 0.1 0.6 0.8 0.05 scn {} f\n",
        r(-3.0, 74.0, 111.0, 77.0)
    ));
    profiled.push_str(&format!("0 0 0 0 k {} f\n", r(15.0, 90.0, 28.0, 45.0)));
    lines(
        &mut profiled,
        "0 0 0 1 k",
        [at + 15.0, at + 62.0],
        4.0,
        &[55.0],
    );
    let text = [75.0, 70.0, 75.0, 66.0, 75.0, 72.0, 40.0];
    lines(
        &mut profiled,
        "0 0 0 1 k",
        [at + 15.0, at + 48.0],
        2.0,
        &text,
    );

    let mut table = format!("0 0 0.05 0 k {whole} f\n");
    lines(
        &mut table,
        "0.8 0 0.6 0.1 k",
        [at + 15.0, at + 136.0],
        4.0,
        &[60.0],
    );
    for row in 0..6 {
        let y = 102.0 - 17.0 * row as f32;
        let paint = if row % 2 == 0 {
            "0.35 0 0.3 0 k"
        } else {
            "0.12 0 0.1 0 k"
        };
        table.push_str(&format!("{paint} {} f\n", r(15.0, y, 75.0, 15.0)));
        lines(
            &mut table,
            "0 0 0 0.9 k",
            [at + 19.0, at + y + 9.0],
            3.0,
            &[22.0],
        );
        let right = 50.0 - 6.0 * (row % 3) as f32;
        lines(
            &mut table,
            "0 0 0 0.9 k",
            [at + right, at + y + 9.0],
            3.0,
            &[84.0 - right],
        );
    }

    let mut back = format!("0.9 0.7 0.1 0.3 k {whole} f\n");
    back.push_str(&format!(
        "0 0.55 0.9 0 k {} f\n",
        r(-3.0, -3.0, 111.0, 23.0)
    ));
    back.push_str(&format!("0 0 0 0 k {} f\n", r(32.0, 62.0, 41.0, 41.0)));
    back.push_str(&format!("0 0.1 0.7 0 k {} f\n", r(40.0, 70.0, 25.0, 25.0)));
    lines(
        &mut back,
        "0 0 0 0 k",
        [at + 30.0, at + 50.0],
        2.0,
        &[45.0, 45.0, 45.0],
    );

    // Objects 3 to 6 are the pages, 7 to 10 their contents, 11 to 15 the layers, 16 the profile.
    let [artwork, english, deutsch, die_line, varnish] =
        [11, 12, 13, 14, 15].map(|n| format!("{n} 0 R"));
    let layers = format!("{artwork} {english} {deutsch} {die_line} {varnish}");
    let configuration = |name: &str, off: &str| {
        format!(
            "<< /Name ({name}) /Order [{artwork} [(Languages) {english} {deutsch}] {die_line} \
             {varnish}] /OFF [{off}] /RBGroups [[{english} {deutsch}]] \
             /AS [<< /Event /Print /Category [/Print] /OCGs [{die_line}] >>] >>"
        )
    };
    let resources = format!(
        "<< /ColorSpace << /D {} /V {} /P [/ICCBased 16 0 R] >> /ExtGState << {OVERPRINT} >> \
         /Properties << /Artwork {artwork} /English {english} /Deutsch {deutsch} \
         /DieLine {die_line} /Varnish {varnish} >> >>",
        separation("Die#20Cut", [0.0, 1.0, 0.0, 0.0]),
        separation("Varnish", [0.0, 0.0, 0.15, 0.0]),
    );
    let mut objects = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [{layers}] /D {} \
             /Configs [{}] >> >>",
            configuration("English Edition", &deutsch),
            configuration("German Edition", &english)
        )
        .into_bytes(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R 6 0 R] /Count 4 >>".to_vec(),
    ];
    for page in 0..4 {
        let boxes = boxes(size, 3.0, 6.0);
        let content = 7 + page;
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R {boxes} /Resources {resources} \
                 /Contents {content} 0 R >>"
            )
            .into_bytes(),
        );
    }
    objects.extend([cover, profiled, table, back].map(|page| stream("", page.as_bytes())));
    for (name, more) in [
        ("Artwork", ""),
        ("English", ""),
        ("Deutsch", ""),
        (
            "Die Line",
            " /Usage << /Print << /PrintState /OFF >> >> /GTS_Metadata << /GTS_ProcStepsGroup \
             /Structural /GTS_ProcStepsType /Cutting >>",
        ),
        ("Varnish", ""),
    ] {
        objects.push(format!("<< /Type /OCG /Name ({name}){more} >>").into_bytes());
    }
    objects.push(icc_stream(&cmyk_profile("Leaflet Matte Paper")));
    assembled(&objects)
}

/// A laid sheet of 320 × 230 mm, all of it form XObjects: a form that places one label of 58 × 44 mm
/// in 3 columns and 4 rows, a form with two other labels in it, and a control bar placed alone.
fn sheet() -> Vec<u8> {
    let form = |[width, height]: [f32; 2], resources: &str, content: &str| {
        let dict = format!(
            "/Type /XObject /Subtype /Form /BBox [0 0 {} {}] /Resources << {resources} >>",
            mm(width),
            mm(height)
        );
        stream(&dict, content.as_bytes())
    };
    let put =
        |name: &str, x: f32, y: f32| format!("q 1 0 0 1 {} {} cm /{name} Do Q\n", mm(x), mm(y));
    // A label: its field, a badge on it and lines of text.
    let label = |[width, height]: [f32; 2], field: &str, badge: &str| {
        let mut c = format!("{field} {} f\n", re([0.0, 0.0, width, height]));
        let side = height * 0.45;
        c.push_str(&format!(
            "{badge} {} f\n",
            re([5.0, height - side - 5.0, side, side])
        ));
        let text = [width - 10.0, width * 0.6];
        lines(&mut c, "0 0 0 1 k", [5.0, height * 0.33], 2.5, &text);
        c
    };
    let grid: String = (0..12)
        .map(|n| put("Label", 62.0 * (n % 3) as f32, 48.0 * (n / 3) as f32))
        .collect();
    let bar: String = (0..30)
        .map(|n| {
            let paint = [
                "1 0 0 0 k",
                "0 1 0 0 k",
                "0 0 1 0 k",
                "0 0 0 1 k",
                "0 0 0 0.5 k",
            ][n % 5];
            format!("{paint} {} f\n", re([10.0 * n as f32, 0.0, 10.0, 6.0]))
        })
        .collect();
    let page = [
        put("Bar", 10.0, 8.0),
        put("Grid", 10.0, 26.0),
        put("Pair", 210.0, 26.0),
    ]
    .concat();
    let media = [320.0, 230.0].map(mm);
    let sizes = [[58.0, 44.0], [100.0, 92.0]];
    assembled(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /XObject << \
             /Grid 5 0 R /Pair 6 0 R /Bar 7 0 R >> >> /Contents 4 0 R >>",
            media[0], media[1]
        )
        .into_bytes(),
        stream("", page.as_bytes()),
        form([182.0, 188.0], "/XObject << /Label 8 0 R >>", &grid),
        form(
            [100.0, 188.0],
            "/XObject << /Upper 9 0 R /Lower 10 0 R >>",
            &[put("Upper", 0.0, 96.0), put("Lower", 0.0, 0.0)].concat(),
        ),
        form([300.0, 6.0], "", &bar),
        form(
            sizes[0],
            "",
            &label(sizes[0], "0.3 0 0.5 0 k", "0 0.55 0.9 0 k"),
        ),
        form(
            sizes[1],
            "",
            &label(sizes[1], "0 0.2 0.6 0 k", "0.8 0.3 0 0 k"),
        ),
        form(
            sizes[1],
            "",
            &label(sizes[1], "0.35 0.05 0 0 k", "0 0.8 0.3 0 k"),
        ),
    ])
}

/// A label of 100 × 70 mm with three defects apart from each other on it: at the left an image whose
/// `/DCTDecode` data is no JPEG, which is not drawn; in the middle a field whose width is written
/// with an exponent (ISO 32000-2:2020, 7.3.3: a real has none), which is repaired; at the right a
/// field in RGB beside CMYK and the spot "Label Orange", of which View warns.
fn defects() -> Vec<u8> {
    let at = 9.0;
    let r = |x: f32, y: f32, w: f32, h: f32| re([at + x, at + y, w, h]);
    let mut c = format!("0.15 0.02 0 0 k {} f\n", r(-3.0, -3.0, 106.0, 76.0));
    c.push_str(&format!("/O cs 1 scn {} f\n", r(-3.0, 50.0, 106.0, 23.0)));
    lines(
        &mut c,
        "0 0 0 1 k",
        [at + 6.0, at + 11.0],
        2.0,
        &[88.0, 60.0],
    );
    c.push_str(&format!("0 0 0 0 k {} f\n", r(6.0, 16.0, 26.0, 28.0)));
    c.push_str(&format!(
        "q {side} 0 0 {tall} {x} {y} cm /Im Do Q\n",
        side = mm(26.0),
        tall = mm(28.0),
        x = mm(at + 6.0),
        y = mm(at + 16.0)
    ));
    // 26 mm are 73.7 points.
    let [x, y, tall] = [at + 37.0, at + 16.0, 28.0].map(mm);
    c.push_str(&format!("0.8 0 0.9 0.1 k {x} {y} .737e2 {tall} re f\n"));
    c.push_str(&format!(
        "0.85 0.1 0.3 rg {} f\n",
        r(68.0, 16.0, 26.0, 28.0)
    ));
    let page = boxes([100.0, 70.0], 3.0, 6.0);
    let orange = separation("Label#20Orange", [0.0, 0.6, 1.0, 0.0]);
    assembled(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R {page} /Resources << /ColorSpace << /O {orange} >> \
             /XObject << /Im 5 0 R >> >> /Contents 4 0 R >>"
        )
        .into_bytes(),
        stream("", c.as_bytes()),
        stream(
            "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceCMYK \
             /BitsPerComponent 8 /Filter /DCTDecode",
            b"\xFF\xD8\xFF\xD9",
        ),
    ])
}

/// The flat blank of a tuck-end box, 300 × 200, its cut lines on the layer CUT and its crease lines
/// on CREASE: a glue flap of 14, then two fronts of 110 and two sides of 33 in turn, 110 high; lids of
/// 33 with their tucks of 12 above the first front and below the second. A DXF of release 12 whose
/// header names no unit (`$INSUNITS`).
fn drawing() -> Vec<u8> {
    let cut: &[&[[i32; 2]]] = &[&[
        [14, 45],
        [0, 51],
        [0, 149],
        [14, 155],
        [14, 188],
        [20, 200],
        [118, 200],
        [124, 188],
        [124, 155],
        [127, 180],
        [152, 180],
        [157, 155],
        [267, 155],
        [270, 180],
        [295, 180],
        [300, 155],
        [300, 45],
        [295, 20],
        [270, 20],
        [267, 45],
        [267, 12],
        [261, 0],
        [163, 0],
        [157, 12],
        [157, 45],
        [152, 20],
        [127, 20],
        [124, 45],
        [14, 45],
    ]];
    let crease: &[&[[i32; 2]]] = &[
        &[[14, 45], [14, 155]],
        &[[124, 45], [124, 155]],
        &[[157, 45], [157, 155]],
        &[[267, 45], [267, 155]],
        &[[14, 155], [157, 155]],
        &[[267, 155], [300, 155]],
        &[[124, 45], [300, 45]],
        &[[14, 188], [124, 188]],
        &[[157, 12], [267, 12]],
    ];
    let mut out = String::new();
    let mut pair = |code: u32, value: &str| out.push_str(&format!("{code}\n{value}\n"));
    let section = |pair: &mut dyn FnMut(u32, &str), name: &str| {
        pair(0, "SECTION");
        pair(2, name);
    };
    section(&mut pair, "HEADER");
    pair(9, "$ACADVER");
    pair(1, "AC1009");
    pair(0, "ENDSEC");
    section(&mut pair, "TABLES");
    pair(0, "TABLE");
    pair(2, "LAYER");
    pair(70, "2");
    // Red and green of the color index.
    for (name, color) in [("CUT", "1"), ("CREASE", "3")] {
        pair(0, "LAYER");
        pair(2, name);
        pair(70, "0");
        pair(62, color);
        pair(6, "CONTINUOUS");
    }
    pair(0, "ENDTAB");
    pair(0, "ENDSEC");
    section(&mut pair, "ENTITIES");
    for (layer, paths) in [("CUT", cut), ("CREASE", crease)] {
        for line in paths.iter().flat_map(|path| path.windows(2)) {
            pair(0, "LINE");
            pair(8, layer);
            for (end, [x, y]) in line.iter().enumerate() {
                pair(10 + end as u32, &format!("{x}.0"));
                pair(20 + end as u32, &format!("{y}.0"));
            }
        }
    }
    pair(0, "ENDSEC");
    pair(0, "EOF");
    out.into_bytes()
}

/// The letters of "mix well" as polygons of straight strokes, in units of the x-height from the left
/// end of the baseline: the letter's width, then its polygons. Flat tops stand on the x-height, feet on
/// the baseline; the dot of the i and the l stand higher. All polygons turn one way but the counter of
/// the e, which is a hole.
type Letter = (f32, &'static [&'static [[f32; 2]]]);
const M: Letter = (
    1.4,
    &[&[
        [0.0, 0.0],
        [0.2, 0.0],
        [0.2, 0.8],
        [0.6, 0.8],
        [0.6, 0.0],
        [0.8, 0.0],
        [0.8, 0.8],
        [1.2, 0.8],
        [1.2, 0.0],
        [1.4, 0.0],
        [1.4, 1.0],
        [0.0, 1.0],
    ]],
);
const I: Letter = (
    0.2,
    &[
        &[[0.0, 0.0], [0.2, 0.0], [0.2, 1.0], [0.0, 1.0]],
        &[[0.0, 1.25], [0.2, 1.25], [0.2, 1.45], [0.0, 1.45]],
    ],
);
const X: Letter = (
    0.9,
    &[
        &[[0.0, 0.0], [0.25, 0.0], [0.9, 1.0], [0.65, 1.0]],
        &[[0.65, 0.0], [0.9, 0.0], [0.25, 1.0], [0.0, 1.0]],
    ],
);
const W: Letter = (
    1.4,
    &[&[
        [0.32, 0.0],
        [0.52, 0.0],
        [0.7, 0.6],
        [0.88, 0.0],
        [1.08, 0.0],
        [1.4, 1.0],
        [1.18, 1.0],
        [0.98, 0.36],
        [0.8, 1.0],
        [0.6, 1.0],
        [0.42, 0.36],
        [0.22, 1.0],
        [0.0, 1.0],
    ]],
);
const E: Letter = (
    0.9,
    &[
        &[
            [0.0, 0.0],
            [0.9, 0.0],
            [0.9, 0.2],
            [0.2, 0.2],
            [0.2, 0.4],
            [0.9, 0.4],
            [0.9, 1.0],
            [0.0, 1.0],
        ],
        &[[0.2, 0.6], [0.2, 0.8], [0.7, 0.8], [0.7, 0.6]],
    ],
);
const L: Letter = (0.2, &[&[[0.0, 0.0], [0.2, 0.0], [0.2, 1.45], [0.0, 1.45]]]);

/// "mix well" filled in the color set, its baseline from `[x, y]`, the small letters `tall` high, mm.
fn mix_well(c: &mut String, [x, y]: [f32; 2], tall: f32) {
    let mut left = x;
    for letter in [
        Some(M),
        Some(I),
        Some(X),
        None,
        Some(W),
        Some(E),
        Some(L),
        Some(L),
    ] {
        let Some((width, polygons)) = letter else {
            left += 0.45 * tall;
            continue;
        };
        for polygon in polygons {
            path(c, polygon, [left, y], tall);
        }
        c.push_str("f\n");
        left += (width + 0.25) * tall;
    }
}

/// A closed path through `points`, in units of `unit` mm from `[x, y]` mm.
fn path(c: &mut String, points: &[[f32; 2]], [x, y]: [f32; 2], unit: f32) {
    for (i, [px, py]) in points.iter().enumerate() {
        let op = if i == 0 { "m" } else { "l" };
        c.push_str(&format!(
            "{} {} {op} ",
            mm(x + px * unit),
            mm(y + py * unit)
        ));
    }
    c.push_str("h\n");
}

/// A label of 36 × 24 mm, its ground the spot "Label Orange". Above, two squares of 6 mm in the spot
/// "Label Green", each knocking the ground out: the left with a trap, a stroke of 0.4 mm centered on its
/// edge that overprints, so 0.2 mm of it lie over the ground; the right with none. Below, the words
/// "mix well" twice on one baseline in overprinting Black, their small letters 1.2 and 0.9 mm high.
///
///
/// The seed in the help's scene of Simulate Misregistration is chosen for these bytes: the tool takes
/// each ink's direction from the file's hash. After any change of this file choose the seed again and
/// look at the picture: no test sees that its gap is gone.
fn trap() -> Vec<u8> {
    let at = 9.0;
    let r = |x: f32, y: f32, w: f32, h: f32| re([at + x, at + y, w, h]);
    let trapped = r(10.5, 14.5, 6.0, 6.0);
    let mut c = format!("/O cs 1 scn {} f\n", r(-3.0, -3.0, 42.0, 30.0));
    c.push_str(&format!(
        "/G cs 1 scn {trapped} f\n{} f\n",
        r(19.5, 14.5, 6.0, 6.0)
    ));
    c.push_str(&format!("/OP1 gs /G CS 1 SCN {} w {trapped} S\n", mm(0.4)));
    c.push_str("0 0 0 1 k\n");
    mix_well(&mut c, [at + 6.0, at + 5.0], 1.2);
    mix_well(&mut c, [at + 20.0, at + 5.0], 0.9);
    let resources = format!(
        "<< /ColorSpace << /O {} /G {} >> /ExtGState << {OVERPRINT} >> >>",
        separation("Label#20Orange", [0.0, 0.6, 1.0, 0.0]),
        separation("Label#20Green", [0.8, 0.0, 0.9, 0.1]),
    );
    boxed_pages_pdf(&[(boxes([36.0, 24.0], 3.0, 6.0), resources, c.into_bytes())])
}

/// Two EAN-13 in Black, one above the other, bars 15 mm high, 10 mm apart: the upper with its check
/// digit right, the lower with a wrong one. GS1 Prefix 952 is for demonstrations and examples, so
/// neither is a product's (GS1 Identification Standard, the table of GS1 Prefixes:
/// https://ref.gs1.org/standards/genspecs/gscn/2024/GSCN-24-181-ID-Standard.pdf).
fn check_digit() -> Vec<u8> {
    let (module, bar, side) = (0.33f32, 15.0f32, 15.0f32);
    let mut c = String::from("0 0 0 1 k\n");
    let mut right = 0.0f32;
    for (text, y) in [("9521234567899", 35.0f32), ("9521234567894", 10.0)] {
        let Modules::Bars(bars) = ean(Type::Ean13, text).modules else {
            panic!("an EAN-13 is linear");
        };
        let mut x = side;
        for (i, element) in bars.iter().enumerate() {
            let w = *element as f32 * module;
            if i % 2 == 0 {
                c.push_str(&format!("{}\n", re([x, y, w, bar])));
            }
            x += w;
        }
        c.push_str("f\n");
        right = right.max(x);
    }
    let page = format!("/MediaBox [0 0 {} {}]", mm(right + side), mm(60.0));
    boxed_pages_pdf(&[(page, "<< >>".to_string(), c.into_bytes())])
}

/// A page of 100 × 70 mm, a headline, lines of text and a picture's place, with six comments whose
/// authors are roles: a note with a reply and a status, a highlight without words, a rectangle, a line
/// with an arrow, a pencil loop and a stamp. The highlight, the rectangle and the stamp print. Each
/// one shown has an appearance of its own, without letters of a font.
fn comments() -> Vec<u8> {
    let at = 9.0;
    let r = |x: f32, y: f32, w: f32, h: f32| re([at + x, at + y, w, h]);
    // `x y` of a point of the page.
    let p = |x: f32, y: f32| format!("{} {}", mm(at + x), mm(at + y));
    let mut art = format!("0.05 0 0.12 0 k {} f\n", r(-3.0, -3.0, 106.0, 76.0));
    art.push_str(&format!(
        "0.75 0.25 0 0 k {} f\n",
        r(-3.0, 50.0, 106.0, 23.0)
    ));
    art.push_str(&format!("0 0 0 0 k {} f\n", r(8.0, 57.0, 42.0, 6.0)));
    art.push_str(&format!("0 0.45 0.8 0 k {} f\n", r(62.0, 14.0, 30.0, 28.0)));
    art.push_str(&format!("0 0.1 0.6 0 k {} f\n", r(69.0, 20.0, 16.0, 16.0)));
    art.push_str(&format!("0.6 0 0.8 0 k {} f\n", r(12.0, 8.0, 12.0, 8.0)));
    let text = [44.0, 46.0, 45.0, 28.0];
    lines(&mut art, "0 0 0 1 k", [at + 8.0, at + 43.0], 2.5, &text);

    // An appearance drawn in the page's own points: its box is the comment's `/Rect`.
    let look = |[x, y, w, h]: [f32; 4], state: &str, content: &str| {
        let dict = format!(
            "/Type /XObject /Subtype /Form /BBox [{} {}] /Resources << {state} >>",
            p(x, y),
            p(x + w, y + h)
        );
        stream(&dict, content.as_bytes())
    };
    let annot = |[x, y, w, h]: [f32; 4], body: &str| {
        format!(
            "<< /Type /Annot /Rect [{} {}] {body} >>",
            p(x, y),
            p(x + w, y + h)
        )
        .into_bytes()
    };
    let (note, marked) = ([53.0, 56.5, 7.0, 7.0], [7.0, 34.5, 48.0, 4.5]);
    let (frame, arrow) = ([60.5, 12.5, 33.0, 31.0], [40.0, -0.5, 6.0, 12.0]);
    let (pencil, stamp) = ([8.0, 4.5, 20.0, 15.0], [72.0, 54.0, 22.0, 13.0]);

    let mut noted = format!(
        "0 0.1 0.8 0 k 0 0 0 0.8 K 0.7 w {} B\n0 0 0 0.8 k\n",
        r(53.3, 56.8, 6.4, 6.4)
    );
    for y in [61.0, 59.6, 58.2] {
        noted.push_str(&format!("{} f\n", r(54.6, y, 3.8, 0.6)));
    }
    let highlighted = format!("/M gs 0 0 0.9 0 k {} f", r(7.0, 34.5, 48.0, 4.5));
    let framed = format!("0 1 1 0 K 2 w {} S", r(61.0, 13.0, 32.0, 30.0));
    let mut pointed = format!(
        "0 1 1 0 K 0 1 1 0 k 1.5 w {} m {} l S\n",
        p(43.0, 11.0),
        p(43.0, 2.5)
    );
    path(
        &mut pointed,
        &[[0.0, 0.0], [1.5, 3.0], [-1.5, 3.0]],
        [at + 43.0, at],
        1.0,
    );
    pointed.push('f');
    let circled = format!(
        "0.9 0.6 0 0 K 1.8 w 1 J {} m {} {} {} c {} {} {} c S",
        p(18.0, 18.6),
        p(5.0, 19.5),
        p(6.5, 5.5),
        p(18.0, 5.4),
        p(30.5, 5.5),
        p(29.0, 18.5),
        p(16.0, 17.6)
    );
    let mut stamped = format!(
        "0 0 0 0 k 0.8 0 1 0.2 K 2.5 w {} B\n0.8 0 1 0.2 k\n",
        r(72.6, 54.6, 20.8, 11.8)
    );
    let o: &[&[[f32; 2]]] = &[
        &[[0.0, 0.0], [5.0, 0.0], [5.0, 7.0], [0.0, 7.0]],
        &[[1.5, 1.5], [1.5, 5.5], [3.5, 5.5], [3.5, 1.5]],
    ];
    let k: &[&[[f32; 2]]] = &[
        &[[0.0, 0.0], [1.5, 0.0], [1.5, 7.0], [0.0, 7.0]],
        &[
            [1.5, 3.0],
            [3.5, 0.0],
            [5.4, 0.0],
            [2.8, 3.8],
            [5.2, 7.0],
            [3.4, 7.0],
            [1.5, 4.4],
        ],
    ];
    for (letter, x) in [(o, 77.0), (k, 84.0)] {
        for polygon in letter {
            path(&mut stamped, polygon, [at + x, at + 57.0], 1.0);
        }
        stamped.push_str("f\n");
    }

    // Objects 5 to 12 are the annotations, 13 to 18 the appearances. `/F` 4 is Print, 24 No Zoom and
    // No Rotate, 30 these three and Hidden (ISO 32000-2:2020, 12.5.3).
    assembled(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R {} /Resources << >> /Contents 4 0 R \
             /Annots [5 0 R 6 0 R 7 0 R 8 0 R 9 0 R 10 0 R 11 0 R 12 0 R] >>",
            boxes([100.0, 70.0], 3.0, 6.0)
        )
        .into_bytes(),
        stream("", art.as_bytes()),
        annot(
            note,
            "/Subtype /Text /Name /Note /F 24 /T (Prepress) /NM (note-1) \
             /Contents (Is this headline final?) /M (D:20261012091500+02'00') /AP << /N 13 0 R >>",
        ),
        annot(
            note,
            "/Subtype /Text /F 24 /T (Design) /NM (reply-1) /IRT 5 0 R /RT /R \
             /Contents (Yes, it is final.) /M (D:20261012104000+02'00')",
        ),
        annot(
            note,
            "/Subtype /Text /F 30 /T (Prepress) /IRT 5 0 R /StateModel (Review) \
             /State (Accepted) /Contents (Accepted set by Prepress) /M (D:20261012110500+02'00')",
        ),
        annot(
            marked,
            &format!(
                "/Subtype /Highlight /F 4 /T (Prepress) /M (D:20261012092000+02'00') \
                 /QuadPoints [{} {} {} {}] /AP << /N 14 0 R >>",
                p(7.0, 39.0),
                p(55.0, 39.0),
                p(7.0, 34.5),
                p(55.0, 34.5)
            ),
        ),
        annot(
            frame,
            "/Subtype /Square /F 4 /T (Design) /Contents (Replace this picture.) \
             /M (D:20261012105000+02'00') /AP << /N 15 0 R >>",
        ),
        annot(
            arrow,
            &format!(
                "/Subtype /Line /F 0 /T (Prepress) /Contents (Keep 3 mm free here.) \
                 /L [{} {}] /LE [/None /ClosedArrow] /M (D:20261012093000+02'00') \
                 /AP << /N 16 0 R >>",
                p(43.0, 11.0),
                p(43.0, 0.0)
            ),
        ),
        annot(
            pencil,
            &format!(
                "/Subtype /Ink /F 0 /T (Design) /Contents (Move this up.) \
                 /InkList [[{} {} {} {} {}]] /M (D:20261012105500+02'00') /AP << /N 17 0 R >>",
                p(18.0, 18.6),
                p(8.6, 12.0),
                p(18.0, 5.4),
                p(27.4, 12.0),
                p(16.0, 17.6)
            ),
        ),
        annot(
            stamp,
            "/Subtype /Stamp /F 4 /T (Printing) /Contents (Proof approved.) \
             /M (D:20261013140000+02'00') /AP << /N 18 0 R >>",
        ),
        look(note, "", &noted),
        look(
            marked,
            "/ExtGState << /M << /BM /Multiply >> >>",
            &highlighted,
        ),
        look(frame, "", &framed),
        look(arrow, "", &pointed),
        look(pencil, "", &circled),
        look(stamp, "", &stamped),
    ])
}

/// the generator is deterministic, the committed samples are its output and every file of
/// `samples/`; each PDF opens with its pages and holds the inks named. The other formats are opened
/// by the scenes of `ifpdf-view`'s own tests.
#[test]
fn samples() {
    // The pages and the inks of a PDF.
    type Holds = Option<(usize, &'static [&'static str])>;
    let samples: [(&str, Vec<u8>, Holds); 14] = [
        (
            "label.pdf",
            label(),
            Some((
                1,
                &[
                    "Label Orange",
                    "Label Green",
                    "White",
                    "Varnish",
                    "Cyan",
                    "Black",
                ],
            )),
        ),
        (
            "carton.pdf",
            carton(),
            Some((1, &["Die Cut", "Cyan", "Black"])),
        ),
        ("barcodes.pdf", barcodes(), Some((1, &["Black"]))),
        (
            "seamless.pdf",
            seamless(),
            Some((1, &["Cyan", "Magenta", "Black"])),
        ),
        ("flexo.pdf", flexo(), Some((1, &["Flexo Blue", "Black"]))),
        (
            "leaflet.pdf",
            leaflet(),
            Some((4, &["Die Cut", "Varnish", "Cyan", "Black"])),
        ),
        (
            "sheet.pdf",
            sheet(),
            Some((1, &["Cyan", "Magenta", "Yellow", "Black"])),
        ),
        (
            "defects.pdf",
            defects(),
            Some((1, &["Label Orange", "Cyan", "Black"])),
        ),
        (
            "trap.pdf",
            trap(),
            Some((1, &["Label Orange", "Label Green", "Black"])),
        ),
        ("check-digit.pdf", check_digit(), Some((1, &["Black"]))),
        (
            "comments.pdf",
            comments(),
            Some((1, &["Cyan", "Magenta", "Yellow", "Black"])),
        ),
        (
            "cropped.pdf",
            marked_sheet_pdf(),
            Some((2, &["Orange", "Cyan", "Magenta", "Yellow", "Black"])),
        ),
        ("drawing.dxf", drawing(), None),
        ("plate.acv", made_acv(4), None),
    ];
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples");
    let write = std::env::var("IFPDF_HELP_SAMPLES").as_deref() == Ok("write");
    let sorted = |mut names: Vec<String>| {
        names.sort();
        names
    };
    let made = sorted(
        samples
            .iter()
            .map(|(file, _, _)| file.to_string())
            .collect(),
    );
    for (file, bytes, holds) in samples {
        let path = dir.join(file);
        assert!(bytes.len() < 200 * 1024, "{file}: {} bytes", bytes.len());
        if write {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(&path, &bytes).unwrap();
        } else {
            let stored = std::fs::read(&path).unwrap_or_default();
            assert!(
                stored == bytes,
                "{file}: the generator's output is not {}",
                path.display()
            );
            assert!(
                ifpdf_view_help::sample(file) == Some(&stored[..]),
                "{file} compiled in"
            );
        }
        let Some((pages, named)) = holds else {
            continue;
        };
        let document = Document::open(bytes).unwrap();
        assert_eq!(document.page_count(), pages, "{file}: its pages");
        let info = document.info(&Cancel::new());
        let listed = inks(info.inks().unwrap());
        let names: Vec<&str> = listed.iter().map(|ink| ink.name.as_str()).collect();
        for ink in named {
            assert!(names.contains(ink), "{file}: no ink {ink} in {names:?}");
        }
    }
    let there = std::fs::read_dir(&dir).unwrap();
    let there = there.map(|file| file.unwrap().file_name().into_string().unwrap());
    assert_eq!(sorted(there.collect()), made, "the files of `samples/`");
    let table = ifpdf_view_help::SAMPLES
        .iter()
        .map(|(file, _)| file.to_string());
    if !write {
        assert_eq!(sorted(table.collect()), made, "`SAMPLES`");
    }
}
