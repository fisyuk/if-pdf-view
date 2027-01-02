//! Tabs in the session: the documents that share one window of the
//! system, which of them is shown, and what a turn to another one stops and begins. What stands on
//! the page and what was set for it is the document's; the panels round it and the tool in hand are
//! the row's.

use std::collections::BTreeMap;
use std::time::Instant;

use super::modes::marking_check;
use super::schedule::raise_picture;
use super::{Frame, Hand, Kind, Session, WindowId, stop_ground};
use crate::Error;
use crate::Mode;
use crate::arrangement::{
    Arrangement, COLUMN_WIDE, COLUMN_WIDTH, DRAWER_WIDTH, NamedLayout, PanelLayout, clamp, flip,
};
use crate::builtin::{
    MERGE_WINDOWS, PANE_CLOSE, PANES, TAB_BLINK, TAB_CLOSE_OTHERS, TAB_DIFFERENCES, TAB_MOVE,
    TAB_NEW, TAB_NEXT, TAB_PREVIOUS, TAB_SWAP,
};
use crate::extension::{ArrangementEntry, PanelMeaning, PanelSpec};
use crate::tabs::RowId;
use crate::view::{DrawState, View};
use ifpdf_view_extension as wire;

/// The name of a turn in the log: a click, a key, the menu and the list are all one.
const TURN: &str = "window.tab.show";

/// An arrangement of the panels by name, as its extension declares it.
///
pub(super) struct Named {
    source: &'static str,
    pub(super) id: &'static str,
    /// The panels not shown until the person shows them.
    hidden: Vec<String>,
    /// How it begins: what is in effect while nobody has changed anything in it.
    begins: PanelLayout,
}

impl Named {
    /// Whether the panel `id` is shown, by the person's choice, else by the declaration.
    fn shows(&self, chosen: &BTreeMap<String, bool>, id: &str) -> bool {
        (chosen.get(id).copied()).unwrap_or_else(|| self.declares(id))
    }

    fn declares(&self, id: &str) -> bool {
        !self.hidden.iter().any(|hidden| hidden == id)
    }

    /// Notes what the person chose of the panel `id`; what is as declared is no choice.
    fn choose(&self, chosen: &mut BTreeMap<String, bool>, id: &str, shown: bool) {
        if shown == self.declares(id) {
            chosen.remove(id);
        } else {
            chosen.insert(id.to_string(), shown);
        }
    }

    /// `entry` brought to the panels of today and the declaration, which rules over all but what the
    /// person chose: a hidden panel open in it goes.
    fn brought(&self, mut entry: NamedLayout, panels: &[PanelSpec]) -> NamedLayout {
        entry.chosen.retain(|id, shown| *shown != self.declares(id));
        let mut layout = entry.layout.merge(panels);
        for section in &mut layout.sections {
            // A drawer with a full mode has an entry too, whose `open` says nothing.
            if !panels.iter().any(|p| p.id == section.id && p.is_drawer()) {
                section.open = self.shows(&entry.chosen, &section.id);
            }
        }
        (layout.drawer).take_if(|open| !self.shows(&entry.chosen, open));
        NamedLayout {
            layout,
            column_width: entry.column_width.map(|width| clamp(width, COLUMN_WIDTH)),
            ..entry
        }
    }

    /// Puts `entry` into `of`, or takes it out where it is again as declared.
    fn keep(&self, of: &mut Arrangement, entry: NamedLayout) {
        let own = entry.chosen.is_empty() && entry.column_width.is_none();
        if own && entry.layout == self.begins {
            of.arrangements.remove(self.id);
        } else {
            of.arrangements.insert(self.id.to_string(), entry);
        }
    }

    /// Brings the entry `of` has to the panels of today and the declaration.
    fn bring(&self, of: &mut Arrangement, panels: &[PanelSpec]) {
        if let Some(entry) = of.arrangements.remove(self.id) {
            self.keep(of, self.brought(entry, panels));
        }
    }
}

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
        let unopened = |tab| self.unopened(tab);
        self.tabs.shown_after(window, goes, unopened)
    }

    /// The document drawn in the window `window` stands in though another is shown there.
    pub(crate) fn drawn_tab(&self, window: WindowId) -> Option<WindowId> {
        self.tabs.drawn(self.row(window)?)
    }

    /// Whom what a window of the system tells of `window` is for, the display, the color and whether
    /// it is seen: every document in a pane there and the one drawn; `window` alone where it is in no
    /// pane.
    pub(super) fn told_of(&self, window: WindowId) -> Vec<WindowId> {
        match self.row(window).filter(|_| self.is_seen(window)) {
            Some(row) => {
                let panes = self.tabs.panes(row).iter().copied();
                panes.chain(self.tabs.drawn(row)).collect()
            }
            None => vec![window],
        }
    }

    /// Whom the area told of `window` is for: itself, and of the active one, the one drawn behind it
    /// too.
    pub(super) fn area_of_tab(&self, window: WindowId) -> Vec<WindowId> {
        let behind = (self.drawn_tab(window)).filter(|_| self.is_shown(window));
        std::iter::once(window).chain(behind).collect()
    }

    /// Whether a person sees `window`: it stands in a pane.
    pub fn is_seen(&self, window: WindowId) -> bool {
        self.tabs.is_seen(window)
    }

    /// Whether `window` is the active document of its window of the system.
    pub(crate) fn is_shown(&self, window: WindowId) -> bool {
        self.tabs.is_shown(window)
    }

    /// Whether this document of its window stands in no pane and is not drawn.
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
            _ if [TAB_SWAP, TAB_BLINK, TAB_DIFFERENCES]
                .map(|id| id.as_str())
                .contains(&id) =>
            {
                Some(self.other_of(window).is_some())
            }
            _ if id == TAB_CLOSE_OTHERS.as_str() => Some(several && !self.is_differences(window)),
            _ if id == PANES.as_str() => Some(several),
            _ if id == PANE_CLOSE.as_str() => Some(self.panes(window).len() > 1),
            _ if id == TAB_MOVE.as_str() => {
                Some((several || windows) && !self.is_differences(window))
            }
            _ if id == MERGE_WINDOWS.as_str() => Some(windows),
            _ if id == TAB_NEW.as_str() => {
                Some(self.tabs(window).iter().any(|tab| !self.is_empty(*tab)))
            }
            _ if Session::of_section(id) => Some(self.compares(window)),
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
            && !self.tabs.is_differences(window)
            && self.tabs.is_shown(window)
            && let Some(hand) = self.hand_mut(window)
        {
            hand.check = check;
            // Nobody comes to take it at a beat or beside: a mark on one file alone would read as a
            // difference.
            for tab in self.told_of(window) {
                if tab != window {
                    self.check_of_hand(tab);
                }
            }
        }
    }

    /// The row's check in the view of the tab shown: a check that marks the page and a mode exclude
    /// each other, and the mode is the tab's own.
    pub(super) fn check_of_hand(&mut self, window: WindowId) {
        let check = self.hand(window).and_then(|hand| hand.check);
        // The tab Differences keeps every check off, as a mode does.
        let check = check.filter(|_| !self.is_differences(window));
        self.with_view(window, |view| {
            view.check = check.filter(|id| view.mode == Mode::Preview || !marking_check(id));
        });
    }

    /// A new document right of `beside` in its window, hidden: it begins as another file opened in
    /// that window would. A window of its own where there is no `beside`.
    pub fn open_tab(&mut self, beside: WindowId) -> WindowId {
        let beside = self.compared_file(beside);
        let Some(view) = (self.views.get(&beside)).map(|view| self.begun_as(view)) else {
            return self.open_window();
        };
        self.telling_tabs(|session| session.put_new_tab(beside, view))
    }

    /// `window.tab.new`: shows the empty tab of the window of `window`, else a new one right of it.
    pub(crate) fn new_tab(&mut self, window: WindowId) {
        let tab = self.empty_tab(window);
        let tab = tab.unwrap_or_else(|| self.open_tab(window));
        self.turn(tab);
    }

    /// The empty tab of the window `window` stands in: the one shown before another.
    pub fn empty_tab(&self, window: WindowId) -> Option<WindowId> {
        let tabs = self.tabs(window).iter().copied();
        (self.shown_tab(window).into_iter().chain(tabs))
            .find(|tab| self.is_empty(*tab) && !self.is_differences(*tab))
    }

    /// Whether `window` shows no document and none is being opened in it.
    pub fn is_empty(&self, window: WindowId) -> bool {
        let shows = |view: &View| view.document().is_some() || view.opening();
        !self.views.get(&window).is_some_and(shows)
    }

    /// Whether the file `window` was to show did not open, and it shows none.
    pub(super) fn unopened(&self, window: WindowId) -> bool {
        self.is_empty(window) && self.views.get(&window).is_some_and(|view| view.unopened)
    }

    /// The pane that `window`, closing with its file not opened, took goes back to the document it
    /// was taken from, and with it what the window goes by of that document.
    pub(super) fn pane_goes_back(&mut self, window: WindowId) {
        let blink = self.row(window).and_then(|row| self.blinks.get_mut(&row));
        let kept = blink.map(|blink| &mut blink.panes);
        let Some(back) = self.tabs.untake(window, kept) else {
            return;
        };
        if let Some(frame) = self.frame_mut(window)
            && frame.panels_of == window
        {
            frame.panels_of = back;
        }
        if self.linked.owed.contains(&back) {
            self.mark_joins(back);
        }
    }

    fn put_new_tab(&mut self, beside: WindowId, view: View) -> WindowId {
        self.forget_closed();
        let id = self.next_window();
        self.tabs.beside(id, beside);
        self.add_tab(id, beside, view);
        id
    }

    /// The view of a tab that stands in its row already, hidden, with the color of `beside`.
    pub(super) fn add_tab(&mut self, id: WindowId, beside: WindowId, view: View) {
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
        self.timing_follows(id);
    }

    /// Shows another document of its window, the only way there is. A turn is no pick: no section
    /// opens, no reading starts, a held frame stays with its document. `false`: it is shown.
    ///
    /// The log has it as an action of the tab turned to. The picture that tab had is on the screen
    /// before anything is asked for it: no poll runs before [`Session::refreshed`].
    ///
    /// A tab in a pane becomes the active one there and nothing moves; another takes the pane of the
    /// active one, and beside others joins them (P.2, P.4).
    pub fn turn(&mut self, window: WindowId) -> bool {
        self.turn_as(window, true)
    }

    /// [`Session::turn`] of X and of the end of its hold: a glance, which links nothing (P.4).
    pub fn glance(&mut self, window: WindowId) -> bool {
        self.turn_as(window, false)
    }

    fn turn_as(&mut self, window: WindowId, joins: bool) -> bool {
        if self.row(window).is_none() || self.is_shown(window) {
            return false;
        }
        self.stop_blinking(window);
        let (comes, was) = (!self.is_seen(window), self.shown_tab(window));
        let begun = self.action_begin(Some(window), TURN, &serde_json::Value::Null);
        self.telling_tabs(|session| {
            session.tabs.show(window);
            session.settle_tabs();
            session.linked.owed.retain(|owed| *owed != window);
            // One that stood in a pane does not come, and is in front all the same.
            if let Some(was) = was {
                session.front_after(window, was);
            }
            if comes && joins {
                if let Some(row) = session.row(window) {
                    session.panels_follow(row, true);
                }
                session.mark_joins(window);
            }
            session.panes_changed();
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
        if self.is_differences(window) {
            return false;
        }
        self.stop_blinking_of(window);
        if let Some(to) = to {
            self.stop_blinking(to);
        }
        if to.is_none_or(|to| self.row(to) != Some(from)) && self.tabs(window).len() > 1 {
            self.end_differences_of(window);
        }
        let (stood, seen) = (!self.hidden(window), self.is_seen(window));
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
            let row = self.row(window);
            if !(seen && row == Some(from)) {
                if let Some(row) = row {
                    self.panels_follow(row, true);
                }
                self.mark_joins(window);
            }
            if row != Some(from) {
                self.panels_follow(from, seen);
            }
            self.panes_changed();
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
                session.end_differences_in(*row);
                for tab in session.tabs.tabs(*row).to_vec() {
                    session.tabs.move_to(tab, to, Some(usize::MAX));
                }
                session.drop_empty_row(*row);
            }
            session.settle_tabs();
            session.panes_changed();
        });
        !others.is_empty()
    }

    /// The documents of the window `window` stands in as the interface tells them: files alone, and
    /// for the tab Differences shown the file it stands for.
    pub(crate) fn wire_tabs(&self, window: WindowId) -> wire::Tabs {
        wire::Tabs {
            shown: (self.shown_tab(window))
                .map_or(0, |shown| self.tabs.file_of(shown).unwrap_or(shown).0),
            windows: (self.tabs(window).iter())
                .filter(|tab| !self.is_differences(**tab))
                .map(|tab| tab.0)
                .collect(),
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
        self.stop_differences();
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
    pub(super) fn new_frame(&self, window: WindowId) -> Frame {
        Frame {
            hand: Hand {
                tool: crate::HAND.to_string(),
                kept: None,
                aside: false,
                check: None,
            },
            arrangement: self.start.clone(),
            panels_of: window,
            stands: None,
            bare: None,
            seen: true,
            rows_near: Default::default(),
        }
    }

    /// Takes the arrangements by name the extensions declare; [`Session::set_points`] makes how each
    /// begins. With none the command of their drawers could never run, so it is left out.
    pub(crate) fn set_arrangements(&mut self, arrangements: &[ArrangementEntry]) {
        let named = |entry: &ArrangementEntry| Named {
            source: entry.source,
            id: entry.id,
            hidden: entry.hidden.clone(),
            begins: PanelLayout::defaults(&[]),
        };
        self.named = arrangements.iter().map(named).collect();
        let shown = crate::DRAWER_SHOWN.as_str();
        match arrangements.is_empty() {
            true => self.without.insert(shown),
            false => self.without.remove(shown),
        };
    }

    /// The panels are others: how each arrangement by name begins is made anew, and what a person
    /// changed in them is brought to today's in every window and in what a new one starts with.
    pub(super) fn bring_arrangements(&mut self) {
        let first = self.first_layout();
        for named in &mut self.named {
            for id in &named.hidden {
                if !self.panels.iter().any(|panel| panel.id == id) {
                    tracing::info!(
                        extension = named.source,
                        arrangement = named.id,
                        panel = %id,
                        "an arrangement hides a panel nobody has: passed by"
                    );
                }
            }
            let begins = NamedLayout {
                layout: first.clone(),
                column_width: None,
                chosen: BTreeMap::new(),
            };
            named.begins = named.brought(begins, &self.panels).layout;
            named.bring(&mut self.start, &self.panels);
            for frame in self.frames.values_mut() {
                named.bring(&mut frame.arrangement, &self.panels);
            }
        }
    }

    /// The same for what the store gave a new window to start with.
    pub(super) fn bring_start(&mut self) {
        for named in &self.named {
            named.bring(&mut self.start, &self.panels);
        }
    }

    /// The tab whose arrangement the panels of `window` are in: in a pane or drawn behind one the tab
    /// its window goes by, hidden the tab itself.
    fn panels_of(&self, window: WindowId) -> WindowId {
        match self.frame(window) {
            Some(frame) if !self.hidden(window) => frame.panels_of,
            _ => window,
        }
    }

    /// The arrangement by name in effect for `window`, none for the usual one. Asked at each reading,
    /// so a fault of its extension leaves no window without View's panels.
    pub(super) fn named(&self, window: WindowId) -> Option<&Named> {
        self.named_of(self.panels_of(window))
    }

    /// The arrangement by name of the tab `tab` itself, whichever tab the panels of its window go by.
    fn named_of(&self, tab: WindowId) -> Option<&Named> {
        let word = *self.words.get(&tab)?;
        let named = self.named.iter().find(|named| named.id == word)?;
        (self.extension_on(named.source) && !self.extension_stopped(named.source)).then_some(named)
    }

    /// The layout of the panels in effect for `window`: of the arrangement its extension last said for
    /// the tab the panels go by, else the usual one. It has what is stored: which drawer stands is
    /// [`Session::open_drawer`], how wide it is [`Session::drawer_width`].
    pub fn layout(&self, window: WindowId) -> Option<&PanelLayout> {
        let form = &self.frame(window)?.arrangement;
        Some(match self.named(window) {
            Some(named) => {
                (form.arrangements.get(named.id)).map_or(&named.begins, |entry| &entry.layout)
            }
            None => &form.layout,
        })
    }

    /// Whether the drawer `id` has its icon while it is closed in the arrangement in effect for
    /// `window`: by the person's choice, else by the declaration; always in the usual one.
    pub fn drawer_shown(&self, window: WindowId, id: &str) -> bool {
        let Some(named) = self.named(window) else {
            return true;
        };
        let entry = (self.arrangement(window)).and_then(|form| form.arrangements.get(named.id));
        entry.map_or_else(
            || named.declares(id),
            |entry| named.shows(&entry.chosen, id),
        )
    }

    /// The drawers that belong to `named`: of an extension switched on, and not hidden by the
    /// declaration. Neither the person's choice nor what is offered is asked, so that nothing of it
    /// changes from file to file.
    fn belonging<'s>(&'s self, named: &'s Named) -> impl Iterator<Item = &'s PanelSpec> {
        (self.panels.iter())
            .filter(|spec| spec.is_drawer() && named.declares(spec.id))
            .filter(|spec| self.panel_off(spec.id).is_none())
    }

    fn has_column(&self, named: &Named) -> bool {
        self.belonging(named).any(|spec| spec.work)
    }

    /// The arrangement in effect for `window` where it has the column, with a tab in it.
    fn with_column(&self, window: WindowId) -> Option<&Named> {
        (self.named(window)).filter(|named| self.has_column(named) && !self.bare(window))
    }

    /// Whether the arrangement in effect for `window` has a column with no tab to show, as the last
    /// round settled it: the window has the usual rail and drawers then, and what is stored of the
    /// column waits.
    pub(super) fn bare(&self, window: WindowId) -> bool {
        let of = self.named(window).map(|named| named.id);
        let frame = self.frame(window).filter(|_| !self.hidden(window));
        of.is_some() && frame.is_some_and(|frame| frame.bare == of)
    }

    /// The layout the drawers of `window` go by: that in effect, or the usual one where the column has
    /// no tab.
    fn drawers_layout(&self, window: WindowId) -> Option<&PanelLayout> {
        match self.bare(window) {
            true => self.arrangement(window).map(|form| &form.layout),
            false => self.layout(window),
        }
    }

    /// Whether the drawers of `window` stand as the column with tabs, one always open: in an
    /// arrangement by name that a panel to work in belongs to, while it has a tab to show.
    /// Public for the window that draws them alone: an extension does not go by where its
    /// panels stand.
    pub fn column(&self, window: WindowId) -> bool {
        self.with_column(window).is_some()
    }

    /// [`Session::column`] of the arrangement `id` itself, in effect or not.
    pub(super) fn column_of(&self, id: &str) -> bool {
        (self.named.iter()).any(|named| named.id == id && self.has_column(named))
    }

    /// The drawer that stands open in `window`. Without the column it is the stored one; with it, the
    /// one the last round settled, for guests are asked for it and may not be asked here: of a hidden
    /// tab, and until that round, the stored one.
    pub fn open_drawer(&self, window: WindowId) -> Option<&str> {
        let stored = self.drawers_layout(window)?.drawer.as_deref();
        let Some(named) = self.with_column(window).filter(|_| !self.hidden(window)) else {
            return stored;
        };
        match self.frame(window)?.stands {
            Some((of, stands)) if of == named.id => stands,
            _ => stored,
        }
    }

    /// Settles which drawer stands in each window with the column, once a round. Where it is another
    /// than before, the attendants are owed one more call: they go by [`Session::in_sight`], and were
    /// called already. Whether one is. And whether the column has a tab at all: while a file opens, what
    /// was before stays, for its panels are not asked of it yet.
    pub(super) fn settle_drawers(&mut self) -> bool {
        let mut other = false;
        for row in self.rows() {
            let Some(window) = self.row_shown(row) else {
                continue;
            };
            let named = self.named(window);
            let Some(named) = named.filter(|named| self.has_column(named)) else {
                continue;
            };
            let offered = |spec: &PanelSpec| self.drawer_offered(window, spec, false);
            let stored = self.layout(window).and_then(|now| now.drawer.as_deref());
            let tabs = self.drawers_placed_by(window, false);
            let id = named.id;
            let stands = standing(named, stored, &tabs, offered);
            let mut bare = stands.is_none().then_some(id);
            let asked = self.tabs_asked(window);
            let opens = |tab: &WindowId| self.views.get(tab).is_some_and(View::opening);
            let opening = asked.iter().any(opens);
            let Some(frame) = self.frames.get_mut(&row) else {
                continue;
            };
            if opening && frame.stands.is_some_and(|(of, _)| of == id) {
                bare = frame.bare;
            }
            let now = (Some((id, stands)), bare);
            if (frame.stands, frame.bare) != now {
                (frame.stands, frame.bare) = now;
                other = true;
            }
        }
        if other {
            self.owe_attendants();
        }
        other
    }

    /// Which of `drawers`, those [`Session::drawers_offered`] gave, stands open in `window`.
    pub fn stands_among(&self, window: WindowId, drawers: &[&PanelSpec]) -> Option<&'static str> {
        let stored = self.drawers_layout(window)?.drawer.as_deref();
        let offered = |spec: &PanelSpec| drawers.iter().any(|drawer| drawer.id == spec.id);
        let placed = self.drawers_placed(window);
        match self.with_column(window) {
            Some(named) => standing(named, stored, &placed, offered),
            None => (placed.iter())
                .find(|spec| Some(spec.id) == stored && offered(spec))
                .map(|spec| spec.id),
        }
    }

    /// The width of the open drawer of `window`. The column's is its own, a person's or that of its
    /// panels: the stored one of a drawer at the left is in every entry, so it says nothing of the
    /// person's wish.
    pub fn drawer_width(&self, window: WindowId) -> f64 {
        let Some(named) = self.with_column(window) else {
            let layout = self.drawers_layout(window);
            return layout.map_or(DRAWER_WIDTH[0], |layout| layout.drawer_width);
        };
        let form = self.arrangement(window);
        let entry = form.and_then(|form| form.arrangements.get(named.id));
        entry
            .and_then(|entry| entry.column_width)
            .unwrap_or_else(|| {
                let wide = self.belonging(named).any(|spec| spec.wide);
                if wide { COLUMN_WIDE } else { COLUMN_WIDTH[0] }
            })
    }

    /// Gives the column of `window` the width `width`, held to its bounds.
    pub(crate) fn widen_column(&mut self, window: WindowId, width: f64) {
        let width = clamp(width, COLUMN_WIDTH);
        if self.drawer_width(window) != width {
            self.change_named(window, |_, entry| entry.column_width = Some(width));
        }
    }

    /// Whether an arrangement by name is in effect for `window`.
    pub(crate) fn in_named(&self, window: WindowId) -> bool {
        self.named(window).is_some()
    }

    /// Keeps the icon of the drawer `id` in the arrangement by name in effect for `window`, or takes
    /// it away, the other of the two with no `shown`; a drawer taken away closes. Nothing in the usual
    /// one.
    pub(crate) fn show_drawer(&mut self, window: WindowId, id: &str, shown: Option<bool>) {
        let was = self.drawer_shown(window, id);
        let shown = shown.unwrap_or(!was);
        let open = (self.layout(window)).is_some_and(|layout| layout.drawer.as_deref() == Some(id));
        if shown == was && (shown || !open) {
            return;
        }
        self.change_named(window, |named, entry| {
            named.choose(&mut entry.chosen, id, shown);
            (entry.layout.drawer).take_if(|open| !shown && open == id);
        });
    }

    /// The extension `source` says which of its arrangements `window` has ([`crate::Attending::arrange`]).
    /// Whether another one is in effect there.
    pub(super) fn arrange_as(
        &mut self,
        window: WindowId,
        source: &'static str,
        arrangement: Option<&str>,
    ) -> bool {
        if !self.extension_on(source) || self.is_differences(window) {
            return false;
        }
        let own = |named: &&Named| named.source == source;
        let word = match arrangement {
            Some(id) => {
                let named = self.named.iter().filter(own).find(|named| named.id == id);
                if named.is_none() {
                    tracing::warn!(
                        extension = source,
                        arrangement = id,
                        "no arrangement it declares"
                    );
                    return false;
                }
                named.map(|named| named.id)
            }
            None => None,
        };
        let (shown, now) = (
            self.shown_tab(window).unwrap_or(window),
            |session: &Session, tab| session.named(tab).map(|named| named.id),
        );
        let before = now(self, shown);
        match word {
            Some(id) => _ = self.words.insert(window, id),
            None => {
                let said = self.words.get(&window).copied();
                if (self.named.iter().filter(own)).any(|named| said == Some(named.id)) {
                    self.words.remove(&window);
                }
            }
        }
        if shown == window
            && let Some(frame) = self.frame_mut(window)
        {
            frame.panels_of = window;
        }
        let other = now(self, shown) != before;
        self.rearranged |= other;
        other
    }

    /// The words of the extension `source` go, in every tab: on again, it speaks anew.
    pub(super) fn forget_words(&mut self, source: &str) {
        let own = |id: &&'static str| {
            (self.named.iter()).any(|named| named.source == source && named.id == *id)
        };
        let before = self.words.len();
        self.words.retain(|_, id| !own(id));
        self.rearranged |= self.words.len() != before;
    }

    /// The panels of a window of the system go over to the tab shown there where the tab they go by is
    /// no more of it or, its panes being others now (`panes`), stands in none. Called by each path that
    /// changes the panes but X, blinking and the merge of windows, under which nothing moves.
    ///
    pub(super) fn panels_follow(&mut self, row: RowId, panes: bool) {
        let Some(shown) = self.tabs.shown(row) else {
            return;
        };
        if let Some(frame) = self.frames.get_mut(&row)
            && (self.tabs.of(frame.panels_of) != Some(row)
                || panes && self.tabs.is_hidden(frame.panels_of))
        {
            frame.panels_of = shown;
        }
    }

    /// Changes the layout of the panels in effect for `window`, given the registered panels; a change
    /// becomes what a new window starts with and is marked for the store: of an arrangement by name its
    /// entry alone, else all but those. Where its column has no tab, what is said of the drawers is of
    /// the usual layout. A refusal changes nothing.
    pub(crate) fn arrange(
        &mut self,
        window: WindowId,
        change: impl FnOnce(&mut PanelLayout, &[PanelSpec]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let Some(was) = self.layout(window).cloned() else {
            return Ok(());
        };
        let bare = self.bare(window);
        let mut next = was.clone();
        if let Some(usual) = self.drawers_layout(window).filter(|_| bare) {
            (next.drawer, next.drawer_width) = (usual.drawer.clone(), usual.drawer_width);
        }
        let stood = (next.drawer.clone(), next.drawer_width);
        change(&mut next, &self.panels)?;
        if bare {
            let own = (was.drawer.clone(), was.drawer_width);
            let now = (
                std::mem::replace(&mut next.drawer, own.0),
                std::mem::replace(&mut next.drawer_width, own.1),
            );
            if now != stood {
                self.set_usual_drawer(window, now);
            }
        }
        if next == was {
            return Ok(());
        }
        self.change_named(window, |named, entry| {
            for section in &next.sections {
                let open = was.section(&section.id).map(|section| section.open);
                if open != Some(section.open) {
                    named.choose(&mut entry.chosen, &section.id, section.open);
                }
            }
            entry.layout = next.clone();
        });
        if self.named(window).is_none() {
            if let Some(frame) = self.frame_mut(window) {
                frame.arrangement.layout = next;
            }
            self.hand_on(window);
        }
        Ok(())
    }

    /// The drawer open in the usual layout of `window` and its width, there and in what a new window
    /// starts with.
    fn set_usual_drawer(&mut self, window: WindowId, now: (Option<String>, f64)) {
        if let Some(frame) = self.frame_mut(window) {
            let usual = &mut frame.arrangement.layout;
            (usual.drawer, usual.drawer_width) = now.clone();
        }
        (self.start.layout.drawer, self.start.layout.drawer_width) = now;
        self.changed = true;
    }

    /// Changes the entry of the arrangement by name in effect for `window`, in its frame and in what a
    /// new window starts with; nothing with the usual one.
    fn change_named(&mut self, window: WindowId, change: impl FnOnce(&Named, &mut NamedLayout)) {
        let Some(id) = self.named(window).map(|named| named.id) else {
            return;
        };
        let Some(row) = self.row(window) else {
            return;
        };
        let (Some(named), Some(frame)) = (
            self.named.iter().find(|named| named.id == id),
            self.frames.get_mut(&row),
        ) else {
            return;
        };
        let form = &mut frame.arrangement;
        let mut entry = (form.arrangements.get(id).cloned()).unwrap_or_else(|| NamedLayout {
            layout: named.begins.clone(),
            column_width: None,
            chosen: BTreeMap::new(),
        });
        let was = entry.layout.drawer.clone();
        change(named, &mut entry);
        // A command is followed at once: the round settles it only after. Where the one cleared did
        // not stand, the one that does stays.
        let stood = frame.stands.filter(|(of, _)| *of == id);
        let stood = stood.and_then(|(_, stands)| stands);
        let drawer = &entry.layout.drawer;
        if *drawer != was && (drawer.is_some() || was.as_deref() == stood) {
            let stands = entry.layout.drawer.as_deref();
            let panel = self.panels.iter().find(|p| Some(p.id) == stands);
            frame.stands = Some((id, panel.map(|panel| panel.id)));
        }
        named.keep(form, entry.clone());
        named.keep(&mut self.start, entry);
        self.changed = true;
    }

    /// The form of the window a document stands in, but for the arrangements by name, is what a new
    /// window starts with, and is marked for the store.
    fn hand_on(&mut self, window: WindowId) {
        let Some(form) = self.arrangement(window).cloned() else {
            return;
        };
        let arrangements = std::mem::take(&mut self.start.arrangements);
        self.start = form;
        self.start.arrangements = arrangements;
        self.changed = true;
    }

    /// Shows the toolbar of the window a document stands in or puts it away, the other of the two
    /// with no `shown`.
    pub(crate) fn arrange_toolbar(&mut self, window: WindowId, shown: Option<bool>) {
        let named = self.named(window).is_some();
        let Some(frame) = self.frame_mut(window) else {
            return;
        };
        let was = frame.arrangement.toolbar;
        flip(&mut frame.arrangement.toolbar, shown);
        let now = frame.arrangement.toolbar;
        if now == was {
            return;
        }
        if named {
            self.start.toolbar = now;
            self.changed = true;
        } else {
            self.hand_on(window);
        }
    }

    /// The layout nobody changed yet. A window made of parts has its list open, the first
    /// [`PanelMeaning::Source`] registered: who sees a closed strip there does not know of a list.
    pub(super) fn first_layout(&self) -> PanelLayout {
        let mut layout = PanelLayout::defaults(&self.panels);
        if self.middle.is_some() {
            let source = |spec: &&PanelSpec| spec.meaning == Some(PanelMeaning::Source);
            layout.drawer = (self.panels.iter().find(source)).map(|spec| spec.id.to_string());
        }
        layout
    }

    /// Brings the layout in effect for `window` back: the usual one to the defaults, one by name to its
    /// declaration. The toolbar is shown; the other layouts and every setting of the application stay.
    /// Where its column has no tab, the drawers are the usual layout's, as in [`Session::arrange`]: the
    /// column keeps the drawer and the width it comes back with.
    pub(crate) fn reset_arrangement(&mut self, window: WindowId) {
        self.arrange_toolbar(window, Some(true));
        if self.named(window).is_some() {
            let bare = self.bare(window);
            if bare {
                let usual = PanelLayout::defaults(&self.panels);
                self.set_usual_drawer(window, (usual.drawer, usual.drawer_width));
            }
            self.change_named(window, |named, entry| {
                let drawer = entry.layout.drawer.take().filter(|_| bare);
                entry.layout = named.begins.clone();
                if bare {
                    entry.layout.drawer = drawer;
                } else {
                    entry.column_width = None;
                }
                entry.chosen.clear();
            });
            return;
        }
        let first = self.first_layout();
        _ = self.arrange(window, |layout, _| {
            *layout = first;
            Ok(())
        });
    }

    /// The drawer open in each layout of the form of `window`, by the arrangement's id, `None` the
    /// usual one's. One nobody declares stays as it is.
    pub(super) fn open_drawers(&self, window: WindowId) -> Vec<(Option<&'static str>, String)> {
        let Some(frame) = self.frame(window) else {
            return Vec::new();
        };
        let form = &frame.arrangement;
        let usual = form.layout.drawer.clone().map(|open| (None, open));
        let named = self.named.iter().filter_map(|named| {
            let entry = form.arrangements.get(named.id)?;
            Some((Some(named.id), entry.layout.drawer.clone()?))
        });
        usual.into_iter().chain(named).collect()
    }

    /// The tabs in which a drawer open in the layout `of` of `window` ([`Session::open_drawers`]) is
    /// asked whether its context holds: of the layout in effect those its panels are asked of
    /// ([`Session::tabs_asked`]), of another the tabs that have it, `window` where none has.
    pub(super) fn tabs_of_layout(
        &self,
        window: WindowId,
        of: Option<&'static str>,
    ) -> Vec<WindowId> {
        let id = |named: Option<&Named>| named.map(|named| named.id);
        if id(self.named(window)) == of {
            return self.tabs_asked(window);
        }
        let mut tabs = self.tabs(window).to_vec();
        tabs.retain(|tab| id(self.named_of(*tab)) == of);
        if of.is_none() && self.bare(window) {
            tabs.extend(self.tabs_asked(window));
        }
        if tabs.is_empty() {
            tabs.push(window);
        }
        tabs
    }

    /// Closes the drawer `open` of one layout of `window` ([`Session::open_drawers`]). Of the one in
    /// effect as [`Session::arrange`] does; of another the closing alone is handed on, where a new
    /// window would have the same drawer open there.
    pub(super) fn close_drawer(&mut self, window: WindowId, of: Option<&'static str>, open: &str) {
        if self.named(window).map(|named| named.id) == of {
            _ = self.arrange(window, |layout, _| {
                layout.drawer = None;
                Ok(())
            });
            return;
        }
        let Some(row) = self.row(window) else {
            return;
        };
        let forms = (self.frames.get_mut(&row)).map(|frame| &mut frame.arrangement);
        for form in forms.into_iter().chain([&mut self.start]) {
            match of {
                None => _ = (form.layout.drawer).take_if(|drawer| drawer == open),
                Some(id) => {
                    let named = self.named.iter().find(|named| named.id == id);
                    if let (Some(named), Some(mut entry)) = (named, form.arrangements.remove(id)) {
                        (entry.layout.drawer).take_if(|drawer| drawer == open);
                        named.keep(form, entry);
                    }
                }
            }
        }
        self.changed = true;
    }
}

/// Which of `tabs`, the drawers of an arrangement `named` with the column in their order, stands: the
/// stored one where it is `offered`, else the first offered that the declaration does not hide, so that
/// one the person brings back takes no other's place; only with none of these the first of all. Each is
/// asked once, and none after the one found.
fn standing(
    named: &Named,
    stored: Option<&str>,
    tabs: &[&PanelSpec],
    offered: impl Fn(&PanelSpec) -> bool,
) -> Option<&'static str> {
    let is_stored = |spec: &&&PanelSpec| Some(spec.id) == stored;
    let rest = || tabs.iter().filter(|spec| !is_stored(spec));
    (tabs.iter().filter(is_stored))
        .chain(rest().filter(|spec| named.declares(spec.id)))
        .chain(rest().filter(|spec| !named.declares(spec.id)))
        .find(|spec| offered(spec))
        .map(|spec| spec.id)
}

/// Whether the picture shown is of the full pass, of what the view asks for and in its inks now.
pub(super) fn sharp(view: &View) -> bool {
    !view.shown_quick
        && (view.shown_key.as_ref())
            .is_some_and(|key| key.what == Session::want(view) && key.inks == view.ink_generation)
}
