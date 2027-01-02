//! A person's own toolbar: what the toolbar's list shows, the person's where there is one,
//! the two lists of the tab Toolbar in Settings and the commands that change them. The rules are
//! [`ifpdf_program::own_toolbar`]'s.

use ifpdf_program::own_toolbar::{Changed, Hold, Known, OwnToolbar, Reading, Refused, Shown};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Entry, ToolbarList};
use crate::panels::{GRIP_ICON, LOCK_ICON};
use crate::registry::{Command, MenuId, MenuPlace, NoOutput, NoSettings, Spec};
use crate::session::{AppWindow, RunContext, Session, WindowId, WindowRequest};
use crate::texts::TextKey;
use crate::{CommandId, Error, Icon, Registrar, SettingsTab, Text};

/// `toolbar.place`: a row of the toolbar's list at a place of it, from either list, or a new divider or
/// space.
pub const TOOLBAR_PLACE: CommandId = CommandId::new("toolbar.place");
/// `toolbar.remove`: a row off the toolbar.
pub const TOOLBAR_REMOVE: CommandId = CommandId::new("toolbar.remove");
/// `toolbar.restore`: the person's list dropped.
pub const TOOLBAR_RESTORE: CommandId = CommandId::new("toolbar.restore");
/// `toolbar.customize`: the Settings window at its tab Toolbar.
pub const TOOLBAR_CUSTOMIZE: CommandId = CommandId::new("toolbar.customize");

/// What a list may name and no place on the usual toolbar declares, with the icon of its button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarIcon {
    Command(CommandId, Icon),
    Tool(&'static str, Icon),
    /// A quality control tool.
    Check(&'static str, Icon),
}

/// What a row of the tab Toolbar has before its name.
#[derive(Clone, Debug, PartialEq)]
pub enum ToolbarFace {
    Icon(Icon),
    /// Of a field: what it shows.
    Word(Text),
    Divider,
    Space,
}

/// A row of the tab Toolbar.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolbarRow {
    /// What the commands take it by.
    pub key: String,
    pub face: ToolbarFace,
    pub title: Text,
    pub hold: Hold,
    /// The grip it is dragged by, or the lock of a row the program fixed.
    pub mark: Icon,
    /// The one space before what the program holds at the right edge: it moves and is not taken off.
    pub stays: bool,
    /// Of a row on the toolbar, its place among the others once it is off, from 0; none: it is gone.
    pub back: Option<usize>,
}

/// The two lists of the tab Toolbar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolbarRows {
    /// On the toolbar, from left to right.
    pub shown: Vec<ToolbarRow>,
    pub off: Vec<ToolbarRow>,
    /// The person has changed the toolbar: it can be restored.
    pub own: bool,
}

impl Entry {
    /// The name `session` shows it by; none while it is not offered. Of a switch the first button that
    /// is offered, where two are: the toolbar shows none with one.
    fn shown(&self, session: &Session) -> Option<&'static str> {
        match self {
            Entry::Buttons(_) => self.offered(session).first().map(|(id, _)| id.as_str()),
            Entry::Command(id, _) => Some(id.as_str()).filter(|id| session.offers(id)),
            Entry::Tool(id, ..) | Entry::Check(id, ..) => Some(*id).filter(|id| session.offers(id)),
            Entry::Zoom => Some(ToolbarList::ZOOM),
            Entry::Page => Some(ToolbarList::PAGE),
            Entry::Units => Some(ToolbarList::UNITS),
        }
    }

    /// The buttons it shows now.
    fn offered(&self, session: &Session) -> Vec<(CommandId, Icon)> {
        let Entry::Buttons(buttons) = self else {
            return Vec::new();
        };
        let offered = buttons.iter().filter(|(id, _)| session.offers(id.as_str()));
        let offered: Vec<_> = offered.copied().collect();
        match offered.len() == 1 && buttons.len() > 1 {
            true => Vec::new(),
            false => offered,
        }
    }

    /// What its row in Settings has: the face and the name.
    fn row(&self, session: &Session) -> (ToolbarFace, Text) {
        let word = |id: &str| Text::Key(TextKey::message(id));
        match self {
            Entry::Buttons(_) => {
                let offered = self.offered(session);
                let icon = offered.first().map_or(Icon::NONE, |(_, icon)| *icon);
                let mut titles = Vec::new();
                for (id, _) in offered {
                    if !titles.is_empty() {
                        titles.push(Text::Plain(" / ".to_string()));
                    }
                    titles.push(Text::Key(TextKey::command_title(id)));
                }
                (ToolbarFace::Icon(icon), Text::Join(titles))
            }
            Entry::Command(id, icon) => {
                let title = Text::Key(TextKey::command_title(*id));
                (ToolbarFace::Icon(*icon), title)
            }
            Entry::Tool(id, icon, _) => {
                let title = Text::Key(TextKey::tool_title(id));
                (ToolbarFace::Icon(*icon), title)
            }
            Entry::Check(id, icon, _) => {
                let title = Text::Key(TextKey::check_menu(id));
                (ToolbarFace::Icon(*icon), title)
            }
            Entry::Zoom => {
                let face = ToolbarFace::Word(Text::Plain("%".to_string()));
                (face, word("toolbar-zoom-field"))
            }
            Entry::Page => {
                let face = ToolbarFace::Word(Text::Plain("1".to_string()));
                (face, word("toolbar-page-field"))
            }
            Entry::Units => (
                ToolbarFace::Word(word("gauge-unit-mm")),
                word("toolbar-units"),
            ),
        }
    }
}

impl Session {
    /// The name of the toolbar in effect for `window` and the program's list of it.
    fn toolbar_given(&self, window: Option<WindowId>) -> (&str, Option<&ToolbarList>) {
        let named = window.and_then(|window| self.named(window));
        self.toolbars.of(named.map(|named| named.id))
    }

    /// Reads the toolbar in effect for `window`: the person's list, the program's and what there is.
    fn read_toolbar<T>(&self, window: Option<WindowId>, read: impl Fn(Reading<'_>) -> T) -> T {
        let (name, program) = self.toolbar_given(window);
        let known = self.toolbars.table.iter().map(|entry| Known {
            names: entry.names().into_iter().map(str::to_string).collect(),
            shown: entry.shown(self).map(str::to_string),
        });
        let known: Vec<_> = known.collect();
        read(Reading {
            own: self.start.own_toolbars.get(name),
            program,
            usual: &self.toolbars.usual,
            known: &known,
        })
    }

    /// The toolbar of `window` as one list, the person's where there is one, else the program's, its two
    /// sides parted by a space; none: each button stands where its declaration puts it. Named is what is
    /// offered, each by the name its button has.
    pub fn toolbar_list(&self, window: WindowId) -> Option<Vec<String>> {
        let (name, program) = self.toolbar_given(Some(window));
        if program.is_none() && !self.start.own_toolbars.contains_key(name) {
            return None;
        }
        let Shown { rows, .. } = self.read_toolbar(Some(window), |toolbar| toolbar.shown());
        Some(rows.into_iter().map(|row| row.id).collect())
    }

    /// Whether the toolbar of a window can have anything in it.
    pub fn has_toolbar(&self) -> bool {
        let mut table = self.toolbars.table.iter();
        table.any(|entry| entry.shown(self).is_some())
    }

    /// What `id` of a list is, where it has no place on the usual toolbar.
    pub fn toolbar_icon(&self, id: &str) -> Option<ToolbarIcon> {
        let mut table = self.toolbars.table.iter();
        match *table.find(|entry| entry.names().contains(&id))? {
            Entry::Command(id, icon) => Some(ToolbarIcon::Command(id, icon)),
            Entry::Tool(id, icon, false) => Some(ToolbarIcon::Tool(id, icon)),
            Entry::Check(id, icon, _) => Some(ToolbarIcon::Check(id, icon)),
            _ => None,
        }
    }

    /// The two lists of the tab Toolbar, of the toolbar in effect for the window in front, where the rows
    /// of Settings run.
    pub fn toolbar_rows(&self) -> ToolbarRows {
        self.toolbar_rows_of(self.front.first().copied())
    }

    /// The row that the button `id` on the toolbar of `window` has in the tab Toolbar: by any of its names,
    /// a switch by any of its buttons.
    pub fn toolbar_row(&self, window: WindowId, id: &str) -> Option<ToolbarRow> {
        let mut table = self.toolbars.table.iter();
        let key = (table.find(|entry| entry.names().contains(&id)))?.shown(self)?;
        let rows = self.toolbar_rows_of(Some(window)).shown;
        rows.into_iter().find(|row| row.key == key)
    }

    fn toolbar_rows_of(&self, window: Option<WindowId>) -> ToolbarRows {
        let (Shown { rows, off }, last) = self.read_toolbar(window, |toolbar| {
            let shown = toolbar.shown();
            // Only a space is refused as the last one, and a trial reads the whole list.
            let mut spaces = (shown.rows.iter()).filter(|row| row.id == ToolbarList::SPACE);
            let last = spaces.find(|row| toolbar.remove(&row.key) == Err(Refused::LastSpace));
            let last = last.map(|row| row.key.clone());
            (shown, last)
        });
        let word = |id: &str| Text::Key(TextKey::message(id));
        let place = |id: &str| {
            let mut table = self.toolbars.table.iter();
            table.position(|entry| entry.names().contains(&id))
        };
        let places: Vec<_> = off.iter().map(|id| place(id)).collect();
        let row = |key: String, id: &str, hold: Hold| {
            let at = place(id);
            let (face, title) = match id {
                ToolbarList::DIVIDER => (ToolbarFace::Divider, word("toolbar-divider")),
                ToolbarList::SPACE => (ToolbarFace::Space, word("toolbar-space")),
                _ => self.toolbars.table.get(at?)?.row(self),
            };
            Some(ToolbarRow {
                face,
                title,
                hold,
                mark: match hold {
                    Hold::Fixed => LOCK_ICON,
                    Hold::Free | Hold::Held => GRIP_ICON,
                },
                stays: last.as_ref() == Some(&key),
                back: at.map(|at| places.iter().filter(|other| **other < Some(at)).count()),
                key,
            })
        };
        let shown = rows
            .into_iter()
            .filter_map(|one| row(one.key, &one.id, one.hold));
        let (name, _) = self.toolbar_given(window);
        ToolbarRows {
            shown: shown.collect(),
            off: (off.iter())
                .filter_map(|id| row(id.clone(), id, Hold::Free))
                .collect(),
            own: self.start.own_toolbars.contains_key(name),
        }
    }

    /// Changes the toolbar in effect for `window`, in every window and for the next start.
    fn change_toolbar(
        &mut self,
        window: Option<WindowId>,
        command: CommandId,
        row: &str,
        change: impl Fn(Reading<'_>) -> Result<Changed, Refused>,
    ) -> Result<(), Error> {
        let changed = self.read_toolbar(window, change).map_err(|refused| {
            let reason = match refused {
                Refused::Absent => format!("no row “{row}”"),
                Refused::Fixed => format!("the program fixed “{row}”"),
                Refused::LastSpace => "the last space before what the program fixed".to_string(),
            };
            (Error::new("command.settings").arg("id", command.as_str())).arg("reason", reason)
        })?;
        if let Some(own) = changed {
            self.keep_toolbar(window, Some(own));
        }
        Ok(())
    }

    fn keep_toolbar(&mut self, window: Option<WindowId>, own: Option<OwnToolbar>) {
        let name = self.toolbar_given(window).0.to_string();
        self.set_application(|arrangement| {
            match &own {
                Some(own) => arrangement.own_toolbars.insert(name.clone(), own.clone()),
                None => arrangement.own_toolbars.remove(&name),
            };
        });
    }
}

/// The settings of `toolbar.place`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlaceSettings {
    /// The id of a command, of a tool or of a quality control tool, `zoom`, `page` or `units`;
    /// `divider:<n>` or `space:<n>`, the n-th of its kind in the list from 0; `divider` or `space` alone
    /// for a new one.
    pub row: String,
    /// Its place on the toolbar from 1, counted without it; left out, the last.
    #[serde(default)]
    pub to: Option<usize>,
}

/// The settings of `toolbar.remove`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveSettings {
    /// As in `toolbar.place`.
    pub row: String,
}

/// An application setting, as `app.language` is; not offered to MCP.
struct Place;

impl Command for Place {
    type Settings = PlaceSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(TOOLBAR_PLACE)
    }

    fn run(&self, cx: &mut RunContext<'_>, s: PlaceSettings) -> Result<NoOutput, Error> {
        let window = cx.window();
        let place = |toolbar: Reading<'_>| toolbar.place(&s.row, s.to);
        (cx.session()).change_toolbar(window, TOOLBAR_PLACE, &s.row, place)?;
        Ok(NoOutput {})
    }
}

struct Remove;

impl Command for Remove {
    type Settings = RemoveSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(TOOLBAR_REMOVE)
    }

    fn run(&self, cx: &mut RunContext<'_>, s: RemoveSettings) -> Result<NoOutput, Error> {
        let window = cx.window();
        let remove = |toolbar: Reading<'_>| toolbar.remove(&s.row);
        (cx.session()).change_toolbar(window, TOOLBAR_REMOVE, &s.row, remove)?;
        Ok(NoOutput {})
    }
}

struct Restore;

impl Command for Restore {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(TOOLBAR_RESTORE)
    }

    fn run(&self, cx: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
        let window = cx.window();
        cx.session().keep_toolbar(window, None);
        Ok(NoOutput {})
    }
}

/// Not offered to MCP, since it opens a window.
struct Customize;

impl Command for Customize {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        // The last of the group that shows and hides the panels (`arrangement::register`).
        Spec::new(TOOLBAR_CUSTOMIZE).menu(MenuPlace::new(MenuId::Window, 2, 9))
    }

    fn run(&self, cx: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
        cx.session().asked_settings(Some(SettingsTab::Toolbar));
        cx.request(WindowRequest::Show(AppWindow::Settings));
        Ok(NoOutput {})
    }
}

pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(Place)?;
    r.command(Remove)?;
    r.command(Restore)?;
    r.command(Customize)
}
