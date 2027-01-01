//! The arrangement of a window's frame and its commands:
//! which parts show, the open drawer, the widths and the user's order of the side panel's
//! sections, kept between launches as JSON; the commands that pick a tool, go to a page and
//! change the arrangement. Every command reads, none is offered to the MCP server, none has a
//! chord; a boolean setting left out toggles, given it sets.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Error;
use crate::extension::{Holding, PanelSpec, Registrar};
use crate::gauge;
use crate::keys::{Chord, Key, Mods};
use crate::registry::{Command, CommandId, MenuId, MenuPlace, NoOutput, Spec};
use crate::session::curve::StoredCurve;
use crate::session::deeper::{DEEPER_TIMES, Reticle};
use crate::session::objects::ObjectsView;
use crate::session::repeat::RepeatBox;
use crate::session::settings::{
    CacheIn, FileChanged, FilesNew, FilesOutside, WheelDoes, WheelHeld,
};
use crate::session::{RunContext, Session, WindowId, curve, quality};
use crate::units::Units;

pub const TOOL_PICK: CommandId = CommandId::new("tool.pick");
pub const PAGE_GO: CommandId = CommandId::new("view.page.go");
pub const WINDOW_TOOLBAR: CommandId = CommandId::new("window.toolbar");
pub const WINDOW_COMPARISON_BAR: CommandId = CommandId::new("window.comparison.bar");
/// For a panel whatever its form: [`PANEL_SHOW`].
pub const WINDOW_SIDE: CommandId = CommandId::new("window.side");
/// Brings the panel `id` before the person, whatever its form: its drawer opens, or the side panel
/// shows and its section is shown and unfolded. With `shown: false` it is put away: the drawer shuts,
/// the section closes, the side panel stays. Without `shown` it is `true`: a second call changes
/// nothing. A panel that is not offered now, as its tool is not in hand or its extension says no, is
/// put so all the same and is seen once it is offered; but a drawer that waits for its tool alone
/// shuts again if another tool is taken first. In an arrangement where one drawer always stands
/// open ([`Session::column`]) `shown: false` shuts nothing of that one, and a drawer that waits for its
/// tool stays kept whatever tool is taken. `panel.unknown` where no panel has the id,
/// `extension.off` where its extension is switched off.
pub const PANEL_SHOW: CommandId = CommandId::new("panel.show");
/// For a panel whatever its form: [`PANEL_SHOW`].
pub const WINDOW_DRAWER: CommandId = CommandId::new("window.drawer");
pub const DRAWER_SHOWN: CommandId = CommandId::new("window.drawer.shown");
/// For a panel whatever its form: [`PANEL_SHOW`].
pub const WINDOW_SECTION: CommandId = CommandId::new("window.section");
/// For a panel whatever its form: [`PANEL_SHOW`].
pub const SECTION_FOLD: CommandId = CommandId::new("window.section.fold");
pub const SECTION_MOVE: CommandId = CommandId::new("window.section.move");
pub const WINDOW_WIDTH: CommandId = CommandId::new("window.width");
pub const ARRANGEMENT_RESET: CommandId = CommandId::new("window.arrangement.reset");
pub const SECTION_FULL: CommandId = CommandId::new("window.section.full");
/// The size of the pictures in Pages.
pub const THUMBNAILS_SIZE: CommandId = CommandId::new("view.thumbnails.size");
/// The size of the Help window's text.
pub const HELP_TEXT_SIZE: CommandId = CommandId::new("help.text.size");

/// The version of the stored form.
const VERSION: u32 = 1;
/// The drawer's width: default, least, most; logical pixels.
pub const DRAWER_WIDTH: [f64; 3] = [240.0, 160.0, 480.0];
/// The width of the column the drawers of an arrangement with a panel to work in stand in: default,
/// least, most; logical pixels.
pub const COLUMN_WIDTH: [f64; 3] = [240.0, 160.0, 640.0];
/// Its first width where a panel in it is read in a wide column.
pub(crate) const COLUMN_WIDE: f64 = 360.0;
/// The side panel's width: default, least, most; logical pixels.
pub const SIDE_WIDTH: [f64; 3] = [280.0, 200.0, 480.0];
/// The width of a page's picture in Pages: default, least, most; logical pixels.
/// In the drawer's default width with its bar the first gives
/// two in a row, the least three, the most one.
pub const THUMBNAIL_SIZE: [f64; 3] = [96.0, 48.0, 202.0];
/// The size of the Help window's text: default, least, most; percent.
pub const HELP_TEXT: [u32; 3] = [100, 100, 200];
/// The sizes the Help window's buttons and keys go through; percent.
pub const HELP_TEXT_STEPS: [u32; 6] = [100, 110, 125, 150, 175, 200];

/// What a button or a key of the Help window does to its text's size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpTextStep {
    Larger,
    Smaller,
    /// Back to the default.
    Usual,
}

impl HelpTextStep {
    pub const ALL: [HelpTextStep; 3] = [
        HelpTextStep::Larger,
        HelpTextStep::Smaller,
        HelpTextStep::Usual,
    ];

    /// The keys that do it in the Help window, the shown one first. The registry binds them to the
    /// page's zoom, so no command of the help can have them.
    pub const fn chords(self) -> &'static [Chord] {
        const fn primary(key: Key) -> Chord {
            Chord::new(Mods::PRIMARY, key)
        }
        match self {
            // With Shift it is the + of a US keyboard; so the - too, for the two are a pair.
            HelpTextStep::Larger => {
                const {
                    &[
                        primary(Key::Equal),
                        Chord::new(Mods::PRIMARY.with(Mods::SHIFT), Key::Equal),
                    ]
                }
            }
            HelpTextStep::Smaller => {
                const {
                    &[
                        primary(Key::Minus),
                        Chord::new(Mods::PRIMARY.with(Mods::SHIFT), Key::Minus),
                    ]
                }
            }
            HelpTextStep::Usual => const { &[primary(Key::Digit0)] },
        }
    }

    /// What `chord` does, if it is one of theirs.
    pub fn of(chord: Chord) -> Option<HelpTextStep> {
        (HelpTextStep::ALL.into_iter()).find(|step| step.chords().contains(&chord))
    }

    /// The size after it from `percent`: the next of [`HELP_TEXT_STEPS`], `percent` itself at an end.
    pub fn from(self, percent: u32) -> u32 {
        let mut steps = HELP_TEXT_STEPS.into_iter();
        let next = match self {
            HelpTextStep::Larger => steps.find(|step| *step > percent),
            HelpTextStep::Smaller => steps.rfind(|step| *step < percent),
            HelpTextStep::Usual => Some(HELP_TEXT[0]),
        };
        next.unwrap_or(percent)
    }
}

/// A section of the side panel in the user's order; or the entry of a drawer with a full mode,
/// for its `full` alone: no section.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SectionState {
    pub id: String,
    pub open: bool,
    pub folded: bool,


    #[serde(default)]
    pub full: bool,
}

impl SectionState {
    fn new(id: &str) -> SectionState {
        SectionState {
            id: id.to_string(),
            open: true,
            folded: false,
            full: false,
        }
    }
}

/// How the panels of a window stand: what an arrangement by name has apart from the usual one.
/// Whether a panel is seen, whatever its form, says
/// [`Session::in_sight`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PanelLayout {
    /// The side panel is shown.
    pub side: bool,
    /// The panel id of the drawer opened last. Which one stands says [`Session::open_drawer`].
    pub drawer: Option<String>,
    /// Logical pixels; of the one that stands, [`Session::drawer_width`].
    pub drawer_width: f64,
    pub side_width: f64,
    /// The user's order of the sections; an id no longer registered stays, not shown, and so
    /// does the entry of a drawer with a full mode.
    pub sections: Vec<SectionState>,
}

/// An arrangement by name as a person left it, apart from the usual one.
///
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NamedLayout {
    #[serde(flatten)]
    pub layout: PanelLayout,
    /// The width the person gave the column ([`COLUMN_WIDTH`]), apart from that of a drawer at the
    /// left, which every entry has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column_width: Option<f64>,
    /// What the person showed (`true`) or hid against the declaration, drawers and sections alike: a
    /// newer declaration rules over all the rest.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub chosen: BTreeMap<String, bool>,
}

/// The arrangements by name, each read alone: one that is no layout is dropped.
fn read_arrangements<'de, D: serde::Deserializer<'de>>(
    from: D,
) -> Result<BTreeMap<String, NamedLayout>, D::Error> {
    let value: Value = Deserialize::deserialize(from)?;
    let Value::Object(entries) = value else {
        return Ok(BTreeMap::new());
    };
    let read = |(id, value): (String, Value)| match serde_json::from_value(value) {
        Ok(entry) => Some((id, entry)),
        Err(error) => {
            tracing::warn!(arrangement = %id, %error, "a stored arrangement is no layout: dropped alone");
            None
        }
    };
    Ok(entries.into_iter().filter_map(read).collect())
}

/// The arrangement of a window's frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Arrangement {
    pub version: u32,
    pub toolbar: bool,
    /// The usual layout of the panels; its keys stand at the top level of the stored form.
    #[serde(flatten)]
    pub layout: PanelLayout,
    /// The layouts a person changed in the arrangements of the extensions, by their ids; one nobody
    /// changed is as its extension declares it and has no entry.
    #[serde(
        default,
        deserialize_with = "read_arrangements",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub arrangements: BTreeMap<String, NamedLayout>,
    /// The ink meter's measurement resolution in ppi, one for the application: 72–1200;
    /// absent, 300. The stored key keeps its name `meter_dpi`: the arrangement is a file on the
    /// user's disk, and a key renamed would reset a saved value. Stored only while not the
    /// default, as every value that has one.
    #[serde(
        rename = "meter_dpi",
        default = "meter_ppi_default",
        skip_serializing_if = "is_meter_ppi_default"
    )]
    pub meter_ppi: u32,
    /// The total coverage limit in percent, one for the application:
    /// 0–500; absent, 300.
    /// Read once into its extension's settings, never
    /// written again.
    #[serde(default = "coverage_limit_default", skip_serializing)]
    pub coverage_limit: u32,
    /// The setting "Keep Timing Logs of Files", one for the
    /// application: absent in the older stored forms, read as on.
    #[serde(
        default = "keep_logs_default",
        skip_serializing_if = "is_keep_logs_default"
    )]
    pub keep_logs: bool,
    /// The setting of edge smoothing for new windows, one
    /// for the application: on or off; absent, on.
    #[serde(
        default = "smoothing_default",
        skip_serializing_if = "is_smoothing_default"
    )]
    pub smoothing: bool,
    /// Its grid when on, 2 or 4 (any other reads as the default); absent, 2 (4 before
    /// 2026-12-17: [`Arrangement::from_json`] reads a 4 stored before as no choice).
    #[serde(
        default = "smoothing_grid_default",
        skip_serializing_if = "is_smoothing_grid_default"
    )]
    pub smoothing_grid: u8,
    /// The setting Piece Size: 0 for Auto, else the
    /// side of one call's block, 256, 512 or 1024; absent or another value, Auto. Stored only
    /// while it is not the default, as the two ring settings.
    #[serde(default, skip_serializing_if = "is_piece_default")]
    pub piece: u32,
    /// The setting Line Weight in Drawings: 0 for Auto, else whole
    /// pixels of the display, one of [`LINE_WEIGHTS`]; another value, Auto. Stored only while it is
    /// not the default.
    #[serde(
        default = "line_weight_default",
        skip_serializing_if = "is_line_weight_default"
    )]
    pub line_weight: u32,
    /// The interface's language, `en` or `ru`; absent or another value, `en`.
    #[serde(
        default = "language_default",
        skip_serializing_if = "is_language_default"
    )]
    pub language: String,
    /// The view of Objects: `structure` or `imposition`; absent or another
    /// value, `structure`. Stored only while it is not that.
    #[serde(
        default = "objects_view_default",
        skip_serializing_if = "is_objects_view_default"
    )]
    pub objects_view: String,
    /// Whether the program looks for a new version of itself:
    /// `ask`, `auto` or `manual`; absent or another value, `ask`: the person was not asked yet.
    /// Stored only while it is not the default.
    #[serde(default = "checks_default", skip_serializing_if = "is_checks_default")]
    pub checks: String,
    /// The Memory Cache in MiB: one of [`TILE_MEMORY_MIB`], 0
    /// for Unlimited, as chosen also where the machine offers less (`settings::memory_choice`);
    /// else [`NO_TILE_MEMORY`], which is not stored.
    #[serde(
        default = "tile_memory_default",
        skip_serializing_if = "is_tile_memory_default"
    )]
    pub tile_memory_mib: u32,
    /// How long each of two files that blink is shown, in milliseconds: within
    /// [`BLINK_EVERY`]; absent or another value, 800. Stored only while it is not that.
    #[serde(
        default = "blink_every_default",
        skip_serializing_if = "is_blink_every_default"
    )]
    pub blink_every: u32,
    /// How much the artwork is faded around the marks of a comparison, in percent; absent,
    /// 85. Stored only while it is not that.
    #[serde(
        default = "differences_fading_default",
        skip_serializing_if = "is_differences_fading_default"
    )]
    pub differences_fading: u32,
    /// Whether the comparison bar is shown while the tab shown is linked with another of its window,
    /// one for all windows; absent, on.
    #[serde(
        default = "comparison_bar_default",
        skip_serializing_if = "is_comparison_bar_default"
    )]
    pub comparison_bar: bool,
    /// The disk store's bound in GiB: one of [`TILE_DISK_GIB`]; else 4.
    #[serde(
        default = "tile_disk_default",
        skip_serializing_if = "is_tile_disk_default"
    )]
    pub tile_disk_gib: u32,
    /// Where the disk cache is written: `system`, `beside` or `both`; absent or another
    /// value, `system`.
    #[serde(
        default = "tile_disk_place_default",
        skip_serializing_if = "is_tile_disk_place_default"
    )]
    pub tile_disk_place: String,
    /// Whether closing a document's last window forgets its tiles from memory; absent,
    /// on.
    #[serde(
        default = "free_on_close_default",
        skip_serializing_if = "is_free_on_close_default"
    )]
    pub free_on_close: bool,
    /// Whether closing a document's last window deletes its tiles from the disk; absent,
    /// on: a form stored while it was off at first held the field only when on.
    #[serde(
        default = "free_disk_on_close_default",
        skip_serializing_if = "is_free_disk_on_close_default"
    )]
    pub free_disk_on_close: bool,
    /// The setting "Show Debug Panel": the Timing
    /// Summary and Debug drawers in every document window; absent, off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub debug_panel: bool,
    /// The ring around the view, one for the application:
    /// `off`, `ahead`, `half` or `one`; absent or another value, `half`.
    #[serde(default = "around_default", skip_serializing_if = "is_around_default")]
    pub around: String,
    /// The order of the ring and the sharp pass at rest: `auto`, `ring` or `sharp`; absent
    /// or another value, `sharp`.
    #[serde(
        default = "rest_order_default",
        skip_serializing_if = "is_rest_order_default"
    )]
    pub rest_order: String,
    /// "Prepare on Open", one for the application: on, a
    /// window waits for its page's tiles up to 100 % before it shows; off, the page shows at once
    /// and those tiles are drawn at rest; absent, off.
    #[serde(
        default = "prepare_default",
        skip_serializing_if = "is_prepare_default"
    )]
    pub prepare: bool,
    /// Files open with the embedded profiles of CMYK objects honored,
    /// one for the application; absent, they do.
    #[serde(
        default = "object_profiles_default",
        skip_serializing_if = "is_object_profiles_default"
    )]
    pub object_profiles: bool,
    /// Colors go through the profile of a display where the system does not convert them itself,
    /// one for the application; absent, they do.
    #[serde(
        default = "display_profile_default",
        skip_serializing_if = "is_display_profile_default"
    )]
    pub display_profile: bool,
    /// "Ink Opacity", one for the application: how an ink of an
    /// opacity between none and full is shown, by [`crate::OverlayMode::name`]; absent, or another
    /// value, `simulation`.
    #[serde(
        default = "overlay_default",
        skip_serializing_if = "is_overlay_default"
    )]
    pub overlay: String,
    /// "Process Inks in the List", one for the application: on,
    /// Cyan, Magenta, Yellow and Black are listed whatever the file has; absent, off.
    #[serde(
        default = "process_default",
        skip_serializing_if = "is_process_default"
    )]
    pub process: bool,
    /// The minimum dot in tenths of a percent, one for the application:
    /// 0, or 4 to 500; absent, 20. Stored only while
    /// not the default, as the two after it.
    #[serde(
        default = "minimum_dot_default",
        skip_serializing_if = "is_minimum_dot_default"
    )]
    pub minimum_dot: u32,
    /// The color of Highlight Break's marks: one of the seven ready colors by its name, or
    /// `#rrggbb`; absent or another value, `red`.
    /// Read once into its extension's settings, never
    /// written again.
    #[serde(default = "mark_color_default", skip_serializing)]
    pub break_color: String,
    /// How much Highlight Break fades the artwork around its marks, in percent: 0
    /// to 100; absent, 75.
    /// Read once into its extension's settings, never
    /// written again.
    #[serde(default = "break_fading_default", skip_serializing)]
    pub break_fading: u32,
    /// Hybrid Preview's Fading, in percent: 0 to 100;
    /// absent, 75. Read once into the entry `view.hybrid` of the extensions' settings
    /// ([`Arrangement::part_modes`]), never written again.
    #[serde(default = "hybrid_fading_default", skip_serializing)]
    pub hybrid_fading: u32,
    /// Whether Hybrid Preview and Wireframe outline the images' frames; absent, on.
    /// Read once into the settings of each of the two, never written again.
    #[serde(default = "yes", skip_serializing)]
    pub wireframe_images: bool,
    /// The color of Total ink coverage's marks, a value of its own:
    /// one of the seven ready colors by its name, or `#rrggbb`;
    /// absent or another value, `red`. Stored only while not the default, as the
    /// three before it.
    /// Read once into its extension's settings, never
    /// written again.
    #[serde(default = "mark_color_default", skip_serializing)]
    pub coverage_color: String,
    /// How much Total ink coverage fades the artwork around its marks, in percent: 0 to 100;
    /// absent, 50.
    /// Read once into its extension's settings, never
    /// written again.
    #[serde(default = "coverage_fading_default", skip_serializing)]
    pub coverage_fading: u32,
    /// The color of Highlight Overprints' marks for any number of inks, a value of its own:
    /// one of the seven ready colors by its name, or `#rrggbb`;
    /// absent or another value, `red`. Stored only while
    /// not the default, as the three after it.
    /// Read once into its extension's settings, never
    /// written again.
    #[serde(default = "mark_color_default", skip_serializing)]
    pub overlap_color: String,
    /// How much Highlight Overprints fades the artwork around its marks, in percent: 0 to 100;
    /// absent, 75.
    /// Read once into its extension's settings, never
    /// written again.
    #[serde(default = "overlap_fading_default", skip_serializing)]
    pub overlap_fading: u32,
    /// Highlight Overprints marks the places with any number of inks;
    /// absent, it does.
    /// Read once into its extension's settings, never
    /// written again.
    #[serde(default = "overlap_any_default", skip_serializing)]
    pub overlap_any: bool,
    /// The numbers of inks the user added to it, in their order, one list for the application.
    /// Each is read alone: one with no number, or with that of one before it, is dropped, the rest
    /// of the form kept. Stored only while there are any.
    /// Read once into its extension's settings, never
    /// written again.
    #[serde(
        default = "overlap_inks_default",
        deserialize_with = "read_rows",
        skip_serializing
    )]
    pub overlap_inks: serde_json::Value,
    /// What the minimum dot prints at in Simulate Flexo, in tenths of a percent,
    /// as it was typed: in effect it is never under the minimum
    /// dot; absent, 50. Out of range, or not under `flexo_range`, the two take their defaults.
    ///
    ///
    #[serde(default = "flexo_prints_default", skip_serializing)]
    pub flexo_prints: u32,
    /// Up to what percent the print strengthens the highlights, in tenths: at most 1000; absent,
    /// 500.
    #[serde(default = "flexo_range_default", skip_serializing)]
    pub flexo_range: u32,
    /// The graph of Simulate Flexo is unfolded; absent, it is.
    #[serde(default = "flexo_graph_default", skip_serializing)]
    pub flexo_graph: bool,
    /// It shows 0 to 100 %, not the highlights alone; absent, the highlights.
    #[serde(default, skip_serializing)]
    pub flexo_whole: bool,
    /// What Simulate Flexo prints by: `numbers` or `curve`;
    /// absent or another word, `numbers`. Stored only while not the default, as the three after
    /// it.
    #[serde(
        default = "flexo_way_default",
        skip_serializing_if = "is_flexo_way_default"
    )]
    pub flexo_way: String,
    /// The curve loaded, its file's path and the curve as it was read; one that breaks the rules
    /// of a curve read is dropped alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flexo_curve: Option<StoredCurve>,
    /// The print of a `.dgc` file's plates made with its compensation, not of its points alone;
    /// absent, it is.
    #[serde(
        default = "flexo_plates_default",
        skip_serializing_if = "is_flexo_plates_default"
    )]
    pub flexo_plates: bool,
    /// The minimum dot of the way Curve as the user set it, in tenths; absent, not set, and in
    /// effect the curve's first printing point or 2 %.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flexo_curve_dot: Option<u32>,
    /// The curve of the loaded file chosen for a spot ink, by the ink's name, whatever file is
    /// loaded; absent, the common one. A word not known and a
    /// process ink's name are dropped alone.
    #[serde(
        default,
        deserialize_with = "read_flexo_inks",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub flexo_inks: BTreeMap<String, ifpdf_view_qc::Of>,
    /// Prints at of the way Curve, in tenths: 1 to 999; absent or out of range, 50.
    ///
    #[serde(default = "flexo_prints_default", skip_serializing)]
    pub flexo_curve_prints: u32,
    /// Prints at of the way Curve is on; absent, off.
    #[serde(default, skip_serializing)]
    pub flexo_curve_prints_on: bool,
    /// The sizes the user kept for the Size Gauge, in their order,
    /// one list for the application. Each is read alone: one that is no size is dropped, the
    /// rest of the form kept.
    ///
    #[serde(default, deserialize_with = "gauge::read_kept", skip_serializing)]
    pub gauge_sizes: Vec<gauge::KeptSize>,
    /// The widths kept by a ruler for the displays, one list
    /// for the application. Each is read alone: one that is no width is dropped, the rest of the
    /// form kept. Stored only while there are any.
    #[serde(
        default,
        deserialize_with = "crate::display::read_kept",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub displays: Vec<crate::display::KeptDisplay>,
    /// View's library of printing methods, one list for the
    /// application: the built-in entries whose kind is set, then the user's own. Each is read
    /// alone: one that is no entry is dropped, the rest of the form kept. Stored only while there
    /// are any.
    #[serde(
        default,
        deserialize_with = "crate::methods::read_kept",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub methods: Vec<crate::methods::KeptMethod>,
    /// The color of the gauge's lines: one of the seven ready colors by its name, or `#rrggbb`;
    /// absent or another value, `blue`.
    #[serde(default = "gauge_color_default", skip_serializing)]
    pub gauge_color: String,
    /// How much the page outside the gauge's band is faded, in percent: 0 to 100; absent, 50.
    #[serde(default = "gauge_fading_default", skip_serializing)]
    pub gauge_fading: u32,
    /// Whether a line of the gauge catches the artwork's edge;
    /// absent, on.
    #[serde(default = "gauge_snap_default", skip_serializing)]
    pub gauge_snap: bool,
    /// Whether the label of a band under an inch ends with the type size it stands for;
    /// absent, off.
    #[serde(default, skip_serializing)]
    pub gauge_estimate: bool,
    /// The tools whose deeper zoom is on, by id; one no tool has
    /// now is kept. Stored only while there are any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deeper_tools: Vec<String>,
    /// How many times closer than the view the deeper zoom shows: 2, 4 or 8; absent or another
    /// number, 4. Stored only while not the default.
    #[serde(default = "deeper_default", skip_serializing_if = "is_deeper_default")]
    pub deeper: u8,
    /// What marks a point in it: `chevron` or `crosshair`; absent or another value, `chevron`.
    /// Stored only while not the default.
    #[serde(
        default = "reticle_default",
        skip_serializing_if = "is_reticle_default"
    )]
    pub deeper_reticle: String,
    /// Whether every window draws ahead at rest the pieces the deeper zoom will need;
    /// absent, on. Stored only while off.
    #[serde(
        default = "deeper_map_default",
        skip_serializing_if = "is_deeper_map_default"
    )]
    pub deeper_map: bool,
    /// Whether the bounds against PDF bombs hold at an opening;
    /// absent, on. Off acts only while the Debug panel shows. Stored only while off.
    #[serde(default = "guard_default", skip_serializing_if = "is_guard_default")]
    pub guard: bool,
    /// The width of a page's picture in Pages, logical pixels ([`THUMBNAIL_SIZE`]); absent, the
    /// default. Stored only while not the default.
    #[serde(
        default = "thumbnail_size_default",
        skip_serializing_if = "is_thumbnail_size_default"
    )]
    pub thumbnail_size: f64,
    /// The size of the Help window's text, percent ([`HELP_TEXT`]); absent, the default. Stored only
    /// while not the default.
    #[serde(
        default = "help_text_default",
        skip_serializing_if = "is_help_text_default"
    )]
    pub help_text: u32,
    /// The greatest distance between any two inks in Simulate Misregistration, in micrometers:
    /// at most 10000; out of range or absent, 200.
    ///
    #[serde(default = "misregistration_default", skip_serializing)]
    pub misregistration: u32,
    /// The box Simulate Seamless Print repeats the page by:
    /// `trim`, `bleed`, `crop` or `media`; absent or another value, `trim`. Stored only while not
    /// the default, as the two after it; whether the repeat is on is never stored.
    #[serde(
        default = "repeat_by_default",
        skip_serializing_if = "is_repeat_by_default"
    )]
    pub repeat_by: String,
    /// Its seam lines are shown; absent, they are.
    #[serde(
        default = "seam_lines_default",
        skip_serializing_if = "is_seam_lines_default"
    )]
    pub seam_lines: bool,
    /// The layout's faults are shown, apart from the seam lines;
    /// absent, they are.
    #[serde(
        default = "layout_faults_default",
        skip_serializing_if = "is_layout_faults_default"
    )]
    pub layout_faults: bool,
    /// Their color: one of the seven ready colors by its name, or `#rrggbb`;
    /// absent or another value, `red`.
    #[serde(
        default = "mark_color_default",
        skip_serializing_if = "is_mark_color_default"
    )]
    pub seam_color: String,
    /// Custom is chosen in place of a file's box; `repeat_by`
    /// keeps the box chosen last, for File's Box. Stored only while chosen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub repeat_own: bool,
    /// The own frames of the last artworks and pages, the newest last, at most
    /// [`crate::OWN_FRAMES`]. Each is read alone: one that is no frame is dropped, and of more
    /// the last are kept. Stored only while there are any.
    #[serde(
        default,
        deserialize_with = "read_own_frames",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub own_frames: Vec<OwnFrame>,
    /// By ink… is chosen in place of a file's box; it and
    /// Custom exclude each other, and `repeat_by` keeps the box chosen last. Stored only while
    /// chosen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub repeat_ink: bool,
    /// The ink the frame is taken from, last picked, a View name; empty, none. Stored only while
    /// set.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub frame_ink: String,
    /// By ink… takes the ink's shape, not its box. Stored only while true.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ink_shape: bool,
    /// The steps of the shape of the last artworks and pages, the newest last, at most
    /// [`crate::INK_STEPS`], read as `own_frames` are: one that is no step is dropped.
    /// Stored only while there are any.
    #[serde(
        default,
        deserialize_with = "read_ink_steps",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub ink_steps: Vec<InkStep>,
    /// The axes the copies meet on: `all`, `vertical` or `horizontal`; absent or another
    /// word, `all`. Stored only while not the default.
    #[serde(
        default = "repeat_copies_default",
        skip_serializing_if = "is_repeat_copies_default"
    )]
    pub repeat_copies: String,
    /// The plate trim is on. Stored only while on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plate_trim: bool,
    /// Its amounts in micrometers, left and right then top and bottom: each 0 or within
    /// [`crate::PLATE_TRIM`]; another, the default. Stored only while not the defaults.
    #[serde(
        default = "plate_trim_default",
        skip_serializing_if = "is_plate_trim_default"
    )]
    pub plate_trim_amounts: [u32; 2],
    /// Overhang is on. Stored only while on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub overhang: bool,
    /// Its amounts in micrometers, as the plate trim's, within [`crate::OVERHANG`].
    #[serde(
        default = "overhang_default",
        skip_serializing_if = "is_overhang_default"
    )]
    pub overhang_amounts: [u32; 2],
    /// Staggered cut is on. Stored only while on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub staggered_cut: bool,
    /// The die line's ink last picked, a View name; empty, none. Stored only while set.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub die_ink: String,
    /// The unit of the lengths shown, the application's: `mm`,
    /// `in` or `pt`; absent or another word, `mm`. Stored only while not the default. A string and
    /// not [`Units`]: a word of a later build would else refuse the whole form.
    #[serde(default = "units_default", skip_serializing_if = "is_units_default")]
    pub units: String,
    /// What the mouse wheel does on the page alone:
    /// `up-down`, `left-right`, `zoom` or `pages`; absent or another word, `zoom`. Stored only
    /// while not that; a string for the reason `units` is one.
    #[serde(default = "wheel_default", skip_serializing_if = "is_wheel_default")]
    pub wheel: String,
    /// The same with Shift held; at first `pages`.
    #[serde(
        default = "wheel_shift_default",
        skip_serializing_if = "is_wheel_shift_default"
    )]
    pub wheel_shift: String,
    /// The same with Primary held, Shift with it or not; at first `zoom`.
    #[serde(
        default = "wheel_primary_default",
        skip_serializing_if = "is_wheel_primary_default"
    )]
    pub wheel_primary: String,
    /// Where a file opens that takes the place of no other: `tab` or `window`; absent or another word,
    /// `tab`. Stored only while not that; a string for the reason `units` is one.
    #[serde(
        default = "files_new_default",
        skip_serializing_if = "is_files_new_default"
    )]
    pub files_new: String,
    /// Where one file opened from outside View opens: `same`, in place of the open one, or `new`;
    /// absent or another word, `new`. Stored only while not that.
    #[serde(
        default = "files_outside_default",
        skip_serializing_if = "is_files_outside_default"
    )]
    pub files_outside: String,
    /// What happens when another program changes the file of an open document: `notify` or `reload`;
    /// absent or another word, `notify`. Stored only while not that.
    #[serde(
        default = "file_changed_default",
        skip_serializing_if = "is_file_changed_default"
    )]
    pub file_changed: String,
    /// The barcodes' pop-ups stand on the page.
    /// Read once into its extension's settings, never
    /// written again.
    #[serde(default = "barcode_popups_default", skip_serializing)]
    pub barcode_popups: bool,
    /// Each extension's own settings, JSON under its id, at most [`crate::guest::SETTINGS_MAX`]
    /// bytes, written by its query of saving. Reset Layout
    /// keeps them. Stored only while there are any.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extension_settings: BTreeMap<String, serde_json::Value>,
    /// The extensions switched off, by id: each on by default, so only an off one is kept.
    /// Reset Layout keeps them. Stored only while there are any.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, bool>,
    /// The chosen set of keyboard shortcuts, by its id; absent, or
    /// one that names no set, Standard. The two are kept as they were read, whatever this build
    /// does not know in them, and read piece by piece ([`crate::Session::key_sets`]). Reset Layout
    /// keeps them. Stored only while there are any.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub key_set: Value,
    /// The person's own sets, each with its id, its name and its entries in the order they were
    /// made: a row and its keys.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub key_sets: Value,
    /// The form stores only choices for `piece`, `around` and `rest_order`: absent in
    /// the older stored forms, whose `off` and `auto` may be the defaults before 2026-12-16
    /// ([`Arrangement::from_json`] drops them once). A mark and not a new `version`: a build
    /// from before refuses another version, and the whole arrangement with it.
    #[serde(default)]
    pub choices_only: bool,




    #[serde(default)]
    pub choices_only_all: bool,
    /// Hybrid Preview and Wireframe are apart, each with its entry of settings and its switch:
    /// absent in the older stored forms, where one entry
    /// and one switch, `view.modes`, held both ([`Arrangement::from_json`] parts them once). A mark,
    /// for the user may switch the two apart later, which a second reading would undo.
    #[serde(default)]
    pub modes_parted: bool,
}

/// The Piece Size values: Auto (0), then the sides.
pub const PIECE_SIZES: [u32; 4] = [0, 256, 512, 1024];
/// The Line Weight in Drawings values: Auto (0), then pixels of the display.
pub const LINE_WEIGHTS: [u32; 7] = [0, 1, 2, 3, 4, 6, 8];
/// The one of them that holds until another is chosen.
const LINE_WEIGHT: u32 = 0;
/// The interface's languages.
pub const LANGUAGES: [&str; 2] = ["en", "ru"];
/// The Memory Cache values in MiB, Unlimited (0) last: half of
/// the machine's memory. A machine offers a part of them (`settings::memory_offered`).
pub const TILE_MEMORY_MIB: [u32; 7] = [512, 1024, 2048, 4096, 8192, 16384, 0];

/// The bounds of [`Arrangement::blink_every`], milliseconds.
pub const BLINK_EVERY: std::ops::RangeInclusive<u32> = 300..=2000;
// Three pairs of turns at the least of them last a second or longer: three flashes in any one second
// are the most.
const _: () = assert!(3 * 2 * *BLINK_EVERY.start() >= 1000);
/// No Memory Cache chosen: the machine's default (`settings::memory_choice`), so that a chosen
/// 1 GB or Unlimited is told from none.
pub const NO_TILE_MEMORY: u32 = u32::MAX;
/// The Disk Cache values in GiB. Not 256: the store would read about a million files
/// at each start.
pub const TILE_DISK_GIB: [u32; 4] = [1, 4, 16, 64];

/// The ring's and the order's defaults before 2026-12-16: an older stored form holds them with
/// no choice made.
const FORMER_AROUND: &str = "off";
const FORMER_REST_ORDER: &str = "auto";
/// The smoothing grid's default before 2026-12-17: a form without `choices_only_all` holds it
/// with no choice made.
const FORMER_GRID: u8 = 4;
/// The Memory Cache's default before 2026-12-21, held by the same forms with no choice
/// made.
const FORMER_MEMORY: u32 = 1024;

fn is_meter_ppi_default(ppi: &u32) -> bool {
    *ppi == meter_ppi_default()
}

fn is_smoothing_default(on: &bool) -> bool {
    *on == smoothing_default()
}

fn is_smoothing_grid_default(grid: &u8) -> bool {
    *grid == smoothing_grid_default()
}

fn comparison_bar_default() -> bool {
    true
}

fn is_comparison_bar_default(on: &bool) -> bool {
    *on == comparison_bar_default()
}

fn blink_every_default() -> u32 {
    800
}

fn is_blink_every_default(every: &u32) -> bool {
    *every == blink_every_default()
}

fn differences_fading_default() -> u32 {
    85
}

fn is_differences_fading_default(percent: &u32) -> bool {
    *percent == differences_fading_default()
}

fn is_tile_memory_default(mib: &u32) -> bool {
    *mib == tile_memory_default()
}

fn is_tile_disk_default(gib: &u32) -> bool {
    *gib == tile_disk_default()
}

fn is_piece_default(piece: &u32) -> bool {
    *piece == 0
}

fn line_weight_default() -> u32 {
    LINE_WEIGHT
}

fn is_line_weight_default(weight: &u32) -> bool {
    *weight == LINE_WEIGHT
}

fn is_deeper_map_default(on: &bool) -> bool {
    *on == deeper_map_default()
}

fn is_guard_default(on: &bool) -> bool {
    *on == guard_default()
}

fn is_thumbnail_size_default(size: &f64) -> bool {
    *size == thumbnail_size_default()
}

fn is_help_text_default(percent: &u32) -> bool {
    *percent == help_text_default()
}

fn is_around_default(around: &String) -> bool {
    *around == around_default()
}

fn is_rest_order_default(order: &String) -> bool {
    *order == rest_order_default()
}

fn is_prepare_default(on: &bool) -> bool {
    *on == prepare_default()
}

fn is_object_profiles_default(on: &bool) -> bool {
    *on == object_profiles_default()
}

fn is_display_profile_default(on: &bool) -> bool {
    *on == display_profile_default()
}

fn is_overlay_default(mode: &String) -> bool {
    *mode == overlay_default()
}

fn is_process_default(on: &bool) -> bool {
    *on == process_default()
}

fn is_free_on_close_default(on: &bool) -> bool {
    *on == free_on_close_default()
}

fn is_keep_logs_default(on: &bool) -> bool {
    *on == keep_logs_default()
}

fn is_language_default(language: &String) -> bool {
    *language == language_default()
}

fn is_tile_disk_place_default(place: &String) -> bool {
    *place == tile_disk_place_default()
}

fn is_free_disk_on_close_default(on: &bool) -> bool {
    *on == free_disk_on_close_default()
}

fn is_minimum_dot_default(tenths: &u32) -> bool {
    *tenths == minimum_dot_default()
}

fn is_mark_color_default(color: &String) -> bool {
    *color == mark_color_default()
}

fn yes() -> bool {
    true
}

fn hybrid_fading_default() -> u32 {
    75
}

fn is_repeat_by_default(by: &String) -> bool {
    *by == repeat_by_default()
}

fn barcode_popups_default() -> bool {
    true
}

fn is_units_default(unit: &String) -> bool {
    *unit == units_default()
}

fn wheel_default() -> String {
    WheelHeld::None.first().name().to_string()
}

fn is_wheel_default(word: &String) -> bool {
    *word == wheel_default()
}

fn wheel_shift_default() -> String {
    WheelHeld::Shift.first().name().to_string()
}

fn is_wheel_shift_default(word: &String) -> bool {
    *word == wheel_shift_default()
}

fn wheel_primary_default() -> String {
    WheelHeld::Primary.first().name().to_string()
}

fn is_wheel_primary_default(word: &String) -> bool {
    *word == wheel_primary_default()
}

fn files_new_default() -> String {
    FilesNew::default().name().to_string()
}

fn is_files_new_default(word: &String) -> bool {
    *word == files_new_default()
}

fn files_outside_default() -> String {
    FilesOutside::default().name().to_string()
}

fn file_changed_default() -> String {
    FileChanged::default().name().to_string()
}

fn is_file_changed_default(word: &String) -> bool {
    *word == file_changed_default()
}

fn is_files_outside_default(word: &String) -> bool {
    *word == files_outside_default()
}

fn is_seam_lines_default(shown: &bool) -> bool {
    *shown == seam_lines_default()
}

fn is_layout_faults_default(shown: &bool) -> bool {
    *shown == layout_faults_default()
}

fn is_flexo_way_default(way: &String) -> bool {
    *way == flexo_way_default()
}

fn is_flexo_plates_default(compensated: &bool) -> bool {
    *compensated == flexo_plates_default()
}

fn gauge_snap_default() -> bool {
    true
}

fn is_deeper_default(times: &u8) -> bool {
    *times == deeper_default()
}

fn is_reticle_default(reticle: &String) -> bool {
    *reticle == reticle_default()
}

fn reticle_default() -> String {
    Reticle::default().name().to_string()
}

fn deeper_default() -> u8 {
    4
}

/// The times of the deeper zoom nearest to what was asked that it can be set to: itself, or the
/// default.
pub(crate) fn deeper_of(times: u8) -> u8 {
    if DEEPER_TIMES.contains(&times) {
        times
    } else {
        deeper_default()
    }
}

fn gauge_color_default() -> String {
    gauge::COLOR_DEFAULT.name()
}

fn gauge_fading_default() -> u32 {
    gauge::FADING_DEFAULT
}

fn minimum_dot_default() -> u32 {
    ifpdf_view_qc::DOT[0]
}

/// The default color of the marks of every tool.
fn mark_color_default() -> String {
    quality::MarkColor::default().name()
}

fn break_fading_default() -> u32 {
    ifpdf_view_marks::BREAK_LOOK.fading
}

fn coverage_fading_default() -> u32 {
    ifpdf_view_marks::COVERAGE_LOOK.fading
}

fn overlap_fading_default() -> u32 {
    ifpdf_view_marks::OVERLAP_LOOK.fading
}

/// No row of Highlight Overprints' list.
fn overlap_inks_default() -> serde_json::Value {
    serde_json::Value::Array(Vec::new())
}

/// The old list of Highlight Overprints, each entry read alone as its extension reads its own.
fn read_rows<'de, D: serde::Deserializer<'de>>(from: D) -> Result<serde_json::Value, D::Error> {
    let stored = <serde_json::Value as Deserialize>::deserialize(from)?;
    Ok(ifpdf_view_marks::overlap_rows(&stored))
}

/// The curves chosen for the spot inks, each entry read alone.
fn read_flexo_inks<'de, D: serde::Deserializer<'de>>(
    from: D,
) -> Result<BTreeMap<String, ifpdf_view_qc::Of>, D::Error> {
    use ifpdf_view_qc::Of;
    let stored = <serde_json::Value as Deserialize>::deserialize(from)?;
    let stored = match stored {
        serde_json::Value::Object(entries) => entries,
        _ => serde_json::Map::new(),
    };
    let read = stored.into_iter().filter_map(|(ink, word)| {
        let of = Of::deserialize(word).ok();
        let of = of.filter(|of| *of != Of::Common && Of::process(&ink).is_none());
        if of.is_none() {
            // The ink's name stays out of the log.
            tracing::warn!("a stored curve of an ink not known: dropped alone");
        }
        Some((ink, of?))
    });
    Ok(read.collect())
}

fn overlap_any_default() -> bool {
    true
}

fn flexo_prints_default() -> u32 {
    ifpdf_view_qc::PRINTS
}

fn flexo_range_default() -> u32 {
    ifpdf_view_qc::RANGE[0]
}

fn misregistration_default() -> u32 {
    ifpdf_view_qc::APART[0]
}

fn repeat_by_default() -> String {
    RepeatBox::default().name().to_string()
}

fn repeat_copies_default() -> String {
    crate::RepeatCopies::default().name().to_string()
}

fn is_repeat_copies_default(copies: &String) -> bool {
    *copies == repeat_copies_default()
}

fn plate_trim_default() -> [u32; 2] {
    [crate::PLATE_TRIM[1]; 2]
}

fn is_plate_trim_default(amounts: &[u32; 2]) -> bool {
    *amounts == plate_trim_default()
}

fn overhang_default() -> [u32; 2] {
    [crate::OVERHANG[1]; 2]
}

fn is_overhang_default(amounts: &[u32; 2]) -> bool {
    *amounts == overhang_default()
}

/// The own frame of an artwork's page: the document's SHA-256
/// in hex, the page from 0, and the frame in its default user space.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnFrame {
    pub document: String,
    pub page: usize,
    pub left: f64,
    pub bottom: f64,
    pub right: f64,
    pub top: f64,
}

/// The own frames, each read alone: one that is no frame is dropped; of more than
/// [`crate::OWN_FRAMES`] the last.
fn read_own_frames<'de, D: serde::Deserializer<'de>>(to: D) -> Result<Vec<OwnFrame>, D::Error> {
    let values: Vec<serde_json::Value> = Deserialize::deserialize(to)?;
    let frame = |value: serde_json::Value| serde_json::from_value::<OwnFrame>(value).ok();
    let sound = |one: &OwnFrame| {
        let sides = [one.left, one.bottom, one.right, one.top];
        sides.iter().all(|side| side.is_finite()) && one.left < one.right && one.bottom < one.top
    };
    let mut frames: Vec<OwnFrame> = values.into_iter().filter_map(frame).filter(sound).collect();
    let over = frames.len().saturating_sub(crate::OWN_FRAMES);
    frames.drain(..over);
    Ok(frames)
}

/// The step of an ink's shape for an artwork's page: the
/// document's SHA-256 in hex, the page from 0, and the step across and down in points, along the
/// page as it is shown before the view is turned.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InkStep {
    pub document: String,
    pub page: usize,
    pub width: f64,
    pub height: f64,
}

/// The steps, each read alone: one that is no step is dropped; of more than
/// [`crate::INK_STEPS`] the last.
fn read_ink_steps<'de, D: serde::Deserializer<'de>>(to: D) -> Result<Vec<InkStep>, D::Error> {
    let values: Vec<serde_json::Value> = Deserialize::deserialize(to)?;
    let step = |value: serde_json::Value| serde_json::from_value::<InkStep>(value).ok();
    let sound = |one: &InkStep| {
        [one.width, one.height]
            .iter()
            .all(|side| side.is_finite() && *side > 0.0)
    };
    let mut steps: Vec<InkStep> = values.into_iter().filter_map(step).filter(sound).collect();
    let over = steps.len().saturating_sub(crate::INK_STEPS);
    steps.drain(..over);
    Ok(steps)
}

fn units_default() -> String {
    Units::default().short().to_string()
}

fn seam_lines_default() -> bool {
    true
}

fn layout_faults_default() -> bool {
    true
}

fn flexo_way_default() -> String {
    "numbers".to_string()
}

fn flexo_plates_default() -> bool {
    true
}

fn flexo_graph_default() -> bool {
    true
}

fn deeper_map_default() -> bool {
    true
}

fn guard_default() -> bool {
    true
}

fn thumbnail_size_default() -> f64 {
    THUMBNAIL_SIZE[0]
}

fn help_text_default() -> u32 {
    HELP_TEXT[0]
}

fn around_default() -> String {
    crate::Around::default().name().to_string()
}

fn prepare_default() -> bool {
    false
}

fn object_profiles_default() -> bool {
    true
}

fn display_profile_default() -> bool {
    true
}

fn overlay_default() -> String {
    crate::OverlayMode::default().name().to_string()
}

fn process_default() -> bool {
    false
}

fn free_on_close_default() -> bool {
    true
}

fn tile_disk_place_default() -> String {
    CacheIn::default().name().to_string()
}

fn free_disk_on_close_default() -> bool {
    true
}

fn rest_order_default() -> String {
    crate::RestOrder::default().name().to_string()
}

fn objects_view_default() -> String {
    ObjectsView::default().name().to_string()
}

fn is_objects_view_default(view: &String) -> bool {
    *view == objects_view_default()
}

fn checks_default() -> String {
    crate::updates::Checks::Ask.name().to_string()
}

fn is_checks_default(checks: &String) -> bool {
    *checks == checks_default()
}

fn language_default() -> String {
    LANGUAGES[0].to_string()
}

fn tile_memory_default() -> u32 {
    NO_TILE_MEMORY
}

fn tile_disk_default() -> u32 {
    4
}

fn keep_logs_default() -> bool {
    true
}

fn smoothing_default() -> bool {
    true
}

fn smoothing_grid_default() -> u8 {
    crate::Smoothing::default().grid
}

fn meter_ppi_default() -> u32 {
    ifpdf_view_qc::METER_PPI[0]
}

fn coverage_limit_default() -> u32 {
    ifpdf_view_qc::LIMIT[0]
}

/// A width clamped to `[least, most]`; a width that is not a number is the default.
pub(crate) fn clamp(width: f64, [default, least, most]: [f64; 3]) -> f64 {
    if width.is_finite() {
        width.clamp(least, most)
    } else {
        default
    }
}

impl PanelLayout {
    /// The side panel shown, no drawer open, the default widths, every side panel open and unfolded
    /// in registration order.
    pub fn defaults(panels: &[PanelSpec]) -> PanelLayout {
        PanelLayout {
            side: true,
            drawer: None,
            drawer_width: DRAWER_WIDTH[0],
            side_width: SIDE_WIDTH[0],
            sections: Vec::new(),
        }
        .merge(panels)
    }

    /// A stored layout against today's panels: an id no longer registered stays where it
    /// was; a side panel missing comes open and unfolded before the first listed side panel
    /// registered after it, with none to the end; a drawer with a full mode has an entry too, a
    /// missing one at the end; an open drawer that is not a registered drawer closes;
    /// the widths are clamped.
    pub(crate) fn merge(mut self, panels: &[PanelSpec]) -> PanelLayout {
        let mut seen: Vec<String> = Vec::new();
        self.sections.retain(|section| {
            let first = !seen.contains(&section.id);
            seen.push(section.id.clone());
            first
        });
        let sides: Vec<&PanelSpec> = panels.iter().filter(|spec| spec.is_side()).collect();
        for (index, spec) in sides.iter().enumerate() {
            if self.section(spec.id).is_none() {
                let after = sides.get(index + 1..).unwrap_or_default();
                let before = (self.sections.iter())
                    .position(|section| after.iter().any(|next| next.id == section.id));
                let at = before.unwrap_or(self.sections.len());
                self.sections.insert(at, SectionState::new(spec.id));
            }
        }
        for spec in panels {
            if spec.is_drawer() && spec.full_mode && self.section(spec.id).is_none() {
                self.sections.push(SectionState::new(spec.id));
            }
        }
        if self
            .drawer
            .as_deref()
            .is_some_and(|id| !panels.iter().any(|p| p.is_drawer() && p.id == id))
        {
            self.drawer = None;
        }
        self.drawer_width = clamp(self.drawer_width, DRAWER_WIDTH);
        self.side_width = clamp(self.side_width, SIDE_WIDTH);
        self
    }

    /// The state of the section `id`.
    pub fn section(&self, id: &str) -> Option<&SectionState> {
        self.sections.iter().find(|section| section.id == id)
    }
}



#[derive(Default, Deserialize)]
#[serde(default)]
struct FormerFiles {
    files_in: String,
    files_inside: String,
}

impl Arrangement {
    /// The toolbar shown, the panels by [`PanelLayout::defaults`], every setting its default.
    pub fn defaults(panels: &[PanelSpec]) -> Arrangement {
        Arrangement {
            version: VERSION,
            toolbar: true,
            layout: PanelLayout::defaults(panels),
            arrangements: BTreeMap::new(),
            meter_ppi: meter_ppi_default(),
            coverage_limit: coverage_limit_default(),
            keep_logs: keep_logs_default(),
            smoothing: smoothing_default(),
            smoothing_grid: smoothing_grid_default(),
            piece: 0,
            line_weight: line_weight_default(),
            language: language_default(),
            objects_view: objects_view_default(),
            checks: checks_default(),
            tile_memory_mib: tile_memory_default(),
            blink_every: blink_every_default(),
            differences_fading: differences_fading_default(),
            comparison_bar: comparison_bar_default(),
            tile_disk_gib: tile_disk_default(),
            tile_disk_place: tile_disk_place_default(),
            free_on_close: free_on_close_default(),
            free_disk_on_close: free_disk_on_close_default(),
            debug_panel: false,
            around: around_default(),
            rest_order: rest_order_default(),
            prepare: prepare_default(),
            object_profiles: object_profiles_default(),
            display_profile: display_profile_default(),
            overlay: overlay_default(),
            process: process_default(),
            minimum_dot: minimum_dot_default(),
            break_color: mark_color_default(),
            break_fading: break_fading_default(),
            hybrid_fading: hybrid_fading_default(),
            wireframe_images: true,
            coverage_color: mark_color_default(),
            coverage_fading: coverage_fading_default(),
            overlap_color: mark_color_default(),
            overlap_fading: overlap_fading_default(),
            overlap_any: overlap_any_default(),
            overlap_inks: overlap_inks_default(),
            flexo_prints: flexo_prints_default(),
            flexo_range: flexo_range_default(),
            flexo_graph: flexo_graph_default(),
            flexo_whole: false,
            flexo_way: flexo_way_default(),
            flexo_curve: None,
            flexo_plates: flexo_plates_default(),
            flexo_curve_dot: None,
            flexo_inks: BTreeMap::new(),
            flexo_curve_prints: flexo_prints_default(),
            flexo_curve_prints_on: false,
            gauge_sizes: Vec::new(),
            displays: Vec::new(),
            methods: Vec::new(),
            gauge_color: gauge_color_default(),
            gauge_fading: gauge_fading_default(),
            gauge_snap: gauge_snap_default(),
            gauge_estimate: false,
            deeper_tools: Vec::new(),
            deeper: deeper_default(),
            deeper_reticle: reticle_default(),
            deeper_map: deeper_map_default(),
            guard: guard_default(),
            thumbnail_size: thumbnail_size_default(),
            help_text: help_text_default(),
            misregistration: misregistration_default(),
            repeat_by: repeat_by_default(),
            seam_lines: seam_lines_default(),
            layout_faults: layout_faults_default(),
            seam_color: mark_color_default(),
            repeat_own: false,
            own_frames: Vec::new(),
            repeat_ink: false,
            frame_ink: String::new(),
            ink_shape: false,
            ink_steps: Vec::new(),
            repeat_copies: repeat_copies_default(),
            plate_trim: false,
            plate_trim_amounts: plate_trim_default(),
            overhang: false,
            overhang_amounts: overhang_default(),
            staggered_cut: false,
            die_ink: String::new(),
            units: units_default(),
            wheel: wheel_default(),
            wheel_shift: wheel_shift_default(),
            wheel_primary: wheel_primary_default(),
            files_new: files_new_default(),
            files_outside: files_outside_default(),
            file_changed: file_changed_default(),
            barcode_popups: barcode_popups_default(),
            extension_settings: BTreeMap::new(),
            extensions: BTreeMap::new(),
            key_set: Value::Null,
            key_sets: Value::Null,
            choices_only: true,
            choices_only_all: true,
            modes_parted: true,
        }
        .merge(panels)
    }

    /// A stored arrangement against today's panels: the usual layout by the merge of its own, every
    /// setting held to its bounds. The arrangements by name are the session's to bring to the panels.
    pub fn merge(mut self, panels: &[PanelSpec]) -> Arrangement {
        self.layout = self.layout.merge(panels);
        self.thumbnail_size = clamp(self.thumbnail_size, THUMBNAIL_SIZE);
        let [_, least, most] = HELP_TEXT;
        self.help_text = self.help_text.clamp(least, most);
        let [_, least, most] = ifpdf_view_qc::METER_PPI;
        self.meter_ppi = self.meter_ppi.clamp(least, most);
        let [_, least, most] = ifpdf_view_qc::LIMIT;
        self.coverage_limit = self.coverage_limit.clamp(least, most);
        if !matches!(self.smoothing_grid, 2 | 4) {
            self.smoothing_grid = smoothing_grid_default();
        }
        if !PIECE_SIZES.contains(&self.piece) {
            self.piece = 0;
        }
        if !LINE_WEIGHTS.contains(&self.line_weight) {
            self.line_weight = 0;
        }
        self.around = crate::Around::of(&self.around).name().to_string();
        self.rest_order = crate::RestOrder::of(&self.rest_order).name().to_string();
        self.minimum_dot = curve::clamp_dot(self.minimum_dot);
        // A ready color's name, else `#rrggbb`; any other words the default.
        for color in [
            &mut self.break_color,
            &mut self.coverage_color,
            &mut self.overlap_color,
            &mut self.seam_color,
        ] {
            *color = quality::MarkColor::of(color).name();
        }
        for percent in [
            &mut self.break_fading,
            &mut self.hybrid_fading,
            &mut self.coverage_fading,
            &mut self.overlap_fading,
        ] {
            *percent = quality::clamp_fading(i64::from(*percent));
        }
        self.gauge_color = quality::MarkColor::or(&self.gauge_color, gauge::COLOR_DEFAULT).name();
        self.gauge_fading = quality::clamp_fading(i64::from(self.gauge_fading));
        self.deeper = deeper_of(self.deeper);
        self.deeper_reticle = Reticle::of(&self.deeper_reticle).name().to_string();
        let ([_, least, _], [_, most]) = (ifpdf_view_qc::DOT, ifpdf_view_qc::RANGE);
        let (prints, range) = (self.flexo_prints, self.flexo_range);
        if !(least <= prints && prints < range && range <= most) {
            self.flexo_prints = flexo_prints_default();
            self.flexo_range = flexo_range_default();
        }
        if !matches!(self.flexo_way.as_str(), "numbers" | "curve") {
            self.flexo_way = flexo_way_default();
        }
        if self
            .flexo_curve
            .as_ref()
            .is_some_and(|stored| !stored.curve.is_sound())
        {
            // The path stays out of the log.
            tracing::warn!("a stored curve of Simulate Flexo out of order: dropped alone");
            self.flexo_curve = None;
        }
        let [_, least, most] = ifpdf_view_qc::DOT;
        if self
            .flexo_curve_dot
            .is_some_and(|dot| dot != 0 && !(least..=most).contains(&dot))
        {
            self.flexo_curve_dot = None;
        }
        if !(1..=999).contains(&self.flexo_curve_prints) {
            self.flexo_curve_prints = flexo_prints_default();
        }
        if self.misregistration > ifpdf_view_qc::APART[1] {
            self.misregistration = misregistration_default();
        }
        self.repeat_by = RepeatBox::of(&self.repeat_by).name().to_string();
        self.repeat_copies = crate::RepeatCopies::of(&self.repeat_copies)
            .name()
            .to_string();
        let within = |[least, _, most]: [u32; 3]| {
            move |amount: &u32| *amount == 0 || (least..=most).contains(amount)
        };
        if !self
            .plate_trim_amounts
            .iter()
            .all(within(crate::PLATE_TRIM))
        {
            self.plate_trim_amounts = plate_trim_default();
        }
        if !self.overhang_amounts.iter().all(within(crate::OVERHANG)) {
            self.overhang_amounts = overhang_default();
        }
        let over = self.own_frames.len().saturating_sub(crate::OWN_FRAMES);
        self.own_frames.drain(..over);
        let over = self.ink_steps.len().saturating_sub(crate::INK_STEPS);
        self.ink_steps.drain(..over);
        self.units = Units::of(&self.units).short().to_string();
        for (word, held) in [
            (&mut self.wheel, WheelHeld::None),
            (&mut self.wheel_shift, WheelHeld::Shift),
            (&mut self.wheel_primary, WheelHeld::Primary),
        ] {
            *word = WheelDoes::of(word, held).name().to_string();
        }
        self.files_new = FilesNew::of(&self.files_new).name().to_string();
        self.files_outside = FilesOutside::of(&self.files_outside).name().to_string();
        self.file_changed = FileChanged::of(&self.file_changed).name().to_string();
        if !LANGUAGES.contains(&self.language.as_str()) {
            self.language = language_default();
        }
        self.objects_view = ObjectsView::of(&self.objects_view).name().to_string();
        self.checks = crate::updates::Checks::of(&self.checks).name().to_string();
        if !TILE_MEMORY_MIB.contains(&self.tile_memory_mib) {
            self.tile_memory_mib = tile_memory_default();
        }
        self.differences_fading = quality::clamp_fading(i64::from(self.differences_fading));
        if !BLINK_EVERY.contains(&self.blink_every) {
            self.blink_every = blink_every_default();
        }
        if !TILE_DISK_GIB.contains(&self.tile_disk_gib) {
            self.tile_disk_gib = tile_disk_default();
        }
        self.tile_disk_place = CacheIn::of(&self.tile_disk_place).name().to_string();
        self.version = VERSION;
        self
    }

    /// The stored form: JSON, the fields in the struct's order; the values that have a default
    /// only while not the default: `language`, `keep_logs`, `debug_panel`, the meter's ppi, the
    /// coverage limit, smoothing and its grid, the two cache bounds, the disk cache's place, `piece`,
    /// `line_weight`, `around`, `rest_order`, Highlight Break's three, Total ink coverage's two,
    /// Highlight Overprints' four, the Size Gauge's three, the deeper zoom's four, the unit of
    /// lengths, `overlay`, `process`, `checks` and `objects_view`.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Whether `text` was written by a newer program: by its `version` alone, for a newer form may
    /// well not parse as this one.
    pub fn is_newer(text: &str) -> bool {
        let value = serde_json::from_str::<Value>(text).ok();
        let version = value.and_then(|value| value.get("version")?.as_u64());
        version.is_some_and(|version| version > u64::from(VERSION))
    }

    /// Reads the stored form; refuses text that does not parse and any version but 1
    /// (`arrangement.read`). A form without the mark `choices_only` loses the former defaults of
    /// the ring and its order; one without `choices_only_all`, the former default grid 4
    /// and Memory Cache 1024. The form written next carries the marks, so once.
    pub fn from_json(text: &str) -> Result<Arrangement, Error> {
        let mut arrangement: Arrangement = serde_json::from_str(text)
            .map_err(|error| Error::new("arrangement.read").arg("reason", error))?;
        if arrangement.version != VERSION {
            return Err(Error::new("arrangement.read")
                .arg("reason", format!("version {}", arrangement.version)));
        }
        if !arrangement.choices_only {
            if arrangement.around == FORMER_AROUND {
                arrangement.around = around_default();
            }
            if arrangement.rest_order == FORMER_REST_ORDER {
                arrangement.rest_order = rest_order_default();
            }
            arrangement.choices_only = true;
        }
        if !arrangement.choices_only_all {
            if arrangement.smoothing_grid == FORMER_GRID {
                arrangement.smoothing_grid = smoothing_grid_default();
            }
            if arrangement.tile_memory_mib == FORMER_MEMORY {
                arrangement.tile_memory_mib = tile_memory_default();
            }
            arrangement.choices_only_all = true;
        }
        if !arrangement.modes_parted {
            arrangement.part_modes();
        }
        // The form is never written with them again, so once.
        let former: FormerFiles = serde_json::from_str(text).unwrap_or_default();
        if former.files_in == "new-window" || former.files_inside == "new-window" {
            arrangement.files_new = FilesNew::Window.name().to_string();
        }
        if former.files_in == "front-window" {
            arrangement.files_outside = FilesOutside::Same.name().to_string();
        }
        Ok(arrangement)
    }

    /// Parts Hybrid Preview from Wireframe in a form of before,
    /// for a module's extension under the id `view.hybrid`: its settings, off their defaults, go
    /// to an entry of their own, and the switch that was both's stays off for both.
    fn part_modes(&mut self) {
        const MODES: &str = "view.modes";
        const HYBRID: &str = "view.hybrid";
        let clamped = |fading: Value| match fading.as_i64() {
            Some(fading) => u32::try_from(fading.clamp(0, 100)).ok(),
            None => fading.as_u64().map(|_| u32::MAX),
        };
        let (fading, images) = match self.extension_settings.get_mut(MODES) {
            None => (Some(self.hybrid_fading), Some(self.wireframe_images)),
            Some(entry) => {
                let fading = (entry.as_object_mut()).and_then(|both| both.remove("hybrid_fading"));
                let images = entry.get("wireframe_images").and_then(Value::as_bool);
                (fading.and_then(clamped), images)
            }
        };
        let fading = fading.unwrap_or_else(hybrid_fading_default).min(100);
        let images = images.unwrap_or(true);
        if fading != hybrid_fading_default() || !images {
            (self.extension_settings.entry(HYBRID.to_string()))
                .or_insert_with(|| json!({ "fading": fading, "images": images }));
        }
        if self.extensions.get(MODES) == Some(&false) {
            self.extensions.insert(HYBRID.to_string(), false);
        }
        self.modes_parted = true;
    }
}

/// The sections the side panel shows: in the arrangement's order, open, registered and with a
/// context that holds in `holding`. A section the user closed stays closed when its tool comes
/// back; a brought section stands at its place in the user's order. A window gives the panels it
/// offers ([`Session::offered_panels`]).
pub fn visible_sections<'p>(
    a: &PanelLayout,
    panels: impl IntoIterator<Item = &'p PanelSpec>,
    holding: Holding<'_>,
) -> Vec<&'p PanelSpec> {
    let panels: Vec<_> = panels.into_iter().collect();
    a.sections
        .iter()
        .filter(|section| section.open)
        .filter_map(|section| {
            (panels.iter())
                .find(|spec| spec.is_side() && spec.id == section.id)
                .copied()
        })
        .filter(|spec| spec.holds(holding))
        .collect()
}

/// A boolean setting: given, it sets; left out, it toggles.
pub(crate) fn flip(value: &mut bool, given: Option<bool>) {
    *value = given.unwrap_or(!*value);
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct IdSettings {
    id: String,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PageSettings {
    /// The page, from 1.
    page: usize,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ShownSettings {
    #[serde(default)]
    shown: Option<bool>,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DrawerSettings {
    id: String,
    #[serde(default)]
    shown: Option<bool>,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OpenSettings {
    id: String,
    #[serde(default)]
    open: Option<bool>,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FoldSettings {
    id: String,
    #[serde(default)]
    folded: Option<bool>,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FullSettings {
    id: String,
    #[serde(default)]
    full: Option<bool>,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MoveSettings {
    id: String,
    /// Places to move by: below 0 up, above 0 down; the result is clamped to the list.
    by: i64,
}

/// Which boundary a width is of.
#[derive(Clone, Copy, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Place {
    #[default]
    Drawer,
    Side,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WidthSettings {
    place: Place,
    /// Logical pixels; clamped.
    width: f64,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ThumbnailSettings {
    /// The width of a page's picture, logical pixels, 48 to 202.
    size: f64,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct HelpTextSettings {
    /// Percent, 100 to 200; absent, 100.
    #[serde(default)]
    percent: Option<i64>,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoSettings {}

/// A command on the window it runs in; headless it changes nothing.
struct OnWindow<S> {
    spec: Spec,
    act: fn(&mut Session, WindowId, S) -> Result<(), Error>,
}

impl<S> Command for OnWindow<S>
where
    S: Serialize + serde::de::DeserializeOwned + JsonSchema + Default + Send + Sync + 'static,
{
    type Settings = S;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        self.spec.clone()
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: S) -> Result<NoOutput, Error> {
        if let Some(window) = cx.window() {
            (self.act)(cx.session(), window, settings)?;
        }
        Ok(NoOutput {})
    }
}

impl Session {
    /// The id `id` is a registered panel that `fits` the command (`panel.unknown`), its extension
    /// on (`extension.off`).
    fn known_panel(&self, id: &str, fits: impl Fn(&PanelSpec) -> bool) -> Result<(), Error> {
        if !self.panels().iter().any(|p| p.id == id && fits(p)) {
            return Err(Error::new("panel.unknown").arg("id", id));
        }
        match self.panel_off(id) {
            Some(extension) => Err(self.off_error(extension)),
            None => Ok(()),
        }
    }

    /// The side panel shown, and its section `id` shown and unfolded.
    ///
    pub(crate) fn show_section(&mut self, window: WindowId, id: &str) {
        _ = self.arrange(window, |a, _| {
            a.side = true;
            if let Some(section) = a.sections.iter_mut().find(|x| x.id == id) {
                (section.open, section.folded) = (true, false);
            }
            Ok(())
        });
    }

    /// Brings the panel `id` before the person in `window`, or puts it away ([`PANEL_SHOW`]).
    fn show_panel(&mut self, window: WindowId, id: &str, shown: bool) -> Result<(), Error> {
        self.known_panel(id, |_| true)?;
        let of = |place: fn(&PanelSpec) -> bool| {
            let mut panels = self.panels().iter();
            panels.any(|panel| panel.id == id && place(panel))
        };
        let (side, inside) = (of(PanelSpec::is_side), of(PanelSpec::in_structure));
        // What stands in the view Structure is before the person with it.
        let id = if inside { crate::panels::OBJECTS } else { id };
        if inside && shown {
            return self.objects_go(window, ObjectsView::Structure);
        }
        if inside && self.objects_view(window) != ObjectsView::Structure {
            return Ok(());
        }
        if side && shown {
            self.show_section(window, id);
            return Ok(());
        }
        if !side && !shown && self.column(window) && self.open_drawer(window) == Some(id) {
            return Ok(());
        }
        self.arrange(window, |a, _| {
            if side {
                if let Some(section) = a.sections.iter_mut().find(|x| x.id == id) {
                    section.open = false;
                }
            } else if shown {
                a.drawer = Some(id.to_string());
            } else {
                a.drawer.take_if(|open| open == id);
            }
            Ok(())
        })
    }

    /// The panel `id` is before the person in `window`: its drawer is open, or the side panel is
    /// shown and its section shown and unfolded; and the window offers it: its extension is on, its
    /// tool is in hand. Of a panel offered by its extension's own answer
    /// ([`ifpdf_view_extension::PanelContext::Asked`]) that answer is taken for yes and is not asked
    /// for, unless View has stopped the extension for an error: then it is no. So this may be called
    /// anywhere, in an attendant too and under a lock your answers take. What you answer you know
    /// yourself. Where one drawer always stands open ([`Session::column`]) and the person chose none,
    /// it says which one does as the last round of the session saw it.
    pub fn in_sight(&self, window: WindowId, id: &str) -> bool {
        let Some(layout) = self.layout(window) else {
            return false;
        };
        let holding = Holding {
            unasked: true,
            ..self.holding(window)
        };
        let panels = self.offered_panels();
        let inside = panels
            .iter()
            .find(|panel| panel.id == id && panel.in_structure());
        if let Some(panel) = inside {
            return panel.holds(holding)
                && !self.is_differences(window)
                && self.objects_view(window) == ObjectsView::Structure
                && self.in_sight(window, crate::panels::OBJECTS);
        }
        if self.open_drawer(window) == Some(id) {
            let drawer = panels.iter().find(|panel| panel.id == id);
            return drawer.is_some_and(|panel| self.drawer_offered(window, panel, true));
        }
        layout.side
            && layout.section(id).is_some_and(|section| !section.folded)
            && (visible_sections(layout, panels, holding).iter()).any(|panel| panel.id == id)
    }
}

/// Registers the commands of the frame.
pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    // Group 1 is of the tabs.
    let window = |group: u16, order| MenuPlace::new(MenuId::Window, group + 1, order);
    r.command(OnWindow::<IdSettings> {
        spec: Spec::new(TOOL_PICK),
        act: |s, w, settings| s.pick_tool(w, &settings.id),
    })?;
    r.command(OnWindow::<PageSettings> {
        spec: Spec::new(PAGE_GO),
        act: |s, w, settings| {
            // With no document it goes on all the same: a window that waits says so.
            s.check_range(w, PAGE_GO, settings.page)?;
            s.go_to_page(w, |_, _| settings.page);
            Ok(())
        },
    })?;
    r.command(OnWindow::<ShownSettings> {
        spec: Spec::new(WINDOW_TOOLBAR).menu(window(1, 0)),
        act: |s, w, settings| {
            s.arrange_toolbar(w, settings.shown);
            Ok(())
        },
    })?;
    r.command(OnWindow::<ShownSettings> {
        spec: Spec::new(WINDOW_COMPARISON_BAR).menu(window(1, 1)),
        act: |s, _, settings| {
            let mut shown = s.comparison_bar();
            flip(&mut shown, settings.shown);
            s.set_application(|a| a.comparison_bar = shown);
            Ok(())
        },
    })?;
    r.command(OnWindow::<ShownSettings> {
        spec: Spec::new(WINDOW_SIDE).menu(window(1, 2)),
        act: |s, w, settings| {
            s.arrange(w, |a, _| {
                flip(&mut a.side, settings.shown);
                Ok(())
            })
        },
    })?;
    r.command(OnWindow::<DrawerSettings> {
        spec: Spec::new(PANEL_SHOW),
        act: |s, w, settings| s.show_panel(w, &settings.id, settings.shown.unwrap_or(true)),
    })?;
    r.command(OnWindow::<OpenSettings> {
        spec: Spec::new(WINDOW_DRAWER),
        act: |s, w, settings| {
            s.known_panel(&settings.id, PanelSpec::is_drawer)?;
            let stands = s.open_drawer(w) == Some(settings.id.as_str());
            let opens = settings.open.unwrap_or(!stands);
            if !opens && stands && s.column(w) {
                // There one is always open.
                return Ok(());
            }
            s.arrange(w, |a, _| {
                if opens {
                    a.drawer = Some(settings.id);
                } else {
                    a.drawer.take_if(|open| *open == settings.id);
                }
                Ok(())
            })
        },
    })?;
    r.command(OnWindow::<DrawerSettings> {
        spec: Spec::new(DRAWER_SHOWN),
        act: |s, w, settings| {
            if !s.in_named(w) {
                // There every drawer has its icon.
                return Err(Error::new("command.unavailable").arg("id", DRAWER_SHOWN.as_str()));
            }
            s.known_panel(&settings.id, PanelSpec::is_drawer)?;
            s.show_drawer(w, &settings.id, settings.shown);
            Ok(())
        },
    })?;
    r.command(OnWindow::<OpenSettings> {
        spec: Spec::new(WINDOW_SECTION),
        act: |s, w, settings| {
            s.known_panel(&settings.id, PanelSpec::is_side)?;
            s.arrange(w, |a, _| {
                if let Some(section) = a.sections.iter_mut().find(|x| x.id == settings.id) {
                    // Turned over as it is on the screen: with the side panel hidden no section
                    // is, and the one chosen comes with it, the others as they were kept.
                    let seen = a.side && section.open;
                    section.open = settings.open.unwrap_or(!seen);
                    a.side |= settings.open.is_none() && section.open;
                }
                Ok(())
            })
        },
    })?;
    r.command(OnWindow::<FoldSettings> {
        spec: Spec::new(SECTION_FOLD),
        act: |s, w, settings| {
            s.known_panel(&settings.id, PanelSpec::is_side)?;
            s.arrange(w, |a, _| {
                if let Some(section) = a.sections.iter_mut().find(|x| x.id == settings.id) {
                    flip(&mut section.folded, settings.folded);
                }
                Ok(())
            })
        },
    })?;
    r.command(OnWindow::<FullSettings> {
        spec: Spec::new(SECTION_FULL),
        act: |s, w, settings| {
            s.known_panel(&settings.id, |p| p.full_mode)?;
            s.arrange(w, |a, _| {
                if let Some(section) = a.sections.iter_mut().find(|x| x.id == settings.id) {
                    flip(&mut section.full, settings.full);
                }
                Ok(())
            })
        },
    })?;
    r.command(OnWindow::<MoveSettings> {
        spec: Spec::new(SECTION_MOVE),
        act: |s, w, settings| {
            s.known_panel(&settings.id, PanelSpec::is_side)?;
            let offered: Vec<_> = (s.offered_panels().into_iter())
                .filter(|p| p.is_side() && s.has_section(p, w))
                .map(|p| p.id)
                .collect();
            s.arrange(w, |a, _| {
                let Some(from) = a.sections.iter().position(|x| x.id == settings.id) else {
                    return Ok(());
                };
                // `by` counts only the sections that are open and offered: a closed one, one of
                // an extension absent or off, or one this window cannot have now is stepped over, not swapped with.
                let up = settings.by < 0;
                let mut near: Vec<usize> = a
                    .sections
                    .iter()
                    .enumerate()
                    .filter(|&(i, x)| {
                        (if up { i < from } else { i > from })
                            && x.open
                            && offered.contains(&x.id.as_str())
                    })
                    .map(|(i, _)| i)
                    .collect();
                if up {
                    near.reverse();
                }
                let steps = usize::try_from(settings.by.unsigned_abs()).unwrap_or(usize::MAX);
                // Up: before the last neighbor counted; down: after it (its index once `from` is
                // taken out).
                if let Some(&to) = near.iter().take(steps).next_back() {
                    let section = a.sections.remove(from);
                    a.sections.insert(to, section);
                }
                Ok(())
            })
        },
    })?;
    r.command(OnWindow::<WidthSettings> {
        spec: Spec::new(WINDOW_WIDTH),
        act: |s, w, settings| {
            if matches!(settings.place, Place::Drawer) && s.column(w) {
                s.widen_column(w, settings.width);
                return Ok(());
            }
            s.arrange(w, |a, _| {
                match settings.place {
                    Place::Drawer => a.drawer_width = clamp(settings.width, DRAWER_WIDTH),
                    Place::Side => a.side_width = clamp(settings.width, SIDE_WIDTH),
                }
                Ok(())
            })
        },
    })?;
    r.command(OnWindow::<ThumbnailSettings> {
        spec: Spec::new(THUMBNAILS_SIZE),
        act: |s, _, settings| {
            let size = clamp(settings.size, THUMBNAIL_SIZE);
            s.set_application(|a| a.thumbnail_size = size);
            Ok(())
        },
    })?;
    r.command(OnWindow::<HelpTextSettings> {
        spec: Spec::new(HELP_TEXT_SIZE),
        act: |s, _, settings| {
            let [usual, least, most] = HELP_TEXT;
            let percent = settings.percent.map_or(usual, |percent| {
                let percent = percent.clamp(i64::from(least), i64::from(most));
                u32::try_from(percent).unwrap_or(usual)
            });
            s.set_application(|a| a.help_text = percent);
            Ok(())
        },
    })?;
    r.command(OnWindow::<NoSettings> {
        spec: Spec::new(ARRANGEMENT_RESET).menu(window(5, 0)),
        act: |s, w, _| {
            s.reset_arrangement(w);
            Ok(())
        },
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::{Value, json};

    use super::{Arrangement, HelpTextStep, PanelLayout};
    use crate::jobs::Jobs;
    use crate::keys::{Chord, Key, Mods};
    use crate::methods::{KeptMethod, MethodKind, Methods};
    use crate::{
        Around, Registrar, RestOrder, RunContext, Session, StoredCurve, Units, ViewExtension,
    };

    /// a step from a size, at both ends and between two steps, and back to the usual one.
    #[test]
    fn the_steps_of_the_help_text() {
        let through = |step: HelpTextStep, first: u32| -> Vec<u32> {
            let next = |percent: &u32| Some(step.from(*percent)).filter(|next| next != percent);
            std::iter::successors(Some(first), next).collect()
        };
        assert_eq!(
            through(HelpTextStep::Larger, 100),
            [100, 110, 125, 150, 175, 200]
        );
        assert_eq!(
            through(HelpTextStep::Smaller, 200),
            [200, 175, 150, 125, 110, 100]
        );
        assert_eq!(HelpTextStep::Larger.from(130), 150);
        assert_eq!(HelpTextStep::Smaller.from(130), 125);
        assert_eq!(
            [100, 130, 200].map(|p| HelpTextStep::Usual.from(p)),
            [100; 3]
        );
        // The + of a US keyboard and the - beside it, both with Shift.
        let with_shift = [Key::Equal, Key::Minus]
            .map(|key| HelpTextStep::of(Chord::new(Mods::PRIMARY.with(Mods::SHIFT), key)));
        let steps = [HelpTextStep::Larger, HelpTextStep::Smaller];
        assert_eq!(with_shift, steps.map(Some));
    }

    /// each stored pair of the two former settings is carried into the two of now, once: the
    /// form written after has none of them, and a choice made later stays. Defect: a person's New
    /// Window is lost, or comes back at every start.
    #[test]
    fn the_former_settings_of_files_are_carried_over_once() {
        let plain: Value = serde_json::from_str(&Arrangement::defaults(&[]).to_json()).unwrap();
        for (outside, inside, new, same) in [
            (None, None, "tab", "new"),
            (None, Some("this-window"), "tab", "new"),
            (None, Some("new-window"), "window", "new"),
            (Some("new-window"), None, "window", "new"),
            (Some("new-window"), Some("this-window"), "window", "new"),
            (Some("new-window"), Some("new-window"), "window", "new"),
            (Some("front-window"), None, "tab", "same"),
            (Some("front-window"), Some("this-window"), "tab", "same"),
            (Some("front-window"), Some("new-window"), "window", "same"),
        ] {
            let row = format!("{outside:?}, {inside:?}");
            let mut stored = plain.clone();
            let object = stored.as_object_mut().unwrap();
            for (key, word) in [("files_in", outside), ("files_inside", inside)] {
                object.extend(word.map(|word| (key.to_string(), json!(word))));
            }
            let mut read = Arrangement::from_json(&stored.to_string()).unwrap();
            assert_eq!(
                (&*read.files_new, &*read.files_outside),
                (new, same),
                "{row}"
            );
            let again = Arrangement::from_json(&read.to_json()).unwrap();
            assert_eq!(again, read, "{row}");
            read.files_new = "tab".to_string();
            read.files_outside = "new".to_string();
            let again = Arrangement::from_json(&read.to_json()).unwrap();
            assert_eq!(again, read, "{row}: a later choice");
        }
    }












    #[test]
    fn the_application_settings_are_read_and_kept() {
        let mut stored: Value =
            serde_json::from_str(&Arrangement::defaults(&[]).to_json()).unwrap();
        let object = stored.as_object_mut().unwrap();
        for key in ["piece", "line_weight"] {
            assert!(!object.contains_key(key), "{key}: only a choice is stored");
        }
        for key in [
            "language",
            "keep_logs",
            "debug_panel",
            "tile_memory_mib",
            "blink_every",
            "differences_fading",
            "tile_disk_gib",
            "coverage_limit",
            "wheel",
            "wheel_shift",
            "wheel_primary",
            "files_new",
            "files_outside",
            "file_changed",
        ] {
            assert!(!object.contains_key(key), "{key}: only a choice is stored");
        }
        let settings = |a: &Arrangement| {
            (
                a.piece,
                a.language.clone(),
                a.tile_memory_mib,
                a.tile_disk_gib,
                a.debug_panel,
                a.line_weight,
            )
        };
        let defaults = (0, "en".to_string(), super::NO_TILE_MEMORY, 4, false, 0);
        fn breaks(a: &Arrangement) -> (u32, &str, u32) {
            (a.minimum_dot, &a.break_color, a.break_fading)
        }
        fn coverage(a: &Arrangement) -> (&str, u32) {
            (&a.coverage_color, a.coverage_fading)
        }
        fn overlap(a: &Arrangement) -> (&str, u32, bool, Value) {
            let rows = json!(a.overlap_inks);
            (&a.overlap_color, a.overlap_fading, a.overlap_any, rows)
        }
        fn repeat(a: &Arrangement) -> (&str, bool, bool, &str) {
            (&a.repeat_by, a.seam_lines, a.layout_faults, &a.seam_color)
        }
        fn flexo(a: &Arrangement) -> (u32, u32, bool, bool) {
            (a.flexo_prints, a.flexo_range, a.flexo_graph, a.flexo_whole)
        }


        fn curve(a: &Arrangement) -> (&str, Value, bool, Option<u32>, Value) {
            let stored = json!(a.flexo_curve);
            let (way, plates, dot) = (&a.flexo_way, a.flexo_plates, a.flexo_curve_dot);
            (way, stored, plates, dot, json!(a.flexo_inks))
        }
        let no_curve = ("numbers", Value::Null, true, None, json!({}));
        // The mouse wheel's three rows.
        fn wheel(a: &Arrangement) -> (&str, &str, &str) {
            (&a.wheel, &a.wheel_shift, &a.wheel_primary)
        }
        let first_wheel = ("zoom", "pages", "zoom");
        fn deeper(a: &Arrangement) -> (Value, u8, &str) {
            (json!(a.deeper_tools), a.deeper, &a.deeper_reticle)
        }
        fn gauge(a: &Arrangement) -> (Value, &str, u32, bool) {
            let sizes = json!(a.gauge_sizes);
            (sizes, &a.gauge_color, a.gauge_fading, a.gauge_estimate)
        }


        fn moved(a: &Arrangement) -> (Value, &str, u32, bool) {
            let entry = a.extension_settings.get(crate::gauge::GAUGE);
            let get = |key: &str| entry.and_then(|entry| entry.get(key));
            (
                get("sizes").cloned().unwrap_or_else(|| json!([])),
                get("color").and_then(Value::as_str).unwrap_or("blue"),
                get("fading")
                    .and_then(Value::as_u64)
                    .map_or(50, |f| f as u32),
                get("estimate").and_then(Value::as_bool).unwrap_or(false),
            )
        }
        let older = Arrangement::from_json(&stored.to_string()).unwrap();
        assert_eq!(settings(&older), defaults);

        let mut written = stored.clone();
        for (key, value) in [
            ("language", json!("en")),
            ("keep_logs", json!(true)),
            ("debug_panel", json!(false)),
        ] {
            written[key] = value;
        }
        let written = Arrangement::from_json(&written.to_string()).unwrap();
        assert_eq!(written, older, "the three at their defaults");
        assert_eq!(older.displays, [], "no width kept for a display");
        assert_eq!(older.methods, [], "no method kept");
        assert_eq!(curve(&older), no_curve);
        assert_eq!(older.coverage_limit, 300);
        assert_eq!(wheel(&older), first_wheel, "the words absent");
        // Once not the first, now it is: read the same and written no more.
        let mut zoomed = stored.clone();
        zoomed["wheel"] = json!("zoom");
        let zoomed = Arrangement::from_json(&zoomed.to_string()).unwrap();
        assert_eq!(wheel(&zoomed), first_wheel);
        assert!(!zoomed.to_json().contains("\"wheel\""), "not written");
        assert_eq!(older.files_new, "tab", "the word absent");
        assert_eq!(older.files_outside, "new", "the word absent");
        assert_eq!(older.file_changed, "notify", "the word absent");
        assert_eq!(overlap(&older), ("red", 75, true, json!([])));
        // The color a user chose before the rows is that of "Any".
        for (color, read) in [
            ("blue", "blue"),
            ("orange", "orange"),
            ("#7426cf", "#7426cf"),
            ("#FF8C00", "orange"),
        ] {
            let mut chosen = stored.clone();
            chosen["overlap_color"] = json!(color);
            let chosen = Arrangement::from_json(&chosen.to_string()).unwrap();
            let want = (read, 75, true, json!([]));
            assert_eq!(overlap(&chosen.merge(&[])), want, "{color}");
        }
        // The four tools' colors read as "Any"'s, a word nobody knows as the field's default.
        //
        fn color<'a>(a: &'a Arrangement, field: &str) -> &'a str {
            match field {
                "coverage_color" => &a.coverage_color,
                "break_color" => &a.break_color,
                "gauge_color" => &a.gauge_color,
                _ => &a.seam_color,
            }
        }
        for (field, default) in [
            ("coverage_color", "red"),
            ("break_color", "red"),
            ("gauge_color", "blue"),
            ("seam_color", "red"),
        ] {
            assert_eq!(color(&older, field), default, "{field} absent");
            for (stored_color, read) in [
                ("green", "green"),
                ("#7426cf", "#7426cf"),
                ("#FF8C00", "orange"),
                ("violet", default),
            ] {
                let mut chosen = stored.clone();
                chosen[field] = json!(stored_color);
                let chosen = Arrangement::from_json(&chosen.to_string()).unwrap();
                let merged = chosen.merge(&[]);
                assert_eq!(color(&merged, field), read, "{field}: {stored_color}");
            }
        }
        // (b)
        let object = stored.as_object_mut().unwrap();
        object.insert("piece".into(), json!(300));
        object.insert("line_weight".into(), json!(5));
        object.insert("language".into(), json!("de"));
        object.insert("tile_memory_mib".into(), json!(3000));
        object.insert("blink_every".into(), json!(50));
        object.insert("tile_disk_gib".into(), json!(7));
        object.insert("coverage_limit".into(), json!(900));
        object.insert("smoothing_grid".into(), json!(3));
        object.insert("minimum_dot".into(), json!(3));
        object.insert("break_color".into(), json!("violet"));
        object.insert("break_fading".into(), json!(101));
        object.insert("coverage_color".into(), json!("violet"));
        object.insert("coverage_fading".into(), json!(101));
        object.insert("overlap_color".into(), json!("violet"));
        object.insert("overlap_fading".into(), json!(101));
        object.insert("repeat_by".into(), json!("own"));
        object.insert("seam_color".into(), json!("violet"));
        object.insert("units".into(), json!("cm"));
        object.insert("wheel".into(), json!("off"));
        object.insert("wheel_shift".into(), json!("spin"));
        object.insert("files_new".into(), json!("pane"));
        object.insert("files_outside".into(), json!("pane"));
        object.insert("file_changed".into(), json!("ask"));
        let without = json!([{ "name": "Cap", "mm": 1.5, "upright": false }]);
        object.insert("gauge_sizes".into(), without.clone());
        let rows = json!([
            { "inks": "4+", "color": "green", "on": false },
            { "color": "blue", "on": true },
            { "inks": " 04+", "color": "blue", "on": true },
            { "inks": "3", "color": "#12345", "on": "no" },
            7,
        ]);
        object.insert("overlap_inks".into(), rows);
        // Of three methods the middle one is no entry.
        object.insert(
            "methods".into(),
            json!([
                { "name": "flexo", "kind": "opaque" },
                { "name": "Stamp", "kind": "thick" },
                { "name": "Stamp", "kind": "normal" },
            ]),
        );
        object.insert("misregistration".into(), json!(10_001));
        object.insert("thumbnail_size".into(), json!(500.0));
        object.insert("help_text".into(), json!(5000));
        // Gain up to under Prints at: neither is taken.
        object.insert("flexo_prints".into(), json!(400));
        object.insert("flexo_range".into(), json!(300));
        object.insert("flexo_way".into(), json!("profile"));
        object.insert("flexo_curve_dot".into(), json!(600));
        object.insert("flexo_curve_prints".into(), json!(1000));
        // Of the curves chosen for the inks a word of a later build, a process ink's and one that
        // is no word go alone.
        let words = json!({ "Gold": "none", "Silver": "gamut", "Cyan": "black", "Varnish": 7 });
        object.insert("flexo_inks".into(), words);
        let odd = Arrangement::from_json(&stored.to_string())
            .unwrap()
            .merge(&[]);
        assert_eq!(settings(&odd), defaults);
        assert_eq!(odd.blink_every, 800);
        assert_eq!(odd.coverage_limit, 500);
        assert_eq!(odd.smoothing_grid, 2, "a grid that is neither 2 nor 4");
        assert_eq!(breaks(&odd), (4, "red", 100));
        assert_eq!(coverage(&odd), ("red", 100));
        let left = json!([
            { "inks": "4+", "color": "green", "on": false },
            { "inks": "3", "color": "red", "on": true },
        ]);
        assert_eq!(overlap(&odd), ("red", 100, true, left));
        assert_eq!(repeat(&odd), ("trim", true, true, "red"));
        let method = |name: &str, kind| KeptMethod {
            name: name.into(),
            kind,
            percent: None,
        };
        let read = [
            method("flexo", MethodKind::Opaque),
            method("Stamp", MethodKind::Normal),
        ];
        assert_eq!(odd.methods, read, "each read alone");
        // a percent counts beside Not Set alone, a whole number from 1 to 99; an entry
        // with another is there without it. What is written is what a build without it reads.
        for (kind, percent, read) in [
            ("not-set", json!(60), Some(60)),
            ("not-set", json!(0), None),
            ("not-set", json!(300), None),
            ("not-set", json!("60"), None),
            ("opaque", json!(60), None),
        ] {
            let entry = |name| json!({ "name": name, "kind": kind, "percent": percent });
            let mut chosen = stored.clone();
            chosen["methods"] = json!([entry("Stamp"), entry("flexo")]);
            let chosen = Arrangement::from_json(&chosen.to_string()).unwrap();
            let written = |name| match read {
                Some(read) => json!({ "name": name, "kind": kind, "percent": read }),
                None => json!({ "name": name, "kind": kind }),
            };
            // A built-in that brings nothing is not kept.
            let brings = read.is_some() || kind != "not-set";
            let mut library = vec![written("Stamp")];
            if brings {
                library.insert(0, written("flexo"));
            }
            let kept = serde_json::to_value(Methods::of(&chosen.methods).kept()).unwrap();
            assert_eq!(kept, json!(library), "{kind} with {percent}");
        }
        assert_eq!(odd.units, "mm", "an unknown word");
        assert_eq!(wheel(&odd), first_wheel, "a word of a later build");
        assert_eq!(odd.files_new, "tab", "a word of a later build");
        assert_eq!(odd.files_outside, "new", "a word of a later build");
        assert_eq!(odd.file_changed, "notify", "a word of a later build");
        assert_eq!(
            gauge(&odd),
            (without, "blue", 50, false),
            "a size without a note"
        );
        assert_eq!(flexo(&odd), (50, 500, true, false));
        let (way, none, plates, dot, _) = no_curve;
        let gold = json!({ "Gold": "none" });
        assert_eq!(curve(&odd), (way, none, plates, dot, gold));
        let curve_prints = (odd.flexo_curve_prints, odd.flexo_curve_prints_on);
        assert_eq!(curve_prints, (50, false), "the old key over 99.9 %");
        // A stored curve out of order, or with a compensation of 255 steps: it alone is dropped.
        let sound = json!({ "path": "/a.dgc", "points": [[0.0, 0.0], [50.0, 60.0], [100.0, 100.0]],
            "compensation": [], "newer": false });
        let mut unordered = sound.clone();
        unordered["points"] = json!([[0.0, 0.0], [50.0, 60.0], [40.0, 45.0], [100.0, 100.0]]);
        let mut steps = sound.clone();
        steps["compensation"] = json!(vec![10.0; 255]);
        for (name, stored_curve, kept) in [
            ("sound", sound, true),
            ("out of order", unordered, false),
            ("255 steps", steps, false),
        ] {
            let mut with = stored.clone();
            with["flexo_curve"] = stored_curve;
            with["coverage_limit"] = json!(320);
            let read = Arrangement::from_json(&with.to_string())
                .unwrap()
                .merge(&[]);
            assert_eq!(read.flexo_curve.is_some(), kept, "{name}");
            assert_eq!(read.coverage_limit, 320, "{name}");
        }
        assert_eq!(odd.misregistration, 200, "over 10 mm");
        assert_eq!(odd.thumbnail_size, 202.0, "over the most");
        assert_eq!(odd.help_text, 200, "over the most");
        stored["help_text"] = json!(0);
        let odd = Arrangement::from_json(&stored.to_string())
            .unwrap()
            .merge(&[]);
        assert_eq!(odd.help_text, 100, "under the least");
        let far = Arrangement {
            flexo_range: 1001,
            ..odd
        };
        assert_eq!(flexo(&far.merge(&[])), (50, 500, true, false));
        // (c)
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        registrar.give_points(&mut session).unwrap();
        // An extension's own settings, as its query of saving keeps them.
        let mut start = session.start_arrangement().clone();
        let own = json!({ "big": true });
        start
            .extension_settings
            .insert("sample".into(), own.clone());
        // Barcodes' entry as an older build wrote it: a key it has no use for stays beside the one
        // it writes.
        (start.extension_settings).insert(crate::BARCODES.into(), json!({ "page": true }));
        // The library as it keeps itself: a built-in at Not Set is not kept, the user's own is.
        let given = [
            method("offset", MethodKind::NotSet),
            method("Stamp", MethodKind::NotSet),
            method("flexo", MethodKind::Opaque),
        ];
        start.methods = Methods::of(&given).kept();
        let library = [
            method("flexo", MethodKind::Opaque),
            method("Stamp", MethodKind::NotSet),
        ];
        assert_eq!(start.methods, library);
        session.set_start_arrangement(start);
        let window = session.open_window();
        let other = session.open_window();
        let jobs = Jobs::new(1, None);
        let run = |session: &mut Session, id: &str, settings: Value| {
            let mut cx = RunContext::new(session, Some(window), &jobs);
            registrar
                .registry()
                .run_json(&mut cx, id, settings)
                .unwrap_or_else(|error| panic!("{id}: {error}"));
        };
        for (id, settings) in [
            ("window.toolbar", json!({ "shown": false })),
            ("meter.ppi", json!({ "ppi": 600 })),
            ("meter.limit", json!({ "percent": 280 })),
            ("log.keep", json!({ "on": false })),
            ("app.smoothing", json!({ "mode": "4x4" })),
            ("app.piece", json!({ "size": "512" })),
            ("app.lineweight", json!({ "width": "3" })),
            ("app.language", json!({ "language": "ru" })),
            ("app.cache.memory", json!({ "mib": 2048 })),
            ("app.cache.disk", json!({ "gib": 16 })),
            ("app.debug", json!({ "on": true })),
            ("check.dot", json!({ "percent": 3.0 })),
            ("break.color", json!({ "color": "green" })),
            ("break.fading", json!({ "percent": 50 })),
            ("coverage.color", json!({ "color": "blue" })),
            ("coverage.fading", json!({ "percent": 90 })),
            ("overlap.color", json!({ "color": "magenta" })),
            ("overlap.fading", json!({ "percent": 60 })),
            ("overlap.show", json!({})),
            ("overlap.add", json!({ "inks": "4+" })),
            ("overlap.add", json!({ "color": "#7426CF" })),
            ("overlap.show", json!({ "inks": "4+", "on": false })),
            ("flexo.prints", json!({ "percent": 6.5 })),
            ("flexo.range", json!({ "percent": 40 })),
            ("flexo.graph", json!({ "open": false, "whole": true })),
            ("misregistration.apart", json!({ "apart": 0.4 })),
            ("tool.deeper", json!({ "tool": "view.tape", "on": true })),
            ("app.deeper", json!({ "times": 2 })),
            ("app.deeper.reticle", json!({ "reticle": "crosshair" })),
            // Under the least, taken as the least.
            ("view.thumbnails.size", json!({ "size": 1 })),
            ("help.text.size", json!({ "percent": 5000 })),
            ("repeat.by", json!({ "frame": "bleed" })),
            ("repeat.on", json!({ "on": true })),
            ("repeat.lines", json!({ "on": false })),
            ("repeat.faults", json!({ "on": false })),
            ("repeat.color", json!({ "color": "green" })),
            ("view.units", json!({ "unit": "in" })),
            ("app.wheel", json!({ "held": "none", "does": "up-down" })),
            ("app.wheel", json!({ "held": "primary", "does": "off" })),
            ("app.files.new", json!({ "in": "window" })),
            ("app.files.outside", json!({ "in": "same" })),
            ("app.changed", json!({ "do": "reload" })),
            ("gauge.keep", json!({ "size": 2, "name": "Cap" })),
            ("gauge.note", json!({ "place": 1, "note": "page 12" })),
            ("gauge.color", json!({ "color": "red" })),
            ("gauge.fading", json!({ "percent": 20 })),
            ("gauge.snap", json!({ "on": false })),
            ("gauge.estimate", json!({ "on": true })),
            ("barcodes.popups", json!({ "on": false })),
        ] {
            run(&mut session, id, settings);
        }
        // A curve whose 5 % was measured three times, as 12, 12 and 12.1.
        let folder = std::env::temp_dir().join(format!("ifpdf-1-34-c4-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("press.csv");
        let bytes = b"1;3\n5;12\n5;12\n5;12.1\n50;70\n";
        std::fs::write(&file, bytes).unwrap();
        let load = |session: &mut Session, file: &std::path::Path| {
            run(session, "flexo.curve", json!({ "path": file }));
            while session.busy() {
                std::thread::sleep(std::time::Duration::from_millis(5));
                session.poll(&jobs);
            }
            json!(session.flexo_curve())
        };
        // One curve for all inks is stored as it was before there was one per ink.
        let points = [
            [0.0, 0.0],
            [1.0, 3.0],
            [5.0, 12.0333],
            [50.0, 70.0],
            [100.0, 100.0],
        ];
        let one = json!({ "path": file, "points": points, "compensation": [], "newer": false });
        assert_eq!(load(&mut session, &file), one);
        let file = folder.join("press.acv");
        let bytes = ifpdf_view_document::testing::made_acv(4);
        std::fs::write(&file, &bytes).unwrap();
        load(&mut session, &file);
        for (id, settings) in [
            (
                "flexo.ink",
                json!({ "ink": "PANTONE 485 C", "curve": "none" }),
            ),
            ("flexo.plates", json!({ "compensated": false })),
            ("check.dot", json!({ "percent": 2.5 })),
            ("flexo.prints", json!({ "percent": 7.5, "on": true })),
        ] {
            run(&mut session, id, settings);
        }
        run(
            &mut session,
            "app.extension",
            json!({ "id": "view.flexo", "on": false }),
        );
        std::fs::remove_dir_all(&folder).unwrap();
        let read = Arc::new(ifpdf_view_qc::Curve::read(&bytes).unwrap());
        let path = file.to_string_lossy().into_owned();
        let of_file = StoredCurve { path, curve: read };
        let chosen = json!({ "PANTONE 485 C": "none" });
        let curved = ("curve", json!(of_file), false, Some(25), chosen);
        assert_eq!(curve(session.arrangement(window).unwrap()), curved);
        assert!(!session.arrangement(window).unwrap().toolbar);
        let opened = session.open_window();
        let units = |session: &Session| {
            [window, other, opened].map(|window| session.view(window).unwrap().units())
        };
        assert_eq!(units(&session), [Units::Inches; 3], "every window's");
        run(&mut session, "window.arrangement.reset", json!({}));
        assert_eq!(units(&session), [Units::Inches; 3], "after the reset");
        let late = session.open_window();
        assert_eq!(session.view(late).unwrap().units(), Units::Inches);
        let frame = session.arrangement(window).unwrap();
        assert!(frame.toolbar, "the layout reset");
        assert_eq!(
            (
                frame.meter_ppi,
                frame.keep_logs,
                frame.smoothing,
                frame.smoothing_grid
            ),
            (600, false, true, 4)
        );
        let beside = session.arrangement(other).unwrap();
        let entry = |a: &Arrangement| a.extension_settings.get("view.coverage").cloned();
        assert_eq!(entry(beside), entry(frame), "every frame's");
        assert_eq!(frame.methods, library, "kept by Reset Layout");
        assert_eq!(beside.methods, library, "every frame's");
        assert_eq!(settings(frame), (512, "ru".to_string(), 2048, 16, true, 3));
        let sizes = [frame, beside].map(|a| a.thumbnail_size);
        assert_eq!(sizes, [48.0; 2], "every frame's, kept by Reset Layout");
        let sizes = [frame, beside].map(|a| a.help_text);
        assert_eq!(sizes, [200; 2], "every frame's, kept by Reset Layout");
        // Highlight Break's look, Total ink coverage's and Highlight Overprints' settings are
        // their extensions' entries; the minimum dot is the press's.
        assert_eq!(frame.minimum_dot, 30);
        let rows = json!([
            { "inks": "4+", "color": "blue", "on": false },
            { "inks": "2", "color": "#7426cf", "on": true },
        ]);
        assert_eq!(repeat(frame), ("bleed", false, false, "green"));
        assert_eq!(curve(frame), curved, "kept by Reset Layout");
        assert_eq!(deeper(frame), (json!(["view.tape"]), 2, "crosshair"));
        assert_eq!(
            wheel(frame),
            ("up-down", "pages", "off"),
            "kept by the reset"
        );
        assert_eq!(frame.files_new, "window", "kept by the reset");
        assert_eq!(frame.files_outside, "same", "kept by the reset");
        assert_eq!(frame.file_changed, "reload", "kept by the reset");
        let sizes = json!([{ "name": "Cap", "mm": 2.0, "upright": false, "note": "page 12" }]);
        assert_eq!(moved(frame), (sizes.clone(), "red", 20, true));
        assert_eq!(frame, session.start_arrangement());
        let switched = std::collections::BTreeMap::from([("view.flexo".to_string(), false)]);


        let gauge = json!({
            "sizes": sizes,
            "color": "red",
            "fading": 20,
            "snap": false,
            "estimate": true,
        });
        // Simulate Misregistration's distance and Simulate Flexo's numbers, the way Curve's
        // Prints at and the graph's are their extensions' own.
        let numbers = json!({ "prints": 65, "range": 400, "graph": false, "whole": true,
            "curve_prints": 75, "curve_prints_on": true });
        let owned = std::collections::BTreeMap::from([
            ("sample".to_string(), own),
            (
                crate::BARCODES.to_string(),
                json!({ "page": true, "popups": false }),
            ),
            (crate::gauge::GAUGE.to_string(), gauge),
            (
                "view.break".to_string(),
                json!({ "color": "green", "fading": 50 }),
            ),
            (
                "view.coverage".to_string(),
                json!({ "color": "blue", "fading": 90, "limit": 280 }),
            ),
            (
                "view.overlap".to_string(),
                json!({ "color": "magenta", "fading": 60, "any": false, "inks": rows }),
            ),
            (
                "view.misregistration".to_string(),
                json!({ "microns": 400 }),
            ),
            ("view.flexo".to_string(), numbers),
        ]);
        let extensions = |a: &Arrangement| (a.extensions.clone(), a.extension_settings.clone());
        assert_eq!(extensions(frame), (switched, owned), "kept by Reset Layout");
        let read = Arrangement::from_json(&frame.to_json()).unwrap();
        assert_eq!(extensions(&read), extensions(frame), "kept in the store");
        assert_eq!(read.methods, library, "kept in the store");
        let stored = Arrangement::from_json(&frame.to_json()).unwrap();
        assert_eq!(
            (breaks(&stored), coverage(&stored), flexo(&stored)),
            (breaks(frame), coverage(frame), flexo(frame))
        );
        assert_eq!(overlap(&stored), overlap(frame));
        assert_eq!(repeat(&stored), repeat(frame));
        assert_eq!(moved(&stored), moved(frame));
        assert_eq!(stored.units, "in");
        assert_eq!(
            wheel(&stored),
            ("up-down", "pages", "off"),
            "written, read back"
        );
        assert_eq!(curve(&stored), curved, "written and read");
        assert_eq!(
            stored.merge(&[]).flexo_curve,
            Some(of_file),
            "still sound, and the file's own to a look after it"
        );
    }





    #[test]
    fn the_repeat_settings_read_alone() {
        let stored: Value = serde_json::from_str(&Arrangement::defaults(&[]).to_json()).unwrap();
        let keys = [
            "repeat_own",
            "own_frames",
            "repeat_copies",
            "plate_trim",
            "plate_trim_amounts",
            "overhang",
            "overhang_amounts",
        ];
        for key in keys {
            assert!(stored.get(key).is_none(), "{key}");
        }
        let frame = |n: usize| {
            let document = format!("{n:064x}");
            json!({ "document": document, "page": 0, "left": 10.0, "bottom": 10.0, "right": 100.0, "top": 100.0 })
        };
        let mut object = stored.as_object().unwrap().clone();
        object.insert("repeat_copies".into(), json!("diagonal"));
        object.insert("plate_trim_amounts".into(), json!([500, 2_000]));
        object.insert("overhang_amounts".into(), json!([2_000, 50_001]));
        let frames = (1..=21).map(frame).collect();
        object.insert("own_frames".into(), Value::Array(frames));
        let read = Arrangement::from_json(&Value::Object(object).to_string())
            .unwrap()
            .merge(&[]);
        let defaults = Arrangement::defaults(&[]);
        assert_eq!(
            read.repeat_copies, defaults.repeat_copies,
            "an unknown word"
        );
        assert_eq!(read.plate_trim_amounts, defaults.plate_trim_amounts);
        assert_eq!(read.overhang_amounts, defaults.overhang_amounts);
        let kept: Vec<String> = read
            .own_frames
            .iter()
            .map(|one| one.document.clone())
            .collect();
        let last: Vec<String> = (2..=21).map(|n| format!("{n:064x}")).collect();
        assert_eq!(kept, last, "the last 20");
    }

    /// `piece`, `line_weight`, `around`, `rest_order`, Highlight Break's three, Total ink
    /// coverage's two, Highlight Overprints' four, Simulate Flexo's four,
    /// Simulate Misregistration's distance, Simulate Seamless Print's three,
    /// the unit of lengths, the meter's ppi, the coverage limit, smoothing and its
    /// grid and the two cache bounds; each choice is named alone and reads back; a default taken
    /// again is absent. The choices of the tools that are extensions are kept in their entries,
    /// their old keys never written again.
    #[test]
    fn only_a_choice_is_stored() {
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        let mut registrar = Registrar::new();
        registrar.add(&ViewExtension).unwrap();
        registrar.give_points(&mut session).unwrap();
        let window = session.open_window();
        let jobs = Jobs::new(1, None);
        let chosen = |session: &Session| -> Vec<(&str, Value)> {
            let text = session.start_arrangement().to_json();
            let read = Arrangement::from_json(&text).unwrap();
            assert_eq!(&read, session.start_arrangement(), "it reads back");
            let stored: Value = serde_json::from_str(&text).unwrap();
            let keys = [
                "piece",
                "line_weight",
                "around",
                "rest_order",
                "minimum_dot",
                "break_color",
                "break_fading",
                "coverage_color",
                "coverage_fading",
                "overlap_color",
                "overlap_fading",
                "overlap_any",
                "overlap_inks",
                "gauge_sizes",
                "gauge_color",
                "gauge_fading",
                "gauge_snap",
                "gauge_estimate",
                "deeper_tools",
                "deeper",
                "deeper_reticle",
                "deeper_map",
                "guard",
                "thumbnail_size",
                "help_text",
                "repeat_by",
                "seam_lines",
                "layout_faults",
                "seam_color",
                "units",
                "barcode_popups",
                "meter_dpi",
                "coverage_limit",
                "smoothing",
                "smoothing_grid",
                "tile_memory_mib",
                "tile_disk_gib",
            ];
            // The gauge's settings stand in its extension's entry, under the names of the keys
            // they moved from.
            let gauge = &stored["extension_settings"][crate::gauge::GAUGE];
            let moved = |key: &str| (key.strip_prefix("gauge_")).and_then(|name| gauge.get(name));
            let mut found: Vec<(&str, Value)> = keys
                .into_iter()
                .filter_map(|key| {
                    let value = stored.get(key).or_else(|| moved(key));
                    value.map(|value| (key, value.clone()))
                })
                .collect();
            // Any other extension's choices, in its own entry: an entry of
            // defaults alone holds none.
            let entries = stored.get("extension_settings").and_then(Value::as_object);
            let entries: serde_json::Map<String, Value> = (entries.into_iter().flatten())
                .filter(|(id, _)| *id != crate::gauge::GAUGE)
                .filter(|(_, entry)| entry.as_object().is_none_or(|entry| !entry.is_empty()))
                .map(|(id, entry)| (id.clone(), entry.clone()))
                .collect();
            if !entries.is_empty() {
                found.push(("extension_settings", Value::Object(entries)));
            }
            found
        };
        let mut stored: Value =
            serde_json::from_str(&session.start_arrangement().to_json()).unwrap();
        stored["deeper"] = json!(3);
        stored["deeper_tools"] = json!(["edit.tool.gone"]);
        stored["deeper_reticle"] = json!("gone");
        let read = Arrangement::from_json(&stored.to_string()).unwrap();
        let read = read.merge(session.panels());
        assert_eq!(read.deeper, 4, "times it cannot show");
        assert_eq!(read.deeper_reticle, "chevron", "a reticle there is not");
        assert_eq!(read.deeper_tools, ["edit.tool.gone"], "a tool not here now");
        assert_eq!(chosen(&session), [], "a fresh arrangement");
        // Seam lines are set only while they can be seen.
        let mut cx = RunContext::new(&mut session, Some(window), &jobs);
        (registrar
            .registry()
            .run_json(&mut cx, "repeat.on", json!({})))
        .expect("on");
        for (id, choice, default, stored) in [
            (
                "app.piece",
                json!({ "size": "512" }),
                json!({ "size": "auto" }),
                ("piece", json!(512)),
            ),
            (
                "app.lineweight",
                json!({ "width": "3" }),
                json!({ "width": "auto" }),
                ("line_weight", json!(3)),
            ),
            (
                "app.around",
                json!({ "size": "off" }),
                json!({ "size": "half" }),
                ("around", json!("off")),
            ),
            (
                "app.around.order",
                json!({ "order": "auto" }),
                json!({ "order": "sharp" }),
                ("rest_order", json!("auto")),
            ),
            (
                "check.dot",
                json!({ "percent": 1.5 }),
                json!({ "percent": 2 }),
                ("minimum_dot", json!(15)),
            ),
            (
                "break.color",
                json!({ "color": "blue" }),
                json!({ "color": "red" }),
                (
                    "extension_settings",
                    json!({ "view.break": { "color": "blue" } }),
                ),
            ),
            (
                "break.fading",
                json!({ "percent": 100 }),
                json!({ "percent": 75 }),
                (
                    "extension_settings",
                    json!({ "view.break": { "fading": 100 } }),
                ),
            ),
            (
                "coverage.color",
                json!({ "color": "green" }),
                json!({ "color": "red" }),
                (
                    "extension_settings",
                    json!({ "view.coverage": { "color": "green" } }),
                ),
            ),
            (
                "coverage.fading",
                json!({ "percent": 0 }),
                json!({ "percent": 50 }),
                (
                    "extension_settings",
                    json!({ "view.coverage": { "fading": 0 } }),
                ),
            ),
            (
                "overlap.color",
                json!({ "color": "green" }),
                json!({ "color": "red" }),
                (
                    "extension_settings",
                    json!({ "view.overlap": { "color": "green" } }),
                ),
            ),
            (
                "overlap.fading",
                json!({ "percent": 50 }),
                json!({ "percent": 75 }),
                (
                    "extension_settings",
                    json!({ "view.overlap": { "fading": 50 } }),
                ),
            ),
            (
                "overlap.show",
                json!({ "on": false }),
                json!({}),
                (
                    "extension_settings",
                    json!({ "view.overlap": { "any": false } }),
                ),
            ),
            (
                "flexo.prints",
                json!({ "percent": 7 }),
                json!({ "percent": 5 }),
                (
                    "extension_settings",
                    json!({ "view.flexo": { "prints": 70 } }),
                ),
            ),
            (
                "flexo.range",
                json!({ "percent": 100 }),
                json!({ "percent": 50 }),
                (
                    "extension_settings",
                    json!({ "view.flexo": { "range": 1000 } }),
                ),
            ),
            (
                "flexo.graph",
                json!({ "open": false }),
                json!({ "open": true }),
                (
                    "extension_settings",
                    json!({ "view.flexo": { "graph": false } }),
                ),
            ),
            (
                "flexo.graph",
                json!({ "whole": true }),
                json!({ "whole": false }),
                (
                    "extension_settings",
                    json!({ "view.flexo": { "whole": true } }),
                ),
            ),
            (
                "misregistration.apart",
                json!({ "apart": 0.4 }),
                json!({ "apart": 0.2 }),
                (
                    "extension_settings",
                    json!({ "view.misregistration": { "microns": 400 } }),
                ),
            ),
            (
                "gauge.color",
                json!({ "color": "red" }),
                json!({ "color": "blue" }),
                ("gauge_color", json!("red")),
            ),
            (
                "gauge.fading",
                json!({ "percent": 0 }),
                json!({ "percent": 50 }),
                ("gauge_fading", json!(0)),
            ),
            (
                "gauge.snap",
                json!({ "on": false }),
                json!({ "on": true }),
                ("gauge_snap", json!(false)),
            ),
            (
                "gauge.estimate",
                json!({ "on": true }),
                json!({ "on": false }),
                ("gauge_estimate", json!(true)),
            ),
            (
                "tool.deeper",
                json!({ "tool": "view.tape" }),
                json!({ "tool": "view.tape" }),
                ("deeper_tools", json!(["view.tape"])),
            ),
            (
                "app.deeper",
                json!({ "times": 8 }),
                json!({ "times": 3 }),
                ("deeper", json!(8)),
            ),
            (
                "app.deeper.reticle",
                json!({ "reticle": "crosshair" }),
                json!({ "reticle": "chevron" }),
                ("deeper_reticle", json!("crosshair")),
            ),
            (
                "app.deeper.map",
                json!({ "on": false }),
                json!({ "on": true }),
                ("deeper_map", json!(false)),
            ),
            (
                "app.guard",
                json!({ "on": false }),
                json!({ "on": true }),
                ("guard", json!(false)),
            ),
            (
                "view.thumbnails.size",
                json!({ "size": 48 }),
                json!({ "size": 96 }),
                ("thumbnail_size", json!(48.0)),
            ),
            (
                "help.text.size",
                json!({ "percent": 125 }),
                json!({}),
                ("help_text", json!(125)),
            ),
            (
                "repeat.by",
                json!({ "frame": "media" }),
                json!({ "frame": "trim" }),
                ("repeat_by", json!("media")),
            ),
            (
                "repeat.lines",
                json!({ "on": false }),
                json!({ "on": true }),
                ("seam_lines", json!(false)),
            ),
            (
                "repeat.faults",
                json!({ "on": false }),
                json!({ "on": true }),
                ("layout_faults", json!(false)),
            ),
            (
                "repeat.color",
                json!({ "color": "blue" }),
                json!({ "color": "red" }),
                ("seam_color", json!("blue")),
            ),
            (
                "view.units",
                json!({ "unit": "in" }),
                json!({ "unit": "mm" }),
                ("units", json!("in")),
            ),
            (
                "barcodes.popups",
                json!({ "on": false }),
                json!({ "on": true }),
                (
                    "extension_settings",
                    json!({ "view.barcodes": { "popups": false } }),
                ),
            ),
            (
                "meter.ppi",
                json!({ "ppi": 600 }),
                json!({ "ppi": 300 }),
                ("meter_dpi", json!(600)),
            ),
            (
                "meter.limit",
                json!({ "percent": 280 }),
                json!({ "percent": 300 }),
                (
                    "extension_settings",
                    json!({ "view.coverage": { "limit": 280 } }),
                ),
            ),
            (
                "app.smoothing",
                json!({ "mode": "off" }),
                json!({ "mode": "2x2" }),
                ("smoothing", json!(false)),
            ),
            (
                "app.smoothing",
                json!({ "mode": "4x4" }),
                json!({ "mode": "2x2" }),
                ("smoothing_grid", json!(4)),
            ),
            (
                "app.cache.disk",
                json!({ "gib": 16 }),
                json!({ "gib": 4 }),
                ("tile_disk_gib", json!(16)),
            ),
        ] {
            for (settings, expected) in [(choice, vec![stored]), (default, vec![])] {
                let mut cx = RunContext::new(&mut session, Some(window), &jobs);
                registrar
                    .registry()
                    .run_json(&mut cx, id, settings)
                    .unwrap_or_else(|error| panic!("{id}: {error}"));
                assert_eq!(chosen(&session), expected, "{id}");
            }
        }
        // A note is stored with its size, and only while there is one.
        let mut cx = RunContext::new(&mut session, Some(window), &jobs);
        for (id, settings) in [
            ("gauge.keep", json!({ "size": 2 })),
            ("gauge.note", json!({ "place": 1, "note": "page 12" })),
        ] {
            (registrar.registry().run_json(&mut cx, id, settings)).expect(id);
        }
        let size = json!({ "name": "", "mm": 2.0, "upright": false, "note": "page 12" });
        assert_eq!(chosen(&session), [("gauge_sizes", json!([size]))]);
        let mut cx = RunContext::new(&mut session, Some(window), &jobs);
        let none = json!({ "place": 1, "note": "" });
        (registrar.registry().run_json(&mut cx, "gauge.note", none)).expect("gauge.note");
        let size = json!({ "name": "", "mm": 2.0, "upright": false });
        assert_eq!(chosen(&session), [("gauge_sizes", json!([size]))]);
    }

    /// a form of before with the two modes' values together, in the entry
    /// `view.modes` or in the older keys, reads with Hybrid Preview's in its own entry; once: what
    /// the user switches after it stays.
    #[test]
    fn the_two_modes_part_once() {
        let older = |values: Value| {
            let mut stored: Value =
                serde_json::from_str(&Arrangement::defaults(&[]).to_json()).unwrap();
            let object = stored.as_object_mut().unwrap();
            assert!(object.remove("modes_parted").is_some());
            object.extend(values.as_object().unwrap().clone());
            Arrangement::from_json(&stored.to_string()).unwrap()
        };
        let entries = |a: &Arrangement| {
            ["view.modes", "view.hybrid"].map(|id| a.extension_settings.get(id).cloned())
        };
        let modes = |entry: Value| json!({ "extension_settings": { "view.modes": entry } });
        let hybrid = |fading: u32, images: bool| json!({ "fading": fading, "images": images });
        let cases = [
            (
                "the entry of both",
                modes(json!({ "hybrid_fading": 40, "wireframe_images": false })),
                [
                    Some(json!({ "wireframe_images": false })),
                    Some(hybrid(40, false)),
                ],
            ),
            (
                "the older keys",
                json!({ "hybrid_fading": 40, "wireframe_images": false }),
                [None, Some(hybrid(40, false))],
            ),
            (
                "an entry there already",
                json!({ "extension_settings": {
                    "view.modes": { "hybrid_fading": 40, "wireframe_images": false },
                    "view.hybrid": hybrid(10, true),
                } }),
                [
                    Some(json!({ "wireframe_images": false })),
                    Some(hybrid(10, true)),
                ],
            ),
            (
                "both at their defaults",
                modes(json!({ "hybrid_fading": 75, "wireframe_images": true })),
                [Some(json!({ "wireframe_images": true })), None],
            ),
            (
                "over the most",
                modes(json!({ "hybrid_fading": 5_000_000_000_u64, "wireframe_images": true })),
                [
                    Some(json!({ "wireframe_images": true })),
                    Some(hybrid(100, true)),
                ],
            ),
            (
                "a text for Fading",
                modes(json!({ "hybrid_fading": "40", "wireframe_images": false })),
                [
                    Some(json!({ "wireframe_images": false })),
                    Some(hybrid(75, false)),
                ],
            ),
        ];
        for (what, values, expected) in cases {
            assert_eq!(entries(&older(values)), expected, "{what}");
        }

        let mut read = older(json!({ "extensions": { "view.modes": false } }));
        let off = |a: &Arrangement| a.extensions.clone().into_iter().collect::<Vec<_>>();
        let [modes, hybrid] = ["view.modes", "view.hybrid"].map(|id| (id.to_string(), false));
        assert_eq!(off(&read), [hybrid, modes.clone()], "one switch was both's");
        read.extensions.remove("view.hybrid");
        let again = Arrangement::from_json(&read.to_json()).unwrap();
        assert_eq!(off(&again), [modes], "the user's switch stays");
    }

    /// a form written before the mark `choices_only_all` (every value stored, grid
    /// 4 the default before 2026-12-17) reads as 2 × 2 with the rest kept, Off stays; the form
    /// written next carries the mark and no grid; a 4 written after it is a choice and reads
    /// back.
    #[test]
    fn the_former_grid_goes_once() {
        let older = |on: bool, grid: u64| {
            let mut stored: Value =
                serde_json::from_str(&Arrangement::defaults(&[]).to_json()).unwrap();
            let object = stored.as_object_mut().unwrap();
            assert!(object.remove("choices_only_all").is_some());
            object.insert("smoothing".into(), json!(on));
            object.insert("smoothing_grid".into(), json!(grid));
            object.insert("meter_dpi".into(), json!(600));
            stored.to_string()
        };
        let read = |text: &str| Arrangement::from_json(text).unwrap().merge(&[]);
        let expected = |on: bool| Arrangement {
            smoothing: on,
            meter_ppi: 600,
            ..Arrangement::defaults(&[])
        };
        assert_eq!(read(&older(true, 4)), expected(true));
        assert_eq!(read(&older(false, 4)), expected(false), "Off is a choice");
        assert_eq!(read(&older(false, 2)), expected(false));
        let once = read(&older(true, 4));
        let written: Value = serde_json::from_str(&once.to_json()).unwrap();
        assert_eq!(written["choices_only_all"], json!(true));
        assert!(written.get("smoothing_grid").is_none(), "{written}");
        assert_eq!(written["meter_dpi"], json!(600), "the rest is kept");
        let four = Arrangement {
            smoothing_grid: 4,
            ..once
        };
        assert_eq!(read(&four.to_json()), four, "a 4 chosen after it stays");
    }

    /// a form written before the mark (every value stored, `off` and `auto` the
    /// defaults before 2026-12-16) reads as 256, ½, Sharp with the rest kept; an older form's
    /// other values stay; `off` chosen after it stays through the next reading.
    #[test]
    fn the_former_defaults_go_once() {
        let older = |around: &str, order: &str| {
            let mut stored: Value =
                serde_json::from_str(&Arrangement::defaults(&[]).to_json()).unwrap();
            let object = stored.as_object_mut().unwrap();
            assert!(object.remove("choices_only").is_some());
            object.insert("piece".into(), json!(256));
            object.insert("around".into(), json!(around));
            object.insert("rest_order".into(), json!(order));
            object.insert("side_width".into(), json!(333.0));
            object.insert("language".into(), json!("ru"));
            stored.to_string()
        };
        let read = |text: &str| Arrangement::from_json(text).unwrap().merge(&[]);
        let expected = |around: &str, order: &str| Arrangement {
            piece: 256,
            around: around.into(),
            rest_order: order.into(),
            layout: PanelLayout {
                side_width: 333.0,
                ..PanelLayout::defaults(&[])
            },
            language: "ru".into(),
            ..Arrangement::defaults(&[])
        };
        assert_eq!(read(&older("off", "auto")), expected("half", "sharp"));
        // a form of before it says nothing of the displays' profiles, and they are used.
        assert!(read(&older("off", "auto")).display_profile);
        for (around, order) in [("ahead", "ring"), ("half", "sharp"), ("one", "ring")] {
            assert_eq!(read(&older(around, order)), expected(around, order));
        }
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        session.set_start_arrangement(read(&older("off", "auto")));
        assert_eq!(session.around(), (Around::Half, RestOrder::Sharp));
        let mut registrar = Registrar::new();
        registrar.add(&ViewExtension).unwrap();
        let jobs = Jobs::new(1, None);
        let mut cx = RunContext::new(&mut session, None, &jobs);
        registrar
            .registry()
            .run_json(&mut cx, "app.around", json!({ "size": "off" }))
            .unwrap();
        let written = session
            .take_arrangement_change()
            .expect("a choice is written");
        let mut again = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        again.set_start_arrangement(read(&written.to_json()));
        assert_eq!(again.around(), (Around::Off, RestOrder::Sharp));
        assert_eq!(again.start_arrangement().piece, 256);
    }
}
