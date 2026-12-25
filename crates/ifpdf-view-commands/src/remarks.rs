//! What the maker of a made PDF says of it: the remarks of an
//! extension's `Made`, by level, errors first. The order and the limit are made once, as the answer
//! is taken ([`kept`]), so every reader of [`Session::remarks`] has them: Messages ([`messages`]),
//! the status line ([`Session::remarks_status`]), the sign at the page ([`worst`]) and the log
//! ([`count`]).

use std::collections::HashMap;

use ifpdf_view_drawing::PageBoxes;
use ifpdf_view_extension as wire;
use ifpdf_view_extension::{Level, PLACES_MAX, REMARKS_MAX, disturbs};
use serde_json::json;

use crate::panels::WRONG_ICON;
use crate::session::omitted::at_least;
use crate::session::places::{REMARKS_SHOW, turn_note};
use crate::session::{Session, WindowId, meter};
use crate::view::apply;
use crate::{Content, Invocation, PageRect, Text, TextKey};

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

/// The rows of Messages: a heading, then each text whole, an error's and a warning's under the
/// triangle in the color of its level and the word of it; nothing where there are no remarks. One with
/// places runs `remarks.show`, a press on its text too, and has their number; the open one, `turn`, by
/// its index and its place in turn, says which of them is shown.
pub(crate) fn messages(remarks: &[Remark], turn: Option<(usize, usize)>) -> Vec<Content> {
    if remarks.is_empty() {
        return Vec::new();
    }
    let mut rows = vec![Content::Heading {
        text: key(REMARKS_TITLE),
        tip: None,
        right: None,
        button: None,
    }];
    for (index, remark) in remarks.iter().enumerate() {
        let run = (!remark.places.is_empty()).then(|| Invocation {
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
            Level::Note => None,
        };
        rows.extend(word.map(|word| {
            // The label says the word; the sign, a second time, would be read out twice.
            let mut items = vec![
                Content::Mark {
                    icon: WRONG_ICON,
                    label: Text::Plain(String::new()),
                    level: remark.level,
                },
                Content::Label(key(word)),
            ];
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

impl Session {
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
