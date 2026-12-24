//! What the maker of a made PDF says of it: the remarks of an
//! extension's `Made`, by level, errors first. The order and the limit are made once, as the answer
//! is taken ([`kept`]), so every reader of [`Session::remarks`] has them: Messages ([`messages`]),
//! the status line ([`Session::remarks_status`]), the sign at the page ([`worst`]) and the log
//! ([`count`]).

use ifpdf_view_extension as wire;
use ifpdf_view_extension::{Level, REMARKS_MAX, disturbs};

use crate::panels::WRONG_ICON;
use crate::session::{Session, WindowId};
use crate::{Content, Text, TextKey};

/// The heading of the remarks in Messages, by its text key: what the sign at the page opens
/// Messages at.
pub(crate) const REMARKS_TITLE: &str = "remarks-title";

/// A remark as View shows it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Remark {
    pub level: Level,
    pub text: Text,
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
/// triangle in the color of its level and the word of it; nothing where there are no remarks.
pub(crate) fn messages(remarks: &[Remark]) -> Vec<Content> {
    if remarks.is_empty() {
        return Vec::new();
    }
    let mut rows = vec![Content::Heading {
        text: key(REMARKS_TITLE),
        tip: None,
        right: None,
        button: None,
    }];
    for remark in remarks {
        let word = match remark.level {
            Level::Error => Some("remark-error"),
            Level::Warning => Some("remark-warning"),
            Level::Note => None,
        };
        rows.extend(word.map(|word| Content::Row {
            // The label says the word; the sign, a second time, would be read out twice.
            items: vec![
                Content::Mark {
                    icon: WRONG_ICON,
                    label: Text::Plain(String::new()),
                    level: remark.level,
                },
                Content::Label(key(word)),
            ],
            selected: false,
            dimmed: false,
            tooltip: None,
            run: None,
            context: None,
            tree: None,
            hover: None,
        }));
        rows.push(Content::Whole(remark.text.clone()));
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
