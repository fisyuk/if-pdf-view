//! The proxies of a guest's panels, its marks shown whatever the tool and its answers to View's
//! color picker.
//!

use std::sync::Arc;

use ifpdf_view_extension as wire;

use super::{Hosted, InPanel, Look, icon, keep};
use crate::extension::{
    Content, Holding, Overlay, Panel, PanelContext, PanelPlace, PanelSpec, PanelView,
};
use crate::session::panel_window::WindowContent;
use crate::session::quality::{ColorPick, MarkColor, MarkPick};
use crate::session::{Session, WindowId};
use crate::{Error, Invocation, Text, TextKey};

/// A guest's panel.
pub(super) struct GuestPanel {
    pub(super) hosted: Arc<Hosted>,
    pub(super) spec: PanelSpec,
}

impl GuestPanel {
    /// The proxy of a declared panel, its title checked by the registrar.
    pub(super) fn new(hosted: Arc<Hosted>, decl: &wire::PanelDecl) -> GuestPanel {
        let spec = PanelSpec {
            id: keep(decl.id.clone()),
            place: match &decl.place {
                wire::PanelPlace::Side => PanelPlace::Side,
                wire::PanelPlace::Drawer(i) => PanelPlace::Drawer(icon(i.clone())),
            },
            contexts: (decl.contexts.iter())
                .map(|context| match context {
                    wire::PanelContext::Tool(tool) => PanelContext::Tool(keep(tool.clone())),
                    wire::PanelContext::Asked => PanelContext::Asked,
                })
                .collect(),
            full_mode: decl.full_mode,
            debug_only: false,
            window: decl.window.as_ref().map(|own| keep(own.command.clone())),
        };
        GuestPanel { hosted, spec }
    }
}

impl Panel for GuestPanel {
    fn spec(&self) -> PanelSpec {
        self.spec.clone()
    }

    /// Its content by [`wire::Request::Panel`].
    fn content(&self, cx: &PanelView<'_>) -> Content {
        self.hosted.panel(cx.session(), cx.window(), self.spec.id)
    }
}

impl Hosted {
    /// Whether the guest offers its `panel` in `window` now ([`wire::Request::Offered`]): not
    /// where it is stopped or fails, or its extension is off: the guest is not asked then.
    fn offers(&self, session: &Session, window: WindowId, panel: &str) -> bool {
        if self.stopped().is_some() || !session.extension_on(self.id) {
            return false;
        }
        let mut reach = Look {
            id: self.id,
            session,
        };
        let request = wire::Request::Offered {
            window: window.0,
            panel: panel.to_string(),
        };
        match self.call(&mut reach, request) {
            Ok(wire::Response::Offered(offered)) => offered,
            Ok(_) => {
                self.stop("an answer out of place to `offered`".to_string());
                false
            }
            Err(error) => {
                tracing::warn!(panel, %error, "extension's panel offers nothing");
                false
            }
        }
    }

    /// What the guest shows in `window` at `panel`; an empty list
    /// where the guest has none or fails, or its extension is off: the guest is not asked then.
    fn panel(&self, session: &Session, window: WindowId, panel: &str) -> Content {
        let empty = || Content::List(Vec::new());
        if self.stopped().is_some() || !session.extension_on(self.id) {
            return empty();
        }
        let mut reach = Look {
            id: self.id,
            session,
        };
        let request = wire::Request::Panel {
            window: window.0,
            panel: panel.to_string(),
        };
        let navigator = || crate::navigator::overview(session, window);
        let place = InPanel {
            id: panel,
            navigator: &navigator,
            pictures: std::cell::RefCell::default(),
        };
        let content = match self.call(&mut reach, request) {
            Ok(wire::Response::Content(content)) => content.map(|c| self.fill(c, Some(&place))),
            Ok(_) => Some(Err("an answer out of place to `panel`".to_string())),
            Err(error) => {
                tracing::warn!(panel, %error, "extension's panel failed");
                None
            }
        };
        match content {
            Some(Ok(content)) => content,
            Some(Err(reason)) => {
                self.stop(reason);
                empty()
            }
            None => empty(),
        }
    }
}

impl Hosted {
    /// What the guest shows in the own window of its `panel` ([`wire::Request::Window`]); nothing where
    /// it is stopped or fails, or its extension is off. A part out of place stops it, and so does an
    /// outside guest's answer, which has no way to open a window.
    pub(crate) fn own_window(
        &self,
        session: &Session,
        window: WindowId,
        panel: &str,
    ) -> WindowContent {
        if self.stopped().is_some() || !session.extension_on(self.id) {
            return WindowContent::default();
        }
        let mut reach = Look {
            id: self.id,
            session,
        };
        let request = wire::Request::Window {
            window: window.0,
            panel: panel.to_string(),
        };
        let navigator = || crate::navigator::overview(session, window);
        let place = InPanel {
            id: panel,
            navigator: &navigator,
            pictures: std::cell::RefCell::default(),
        };
        let part = |content: Option<wire::Content>| {
            (content.map(|content| self.fill(content, Some(&place)))).transpose()
        };
        let parts = |shown: wire::WindowContent| {
            let picture = match part(shown.picture)? {
                Some(Content::Picture(picture)) => Some(picture),
                Some(_) => return Err("a window's picture that is none".to_string()),
                None => None,
            };
            Ok(WindowContent {
                title: self.text(shown.title)?,
                picture,
                above: part(shown.above)?,
                beside: part(shown.beside)?,
                status: shown.status.map(|text| self.text(text)).transpose()?,
            })
        };
        let content = match self.call(&mut reach, request) {
            Ok(wire::Response::Window(shown)) if self.origin.native() => parts(*shown),
            Ok(_) => Err("an answer out of place to `window`".to_string()),
            Err(error) => {
                tracing::warn!(panel, %error, "extension's window failed");
                return WindowContent::default();
            }
        };
        content.unwrap_or_else(|reason| {
            self.stop(reason);
            WindowContent::default()
        })
    }

    /// What the guest shows at its tab `tab` of the Settings window
    /// ([`wire::Request::SettingsTab`]), where no picture of the core's stands. A failure of its own
    /// shows its words and leaves it running; stopped, by this very answer too, it shows why, and
    /// one stopped before is not asked.
    pub(crate) fn settings_tab(&self, session: &Session, tab: &str) -> Content {
        if let Some(why) = session.stopped(self.id) {
            return Content::Warning(why);
        }
        let mut reach = Look {
            id: self.id,
            session,
        };
        let request = wire::Request::SettingsTab {
            tab: tab.to_string(),
        };
        let content = match self.call(&mut reach, request) {
            Ok(wire::Response::Content(Some(content))) => self.content(content),
            Ok(wire::Response::Content(None)) => Ok(Content::List(Vec::new())),
            Ok(_) => Err("an answer out of place to `settings_tab`".to_string()),
            Err(error) => {
                tracing::warn!(tab, %error, "extension's settings failed");
                Ok(Content::Warning(Text::Message {
                    key: TextKey::error(error.code),
                    args: error.args,
                }))
            }
        };
        let content = content.unwrap_or_else(|reason| {
            self.stop(reason);
            Content::List(Vec::new())
        });
        (session.stopped(self.id)).map_or(content, Content::Warning)
    }
}

/// What a guest's command answers the picker of its mark: [`wire::Request::Pick`], answered by
/// [`wire::Reply::Pick`], or by nothing where the command takes no color.
pub(super) fn pick(hosted: &Arc<Hosted>, command: &'static str) -> ColorPick {
    let hosted = Arc::clone(hosted);
    Arc::new(move |session: &Session, run: &Invocation| {
        if hosted.stopped().is_some() || !session.extension_on(hosted.id) {
            return None;
        }
        let mut reach = Look {
            id: hosted.id,
            session,
        };
        let request = wire::Request::Pick {
            command: command.to_string(),
            settings: run.settings.clone(),
        };
        let reply = match hosted.call(&mut reach, request) {
            Ok(wire::Response::Reply(wire::Reply::Pick { title, color, run })) => {
                let picked = (hosted.text(title)).and_then(|title| {
                    Ok((title, hosted.invocation(run).map_err(|e| e.to_string())?))
                });
                picked
                    .map(|(title, run)| Some(MarkPick::channels(title, MarkColor::new(color), run)))
            }
            Ok(wire::Response::Reply(wire::Reply::Ignored) | wire::Response::Done) => Ok(None),
            Ok(_) => Err("an answer out of place to `pick`".to_string()),
            Err(error) => {
                tracing::warn!(command, %error, "extension's pick failed");
                Ok(None)
            }
        };
        reply.unwrap_or_else(|reason| {
            hosted.stop(reason);
            None
        })
    })
}

impl Session {
    /// What holds in a window for its panels' contexts: its tool, and the way to ask the guest of a
    /// panel offered by its answer. [`Hosted::call`] holds that guest's lock, so what this gives is
    /// never asked inside a guest's call, a query of a guest's or its [`super::Act`] included.
    pub fn holding(&self, window: WindowId) -> Holding<'_> {
        Holding {
            tool: self.tool(window).unwrap_or_default(),
            asks: Some((self, window)),
        }
    }

    /// Whether the guest that registered `panel` offers it in `window` now ([`Hosted::offers`]).
    pub(crate) fn guest_offers(&self, window: WindowId, panel: &str) -> bool {
        (self.panel_source(panel))
            .and_then(|id| self.guest(id))
            .is_some_and(|hosted| hosted.offers(self, window, panel))
    }

    /// The marks the on guests show whatever the tool in hand ([`wire::Request::Marks`]), laid
    /// with the window's overlay each time it is laid. A failure is the guest's alone.
    pub fn guest_marks(&self, window: WindowId, out: &mut Overlay) {
        for hosted in &self.listing.guests {
            if !hosted.marks || hosted.stopped().is_some() || !self.extension_on(hosted.id) {
                continue;
            }
            let mut reach = Look {
                id: hosted.id,
                session: self,
            };
            let marks = match hosted.call(&mut reach, wire::Request::Marks { window: window.0 }) {
                Ok(wire::Response::Marks(marks)) => (marks.into_iter())
                    .map(|mark| hosted.mark(mark))
                    .collect::<Result<Vec<_>, _>>(),
                Ok(_) => Err("an answer out of place to `marks`".to_string()),
                Err(error) => {
                    tracing::warn!(extension = hosted.id, %error, "extension's marks failed");
                    Ok(Vec::new())
                }
            };
            match marks {
                Ok(marks) => marks.into_iter().for_each(|mark| out.push(mark)),
                Err(reason) => hosted.stop(reason),
            }
        }
    }
}

/// A guest panel's title other than the message View reads for it is refused (`point.name`).
pub(super) fn check_title(source: &str, decl: &wire::PanelDecl) -> Result<(), Error> {
    if decl.title == TextKey::panel_title(&decl.id).id {
        return Ok(());
    }
    Err(Error::new("point.name")
        .arg("point", "panel")
        .arg("name", decl.title.as_str())
        .arg("source", source))
}
