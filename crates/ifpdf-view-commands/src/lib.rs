//! Commands of ifPDF View: the one registry of everything the application can do (principle 4),
//! hot keys, the texts of the interface, the job layer for long work and the extension points
//! through which View's own features and an extension register. Errors, texts, jobs, the declared
//! commands, the table of hot keys with the sets of them, the data of panels, of their arrangement
//! and of settings, and the plain data of declared content are those of `ifpdf-program`, the crate of
//! every program of the family, handed on here.
//!
//! It never depends on the toolkit (G1), so an extension's commands run on a server. It takes the
//! host, document and drawing crates for the session's documents and pictures.
//!
//!
//!
//! - G1, the screen fence: only the crates of the window, `ifpdf-view` and `ifpdf-window`, of the page,
//!   `ifpdf-page`, and of the look with its widgets, `ifpdf-ui`, depend, in any way, on the toolkit,
//!   windowing, graphics, accessibility and menu packages (`masonry*`, `winit`, `wgpu`, `vello*`,
//!   `muda`, `accesskit*`); every other crate builds and tests with no display.
//! - G2, the contract stands alone: `ifpdf-view-host` depends on no engine crate and no other
//!   crate of View.
//! - G3, foreign types stay inside: no public item names a type of the toolkit, the graphics
//!   layer or the platform; types of `serde`, `serde_json` and `schemars` are the allowed data
//!   border.
//! - G4, lints and panics: no `unsafe`; outside tests no `unwrap`, `expect`, `panic!` or
//!   indexing that can panic; panics unwind, and the job and command borders catch them.
//!
//!
//!
//!
//!
//!

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

mod around;
mod arrangement;
mod availability;
pub mod base;
mod builtin;
pub mod display;
mod error;
mod extension;
mod frame_tool;
mod gauge;
mod guest;
mod history;
mod info;
mod inks;
/// Long work off the window's thread, of `ifpdf-program`.
pub mod jobs {
    pub use ifpdf_program::jobs::{
        Job, JobError, JobHandle, JobResult, JobStop, Jobs, ReclaimHandle, Wake,
    };
    pub(crate) use ifpdf_program::jobs::{STACK, finish, panic_message};
}
mod laid;
mod layers;
mod link;
pub mod log_rows;
mod map;
mod methods;
pub mod milestones;
mod navigator;
mod panels;
mod points;
mod points_tool;
mod prepare;
pub mod problem;
mod ready_sets;
mod registry;
mod remarks;
pub mod reopen;
mod session;
mod split;
mod substrate;
mod tabs;
mod tape;
pub mod units;
pub mod updates;
mod view;
mod view_kinds;
mod viewing;

pub use ifpdf_program::recent;
use ifpdf_program::{keys, layout, shortcuts, texts};

pub use around::{Around, RestOrder};
pub use arrangement::{
    ARRANGEMENT_RESET, Arrangement, BLINK_EVERY, COLUMN_WIDTH, DRAWER_SHOWN, DRAWER_WIDTH,
    HELP_TEXT, HELP_TEXT_SIZE, HELP_TEXT_STEPS, HelpTextStep, LANGUAGES, NamedLayout, PAGE_GO,
    PANEL_SHOW, PIECE_SIZES, PanelLayout, SECTION_FOLD, SECTION_FULL, SECTION_MOVE, SIDE_WIDTH,
    SectionState, THUMBNAIL_SIZE, THUMBNAILS_SIZE, TILE_DISK_GIB, TILE_MEMORY_MIB, TOOL_PICK,
    WINDOW_COMPARISON_BAR, WINDOW_DRAWER, WINDOW_SECTION, WINDOW_SIDE, WINDOW_TOOLBAR,
    WINDOW_WIDTH, visible_sections,
};
pub use availability::{AbsentRow, Action, Availability, Gray, Offer, Unavailable};
pub use builtin::{
    ABOUT, BUILT_IN, BuiltIn, CLOSE_ALL_TABS, CLOSE_WINDOW, ENGLISH_TEXTS, HELP_LICENSES,
    HELP_NEWS, HELP_SHORTCUTS, HELP_SHOW, HELP_SITE, HelpSettings, MERGE_WINDOWS, MINIMIZE,
    NEW_WINDOW, PANE_CLOSE, PANES, QUIT, RUSSIAN_TEXTS, TAB_BLINK, TAB_CLOSE_OTHERS,
    TAB_DIFFERENCES, TAB_MOVE, TAB_NEW, TAB_NEXT, TAB_PREVIOUS, TAB_SWAP, ViewExtension,
    ViewWithout, WINDOW_FRONT,
};
pub use display::{
    APP_DISPLAY_SIZE, DISPLAY_CALIBRATE, Display, DisplayShown, DisplaySizeSettings, KeptDisplay,
};
pub use error::{ERROR_CODES, Error};
pub use ifpdf_view_codes::CodeState;
pub use ifpdf_view_codes::barcodes::guest::BARCODE;
pub use ifpdf_view_host::watch::Periods;


use {
    ifpdf_view_browse as _, ifpdf_view_codes as _, ifpdf_view_gauge as _, ifpdf_view_marks as _,
    ifpdf_view_meter as _, ifpdf_view_modes as _, ifpdf_view_press as _, ifpdf_view_seamless as _,
};

pub use extension::{
    Aim, Button, Check, CheckGroup, CheckSpec, Content, Control, Ends, EntryRow, EntryTab,
    EntryTabs, ExtSelection, Extension, Fact, Graph, GraphLine, GraphMark, Holding, Hover,
    Invocation, KeyEvent, Lead, LengthField, Lines, Mark, MenuEntry, NOTE_FIELD, NumberShown,
    Overlay, Own, PagePoint, PageRect, PaletteGroup, PaletteItem, Panel, PanelContext,
    PanelMeaning, PanelPlace, PanelSpec, PanelView, PickOption, PointerEvent, PointerKind,
    PointerShape, Popup, Registrar, Reply, Selection, SelectionKind, SettingNote, Shape, Space,
    Stands, Style, SurfacePoint, Tag, Takes, Text, ThingMenu, Tool, ToolContext, ToolFactory,
    ToolGate, ToolSpec, ToolView, TreatmentPart, TreeItem, TreeNode,
};
pub use gauge::{
    CAPITAL_SHARE, GAUGE, GAUGE_CLEAR, GAUGE_COLOR, GAUGE_DROP, GAUGE_FADING, GAUGE_KEEP,
    GAUGE_NAME, GAUGE_SET, GAUGE_SHOW, KeptSize, X_SHARE, rest,
};
pub use guest::{GuestMaker, Hosted, OpacityField, Origin, OwnPart, SETTINGS_MAX};
pub use ifpdf_program::key_sets::{KeySet, KeysNote, STANDARD};
pub use info::{BOXES, INFO_WHOLE, InfoList, InfoState, MEDIA, UNITS};
pub use inks::{
    DisplayColor, INK_ALL, INK_ALONE, INK_ALONE_NEXT, INK_ALONE_PREVIOUS, INK_BLACK, INK_COLOR_LAB,
    INK_COLOR_RESET, INK_COLOR_RGB, INK_KIND, INK_METHOD, INK_ORDER_MOVE, INK_ORDER_RESET,
    INK_VISIBLE, Inks, ListedInk, ShownKind, ValueSource, host_places, opacity_at,
};
pub use keys::{Chord, HELP_COPY, HELP_SELECT_ALL, Key, Mods, Platform, primary_name};
pub use layers::{
    LAYER_ALL, LAYER_ALONE, LAYER_CONFIGURATION, LAYER_FOLD, LAYER_PRINTED, LAYER_SELECT,
    LAYER_VISIBLE, StatusPart, ViewLayers, path_text,
};
pub use layout::Layout;
pub use methods::{KeptMethod, MethodKind, MethodName, built_in_methods};
pub use navigator::{NAVIGATOR, Navigator, NavigatorAct};
pub use panels::{
    BOX_COLORS, DOCUMENT, FONTS, INK_DETAILS, INK_PICKER, INKS, LAYERS, MARK_PICKER, MESSAGES,
    OBJECTS, PAGES, SUBSTRATE_PICKER, TIMING, TREE_CAP, WRONG_ICON, box_sizes, source_words,
};
pub use prepare::{PREPARE_CALL_BYTES, PREPARE_CALLS, PREPARE_SIDE, Prepare};
pub use ready_sets::standard_shortcuts;
pub use recent::{RECENT_MOST, Recent, RecentChange};
pub use registry::{
    APPLICATION, Command, CommandId, Effect, Icon, MenuId, MenuPlace, NoOutput, NoSettings,
    Registry, Spec, SwitchOf, ToolbarPlace,
};
pub use session::attend::{
    Answer, Attendant, Attending, Closing, JobId, JobOf, JobWhen, News, Start, Turn, Unsaved,
    Values,
};
pub use session::barcodes::{
    BARCODES, BARCODES_COPY, BARCODES_LIST, BARCODES_POPUPS, BARCODES_ROWS, BARCODES_SHOW,
};
pub use session::breaks::{BREAK, BREAK_COLOR};
pub use session::canvas::{
    CanvasAt, CanvasKey, CanvasMaker, CanvasPart, CanvasParts, PageCanvas, PanelCanvas,
};
pub use session::catch::{CatchCounts, CatchWork};
pub use session::changed::{FileStatus, Hands, Strip};
pub use session::comments::CommentsState;
pub use session::curve::{
    CHECK_DOT, CURVE_EXTENSIONS, CurveNote, FLEXO_CURVE, FLEXO_INK, FLEXO_PLATES, FLEXO_WAY,
    StoredCurve,
};
pub use session::debug::{APP_DEBUG, DEBUG, DebugSettings};
pub use session::deeper::{
    APP_DEEPER, APP_DEEPER_RETICLE, DEEPER_ICON, DEEPER_SIDE, DeeperShown, Reticle, TOOL_DEEPER,
};
pub use session::flexo::{FLEXO, FLEXO_GRAPH, FLEXO_PRINTS, FLEXO_RANGE};
pub use session::given::{Opening, WaitingFile, Watch};
pub use session::held_frame::FrameState;
pub use session::key_sets::{
    KEYS_BACK, KEYS_DELETE, KEYS_DUPLICATE, KEYS_EXPORT, KEYS_GIVE, KEYS_IMPORT, KEYS_RENAME,
    KEYS_SET, KeysBackSettings, KeysGiveSettings, KeysRenameSettings, KeysSetSettings,
};
pub use session::panes::PANES_MOST;
/// The least width of a value's column beside the Inkspector's Original.
pub const CELL_ORIGINAL: f64 = ifpdf_view_meter::POPUP_ORIGINAL;
#[doc(hidden)]
pub use ifpdf_program::own_toolbar::Hold;
pub use ifpdf_view_document::Tilt;
pub use points_tool::POINTS_ICON;
pub use session::differences::{ComparisonPpi, NAME_MOST, shortened};
pub use session::edges::{Edges, Files};
pub use session::file_question::{FileNumber, FileQuestion};
pub use session::linked::LINK_POINTS;
pub use session::memory::Memory;
pub use session::meter::{
    Carried, Live, METER, METER_AREA, METER_CLEAR, METER_ICON, METER_LIVE, METER_MODE, METER_POINT,
    METER_POINTS, METER_PPI_SET, MeterMark, MeterMode, MeterState, Reading,
};
pub use session::misregistration::{MISREGISTRATION, MISREGISTRATION_AGAIN, MISREGISTRATION_APART};
pub use session::modes::{Mode, PREVIEW, WIREFRAME};
pub use session::omitted::{
    MESSAGES_COPY, NOTES_SHOW, OMITTED_LIST, OMITTED_OTHERS, OMITTED_ROWS, OMITTED_SHOW,
    REMARKS_LIST, REPAIRED_LIST, REPAIRED_SHOW, Sign,
};
pub use session::open_files::OpenFiles;
pub use session::overlaps::OVERLAP;
pub use session::panel_window::WindowContent;
pub use session::picture::{
    PagePicture, PanelPicture, PictureAct, PictureDo, PictureOf, PictureSize,
};
pub use session::places::{PlaceGo, REMARKS_SHOW};
pub use session::quality::{CHECK_PICK, COVERAGE, ColorPick, MarkColor, MarkPick, QUALITY};
pub use session::repeat::{
    INK_STEPS, OVERHANG, OWN_FRAMES, PLATE_TRIM, REPEAT_BY, REPEAT_COLOR, REPEAT_COPIES,
    REPEAT_FAULTS, REPEAT_INK, REPEAT_LINES, REPEAT_ON, REPEAT_OVERHANG, REPEAT_OWN, REPEAT_SIZE,
    REPEAT_STAGGER, REPEAT_STEP, REPEAT_TRIM, RepeatBox, RepeatCopies,
};
pub use session::rows::{PanelRows, ROW_HEIGHT, RowsHeld, RowsMoved, RowsNear, ShowRow};
pub use session::settings::{
    APP_CACHE_CLEAR, APP_CACHE_DISK, APP_CACHE_DISK_LOCATION, APP_CACHE_FREE, APP_CACHE_FREE_DISK,
    APP_CACHE_MEMORY, APP_CHANGED, APP_EXTENSION, APP_EXTENSIONS, APP_FILES_NEW, APP_FILES_OUTSIDE,
    APP_LANGUAGE, APP_LINEWEIGHT, APP_OVERLAY, APP_PIECE, APP_SETTINGS, APP_WHEEL, CacheIn,
    CacheInSettings, ChangedSettings, DiskGib, FileChanged, FilesNew, FilesNewSettings,
    FilesOutside, FilesOutsideSettings, LanguageChoice, LineWidth, MemoryMib, OverlayMode,
    PieceSize, Refused, SettingsPage, SettingsTab, WheelDoes, WheelHeld, WheelSettings, gib_bytes,
};
pub use session::simulation::{ProfileStrip, SIMULATION_OWN, SimulationStatus};
pub use session::smoothing::{
    APP_SMOOTHING, SMOOTHING, SMOOTHING_GROUP, SMOOTHING_SET, Smoothing, SmoothingMode,
    SmoothingSetSettings, SmoothingSettings,
};
pub use session::thumbnails::{Near, Shapes, Signs, Thumbnails};
pub use session::timing;
pub use session::toolbar::own::{
    TOOLBAR_CUSTOMIZE, TOOLBAR_PLACE, TOOLBAR_REMOVE, TOOLBAR_RESTORE, ToolbarFace, ToolbarIcon,
    ToolbarRow, ToolbarRows,
};
pub use session::toolbar::{ToolbarList, ToolbarSlot};
pub use session::{
    AppWindow, Base, FilePermission, PageSheet, Pressure, RunContext, Sandbox, Session, Source,
    WindowId, WindowRequest, path_refused,
};
pub use shortcuts::{
    ByMenu, Refusal, RowId, ShortcutRow, Shortcuts, by_menu, item_title, menu_place, menu_title,
};
pub use split::{CallMark, CallRule, Estimate};
pub use substrate::{
    SUBSTRATE_COLOR_LAB, SUBSTRATE_COLOR_RGB, SUBSTRATE_KIND, SUBSTRATE_RESET, ViewSubstrate,
};
pub use tabs::RowId as TabRowId;
pub use tape::{
    Measure, TAPE, TAPE_CLEAR, TAPE_SET, TAPE_SHOW, angle_text, end_point, inside, measure,
};
pub use texts::{Language, TextKey, Texts};
pub use units::Units;
pub use view::{Area, Askew, DocumentId, DrawState, MAX_LEVEL, MIN_LEVEL, Orientation, View, Zoom};
pub use view_kinds::{BrailleCell, CellLook, PlaceTurn, ViewKind};
pub use viewing::{
    AreaPoint, BACK, BackSettings, COPY_ICON, DRAW_STOP, FactorSettings, HAND, HAND_ICON, LINK,
    LINK_ALONE, MAGNIFIER, MAGNIFIER_ICON, MIRROR, MirrorSettings, NEXT_ICON, NaturalSettings,
    OPEN, ORIENTATION_RESET, OpenSettings, PAGE_FIELD, PAGE_FIRST, PAGE_LAST, PAGE_NEXT,
    PAGE_PREVIOUS, PAN, PLACE_NEXT, PLACE_PREVIOUS, PREVIOUS_ICON, PanSettings, PpiSettings,
    RECENT_CLEAR, RELOAD, RectSettings, TURN_CLOCKWISE, TURN_COUNTERCLOCKWISE, TURN_TO,
    TurnToSettings, UNLINK, WHEEL_NOTCH, ZOOM_FIELD, ZOOM_FIT, ZOOM_IN, ZOOM_IN_ICON, ZOOM_NATURAL,
    ZOOM_OUT, ZOOM_OUT_ICON, ZOOM_PIXELS, ZOOM_PLACE, ZOOM_RECT, ZOOM_SET, ZoomSetSettings,
    wheel_pixels, zoom_place_name,
};

#[cfg(test)]
mod folder_tests;
#[cfg(test)]
mod hang_tests;
#[cfg(test)]
mod open_files_tests;
