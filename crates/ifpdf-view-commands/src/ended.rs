//! An extension switched off ends its work: its jobs stop and nothing of
//! it is asked anew, and what a window shows by it that only its own commands, refused while it is
//! off, could end, goes. What it holds stays in memory, so that on again it shows as it was.

use std::time::Instant;

use super::held_frame::Finder;
use super::{Session, WindowId, WindowRequest};
use crate::Mode;
use crate::guest::Border;

impl Session {
    /// Ends the work of the extension `id`, still on when this is called: what the windows are
    /// asked for with it. Simulate Seamless Print goes off with the zoom and the place of before,
    /// a mode of the extension's gives way to Preview, a profile it gave to the file's own, and none
    /// of it stands for the files opened, what it left out of a page is drawn again, a finder's reading
    /// ends, its panels' own windows close, and its arrangement of the panels gives way to the usual one.
    pub(crate) fn extension_ended(&mut self, id: &str) -> Vec<WindowRequest> {
        let mut asked = Vec::new();
        self.stop_attended(|of, _| of == id);
        self.take_back_on_open(id);
        self.forget_words(id);
        let finders: Vec<_> = (self.finders.iter())
            .filter(|entry| entry.source == id)
            .map(|entry| entry.finder)
            .collect();
        for window in self.windows.clone() {
            self.take_back_profile(window, id);
            self.take_back_left_out(window, id, None);
            for finder in &finders {
                self.finder_ended(window, *finder);
            }
            asked.extend(self.end_panel_windows(window, id));
            if id == ifpdf_view_seamless::SEAMLESS {
                self.set_repeat(window, Some(false));
            }
            if self.mode_owner(window) == Some(id) {
                self.set_mode(window, Mode::Preview);
            }
        }
        asked
    }

    /// The extensions with an own part of a module, a mode of the window, a profile given for a
    /// document or for the files opened, objects left out of a page, or an attendant, and the
    /// attendants of the program, that are stopped and whose work has not ended; one id may come twice.
    pub(super) fn stopped_to_end(&self) -> impl Iterator<Item = Border> {
        (self.listing.guests.iter())
            .filter_map(|guest| {
                let gives = |id| self.gives_profile(id) || self.leaves_out(id);
                let given = || gives(guest.id()).then(|| guest.border());
                guest.ended_border().or_else(given)
            })
            .chain(self.attendance.of_extensions().cloned())
            .chain(self.attendance.of_program().cloned())
            .filter(|border| border.stop.is())
            .filter(|border| !self.attendance.ended.contains(border.id))
    }

    /// Ends the work of each of them, once, as its switch would:
    /// [`Session::extension_ended`], its tool in hand gives way to the Hand and its quality
    /// control tool goes off; the front window says why it is stopped, one of the program by a code of
    /// its own, for it has no title and no switch, and the timing log has a line at `at` with the
    /// call it was stopped in. Whether it ended any.
    pub(crate) fn end_stopped(&mut self, at: Instant) -> bool {
        let stopped: Vec<_> = self.stopped_to_end().collect();
        for border in &stopped {
            let id = border.id;
            if !self.attendance.ended.insert(id) {
                continue;
            }
            let asked = self.extension_ended(id);
            self.ask_window(asked);
            let ids = self.ids_of(id);
            self.give_way(|of| ids.contains(of));
            if let Some(front) = self.reported_window(None) {
                let mut error = border.stop.error(id);
                if self.attendance.of_program().any(|of| of.id == id) {
                    error.code = "attendant.stopped";
                }
                self.refuse(front, error);
            }
            if let Some(stopped) = border.stop.get() {
                self.timing_extension(at, id, stopped.call);
            }
        }
        !stopped.is_empty()
    }

    /// A finder's extension goes off: its piece, its run and its store go, and a frame it has not
    /// answered, for which the other finders' searches would wait; what it read stays, and nothing
    /// is searched again until asked.
    fn finder_ended(&mut self, window: WindowId, finder: Finder) {
        self.stop_finder(window, finder);
        if self.held_frame(window, finder).is_some() {
            self.clear_unanswered(window);
        }
        self.pass_ended(window, finder);
    }

    /// The kinds of the jobs that run and nobody has stopped.
    #[cfg(test)]
    pub(crate) fn flying(&self) -> std::collections::BTreeSet<String> {
        let goes = |job: &&super::Running| !job.handle.stopper().is_stopped();
        (self.running.iter().filter(goes))
            .map(|job| format!("{:?}", job.kind))
            .collect()
    }
}
