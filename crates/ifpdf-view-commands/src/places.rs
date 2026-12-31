//! The places of a row of Messages: a click on a row of "About This
//! File", "Not Drawn" or "Repaired", or of the engine's notes, brings one of them into the window and makes its frame the bold
//! one, which blinks; a click on the open row stays at it, and the buttons under the row go to the
//! others, round. Here are the open row with its turn ([`Open`]), the move ([`Session::bring_place`]), the steps of the blinking ([`step`]) and
//! `remarks.show`; what the lists hold is `omitted.rs`'s and `remarks.rs`'s.
//!
//! And the place a command of an extension's showed: moved to by the
//! same rules, a frame of View's own round it that blinks as long and goes ([`Brought`]). A double
//! click on the row of either brings its place nearer, and so does the zoom button under the row,
//! whose next press gives the zoom before back:
//! nothing else does.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ifpdf_view_drawing::Repair;
use ifpdf_view_extension::Level;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::omitted::{Sight, To, at_least};
use super::{Session, WindowId, meter, omitted};
use crate::extension::{PlaceTurn, place_at};
use crate::panels::MESSAGES;
use crate::registry::CommandId;
use crate::view::{View, Zoom, apply, invert};
use crate::viewing::zoom_place_run;
use crate::{Content, Error, Invocation, Overlay, PageRect};

/// `remarks.show`: an object an error or a warning about the file is about, shown.
pub const REMARKS_SHOW: CommandId = CommandId::new("remarks.show");

/// The blinking of the bold frame from the click: lit, then dark, so many times, then lit for good.
const LIT: Duration = Duration::from_millis(350);
const DARK: Duration = Duration::from_millis(250);
const TIMES: u32 = 3;
/// At most three flashes in any second (WCAG 2.2, 2.3.1), also of clicks one after another, each of
/// which begins with a lit step: the period and the lit step are a third of a second or longer.
const _: () = assert!(LIT.as_millis() >= 334 && LIT.as_millis() + DARK.as_millis() >= 334);

/// The part of the area an object larger than it is made to fill.
const FILLED: f64 = 0.9;

/// Whether the bold frame is lit `since` the click, and when after the click that changes next.
pub(crate) fn step(since: Duration) -> (bool, Option<Duration>) {
    let period = LIT + DARK;
    let begins = (0..TIMES).map(|n| period * n);
    let Some(began) = begins.take_while(|began| *began <= since).last() else {
        return (true, None);
    };
    if since < began + LIT {
        (true, Some(began + LIT))
    } else if since < began + period {
        (false, Some(began + period))
    } else {
        (true, None)
    }
}

/// Whether the frame round a [`Brought`] place is there `since` the click, and when after the click
/// that changes next: the steps of [`step`] up to the end of the last lit one, or lit all that time
/// where it does not blink; then gone, and nothing changes any more.
pub(crate) fn passing(since: Duration, blinks: bool) -> (bool, Option<Duration>) {
    let end = (LIT + DARK) * (TIMES - 1) + LIT;
    if since >= end {
        (false, None)
    } else if blinks {
        step(since)
    } else {
        (true, Some(end))
    }
}

/// The place an extension's command ([`Session::show_place`]) or a row of Messages
/// ([`Session::show_row`]) showed last in a window.
#[derive(Clone, Debug)]
pub(crate) struct Brought {
    place: PageRect,
    /// The command that led to it: a second press on a row that runs the same one is about it.
    by: Invocation,
    at: Instant,
    /// Whether the frame round it blinks, else stands still; `None`: there is none, in a session told
    /// nothing of motion, whose picture would hold it or not by the time the picture took, and of a
    /// row of Messages, which has its bold frame.
    blinks: Option<bool>,
    /// When the window's overlay was last asked for with it ([`Session::brought_overlay`]).
    looked: Arc<Mutex<Option<Instant>>>,
}

impl Brought {
    /// The place `by` leads to now.
    pub fn new(place: PageRect, by: Invocation, blinks: Option<bool>) -> Brought {
        Brought {
            place,
            by,
            at: Instant::now(),
            blinks,
            looked: Arc::default(),
        }
    }

    fn looked(&self) -> std::sync::MutexGuard<'_, Option<Instant>> {
        self.looked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(test)]
    pub fn clicked_at(&mut self, at: Instant) {
        self.at = at;
    }
}

/// The way back from the zoom a list of places made: the window's, not a row's. It begins where the
/// zoom button under a row or a double click on one made the scale larger, and ends with any zoom that
/// is not a list's, another page gone to by hand and another document.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ZoomedIn {
    /// The mode there was, so that Fit comes back as Fit.
    before: Zoom,
    /// The zoom the lists left: while it is the view's, no other came between.
    left: Zoom,
}

/// A row of the lists of Messages, by its index from 0: in the page's list, or in
/// [`Session::remarks`]. Of the engine's notes one that has places of its own, those of the objects it
/// concerns among them: one with a mark opens the row of an object of the lists above.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Opened {
    Omission(usize),
    Defect(usize),
    Remark(usize),
    Note(usize),
}

/// The rows Messages lists of both lists of the page ([`Session::rows_listed`]): those of the
/// omissions, and those of the defects with their lines.
pub(crate) type RowsListed = (Vec<usize>, Vec<(usize, bool)>);

/// The rows both lists of the page showed at the click on the open row, and where the click left the
/// window: while it looks there they stay, so that the row stays under the pointer.
#[derive(Debug)]
pub(crate) struct Kept {
    pub sight: Sight,
    /// Indices in the page's omissions.
    pub omissions: Vec<usize>,
    /// Indices in the page's defects, each with whether its row had the line that not all the places
    /// are known.
    pub defects: Vec<(usize, bool)>,
}

impl Kept {
    /// `rows` ([`Session::rows_listed`]) as they stood before the press that left `view` here.
    fn at(view: &View, rows: RowsListed) -> Arc<Kept> {
        let (omissions, defects) = rows;
        Arc::new(Kept {
            sight: Sight::of(view),
            omissions,
            defects,
        })
    }
}

/// The open row of Messages: one of all its lists, so opening one closes another's.
#[derive(Clone, Debug)]
pub(crate) struct Open {
    pub row: Opened,
    /// The key of the drawn options and the page a row of the page's lists is of.
    options: u64,
    pub page: usize,
    /// The place in turn, from 0 in [`Places::list`].
    pub at: usize,
    pub clicked: Instant,
    /// Whether its frame blinks: motion was not reduced at the click.
    pub blinks: bool,
    pub kept: Option<Arc<Kept>>,
}

impl Open {
    /// Whether it is open while `view` shows what it shows: a remark's on every page, another's on
    /// its own page under its options.
    pub fn holds(&self, view: &View) -> bool {
        matches!(self.row, Opened::Remark(_))
            || self.options == view.drawn_whole().options() && self.page == view.page
    }
}

/// The places a row leads to, in the order of its turn, and whether there are more past them.
pub(crate) struct Places {
    pub list: Vec<PageRect>,
    pub more: bool,
}

/// Which of the places of the open row of Messages its command goes on to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PlaceGo {
    Next,
    Previous,
}

impl PlaceGo {
    /// The place after or before `at`, from 0, of `count`, round.
    pub(super) fn from(self, at: usize, count: usize) -> usize {
        match self {
            _ if count == 0 => 0,
            PlaceGo::Next => (at + 1) % count,
            PlaceGo::Previous => (at + count - 1) % count,
        }
    }
}

/// The place a press on a row is about.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Which {
    /// Of the open row the one it is at.
    Own,
    /// Of the open row the one after or before it.
    Go(PlaceGo),
    /// This one, from 1.
    At(usize),
}

impl Which {
    /// Of a command's settings: `place` before `go`.
    pub(super) fn of(place: Option<usize>, go: Option<PlaceGo>) -> Which {
        match (place, go) {
            (Some(place), _) => Which::At(place),
            (None, Some(go)) => Which::Go(go),
            (None, None) => Which::Own,
        }
    }
}

/// When each window's overlay was last asked for ([`Session::omitted_overlay`]).
pub(crate) type Looked = Mutex<HashMap<WindowId, Instant>>;

/// "2 of 5" of an open row whose turn is at `at`, from 0, of `count` places; `None` where there is
/// but one.
pub(crate) fn turn_note(at: usize, count: usize, more: bool) -> Option<Content> {
    (count > 1 || count == 1 && more)
        .then(|| Content::Note(place_at(&(at + 1).to_string(), &at_least(count, more))))
}

/// The buttons under the open row that runs `show` and is at its place `at`, from 0, of `list`, with
/// `more` where there may be others: Previous, the count and Next where it has several, the zoom,
/// `near` or not, and Copy. `None` for a row with no place.
pub(crate) fn buttons(
    at: usize,
    (list, more): (&[PageRect], bool),
    near: bool,
    show: &Invocation,
) -> Option<Content> {
    let place = list.get(at)?;
    let number = |of: usize| u32::try_from(of).unwrap_or(u32::MAX);
    let go = |to: PlaceGo| {
        let mut run = show.clone();
        if let Some(settings) = run.settings.as_object_mut() {
            settings.insert("go".to_string(), json!(to));
        }
        run
    };
    let turn = (list.len() > 1).then(|| PlaceTurn {
        at: number(at + 1),
        count: number(list.len()),
        more,
        previous: go(PlaceGo::Previous),
        next: go(PlaceGo::Next),
    });
    let sides = [place.left, place.bottom, place.right, place.top];
    let copy = Invocation::bare(omitted::MESSAGES_COPY.as_str());
    Some(Content::Places {
        depth: 0,
        turn,
        zoom: zoom_place_run(place.page, sides),
        near,
        right: Vec::new(),
        copy: Some(copy),
    })
}

pub(crate) fn page_rect(page: usize, [left, bottom, right, top]: [f64; 4]) -> PageRect {
    PageRect {
        page,
        left,
        bottom,
        right,
        top,
    }
}

/// The part of `rect`, of the page `view` shows, that the page shows: cut to the shown box as
/// [`View::shown_point`] measures it, a line or a point staying one; the whole of it where it is off
/// the page wholly or the page's boxes are not read. Bounds are taken before clipping: those of a
/// background or a line far past the page must not shrink the page to a few pixels.
pub(crate) fn part_shown(view: &View, rect: PageRect) -> PageRect {
    let cut = || {
        let [width, height] = view.page_size()?;
        let whole = meter::shown_rect(view, rect)?;
        let part = meter::cut(whole, [0.0, 0.0, width, height])?;
        if part == whole {
            return None;
        }
        let back = invert(view.device()?)?;
        let [x0, y0, x1, y1] = part;
        let ([ax, ay], [bx, by]) = (apply(back, [x0, y0]), apply(back, [x1, y1]));
        let bounds = [ax.min(bx), ay.min(by), ax.max(bx), ay.max(by)];
        Some(page_rect(rect.page, bounds))
    };
    cut().unwrap_or(rect)
}

impl Session {
    /// Gives the session the system's word on motion, asked at each click on a row of Messages and
    /// at each place an extension shows: `true` where it is reduced. A session told nothing takes it
    /// for reduced, so that no test and no headless run waits for a blink or takes a picture in the
    /// dark, and draws no frame that goes by the clock.
    pub fn set_reduced_motion(&mut self, reduced: impl Fn() -> bool + Send + Sync + 'static) {
        self.reduced_motion = Some(Box::new(reduced));
    }

    /// The places of `row`, of `page` where the page's lists have it; `None` where there is no such
    /// row, a defect with no object left, or a note without places of its own known now.
    pub(crate) fn places(&self, window: WindowId, page: usize, row: Opened) -> Option<Places> {
        let notes = || self.page_notes(window, page);
        Some(match row {
            Opened::Omission(at) => Places {
                list: (notes()?.omissions().get(at)?.bounds().into_iter())
                    .map(|bounds| page_rect(page, bounds))
                    .collect(),
                more: false,
            },
            Opened::Defect(at) => {
                let notes = notes()?;
                let defect = notes.defects().get(at)?;
                if defect.objects().is_empty() {
                    return None;
                }
                let repairs = defect.objects().iter();
                Places {
                    list: (repairs.filter_map(|&at| notes.repairs().get(at)))
                        .filter_map(Repair::bounds)
                        .map(|bounds| page_rect(page, bounds))
                        .collect(),
                    more: defect.cut(),
                }
            }
            Opened::Remark(at) => {
                let remark = self.remarks(window).get(at)?;
                Places {
                    list: remark.places.clone(),
                    more: remark.more,
                }
            }
            Opened::Note(at) => match self.note_leads(window, page, &*notes()?, at)?.to {
                To::Places(places) => places,
                To::Records { .. } | To::Nowhere(_) => return None,
            },
        })
    }

    /// Whether the window has a document.
    pub(crate) fn has_document(&self, window: WindowId) -> bool {
        (self.views.get(&window)).is_some_and(|view| view.document.is_some())
    }

    /// A click on `row`, or its command: makes it the window's open one, goes to the page of the
    /// place in turn and brings it ([`Session::bring_place`]), all one step of the history. In turn
    /// is the place `which` names by its number; else of the row open already the one it is at, or the
    /// one after or before it, round; else the first that meets the part of the page in the window, or
    /// the first of all. A row with no place goes to `page`, that of the page's lists it is of. `by` is what the
    /// row runs, for the second press of a double click on it ([`Session::bring_nearer`]).
    pub(crate) fn show_row(
        &mut self,
        window: WindowId,
        page: usize,
        row: Opened,
        places: &Places,
        which: Which,
        by: Invocation,
    ) -> Result<(), Error> {
        let Some(view) = self.views.get(&window) else {
            return Ok(());
        };
        let list = &places.list;
        let (of_list, here) = (!matches!(row, Opened::Remark(_)), page == view.page);
        let turn = (view.omitted.opened(view))
            .filter(|open| open.row == row && (here || !of_list))
            .map(|open| open.at);
        let at = match (which, turn) {
            (Which::At(place), _) => (place.checked_sub(1).filter(|at| *at < list.len()))
                .ok_or_else(|| {
                    Error::new("messages.place")
                        .arg("place", place)
                        .arg("count", at_least(list.len(), places.more))
                })?,
            (Which::Go(go), Some(at)) => go.from(at, list.len()),
            (Which::Own, Some(at)) if at < list.len() => at,
            (Which::Own, Some(_)) => 0,
            (_, None) => {
                let sight = Sight::of(view);
                let meets = |place: &PageRect| {
                    let bounds = [place.left, place.bottom, place.right, place.top];
                    place.page == view.page && sight.meets(Some(bounds))
                };
                list.iter().position(meets).unwrap_or(0)
            }
        };
        let kept = (of_list && here).then(|| self.rows_listed(window));
        let shown = list.get(at).copied();
        let to = shown.map_or(page, |place| place.page);
        let from = self.spot(window);
        let way_back = self.take_zoomed_in(window);
        self.in_one_step(window, |session| {
            session.go_to_page(window, |_, _| to);
            if let Some(place) = shown {
                session.bring_place(window, place);
            }
        });
        self.put_zoomed_in(window, way_back);
        let blinks = self.blinks() == Some(true);
        if let Some(view) = self.views.get_mut(&window) {
            view.brought = shown.map(|place| Brought::new(place, by, None));
            view.omitted.open = Some(Open {
                row,
                options: view.drawn_whole().options(),
                page,
                at,
                clicked: Instant::now(),
                blinks,
                kept: kept.map(|rows| Kept::at(view, rows)),
            });
        }
        self.moved_from(window, from);
        Ok(())
    }

    /// Brings `place`, on the page shown, into the window by as little as shows it, and
    /// never nearer: the part of it the page shows, as it stands on the
    /// screen, stays where it is while it is whole in the area, however small; else it goes to the
    /// middle, the zoom unmoved; one larger than the area is brought farther.
    pub(super) fn bring_place(&mut self, window: WindowId, place: PageRect) {
        let Some(view) = self.views.get(&window) else {
            return;
        };
        let ends = || {
            let [left, top, right, bottom] = meter::shown_rect(view, part_shown(view, place))?;
            Some([
                view.area_point([left, top])?,
                view.area_point([right, bottom])?,
            ])
        };
        let Some(ends) = ends() else {
            return;
        };
        let [x0, y0, x1, y1] = meter::bounds(&ends);
        let (area, center) = (view.area(), view.center());
        let sides = [x1 - x0, y1 - y0];
        let middle = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
        let inside = x0 >= -1.0 && y0 >= -1.0 && x1 <= area.width + 1.0 && y1 <= area.height + 1.0;
        if inside {
            return;
        }
        if sides[0] <= area.width && sides[1] <= area.height {
            self.pan(window, center[0] - middle[0], center[1] - middle[1]);
        } else {
            let factor = (area.width / sides[0]).min(area.height / sides[1]) * FILLED;
            let [x, y] = middle;
            let [w, h] = [center[0] / factor, center[1] / factor];
            self.zoom_rect(window, [x - w, y - h, x + w, y + h]);
        }
    }

    /// The bold frame of `window`: the open row, its level and the place in turn; `None` unless
    /// Messages is its open drawer and the place is in sight on the page shown.
    pub(crate) fn bold(&self, window: WindowId) -> Option<(&Open, Level, PageRect)> {
        if !self.messages_open(window) {
            return None;
        }
        let view = self.views.get(&window)?;
        let open = view.omitted.opened(view)?;
        let level = match open.row {
            Opened::Omission(_) => Level::Error,
            Opened::Defect(_) | Opened::Note(_) => Level::Warning,
            Opened::Remark(at) => self.remarks(window).get(at)?.level,
        };
        let place = *(self.places(window, open.page, open.row)?.list).get(open.at)?;
        let bounds = [place.left, place.bottom, place.right, place.top];
        (place.page == view.page && Sight::of(view).meets(Some(bounds)))
            .then_some((open, level, place))
    }

    /// Whether Messages is the open drawer of `window`.
    pub(crate) fn messages_open(&self, window: WindowId) -> bool {
        let arrangement = self.arrangement(window);
        arrangement.and_then(|arrangement| arrangement.drawer.as_deref()) == Some(MESSAGES)
    }

    /// Whether the bold frame of the open row `open` is lit now; `window` has looked at it.
    pub(crate) fn lit(&self, window: WindowId, open: &Open) -> bool {
        let now = Instant::now();
        self.looked().insert(window, now);
        !open.blinks || step(now.saturating_duration_since(open.clicked)).0
    }

    fn looked(&self) -> std::sync::MutexGuard<'_, HashMap<WindowId, Instant>> {
        self.looked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// When a bold frame lights or darkens next: the earliest, over the windows, of the first change
    /// after the window's overlay was last asked for, one already past too. So a change that falls
    /// between a round's drawing and its ask for the next wake is not lost, and the frame ends lit.
    pub(crate) fn blink_wake(&self) -> Option<Instant> {
        let of = |window: &WindowId| {
            let (open, ..) = self.bold(*window).filter(|(open, ..)| open.blinks)?;
            let looked = self.looked().get(window).copied();
            let since = looked.map_or(Duration::ZERO, |at| {
                at.saturating_duration_since(open.clicked)
            });
            Some(open.clicked + step(since).1?)
        };
        let shown = (self.windows.iter()).filter(|window| self.is_shown(**window));
        shown.filter_map(of).min()
    }

    /// Whether a frame may blink by the system's word on motion; `None` where the session was told
    /// nothing.
    pub(super) fn blinks(&self) -> Option<bool> {
        self.reduced_motion.as_ref().map(|reduced| !reduced())
    }

    /// The place an extension's command or a row of Messages showed last in `window`. A click,
    /// another page, another tool and another document take it away.
    fn brought(&self, window: WindowId) -> Option<(&View, &Brought)> {
        let view = self.views.get(&window)?;
        Some((view, view.brought.as_ref()?))
    }

    /// The command that showed the place `window` was brought to last, while that place is what a
    /// double click is about.
    pub fn brought_by(&self, window: WindowId) -> Option<&Invocation> {
        Some(&self.brought(window)?.1.by)
    }

    /// Takes the frame round the place shown last away, and with it what a double click is about: a
    /// click anywhere.
    pub fn forget_brought(&mut self, window: WindowId) {
        if let Some(view) = self.views.get_mut(&window) {
            view.brought = None;
        }
    }

    /// The second press of a double click on a row that runs `by`: where the first one's command
    /// showed a place, brings the part of it the page shows to the middle, half the area large, or as
    /// large as it is where that is more ([`Session::bring`]), a step of the history of its own; whether
    /// it did. Else the press is one more click on the row. The rows of the page's lists stay as after
    /// the first press ([`Kept`]), where the place is that of the open one.
    pub fn bring_nearer(&mut self, window: WindowId, by: &Invocation) -> bool {
        let brought = self.brought(window).filter(|(_, of)| of.by == *by);
        let Some(place) = brought.map(|(_, brought)| brought.place) else {
            return false;
        };
        let kept = (self.keeps(window, place)).then(|| self.rows_listed(window));
        self.with_view(window, |view| view.history.settle());
        let way_back = self.take_zoomed_in(window);
        self.zoom_in_on(window, place);
        self.put_zoomed_in(window, way_back);
        self.keep_rows(window, kept);
        true
    }

    /// `view.zoom.place`, the zoom button under an open row, which waits for no answer of the row's
    /// extension: goes to the page of `place` and brings the place nearer as a double click on the row
    /// does; near already, gives the zoom before back and has the place in sight as a click on the row
    /// does. One step of the history; the rows of the page's lists stay, as after that double click, where
    /// the place is that of the open one. Nothing for a page the document has not.
    pub(crate) fn zoom_place(&mut self, window: WindowId, place: PageRect) {
        if self.refused_waiting(window) {
            return;
        }
        let view = (self.views.get_mut(&window))
            .filter(|view| view.document.is_some() && (1..=view.pages).contains(&place.page));
        let Some(view) = view else {
            return;
        };
        view.history.settle();
        let kept = (self.keeps(window, place)).then(|| self.rows_listed(window));
        let from = self.spot(window);
        let way_back = self.take_zoomed_in(window);
        self.in_one_step(window, |session| {
            session.go_to_page(window, |_, _| place.page);
            if let Some(way_back) = way_back {
                session.set_zoom(window, way_back.before, None);
                session.bring_place(window, place);
            } else {
                session.zoom_in_on(window, place);
            }
        });
        self.keep_rows(window, kept);
        self.moved_from(window, from);
    }

    /// Brings the part of `place` the page shows to the middle, half the area large
    /// ([`Session::bring`]). Where that makes the scale larger, the way back begins; where it cannot,
    /// the place only moves, and the zoom keeps its mode.
    fn zoom_in_on(&mut self, window: WindowId, place: PageRect) {
        let Some(view) = self.views.get(&window) else {
            return;
        };
        let (before, scale, part) = (view.zoom, view.scale(), part_shown(view, place));
        self.bring(window, part);
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        if view.scale() > scale {
            let left = view.zoom;
            view.zoomed_in = Some(ZoomedIn { before, left });
        } else {
            view.zoom = before;
        }
    }

    /// Whether a list of places brought `window` nearer, and its zoom button gives the zoom before
    /// back.
    pub(crate) fn zoomed_in(&self, window: WindowId) -> bool {
        (self.views.get(&window)).is_some_and(|view| view.zoomed_in.is_some())
    }

    /// Takes the way back out for a move of a list's, which does not end it
    /// ([`Session::put_zoomed_in`]).
    pub(super) fn take_zoomed_in(&mut self, window: WindowId) -> Option<ZoomedIn> {
        self.views.get_mut(&window)?.zoomed_in.take()
    }

    /// Puts the way back in after a move of a list's, with the zoom it left: the first zoom before
    /// stays, though the move began another.
    pub(super) fn put_zoomed_in(&mut self, window: WindowId, way_back: Option<ZoomedIn>) {
        if let Some((view, way_back)) = self.views.get_mut(&window).zip(way_back) {
            let left = view.zoom;
            view.zoomed_in = Some(ZoomedIn { left, ..way_back });
        }
    }

    /// Ends the way back where the zoom of `window` is no longer the one the lists left.
    pub(super) fn end_zoomed_in(&mut self, window: WindowId) {
        if let Some(view) = self.views.get_mut(&window)
            && (view.zoomed_in).is_some_and(|way_back| way_back.left != view.zoom)
        {
            view.zoomed_in = None;
        }
    }

    /// Whether `place` is that of the open row of Messages in `window`, and its click kept the rows
    /// of the page's lists.
    fn keeps(&self, window: WindowId, place: PageRect) -> bool {
        let of_open = |view: &View| {
            let open = (view.omitted.opened(view)).filter(|open| open.kept.is_some())?;
            let places = self.places(window, open.page, open.row)?;
            Some(places.list.get(open.at) == Some(&place))
        };
        self.views.get(&window).and_then(of_open) == Some(true)
    }

    /// Keeps `rows`, listed before a move of the open row's place, where the move left `window`.
    fn keep_rows(&mut self, window: WindowId, rows: Option<RowsListed>) {
        if let (Some(rows), Some(view)) = (rows, self.views.get_mut(&window)) {
            let kept = Kept::at(view, rows);
            if let Some(open) = &mut view.omitted.open {
                open.kept = Some(kept);
            }
        }
    }

    /// The frame round the place an extension's command showed last, in the look of a warning's bold
    /// one of Messages, which is told from a page, light or dark, and from the frames of the
    /// extensions, and like it in every copy in sight ([`omitted::frames`]); pushed last, over
    /// theirs, and not there in a dark step nor past the end ([`passing`]).
    pub fn brought_overlay(&self, window: WindowId, overlay: &mut Overlay) {
        let Some((view, brought)) = self.brought(window) else {
            return;
        };
        let Some(blinks) = brought.blinks else {
            return;
        };
        let now = Instant::now();
        *brought.looked() = Some(now);
        if passing(now.saturating_duration_since(brought.at), blinks).0 {
            let copies =
                omitted::frames(view, &Sight::of(view), brought.place, true, Level::Warning);
            copies.into_iter().for_each(|mark| overlay.push(mark));
        }
    }

    /// When a frame round a place shown changes next, by the rule of [`Session::blink_wake`]; none
    /// once a look has seen it gone.
    pub(crate) fn brought_wake(&self) -> Option<Instant> {
        let of = |window: &WindowId| {
            let (_, brought) = self.brought(*window)?;
            let since = brought.looked().map_or(Duration::ZERO, |at| {
                at.saturating_duration_since(brought.at)
            });
            Some(brought.at + passing(since, brought.blinks?).1?)
        };
        let shown = (self.windows.iter()).filter(|window| self.is_shown(**window));
        shown.filter_map(of).min()
    }

    /// `remarks.show`: the object `which` of the remark `at`, from 1 in the order of Messages
    /// ([`Session::show_row`]). With no `at`, closes the open row; with no document, nothing; one the
    /// list lacks, a note or a remark without places is `remarks.place`; one that asks opens the
    /// question about the file instead.
    pub(crate) fn show_remark(
        &mut self,
        window: WindowId,
        at: Option<usize>,
        which: Which,
    ) -> Result<(), Error> {
        let Some(at) = at else {
            self.with_view(window, |view| view.omitted.open = None);
            return Ok(());
        };
        if !self.has_document(window) {
            return Ok(());
        }
        let index = at.checked_sub(1);
        if index
            .and_then(|index| self.remarks(window).get(index))
            .is_some_and(|remark| remark.asks)
        {
            self.ask_file(window);
            return Ok(());
        }
        let by = remark_run(at);
        let row = index.map(Opened::Remark);
        let (row, places) = (row.and_then(|row| Some((row, self.places(window, 0, row)?))))
            .filter(|(_, places)| !places.list.is_empty())
            .ok_or_else(|| Error::new("remarks.place").arg("at", at))?;
        self.show_row(window, 0, row, &places, which, by)
    }
}

/// What the row of the remark `at`, from 1, runs.
pub(crate) fn remark_run(at: usize) -> Invocation {
    Invocation {
        id: REMARKS_SHOW.as_str().to_string(),
        settings: json!({ "remark": at }),
    }
}

/// The settings of `remarks.show`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemarksShowSettings {
    /// The message about the file, from 1 in the order Messages shows; left out, the open row is
    /// closed.
    #[serde(default)]
    pub remark: Option<usize>,
    /// The object, from 1 in the message's order; left out, the open row's current one, or of a row
    /// not open the first in the window, else the first of all.
    #[serde(default)]
    pub place: Option<usize>,
    /// Of the open row, the object to go on to from the current one, round; of no effect on a row not
    /// open or with `place`.
    #[serde(default)]
    pub go: Option<PlaceGo>,
}
