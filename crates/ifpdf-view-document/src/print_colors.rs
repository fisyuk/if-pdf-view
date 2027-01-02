//! What of a file meant for CMYK print makes its ink values View's conversion, not the file's own
//! numbers: the pages with RGB and with Lab
//! objects, and output intents that differ. Facts out of the file information, and out of the walk of
//! the pages once it is done, without a word of a text; that a file
//! has none of them says nothing of the file.

use crate::info::{ColorSpaceData, Context, InkKind, IntentData, Pages};
use crate::intent_profile::PDFX;
use crate::layers::joined;
use crate::{ColorClass, ColorFacts, FileInfo, ObjectKind, info};

/// The facts of a file meant for CMYK print.
#[derive(Clone, Debug, PartialEq)]
pub struct PrintColors<'a> {
    /// The pages with RGB objects, of one space after another's: the ranges may meet and repeat.
    pub rgb: Pages,
    /// The pages with Lab objects, likewise.
    pub lab: Pages,
    /// The kinds of the RGB objects, each with its pages; empty while they are not known of every
    /// page of `rgb`.
    pub rgb_kinds: Vec<(ObjectKind, Pages)>,
    /// The kinds of the Lab objects, likewise.
    pub lab_kinds: Vec<(ObjectKind, Pages)>,
    /// The pages with CMYK or gray objects in an RGB transparency group, once the pages are walked.
    pub rgb_group: Pages,
    /// The pages with CMYK objects in a gray transparency group, likewise.
    pub gray_group: Pages,
    /// Gray with a profile of its own is printed, `ICCBased` of one component or `CalGray`: its ink
    /// values are made by the simulation profile, unlike those of `DeviceGray`.
    pub profiled_gray: bool,
    /// The output intents that differ; none where they do not.
    pub intents: Option<Differing<'a>>,
    /// Whether every page was read: with one that was not, the pages are those known.
    pub whole: bool,
}

/// Output intents that differ, in the file's order.
#[derive(Clone, Debug, PartialEq)]
pub struct Differing<'a> {
    /// The one whose profile is in use.
    pub used: Option<&'a IntentData>,
    /// Those that differ from the used one; with none in use, each that differs from another. Never
    /// empty.
    pub others: Vec<&'a IntentData>,
}

impl FileInfo {
    /// The facts, `used` the SHA-256 of the output intent's profile the document is drawn by, `walked`
    /// what the walk of the pages found, none until it is done. `None` for a file not meant for CMYK
    /// print, and for a refused report.
    ///
    /// Meant for CMYK print is a file with a CMYK profile of any class in an output intent, used or
    /// not, a space of four components, or a painted spot ink or `All`. Process inks do not count,
    /// for RGB paints them too; nor does an intent that only names its condition, for a name does not
    /// tell the space.
    pub fn print_colors(
        &self,
        used: Option<&[u8; 32]>,
        walked: Option<&ColorFacts>,
    ) -> Option<PrintColors<'_>> {
        let data = &self.report.as_ref().ok()?.data;
        let intents = self.output_intents().unwrap_or_default();
        let of_intent = |intent: &IntentData| {
            let profile = intent.profile.as_ref();
            profile.is_some_and(|profile| profile.space.as_deref() == Some("CMYK"))
        };
        let of_space = |space: &ColorSpaceData| space.components == 4 && prints(&space.contexts);
        let of_ink = |ink: &info::InkData| {
            matches!(ink.kind, InkKind::Spot | InkKind::All)
                && ink.painted.as_ref().is_some_and(|pages| !pages.is_empty())
        };
        let cmyk = intents.iter().any(of_intent)
            || data.color_spaces.iter().any(of_space)
            || data.inks.iter().any(of_ink);
        if !cmyk {
            return None;
        }
        let of_gray = |space: &ColorSpaceData| {
            matches!(
                (space.family.as_str(), space.components),
                ("ICCBased", 1) | ("CalGray", _)
            ) && prints(&space.contexts)
        };
        let (rgb, lab) = converted(data);
        let [rgb_group, gray_group] = walked.map(ColorFacts::groups).unwrap_or_default();
        let kinds = |class, pages: &Pages| match walked {
            Some(facts) => facts.kinds_on(class, pages),
            None => Vec::new(),
        };
        Some(PrintColors {
            rgb_kinds: kinds(ColorClass::Rgb, &rgb),
            lab_kinds: kinds(ColorClass::Lab, &lab),
            rgb,
            lab,
            rgb_group,
            gray_group,
            profiled_gray: data.color_spaces.iter().any(of_gray),
            intents: differing(intents, used),
            whole: data.unread.is_empty(),
        })
    }
}

/// Whether a color used in `contexts` is printed: a soft mask gives opacity, not ink.
fn prints(contexts: &[Context]) -> bool {
    contexts.iter().any(|context| *context != Context::Smask)
}

/// The pages with RGB and the pages with Lab. An `ICCBased` space of three components is RGB; where
/// one of its profiles is of Lab data, the pages are told apart by the profiles; one without any, whose
/// space is that of JPEG 2000 data, stays RGB.
pub(crate) fn converted(data: &info::Data) -> (Pages, Pages) {
    let (mut rgb, mut lab) = (Vec::new(), Vec::new());
    let of_lab = |used: &info::ProfileUseData| used.profile.space.as_deref() == Some("Lab");
    let profiles = || (data.profiles.iter()).filter(|used| used.components == 3);
    let by_profile = profiles().any(of_lab);
    for space in data.color_spaces.iter().filter(|s| prints(&s.contexts)) {
        match (space.family.as_str(), space.components) {
            ("ICCBased", 3) if by_profile => {
                let named = profiles().flat_map(|of| of.pages.iter().copied()).collect();
                rgb.extend(without(joined(space.pages.clone()), &joined(named)));
            }
            ("DeviceRGB" | "CalRGB", _) | ("ICCBased", 3) => rgb.extend(&space.pages),
            ("Lab", _) => lab.extend(&space.pages),
            _ => {}
        }
    }
    if by_profile {
        for used in profiles().filter(|used| prints(&used.contexts)) {
            let pages = if of_lab(used) { &mut lab } else { &mut rgb };
            pages.extend(&used.pages);
        }
    }
    (rgb, lab)
}

/// The pages of `pages` that are not of `named`, both sorted and joined.
fn without(pages: Pages, named: &Pages) -> Pages {
    let mut rest = Pages::new();
    let mut named = named.iter().peekable();
    for [mut from, to] in pages {
        while from <= to {
            while named.next_if(|[_, last]| *last < from).is_some() {}
            let next = named.peek().filter(|[first, _]| *first <= to);
            let Some([first, last]) = next else {
                rest.push([from, to]);
                break;
            };
            if from < *first {
                rest.push([from, first - 1]);
            }
            let Some(after) = last.checked_add(1) else {
                break;
            };
            from = after;
        }
    }
    rest
}

/// The intents that differ, the used one being the first of the digest `used`, a PDF/X one before the
/// others, as [`crate::Document::intent_profile`] chooses.
fn differing<'a>(intents: &'a [IntentData], used: Option<&[u8; 32]>) -> Option<Differing<'a>> {
    let used = used.and_then(|digest| {
        let digest: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        let of_digest = |intent: &&IntentData| {
            (intent.profile.as_ref()).is_some_and(|profile| profile.sha256 == digest)
        };
        let is_pdfx = |intent: &&IntentData| intent.subtype.as_deref() == Some(PDFX);
        (intents.iter().filter(is_pdfx).find(of_digest)).or_else(|| intents.iter().find(of_digest))
    });
    let others: Vec<_> = match used {
        Some(used) => intents.iter().filter(|one| differ(used, one)).collect(),
        None => (intents.iter())
            .filter(|one| intents.iter().any(|other| differ(one, other)))
            .collect(),
    };
    (!others.is_empty()).then_some(Differing { used, others })
}

/// Whether two intents surely name different printing conditions: two profiles by their bytes, two
/// conditions without a profile by their names. Beside a profile the identifier may be `Custom` or an
/// application's own (ISO 32000-1:2008, 14.11.5, Table 365), so a mixed pair is never told to differ,
/// nor is one whose profile could not be read.
fn differ(one: &IntentData, other: &IntentData) -> bool {
    if let (Some(one), Some(other)) = (&one.profile, &other.profile) {
        return one.sha256 != other.sha256;
    }
    match (condition(one), condition(other)) {
        (Some(one), Some(other)) => one != other,
        _ => false,
    }
}

/// The condition named by an intent that embeds no profile, as it is compared.
fn condition(intent: &IntentData) -> Option<String> {
    if intent.profile.is_some() || intent.profile_components.is_some() {
        return None;
    }
    let name = intent.condition_identifier.as_ref()?.trim().to_lowercase();
    (!name.is_empty() && name != "custom").then_some(name)
}

#[cfg(test)]
mod tests {
    use ifpdf_host::Cancel;

    use crate::Document;
    use crate::testing::{
        Embedded, icc_stream, intents_page_pdf, mask_form, profile_of, separation,
    };

    const CAL_RGB: &str = "[/CalRGB << /WhitePoint [0.9505 1 1.089] >>]";
    const LAB: &str = "[/Lab << /WhitePoint [0.9642 1 0.8249] /Range [-128 127 -128 127] >>]";
    /// An object in DeviceCMYK.
    const INKED: &str = "0 0 0 1 k 0 0 50 50 re f";
    /// One in DeviceRGB.
    const RGB: &str = "1 0 0 rg 50 0 50 50 re f";
    /// One in the page's space `/S`, of three components.
    const THREE: &str = "/S cs 0.5 0.5 0.5 sc 50 0 50 50 re f";

    /// Each file of the table: its intents (subtype, identifier, profile), its page's resources, its
    /// content and the objects the resources name, numbered from 5.
    type Intents = Vec<(&'static str, &'static str, Embedded)>;

    /// The used intent's number in the list, and the others'.
    type Numbers = (Option<usize>, Vec<usize>);

    /// What is told of a file: RGB, Lab, and the intents that differ.
    #[derive(Debug, PartialEq)]
    enum Told {
        /// Not meant for CMYK print.
        Nothing,
        Told {
            rgb: bool,
            lab: bool,
            intents: Option<Numbers>,
        },
    }

    fn told(intents: &Intents, resources: &str, content: &str, extra: Vec<Vec<u8>>) -> Told {
        let pdf = intents_page_pdf(intents, resources, content, extra);
        let document = Document::open(pdf).expect("the file opens");
        let info = document.info(&Cancel::new());
        let used = (document.intent_profile()).and_then(|own| own.ok().map(|own| own.sha256));
        let Some(colors) = info.print_colors(used.as_ref(), None) else {
            return Told::Nothing;
        };
        assert!(colors.whole);
        let on_page = |pages: &[[u32; 2]]| match pages {
            [] => false,
            [[1, 1]] => true,
            other => panic!("one page: {other:?}"),
        };
        let list = info.output_intents().expect("the intents");
        let number = |one: &crate::info::IntentData| {
            let same = |other: &crate::info::IntentData| std::ptr::eq(one, other);
            list.iter().position(same).expect("of the list")
        };
        Told::Told {
            rgb: on_page(&colors.rgb),
            lab: on_page(&colors.lab),
            intents: colors.intents.map(|differing| {
                let others = differing.others.iter().map(|one| number(one)).collect();
                (differing.used.map(number), others)
            }),
        }
    }


    #[test]
    fn rgb_and_lab_are_told_in_a_file_for_cmyk_print_alone() {
        let space = |space: &str| format!("<< /ColorSpace << /S {space} >> >>");
        let based = || space("[/ICCBased 5 0 R]");
        let profile = |space: &[u8; 4]| icc_stream(&profile_of("Object", space));
        let condition = |space: &[u8; 4]| {
            let profile = Embedded::Profile(profile_of("Condition", space));
            vec![("GTS_PDFX", "Custom", profile)]
        };
        let spot = "/S cs 1 sc 0 0 50 50 re f";
        let lab_spot = format!(
            "[/Separation /Spot {LAB} << /FunctionType 2 /Domain [0 1] /C0 [100 0 0] /C1 [50 60 0] \
             /N 1 >>]"
        );
        let two = format!(
            "<< /ColorSpace << /S {CAL_RGB} /Spot {} >> >>",
            separation("Spot", [0.0, 1.0, 0.0, 0.0])
        );
        let masked = "<< /ExtGState << /M << /SMask << /S /Luminosity /G 5 0 R >> >> >> >>";
        let seen = |rgb, lab| Told::Told {
            rgb,
            lab,
            intents: None,
        };
        let none = || "<< >>".to_string();
        type Case = (&'static str, Intents, String, String, Vec<Vec<u8>>, Told);
        let cases: Vec<Case> = vec![
            (
                "DeviceRGB beside DeviceCMYK",
                vec![],
                none(),
                [INKED, RGB].join(" "),
                vec![],
                seen(true, false),
            ),
            (
                "CalRGB beside a spot ink alone",
                vec![],
                two,
                format!("/Spot cs 1 sc 0 0 50 50 re f {THREE}"),
                vec![],
                seen(true, false),
            ),
            (
                "ICCBased of an RGB profile with a CMYK intent alone",
                condition(b"CMYK"),
                based(),
                THREE.into(),
                vec![profile(b"RGB ")],
                seen(true, false),
            ),
            (
                "Lab beside DeviceCMYK",
                vec![],
                space(LAB),
                [INKED, THREE].join(" "),
                vec![],
                seen(false, true),
            ),
            (
                "ICCBased of a Lab profile beside DeviceCMYK",
                vec![],
                based(),
                [INKED, THREE].join(" "),
                vec![profile(b"Lab ")],
                seen(false, true),
            ),
            (
                "RGB alone",
                vec![],
                none(),
                RGB.into(),
                vec![],
                Told::Nothing,
            ),
            (
                "RGB with an RGB intent",
                condition(b"RGB "),
                none(),
                RGB.into(),
                vec![],
                Told::Nothing,
            ),
            (
                "DeviceCMYK, gray and a spot ink with a Lab alternate",
                vec![],
                space(&lab_spot),
                format!("{INKED} 0.5 g 50 50 50 50 re f {spot}"),
                vec![],
                seen(false, false),
            ),
            (
                "RGB in a soft mask alone",
                vec![],
                masked.into(),
                format!("/M gs {INKED}"),
                vec![mask_form(RGB)],
                seen(false, false),
            ),
        ];
        for (name, intents, resources, content, extra, wanted) in cases {
            let got = told(&intents, &resources, &content, extra);
            assert_eq!(got, wanted, "{name}");
        }
    }


    #[test]
    fn intents_differ_by_profiles_or_by_bare_names() {
        let whole = |name: &str| Embedded::Profile(profile_of(name, b"CMYK"));
        let bare = || Embedded::None;
        let cases: Vec<(&str, Intents, Option<Numbers>)> = vec![
            (
                "two profiles, the PDF/X one second",
                vec![
                    ("GTS_PDFA1", "Custom", whole("Archive")),
                    ("GTS_PDFX", "Custom", whole("Press")),
                ],
                Some((Some(1), vec![0])),
            ),
            (
                "one profile in a PDF/A and a PDF/X intent, another in a third",
                vec![
                    ("GTS_PDFA1", "Custom", whole("Press")),
                    ("GTS_PDFX", "Custom", whole("Press")),
                    ("ISO_PDFE1", "Custom", whole("Archive")),
                ],
                Some((Some(1), vec![2])),
            ),
            (
                "two names",
                vec![
                    ("GTS_PDFX", "FOGRA39", bare()),
                    ("GTS_PDFA1", "FOGRA51", bare()),
                ],
                Some((None, vec![0, 1])),
            ),
            (
                "one profile under one name",
                vec![
                    ("GTS_PDFX", "FOGRA39", whole("Press")),
                    ("GTS_PDFA1", "FOGRA39", whole("Press")),
                ],
                None,
            ),
            (
                "one profile under two names",
                vec![
                    ("GTS_PDFX", "FOGRA39", whole("Press")),
                    ("GTS_PDFA1", "FOGRA51", whole("Press")),
                ],
                None,
            ),
            (
                "Custom and a name",
                vec![
                    ("GTS_PDFX", "Custom", bare()),
                    ("GTS_PDFA1", "FOGRA39", bare()),
                ],
                None,
            ),
            (
                "a profile with a name and another name alone",
                vec![
                    ("GTS_PDFX", "FOGRA39", whole("Press")),
                    ("GTS_PDFA1", "FOGRA51", bare()),
                ],
                None,
            ),
            (
                "the used profile and two different names alone",
                vec![
                    ("GTS_PDFX", "FOGRA39", whole("Press")),
                    ("GTS_PDFA1", "FOGRA51", bare()),
                    ("ISO_PDFE1", "FOGRA52", bare()),
                ],
                None,
            ),
        ];
        for (name, intents, wanted) in cases {
            let got = told(&intents, "<< >>", INKED, vec![]);
            let wanted = Told::Told {
                rgb: false,
                lab: false,
                intents: wanted,
            };
            assert_eq!(got, wanted, "{name}");
        }
    }
}
