//! The drawer Document's own questions of View ([`ifpdf_view_extension::Query::Native`]): what the
//! window makes of the embedded profiles of CMYK objects, and
//! what of the file its information lacks; and that of the
//! drawer Comments.

use std::sync::Arc;

/// The answer is a `Vec<String>`: the engine's texts of what it could not read of the window's file,
/// or left unread at a limit; empty while the information is not there.
pub struct GapsAsk(pub u64);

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

/// The answer is an `Option<String>`: why the comments of the page the window shows cannot be drawn;
/// none where they can, or are not drawn at all.
pub struct CommentsRefusedAsk(pub u64);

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
