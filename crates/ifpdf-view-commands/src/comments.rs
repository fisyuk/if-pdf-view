//! The comments of the files shown: read by a
//! job of their own beside the file information, one document at a time and in the lane apart, so
//! that no picture waits for them. The reader is the Document crate's (`comments::read`), the
//! drawer and the numbers on the page the built-in extension `view.comments`; while that is off, no
//! file is read for it. After the PDF's own come those of the FDF and XFDF files beside it,
//! whose bytes the thread of the PDF's path has read
//! (`changed/beside.rs`); they stay out of [`Comments`], for no picture is drawn of them.

use std::sync::Arc;

use ifpdf_host::Cancel;
use ifpdf_view_browse::{
    COMMENTS, CommentsTold, Date, FileBeside, FileComment, FileComments, FileRefused, FileReply,
    FileStatus, FileVersion, GivenStatus, Written,
};
use ifpdf_view_document::comments::{
    self, BESIDE_BYTES, Beside, BesideForm, Comment, CommentDate, CommentKind, Comments, Refusal,
    Reply, State, Status, VersionOf,
};
use ifpdf_view_drawing::CommentArea;
use ifpdf_view_extension::{ChosenComment, CommentFile};

use super::changed::beside::{BesideFile, Closed};
use super::timing::{CallLog, JobLog};
use super::{Document, DocumentId, Session, View, WindowId};
use crate::extension::Text;
use crate::jobs::{Job, JobError, JobHandle, JobResult, Jobs};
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
    job: Option<Running>,
    /// The readings of the files beside a PDF that have ended.
    readings: u64,
}

struct Running {
    of: DocumentId,
    /// It reads the files beside the PDF, not the PDF.
    beside: bool,
    handle: JobHandle,
    log: JobLog,
}

struct Read {
    state: CommentsState,
    /// What the extension is answered, made once.
    told: Told,
    /// Where the engine draws the comments of a page, of the pages it was asked of.
    areas: std::collections::HashMap<usize, CommentArea>,
}

enum Told {
    Reading,
    Ready(Arc<FileComments>),
    Failed(String),
}

/// What a job gives of the files beside a PDF: the PDF's own comments and theirs, all told anew.
struct Listed(FileComments);

impl Reading {
    pub(super) fn runs(&self) -> bool {
        self.job.is_some()
    }

    /// Forgets the documents not among `shown`, and stops the reading of one.
    pub(super) fn drop_unused(&mut self, shown: &[DocumentId]) {
        self.read.retain(|id, _| shown.contains(id));
        if let Some(job) = &self.job
            && !shown.contains(&job.of)
        {
            job.handle.stop();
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
            CommentsState::Reading => Told::Reading,
            CommentsState::Ready(comments) => Told::Ready(Arc::new(told(comments))),
            CommentsState::Failed(error) => {
                let reason = error.args.iter().find(|(name, _)| *name == "reason");
                Told::Failed(reason.map_or_else(String::new, |(_, why)| why.clone()))
            }
        };
        let areas = std::collections::HashMap::new();
        self.read.insert(id, Read { state, told, areas });
    }

    /// The comments told of `id`, with those of the files beside it.
    fn all(&self, id: DocumentId) -> Option<&FileComments> {
        match &self.read.get(&id)?.told {
            Told::Ready(comments) => Some(comments),
            Told::Reading | Told::Failed(_) => None,
        }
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
        let read = self.comments.read.get(&id)?;
        Some(match &read.told {
            Told::Reading => CommentsTold::Reading,
            Told::Ready(comments) => CommentsTold::Ready {
                comments: Arc::clone(comments),
                files_reading: self.files.beside.reads(id),
            },
            Told::Failed(reason) => CommentsTold::Failed(reason.clone()),
        })
    }

    /// The comment `n`, from 1, of [`Session::comments_told`], as it is told to the extensions with
    /// buttons for it.
    pub(crate) fn chosen_comment(&self, window: WindowId, n: usize) -> Option<ChosenComment> {
        let CommentsTold::Ready { comments, .. } = self.comments_told(window)? else {
            return None;
        };
        let index = n.checked_sub(1)?;
        let comment = comments.items.get(index)?;
        let beside = comments.file_of(index).zip(comment.nth);
        Some(ChosenComment {
            page: comment.page,
            name: comment.name.clone(),
            object: comment.object.filter(|_| beside.is_none()),
            beside: beside.map(|(file, place)| CommentFile {
                path: file.path.clone(),
                place,
            }),
        })
    }

    /// The status line's part on the comments of the PDF `window` shows and of the files beside it:
    /// how many there are, with a "+" where a file has more, or that they could not be read; none
    /// while they are read, where there are none and while the extension is off.
    pub fn comments_status(&self, window: WindowId) -> Option<Text> {
        if !self.extension_on(COMMENTS) {
            return None;
        }
        let id = self.view(window).and_then(View::document)?;
        let unread = || Text::Key(TextKey::message("status-comments-unread"));
        match self.comments(id)? {
            CommentsState::Reading => None,
            CommentsState::Failed(_) => Some(unread()),
            CommentsState::Ready(_) => {
                let comments = self.comments.all(id)?;
                if comments.items.is_empty() {
                    let left = comments.unread > 0 || !comments.unread_pages.is_empty();
                    return left.then(unread);
                }
                let cut = comments.cut || comments.files.iter().any(|file| file.cut);
                let more = if cut { "+" } else { "" };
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
        let Some(job) = self.comments.job.take() else {
            return false;
        };
        let Some(result) = job.handle.try_result() else {
            self.comments.job = Some(job);
            return false;
        };
        let Running {
            of: id,
            beside,
            handle,
            log,
        } = job;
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
        if beside {
            return self.apply_beside(id, result);
        }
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
            Err(error) => CommentsState::Failed(error.to_error()),
        };
        self.comments.set(id, state);
        true
    }

    /// Takes what a job read of the files beside the PDF of `id`.
    fn apply_beside(&mut self, id: DocumentId, result: JobResult) -> bool {
        let read = self.comments.read.get_mut(&id);
        let Some((read, listed)) = read.zip(result.ok()) else {
            // Stopped, its document is gone or the extension off.
            self.files.beside.done(id, None);
            return true;
        };
        let Ok(listed) = listed.downcast::<Listed>() else {
            self.files.beside.done(id, None);
            return true;
        };
        let Listed(mut comments) = *listed;
        let names = comments.files.iter().filter(|file| file.refused.is_none());
        let names = names.map(|file| file.name.clone()).collect();
        // The extension was switched off meanwhile: it reads them anew when it is on.
        if self.files.beside.done(id, Some(names)) {
            self.comments.readings += 1;
            comments.reading = self.comments.readings;
            read.told = Told::Ready(Arc::new(comments));
        }
        true
    }

    /// Starts the reading of the first document shown that has no state, while none runs, else of the
    /// files beside a PDF whose own comments are read; with the extension off none starts and the one
    /// that runs is stopped.
    pub(super) fn start_comments(&mut self, jobs: &Jobs) {
        let on = self.extension_on(COMMENTS);
        if let Some(job) = &self.comments.job {
            if !on {
                job.handle.stop();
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
            self.start_beside(jobs);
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
        self.comments.job = Some(Running {
            of: id,
            beside: false,
            handle,
            log,
        });
    }

    /// Starts the reading of the files beside the first PDF that waits for it.
    fn start_beside(&mut self, jobs: &Jobs) {
        loop {
            let ended = |id: DocumentId| {
                let read = self.comments.read.get(&id);
                read.is_some_and(|read| read.state != CommentsState::Reading)
            };
            let Some(id) = self.files.beside.waits(ended) else {
                return;
            };
            let files = self.files.beside.take(id).unwrap_or_default();
            let before = self.comments.all(id).map(|told| told.files.is_empty());
            let own = match self.comments(id) {
                Some(CommentsState::Ready(own)) => Arc::clone(own),
                // What the PDF has already cannot be told.
                _ => {
                    self.files.beside.done(id, None);
                    continue;
                }
            };
            let Some(open) = self.documents.get(&id) else {
                self.files.beside.done(id, None);
                continue;
            };
            if files.is_empty() && before == Some(true) {
                self.files.beside.done(id, Some(Vec::new()));
                continue;
            }
            let document = open.document.clone();
            let handle = jobs.spawn_apart(Job::new(move |stop| {
                let cancel = Cancel::new();
                stop.on_stop({
                    let cancel = cancel.clone();
                    move || cancel.cancel()
                });
                listed(&document, &own, &files, &cancel)
                    .map(|listed| Box::new(listed) as Box<dyn std::any::Any + Send>)
                    .map_err(|comments::Stopped| JobError::Stopped)
            }));
            let log = self.job_spawned(None, "comments", Vec::new());
            self.comments.job = Some(Running {
                of: id,
                beside: true,
                handle,
                log,
            });
            return;
        }
    }
}

/// The comments `own` of `document` and those of the `files` beside it. The log has no name, no path
/// and no text of them.
fn listed(
    document: &Document,
    own: &Comments,
    files: &[BesideFile],
    cancel: &Cancel,
) -> Result<Listed, comments::Stopped> {
    let began = std::time::Instant::now();
    let open = files
        .iter()
        .filter_map(|file| Some((file.form, file.bytes.as_deref().ok()?)));
    let open: Vec<(BesideForm, &[u8])> = open.collect();
    let mut read = comments::read_beside(document, own, &open, cancel)?.into_iter();
    let mut all = told(own);
    for file in files {
        let result = match &file.bytes {
            // None of a document that is no PDF.
            Ok(_) => match read.next() {
                Some(result) => result.map_err(refused),
                None => continue,
            },
            Err(Closed::Large) => Err(LARGE),
            Err(Closed::Held | Closed::Refused) => Err(FileRefused::Closed),
        };
        let told = beside(file, result, &mut all.items);
        tracing::info!(
            form = match file.form {
                BesideForm::Xfdf => "xfdf",
                BesideForm::Fdf => "fdf",
            },
            bytes = file.length,
            comments = told.comments,
            statuses = told.statuses.len(),
            repeated = told.repeated,
            elsewhere = told.elsewhere,
            unread = told.unread,
            cut = told.cut,
            damaged = told.damaged,
            refused = ?told.refused,
            ms = began.elapsed().as_millis(),
            "the comments of a file beside the PDF are read"
        );
        all.files.push(told);
    }
    Ok(Listed(all))
}

const LARGE: FileRefused = FileRefused::Large {
    mib: BESIDE_BYTES >> 20,
};

fn refused(refusal: Refusal) -> FileRefused {
    match refusal {
        Refusal::Large => LARGE,
        Refusal::Form => FileRefused::Form,
        Refusal::Encoding => FileRefused::Encoding,
        Refusal::Encrypted => FileRefused::Encrypted,
    }
}

/// What is told of `file`, its comments behind the `items`.
fn beside(
    file: &BesideFile,
    result: Result<Beside, FileRefused>,
    items: &mut Vec<FileComment>,
) -> FileBeside {
    let (name, path) = (file.name.clone(), file.path.clone());
    let read = match result {
        Ok(read) => read,
        Err(refused) => {
            return FileBeside {
                name,
                path,
                refused: Some(refused),
                ..FileBeside::default()
            };
        }
    };
    let statuses = read.statuses.iter().map(|given| GivenStatus {
        comment: given.comment,
        reply: given.reply.clone(),
        state: given.state.map_or("none", state),
        author: given.author.clone(),
    });
    let told = FileBeside {
        name,
        path,
        comments: read.items.len(),
        refused: None,
        version: match read.version {
            VersionOf::Same => FileVersion::Same,
            VersionOf::Other => FileVersion::Other,
            VersionOf::OtherPdf => FileVersion::OtherPdf,
            VersionOf::Unknown => FileVersion::Unknown,
        },
        repeated: read.repeated,
        elsewhere: read.elsewhere,
        unread: read.unread,
        cut: read.cut,
        damaged: read.damaged,
        statuses: statuses.collect(),
        statuses_unplaced: read.statuses_unplaced,
    };
    items.extend(read.items.iter().map(|item| FileComment {
        // Nothing of the file prints: it is in no page.
        prints: false,
        reply_to: item.reply_to,
        nth: Some(item.nth),
        ..comment(&item.comment)
    }));
    told
}

fn told(comments: &Comments) -> FileComments {
    FileComments {
        items: comments.items.iter().map(comment).collect(),
        own: comments.items.len(),
        files: Vec::new(),
        reading: 0,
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
        date: comment.date.as_ref().map(written),
        text: comment.text.clone(),
        attachment: comment.attachment.clone(),
        prints: comment.prints,
        status: comment.status.as_ref().map(status),
        replies: comment.replies.iter().map(reply).collect(),
        reply_to: None,
        nth: None,
        name: comment.name.clone(),
        object: comment.object,
    }
}

fn reply(reply: &Reply) -> FileReply {
    FileReply {
        kind: kind(reply.kind),
        author: reply.author.clone(),
        date: reply.date.as_ref().map(written),
        text: reply.text.clone(),
        status: reply.status.as_ref().map(status),
        name: reply.name.clone(),
        object: reply.object,
    }
}

fn status(status: &Status) -> FileStatus {
    FileStatus {
        state: state(status.state),
        author: status.author.clone(),
    }
}

fn state(state: State) -> &'static str {
    match state {
        State::Accepted => "accepted",
        State::Rejected => "rejected",
        State::Canceled => "canceled",
        State::Completed => "completed",
    }
}

fn written(written: &comments::Written) -> Written {
    match written {
        comments::Written::Date(given) => Written::Date(date(*given)),
        comments::Written::Words(words) => Written::Words(words.clone()),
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
