//! The comments of the files shown: read by a
//! job of their own beside the file information, one document at a time and in the lane apart, so
//! that no picture waits for them. The reader is the Document crate's (`comments::read`), the
//! drawer and the numbers on the page the built-in extension `view.comments`; while that is off, no
//! file is read for it.

use std::sync::Arc;

use ifpdf_host::Cancel;
use ifpdf_view_browse::{
    COMMENTS, CommentsTold, Date, FileComment, FileComments, FileReply, FileStatus,
};
use ifpdf_view_document::comments::{
    Comment, CommentDate, CommentKind, Comments, Reply, State, Status,
};
use ifpdf_view_drawing::CommentArea;

use super::timing::{CallLog, JobLog};
use super::{DocumentId, Session, View, WindowId};
use crate::extension::Text;
use crate::jobs::{Job, JobError, JobHandle, Jobs};
use crate::{Error, TextKey};

/// The comments of a document: read on a thread beside the workers, then the comments or why they
/// could not be read.
#[derive(Clone, Debug, PartialEq)]
pub enum CommentsState {
    Reading,
    Ready(Arc<Comments>),
    /// `comments.read`: the reading panicked.
    Failed(Error),
}

/// The comments of the documents shown, and the one job that reads.
#[derive(Default)]
pub(crate) struct Reading {
    read: std::collections::HashMap<DocumentId, Read>,
    job: Option<(DocumentId, JobHandle, JobLog)>,
}

struct Read {
    state: CommentsState,
    /// What the extension is answered, made once.
    told: CommentsTold,
    /// Where the engine draws the comments of a page, of the pages it was asked of.
    areas: std::collections::HashMap<usize, CommentArea>,
}

impl Reading {
    pub(super) fn runs(&self) -> bool {
        self.job.is_some()
    }

    /// Forgets the documents not among `shown`, and stops the reading of one.
    pub(super) fn drop_unused(&mut self, shown: &[DocumentId]) {
        self.read.retain(|id, _| shown.contains(id));
        if let Some((id, handle, _)) = &self.job
            && !shown.contains(id)
        {
            handle.stop();
        }
    }

    /// Where the comments of a page are drawn, if the engine was asked.
    pub(super) fn area(&self, id: DocumentId, page: usize) -> Option<&CommentArea> {
        self.read.get(&id)?.areas.get(&page)
    }

    pub(super) fn set_area(&mut self, id: DocumentId, page: usize, area: CommentArea) {
        if let Some(read) = self.read.get_mut(&id) {
            read.areas.insert(page, area);
        }
    }

    fn set(&mut self, id: DocumentId, state: CommentsState) {
        let told = match &state {
            CommentsState::Reading => CommentsTold::Reading,
            CommentsState::Ready(comments) => CommentsTold::Ready(Arc::new(told(comments))),
            CommentsState::Failed(error) => {
                let reason = error.args.iter().find(|(name, _)| *name == "reason");
                CommentsTold::Failed(reason.map_or_else(String::new, |(_, why)| why.clone()))
            }
        };
        let areas = std::collections::HashMap::new();
        self.read.insert(id, Read { state, told, areas });
    }
}

impl Session {
    /// The comments of an open document; `None` for a document no view shows, and for one that was
    /// not read while the extension `view.comments` is off.
    pub fn comments(&self, document: DocumentId) -> Option<&CommentsState> {
        self.comments.read.get(&document).map(|read| &read.state)
    }

    /// What the extension is told of the comments of the document `window` shows.
    pub(crate) fn comments_told(&self, window: WindowId) -> Option<CommentsTold> {
        let id = self.view(window).and_then(View::document)?;
        self.comments.read.get(&id).map(|read| read.told.clone())
    }

    /// The status line's part on the comments of the PDF `window` shows: how many there are, with a
    /// "+" where the file has more, or that they could not be read; none while they are read, where
    /// there are none and while the extension is off.
    pub fn comments_status(&self, window: WindowId) -> Option<Text> {
        if !self.extension_on(COMMENTS) {
            return None;
        }
        let id = self.view(window).and_then(View::document)?;
        let unread = || Text::Key(TextKey::message("status-comments-unread"));
        match self.comments(id)? {
            CommentsState::Reading => None,
            CommentsState::Failed(_) => Some(unread()),
            CommentsState::Ready(comments) if comments.items.is_empty() => {
                (comments.unread > 0 || !comments.unread_pages.is_empty()).then(unread)
            }
            CommentsState::Ready(comments) => {
                let more = if comments.cut { "+" } else { "" };
                Some(Text::Message {
                    key: TextKey::message("status-comments"),
                    args: vec![("n", format!("{}{more}", comments.items.len()))],
                })
            }
        }
    }

    /// Takes the reading's result when it has arrived; one stopped leaves its document without a
    /// state, so that it is read anew if it is shown and the extension is on.
    pub(super) fn apply_comments(&mut self) -> bool {
        let Some((id, handle, log)) = self.comments.job.take() else {
            return false;
        };
        let Some(result) = handle.try_result() else {
            self.comments.job = Some((id, handle, log));
            return false;
        };
        let outcome = match &result {
            Ok(_) => "finished",
            Err(JobError::Stopped) => "stopped",
            Err(_) => "failed",
        };
        let call = CallLog::ran(&handle, outcome);
        self.job_ended(
            None,
            "comments",
            &log,
            (outcome, None),
            call.as_ref(),
            std::time::Instant::now(),
        );
        if self.comments.read.remove(&id).is_none() {
            return false;
        }
        let failed = |reason: String| {
            CommentsState::Failed(Error::new("comments.read").arg("reason", reason))
        };
        let state = match result {
            Ok(value) => match value.downcast::<Comments>() {
                Ok(comments) => CommentsState::Ready(Arc::new(*comments)),
                Err(_) => failed("not the comments".to_string()),
            },
            Err(JobError::Stopped) => return true,
            Err(JobError::Panicked(message)) => failed(message),
            Err(JobError::Failed(error)) => CommentsState::Failed(error),
        };
        self.comments.set(id, state);
        true
    }

    /// Starts the reading of the first document shown that has no state, while none runs; with the
    /// extension off none starts and the one that runs is stopped.
    pub(super) fn start_comments(&mut self, jobs: &Jobs) {
        let on = self.extension_on(COMMENTS);
        if let Some((_, handle, _)) = &self.comments.job {
            if !on {
                handle.stop();
            }
            return;
        }
        if !on {
            return;
        }
        let shown = self.views.values().filter_map(|view| view.document);
        let next = shown
            .filter(|id| !self.comments.read.contains_key(id))
            .min();
        let Some((id, open)) = next.and_then(|id| Some((id, self.documents.get(&id)?))) else {
            return;
        };
        let document = open.document.clone();
        let render = Arc::clone(&self.render);
        let handle = jobs.spawn_apart(Job::new(move |stop| {
            let cancel = Cancel::new();
            stop.on_stop({
                let cancel = cancel.clone();
                move || cancel.cancel()
            });
            match render.comments(&document, &cancel) {
                Ok(comments) => Ok(Box::new(comments)),
                Err(ifpdf_view_document::comments::Stopped) => Err(JobError::Stopped),
            }
        }));
        let log = self.job_spawned(None, "comments", Vec::new());
        self.comments.set(id, CommentsState::Reading);
        self.comments.job = Some((id, handle, log));
    }
}

fn told(comments: &Comments) -> FileComments {
    FileComments {
        items: comments.items.iter().map(comment).collect(),
        unread: comments.unread,
        unread_pages: comments.unread_pages.clone(),
        cut: comments.cut,
    }
}

fn comment(comment: &Comment) -> FileComment {
    FileComment {
        page: comment.page,
        kind: kind(comment.kind),
        place: comment.place,
        author: comment.author.clone(),
        date: comment.date.map(date),
        text: comment.text.clone(),
        attachment: comment.attachment.clone(),
        prints: comment.prints,
        status: comment.status.as_ref().map(status),
        replies: comment.replies.iter().map(reply).collect(),
        name: comment.name.clone(),
        object: comment.object,
    }
}

fn reply(reply: &Reply) -> FileReply {
    FileReply {
        kind: kind(reply.kind),
        author: reply.author.clone(),
        date: reply.date.map(date),
        text: reply.text.clone(),
        status: reply.status.as_ref().map(status),
        name: reply.name.clone(),
        object: reply.object,
    }
}

fn status(status: &Status) -> FileStatus {
    FileStatus {
        state: match status.state {
            State::Accepted => "accepted",
            State::Rejected => "rejected",
            State::Canceled => "canceled",
            State::Completed => "completed",
        },
        author: status.author.clone(),
    }
}

fn date(date: CommentDate) -> Date {
    let CommentDate {
        year,
        month,
        day,
        hour,
        minute,
        second,
        offset,
    } = date;
    Date {
        year,
        month,
        day,
        hour,
        minute,
        second,
        offset,
    }
}

fn kind(kind: CommentKind) -> &'static str {
    match kind {
        CommentKind::Note => "note",
        CommentKind::Text => "text",
        CommentKind::Line => "line",
        CommentKind::Rectangle => "rectangle",
        CommentKind::Ellipse => "ellipse",
        CommentKind::Polygon => "polygon",
        CommentKind::Polyline => "polyline",
        CommentKind::Highlight => "highlight",
        CommentKind::Underline => "underline",
        CommentKind::Squiggly => "squiggly",
        CommentKind::Strikethrough => "strikethrough",
        CommentKind::Stamp => "stamp",
        CommentKind::Insertion => "insertion",
        CommentKind::Pencil => "pencil",
        CommentKind::Attachment => "attachment",
        CommentKind::Sound => "sound",
        CommentKind::Redaction => "redaction",
        CommentKind::Projection => "projection",
    }
}
