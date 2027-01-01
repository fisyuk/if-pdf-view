//! A window's mode:
//! Preview, the core's, or a mode an extension declares ([`ifpdf_view_extension::ModeDecl`]), named
//! by the id of its command and held by the window's view while the window lives, never stored; the
//! commands, the View menu's group, the toolbar's switch of buttons and the options bar's
//! group of the mode. What a mode asks of the composites, the field `Outlines`, and its own line of
//! the options bar are its extension's.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::breaks::BREAK;
use super::overlaps::OVERLAP;
use super::quality::COVERAGE;
use super::{RunContext, Session, WindowId};
use crate::Text;
use crate::arrangement::Arrangement;
use crate::extension::{Content, ModeEntry};
use crate::keys::Chord;
use crate::registry::SwitchOf;
use crate::registry::{Command, CommandId, Icon, MenuId, MenuPlace, NoOutput, Spec, ToolbarPlace};
use crate::texts::TextKey;
use crate::view::Outlines;
use crate::{Error, Registrar};

/// `view.preview`: the window's page as it prints.
pub const PREVIEW: CommandId = CommandId::new("view.preview");
/// `view.wireframe`: the outlines alone, on white; the last of the modes in the View menu and on
/// the toolbar, whoever declares it.
pub const WIREFRAME: CommandId = CommandId::new("view.wireframe");
/// The View menu's group of the modes: after Edge Smoothing's, before All Inks'.
pub const MODE_GROUP: u16 = 4;
/// The name of the modes' switch on the toolbar, which a screen reader reads: the View menu's.
const SWITCH: SwitchOf = SwitchOf {
    owner: "view",
    name: "menu-view",
};

/// Preview's icon: the square and the circle of Wireframe's beside it, both filled, a ring between
/// them. An icon is stroked alone, so a fill is lines closer than their width.
const PREVIEW_ICON: Icon = Icon(
    "M5 5H19V19H5ZM17.8 12C17.8 15.2 15.2 17.8 12 17.8C8.8 17.8 6.2 15.2 6.2 12C6.2 8.8 8.8 \
     6.2 12 6.2C15.2 6.2 17.8 8.8 17.8 12ZM5 6.4H10.5M13.5 6.4H19M5 7.8H8M16 7.8H19M5 \
     9.2H6.9M17.1 9.2H19M5 14.8H6.9M17.1 14.8H19M5 16.2H8M16 16.2H19M5 17.6H10.5M13.5 \
     17.6H19M14.1 12C14.1 13.2 13.2 14.1 12 14.1C10.8 14.1 9.9 13.2 9.9 12C9.9 10.8 10.8 9.9 \
     12 9.9C13.2 9.9 14.1 10.8 14.1 12ZM12.7 12C12.7 12.4 12.4 12.7 12 12.7C11.6 12.7 11.3 \
     12.4 11.3 12C11.3 11.6 11.6 11.3 12 11.3C12.4 11.3 12.7 11.6 12.7 12Z",
);

/// How a window shows its page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// As it prints: the core's.
    #[default]
    Preview,
    /// A mode of an extension, by the id of its command.
    Of(&'static str),
}

impl Mode {
    /// The id of its command.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Mode::Preview => PREVIEW.as_str(),
            Mode::Of(id) => id,
        }
    }

    /// Its place among the modes, in the View menu and on the toolbar: Preview, the extensions'
    /// in the order of registration, Wireframe.
    fn rank(self) -> u8 {
        match self {
            Mode::Preview => 1,
            Mode::Of(id) if id == WIREFRAME.as_str() => 3,
            Mode::Of(_) => 2,
        }
    }
}

/// The settings of a mode's command: `true` sets the mode, `false` sets Preview while the mode is
/// on; left out, it switches the mode on, or back to Preview.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModeSettings {
    #[serde(default)]
    pub on: Option<bool>,
}

/// Highlight Break, Total Ink Coverage and Highlight Overprints: the checks whose treatment marks
/// places, apart from the modes.
pub(super) fn marking_check(id: &str) -> bool {
    [BREAK, COVERAGE, OVERLAP].contains(&id)
}

/// The setting of `view.modes` from the key it kept before it became an extension,
/// read once.
pub(crate) fn modes_before(a: &Arrangement) -> Option<serde_json::Value> {
    ifpdf_view_modes::before(a.wireframe_images)
}

impl Session {
    /// The mode `id` of an extension, as registered.
    pub(crate) fn mode_entry(&self, id: &str) -> Option<&ModeEntry> {
        self.modes.iter().find(|mode| mode.id == id)
    }

    /// The window's mode of an extension, as registered; none in Preview.
    fn mode_shown(&self, window: WindowId) -> Option<&ModeEntry> {
        match self.view(window)?.mode {
            Mode::Preview => None,
            Mode::Of(id) => self.mode_entry(id),
        }
    }

    /// The extension of the window's mode; none in Preview.
    pub(crate) fn mode_owner(&self, window: WindowId) -> Option<&'static str> {
        self.mode_shown(window).map(|mode| mode.source)
    }

    /// Sets a window's mode: from Preview to a mode the page boxes go on;
    /// a mode ends a marking check, and no other; leaving a mode changes nothing else.
    pub(crate) fn set_mode(&mut self, window: WindowId, mode: Mode) {
        if self.is_differences(window) {
            return;
        }
        let check = self.view(window).and_then(|view| view.check);
        if mode != Mode::Preview && check.is_some_and(marking_check) {
            self.set_check(window, None);
        }
        self.with_view(window, |view| {
            if view.mode == Mode::Preview && mode != Mode::Preview {
                view.boxes_shown = true;
            }
            view.mode = mode;
        });
        // Only a mode kept the row's check off here.
        if mode == Mode::Preview && !self.hidden(window) {
            self.check_of_hand(window);
        }
        self.sync_over(window);
    }

    /// The command of an extension's mode. The mode of a stopped extension does not
    /// go on: its page would show as Preview, and its end came once ([`Session::end_stopped`]).
    fn switch_mode(&mut self, window: WindowId, mode: Mode, on: Option<bool>) -> Result<(), Error> {
        let Some(now) = self.view(window).map(|view| view.mode) else {
            return Ok(());
        };
        let next = match on {
            Some(true) => mode,
            Some(false) if now == mode => Mode::Preview,
            Some(false) => return Ok(()),
            None if now == mode => Mode::Preview,
            None => mode,
        };
        let stopped = || self.mode_entry(next.id())?.owner.stopped();
        if let Some(stopped) = stopped() {
            return Err(stopped);
        }
        self.set_mode(window, next);
        Ok(())
    }

    /// A marking check goes on: the window shows its page in Preview.
    pub(crate) fn check_on(&mut self, window: WindowId, id: &str) {
        if marking_check(id) {
            self.with_view(window, |view| view.mode = Mode::Preview);
        }
    }

    /// What a window's mode asks of its composites: the part of the
    /// composite's field `Outlines` by the mode's extension while it is on, how much of the
    /// artwork's color stays and whether the images' frames are outlined; none in Preview.
    pub(crate) fn outlines_asked(&self, window: WindowId) -> Option<Outlines> {
        (self.field_part(crate::extension::TreatField::Outlines, window))?.outlines
    }

    /// The options bar's group of a window's mode: its name, then the mode's own line
    /// by its extension; none in Preview and while the mode asks nothing of the composites.
    pub fn mode_options(&self, window: WindowId) -> Vec<Content> {
        let group = || {
            let mode = self.mode_shown(window)?;
            self.outlines_asked(window)?;
            let line = mode.owner.options(self, window, mode.id)?;
            let name = TextKey::command_title(CommandId::new(mode.id));
            Some([vec![Content::Label(Text::Key(name))], line].concat())
        };
        group().unwrap_or_default()
    }
}

/// `view.preview` or the command of an extension's mode.
struct SetMode {
    mode: Mode,
    chord: Option<Chord>,
    icon: Icon,
}

impl Command for SetMode {
    type Settings = ModeSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        // One place for all, their order by rank: no other button comes between.
        let place = ToolbarPlace::new(ToolbarPlace::NAVIGATE, 14).yields(1);
        let first = self.mode == Mode::Preview;
        let rank = self.mode.rank();
        let mut spec = Spec::new(CommandId::new(self.mode.id()))
            .menu(MenuPlace::new(MenuId::View, MODE_GROUP, rank.into()))
            .toolbar(if first { place.apart() } else { place }, self.icon)
            .one_of(SWITCH, rank);
        if let Some(chord) = self.chord {
            spec = spec.chord(chord);
        }
        spec
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: ModeSettings) -> Result<NoOutput, Error> {
        if let Some(window) = cx.window() {
            match self.mode {
                Mode::Preview => cx.session().set_mode(window, Mode::Preview),
                mode => cx.session().switch_mode(window, mode, settings.on)?,
            }
        }
        Ok(NoOutput {})
    }

    fn checked(&self, session: &Session, window: WindowId) -> Option<bool> {
        session.view(window).map(|view| view.mode == self.mode)
    }
}

/// Registers Preview, the mode with no outlines: the core's.
pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(SetMode {
        mode: Mode::Preview,
        chord: None,
        icon: PREVIEW_ICON,
    })
}

/// Registers the command of an extension's mode ([`Registrar::mode`]).
pub(crate) fn register_mode(
    r: &mut Registrar,
    id: &'static str,
    chord: Option<Chord>,
    icon: Icon,
) -> Result<(), Error> {
    r.command(SetMode {
        mode: Mode::Of(id),
        chord,
        icon,
    })
}
