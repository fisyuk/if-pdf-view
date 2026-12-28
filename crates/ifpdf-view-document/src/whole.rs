//! The drawing copy of a document whose pages show their whole media box:
//! the same bytes opened a second time in memory, with the crop
//! boxes of the pages taken out. The file is never changed, and the copy never saved.

use std::collections::BTreeMap;
use std::sync::Arc;

use ifpdf_model::BoxKind;

use crate::{Document, Kind, limits, sha256};

/// What an open document keeps to be opened again: its bytes, by a handle, and its guard.
#[derive(Clone)]
pub(crate) struct Again {
    pub(crate) bytes: ifpdf_model::Bytes,
    pub(crate) guard: crate::Guard,
}

impl Document {
    /// The document whose pages show their whole media box, for drawing alone: a page without a crop
    /// box has its media box in its place (ISO 32000-2:2020, 14.11.2). None for a file that is not a
    /// PDF, and where no page that can be edited has a crop box smaller than its media box. A page
    /// the engine will not edit, one written straight into the page tree or standing in it twice,
    /// keeps its crop box, and the program log says how many there are. Of a copy, a copy anew.
    ///
    /// It has a [`Document::hash`] of its own, for its tiles, and tells of the file what the document
    /// it is made of does ([`Document::file`]).
    pub fn whole(&self) -> Result<Option<Document>, ifpdf_model::Error> {
        // A given profile is laid on the copy after it is made ([`Document::under`]).
        let file = &self.file().under(None);
        let (Kind::Pdf(engine), Some(again)) = (&file.kind, &file.again) else {
            return Ok(None);
        };
        let (pages, left) = cropped(engine);
        if left > 0 {
            tracing::info!(
                pages = left,
                "pages that cannot be edited keep their crop box"
            );
        }
        if pages.is_empty() {
            return Ok(None);
        }
        let mut copy = ifpdf_model::Document::open_gs_reading(
            again.bytes.clone(),
            &limits(again.bytes.len(), again.guard),
            ifpdf_model::Repair::off(),
        )?;
        copy.edits_for_drawing();
        let edits: Vec<_> = (pages.into_iter())
            .map(|page| (page, BoxKind::Crop, None))
            .collect();
        if let Err(error) = copy.set_boxes(&edits) {
            tracing::warn!(%error, "the media boxes cannot be shown: the crop boxes stay");
            return Ok(None);
        }
        Ok(Some(Document {
            kind: Kind::Pdf(Arc::new(copy)),
            hash: whole_hash(file.hash),
            original: Some(Arc::new(file.clone())),
            ..file.clone()
        }))
    }

    /// The document as the file gives it: of a drawing copy ([`Document::whole`]) the one it was made
    /// of, else the document itself. What tells of the file is read from it.
    pub fn file(&self) -> &Document {
        self.original.as_deref().unwrap_or(self)
    }

    /// Whether the document is a drawing copy ([`Document::whole`]).
    pub fn is_whole(&self) -> bool {
        self.original.is_some()
    }

    /// The [`Document::hash`] of the document and that of its drawing copy ([`Document::whole`]),
    /// asked of either of the two, whether or not there is a copy.
    pub fn hashes(&self) -> [[u8; 32]; 2] {
        let hash = self.file().hash;
        [hash, whole_hash(hash)]
    }
}

fn whole_hash(hash: [u8; 32]) -> [u8; 32] {
    sha256(&[hash.as_slice(), b"media"].concat())
}

/// The numbers of the pages whose crop box is not their media box, of those the engine edits
/// (`Document::set_boxes` refuses the whole call for another), and how many others there are.
fn cropped(engine: &ifpdf_model::Document) -> (Vec<usize>, usize) {
    let mut times: BTreeMap<_, usize> = BTreeMap::new();
    let mut found = Vec::new();
    for number in 1..=engine.page_count() {
        // A page that is not read is not drawn either.
        let Some(Ok(page)) = engine.page(number) else {
            continue;
        };
        let id = page.id();
        if let Some(id) = id {
            *times.entry(id).or_default() += 1;
        }
        if page.crop_box() != page.media_box() {
            found.push((number, id));
        }
    }
    let all = found.len();
    let pages: Vec<usize> = (found.into_iter())
        .filter(|(_, id)| id.is_some_and(|id| times.get(&id) == Some(&1)))
        .map(|(number, _)| number)
        .collect();
    let left = all - pages.len();
    (pages, left)
}

#[cfg(test)]
mod tests {
    use crate::Document;
    use crate::testing::cropped_twice_pdf;

    /// Object bodies as one file; the pages stand in one `/Pages` with `inherited` entries.
    fn pdf(inherited: &str, pages: &[&str]) -> Vec<u8> {
        let kids: Vec<String> = (0..pages.len()).map(|i| format!("{} 0 R", 3 + i)).collect();
        let mut objects = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            format!(
                "<< /Type /Pages /Kids [{}] /Count {} {inherited} >>",
                kids.join(" "),
                pages.len()
            )
            .into_bytes(),
        ];
        objects.extend(pages.iter().map(|page| {
            format!("<< /Type /Page /Parent 2 0 R /Resources << >> {page} >>").into_bytes()
        }));
        crate::testing::assemble(&objects, "")
    }

    fn boxes(document: &Document) -> Vec<[[f64; 4]; 2]> {
        let engine = document.engine().expect("a PDF");
        (1..=engine.page_count())
            .map(|number| {
                let page = engine.page(number).expect("in the tree").expect("reads");
                [page.crop_box(), page.media_box()].map(|r| [r.left, r.bottom, r.right, r.top])
            })
            .collect()
    }

    /// the crop box of a page's own and one inherited go, a page without one stays, and what is
    /// told of the file is the file's.
    #[test]
    fn the_copy_shows_the_media_box_of_every_page() {
        let bytes = pdf(
            "/CropBox [20 20 180 180]",
            &[
                "/MediaBox [0 0 200 200] /CropBox [10 10 100 100]",
                "/MediaBox [0 0 200 200]",
                "/MediaBox [0 0 200 200] /CropBox [0 0 200 200]",
            ],
        );
        let document = Document::open(bytes).expect("opens");
        let before = boxes(&document);
        assert!(before[0][0] != before[0][1] && before[1][0] != before[1][1]);
        let whole = document.whole().expect("opens again").expect("a copy");
        for [crop, media] in boxes(&whole) {
            assert_eq!(crop, media);
        }
        assert_ne!(whole.hash(), document.hash());
        assert_eq!(whole.file_hash(), document.file_hash());
        assert_eq!(boxes(whole.file()), before);
        assert_eq!(document.hashes(), [document.hash(), whole.hash()]);
        assert_eq!(whole.hashes(), document.hashes());
    }

    /// no copy where there is nothing to show, nor where the engine edits no such page; one such
    /// page does not keep the others from theirs.
    #[test]
    fn no_copy_without_a_page_to_edit() {
        let plain = pdf("", &["/MediaBox [0 0 200 200]"]);
        let twice = cropped_twice_pdf(false);
        for bytes in [plain, twice] {
            let document = Document::open(bytes).expect("opens");
            assert!(document.whole().expect("no refusal").is_none());
        }
        let document = Document::open(cropped_twice_pdf(true)).expect("opens");
        let whole = document.whole().expect("opens again").expect("a copy");
        let cut: Vec<bool> = (boxes(&whole).iter()).map(|[c, m]| c != m).collect();
        assert_eq!(cut, [true, true, false]);
    }
}
