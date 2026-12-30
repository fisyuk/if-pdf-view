//! The Magnifier, the Navigator and the Document section (`view.magnifier`, `view.navigator`,
//! `view.document`): built-in extensions on View's interface.
//!
//!
//!
//!
//!

#![forbid(unsafe_code)]

mod ask;
mod comments;
mod document;
mod magnifier;
mod navigator;

use ifpdf_view_extension::{About, Answer, Failure, Query, Reach, Shows};

pub use ask::{
    Beyond, CommentsAsk, CommentsRefused, CommentsRefusedAsk, CommentsTold, Date, FileBeside,
    FileComment, FileComments, FileRefused, FileReply, FileStatus, FileVersion, GapsAsk,
    GivenStatus, NotRead, ObjectProfile, ObjectProfiles, PageIntents, ProfileUnread, ProfilesAsk,
    Written,
};
pub use comments::{COMMENTS, CommentsDrawer, comments_on_page};
pub use document::{DOCUMENT, Document, FONTS, TREE_CAP};
pub use magnifier::{MAGNIFIER, MAGNIFIER_ICON, Magnifier, NAVIGATE};
pub use navigator::{NAVIGATOR, Navigator};

/// The About of one of these extensions: its id, its name's message and its line's.
fn about(id: &str, name: &str) -> About {
    About {
        id: id.to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        author: "ifPDF View".to_string(),
        name: name.to_string(),
        about: format!("extension-{}-about", id.replace('.', "-")),
    }
}

/// An answer View gave out of place: the guest fails the call.
fn out_of_place(id: &str, query: &str) -> Failure {
    Failure::new("extension.failed")
        .arg("id", id)
        .arg("reason", format!("an answer out of place to `{query}`"))
}

/// What the window shows, `None` with no document or while its page's size is not known.
fn shows(reach: &mut dyn Reach, id: &str, window: u64) -> Result<Option<Shows>, Failure> {
    match reach.ask(Query::Shows { window })? {
        Answer::Shows(shows) => Ok(shows),
        _ => Err(out_of_place(id, "shows")),
    }
}
