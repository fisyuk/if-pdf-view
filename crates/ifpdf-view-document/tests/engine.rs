//! The engine link: a PDF built here opens through the public API of ifPDF Engine
//! (`ifpdf_model::Document`), and the engine reads back the page that was written.

use ifpdf_model::{Bytes, Document, Limits};

/// A one-page PDF whose page has the MediaBox `media`: header, body, cross-reference table and
/// trailer (ISO 32000-1, 7.5); the offsets of the table are counted from the bytes written.
fn one_page(media: [i32; 4]) -> Vec<u8> {
    let [left, bottom, right, top] = media;
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!(
            "<< /Type /Page /Parent 2 0 R /Resources << >> \
             /MediaBox [{left} {bottom} {right} {top}] >>"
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
    pdf.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    pdf
}

#[test]
fn engine_reads_the_page_written() {
    let media = [12, 34, 567, 890];
    let doc = Document::open(Bytes::from(one_page(media)), &Limits::default())
        .expect("the engine opens the file");
    assert_eq!(doc.page_count(), 1);
    let page = doc
        .page(1)
        .expect("page 1 is in the tree")
        .expect("page 1 reads");
    let got = page.media_box();
    assert_eq!(
        [got.left, got.bottom, got.right, got.top],
        media.map(f64::from)
    );
}
