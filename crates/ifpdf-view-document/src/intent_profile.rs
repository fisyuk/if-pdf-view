//! The CMYK profile the document's output intents name its printing condition by:
//! which of the
//! catalog's intents it is, its bytes, or why there is none to use. Whether the profile is fit for
//! color is told by the Drawing crate, which builds the links from it.

use std::fmt;
use std::sync::Arc;

use ifpdf_model::ObjId;
use ifpdf_model::filter::Work;

use crate::{Document, info};

/// The most bytes of a profile, the engine's own bound (`ifpdf_icc::Limits`, and the budget
/// `ifpdf_info` decodes a profile by).
const PROFILE_BYTES: usize = 64 << 20;

/// The subtype a PDF/X file names its printing condition by (ISO 15930-7, 6.4.2.1).
pub(crate) const PDFX: &str = "GTS_PDFX";

/// A CMYK profile embedded in an output intent, by its header alone.
#[derive(Clone, PartialEq, Eq)]
pub struct IntentProfile {
    pub bytes: Arc<[u8]>,
    /// The SHA-256 of `bytes`.
    pub sha256: [u8; 32],
    /// The profile's own description; none for a profile without a readable one.
    pub description: Option<String>,
    /// The object of its stream.
    pub(crate) stream: ObjId,
}

/// The bytes are told by their number.
impl fmt::Debug for IntentProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IntentProfile")
            .field("bytes", &self.bytes.len())
            .field("description", &self.description)
            .finish_non_exhaustive()
    }
}

/// Why no profile of the file's output intents is used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotUsed {
    /// The file has no output intent, or its `/OutputIntents` is refused
    /// ([`crate::FileInfo::intents_refused`] tells of that).
    NoIntent,
    /// The intent names a printing condition and embeds no profile.
    NoProfile,
    /// The intent's profile lies outside the file (`/DestOutputProfileRef`).
    External,
    /// The profile is of another color space than CMYK: the space's ICC signature.
    Space(String),
    /// The profile is larger than the engine takes.
    TooLarge,
    /// The profile does not decode, is no whole profile, or gives no link.
    Damaged,
}

/// The reading of a document's output intents, shared by its clones.
pub(crate) type Read = std::sync::OnceLock<Result<Arc<IntentProfile>, NotUsed>>;

impl Document {
    /// The profile of the first `GTS_PDFX` output intent of the catalog whose embedded profile is
    /// CMYK by its header; without one, of the first such intent of any subtype. With no CMYK
    /// profile the reason is that of the first intent in the same order. Read once, at the first
    /// call; none for a file that is not a PDF.
    pub fn intent_profile(&self) -> Option<Result<&Arc<IntentProfile>, &NotUsed>> {
        let engine = self.engine()?;
        Some(self.intent.get_or_init(|| read(engine)).as_ref())
    }

    /// The bytes of the profile whose stream is the object `object`, `"N G"` as the file
    /// information names it (`ifpdf_info::ProfileUseData::object`); none where they do not decode.
    /// Read at each call, off the interface's thread.
    pub fn embedded_profile(&self, object: &str) -> Option<Vec<u8>> {
        let (number, generation) = object.split_once(' ')?;
        let id = ObjId::new(number.parse().ok()?, generation.parse().ok()?);
        decoded(self.engine()?, id, PROFILE_BYTES).ok()
    }
}

fn read(engine: &ifpdf_model::Document) -> Result<Arc<IntentProfile>, NotUsed> {
    // Both read the same list in the same order: the one tells the spaces, the other the streams.
    let (Ok((data, _)), Ok(intents)) = (info::output_intents(engine), engine.output_intents())
    else {
        return Err(NotUsed::NoIntent);
    };
    let (pdfx, others): (Vec<_>, Vec<_>) = (data.iter().zip(&intents.value))
        .partition(|(data, _)| data.subtype.as_deref() == Some(PDFX));
    let ordered = [pdfx, others].concat();
    let chosen = ordered.iter().find_map(|(data, intent)| {
        let profile = data.profile.as_ref()?;
        let cmyk = profile.space.as_deref() == Some("CMYK");
        cmyk.then_some((profile, intent.profile?))
    });
    let Some((profile, id)) = chosen else {
        let first = ordered.first().ok_or(NotUsed::NoIntent)?;
        return Err(refused(engine, *first));
    };
    let bytes = decoded(engine, id, PROFILE_BYTES)?;
    // ICC.1:2022, 7.2.2: the field is the exact size of the profile. With another one the tables of
    // a cut profile, or of a whole one, are read wrong and no link tells of it.
    let size = (bytes.first_chunk::<4>()).map(|size| u32::from_be_bytes(*size));
    if size.map(u64::from) != u64::try_from(bytes.len()).ok() {
        return Err(NotUsed::Damaged);
    }
    Ok(Arc::new(IntentProfile {
        sha256: crate::sha256(&bytes),
        bytes: Arc::from(bytes),
        description: profile.description.clone(),
        stream: id,
    }))
}

/// Why the intent has no CMYK profile.
fn refused(
    engine: &ifpdf_model::Document,
    (data, intent): (&info::IntentData, &ifpdf_model::OutputIntent),
) -> NotUsed {
    match (&data.profile, intent.profile) {
        // Shorter than a header, it has no space.
        (Some(profile), _) => (profile.space.clone()).map_or(NotUsed::Damaged, NotUsed::Space),
        // The report has no profile for a failed decoding of any kind: the stream tells which.
        (None, Some(id)) => (decoded(engine, id, PROFILE_BYTES).err()).unwrap_or(NotUsed::Damaged),
        (None, None) if data.profile_ref => NotUsed::External,
        (None, None) => NotUsed::NoProfile,
    }
}

/// The bytes of the profile's stream, `most` at most.
pub(crate) fn decoded(
    engine: &ifpdf_model::Document,
    id: ObjId,
    most: usize,
) -> Result<Vec<u8>, NotUsed> {
    let value = engine.value(id).ok().flatten().ok_or(NotUsed::Damaged)?;
    let stream = value.stream().ok_or(NotUsed::Damaged)?;
    let mut bytes = Vec::new();
    let mut work = Work::new(PROFILE_BYTES);
    match engine.decode(stream, most, &mut work, |block| {
        bytes.extend_from_slice(block);
    }) {
        Ok(_) => Ok(bytes),
        Err(error) if error.kind == ifpdf_model::ErrorKind::Limit => Err(NotUsed::TooLarge),
        Err(_) => Err(NotUsed::Damaged),
    }
}

#[cfg(test)]
mod tests {
    use super::NotUsed;
    use crate::Document;
    use crate::testing::{Embedded, intents_pdf, profile_of};

    /// which intent's profile is taken, and the reason where
    /// none is.
    #[test]
    fn the_profile_of_the_printing_condition_or_the_reason() {
        let cmyk = |name: &str| profile_of(name, b"CMYK");
        let whole = |profile: Vec<u8>| Embedded::Profile(profile);
        let half = {
            let whole = cmyk("Half");
            whole[..whole.len() / 2 + 32].to_vec()
        };
        assert!(half.len() > 128, "its header is whole");
        let small_field = {
            let mut whole = cmyk("Small field");
            let size = (whole.len() as u32 / 2).to_be_bytes();
            whole[..4].copy_from_slice(&size);
            whole
        };
        type Case = (
            &'static str,
            Vec<(&'static str, Embedded)>,
            Result<&'static str, NotUsed>,
        );
        let cases: Vec<Case> = vec![
            ("no intent", vec![], Err(NotUsed::NoIntent)),
            (
                "no profile",
                vec![("GTS_PDFX", Embedded::None)],
                Err(NotUsed::NoProfile),
            ),
            (
                "outside the file",
                vec![("GTS_PDFX", Embedded::External)],
                Err(NotUsed::External),
            ),
            (
                "RGB",
                vec![("GTS_PDFA1", whole(profile_of("Screen", b"RGB ")))],
                Err(NotUsed::Space("RGB".into())),
            ),
            (
                "CMYK after RGB",
                vec![
                    ("GTS_PDFA1", whole(profile_of("Screen", b"RGB "))),
                    ("GTS_PDFA1", whole(cmyk("Paper"))),
                ],
                Ok("Paper"),
            ),
            (
                "the PDF/X intent stands second",
                vec![
                    ("GTS_PDFA1", whole(cmyk("Archive"))),
                    ("GTS_PDFX", whole(cmyk("Press"))),
                ],
                Ok("Press"),
            ),
            (
                "a stream that does not decode",
                vec![("GTS_PDFX", Embedded::Undecodable)],
                Err(NotUsed::Damaged),
            ),
            (
                "cut to half",
                vec![("GTS_PDFX", whole(half))],
                Err(NotUsed::Damaged),
            ),
            (
                "the size field halved",
                vec![("GTS_PDFX", whole(small_field))],
                Err(NotUsed::Damaged),
            ),
        ];
        for (name, intents, wanted) in cases {
            let document = Document::open(intents_pdf(&intents)).expect(name);
            let got = document.intent_profile().expect("a PDF");
            let got = got.map(|own| own.description.as_deref().unwrap_or_default());
            assert_eq!(got, wanted.as_ref().copied(), "{name}");
        }
    }
}
