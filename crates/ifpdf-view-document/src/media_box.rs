//! A document whose pages show their whole media box, by the wish of the person.
//! The same open document with a word of its own: the
//! Drawing crate reads it and gives the engine the box. The file is not changed by it, nor is
//! [`Document::hash`].

use std::sync::OnceLock;

use crate::{Document, Kind};

/// Whether a page has a crop box that is not its media box, shared by the clones of a document.
pub(crate) type Cropped = OnceLock<bool>;

impl Document {
    /// This document with its pages shown by their whole media box, or with `on` false by the crop
    /// box. A clone: what of it depends on the box is told apart by `ifpdf_view_drawing::Drawn::media`.
    /// Where the two show the same, in a file that is not a PDF and in one no page of which is cropped
    /// ([`Document::cropped`], which `on` reads the pages for), it stays as it is.
    pub fn by_media(&self, on: bool) -> Document {
        Document {
            media: on && self.cropped(),
            ..self.clone()
        }
    }

    /// Whether the pages show their whole media box ([`Document::by_media`]).
    pub fn shows_media(&self) -> bool {
        self.media
    }

    /// Whether some page of the PDF has a crop box that is not its media box. Read once, at the first
    /// call, to the first such page, or to the last where none has: seconds in a document of millions
    /// of pages, so on the interface's thread [`Document::cropped_known`] is asked first.
    pub fn cropped(&self) -> bool {
        let Kind::Pdf(engine) = &self.kind else {
            return false;
        };
        *self.cropped.get_or_init(|| {
            (1..=engine.page_count()).any(|number| {
                // A page that is not read is not drawn either.
                let page = engine.page(number).and_then(Result::ok);
                page.is_some_and(|page| page.crop_box() != page.media_box())
            })
        })
    }

    /// [`Document::cropped`] where that is read already, or not to be read: never reads a page.
    pub fn cropped_known(&self) -> Option<bool> {
        match self.kind {
            Kind::Pdf(_) => self.cropped.get().copied(),
            _ => Some(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::Document;
    use crate::testing::{boxed_pages_pdf, cropped_twice_pdf};

    /// The wish holds where some page is cropped, however its object stands in the page tree, and it
    /// changes nothing the document tells of the file; a document with no such page stays as it is.
    #[test]
    fn a_document_shows_its_media_boxes_where_a_page_is_cropped() {
        let pages = |boxes: &[&str]| {
            let page = |boxes: &&str| (boxes.to_string(), "<< >>".to_string(), Vec::new());
            boxed_pages_pdf(&boxes.iter().map(page).collect::<Vec<_>>())
        };
        let plain = "/MediaBox [0 0 200 200]";
        let same = "/MediaBox [0 0 200 200] /CropBox [0 0 200 200]";
        let cut = "/MediaBox [0 0 200 200] /CropBox [10 10 100 100]";
        for (pdf, shows) in [
            (pages(&[plain, same]), false),
            (pages(&[plain, cut]), true),
            (cropped_twice_pdf(), true),
        ] {
            let document = Document::open(pdf).expect("opens");
            assert!(!document.shows_media());
            let media = document.by_media(true);
            assert_eq!(media.shows_media(), shows);
            assert_eq!(media.hash(), document.hash());
            assert!(!media.by_media(false).shows_media());
        }
    }
}
