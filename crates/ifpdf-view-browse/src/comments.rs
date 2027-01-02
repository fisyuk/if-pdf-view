//! The Comments drawer, the built-in extension `view.comments`: the
//! comments of the file as blocks, each its number and author, its text and a gray line of its date,
//! status and replies; on the page the same number at the top left corner of each comment's place, as
//! shown, and a frame round the one chosen. View's job reads the file ([`CommentsAsk`]); the
//! extension shows what it is told and holds, by window, which comment is chosen and which run of
//! the list shows. The comments of the FDF and XFDF files beside the PDF
//! go on behind the PDF's own, each file's under a heading.

use std::collections::HashMap;
use std::sync::Arc;

use ifpdf_view_extension::{
    Answer, CommandDecl, Content, Declaration, Effect, Failure, Guest, Invocation, Mark, Menu,
    MenuPlace, Native, PanelDecl, PanelFace, PanelPlace, Query, Reach, Request, Response, Shape,
    Shows, Space, Style, Text, apply, cut_reason, disturbs, kinds,
};
use serde_json::{Value, json};

use crate::ask::{
    CommentsAsk, CommentsRefused, CommentsRefusedAsk, CommentsTold, FileBeside, FileComment,
    FileComments, FileRefused, FileStatus, FileVersion, Written,
};
use crate::document::refused_args;
use crate::{TREE_CAP, about, out_of_place, shows};

/// The drawer's id, its extension's too.
pub const COMMENTS: &str = "view.comments";
/// Chooses a comment and shows its place.
const SHOW: &str = "comments.show";
/// Shows the run of the list with a comment in it.
const FROM: &str = "comments.from";
/// Shows or hides the comments on the page, their numbers and the frame.
const ON_PAGE: &str = "comments.on.page";
/// Gives the comments as data.
const LIST: &str = "comments.list";

/// The corner of a sheet with a numbered disk on it.
const ICON: &str =
    "M8.5 3A5.5 5.5 0 1 1 8.5 14A5.5 5.5 0 1 1 8.5 3M7.2 7L8.9 5.8V11.2M16.5 5H21V21H6V16.5";

/// The numbers and the frame: a blue disk is a measured point.
const COLOR: [u8; 3] = [0x7a, 0x4f, 0xb5];

// What the drawer and the page show at most, for both are made anew at each move of the pointer.
// Should one take over 1 ms of a move: 25 for `RUN` with 4,000 for `CHOSEN_SHOWN`, and 500 or else
// 200 for `NUMBERED`.

/// The comments of one run of the list, and the statuses told of a file beside the PDF.
const RUN: usize = TREE_CAP;
/// The numbers on a page, the chosen comment's always over them. As many as are listed of one file
/// at most.
const NUMBERED: usize = 5_000;
/// The most characters of a comment's text in the list.
const TEXT_SHOWN: usize = 300;
/// The most characters of the chosen comment, its text and its replies together.
const CHOSEN_SHOWN: usize = 10_000;
/// The most ranges of pages the line on what was not read names.
const RANGES: usize = 20;

/// What a window has chosen, with the document it is of.
#[derive(Clone, Copy, Default)]
struct Chosen {
    document: u64,
    /// The comment chosen, from 1.
    n: Option<usize>,
    /// The first comment of the run shown, from 0.
    first: usize,
    /// The reading of the files beside the PDF the comment was chosen in.
    reading: u64,
}

/// The guest.
#[derive(Default)]
pub struct CommentsDrawer {
    windows: HashMap<u64, Chosen>,
}

fn key(id: &str) -> Text {
    Text::Key(id.to_string())
}

fn plain(text: impl Into<String>) -> Text {
    Text::Plain(text.into())
}

fn count(key: &str, n: usize) -> Text {
    Text::message(key, vec![("n", n.to_string())])
}

fn run(id: &str, settings: Value) -> Invocation {
    Invocation {
        id: id.to_string(),
        settings,
    }
}

/// The first comment of the run that holds the one at `index`.
fn run_of(index: usize) -> usize {
    index / RUN * RUN
}

/// What the session knows of the comments of the window's document; none with no document, and
/// before its reading began.
fn told(reach: &mut dyn Reach, window: u64) -> Result<Option<CommentsTold>, Failure> {
    match reach.ask(Query::Native(Native::new(CommentsAsk(window))))? {
        Answer::Native(answer) => (answer.of::<Option<CommentsTold>>().cloned())
            .ok_or_else(|| out_of_place(COMMENTS, "comments")),
        _ => Err(out_of_place(COMMENTS, "comments")),
    }
}

/// Why the comments of the page shown cannot be drawn, if they cannot.
fn refused(reach: &mut dyn Reach, window: u64) -> Result<Option<CommentsRefused>, Failure> {
    match reach.ask(Query::Native(Native::new(CommentsRefusedAsk(window))))? {
        Answer::Native(answer) => (answer.of::<Option<CommentsRefused>>().cloned())
            .ok_or_else(|| out_of_place(COMMENTS, "refused comments")),
        _ => Err(out_of_place(COMMENTS, "refused comments")),
    }
}

/// Whether the comments, their numbers and the frame stand on the page by the extension's kept
/// settings: they do until a person hides them. The session draws the comments by it too.
pub fn comments_on_page(kept: Option<&Value>) -> bool {
    kept.and_then(|kept| kept.get("on_page")) != Some(&Value::Bool(false))
}

/// [`comments_on_page`] as it is now.
fn on_page(reach: &mut dyn Reach) -> Result<bool, Failure> {
    match reach.ask(Query::Settings)? {
        Answer::Settings(kept) => Ok(comments_on_page(Some(&kept))),
        _ => Err(out_of_place(COMMENTS, "settings")),
    }
}

/// Whether the window has a document.
fn has_document(reach: &mut dyn Reach, window: u64) -> Result<bool, Failure> {
    match reach.ask(Query::Name { window })? {
        Answer::Name(name) => Ok(name.is_some()),
        _ => Err(out_of_place(COMMENTS, "name")),
    }
}

/// A name out of the file, on one line; none where nothing of it can be seen.
fn name(name: Option<&String>) -> Option<String> {
    let shown = cut_reason(name?);
    (!shown.trim().is_empty()).then_some(shown)
}

fn author(author: Option<&String>) -> Text {
    name(author).map_or_else(|| key("comments-no-author"), plain)
}

/// The first `limit` characters of a comment's text, "…" after them where it has more: its line
/// breaks kept, a tab a space, the other characters that disturb a text left out. With how many
/// there are.
fn words(text: &str, limit: usize) -> (String, usize) {
    let mut out = String::new();
    let mut taken = 0;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let c = match c {
            '\r' => {
                chars.next_if_eq(&'\n');
                '\n'
            }
            '\t' => ' ',
            '\n' => '\n',
            c if disturbs(c) => continue,
            c => c,
        };
        if taken == limit {
            out.push('…');
            break;
        }
        out.push(c);
        taken += 1;
    }
    (out, taken)
}

/// Parts of one gray line: "2026-12-26 14:02 · Accepted: Mark T.".
fn dotted(parts: Vec<Text>) -> Text {
    let mut line = Vec::new();
    for part in parts {
        if !line.is_empty() {
            line.push(plain(" · "));
        }
        line.push(part);
    }
    Text::Join(line)
}

fn date(date: &Written) -> Text {
    let date = match date {
        Written::Date(date) => date,
        Written::Words(words) => return plain(cut_reason(words)),
    };
    let two = |n: u8| format!("{n:02}");
    Text::message(
        "comments-date",
        vec![
            ("year", format!("{:04}", date.year)),
            ("month", two(date.month)),
            ("day", two(date.day)),
            ("hour", two(date.hour)),
            ("minute", two(date.minute)),
        ],
    )
}

/// "Accepted: Mark T.", the state alone where nobody is named.
fn status(status: &FileStatus) -> Text {
    let state = key(&format!("comments-status-{}", status.state));
    match name(status.author.as_ref()) {
        Some(who) => Text::Join(vec![state, plain(": "), plain(who)]),
        None => state,
    }
}

/// What a comment without words shows in their place: what it holds, else its kind.
fn wordless(comment: &FileComment) -> Text {
    held(comment).unwrap_or_else(|| key(&format!("comments-kind-{}", comment.kind)))
}

/// The line on what a comment holds and View does not open.
fn held(comment: &FileComment) -> Option<Text> {
    let sound = || (comment.kind == "sound").then(|| key("comments-sound"));
    name(comment.attachment.as_ref())
        .map(|name| Text::message("comments-attachment", vec![("name", name)]))
        .or_else(sound)
}

/// A button that shows the run of the list the comment `n` is in, `hidden` how many stand there.
fn more(hidden: usize, n: usize) -> Content {
    Content::Button {
        label: count("info-more", hidden),
        run: run(FROM, json!({ "n": n })),
        enabled: true,
        tip: None,
    }
}

/// The block of the comment at `index`: its row, its text under it and the gray line; of the chosen
/// one the place of other extensions' buttons and its replies too.
fn block(comment: &FileComment, index: usize, pages: bool, chosen: bool, rows: &mut Vec<Content>) {
    let n = index + 1;
    let go = run(SHOW, json!({ "n": n }));
    let head = Text::Join(vec![
        plain(format!("{n}\u{2002}")),
        author(comment.author.as_ref()),
    ]);
    let mut items = vec![Content::Label(head)];
    if pages {
        let page = vec![("page", comment.page.to_string())];
        items.push(Content::Note(Text::message("comments-page", page)));
    }
    let row = kinds::Row {
        items,
        selected: chosen,
        run: Some(go.clone()),
        ..Default::default()
    };
    rows.push(row.into());
    let limit = if chosen { CHOSEN_SHOWN } else { TEXT_SHOWN };
    let (shown, taken) = words(&comment.text, limit);
    let empty = shown.trim().is_empty();
    rows.push(Content::Under {
        text: if empty {
            wordless(comment)
        } else {
            plain(shown)
        },
        run: go.clone(),
    });
    let to = comment.reply_to.map(|to| count("comments-reply-to", to));
    rows.extend(to.map(Content::Note));
    let mut parts: Vec<Text> = comment.date.as_ref().map(date).into_iter().collect();
    parts.extend(comment.status.as_ref().map(status));
    if !chosen && !comment.replies.is_empty() {
        parts.push(count("comments-replies", comment.replies.len()));
    }
    // What the words have not said yet.
    if !empty {
        rows.extend(held(comment).map(Content::Note));
    }
    if !parts.is_empty() {
        rows.push(Content::Note(dotted(parts)));
    }
    if !chosen {
        return;
    }
    rows.push(Content::CommentButtons(n));
    let mut left = CHOSEN_SHOWN - taken;
    let mut said = 0;
    for reply in comment.replies.iter().take(TREE_CAP) {
        if left == 0 {
            break;
        }
        let mut parts = vec![author(reply.author.as_ref())];
        parts.extend(reply.date.as_ref().map(date));
        rows.push(Content::Note(dotted(parts)));
        let (shown, taken) = words(&reply.text, left);
        left -= taken;
        said += 1;
        rows.push(Content::Under {
            text: if shown.trim().is_empty() {
                key(&format!("comments-kind-{}", reply.kind))
            } else {
                plain(shown)
            },
            run: go.clone(),
        });
    }
    if comment.replies.len() > said {
        let hidden = comment.replies.len() - said;
        rows.push(Content::Note(count("info-more", hidden)));
    }
}

/// The lines over the list on the PDF's own comments: what of them prints, where they are cut, what
/// could not be read.
fn heads(comments: &FileComments, rows: &mut Vec<Content>) {
    let all = comments.own;
    let own = comments.items.iter().take(all);
    let print = own.filter(|item| item.prints).count();
    if print > 0 {
        let args = vec![("number", print.to_string()), ("all", all.to_string())];
        let id = if print == all {
            "comments-print-all"
        } else {
            "comments-print"
        };
        rows.push(Content::Note(Text::message(id, args)));
    }
    if comments.cut {
        rows.push(Content::Note(count("comments-cut", all)));
    }
    if comments.unread > 0 {
        rows.push(Content::Note(count("comments-unread", comments.unread)));
    }
    if !comments.unread_pages.is_empty() {
        let mut list: Vec<String> = (comments.unread_pages.iter().take(RANGES))
            .map(|[first, last]| {
                if first == last {
                    first.to_string()
                } else {
                    format!("{first}–{last}")
                }
            })
            .collect();
        if comments.unread_pages.len() > RANGES {
            list.push("…".to_string());
        }
        let list = vec![("list", list.join(", "))];
        rows.push(Content::Note(Text::message("comments-unread-pages", list)));
    }
}

/// The files beside the PDF, each with the index of its first comment.
fn files(comments: &FileComments) -> impl Iterator<Item = (usize, &FileBeside)> {
    comments.files.iter().scan(comments.own, |next, file| {
        let start = *next;
        *next += file.comments;
        Some((start, file))
    })
}

fn heading(file: &FileBeside) -> Text {
    let name = vec![("name", cut_reason(&file.name))];
    Text::message("comments-file", name)
}

/// The heading of a file beside the PDF and what is to be said of the file.
fn file_head(file: &FileBeside, rows: &mut Vec<Content>) {
    // A label, which gives a name longer than the drawer is wide whole in its tooltip; a heading of
    // an extension is cut without a sign.
    rows.push(Content::Label(heading(file)));
    let mut lines = Vec::new();
    match file.version {
        FileVersion::Other => lines.push(key("comments-file-version")),
        FileVersion::OtherPdf => lines.push(key("comments-file-other")),
        FileVersion::Same | FileVersion::Unknown => {}
    }
    if file.comments > 0 {
        lines.push(key("comments-file-numbers"));
    }
    // The drawer shows none for a reply, of the PDF's own neither.
    let shown = (file.statuses.iter()).filter(|given| given.reply.is_none());
    let mut others = file.statuses_unplaced + file.statuses.len();
    for given in shown.take(RUN) {
        others -= 1;
        let given_by = FileStatus {
            state: given.state,
            author: given.author.clone(),
        };
        let parts = vec![
            count("comments-file-status", given.comment),
            status(&given_by),
        ];
        lines.push(dotted(parts));
    }
    let counts = [
        ("comments-file-statuses", others),
        ("comments-file-repeated", file.repeated),
        ("comments-file-elsewhere", file.elsewhere),
        ("comments-unread", file.unread),
    ];
    let counts = counts.into_iter().filter(|(_, n)| *n > 0);
    lines.extend(counts.map(|(id, n)| count(id, n)));
    // Without a number: the bound is on what is read, and of that the repeats are not listed.
    if file.cut {
        lines.push(key("comments-file-cut"));
    }
    if let Some(at) = file.damaged {
        let at = vec![("at", at.to_string())];
        lines.push(Text::message("comments-file-damaged", at));
    }
    lines.extend(file.refused.map(|refused| match refused {
        FileRefused::Large { mib } => {
            Text::message("comments-file-large", vec![("mib", mib.to_string())])
        }
        FileRefused::Form => key("comments-file-form"),
        FileRefused::Encoding => key("comments-file-encoding"),
        FileRefused::Encrypted => key("comments-file-encrypted"),
        FileRefused::Closed => key("comments-file-closed"),
    }));
    rows.extend(lines.into_iter().map(Content::Note));
}

/// Whether nothing of the PDF's own comments was left unread.
fn all_read(comments: &FileComments) -> bool {
    comments.unread == 0 && comments.unread_pages.is_empty() && !comments.cut
}

/// The corner of a place that is the top left one as shown, in the page's space.
fn corner(place: [f64; 4], shows: &Shows, device: [f64; 6]) -> [f64; 2] {
    let [left, bottom, right, top] = place;
    let corners = [[left, top], [right, top], [right, bottom], [left, bottom]];
    let sum = |at: [f64; 2]| {
        let [x, y] = shows.surface(apply(device, at));
        x + y
    };
    // The page's turn and the view's are of quarters: the top left corner has the least of both.
    (corners.into_iter())
        .min_by(|a, b| sum(*a).total_cmp(&sum(*b)))
        .unwrap_or([left, top])
}

/// The settings of a command: an object of `key` alone, or empty; as View refuses them.
fn setting(id: &str, settings: &Value, key: &str) -> Result<Option<Value>, Failure> {
    let refused = |reason: &str| {
        Failure::new("command.settings")
            .arg("id", id)
            .arg("reason", reason)
    };
    let given = match settings {
        Value::Null => return Ok(None),
        Value::Object(given) => given,
        _ => return Err(refused("not an object")),
    };
    if let Some(other) = given.keys().find(|name| *name != key) {
        return Err(refused(&format!("unknown field `{other}`")));
    }
    Ok((given.get(key).filter(|value| !value.is_null())).cloned())
}

/// The number of a comment in a command's settings.
fn number(id: &str, settings: &Value) -> Result<Option<usize>, Failure> {
    let given = setting(id, settings, "n")?;
    (given.map(|n| {
        (n.as_u64().and_then(|n| usize::try_from(n).ok())).ok_or_else(|| {
            Failure::new("command.settings")
                .arg("id", id)
                .arg("reason", "`n` is not a number of a comment")
        })
    }))
    .transpose()
}

/// The date as data, `2026-12-26T14:02:00+03:00`, without the offset where the file has none; what is
/// no date as written.
fn stamp(date: &Written) -> String {
    let date = match date {
        Written::Date(date) => date,
        Written::Words(words) => return words.clone(),
    };
    let zone = date.offset.map_or_else(String::new, |minutes| {
        let sign = if minutes < 0 { '-' } else { '+' };
        let minutes = minutes.unsigned_abs();
        format!("{sign}{:02}:{:02}", minutes / 60, minutes % 60)
    });
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{zone}",
        date.year, date.month, date.day, date.hour, date.minute, date.second
    )
}

fn status_data(status: Option<&FileStatus>) -> Value {
    status.map_or(
        Value::Null,
        |given| json!({ "state": given.state, "author": given.author }),
    )
}

/// The comments as data, the names and the texts as the file has them.
fn data(told: Option<&CommentsTold>) -> Value {
    let none = FileComments::default();
    let (state, reason, comments, files_reading) = match told {
        None | Some(CommentsTold::Reading) => ("reading", None, &none, true),
        Some(CommentsTold::Failed(reason)) => ("failed", Some(reason), &none, false),
        Some(CommentsTold::Ready {
            comments,
            files_reading,
        }) => ("ready", None, &**comments, *files_reading),
    };
    let own = std::iter::repeat_n(None, comments.own);
    let of = comments.files.iter();
    let of = own.chain(of.flat_map(|file| std::iter::repeat_n(Some(&file.name), file.comments)));
    let items = (comments.items.iter().zip(of).enumerate()).map(|(index, (item, file))| {
        let replies = item.replies.iter().map(|reply| {
            json!({
                "kind": reply.kind,
                "author": reply.author,
                "date": reply.date.as_ref().map(stamp),
                "text": reply.text,
                "status": status_data(reply.status.as_ref()),
                "name": reply.name,
                "object": reply.object,
            })
        });
        json!({
            "n": index + 1,
            "page": item.page,
            "kind": item.kind,
            "place": item.place,
            "author": item.author,
            "date": item.date.as_ref().map(stamp),
            "text": item.text,
            "attachment": item.attachment,
            "prints": item.prints,
            "status": status_data(item.status.as_ref()),
            "replies": replies.collect::<Vec<_>>(),
            "name": item.name,
            "object": item.object,
            "file": file,
            "reply_to": item.reply_to,
        })
    });
    let files = comments.files.iter().map(|file| {
        let statuses = file.statuses.iter().map(|given| {
            json!({
                "comment": given.comment,
                "reply": given.reply,
                "state": given.state,
                "author": given.author,
            })
        });
        json!({
            "name": file.name,
            "state": if file.refused.is_some() { "failed" } else { "ready" },
            "reason": match file.refused {
                Some(FileRefused::Large { .. }) => Some("large"),
                Some(FileRefused::Form) => Some("form"),
                Some(FileRefused::Encoding) => Some("encoding"),
                Some(FileRefused::Encrypted) => Some("encrypted"),
                Some(FileRefused::Closed) => Some("closed"),
                None => file.damaged.map(|_| "damaged"),
            },
            "version": match file.version {
                FileVersion::Same => "same",
                FileVersion::Other => "other",
                FileVersion::OtherPdf => "other_pdf",
                FileVersion::Unknown => "unknown",
            },
            "repeated": file.repeated,
            "elsewhere": file.elsewhere,
            "unread": file.unread,
            "cut": file.cut,
            "statuses": statuses.collect::<Vec<_>>(),
            "statuses_unplaced": file.statuses_unplaced,
        })
    });
    json!({
        "state": state,
        "reason": reason,
        "comments": items.collect::<Vec<_>>(),
        "cut": comments.cut,
        "unread": comments.unread,
        "unread_pages": comments.unread_pages,
        "files": files.collect::<Vec<_>>(),
        "files_state": if files_reading { "reading" } else { "ready" },
    })
}

/// The schema of an object with the properties given, each required where `required`.
fn object(properties: Value, required: bool) -> Value {
    let names: Vec<&String> = (properties.as_object().into_iter())
        .flat_map(|named| named.keys())
        .collect();
    let mut schema = json!({ "type": "object", "additionalProperties": false });
    if required {
        schema["required"] = json!(names);
    }
    schema["properties"] = properties;
    schema
}

fn n_settings(about: &str) -> Value {
    let n = json!({ "type": ["integer", "null"], "minimum": 1, "description": about });
    object(json!({ "n": n }), false)
}

fn list_output() -> Value {
    let text = json!({ "type": ["string", "null"] });
    let whole = json!({ "type": "integer", "minimum": 0 });
    let list = |items: Value| json!({ "type": "array", "items": items });
    let status = json!({
        "type": ["object", "null"],
        "description": "The last status given: accepted, rejected, canceled or completed.",
        "properties": { "state": { "type": "string" }, "author": text },
    });
    let object_id = json!({
        "type": ["array", "null"],
        "items": whole,
        "description": "The object's number and generation; it changes when the file is saved.",
    });
    let date = json!({
        "type": ["string", "null"],
        "description": "In its writer's time zone, with the offset where the file gives it; what is no date \
                        as the file has it.",
    });
    let reply = json!({
        "kind": { "type": "string" }, "author": text, "date": date, "text": { "type": "string" },
        "status": status, "name": text, "object": object_id,
    });
    let mut comment = reply.clone();
    comment["n"] = json!({ "type": "integer", "description": "The comment's number, from 1." });
    comment["page"] = json!({ "type": "integer", "description": "From 1." });
    comment["place"] = json!({
        "type": "array",
        "items": { "type": "number" },
        "description": "Left, bottom, right, top, points of the page's default user space.",
    });
    comment["attachment"] = text.clone();
    comment["prints"] = json!({
        "type": "boolean",
        "description": "It is set to print: a RIP that prints annotations prints it.",
    });
    comment["replies"] = list(object(reply, true));
    comment["file"] = json!({
        "type": ["string", "null"],
        "description": "The FDF or XFDF file beside the PDF it is from; null: the PDF itself.",
    });
    comment["reply_to"] = json!({
        "type": ["integer", "null"],
        "description": "The number of the PDF's comment that this one of a file answers.",
    });
    let given = json!({
        "comment": { "type": "integer", "description": "The number of the PDF's comment." },
        "reply": {
            "type": ["string", "null"],
            "description": "The name of a reply to that comment, where the status is the reply's.",
        },
        "state": {
            "type": "string",
            "description": "accepted, rejected, canceled, completed, or none, which takes one back.",
        },
        "author": text,
    });
    let file = json!({
        "name": { "type": "string" },
        "state": { "type": "string", "enum": ["ready", "failed"] },
        "reason": {
            "type": ["string", "null"],
            "description": "Why it was not read: large, form, encoding, encrypted or closed; \
                            damaged: read to where it breaks off.",
        },
        "version": {
            "type": "string",
            "enum": ["same", "other", "other_pdf", "unknown"],
            "description": "The PDF it was made for: this version, another saved one, another PDF.",
        },
        "repeated": {
            "type": "integer",
            "minimum": 0,
            "description": "Its comments and statuses that are listed already.",
        },
        "elsewhere": {
            "type": "integer",
            "minimum": 0,
            "description": "Its comments on pages the PDF does not have.",
        },
        "unread": whole,
        "cut": { "type": "boolean", "description": "It has more than is listed." },
        "statuses": list(object(given, true)),
        "statuses_unplaced": {
            "type": "integer",
            "minimum": 0,
            "description": "Its statuses of comments that are not found or not listed.",
        },
    });
    object(
        json!({
            "state": {
                "type": "string",
                "enum": ["reading", "ready", "failed"],
                "description": "While reading, ask again later.",
            },
            "reason": text,
            "comments": list(object(comment, true)),
            "cut": { "type": "boolean", "description": "The file has more than is listed." },
            "unread": whole,
            "unread_pages": {
                "type": "array",
                "items": { "type": "array", "items": whole },
                "description": "Ranges of pages whose comments could not be read.",
            },
            "files": list(object(file, true)),
            "files_state": {
                "type": "string",
                "enum": ["reading", "ready"],
                "description": "Of the files beside the PDF. While reading, ask again later.",
            },
        }),
        true,
    )
}

/// The comments that are read, for a command that acts on one of them.
fn listed(reach: &mut dyn Reach, window: u64) -> Result<Arc<FileComments>, Failure> {
    match told(reach, window)? {
        Some(CommentsTold::Ready { comments, .. }) => Ok(comments),
        Some(CommentsTold::Failed(reason)) => {
            Err(Failure::new("comments.read").arg("reason", reason))
        }
        Some(CommentsTold::Reading) => Err(Failure::new("comments.reading")),
        None if has_document(reach, window)? => Err(Failure::new("comments.reading")),
        None => Err(Failure::new("view.empty")),
    }
}

/// The comment numbered `n` of `comments`.
fn at(comments: &FileComments, n: usize) -> Result<&FileComment, Failure> {
    (n.checked_sub(1).and_then(|index| comments.items.get(index)))
        .ok_or_else(|| Failure::new("comments.number").arg("n", n))
}

impl CommentsDrawer {
    pub fn new() -> CommentsDrawer {
        CommentsDrawer::default()
    }

    /// What the window has chosen in the document it shows, among its `comments`: one of a file
    /// beside the PDF only until the next reading of these files.
    fn chosen(&self, window: u64, document: Option<u64>, comments: &FileComments) -> Chosen {
        let all = comments.items.len();
        let kept = self.windows.get(&window).copied().unwrap_or_default();
        if document.is_some_and(|document| document != kept.document) {
            return Chosen::default();
        }
        let holds = |n: &usize| *n <= comments.own || *n <= all && kept.reading == comments.reading;
        Chosen {
            n: kept.n.filter(holds),
            first: if kept.first < all { kept.first } else { 0 },
            ..kept
        }
    }

    fn panel(&self, reach: &mut dyn Reach, window: u64) -> Result<Content, Failure> {
        let one = |id: &str| Ok(Content::List(vec![Content::Label(key(id))]));
        let (comments, files_reading) = match told(reach, window)? {
            Some(CommentsTold::Ready {
                comments,
                files_reading,
            }) => (comments, files_reading),
            Some(CommentsTold::Failed(reason)) => {
                // Only a panic's words come here: no reading is refused by a code.
                let reason = refused_args(&cut_reason(&reason), None);
                let said = Text::message("error-comments-read", reason);
                return Ok(Content::List(vec![Content::Label(said)]));
            }
            Some(CommentsTold::Reading) => return one("comments-reading"),
            None if has_document(reach, window)? => return one("comments-reading"),
            None => return one("view-empty"),
        };
        let all = comments.items.len();
        // What stands in the place of the PDF's own comments where it has none.
        let none = (comments.own == 0 && all_read(&comments)).then_some(if files_reading {
            "comments-reading"
        } else {
            "comments-none"
        });
        if let Some(none) = none.filter(|_| comments.files.is_empty()) {
            return one(none);
        }
        let mut rows = Vec::new();
        let on = all > 0 && on_page(reach)?;
        if all > 0 {
            rows.push(Content::Toggle {
                label: key("comments-on-page"),
                on,
                run: run(ON_PAGE, json!({ "shown": !on })),
                enabled: true,
            });
        }
        if let Some(CommentsRefused { reason, why }) = refused(reach, window)? {
            let reason = refused_args(&cut_reason(&reason), why.as_deref());
            rows.push(Content::Note(Text::message(
                "comments-page-refused",
                reason,
            )));
        }
        heads(&comments, &mut rows);
        rows.extend(none.map(|none| Content::Label(key(none))));
        for (_, file) in files(&comments).filter(|(_, file)| file.comments == 0) {
            file_head(file, &mut rows);
        }
        let shown = shows(reach, COMMENTS, window)?;
        let pages = shown.is_none_or(|shown| shown.pages > 1);
        if let Some(shown) = shown.as_ref().filter(|_| on) {
            let here = |item: &&FileComment| item.page == shown.page;
            if comments.items.iter().filter(here).count() > NUMBERED {
                rows.push(Content::Note(count("comments-numbers-cut", NUMBERED)));
            }
        }
        let chosen = self.chosen(window, shown.map(|shown| shown.document), &comments);
        let first = chosen.first;
        let end = all.min(first + RUN);
        let starts = || files(&comments).filter(|(_, file)| file.comments > 0);
        for (start, file) in starts().filter(|(start, _)| !(first..end).contains(start)) {
            rows.push(Content::Button {
                label: heading(file),
                run: run(FROM, json!({ "n": start + 1 })),
                enabled: true,
                tip: None,
            });
        }
        if first > 0 {
            rows.push(more(first, first));
        }
        for (index, comment) in comments.items.iter().enumerate().take(end).skip(first) {
            for (_, file) in starts().filter(|(start, _)| *start == index) {
                file_head(file, &mut rows);
            }
            let open = chosen.n == Some(index + 1);
            block(comment, index, pages, open, &mut rows);
        }
        if end < all {
            rows.push(more(all - end, end + 1));
        }
        Ok(Content::List(rows))
    }

    /// The numbers of the comments of the page shown and the frame round the chosen one; none
    /// while they are hidden and while the page's boxes are not read.
    fn marks(&self, reach: &mut dyn Reach, window: u64) -> Result<Vec<Mark>, Failure> {
        let Some(CommentsTold::Ready { comments, .. }) = told(reach, window)? else {
            return Ok(Vec::new());
        };
        if comments.items.is_empty() || !on_page(reach)? {
            return Ok(Vec::new());
        }
        let Some(shown) = shows(reach, COMMENTS, window)? else {
            return Ok(Vec::new());
        };
        let Some(device) = shown.device else {
            return Ok(Vec::new());
        };
        let chosen = self.chosen(window, Some(shown.document), &comments);
        let mark = |shape| Mark {
            space: Space::Page(shown.page),
            shape,
            style: Style::Color(COLOR),
        };
        let here = |item: &(usize, &FileComment)| item.1.page == shown.page;
        let mut marks = Vec::new();
        let on_page = comments.items.iter().enumerate().filter(here);
        for (place, (index, comment)) in on_page.enumerate() {
            if place >= NUMBERED && chosen.n != Some(index + 1) {
                continue;
            }
            if chosen.n == Some(index + 1) {
                let [left, bottom, right, top] = comment.place;
                marks.push(mark(Shape::Rectangle {
                    left,
                    bottom,
                    right,
                    top,
                }));
            }
            // At most 5,000 are listed of each of three files.
            let n = u16::try_from(index + 1).unwrap_or(u16::MAX);
            marks.push(mark(Shape::Number {
                at: corner(comment.place, &shown, device),
                n,
            }));
        }
        Ok(marks)
    }

    fn run(
        &mut self,
        reach: &mut dyn Reach,
        window: Option<u64>,
        command: &str,
        settings: &Value,
    ) -> Result<Response, Failure> {
        let window = window.ok_or_else(|| Failure::new("command.window").arg("id", command))?;
        match command {
            LIST => {
                setting(LIST, settings, "")?;
                if !has_document(reach, window)? {
                    return Err(Failure::new("view.empty"));
                }
                Ok(Response::Output(data(told(reach, window)?.as_ref())))
            }
            ON_PAGE => {
                let shown = match setting(ON_PAGE, settings, "shown")? {
                    Some(Value::Bool(shown)) => shown,
                    Some(_) => {
                        return Err(Failure::new("command.settings")
                            .arg("id", ON_PAGE)
                            .arg("reason", "`shown` is neither true nor false"));
                    }
                    None => !on_page(reach)?,
                };
                let settings = json!({ "on_page": shown });
                match reach.ask(Query::Save { settings })? {
                    Answer::Done => Ok(Response::Output(json!({ "shown": shown }))),
                    _ => Err(out_of_place(COMMENTS, "save")),
                }
            }
            SHOW | FROM => {
                let given = number(command, settings)?;
                let comments = listed(reach, window)?;
                let all = comments.items.len();
                let document = shows(reach, COMMENTS, window)?.map(|shown| shown.document);
                let kept = self.chosen(window, document, &comments);
                let document = document.unwrap_or(kept.document);
                if all == 0 {
                    return Err(Failure::new("comments.none"));
                }
                let next = kept.n.map_or(1, |n| n % all + 1);
                let n = given.unwrap_or(if command == SHOW { next } else { 1 });
                let comment = at(&comments, n)?;
                let first = run_of(n - 1);
                if command == FROM {
                    let kept = Chosen {
                        document,
                        first,
                        ..kept
                    };
                    self.windows.insert(window, kept);
                    return Ok(Response::Output(json!({ "n": n })));
                }
                let n_chosen = Chosen {
                    document,
                    n: Some(n),
                    first,
                    reading: comments.reading,
                };
                self.windows.insert(window, n_chosen);
                Ok(Response::Ran {
                    output: json!({ "n": n }),
                    effects: vec![Effect::Show {
                        page: comment.page,
                        rect: comment.place,
                        tool: None,
                    }],
                })
            }
            _ => Err(out_of_place(COMMENTS, "run")),
        }
    }
}

impl Guest for CommentsDrawer {
    fn declare(&self) -> Declaration {
        let menu = |order| {
            Some(MenuPlace {
                menu: Menu::View,
                group: 6,
                order,
            })
        };
        let n = || object(json!({ "n": { "type": "integer" } }), true);
        let command = |id: &str, settings, output| CommandDecl {
            id: id.to_string(),
            settings,
            output,
            ..Default::default()
        };
        let shown = |kind: Value| json!({ "shown": { "type": kind } });
        Declaration {
            about: about(COMMENTS, "panel-view-comments"),
            commands: vec![
                CommandDecl {
                    menu: menu(3),
                    refused_waiting: true,
                    ..command(
                        SHOW,
                        n_settings("The comment's number, from 1; left out: the next one."),
                        n(),
                    )
                },
                command(
                    FROM,
                    n_settings("The number of a comment the list is to show, from 1."),
                    n(),
                ),
                CommandDecl {
                    menu: menu(2),
                    ..command(
                        ON_PAGE,
                        object(shown(json!(["boolean", "null"])), false),
                        object(shown(json!("boolean")), true),
                    )
                },
                CommandDecl {
                    mcp: true,
                    ..command(LIST, object(json!({}), false), list_output())
                },
            ],
            checked: vec![ON_PAGE.to_string()],
            marks: true,
            panels: vec![PanelDecl::new(
                COMMENTS,
                PanelPlace::Source(PanelFace::new(ICON)),
            )],
            ..Default::default()
        }
    }

    fn handle(&mut self, reach: &mut dyn Reach, request: Request) -> Result<Response, Failure> {
        Ok(match request {
            Request::Run {
                window,
                command,
                settings,
            } => return self.run(reach, window, &command, &settings),
            Request::Panel { window, panel } if panel == COMMENTS => {
                Response::Content(Some(self.panel(reach, window)?))
            }
            Request::Panel { .. } => Response::Content(None),
            Request::Marks { window } => Response::Marks(self.marks(reach, window)?),
            Request::Checked { .. } => Response::Checked(on_page(reach)?),
            // Another document, or the same file made anew, whose comments are read anew.
            Request::Opened { window, .. } | Request::Closed { window } => {
                self.windows.remove(&window);
                Response::Done
            }
            _ => Response::Done,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ask::{FileReply, GivenStatus};

    /// A made-up View: a document of two pages, its comments and the settings kept.
    struct Told {
        comments: Arc<FileComments>,
        files_reading: bool,
        page: usize,
        device: Option<[f64; 6]>,
        kept: Value,
    }

    /// The page's space to shown points of a page 400 by 300 high, unturned.
    const UPRIGHT: [f64; 6] = [1.0, 0.0, 0.0, -1.0, 0.0, 300.0];
    /// The same with `/Rotate 90`: the page's left is at the top.
    const TURNED: [f64; 6] = [0.0, 1.0, 1.0, 0.0, 0.0, 0.0];

    impl Reach for Told {
        fn ask(&mut self, query: Query) -> Result<Answer, Failure> {
            const SAME: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
            Ok(match query {
                Query::Native(question) if question.of::<CommentsAsk>().is_some() => {
                    Answer::Native(Native::new(Some(CommentsTold::Ready {
                        comments: self.comments.clone(),
                        files_reading: self.files_reading,
                    })))
                }
                Query::Native(question) if question.of::<CommentsRefusedAsk>().is_some() => {
                    Answer::Native(Native::new(None::<CommentsRefused>))
                }
                Query::Settings => Answer::Settings(self.kept.clone()),
                Query::Save { settings } => {
                    self.kept = settings;
                    Answer::Done
                }
                Query::Name { .. } => Answer::Name(Some("proof.pdf".to_string())),
                Query::Shows { .. } => Answer::Shows(Some(Shows {
                    page: self.page,
                    pages: 2,
                    device: self.device,
                    stage: [0.0, 0.0, 400.0, 300.0],
                    turn: SAME,
                    turn_back: SAME,
                    scale: 2.0,
                    origin: [10.0, 20.0],
                    pointer: None,
                    area: [800.0, 600.0],
                    display: 1.0,
                    ppi: 144,
                    fit: None,
                    limit: 64.0,
                    percent: 200.0,
                    document: 5,
                    tilt: None,
                })),
                other => panic!("asked {other:?}"),
            })
        }
    }

    fn view(items: Vec<FileComment>) -> Told {
        Told {
            comments: Arc::new(FileComments {
                own: items.len(),
                items,
                ..Default::default()
            }),
            files_reading: false,
            page: 2,
            device: Some(UPRIGHT),
            kept: Value::Null,
        }
    }

    /// `count` comments, the first on page 1 and the others on page 2, each in a place of its own.
    fn items(count: usize) -> Vec<FileComment> {
        let item = |index: usize| {
            let at = index as f64;
            FileComment {
                page: if index == 0 { 1 } else { 2 },
                kind: "note",
                place: [at, 100.0 + at, at + 30.0, 120.0 + at],
                text: format!("text {}", index + 1),
                ..Default::default()
            }
        };
        (0..count).map(item).collect()
    }

    fn rows(guest: &mut CommentsDrawer, told: &mut Told) -> Vec<Content> {
        let panel = COMMENTS.to_string();
        match guest.handle(told, Request::Panel { window: 1, panel }) {
            Ok(Response::Content(Some(Content::List(rows)))) => rows,
            other => panic!("{other:?}"),
        }
    }

    fn marks(guest: &mut CommentsDrawer, told: &mut Told) -> Vec<Mark> {
        match guest.handle(told, Request::Marks { window: 1 }) {
            Ok(Response::Marks(marks)) => marks,
            other => panic!("{other:?}"),
        }
    }

    fn ran(guest: &mut CommentsDrawer, told: &mut Told, id: &str, settings: Value) -> Response {
        let request = Request::Run {
            window: Some(1),
            command: id.to_string(),
            settings,
        };
        guest.handle(told, request).expect(id)
    }

    /// The comments listed, each by the number its row runs, and whether it is the chosen one.
    fn listed_in(rows: &[Content]) -> Vec<(u64, bool)> {
        (rows.iter())
            .filter_map(|row| match row {
                Content::Row {
                    selected,
                    run: Some(run),
                    ..
                } => Some((run.settings["n"].as_u64()?, *selected)),
                _ => None,
            })
            .collect()
    }

    /// The buttons "… and n more": how many, and the comment each goes to.
    fn buttons(rows: &[Content]) -> Vec<(String, u64)> {
        (rows.iter())
            .filter_map(|row| match row {
                Content::Button {
                    label: Text::Message { args, .. },
                    run,
                    ..
                } if run.id == FROM => Some((args[0].1.clone(), run.settings["n"].as_u64()?)),
                _ => None,
            })
            .collect()
    }

    /// A file beside the PDF with `comments` of the list.
    fn file(name: &str, comments: usize) -> FileBeside {
        FileBeside {
            name: name.to_string(),
            comments,
            ..Default::default()
        }
    }

    /// The place of the heading of the file `name` among the rows.
    fn headed(rows: &[Content], name: &str) -> Option<usize> {
        let of = |row: &Content| {
            matches!(row, Content::Label(Text::Message { key, args })
                if key == "comments-file" && args[0].1 == name)
        };
        rows.iter().position(of)
    }

    fn numbered(marks: &[Mark]) -> Vec<(u16, [f64; 2])> {
        (marks.iter())
            .filter_map(|mark| match mark.shape {
                Shape::Number { at, n } => Some((n, at)),
                _ => None,
            })
            .collect()
    }

    /// a number on the page is the row's, at the corner that is the top left one as
    /// shown; showing a comment goes to its page and place and chooses its row.
    #[test]
    fn a_number_on_the_page_is_the_rows() {
        let (mut guest, mut told) = (CommentsDrawer::new(), view(items(3)));
        let listed = listed_in(&rows(&mut guest, &mut told));
        assert_eq!(listed, [(1, false), (2, false), (3, false)]);
        let upright = numbered(&marks(&mut guest, &mut told));
        assert_eq!(upright, [(2, [1.0, 121.0]), (3, [2.0, 122.0])]);

        // Turned, the least x and y of the page's space are at the top left.
        told.device = Some(TURNED);
        let turned = numbered(&marks(&mut guest, &mut told));
        assert_eq!(turned, [(2, [1.0, 101.0]), (3, [2.0, 102.0])]);
        told.device = None;
        assert_eq!(marks(&mut guest, &mut told), []);
        told.device = Some(UPRIGHT);

        let shown = ran(&mut guest, &mut told, SHOW, json!({ "n": 3 }));
        let place = [2.0, 102.0, 32.0, 122.0];
        let show = Effect::Show {
            page: 2,
            rect: place,
            tool: None,
        };
        let done = |n: u64, effects| Response::Ran {
            output: json!({ "n": n }),
            effects,
        };
        assert_eq!(shown, done(3, vec![show]));
        let listed = listed_in(&rows(&mut guest, &mut told));
        assert_eq!(listed, [(1, false), (2, false), (3, true)]);
        let framed = |mark: &Mark| {
            let [left, bottom, right, top] = place;
            mark.shape
                == Shape::Rectangle {
                    left,
                    bottom,
                    right,
                    top,
                }
        };
        assert!(marks(&mut guest, &mut told).iter().any(framed));
        // After the last the first.
        let next = ran(&mut guest, &mut told, SHOW, json!({}));
        assert!(matches!(&next, Response::Ran { output, .. } if output["n"] == 1));

        for n in [0, 4] {
            let request = Request::Run {
                window: Some(1),
                command: SHOW.to_string(),
                settings: json!({ "n": n }),
            };
            let refused = guest.handle(&mut told, request);
            assert_eq!(refused, Err(Failure::new("comments.number").arg("n", n)));
        }

        ran(&mut guest, &mut told, ON_PAGE, json!({}));
        assert_eq!(marks(&mut guest, &mut told), []);
        ran(&mut guest, &mut told, ON_PAGE, json!({ "shown": true }));
        assert_eq!(numbered(&marks(&mut guest, &mut told)), upright);

        // those of a file beside the PDF go on behind its own.
        let of = |items: Vec<FileComment>, reading| {
            Arc::new(FileComments {
                own: 2,
                files: vec![file("a.xfdf", items.len() - 2)],
                items,
                reading,
                ..Default::default()
            })
        };
        let mut all = items(3);
        all[0].prints = true;
        told.comments = of(all, 1);
        assert_eq!(numbered(&marks(&mut guest, &mut told)), upright);
        for (n, stays) in [(3, false), (2, true)] {
            ran(&mut guest, &mut told, SHOW, json!({ "n": n }));
            let shown = rows(&mut guest, &mut told);
            assert!(listed_in(&shown).contains(&(n, true)));
            let third = |row: &Content| matches!(row, Content::Row { run: Some(run), .. } if run.settings["n"] == 3);
            let third = shown.iter().position(third).expect("the file's comment");
            let head = headed(&shown, "a.xfdf").expect("the file's heading");
            assert!(head < third && listed_in(&shown[..head]).len() == 2);
            let print = vec![("number", "1".to_string()), ("all", "2".to_string())];
            assert!(shown.contains(&Content::Note(Text::message("comments-print", print))));

            let listed = ran(&mut guest, &mut told, LIST, json!({}));
            let Response::Output(listed) = listed else {
                panic!("{listed:?}");
            };
            let files: Vec<&Value> = (0..3).map(|at| &listed["comments"][at]["file"]).collect();
            assert_eq!(files, [&Value::Null, &Value::Null, &json!("a.xfdf")]);

            // Another reading of the file may give its number to another comment.
            let reading = told.comments.reading + 1;
            told.comments = of(told.comments.items.clone(), reading);
            let kept = listed_in(&rows(&mut guest, &mut told));
            assert_eq!(kept.iter().any(|(_, chosen)| *chosen), stays, "{n}");
        }
    }

    /// the list shows a run at a time, and of a comment as much as
    /// `TEXT_SHOWN` and `CHOSEN_SHOWN` let; a name stands on one line.
    #[test]
    fn the_list_is_bounded() {
        let (mut guest, mut told) = (CommentsDrawer::new(), view(items(51)));
        let first = rows(&mut guest, &mut told);
        assert_eq!(listed_in(&first).len(), 50);
        assert_eq!(buttons(&first), [("1".to_string(), 51)]);
        let places = |rows: &[Content]| -> Vec<usize> {
            (rows.iter())
                .filter_map(|row| match row {
                    Content::CommentButtons(n) => Some(*n),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(places(&first), [0usize; 0]);
        ran(&mut guest, &mut told, SHOW, json!({ "n": 51 }));
        let last = rows(&mut guest, &mut told);
        assert_eq!(listed_in(&last), [(51, true)]);
        assert_eq!(places(&last), [51]);
        assert_eq!(buttons(&last), [("50".to_string(), 50)]);
        ran(&mut guest, &mut told, FROM, json!({ "n": 50 }));
        let listed = listed_in(&rows(&mut guest, &mut told));
        assert_eq!((listed[0], listed.len()), ((1, false), 50));

        let reply = FileReply {
            kind: "note",
            text: "r".repeat(400),
            ..Default::default()
        };
        let talked = FileComment {
            page: 2,
            kind: "note",
            author: Some("Anna\r\nK.\u{202e}evil".to_string()),
            text: "t".repeat(400),
            replies: vec![reply; 51],
            ..Default::default()
        };
        let mut told = view(vec![talked]);
        let texts = |rows: &[Content]| -> Vec<String> {
            (rows.iter())
                .filter_map(|row| match row {
                    Content::Under {
                        text: Text::Plain(text),
                        ..
                    } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };
        let mut guest = CommentsDrawer::new();
        let closed = rows(&mut guest, &mut told);
        assert_eq!(texts(&closed), [format!("{}…", "t".repeat(300))]);
        let Some(Content::Row { items: head, .. }) =
            closed.iter().find(|row| matches!(row, Content::Row { .. }))
        else {
            panic!("{closed:?}");
        };
        let name = Text::Join(vec![plain("1\u{2002}"), plain("Anna K. evil")]);
        assert_eq!(head[0], Content::Label(name));

        ran(&mut guest, &mut told, SHOW, json!({ "n": 1 }));
        let open = rows(&mut guest, &mut told);
        let shown = texts(&open);
        // 400 of the comment and 24 replies of 400 are 10,000.
        assert_eq!(shown.len(), 25);
        assert_eq!(shown.concat().chars().count(), 10_000);
        assert_eq!(open.last(), Some(&Content::Note(count("info-more", 27))));

        // a file's heading out of the run shown has a button above the list.
        let mut told = view(items(61));
        let named = |statuses: usize| FileBeside {
            statuses: vec![
                GivenStatus {
                    comment: 3,
                    state: "accepted",
                    ..Default::default()
                };
                statuses
            ],
            statuses_unplaced: 2,
            cut: true,
            ..file("b.fdf", 0)
        };
        told.comments = Arc::new(FileComments {
            items: items(61),
            own: 55,
            files: vec![file("a.xfdf", 6), named(53)],
            ..Default::default()
        });
        let mut guest = CommentsDrawer::new();
        let first = rows(&mut guest, &mut told);
        let to = |n: &str, at| (n.to_string(), at);
        assert_eq!(buttons(&first), [to("a.xfdf", 56), to("11", 51)]);
        assert_eq!(headed(&first, "a.xfdf"), None);
        // The lines of a file with no comment listed stand above the list, 50 statuses and a count.
        let row = first
            .iter()
            .position(|row| matches!(row, Content::Row { .. }));
        let head = headed(&first, "b.fdf").expect("its heading");
        let above = &first[head + 1..row.expect("a comment")];
        let given = Text::Join(vec![
            count("comments-file-status", 3),
            plain(" · "),
            key("comments-status-accepted"),
        ]);
        let given = Content::Note(given);
        assert_eq!(above.iter().filter(|line| **line == given).count(), 50);
        assert!(above.contains(&Content::Note(count("comments-file-statuses", 5))));
        // Cut, it says so with no comment of it listed.
        assert!(above.contains(&Content::Note(key("comments-file-cut"))));
        ran(&mut guest, &mut told, FROM, json!({ "n": 56 }));
        let second = rows(&mut guest, &mut told);
        assert_eq!(buttons(&second), [to("50", 50)]);
        let head = headed(&second, "a.xfdf").expect("its heading");
        assert_eq!(listed_in(&second[..head]).len(), 5);

        // Of a PDF without comments nothing is said while the file beside it is read.
        told.comments = Arc::default();
        for (files_reading, says) in [(true, "comments-reading"), (false, "comments-none")] {
            told.files_reading = files_reading;
            let only = rows(&mut guest, &mut told);
            assert_eq!(only, [Content::Label(key(says))]);
        }
        told.comments = Arc::new(FileComments {
            files: vec![named(1)],
            ..Default::default()
        });
        let shown = rows(&mut guest, &mut told);
        let none = Content::Label(key("comments-none"));
        let none = shown.iter().position(|row| *row == none).expect("no own");
        assert!(headed(&shown, "b.fdf").is_some_and(|head| none < head));
    }
}
