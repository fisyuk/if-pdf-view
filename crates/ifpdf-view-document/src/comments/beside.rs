//! The comments of the FDF and XFDF files beside a PDF:
//! each form is brought to what the walk of the PDF's own comments looks at, for
//! each page a list of direct dictionaries. Then what the PDF or the file before has already is left
//! out, and a parent that the file only names is looked for among the PDF's own.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};

use ifpdf_host::Cancel;
use ifpdf_model::{Dict, Name, Object, Page};

use super::{
    At, Budget, Comment, Comments, Found, Limit, Link, NAME, Reading, Reply, Role, Said, State,
    Stopped, TEXTS, Threads, WITH_REPLIES, fdf, go_on, heads, looked_at, xfdf,
};
use crate::Document;

/// The largest file read, in bytes: attached files and appearances stand in it as text.
pub const BESIDE_BYTES: u64 = 32 << 20;
/// The most annotations taken of a file.
const ANNOTATIONS: usize = 200_000;
/// The most bytes of the strings of all of them, one shared by many counted for each.
const STRINGS: usize = 32 << 20;
/// The deepest nesting of an annotation.
pub(super) const DEPTH: usize = 64;

/// What a file beside a PDF is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BesideForm {
    /// "XML Forms Data Format Specification", version 3.0.
    Xfdf,
    /// ISO 32000-1, 12.7.7.
    Fdf,
}

/// Why nothing of a file is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Larger than [`BESIDE_BYTES`].
    Large,
    /// Not of its form.
    Form,
    /// An XFDF file that is not in UTF-8.
    Encoding,
    Encrypted,
}

/// Which version of the PDF a file was made for, by the two parts of `/ID` (ISO 32000-1, 14.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VersionOf {
    Same,
    /// The second part differs.
    Other,
    /// The first part differs.
    OtherPdf,
    /// The PDF or the file has none.
    Unknown,
}

/// The comments of a file beside a PDF.
#[derive(Clone, Debug, PartialEq)]
pub struct Beside {
    /// Those that neither the PDF nor a file before has, in the order of [`Comments::items`].
    pub items: Vec<BesideComment>,
    pub version: VersionOf,
    /// The last status given to each comment and reply of the PDF, in their order.
    pub statuses: Vec<StatusGiven>,
    /// Statuses of what is not found or not listed.
    pub statuses_unplaced: usize,
    /// The comments and statuses that the PDF, or a file before, has already.
    pub repeated: usize,
    /// The comments, replies and statuses on pages that the PDF does not have.
    pub elsewhere: usize,
    /// The items that could not be read, a comment listed without its text among them.
    pub unread: usize,
    /// A limit ended the reading: the file has more.
    pub cut: bool,
    /// The byte from which on the file is damaged and nothing is read.
    pub damaged: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BesideComment {
    pub comment: Comment,
    /// The number of the PDF's comment it answers, where the file does not have that one.
    pub reply_to: Option<usize>,
    /// Its place among the annotations of the file, from 1, all of them counted: the elements in
    /// `annots`, or the items of `/Annots`.
    pub nth: usize,
}

/// A status a file gives to a comment that only the PDF has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusGiven {
    /// The comment's number.
    pub comment: usize,
    /// Of a reply in its thread, that one's `/NM`.
    pub reply: Option<String>,
    /// None takes a status back.
    pub state: Option<State>,
    pub author: Option<String>,
}

/// The comments of `files`, each in its form, beside `document`, whose own comments are `own`; for
/// each file by itself, those the PDF or a file before has left out. None for a document that is
/// not a PDF. `cancel` is looked at for each item. Run it on a worker.
pub fn read_beside(
    document: &Document,
    own: &Comments,
    files: &[(BesideForm, &[u8])],
    cancel: &Cancel,
) -> Result<Vec<Result<Beside, Refusal>>, Stopped> {
    let mut read: Vec<Result<Beside, Refusal>> = Vec::new();
    let Some(pdf) = document.engine() else {
        return Ok(read);
    };
    let reading = |beside| Reading {
        pdf,
        media: document.shows_media(),
        cancel,
        beside,
    };
    let (pdf, file) = (reading(false), reading(true));
    // Those listed so far, by what they say: of which file, none for the PDF, and which there.
    let mut listed: BTreeMap<u64, Vec<(Option<usize>, usize)>> = BTreeMap::new();
    if !files.is_empty() {
        for (index, comment) in own.items.iter().enumerate() {
            go_on(cancel)?;
            if let Some(said) = said(comment) {
                listed.entry(said).or_default().push((None, index));
            }
        }
    }
    for (form, bytes) in files {
        if bytes.len() as u64 > BESIDE_BYTES {
            read.push(Err(Refusal::Large));
            continue;
        }
        let brought = match form {
            BesideForm::Xfdf => xfdf::read(bytes, cancel)?,
            BesideForm::Fdf => fdf::read(bytes, cancel)?,
        };
        let brought = match brought {
            Ok(brought) => brought,
            Err(refusal) => {
                read.push(Err(refusal));
                continue;
            }
        };
        let mut beside = threads(&pdf, &file, own, brought)?;
        let mut kept = Vec::new();
        for item in std::mem::take(&mut beside.items) {
            go_on(cancel)?;
            if let Some(said) = said(&item.comment) {
                let same = listed.entry(said).or_default();
                let is_same = |&(of, index): &(Option<usize>, usize)| {
                    let other = match of {
                        None => own.items.get(index),
                        Some(of) => match read.get(of) {
                            Some(Ok(file)) => file.items.get(index).map(|item| &item.comment),
                            _ => None,
                        },
                    };
                    other.is_some_and(|other| repeats(other, &item.comment))
                };
                if same.iter().any(is_same) {
                    beside.repeated += 1;
                    continue;
                }
                same.push((Some(read.len()), kept.len()));
            }
            kept.push(item);
        }
        beside.items = kept;
        read.push(Ok(beside));
    }
    Ok(read)
}

/// The threads of `brought` by the walk `file`, with what they say of the comments `own` of `pdf`.
fn threads(
    pdf: &Reading<'_>,
    file: &Reading<'_>,
    own: &Comments,
    brought: Brought,
) -> Result<Beside, Stopped> {
    let mut beside = Beside {
        items: Vec::new(),
        version: version(pdf, brought.ids.as_ref()),
        statuses: Vec::new(),
        statuses_unplaced: 0,
        repeated: 0,
        elsewhere: 0,
        unread: brought.unread,
        cut: brought.cut,
        damaged: brought.damage,
    };
    let mut comments = Comments::default();
    let mut budget = Budget {
        items: WITH_REPLIES,
        bytes: TEXTS,
    };
    let mut behind = Vec::new();
    for (index, Items { annots, nths }) in &brought.pages {
        go_on(file.cancel)?;
        let number = index.saturating_add(1);
        let Some(page) = file.pdf.page(number) else {
            for item in annots {
                go_on(file.cancel)?;
                match item.as_dict().map(|dict| file.link(dict, At::Index(0))) {
                    Some(Ok((link, _))) => {
                        beside.elsewhere += usize::from(match link.role {
                            Role::Comment(_) => true,
                            Role::State(said) => said != Said::Nothing,
                            Role::Other => false,
                        });
                    }
                    _ => beside.unread += 1,
                }
            }
            continue;
        };
        let Ok(page) = page else {
            beside.unread += annots.len();
            continue;
        };
        let links = file.links(annots, &mut comments.unread)?;
        let threads = file.threads(&links)?;
        let before = comments.items.len();
        file.list(
            &page,
            (annots, &links, &threads),
            &mut comments,
            &mut budget,
        )?;
        let own = if links.iter().any(|link| link.lost.is_some()) {
            OwnPage::read(pdf, &page, own)?
        } else {
            None
        };
        let listed = comments.items.len() - before;
        for head in heads(&links, &threads).into_iter().take(listed) {
            let link = links.get(head);
            let lost = link.and_then(|link| link.lost.as_ref());
            let to = lost.and_then(|name| own.as_ref()?.find(name));
            let nth = match link.map(|link| link.at) {
                Some(At::Index(index)) => nths.get(index).copied(),
                _ => None,
            };
            behind.push((to.map(|to| to.comment), nth.unwrap_or_default()));
        }
        let page = FilePage {
            annots,
            links: &links,
            threads: &threads,
        };
        statuses(file, &page, own.as_ref(), &mut budget, &mut beside)?;
        if comments.cut || beside.cut && budget.bytes == 0 {
            break;
        }
    }
    beside.unread += comments.unread;
    beside.cut |= comments.cut;
    let items = comments.items.into_iter().zip(behind);
    beside.items = items
        .map(|(comment, (reply_to, nth))| BesideComment {
            comment,
            reply_to,
            nth,
        })
        .collect();
    Ok(beside)
}

/// A page of a file beside the PDF.
struct FilePage<'a> {
    annots: &'a [Object],
    links: &'a [Link],
    threads: &'a Threads,
}

/// The statuses that `page` gives to comments of the PDF alone, or to nothing that is found.
fn statuses(
    file: &Reading<'_>,
    page: &FilePage<'_>,
    own: Option<&OwnPage<'_, '_>>,
    budget: &mut Budget,
    beside: &mut Beside,
) -> Result<(), Stopped> {
    // The last state given to each comment and reply.
    let mut last: BTreeMap<(usize, usize), (Target, usize, Said)> = BTreeMap::new();
    for (index, link) in page.links.iter().enumerate() {
        go_on(file.cancel)?;
        let said = match link.role {
            Role::State(said) if said != Said::Nothing => said,
            _ => continue,
        };
        let owner = page.threads.owner.get(index);
        let Some(owner) = owner.and_then(|&owner| page.links.get(owner)) else {
            continue;
        };
        if matches!(owner.role, Role::Comment(_)) {
            continue;
        }
        let name = owner.lost.as_ref();
        let to = name
            .and_then(|name| own?.find(name))
            .filter(|to| !to.unnamed);
        match to {
            Some(to) => {
                last.insert((to.comment, to.link), (to, index, said));
            }
            None => beside.statuses_unplaced += 1,
        }
    }
    for (to, index, said) in last.into_values() {
        go_on(file.cancel)?;
        let author = page.links.get(index).and_then(|link| {
            let found = file.item(page.annots, link.at).ok()?;
            file.name(found.dict()?, b"T", NAME)
        });
        if own.and_then(|own| own.status(to.link)) == Some((said, author.clone())) {
            beside.repeated += 1;
            continue;
        }
        let bytes = [author.as_ref(), to.reply.as_ref()];
        let bytes: usize = bytes.into_iter().flatten().map(String::len).sum();
        let Some(left) = budget.bytes.checked_sub(bytes) else {
            beside.cut = true;
            budget.bytes = 0;
            return Ok(());
        };
        budget.bytes = left;
        beside.statuses.push(StatusGiven {
            comment: to.comment,
            reply: to.reply,
            state: match said {
                Said::State(state) => Some(state),
                Said::Withdrawn | Said::Nothing => None,
            },
            author,
        });
    }
    Ok(())
}

/// The annotations of a page of the PDF by their names, for a file that names one of them.
struct OwnPage<'a, 'p> {
    reading: &'a Reading<'a>,
    annots: Found<'p>,
    links: Vec<Link>,
    threads: Threads,
    /// The first link of each comment listed, and the number of the first comment.
    heads: Vec<usize>,
    first: usize,
    named: BTreeMap<String, usize>,
}

/// What a name of the PDF leads to.
struct Target {
    /// The comment's number.
    comment: usize,
    /// The link of the comment, or of the reply in its thread.
    link: usize,
    reply: Option<String>,
    /// A reply without a name: nothing can say which one.
    unnamed: bool,
}

impl<'a, 'p> OwnPage<'a, 'p> {
    /// None of a page without `/Annots`, or whose comments are not listed.
    fn read(
        reading: &'a Reading<'a>,
        page: &'p Page<'_>,
        own: &Comments,
    ) -> Result<Option<OwnPage<'a, 'p>>, Stopped> {
        let Ok(Some(annots)) = reading.annots(page) else {
            return Ok(None);
        };
        let Some(Object::Array(items)) = annots.object() else {
            return Ok(None);
        };
        let links = reading.links(items, &mut 0)?;
        let threads = reading.threads(&links)?;
        let mut named = BTreeMap::new();
        for (index, link) in links.iter().enumerate() {
            go_on(reading.cancel)?;
            let found = reading.item(items, link.at).ok();
            let dict = found.as_ref().and_then(Found::dict);
            if let Some(name) = dict.and_then(|dict| reading.own_name(dict)) {
                named.entry(name).or_insert(index);
            }
        }
        let number = page.number();
        let from = own.items.partition_point(|comment| comment.page < number);
        let to = own.items.partition_point(|comment| comment.page <= number);
        let mut heads = heads(&links, &threads);
        heads.truncate(to - from);
        Ok(Some(OwnPage {
            reading,
            annots,
            links,
            threads,
            heads,
            first: from + 1,
            named,
        }))
    }

    fn comment(&self, index: usize) -> bool {
        (self.links.get(index)).is_some_and(|link| matches!(link.role, Role::Comment(_)))
    }

    /// The comment or the reply that the annotation `name` is, is a part of or gives a status to.
    fn find(&self, name: &str) -> Option<Target> {
        let mut index = *self.named.get(name)?;
        if !self.comment(index) {
            index = *self.threads.owner.get(index)?;
        }
        if !self.comment(index) {
            return None;
        }
        let link = *self.threads.of.get(index)?;
        let head = *self.threads.head.get(index)?;
        let place = self.heads.binary_search(&head).ok()?;
        let reply = (link != head).then(|| {
            let at = self.links.get(link)?.at;
            let found = self.reading.item(self.items(), at).ok()?;
            self.reading.own_name(found.dict()?)
        });
        Some(Target {
            comment: self.first + place,
            link,
            unnamed: reply == Some(None),
            reply: reply.flatten(),
        })
    }

    fn items(&self) -> &[Object] {
        match self.annots.object() {
            Some(Object::Array(items)) => items,
            _ => &[],
        }
    }

    /// The last status given to the comment or the reply `link` in the PDF, and by whom.
    fn status(&self, link: usize) -> Option<(Said, Option<String>)> {
        let status = self.threads.status.get(link).copied().flatten()?;
        let link = self.links.get(status)?;
        let Role::State(said) = link.role else {
            return None;
        };
        let found = self.reading.item(self.items(), link.at).ok()?;
        Some((said, self.reading.name(found.dict()?, b"T", NAME)))
    }
}

fn version(pdf: &Reading<'_>, ids: Option<&[Vec<u8>; 2]>) -> VersionOf {
    let own = || {
        let found = pdf.find(pdf.pdf.store().trailer().get(b"ID")).ok()??;
        let Object::Array(parts) = found.object()? else {
            return None;
        };
        let [first, second] = parts.as_slice() else {
            return None;
        };
        let part = |part| match pdf.find(Some(part)).ok()??.object()? {
            Object::Str(bytes) => Some(bytes.clone()),
            _ => None,
        };
        Some([part(first)?, part(second)?])
    };
    let Some(([first, second], [own_first, own_second])) = ids.zip(own()) else {
        return VersionOf::Unknown;
    };
    if *first != own_first {
        VersionOf::OtherPdf
    } else if *second != own_second {
        VersionOf::Other
    } else {
        VersionOf::Same
    }
}

/// A number for all that makes a comment the same one but its place; none of one without a name,
/// which is nobody's repeat.
fn said(comment: &Comment) -> Option<u64> {
    let name = comment.name.as_ref()?;
    let mut hasher = DefaultHasher::new();
    let words = |text: &str, hasher: &mut DefaultHasher| {
        let mut count = 0_usize;
        for word in text.split_whitespace() {
            word.hash(hasher);
            count += 1;
        }
        count.hash(hasher);
    };
    (comment.page, name, comment.kind, &comment.author).hash(&mut hasher);
    (&comment.date, &comment.attachment, &comment.status).hash(&mut hasher);
    words(&comment.text, &mut hasher);
    for reply in &comment.replies {
        (&reply.name, reply.kind, &reply.author).hash(&mut hasher);
        (&reply.date, &reply.status).hash(&mut hasher);
        words(&reply.text, &mut hasher);
    }
    Some(hasher.finish())
}

/// Whether `b` is `a` again: the places within a point on each side, for a writer may round, and the
/// texts but for their white space, for the flat text of a rich one breaks its lines in another way.
fn repeats(a: &Comment, b: &Comment) -> bool {
    let near = (a.place.iter().zip(&b.place)).all(|(a, b)| (a - b).abs() <= 1.0);
    let words = |a: &str, b: &str| a.split_whitespace().eq(b.split_whitespace());
    let same = |a: &Reply, b: &Reply| {
        (&a.name, a.kind, &a.author, &a.date, &a.status)
            == (&b.name, b.kind, &b.author, &b.date, &b.status)
            && words(&a.text, &b.text)
    };
    near && (a.page, a.kind, &a.name, &a.author) == (b.page, b.kind, &b.name, &b.author)
        && (&a.date, &a.attachment, &a.status) == (&b.date, &b.attachment, &b.status)
        && words(&a.text, &b.text)
        && a.replies.len() == b.replies.len()
        && (a.replies.iter().zip(&b.replies)).all(|(a, b)| same(a, b))
}

/// A file as the walk takes it.
#[derive(Default)]
pub(super) struct Brought {
    /// The annotations of each page, 0 the first.
    pub(super) pages: BTreeMap<usize, Items>,
    /// The two parts of the identifier of the PDF it was made for.
    pub(super) ids: Option<[Vec<u8>; 2]>,
    pub(super) unread: usize,
    pub(super) cut: bool,
    pub(super) damage: Option<usize>,
    /// The annotations met, and the bytes of the strings of those taken.
    count: usize,
    strings: usize,
}

/// The annotations of a page of the file.
#[derive(Default)]
pub(super) struct Items {
    /// Dictionaries without a reference. A parent is the index of an item here, or a name.
    pub(super) annots: Vec<Object>,
    /// The place of each in the file ([`BesideComment::nth`]).
    nths: Vec<usize>,
}

impl Brought {
    pub(super) fn new(cut: bool, damage: Option<usize>) -> Brought {
        Brought {
            cut,
            damage,
            ..Brought::default()
        }
    }

    /// Whether one more annotation may be looked at; else the file is cut.
    pub(super) fn another(&mut self) -> bool {
        self.cut |= self.count == ANNOTATIONS;
        self.count += 1;
        !self.cut
    }

    /// Takes an annotation of `page`, the `nth` of the file from 1: its index there, none where the
    /// file is cut before it.
    pub(super) fn put(&mut self, page: usize, dict: Dict, nth: usize) -> Option<usize> {
        self.strings += strings(&dict);
        if self.strings > STRINGS {
            self.cut = true;
            return None;
        }
        let items = self.pages.entry(page).or_default();
        items.annots.push(Object::Dict(dict));
        items.nths.push(nth);
        Some(items.annots.len() - 1)
    }

    /// The item `index` of `page` refers to `parent`: the index of another, or a name.
    pub(super) fn refer(&mut self, (page, index): (usize, usize), parent: Object) {
        let items = self.pages.get_mut(&page);
        if let Some(Object::Dict(dict)) = items.and_then(|items| items.annots.get_mut(index)) {
            dict.insert(Name::new(&b"IRT"[..]), parent);
        }
    }
}

fn strings(dict: &Dict) -> usize {
    let lengths = dict.iter().map(|(_, value)| match value {
        Object::Str(bytes) => bytes.len(),
        Object::Dict(dict) => strings(dict),
        _ => 0,
    });
    lengths.sum()
}

/// How much of the string `bytes` is taken for `limit`: what the walk looks at and a byte more, by
/// which it knows a longer one.
pub(super) fn taken_length(bytes: &[u8], limit: Limit) -> usize {
    bytes.len().min(looked_at(bytes, limit) + 1)
}
