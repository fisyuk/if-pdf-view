//! A panel's own window: whether it is open, which the session
//! knows from the request on, and what it shows, the panel's guest's answer.

use super::{Session, WindowId, WindowRequest};
use crate::guest::{Browses, browsable};
use crate::tabs::RowId;
use crate::{Content, PanelCanvas, PanelPicture, Text};

/// What a panel's own window shows; a part left out leaves its place to the others.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowContent {
    pub title: Text,
    /// Takes what the others leave.
    pub picture: Option<PanelPicture>,
    /// In the picture's place, where it is a canvas: at most one of the two.
    pub canvas: Option<PanelCanvas>,
    /// A row across the top.
    pub above: Option<Content>,
    /// A column at the right.
    pub beside: Option<Content>,
    /// The line at the bottom.
    pub status: Option<Text>,
}

impl Default for WindowContent {
    fn default() -> WindowContent {
        WindowContent {
            title: Text::Plain(String::new()),
            picture: None,
            canvas: None,
            above: None,
            beside: None,
            status: None,
        }
    }
}

/// The own windows that are open, in the order they opened, each of a window of the system: it shows
/// the panel of the tab shown there.
pub(super) type Open = Vec<(RowId, &'static str)>;

impl Session {
    /// The panel in the middle of this program's windows, where they are made of parts
    /// ([`crate::Registrar::middle`]). For as long as a window lives it is there as in a window of its
    /// own, and nothing closes it: [`Session::panels`] does not have it.
    pub fn middle(&self) -> Option<&'static str> {
        self.middle
    }

    /// The registrar's way, before the panels.
    pub(crate) fn set_middle(&mut self, panel: Option<&'static str>) {
        self.middle = panel;
    }

    /// Whether `panel` shows in its own window, not in the document window's side panel or drawer; the
    /// one in the middle does for as long as `window` lives.
    pub fn panel_window(&self, window: WindowId, panel: &str) -> bool {
        let row = self.row(window);
        if self.middle == Some(panel) {
            return row.is_some();
        }
        (self.panel_windows.iter()).any(|(of, open)| Some(*of) == row && *open == panel)
    }

    /// What the own window of `panel` shows now, its guest asked; nothing where that is stopped or
    /// fails, or its extension is off. In the middle, which stays, one that is stopped, by this very
    /// answer too, says why.
    pub fn window_content(&self, window: WindowId, panel: &str) -> WindowContent {
        let source = self.panel_source(panel);
        let content = (source.and_then(|id| self.guest(id)))
            .map(|hosted| hosted.own_window(self, window, panel))
            .unwrap_or_default();
        let why = (source.filter(|_| self.middle == Some(panel))).and_then(|id| self.stopped(id));
        match why {
            Some(why) => WindowContent {
                beside: Some(Content::Warning(why)),
                ..WindowContent::default()
            },
            None => content,
        }
    }

    /// The person closed the own window of `panel`: it shows in its place again.
    pub fn panel_window_closed(&mut self, window: WindowId, panel: &'static str) {
        self.set_panel_window(window, panel, false);
    }

    /// The extension of `panel` answers: it is on and not stopped. Not one that is off yet has its own
    /// window still open, about to close.
    pub fn panel_runs(&self, panel: &str) -> bool {
        (self.panel_source(panel))
            .is_some_and(|id| self.extension_on(id) && self.stopped(id).is_none())
    }

    /// Notes what a request asks of a panel's own window, where it is made, so all that reads the
    /// session sees one state. Whether the Window is to have it: not for a panel that has no window
    /// of its own, nor to open one whose extension is off, cannot be used or is stopped, or over a
    /// document window that is gone; nor an address View does not browse. Any other request goes on.
    pub(super) fn window_asked(&mut self, request: &WindowRequest) -> bool {
        if let WindowRequest::Browse { address, .. } = request {
            let browses = browsable(address, Browses::Program);
            if !browses {
                let bytes = address.len();
                tracing::warn!(bytes, "an address View does not browse is dropped");
            }
            return browses;
        }
        let WindowRequest::PanelWindow { window, panel, on } = request else {
            return true;
        };
        let has = (self.panels.iter()).any(|spec| spec.id == *panel && spec.window.is_some());
        let source = self.panel_source(panel).filter(|_| has);
        let opens = self.panel_runs(panel) && self.views.contains_key(window);
        if source.is_none() || (*on && !opens) {
            return false;
        }
        self.set_panel_window(*window, panel, *on);
        true
    }

    /// Closes the own windows of the panels of the extension `id`, which ends in `window`: what the
    /// Window is asked.
    pub(super) fn end_panel_windows(&mut self, window: WindowId, id: &str) -> Vec<WindowRequest> {
        let row = self.row(window);
        let ends = |(of, panel): &(RowId, &'static str)| {
            (Some(*of) == row && self.panel_source(panel) == Some(id)).then_some(*panel)
        };
        let panels: Vec<_> = self.panel_windows.iter().filter_map(ends).collect();
        let close = |panel| {
            self.set_panel_window(window, panel, false);
            let on = false;
            WindowRequest::PanelWindow { window, panel, on }
        };
        panels.into_iter().map(close).collect()
    }

    /// The windows, each with the panel in its middle where that is one of the extension `id`.
    pub(super) fn middles_of(&self, id: &str) -> impl Iterator<Item = (WindowId, &'static str)> {
        let middle = (self.middle).filter(|panel| self.panel_source(panel) == Some(id));
        let windows = middle.map(|panel| self.windows.iter().map(move |window| (*window, panel)));
        windows.into_iter().flatten()
    }

    fn set_panel_window(&mut self, window: WindowId, panel: &'static str, on: bool) {
        let Some(row) = self
            .row(window)
            .filter(|_| on != self.panel_window(window, panel))
        else {
            return;
        };
        if on {
            self.panel_windows.push((row, panel));
        } else {
            (self.panel_windows).retain(|open| *open != (row, panel));
        }
        // Another own window gives its sizes anew.
        self.own_sizes_gone(window, panel);
        self.changed = true;
    }
}

#[cfg(test)]
#[path = "middle_tests.rs"]
mod middle_tests;
