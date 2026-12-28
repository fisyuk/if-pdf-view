//! The remarks about a file. What the maker of a made PDF says of it:
//! the remarks of an extension's `Made`, by level, errors first, known as the document opens. And of a
//! PDF no extension made, View's own warnings of the colors it converts,
//! known as its information arrives, after the first picture. The order
//! and the limit are made once, as the maker's answer is taken ([`kept`]), so every reader of
//! [`Session::remarks`] has them: Messages ([`messages`]), the status line
//! ([`Session::remarks_status`]), the sign at the page ([`worst`]) and the log ([`count`]), which tells
//! the maker's alone.

use std::collections::HashMap;

use ifpdf_view_document::PrintColors;
use ifpdf_view_document::info::IntentData;
use ifpdf_view_drawing::{PageBoxes, PictureProfile};
use ifpdf_view_extension as wire;
use ifpdf_view_extension::{Level, PLACES_MAX, REMARKS_MAX, disturbs};
use serde_json::json;

use crate::panels::WRONG_ICON;
use crate::session::object_profiles::{ObjectProfile, PROFILES_USED};
use crate::session::omitted::at_least;
use crate::session::places::{REMARKS_SHOW, turn_note};
use crate::session::{Session, WindowId, meter};
use crate::view::apply;
use crate::{Content, Invocation, PageRect, Text, TextKey, units};

/// The heading of the remarks in Messages, by its text key: what the sign at the page opens
/// Messages at.
pub(crate) const REMARKS_TITLE: &str = "remarks-title";

/// A remark as View shows it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Remark {
    pub level: Level,
    pub text: Text,
    /// Where the objects it is about stand, in the order given, each on a page the PDF has and with
    /// a point in the box that page is shown by; none of a note.
    pub places: Vec<PageRect>,
    /// Whether more than [`PLACES_MAX`] places were given.
    pub more: bool,
    /// Whether a press on its row opens the question about the file
    /// ([`file_question`](crate::FileQuestion)).
    pub asks: bool,
}

/// The remarks that are kept, errors, then warnings, then notes, each in the order given, and how
/// many were dropped: over [`REMARKS_MAX`] the notes go first, then the warnings.
pub(crate) fn kept(mut remarks: Vec<wire::Remark>) -> (Vec<wire::Remark>, usize) {
    let dropped = remarks.len().saturating_sub(REMARKS_MAX);
    remarks.sort_by_key(|remark| match remark.level {
        Level::Error => 0,
        Level::Warning => 1,
        Level::Note => 2,
    });
    remarks.truncate(REMARKS_MAX);
    (remarks, dropped)
}

/// The places of a remark of `level` that are taken, the first [`PLACES_MAX`] with their corners put
/// right, whether more were given, and how many of those taken were dropped for a number that is not
/// finite. A note has none.
pub(crate) fn placed(level: Level, mut given: Vec<wire::PageRect>) -> (Vec<PageRect>, bool, usize) {
    if level == Level::Note {
        return (Vec::new(), false, 0);
    }
    let more = given.len() > PLACES_MAX;
    given.truncate(PLACES_MAX);
    let places: Vec<PageRect> = (given.iter())
        .filter(|place| place.rect.iter().all(|number| number.is_finite()))
        .map(|&wire::PageRect { page, rect }| PageRect {
            page,
            left: rect[0].min(rect[2]),
            bottom: rect[1].min(rect[3]),
            right: rect[0].max(rect[2]),
            top: rect[1].max(rect[3]),
        })
        .collect();
    let dropped = given.len() - places.len();
    (places, more, dropped)
}

/// Drops of `remarks` each place on none of the `pages` pages, or with no point in the box its page is
/// shown by, and gives their number. `boxes` is asked once for each page named; a page it refuses
/// loses its places. `None` once `stopped`, asked before each page's boxes, says so.
pub(crate) fn drop_unshown(
    remarks: &mut [Remark],
    pages: usize,
    mut boxes: impl FnMut(usize) -> Option<PageBoxes>,
    stopped: impl Fn() -> bool,
) -> Option<usize> {
    let mut read: HashMap<usize, Option<PageBoxes>> = HashMap::new();
    let mut dropped = 0;
    for remark in remarks {
        let mut kept = Vec::with_capacity(remark.places.len());
        for place in std::mem::take(&mut remark.places) {
            let known = (1..=pages).contains(&place.page);
            if known && !read.contains_key(&place.page) {
                if stopped() {
                    return None;
                }
                read.insert(place.page, boxes(place.page));
            }
            let shown = read.get(&place.page).and_then(Option::as_ref);
            if shown.is_some_and(|boxes| in_crop(boxes, place)) {
                kept.push(place);
            } else {
                dropped += 1;
            }
        }
        remark.places = kept;
    }
    Some(dropped)
}

/// Whether `place` has a point in the crop box of its page.
fn in_crop(boxes: &PageBoxes, place: PageRect) -> bool {
    let corners = [
        [place.left, place.bottom],
        [place.right, place.bottom],
        [place.right, place.top],
        [place.left, place.top],
    ];
    let shown = meter::bounds(&corners.map(|corner| apply(boxes.device, corner)));
    let crop = boxes.crop.rect;
    let ends = [crop.left, crop.top, crop.right, crop.bottom];
    meter::cut(shown, ends).is_some()
}

/// `text` with each run of characters that disturb it a space ([`disturbs`]).
fn undisturbed(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = false;
    for c in text.chars() {
        let disturbing = disturbs(c);
        if !disturbing {
            out.push(c);
        } else if !run {
            out.push(' ');
        }
        run = disturbing;
    }
    out
}

/// A remark's text with its arguments and plain texts [`undisturbed`]: they are names out of a file.
/// The messages of the extension's own table stay as their author wrote them.
pub(crate) fn clean(text: wire::Text) -> wire::Text {
    match text {
        wire::Text::Key(key) => wire::Text::Key(key),
        wire::Text::Message { key, args } => wire::Text::Message {
            key,
            args: (args.into_iter())
                .map(|(name, value)| (name, undisturbed(&value)))
                .collect(),
        },
        wire::Text::Plain(text) => wire::Text::Plain(undisturbed(&text)),
        wire::Text::Join(texts) => wire::Text::Join(texts.into_iter().map(clean).collect()),
    }
}

/// The most characters of a name out of the file in a warning of [`of_colors`].
const NAME_MAX: usize = 80;
/// The most output intents a warning names beside the used one.
const INTENTS_MAX: usize = 3;

/// The warnings of `colors`, of a document of `pages` pages drawn by `picture`: RGB, Lab, then the
/// output intents. None says anything of the file but what View does with it.
pub(crate) fn of_colors(
    colors: &PrintColors<'_>,
    picture: &PictureProfile,
    pages: usize,
) -> Vec<Remark> {
    let converted = |id: &str, on: &[[u32; 2]]| {
        (!on.is_empty()).then(|| {
            let mut parts = vec![key(id)];
            if pages > 1 {
                parts.extend([plain(": "), units::pages(on, pages)]);
                if !colors.whole {
                    parts.extend([plain(" "), key("colors-partly")]);
                }
            }
            parts.extend([plain(". "), conversion(picture)]);
            Text::Join(parts)
        })
    };
    let texts = [
        converted("colors-rgb", &colors.rgb),
        converted("colors-lab", &colors.lab),
        (colors.intents.as_ref()).map(|differing| intents(differing.used, &differing.others)),
    ];
    (texts.into_iter().flatten())
        .map(|text| Remark {
            level: Level::Warning,
            text,
            places: Vec::new(),
            more: false,
            asks: false,
        })
        .collect()
}

/// The warnings of the embedded profiles of CMYK objects that convert them, one a profile,
/// of a document of `pages` pages drawn by
/// `picture`.
pub(crate) fn of_profiles(
    profiles: &[ObjectProfile],
    picture: &PictureProfile,
    pages: usize,
) -> Vec<Remark> {
    let text = |of: &ObjectProfile| {
        let all = pages > 1 && of.pages.first() == Some(&[1, u32::try_from(pages).ok()?]);
        let one = matches!(of.pages.as_slice(), [[first, last]] if first == last);
        let count = match (all, one) {
            (true, _) => "all",
            (false, true) => "page",
            (false, false) => "pages",
        };
        // What the information does not name is known by the engine's answer alone: neither its bytes
        // nor what uses it.
        let [on, have, converted] = match of.by_info {
            true => ["profiles-objects", "profiles-have", "profiles-converted"],
            false => ["profiles-uses", "profiles-embedded", "profiles-colors"],
        };
        let mut parts = vec![key(&format!("{on}-{count}")), plain(" ")];
        if !all {
            parts.extend([units::page_numbers(&of.pages), plain(" ")]);
        }
        let have = if of.by_info || one {
            have.into()
        } else {
            format!("{have}-many")
        };
        let name = of.description.as_deref().and_then(named);
        let called = (name.clone()).map_or_else(|| key("info-profile-nodesc"), Text::Plain);
        parts.extend([key(&have), plain(" "), called, plain(". ")]);
        parts.extend([
            key(converted),
            plain(" "),
            simulation(picture, name.as_deref()),
        ]);
        if let Some(black) = of.black.map(percents)
            && black != [0, 0, 0, 100]
        {
            let [c, m, y, k] = black.map(|ink| ink.to_string());
            parts.push(plain("; "));
            parts.push(Text::Message {
                key: TextKey::message("profiles-black"),
                args: vec![("c", c), ("m", m), ("y", y), ("k", k)],
            });
        }
        parts.push(plain("."));
        Some(Text::Join(parts))
    };
    (profiles.iter().filter_map(text))
        .map(|text| Remark {
            level: Level::Warning,
            text,
            places: Vec::new(),
            more: false,
            asks: false,
        })
        .collect()
}

/// Samples of 255 in whole percent.
fn percents(samples: [u8; 4]) -> [u32; 4] {
    samples.map(|sample| (u32::from(sample) * 100 + 127) / 255)
}

/// The simulation profile in a sentence on a profile of an object called `object`, by its name in
/// the drawer Document; one of the very same name says so.
fn simulation(picture: &PictureProfile, object: Option<&str>) -> Text {
    let PictureProfile::Own { description } = picture else {
        return key("info-simulation-built-in");
    };
    match description.as_deref().and_then(named) {
        Some(name) if object == Some(&*name) => Text::Message {
            key: TextKey::message("profiles-same-name"),
            args: vec![("profile", name)],
        },
        Some(name) => Text::Plain(name),
        None => key("profiles-unnamed"),
    }
}

/// To what the ink values are converted, by the profile's name in the drawer Document.
fn conversion(picture: &PictureProfile) -> Text {
    let PictureProfile::Own { description } = picture else {
        return key("colors-converted-built-in");
    };
    match description.as_deref().and_then(named) {
        Some(name) => Text::Message {
            key: TextKey::message("colors-converted"),
            args: vec![("profile", name)],
        },
        None => key("colors-converted-unnamed"),
    }
}

/// The warning of output intents that differ: the used one and the others, or that none is used.
fn intents(used: Option<&IntentData>, others: &[&IntentData]) -> Text {
    let mut called = Vec::new();
    let mut parts = match used {
        Some(used) => vec![
            key("intents-differ"),
            plain(" "),
            intent(used, &mut called),
            plain(". "),
        ],
        None => vec![key("intents-differ-none"), plain(" ")],
    };
    let mut names: Vec<Text> = Vec::new();
    for other in others {
        let name = intent(other, &mut called);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    if used.is_some() {
        parts.push(Text::Message {
            key: TextKey::message("intents-not-used"),
            args: vec![("number", names.len().to_string())],
        });
        parts.push(plain(" "));
    }
    let more = names.len().saturating_sub(INTENTS_MAX);
    for (index, name) in names.into_iter().take(INTENTS_MAX).enumerate() {
        if index > 0 {
            parts.push(plain(", "));
        }
        parts.push(name);
    }
    if more > 0 {
        parts.push(plain(" "));
        parts.push(Text::Message {
            key: TextKey::message("info-more"),
            args: vec![("n", more.to_string())],
        });
    }
    parts.push(plain("."));
    if used.is_none() {
        parts.extend([plain(" "), key("intents-built-in")]);
    }
    Text::Join(parts)
}

/// An intent's name, by its profile's description before its identifier, which may be `Custom`, and
/// its standard. One whose name an intent of `called`, those named before it, has with another
/// profile says so.
fn intent<'a>(intent: &'a IntentData, called: &mut Vec<(String, &'a IntentData)>) -> Text {
    let profile = intent.profile.as_ref();
    let name = (profile.and_then(|profile| profile.description.as_deref()))
        .and_then(named)
        .or_else(|| intent.condition_identifier.as_deref().and_then(named))
        .or_else(|| intent.condition.as_deref().and_then(named));
    let text = match name {
        None => key("info-unnamed"),
        Some(name) => {
            let twin = called.iter().any(|(other, of)| {
                let digests = profile.zip(of.profile.as_ref());
                *other == name && digests.is_some_and(|(one, other)| one.sha256 != other.sha256)
            });
            called.push((name.clone(), intent));
            if twin {
                key("intents-same-name")
            } else {
                Text::Plain(name)
            }
        }
    };
    let standard = intent.subtype.as_deref().map(units::intent_standard);
    match standard.and_then(named) {
        Some(standard) => Text::Join(vec![text, Text::Plain(format!(" ({standard})"))]),
        None => text,
    }
}

/// A name out of the file for a sentence: [`undisturbed`] and of [`NAME_MAX`] characters at most;
/// none of a blank one.
fn named(name: &str) -> Option<String> {
    let name = undisturbed(name);
    let name = name.trim();
    let mut cut: String = name.chars().take(NAME_MAX).collect();
    if cut.len() < name.len() {
        cut.push('…');
    }
    (!cut.is_empty()).then_some(cut)
}

/// How many of `remarks` are of `level`.
pub(crate) fn count(remarks: &[Remark], level: Level) -> usize {
    (remarks.iter())
        .filter(|remark| remark.level == level)
        .count()
}

/// The worst level of `remarks`, the first's; a note's where there are none.
pub(crate) fn worst(remarks: &[Remark]) -> Level {
    remarks.first().map_or(Level::Note, |remark| remark.level)
}

fn key(id: &str) -> Text {
    Text::Key(TextKey::message(id))
}

fn plain(text: &str) -> Text {
    Text::Plain(text.to_string())
}

/// The rows of Messages: a heading, then each text whole, an error's and a warning's under the
/// triangle in the color of its level and the word of it; nothing where there are no remarks. One with
/// places runs `remarks.show`, a press on its text too, and has their number, and so does one that
/// asks about the file, a note under the word of it with no triangle; the open one, `turn`, by
/// its index and its place in turn, says which of them is shown.
pub(crate) fn messages<'a>(
    remarks: impl IntoIterator<Item = &'a Remark>,
    turn: Option<(usize, usize)>,
) -> Vec<Content> {
    let mut remarks = remarks.into_iter().enumerate().peekable();
    if remarks.peek().is_none() {
        return Vec::new();
    }
    let mut rows = vec![Content::Heading {
        text: key(REMARKS_TITLE),
        tip: None,
        right: None,
        button: None,
    }];
    for (index, remark) in remarks {
        let run = (remark.asks || !remark.places.is_empty()).then(|| Invocation {
            id: REMARKS_SHOW.as_str().to_string(),
            settings: json!({ "remark": index + 1 }),
        });
        let turn = turn.filter(|(open, _)| *open == index);
        let count = remark.places.len();
        let note = match turn {
            Some((_, at)) => turn_note(at, count, remark.more),
            None => (count > 1 || count == 1 && remark.more).then(|| {
                Content::Note(Text::Message {
                    key: TextKey::message("place-count"),
                    args: vec![("number", at_least(count, remark.more))],
                })
            }),
        };
        let word = match remark.level {
            Level::Error => Some("remark-error"),
            Level::Warning => Some("remark-warning"),
            // Its text alone cannot be reached by keys.
            Level::Note => remark.asks.then_some("remark-note"),
        };
        rows.extend(word.map(|word| {
            // The label says the word; the sign, a second time, would be read out twice.
            let sign = (remark.level != Level::Note).then(|| Content::Mark {
                icon: WRONG_ICON,
                label: Text::Plain(String::new()),
                level: remark.level,
            });
            let mut items: Vec<_> = sign.into_iter().collect();
            items.push(Content::Label(key(word)));
            items.extend(note);
            Content::Row {
                items,
                selected: turn.is_some(),
                dimmed: false,
                tooltip: None,
                run: run.clone(),
                context: None,
                tree: None,
                hover: None,
                stop: None,
            }
        }));
        let text = Content::Whole(remark.text.clone());
        rows.push(match &run {
            Some(run) => text.under(run),
            None => text,
        });
    }
    rows
}

/// The button under the last warning on a profile.
pub(crate) fn numbers_button() -> Content {
    Content::Button {
        label: key("profiles-take-numbers"),
        run: Invocation {
            id: PROFILES_USED.as_str().to_string(),
            settings: json!({ "on": false }),
        },
        enabled: true,
        tip: None,
    }
}

impl Session {
    /// The warnings of the embedded profiles that convert CMYK objects in `window`.
    pub(crate) fn profile_remarks(&self, window: WindowId) -> Vec<Remark> {
        let converting = self.converting(window);
        let id = self.view(window).and_then(crate::View::document);
        let Some(picture) = id.and_then(|id| self.picture_profile(id)) else {
            return Vec::new();
        };
        let pages = self.view(window).map_or(0, crate::View::pages);
        of_profiles(converting, picture, pages)
    }

    /// The status line's part on the remarks of the PDF `window` shows: its errors, its warnings or
    /// both, by their numbers; none where there are notes alone.
    pub fn remarks_status(&self, window: WindowId) -> Option<Text> {
        let remarks = self.remarks(window);
        let errors = count(remarks, Level::Error);
        let warnings = count(remarks, Level::Warning);
        let (id, args) = match (errors, warnings) {
            (0, 0) => return None,
            (_, 0) => ("status-remark-errors", vec![("errors", errors)]),
            (0, _) => ("status-remark-warnings", vec![("warnings", warnings)]),
            _ => (
                "status-remark-both",
                vec![("errors", errors), ("warnings", warnings)],
            ),
        };
        Some(Text::Message {
            key: TextKey::message(id),
            args: (args.into_iter())
                .map(|(name, number)| (name, number.to_string()))
                .collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use ifpdf_host::Cancel;
    use ifpdf_view_document::Document;
    use ifpdf_view_document::testing::{Embedded, cmyk_profile, intents_page_pdf};

    use super::*;
    use crate::{Registrar, ViewExtension};

    /// The warnings in English.
    fn english(colors: &PrintColors<'_>, picture: &PictureProfile, pages: usize) -> Vec<String> {
        let mut r = Registrar::new();
        r.add(&ViewExtension).expect("View's extension registers");
        let said = of_colors(colors, picture, pages);
        (said.into_iter())
            .map(|remark| {
                let content = Content::Label(remark.text);
                crate::panels::lines(r.text_tables(), &content).join("\n")
            })
            .collect()
    }

    fn own(description: &str) -> PictureProfile {
        PictureProfile::Own {
            description: Some(description.to_string()),
        }
    }

    /// The warning of a file's output intents, the used one that of the file's own choice.
    fn of_intents(intents: &[(&str, &str, Embedded)], used: bool) -> String {
        let pdf = intents_page_pdf(intents, "<< >>", "0 0 0 1 k 0 0 9 9 re f", Vec::new());
        let document = Document::open(pdf).expect("the file opens");
        let info = document.info(&Cancel::new());
        let sha256 = (document.intent_profile().and_then(Result::ok)).map(|own| own.sha256);
        let colors = info.print_colors(sha256.as_ref().filter(|_| used));
        let picture = if used {
            own("Any")
        } else {
            PictureProfile::BuiltIn(None)
        };
        let mut said = english(&colors.expect("for CMYK print"), &picture, 1);
        assert_eq!(said.len(), 1, "{said:?}");
        said.remove(0)
    }



    #[test]
    fn the_names_of_intents_are_told_apart_and_kept_short() {
        let of = |name: &str| Embedded::Profile(cmyk_profile(name));
        let press = || ("GTS_PDFX", "Custom", of("Press"));
        let differ = |rest: &str| format!("The output intents differ. Used: Press (PDF/X). {rest}");

        // A line break by its escape in the PDF, in an identifier the profile has no name before.
        let long = format!("News\\nprint {}", "x".repeat(190));
        let wanted = format!("Not used: News print {}… (PDF/A).", "x".repeat(69));
        assert_eq!(
            of_intents(&[press(), ("GTS_PDFA1", &long, of(""))], true),
            differ(&wanted)
        );
        let mut twin = cmyk_profile("Press");
        // The date of the header (ICC.1:2001-04, 6.1, bytes 24 to 35): other bytes under the same description.
        twin[35] = 1;
        let twin = Embedded::Profile(twin);
        assert_eq!(
            of_intents(&[press(), ("GTS_PDFA1", "Custom", twin)], true),
            differ("Not used: another profile of the same name (PDF/A).")
        );
        // The profile's description is empty, and the intent has neither a name nor `/S`.
        assert_eq!(
            of_intents(&[press(), ("", "", of(""))], true),
            differ("Not used: unnamed.")
        );

        let bare = ["A", "B", "C", "D", "E", "F"].map(|name| ("GTS_PDFX", name, Embedded::None));
        assert_eq!(
            of_intents(&bare, false),
            "The output intents differ, and none is used: A (PDF/X), B (PDF/X), C (PDF/X) … and 3 \
             more. Ink values are for ISO Coated v2 (built-in)."
        );
        // One condition twice is no other profile.
        let twice = [
            ("GTS_PDFX", "A", Embedded::None),
            ("GTS_PDFX", "B", Embedded::None),
            ("GTS_PDFA1", "A", Embedded::None),
        ];
        assert_eq!(
            of_intents(&twice, false),
            "The output intents differ, and none is used: A (PDF/X), B (PDF/X), A (PDF/A). Ink \
             values are for ISO Coated v2 (built-in)."
        );
    }



    #[test]
    fn the_pages_and_the_profile_of_converted_objects() {
        let colors = |whole| PrintColors {
            rgb: vec![[1, 1]],
            lab: Vec::new(),
            intents: None,
            whole,
        };
        let rest = "Their ink values are converted to Press; another program may give others.";
        for (pages, whole, on) in [
            (1, true, ""),
            (8, true, ": page 1"),
            (8, false, ": page 1 (not every page was read)"),
        ] {
            assert_eq!(
                english(&colors(whole), &own("Press"), pages),
                [format!("RGB objects in a CMYK file{on}. {rest}")]
            );
        }
        for (picture, name) in [
            (own(" "), "the output intent's profile"),
            (PictureProfile::BuiltIn(None), "ISO Coated v2 (built-in)"),
        ] {
            assert_eq!(
                english(&colors(true), &picture, 1),
                [format!(
                    "RGB objects in a CMYK file. {}",
                    rest.replace("Press", name)
                )]
            );
        }
    }
}
