//! When a tool's search over a whole page may run: the last
//! work at rest, piece by piece, for every tool that has one. Each tool keeps its own plan, store
//! and answers; here are the rule of when a piece may start and the places that stop one.

use std::sync::Arc;
use std::time::Instant;

use super::held_frame::{Finder, FrameState};
use super::{Kind, Pressure, Session, WindowId};
use crate::jobs::{JobError, JobResult, Jobs};

/// A window's piece of a search in flight.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SearchState {
    /// Raised when the piece in flight is let go: its result is dropped.
    pub generation: u64,
    /// Whose piece is in flight: its result goes to that
    /// finder.
    pub in_flight: Option<Finder>,
    /// What the codes' piece in flight is.
    pub piece: Flight,
}

/// The kind of a codes' piece of a search.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Flight {
    /// A block of the page: it gives way to whatever a window draws.
    #[default]
    Block,
    /// A second look: one engine call on its own area at its own ppi, whose answer depends on no
    /// view. It runs on.
    Look,
}

/// Whether a job of `kind` holds back the last work at rest.
fn busy(kind: Kind) -> bool {
    match kind {
        Kind::Plates
        | Kind::Composite
        | Kind::Apply
        | Kind::Ground
        | Kind::Around
        | Kind::CommentLayers
        | Kind::Prepare
        | Kind::Deeper
        | Kind::Map
        | Kind::Opening
        | Kind::Meter
        | Kind::Original
        | Kind::Coverage
        | Kind::Differences
        | Kind::Search
        | Kind::Frame
        | Kind::Geometry
        | Kind::Widths
        | Kind::Letters
        | Kind::Objects
        | Kind::Memberships => true,
        // The makings and the readings that take long run apart from the workers that draw, up to a
        // minute each; the catch takes no
        // worker; a reload's gathering holds nothing back, as an opening's does not.
        Kind::Host | Kind::Codes | Kind::Making | Kind::Catch | Kind::Reload => false,
    }
}

impl Session {
    /// Whether a piece of a search may start now: the last work at rest may
    /// ([`Session::at_last`]), and no check of the total coverage is due or flies: it goes before
    /// every search.
    pub(crate) fn search_ready(&self) -> bool {
        self.at_last(|_| true) && !self.check_waited()
    }

    /// Whether the last work at rest may start: the session at its rest, no window with
    /// anything to draw, a ring to fill or a deeper zoom to serve, no job of the picture, the ring,
    /// the deeper zoom, the reading of a file to open, the meter or a search running, a stopped one
    /// that still runs counted, and memory enough. Of the kinds that are busy only those `counts`
    /// says so of.
    pub(super) fn at_last(&self, counts: impl Fn(Kind) -> bool) -> bool {
        self.pressure == Pressure::Normal
            && !self.tool_reads()
            && self.search_rests()
            && !(self.running.iter()).any(|job| busy(job.kind) && counts(job.kind))
            && self.windows.iter().all(|window| {
                matches!(self.need(*window), Ok(None))
                    && !self.around_ready(*window)
                    && !self.deeper_goes(*window)
            })
    }

    /// Whether the session is at its rest: all that the reading of what is drawn asks for.
    pub(crate) fn search_rests(&self) -> bool {
        let now = Instant::now();
        self.session_rest().is_none_or(|at| now >= at)
    }

    /// Whether a piece of a search runs that was not let go.
    pub(crate) fn search_in_flight(&self) -> bool {
        self.views
            .values()
            .any(|view| view.search.in_flight.is_some())
    }

    /// Lets go and stops every block of a page in flight, in every window: it is asked
    /// again at the next rest. A look runs on. The check of the total
    /// coverage goes with them, by the same rule.
    pub(crate) fn stop_searches(&mut self) {
        self.stop_check();
        self.stop_differences();
        for window in self.windows.clone() {
            self.stop_blocks(window);
        }
    }

    /// [`Session::stop_searches`] for one window: its piece in flight unless a look.
    pub(crate) fn stop_blocks(&mut self, window: WindowId) {
        let flies = self
            .views
            .get(&window)
            .and_then(|view| view.search.in_flight);
        let runs_on = flies
            .and_then(|finder| self.find(finder))
            .is_some_and(|find| find.runs_on(self, window));
        if !runs_on {
            self.stop_search(window);
        }
    }

    /// A window's piece of a search has landed: none is in flight.
    pub(crate) fn search_landed(&mut self, window: WindowId) {
        self.with_view(window, |view| {
            view.search.in_flight = None;
            view.search.piece = Flight::Block;
        });
    }

    /// Lets go and stops a window's piece of a search in flight, of any kind.
    pub(crate) fn stop_search(&mut self, window: WindowId) {
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        if view.search.in_flight.is_some() {
            view.search.in_flight = None;
            view.search.piece = Flight::Block;
            view.search.generation += 1;
            self.stop_jobs(window, Some(Kind::Search));
        }
    }

    /// [`Session::stop_search`] of one finder's piece alone: the other finder's goes on.
    pub(crate) fn stop_finder(&mut self, window: WindowId, finder: Finder) {
        let flies = |view: &super::View| view.search.in_flight == Some(finder);
        if self.views.get(&window).is_some_and(flies) {
            self.stop_search(window);
        }
    }

    /// Whether a window's search has something to do that waits for the rest alone: of either
    /// finder.
    pub(crate) fn search_due(&self, window: WindowId) -> bool {
        !self.hidden(window)
            && (self.finders.iter())
                .any(|entry| self.extension_on(entry.source) && entry.find.due(self, window))
    }

    /// What a window's searches and its frame could not read while the extension that reads its
    /// file was off is asked anew, now that it is on.
    pub(crate) fn searched_anew(&mut self, window: WindowId) {
        let off = crate::error::of_one_off;
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        if let Some(frame) = &mut view.held_frame.frame
            && matches!(&frame.state, FrameState::Failed(error) if off(error))
        {
            frame.calls = Arc::default();
            frame.showing = false;
            frame.state = FrameState::Reading {
                since: Instant::now(),
            };
        }
        if let Some(id) = view.document {
            self.passes_anew(id, off);
        }
        for guest in &self.listing.guests {
            guest.search_anew(window);
        }
    }

    /// The result of a piece of a window's search or frame. One refused while the extension that
    /// reads its file was off and taken once it is on again counts as stopped, so the piece is asked
    /// anew: [`Session::searched_anew`] came before it.
    pub(super) fn in_time(&self, window: WindowId, result: JobResult) -> JobResult {
        let off =
            matches!(&result, Err(JobError::Failed(error)) if crate::error::of_one_off(error));
        let document = self.views.get(&window).and_then(|view| view.document);
        let on = (document.and_then(|id| self.documents.get(&id)))
            .and_then(|open| open.document.format())
            .is_some_and(|file| self.extension_on(file.extension()));
        match off && on {
            true => Err(JobError::Stopped),
            false => result,
        }
    }

    /// Applies a piece of a search that was not let go, by the finder whose piece it is.
    pub(super) fn apply_search(
        &mut self,
        window: WindowId,
        generation: u64,
        result: JobResult,
    ) -> bool {
        let Some(view) = self.views.get(&window) else {
            return false;
        };
        if generation != view.search.generation {
            return false;
        }
        let finder = view.search.in_flight;
        let result = self.in_time(window, result);
        match finder.and_then(|finder| self.find(finder)) {
            Some(find) => find.take(self, window, true, generation, result),
            None => false,
        }
    }

    /// Goes on with the searches, after all else of the poll: one piece in the application at a
    /// time, whoever's it is; none of an extension switched off.
    pub(crate) fn schedule_search(&mut self, jobs: &Jobs) -> bool {
        let mut changed = false;
        let finds: Vec<_> = (self.finders.iter())
            .filter(|entry| self.extension_on(entry.source))
            .map(|entry| Arc::clone(&entry.find))
            .collect();
        for window in self.windows.clone() {
            for find in &finds {
                changed |= find.plan(self, window, true, jobs);
            }
        }
        changed
    }
}
