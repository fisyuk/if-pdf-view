//! The frame a window holds: one at a time,
//! dragged by a tool's hand ([`crate::frame_tool`]) and read by its finder. Here are what every
//! frame has, its state, the gate of its start and of its answer, and the words and marks of a
//! frame not yet read; its finder reads it and says what it found (`barcodes.rs`).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ifpdf_host::Cancel;
use ifpdf_view_barcodes::Bits;
use ifpdf_view_drawing::{DrawError, Drawn, Region, TILE_SIDE};
use ifpdf_view_extension as wire;

use super::barcodes::{BLOCK, Lit, User, bound, tiles_around};
use super::meter::upright_rect;
use super::places::Brought;
use super::quality::key;
use super::schedule::{census_spots, plates_at, plates_request};
use super::{Kind, Pressure, Running, Session, WindowId, draw_error, guarded};
use crate::extension::Tag;
use crate::jobs::{Job, JobError, JobResult, Jobs};
use crate::registry::CommandId;
use crate::view::{DocumentId, DrawState, apply, invert};
use crate::{Content, Error, Invocation, Mark, PageRect, Shape, Space, Style, Text, TextKey};

/// How long a frame reads before "Reading…" shows.
pub(crate) const READING: Duration = Duration::from_millis(300);
/// How often the percent of "Reading…" is told again.
pub(crate) const PERCENT_EVERY: Duration = Duration::from_millis(250);
/// The color of a frame's words and of a place it could not read.
pub(crate) const GRAY: [u8; 3] = [128, 128, 128];

/// What the pop-ups of a frame depend on: its state, whether its guest shows, whether it reads for
/// longer than [`READING`], its percent, its finder's answer and the pop-up open.
pub(crate) type TagsKey = (
    String,
    bool,
    bool,
    Option<usize>,
    (usize, usize),
    Option<usize>,
);

/// A registered finder, by its id: what reads a frame the user
/// drags or a whole page, piece by piece. Its [`Find`] is the session's ([`Session::find`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Finder(pub(crate) &'static str);

impl Finder {
    /// The finder of Barcodes' guest, whose pages and frames' regions View's search reads
    /// (`barcodes.rs`): its frame's region, and the pop-ups its settings switch.
    pub(crate) const BARCODES: Finder = Finder("barcodes");
}

/// What a finder does: it plans the next piece of a window's frame or page and starts its
/// read in a job, reads a piece in that job, and takes what the job read. A guest's
/// ([`crate::guest`]) plans a piece that the core renders and has read in a job of the core's
/// ([`Session::read_piece`]).
pub(crate) trait Find: Send + Sync {
    /// The command that holds its frame.
    fn frame_command(&self) -> CommandId;
    /// The command that clears its frame.
    fn clear_command(&self) -> CommandId;
    /// Its error of a frame off the page.
    fn outside(&self) -> Error;
    /// Plans the next piece of the window's frame, or of its page when `whole`, and starts its
    /// read: whether anything changed.
    fn plan(&self, session: &mut Session, window: WindowId, whole: bool, jobs: &Jobs) -> bool;
    /// Reads a piece the core rendered, on a thread of the pool: its plates, in the order the
    /// piece names them, and whether the job is canceled. The core's finders read in their own
    /// jobs and are never asked.
    fn read(
        &self,
        piece: &wire::Piece,
        plates: Vec<wire::Plate>,
        canceled: &(dyn Fn() -> bool + Sync),
    ) -> Result<wire::Output, Error> {
        let _ = (piece, plates, canceled);
        Err(Error::new("extension.failed")
            .arg("id", "view")
            .arg("reason", "a finder of the core reads in its own job"))
    }
    /// Hands its guest a request of the core's own; none where it has no guest, or it failed.
    fn ask(&self, _session: &Session, _request: wire::Request) -> Option<wire::Response> {
        None
    }
    /// Takes what a job of its frame, or of its page when `whole`, read.
    fn take(
        &self,
        session: &mut Session,
        window: WindowId,
        whole: bool,
        generation: u64,
        result: JobResult,
    ) -> bool;
    /// Whether its search of the window's page has something to do that waits for the rest
    /// alone.
    fn due(&self, session: &Session, window: WindowId) -> bool;
    /// Whether its frame, read, is read again for the window's inks (the codes' kinds).
    fn stale(&self, _session: &Session, _window: WindowId) -> bool {
        false
    }
    /// Whether its piece of a page in flight runs on when the searches give way (a codes' look).
    fn runs_on(&self, _session: &Session, _window: WindowId) -> bool {
        false
    }
    /// The error of a panic of its pass ([`wire::TilePass`]), `reason`: its extension is stopped.
    fn broke(&self, reason: String) -> Error {
        Error::new("extension.failed")
            .arg("id", "view")
            .arg("reason", reason)
    }
    /// What its pass refused with, as View's error.
    fn failed(&self, failure: wire::Failure) -> Error {
        self.broke(failure.to_string())
    }
    /// The words it answers `request` with; none for no words.
    fn said(&self, session: &Session, request: wire::Request) -> Option<Text>;
    /// Whether its pop-ups stand on the page.
    fn popups(&self, session: &Session) -> bool;
    /// The frames of what it found in the window's frame.
    fn marks(&self, session: &Session, window: WindowId, out: &mut Vec<Mark>);
    /// What the pop-ups of its frame read show depend on, beside the frame's state.
    fn answer(&self, session: &Session, window: WindowId) -> Option<(usize, usize)>;
    /// The pop-ups of its frame read.
    fn tags(&self, session: &Session, window: WindowId) -> Option<Vec<Tag>>;
}

/// A finder as registered: its extension, its id and what it does.
#[derive(Clone)]
pub(crate) struct FinderEntry {
    pub source: &'static str,
    pub finder: Finder,
    pub find: Arc<dyn Find>,
}

/// A frame dragged around what a finder reads, as its window holds it.
#[derive(Clone, Debug)]
pub struct HeldFrame {
    /// As dragged, in its copy.
    pub rect: PageRect,
    /// The same at home, in points of the page as shown: what is read.
    pub(crate) home: [f64; 4],
    pub(crate) document: DocumentId,
    /// Whose it is.
    pub(crate) finder: Finder,
    /// The choice of layers it is read under.
    pub(crate) how: Drawn,
    pub state: FrameState,
    /// A store beside the document's that one of its calls went through: let go at the frame's
    /// end.
    pub(crate) own_store: bool,
    /// Its calls made and known of, for the percent of "Reading…".
    pub(crate) calls: Arc<Calls>,
    /// Its window's own inks' kinds when its codes were measured:
    /// other ones read it again.
    pub(crate) inks: InkLook,
    /// Its guest has answered [`wire::Response::Showing`] or [`wire::Response::PlanShowing`] in
    /// this reading of it: its pop-ups are the guest's from then, whatever its state.
    pub(crate) showing: bool,
}

/// The look of a window's inks, which what a frame's codes are measured by hangs on:
/// each ink's kind, the colors of those but
/// the Technical ones in print order, none while an ink's is its own swatch, and the substrate.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct InkLook {
    kinds: Vec<(String, wire::InkKind)>,
    colors: Vec<(String, Option<[u8; 3]>)>,
    substrate: wire::Substrate,
}

impl InkLook {
    pub(crate) fn of(view: &crate::view::View) -> InkLook {
        let (listed, substrate) = crate::guest::listed_inks(view);
        let printing = listed
            .iter()
            .filter(|ink| ink.kind != wire::InkKind::Technical);
        InkLook {
            colors: printing
                .map(|ink| (ink.name.clone(), ink.chosen.or(ink.shade)))
                .collect(),
            kinds: (listed.into_iter())
                .map(|ink| (ink.name, ink.kind))
                .collect(),
            substrate,
        }
    }

    /// Whether each of its inks looks the same in `own`, in the same order, on the same substrate:
    /// an ink listed only since changes nothing.
    pub(crate) fn holds(&self, own: &InkLook) -> bool {
        let kind = |of: &str| own.kinds.iter().find(|(name, _)| name == of);
        let kept = self.kinds.iter().all(|(name, known)| {
            kind(name).map_or(wire::InkKind::Normal, |(_, kind)| *kind) == *known
        });
        let mine = |(name, _): &&(String, _)| self.kinds.iter().any(|(known, _)| known == name);
        let mut colors: Vec<_> = own.colors.iter().filter(mine).cloned().collect();
        let unlisted = (self.kinds.iter())
            .filter(|(name, of)| *of != wire::InkKind::Technical && kind(name).is_none());
        colors.extend(unlisted.map(|(name, _)| (name.clone(), None)));
        kept && self.substrate == own.substrate && colors == self.colors
    }
}

/// The calls of a frame's job: made, and known of so far.
///
#[derive(Debug, Default)]
pub(crate) struct Calls {
    pub(crate) done: AtomicUsize,
    /// Of those done, the pieces of an empty region, for which nothing is drawn.
    empty: AtomicUsize,
    of: AtomicUsize,
    /// The percent last told: calls learned of later never bring it down.
    told: AtomicUsize,
}

impl Calls {
    /// More calls known of.
    pub(crate) fn more(&self, n: usize) {
        self.of.fetch_add(n, Ordering::Relaxed);
    }

    /// `n` calls are left, those known of before among them.
    pub(crate) fn left(&self, n: usize) {
        let of = self.done.load(Ordering::Relaxed) + n;
        self.of.fetch_max(of, Ordering::Relaxed);
    }

    /// Whether a call that drew is done.
    fn drew(&self) -> bool {
        // An empty piece is counted here before it is done.
        self.done.load(Ordering::Relaxed) > self.empty.load(Ordering::Relaxed)
    }

    /// The part done in whole percent, at most 99; none for one call.
    pub(crate) fn percent(&self) -> Option<usize> {
        let of = self.of.load(Ordering::Relaxed);
        let done = self.done.load(Ordering::Relaxed);
        let now = (done * 100).checked_div(of).unwrap_or(0).min(99);
        let told = self.told.fetch_max(now, Ordering::Relaxed).max(now);
        (of > 1).then_some(told)
    }
}

/// How far the reading of a frame is.
#[derive(Clone, Debug)]
pub enum FrameState {
    /// For the memory: a frame of more than one call waits for `Normal`. Or for the census of the
    /// file, where its plates cannot be counted without it.
    Waiting,
    Reading {
        since: Instant,
    },
    Read,
    Failed(Error),
}

impl FrameState {
    /// Waiting or reading: it has no answer yet.
    fn unanswered(&self) -> bool {
        matches!(self, FrameState::Waiting | FrameState::Reading { .. })
    }
}

/// The words of an error.
fn failed(error: &Error) -> Text {
    Text::Message {
        key: TextKey::error(error.code),
        args: error.args.clone(),
    }
}

/// The frame a window holds, its job's generation, its job in flight and its
/// open pop-up.
#[derive(Clone, Debug, Default)]
pub(crate) struct FrameHeld {
    pub(crate) frame: Option<HeldFrame>,
    pub(crate) generation: u64,
    pub(crate) in_flight: bool,
    /// The frame's find whose pop-up is open, from 0 as its finds stand.
    pub(crate) popup: Option<usize>,
}

impl FrameHeld {
    /// The frame held, as dragged.
    pub(crate) fn frame_rect(&self) -> Option<PageRect> {
        self.frame.as_ref().map(|frame| frame.rect)
    }

    /// The frame held stands at `rect`, its home unchanged: [`crate::view::View::go_home`].
    pub(crate) fn set_frame_rect(&mut self, rect: PageRect) {
        if let Some(frame) = &mut self.frame {
            frame.rect = rect;
        }
    }
}

/// A gray pop-up at the frame as dragged.
pub(crate) fn said(frame: &HeldFrame, rows: Vec<Content>) -> Tag {
    let rect = frame.rect;
    Tag {
        corners: [
            [rect.left, rect.bottom],
            [rect.left, rect.top],
            [rect.right, rect.top],
            [rect.right, rect.bottom],
        ],
        page: rect.page,
        rows: Content::List(rows),
        color: GRAY,
        wrong: false,
        first: false,
        series: false,
    }
}

/// View's error as the interface carries it.
pub(crate) fn read_error(error: &Error) -> wire::Failure {
    let args = (error.args.iter())
        .map(|(name, value)| (name.to_string(), value.clone()))
        .collect();
    wire::Failure {
        key: error.code.to_string(),
        args,
    }
}

impl Session {
    /// The frame a window holds, if it is the finder's of id `finder` (a guest's finder as it
    /// declares it): its state for a caller outside the crate, the window's tests.
    pub fn frame_held_by(&self, window: WindowId, finder: &str) -> Option<&HeldFrame> {
        let frame = self.views.get(&window)?.held_frame.frame.as_ref()?;
        (frame.finder.0 == finder).then_some(frame)
    }

    /// The frame a window holds, if it is `finder`'s.
    pub(crate) fn held_frame(&self, window: WindowId, finder: Finder) -> Option<&HeldFrame> {
        let frame = self.views.get(&window)?.held_frame.frame.as_ref()?;
        (frame.finder == finder).then_some(frame)
    }

    /// The frame a window holds for a guest's finder, as the interface carries it
    /// ([`wire::Query::Held`]).
    pub(crate) fn held_of(&self, window: WindowId, finder: Finder) -> Option<wire::Held> {
        let frame = self.held_frame(window, finder)?;
        let (state, late, failed) = match &frame.state {
            FrameState::Waiting => (wire::HeldState::Waiting, false, None),
            FrameState::Reading { since } => {
                (wire::HeldState::Reading, since.elapsed() >= READING, None)
            }
            FrameState::Read => (wire::HeldState::Read, false, None),
            FrameState::Failed(error) => (wire::HeldState::Failed, false, Some(read_error(error))),
        };
        let PageRect {
            page,
            left,
            bottom,
            right,
            top,
        } = frame.rect;
        Some(wire::Held {
            page,
            rect: [left, bottom, right, top],
            home: frame.home,
            state,
            late,
            percent: frame.calls.percent(),
            failed,
            showing: frame.showing,
        })
    }

    /// A finder's frame command: holds the frame, cut to the copy it began in and to the page,
    /// and read at a poll; one that misses the page is the finder's error. The frame held before,
    /// of either finder, goes.
    pub(crate) fn hold_frame(
        &mut self,
        window: WindowId,
        finder: Finder,
        rect: PageRect,
    ) -> Result<(), Error> {
        let Some(find) = self.find(finder) else {
            return Ok(());
        };
        if !self.check_page(window, find.frame_command(), rect.page)? {
            return Ok(());
        }
        let Some(view) = self.views.get(&window) else {
            return Ok(());
        };
        // Of the upright page, whatever angle it is shown at: what is read is of the file.
        let (Some(document), Some([wide, high])) = (view.document, view.upright) else {
            return Ok(());
        };
        let outside = || find.outside();
        let rect = view.cut_to_copy(rect).ok_or_else(outside)?;
        let shown = upright_rect(view, rect).ok_or_else(outside)?;
        let [l, t, r, b] = view.home_rect(shown);
        let home = [l.max(0.0), t.max(0.0), r.min(wide), b.min(high)];
        if !(home.iter().all(|side| side.is_finite()) && home[0] < home[2] && home[1] < home[3]) {
            return Err(outside());
        }
        // As dragged, cut to the page as its home is, in its copy.
        let [dx, dy] = [shown[0] - l, shown[1] - t];
        let back = view.page_device().and_then(invert);
        let rect = back.map_or(rect, |back| {
            let a = apply(back, [home[0] + dx, home[1] + dy]);
            let b = apply(back, [home[2] + dx, home[3] + dy]);
            PageRect {
                page: rect.page,
                left: a[0].min(b[0]),
                bottom: a[1].min(b[1]),
                right: a[0].max(b[0]),
                top: a[1].max(b[1]),
            }
        });
        let how = view.read_as();
        self.clear_frame(window);
        self.with_view(window, |view| {
            view.held_frame.frame = Some(HeldFrame {
                rect,
                home,
                document,
                finder,
                how,
                state: FrameState::Reading {
                    since: Instant::now(),
                },
                own_store: false,
                calls: Arc::default(),
                inks: InkLook::default(),
                showing: false,
            });
        });
        Ok(())
    }

    /// A finder's clear command, a page or a document changed: the frame goes, a call in flight
    /// stops.
    pub(crate) fn clear_frame(&mut self, window: WindowId) {
        self.let_frame_go(window);
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        view.held_frame.popup = None;
        let Some(frame) = view.held_frame.frame.take() else {
            return;
        };
        self.store_done(&frame);
    }

    /// A frame that read through a store beside its document's let it go.
    pub(crate) fn store_done(&mut self, frame: &HeldFrame) {
        if frame.own_store {
            self.frame_store_done(frame.document, frame.finder);
        }
    }

    /// The frame a window holds, while it has no answer yet.
    fn unanswered_frame(&self, window: WindowId) -> Option<&HeldFrame> {
        let frame = self.views.get(&window)?.held_frame.frame.as_ref()?;
        frame.state.unanswered().then_some(frame)
    }

    /// A frame with no answer yet goes, the one that waits for the memory too, whatever it shows.
    pub(crate) fn clear_unanswered(&mut self, window: WindowId) {
        if self.unanswered_frame(window).is_some() {
            self.clear_frame(window);
        }
    }

    /// Stop Drawing: a frame with no answer yet goes; of one its guest shows the reading alone
    /// ends, as a failure, and what is shown stays.
    pub(crate) fn halt_frame(&mut self, window: WindowId) {
        if !(self.unanswered_frame(window)).is_some_and(|frame| frame.showing) {
            return self.clear_unanswered(window);
        }
        // In this order: the stopped job's answer is not applied, and a frame that reads holds its
        // store ([`Session::frame_holds_store`]).
        self.let_frame_go(window);
        self.set_frame_state(window, FrameState::Failed(Error::new("frame.stopped")));
        let frame = (self.views.get(&window)).and_then(|view| view.held_frame.frame.clone());
        if let Some(frame) = frame {
            self.store_done(&frame);
        }
    }

    /// Lets a frame's call in flight go: what its window draws goes first, and it is asked again
    /// after.
    pub(crate) fn let_frame_go(&mut self, window: WindowId) {
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        if view.held_frame.in_flight {
            view.held_frame.in_flight = false;
            view.held_frame.generation += 1;
            self.stop_jobs(window, Some(Kind::Frame));
        }
    }

    /// Whether a frame has something to draw or to read: the ring, the deeper zoom and the
    /// searches wait for it.
    pub(crate) fn tool_reads(&self) -> bool {
        // One in a hidden tab is read once that is shown.
        (self.views.values())
            .filter(|view| !view.hidden)
            .any(|view| {
                (view.held_frame.frame.as_ref())
                    .is_some_and(|frame| matches!(frame.state, FrameState::Reading { .. }))
            })
    }

    /// When the loop wakes for a frame: "Reading…" shows [`READING`] after its
    /// start, and a guest that shows is asked for its tags once more then; a frame that waits for
    /// its window's picture is tried again when that picture may begin, at the end of the window's
    /// rest. Each where the last poll, at `polled`, came before it.
    pub(crate) fn frame_wakes(&self, polled: Instant) -> Option<Instant> {
        let of = |window: &WindowId| {
            let view = self.views.get(window)?;
            let frame = view.held_frame.frame.as_ref()?;
            let shown = match frame.state {
                // Its percent told again while "Reading…" shows. A guest that shows has no wake for
                // it: the percent changes at a piece's end, where its tags are asked for anyway.
                FrameState::Reading { since } if polled >= since + READING => {
                    let told = !frame.showing && frame.calls.percent().is_some();
                    told.then_some(polled + PERCENT_EVERY)
                }
                FrameState::Reading { since } => Some(since + READING),
                _ => None,
            };
            let due = frame.state.unanswered();
            let rest = view.moved.as_ref().map(|(_, at)| *at + self.rest);
            let rest = rest.filter(|_| due && !view.held_frame.in_flight);
            shown
                .into_iter()
                .chain(rest)
                .filter(|at| *at > polled)
                .min()
        };
        let shown = (self.windows.iter()).filter(|window| !self.hidden(**window));
        shown.filter_map(of).min()
    }

    /// Whether a frame of `finder` in the document has a call left through that finder's own
    /// store.
    pub(crate) fn frame_holds_store(&self, id: DocumentId, finder: Finder) -> bool {
        self.views.values().any(|view| {
            (view.held_frame.frame.as_ref()).is_some_and(|frame| {
                frame.document == id
                    && frame.finder == finder
                    && frame.own_store
                    && matches!(frame.state, FrameState::Reading { .. })
            })
        })
    }

    /// Starts the reading of the frames held, each when its own window has no need and no job of
    /// its picture in flight, by its finder; another choice of layers reads one again.
    ///
    pub(crate) fn schedule_frames(&mut self, jobs: &Jobs) -> bool {
        let mut changed = false;
        for window in self.windows.clone() {
            let Some(view) = self.views.get(&window) else {
                continue;
            };
            let Some(frame) = &view.held_frame.frame else {
                continue;
            };
            // Of an extension switched off nothing is read again.
            if !self.finder_on(frame.finder) {
                continue;
            }
            // Its codes measured with other inks' kinds than its window's own are measured again,
            // as another choice of layers reads it again.
            let measured = !matches!(frame.state, FrameState::Read)
                || !(self.find(frame.finder)).is_some_and(|find| find.stale(self, window));
            if frame.how != view.read_as() || !measured {
                let how = view.read_as();
                self.let_frame_go(window);
                self.with_view(window, |view| {
                    if let Some(frame) = &mut view.held_frame.frame {
                        frame.how = how;
                        frame.calls = Arc::default();
                        frame.showing = false;
                        frame.state = FrameState::Reading {
                            since: Instant::now(),
                        };
                    }
                });
                changed = true;
            }
            let Some(view) = self.views.get(&window) else {
                continue;
            };
            let Some(finder) = (view.held_frame.frame.as_ref())
                .filter(|frame| frame.state.unanswered())
                .map(|frame| frame.finder)
            else {
                continue;
            };
            let stopped = matches!(view.state, DrawState::Stopped | DrawState::Refused(_));
            let drawing = !matches!(self.need(window), Ok(None))
                || view.in_flight.is_some()
                || view.composing.is_some()
                || view.ground.in_flight.is_some();
            if view.held_frame.in_flight || view.asks_nothing() || (drawing && !stopped) {
                continue;
            }
            if let Some(find) = self.find(finder) {
                changed |= find.plan(self, window, false, jobs);
            }
        }
        changed
    }

    /// Applies a frame's reading of the window's current frame generation, by its finder.
    pub(super) fn apply_frame(
        &mut self,
        window: WindowId,
        generation: u64,
        result: JobResult,
    ) -> bool {
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        if generation != view.held_frame.generation {
            return false;
        }
        view.held_frame.in_flight = false;
        let Some(finder) = view.held_frame.frame.as_ref().map(|frame| frame.finder) else {
            return false;
        };
        let result = self.in_time(window, result);
        match self.find(finder) {
            Some(find) => find.take(self, window, false, generation, result),
            None => false,
        }
    }

    /// Whether `finder`'s pop-ups stand on the page.
    fn popups_on(&self, finder: Finder) -> bool {
        self.find(finder).is_some_and(|find| find.popups(self))
    }

    /// The frame `finder` holds, as dragged, and the frames of what it found, moved by the copy it
    /// was drawn in; none on another page.
    pub(crate) fn frame_marks(&self, window: WindowId, finder: Finder) -> Vec<Mark> {
        let (Some(view), Some(frame)) = (self.views.get(&window), self.held_frame(window, finder))
        else {
            return Vec::new();
        };
        let rect = frame.rect;
        if rect.page != view.page {
            return Vec::new();
        }
        let mut out = vec![Mark {
            space: Space::Page(rect.page),
            shape: Shape::Rectangle {
                left: rect.left,
                bottom: rect.bottom,
                right: rect.right,
                top: rect.top,
            },
            style: Style::Measure,
        }];
        if let Some(find) = self.find(finder) {
            find.marks(self, window, &mut out);
        }
        out
    }

    /// What the pop-ups of `finder`'s frame depend on: its state, whether its
    /// guest shows ([`HeldFrame::showing`]), whether it reads for longer than [`READING`] and its
    /// percent then, its finder's answer, the pop-up opened. A frame its guest shows has no
    /// percent here, and its lateness asks the guest for its tags once more. None with the pop-ups
    /// off or on another page. Builds no text.
    pub(crate) fn frame_tags_key(&self, window: WindowId, finder: Finder) -> Option<TagsKey> {
        let view = self.views.get(&window)?;
        let frame = self.held_frame(window, finder)?;
        if !self.popups_on(finder) || frame.rect.page != view.page {
            return None;
        }
        let late =
            matches!(frame.state, FrameState::Reading { since } if since.elapsed() >= READING);
        let state = format!("{:?}", frame.state)
            .split([' ', '('])
            .next()?
            .to_string();
        let percent = frame.calls.percent().filter(|_| late && !frame.showing);
        let answer = self.find(finder)?.answer(self, window)?;
        let popup = view.held_frame.popup;
        Some((state, frame.showing, late, percent, answer, popup))
    }

    /// The pop-ups of `finder`'s frame, with their
    /// [`frame_tags_key`](Self::frame_tags_key): the words of a frame not read at it as dragged,
    /// what its finder found once read, or since its guest has something to show.
    pub(crate) fn frame_tags(
        &self,
        window: WindowId,
        finder: Finder,
    ) -> Option<(TagsKey, Vec<Tag>)> {
        let tags_key = self.frame_tags_key(window, finder)?;
        let frame = self.held_frame(window, finder)?;
        let late = tags_key.2;
        if frame.showing {
            return Some((tags_key, self.shown_tags(window, finder, frame)?));
        }
        let tags = match &frame.state {
            FrameState::Waiting => vec![said(frame, vec![Content::Label(key("codes-wait"))])],
            FrameState::Reading { .. } if late => {
                let reading = key("codes-reading");
                let said_now = match tags_key.3 {
                    Some(n) => Text::Join(vec![
                        reading,
                        Text::Plain(" ".to_string()),
                        Text::Message {
                            key: TextKey::message("codes-percent"),
                            args: vec![("n", n.to_string())],
                        },
                    ]),
                    None => reading,
                };
                vec![said(frame, vec![Content::Label(said_now)])]
            }
            FrameState::Reading { .. } => Vec::new(),
            FrameState::Failed(error) => vec![said(frame, vec![Content::Label(failed(error))])],
            FrameState::Read => self.find(finder)?.tags(self, window)?,
        };
        Some((tags_key, tags))
    }

    /// The pop-ups of a frame its guest shows: the guest's, each of one series; after a
    /// failure too, unless it gives none any more (stopped, switched off), where View says it.
    fn shown_tags(&self, window: WindowId, finder: Finder, frame: &HeldFrame) -> Option<Vec<Tag>> {
        let error = match &frame.state {
            FrameState::Failed(error) => Some(error),
            _ => None,
        };
        let given = (error.is_none() || self.finder_on(finder))
            .then(|| self.find(finder)?.tags(self, window))
            .flatten();
        match (given, error) {
            (Some(mut tags), _) => {
                for tag in &mut tags {
                    tag.series = true;
                }
                Some(tags)
            }
            (None, Some(error)) => Some(vec![said(frame, vec![Content::Label(failed(error))])]),
            (None, None) => None,
        }
    }
}

/// What a job of a guest-read piece gives: the piece and what was read of it.
pub(crate) struct PieceRead {
    pub(crate) piece: wire::Piece,
    pub(crate) output: wire::Output,
}

/// The most bytes of the tiles one call of a piece draws, or the bound of a finder's store where that is
/// less; a piece of more is drawn in strips.
const AT_ONCE: u64 = 512 << 20;

/// The calls a piece of the whole tiles `grid` is drawn by, each pixel of it `plates` bytes: one where its
/// tiles take at most `most`, else strips of whole tile rows, as many as fit into half of that, for a
/// call holds its planes beside its tiles.
fn piece_calls(grid: Region, plates: usize, most: u64) -> Vec<Region> {
    let plates = u64::try_from(plates).unwrap_or(u64::MAX);
    let line = u64::from(grid.width).saturating_mul(plates).max(1);
    if line.saturating_mul(u64::from(grid.height)) <= most {
        return vec![grid];
    }
    let rows = most / 2 / line.saturating_mul(u64::from(TILE_SIDE));
    let rows = u32::try_from(rows).unwrap_or(u32::MAX).max(1);
    let high = rows.saturating_mul(TILE_SIDE);
    let end = grid.y + grid.height;
    (grid.y..end)
        .step_by(high as usize)
        .map(|y| Region {
            y,
            height: high.min(end - y),
            ..grid
        })
        .collect()
}

/// The plates of a region of the page raster, a byte a pixel row by row, filled call by call; what no
/// tile holds is blank.
struct PiecePlates {
    region: Region,
    plates: Vec<wire::Plate>,
}

impl PiecePlates {
    fn new(region: Region, names: &[String]) -> PiecePlates {
        let mut plates = PiecePlates {
            region,
            plates: Vec::new(),
        };
        for name in names {
            plates.add(name);
        }
        plates
    }

    /// One more plate, blank. Its samples are made where they stay: a copy would be held beside it.
    fn add(&mut self, ink: &str) {
        let pixels = self.region.width as usize * self.region.height as usize;
        self.plates.push(wire::Plate {
            ink: ink.to_string(),
            width: self.region.width,
            height: self.region.height,
            samples: std::iter::repeat_n(0u8, pixels).collect(),
        });
    }

    /// Lays `tiles` into the plates, with `all` those the plates lack too, in the order they come.
    fn lay(&mut self, tiles: &[ifpdf_view_drawing::Tile], all: bool) {
        for plate in tiles.iter().flat_map(|tile| &tile.plates).filter(|_| all) {
            if !self.plates.iter().any(|held| held.ink == plate.name) {
                self.add(&plate.name);
            }
        }
        for held in &mut self.plates {
            let of = tiles.iter().filter_map(|tile| {
                let plate = tile.plate(&held.ink)?;
                Some((tile.region, &plate.samples[..]))
            });
            lay_into(&mut held.samples, self.region, of);
        }
    }

    /// The part of the region `strip` covers, where it covers any.
    fn part(&self, strip: Region) -> Option<Region> {
        let of = self.region;
        let [x, y] = [of.x.max(strip.x), of.y.max(strip.y)];
        let right = (of.x + of.width).min(strip.x + strip.width);
        let bottom = (of.y + of.height).min(strip.y + strip.height);
        (x < right && y < bottom).then(|| Region {
            x,
            y,
            width: right - x,
            height: bottom - y,
        })
    }
}

/// Copies the samples of `parts`, each with its region, into those of `region`, nobody else's yet.
fn lay_into<'a>(
    samples: &mut Arc<[u8]>,
    region: Region,
    parts: impl Iterator<Item = (Region, &'a [u8])>,
) {
    let Some(samples) = Arc::get_mut(samples) else {
        return;
    };
    for (t, source) in parts {
        let x0 = region.x.max(t.x);
        let x1 = (region.x + region.width).min(t.x + t.width);
        let y0 = region.y.max(t.y);
        let y1 = (region.y + region.height).min(t.y + t.height);
        let n = x1.saturating_sub(x0) as usize;
        for y in y0..y1 {
            let from = (y - t.y) as usize * t.width as usize + (x0.saturating_sub(t.x)) as usize;
            let to = (y - region.y) as usize * region.width as usize
                + (x0.saturating_sub(region.x)) as usize;
            if let (Some(src), Some(dst)) =
                (source.get(from..from + n), samples.get_mut(to..to + n))
            {
                dst.copy_from_slice(src);
            }
        }
    }
}

/// The red light ([`wire::Piece::red`]) of `region`, a byte a pixel: the measure's composite of the
/// plates rendered (`barcodes.rs`, `measure_code`), the printing ones first, then the Technical ones,
/// each once in the order the tiles give them.
fn red_of(
    tiles: &[ifpdf_view_drawing::Tile],
    region: Region,
    document: &ifpdf_view_document::Document,
    lit: &Lit,
    render: &dyn ifpdf_view_drawing::Render,
) -> Result<Vec<u8>, DrawError> {
    let mut names: Vec<&str> = Vec::new();
    for plate in tiles.iter().flat_map(|tile| &tile.plates) {
        if !names.contains(&plate.name.as_str()) {
            names.push(&plate.name);
        }
    }
    let technical = |name: &&str| lit.kind(name) == ifpdf_view_drawing::InkKind::Technical;
    let (die, inks): (Vec<&str>, Vec<&str>) = names.into_iter().partition(technical);
    let lit = lit.of_plates(inks.into_iter().chain(die));
    super::barcodes::red_light(tiles, region, document, lit.composite(), render)
}

impl Session {
    /// The calls of a window's frame a native piece of it is counted in, `left` with it. With `own`
    /// the piece goes through its finder's own store, which the frame then drops at its end: a
    /// later piece through the document's takes nothing back.
    fn frame_piece(&mut self, window: WindowId, left: usize, own: bool) -> Arc<Calls> {
        let mut calls = Arc::default();
        self.with_view(window, |view| {
            if let Some(frame) = &mut view.held_frame.frame {
                if own {
                    frame.own_store = true;
                }
                frame.calls.left(left);
                calls = Arc::clone(&frame.calls);
                if !matches!(frame.state, FrameState::Reading { .. }) {
                    frame.state = FrameState::Reading {
                        since: Instant::now(),
                    };
                }
            }
        });
        calls
    }

    /// Whether a window's frame whose guest says that it waits is held back: while the memory is
    /// short and none of its pieces was drawn, as a frame of the core's of more than one call. A
    /// piece of an empty region draws nothing, and a heavy one may stand behind it.
    fn frame_piece_waits(&self, window: WindowId) -> bool {
        let frame = (self.views.get(&window)).and_then(|view| view.held_frame.frame.as_ref());
        let begun = frame.is_some_and(|frame| frame.calls.drew());
        !begun && self.pressure != Pressure::Normal
    }

    /// The finder `finder` as registered.
    pub(crate) fn find(&self, finder: Finder) -> Option<Arc<dyn Find>> {
        (self.finders.iter())
            .find(|entry| entry.finder == finder)
            .map(|entry| Arc::clone(&entry.find))
    }

    /// Whether the extension that registered `finder` is on.
    fn finder_on(&self, finder: Finder) -> bool {
        let entry = self.finders.iter().find(|entry| entry.finder == finder);
        entry.is_none_or(|entry| self.extension_on(entry.source))
    }

    /// The finder `id` of the extension `source`, as registered.
    pub(crate) fn finder_of(&self, source: &str, id: &str) -> Option<Finder> {
        (self.finders.iter())
            .find(|entry| entry.source == source && entry.finder.0 == id)
            .map(|entry| entry.finder)
    }

    /// The check that holds `tool` put on in a window in place of another, the hand unmoved (a
    /// finder's first frame read in a document); none holds it: nothing.
    pub(crate) fn put_holder_on(&mut self, window: WindowId, tool: &str) {
        if let Some(check) = self.holder(tool) {
            _ = self.pick_check(window, check, Some(true), false);
        }
    }

    /// A guest's [`ifpdf_view_extension::Effect::Check`]: its own check `check` put on in a window
    /// in place of another, the hand unmoved; already on, nothing changes.
    pub(crate) fn put_check_on(&mut self, window: WindowId, check: &str) {
        if self.view(window).and_then(|view| view.check) != Some(check) {
            _ = self.pick_check(window, check, Some(true), false);
        }
    }

    /// A guest's [`wire::Effect::Show`]: goes to the page of `rect` and brings it into view by the
    /// rules of a row of Messages ([`Session::bring_place`]), one step of the history, and marks it
    /// for a moment ([`Session::brought_overlay`]); `by` is the command that asked. `tool` is picked
    /// first where another is in hand, with no read by Whole page at once: a row is no ask.
    pub(crate) fn show_place(
        &mut self,
        window: WindowId,
        tool: Option<&str>,
        rect: PageRect,
        by: Invocation,
    ) {
        // A row clicked with another tool in the hand takes the section's tool back, so its
        // block has its frame.
        if let Some(tool) = tool
            && self.tool(window) != Some(tool)
        {
            // A tool not registered (a bench's session): the row is shown alone.
            _ = self.pick_tool_by(window, tool, false);
        }
        if self.refused_waiting(window) {
            return;
        }
        let from = self.spot(window);
        let way_back = self.take_zoomed_in(window);
        self.in_one_step(window, |session| {
            session.go_to_page(window, |_, _| rect.page);
            session.bring_place(window, rect);
        });
        self.put_zoomed_in(window, way_back);
        let blinks = self.blinks();
        if let Some(view) = self.views.get_mut(&window) {
            view.brought = Some(Brought::new(rect, by, blinks));
        }
        self.moved_from(window, from);
    }

    /// The frame a window holds has something to show already ([`wire::Response::Showing`],
    /// [`wire::Response::PlanShowing`]): whether it begins to show by this.
    pub(crate) fn show_frame(&mut self, window: WindowId) -> bool {
        let mut begins = false;
        self.with_view(window, |view| {
            if let Some(frame) = &mut view.held_frame.frame {
                begins = !std::mem::replace(&mut frame.showing, true);
            }
        });
        begins
    }

    /// The state of the frame a window holds, if any.
    pub(crate) fn set_frame_state(&mut self, window: WindowId, state: FrameState) {
        self.with_view(window, |view| {
            if let Some(frame) = &mut view.held_frame.frame {
                frame.state = state;
            }
        });
    }

    /// The finders registered, the core's and the guests'.
    pub(crate) fn set_finders(&mut self, finders: Vec<FinderEntry>) {
        self.finders = finders;
    }

    /// Reads a piece a finder planned: the core renders its plates under the window's
    /// layers through the document's store, and its finder reads them in a job of the pool,
    /// whose stop is the read's cancel (`whole`: a piece of the page's search, else of the
    /// frame). A native piece of an empty region is read with no plate, and nothing is rendered for
    /// it. A piece outside the page or too large to render is the finder's error. A piece of
    /// the page's search starts only when one may ([`Session::search_may_start`]). Whether a job
    /// started.
    pub(crate) fn read_piece(
        &mut self,
        window: WindowId,
        finder: Finder,
        piece: wire::Piece,
        whole: bool,
        jobs: &Jobs,
    ) -> Result<bool, Error> {
        let Some(find) = self.find(finder) else {
            return Ok(false);
        };
        match piece.reader {
            wire::Reader::Codes => return self.start_code_frame(window, piece, jobs),
            wire::Reader::Pass { .. } => {
                return Ok(self.go_on_pass(window, finder, &piece, jobs));
            }
            _ => {}
        }
        // Beside a piece of the extension's own of a page the readings of its pass go on.
        let mut reads = false;
        let (left, waits, marked) = match piece.reader {
            wire::Reader::Native {
                left,
                waits,
                document_store,
                ..
            } => (Some(left), waits, document_store),
            _ => (None, false, false),
        };
        let native = left.is_some();
        if whole && native && self.passes_in(window, finder) {
            let (read, draws) = self.beside_piece(window, finder, piece.page, jobs);
            reads = read;
            if !draws {
                return Ok(reads);
            }
        }
        if whole && !self.search_may_start(window) {
            return Ok(reads);
        }
        let Some(view) = self.views.get(&window) else {
            return Ok(false);
        };
        let document = match (&view.held_frame.frame, whole) {
            (Some(frame), false) => frame.document,
            _ => view.document.ok_or_else(|| find.outside())?,
        };
        // The page is the guest's value, the page in work of a page's reading maybe not the one
        // shown: one the document has not is refused before anything renders.
        if !(1..=view.pages).contains(&piece.page) {
            return Err(Error::new("extension.failed")
                .arg("id", finder.0)
                .arg("reason", "a piece of a page the document has not"));
        }
        let how = view.read_as();
        let generation = if whole {
            view.search.generation
        } else {
            view.held_frame.generation
        };
        let spots = census_spots(self.info.get(&document), piece.page);
        // The plates the request renders, whatever the piece names: the page's process inks and its
        // spots by the census; with none the most the page may draw, not the window's inks.
        let rendered = plates_at(spots, piece.ppi);
        // The red light's composite is the measure's, of the window's inks as they are now.
        let lit = piece.red.then(|| Lit::of(view));
        let open = self
            .documents
            .get(&document)
            .ok_or_else(|| find.outside())?;
        let (doc, mut kept) = (open.document.clone(), Arc::new(open.kept.clone()));
        let limit = match piece.red {
            true => open.codes.measure_bits,
            false => open.codes.look_bits,
        };
        let limit = limit.unwrap_or(super::barcodes::BITS);
        let [l, t, r, b] = piece.region;
        // Empty as the guest gave it, before the cut: a region off the page is refused.
        let empty = native && (l >= r || t >= b);
        // The region cut to the page, and the whole tiles around it, as the engine takes them; none
        // for an empty one.
        let ground = if empty {
            None
        } else {
            let (wide, high) = guarded(|| self.render.raster(&doc, piece.page, piece.ppi))
                .map_err(|error| draw_error(&error))?;
            let (r, b) = (r.min(wide), b.min(high));
            if l >= r || t >= b {
                return Err(find.outside());
            }
            let region = Region {
                x: l,
                y: t,
                width: r - l,
                height: b - t,
            };
            let sides = [l, t, r, b].map(f64::from);
            Some((region, tiles_around(sides, (wide, high))))
        };
        let most = bound(self.search_store);
        let bytes = ground.map_or(0, |(_, grid)| {
            u64::from(grid.width) * u64::from(grid.height)
        });
        // A native piece is bound by its plates' bits and its red light's byte a pixel; over it,
        // nothing is rendered and its extension is told so.
        let mut over = false;
        // A frame's piece marked for the document's store, of at most a block of whole tiles,
        // draws through it; any other through its finder's own, so the window's pages stay in the
        // document's.
        let side = BLOCK * TILE_SIDE;
        let own = ground.is_some_and(|(_, grid)| {
            !(marked && !whole && grid.width <= side && grid.height <= side)
        });
        if native {
            if let Some((_, grid)) = ground {
                let bits = Bits::most(grid.width, grid.height);
                let plates = u64::try_from(rendered);
                let bits = bits.saturating_mul(plates.unwrap_or(u64::MAX));
                over = bits.saturating_add(if piece.red { bytes } else { 0 }) > bound(limit);
            }
            if waits && !whole && self.frame_piece_waits(window) {
                let frame = view.held_frame.frame.as_ref();
                let known = frame.is_some_and(|of| matches!(of.state, FrameState::Waiting));
                self.set_frame_state(window, FrameState::Waiting);
                return Ok(!known);
            }
            if own && let Some(open) = self.documents.get_mut(&document) {
                kept = (open.codes).own_store(User::Finder(finder), &doc, most);
            }
        }
        // A guest's reader gets a plate for each name the piece gives, held by the page or not; the
        // red light is one more, a byte a pixel.
        let plates = rendered.max(piece.plates.len());
        let plates =
            u64::try_from(plates.saturating_add(usize::from(lit.is_some()))).unwrap_or(u64::MAX);
        if !native && bytes.saturating_mul(plates) > most {
            return Err(Error::new("extension.failed")
                .arg("id", finder.0)
                .arg("reason", "a piece too large to render"));
        }
        let page = piece.page;
        let calls = left
            .filter(|_| !whole)
            .map(|left| self.frame_piece(window, left, own));
        if !whole {
            self.stop_searches();
            self.stop_around_all();
            for other in self.windows.clone() {
                self.stop_deeper(other);
            }
        }
        let render = Arc::clone(&self.render);
        let look = whole && native;
        let handle = jobs.spawn(Job::new(move |stop| {
            if over {
                let output = wire::Output::Memory;
                return Ok(Box::new(PieceRead { piece, output }));
            }
            let mut handed = piece.clone();
            let mut plates = Vec::new();
            if let Some((region, grid)) = ground {
                let cancel = Cancel::new();
                let flag = cancel.clone();
                stop.on_stop(move || flag.cancel());
                let mut request =
                    plates_request(piece.page, piece.ppi, grid, (1, 4), &kept, how, cancel);
                request.spots = spots;
                let failed = |error| match error {
                    DrawError::Canceled => JobError::Stopped,
                    error => JobError::Failed(draw_error(&error)),
                };
                let region = if native { grid } else { region };
                if native {
                    let [right, bottom] = [grid.x + grid.width, grid.y + grid.height];
                    handed.region = [grid.x, grid.y, right, bottom];
                }
                let mut whole = PiecePlates::new(region, &piece.plates);
                // The red light is the last plate, its ink empty.
                let mut red = PiecePlates::new(region, &[]);
                if lit.is_some() {
                    red.add("");
                }
                for strip in piece_calls(grid, rendered, most.min(AT_ONCE)) {
                    if stop.is_stopped() {
                        return Err(JobError::Stopped);
                    }
                    request.region = strip;
                    let tiles = guarded(|| render.plates(&doc, &request)).map_err(failed)?;
                    // A native piece has every plate of its tiles, in the order they come.
                    whole.lay(&tiles, native);
                    if let (Some(lit), Some(part), Some(plate)) =
                        (&lit, red.part(strip), red.plates.first_mut())
                    {
                        let light = red_of(&tiles, part, &doc, lit, &*render).map_err(failed)?;
                        lay_into(&mut plate.samples, region, [(part, &light[..])].into_iter());
                    }
                }
                plates = whole.plates;
                plates.append(&mut red.plates);
            }
            let canceled = || stop.is_stopped();
            let output = find.read(&handed, plates, &canceled);
            if stop.is_stopped() {
                return Err(JobError::Stopped);
            }
            let output = output.map_err(JobError::Failed)?;
            if let Some(calls) = &calls {
                if empty {
                    calls.empty.fetch_add(1, Ordering::Relaxed);
                }
                calls.done.fetch_add(1, Ordering::Relaxed);
            }
            Ok(Box::new(PieceRead { piece, output }))
        }));
        let kind = if whole { "search" } else { "frame" };
        let log = self.job_spawned(Some(window), kind, vec![("page", page.into())]);
        if whole {
            self.piece_begun(window, finder, page);
        }
        self.with_view(window, |view| {
            if whole {
                view.search.in_flight = Some(finder);
                // A native piece runs on, as a look: its answer depends on no view.
                view.search.piece = match look {
                    true => super::search::Flight::Look,
                    false => super::search::Flight::Block,
                };
            } else {
                view.held_frame.in_flight = true;
            }
        });
        self.running.push(Running {
            window,
            kind: if whole { Kind::Search } else { Kind::Frame },
            generation,
            trial: 0,
            handle,
            log,
        });
        Ok(true)
    }

    /// Whether a piece of a window's search may start now, by the gates of the core's finders: a
    /// search may start ([`Session::search_ready`]), none is in flight in the window, and its
    /// document does not stand still ([`crate::View::stands_still`]).
    pub(crate) fn search_may_start(&self, window: WindowId) -> bool {
        self.views.get(&window).is_some_and(|view| {
            view.search.in_flight.is_none() && !view.asks_nothing() && self.search_ready()
        })
    }
}

#[cfg(test)]
#[path = "held_frame_tests.rs"]
mod tests;
