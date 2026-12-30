//! The file information of a document: the engine's report
//! of `ifpdf_info`, which reads a refused catalog part as absent, the PDF/X claims by
//! `ifpdf_pdfx`'s recognition, and the model's refusal of the output intents, so a malformed part
//! empties only its own row.

use ifpdf_conform::{Claim, RuleSet};
use ifpdf_host::Cancel;
use ifpdf_info as info;
use ifpdf_model::AnnotationChoice;

use crate::{
    Document, DocumentInk, FormatInfo, Kind, Layers, ProfilesUnread, Screens, values::FileValues,
};

/// An engine refusal of one part: its code and text, kept as the engine gave them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub code: String,
    pub message: String,
}

impl Refused {
    pub(crate) fn model(error: &ifpdf_model::Error) -> Refused {
        Refused {
            code: error.code().to_string(),
            message: error.message.clone(),
        }
    }

    /// The gathering's refusal: the core's by [`Refused::model`] (the engine's `Display` of it
    /// starts with its code), any other by the engine's code and text.
    fn info(error: &info::Error) -> Refused {
        match error {
            info::Error::Pdf(error) => Refused::model(error),
            other => Refused {
                code: other.code().to_string(),
                message: other.to_string(),
            },
        }
    }
}

/// The PDF/X claims by the engine's recognition, by seniority (`ifpdf_pdfx::SET`,
/// `RuleSet::identify`).
#[derive(Clone, Debug, PartialEq)]
pub struct Claims {
    pub claims: Vec<Claim>,
    /// Codes of the recognition notes (`pdfx.id.unknown`, `pdfx.id.copy`, `pdfx.id.multiple`).
    pub notes: Vec<String>,
}

/// The file information of a document: each part its own result, so a malformed part empties
/// only its own row.
#[derive(Clone, Debug, PartialEq)]
pub struct FileInfo {
    /// [`Document::bytes`].
    pub bytes: u64,
    /// The model's version: the larger of the header's and the catalog's, "1.6".
    pub version: String,
    /// The model's header version.
    pub header: String,
    /// Recognized apart from the report.
    pub claims: Result<Claims, Refused>,
    pub report: Result<info::Report, Refused>,
    /// The model's refusal of the catalog's `/OutputIntents`, which the report reads as absent.
    ///
    pub intents_refused: Option<Refused>,
    /// Of each output intent of the report, why the profile embedded in it could not be read; empty
    /// where nothing is to be told.
    pub profiles_unread: ProfilesUnread,
    /// The same of each set of the report's `page_output_intents`.
    pub page_profiles_unread: Vec<ProfilesUnread>,
    /// The layers of the report ([`Layers::read`]), else its refusal or the refusal of
    /// `/OCProperties`.
    pub layers: Result<Layers, Refused>,
    /// The layers as each other configuration of `/OCProperties` `/Configs` has them, in its order,
    /// at most 1,000; none where `layers` is refused.
    pub configurations: Vec<Layers>,
    /// The others of `/Configs` left out of `configurations`.
    pub configurations_left: usize,
    /// The membership dictionaries (ISO 32000-2, 8.11.2.2) that are objects of their own and that a
    /// form of the report stands under, by `[number, generation]`, in order, each once.
    pub memberships: Vec<[u32; 2]>,
    /// The file's ink values, worked out when the report stands; default on a
    /// refusal. The report's raw trees, which only these read, are then dropped.
    pub values: FileValues,
    /// The screenings per page and per listed ink.
    pub screens: Screens,
    /// The inks the list goes by: the four process inks always, then the spot inks, each with
    /// whether the document has it and the pages that use it. On a refusal the
    /// four, on every page.
    pub document_inks: Vec<DocumentInk>,
    /// The format of a file that is not a PDF; its lists are then empty.
    pub format: Option<FormatInfo>,
    /// The name of the format of the file a PDF was made of ([`Document::made`]): `bytes` is that
    /// file's, all else the PDF's.
    pub made: Option<String>,
}

impl FileInfo {
    /// The output intents: the report's refusal, else the model's refusal of them, else the
    /// report's list.
    pub fn output_intents(&self) -> Result<&[info::IntentData], &Refused> {
        match (&self.report, &self.intents_refused) {
            (Err(refused), _) | (Ok(_), Some(refused)) => Err(refused),
            (Ok(report), None) => Ok(&report.data.output_intents),
        }
    }

    /// The inks: from the report, else its refusal.
    pub fn inks(&self) -> Result<&[info::InkData], &Refused> {
        self.report
            .as_ref()
            .map(|report| report.data.inks.as_slice())
    }

    /// The spot planes a render of `page` (from 1) holds: the spot inks whose
    /// plates hold the page, plus one common buffer when an `All` ink's plates hold it; `None`
    /// when the inks are refused. The census sets a plate by registration, drawn or not, and
    /// counts the buffer even where no place is free, so the count is the engine's or higher: a
    /// plates call's spot ceiling.
    pub fn spot_planes(&self, page: usize) -> Option<usize> {
        let inks = self.inks().ok()?;
        let on_page = |ink: &&info::InkData| {
            ink.plates.as_ref().is_some_and(|ranges| {
                ranges.iter().any(|[first, last]| {
                    let first = usize::try_from(*first).unwrap_or(usize::MAX);
                    let last = usize::try_from(*last).unwrap_or(usize::MAX);
                    first <= page && page <= last
                })
            })
        };
        let of_kind = |kind| {
            inks.iter()
                .filter(move |ink| ink.kind == kind)
                .filter(on_page)
        };
        let spots = of_kind(info::InkKind::Spot).count();
        let all = of_kind(info::InkKind::All).next().is_some();
        Some(spots + usize::from(all))
    }

    /// Whether the engine's filter of images may change `page` (from 1), drawn with the file's
    /// own layers (`own_layers`) or with any choice of them, the features then those of the page
    /// with every layer shown; `true` where it is not known: a refused report, a page the record
    /// does not hold or the census did not read, with every layer shown too.
    ///
    ///
    ///
    ///
    pub fn filters_images(&self, page: usize, own_layers: bool) -> bool {
        if self.format.is_some() {
            return false;
        }
        let Ok(report) = &self.report else {
            return true;
        };
        let holds = |numbers: &info::Pages| {
            numbers.iter().any(|[first, last]| {
                let first = usize::try_from(*first).unwrap_or(usize::MAX);
                let last = usize::try_from(*last).unwrap_or(usize::MAX);
                first <= page && page <= last
            })
        };
        let printed = || {
            (report.data.pages.iter())
                .find(|data| holds(&data.numbers))
                .and_then(|data| data.features.as_ref())
        };
        let features = if own_layers {
            printed()
        } else {
            features_shown(&report.data)
                .and_then(|mut all| all.find(|(pages, _)| holds(pages)))
                .and_then(|(_, features)| features)
        };
        let Some(features) = features else {
            return true;
        };
        let has = |name: &str| features.iter().any(|feature| feature == name);
        has("image_interpolate")
            || has("image_smask_interpolate")
            || ((has("tiling_colored") || has("tiling_uncolored"))
                && (has("image") || has("inline_image")))
    }

    /// The color spaces of drawing: from the report, else its refusal.
    pub fn color_spaces(&self) -> Result<&[info::ColorSpaceData], &Refused> {
        self.report
            .as_ref()
            .map(|report| report.data.color_spaces.as_slice())
    }

    /// The embedded profiles of the `ICCBased` spaces of visible drawing:
    /// from the report, else its refusal.
    pub fn profiles(&self) -> Result<&[info::ProfileUseData], &Refused> {
        self.report
            .as_ref()
            .map(|report| report.data.profiles.as_slice())
    }

    /// The fonts: from the report, else its refusal.
    pub fn fonts(&self) -> Result<&[info::FontData], &Refused> {
        self.report
            .as_ref()
            .map(|report| report.data.fonts.as_slice())
    }

    /// The file's layers: `Err` with the report's refusal or the engine's refusal of
    /// `/OCProperties` (`layer_config.refused`).
    pub fn layers(&self) -> Result<&Layers, &Refused> {
        self.layers.as_ref()
    }

    /// The layers as the configuration `n` has them, 0 the default's, then
    /// [`FileInfo::configurations`]; for one not listed the default's.
    pub fn configuration(&self, n: usize) -> Result<&Layers, &Refused> {
        let other = n.checked_sub(1).and_then(|n| self.configurations.get(n));
        other.map_or_else(|| self.layers(), Ok)
    }

    /// The layers as each kept configuration besides the default has them.
    pub fn configurations(&self) -> &[Layers] {
        &self.configurations
    }

    /// How many configurations are not kept.
    pub fn configurations_left(&self) -> usize {
        self.configurations_left
    }

    /// Whether the engine left out configurations at a limit of its own: how many, its note alone
    /// tells, by its beginning.
    pub fn configurations_cut(&self) -> bool {
        let mut notes = self.report.iter().flat_map(|report| &report.notes);
        notes.any(|note| note.code == "info.limit" && note.text.starts_with("/Configs:"))
    }

    /// The file's ink values.
    pub fn values(&self) -> &FileValues {
        &self.values
    }

    /// The screenings per page and per listed ink.
    pub fn screens(&self) -> &Screens {
        &self.screens
    }

    /// The engine's texts, without its error codes, wherever they stand in the text, of what it
    /// could not read or left unread at a limit: more than an empty list says. A repair is
    /// none, for the file was read, nor `info.value`, which harmless things have too, nor
    /// `info.messages`, which a long file gets for harmless notes alone; so an error past the
    /// engine's hundredth note is here only as the first of its code, while a page not read is in
    /// [`FileInfo::unread`] all the same. None on a refusal.
    pub fn gaps(&self) -> impl Iterator<Item = String> {
        (self.report.iter())
            .flat_map(|report| &report.notes)
            .filter(|note| note.code == "info.limit" || error_codes().contains(&&*note.code))
            .map(|note| without_codes(&note.text))
    }

    /// The engine's texts of all this information lacks, each once: of the parts it refused, in the
    /// order of the PDF/X claims, the output intents, the report and the layers, then
    /// [`FileInfo::gaps`]. A refusal a note tells in more words is that note's alone.
    pub fn lacks(&self) -> Vec<String> {
        let notes: Vec<String> = self.gaps().collect();
        let refused = [
            self.claims.as_ref().err(),
            self.output_intents().err(),
            self.report.as_ref().err(),
            self.layers().err(),
        ];
        let refused = (refused.into_iter().flatten())
            .map(|refused| without_codes(&refused.message))
            .filter(|text| !notes.iter().any(|note| note.contains(text)));
        let mut texts = Vec::new();
        for text in refused.chain(notes.iter().cloned()) {
            if !texts.contains(&text) {
                texts.push(text);
            }
        }
        texts
    }

    /// The pages the engine could not read (`data.unread`); empty on a refusal.
    pub fn unread(&self) -> &[[u32; 2]] {
        self.report
            .as_ref()
            .map_or(&[], |report| report.data.unread.as_slice())
    }
}

/// The engine's codes of what it could not read.
fn error_codes() -> [&'static str; 4] {
    use ifpdf_model::ErrorKind::{Encrypted, Limit, Malformed, Unsupported};
    [Malformed, Unsupported, Limit, Encrypted].map(ifpdf_model::ErrorKind::code)
}

/// An engine's text without those codes, wherever they stand in it.
fn without_codes(text: &str) -> String {
    (error_codes().iter()).fold(text.to_string(), |text, code| {
        text.replace(&format!("{code}: "), "")
    })
}

/// The features of each page with every layer shown, `None` where they are not known: the first
/// entry that holds a page is its own. A page that hides nothing has none among those the engine
/// gives with every layer shown, and its own list is the full one. `None` without that reading.
pub(crate) fn features_shown(
    data: &info::Data,
) -> Option<impl Iterator<Item = (&info::Pages, Option<&Vec<String>>)>> {
    let shown = data.features_shown.as_ref()?;
    let shown = shown
        .iter()
        .map(|entry| (&entry.pages, entry.features.as_ref()));
    let own = data
        .pages
        .iter()
        .map(|page| (&page.numbers, page.features.as_ref()));
    Some(shown.chain(own))
}

fn version(version: ifpdf_model::Version) -> String {
    format!("{}.{}", version.major, version.minor)
}

impl Document {
    /// The file information: every page through the engine's census (`ifpdf_info::info_request`
    /// with the raw trees, the screening per page, the inks under each layer and the Form XObjects
    /// painted, hidden ones too: `data.forms`). Run it on a worker, never on the interface thread. A set `cancel` ends it
    /// at the engine's next poll, with `report` refused by the engine's cancel code and `claims`
    /// by the same refusal. A file that is not a PDF is answered at once
    /// ([`Document::format_info`]). For tests and examples, which draw no plates: without their
    /// profile fewer inks are known to get nothing, and nothing told is wrong. The program asks
    /// [`Document::info_for`].
    pub fn info(&self, cancel: &Cancel) -> FileInfo {
        self.information(None, cancel)
    }

    /// [`Document::info`] of a document whose plates are drawn in the CMYK profile
    /// `output_profile`, by its bytes: with other bytes than those of the drawing an ink that is on
    /// its plate could be told as not in use.
    pub fn info_for(&self, output_profile: &[u8], cancel: &Cancel) -> FileInfo {
        self.information(Some(output_profile), cancel)
    }

    fn information(&self, output_profile: Option<&[u8]>, cancel: &Cancel) -> FileInfo {
        match &self.kind {
            Kind::Pdf(engine) => self.pdf_info(engine, output_profile, cancel),
            Kind::Format(file) => self.format_info(file.as_ref()),
        }
    }

    fn pdf_info(
        &self,
        engine: &ifpdf_model::Document,
        output_profile: Option<&[u8]>,
        cancel: &Cancel,
    ) -> FileInfo {
        // the raw trees and the screening per page; no `DotGain` sampling.
        let mut request = info::Request::default();
        // a comment is no part of the job.
        request.annotations = AnnotationChoice::WithoutMarkup;
        request.equivalent = Some(ifpdf_inks::equivalent);
        request.trees = true;
        request.screening = info::Screening::Pages;
        // the forms, for a die's packaging data; a die layer is often
        // off, and its form is listed only with `forms_hidden`.
        request.forms = true;
        request.forms_hidden = true;
        // the features with every layer shown, for `filters_images`; the second run of
        // `forms_hidden` gives them too.
        request.features_shown = true;
        // what is painted under each layer, page by page; of the same run.
        request.layer_inks = true;
        // the inks by the values of the paintings, for the plates View draws.
        // The engine promises `white` with black point compensation on, as View draws, as well as
        // off; the other color options must be the default.
        request.ink_values = info::InkValues::Colors;
        request.output_profile = output_profile;
        request.extent = Some(ifpdf_inks::extent);
        request.white = Some(ifpdf_inks::white);
        // The opening's own hash of the same bytes, so the engine does not take it again: of a made
        // PDF not the file's.
        request.file_sha256 = Some(self.hash);
        let mut report =
            info::info_request(engine, &request, cancel).map_err(|e| Refused::info(&e));
        let (values, screens) = match &mut report {
            Ok(report) if !cancel.is_cancelled() => {
                let listed = crate::inks(&report.data.inks);
                let xmp = report
                    .data
                    .trees
                    .as_ref()
                    .and_then(|trees| trees.xmp.as_deref());
                let values = crate::values::read(&report.data, &listed, crate::ink_list::read(xmp));
                let names: Vec<&str> = listed.iter().map(|ink| ink.name.as_str()).collect();
                let screens = crate::screens::read(report.data.screening.as_deref(), &names);
                report.data.trees = None;
                (values, screens)
            }
            _ => (FileValues::default(), Screens::default()),
        };
        // With the flag set the caller drops the result: the rest is not read.
        let (claims, intents_refused) = if cancel.is_cancelled() {
            let refused = match &report {
                Err(refused) => refused.clone(),
                Ok(_) => Refused::info(&info::Error::Cancelled),
            };
            (Err(refused), None)
        } else {
            let intents_refused = engine.output_intents().err().map(|e| Refused::model(&e));
            (claims(engine), intents_refused)
        };
        let (profiles_unread, page_profiles_unread) = match &report {
            Ok(report) if !cancel.is_cancelled() => {
                crate::intent_profile::unread(engine, &report.data, cancel)
            }
            _ => Default::default(),
        };
        let document_inks = match &report {
            Ok(report) => crate::inks::of_pdf(&report.data),
            Err(_) => crate::inks::not_read(),
        };
        let (layers, (configurations, configurations_left)) = match &mut report {
            Ok(report) => {
                let layers = Layers::read(&report.data, &report.notes);
                let others = layers.as_ref().map(|of| of.configurations(&report.data));
                let others = others.unwrap_or_default();
                // Only the layers and the document's inks read the raw lists.
                report.data.layer_inks = None;
                report.data.ink_values = None;
                report.data.alternate_configs = Vec::new();
                (layers, others)
            }
            Err(refused) => (Err(refused.clone()), Default::default()),
        };
        let memberships = report.as_ref().map(|report| memberships(&report.data));
        FileInfo {
            layers,
            configurations,
            configurations_left,
            memberships: memberships.unwrap_or_default(),
            values,
            screens,
            document_inks,
            bytes: self.bytes(),
            version: version(engine.version()),
            header: version(engine.header()),
            claims,
            report,
            intents_refused,
            profiles_unread,
            page_profiles_unread,
            format: None,
            made: self.made().map(|made| made.format.clone()),
        }
    }
}

/// [`FileInfo::memberships`].
fn memberships(data: &info::Data) -> Vec<[u32; 2]> {
    let forms = data.forms.iter().flatten();
    let entries = (forms.flat_map(|form| &form.placements)).flat_map(|placement| &placement.oc);
    let ids = entries.filter_map(|entry| entry.object.filter(|_| entry.membership));
    let ids: std::collections::BTreeSet<[u32; 2]> = ids.collect();
    ids.into_iter().collect()
}

/// The PDF/X claims by the engine's recognition.
fn claims(engine: &ifpdf_model::Document) -> Result<Claims, Refused> {
    ifpdf_pdfx::SET
        .identify(engine, &ifpdf_conform::Limits::default())
        .map(|identified| Claims {
            claims: identified.claims,
            notes: identified
                .notes
                .iter()
                .map(|note| note.code.to_string())
                .collect(),
        })
        .map_err(|error| Refused {
            code: error.code.to_string(),
            message: error.message,
        })
}

#[cfg(test)]
mod tests {
    use ifpdf_host::Cancel;

    use std::sync::Mutex;

    use crate::testing::{
        Embedded, commented_pdf, filtered_hidden_pdf, info_pdf, info_pdf_broken, intents_pdf,
    };
    use crate::{Carrier, ColorFacts, Document, Refused, WalkStop, info};

    /// of a file with comments, printed ones among them, and of the same file without
    /// them the inks, the color spaces, the fonts, the images and the facts of the walk for the
    /// warnings of colors are the same.
    #[test]
    fn no_list_of_a_file_counts_its_comments() {
        let [with, without] = [true, false].map(|comments| {
            let document = Document::open(commented_pdf(0, comments)).expect("the file opens");
            let info = document.info(&Cancel::new());
            let walk = document.color_walk(&info).expect("a report");
            let ended = Mutex::new(Vec::new());
            walk.walk(&[1, 2], 1, &WalkStop::default(), &|page, end| {
                ended.lock().expect("no panic").push((page, end));
            });
            let ended = ended.into_inner().expect("no panic");
            let facts = ColorFacts::of(ended.iter().map(|(page, end)| (*page, end)));
            let data = info.report.expect("a report").data;
            [
                format!("{:#?}", info.document_inks),
                format!("{:#?}", data.inks),
                format!("{:#?}", data.color_spaces),
                format!("{:#?}", data.fonts),
                format!("{:#?}", data.images),
                format!("{facts:#?}"),
            ]
        });
        let lists = [
            "inks listed",
            "inks",
            "color spaces",
            "fonts",
            "images",
            "colors",
        ];
        for ((list, with), without) in lists.iter().zip(&with).zip(&without) {
            assert_eq!(with, without, "{list}");
        }
    }

    /// The one profile of drawing of both test files: page 1's `ICCBased` fill.
    fn assert_object_profile(info: &crate::FileInfo) {
        let profiles = info.profiles().expect("the profiles");
        assert_eq!(profiles.len(), 1, "{profiles:#?}");
        let used = &profiles[0];
        assert_eq!(
            used.profile.description.as_deref(),
            Some("Test Object CMYK")
        );
        assert_eq!(used.profile.class.as_deref(), Some("prtr"));
        assert_eq!(used.profile.space.as_deref(), Some("CMYK"));
        assert_eq!(used.profile.version.as_deref(), Some("2.4.0"));
        assert_eq!(used.components, 4);
        assert_eq!(used.contexts, [info::Context::Page]);
        assert_eq!(used.pages, [[1, 1]]);
    }

    /// the engine's gathering through View's call, on the whole file and on the file whose
    /// output intent's `/S` is not a name, which the gs reading keeps.
    #[test]
    fn the_information_is_the_engines() {
        let bytes = info_pdf();
        let length = bytes.len() as u64;
        let mut document = Document::open(bytes).expect("info_pdf opens");
        // A digest that is not the file's: the report carries the document's, not one of its own.
        document.hash = [0xab; 32];
        let info = document.info(&Cancel::new());
        let report = info.report.as_ref().expect("the report stands");
        assert_eq!(report.data.file.sha256, "ab".repeat(32));
        assert_eq!(info.intents_refused, None);
        assert_object_profile(&info);
        assert!(
            report.notes.iter().all(|note| note.code != "info.value"),
            "{:?}",
            report.notes
        );
        let inks = info.inks().expect("the inks");
        let spot = inks
            .iter()
            .find(|ink| ink.name == "Spot Red")
            .expect("Spot Red");
        assert_eq!(spot.kind, crate::info::InkKind::Spot);
        assert_eq!(spot.painted.as_deref(), Some(&[[1, 1]][..]));
        assert_eq!(
            spot.definitions.first().and_then(|d| d.equivalent),
            Some([0.0, 1.0, 1.0, 0.0])
        );
        let unused = inks
            .iter()
            .find(|ink| ink.name == "Unused")
            .expect("Unused");
        assert!(unused.painted.as_ref().is_none_or(Vec::is_empty));
        let fonts = info.fonts().expect("the fonts");
        let helvetica = fonts
            .iter()
            .find(|font| font.name.as_deref() == Some("Helvetica"))
            .expect("Helvetica");
        assert!(!helvetica.embedded);
        let intents = info.output_intents().expect("the intents");
        assert_eq!(intents.len(), 1);
        let intent = &intents[0];
        assert_eq!(intent.condition_identifier.as_deref(), Some("FOGRA39"));
        let profile = intent.profile.as_ref().expect("the profile");
        assert_eq!(profile.description.as_deref(), Some("Test CMYK"));
        assert_eq!(profile.class.as_deref(), Some("prtr"));
        assert_eq!(profile.space.as_deref(), Some("CMYK"));
        let claims = &info.claims.as_ref().expect("the claims").claims;
        assert_eq!(claims.len(), 1);
        assert_eq!(claims[0].part.name, "PDF/X-3:2002");
        assert_eq!(claims[0].carrier, Carrier::Info);
        assert_eq!(info.bytes, length);

        let bytes = info_pdf_broken();
        let length = bytes.len() as u64;
        let broken = Document::open(bytes)
            .expect("info_pdf_broken opens")
            .info(&Cancel::new());
        // The gs reading View opens by keeps an intent whose `/S` is not a name, read as no `/S`
        // with its profile; no
        // malformed `/OutputIntents` that opens is refused under it.
        assert!(broken.report.is_ok(), "{:?}", broken.report);
        assert_eq!(broken.intents_refused, None);
        let kept = broken.output_intents().expect("the intent is kept");
        assert_eq!(kept.len(), 1, "{kept:#?}");
        assert_eq!(kept[0].condition_identifier.as_deref(), Some("FOGRA39"));
        // The model's refusal, where one comes, wins over the report's list.
        let refused = Refused {
            code: String::from("pdf.malformed"),
            message: String::from("constructed"),
        };
        let constructed = crate::FileInfo {
            intents_refused: Some(refused.clone()),
            ..broken.clone()
        };
        assert_eq!(constructed.output_intents(), Err(&refused));
        let inks = broken.inks().expect("the inks");
        assert!(inks.iter().any(|ink| ink.name == "Spot Red"));
        let fonts = broken.fonts().expect("the fonts");
        assert!(
            fonts
                .iter()
                .any(|font| font.name.as_deref() == Some("Helvetica"))
        );
        assert_object_profile(&broken);
        let claims = &broken.claims.as_ref().expect("the claims").claims;
        assert_eq!(claims.len(), 1);
        assert_eq!(claims[0].part.name, "PDF/X-3:2002");
        assert_eq!(broken.bytes, length);
        assert_eq!(broken.version, info.version);
        assert!(!broken.version.is_empty());
    }

    /// the notes that say something was not read, and no others.
    /// Defects: a mark on nearly every file or on every long one; none where something was not read;
    /// the engine's code in the text.
    #[test]
    fn only_what_was_not_read_is_a_gap() {
        let read =
            |pdf: Vec<u8>| (Document::open(pdf).expect("the file opens")).info(&Cancel::new());
        let gaps = |info: &crate::FileInfo| info.gaps().collect::<Vec<_>>();
        let unread = read(intents_pdf(&[("GTS_PDFX", Embedded::Undecodable)]));
        let said = gaps(&unread);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("profile"), "{said:?}");
        assert!(!said[0].contains("pdf."), "a code: {said:?}");
        assert_eq!(gaps(&read(info_pdf())), [""; 0]);
        assert_eq!(gaps(&read(info_pdf_broken())), [""; 0]);

        // A long file of harmless notes, and one the engine left unread at a limit.
        let note = |code: &'static str| info::Note {
            page: None,
            code: code.into(),
            text: format!("the text of {code}"),
        };
        let mut long = read(info_pdf());
        let notes = &mut long.report.as_mut().expect("the report stands").notes;
        *notes = vec![note("info.value"); 100];
        notes.push(note("info.messages"));
        assert_eq!(gaps(&long), [""; 0]);
        let notes = &mut long.report.as_mut().expect("the report stands").notes;
        notes.push(note("info.limit"));
        assert_eq!(gaps(&long), ["the text of info.limit"]);
    }

    /// a page's spot planes. Defects: the document's spots counted for a page; `All`'s
    /// buffer left out, which is too low and makes the call refuse; a process ink named by a
    /// Separation counted as a spot.
    #[test]
    fn a_pages_spot_planes() {
        let ink = |name: &str, kind, plates: &[[u32; 2]]| info::InkData {
            name: name.to_string(),
            kind,
            plates: Some(plates.to_vec()),
            painted: None,
            dropped: None,
            order: 0,
            definitions: Vec::new(),
            mixing: Vec::new(),
        };
        let mut file = Document::open(info_pdf())
            .expect("info_pdf opens")
            .info(&Cancel::new());
        file.report.as_mut().expect("the report stands").data.inks = vec![
            ink("A", info::InkKind::Spot, &[[1, 1]]),
            ink("B", info::InkKind::Spot, &[[1, 2]]),
            ink("All", info::InkKind::All, &[[2, 2]]),
            ink("Cyan", info::InkKind::Process, &[[1, 3]]),
        ];
        assert_eq!(
            [1, 2, 3].map(|page| file.spot_planes(page)),
            [Some(2), Some(2), Some(0)],
            "A and B; B and the common buffer; none"
        );
        file.report = Err(Refused {
            code: String::from("pdf.malformed"),
            message: String::from("constructed"),
        });
        assert_eq!(file.spot_planes(1), None, "refused inks");
    }

    /// whether the filter of images may change a page, by the names of the
    /// engine's census on an information built by hand. Defects: a page not read passing for
    /// one the filter leaves, a name of the third condition misspelled, the engine's second
    /// condition put back.
    #[test]
    fn a_page_the_filter_may_change() {
        let mut file = Document::open(info_pdf())
            .expect("info_pdf opens")
            .info(&Cancel::new());
        let report = file.report.as_mut().expect("the report stands");
        let model = report.data.pages.first().expect("a page").clone();
        let page = |numbers: &[[u32; 2]], features: Option<&[&str]>| info::PageData {
            numbers: numbers.to_vec(),
            features: features.map(|names| names.iter().map(|name| name.to_string()).collect()),
            ..model.clone()
        };
        report.data.pages = vec![
            page(&[[1, 1]], Some(&["image", "image_soft_mask"])),
            page(&[[2, 3]], Some(&["image", "image_interpolate"])),
            page(&[[4, 4]], Some(&["tiling_colored", "image"])),
            page(&[[5, 5]], Some(&["tiling_uncolored", "inline_image"])),
            page(&[[6, 6]], Some(&["tiling_colored"])),
            page(&[[7, 7]], None),
        ];
        report.data.features_shown = Some(vec![info::ShownFeatures {
            pages: vec![[6, 6]],
            features: None,
        }]);
        assert_eq!(
            [1, 2, 3, 4, 5, 6, 7, 8].map(|page| file.filters_images(page, true)),
            [false, true, true, true, true, false, true, true],
            "a soft mask; the key on both pages of a group; a pattern with an image, with an \
             inline image; a pattern alone; a page not read; a page the record does not hold"
        );
        assert_eq!(
            [1, 2, 6, 7, 8].map(|page| file.filters_images(page, false)),
            [false, true, true, true, true],
            "with any layers: pages that hide nothing by their own list; the run with every layer \
             shown failed; a page not read; a page the record does not hold"
        );
        file.report = Err(Refused {
            code: String::from("pdf.malformed"),
            message: String::from("constructed"),
        });
        assert!(file.filters_images(1, true), "a refused report");
    }

    /// The engine's own name of an `/SMask` with `/Interpolate true`, on a file: page 2 has the key
    /// there alone. Page 1, whose interpolated image is on a layer that is off, says that the
    /// report stands: what is not known reads as "may". Defect: a name other than the engine's.
    #[test]
    fn a_soft_mask_may_be_filtered() {
        let file = Document::open(filtered_hidden_pdf())
            .expect("filtered_hidden_pdf opens")
            .info(&Cancel::new());
        assert_eq!(
            [1, 2].map(|page| file.filters_images(page, true)),
            [false, true]
        );
    }

    /// a flag set before the call reaches the engine, which refuses the report with its
    /// cancel code.
    #[test]
    fn a_set_flag_stops_the_gathering() {
        let document = Document::open(info_pdf()).expect("info_pdf opens");
        let cancel = Cancel::new();
        cancel.cancel();
        let info = document.info(&cancel);
        let refused = info.report.expect_err("the report is refused");
        assert_eq!(refused.code, info::Error::Cancelled.code());
    }
}
