//! Tabs in the session: the documents that share one window of the
//! system, which of them is shown, and what a turn to another one stops and begins. What stands on
//! the page and what was set for it is the document's; the panels round it and the tool in hand are
//! the row's.

use std::time::Instant;

use super::modes::marking_check;
use super::schedule::raise_picture;
use super::{Frame, Hand, Kind, Session, WindowId, stop_ground};
use crate::Error;
use crate::Mode;
use crate::arrangement::Arrangement;
use crate::builtin::{
    MERGE_WINDOWS, TAB_BLINK, TAB_CLOSE_OTHERS, TAB_MOVE, TAB_NEXT, TAB_PREVIOUS, TAB_SWAP,
};
use crate::tabs::RowId;
use crate::view::{DrawState, View};
use ifpdf_view_extension as wire;

/// The name of a turn in the log: a click, a key, the menu and the list are all one.
const TURN: &str = "window.tab.show";

impl Session {
    /// The row `window`'s document stands in: its window of the system.
    pub fn row(&self, window: WindowId) -> Option<RowId> {
        self.tabs.of(window)
    }

    /// The rows, each a window of the system, in the order they came.
    pub fn rows(&self) -> Vec<RowId> {
        self.tabs.ids().collect()
    }

    /// The documents of a row, in its order.
    pub fn row_tabs(&self, row: RowId) -> &[WindowId] {
        self.tabs.tabs(row)
    }

    /// The document a row shows.
    pub fn row_shown(&self, row: RowId) -> Option<WindowId> {
        self.tabs.shown(row)
    }

    /// The documents of the window `window` stands in, itself among them.
    pub fn tabs(&self, window: WindowId) -> &[WindowId] {
        self.row(window).map_or(&[], |row| self.tabs.tabs(row))
    }

    /// The document shown in the window `window` stands in.
    pub fn shown_tab(&self, window: WindowId) -> Option<WindowId> {
        self.tabs.shown(self.row(window)?)
    }

    /// The document the row of `window` shows once those that go are closed; `None`: its whole
    /// window closes.
    pub fn shown_after(
        &self,
        window: WindowId,
        goes: impl Fn(WindowId) -> bool,
    ) -> Option<WindowId> {
        self.tabs.shown_after(window, goes)
    }

    /// The document drawn in the window `window` stands in though another is shown there.
    pub(crate) fn drawn_tab(&self, window: WindowId) -> Option<WindowId> {
        self.tabs.drawn(self.row(window)?)
    }

    /// Whom what a window of the system tells of `window` is for: itself, and shown, the document
    /// drawn behind it too.
    pub(super) fn told_of(&self, window: WindowId) -> impl Iterator<Item = WindowId> + use<> {
        let behind = (self.drawn_tab(window)).filter(|_| self.is_shown(window));
        std::iter::once(window).chain(behind)
    }

    /// Whether `window` is the document its window of the system shows.
    pub(crate) fn is_shown(&self, window: WindowId) -> bool {
        self.tabs.is_shown(window)
    }

    /// Whether another document of its window is shown over this one, which is not drawn.
    pub fn hidden(&self, window: WindowId) -> bool {
        self.tabs.is_hidden(window)
    }

    /// The document after this one in its window, or before it, from the last to the first.
    pub fn next_tab(&self, window: WindowId, back: bool) -> Option<WindowId> {
        self.tabs.next(window, back)
    }

    /// Whether a command of tabs has something to do in `window`; `None`: `id` is none of them.
    pub(super) fn tab_available(&self, window: WindowId, id: &str) -> Option<bool> {
        let several = self.tabs(window).len() > 1;
        let windows = self.tabs.ids().nth(1).is_some();
        match id {
            _ if id == TAB_NEXT.as_str() || id == TAB_PREVIOUS.as_str() => Some(several),
            _ if id == TAB_SWAP.as_str() || id == TAB_BLINK.as_str() => {
                Some(self.other_of(window).is_some())
            }
            _ if id == TAB_CLOSE_OTHERS.as_str() => Some(several),
            _ if id == TAB_MOVE.as_str() => Some(several || windows),
            _ if id == MERGE_WINDOWS.as_str() => Some(windows),
            _ => None,
        }
    }

    /// The frame of the window a document stands in: its panels.
    pub(super) fn frame(&self, window: WindowId) -> Option<&Frame> {
        self.frames.get(&self.row(window)?)
    }

    pub(super) fn frame_mut(&mut self, window: WindowId) -> Option<&mut Frame> {
        self.frames.get_mut(&self.tabs.of(window)?)
    }

    /// The tool in hand and the check on, of `window`: one for all documents of its row, so a
    /// turn leaves them. The one place that says whose they are, with [`Session::hand_mut`].
    pub(super) fn hand(&self, window: WindowId) -> Option<&Hand> {
        self.frame(window).map(|frame| &frame.hand)
    }

    pub(super) fn hand_mut(&mut self, window: WindowId) -> Option<&mut Hand> {
        self.frame_mut(window).map(|frame| &mut frame.hand)
    }

    /// Puts a check on in `window` or takes it off, for its whole row where that changes what the
    /// tab shown has: a mode picked where the check is off already leaves the row's.
    pub(super) fn set_check(&mut self, window: WindowId, check: Option<&'static str>) {
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        let was = std::mem::replace(&mut view.check, check);
        if was != check
            && self.tabs.is_shown(window)
            && let Some(hand) = self.hand_mut(window)
        {
            hand.check = check;
            // At a beat nobody comes to take it: a mark on one file alone would read as a difference.
            if let Some(behind) = self.drawn_tab(window) {
                self.check_of_hand(behind);
            }
        }
    }

    /// The row's check in the view of the tab shown: a check that marks the page and a mode exclude
    /// each other, and the mode is the tab's own.
    pub(super) fn check_of_hand(&mut self, window: WindowId) {
        let check = self.hand(window).and_then(|hand| hand.check);
        self.with_view(window, |view| {
            view.check = check.filter(|id| view.mode == Mode::Preview || !marking_check(id));
        });
    }

    /// A new document right of `beside` in its window, hidden: it begins as another file opened in
    /// that window would. A window of its own where there is no `beside`.
    pub fn open_tab(&mut self, beside: WindowId) -> WindowId {
        let Some(view) = (self.views.get(&beside)).map(|view| self.begun_as(view)) else {
            return self.open_window();
        };
        self.telling_tabs(|session| session.put_new_tab(beside, view))
    }

    fn put_new_tab(&mut self, beside: WindowId, view: View) -> WindowId {
        self.forget_closed();
        let id = self.next_window();
        self.tabs.beside(id, beside);
        self.windows.push(id);
        // It counts as in front before the one shown, not after it.
        let shown = self.shown_tab(id);
        let at = self.front.iter().position(|front| Some(*front) == shown);
        self.front.insert(at.unwrap_or(0), id);
        let hidden = true;
        self.views.insert(id, View { hidden, ..view });
        if let Some(color) = self.colors.get(&beside).cloned() {
            self.colors.insert(id, color);
        }
        self.see(id, false);
        self.timing_window(id, true);
        id
    }

    /// Shows another document of its window, the only way there is. A turn is no pick: no section
    /// opens, no reading starts, a held frame stays with its document. `false`: it is shown.
    ///
    /// The log has it as an action of the tab turned to. The picture that tab had is on the screen
    /// before anything is asked for it: no poll runs before [`Session::refreshed`].
    pub fn turn(&mut self, window: WindowId) -> bool {
        if self.row(window).is_none() || self.is_shown(window) {
            return false;
        }
        self.stop_blinking(window);
        let begun = self.action_begin(Some(window), TURN, &serde_json::Value::Null);
        self.telling_tabs(|session| {
            session.tabs.show(window);
            session.settle_tabs();
        });
        self.action_ran(begun, Ok(()));
        let view = self.views.get(&window);
        self.turned |= view.is_some_and(|view| view.shown.is_some());
        true
    }

    /// Whether what `window` shows stands on the screen as it is going to be: the sharp picture of
    /// its page in what it is drawn with now, or nothing more to come (no document, a page that
    /// cannot be drawn, a drawing stopped). A snapshot of a tab just turned to waits for it.
    pub fn picture_stands(&self, window: WindowId) -> bool {
        let Some(view) = self.views.get(&window) else {
            return false;
        };
        if view.document.is_none() {
            return !view.opening();
        }
        if matches!(view.state, DrawState::Stopped | DrawState::Refused(_)) {
            return true;
        }
        // The window may have another size or scale than the kept picture was drawn for. Its sheet
        // is the present one where `kept_stands` finds the page, the ppi and the weight of lines the same.
        let kept = view.shown_key.as_ref().is_some_and(|key| {
            let ppi = view.ppi();
            let field = view.field(key.field.sheet, ppi);
            (view.reads(&field, ppi)).is_some_and(|visible| view.kept_stands(&field, visible))
        });
        view.shown.is_some() && (kept || view.finished())
    }

    /// What the tabs show is given to the screen: polls go on. Whether one waited for it.
    pub fn refreshed(&mut self) -> bool {
        std::mem::take(&mut self.turned)
    }

    /// Moves a document to the place `at` of the row `to` stands in, counted without it, else right
    /// of the tab shown there, and shows it; with no `to`, to a window of its own. `false`: it
    /// stands there.
    pub fn move_tab(&mut self, window: WindowId, to: Option<WindowId>, at: Option<usize>) -> bool {
        self.telling_tabs(|session| session.put_tab(window, to, at))
    }

    fn put_tab(&mut self, window: WindowId, to: Option<WindowId>, at: Option<usize>) -> bool {
        let Some(from) = self.row(window) else {
            return false;
        };
        self.stop_blinking_of(window);
        if let Some(to) = to {
            self.stop_blinking(to);
        }
        let stood = !self.hidden(window);
        let moved = match to {
            None => {
                let frame = self.frames.get(&from).cloned();
                let row = self.tabs.move_out(window);
                if let (Some(row), Some(frame)) = (row, frame) {
                    self.frames.insert(row, frame);
                }
                row.is_some()
            }
            Some(to) => {
                let row = self.row(to);
                row.is_some_and(|row| self.tabs.move_to(window, row, at))
            }
        };
        if moved {
            self.drop_empty_row(from);
            if to.is_some() {
                self.tabs.show(window);
            }
            self.settle_tabs();
            // Shown before and after, it is no tab that comes: the hand is another row's all the same.
            if stood && self.row(window) != Some(from) {
                self.take_row(window);
            }
        }
        moved
    }

    /// Brings the documents of all windows into the one of `window`, at the end of its row and in the
    /// order of theirs; the one shown there stays shown. `false`: there is one window.
    pub fn merge_windows(&mut self, window: WindowId) -> bool {
        let Some(to) = self.row(window) else {
            return false;
        };
        let others: Vec<RowId> = self.tabs.ids().filter(|row| *row != to).collect();
        self.telling_tabs(|session| {
            for row in &others {
                session.stop_blinking_in(*row);
                for tab in session.tabs.tabs(*row).to_vec() {
                    session.tabs.move_to(tab, to, Some(usize::MAX));
                }
                session.drop_empty_row(*row);
            }
            session.settle_tabs();
        });
        !others.is_empty()
    }

    /// The documents of the window `window` stands in as the interface tells them.
    pub(crate) fn wire_tabs(&self, window: WindowId) -> wire::Tabs {
        wire::Tabs {
            shown: self.shown_tab(window).map_or(0, |shown| shown.0),
            windows: self.tabs(window).iter().map(|tab| tab.0).collect(),
        }
    }

    /// Runs `f`, which may turn, move or close tabs, then tells the guests once of each row that is
    /// another now, by its tab shown. A row that went is told by the closing or the new row of its
    /// documents. Within another such run the outer one tells: several closed at once are one change.
    pub fn telling_tabs<T>(&mut self, f: impl FnOnce(&mut Session) -> T) -> T {
        if self.tabs_told_after {
            return f(self);
        }
        let now = |session: &Session| -> Vec<(RowId, wire::Tabs)> {
            (session.tabs.ids())
                .filter_map(|row| Some((row, session.wire_tabs(session.row_shown(row)?))))
                .collect()
        };
        let before = now(self);
        self.tabs_told_after = true;
        let done = f(self);
        self.tabs_told_after = false;
        for row in now(self) {
            if !before.contains(&row) {
                self.tell_guests(WindowId(row.1.shown), |window| wire::Request::Tabs {
                    window,
                });
            }
        }
        done
    }

    /// What was of a window of the system goes with its last document.
    pub(super) fn drop_empty_row(&mut self, row: RowId) {
        if self.tabs.tabs(row).is_empty() {
            self.frames.remove(&row);
            self.panel_windows.retain(|(of, _)| *of != row);
            self.reopening_mut().forget_place(row);
        }
    }

    /// Brings every view to what its row shows and draws now: a tab that is hidden since stops, then
    /// one that is drawn since takes what is the row's, and one shown its place in the order of the
    /// windows in front.
    pub(super) fn settle_tabs(&mut self) {
        let (mut left, mut come) = (Vec::new(), Vec::new());
        for window in &self.windows {
            let now = self.hidden(*window);
            match self.views.get(window).map(|view| view.hidden) {
                Some(false) if now => left.push(*window),
                Some(true) if !now => come.push(*window),
                _ => {}
            }
        }
        for window in &left {
            self.leave(*window);
        }
        for window in come {
            self.come(window);
        }
        // A tab that came hidden into a row counts as in front before the one shown there.
        for window in left {
            let shown = self.shown_tab(window);
            let place = |of: Option<WindowId>| self.front.iter().position(|w| Some(*w) == of);
            if let (Some(own), Some(at)) = (place(Some(window)), place(shown))
                && own > at
            {
                self.front.remove(own);
                self.front.insert(at, window);
            }
        }
    }

    /// The tab is drawn: the row's check, its file looked at, and shown, its place among the windows
    /// in front.
    fn come(&mut self, window: WindowId) {
        if self.is_shown(window) {
            // Of the row's documents the last in front was the one shown until now.
            let of_row = |front: &&WindowId| **front != window && self.tabs(window).contains(front);
            if let Some(last) = self.front.iter().rfind(of_row).copied() {
                self.front_after(window, last);
            }
        }
        self.with_view(window, |view| {
            view.hidden = false;
            // The wait of a tab opened hidden begins when somebody waits.
            if view.shown.is_none()
                && let Some(since) = &mut view.prepare.waits
            {
                *since = Instant::now();
            }
        });
        self.take_row(window);
    }

    /// What is the row's reaches the view of a tab it draws: the check, what the tool in hand asks
    /// of the picture, whether the window is seen.
    fn take_row(&mut self, window: WindowId) {
        self.check_of_hand(window);
        self.sync_over(window);
        let seen = self.frame(window).is_none_or(|frame| frame.seen);
        self.see(window, seen);
    }

    /// `window` counts as in front right after `of`, unless it does already.
    pub(super) fn front_after(&mut self, window: WindowId, of: WindowId) {
        let place = |front: &[WindowId], of| front.iter().position(|front| *front == of);
        if place(&self.front, window) < place(&self.front, of) {
            self.front.retain(|front| *front != window);
            let at = place(&self.front, of).map_or(self.front.len(), |at| at + 1);
            self.front.insert(at, window);
        }
    }

    /// The tab is hidden: what of its drawing runs is stopped and is asked again when it is shown.
    /// What a person started goes on: the opening, the making of its PDF, a reload. The picture shown
    /// stays, and so does the ground.
    fn leave(&mut self, window: WindowId) {
        if self.numbers_wait(window) {
            self.treat(window);
        }
        self.let_frame_go(window);
        self.stop_search(window);
        self.stop_check_in(window);
        self.stop_meter(window);
        self.stop_deeper(window);
        self.stop_comment_layers(window);
        self.stop_prepare(window);
        self.release_map(window);
        self.leave_geometry(window);
        self.leave_letters(window);
        self.forget_catch(window);
        self.leave_objects(window);
        self.with_view(window, |view| {
            view.hidden = true;
            let stands = view.stands || sharp(view);
            raise_picture(view);
            view.stands = stands;
            stop_ground(view);
            view.around.stop();
            view.in_flight = None;
            view.composing = None;
            if let Some(trial) = &mut view.trial {
                trial.applying = false;
            }
            if view.state == DrawState::Drawing {
                view.state = DrawState::Idle;
            }
            view.held = None;
            view.composites_kept.clear();
        });
        for kind in [
            Kind::Plates,
            Kind::Composite,
            Kind::Apply,
            Kind::Ground,
            Kind::Around,
            Kind::Codes,
        ] {
            self.stop_jobs(window, Some(kind));
        }
        self.see(window, false);
    }

    /// What a new window starts with, and what stands in the hand there.
    pub(super) fn new_frame(&self) -> Frame {
        Frame {
            hand: Hand {
                tool: crate::HAND.to_string(),
                kept: None,
                aside: false,
                check: None,
            },
            arrangement: self.start.clone(),
            seen: true,
            rows_near: Default::default(),
        }
    }

    /// Changes the arrangement of the window a document stands in, given the registered panels; a
    /// change becomes the one a new window starts with and is marked for the store. A refusal changes
    /// nothing.
    pub(crate) fn arrange(
        &mut self,
        window: WindowId,
        change: impl FnOnce(&mut Arrangement, &[crate::extension::PanelSpec]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let row = self.tabs.of(window);
        let Some(frame) = row.and_then(|row| self.frames.get_mut(&row)) else {
            return Ok(());
        };
        let mut next = frame.arrangement.clone();
        change(&mut next, &self.panels)?;
        if next != frame.arrangement {
            frame.arrangement = next.clone();
            self.start = next;
            self.changed = true;
        }
        Ok(())
    }
}

/// Whether the picture shown is of the full pass, of what the view asks for and in its inks now.
pub(super) fn sharp(view: &View) -> bool {
    !view.shown_quick
        && (view.shown_key.as_ref())
            .is_some_and(|key| key.what == Session::want(view) && key.inks == view.ink_generation)
}
