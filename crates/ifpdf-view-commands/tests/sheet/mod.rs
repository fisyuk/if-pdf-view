//! The tests' file format `sample.sheet`: a fixture that proves
//! the point where a format's reader plugs in, no real format. Its reader runs in View's own
//! process.
//!
//! A file: `SHEET 1\n`; the length of the header, 4 bytes, the lowest first; the header, JSON:
//! `sheets` (the interface's [`wire::Sheets`]) and `pixels` (each page's width and height in
//! samples); then the plates, 8 bits a sample, 255 full ink, by page, by the page's inks, row by
//! row.

use ifpdf_view_extension as wire;
use serde_json::Value;

pub const FORMAT: &str = "sample.sheet";
const LEAD: &[u8] = b"SHEET 1\n";
/// The most bytes a call of `Reach::read` gives.
const READ_MAX: usize = 16 << 20;

pub fn declaration() -> wire::FormatDecl {
    wire::FormatDecl {
        id: FORMAT.to_string(),
        name: "Sample sheet".to_string(),
        extensions: vec!["sheet".to_string()],
        starts: vec![wire::Start {
            at: 0,
            bytes: LEAD.to_vec(),
        }],
        gives: wire::Gives::Pages,
        turns: false,
    }
}

fn wrong(reason: impl std::fmt::Display) -> wire::Failure {
    wire::Failure::new("sample.wrong").arg("reason", reason)
}

/// `length` bytes of the file at `at`, however many reads they take.
fn read(reach: &mut dyn wire::Reach, at: u64, length: usize) -> Result<Vec<u8>, wire::Failure> {
    let mut bytes = Vec::with_capacity(length);
    while bytes.len() < length {
        let part = (length - bytes.len()).min(READ_MAX);
        bytes.extend(reach.read(0, at + bytes.len() as u64, part as u32)?);
    }
    Ok(bytes)
}

/// A page of the open file: its size in points and in samples, its inks and where its plates begin.
struct Page {
    size: [f64; 2],
    pixels: [u32; 2],
    inks: Vec<u32>,
    at: u64,
}

/// The reader of one open file: what it described.
#[derive(Default)]
pub struct Reader {
    pages: Vec<Page>,
}

impl Reader {
    /// The answer to a request about a format; none to any other.
    pub fn answer(
        &mut self,
        reach: &mut dyn wire::Reach,
        request: &wire::Request,
    ) -> Option<Result<wire::Response, wire::Failure>> {
        match request {
            wire::Request::Describe { length, .. } => Some(
                (self.describe(reach, *length))
                    .map(|sheets| wire::Response::Described(wire::Described::Pages(sheets))),
            ),
            wire::Request::Draw {
                page, ppi, region, ..
            } => Some((self.draw(reach, *page, *ppi, *region)).map(|()| wire::Response::Done)),
            _ => None,
        }
    }

    fn describe(
        &mut self,
        reach: &mut dyn wire::Reach,
        length: u64,
    ) -> Result<wire::Sheets, wire::Failure> {
        let lead = read(reach, 0, LEAD.len() + 4)?;
        let (_, count) = lead.split_at(LEAD.len());
        let count = u32::from_le_bytes(count.try_into().map_err(wrong)?) as usize;
        let header = read(reach, lead.len() as u64, count)?;
        let mut header: Value = serde_json::from_slice(&header).map_err(wrong)?;
        let sheets: wire::Sheets =
            serde_json::from_value(header["sheets"].take()).map_err(wrong)?;
        let pixels: Vec<[u32; 2]> =
            serde_json::from_value(header["pixels"].take()).map_err(wrong)?;
        let mut at = (lead.len() + count) as u64;
        self.pages.clear();
        for (sheet, pixels) in sheets.pages.iter().zip(pixels) {
            self.pages.push(Page {
                size: sheet.size,
                pixels,
                inks: sheet.inks.clone(),
                at,
            });
            at += u64::from(pixels[0]) * u64::from(pixels[1]) * sheet.inks.len() as u64;
        }
        if at > length {
            return Err(wrong(format!("the file has {length} bytes of {at}")));
        }
        Ok(sheets)
    }

    fn draw(
        &self,
        reach: &mut dyn wire::Reach,
        page: usize,
        ppi: u32,
        [left, top, right, bottom]: [u32; 4],
    ) -> Result<(), wire::Failure> {
        let page = (page.checked_sub(1))
            .and_then(|index| self.pages.get(index))
            .ok_or_else(|| wrong("no such page"))?;
        let side = |points: f64| (points * f64::from(ppi) / 72.0).round().max(1.0) as u32;
        let columns = spans(left, right, side(page.size[0]), page.pixels[0]);
        let rows = spans(top, bottom, side(page.size[1]), page.pixels[1]);
        let samples = (right - left) as usize * (bottom - top) as usize;
        let whole = u64::from(page.pixels[0]);
        let (first, last) = match (rows.first(), rows.last()) {
            (Some(first), Some(last)) => (first[0].0, last[last.len() - 1].0),
            _ => return Err(wrong("no such region")),
        };
        for (place, ink) in page.inks.iter().enumerate() {
            let plate = page.at + whole * u64::from(page.pixels[1]) * place as u64;
            let band = read(
                reach,
                plate + whole * u64::from(first),
                (whole * u64::from(last - first + 1)) as usize,
            )?;
            let mut out = Vec::with_capacity(samples);
            // The sums along one row of samples, kept while the next rows still take it.
            let mut line = (u32::MAX, vec![0u64; columns.len()]);
            for row in &rows {
                let mut sums = vec![0u64; columns.len()];
                for (source, share) in row {
                    if line.0 != *source {
                        let from = (source - first) as usize * whole as usize;
                        let bytes = &band[from..from + whole as usize];
                        for (sum, column) in line.1.iter_mut().zip(&columns) {
                            *sum = (column.iter())
                                .map(|(at, share)| u64::from(bytes[*at as usize]) * share)
                                .sum();
                        }
                        line.0 = *source;
                    }
                    for (sum, part) in sums.iter_mut().zip(&line.1) {
                        *sum += part * share;
                    }
                }
                let all = whole * u64::from(page.pixels[1]);
                out.extend(sums.iter().map(|sum| ((sum + all / 2) / all) as u8));
            }
            reach.plate(*ink, out)?;
        }
        Ok(())
    }
}

/// For each pixel `from` to `to` of a side of `out` pixels, the samples of a side of `source` it
/// covers, each with its share of the pixel; a pixel's shares make `source`.
fn spans(from: u32, to: u32, out: u32, source: u32) -> Vec<Vec<(u32, u64)>> {
    let (out, source) = (u64::from(out), u64::from(source));
    (u64::from(from)..u64::from(to))
        .map(|pixel| {
            let (start, end) = (pixel * source, (pixel + 1) * source);
            (start / out..end.div_ceil(out))
                .map(|at| {
                    let share = end.min((at + 1) * out) - start.max(at * out);
                    (at as u32, share)
                })
                .collect()
        })
        .collect()
}

/// A file of the pages and inks of `sheets`: `pixels` and `plates` page by page, a page's plates in
/// the order of its inks.
pub fn write(sheets: &wire::Sheets, pixels: &[[u32; 2]], plates: &[Vec<u8>]) -> Vec<u8> {
    let header = serde_json::json!({ "sheets": sheets, "pixels": pixels });
    let header = header.to_string();
    let mut file = LEAD.to_vec();
    file.extend((header.len() as u32).to_le_bytes());
    file.extend(header.as_bytes());
    file.extend(plates.iter().flatten());
    file
}
