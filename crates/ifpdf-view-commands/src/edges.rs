//! What the window of a program made of parts has beside its middle ([`Registrar::middle`]): the command
//! its files go to, its Undo and Redo, the panel at the end of its status line.
//!

use std::path::Path;

use super::{Session, WindowId};
use crate::{Content, Error, Registrar};

/// What a program names of its window beside the middle, each something registered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Edges {
    /// The files brought to it.
    pub files: Option<Files>,
    /// The commands of Undo and Redo.
    pub undo: Option<[String; 2]>,
    /// The panel at the right end of the status line.
    pub state: Option<String>,
}

/// The command that files of these extensions go to, all that come together at once: as an array under
/// the key `path`, as the system's dialog for several files gives them. A row of File › Open Recent gives
/// it its one file the same way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Files {
    pub command: String,
    /// Without the dot, in any case of letters.
    pub extensions: Vec<String>,
}

impl Files {
    /// Whether a file of this name goes to the command.
    pub fn takes(&self, path: &Path) -> bool {
        let extension = path.extension().and_then(|extension| extension.to_str());
        let is = |own: &String| extension.is_some_and(|of| of.to_lowercase() == own.to_lowercase());
        self.extensions.iter().any(is)
    }
}

impl Registrar {
    /// What the window has beside its middle. Whether it can be so is told by
    /// [`Registrar::give_points`], once every extension has registered.
    pub fn edges(&mut self, edges: Edges) {
        self.edges = edges;
    }

    /// The commands of Undo and Redo, if the program names them.
    pub(crate) fn undoes(&self) -> Option<&[String; 2]> {
        self.edges.undo.as_ref()
    }

    /// The panel of the status line, if all that is named can stand so. Refused are what nobody
    /// registered (`command.unknown`, `panel.unknown`), a command of files without `path`, one of
    /// Undo and Redo with keys or a place in a menu of its own, which would be a second Undo, and a
    /// panel that stands elsewhere too (`extension.failed`).
    pub(crate) fn edges_that_stand(&self) -> Result<Option<&'static str>, Error> {
        let Edges { files, undo, state } = &self.edges;
        let registry = self.registry();
        let of = |command: &str| registry.source(command).unwrap_or_default();
        let failed = |of: &str, reason: String| {
            Err(Error::new("extension.failed")
                .arg("id", of)
                .arg("reason", reason))
        };
        let unknown = |command: &str| Error::new("command.unknown").arg("id", command);
        if let Some(Files { command, .. }) = files {
            match registry.takes_path(command) {
                None => return Err(unknown(command)),
                Some(false) => {
                    let reason =
                        format!("`Window::files` names `{command}`, which takes no `path`");
                    return failed(of(command), reason);
                }
                Some(true) => {}
            }
        }
        if let Some([undo, redo]) = undo {
            if undo == redo {
                return failed(of(undo), format!("Undo and Redo are both `{undo}`"));
            }
            for command in [undo, redo] {
                let spec = registry.specs().find(|spec| spec.id.as_str() == command);
                let spec = spec.ok_or_else(|| unknown(command))?;
                if spec.menu.is_some() || spec.chord.is_some() || !spec.also.is_empty() {
                    let reason = format!(
                        "`Window::undo` names `{command}`, which has keys or a place in a menu of its \
                         own: the Edit menu gives it both"
                    );
                    return failed(of(command), reason);
                }
            }
        }
        let Some(panel) = state else {
            return Ok(None);
        };
        let Some((source, spec)) = self.panel_of(panel) else {
            return Err(Error::new("panel.unknown").arg("id", panel));
        };
        let reason = if self.is_middle(panel) {
            "stands in the middle already"
        } else if spec.window.is_some() {
            "has a window of its own"
        } else {
            return Ok(Some(spec.id));
        };
        let reason = format!("the panel `{panel}` of `Window::state` {reason}");
        failed(source, reason)
    }
}

impl Session {
    /// What this program's window has beside its middle.
    pub fn edges(&self) -> &Edges {
        &self.edges
    }

    /// The registrar's way, before the panels: `state` is the panel of the status line.
    pub(crate) fn set_edges(&mut self, edges: Edges, state: Option<&'static str>) {
        self.edges = edges;
        self.state_panel = state;
    }

    /// What stands at the right end of the status line of `window`, its guest asked; nothing where that
    /// is stopped or fails, or its extension is off.
    pub fn state_content(&self, window: WindowId) -> Vec<Content> {
        let Some(panel) = self.state_panel else {
            return Vec::new();
        };
        let source = self.panel_source(panel);
        let hosted = source.and_then(|id| self.guest(id));
        hosted.map_or_else(Vec::new, |hosted| hosted.state(self, window, panel))
    }
}
