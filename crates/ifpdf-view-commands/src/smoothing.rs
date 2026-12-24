//! Edge smoothing per window: a window's mode, Off,
//! 2 × 2 or 4 × 4, whose ceiling is the `max_k` of its full pass (1, 2 or 4); the stored setting
//! gives a new window its mode. `view.smoothing` switches the window alone, on at the stored grid;
//! `view.smoothing.set` sets the window's mode alone; `app.smoothing` sets the stored setting and,
//! at once, every open window's mode. None is offered
//! to the MCP server.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Kind, RunContext, Session, WindowId, resume};
use crate::keys::{Chord, Key, Mods};
use crate::registry::{Command, CommandId, Icon, MenuId, MenuPlace, NoOutput, Spec, ToolbarPlace};
use crate::{Error, Registrar};

/// `view.smoothing`: the window's switch, on or off; on is the stored grid.
pub const SMOOTHING: CommandId = CommandId::new("view.smoothing");
/// `view.smoothing.set`: the window's mode.
pub const SMOOTHING_SET: CommandId = CommandId::new("view.smoothing.set");

/// `app.smoothing`: the stored setting, for new windows and at once every open window.
pub const APP_SMOOTHING: CommandId = CommandId::new("app.smoothing");
/// The View menu's group of the smoothing items: Stop Drawing's, after it (the next groups are
/// the inks' and layers', then the information's).
pub const SMOOTHING_GROUP: u16 = 3;


const SMOOTHING_ICON: Icon = Icon("M4 20V16H8V12H12V8H16V4H20M4 18L18 4");

/// A window's edge smoothing: on or off, and the grid on means (2 or 4 samples a side).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Smoothing {
    pub on: bool,
    pub grid: u8,
}

impl Default for Smoothing {
    /// On, 2 × 2.
    fn default() -> Smoothing {
        Smoothing { on: true, grid: 2 }
    }
}

impl Smoothing {
    /// The stored setting's mode; a grid other than 2 or 4 reads as the default's.
    pub fn stored(on: bool, grid: u8) -> Smoothing {
        Smoothing {
            on,
            grid: if matches!(grid, 2 | 4) {
                grid
            } else {
                Smoothing::default().grid
            },
        }
    }

    /// The `max_k` of the window's full pass: the grid when on, else 1.
    pub fn ceiling(self) -> u8 {
        if self.on { self.grid } else { 1 }
    }

    /// The mode the window draws in.
    pub fn mode(self) -> SmoothingMode {
        match self.ceiling() {
            1 => SmoothingMode::Off,
            2 => SmoothingMode::Grid2,
            _ => SmoothingMode::Grid4,
        }
    }
}

/// A mode of `view.smoothing.set`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum SmoothingMode {
    /// No smoothing: one sample a pixel.
    #[serde(rename = "off")]
    Off,
    /// 2 × 2 samples a pixel: the default.
    #[default]
    #[serde(rename = "2x2")]
    Grid2,
    /// 4 × 4 samples a pixel.
    #[serde(rename = "4x4")]
    Grid4,
}

impl SmoothingMode {
    /// The modes in the menu's order.
    pub const ALL: [SmoothingMode; 3] = [
        SmoothingMode::Off,
        SmoothingMode::Grid2,
        SmoothingMode::Grid4,
    ];

    /// The settings' name of the mode.
    pub fn name(self) -> &'static str {
        match self {
            SmoothingMode::Off => "off",
            SmoothingMode::Grid2 => "2x2",
            SmoothingMode::Grid4 => "4x4",
        }
    }
}

/// The settings of `view.smoothing`: on or off; left out, it toggles.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SmoothingSettings {
    #[serde(default)]
    pub on: Option<bool>,
}

/// The settings of `view.smoothing.set` and `app.smoothing`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SmoothingSetSettings {
    pub mode: SmoothingMode,
}

impl Session {
    /// `view.smoothing`: switches the window's smoothing on, at the stored grid,
    /// or off; the stored setting
    /// stays.
    pub(crate) fn switch_smoothing(&mut self, window: WindowId, on: Option<bool>) {
        let Some(view) = self.views.get(&window) else {
            return;
        };
        let now = view.smoothing;
        let next = if on.unwrap_or(!now.on) {
            Smoothing::stored(true, self.start.smoothing_grid)
        } else {
            Smoothing { on: false, ..now }
        };
        self.set_window_smoothing(window, next);
    }

    /// `view.smoothing.set`: the window's mode; the stored setting stays.
    pub(crate) fn set_smoothing_mode(&mut self, window: WindowId, mode: SmoothingMode) {
        if let Some(view) = self.views.get(&window) {
            let next = match mode {
                SmoothingMode::Off => Smoothing {
                    on: false,
                    grid: view.smoothing.grid,
                },
                SmoothingMode::Grid2 => Smoothing { on: true, grid: 2 },
                SmoothingMode::Grid4 => Smoothing { on: true, grid: 4 },
            };
            self.set_window_smoothing(window, next);
        }
    }

    /// `app.smoothing`: the stored setting (`smoothing`, and `smoothing_grid` unless Off) of
    /// the start arrangement and every frame, marked for the store when changed; then every
    /// open window takes the mode by `view.smoothing.set`'s path, so a new ceiling draws its
    /// view again.
    pub(crate) fn set_smoothing_setting(&mut self, mode: SmoothingMode) {
        let grid = match mode {
            SmoothingMode::Off => None,
            SmoothingMode::Grid2 => Some(2),
            SmoothingMode::Grid4 => Some(4),
        };
        self.set_application(|arrangement| {
            arrangement.smoothing = grid.is_some();
            if let Some(grid) = grid {
                arrangement.smoothing_grid = grid;
            }
        });
        for window in self.windows.clone() {
            self.set_smoothing_mode(window, mode);
        }
    }

    /// Sets a window's smoothing; a new ceiling draws the picture again. While Highlight
    /// Break is on the ceiling stays 1 and nothing is drawn.
    fn set_window_smoothing(&mut self, window: WindowId, next: Smoothing) {
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        let before = view.ceiling();
        view.smoothing = next;
        if view.ceiling() != before {
            self.restart_smoothing(window);
        }
    }

    /// The switch's restart: the picture generation raised; the held need, the tile
    /// pictures and the plates and composite jobs in flight dropped, so pictures of the new k
    /// replace those of the old one (a picture never gives way to one of lower k). The inks are
    /// the same, so the composite generation stays: the ground keeps its tiles, composites and
    /// image (its pixels are k 1 in every mode), the composites kept across needs stay, and the
    /// shown image until a new one replaces it; a bridged ground image, the old k's, goes.
    /// `composing` stays: with the composite generation kept, the stopped job's result is of
    /// the current generation and clears it, so no second composite job starts beside one
    /// still running and the window is not marked idle under it.
    pub(super) fn restart_smoothing(&mut self, window: WindowId) {
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        view.picture_generation += 1;
        view.composites.clear();
        if view.ground.bridged {
            view.ground.image = None;
            view.ground.bridged = false;
        }
        view.in_flight = None;
        view.held = None;
        view.partial = None;
        resume(view);
        self.stop_jobs(window, Some(Kind::Plates));
        self.stop_jobs(window, Some(Kind::Composite));
    }
}

/// `view.smoothing`: the window's switch.
struct Switch;

impl Command for Switch {
    type Settings = SmoothingSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(SMOOTHING)
            .menu(MenuPlace::new(MenuId::View, SMOOTHING_GROUP, 1))
            .chord(Chord::new(Mods::PRIMARY.with(Mods::SHIFT), Key::A))
            .toolbar(
                ToolbarPlace::new(ToolbarPlace::NAVIGATE, 10)
                    .apart()
                    .yields(2),
                SMOOTHING_ICON,
            )
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: SmoothingSettings) -> Result<NoOutput, Error> {
        if let Some(window) = cx.window() {
            cx.session().switch_smoothing(window, settings.on);
        }
        Ok(NoOutput {})
    }

    fn checked(&self, session: &Session, window: WindowId) -> Option<bool> {
        session.view(window).map(|view| view.smoothing().on)
    }
}

/// `view.smoothing.set`: the window's mode; the View menu's submenu Edge Smoothing,
/// made by the Window from this one command.
struct SetMode;

impl Command for SetMode {
    type Settings = SmoothingSetSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(SMOOTHING_SET)
    }

    fn run(
        &self,
        cx: &mut RunContext<'_>,
        settings: SmoothingSetSettings,
    ) -> Result<NoOutput, Error> {
        if let Some(window) = cx.window() {
            cx.session().set_smoothing_mode(window, settings.mode);
        }
        Ok(NoOutput {})
    }
}

/// `app.smoothing`: the stored setting, for new windows and every open one; no menu
/// place, no MCP tool.
struct SetSetting;

impl Command for SetSetting {
    type Settings = SmoothingSetSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_SMOOTHING)
    }

    fn run(
        &self,
        cx: &mut RunContext<'_>,
        settings: SmoothingSetSettings,
    ) -> Result<NoOutput, Error> {
        cx.session().set_smoothing_setting(settings.mode);
        Ok(NoOutput {})
    }
}

/// Registers `view.smoothing`, `view.smoothing.set` and `app.smoothing`.
pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(Switch)?;
    r.command(SetMode)?;
    r.command(SetSetting)
}
