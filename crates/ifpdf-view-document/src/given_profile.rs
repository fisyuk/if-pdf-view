//! A print profile an extension gives for a document's pictures, in place of that of the file's
//! output intent: its header is read here, its links are
//! built by the Drawing crate. The file is not changed by it, nor [`Document::hash`]. One of CMYK is
//! of the plates and the picture, one of five to seven inks of the picture alone.
//!

use std::sync::Arc;

use crate::intent_profile::{IntentProfile, PROFILE_BYTES};
use crate::{Document, sha256};

/// The most characters of a profile's name.
const NAME: usize = 200;

/// The most inks of a profile that is taken: those the engine's link of the picture takes.
const INKS: u8 = 7;

/// The least length of a profile: its header and the count of its tags (ICC.1:2022, 7.1).
const LEAST: usize = 132;

/// A print profile an extension gave for a document's pictures, by its header alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GivenProfile {
    /// What it is called on the screen: never empty.
    pub name: String,
    pub profile: Arc<IntentProfile>,
    /// How many inks it is of: 4, those of CMYK, to 7.
    pub inks: u8,
}

/// Why a profile is not taken: the first of the checks it fails, in the order of
/// [`GivenProfile::read`] and then of the Drawing crate's.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProfileRefused {
    /// Larger than the engine takes.
    TooLarge,
    /// No ICC profile.
    NotIcc,
    /// Not whole: the size field is not its length, or its table of tags or the data of a tag is not
    /// in it. Also one the engine cannot read.
    Damaged,
    /// Of eight inks to fifteen: how many.
    TooManyInks(u8),
    /// Of any other color space: its ICC signature.
    NotCmyk(String),
    /// Of any other class than an output device's: its ICC signature.
    NotPrint(String),
    /// A link to its inks or from them cannot be built under one of the rendering intents. One of five
    /// inks to seven needs only the link of the picture, from its inks.
    NoConversion,
    /// Of five inks to seven, how many, and neither the names of its channels nor their colors tell
    /// which is Cyan, Magenta, Yellow and Black.
    UnknownInks(u8),
}

impl GivenProfile {
    /// The profile of `bytes` by its header. `name` is trimmed and cut, its control characters are
    /// spaces; in place of an empty one the profile's own description stands, and without that the
    /// first eight digits of its SHA-256.
    pub fn read(name: &str, bytes: Arc<[u8]>) -> Result<GivenProfile, ProfileRefused> {
        if bytes.len() > PROFILE_BYTES {
            return Err(ProfileRefused::TooLarge);
        }
        let four = |at: usize| bytes.get(at..at + 4).unwrap_or_default();
        // ICC.1:2022, 7.2.9: the signature of a profile file.
        if bytes.len() < LEAST || four(36) != b"acsp" {
            return Err(ProfileRefused::NotIcc);
        }
        // 7.2.2: the field is the exact size of the profile, as in an output intent's
        // (`intent_profile.rs`).
        let size = (bytes.first_chunk::<4>()).map(|size| u32::from_be_bytes(*size));
        if size.map(u64::from) != u64::try_from(bytes.len()).ok() {
            return Err(ProfileRefused::Damaged);
        }
        if !tags_whole(&bytes) {
            return Err(ProfileRefused::Damaged);
        }
        // 7.2.6: the data space; `5CLR` to `FCLR` are of five components to fifteen.
        let space = four(16);
        let wide = match space {
            [digit, b'C', b'L', b'R'] => (char::from(*digit).to_digit(16))
                .and_then(|inks| u8::try_from(inks).ok())
                .filter(|inks| *inks >= 5),
            _ => None,
        };
        let inks = match wide {
            Some(inks) if inks > INKS => return Err(ProfileRefused::TooManyInks(inks)),
            Some(inks) => inks,
            None if space == b"CMYK" => 4,
            None => return Err(ProfileRefused::NotCmyk(signature(space))),
        };
        // 7.2.5: the class of an output device.
        if four(12) != b"prtr" {
            return Err(ProfileRefused::NotPrint(signature(four(12))));
        }
        let description = ifpdf_model::icc::description(&bytes, &mut Vec::new());
        let sha256 = sha256(&bytes);
        let named = [Some(name), description.as_deref()].into_iter().flatten();
        let name = named.map(clean).find(|name| !name.is_empty());
        let name = name.unwrap_or_else(|| {
            let digits = sha256.iter().take(4).map(|byte| format!("{byte:02x}"));
            digits.collect()
        });
        Ok(GivenProfile {
            name,
            profile: Arc::new(IntentProfile {
                bytes,
                sha256,
                description,
                stream: None,
            }),
            inks,
        })
    }

    /// Whether the picture alone goes through it, while the plates and the ink values stay those by
    /// the file's profile: one of more inks than CMYK.
    pub fn picture_alone(&self) -> bool {
        self.inks > 4
    }
}

/// Whether the table of tags and the data it names are in the profile (ICC.1:2022, 7.3). A file
/// broken off in its copying may keep its length, with zeros for the rest: a tag there begins with
/// no type (clause 10).
fn tags_whole(bytes: &[u8]) -> bool {
    let number = |four: &[u8; 4]| usize::try_from(u32::from_be_bytes(*four)).ok();
    let Some((head, rest)) = bytes.split_first_chunk::<LEAST>() else {
        return false;
    };
    // The count comes from the file: the table it asks for is in the file, or is not taken.
    let table = (head.last_chunk().and_then(number))
        .and_then(|tags| tags.checked_mul(12))
        .and_then(|length| rest.get(..length));
    table.is_some_and(|table| {
        let entries = table.as_chunks::<4>().0.as_chunks::<3>().0;
        entries.iter().all(|[_, offset, size]| {
            let kind = (number(offset).zip(number(size))).and_then(|(offset, size)| {
                bytes.get(offset..offset.checked_add(size)?)?;
                bytes.get(offset..)?.first_chunk::<4>()
            });
            kind.is_some_and(|kind| kind != &[0; 4])
        })
    })
}

fn signature(four: &[u8]) -> String {
    ifpdf_model::icc::signature(four)
}

fn clean(name: &str) -> String {
    let spaced: String = (name.chars())
        .map(|letter| if letter.is_control() { ' ' } else { letter })
        .collect();
    let cut: String = spaced.trim().chars().take(NAME).collect();
    cut.trim_end().to_string()
}

impl Document {
    /// This document seen through `given`; none: through the file's profile again. A clone, its
    /// [`Document::hash`] unchanged: what of it depends on the profile is told apart by
    /// `ifpdf_view_drawing::Drawn::output`.
    pub fn under(&self, given: Option<Arc<GivenProfile>>) -> Document {
        Document {
            given,
            ..self.clone()
        }
    }

    /// The profile laid on this document ([`Document::under`]). Whether its pictures are made by it
    /// the Drawing crate tells: one with the bytes of the file's profile replaces nothing.
    pub fn given(&self) -> Option<&Arc<GivenProfile>> {
        self.given.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{GivenProfile, PROFILE_BYTES, ProfileRefused};
    use crate::testing::cmyk_profile;




    #[test]
    fn a_profile_is_refused_by_the_first_check_it_fails() {
        let with = |at: usize, four: &[u8; 4]| {
            let mut bytes = cmyk_profile("Press");
            bytes[at..at + 4].copy_from_slice(four);
            bytes
        };
        let link = {
            let mut bytes = with(12, b"link");
            bytes[20..24].copy_from_slice(b"CMYK");
            bytes
        };
        let wide_link = {
            let mut bytes = with(12, b"link");
            bytes[16..20].copy_from_slice(b"6CLR");
            bytes
        };
        let screen = {
            let mut bytes = with(16, b"RGB ");
            bytes[12..16].copy_from_slice(b"mntr");
            bytes
        };
        let cases = [
            (
                "too large",
                vec![0; PROFILE_BYTES + 1],
                ProfileRefused::TooLarge,
            ),
            (
                "shorter than a header",
                vec![0; 131],
                ProfileRefused::NotIcc,
            ),
            ("no signature", with(36, b"none"), ProfileRefused::NotIcc),
            (
                "cut",
                cmyk_profile("Press")[..200].to_vec(),
                ProfileRefused::Damaged,
            ),
            (
                "eight inks",
                with(16, b"8CLR"),
                ProfileRefused::TooManyInks(8),
            ),
            (
                "fifteen inks",
                with(16, b"FCLR"),
                ProfileRefused::TooManyInks(15),
            ),
            (
                "four, unnamed",
                with(16, b"4CLR"),
                ProfileRefused::NotCmyk("4CLR".into()),
            ),
            ("a display's", screen, ProfileRefused::NotCmyk("RGB".into())),
            (
                "a device link",
                link,
                ProfileRefused::NotPrint("link".into()),
            ),
            (
                "a device link of six inks",
                wide_link,
                ProfileRefused::NotPrint("link".into()),
            ),
        ];
        for (what, bytes, reason) in cases {
            let read = GivenProfile::read("Name", Arc::from(bytes));
            assert_eq!(read.err(), Some(reason), "{what}");
        }
        for (space, inks) in [(b"CMYK", 4), (b"5CLR", 5), (b"7CLR", 7)] {
            let read = GivenProfile::read("Name", Arc::from(with(16, space))).expect("taken");
            assert_eq!((read.inks, read.picture_alone()), (inks, inks > 4));
        }
    }

    /// A file broken off in its copying is called damaged, whatever its header says it is. Defect:
    /// its links are taken for missing, or give wrong colors without a word.
    #[test]
    fn a_profile_without_the_data_of_its_tags_is_damaged() {
        let whole = cmyk_profile("Press");
        // Zeros from the middle of the data on, the size kept.
        let mut zeroed = whole.clone();
        zeroed[whole.len() / 2..].fill(0);
        let mut six = zeroed.clone();
        six[16..20].copy_from_slice(b"6CLR");
        let with = |at: usize, number: u32| {
            let mut bytes = whole.clone();
            bytes[at..at + 4].copy_from_slice(&number.to_be_bytes());
            bytes
        };
        let length = u32::try_from(whole.len()).expect("a small profile");
        let cases = [
            ("zeros", zeroed),
            ("zeros, six inks", six),
            // The first entry of the table: its signature at 132, offset at 136, size at 140.
            ("a tag past the end", with(140, length)),
            ("a tag's size over all numbers", with(140, u32::MAX)),
            ("more tags than the file holds", with(128, u32::MAX)),
        ];
        for (what, bytes) in cases {
            let read = GivenProfile::read("Name", Arc::from(bytes));
            assert_eq!(read.err(), Some(ProfileRefused::Damaged), "{what}");
        }
    }

    /// The name on the screen is never empty and has no line of its own.
    #[test]
    fn a_profile_always_has_a_name() {
        let read = |name: &str, bytes: Vec<u8>| {
            GivenProfile::read(name, Arc::from(bytes)).expect("a print profile")
        };
        assert_eq!(read(" Press\n7 ", cmyk_profile("Own")).name, "Press 7");
        assert_eq!(
            read(&"x".repeat(300), cmyk_profile("Own")).name,
            "x".repeat(200)
        );
        assert_eq!(read("\t", cmyk_profile("Own")).name, "Own");
        let unnamed = read("", cmyk_profile(""));
        let digits: String = (unnamed.profile.sha256[..4].iter())
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(unnamed.name, digits);
    }
}
