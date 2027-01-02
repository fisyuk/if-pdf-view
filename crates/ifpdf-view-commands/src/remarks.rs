//! The remarks about a file. What the maker of a made PDF says of it:
//! the remarks of an extension's `Made`, by level, errors first, known as the document opens. And of a
//! PDF no extension made, View's own warnings of the colors it converts,
//! known as its information arrives, after the first picture, and
//! fuller once its pages are walked, before them the one of a
//! profile that is not the file's ([`of_foreign`]) or of an output intent left out ([`of_left_out`]);
//! where that information was
//! not read, or not whole, a note says so ([`of_info`]), and a warning names the layers the file itself
//! keeps off, while they are not shown. The order
//! and the limit are made once, as the maker's answer is taken ([`kept`]), so every reader of
//! [`Session::remarks`] has them: Messages ([`messages`]), the status line
//! ([`Session::remarks_status`]), the sign at the page ([`worst`]) and the log ([`count`]), which tells
//! the maker's alone.

use std::collections::HashMap;

use ifpdf_view_document::info::{IntentData, Pages};
use ifpdf_view_document::{NotUsed, ObjectKind, PrintColors};
use ifpdf_view_drawing::{PageBoxes, PictureProfile};
use ifpdf_view_extension as wire;
use ifpdf_view_extension::{Level, PLACES_MAX, REMARKS_MAX};
use serde_json::json;

pub(crate) use ifpdf_program::clean::{undisturbed, undisturbed_lines};

use crate::error::{info_refused, refused_args};
use crate::panels::{WRONG_ICON, error_text, unread_words};
use crate::session::object_profiles::{ObjectProfile, PROFILES_USED};
use crate::session::objects::OBJECTS_VIEW;
use crate::session::omitted::at_least;
use crate::session::places::{buttons, remark_run, turn_note};
use crate::session::{Session, WindowId, meter};
use crate::view::apply;
use crate::{Content, InfoState, Invocation, PageRect, Text, TextKey, units};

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
    /// Whether it is the warning of the layers the file keeps off ([`of_kept_off`]), with a button that
    /// opens Objects.
    pub layers: bool,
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

/// A remark's text with its arguments and plain texts [`undisturbed`]: they are names out of a file.
/// The messages of the extension's own table stay as their author wrote them.
pub(crate) fn clean(text: wire::Text) -> wire::Text {
    match text {
        wire::Text::Key(key) => wire::Text::Key(key),
        wire::Text::Message { key, args } => wire::Text::Message {
            key,
            args: (args.into_iter())
                .map(|(name, value)| (name, undisturbed(value)))
                .collect(),
        },
        wire::Text::Plain(text) => wire::Text::Plain(undisturbed(text)),
        wire::Text::Join(texts) => wire::Text::Join(texts.into_iter().map(clean).collect()),
    }
}

/// The most characters of a name out of the file in a warning of [`of_colors`].
const NAME_MAX: usize = 80;
/// The most output intents a warning names beside the used one.
const INTENTS_MAX: usize = 3;

/// The most layers the warning of those the file keeps off names.
const NAMES_MAX: usize = 3;

/// The warnings of `colors`, of a document of `pages` pages drawn by `picture`: RGB, Lab, then the
/// output intents. None says anything of the file but what View does with it.
pub(crate) fn of_colors(
    colors: &PrintColors<'_>,
    picture: &PictureProfile,
    pages: usize,
) -> Vec<Remark> {
    // Of ink values, as every text here: by the profile the plates are made by.
    let picture = picture.of_plates();
    let converted = |id: &str, on: &[[u32; 2]], kinds: &[(ObjectKind, Pages)]| {
        (!on.is_empty()).then(|| {
            let mut parts = vec![key(id)];
            if !kinds.is_empty() {
                parts.extend([plain(": "), of_kinds(kinds, pages)]);
            } else if pages > 1 {
                parts.extend([plain(": "), units::pages(on, pages)]);
            }
            if pages > 1 && !colors.whole {
                parts.extend([plain(" "), key("colors-partly")]);
            }
            parts.extend([plain(". "), conversion(picture)]);
            Text::Join(parts)
        })
    };
    let texts = [
        converted("colors-rgb", &colors.rgb, &colors.rgb_kinds),
        converted("colors-lab", &colors.lab, &colors.lab_kinds),
        converted("colors-rgb-group", &colors.rgb_group, &[]),
        converted("colors-gray-group", &colors.gray_group, &[]),
        (colors.intents.as_ref())
            .map(|differing| intents(differing.used, &differing.others, picture)),
    ];
    texts.into_iter().flatten().map(warning).collect()
}

/// What tells that a document is seen through a profile an extension gave in place of the file's own,
/// and that its colors may no longer match by it.
pub(crate) struct Foreign {
    /// The text of the strip over the page.
    pub strip: Text,
    pub warning: Remark,
}

/// The strip and the warning of the profile called `given`, that of the file being called `own`.
pub(crate) fn of_foreign(given: &str, own: Option<&str>) -> Foreign {
    let given = named(given).unwrap_or_default();
    let own = own.and_then(named);
    let case = match &own {
        None => "unnamed",
        Some(own) if *own == given => "same",
        Some(_) => "named",
    };
    let start = Text::Message {
        key: TextKey::message("foreign-profile"),
        args: vec![
            ("case", case.to_string()),
            ("given", given.clone()),
            ("own", own.unwrap_or_default()),
        ],
    };
    let matter = Text::Message {
        key: TextKey::message("foreign-converted"),
        args: vec![("given", given)],
    };
    Foreign {
        strip: Text::Join(vec![start.clone(), plain(" "), key("foreign-colors")]),
        warning: warning(Text::Join(vec![start, plain(" "), matter])),
    }
}

/// Why a file's output intent is left out, where the fault is the file's or View's own bound: the
/// words of the drawer Document. None where the file has no CMYK profile inside itself.
pub(crate) fn left_out(reason: &NotUsed) -> Option<Text> {
    let id = match reason {
        NotUsed::Damaged => "info-unused-damaged",
        NotUsed::TooLarge => "info-unused-large",
        NotUsed::Class(_) => "info-unused-class",
        NotUsed::TooMany => "info-unused-many",
        NotUsed::NoIntent | NotUsed::NoProfile | NotUsed::External | NotUsed::Space(_) => {
            return None;
        }
    };
    Some(Text::Join(vec![key("info-unused"), plain(" "), key(id)]))
}

/// The warning that the file's output intent is left out, and by which profile `picture` is.
pub(crate) fn of_left_out(picture: &PictureProfile) -> Option<Remark> {
    let (file, previewed) = match picture {
        PictureProfile::Given { name, file, .. } => {
            let previewed = Text::Message {
                key: TextKey::message("intent-previewed"),
                args: vec![("profile", named(name).unwrap_or_default())],
            };
            (&**file, previewed)
        }
        file => (file, key("intent-previewed-built-in")),
    };
    let PictureProfile::BuiltIn(Some(reason)) = file else {
        return None;
    };
    let said = Text::Join(vec![left_out(reason)?, plain(". "), previewed]);
    Some(warning(said))
}

fn warning(text: Text) -> Remark {
    Remark {
        level: Level::Warning,
        text,
        places: Vec::new(),
        more: false,
        asks: false,
        layers: false,
    }
}

/// The most lists of pages a warning gives its kinds of objects by.
const LISTS_MAX: usize = 2;

/// The kinds of objects with their pages, those of the same pages together: "images, text (pages 3,
/// 7); fills and strokes (page 1)". With more lists of pages than [`LISTS_MAX`] all the kinds, then
/// the pages of all; in a document of one page no pages.
fn of_kinds(kinds: &[(ObjectKind, Pages)], count: usize) -> Text {
    let mut lists: Vec<(Vec<ObjectKind>, Pages)> = Vec::new();
    for (kind, pages) in kinds {
        match lists.iter_mut().find(|(_, on)| on == pages) {
            Some((of, _)) => of.push(*kind),
            None => lists.push((vec![*kind], pages.clone())),
        }
    }
    if lists.len() > LISTS_MAX {
        let pages = kinds.iter().flat_map(|(_, pages)| pages.iter().copied());
        lists = vec![(
            kinds.iter().map(|(kind, _)| *kind).collect(),
            pages.collect(),
        )];
    }
    let mut parts = Vec::new();
    for (index, (of, pages)) in lists.into_iter().enumerate() {
        if index > 0 {
            parts.push(plain("; "));
        }
        for (index, kind) in of.into_iter().enumerate() {
            if index > 0 {
                parts.push(plain(", "));
            }
            parts.push(key(match kind {
                ObjectKind::Image => "colors-kind-image",
                ObjectKind::InlineImage => "colors-kind-inline",
                ObjectKind::Text => "colors-kind-text",
                ObjectKind::Path => "colors-kind-path",
                ObjectKind::Shading => "colors-kind-shading",
            }));
        }
        if count > 1 {
            parts.extend([plain(" ("), units::pages(&pages, count), plain(")")]);
        }
    }
    Text::Join(parts)
}

/// The warnings of the embedded profiles of CMYK objects that convert them, one a profile,
/// of a document of `pages` pages drawn by
/// `picture`.
pub(crate) fn of_profiles(
    profiles: &[ObjectProfile],
    picture: &PictureProfile,
    pages: usize,
) -> Vec<Remark> {
    let picture = picture.of_plates();
    let text = |of: &ObjectProfile| {
        let all = pages > 1 && of.pages.first() == Some(&[1, u32::try_from(pages).ok()?]);
        let one = matches!(of.pages.as_slice(), [[first, last]] if first == last);
        let count = match (all, one) {
            (true, _) => "all",
            (false, true) => "page",
            (false, false) => "pages",
        };
        // What the information does not name is known by the walk of the pages or by the engine's
        // answer alone: not what uses it, and by the latter not its bytes either.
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
            layers: false,
        })
        .collect()
}

/// The warning of the embedded profiles that were not read, of the pages `on` of `pages`; none where
/// all were.
fn of_unread(on: &[[u32; 2]], pages: usize) -> Option<Remark> {
    let all = pages > 1 && on.first() == Some(&[1, u32::try_from(pages).ok()?]);
    let mut parts = match on {
        [] => return None,
        _ if all => vec![key("profiles-uses-all")],
        [[first, last]] if first == last => vec![key("profiles-uses-page")],
        _ => vec![key("profiles-uses-pages")],
    };
    if !all {
        parts.extend([plain(" "), units::page_numbers(on)]);
    }
    parts.extend([plain(" "), key("profiles-unread")]);
    Some(Remark {
        level: Level::Warning,
        text: Text::Join(parts),
        places: Vec::new(),
        more: false,
        asks: false,
        layers: false,
    })
}

/// Samples of 255 in whole percent.
fn percents(samples: [u8; 4]) -> [u32; 4] {
    samples.map(|sample| (u32::from(sample) * 100 + 127) / 255)
}

/// The simulation profile in a sentence on a profile of an object called `object`, by its name in
/// the drawer Document; one of the very same name says so.
fn simulation(picture: &PictureProfile, object: Option<&str>) -> Text {
    let (name, same) = match picture {
        PictureProfile::Own { description } => (description.as_deref(), "profiles-same-name"),
        PictureProfile::Given { name, .. } => (Some(name.as_str()), "profiles-same-name-given"),
        PictureProfile::BuiltIn(_) => return key("info-simulation-built-in"),
    };
    match name.and_then(named) {
        Some(name) if object == Some(&*name) => Text::Message {
            key: TextKey::message(same),
            args: vec![("profile", name)],
        },
        Some(name) => Text::Plain(name),
        None => key("profiles-unnamed"),
    }
}

/// To what the ink values are converted, by the profile's name in the drawer Document.
fn conversion(picture: &PictureProfile) -> Text {
    let name = match picture {
        PictureProfile::Own { description } => description.as_deref(),
        PictureProfile::Given { name, .. } => Some(name.as_str()),
        PictureProfile::BuiltIn(_) => return key("colors-converted-built-in"),
    };
    match name.and_then(named) {
        Some(name) => Text::Message {
            key: TextKey::message("colors-converted"),
            args: vec![("profile", name)],
        },
        None => key("colors-converted-unnamed"),
    }
}

/// The warning of output intents that differ: the used one and the others, or that none is used and
/// for which profile, that of `picture`, the ink values are then.
fn intents(used: Option<&IntentData>, others: &[&IntentData], picture: &PictureProfile) -> Text {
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
        let values = match picture {
            PictureProfile::Given { name, .. } => Text::Message {
                key: TextKey::message("intents-given"),
                args: vec![("profile", named(name).unwrap_or_default())],
            },
            _ => key("intents-built-in"),
        };
        parts.extend([plain(" "), values]);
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
pub(crate) fn named(name: &str) -> Option<String> {
    let name = undisturbed(name.to_string());
    let name = name.trim();
    let mut cut: String = name.chars().take(NAME_MAX).collect();
    if cut.len() < name.len() {
        cut.push('…');
    }
    (!cut.is_empty()).then_some(cut)
}

/// The note that the file's information was not read, or not whole, in the words of the Document
/// drawer; none while it is read, and of one read whole.
fn of_info(state: &InfoState) -> Option<Remark> {
    let text = match state {
        InfoState::Reading => return None,
        InfoState::Failed(error) => error_text(error),
        InfoState::Ready(info) => match (&info.report, &info.intents_refused) {
            (Err(refused), _) => error_text(&info_refused(refused)),
            (Ok(_), refused) => {
                let intents = || {
                    let words = Text::Message {
                        key: TextKey::message("info-refused"),
                        args: refused_args(refused.as_ref()?),
                    };
                    Some(Text::Join(vec![key("info-intent"), plain(": "), words]))
                };
                let partly = || info.gaps().next().map(|_| key("info-partly"));
                (unread_words(info.unread()).or_else(partly)).or_else(intents)?
            }
        },
    };
    Some(Remark {
        level: Level::Note,
        text,
        places: Vec::new(),
        more: false,
        asks: false,
        layers: false,
    })
}

/// The warning of the layers the file itself keeps off, by their names
/// and their ids: [`NAMES_MAX`] of them named, one of a blank name by its id, with the `pages` of all, where
/// known, in a document of `count` pages when it has several.
pub(crate) fn of_kept_off(
    layers: &[(&str, String)],
    pages: Option<&[[u32; 2]]>,
    count: usize,
) -> Remark {
    let of_number = |id| Text::Message {
        key: TextKey::message(id),
        args: vec![("number", layers.len().to_string())],
    };
    let mut parts = vec![of_number("layers-kept-off")];
    for (index, (name, id)) in layers.iter().take(NAMES_MAX).enumerate() {
        parts.push(plain(if index > 0 { ", " } else { " " }));
        parts.push(Text::Message {
            key: TextKey::message("layers-kept-off-name"),
            args: vec![("layer", named(name).unwrap_or_else(|| id.clone()))],
        });
    }
    let more = layers.len().saturating_sub(NAMES_MAX);
    if more > 0 {
        parts.push(plain(" "));
        parts.push(Text::Message {
            key: TextKey::message("info-more"),
            args: vec![("n", more.to_string())],
        });
    }
    if let Some(pages) = pages.filter(|_| count > 1) {
        parts.extend([plain(" ("), units::pages(pages, count), plain(")")]);
    }
    parts.extend([plain(". "), of_number("layers-kept-off-why")]);
    Remark {
        level: Level::Warning,
        text: Text::Join(parts),
        places: Vec::new(),
        more: false,
        asks: false,
        layers: true,
    }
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
/// its index and its place in turn, says which of them is shown, and has the buttons of a
/// place under its text ([`buttons`]), `near` as the window is. That of the layers the file keeps off
/// has its button under its text at all times.
pub(crate) fn messages<'a>(
    remarks: impl IntoIterator<Item = &'a Remark>,
    turn: Option<(usize, usize)>,
    near: bool,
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
        let run = (remark.asks || !remark.places.is_empty()).then(|| remark_run(index + 1));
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
        rows.extend(turn.zip(run).and_then(|((_, at), run)| {
            let places = (&remark.places[..], remark.more);
            buttons(at, places, near, &run)
        }));
        rows.extend(remark.layers.then(|| Content::Button {
            label: key("layers-kept-off-open"),
            run: Invocation {
                id: OBJECTS_VIEW.to_string(),
                settings: json!({ "view": "structure" }),
            },
            enabled: true,
            tip: None,
        }));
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
    /// The warnings of the embedded profiles that convert CMYK objects in `window`, then of those that
    /// may.
    pub(crate) fn profile_remarks(&self, window: WindowId) -> Vec<Remark> {
        let converting = self.converting(window);
        let id = self.view(window).and_then(crate::View::document);
        let Some(picture) = id.and_then(|id| self.picture_profile(id)) else {
            return Vec::new();
        };
        let pages = self.view(window).map_or(0, crate::View::pages);
        let mut remarks = of_profiles(converting, picture, pages);
        remarks.extend(of_unread(self.unread_profiles(window), pages));
        remarks
    }

    /// The note on the information of the file `window` shows ([`of_info`]).
    fn info_remark(&self, window: WindowId) -> Option<Remark> {
        let id = self.view(window).and_then(crate::View::document)?;
        of_info(self.file_info(id)?)
    }

    /// The warning of the layers the file of `window` keeps off ([`of_kept_off`]).
    fn kept_off_remark(&self, window: WindowId) -> Option<Remark> {
        let (layers, off) = self.layers_kept_off(window)?;
        let of = |item: &usize| {
            let name = layers
                .items
                .get(*item)
                .and_then(|layer| layer.name.as_deref());
            (name.unwrap_or_default(), layers.id_text(*item))
        };
        let named: Vec<_> = off.iter().map(of).collect();
        let count = self.view(window).map_or(0, crate::View::pages);
        Some(of_kept_off(&named, layers.pages_of(&off).as_deref(), count))
    }

    /// Every remark of `window` in the order of Messages, which numbers them: those about the file,
    /// the note on its information, the warning of the layers it keeps off, those of the profiles; and whether there are any of the last.
    pub(crate) fn listed_remarks(&self, window: WindowId) -> (Vec<Remark>, bool) {
        let profiles = self.profile_remarks(window);
        let of_profiles = !profiles.is_empty();
        let mut remarks = self.remarks(window).to_vec();
        remarks.extend(self.info_remark(window));
        remarks.extend(self.kept_off_remark(window));
        remarks.extend(profiles);
        (remarks, of_profiles)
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
    use ifpdf_view_document::testing::{
        Embedded, Jp2Color, cmyk_profile, form, intents_page_pdf, jpeg2000, objects_pages_pdf,
    };
    use ifpdf_view_document::{ColorFacts, Document, WalkEnd, WalkStop};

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
        let picture = if used {
            own("Any")
        } else {
            PictureProfile::BuiltIn(None)
        };
        of_intents_by(intents, &picture)
    }

    /// The same, the pictures drawn by `picture`.
    fn of_intents_by(intents: &[(&str, &str, Embedded)], picture: &PictureProfile) -> String {
        let used = matches!(picture, PictureProfile::Own { .. });
        let pdf = intents_page_pdf(intents, "<< >>", "0 0 0 1 k 0 0 9 9 re f", Vec::new());
        let document = Document::open(pdf).expect("the file opens");
        let info = document.info(&Cancel::new());
        let sha256 = (document.intent_profile().and_then(Result::ok)).map(|own| own.sha256);
        let colors = info.print_colors(sha256.as_ref().filter(|_| used), None);
        let mut said = english(&colors.expect("for CMYK print"), picture, 1);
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
        // None is used under a profile an extension gave: the values are for that one.
        let given = PictureProfile::Given {
            name: "Press 7, coated".to_string(),
            picture_alone: false,
            file: Box::new(PictureProfile::BuiltIn(None)),
        };
        assert_eq!(
            of_intents_by(&bare[..2], &given),
            "The output intents differ, and none is used: A (PDF/X), B (PDF/X). Ink values are for \
             Press 7, coated."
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
            whole,
            ..of_rgb(vec![[1, 1]], Vec::new())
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

    /// The facts of RGB objects alone.
    fn of_rgb(rgb: Pages, rgb_kinds: Vec<(ObjectKind, Pages)>) -> PrintColors<'static> {
        PrintColors {
            rgb,
            lab: Vec::new(),
            rgb_kinds,
            lab_kinds: Vec::new(),
            rgb_group: Vec::new(),
            gray_group: Vec::new(),
            profiled_gray: false,
            intents: None,
            whole: true,
        }
    }

    /// the kinds by their pages, and no list told by half.
    #[test]
    fn the_kinds_of_converted_objects_by_their_pages() {
        use ObjectKind::{Image, InlineImage, Path, Shading, Text};
        let page = |page: u32| vec![[page, page]];
        let rest = "Their ink values are converted to Press; another program may give others.";
        for (kinds, count, whole, on) in [
            (
                vec![(Image, page(1)), (Text, page(1))],
                1,
                true,
                "images, text",
            ),
            (
                vec![(InlineImage, page(3))],
                8,
                true,
                "inline images (page 3)",
            ),
            (
                vec![
                    (Image, vec![[3, 3], [7, 7]]),
                    (Text, vec![[3, 3], [7, 7]]),
                    (Path, page(1)),
                ],
                8,
                true,
                "images, text (pages 3, 7); fills and strokes (page 1)",
            ),
            (
                vec![
                    (Image, page(1)),
                    (Text, vec![[1, 5]]),
                    (Shading, vec![[4, 7]]),
                ],
                8,
                true,
                "images, text, shadings (pages 1–7)",
            ),
            (
                vec![(Image, page(1)), (Text, page(2))],
                8,
                false,
                "images (page 1); text (page 2) (not every page was read)",
            ),
        ] {
            let pages = kinds.iter().flat_map(|(_, pages)| pages.clone()).collect();
            let colors = PrintColors {
                whole,
                ..of_rgb(pages, kinds)
            };
            assert_eq!(
                english(&colors, &own("Press"), count),
                [format!("RGB objects in a CMYK file: {on}. {rest}")]
            );
        }

        // Of pages 1 and 2 with RGB the walk could not read the second.
        let page = |paint: &str| ["", "<< >>", paint].map(String::from);
        let rgb = page("0 0 0 1 k 60 0 9 9 re f 1 0 0 rg 0 0 9 9 re f");
        let pages = [rgb.clone(), rgb, page("0 0 0 1 k 60 0 9 9 re f")];
        let pdf = objects_pages_pdf("", Vec::new(), &pages);
        let sentence = |on| vec![format!("RGB objects in a CMYK file: {on}. {rest}")];
        assert_eq!(
            walked(pdf.clone(), None),
            sentence("fills and strokes (pages 1–2)")
        );
        assert_eq!(walked(pdf, Some(2)), sentence("pages 1–2"));
    }

    /// The warnings of `pdf` drawn by "Press" once its pages are walked, the page `refused` not read.
    fn walked(pdf: Vec<u8>, refused: Option<u32>) -> Vec<String> {
        let document = Document::open(pdf).expect("the file opens");
        let info = document.info(&Cancel::new());
        let walk = document.color_walk(&info).expect("a report");
        let ended = std::sync::Mutex::new(Vec::new());
        walk.walk(walk.chosen(), 1, &WalkStop::default(), &|page, end| {
            let end = if Some(page) == refused {
                WalkEnd::Refused
            } else {
                end
            };
            ended.lock().expect("no panic").push((page, end));
        });
        let ended = ended.into_inner().expect("no panic");
        let facts = ColorFacts::of(ended.iter().map(|(page, end)| (*page, end)));
        let colors = info.print_colors(None, Some(&facts));
        colors.map_or_else(Vec::new, |colors| {
            english(&colors, &own("Press"), document.page_count())
        })
    }

    /// the sentences of the groups after those of RGB and Lab and before the output intents'; one
    /// for gray alone in an RGB group, none in a file not meant for CMYK print. An image whose
    /// space its own data tell has its kind too.
    #[test]
    fn the_groups_and_the_images_of_the_walk() {
        let ends = "Their ink values are converted to Press; another program may give others.";
        let bare = ["A", "B"].map(|name| ("GTS_PDFX", name, Embedded::None));
        let pdf = intents_page_pdf(&bare, "<< >>", "0 0 0 1 k 0 0 9 9 re f", Vec::new());
        let document = Document::open(pdf).expect("the file opens");
        let info = document.info(&Cancel::new());
        let intents = info
            .print_colors(None, None)
            .expect("for CMYK print")
            .intents;
        let colors = PrintColors {
            lab: vec![[2, 2]],
            rgb_group: vec![[3, 3], [5, 5]],
            gray_group: vec![[4, 4]],
            intents,
            ..of_rgb(vec![[1, 1]], Vec::new())
        };
        let said = english(&colors, &own("Press"), 8);
        let firsts = said
            .iter()
            .map(|text| text.split(". ").next().expect("a sentence"));
        assert_eq!(
            firsts.collect::<Vec<_>>(),
            [
                "RGB objects in a CMYK file: page 1",
                "Lab objects in a CMYK file: page 2",
                "CMYK or gray objects in an RGB transparency group: pages 3, 5",
                "CMYK objects in a gray transparency group: page 4",
                "The output intents differ, and none is used: A (PDF/X), B (PDF/X)",
            ]
        );

        let group = || {
            form(
                "/Group << /S /Transparency /I true /CS /DeviceRGB >>",
                "<< >>",
                "0 g 0 0 50 50 re f",
            )
        };
        let image = |space| jpeg2000(3, &Jp2Color::Enumerated(space), 0);
        let cmyk = jpeg2000(4, &Jp2Color::Enumerated(12), 0);
        let resources = "<< /XObject << /X 3 0 R >> >>";
        let of_page = "/Group << /S /Transparency /CS /DeviceRGB >>";
        let rgb = format!("RGB objects in a CMYK file: images. {ends}");
        let rows = [
            (
                "gray in an RGB group",
                ("", "0 0 0 1 k 60 0 9 9 re f /X Do", group()),
                vec![format!(
                    "CMYK or gray objects in an RGB transparency group. {ends}"
                )],
            ),
            (
                "gray on a page of RGB, not for CMYK print",
                (of_page, "0 g 60 0 9 9 re f 1 0 0 rg 0 0 9 9 re f", group()),
                Vec::new(),
            ),
            (
                "an RGB image",
                (
                    "",
                    "0 0 0 1 k 60 0 9 9 re f q 9 0 0 9 0 0 cm /X Do Q",
                    image(16),
                ),
                vec![rgb],
            ),
            (
                "a CMYK image beside RGB",
                ("", "1 0 0 rg 60 0 9 9 re f q 9 0 0 9 0 0 cm /X Do Q", cmyk),
                vec![format!(
                    "RGB objects in a CMYK file: fills and strokes. {ends}"
                )],
            ),
        ];
        for (what, (entries, content, object), wanted) in rows {
            let page = [entries, resources, content].map(String::from);
            assert_eq!(
                walked(objects_pages_pdf("", vec![object], &[page]), None),
                wanted,
                "{what}"
            );
        }
    }
}
