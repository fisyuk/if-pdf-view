//! The comments of a PDF: its markup annotations (ISO 32000-1,
//! 12.5.6.2) as threads, each with its place, author, date, text, status and replies.
//!
//! The reader walks `/Annots` itself: the engine's list of a page's annotations is for drawing and
//! refuses the page for one bad item. A page's items are first read as links alone, a fixed size
//! each; texts and names only of what is kept, a string decoded no further than its limit.
//!
//! the comments of an FDF or XFDF file beside the PDF ([`read_beside`]) go through the same
//! walk, each form brought to the dictionaries it looks at.

use std::collections::BTreeMap;
use std::ops::Range;

use ifpdf_host::Cancel;
use ifpdf_model::{Chain, Dict, ObjId, Object, Page, Rect, Value, text};

use crate::Document;

mod beside;
#[cfg(test)]
mod beside_tests;
mod fdf;
mod xfdf;

pub use beside::{
    BESIDE_BYTES, Beside, BesideComment, BesideForm, Refusal, StatusGiven, VersionOf, read_beside,
};

/// The most comments read of a document.
pub const COMMENTS: usize = 5_000;
/// The most comments and replies read of a document, together.
pub const WITH_REPLIES: usize = 20_000;
/// The most bytes of texts and names read of a document, together.
pub const TEXTS: usize = 16 << 20;
/// The most bytes of one text.
pub const TEXT: usize = 64 << 10;
/// The most characters of one name: an author, an attached file, who gave a status.
pub const NAME: usize = 1_024;

/// No side of a place lies farther from the origin: a mark past it stops the extension that shows
/// it.
const FAR: f64 = 1.0e7;

/// The reading was stopped by its cancel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stopped;

/// The comments of a document, in the order of its pages and of their `/Annots`: a comment's
/// number is its index and one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Comments {
    pub items: Vec<Comment>,
    /// The items that could not be read, a comment listed without its text among them.
    pub unread: usize,
    /// The pages of these items, ascending.
    pub unread_on: Vec<usize>,
    /// The pages whose comments could not be read: ranges `[first, last]` from 1, ascending and
    /// apart.
    pub unread_pages: Vec<[usize; 2]>,
    /// A limit ended the reading: the file has more.
    pub cut: bool,
}

/// What the reader knows of the comments of one page.
#[derive(Clone, Debug, PartialEq)]
pub enum OnPage {
    None,
    /// The places of all of them, as [`Comment::place`].
    Places(Vec<[f64; 4]>),
    /// Some could not be read, or a limit ended the reading: there may be more.
    NotWhole,
}

/// A comment: the head of a thread, with the members of its group.
#[derive(Clone, Debug, PartialEq)]
pub struct Comment {
    /// From 1.
    pub page: usize,
    pub kind: CommentKind,
    /// `[left, bottom, right, top]` in the page's default user space, inside its shown box.
    pub place: [f64; 4],
    pub author: Option<String>,
    pub date: Option<Written>,
    /// As the file has it; empty without one.
    pub text: String,
    /// The name of the attached file, which is never opened.
    pub attachment: Option<String>,
    /// The comment, a member of its group or a reply is drawn on paper.
    pub prints: bool,
    pub status: Option<Status>,
    pub replies: Vec<Reply>,
    /// `/NM`, by which a comment is known again over a save.
    pub name: Option<String>,
    /// The object's number and generation in this very file: a save may change it.
    pub object: Option<[u32; 2]>,
}

/// A reply in a comment's thread; replies to replies stand flat.
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub kind: CommentKind,
    pub author: Option<String>,
    pub date: Option<Written>,
    pub text: String,
    /// The reply's own, never the comment's.
    pub status: Option<Status>,
    pub name: Option<String>,
    pub object: Option<[u32; 2]>,
}

/// The markup annotations of ISO 32000-2, Table 171.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CommentKind {
    Note,
    Text,
    Line,
    Rectangle,
    Ellipse,
    Polygon,
    Polyline,
    Highlight,
    Underline,
    Squiggly,
    Strikethrough,
    Stamp,
    Insertion,
    Pencil,
    Attachment,
    Sound,
    Redaction,
    Projection,
}

impl CommentKind {
    fn of(subtype: &[u8]) -> Option<CommentKind> {
        Some(match subtype {
            b"Text" => CommentKind::Note,
            b"FreeText" => CommentKind::Text,
            b"Line" => CommentKind::Line,
            b"Square" => CommentKind::Rectangle,
            b"Circle" => CommentKind::Ellipse,
            b"Polygon" => CommentKind::Polygon,
            b"PolyLine" => CommentKind::Polyline,
            b"Highlight" => CommentKind::Highlight,
            b"Underline" => CommentKind::Underline,
            b"Squiggly" => CommentKind::Squiggly,
            b"StrikeOut" => CommentKind::Strikethrough,
            b"Stamp" => CommentKind::Stamp,
            b"Caret" => CommentKind::Insertion,
            b"Ink" => CommentKind::Pencil,
            b"FileAttachment" => CommentKind::Attachment,
            b"Sound" => CommentKind::Sound,
            b"Redact" => CommentKind::Redaction,
            b"Projection" => CommentKind::Projection,
            _ => return None,
        })
    }
}

/// The states of the model `Review` (ISO 32000-1, 12.5.6.3) that say something.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    Accepted,
    Rejected,
    Canceled,
    Completed,
}

/// The last status given.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Status {
    pub state: State,
    /// Who gave it.
    pub author: Option<String>,
}

/// A date as its writer wrote it, in the writer's own time zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CommentDate {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    /// Minutes east of UTC, where the file says it.
    pub offset: Option<i16>,
}

/// When a comment was made, as its file says it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Written {
    Date(CommentDate),
    /// No date of a PDF: the file's own words, on one line, at most 32 characters. A reader "shall
    /// accept and display a string in any format" (ISO 32000-1, Table 164, `M`).
    Words(String),
}

/// The comments of `document`; none of a file that is not a PDF. `cancel` is looked at for each
/// item. Run it on a worker.
pub fn read(document: &Document, cancel: &Cancel) -> Result<Comments, Stopped> {
    let mut comments = Comments::default();
    let Some(pdf) = document.engine() else {
        return Ok(comments);
    };
    let mut budget = Budget {
        items: WITH_REPLIES,
        bytes: TEXTS,
    };
    for number in 1..=pdf.page_count() {
        go_on(cancel)?;
        let Some(Ok(page)) = pdf.page(number) else {
            comments.page_unread(number);
            continue;
        };
        let reading = Reading {
            pdf,
            media: document.shows_media(),
            cancel,
            beside: false,
        };
        match reading.annots(&page) {
            Ok(Some(annots)) => {
                let unread = comments.unread;
                reading.page(&page, &annots, &mut comments, &mut budget)?;
                if comments.unread > unread {
                    comments.unread_on.push(number);
                }
            }
            Ok(None) => {}
            Err(Unread) => comments.page_unread(number),
        }
        if comments.cut {
            break;
        }
    }
    Ok(comments)
}

fn go_on(cancel: &Cancel) -> Result<(), Stopped> {
    if cancel.is_cancelled() {
        Err(Stopped)
    } else {
        Ok(())
    }
}

impl Comments {
    /// The comments of `page`, from 1.
    pub fn on_page(&self, page: usize) -> OnPage {
        let last = self.items.last().map_or(1, |comment| comment.page);
        let unread = |range: &[usize; 2]| (range[0]..=range[1]).contains(&page);
        if (self.cut && page >= last)
            || self.unread_on.binary_search(&page).is_ok()
            || self.unread_pages.iter().any(unread)
        {
            return OnPage::NotWhole;
        }
        let from = self.items.partition_point(|comment| comment.page < page);
        let of_page = self.items.iter().skip(from);
        let places: Vec<_> = (of_page.take_while(|comment| comment.page == page))
            .map(|comment| comment.place)
            .collect();
        if places.is_empty() {
            OnPage::None
        } else {
            OnPage::Places(places)
        }
    }

    fn page_unread(&mut self, number: usize) {
        match self.unread_pages.last_mut() {
            Some([_, last]) if *last + 1 == number => *last = number,
            _ => self.unread_pages.push([number, number]),
        }
    }
}

/// What may still be read.
struct Budget {
    /// Comments and replies.
    items: usize,
    /// Of texts and names.
    bytes: usize,
}

/// A value that is there and cannot be read.
struct Unread;

/// An item of `/Annots` as a link of a thread, of a fixed size but for the name of a parent that is
/// not there.
struct Link {
    at: At,
    role: Role,
    /// It is drawn on paper.
    prints: bool,
    /// A part of the one it refers to, not a reply to it.
    group: bool,
    /// The index of the link it refers to; none where that is not on the page.
    parent: Option<usize>,
    /// Of a file beside the PDF, the name of a parent that the file does not have on the page.
    lost: Option<String>,
}

/// What an item refers to.
enum Parent {
    Object(ObjId),
    /// Of a file beside the PDF: an item of the same page, by its index, or its `/NM`.
    Index(usize),
    Name(String),
}

/// Where an item is.
#[derive(Clone, Copy)]
enum At {
    Object(ObjId),
    /// A dictionary direct in `/Annots`.
    Index(usize),
}

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Comment(CommentKind),
    State(Said),
    /// Not in the list: another type, or nobody sees it.
    Other,
}

/// What a state says.
#[derive(Clone, Copy, PartialEq)]
enum Said {
    State(State),
    /// `None` of the model `Review`: no status any more.
    Withdrawn,
    /// Of another model, or a state the model has not.
    Nothing,
}

/// The threads of a page, by the index of a link.
struct Threads {
    /// Of a comment or a reply the link itself, of a member of a group that whose part it is.
    of: Vec<usize>,
    /// The first comment of the thread.
    head: Vec<usize>,
    /// Of a state the first link along the way that is no state, or the last state.
    owner: Vec<usize>,
    /// The last state given to a comment or a reply.
    status: Vec<Option<usize>>,
}

struct Reading<'a> {
    pdf: &'a ifpdf_model::Document,
    /// The pages are shown by their media box ([`Document::by_media`]): a comment is cut by it.
    media: bool,
    cancel: &'a Cancel,
    /// The items are those of a file beside the PDF: direct, a parent given by its name.
    beside: bool,
}

/// A value past its references, a shared one without a copy.
enum Found<'a> {
    Direct(&'a Object),
    Shared(Value),
}

impl Found<'_> {
    fn object(&self) -> Option<&Object> {
        match self {
            Found::Direct(object) => Some(object),
            Found::Shared(value) => value.object(),
        }
    }

    fn dict(&self) -> Option<&Dict> {
        self.object().and_then(Object::as_dict)
    }
}

impl Reading<'_> {
    /// The object at the end of the chain of references from `id`.
    fn end(&self, id: ObjId) -> Result<ObjId, Unread> {
        match self.pdf.follow(id) {
            Ok(Chain::End(end)) => Ok(end),
            Ok(Chain::Loop(_)) | Err(_) => Err(Unread),
        }
    }

    /// `object` past its references; none where it is absent or null.
    fn find<'v>(&self, object: Option<&'v Object>) -> Result<Option<Found<'v>>, Unread> {
        match object {
            None | Some(Object::Null) => Ok(None),
            Some(Object::Ref(id)) => {
                let value = self.pdf.value(self.end(*id)?).map_err(|_| Unread)?;
                Ok(value
                    .filter(|value| !matches!(value.object(), Some(Object::Null)))
                    .map(Found::Shared))
            }
            Some(direct) => Ok(Some(Found::Direct(direct))),
        }
    }

    /// `/Annots` of `page`, an array.
    fn annots<'v>(&self, page: &'v Page<'_>) -> Result<Option<Found<'v>>, Unread> {
        let found = self.find(page.dict().get(b"Annots"))?;
        match found.as_ref().map(Found::object) {
            None | Some(Some(Object::Array(_))) => Ok(found),
            Some(_) => Err(Unread),
        }
    }

    /// The comments of `page`, added to `comments`.
    fn page(
        &self,
        page: &Page<'_>,
        annots: &Found<'_>,
        comments: &mut Comments,
        budget: &mut Budget,
    ) -> Result<(), Stopped> {
        let Some(Object::Array(annots)) = annots.object() else {
            return Ok(());
        };
        let links = self.links(annots, &mut comments.unread)?;
        let threads = self.threads(&links)?;
        self.list(page, (annots, &links, &threads), comments, budget)
    }

    /// The comments of `links`, one for each of [`heads`] and in their order, added to `comments`.
    fn list(
        &self,
        page: &Page<'_>,
        (annots, links, threads): (&[Object], &[Link], &Threads),
        comments: &mut Comments,
        budget: &mut Budget,
    ) -> Result<(), Stopped> {
        // The links of each thread in their order, one stretch a thread.
        let listed = |index: &usize| matches!(links.get(*index), Some(link) if matches!(link.role, Role::Comment(_)));
        let mut order: Vec<usize> = (0..links.len()).filter(listed).collect();
        let head = |index: usize| threads.head.get(index).copied().unwrap_or(index);
        order.sort_by_key(|&index| head(index));
        let page_box = match self.media {
            true => page.media_box(),
            false => page.crop_box(),
        };
        for thread in order.chunk_by(|&a, &b| head(a) == head(b)) {
            go_on(self.cancel)?;
            if comments.items.len() == COMMENTS {
                comments.cut = true;
                return Ok(());
            }
            let parts = Parts {
                annots,
                links,
                threads,
                thread,
            };
            let (comment, cut) =
                self.comment(&parts, (page.number(), page_box), budget, comments)?;
            comments.items.extend(comment);
            comments.cut = cut;
            if cut {
                return Ok(());
            }
        }
        Ok(())
    }

    /// The items of `annots` as links, each once; `unread` grows by those that cannot be read.
    fn links(&self, annots: &[Object], unread: &mut usize) -> Result<Vec<Link>, Stopped> {
        let mut links: Vec<Link> = Vec::new();
        // The parents as the items give them, till every item is known.
        let mut parents: Vec<Option<Parent>> = Vec::new();
        // By the reference as written and by the end of its chain.
        let mut known: BTreeMap<ObjId, Option<usize>> = BTreeMap::new();
        // Of a file beside the PDF: the link of each item, and the first one of each name.
        let mut placed: BTreeMap<usize, usize> = BTreeMap::new();
        let mut named: BTreeMap<String, usize> = BTreeMap::new();
        for (index, item) in annots.iter().enumerate() {
            go_on(self.cancel)?;
            let at = match item {
                Object::Ref(id) => {
                    if known.contains_key(id) {
                        continue;
                    }
                    let end = self.end(*id).unwrap_or(*id);
                    if let Some(&seen) = known.get(&end) {
                        known.insert(*id, seen);
                        continue;
                    }
                    known.insert(*id, None);
                    known.insert(end, None);
                    At::Object(end)
                }
                _ => At::Index(index),
            };
            let found = self.item(annots, at).ok();
            let dict = found.as_ref().and_then(Found::dict);
            let Some((link, parent)) = dict.and_then(|dict| self.link(dict, at).ok()) else {
                *unread += 1;
                continue;
            };
            if self.beside {
                placed.insert(index, links.len());
                if let Some(name) = dict.and_then(|dict| self.own_name(dict)) {
                    named.entry(name).or_insert(links.len());
                }
            }
            if let (Object::Ref(id), At::Object(end)) = (item, at) {
                known.insert(*id, Some(links.len()));
                known.insert(end, Some(links.len()));
            }
            links.push(link);
            parents.push(parent);
        }
        for (link, parent) in links.iter_mut().zip(parents) {
            go_on(self.cancel)?;
            link.parent = match parent {
                None => None,
                Some(Parent::Object(id)) => match known.get(&id) {
                    Some(&index) => index,
                    None => self
                        .end(id)
                        .ok()
                        .and_then(|end| known.get(&end).copied().flatten()),
                },
                Some(Parent::Index(index)) => placed.get(&index).copied(),
                Some(Parent::Name(name)) => {
                    let found = named.get(&name).copied();
                    link.lost = found.is_none().then_some(name);
                    found
                }
            };
        }
        Ok(links)
    }

    fn item<'v>(&self, annots: &'v [Object], at: At) -> Result<Found<'v>, Unread> {
        let found = match at {
            At::Object(id) => (self.pdf.value(id).map_err(|_| Unread)?).map(Found::Shared),
            At::Index(index) => annots.get(index).map(Found::Direct),
        };
        found.ok_or(Unread)
    }

    /// The link of the annotation `dict`, and what it refers to.
    fn link(&self, dict: &Dict, at: At) -> Result<(Link, Option<Parent>), Unread> {
        let subtype = self.find(dict.get(b"Subtype"))?.ok_or(Unread)?;
        let subtype = subtype.object().and_then(Object::as_name).ok_or(Unread)?;
        let flags = self.whole(dict, b"F").unwrap_or(0);
        let [hidden, print, no_view] = [1, 2, 5].map(|bit| flags & (1 << bit) != 0);
        let prints = print && !hidden;
        let role = match (self.word(dict, b"StateModel"), CommentKind::of(subtype)) {
            (Some(model), _) => Role::State(if model == "Review" {
                self.said(dict)
            } else {
                Said::Nothing
            }),
            (None, Some(kind)) if prints || !(hidden || no_view) => Role::Comment(kind),
            (None, _) => Role::Other,
        };
        let group = matches!(
            self.find(dict.get(b"RT")),
            Ok(Some(found)) if found.object().and_then(Object::as_name) == Some(b"Group")
        );
        let link = Link {
            at,
            role,
            prints,
            group,
            parent: None,
            lost: None,
        };
        let parent = match dict.get(b"IRT") {
            Some(Object::Ref(id)) => Some(Parent::Object(*id)),
            Some(Object::Int(index)) if self.beside => {
                usize::try_from(*index).ok().map(Parent::Index)
            }
            Some(Object::Str(_)) if self.beside => self.text_name(dict, b"IRT").map(Parent::Name),
            _ => None,
        };
        Ok((link, parent))
    }

    fn said(&self, dict: &Dict) -> Said {
        match self.word(dict, b"State").as_deref() {
            Some("Accepted") => Said::State(State::Accepted),
            Some("Rejected") => Said::State(State::Rejected),
            Some("Cancelled") => Said::State(State::Canceled),
            Some("Completed") => Said::State(State::Completed),
            // Of the model `Review` the default (Table 172).
            Some("None") | None => Said::Withdrawn,
            Some(_) => Said::Nothing,
        }
    }

    fn whole(&self, dict: &Dict, key: &[u8]) -> Option<i64> {
        self.find(dict.get(key)).ok()??.object()?.as_int()
    }

    /// A short text string that is one of a few words; a longer one is cut.
    fn word(&self, dict: &Dict, key: &[u8]) -> Option<String> {
        self.name(dict, key, 16)
    }

    /// A text string of at most `limit` characters, the rest of a longer one left out; none for an
    /// empty one.
    fn name(&self, dict: &Dict, key: &[u8], limit: usize) -> Option<String> {
        let found = self.find(dict.get(key)).ok()??;
        let Some(Object::Str(bytes)) = found.object() else {
            return None;
        };
        let (mut name, _) = decoded(bytes, Limit::Characters(limit));
        if let Some((end, _)) = name.char_indices().nth(limit) {
            name.truncate(end);
        }
        (!name.is_empty()).then_some(name)
    }

    /// `/NM`: a longer one than [`NAME`] is left out, for a cut one may be another's too.
    fn own_name(&self, dict: &Dict) -> Option<String> {
        self.text_name(dict, b"NM")
    }

    /// The name of an annotation under `key`, as [`Reading::own_name`].
    fn text_name(&self, dict: &Dict, key: &[u8]) -> Option<String> {
        let found = self.find(dict.get(key)).ok()??;
        let Some(Object::Str(bytes)) = found.object() else {
            return None;
        };
        let (name, whole) = decoded(bytes, Limit::Characters(NAME));
        (whole && !name.is_empty() && name.chars().count() <= NAME).then_some(name)
    }

    /// The text of an annotation, at most [`TEXT`] bytes.
    fn text(&self, dict: &Dict, kind: CommentKind) -> Result<String, Unread> {
        let read = |key: &[u8]| match self.find(dict.get(key))? {
            None => Ok(String::new()),
            Some(found) => match found.object() {
                Some(Object::Str(bytes)) => {
                    let (mut text, _) = decoded(bytes, Limit::Bytes(TEXT));
                    text.truncate(text.floor_char_boundary(TEXT));
                    Ok(text)
                }
                _ => Err(Unread),
            },
        };
        let text = read(b"Contents")?;
        if text.is_empty() && kind == CommentKind::Stamp {
            return read(b"Subj");
        }
        Ok(text)
    }

    /// `/M`, as written where it is no date; `/CreationDate` where that is absent or empty, and only
    /// as a date.
    fn date(&self, dict: &Dict) -> Option<Written> {
        if let Some(text) = self.name(dict, b"M", 32) {
            if let Some(date) = date(&text) {
                return Some(Written::Date(date));
            }
            let line = |c: char| if c.is_control() { ' ' } else { c };
            let words: String = text.chars().map(line).collect();
            let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
            if !words.is_empty() {
                return Some(Written::Words(words));
            }
        }
        date(&self.name(dict, b"CreationDate", 32)?).map(Written::Date)
    }

    /// The name of an attached file (`/FS`), a string or a file specification; none of its bytes is
    /// read.
    fn attachment(&self, dict: &Dict) -> Option<String> {
        self.name(dict, b"FS", NAME).or_else(|| {
            let file = self.find(dict.get(b"FS")).ok()??;
            let file = file.dict()?;
            (self.name(file, b"UF", NAME)).or_else(|| self.name(file, b"F", NAME))
        })
    }

    /// `/Rect` cut to `page`; none where it is not four finite numbers or lies off it.
    fn rect(&self, dict: &Dict, page: Rect) -> Option<Rect> {
        let found = self.find(dict.get(b"Rect")).ok()??;
        let Some(Object::Array(items)) = found.object() else {
            return None;
        };
        let [a, b, c, d] = items.as_slice() else {
            return None;
        };
        let number = |object| {
            let found = self.find(Some(object)).ok()??;
            match found.object()? {
                Object::Int(value) => Some(*value as f64),
                Object::Real(real) => Some(real.value()).filter(|value| value.is_finite()),
                _ => None,
            }
        };
        let [x1, y1, x2, y2] = [number(a)?, number(b)?, number(c)?, number(d)?];
        let cut = Rect {
            left: x1.min(x2).max(page.left),
            bottom: y1.min(y2).max(page.bottom),
            right: x1.max(x2).min(page.right),
            top: y1.max(y2).min(page.top),
        };
        (cut.left <= cut.right && cut.bottom <= cut.top).then_some(cut)
    }

    /// Who is whose part, reply and status. Each link is walked once: what a walk finds is
    /// remembered for every link on its way.
    fn threads(&self, links: &[Link]) -> Result<Threads, Stopped> {
        let comment = |index: usize| matches!(links.get(index), Some(link) if matches!(link.role, Role::Comment(_)));
        let parent = |index: usize| links.get(index).and_then(|link| link.parent);
        // A comment that refers to what is not in the list is a comment by itself.
        let head = self.ends(links.len(), |index| {
            parent(index).filter(|&parent| comment(index) && comment(parent))
        })?;
        let of = self.ends(links.len(), |index| {
            let group = links.get(index).is_some_and(|link| link.group);
            let own = head.get(index) == Some(&index);
            parent(index).filter(|&to| group && !own && comment(index) && comment(to))
        })?;
        // A state's owner is the first link along the way that is no state.
        let state = |index: usize| {
            links.get(index).and_then(|link| match link.role {
                Role::State(said) => Some(said),
                Role::Comment(_) | Role::Other => None,
            })
        };
        let owner = self.ends(links.len(), |index| {
            state(index).and_then(|_| parent(index))
        })?;
        let mut status = vec![None; links.len()];
        for index in 0..links.len() {
            if !matches!(state(index), Some(Said::State(_) | Said::Withdrawn)) {
                continue;
            }
            let owner = owner.get(index).copied().filter(|&owner| comment(owner));
            if let Some(slot) = owner
                .and_then(|owner| of.get(owner))
                .and_then(|&owner| status.get_mut(owner))
            {
                *slot = Some(index);
            }
        }
        Ok(Threads {
            of,
            head,
            owner,
            status,
        })
    }

    /// For each of `count` indices the last one along `next`; in a loop the least of the loop.
    fn ends(
        &self,
        count: usize,
        next: impl Fn(usize) -> Option<usize>,
    ) -> Result<Vec<usize>, Stopped> {
        let mut ends: Vec<Option<usize>> = vec![None; count];
        // The step of the present walk that met an index.
        let mut met: Vec<Option<usize>> = vec![None; count];
        let mut way = Vec::new();
        for start in 0..count {
            let mut at = start;
            let end = loop {
                go_on(self.cancel)?;
                if let Some(&Some(end)) = ends.get(at) {
                    break end;
                }
                if let Some(&Some(step)) = met.get(at) {
                    break (way.get(step..).and_then(|ring| ring.iter().min()))
                        .copied()
                        .unwrap_or(at);
                }
                if let Some(slot) = met.get_mut(at) {
                    *slot = Some(way.len());
                }
                way.push(at);
                match next(at).filter(|&to| to < count) {
                    Some(to) => at = to,
                    None => break at,
                }
            };
            for index in way.drain(..) {
                if let Some(slot) = ends.get_mut(index) {
                    *slot = Some(end);
                }
            }
        }
        Ok((ends.into_iter().enumerate())
            .map(|(index, end)| end.unwrap_or(index))
            .collect())
    }

    /// The comment of a thread, none where it does not fit in `budget`, and whether the reading
    /// ends here.
    fn comment(
        &self,
        parts: &Parts<'_>,
        (number, page): (usize, Rect),
        budget: &mut Budget,
        comments: &mut Comments,
    ) -> Result<(Option<Comment>, bool), Stopped> {
        let head = parts
            .thread
            .first()
            .and_then(|&index| parts.threads.head.get(index));
        let Some(&head) = head else {
            return Ok((None, false));
        };
        let mut place: Option<Rect> = None;
        let mut prints = false;
        for &index in parts.thread {
            go_on(self.cancel)?;
            prints |= parts.links.get(index).is_some_and(|link| link.prints);
            if parts.threads.of.get(index) != Some(&head) {
                continue;
            }
            let Ok(found) = self.part(parts, index) else {
                continue;
            };
            let rect = found.dict().and_then(|dict| self.rect(dict, page));
            place = match (place, rect) {
                (Some(a), Some(b)) => Some(Rect {
                    left: a.left.min(b.left),
                    bottom: a.bottom.min(b.bottom),
                    right: a.right.max(b.right),
                    top: a.top.max(b.top),
                }),
                (a, b) => a.or(b),
            };
        }
        let Some((first, attachment)) = self.said_by(parts, head, budget, &mut comments.unread)
        else {
            return Ok((None, true));
        };
        let place = place.unwrap_or(page);
        let mut comment = Comment {
            page: number,
            kind: first.kind,
            place: [place.left, place.bottom, place.right, place.top]
                .map(|side| side.clamp(-FAR, FAR)),
            author: first.author,
            date: first.date,
            text: first.text,
            attachment,
            prints,
            status: first.status,
            replies: Vec::new(),
            name: first.name,
            object: first.object,
        };
        for &index in parts.thread {
            go_on(self.cancel)?;
            if index == head || parts.threads.of.get(index) != Some(&index) {
                continue;
            }
            match self.said_by(parts, index, budget, &mut comments.unread) {
                Some((reply, _)) => comment.replies.push(reply),
                None => return Ok((Some(comment), true)),
            }
        }
        Ok((Some(comment), false))
    }

    fn part<'v>(&self, parts: &Parts<'v>, index: usize) -> Result<Found<'v>, Unread> {
        let link = parts.links.get(index).ok_or(Unread)?;
        self.item(parts.annots, link.at)
    }

    /// What the comment or the reply `index` says, and the file attached to it; none where it does
    /// not fit in `budget`.
    fn said_by(
        &self,
        parts: &Parts<'_>,
        index: usize,
        budget: &mut Budget,
        unread: &mut usize,
    ) -> Option<(Reply, Option<String>)> {
        budget.items = budget.items.checked_sub(1)?;
        let link = parts.links.get(index)?;
        let Role::Comment(kind) = link.role else {
            return None;
        };
        let found = self.part(parts, index).ok();
        let empty = Dict::default();
        let dict = found.as_ref().and_then(Found::dict).unwrap_or(&empty);
        let text = self.text(dict, kind).unwrap_or_else(|Unread| {
            *unread += 1;
            String::new()
        });
        let attachment = (kind == CommentKind::Attachment)
            .then(|| self.attachment(dict))
            .flatten();
        let status = parts.threads.status.get(index).copied().flatten();
        let status = status.and_then(|index| match parts.links.get(index)?.role {
            Role::State(Said::State(state)) => Some(Status {
                state,
                author: (self.part(parts, index).ok())
                    .and_then(|found| self.name(found.dict()?, b"T", NAME)),
            }),
            _ => None,
        });
        let reply = Reply {
            kind,
            author: self.name(dict, b"T", NAME),
            date: self.date(dict),
            text,
            status,
            name: self.own_name(dict),
            object: match link.at {
                At::Object(id) => Some([id.num, u32::from(id.r#gen)]),
                At::Index(_) => None,
            },
        };
        let who = reply
            .status
            .as_ref()
            .and_then(|status| status.author.as_ref());
        let names = [
            reply.author.as_ref(),
            reply.name.as_ref(),
            attachment.as_ref(),
            who,
        ];
        let names: usize = names.into_iter().flatten().map(String::len).sum();
        budget.bytes = budget.bytes.checked_sub(names + reply.text.len())?;
        Some((reply, attachment))
    }
}

/// A thread and the page it is on.
struct Parts<'a> {
    annots: &'a [Object],
    links: &'a [Link],
    threads: &'a Threads,
    /// The links of the thread in the order of `/Annots`: a reply may stand before its head.
    thread: &'a [usize],
}

/// The first link of each thread listed, ascending: the comments of a page in their order.
fn heads(links: &[Link], threads: &Threads) -> Vec<usize> {
    (links.iter().enumerate())
        .filter(|(index, link)| {
            matches!(link.role, Role::Comment(_)) && threads.head.get(*index) == Some(index)
        })
        .map(|(index, _)| index)
        .collect()
}

/// How much of a text string is decoded: of the text it gives.
#[derive(Clone, Copy)]
enum Limit {
    Bytes(usize),
    Characters(usize),
}

/// The text string `bytes`, of a long one a beginning not under `limit`, and whether it is all of
/// it. The cut goes between characters.
fn decoded(bytes: &[u8], limit: Limit) -> (String, bool) {
    let limit = looked_at(bytes, limit);
    let Some(head) = bytes.get(..limit).filter(|_| limit < bytes.len()) else {
        return (text(bytes), true);
    };
    let high = |byte: u8| (0xD8..=0xDB).contains(&byte);
    let head = match head {
        [0xFE, 0xFF, .., unit, _] if high(*unit) => head.get(..limit - 2),
        [0xEF, 0xBB, 0xBF, rest @ ..] => {
            // A character's first byte is among the last four.
            let begun = rest
                .iter()
                .rev()
                .take(4)
                .position(|byte| byte & 0xC0 != 0x80);
            begun.and_then(|back| head.get(..limit - back - 1))
        }
        _ => Some(head),
    };
    (text(head.unwrap_or_default()), false)
}

/// How many of `bytes` [`decoded`] looks at for `limit`, whether they are there or not.
fn looked_at(bytes: &[u8], limit: Limit) -> usize {
    // What the text takes at most in UTF-16BE, UTF-8 and PDFDocEncoding, and a character more.
    let [utf16, utf8, doc] = match limit {
        Limit::Bytes(limit) => [2 * limit, limit, limit],
        Limit::Characters(limit) => [4 * limit, 4 * limit, limit],
    };
    match bytes {
        [0xFE, 0xFF, ..] => utf16 + 2 + 4,
        [0xEF, 0xBB, 0xBF, ..] => utf8 + 3 + 4,
        _ => doc + 1,
    }
}

/// A date of ISO 32000-1, 7.9.4: `D:YYYYMMDDHHmmSSOHH'mm'`, the parts after the year at will, and
/// nothing beside it. `D:` and the last apostrophe may be missing.
fn date(text: &str) -> Option<CommentDate> {
    let text = text.strip_prefix("D:").unwrap_or(text);
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    if !(4..=14).contains(&digits) || digits % 2 != 0 {
        return None;
    }
    let (written, zone) = text.split_at(digits);
    let offset = match zone {
        "" => None,
        // Only behind a time.
        _ if digits < 10 => return None,
        _ => Some(offset(zone)?),
    };
    let part = |range: Range<usize>, least: u8, most: u8, absent: u8| match written.get(range) {
        Some(part) => part
            .parse()
            .ok()
            .filter(|value| (least..=most).contains(value)),
        None => Some(absent),
    };
    Some(CommentDate {
        year: written.get(..4)?.parse().ok()?,
        month: part(4..6, 1, 12, 1)?,
        day: part(6..8, 1, 31, 1)?,
        hour: part(8..10, 0, 23, 0)?,
        minute: part(10..12, 0, 59, 0)?,
        second: part(12..14, 0, 59, 0)?,
        offset,
    })
}

/// `Z`, or a sign, with the hours and the minutes: `HH`, `HH'mm`, an apostrophe behind each at will.
fn offset(zone: &str) -> Option<i16> {
    let (sign, rest) = match zone.split_at_checked(1)? {
        ("Z", "") => return Some(0),
        ("Z", rest) => (0, rest),
        ("+", rest) => (1, rest),
        ("-", rest) => (-1, rest),
        _ => return None,
    };
    let rest = rest.strip_suffix('\'').unwrap_or(rest);
    let (hours, minutes) = rest.split_once('\'').unwrap_or((rest, "00"));
    let part = |part: &str, under: i16| {
        let two = part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_digit());
        let value: i16 = part.parse().ok()?;
        (two && value < under).then_some(value)
    };
    let minutes = part(hours, 24)? * 60 + part(minutes, 60)?;
    (sign != 0 || minutes == 0).then_some(sign * minutes)
}

#[cfg(test)]
mod tests {
    use ifpdf_host::Cancel;

    use super::{
        COMMENTS, CommentDate, CommentKind, Comments, NAME, OnPage, State, Status, Stopped, TEXT,
        TEXTS, Written, read,
    };
    use crate::Document;
    use crate::testing::{assemble, comments_pdf};

    fn read_all(pdf: Vec<u8>) -> Comments {
        let document = Document::open(pdf).expect("the file opens");
        read(&document, &Cancel::new()).expect("nobody stops it")
    }

    /// every rule of the design's B on the file that has a comment for each.
    #[test]
    fn the_comments_of_a_file_are_read_as_threads() {
        let comments = read_all(comments_pdf());
        let status = |state, who: &str| {
            Some(Status {
                state,
                author: Some(who.to_owned()),
            })
        };
        let page = [0.0, 0.0, 400.0, 300.0];
        // By comment: page, object, kind, place, text, whether it prints, status.
        let expected = [
            (
                1,
                10,
                CommentKind::Note,
                [20.0, 240.0, 40.0, 260.0],
                "The red is too dark.",
                true,
                status(State::Rejected, "Boris"),
            ),
            (
                1,
                17,
                CommentKind::Insertion,
                [60.0, 198.0, 110.0, 212.0],
                "новый\rtext",
                true,
                status(State::Canceled, "Anna"),
            ),
            (
                1,
                21,
                CommentKind::Highlight,
                [150.0, 100.0, 250.0, 120.0],
                "",
                false,
                None,
            ),
            (
                1,
                23,
                CommentKind::Rectangle,
                [300.0, 40.0, 380.0, 90.0],
                "On paper alone",
                true,
                None,
            ),
            (
                2,
                30,
                CommentKind::Attachment,
                [20.0, 260.0, 34.0, 280.0],
                "See the file",
                false,
                None,
            ),
            (
                2,
                31,
                CommentKind::Ellipse,
                [100.0, 200.0, 150.0, 250.0],
                "First",
                false,
                None,
            ),
            (
                2,
                33,
                CommentKind::Note,
                [300.0, 200.0, 320.0, 220.0],
                "Of page 1",
                false,
                None,
            ),
            (
                2,
                34,
                CommentKind::Rectangle,
                [50.0, 50.0, 400.0, 100.0],
                "Far",
                false,
                None,
            ),
            (2, 35, CommentKind::Stamp, page, "Approved", true, None),
        ];
        let found: Vec<_> = (comments.items.iter())
            .map(|c| {
                let object = c.object.map_or(0, |[number, _]| number);
                (
                    c.page,
                    object,
                    c.kind,
                    c.place,
                    c.text.as_str(),
                    c.prints,
                    c.status.clone(),
                )
            })
            .collect();
        assert_eq!(found, expected);
        // The item without an object, and the page whose `/Annots` is a number.
        assert_eq!(comments.unread, 1);
        assert_eq!(comments.unread_pages, [[3, 3]]);
        assert!(!comments.cut);
        let unread = comments.unread_on.clone();
        assert_eq!(unread.len(), 1);
        for page in 1..=4 {
            let listed: Vec<_> = (comments.items.iter())
                .filter(|comment| comment.page == page)
                .map(|comment| comment.place)
                .collect();
            let wanted = match listed.is_empty() {
                _ if page == 3 || unread.contains(&page) => OnPage::NotWhole,
                true => OnPage::None,
                false => OnPage::Places(listed),
            };
            assert_eq!(comments.on_page(page), wanted, "page {page}");
        }

        let replies: Vec<Vec<_>> = (comments.items.iter())
            .map(|c| {
                (c.replies.iter())
                    .map(|r| (r.text.as_str(), r.status.clone()))
                    .collect()
            })
            .collect();
        let mut threads = vec![Vec::new(); expected.len()];
        threads[0] = vec![
            ("Which red?", status(State::Completed, "Carl")),
            ("The one of the logo.", None),
        ];
        threads[5] = vec![("Second", None)];
        assert_eq!(replies, threads);

        let note = &comments.items[0];
        assert_eq!(note.author.as_deref(), Some("Anna"));
        assert_eq!(note.name.as_deref(), Some("note-1"));
        let date = CommentDate {
            year: 2026,
            month: 1,
            day: 6,
            hour: 9,
            minute: 13,
            second: 0,
            offset: Some(60),
        };
        assert_eq!(note.date, Some(Written::Date(date)));
        let created = CommentDate {
            hour: 10,
            minute: 15,
            offset: Some(0),
            ..date
        };
        assert_eq!(note.replies[0].date, Some(Written::Date(created)));
        assert_eq!(comments.items[1].author.as_deref(), Some("Boris"));
        assert_eq!(comments.items[4].attachment.as_deref(), Some("fixes.docx"));
    }

    /// A page of `annots`, the objects from number 4 on `more`.
    fn page_of(annots: &str, more: Vec<Vec<u8>>) -> Vec<u8> {
        let page =
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [{annots}] >>");
        let mut objects = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            page.into_bytes(),
        ];
        objects.extend(more);
        assemble(&objects, "")
    }

    /// neither names, references nor strings shared by many make the reading long or large.
    #[test]
    fn a_reading_is_bounded() {
        const MANY: usize = 100_000;
        let note = b"<< /Subtype /Text /Rect [0 0 9 9] /Contents (One) >>".to_vec();
        let named = read_all(page_of(&"4 0 R ".repeat(MANY), vec![note.clone()]));
        assert_eq!(named.items.len(), 1);

        // Each state refers to the one before, the first to the note.
        let refs: String = (4..=4 + MANY).map(|n| format!("{n} 0 R ")).collect();
        let mut objects = vec![note];
        objects.extend((4..4 + MANY).map(|before| {
            format!(
                "<< /Subtype /Text /F 30 /IRT {before} 0 R /StateModel (Review) \
                 /State (Accepted) >>"
            )
            .into_bytes()
        }));
        let states = read_all(page_of(&refs, objects));
        assert_eq!(states.items.len(), 1);
        assert_eq!(
            states.items[0].status.as_ref().map(|s| s.state),
            Some(State::Accepted)
        );

        // Three bytes a character in UTF-8, so the cut at 64 KiB falls inside one.
        let mut shared = b"(\xEF\xBB\xBF".to_vec();
        shared.extend("\u{2026}".repeat((1 << 20) / 3).as_bytes());
        shared.push(b')');
        let refs: String = (0..COMMENTS).map(|n| format!("{} 0 R ", n + 5)).collect();
        let mut objects = vec![shared];
        objects.extend((0..COMMENTS).map(|_| {
            b"<< /Subtype /Text /Rect [0 0 9 9] /Contents 4 0 R /T 4 0 R /NM 4 0 R >>".to_vec()
        }));
        let pdf = page_of(&refs, objects);
        let strings = read_all(pdf.clone());
        assert!(strings.cut);
        let mut bytes = 0;
        for comment in &strings.items {
            assert_eq!(comment.text, "\u{2026}".repeat(TEXT / 3));
            let author = comment.author.as_deref().expect("an author");
            assert_eq!(author, "\u{2026}".repeat(NAME));
            assert_eq!(comment.name, None);
            bytes += comment.text.len() + author.len();
        }
        // As many as fit, and no more.
        assert!(bytes <= TEXTS && bytes + TEXT + 3 * NAME > TEXTS, "{bytes}");

        let document = Document::open(pdf).expect("the file opens");
        let cancel = Cancel::new();
        cancel.cancel();
        assert_eq!(read(&document, &cancel), Err(Stopped));
    }
}
