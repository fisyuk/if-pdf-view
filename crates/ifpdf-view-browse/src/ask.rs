//! The drawer Document's own questions of View ([`ifpdf_view_extension::Query::Native`]): what the
//! window makes of the embedded profiles of CMYK objects, and
//! what of the file its information lacks; and that of the
//! drawer Comments.

use std::sync::Arc;

use ifpdf_view_extension::Intent;

/// The answer is an `Arc<Beyond>`, of the window's file; empty while its information is not there.
pub struct GapsAsk(pub u64);

/// What a file's information tells beyond [`ifpdf_view_extension::FileFacts`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Beyond {
    /// The engine's texts of what it refused, could not read or left unread at a limit.
    pub lacks: Vec<String>,
    /// Why a part was refused, the word by which the texts choose the sentence (`read-why`): the
    /// PDF/X claim, the output intents, and the report with all its lists.
    pub claim: Option<&'static str>,
    pub intents: Option<&'static str>,
    pub report: Option<&'static str>,
    /// Of each output intent of the document, in their order, why the profile embedded in it could not
    /// be read; none, or no item, where that is not so.
    pub unread: Vec<Option<ProfileUnread>>,
    /// The output intents of pages, which stand there in place of the document's.
    pub pages: Vec<PageIntents>,
}

/// Why an embedded profile could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileUnread {
    /// The engine's own words.
    pub reason: String,
    /// The word by which the texts choose the sentence (`read-why`).
    pub why: &'static str,
}

/// The pages that have one set of output intents of their own.
#[derive(Clone, Debug, PartialEq)]
pub struct PageIntents {
    pub pages: Vec<[u32; 2]>,
    pub intents: Vec<Intent>,
    /// As [`Beyond::unread`], of `intents`.
    pub unread: Vec<Option<ProfileUnread>>,
}

/// The answer is an `Option<ObjectProfiles>`, of the window: none while no CMYK object of the
/// document is known to have a profile other than the simulation profile.
pub struct ProfilesAsk(pub u64);

/// The embedded profiles of a document's CMYK objects in a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectProfiles {
    /// They are honored, not ignored.
    pub used: bool,
    /// Of each profile of the file information, in its order; none of one the choice is not about.
    pub listed: Vec<Option<ObjectProfile>>,
    /// Those the drawing found and the information does not name.
    pub others: Vec<ObjectProfile>,
    /// Those not read, or not checked, one a cause.
    pub unread: Vec<NotRead>,
}

/// The profiles that were not read for one cause: whether they convert anything is not known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotRead {
    /// The end of the message of the cause, `info-profiles-unread-…`.
    pub cause: &'static str,
    pub pages: Vec<[u32; 2]>,
}

/// A profile the choice is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectProfile {
    pub description: Option<String>,
    pub pages: Vec<[u32; 2]>,
    /// Its objects are converted now, whatever the choice says of others.
    pub converted: bool,
}

/// The answer is an `Option<CommentsTold>`, of the document the window shows; none with no document
/// or before its reading began.
pub struct CommentsAsk(pub u64);

/// The answer is an `Option<CommentsRefused>`, of the page the window shows; none where its comments can
/// be drawn, or are not drawn at all.
pub struct CommentsRefusedAsk(pub u64);

/// Why the comments of a page cannot be drawn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommentsRefused {
    /// The engine's own words.
    pub reason: String,
    /// The word by which the texts choose the sentence (`read-why`); none of a panic.
    pub why: Option<String>,
}

/// The comments of a document, as far as they are read.
#[derive(Clone, Debug)]
pub enum CommentsTold {
    Reading,
    Ready(Arc<FileComments>),
    /// Why they could not be read.
    Failed(String),
}

/// The comments of a file, a comment's number its index and one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileComments {
    pub items: Vec<FileComment>,
    /// The items that could not be read.
    pub unread: usize,
    /// The pages whose comments could not be read, as ranges.
    pub unread_pages: Vec<[usize; 2]>,
    /// A limit ended the reading: the file has more.
    pub cut: bool,
}

/// A comment, its names and its text as the file has them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileComment {
    /// From 1.
    pub page: usize,
    /// The end of the message of its kind, `comments-kind-…`.
    pub kind: &'static str,
    /// `[left, bottom, right, top]` in the page's default user space.
    pub place: [f64; 4],
    pub author: Option<String>,
    pub date: Option<Date>,
    pub text: String,
    /// The name of the attached file.
    pub attachment: Option<String>,
    /// It is drawn into the plates.
    pub prints: bool,
    pub status: Option<FileStatus>,
    pub replies: Vec<FileReply>,
    /// `/NM`.
    pub name: Option<String>,
    /// The object's number and generation.
    pub object: Option<[u32; 2]>,
}

/// A reply to a comment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileReply {
    pub kind: &'static str,
    pub author: Option<String>,
    pub date: Option<Date>,
    pub text: String,
    /// The reply's own.
    pub status: Option<FileStatus>,
    pub name: Option<String>,
    pub object: Option<[u32; 2]>,
}

/// A status and who gave it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileStatus {
    /// The end of the message of the state, `comments-status-…`.
    pub state: &'static str,
    pub author: Option<String>,
}

/// A date in its writer's own time zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Date {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    /// Minutes east of UTC, where the file says it.
    pub offset: Option<i16>,
}
