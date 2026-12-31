//! The application's settings: `app.piece`,
//! `app.language`, `app.cache.memory`, `app.cache.disk` and `app.cache.clear` (`app.smoothing`
//! lives with the smoothing), each applied at once and written to the start arrangement and
//! every frame's. No menu place; none is offered to the MCP server. `app.wheel` sets what the
//! mouse wheel does alone, with Shift and with Primary: three
//! words of the arrangement, read by [`Session::wheel_does`] where every tool's wheel goes
//! (`viewing::wheel`), shown as the three rows of the Controls tab's Mouse.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ifpdf_view_drawing::{DiskPlace, Dropped, FREED_AT_ONCE};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};

use ifpdf_view_drawing::{LineWeight, Overlay};
use ifpdf_view_extension::{Level, SettingsPlace};
use serde_json::json;

use super::object_profiles::APP_PROFILES;
use super::{AppWindow, RunContext, Session, WindowId, WindowRequest};
use crate::arrangement::{Arrangement, NO_TILE_MEMORY, TILE_DISK_GIB, TILE_MEMORY_MIB};
use crate::availability::Lacking;
use crate::display::{DisplayShown, Measure};
use crate::extension::{LengthField, PickOption, SettingNote, Takes};
use crate::guest::{GuestTab, Hosted, OpacityField, Origin};
use crate::info::UNITS;
use crate::methods::{Brought, MethodKind, MethodName, Methods, built_in_methods};
use crate::registry::{Command, CommandId, Icon, MenuId, MenuPlace, NoOutput, NoSettings, Spec};
use crate::split::CallRule;
use crate::texts::{Language, TextKey};
use crate::units::Units;
use crate::{Chord, Key, Mods};
use crate::{Content, Error, Invocation, Registrar, Text};

/// `app.settings`: the Settings window, Primary+Comma; `menu.rs` places it per platform.
pub const APP_SETTINGS: CommandId = CommandId::new("app.settings");
/// `app.extensions`: the Settings window at its Extensions tab.
///
pub const APP_EXTENSIONS: CommandId = CommandId::new("app.extensions");
/// `app.extension`: an extension switched on or off, an application setting.
pub const APP_EXTENSION: CommandId = CommandId::new("app.extension");
/// `app.piece`: the setting Piece Size; redraws the window it runs in.
pub const APP_PIECE: CommandId = CommandId::new("app.piece");
/// `app.lineweight`: how thick the lines of drawings are shown, in every window;
/// no menu place, no chord, no MCP tool.
pub const APP_LINEWEIGHT: CommandId = CommandId::new("app.lineweight");
/// `app.language`: the interface's language.
pub const APP_LANGUAGE: CommandId = CommandId::new("app.language");
/// `app.cache.memory`: the memory cache's bound.
pub const APP_CACHE_MEMORY: CommandId = CommandId::new("app.cache.memory");
/// `app.cache.disk`: the disk store's bound.
pub const APP_CACHE_DISK: CommandId = CommandId::new("app.cache.disk");
/// `app.cache.disk.location`: the folder the disk cache is written to.
pub const APP_CACHE_DISK_LOCATION: CommandId = CommandId::new("app.cache.disk.location");
/// `app.wheel`: what the mouse wheel does with a modifier held or none.
pub const APP_WHEEL: CommandId = CommandId::new("app.wheel");
/// `app.files`: where a file opened from outside View opens.
pub const APP_FILES: CommandId = CommandId::new("app.files");
/// `app.files.inside`: where a file opened from View itself opens.
pub const APP_FILES_INSIDE: CommandId = CommandId::new("app.files.inside");
/// `app.changed`: what happens when another program changes the file of an open document.
pub const APP_CHANGED: CommandId = CommandId::new("app.changed");
/// The commands of the library of printing methods.
pub const APP_METHOD_ADD: CommandId = CommandId::new("app.method.add");
pub const APP_METHOD_KIND: CommandId = CommandId::new("app.method.kind");
pub const APP_METHOD_REMOVE: CommandId = CommandId::new("app.method.remove");
/// `app.prepare`: "Prepare on Open", on or off, off at
/// first; no menu place, no chord, no MCP tool.
pub const APP_PREPARE: CommandId = CommandId::new("app.prepare");
/// `app.overlay`: "Ink Opacity", the mode of every window; no
/// menu place, no chord, no MCP tool.
pub const APP_OVERLAY: CommandId = CommandId::new("app.overlay");
/// `app.process`: "Process Inks in the List", on or off, off at
/// first; no menu place, no chord, no MCP tool.
pub const APP_PROCESS: CommandId = CommandId::new("app.process");
/// `app.cache.clear`: drops the drawn tiles no window shows, in memory and on disk.
pub const APP_CACHE_CLEAR: CommandId = CommandId::new("app.cache.clear");
/// `app.cache.free`: whether closing a document's last window drops its cached tiles.
pub const APP_CACHE_FREE: CommandId = CommandId::new("app.cache.free");
/// `app.cache.free.disk`: whether closing a document's last window deletes its cached tiles from
/// the disk.
pub const APP_CACHE_FREE_DISK: CommandId = CommandId::new("app.cache.free.disk");

/// A Piece Size: Auto (the measured rule) or the side of one call's block.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum PieceSize {
    /// The split rule chooses per need from the page's measured cost.
    #[default]
    #[serde(rename = "auto")]
    Auto,
    /// Blocks of 256.
    #[serde(rename = "256")]
    Side256,
    /// Blocks of 512.
    #[serde(rename = "512")]
    Side512,
    /// Blocks of 1024.
    #[serde(rename = "1024")]
    Side1024,
}

impl PieceSize {
    /// The choices in the Settings window's order.
    pub const ALL: [PieceSize; 4] = [
        PieceSize::Auto,
        PieceSize::Side256,
        PieceSize::Side512,
        PieceSize::Side1024,
    ];

    /// The stored value: 0 for Auto, else the side.
    pub fn side(self) -> u32 {
        match self {
            PieceSize::Auto => 0,
            PieceSize::Side256 => 256,
            PieceSize::Side512 => 512,
            PieceSize::Side1024 => 1024,
        }
    }

    /// The choice of a stored value; any other is Auto.
    pub fn of(side: u32) -> PieceSize {
        PieceSize::ALL
            .into_iter()
            .find(|size| size.side() == side)
            .unwrap_or_default()
    }

    /// The settings' name: `auto` or the side.
    pub fn name(self) -> &'static str {
        match self {
            PieceSize::Auto => "auto",
            PieceSize::Side256 => "256",
            PieceSize::Side512 => "512",
            PieceSize::Side1024 => "1024",
        }
    }
}

/// A thickness of the lines of drawings: Auto, by the
/// scale of the display, or whole pixels of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum LineWidth {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "1")]
    One,
    #[serde(rename = "2")]
    Two,
    #[serde(rename = "3")]
    Three,
    #[serde(rename = "4")]
    Four,
    #[serde(rename = "6")]
    Six,
    #[serde(rename = "8")]
    Eight,
}

impl LineWidth {
    /// The choices in the Settings window's order.
    pub const ALL: [LineWidth; 7] = [
        LineWidth::Auto,
        LineWidth::One,
        LineWidth::Two,
        LineWidth::Three,
        LineWidth::Four,
        LineWidth::Six,
        LineWidth::Eight,
    ];

    /// The stored value: 0 for Auto, else the pixels.
    pub fn pixels(self) -> u32 {
        match self {
            LineWidth::Auto => 0,
            LineWidth::One => 1,
            LineWidth::Two => 2,
            LineWidth::Three => 3,
            LineWidth::Four => 4,
            LineWidth::Six => 6,
            LineWidth::Eight => 8,
        }
    }

    /// The choice of a stored value; any other is Auto.
    pub fn of(pixels: u32) -> LineWidth {
        let mut all = LineWidth::ALL.into_iter();
        all.find(|width| width.pixels() == pixels)
            .unwrap_or_default()
    }

    /// The settings' name: `auto` or the pixels.
    pub fn name(self) -> &'static str {
        match self {
            LineWidth::Auto => "auto",
            LineWidth::One => "1",
            LineWidth::Two => "2",
            LineWidth::Three => "3",
            LineWidth::Four => "4",
            LineWidth::Six => "6",
            LineWidth::Eight => "8",
        }
    }

    /// The weight on a display of `scale`: Auto is as strong to the eye on every one.
    pub(crate) fn weight(self, scale: f64) -> LineWeight {
        LineWeight::new(match self {
            LineWidth::Auto => (AUTO_LINE * scale).round() as u32,
            chosen => chosen.pixels(),
        })
    }
}

/// The pixels of a line under Auto on a display of scale 1.
const AUTO_LINE: f64 = 2.0;

/// The settings of `app.lineweight`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LineWeightSettings {
    pub width: LineWidth,
}

/// The settings of `app.prepare`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PrepareSettings {
    pub on: bool,
}

/// How an ink of an opacity between none and full is shown: the
/// setting "Ink Opacity".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum OverlayMode {
    /// An ink covers by its opacity, mixed as light.
    #[default]
    Simulation,
    /// An ink covers fully or not at all.
    Simple,
}

impl OverlayMode {
    /// The choices in the Settings window's order.
    pub const ALL: [OverlayMode; 2] = [OverlayMode::Simulation, OverlayMode::Simple];

    /// The mode's stored name.
    pub fn name(self) -> &'static str {
        match self {
            OverlayMode::Simulation => "simulation",
            OverlayMode::Simple => "simple",
        }
    }

    /// The mode of a stored name; any other is the default.
    pub fn of(name: &str) -> OverlayMode {
        let mut all = OverlayMode::ALL.into_iter();
        all.find(|mode| mode.name() == name).unwrap_or_default()
    }

    /// The drawing's rule of the mode.
    fn overlay(self) -> Overlay {
        match self {
            OverlayMode::Simulation => Overlay::Simulation,
            OverlayMode::Simple => Overlay::Simple,
        }
    }
}

/// The settings of `app.overlay`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OverlaySettings {
    pub mode: OverlayMode,
}

/// The settings of `app.process`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProcessSettings {
    pub on: bool,
}

/// The settings of `app.method.add`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddMethodSettings {
    pub name: String,
    /// What the field's Enter adds; without it nothing is added.
    #[serde(default)]
    pub entered: bool,
}

/// The settings of `app.method.kind`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MethodKindSettings {
    pub method: String,
    pub kind: MethodKind,
}

/// The settings of `app.method.remove`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveMethodSettings {
    pub method: String,
}

/// The settings of `app.cache.free` and of `app.cache.free.disk`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FreeOnCloseSettings {
    pub on: bool,
}

/// The settings of `app.piece`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PieceSettings {
    pub size: PieceSize,
}

/// What is held while the mouse wheel turns: Primary, Shift with it or not, is
/// `Primary`; Alt and Control change nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum WheelHeld {
    #[default]
    #[serde(rename = "none")]
    None,
    #[serde(rename = "shift")]
    Shift,
    #[serde(rename = "primary")]
    Primary,
}

impl WheelHeld {
    /// The rows' order in Settings › Controls.
    pub const ALL: [WheelHeld; 3] = [WheelHeld::None, WheelHeld::Shift, WheelHeld::Primary];

    pub fn name(self) -> &'static str {
        match self {
            WheelHeld::None => "none",
            WheelHeld::Shift => "shift",
            WheelHeld::Primary => "primary",
        }
    }

    /// The row's choices in their order: the one place that knows the row. The wheel alone has no
    /// Off: a wheel that does nothing by itself looks like a fault.
    pub fn choices(self) -> &'static [WheelDoes] {
        let [without_off @ .., _] = &WheelDoes::ALL;
        match self {
            WheelHeld::None => without_off,
            WheelHeld::Shift | WheelHeld::Primary => &WheelDoes::ALL,
        }
    }

    /// The row's first value: zoom, with Shift pages, with Primary zoom.
    /// Primary keeps the zoom: Windows may hand a pinch over as the wheel with Ctrl.
    pub fn first(self) -> WheelDoes {
        match self {
            WheelHeld::None => WheelDoes::Zoom,
            WheelHeld::Shift => WheelDoes::Pages,
            WheelHeld::Primary => WheelDoes::Zoom,
        }
    }
}

/// What a turn of the mouse wheel does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum WheelDoes {
    #[default]
    #[serde(rename = "up-down")]
    UpDown,
    #[serde(rename = "left-right")]
    LeftRight,
    #[serde(rename = "zoom")]
    Zoom,
    /// Turns a page seen whole in height; moves a larger one up and down.
    #[serde(rename = "pages")]
    Pages,
    /// Takes the turn and does nothing; with a key held only.
    #[serde(rename = "off")]
    Off,
}

impl WheelDoes {
    /// The options' order, Off the last; a row's own are [`WheelHeld::choices`].
    pub const ALL: [WheelDoes; 5] = [
        WheelDoes::UpDown,
        WheelDoes::LeftRight,
        WheelDoes::Zoom,
        WheelDoes::Pages,
        WheelDoes::Off,
    ];

    pub fn name(self) -> &'static str {
        match self {
            WheelDoes::UpDown => "up-down",
            WheelDoes::LeftRight => "left-right",
            WheelDoes::Zoom => "zoom",
            WheelDoes::Pages => "pages",
            WheelDoes::Off => "off",
        }
    }

    /// The value of a stored word; another word, or one the row has no choice for, the row's first
    /// value: a word of a later build must not refuse the whole form.
    pub fn of(word: &str, held: WheelHeld) -> WheelDoes {
        held.choices()
            .iter()
            .copied()
            .find(|does| does.name() == word)
            .unwrap_or(held.first())
    }
}

/// The settings of `app.wheel`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WheelSettings {
    pub held: WheelHeld,
    pub does: WheelDoes,
}

/// The window a file opened from outside View takes: a double click on it, a drop on the
/// program's icon, another program.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum FilesIn {
    /// A tab beside the documents of the window in front.
    #[default]
    #[serde(rename = "new-tab")]
    NewTab,
    /// An empty document window, else a new one.
    #[serde(rename = "new-window")]
    NewWindow,
    /// The document window in front, in place of its document.
    #[serde(rename = "front-window")]
    FrontWindow,
}

impl FilesIn {
    /// The options' order in the row.
    pub const ALL: [FilesIn; 3] = [FilesIn::NewTab, FilesIn::NewWindow, FilesIn::FrontWindow];

    pub fn name(self) -> &'static str {
        match self {
            FilesIn::NewTab => "new-tab",
            FilesIn::NewWindow => "new-window",
            FilesIn::FrontWindow => "front-window",
        }
    }

    /// The value of a stored word; another word, the first value, as [`WheelDoes::of`].
    pub fn of(word: &str) -> FilesIn {
        let named = |one: &FilesIn| one.name() == word;
        FilesIn::ALL.into_iter().find(named).unwrap_or_default()
    }
}

/// Where the disk cache is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum CacheIn {
    /// The system's folder for caches.
    #[default]
    #[serde(rename = "system")]
    System,
    /// A folder next to each PDF.
    #[serde(rename = "beside")]
    Beside,
    #[serde(rename = "both")]
    Both,
}

impl CacheIn {
    /// The options' order in the row.
    pub const ALL: [CacheIn; 3] = [CacheIn::System, CacheIn::Beside, CacheIn::Both];

    pub fn name(self) -> &'static str {
        match self {
            CacheIn::System => "system",
            CacheIn::Beside => "beside",
            CacheIn::Both => "both",
        }
    }

    /// The value of a stored word; another word, the first value, as [`WheelDoes::of`].
    pub fn of(word: &str) -> CacheIn {
        let named = |one: &CacheIn| one.name() == word;
        CacheIn::ALL.into_iter().find(named).unwrap_or_default()
    }
}

/// The settings of `app.cache.disk.location`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CacheInSettings {
    #[serde(rename = "in")]
    pub cache_in: CacheIn,
}

/// The window a file opened from View itself takes: File › Open, Open Recent, a drop onto a
/// document window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum FilesInside {
    /// A tab beside the document it was opened over.
    #[default]
    #[serde(rename = "new-tab")]
    NewTab,
    /// The window it was opened in, in place of its document.
    #[serde(rename = "this-window")]
    ThisWindow,
    /// That window if it is empty, else a new one.
    #[serde(rename = "new-window")]
    NewWindow,
}

impl FilesInside {
    /// The options' order in the row.
    pub const ALL: [FilesInside; 3] = [
        FilesInside::NewTab,
        FilesInside::ThisWindow,
        FilesInside::NewWindow,
    ];

    pub fn name(self) -> &'static str {
        match self {
            FilesInside::NewTab => "new-tab",
            FilesInside::ThisWindow => "this-window",
            FilesInside::NewWindow => "new-window",
        }
    }

    /// The value of a stored word; another word, the first value, as [`FilesIn::of`].
    pub fn of(word: &str) -> FilesInside {
        let named = |one: &FilesInside| one.name() == word;
        FilesInside::ALL.into_iter().find(named).unwrap_or_default()
    }
}

/// What happens when another program changes the file of an open document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum FileChanged {
    /// A strip over the document offers to reload it.
    #[default]
    #[serde(rename = "notify")]
    Notify,
    /// The new version comes by itself.
    #[serde(rename = "reload")]
    Reload,
}

impl FileChanged {
    /// The options' order in the row.
    pub const ALL: [FileChanged; 2] = [FileChanged::Notify, FileChanged::Reload];

    pub fn name(self) -> &'static str {
        match self {
            FileChanged::Notify => "notify",
            FileChanged::Reload => "reload",
        }
    }

    /// The value of a stored word; another word, the first value, as [`FilesIn::of`].
    pub fn of(word: &str) -> FileChanged {
        let named = |one: &FileChanged| one.name() == word;
        FileChanged::ALL.into_iter().find(named).unwrap_or_default()
    }
}

/// The settings of `app.files`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FilesSettings {
    #[serde(rename = "in")]
    pub files_in: FilesIn,
}

/// The settings of `app.files.inside`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FilesInsideSettings {
    #[serde(rename = "in")]
    pub files_inside: FilesInside,
}

/// The settings of `app.changed`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangedSettings {
    #[serde(rename = "do")]
    pub does: FileChanged,
}

/// An interface language.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum LanguageChoice {
    #[default]
    #[serde(rename = "en")]
    English,
    #[serde(rename = "ru")]
    Russian,
}

impl LanguageChoice {
    /// The choices in the Settings window's order.
    pub const ALL: [LanguageChoice; 2] = [LanguageChoice::English, LanguageChoice::Russian];

    /// The stored tag.
    pub fn tag(self) -> &'static str {
        match self {
            LanguageChoice::English => "en",
            LanguageChoice::Russian => "ru",
        }
    }

    /// The choice's name in its own language, never translated.
    pub fn own_name(self) -> &'static str {
        match self {
            LanguageChoice::English => "English",
            LanguageChoice::Russian => "Русский",
        }
    }
}

/// The settings of `app.language`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LanguageSettings {
    pub language: LanguageChoice,
}

/// A number of a fixed list, refused outside it by the schema and the reading.
macro_rules! listed {
    ($name:ident, $list:expr, $default:expr, $doc:literal) => {
        #[doc = $doc]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(try_from = "u32", into = "u32")]
        pub struct $name(pub u32);

        impl Default for $name {
            fn default() -> $name {
                $name($default)
            }
        }

        impl TryFrom<u32> for $name {
            type Error = String;

            fn try_from(value: u32) -> Result<$name, String> {
                if $list.contains(&value) {
                    Ok($name(value))
                } else {
                    Err(format!("{value} is not one of {:?}", $list))
                }
            }
        }

        impl From<$name> for u32 {
            fn from(value: $name) -> u32 {
                value.0
            }
        }

        impl JsonSchema for $name {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed(stringify!($name))
            }

            fn json_schema(_: &mut SchemaGenerator) -> Schema {
                json_schema!({ "type": "integer", "enum": $list })
            }
        }
    };
}

listed!(
    MemoryMib,
    TILE_MEMORY_MIB,
    1024,
    "A Memory Cache size in MiB."
);
listed!(DiskGib, TILE_DISK_GIB, 4, "A Disk Cache size in GiB.");

/// The settings of `app.cache.memory`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemorySettings {
    /// The size in MiB; 0: Unlimited, up to half of the machine's memory.
    pub mib: MemoryMib,
}

/// The settings of `app.cache.disk`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DiskSettings {
    pub gib: DiskGib,
}

/// The Memory Cache of no size of its own: half of the machine's memory.
const UNLIMITED: u32 = 0;
/// The largest Memory Cache in MiB offered whatever the machine's memory.
const MEMORY_ALWAYS: u32 = 4096;
/// The default Memory Cache in MiB where Unlimited is not offered.
const MEMORY_DEFAULT: u32 = 1024;
/// What Unlimited leaves the tiles, in bytes, however much the kept stores hold: less would draw
/// the shown page again and again.
const TILES_LEAST: u64 = 1 << 30;

/// The Memory Cache choices on a machine of `memory` bytes, the largest last: the sizes
/// up to [`MEMORY_ALWAYS`]; a larger one under half of the memory; Unlimited where that half is
/// over [`MEMORY_ALWAYS`].
pub(crate) fn memory_offered(memory: Option<u64>) -> Vec<u32> {
    let half = memory.map_or(0, |bytes| bytes / 2);
    let under_half = |mib: u32| u64::from(mib) << 20 < half;
    (TILE_MEMORY_MIB.into_iter())
        .filter(|&mib| match mib {
            UNLIMITED => under_half(MEMORY_ALWAYS),
            size => size <= MEMORY_ALWAYS || under_half(size),
        })
        .collect()
}

/// The choice a stored `mib` works as on a machine of `memory` bytes: itself where it is offered,
/// else the largest offered; with none made, Unlimited where it is offered, else
/// [`MEMORY_DEFAULT`].
pub(crate) fn memory_choice(mib: u32, memory: Option<u64>) -> u32 {
    let offered = memory_offered(memory);
    match offered.last() {
        _ if offered.contains(&mib) => mib,
        Some(&largest) if mib != NO_TILE_MEMORY || largest == UNLIMITED => largest,
        _ => MEMORY_DEFAULT,
    }
}

/// The memory cache's bound in bytes for a stored `mib` on a machine of `memory` bytes; for
/// Unlimited, before the kept stores' share ([`Session::fit_tile_memory`]).
pub(crate) fn memory_bound(mib: u32, memory: Option<u64>) -> u64 {
    match memory_choice(mib, memory) {
        UNLIMITED => memory.map_or(0, |bytes| bytes / 2),
        size => u64::from(size) << 20,
    }
}

/// The bytes of a bound in GiB.
pub fn gib_bytes(gib: u32) -> u64 {
    u64::from(gib) << 30
}

impl Session {
    /// Changes the application settings by `set` in the start arrangement and every frame's,
    /// marked for the store when one changed.
    pub(crate) fn set_application(&mut self, set: impl Fn(&mut Arrangement)) {
        let mut changed = false;
        for arrangement in std::iter::once(&mut self.start)
            .chain(self.frames.values_mut().map(|frame| &mut frame.arrangement))
        {
            let before = arrangement.clone();
            set(arrangement);
            changed |= *arrangement != before;
        }
        self.changed |= changed;
        if changed {
            self.remake_methods();
        }
    }

    /// Changes the library of printing methods by `change` in the application settings.
    pub(crate) fn change_methods(&mut self, change: impl Fn(&mut Methods)) {
        self.set_application(|arrangement| {
            let mut methods = Methods::of(&arrangement.methods);
            change(&mut methods);
            arrangement.methods = methods.kept();
        });
    }

    /// What the mouse wheel does with `held`, the stored setting's.
    pub fn wheel_does(&self, held: WheelHeld) -> WheelDoes {
        let start = &self.start;
        let word = match held {
            WheelHeld::None => &start.wheel,
            WheelHeld::Shift => &start.wheel_shift,
            WheelHeld::Primary => &start.wheel_primary,
        };
        WheelDoes::of(word, held)
    }

    /// The text `message` with the primary modifier as the menus name it.
    pub(crate) fn with_primary(&self, message: &str) -> Text {
        Text::Message {
            key: TextKey::message(message),
            args: vec![("key", crate::keys::primary_name(self.platform).to_string())],
        }
    }

    /// The note of the Controls tab's rows of the wheel, one for the three: the Window shows
    /// its icon in the first of them.
    fn wheel_note(&self) -> Text {
        self.with_primary("settings-note-wheel")
    }

    /// The Controls tab's three rows of the wheel.
    fn wheel_rows(&self) -> Vec<Content> {
        WheelHeld::ALL
            .into_iter()
            .map(|held| {
                let label = match held {
                    WheelHeld::None => key("settings-wheel"),
                    WheelHeld::Shift => key("settings-wheel-shift"),
                    WheelHeld::Primary => self.with_primary("settings-wheel-primary"),
                };
                let options = held
                    .choices()
                    .iter()
                    .map(|does| {
                        let words = json!({ "held": held.name(), "does": does.name() });
                        let text = key(&format!("settings-wheel-{}", does.name()));
                        (text, invocation(APP_WHEEL, words))
                    })
                    .collect();
                let done = self.wheel_does(held);
                let chosen = held.choices().iter().position(|does| *does == done);
                let note = self.wheel_note();
                Content::Setting {
                    label: label.clone(),
                    control: Box::new(Content::Choice {
                        label,
                        options,
                        chosen,
                    }),
                    note: Some(match held {
                        WheelHeld::None => SettingNote::About(note),
                        WheelHeld::Shift | WheelHeld::Primary => SettingNote::Shared(note),
                    }),
                }
            })
            .collect()
    }

    /// Where a file opened from outside View opens, the stored setting's.
    pub fn files_in(&self) -> FilesIn {
        FilesIn::of(&self.start.files_in)
    }

    /// Where a file opened from View itself opens, the stored setting's.
    pub fn files_inside(&self) -> FilesInside {
        FilesInside::of(&self.start.files_inside)
    }

    /// What happens when another program changes the file of an open document, the stored setting's.
    pub fn file_changed(&self) -> FileChanged {
        FileChanged::of(&self.start.file_changed)
    }

    /// The View tab's row of [`Session::files_in`], after Units.
    fn files_row(&self) -> Content {
        let options = FilesIn::ALL.map(|files_in| {
            let text = key(&format!("settings-files-{}", files_in.name()));
            (text, invocation(APP_FILES, json!({ "in": files_in })))
        });
        let chosen = FilesIn::ALL.iter().position(|one| *one == self.files_in());
        setting(
            "settings-files",
            choice("settings-files", options.to_vec(), chosen),
            about("settings-note-files"),
        )
    }

    /// The View tab's row of [`Session::files_inside`], right under [`Session::files_row`].
    fn files_inside_row(&self) -> Content {
        let options = FilesInside::ALL.map(|files_inside| {
            let text = key(&format!("settings-files-inside-{}", files_inside.name()));
            (
                text,
                invocation(APP_FILES_INSIDE, json!({ "in": files_inside })),
            )
        });
        let chosen = FilesInside::ALL
            .iter()
            .position(|one| *one == self.files_inside());
        setting(
            "settings-files-inside",
            choice("settings-files-inside", options.to_vec(), chosen),
            about("settings-note-files-inside"),
        )
    }

    /// The View tab's row of [`Session::file_changed`], right under [`Session::files_inside_row`].
    fn changed_row(&self) -> Content {
        let options = FileChanged::ALL.map(|does| {
            let text = key(&format!("settings-changed-{}", does.name()));
            (text, invocation(APP_CHANGED, json!({ "do": does })))
        });
        let chosen = FileChanged::ALL
            .iter()
            .position(|one| *one == self.file_changed());
        setting(
            "settings-changed",
            choice("settings-changed", options.to_vec(), chosen),
            about("settings-note-changed"),
        )
    }

    /// The interface's language, the stored setting's.
    pub fn language(&self) -> Language {
        if self.start.language == LanguageChoice::Russian.tag() {
            Language::RUSSIAN
        } else {
            Language::ENGLISH
        }
    }

    /// The unit of the lengths shown, the stored setting's.
    pub fn units(&self) -> Units {
        Units::of(&self.start.units)
    }

    /// Where a click on the toolbar's units goes: between millimeters and inches, and from points
    /// to the last of the two in this run.
    pub fn units_turn(&self) -> Units {
        match self.units() {
            Units::Millimeters => Units::Inches,
            Units::Inches => Units::Millimeters,
            Units::Points => self.units_back,
        }
    }

    /// `view.units`: the setting and the unit of every open view.
    pub(crate) fn set_units(&mut self, unit: Units) {
        let before = self.units();
        if before != Units::Points {
            self.units_back = before;
        }
        self.set_application(|arrangement| arrangement.units = unit.short().to_string());
        for view in self.views.values_mut() {
            view.units = unit;
        }
    }

    /// Whether the disk store's thread has work in hand (a Clear, a new bound, writes): the
    /// Memory tab's in-use line may still change with no event of its own; so it may while another
    /// copy of the program has the cache's folder, which comes with none either.
    pub fn disk_settling(&self) -> bool {
        let store = self.cache.store();
        store.is_some_and(|store| store.busy() || store.shut())
    }

    /// The stored Piece Size.
    pub fn piece(&self) -> PieceSize {
        PieceSize::of(self.start.piece)
    }

    /// The place of the stored Piece Size among [`piece_options`].
    pub(crate) fn piece_chosen(&self) -> Option<usize> {
        PieceSize::ALL.iter().position(|size| *size == self.piece())
    }

    /// `app.piece`: the setting and the rule of every next call; the window it runs in draws
    /// its view again from scratch.
    pub(crate) fn set_piece(&mut self, window: Option<WindowId>, size: PieceSize) {
        self.call_rule = match size {
            PieceSize::Auto => CallRule::Measured,
            fixed => CallRule::Blocks(fixed.side()),
        };
        self.set_application(|arrangement| arrangement.piece = size.side());
        if let Some(window) = window {
            self.redraw(window);
        }
    }

    /// The stored setting "Line Weight in Drawings".
    pub fn line_width(&self) -> LineWidth {
        LineWidth::of(self.start.line_weight)
    }

    /// `app.lineweight`: the setting, and every window by it at once; one whose lines it changes
    /// draws its view again.
    pub(crate) fn choose_line_width(&mut self, width: LineWidth) {
        self.set_application(|arrangement| arrangement.line_weight = width.pixels());
        for window in self.windows.clone() {
            let Some(view) = self.views.get_mut(&window) else {
                continue;
            };
            let before = view.drawn().lines;
            view.line_width = width;
            if view.drawn().lines != before {
                self.draw_anew(window, |_| {});
            }
        }
    }

    /// The levels drawn ahead of a window are stopped and planned again at rest: they are known by
    /// their page and ppi alone, not by how they were drawn.
    pub(crate) fn forget_prepared(&mut self, window: WindowId) {
        self.stop_prepare(window);
        if let Some(view) = self.views.get_mut(&window) {
            view.prepare.done.clear();
        }
    }

    /// `app.prepare`: "Prepare on Open" stored and applied: `Open` for on, `Rest` for off.
    pub(crate) fn choose_prepare(&mut self, on: bool) {
        self.set_application(|arrangement| arrangement.prepare = on);
        self.set_prepare(if on {
            crate::Prepare::Open
        } else {
            crate::Prepare::Rest
        });
    }

    /// The stored setting "Ink Opacity".
    pub fn overlay_mode(&self) -> OverlayMode {
        OverlayMode::of(&self.start.overlay)
    }

    /// The rule the inks of a new window are read by.
    pub(crate) fn overlay(&self) -> Overlay {
        self.overlay_mode().overlay()
    }

    /// `app.overlay`: the setting, and every window by it at once; the pages being drawn in small by
    /// the other mode stop, and are asked by this one.
    pub(crate) fn choose_overlay(&mut self, mode: OverlayMode) {
        if mode != self.overlay_mode() {
            self.stop_thumbnails(|_, _| true);
        }
        self.set_application(|arrangement| arrangement.overlay = mode.name().to_string());
        self.spread_overlay();
    }

    /// Every window's inks read by the stored setting; a window they change in composes again, with
    /// no engine call.
    pub(crate) fn spread_overlay(&mut self) {
        let overlay = self.overlay();
        for window in self.windows.clone() {
            let before = self.shown_inks(window);
            if let Some(view) = self.views.get_mut(&window) {
                view.inks.overlay = overlay;
            }
            self.compose_if_shown_differs(window, &before);
        }
    }

    /// `app.process`: the setting, and every window's list by it at once.
    pub(crate) fn choose_process(&mut self, on: bool) {
        self.set_application(|arrangement| arrangement.process = on);
        self.spread_process();
    }

    /// Every window's inks listed again by the stored setting, from the information at hand: no
    /// reading and no engine call. A window composes again only where a choice of the person comes
    /// or goes with its ink.
    pub(crate) fn spread_process(&mut self) {
        for window in self.windows.clone() {
            let before = self.shown_inks(window);
            self.refresh_inks(window);
            self.compose_if_shown_differs(window, &before);
        }
    }

    /// A Piece Size redraw: the smoothing switch's restart, the shown image dropped, the
    /// window's kept composites dropped,
    /// and the window's lookups limited to the tiles it receives
    /// from now on; no cache is emptied.
    pub(crate) fn redraw(&mut self, window: WindowId) {
        self.restart_smoothing(window);
        if let Some(view) = self.views.get_mut(&window) {
            view.composites_kept.clear();
            view.shown = None;
            view.shown_key = None;
            view.shown_treatment = None;
            view.shown_quick = false;
            view.fresh = Some(HashSet::new());
            view.redraws += 1;
        }
    }

    /// `app.cache.memory`: the memory cache's bound, applied at once.
    pub(crate) fn set_tile_memory(&mut self, mib: u32) {
        self.set_application(|arrangement| arrangement.tile_memory_mib = mib);
        self.bound_tile_memory();
    }

    /// The memory cache bounded by the stored Memory Cache on this machine, or by its default: for
    /// a cache just set too.
    pub fn bound_tile_memory(&mut self) {
        let (mib, memory) = (self.start.tile_memory_mib, self.machine_memory);
        let bound = memory_bound(mib, memory);
        self.unlimited = (memory_choice(mib, memory) == UNLIMITED).then_some(bound);
        let bound = self.shared_bound(self.engine_held()).unwrap_or(bound);
        let dropped = self.cache.set_bound_later(bound);
        if !dropped.is_empty() {
            let off = dropped.len() > FREED_AT_ONCE;
            self.drop_and_reclaim(dropped, off);
        }
    }

    /// Under Unlimited, the tiles' bound beside the engine's stores holding `held`: they share
    /// the half of the memory, the tiles never under [`TILES_LEAST`].
    fn shared_bound(&self, held: u64) -> Option<u64> {
        let half = self.unlimited?;
        Some(half.saturating_sub(held).max(TILES_LEAST))
    }

    /// Gives the tiles their share of Unlimited ([`Session::shared_bound`]), at every poll. No
    /// reclaim follows the tiles let go: with a full cache that would be a purge at each poll, in
    /// the middle of the drawing, of memory the next tiles take again.
    pub(crate) fn fit_tile_memory(&self, held: u64) {
        if let Some(bound) = self.shared_bound(held)
            && self.cache.bound() != bound
        {
            self.cache.set_bound(bound);
        }
    }

    /// The contents of the documents left out of `shown`, but for one another document has.
    pub(crate) fn closed_contents(&self, shown: &[crate::DocumentId]) -> HashSet<[u8; 32]> {
        let hashes = |kept: bool| -> HashSet<[u8; 32]> {
            (self.documents.iter())
                .filter(|(id, _)| shown.contains(id) == kept)
                .map(|(_, open)| open.document.hash())
                .collect()
        };
        &hashes(false) - &hashes(true)
    }

    /// The memory cache lets go of the documents left out of `shown`, but for one whose
    /// content another document has; the disk store keeps their tiles.
    pub(crate) fn forget_tiles(&self, shown: &[crate::DocumentId]) -> Vec<Dropped> {
        (self.closed_contents(shown).iter())
            .map(|hash| self.cache.forget_later(hash))
            .collect()
    }

    /// `app.cache.free`: whether a closed document's tiles leave the memory cache. Turned on, it
    /// lets go at once of the tiles of the documents closed while it was off.
    pub(crate) fn set_free_on_close(&mut self, on: bool) {
        self.set_application(|arrangement| arrangement.free_on_close = on);
        if !on {
            return;
        }
        let open = self.open_contents();
        let dropped: Vec<Dropped> = (std::mem::take(&mut self.closed_kept).difference(&open))
            .map(|hash| self.cache.forget_later(hash))
            .collect();
        let tiles: usize = dropped.iter().map(Dropped::len).sum();
        if tiles > 0 {
            self.drop_and_reclaim(dropped, tiles > FREED_AT_ONCE);
        }
    }

    /// The contents of the open documents.
    fn open_contents(&self) -> HashSet<[u8; 32]> {
        (self.documents.values())
            .map(|open| open.document.hash())
            .collect()
    }

    /// `app.cache.free.disk`: whether a closed document's tiles leave the disk store. Turned on, it
    /// deletes at once those of every file not open now.
    pub(crate) fn set_free_disk_on_close(&mut self, on: bool) {
        self.set_application(|arrangement| arrangement.free_disk_on_close = on);
        self.keep_open_tiles();
    }

    /// `app.cache.disk.location`. A place next to the files is for the next opening, on any
    /// computer: choosing one keeps the tiles of closed documents.
    pub(crate) fn set_cache_in(&mut self, place: CacheIn) {
        self.set_application(|arrangement| {
            arrangement.tile_disk_place = place.name().to_string();
            if place != CacheIn::System {
                arrangement.free_disk_on_close = false;
            }
        });
        self.keep_open_tiles();
    }

    /// Tells the disk store which documents are open, where their tiles are written and whether the others' tiles go: at each
    /// change of any of it, the store itself included.
    pub(crate) fn keep_open_tiles(&self) {
        if let Some(store) = self.cache.store() {
            let open = self.documents.values();
            let open = open.map(|open| (open.document.hash(), open.beside.clone()));
            let place = match CacheIn::of(&self.start.tile_disk_place) {
                CacheIn::System => DiskPlace::System,
                CacheIn::Beside => DiskPlace::Beside,
                CacheIn::Both => DiskPlace::Both,
            };
            store.keep(open.collect(), place, self.start.free_disk_on_close);
        }
    }

    /// `app.cache.disk`: the disk store's bound, applied at once by its thread.
    pub(crate) fn set_tile_disk(&mut self, gib: u32) {
        self.set_application(|arrangement| arrangement.tile_disk_gib = gib);
        if let Some(store) = self.cache.store() {
            store.set_bound(gib_bytes(gib));
        }
    }

    /// `app.cache.clear`: drops every tile no window holds from memory and every file of the
    /// disk store; what the windows show stays. The levels drawn ahead went with the
    /// files: each window's are stopped and drawn again at rest, as its map is, each
    /// document's disk shares, the level's, the ring's and the map's, counted from nothing.
    pub(crate) fn clear_tile_caches(&mut self) {
        let dropped = self.cache.trim_later();
        let off = dropped.len() > FREED_AT_ONCE;
        self.drop_and_reclaim(dropped, off);
        if let Some(store) = self.cache.store() {
            store.clear();
        }
        for window in self.windows.clone() {
            self.forget_prepared(window);
        }
        self.stop_maps();
        for open in self.documents.values_mut() {
            (open.prepare_bytes, open.prepare_capped) = (0, false);
            (open.around_bytes, open.around_capped) = (0, false);
            (open.map_bytes, open.map_capped) = (0, false);
        }
    }
}

/// The settings of `app.settings`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TabSettings {
    /// The tab to show: `view`, `log`, `memory`, `methods`, `extensions`, or the id of a page of an
    /// extension's settings, for one on the Color tab that tab; `language` is the top of `view`. Left
    /// out, the window opens on its first and keeps the one it shows.
    #[serde(default)]
    pub tab: Option<String>,
}

/// `app.settings`: no MCP tool, a window means nothing to an MCP client.
struct ShowSettings;

impl Command for ShowSettings {
    type Settings = TabSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        // Its macOS place, after About; off macOS `menu.rs` puts it in Edit.
        Spec::new(APP_SETTINGS)
            .menu(MenuPlace::new(MenuId::Application, 1, 0))
            .chord(Chord::new(Mods::PRIMARY, Key::Comma))
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: TabSettings) -> Result<NoOutput, Error> {
        let session = cx.session();
        let tab = (settings.tab.as_deref())
            .map(|id| session.settings_tab(id))
            .transpose()?;
        // The keys, once a tab of their own, are a part of Controls.
        if settings.tab.as_deref() == Some(SHORTCUTS) {
            session.set_controls_mouse(false);
        }
        session.asked_settings(tab);
        cx.request(WindowRequest::Show(AppWindow::Settings));
        Ok(NoOutput {})
    }
}

/// `app.extensions`: right after Settings… (its macOS place; off macOS `menu.rs` puts it in Edit
/// after Settings…). Not offered to MCP, since it opens a window.
struct ShowExtensions;

impl Command for ShowExtensions {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_EXTENSIONS).menu(MenuPlace::new(MenuId::Application, 1, 1))
    }

    fn run(&self, cx: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
        cx.session().asked_settings(Some(SettingsTab::Extensions));
        cx.request(WindowRequest::Show(AppWindow::Settings));
        Ok(NoOutput {})
    }
}

/// The settings of `app.extension`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExtensionSettings {
    /// The extension's id.
    pub id: String,
    pub on: bool,
}

/// `app.extension`: an application setting, as `app.language` is; not offered to MCP.
struct SwitchExtension;

impl Command for SwitchExtension {
    type Settings = ExtensionSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_EXTENSION)
    }

    fn run(&self, cx: &mut RunContext<'_>, s: ExtensionSettings) -> Result<NoOutput, Error> {
        for asked in cx.session().set_extension(&s.id, s.on)? {
            cx.request(asked);
        }
        Ok(NoOutput {})
    }
}

impl Session {
    /// Switches the extension `id` on or off for every window and the next start. Off, its
    /// tool in hand gives way to the Hand, its quality control tool on in a window goes off and
    /// its work ends ([`Session::extension_ended`]), which gives what the windows are asked for.
    /// Refuses an id [`Session::switchable`] does not know (`command.settings`) and one that cannot
    /// be used now, whose switch stays as the user left it.
    pub(crate) fn set_extension(
        &mut self,
        id: &str,
        on: bool,
    ) -> Result<Vec<WindowRequest>, Error> {
        if !self.switchable(id) {
            return Err(Error::new("command.settings")
                .arg("id", APP_EXTENSION.as_str())
                .arg("reason", format!("no extension “{id}” to switch")));
        }
        if self.unavailable(id).is_some() {
            return Err(self.off_error(id));
        }
        Ok(self.turned(id, on, |session| {
            session.set_application(|a| {
                if on {
                    a.extensions.remove(id);
                } else {
                    a.extensions.insert(id.to_string(), false);
                }
            });
        }))
    }

    /// The extension `id` goes on or off by `change`, which makes
    /// [`Session::extension_on`] answer so: the one path of its switch and of one that cannot be
    /// used any more or can again. Gives what the windows are asked for.
    pub(crate) fn turned(
        &mut self,
        id: &str,
        on: bool,
        change: impl FnOnce(&mut Session),
    ) -> Vec<WindowRequest> {
        let asked = match on {
            true => Vec::new(),
            false => self.extension_ended(id),
        };
        change(self);
        self.tell_switches();
        self.remake_shortcuts();
        self.switch_reader(id);
        if !on {
            let ids = self.ids_of(id);
            self.give_way(|of| ids.contains(of));
        }
        asked
    }

    /// The tools and quality control tools `gone`, by id, give way in every window: a tool in the
    /// hand to the Hand, a quality control tool goes off.
    pub(crate) fn give_way(&mut self, gone: impl Fn(&str) -> bool) {
        for row in self.rows() {
            let Some(shown) = self.row_shown(row) else {
                continue;
            };
            let tabs = self.row_tabs(row).to_vec();
            if self.tool(shown).is_some_and(&gone) {
                let _ = self.pick_tool(shown, crate::viewing::HAND);
                for tab in tabs.iter().filter(|tab| **tab != shown) {
                    self.clear_frame(*tab);
                }
            }
            // The row's own first: the tab shown may have it off by its mode.
            let off = |check: Option<&'static str>| check.is_some_and(&gone);
            let hand = off(self.hand(shown).and_then(|hand| hand.check));
            let of = |tab: &WindowId| off(self.view(*tab).and_then(|view| view.check));
            let ends: Vec<_> = tabs.into_iter().filter(of).collect();
            if hand && let Some(hand) = self.hand_mut(shown) {
                hand.check = None;
            }
            for tab in ends {
                self.set_check(tab, None);
                self.sync_over(tab);
            }
        }
    }

    /// The windows once the switch of the extension `id` is told: on, a message that it is off goes
    /// from every one, whatever it shows. The rest is of the files it reads.
    /// Off, the reader's instances go, those drawing
    /// as their calls end, and what is drawn stays; on, a view refused for it draws again, and what
    /// was searched in vain is searched ([`Session::searched_anew`]).
    fn switch_reader(&mut self, id: &str) {
        let on = self.extension_on(id);
        let off = |error: &Error| error.of_one_off() && error.get("id") == Some(id);
        for window in self.windows.clone() {
            let Some(view) = self.views.get_mut(&window) else {
                continue;
            };
            view.message.take_if(|error| on && off(error));
            let open = view.document.and_then(|id| self.documents.get(&id));
            let Some(file) = open.and_then(|open| open.document.format()) else {
                continue;
            };
            if file.extension() != id {
                continue;
            }
            file.release();
            view.ground.refused = None;
            if matches!(&view.state, crate::DrawState::Refused(error) if off(error)) {
                super::resume(view);
            }
            if on {
                self.searched_anew(window);
            }
        }
    }

    /// Whether the switch acts on `id`: a registered guest's id; of the built-in extensions,
    /// whose guests every program registers, those not left out.
    /// "view", the core's owner, is no extension, so nothing switches the core off.
    pub(crate) fn switchable(&self, id: &str) -> bool {
        let built_in = |id: &str| crate::BUILT_IN.iter().any(|extension| extension.id == id);
        self.guest(id).is_some() || (built_in(id) && !self.left_out(id))
    }

    /// The guest registered as `id`.
    pub(crate) fn guest(&self, id: &str) -> Option<&Arc<Hosted>> {
        self.listing.guests.iter().find(|guest| guest.id() == id)
    }

    /// The built-in extension `id` was left out of the program and no guest stands in its place
    /// ([`crate::ViewWithout`]).
    pub(crate) fn left_out(&self, id: &str) -> bool {
        self.listing.left_out.contains(&id) && self.guest(id).is_none()
    }

    fn asked_settings(&mut self, tab: Option<SettingsTab>) {
        self.settings_asked = (self.settings_asked.0 + 1, tab);
    }

    /// How many times `app.settings` or `app.extensions` showed the Settings window, and the tab
    /// the last asked for: a window that has not seen this count shows that tab.
    pub fn settings_asked(&self) -> (u64, Option<SettingsTab>) {
        self.settings_asked
    }

    /// Whether the tab Controls shows the mouse's part, not the keyboard's, which it opens with. It
    /// is kept while the program runs and not stored.
    pub fn controls_mouse(&self) -> bool {
        self.controls_mouse
    }

    /// The part of the tab Controls chosen: the mouse's where `mouse`.
    pub fn set_controls_mouse(&mut self, mouse: bool) {
        self.controls_mouse = mouse;
    }

    /// The tab the Settings window shows, View's own too; none while it is closed.
    pub fn settings_shown(&self) -> Option<SettingsTab> {
        self.settings_shown
    }

    /// The Window's way to say which tab its Settings window shows, none once that is closed; what
    /// an attendant is told of it ([`crate::News::SettingsTab`]) follows from it.
    pub fn set_settings_shown(&mut self, tab: Option<SettingsTab>) {
        self.settings_shown = tab;
        if tab.is_none() {
            self.put_keys_note_away();
        }
    }

    /// The page shown of the extension `id`; the one it has on the Color tab while that tab shows,
    /// with rows of it or none.
    pub(crate) fn shown_tab_of(&self, id: &str) -> Option<&'static str> {
        let shown = self.settings_shown?;
        let shows = |tab: &&GuestTab| tab.shown_as() == shown;
        Some(self.guest(id)?.tabs().iter().find(shows)?.id)
    }

    /// The Settings window's row of tabs with their titles: View's own, then those that ask to stand
    /// there ([`SettingsPlace::Tab`]) of the extensions that are on, in the order they registered. One
    /// stopped keeps its tab: there the user reads why.
    pub fn settings_tabs(&self) -> Vec<(SettingsTab, Text)> {
        let own = self.own_tabs().map(|tab| (tab, tab.title()));
        let on = (self.listing.guests.iter()).filter(|guest| self.extension_on(guest.id()));
        let modules = on.flat_map(|guest| {
            (guest.tabs().iter())
                .filter(|tab| tab.place == SettingsPlace::Tab)
                .map(|tab| (SettingsTab::Module(tab.id), tab.title.clone()))
        });
        own.chain(modules).collect()
    }

    /// The pages of settings behind the buttons of the Extensions tab, in the order their extensions
    /// registered; those of an extension that is off or cannot be used too, which do not show.
    pub fn settings_pages(&self) -> Vec<SettingsPage> {
        (self.listing.guests.iter())
            .flat_map(|guest| {
                let on = self.extension_on(guest.id());
                let behind = |tab: &&GuestTab| tab.place == SettingsPlace::Page;
                (guest.tabs().iter().filter(behind)).map(move |tab| SettingsPage {
                    tab: SettingsTab::Module(tab.id),
                    extension: guest.id(),
                    name: Text::Key(TextKey::message(&guest.about().name)),
                    on,
                })
            })
            .collect()
    }

    /// View's own tabs; the updates' only with a source of them.
    fn own_tabs(&self) -> impl Iterator<Item = SettingsTab> {
        let updates = self.has_updates();
        SettingsTab::ALL.into_iter().flat_map(move |tab| {
            let after = (updates && tab == SettingsTab::Log).then_some(SettingsTab::Updates);
            [Some(tab), after].into_iter().flatten()
        })
    }

    /// The tab `id`, as `app.settings` asks for it: refused where there is none
    /// (`command.settings`), or while its extension is off or cannot be used.
    fn settings_tab(&self, id: &str) -> Result<SettingsTab, Error> {
        if let Some(own) = self.own_tabs().find(|tab| tab.id() == id) {
            return Ok(own);
        }
        let Some((tab, guest)) = self.asked_tab(id) else {
            return Err(Error::new("command.settings")
                .arg("id", APP_SETTINGS.as_str())
                .arg("reason", format!("no tab “{id}”")));
        };
        match guest {
            Some(guest) if !self.extension_on(guest.id()) => Err(self.off_error(guest.id())),
            _ => Ok(tab),
        }
    }

    /// The tab `id` whether it can be shown or not, with the guest it is of; one of View's own has
    /// none, but the Color tab asked for by the page a guest has on it. The language, a tab of its
    /// own once, is the first row of View; the keys, once the tab Shortcuts, stand on Controls.
    fn asked_tab(&self, id: &str) -> Option<(SettingsTab, Option<&Arc<Hosted>>)> {
        if let Some(own) = (SettingsTab::ALL.into_iter()).find(|tab| tab.id() == id) {
            return Some((own, None));
        }
        if id == LANGUAGE {
            return Some((SettingsTab::View, None));
        }
        if id == SHORTCUTS {
            return Some((SettingsTab::Controls, None));
        }
        let (guest, tab) = self.tab_guest(id)?;
        Some((tab.shown_as(), Some(guest)))
    }

    /// The guest whose tab `id` is, with the tab.
    fn tab_guest(&self, id: &str) -> Option<(&Arc<Hosted>, &GuestTab)> {
        (self.listing.guests.iter()).find_map(|guest| {
            let own = guest.tabs().iter().find(|tab| tab.id == id)?;
            Some((guest, own))
        })
    }

    /// The rows the extensions that are on have on the Color tab ([`SettingsPlace::Color`]), in the
    /// order they registered.
    fn guests_color_rows(&self) -> impl Iterator<Item = Content> {
        let on = (self.listing.guests.iter()).filter(|guest| self.extension_on(guest.id()));
        on.flat_map(|guest| {
            let own = guest
                .tabs()
                .iter()
                .filter(|tab| tab.place == SettingsPlace::Color);
            own.flat_map(|tab| guest.color_rows(self, tab.id))
        })
    }

    /// The registrar's way, with its points: each extension's icon, the guests, the refused,
    /// the built-in extensions left out and who says what cannot be used.
    pub(crate) fn set_listing(
        &mut self,
        icons: HashMap<&'static str, Icon>,
        guests: Vec<Arc<Hosted>>,
        refused: Vec<Refused>,
        left_out: &'static [&'static str],
        availability: Option<crate::availability::Provider>,
    ) {
        self.listing = Listing {
            lacking: Lacking::default(),
            icons,
            titles: HashMap::new(),
            guests,
            refused,
            left_out,
        };
        self.set_availability(availability);
        self.tell_switches();
    }

    /// The words of the titles, English and Russian, of what a program may leave gray.
    pub(crate) fn set_titles(&mut self, titles: HashMap<&'static str, [String; 2]>) {
        self.listing.titles = titles;
    }

    /// Tells each guest its switch, which the jobs of its formats' readers look at.
    ///
    pub(crate) fn tell_switches(&self) {
        for guest in &self.listing.guests {
            let id = guest.id();
            guest.set_off((!self.extension_on(id)).then(|| self.off_error(id)));
        }
    }

    /// The Extensions tab: the note, then a row of name and switch and a row of what it
    /// does for each built-in extension registered, in the palette's order, a module's in the place
    /// of the one it stands for; then a module's others in the order they registered, then what the
    /// program lacks; under "Other extensions", only when there is one, each outside extension
    /// registered, then each refused. The first row ends with the buttons of the extension's pages of
    /// settings, if it has any ([`Session::page_buttons`]). A part of an extension has no row. What
    /// cannot be used says why in place of what it does, over the buttons of its actions. Under the
    /// two rows of one that is on stands why the program leaves parts of it gray
    /// ([`Session::gray_rows`]).
    fn extensions_content(&self) -> Vec<Content> {
        let mut list = Vec::new();
        let icon = |id: &str| self.listing.icons.get(id).copied().unwrap_or(Icon::NONE);
        let rows = |id: &str, name: Text, credit: String, about: Text| {
            if let Some(why) = self.unavailable(id) {
                let switch = RowSwitch::Disabled(false);
                let mut rows =
                    self.extension_rows(id, icon(id), name, credit, why.reason.clone(), switch);
                rows.extend(self.action_rows(why));
                return rows;
            }
            let line = self.stopped(id).unwrap_or(about);
            let switch = RowSwitch::At(self.extension_on(id));
            let mut rows = self.extension_rows(id, icon(id), name, credit, line, switch);
            if let Some(Content::Row { items, .. }) = rows.first_mut() {
                items.extend(self.page_buttons(id));
            }
            if self.extension_on(id) {
                rows.extend(self.grays_told(id).flat_map(|group| self.gray_rows(group)));
            }
            rows
        };
        // A module's extension, or one from outside, whose credit names its version.
        let of_module = |guest: &Hosted| {
            let about = guest.about();
            let text = |id: &str| Text::Key(TextKey::message(id));
            let version = match guest.origin() {
                Origin::Outside => format!("  ·  {}", about.version),
                Origin::BuiltIn | Origin::Module => String::new(),
            };
            let credit = format!("{version}  ·  {}", about.author);
            rows(guest.id(), text(&about.name), credit, text(&about.about))
        };
        let module = |guest: &&Arc<Hosted>| guest.origin() == Origin::Module;
        for extension in &crate::BUILT_IN {
            if !self.switchable(extension.id) {
                continue;
            }
            if let Some(guest) = self.guest(extension.id).filter(module) {
                list.extend(of_module(guest));
                continue;
            }
            let [name, about] = [extension.title, extension.about].map(key);
            let credit = format!("  ·  {VIEW_AUTHOR}");
            list.extend(rows(extension.id, name, credit, about));
        }
        let own = |guest: &&Arc<Hosted>| crate::BUILT_IN.iter().any(|own| own.id == guest.id());
        for guest in (self.listing.guests.iter()).filter(|guest| module(guest) && !own(guest)) {
            list.extend(of_module(guest));
        }
        for absent in &self.listing.lacking.absent {
            list.extend(self.extension_rows(
                &absent.id,
                icon(&absent.id),
                absent.name.clone(),
                format!("  ·  {}", absent.author),
                absent.why.reason.clone(),
                RowSwitch::Absent,
            ));
            list.extend(self.action_rows(&absent.why));
        }
        let mut others = Vec::new();
        let outside =
            (self.listing.guests.iter()).filter(|guest| guest.origin() == Origin::Outside);
        for guest in outside {
            others.extend(of_module(guest));
        }
        for refused in &self.listing.refused {
            let credit = [refused.version.as_deref(), refused.author.as_deref()]
                .into_iter()
                .flatten()
                .map(|part| format!("  ·  {part}"))
                .collect();
            // Its name is a foreign word, which may be another extension's id: no icon by it.
            others.extend(self.extension_rows(
                &refused.name,
                Icon::NONE,
                Text::Plain(refused.name.clone()),
                credit,
                refused.reason.clone(),
                RowSwitch::Disabled(false),
            ));
        }
        if !others.is_empty() {
            list.push(Content::Part {
                text: key("settings-extensions-other"),
                mark: None,
            });
            list.extend(others);
        }
        vec![
            Content::Note(key("settings-note-extensions")),
            Content::List(list),
        ]
    }

    /// Why a group of an extension's commands and tools stands gray ([`crate::Gray`]): their names on a
    /// dimmed line, one alike once and none where it is all the extension has, then the reason and
    /// the buttons of its actions.
    fn gray_rows(&self, group: &crate::Gray) -> Vec<Content> {
        let Some(why) = &group.why else {
            return Vec::new();
        };
        let russian = self.language() == Language::RUSSIAN;
        let mut told = std::collections::BTreeSet::new();
        let mut names: Vec<Text> = Vec::new();
        for id in group.ids.iter().flatten() {
            let words = (self.listing.titles.get(id)).map_or(*id, |[en, ru]| match russian {
                true => ru.as_str(),
                false => en.as_str(),
            });
            if !told.insert(words) {
                continue;
            }
            let title = if self.tools.contains(id) {
                TextKey::tool_title(id)
            } else if self.checks.iter().any(|check| check.spec().id == *id) {
                TextKey::check_title(id)
            } else {
                TextKey::command_title(crate::CommandId::new(id))
            };
            if !names.is_empty() {
                names.push(Text::Plain(", ".to_string()));
            }
            names.push(Text::Key(title));
        }
        let line = |text: Text, dimmed| tab_row(vec![blank_mark(), Content::Label(text)], dimmed);
        let mut rows = Vec::new();
        if !names.is_empty() {
            rows.push(line(Text::Join(names), true));
        }
        rows.push(line(why.reason.clone(), false));
        rows.extend(self.action_rows(why));
        rows
    }

    /// The buttons of the pages of settings of the extension `id`, dimmed while it is off: "Settings…"
    /// for the only one, the page's title for each of more. One that is a tab of the window has none;
    /// one on the Color tab has it whatever the extension answers now.
    fn page_buttons(&self, id: &str) -> Vec<Content> {
        let Some(guest) = self.guest(id) else {
            return Vec::new();
        };
        let pages: Vec<_> = (guest.tabs().iter())
            .filter(|tab| tab.place != SettingsPlace::Tab)
            .collect();
        let only = pages.len() == 1;
        (pages.into_iter())
            .map(|page| Content::Button {
                label: match only {
                    true => Text::Key(TextKey::command_title(APP_SETTINGS)),
                    false => page.title.clone(),
                },
                run: invocation(APP_SETTINGS, json!({ "tab": page.id })),
                enabled: self.extension_on(id),
                tip: None,
            })
            .collect()
    }

    /// The buttons under a row of the Extensions tab, on one line: what the user may do about it.
    /// Where the extension a button leads to is off, unavailable or stopped it is dimmed, over what
    /// that one refuses by: the extension of its command, or of the tab `app.settings` opens. One
    /// whose command is gray ([`Session::gray`]) is dimmed with no words of its own. The
    /// reasons stand under the line in the buttons' order, one alike written once.
    fn action_rows(&self, why: &crate::Unavailable) -> Vec<Content> {
        let mut buttons = vec![blank_mark()];
        let mut reasons = Vec::new();
        for action in why.action.iter().chain(&why.more) {
            let leads_to = if action.run.id == APP_SETTINGS.as_str() {
                serde_json::from_value(action.run.settings.clone())
                    .ok()
                    .and_then(|TabSettings { tab }| self.asked_tab(&tab?)?.1)
            } else {
                (self.owner(&action.run.id)).and_then(|id| self.guest(id))
            };
            let gray = self.gray(&action.run.id);
            let refusal = (leads_to.filter(|_| !gray)).and_then(|guest| guest.refusal());
            buttons.push(Content::Button {
                label: action.label.clone(),
                run: action.run.clone(),
                enabled: refusal.is_none() && !gray,
                tip: None,
            });
            if let Some(error) = refusal {
                let key = TextKey::error(error.code);
                let args = error.args;
                let reason = Text::Message { key, args };
                if !reasons.contains(&reason) {
                    reasons.push(reason);
                }
            }
        }
        if buttons.len() == 1 {
            return Vec::new();
        }
        let reasons = (reasons.into_iter())
            .map(|reason| tab_row(vec![blank_mark(), Content::Label(reason)], false));
        (std::iter::once(tab_row(buttons, false)).chain(reasons)).collect()
    }

    /// That the guest `id` is stopped for the session, what may be lost and the reason.
    pub(crate) fn stopped(&self, id: &str) -> Option<Text> {
        let guest = self.guest(id)?;
        Some(Text::Message {
            key: TextKey::message("settings-extension-stopped"),
            args: vec![("reason", guest.stopped()?)],
        })
    }

    /// An extension's two rows: its `icon`, its switch named by its name and `credit`; under
    /// them `line`, what it does or why it cannot run, its first row dimmed then.
    fn extension_rows(
        &self,
        id: &str,
        icon: Icon,
        name: Text,
        credit: String,
        line: Text,
        switch: RowSwitch,
    ) -> Vec<Content> {
        let label = Text::Join(vec![name.clone(), Text::Plain(credit)]);
        let named = match switch {
            RowSwitch::Absent => Content::Label(label),
            RowSwitch::At(on) | RowSwitch::Disabled(on) => Content::Toggle {
                label,
                on,
                run: invocation(APP_EXTENSION, json!({ "id": id, "on": !on })),
                enabled: matches!(switch, RowSwitch::At(_)),
                hint: None,
            },
        };
        let dimmed = !matches!(switch, RowSwitch::At(_));
        vec![
            tab_row(
                vec![
                    Content::Mark {
                        icon,
                        label: name,
                        level: Level::Note,
                    },
                    named,
                ],
                dimmed,
            ),
            tab_row(vec![blank_mark(), Content::Label(line)], false),
        ]
    }
}

/// The switch of a row of the Extensions tab.
#[derive(Clone, Copy)]
enum RowSwitch {
    /// It works, on or off.
    At(bool),
    /// Disabled: the extension cannot run, and its box is empty whatever the user's choice, which
    /// stays.
    Disabled(bool),
    /// None: the program does not have the extension.
    Absent,
}

/// A row of the Extensions tab.
fn tab_row(items: Vec<Content>, dimmed: bool) -> Content {
    Content::Row {
        items,
        selected: false,
        dimmed,
        tooltip: None,
        run: None,
        context: None,
        tree: None,
        hover: None,
        stop: None,
    }
}

/// The room of an icon in a row under one with an icon.
fn blank_mark() -> Content {
    Content::Mark {
        icon: Icon::NONE,
        label: Text::Plain(String::new()),
        level: Level::Note,
    }
}

/// Who made a built-in extension.
const VIEW_AUTHOR: &str = "ifPDF View";

/// What the Extensions tab lists beside [`crate::BUILT_IN`].
#[derive(Clone, Default)]
pub(crate) struct Listing {
    /// Each extension's icon: its first tool's, else its first quality control tool's.
    icons: HashMap<&'static str, Icon>,
    /// The words of the titles of what may stand gray, by id, in English and in Russian
    /// ([`Session::gray_rows`]).
    titles: HashMap<&'static str, [String; 2]>,
    /// The registered guests; an outside one is a row of "Other extensions".
    pub(crate) guests: Vec<Arc<Hosted>>,
    /// The signed folders the loader refused.
    refused: Vec<Refused>,
    /// The built-in extensions left out of the program ([`crate::ViewWithout`]).
    pub(crate) left_out: &'static [&'static str],
    /// What the extensions not of View's lack now ([`crate::Availability`]).
    pub(crate) lacking: Lacking,
}

/// A signed extension that cannot run, named by its manifest or, where that is not trusted
/// or not read, by its folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Refused {
    pub name: String,
    pub version: Option<String>,
    pub author: Option<String>,
    /// Why it cannot run.
    pub reason: Text,
}

/// `app.piece`.
struct Piece;

impl Command for Piece {
    type Settings = PieceSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_PIECE)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: PieceSettings) -> Result<NoOutput, Error> {
        let window = cx.window();
        cx.session().set_piece(window, settings.size);
        Ok(NoOutput {})
    }
}

/// `app.prepare`.
struct PrepareOnOpen;

impl Command for PrepareOnOpen {
    type Settings = PrepareSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_PREPARE)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: PrepareSettings) -> Result<NoOutput, Error> {
        cx.session().choose_prepare(settings.on);
        Ok(NoOutput {})
    }
}

/// `app.process`.
struct ProcessInks;

impl Command for ProcessInks {
    type Settings = ProcessSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_PROCESS)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: ProcessSettings) -> Result<NoOutput, Error> {
        cx.session().choose_process(settings.on);
        Ok(NoOutput {})
    }
}

/// `app.overlay`.
struct InkOpacity;

impl Command for InkOpacity {
    type Settings = OverlaySettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_OVERLAY)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: OverlaySettings) -> Result<NoOutput, Error> {
        cx.session().choose_overlay(settings.mode);
        Ok(NoOutput {})
    }
}

/// `app.lineweight`.
struct DrawingLineWeight;

impl Command for DrawingLineWeight {
    type Settings = LineWeightSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_LINEWEIGHT)
    }

    fn run(
        &self,
        cx: &mut RunContext<'_>,
        settings: LineWeightSettings,
    ) -> Result<NoOutput, Error> {
        cx.session().choose_line_width(settings.width);
        Ok(NoOutput {})
    }
}

/// `app.language`.
struct SetLanguage;

impl Command for SetLanguage {
    type Settings = LanguageSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_LANGUAGE)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: LanguageSettings) -> Result<NoOutput, Error> {
        let tag = settings.language.tag();
        cx.session()
            .set_application(|arrangement| arrangement.language = tag.to_string());
        Ok(NoOutput {})
    }
}

/// `app.cache.memory`.
struct CacheMemory;

impl Command for CacheMemory {
    type Settings = MemorySettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_CACHE_MEMORY)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: MemorySettings) -> Result<NoOutput, Error> {
        cx.session().set_tile_memory(settings.mib.0);
        Ok(NoOutput {})
    }
}

/// `app.cache.disk`.
struct CacheDisk;

impl Command for CacheDisk {
    type Settings = DiskSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_CACHE_DISK)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: DiskSettings) -> Result<NoOutput, Error> {
        cx.session().set_tile_disk(settings.gib.0);
        Ok(NoOutput {})
    }
}

/// `app.cache.disk.location`.
struct CacheDiskLocation;

impl Command for CacheDiskLocation {
    type Settings = CacheInSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_CACHE_DISK_LOCATION)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: CacheInSettings) -> Result<NoOutput, Error> {
        cx.session().set_cache_in(settings.cache_in);
        Ok(NoOutput {})
    }
}

/// `app.wheel`.
struct Wheel;

impl Command for Wheel {
    type Settings = WheelSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_WHEEL)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: WheelSettings) -> Result<NoOutput, Error> {
        if !settings.held.choices().contains(&settings.does) {
            return Err(Error::new("command.settings")
                .arg("id", APP_WHEEL.as_str())
                .arg("reason", "a choice of the row"));
        }
        let word = settings.does.name().to_string();
        cx.session().set_application(|arrangement| {
            let row = match settings.held {
                WheelHeld::None => &mut arrangement.wheel,
                WheelHeld::Shift => &mut arrangement.wheel_shift,
                WheelHeld::Primary => &mut arrangement.wheel_primary,
            };
            row.clone_from(&word);
        });
        Ok(NoOutput {})
    }
}

/// `app.files`.
struct OpenFilesIn;

impl Command for OpenFilesIn {
    type Settings = FilesSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_FILES)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: FilesSettings) -> Result<NoOutput, Error> {
        let word = settings.files_in.name().to_string();
        cx.session()
            .set_application(|arrangement| arrangement.files_in.clone_from(&word));
        Ok(NoOutput {})
    }
}

/// `app.files.inside`.
struct OpenFilesInside;

impl Command for OpenFilesInside {
    type Settings = FilesInsideSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_FILES_INSIDE)
    }

    fn run(
        &self,
        cx: &mut RunContext<'_>,
        settings: FilesInsideSettings,
    ) -> Result<NoOutput, Error> {
        let word = settings.files_inside.name().to_string();
        cx.session()
            .set_application(|arrangement| arrangement.files_inside.clone_from(&word));
        Ok(NoOutput {})
    }
}

/// `app.changed`. A switch to reloading at once brings what a strip stands for.
struct WhenFileChanges;

impl Command for WhenFileChanges {
    type Settings = ChangedSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_CHANGED)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: ChangedSettings) -> Result<NoOutput, Error> {
        let word = settings.does.name().to_string();
        cx.session()
            .set_application(|arrangement| arrangement.file_changed.clone_from(&word));
        if settings.does == FileChanged::Reload {
            cx.session().reload_what_stands();
        }
        Ok(NoOutput {})
    }
}

/// `app.method.add`: refused where no extension opens the library ([`Session::methods_open`]); a
/// name not entered is none either way.
struct AddMethod;

impl Command for AddMethod {
    type Settings = AddMethodSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_METHOD_ADD)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: AddMethodSettings) -> Result<NoOutput, Error> {
        if settings.entered {
            if !cx.session().methods_open() {
                return Err(Error::new("method.refused"));
            }
            cx.session()
                .change_methods(|methods| methods.add(&settings.name));
        }
        Ok(NoOutput {})
    }
}

/// `app.method.kind`: where no extension opens the library ([`Session::methods_open`]), what is set
/// is put back to Not Set and no more.
struct SetMethodKind;

impl Command for SetMethodKind {
    type Settings = MethodKindSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_METHOD_KIND)
    }

    fn run(
        &self,
        cx: &mut RunContext<'_>,
        settings: MethodKindSettings,
    ) -> Result<NoOutput, Error> {
        let open = cx.session().methods_open();
        if !open && settings.kind != MethodKind::NotSet {
            return Err(Error::new("method.refused"));
        }
        cx.session().change_methods(|methods| {
            if let Some(method) = methods.named(&settings.method) {
                match open {
                    true => methods.set(&method, Brought::Kind(settings.kind)),
                    false => methods.put_back(&method),
                }
            }
        });
        Ok(NoOutput {})
    }
}

/// `app.method.remove`.
struct RemoveMethod;

impl Command for RemoveMethod {
    type Settings = RemoveMethodSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_METHOD_REMOVE)
    }

    fn run(
        &self,
        cx: &mut RunContext<'_>,
        settings: RemoveMethodSettings,
    ) -> Result<NoOutput, Error> {
        cx.session().change_methods(|methods| {
            if let Some(method) = methods.named(&settings.method) {
                methods.remove(&method);
            }
        });
        Ok(NoOutput {})
    }
}

/// `app.cache.free`.
struct CacheFree;

impl Command for CacheFree {
    type Settings = FreeOnCloseSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_CACHE_FREE)
    }

    fn run(
        &self,
        cx: &mut RunContext<'_>,
        settings: FreeOnCloseSettings,
    ) -> Result<NoOutput, Error> {
        cx.session().set_free_on_close(settings.on);
        Ok(NoOutput {})
    }
}

/// `app.cache.free.disk`.
struct CacheFreeDisk;

impl Command for CacheFreeDisk {
    type Settings = FreeOnCloseSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_CACHE_FREE_DISK)
    }

    fn run(
        &self,
        cx: &mut RunContext<'_>,
        settings: FreeOnCloseSettings,
    ) -> Result<NoOutput, Error> {
        cx.session().set_free_disk_on_close(settings.on);
        Ok(NoOutput {})
    }
}

/// `app.cache.clear`.
struct CacheClear;

impl Command for CacheClear {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_CACHE_CLEAR)
    }

    fn run(&self, cx: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
        cx.session().clear_tile_caches();
        Ok(NoOutput {})
    }
}

/// Registers the application's settings commands.
pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(ShowSettings)?;
    r.command(ShowExtensions)?;
    r.command(SwitchExtension)?;
    super::key_sets::register(r)?;
    super::deeper::register(r)?;
    r.command(Piece)?;
    r.command(PrepareOnOpen)?;
    r.command(InkOpacity)?;
    r.command(DrawingLineWeight)?;
    r.command(ProcessInks)?;
    r.command(AddMethod)?;
    r.command(SetMethodKind)?;
    r.command(RemoveMethod)?;
    r.command(SetLanguage)?;
    r.command(crate::display::DisplaySize)?;
    r.command(crate::display::UseDisplayProfile)?;
    r.command(CacheMemory)?;
    r.command(CacheDisk)?;
    r.command(CacheDiskLocation)?;
    r.command(CacheFree)?;
    r.command(CacheFreeDisk)?;
    r.command(Wheel)?;
    r.command(OpenFilesIn)?;
    r.command(OpenFilesInside)?;
    r.command(WhenFileChanges)?;
    r.command(CacheClear)
}

/// The id `app.settings` takes for the choice of the language, the first row of View.
const LANGUAGE: &str = "language";
/// The id the tab Controls had while it held the keyboard shortcuts alone.
const SHORTCUTS: &str = "shortcuts";

/// A page of an extension's settings behind a button of the Extensions tab
/// ([`Session::settings_pages`]).
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsPage {
    pub tab: SettingsTab,
    /// The extension's id.
    pub extension: &'static str,
    /// The extension's name.
    pub name: Text,
    /// It shows: its extension is on and can be used.
    pub on: bool,
}

/// A tab of the Settings window: the window's own view state, not a command; what the window
/// offers is [`Session::settings_tabs`] and, behind the Extensions tab, [`Session::settings_pages`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsTab {
    #[default]
    View,
    /// By what the colors of a page are shown.
    Color,
    /// What a person controls the program with: the mouse wheel and the keyboard shortcuts.
    Controls,
    Log,
    /// The updates, only while the program has a source of them.
    Updates,
    Memory,
    /// The library of printing methods.
    Methods,
    Extensions,
    /// An extension's, by its id.
    Module(&'static str),
}

impl SettingsTab {
    /// View's own tabs in the window's order, but [`SettingsTab::Updates`], which not every
    /// program has: it stands after the log.
    pub const ALL: [SettingsTab; 7] = [
        SettingsTab::View,
        SettingsTab::Color,
        SettingsTab::Controls,
        SettingsTab::Log,
        SettingsTab::Memory,
        SettingsTab::Methods,
        SettingsTab::Extensions,
    ];

    /// The tab's id, as `app.settings` takes it.
    pub fn id(self) -> &'static str {
        match self {
            SettingsTab::View => "view",
            SettingsTab::Color => "color",
            SettingsTab::Controls => "controls",
            SettingsTab::Log => "log",
            SettingsTab::Updates => "updates",
            SettingsTab::Memory => "memory",
            SettingsTab::Methods => "methods",
            SettingsTab::Extensions => "extensions",
            SettingsTab::Module(id) => id,
        }
    }

    /// The title of one of View's own.
    fn title(self) -> Text {
        key(&format!("settings-tab-{}", self.id()))
    }
}

fn key(id: &str) -> Text {
    Text::Key(TextKey::message(id))
}

fn invocation(id: CommandId, settings: serde_json::Value) -> Invocation {
    Invocation {
        id: id.as_str().to_string(),
        settings,
    }
}

/// The explanation of a row, under its icon.
fn about(message: &str) -> Option<SettingNote> {
    Some(SettingNote::About(key(message)))
}

/// A row of the form.
fn setting(label: &str, control: Content, note: Option<SettingNote>) -> Content {
    Content::Setting {
        label: key(label),
        control: Box::new(control),
        note,
    }
}

/// The two buttons of `label`, whose texts are `label-on` and `label-off`: what `id` sets by `on`.
fn on_or_off(label: &str, id: CommandId, on: bool) -> Content {
    let options = [true, false].map(|on| {
        let name = if on { "on" } else { "off" };
        let text = key(&format!("{label}-{name}"));
        (text, invocation(id, json!({ "on": on })))
    });
    choice(label, options.to_vec(), Some(usize::from(!on)))
}

/// The percent Semi-opaque begins with where a method brings none, as in the ink's window.
const SEMI_OPAQUE: u8 = 50;

/// `app.method.kind` of `method`.
fn method_kind(method: &MethodName, kind: MethodKind) -> Invocation {
    invocation(
        APP_METHOD_KIND,
        json!({ "method": method.id(), "kind": kind }),
    )
}

/// What `method` brings in a library that is open: the list of its kinds, named `label` as its
/// setting is, and for Semi-opaque the number. Without a `field` for the number the list offers no
/// Semi-opaque, but shows the one set, and the number is read.
fn method_choice(
    method: &MethodName,
    label: &Text,
    brought: Brought,
    field: Option<OpacityField>,
) -> Vec<Content> {
    let option = |name, enabled, run| PickOption {
        name: key(name),
        note: Text::Plain(String::new()),
        enabled,
        run,
    };
    let mut options: Vec<_> = (MethodKind::ALL.iter())
        .map(|&kind| option(kind.text_key(), true, method_kind(method, kind)))
        .collect();
    let percent = match brought {
        Brought::Percent(percent) => Some(percent),
        Brought::Kind(_) => None,
    };
    let chosen = (MethodKind::ALL.iter()).position(|kind| Brought::Kind(*kind) == brought);
    let chosen = chosen.unwrap_or(options.len());
    if let Some(field) = &field {
        let mut run = field.run.clone();
        if let Some(settings) = run.settings.as_object_mut() {
            settings.insert(field.key.clone(), json!(percent.unwrap_or(SEMI_OPAQUE)));
        }
        options.push(option("kind-semi-opaque", true, run));
    } else if percent.is_some() {
        // A line not enabled runs nothing.
        let run = method_kind(method, MethodKind::NotSet);
        options.push(option("kind-semi-opaque", false, run));
    }
    let kinds = Content::Pick {
        label: label.clone(),
        options,
        chosen,
    };
    let number = percent.map(|percent| match field {
        Some(field) => Content::Stepped {
            amount: Box::new(Content::Amount {
                label: Text::Join(vec![
                    label.clone(),
                    Text::Plain(" ".to_string()),
                    key("picker-opacity"),
                ]),
                value: f64::from(percent),
                decimals: 0,
                unit: Text::Plain("%".to_string()),
                tip: None,
                run: field.run,
                key: field.key,
                enabled: true,
                length: None,
                range: Some([1.0, 99.0]),
                check: None,
            }),
            step: field.step,
        },
        None => Content::Label(Text::Message {
            key: TextKey::message("picker-opacity-value"),
            args: vec![("percent", percent.to_string())],
        }),
    });
    [kinds].into_iter().chain(number).collect()
}

/// What `method` brings in a library that is only read, where a percent counts as Not Set; a kind
/// set can be put back.
fn method_read(method: &MethodName, brought: Brought) -> Vec<Content> {
    let kind = match brought {
        Brought::Kind(kind) => kind,
        Brought::Percent(_) => MethodKind::NotSet,
    };
    let reset = (kind != MethodKind::NotSet).then(|| Content::Button {
        label: key("picker-reset"),
        run: method_kind(method, MethodKind::NotSet),
        enabled: true,
        tip: None,
    });
    [Content::Label(key(kind.text_key()))]
        .into_iter()
        .chain(reset)
        .collect()
}

/// A choice of `options`, each its text and its invocation, `chosen` by its place.
fn choice(label: &str, options: Vec<(Text, Invocation)>, chosen: Option<usize>) -> Content {
    Content::Choice {
        label: key(label),
        options,
        chosen,
    }
}

/// A choice of `options` from a list, each its text and its invocation, `chosen` by its place.
fn pick(label: &str, options: Vec<(Text, Invocation)>, chosen: usize) -> Content {
    let option = |(name, run)| PickOption {
        name,
        note: Text::Plain(String::new()),
        enabled: true,
        run,
    };
    Content::Pick {
        label: key(label),
        options: options.into_iter().map(option).collect(),
        chosen,
    }
}

/// The Edge Smoothing options, each its text and `command` with its mode: the Settings window's
/// `app.smoothing`, the Debug drawer's `view.smoothing.set`.
pub(crate) fn smoothing_options(command: CommandId) -> Vec<(Text, Invocation)> {
    crate::SmoothingMode::ALL
        .iter()
        .map(|mode| {
            let text = key(&format!("menu-smoothing-{}", mode.name()));
            (text, invocation(command, json!({ "mode": mode.name() })))
        })
        .collect()
}

/// The place of `mode` among [`smoothing_options`].
pub(crate) fn smoothing_chosen(mode: crate::SmoothingMode) -> Option<usize> {
    crate::SmoothingMode::ALL
        .iter()
        .position(|each| *each == mode)
}

/// The Ink Opacity options, each its text and `app.overlay` with its mode.
fn overlay_options() -> Vec<(Text, Invocation)> {
    let option = |mode: OverlayMode| {
        let text = key(&format!("settings-overlay-{}", mode.name()));
        (
            text,
            invocation(APP_OVERLAY, json!({ "mode": mode.name() })),
        )
    };
    OverlayMode::ALL.map(option).to_vec()
}

/// The Line Weight in Drawings options, each its text and `app.lineweight` with its width.
fn line_width_options() -> Vec<(Text, Invocation)> {
    let option = |width: LineWidth| {
        let text = match width {
            LineWidth::Auto => key("settings-auto"),
            chosen => Text::Message {
                key: TextKey::message("settings-line-weight-pixels"),
                args: vec![("number", chosen.name().to_string())],
            },
        };
        let run = invocation(APP_LINEWEIGHT, json!({ "width": width.name() }));
        (text, run)
    };
    LineWidth::ALL.map(option).to_vec()
}

/// The Piece Size options, each its text and `app.piece` with its size.
pub(crate) fn piece_options() -> Vec<(Text, Invocation)> {
    PieceSize::ALL
        .iter()
        .map(|size| {
            let text = match size {
                PieceSize::Auto => key("settings-auto"),
                other => Text::Plain(other.name().to_string()),
            };
            (text, invocation(APP_PIECE, json!({ "size": size.name() })))
        })
        .collect()
}

const GIB: f64 = (1u64 << 30) as f64;

/// A size with the name of its unit: under 1 GB in whole MB, from there on in GB with one decimal,
/// a point in every language: the texts give the language's sign and the unit's.
fn size_in_use(bytes: u64) -> (String, String) {
    let mib = (bytes as f64 / f64::from(1u32 << 20)).round();
    if mib < 1024.0 {
        (format!("{mib:.0}"), "mb".to_string())
    } else {
        (format!("{:.1}", bytes as f64 / GIB), "gb".to_string())
    }
}

/// The Memory tab's line "In use": the bytes in memory, and on the disk where there is a store.
pub(crate) fn in_use(memory: u64, disk: Option<u64>) -> Text {
    let (memory, unit) = size_in_use(memory);
    let mut args = vec![("memory", memory), ("memory-unit", unit)];
    let key = match disk {
        Some(disk) => {
            let (disk, unit) = size_in_use(disk);
            args.extend([("disk", disk), ("disk-unit", unit)]);
            "settings-in-use"
        }
        None => "settings-in-use-memory",
    };
    Text::Message {
        key: TextKey::message(key),
        args,
    }
}

/// The longest of these lengths of the ruler's line that is at most `LINE_MOST` logical pixels.
const LINE_MM: [f64; 3] = [100.0, 50.0, 25.0];
/// The form's width while its scroll bar shows, less a little: 720 − 2 × 18 − 10 = 674.
///
const LINE_MOST: f64 = 670.0;

impl Session {
    /// The View tab's Display Size: one row, the display with its
    /// size, a triangle before it where that is not known, and the button Calibrate….
    /// While it is measured the button is Done, and under the row stand the ruler's line and the
    /// length it measures, with the system's size again.
    fn display_rows(&self, shown: Option<DisplayShown<'_>>) -> Vec<Content> {
        let Some(DisplayShown { display, measuring }) = shown else {
            return vec![setting(
                "settings-display",
                Content::Label(key("settings-display-none")),
                None,
            )];
        };
        let kept = self.kept_displays();
        let (ppi, measure) = crate::display::ppi(display, kept);
        let whole = |mm: f64| format!("{}", mm.round());
        let name = ("name", display.name.clone());
        let line = match (measure, display.reported) {
            (Measure::Ruler, _) => Text::Message {
                key: TextKey::message("settings-display-ruler"),
                args: vec![name, ("width", whole(display.logical[0] * 25.4 / ppi))],
            },
            (Measure::System, Some([width, height])) => Text::Message {
                key: TextKey::message("settings-display-system"),
                args: vec![name, ("width", whole(width)), ("height", whole(height))],
            },
            _ => Text::Message {
                key: TextKey::message("settings-display-unknown"),
                args: vec![name],
            },
        };
        // The text beside the triangle says what it warns of.
        let triangle = (measure == Measure::Unknown).then(|| Content::Mark {
            icon: crate::panels::WRONG_ICON,
            label: Text::Plain(String::new()),
            level: Level::Warning,
        });
        let button = Content::Button {
            label: key(if measuring {
                "settings-display-done"
            } else {
                "settings-display-calibrate"
            }),
            run: Invocation {
                id: crate::display::DISPLAY_CALIBRATE.to_string(),
                settings: json!({ "on": !measuring }),
            },
            enabled: true,
            tip: None,
        };
        let items = triangle.into_iter().chain([Content::Whole(line), button]);
        let row = setting("settings-display", Content::List(items.collect()), None);
        if !measuring {
            return vec![row];
        }
        let mm = LINE_MM
            .into_iter()
            .find(|mm| mm * ppi / 25.4 <= LINE_MOST)
            .unwrap_or(LINE_MM[2]);
        let ruler = Content::Ruler {
            length: mm * ppi / 25.4,
            room: LINE_MM[0] * ppi / 25.4,
            caption: Text::Message {
                key: TextKey::message("settings-display-line"),
                args: vec![("length", format!("{mm}"))],
            },
        };
        // The field adds the length typed and its unit; the button runs it as it is.
        let size = invocation(
            crate::display::APP_DISPLAY_SIZE,
            json!({ "display": display, "drawn": mm }),
        );
        let field = Content::Amount {
            label: key("settings-display-measured"),
            value: mm,
            decimals: 1,
            unit: key("gauge-unit-mm"),
            tip: None,
            run: size.clone(),
            key: "length".to_string(),
            enabled: true,
            length: Some(LengthField {
                shown: Units::Millimeters,
                decimals: [1, 3, 1],
                key: "unit".to_string(),
            }),
            range: None,
            check: None,
        };
        let reset = Content::Button {
            label: key("settings-display-reset"),
            run: size,
            enabled: crate::display::kept_for(display, kept).is_some(),
            tip: None,
        };
        vec![
            row,
            ruler,
            // The field's name in the label column, said once (`content::build`).
            Content::Setting {
                label: key("settings-display-measured"),
                control: Box::new(Content::List(vec![field, reset])),
                note: Some(SettingNote::InSight(key("settings-note-display"))),
            },
        ]
    }

    /// The Color tab: on macOS the system applies the display's profile, so nothing is chosen there.
    fn color_rows(&self) -> Vec<Content> {
        let display = match self.platform {
            crate::Platform::MacOs => setting(
                "settings-display-profile",
                Content::Label(key("settings-display-profile-system")),
                None,
            ),
            crate::Platform::Windows | crate::Platform::Linux => setting(
                "settings-display-profile",
                on_or_off(
                    "settings-display-profile",
                    crate::display::APP_DISPLAY_PROFILE,
                    self.start.display_profile,
                ),
                about("settings-note-display-profile"),
            ),
        };
        let overlay = (OverlayMode::ALL.iter()).position(|mode| *mode == self.overlay_mode());
        vec![
            display,
            setting(
                "settings-profiles",
                on_or_off(
                    "settings-profiles",
                    APP_PROFILES,
                    self.start.object_profiles,
                ),
                about("settings-note-profiles"),
            ),
            setting(
                "settings-overlay",
                choice("settings-overlay", overlay_options(), overlay),
                about("settings-note-overlay"),
            ),
        ]
    }

    /// The content of a tab of the Settings window, from the stored settings: never a
    /// window's own mode.
    /// `display` is the Settings window's own, as the Window reports it,
    /// for the View tab's Display Size, with whether it is being measured there. An extension's
    /// tab is its guest's answer ([`Hosted::settings_tab`]), nothing while the extension is off; under
    /// View's own rows of the Color tab stand those of the extensions ([`Hosted::color_rows`]).
    pub fn settings_content(&self, tab: SettingsTab, display: Option<DisplayShown<'_>>) -> Content {
        let start = &self.start;
        let rows = match tab {
            SettingsTab::View => {
                let stored =
                    super::smoothing::Smoothing::stored(start.smoothing, start.smoothing_grid);
                let smoothing = smoothing_options(super::smoothing::APP_SMOOTHING);
                let mode = smoothing_chosen(stored.mode());
                let width = self.line_width();
                let width = LineWidth::ALL.iter().position(|one| *one == width);
                let pieces = piece_options();
                let piece = self.piece_chosen();
                let ppi = start.meter_ppi;
                let units = Units::ALL.map(|unit| {
                    let name = key(&format!("units-{}", unit.short()));
                    (name, invocation(UNITS, json!({ "unit": unit })))
                });
                let unit = Units::ALL.iter().position(|unit| *unit == self.units());
                let languages = LanguageChoice::ALL
                    .iter()
                    .map(|choice| {
                        let run = invocation(APP_LANGUAGE, json!({ "language": choice.tag() }));
                        (Text::Plain(choice.own_name().to_string()), run)
                    })
                    .collect();
                let language = LanguageChoice::ALL
                    .iter()
                    .position(|choice| choice.tag() == start.language);
                let mut rows = vec![
                    // The first, for one who cannot read the window.
                    setting(
                        "settings-language",
                        choice("settings-language", languages, language),
                        None,
                    ),
                    setting(
                        "settings-units",
                        choice("settings-units", units.to_vec(), unit),
                        None,
                    ),
                    self.files_row(),
                    self.files_inside_row(),
                    self.changed_row(),
                ];
                rows.extend(self.display_rows(display));
                rows.extend([
                    setting(
                        "settings-smoothing",
                        choice("settings-smoothing", smoothing, mode),
                        about("settings-note-smoothing"),
                    ),
                    setting(
                        "settings-line-weight",
                        pick(
                            "settings-line-weight",
                            line_width_options(),
                            width.unwrap_or(0),
                        ),
                        about("settings-note-line-weight"),
                    ),
                    setting(
                        "settings-process",
                        choice(
                            "settings-process",
                            [("file", false), ("all", true)]
                                .map(|(name, on)| {
                                    let text = key(&format!("settings-process-{name}"));
                                    (text, invocation(APP_PROCESS, json!({ "on": on })))
                                })
                                .to_vec(),
                            Some(usize::from(start.process)),
                        ),
                        about("settings-note-process"),
                    ),
                    setting(
                        "settings-piece",
                        choice("settings-piece", pieces, piece),
                        about("settings-note-piece"),
                    ),
                    setting(
                        "settings-prepare",
                        on_or_off("settings-prepare", APP_PREPARE, start.prepare),
                        about("settings-note-prepare"),
                    ),
                    setting(
                        "settings-ppi",
                        Content::Field {
                            label: Text::Plain(String::new()),
                            value: json!(ppi),
                            run: invocation(super::meter::METER_PPI_SET, json!({ "ppi": ppi })),
                            key: "ppi".to_string(),
                        },
                        None,
                    ),
                    setting(
                        "settings-deeper",
                        self.deeper_options(),
                        about("deeper-zoom-note"),
                    ),
                    setting(
                        "settings-reticle",
                        self.reticle_options(),
                        about("reticle-note"),
                    ),
                ]);
                rows
            }
            SettingsTab::Color => {
                let mut rows = self.color_rows();
                rows.extend(self.guests_color_rows());
                rows
            }
            // The rows of the mouse; the Window makes the page of the keys under them itself.
            SettingsTab::Controls => self.wheel_rows(),
            SettingsTab::Log => {
                let on = start.keep_logs;
                // Show Debug Panel under Keep Timing Logs.
                let debug = start.debug_panel;
                vec![
                    setting(
                        "settings-log",
                        Content::Toggle {
                            label: Text::Key(TextKey::command_title(super::timing::LOG_KEEP)),
                            on,
                            run: invocation(super::timing::LOG_KEEP, json!({ "on": !on })),
                            enabled: true,
                            hint: None,
                        },
                        None,
                    ),
                    setting(
                        "settings-debug",
                        Content::Toggle {
                            label: Text::Key(TextKey::command_title(super::debug::APP_DEBUG)),
                            on: debug,
                            run: invocation(super::debug::APP_DEBUG, json!({ "on": !debug })),
                            enabled: true,
                            hint: None,
                        },
                        about("settings-note-debug"),
                    ),
                ]
            }
            SettingsTab::Updates => vec![
                self.checks_row(),
                setting("update-last", Content::Label(self.last_check_text()), None),
                // In the controls' column, under the last check.
                Content::Setting {
                    label: Text::Plain(String::new()),
                    control: Box::new(Content::Button {
                        label: key("update-check-now"),
                        run: Invocation::bare(crate::updates::UPDATE_CHECK.as_str()),
                        enabled: true,
                        tip: None,
                    }),
                    note: None,
                },
            ],
            SettingsTab::Memory => {
                let size = |n: u32, unit: &str| Text::Message {
                    key: TextKey::message(unit),
                    args: vec![("n", n.to_string())],
                };
                let offered = memory_offered(self.machine_memory);
                let memory = offered
                    .iter()
                    .map(|&mib| {
                        let text = match mib {
                            UNLIMITED => key("settings-unlimited"),
                            1..1024 => size(mib, "settings-mb"),
                            _ => size(mib / 1024, "settings-gb"),
                        };
                        (text, invocation(APP_CACHE_MEMORY, json!({ "mib": mib })))
                    })
                    .collect();
                let mib = memory_choice(start.tile_memory_mib, self.machine_memory);
                let disk = TILE_DISK_GIB
                    .iter()
                    .map(|&gib| {
                        let run = invocation(APP_CACHE_DISK, json!({ "gib": gib }));
                        (size(gib, "settings-gb"), run)
                    })
                    .collect();
                let place = CacheIn::ALL.map(|place| {
                    let text = key(&format!("settings-disk-location-{}", place.name()));
                    let run = invocation(APP_CACHE_DISK_LOCATION, json!({ "in": place }));
                    (text, run)
                });
                let cache_in = CacheIn::of(&start.tile_disk_place);
                let placed = CacheIn::ALL.iter().position(|one| *one == cache_in);
                let on_disk = self.cache.store().and_then(|store| store.in_use());
                let in_use = in_use(self.cache.stats().bytes, on_disk);
                // Its line stands under every size where Unlimited is offered, so that nothing
                // moves with the choice.
                let unlimited = offered.contains(&UNLIMITED).then(|| {
                    if mib != UNLIMITED {
                        return Text::Plain(String::new());
                    }
                    let half = memory_bound(mib, self.machine_memory) as f64 / GIB;
                    // A whole number of GB is said without a decimal.
                    let whole = format!("{half:.1}").ends_with(".0");
                    let places = usize::from(!whole);
                    Text::Message {
                        key: TextKey::message("settings-note-unlimited"),
                        args: vec![("n", format!("{half:.places$}"))],
                    }
                });
                let at = |list: &[u32], value: u32| {
                    list.iter().position(|item| *item == value).unwrap_or(0)
                };
                vec![
                    setting(
                        "settings-memory",
                        pick("settings-memory", memory, at(&offered, mib)),
                        unlimited.map(SettingNote::InSight),
                    ),
                    setting(
                        "settings-disk",
                        pick(
                            "settings-disk",
                            disk,
                            at(&TILE_DISK_GIB, start.tile_disk_gib),
                        ),
                        about("settings-note-disk"),
                    ),
                    setting(
                        "settings-disk-location",
                        pick(
                            "settings-disk-location",
                            place.to_vec(),
                            placed.unwrap_or(0),
                        ),
                        about(match self.sandbox {
                            // The document portal gives a file without its folder.
                            Some(_) => "settings-note-disk-location-flatpak",
                            None => "settings-note-disk-location",
                        }),
                    ),
                    setting(
                        "settings-close",
                        Content::Toggle {
                            label: Text::Key(TextKey::command_title(APP_CACHE_FREE)),
                            on: start.free_on_close,
                            run: invocation(APP_CACHE_FREE, json!({ "on": !start.free_on_close })),
                            enabled: true,
                            hint: None,
                        },
                        about("settings-note-free-on-close"),
                    ),
                    Content::Setting {
                        label: Text::Plain(String::new()),
                        control: Box::new(Content::Toggle {
                            label: Text::Key(TextKey::command_title(APP_CACHE_FREE_DISK)),
                            on: start.free_disk_on_close,
                            run: invocation(
                                APP_CACHE_FREE_DISK,
                                json!({ "on": !start.free_disk_on_close }),
                            ),
                            enabled: true,
                            hint: None,
                        }),
                        note: about("settings-note-free-disk-on-close"),
                    },
                    Content::Setting {
                        label: Text::Plain(String::new()),
                        control: Box::new(Content::Button {
                            label: key("settings-clear"),
                            run: invocation(APP_CACHE_CLEAR, json!({})),
                            enabled: true,
                            tip: None,
                        }),
                        note: Some(SettingNote::InSight(in_use)),
                    },
                ]
            }
            SettingsTab::Methods => self.methods_content(),
            SettingsTab::Extensions => self.extensions_content(),
            SettingsTab::Module(id) => {
                let guest = (self.tab_guest(id)).filter(|(guest, _)| self.extension_on(guest.id()));
                return guest.map_or_else(
                    || Content::List(Vec::new()),
                    |(guest, tab)| guest.settings_tab(self, tab.id),
                );
            }
        };
        Content::List(rows)
    }

    /// The rows of the Printing Methods tab: the note, the field that adds a method,
    /// the user's own, the names of open documents no entry has, then the built-ins. Where no
    /// extension opens the library ([`Session::methods_open`]), it is read: what was set can be
    /// undone, and there is no field.
    fn methods_content(&self) -> Vec<Content> {
        let library = self.library();
        let own = library.own().map(|name| MethodName::Own(name.to_string()));
        let named = self.named_in_documents();
        let listed: Vec<_> = (own.map(|method| (method, true, false)))
            .chain(named.into_iter().map(|method| (method, false, true)))
            .chain(built_in_methods().map(|id| (MethodName::BuiltIn(id), false, false)))
            .map(|(method, removable, noted)| {
                let brought = library.brought(&method);
                let percent = match brought {
                    Brought::Percent(percent) => percent,
                    Brought::Kind(_) => SEMI_OPAQUE,
                };
                let field = self.method_opacity(method.id(), percent);
                (method, removable, noted, brought, field)
            })
            .collect();
        // After the fields were asked: an answer out of place stops the extension.
        let open = self.methods_open();
        let mut rows = vec![Content::Explained {
            text: key("settings-methods"),
            about: key("settings-note-methods"),
        }];
        if open {
            let add = Content::Entry {
                label: key("settings-add-method-hint"),
                list: key("settings-add-method-hint"),
                value: Text::Plain(String::new()),
                takes: Takes::Words,
                rows: Vec::new(),
                tabs: None,
                run: invocation(APP_METHOD_ADD, json!({})),
                key: "name".to_string(),
                wide: true,
                entered: Some("entered".to_string()),
                focus: false,
            };
            rows.push(setting("settings-add-method", add, None));
        }
        let row = |(method, removable, noted, brought, field): (MethodName, bool, bool, _, _)| {
            let label = Text::Join(vec![method.text(), Text::Plain(":".to_string())]);
            let mut line = if open {
                method_choice(&method, &label, brought, field)
            } else {
                method_read(&method, brought)
            };
            if removable {
                line.push(Content::Button {
                    label: key("settings-method-remove"),
                    run: invocation(APP_METHOD_REMOVE, json!({ "method": method.id() })),
                    enabled: true,
                    tip: None,
                });
            }
            let control = match line.len() {
                1 => line.remove(0),
                _ => Content::List(line),
            };
            let note = if open {
                "settings-note-method-named"
            } else {
                "settings-note-method-shown"
            };
            Content::Setting {
                label,
                control: Box::new(control),
                note: noted.then(|| SettingNote::InSight(key(note))),
            }
        };
        rows.extend(listed.into_iter().map(row));
        rows
    }
}
