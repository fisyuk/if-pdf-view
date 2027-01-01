//! The CMYK profile the document's output intents name its printing condition by:
//! which of the
//! catalog's intents it is, its bytes, or why there is none to use. Whether the profile is fit for
//! color is told by the Drawing crate, which builds the links from it.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use ifpdf_host::Cancel;
use ifpdf_model::filter::Work;
use ifpdf_model::{ObjId, Object};

use crate::{Document, Refused, info};

/// The most bytes of a profile, the engine's own bound (`ifpdf_icc::Limits`, and the budget
/// `ifpdf_info` decodes a profile by).
pub(crate) const PROFILE_BYTES: usize = 64 << 20;

/// The subtype a PDF/X file names its printing condition by (ISO 15930-7, 6.4.2.1).
pub(crate) const PDFX: &str = "GTS_PDFX";

/// A CMYK profile embedded in an output intent, or one given in its place
/// ([`crate::GivenProfile`]), by its header alone.
#[derive(Clone, PartialEq, Eq)]
pub struct IntentProfile {
    pub bytes: Arc<[u8]>,
    /// The SHA-256 of `bytes`.
    pub sha256: [u8; 32],
    /// The profile's own description; none for a profile without a readable one.
    pub description: Option<String>,
    /// The object of its stream; none for a given one.
    pub(crate) stream: Option<ObjId>,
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
    /// The profile is CMYK and of another class than an output device's, `prtr`: the class's ICC
    /// signature.
    Class(String),
    /// The profile is larger than the engine takes.
    TooLarge,
    /// The file has more profiles than the engine reads of one, and this one is past them: the
    /// intent's own entry says so ([`MANY_PROFILES`]).
    TooMany,
    /// The profile does not decode, is no whole profile, or gives no link.
    Damaged,
}

/// The reading of a document's output intents, shared by its clones.
pub(crate) type Read = std::sync::OnceLock<Result<Arc<IntentProfile>, NotUsed>>;

impl Document {
    /// The profile of the printing condition among the output intents of the catalog
    /// ([`choose_profile`]), or why there is none; a list that is refused is one without an intent.
    /// Read once, at the first call; none for a file that is not a PDF.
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

/// The printing profile among output intents ([`choose_profile`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChosenProfile {
    /// The index of its intent in `intents`, not `OutputIntent::place`, which may have gaps; the
    /// stream's object is that intent's `profile`.
    pub at: usize,
    pub profile: Arc<IntentProfile>,
}

/// The profile that gives the printing condition among `intents`, the list of the catalog
/// (`ifpdf_model::Document::output_intents`) or of a page (`page_output_intents`) of `engine`: the
/// first embedded CMYK profile of an output device (the class `prtr`) by its header, first of the
/// `GTS_PDFX` intents and then of the others, each in the order of the list. Of the list's distinct
/// profiles those past the 16th are never chosen. With none the reason is that of the first intent
/// in the same order, [`NotUsed::NoIntent`] for an empty list; a list that cannot be read is the
/// caller's to tell apart. A chosen profile whose size field is wrong is [`NotUsed::Damaged`], with
/// no look at the next intent.
///
/// ISO 15930-7, 6.4.2.1, asks for the class `prtr`, and tells a reader of PDF/X-4 to ignore the
/// intents of other subtypes. This does not settle what to take past a `GTS_PDFX` profile of another
/// class, for a file with one does not conform: here the others are looked at.
///
/// A profile chosen may still give no links for the color: View then draws by its built-in one, as
/// `ifpdf_view_drawing::prepare` tells.
///
/// View's own picture goes by the catalog's list on every page, one with a list of its own too.
pub fn choose_profile(
    engine: &ifpdf_model::Document,
    intents: &[ifpdf_model::OutputIntent],
) -> Result<ChosenProfile, NotUsed> {
    let is_pdfx = |intent: &ifpdf_model::OutputIntent| {
        (intent.subtype.as_ref()).is_some_and(|name| name.as_bytes() == PDFX.as_bytes())
    };
    let (pdfx, others): (Vec<_>, Vec<_>) =
        (intents.iter().enumerate()).partition(|(_, intent)| is_pdfx(intent));
    let ordered = [pdfx, others].concat();
    // The bound is taken in the list's own order, as the engine's report takes it.
    let mut read: Vec<ObjId> = Vec::new();
    for id in intents.iter().filter_map(|intent| intent.profile) {
        if read.len() == REASONS {
            break;
        }
        if !read.contains(&id) {
            read.push(id);
        }
    }
    let mut unfit: HashMap<ObjId, NotUsed> = HashMap::new();
    for (at, intent) in &ordered {
        let Some(id) = intent.profile.filter(|id| read.contains(id)) else {
            continue;
        };
        if unfit.contains_key(&id) {
            continue;
        }
        match printing(engine, id) {
            Ok((bytes, description)) => {
                let profile = whole(bytes, description, id)?;
                return Ok(ChosenProfile { at: *at, profile });
            }
            Err(reason) => {
                unfit.insert(id, reason);
            }
        }
    }
    let (_, first) = ordered.first().ok_or(NotUsed::NoIntent)?;
    Err(match first.profile {
        // One past the bound is read for its reason alone, as its entry in the file information is
        // ([`unread`]).
        Some(id) => (unfit.remove(&id))
            .or_else(|| decoded(engine, id, PROFILE_BYTES).err())
            .unwrap_or(NotUsed::TooMany),
        None if refers_outside(first) => NotUsed::External,
        None => NotUsed::NoProfile,
    })
}

/// The bytes and the description of the profile's stream, a CMYK profile of an output device by its
/// header, or why it is none: the space is judged before the class, as a given profile's.
fn printing(
    engine: &ifpdf_model::Document,
    id: ObjId,
) -> Result<(Vec<u8>, Option<String>), NotUsed> {
    let bytes = decoded(engine, id, PROFILE_BYTES)?;
    let header = info::icc_header(&bytes);
    // Shorter than a header, it has neither.
    let (Some(space), Some(class)) = (header.space, header.class) else {
        return Err(NotUsed::Damaged);
    };
    if space != "CMYK" {
        return Err(NotUsed::Space(space));
    }
    if class != "prtr" {
        return Err(NotUsed::Class(class));
    }
    Ok((bytes, header.description))
}

/// The chosen profile, if its size is the one it tells. ICC.1:2022, 7.2.2: the field is the exact
/// size of the profile. With another one the tables of a cut profile, or of a whole one, are read
/// wrong and no link tells of it.
fn whole(
    bytes: Vec<u8>,
    description: Option<String>,
    id: ObjId,
) -> Result<Arc<IntentProfile>, NotUsed> {
    let size = (bytes.first_chunk::<4>()).map(|size| u32::from_be_bytes(*size));
    if size.map(u64::from) != u64::try_from(bytes.len()).ok() {
        return Err(NotUsed::Damaged);
    }
    Ok(Arc::new(IntentProfile {
        sha256: crate::sha256(&bytes),
        bytes: Arc::from(bytes),
        description,
        stream: Some(id),
    }))
}

/// Whether the intent refers to a profile outside the file; null is no key (ISO 32000-1:2008, 7.3.7).
fn refers_outside(intent: &ifpdf_model::OutputIntent) -> bool {
    (intent.value.key(b"DestOutputProfileRef"))
        .is_some_and(|value| !matches!(value.object(), Some(Object::Null)))
}

fn read(engine: &ifpdf_model::Document) -> Result<Arc<IntentProfile>, NotUsed> {
    let intents = engine.output_intents().map_err(|_| NotUsed::NoIntent)?;
    choose_profile(engine, &intents.value).map(|chosen| chosen.profile)
}

/// The most distinct profiles of a list of output intents that are read, as many as the engine reads
/// of one (`ifpdf_info`, `PROFILES`): [`choose_profile`] takes none past them, and as many unread ones
/// of a file are asked for their reason.
const REASONS: usize = 16;

/// The most pages of a set of page intents that are looked at for a profile the report does not tell.
const SET_PAGES: usize = 64;

/// The code of a profile the engine's report left unread since it had read its most.
pub const MANY_PROFILES: &str = "profiles.many";

/// Of each output intent, in the order of its list, why the profile embedded in it has no facts in the
/// report; none where it has them, or embeds no profile.
pub type ProfilesUnread = Vec<Option<Refused>>;

/// The lists of [`ProfilesUnread`]: of the document's output intents, and of each set of
/// `page_output_intents`.
pub(crate) fn unread(
    engine: &ifpdf_model::Document,
    report: &info::Data,
    cancel: &Cancel,
) -> (ProfilesUnread, Vec<ProfilesUnread>) {
    let mut reasons: HashMap<ObjId, Refused> = HashMap::new();
    let mut reason = |id: ObjId| {
        if let Some(known) = reasons.get(&id) {
            return known.clone();
        }
        let many = || Refused {
            code: MANY_PROFILES.to_string(),
            message: "too many profiles".to_string(),
        };
        if reasons.len() >= REASONS || cancel.is_cancelled() {
            return many();
        }
        // One without a refusal was left out by the engine's bound alone.
        let reason = refusal(engine, id).unwrap_or_else(many);
        reasons.insert(id, reason.clone());
        reason
    };
    // Tells the reason of each profile without facts that has none told yet.
    let mut tell = |told: &mut ProfilesUnread,
                    listed: &[info::IntentData],
                    intents: &[ifpdf_model::OutputIntent]| {
        for ((told, data), intent) in told.iter_mut().zip(listed).zip(intents) {
            if told.is_none() && data.profile.is_none() {
                *told = intent.profile.map(&mut reason);
            }
        }
    };
    let lacks = |listed: &[info::IntentData]| listed.iter().any(|data| data.profile.is_none());
    let document = match engine.output_intents() {
        Ok(intents) if lacks(&report.output_intents) => {
            let mut told = vec![None; report.output_intents.len()];
            tell(&mut told, &report.output_intents, &intents.value);
            told
        }
        _ => Vec::new(),
    };
    let pages = (report.page_output_intents.iter())
        .map(|own| {
            let listed = &own.output_intents;
            if !lacks(listed) {
                return Vec::new();
            }
            let mut told = vec![None; listed.len()];
            // The pages of a set are alike in all the report tells, and it may tell nothing of an
            // unread profile: at each place the first page that embeds one speaks for the set.
            let pages = own.pages.iter().flat_map(|[first, last]| *first..=*last);
            for page in pages.take(SET_PAGES).take_while(|_| !cancel.is_cancelled()) {
                let page = usize::try_from(page)
                    .ok()
                    .and_then(|page| engine.page(page));
                let intents = page.and_then(|page| engine.page_output_intents(&page.ok()?).ok());
                if let Some(intents) = intents {
                    tell(&mut told, listed, &intents.value);
                }
                let mut both = told.iter().zip(listed);
                if both.all(|(told, data)| told.is_some() || data.profile.is_some()) {
                    break;
                }
            }
            told
        })
        .collect();
    (document, pages)
}

/// Why the engine's report has no facts of the profile's stream: its refusal, or that the stream is
/// an image, which the report does not read; none of one that decodes into bytes.
fn refusal(engine: &ifpdf_model::Document, id: ObjId) -> Option<Refused> {
    let damaged = |message: &str| Refused {
        code: "pdf.malformed".to_string(),
        message: message.to_string(),
    };
    let value = match engine.value(id) {
        Ok(Some(value)) => value,
        Ok(None) => return Some(damaged("the profile's object is missing")),
        Err(error) => return Some(Refused::model(&error)),
    };
    let Some(stream) = value.stream() else {
        return Some(damaged("the profile is not a stream"));
    };
    let mut work = Work::new(PROFILE_BYTES);
    match engine.decode(stream, PROFILE_BYTES, &mut work, |_| {}) {
        Ok(read) if read.image.is_some() => Some(damaged("the profile is an image")),
        Ok(_) => None,
        Err(error) => Some(Refused::model(&error)),
    }
}

/// The bytes of the profile's stream, `most` at most; an image is no profile.
fn decoded(engine: &ifpdf_model::Document, id: ObjId, most: usize) -> Result<Vec<u8>, NotUsed> {
    let value = engine.value(id).ok().flatten().ok_or(NotUsed::Damaged)?;
    let stream = value.stream().ok_or(NotUsed::Damaged)?;
    let mut bytes = Vec::new();
    let mut work = Work::new(PROFILE_BYTES);
    match engine.decode(stream, most, &mut work, |block| {
        bytes.extend_from_slice(block);
    }) {
        Ok(read) if read.image.is_some() => Err(NotUsed::Damaged),
        Ok(_) => Ok(bytes),
        Err(error) if error.kind == ifpdf_model::ErrorKind::Limit => Err(NotUsed::TooLarge),
        Err(_) => Err(NotUsed::Damaged),
    }
}

#[cfg(test)]
mod tests {
    use ifpdf_host::Cancel;

    use super::{MANY_PROFILES, NotUsed, choose_profile};
    use crate::Document;
    use crate::testing::{Embedded, intents_pdf, objects_pages_pdf, profile_of, stream};

    /// the reason of a profile that is there and has no facts in the report, the
    /// damaged one's, that of an image and that of the one past the engine's bound; none where no
    /// profile is embedded.
    #[test]
    fn why_an_embedded_profile_is_not_read() {
        let names: Vec<String> = (1..super::REASONS).map(|n| format!("Paper {n}")).collect();
        let good = names
            .iter()
            .map(|name| Embedded::Profile(profile_of(name, b"CMYK")));
        let first = [
            Embedded::Undecodable,
            Embedded::Image,
            Embedded::None,
            Embedded::External,
        ];
        let intents: Vec<_> = (first.into_iter().chain(good))
            .map(|embedded| ("GTS_PDFX", embedded))
            .collect();
        let document = Document::open(intents_pdf(&intents)).expect("opens");
        let info = document.info(&Cancel::new());
        let codes: Vec<Option<&str>> = (info.profiles_unread.iter())
            .map(|unread| unread.as_ref().map(|refused| refused.code.as_str()))
            .collect();
        let mut expected = vec![None; intents.len()];
        expected[..2].fill(Some("pdf.malformed"));
        expected[intents.len() - 1] = Some(MANY_PROFILES);
        assert_eq!(codes, expected);
    }

    /// of pages alike in the report, one without a profile first and one with a
    /// damaged profile next, the reason is that of the second.
    #[test]
    fn a_later_page_of_a_set_tells_its_unread_profile() {
        let page = |profile: &str| {
            let intent = "/S /GTS_PDFX /OutputConditionIdentifier (Custom)";
            let own = format!("/OutputIntents [<< /Type /OutputIntent {intent} {profile} >>]");
            [own, "<< >>".to_string(), String::new()]
        };
        // Without `/N` the report tells nothing of the stream.
        let damaged = stream("/Filter /FlateDecode", b"no deflate");
        let pages = [page(""), page("/DestOutputProfile 3 0 R")];
        let document = Document::open(objects_pages_pdf("", vec![damaged], &pages)).expect("opens");
        let info = document.info(&Cancel::new());
        let report = info.report.as_ref().expect("a report");
        assert_eq!(report.data.page_output_intents.len(), 1, "one set");
        let codes: Vec<Vec<Option<String>>> = (info.page_profiles_unread.iter())
            .map(|set| {
                let code =
                    |one: &Option<crate::Refused>| one.as_ref().map(|told| told.code.clone());
                set.iter().map(code).collect()
            })
            .collect();
        assert_eq!(codes, [[Some("pdf.malformed".to_string())]]);
    }

    /// which intent's
    /// profile is taken, and the reason where none is.
    #[test]
    fn the_profile_of_the_printing_condition_or_the_reason() {
        let cmyk = |name: &str| profile_of(name, b"CMYK");
        let whole = |profile: Vec<u8>| Embedded::Profile(profile);
        let rgb = |name: &str| whole(profile_of(name, b"RGB "));
        let half = {
            let whole = cmyk("Half");
            whole[..whole.len() / 2 + 32].to_vec()
        };
        assert!(half.len() > 128, "its header is whole");
        let of_class = |class: &[u8; 4], mut profile: Vec<u8>| {
            profile[12..16].copy_from_slice(class);
            whole(profile)
        };
        let many = |last: Embedded| -> Vec<_> {
            (1..=super::REASONS)
                .map(|n| ("GTS_PDFA1", rgb(&format!("Screen {n}"))))
                .chain([("GTS_PDFX", last)])
                .collect()
        };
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
                vec![(
                    "GTS_PDFA1",
                    of_class(b"mntr", profile_of("Screen", b"RGB ")),
                )],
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
                "the PDF/X intent has a scanner's profile",
                vec![
                    ("GTS_PDFX", of_class(b"scnr", cmyk("Scanner"))),
                    ("GTS_PDFA1", whole(cmyk("Archive"))),
                ],
                Ok("Archive"),
            ),
            (
                "a stream that does not decode",
                vec![("GTS_PDFX", Embedded::Undecodable)],
                Err(NotUsed::Damaged),
            ),
            (
                "an image",
                vec![("GTS_PDFX", Embedded::Image)],
                Err(NotUsed::Damaged),
            ),
            (
                "past the engine's bound: first in its order, last in the engine's",
                many(rgb("Press")),
                Err(NotUsed::TooMany),
            ),
            (
                "damaged past the engine's bound",
                many(Embedded::Undecodable),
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
            // Its place is that in the list given, not in the order of the choice.
            let engine = document.engine().expect("a PDF");
            let intents = engine.output_intents().expect("they are read").value;
            if let Ok(chosen) = choose_profile(engine, &intents) {
                assert_eq!(intents[chosen.at].profile, chosen.profile.stream, "{name}");
            }
        }
    }
}
