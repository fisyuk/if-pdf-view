//! A guest's switch beside any quality control tool: View's Quality
//! Control section asks it for its palette entry and rows, the status line for its part; every
//! value it gives is checked as a check's are, and an answer out of place stops it.

use std::sync::Arc;

use ifpdf_view_extension as wire;

use super::{Hosted, Look};
use crate::extension::{CheckGroup, Content, PaletteGroup, PaletteItem, PanelView, Switch, Text};
use crate::registry::Icon;
use crate::session::{Session, WindowId};
use crate::texts::TextKey;

pub(super) struct GuestSwitch {
    pub(super) hosted: Arc<Hosted>,
    pub(super) id: &'static str,
    pub(super) group: CheckGroup,
    pub(super) icon: Icon,
}

impl GuestSwitch {
    /// One call of a request, the session read only; `None` on a failure or while stopped.
    fn ask(&self, session: &Session, request: wire::Request) -> Option<wire::Response> {
        if self.hosted.stopped().is_some() {
            return None;
        }
        let mut reach = Look {
            id: self.hosted.id,
            session,
        };
        match self.hosted.call(&mut reach, request) {
            Ok(response) => Some(response),
            Err(error) => {
                tracing::warn!(switch = self.id, %error, "extension's switch failed");
                None
            }
        }
    }

    /// A converted answer, or none and the guest stopped.
    fn kept<T>(&self, answer: Result<Option<T>, String>) -> Option<T> {
        answer.unwrap_or_else(|reason| {
            self.hosted.stop(reason);
            None
        })
    }

    /// The guest's entry and rows as View draws them.
    fn part_of(&self, part: wire::SwitchPart) -> Result<(PaletteGroup, Vec<Content>), String> {
        let item = PaletteItem {
            icon: self.icon,
            label: self.hosted.text(part.label)?,
            on: part.on,
            run: (self.hosted.invocation(part.run)).map_err(|error| error.to_string())?,
            note: part.note.map(|note| self.hosted.text(note)).transpose()?,
            enabled: true,
        };
        let label = match self.group {
            CheckGroup::Find => "check-group-find",
            CheckGroup::Simulate => "check-group-simulate",
        };
        let group = PaletteGroup {
            label: Text::Key(TextKey::message(label)),
            items: vec![item],
            joined: true,
        };
        Ok((
            group,
            self.hosted.contents(part.rows, super::Stands::default())?,
        ))
    }
}

impl Switch for GuestSwitch {
    fn id(&self) -> &'static str {
        self.id
    }

    fn part(&self, cx: &PanelView<'_>) -> Option<(PaletteGroup, Vec<Content>)> {
        let request = wire::Request::Switch {
            window: cx.window().0,
            switch: self.id.to_string(),
        };
        let part = match self.ask(cx.session(), request)? {
            wire::Response::Switch(part) => part.map(|part| self.part_of(part)).transpose(),
            _ => Err("an answer out of place to `switch`".to_string()),
        };
        self.kept(part)
    }

    fn status(&self, session: &Session, window: WindowId) -> Option<Text> {
        let request = wire::Request::SwitchStatus {
            window: window.0,
            switch: self.id.to_string(),
        };
        let status = match self.ask(session, request)? {
            wire::Response::Note(note) => note.map(|text| self.hosted.text(text)).transpose(),
            _ => Err("an answer out of place to `switch_status`".to_string()),
        };
        self.kept(status)
    }
}
