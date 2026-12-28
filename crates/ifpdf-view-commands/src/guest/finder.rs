//! The proxy of a guest's finder: it
//! plans by [`wire::Request::Plan`] under the guest's lock, reads a piece by
//! [`wire::Request::Work`] on an instance of the guest's own made for the job, whose reach answers
//! [`wire::Query::Canceled`] alone, and hands the output back by [`wire::Request::Found`] under
//! the lock. The job itself is the core's ([`Session::read_piece`]).

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, PoisonError};

use ifpdf_view_extension as wire;
use ifpdf_view_extension::Reach;

use super::{GuestMaker, Hosted, Look, failure};
use crate::Error;
use crate::jobs::{JobError, JobResult, Jobs};
use crate::registry::CommandId;
use crate::session::barcodes::Lit;
use crate::session::held_frame::{Find, Finder, FrameState, InkLook, PieceRead};
use crate::session::search::Flight;
use crate::session::{Session, WindowId};
use crate::view::DocumentId;

/// A guest's finder.
pub(crate) struct GuestFinder {
    pub(super) hosted: Arc<Hosted>,
    pub(super) finder: Finder,
    pub(super) frame: CommandId,
    pub(super) clear: CommandId,
    /// What makes the instance of a job; none for a guest registered without it.
    pub(super) make: Option<GuestMaker>,
    /// The tool that drags its frames ([`wire::ToolDecl::frame`]): its overlay and its tags are
    /// what the finder found in its frame.
    pub(super) tool: Option<&'static str>,
    /// What it reads hangs on the look of the window's inks ([`wire::FinderDecl::inks`]).
    pub(super) inks: bool,
    /// The documents it has read a frame in: the first puts on the check that holds its tool.
    pub(super) framed: Mutex<HashSet<DocumentId>>,
}

/// The reach of a job: whether it is canceled, and nothing else.
struct Job<'c> {
    id: &'static str,
    canceled: &'c (dyn Fn() -> bool + Sync),
}

impl Reach for Job<'_> {
    fn ask(&mut self, query: wire::Query) -> Result<wire::Answer, wire::Failure> {
        match query {
            wire::Query::Canceled => Ok(wire::Answer::Canceled((self.canceled)())),
            _ => Err(failure(self.id, "a job asks only whether it is canceled")),
        }
    }
}

impl GuestFinder {
    /// The page a window's search stands at, by its document.
    fn at(session: &Session, window: WindowId) -> Option<(u64, DocumentId, usize)> {
        let view = session.view(window)?;
        Some((window.0, view.document?, view.page))
    }

    fn searched(&self) -> std::sync::MutexGuard<'_, HashSet<(u64, DocumentId, usize)>> {
        (self.hosted.searched)
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// What tells a piece read in `window` from another, with its window: the document, the layers
    /// drawn, the inks where the piece has the red light, and the piece as the guest gave it.
    pub(super) fn piece_key(
        session: &Session,
        window: WindowId,
        piece: &wire::Piece,
    ) -> Option<(u64, u64)> {
        let view = session.view(window)?;
        let mut key = DefaultHasher::new();
        (view.document, view.read_as()).hash(&mut key);
        if piece.red {
            format!("{:?}", Lit::of(view)).hash(&mut key);
        }
        // A frame held or read anew asks for the same pieces again.
        if let Some(held) = view.held_frame.frame.as_ref()
            && let FrameState::Reading { since } = held.state
        {
            since.hash(&mut key);
        }
        // A native piece has no JSON: its place and its own key tell it from another.
        match &piece.reader {
            wire::Reader::Native { key: of, .. } | wire::Reader::Pass { key: of, .. } => {
                (piece.page, piece.region, piece.ppi, of).hash(&mut key);
            }
            _ => serde_json::to_string(piece).ok()?.hash(&mut key),
        }
        Some((window.0, key.finish()))
    }

    fn pieces_read(&self) -> std::sync::MutexGuard<'_, HashMap<(u64, u64), bool>> {
        (self.hosted.read.lock()).unwrap_or_else(PoisonError::into_inner)
    }

    /// Hands a piece's output to the guest ([`wire::Request::Found`]): whether the reading goes on. A
    /// failure, or an answer out of place, ends it.
    fn hand(
        &self,
        session: &mut Session,
        window: WindowId,
        whole: bool,
        piece: wire::Piece,
        output: wire::Output,
    ) -> bool {
        let request = wire::Request::Found {
            window: window.0,
            finder: self.finder.0.to_string(),
            piece,
            output,
        };
        let mut reach = Look {
            id: self.hosted.id,
            session: &*session,
        };
        let error = match self.hosted.call(&mut reach, request) {
            Ok(wire::Response::Done) => return true,
            // Of a piece of a page's search it is `Done`.
            Ok(wire::Response::Showing) => {
                if !whole {
                    session.show_frame(window);
                }
                return true;
            }
            Ok(_) => self.hosted.wrong("found"),
            Err(error) => error,
        };
        self.ended(session, window, whole, FrameState::Failed(error));
        false
    }

    /// A frame read: the first in its document puts on the check that holds the finder's tool,
    /// in place of another, the hand unmoved, as every finder's.
    fn first_frame(&self, session: &mut Session, window: WindowId) {
        let (Some(tool), Some(document)) = (self.tool, Self::at(session, window).map(|at| at.1))
        else {
            return;
        };
        let first = (self.framed.lock())
            .unwrap_or_else(PoisonError::into_inner)
            .insert(document);
        if first {
            session.put_holder_on(window, tool);
        }
    }

    /// A window's search or frame ends: the frame failed, or its page searched.
    fn ended(&self, session: &mut Session, window: WindowId, whole: bool, state: FrameState) {
        if whole {
            if let FrameState::Failed(error) = &state {
                tracing::warn!(finder = self.finder.0, %error, "extension's search failed");
            }
            if let Some(at) = Self::at(session, window) {
                self.searched().insert(at);
            }
            session.pass_done(window, self.finder);
        } else {
            // What it shows stays on the screen: the guest says the failure, the log has it.
            if let FrameState::Failed(error) = &state
                && (session.held_frame(window, self.finder)).is_some_and(|frame| frame.showing)
            {
                tracing::warn!(finder = self.finder.0, %error, "extension's frame failed");
            }
            let read = matches!(state, FrameState::Read);
            session.set_frame_state(window, state);
            if let Some(frame) = session.held_frame(window, self.finder).cloned() {
                session.store_done(&frame);
            }
            if read {
                self.first_frame(session, window);
            }
        }
    }
}

impl Find for GuestFinder {
    fn frame_command(&self) -> CommandId {
        self.frame
    }

    fn clear_command(&self) -> CommandId {
        self.clear
    }

    /// A frame wholly off the page: a native guest's finder of one word names its own error,
    /// `<finder>.outside`, by the exception that lets its name be one word,
    /// where the guest's codes or View's hold it; any other finder's, the guest's failure.
    fn outside(&self) -> Error {
        let own = format!("{}.outside", self.finder.0);
        let own = (self.hosted.origin.native() && !self.finder.0.contains('.'))
            .then(|| self.hosted.codes.get(&own))
            .flatten();
        if let Some(code) = own {
            return Error::new(code);
        }
        Error::new("extension.failed")
            .arg("id", self.hosted.id)
            .arg("reason", "a frame off the page")
    }

    /// Asks the guest for its next piece: of the page only when a piece of its search may start,
    /// as the core's finders do. Whether a job started or the state changed.
    fn plan(&self, session: &mut Session, window: WindowId, whole: bool, jobs: &Jobs) -> bool {
        let frame = match whole {
            // A pass reads beside a block that flies.
            true if !self.due(session, window) || !session.pass_may_go(window, self.finder) => {
                return false;
            }
            true => None,
            false if !session.extension_on(self.hosted.id) => return false,
            false => match session.held_frame(window, self.finder) {
                Some(frame) => Some(frame.home),
                None => return false,
            },
        };
        // An ink changed and changed back asks for a measure it had: no reading without end.
        if self.inks && !whole && session.frame_measured(window) {
            self.pieces_read().clear();
        }
        // A frame that begins to show, or a piece told of again, has changed something even where no
        // job starts: a frame may wait for the memory.
        let mut begins = false;
        let planned = loop {
            let request = wire::Request::Plan {
                window: window.0,
                finder: self.finder.0.to_string(),
                frame,
            };
            let mut reach = Look {
                id: self.hosted.id,
                session: &*session,
            };
            let planned = match self.hosted.call(&mut reach, request) {
                Ok(response) => plan_of(response).ok_or_else(|| self.hosted.wrong("plan")),
                Err(error) => Err(error),
            };
            // A piece's plates checked before anything renders: a hostile answer stops the guest.
            let native = self.hosted.origin.native();
            let fits = |piece: &wire::Piece| {
                super::fits::reader(piece, native)
                    .and_then(|()| super::fits::plates(piece))
                    .and_then(|()| super::fits::reading(piece, whole))
            };
            let (piece, shows) = match planned {
                Ok((piece, shows)) => match piece.as_ref().map(fits) {
                    Some(Err(reason)) => {
                        self.hosted.stop(reason);
                        break Err(self.hosted.stopped_error());
                    }
                    _ => (piece, shows),
                },
                Err(error) => break Err(error),
            };
            begins |= shows && !whole && session.show_frame(window);
            let Some(piece) = piece else {
                break Ok(None);
            };
            // Read since the guest's last command and planned again, a piece is told so and the next
            // one asked for at once, for no poll would come of it. Planned once more, it ends the
            // reading: a guest planning it without end would keep View here, and the finders after
            // it would never get their turn (principle 8).
            let key = Self::piece_key(session, window, &piece);
            let told = key.and_then(|key| {
                let mut read = self.pieces_read();
                read.get_mut(&key).map(|told| std::mem::replace(told, true))
            });
            match told {
                None => break Ok(Some(piece)),
                Some(true) => {
                    tracing::warn!(finder = self.finder.0, "a piece read planned again");
                    break Ok(None);
                }
                Some(false) => {
                    begins = true;
                    if !self.hand(session, window, whole, piece, wire::Output::Again) {
                        return true;
                    }
                }
            }
        };
        match planned {
            // A page of its pass that ended is asked again only after a command of the guest's.
            Ok(Some(piece)) if whole && session.pass_stands(window, self.finder, &piece) => {
                if let Some(at) = Self::at(session, window) {
                    self.searched().insert(at);
                }
                return false;
            }
            // Its readings alone: a page whose reading a Stop ended has nothing more to give, and
            // holds back neither the lens's map nor the finders after this one.
            Ok(Some(piece)) if whole && only_reads(&piece) => {
                let (went, over) = session.read_on(window, self.finder, piece.page, jobs);
                if over && let Some(at) = Self::at(session, window) {
                    self.searched().insert(at);
                }
                return went || begins;
            }
            Ok(Some(piece)) => match session.read_piece(window, self.finder, piece, whole, jobs) {
                Ok(started) => return started || begins,
                Err(error) => self.ended(session, window, whole, FrameState::Failed(error)),
            },
            Ok(None) => self.ended(session, window, whole, FrameState::Read),
            Err(error) => self.ended(session, window, whole, FrameState::Failed(error)),
        }
        true
    }

    fn read(
        &self,
        piece: &wire::Piece,
        plates: Vec<wire::Plate>,
        canceled: &(dyn Fn() -> bool + Sync),
    ) -> Result<wire::Output, Error> {
        let native = matches!(piece.reader, wire::Reader::Native { .. });
        if !native && !matches!(piece.reader, wire::Reader::Guest(_)) {
            return Err(failure_error(self.hosted.id, "a piece of View's reader"));
        }
        let Some(make) = &self.make else {
            return Err(failure_error(
                self.hosted.id,
                "no instance of its own for a job",
            ));
        };
        let request = wire::Request::Work {
            finder: self.finder.0.to_string(),
            piece: piece.clone(),
            plates,
        };
        let mut reach = Job {
            id: self.hosted.id,
            canceled,
        };
        let outcome = catch_unwind(AssertUnwindSafe(|| make().handle(&mut reach, request)));
        match outcome {
            Ok(Ok(wire::Response::Output(output))) if !native => Ok(wire::Output::Guest(output)),
            Ok(Ok(wire::Response::Native(output))) if native => Ok(wire::Output::Native(output)),
            Ok(Ok(_)) => Err(self.hosted.wrong("work")),
            Ok(Err(failure)) if failure.key == wire::STOPPED => {
                self.hosted.stop(failure.to_string());
                Err(self.hosted.stopped_error())
            }
            Ok(Err(failure)) => Err(self.hosted.error(failure)),
            // A look or a measure, a built-in extension's alone, runs in an instance of its own:
            // a file that breaks it ends that piece, as a job of View's own (principle 8).
            Err(payload) if native => {
                let message = crate::jobs::panic_message(payload.as_ref());
                Err(JobError::Panicked(message).to_error())
            }
            Err(payload) => {
                self.hosted
                    .stop(crate::jobs::panic_message(payload.as_ref()));
                Err(self.hosted.stopped_error())
            }
        }
    }

    fn take(
        &self,
        session: &mut Session,
        window: WindowId,
        whole: bool,
        _generation: u64,
        result: JobResult,
    ) -> bool {
        if whole {
            session.search_landed(window);
        }
        let result = match whole {
            true => match session.pass_taken(window, self.finder, result) {
                Ok(result) => result,
                Err(changed) => return changed,
            },
            false => result,
        };
        let read = match result {
            Err(JobError::Stopped) => return false,
            Err(error) => {
                self.ended(session, window, whole, FrameState::Failed(error.to_error()));
                return true;
            }
            Ok(read) => read,
        };
        let Ok(read) = read.downcast::<PieceRead>() else {
            return false;
        };
        let PieceRead { piece, output } = *read;
        if let Some(key) = Self::piece_key(session, window, &piece) {
            self.pieces_read().insert(key, false);
        }
        self.hand(session, window, whole, piece, output);
        true
    }

    /// While its extension is on, a page it has not ended, nor failed for the extension that reads
    /// the file being off.
    fn due(&self, session: &Session, window: WindowId) -> bool {
        session.extension_on(self.hosted.id)
            && !session.pass_refused(window, self.finder)
            && Self::at(session, window).is_some_and(|at| !self.searched().contains(&at))
    }

    fn broke(&self, reason: String) -> Error {
        self.hosted.stop(reason);
        self.hosted.stopped_error()
    }

    fn failed(&self, failure: wire::Failure) -> Error {
        self.hosted.error(failure)
    }

    /// Its codes measured with other inks' kinds than its window's own.
    fn stale(&self, session: &Session, window: WindowId) -> bool {
        self.inks
            && session.view(window).is_some_and(|view| {
                (view.held_frame.frame.as_ref())
                    .is_some_and(|frame| !frame.inks.holds(&InkLook::of(view)))
            })
    }

    /// A native piece, a look or a measure, runs on.
    fn runs_on(&self, session: &Session, window: WindowId) -> bool {
        (session.view(window)).is_some_and(|view| view.search.piece == Flight::Look)
    }

    fn ask(&self, session: &Session, request: wire::Request) -> Option<wire::Response> {
        let mut reach = Look {
            id: self.hosted.id,
            session,
        };
        self.hosted.call(&mut reach, request).ok()
    }

    fn said(&self, session: &Session, request: wire::Request) -> Option<crate::Text> {
        let wire::Response::Text(text) = self.ask(session, request)? else {
            return None;
        };
        match self.hosted.text(text) {
            Ok(crate::Text::Join(parts)) if parts.is_empty() => None,
            Ok(text) => Some(text),
            Err(reason) => {
                self.hosted.stop(reason);
                None
            }
        }
    }

    /// Its pop-ups are its tool's tags, which stand where the tool gives them; the words of a
    /// frame not read are the core's, so Barcodes' switch, kept with its settings, is read here.
    fn popups(&self, session: &Session) -> bool {
        let codes = self.finder == Finder::BARCODES && self.hosted.origin.native();
        !codes || crate::session::barcodes::popups(session.start_arrangement())
    }

    /// Its tool's overlay ([`wire::Request::Overlay`]): what it found in the frame.
    fn marks(&self, session: &Session, window: WindowId, out: &mut Vec<crate::Mark>) {
        let Some(response) = self.of_tool(session, window, |window, tool| wire::Request::Overlay {
            window,
            tool,
        }) else {
            return;
        };
        let marks = match response {
            wire::Response::Marks(marks) => (marks.into_iter())
                .map(|mark| self.hosted.mark(mark))
                .collect::<Result<Vec<_>, _>>(),
            _ => Err("an answer out of place to `overlay`".to_string()),
        };
        match marks {
            Ok(marks) => out.extend(marks),
            Err(reason) => self.hosted.stop(reason),
        }
    }

    /// The calls that may have changed the guest's state, and the layers off in the window, which
    /// the end of the census alone brings: its tags are asked again after each.
    fn answer(&self, session: &Session, window: WindowId) -> Option<(usize, usize)> {
        let changes = (self.hosted.changes).load(std::sync::atomic::Ordering::Relaxed);
        Some((changes, session.layers_off(window)))
    }

    /// Its tool's tags ([`wire::Request::Tags`]).
    fn tags(&self, session: &Session, window: WindowId) -> Option<Vec<crate::extension::Tag>> {
        let response = self.of_tool(session, window, |window, tool| wire::Request::Tags {
            window,
            tool,
        })?;
        match self.hosted.tags(response) {
            Ok(tags) => Some(tags),
            Err(reason) => {
                self.hosted.stop(reason);
                None
            }
        }
    }
}

impl GuestFinder {
    /// A request of its tool's; `None` with no tool, a guest stopped, or a failure.
    fn of_tool(
        &self,
        session: &Session,
        window: WindowId,
        request: impl FnOnce(u64, String) -> wire::Request,
    ) -> Option<wire::Response> {
        let tool = self.tool?;
        if self.hosted.stopped().is_some() {
            return None;
        }
        let mut reach = Look {
            id: self.hosted.id,
            session,
        };
        match self
            .hosted
            .call(&mut reach, request(window.0, tool.to_string()))
        {
            Ok(response) => Some(response),
            Err(error) => {
                tracing::warn!(tool, %error, "extension's finder failed");
                None
            }
        }
    }
}

/// An answer to [`wire::Request::Plan`]: the next piece, and whether the frame held has something
/// to show already, which of a page means nothing; `None` for any other answer.
fn plan_of(response: wire::Response) -> Option<(Option<wire::Piece>, bool)> {
    match response {
        wire::Response::Plan(piece) => Some((piece, false)),
        wire::Response::PlanShowing(piece) => Some((piece, true)),
        _ => None,
    }
}

/// Whether a piece asks for the readings of its pass alone.
fn only_reads(piece: &wire::Piece) -> bool {
    piece.region == [0; 4] && matches!(piece.reader, wire::Reader::Pass { .. })
}

/// A guest's failure as View's error, with no text of the guest's.
fn failure_error(id: &str, reason: &str) -> Error {
    Error::new("extension.failed")
        .arg("id", id)
        .arg("reason", reason)
}

/// After a command of the guest's in `window`: the page in work of a pass of its
/// ([`wire::Reader::Pass`]) is planned again at once, and stops unless the plan still names it. After
/// its own `stop` the long reading that runs ends first, for good.
pub(super) fn replan(
    hosted: &Hosted,
    session: &mut Session,
    window: WindowId,
    finder: Finder,
    stop: bool,
) {
    if stop {
        session.halt_reading(window, finder);
    }
    // A pass is a native guest's alone.
    if session.pass_refused(window, finder) || !hosted.origin.native() {
        return;
    }
    let request = wire::Request::Plan {
        window: window.0,
        finder: finder.0.to_string(),
        frame: None,
    };
    let mut reach = Look {
        id: hosted.id,
        session: &*session,
    };
    let answer = hosted.call(&mut reach, request).ok().and_then(plan_of);
    let piece = answer.and_then(|(piece, _)| piece);
    session.pass_replanned(window, finder, piece.as_ref());
}
