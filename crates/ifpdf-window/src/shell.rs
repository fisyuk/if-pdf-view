//! The toolkit-free glue the application and the tests share: the
//! registrar, the session and its jobs, the active tool of each window; running an invocation,
//! taking window requests, `poll` after every command and every wake, and the log lines of
//! openings and pictures. A picture test drives these functions as the driver does, never a copy.

use std::cell::Cell;
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ifpdf_page::over::OverPage;
pub(crate) use ifpdf_page::shown::{Linked, Shown};
use ifpdf_view_commands::display::DisplayColor;
use ifpdf_view_commands::jobs::{JobHandle, Jobs, Wake};
use ifpdf_view_commands::timing::Graphics;
use ifpdf_view_commands::{
    Aim, Arrangement, BACK, Button, CanvasParts, CatchWork, Chord, CommandId, Content, DEEPER_ICON,
    Display, DocumentId, Error, FilePermission, FileStatus, HAND, Hands, Icon, Invocation, Key,
    KeyEvent, LINK_POINTS, Language, Layout, MAX_LEVEL, MIN_LEVEL, MIRROR, MenuEntry, Mods,
    NavigatorAct, PAGE_FIELD, PAN, PANE_CLOSE, PANES, PLACE_NEXT, PLACE_PREVIOUS, PagePoint,
    PanelLayout, PanelPlace, PanelView, Periods, PointerEvent, PointerKind, PointerShape,
    Registrar, Reply, RunContext, SMOOTHING, Session, Shortcuts, Spec, SurfacePoint, SwitchOf,
    TAB_BLINK, TAB_DIFFERENCES, TAB_SWAP, TOOL_DEEPER, TOOL_PICK, TabRowId, Text, TextKey, Texts,
    Tool, ToolContext, ToolView, ToolbarPlace, UNITS, Units, WHEEL_NOTCH, WINDOW_COMPARISON_BAR,
    WINDOW_DRAWER, WINDOW_WIDTH, WindowId, WindowRequest, ZOOM_FIELD, ZOOM_FIT, ZOOM_NATURAL,
    ZOOM_PIXELS, ZOOM_SET, Zoom, path_refused, visible_sections,
};
use ifpdf_view_drawing::{Own, Render, TILE_CACHE_BYTES, TileCache, TileStore};
use serde_json::json;

use crate::gray;
use crate::hold::Pointer;
use crate::keys::Edit;
use crate::menu::{Item, Menu, Platform, plain_title};
use crate::picker::{Form, OwnSwatch, PickerInput, PickerShown, PickerState, Step};
use crate::platform::alt_hold::AltHold;
use crate::store::{Store, Unread, Writer};
use crate::toolbar_list::{laid, undeclared};
use crate::view::Tree;
use crate::widgets::compare_bar::{ButtonShown, CompareAct, CompareShown, PanesShown};
use crate::widgets::notice::{NoticeOf, NoticeShown};
use crate::widgets::panes::{HeadAct, HeadShown};
use crate::widgets::tab_row::{TabAct, TabId, TabShown, TabsShown};

#[path = "groups.rs"]
pub(crate) mod groups;
#[path = "record.rs"]
pub(crate) mod record;

/// Where an opening came from, named in its log line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpenFrom {
    CommandLine,
    Drop,
    /// A drop on a window of the application that shows no document: as from outside View.
    DropOutside,
    /// Files the system or another copy of the program gives the running one.
    OpenUrls,
    Dialog,
    /// File › Open Recent.
    Recent,
    /// The windows of the run that ended for an update.
    Reopen,
}

impl OpenFrom {
    /// Whether the files come from outside View: no window of a document is given with them.
    pub(crate) fn outside(self) -> bool {
        matches!(
            self,
            OpenFrom::CommandLine | OpenFrom::DropOutside | OpenFrom::OpenUrls
        )
    }

    fn name(self) -> &'static str {
        match self {
            OpenFrom::CommandLine => "command line",
            OpenFrom::Drop | OpenFrom::DropOutside => "drop",
            OpenFrom::OpenUrls if cfg!(target_os = "macos") => "application:openURLs:",
            OpenFrom::OpenUrls => "another copy",
            OpenFrom::Dialog => "dialog",
            OpenFrom::Recent => "recent",
            OpenFrom::Reopen => "reopen",
        }
    }
}

/// What the Window does with an input of its widgets, free of the toolkit's types.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Input {
    /// The "Open…" button of the empty view.
    Open,
    /// The button at a command for a terminal: its text for the clipboard.
    Copy(String),
    /// The document surface's size in logical pixels and the display scale.
    Area { width: f64, height: f64, scale: f64 },
    /// Where that surface's part with nothing laid over it begins, from its top, logical pixels.
    FreeTop(f64),
    /// A pointer event over the document surface.
    Pointer(PointerEvent),
    /// A widget of the frame runs an invocation.
    Run(Invocation),
    /// The second press of a double click on a row that runs the invocation: brings the place
    /// the first one led to nearer. With no such place it runs `fold`, a tree row's triangle, at an
    /// `even` press alone, and in a row with no triangle is `Run`.
    Again {
        run: Invocation,
        fold: Option<Invocation>,
        even: bool,
    },
    /// The cross of the strip that tells of the document's file.
    CloseNotice,
    /// The cross of the strip that tells of a profile that is not the file's.
    CloseProfile,
    /// Why a field did not take the text typed into it.
    Refused(Error),
    /// A text that is no number the field takes goes to its command all the same, and why is told after
    /// it.
    Half(Invocation, Error),
    /// A press that a canvas over the page took: it makes its pane the active one, and that is
    /// all.
    CanvasPressed,
    /// What a row under the pointer runs as the pointer comes onto it and goes off: as `Run`, but no
    /// command of the person's, so the status bar keeps the word of a save.
    Hover(Invocation),
    /// A sign at the page pressed by a screen reader: what its press by the pointer does, with the
    /// text key of its heading in Messages.
    Messages(&'static str),
    /// The secondary press of a linked window's sign: its menu opens at this point of the surface.
    LinkMenu([f64; 2]),
    /// The menu key at a row: its menu opens at the row's box `of` in the window; `row`: what its right
    /// click runs.
    RowMenu {
        of: [f64; 4],
        entries: Vec<MenuEntry>,
        row: Invocation,
    },
    /// The menu of the toolbar, at this box of the window: over the button that a list names
    /// by `of`, or beside the buttons.
    ToolbarMenu { of: Option<String>, at: [f64; 4] },
    /// What was done with the row of the window's documents.
    Tab(TabAct),
    /// What was done with the comparison bar.
    Compare(CompareAct),
    /// What was done with the head of a pane, whose document gets it.
    Head(HeadAct),
    /// The Linux bar's pick: as a native menu's item, by [`Shell::menu`].
    Menu(Invocation),
    /// The color picker's input: never a command.
    Picker(PickerInput),
    /// An act in the navigator.
    Navigate(NavigatorAct),
    /// What the grid of the Pages drawer has in view: no act of
    /// the person's, so no command.
    Near(ifpdf_view_commands::Near),
    /// The rows a long list has places for.
    RowsNear(ifpdf_view_commands::RowsNear),
    /// An act on an extension's picture `id` of `panel`.
    Picture {
        panel: String,
        id: String,
        own_window: bool,
        done: crate::widgets::picture::Done,
    },
    /// The window's tool menu closed: the shell drops the menu of that opening and
    /// runs the row picked, if any.
    MenuClosed {
        opening: u64,
        run: Option<Invocation>,
    },
}

impl Input {
    /// Whether it makes the pane it is given in the active one: all but the area and its free part, a move,
    /// the wheel and the end of a press.
    pub(crate) fn activates(&self) -> bool {
        match self {
            Input::Area { .. } | Input::FreeTop(_) => false,
            Input::Pointer(event) => event.kind == PointerKind::Down,
            _ => true,
        }
    }

    /// Whether a widget runs a command of the person's by it.
    pub(crate) fn runs(&self) -> bool {
        matches!(self, Input::Run(_) | Input::Half(..))
    }

    /// Whether it is a click, or a key that does the same: the frame round the place shown last goes
    /// with it. The second press of a double click belongs to its first.
    fn clicks(&self) -> bool {
        match self {
            Input::Area { .. }
            | Input::FreeTop(_)
            | Input::RowMenu { .. }
            | Input::ToolbarMenu { .. }
            | Input::Hover(_)
            | Input::Near(_)
            | Input::RowsNear(_)
            | Input::CanvasPressed
            | Input::Again { .. } => false,
            Input::Pointer(event) => event.kind == PointerKind::Down,
            _ => true,
        }
    }
}

/// Where a tool's or a row's menu opens: at a box,
/// left, top, right, bottom, that of a click without size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum MenuAt {
    /// On the document surface: the frame turns it into the window's coordinates.
    Surface([f64; 4]),
    /// In the window.
    Window([f64; 4]),
}

impl MenuAt {
    /// Where a right click on the document surface was.
    fn click([x, y]: [f64; 2]) -> MenuAt {
        MenuAt::Surface([x, y, x, y])
    }
}

/// The window's open tool menu: where, its rows, and its opening's number.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MenuShown {
    pub at: MenuAt,
    /// The name of what it is of, for a screen reader; none of a row, which has its own.
    pub name: Option<Text>,
    pub entries: Vec<MenuEntry>,
    pub opening: u64,
}

/// An opening by a path until its page is on the screen ([`Shell::log`]).
struct ToScreen {
    file: String,
    at: Instant,
    /// The tiles read from the disk before it.
    reads: u64,
    /// The document its window showed as it began.
    over: Option<DocumentId>,
}

/// An open tool menu and what it was opened over: it closes once the tool, the page or the
/// document is another.
struct OpenMenu {
    shown: MenuShown,
    /// Of a row's menu what the row's right click runs: the menu closes with its row too.
    row: Option<Invocation>,
    /// That row has gone from the panels: a frame was made without it.
    gone: Cell<bool>,
    /// The document its rows run in, of a tab's menu; none: the one shown.
    of: Option<WindowId>,
    tool: Option<String>,
    page: Option<usize>,
}

/// What closes together, by one question about unsaved work: `by` is the document by whose
/// number the leaving goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Whole {
    /// The window of the system that shows `by`, with every document in it.
    Window { by: WindowId },
    /// The documents of the window of `stays` but that one.
    Others { stays: WindowId, by: WindowId },
}

/// The box of a menu's button in the window.
fn at_box(at: masonry::kurbo::Rect) -> MenuAt {
    MenuAt::Window([at.x0, at.y0, at.x1, at.y1])
}

/// Whether a picker of this form ends with the document it was opened over: a mark's and the
/// substrate's; an ink's ends with its trial.
fn ends_with_document(form: &Form) -> bool {
    matches!(form, Form::Mark(_) | Form::Substrate(_))
}

/// Whether the command `id` is on in `window`: the check of its menu item and the highlight of
/// its toolbar button, one function for both; `None` for a command with no such state.
pub(crate) fn orientation_check(
    session: &Session,
    window: WindowId,
    id: CommandId,
) -> Option<bool> {
    let orientation = session
        .view(window)
        .map(|view| view.orientation())
        .unwrap_or_default();
    if id == MIRROR {
        Some(orientation.mirrored())
    } else if id == BACK {
        Some(orientation.back())
    } else {
        None
    }
}

/// A button of the toolbar: a command's or a tool's.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToolbarItem {
    pub icon: Icon,
    pub title: String,
    /// The title and the hot key: "Zoom In (Ctrl+=)".
    pub tooltip: String,
    pub run: Invocation,
    /// What a double click runs after it.
    pub twice: Option<Invocation>,
    /// Highlighted: the window's current tool, or a command that is on (Mirror, Back Side).
    pub current: bool,
    /// Not enabled, the button shows at half opacity and takes no press.
    ///
    pub enabled: bool,
    /// Its words in place of the icon while the toolbar has the room.
    pub word: Option<String>,
    /// One of a switch's buttons, which stand side by side.
    pub switch: Option<SwitchShown>,
    /// Its rank among the switch's buttons, 0 with no switch.
    pub rank: u8,
}

/// A switch of the toolbar: which one, and its name for a screen reader.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SwitchShown {
    pub of: SwitchOf,
    pub name: String,
}

/// An entry of the toolbar, in the order of the places: a block's label, a button, the units, the
/// zoom field (its data is [`FrameShown::zoom`]), the page field (its data is [`FrameShown::page`]:
/// with the page here every page turn would make the buttons anew) or the page count.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ToolbarEntry {
    Name(String),
    Button(ToolbarItem),
    Units(UnitsShown),
    Zoom,
    Page,
    Count(String),
}

/// The toolbar's units: the unit in effect, a click that goes to
/// another, and a list of the three.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct UnitsShown {
    /// What a screen reader reads of it and of its chevron, and its tooltip with the hot key.
    pub name: String,
    pub list_name: String,
    pub tooltip: String,
    /// The three units as the face shows them, and the place of the one in effect.
    pub faces: [String; 3],
    pub shown: usize,
    /// A click on the face.
    pub run: Invocation,
    pub list: Vec<Item>,
}

/// What the zoom field shows: the status line's zoom text,
/// empty while the window has no page size, and its list: the three zoom modes, a separator
/// and the percentages within the zoom limits at the window's display scale, the current
/// zoom's row checked.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ZoomShown {
    pub text: String,
    pub list: Vec<Item>,
}

/// What the page field shows: the page and the page count, and the document they are of,
/// for an edit belongs to one document; no document and zeros in a window with none.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct PageShown {
    pub document: Option<DocumentId>,
    pub page: usize,
    pub pages: usize,
}

/// Between two parts of the status line.
pub(crate) const BETWEEN: &str = "   ";
/// The percentages of the zoom field's list.
const ZOOM_PERCENTS: [u32; 9] = [25, 50, 100, 200, 400, 800, 1600, 3200, 6400];

/// The word of a save that succeeded, one wherever it is told.
pub(crate) fn saved_text(texts: &Texts, language: &Language, name: &str) -> String {
    let args = [("name", name.to_string())];
    (texts.get(language, &TextKey::message("save-done"), &args)).unwrap_or_default()
}

/// The zoom text of a percent of the real size (`View::percent`): the status line's and the zoom
/// field's, "157 %".
pub(crate) fn zoom_text(texts: &Texts, language: &Language, percent: f64) -> String {
    let percent = ifpdf_view_commands::units::percent(percent);
    texts
        .get(
            language,
            &TextKey::message("status-zoom"),
            &[("percent", percent)],
        )
        .unwrap_or_default()
}

/// A button of the drawer strip.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StripItem {
    pub id: &'static str,
    pub icon: Icon,
    pub title: String,
    /// What its tab is called in a column; none: its title.
    pub word: Option<String>,
    pub open: bool,
    pub run: Invocation,
}

/// A panel as the frame shows it: the open drawer or a section of the side panel.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PanelShown {
    pub id: &'static str,
    pub title: String,
    pub folded: bool,
    /// The section has a full mode while a document is open, and is in it.
    ///
    pub full_mode: bool,
    pub full: bool,
    pub content: Content,
    /// What its "?" asks the help for: `panel:<id>`; the Quality Control
    /// section's, `check:<id>` of the check that is on.
    /// None: the program has no help, and the header no "?".
    pub help: Option<String>,
    /// The command of its header's own-window button.
    pub window: Option<&'static str>,
}

/// The map of the keys that a frame names its chords by: another `Arc` is another map.
#[derive(Clone)]
pub(crate) struct KeysShown(pub(crate) Arc<Shortcuts>);

impl std::fmt::Debug for KeysShown {
    /// Without the map's rows: it knows those not offered too, and the frame does not show them.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("KeysShown").finish_non_exhaustive()
    }
}

impl PartialEq for KeysShown {
    fn eq(&self, other: &KeysShown) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// What the frame of a window shows: the plain data its widgets are brought to.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FrameShown {
    /// `<document name> — <application name>`, or the application's name.
    pub title: String,
    pub status: String,
    /// The bytes of the status line told in the color of a warning, part by part.
    pub status_warning: Vec<Range<usize>>,
    /// The message in it, for a screen reader to tell, and which refusal it is, so that the same words
    /// are told again.
    pub told: Option<(String, u64)>,
    /// What stands at the right end of the status line, in a window of a program with no document.
    pub state: Vec<Content>,
    /// The command that showed the place the window was brought to last.
    pub brought: Option<Invocation>,
    pub toolbar: Vec<(ToolbarPlace, ToolbarEntry)>,
    /// Of each space of the toolbar's list, how many entries stand before it; none: there is no list.
    pub toolbar_spaces: Option<Vec<usize>>,
    /// What the chords of the menus and of the fields' lists are written by.
    pub keys: KeysShown,
    pub zoom: ZoomShown,
    pub page: PageShown,
    /// The options bar: the current tool's title and its options.
    pub tool: String,
    /// What the options bar's "?" asks the help for: `tool:<id>` of the current tool.
    /// None: the program has no help, and the bar no "?".
    pub help: Option<String>,
    pub options: Option<Content>,
    /// The group of the window's mode after the tool's options:
    /// empty in Preview.
    pub mode: Vec<Content>,
    /// The switch of the tool's deeper zoom, between the two; none for a tool with no
    /// exact point.
    pub deeper: Option<ToolbarItem>,
    /// The strip over the document that tells of its file, or of a profile that is not the
    /// file's.
    pub notice: Option<NoticeShown>,
    /// The row of the documents open in the window.
    pub tabs: TabsShown,
    /// The comparison bar under it.
    pub compare: Option<CompareShown>,
    pub strip: Vec<StripItem>,
    /// The drawers stand in a column at the right of the page, with tabs in place of the strip.
    pub column: bool,
    /// The width of the open drawer, before it yields to the window.
    pub drawer_width: f64,
    /// How often a command gave the drawer and the side panel a width, the one they had too: another
    /// count ends what a drag left of that panel.
    pub widths_set: (u64, u64),
    pub drawer: Option<PanelShown>,
    /// The heading of the drawer, by its text key, the last press of a sign at the page asked for,
    /// and the count of such presses: another count scrolls the drawer to it.
    pub heading: Option<(&'static str, u64)>,
    pub sections: Vec<PanelShown>,
    /// The toolbar is shown; its entries are `toolbar`.
    pub toolbar_shown: bool,
    /// The layout of the panels in effect.
    pub arrangement: PanelLayout,
    /// The menus of the window, drawn by the in-window bar on Linux.
    pub menus: Vec<Menu>,
    /// The color picker open in the window, not in a panel's own.
    pub picker: Option<PickerShown>,
    /// The window's open tool menu.
    pub tool_menu: Option<MenuShown>,
    /// The interface's language: a change rebuilds every part of the frame.
    pub language: Language,
}

/// Who owns a press: the window's tool, the lent Hand, or the own frame's sides,
/// which no tool of the registry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Tool,
    Hand,
    Sides,
    /// The page's triangle of what the engine left out or its wrench of what it
    /// repaired.
    Triangle,
}

/// A press in progress: its first button, its owner and the pointer's last surface point.
#[derive(Clone, Copy, Debug)]
struct Press {
    button: Button,
    owner: Owner,
    last: PointerEvent,
}

/// A swap of files whose key is down: what it turned from and to, and when.
#[derive(Clone, Copy, Debug)]
struct SwapHold {
    key: Key,
    left: WindowId,
    shown: WindowId,
    since: Instant,
}

/// The key of a swap let go within this was a tap: the file it showed stays.
const SWAP_TAP: Duration = Duration::from_millis(350);

/// The Hand a window lends while plain Space is held and for a middle drag; it
/// changes no tool.
#[derive(Default)]
struct Lent {
    /// A plain Space down was taken and its release has not come.
    space: bool,
    /// Alt is held, alone or with Shift: the deeper zoom shows.
    alt: bool,
    /// What the window's menu asks on Windows after a hold of Alt or after Shift+F10.
    hold: Rc<AltHold>,
    /// Made at its first use, then kept.
    hand: Option<Box<dyn Tool>>,
    press: Option<Press>,
    brought: Option<Brought>,
    /// The primary press began with Control on macOS ([`Shell::control_click`]).
    control_click: bool,
}

/// Where the arrow keys brought the pointer of the tool in hand.
///
#[derive(Clone, Copy, Debug)]
struct Brought {
    /// The pointer's own place, and the one the tool is told.
    stood: [f64; 2],
    to: [f64; 2],
    /// An arrow takes what stands: not after one that moved the pointer alone, until a button.
    takes: bool,
    /// The tool's press left [`SHAKE`]: both places go with the pointer.
    goes: bool,
}

/// The pointer within this of where it stood keeps the place brought: the tools' click.
const SHAKE: f64 = 3.0;

/// How long the end of the program waits for the thread of the tiles in the system's folder:
/// it may stand in a slow removal, which the process's end cuts. The tests, which remove the folder,
/// wait for the thread.
#[cfg(not(any(test, feature = "testing")))]
const TILES_LET_GO: Duration = Duration::from_millis(20);
#[cfg(any(test, feature = "testing"))]
const TILES_LET_GO: Duration = Duration::from_secs(60);
/// How long between two tries for the cache folder while another copy of the program has it.
#[cfg(not(any(test, feature = "testing")))]
const TILES_AGAIN: Duration = Duration::from_secs(1);
#[cfg(any(test, feature = "testing"))]
const TILES_AGAIN: Duration = Duration::from_millis(2);

/// The rounds the moves of one frame get ahead of its redraw: a mouse of 125 moves a
/// second makes about two moves a frame at 60 Hz, so both are in the frame; a faster one costs no
/// more.
const ROUNDS_AHEAD: u32 = 2;

/// The least time from the start of one refresh of the windows to one a hover asks for that no tool
/// took: the moves of a mouse of 125 a second come 8 ms apart, so each is shown
/// at once; one of 1000 costs a sixth.
const HOVER: Duration = Duration::from_millis(6);

/// What the event loop has come to while a round may be owed ([`Shell::due`]).
#[derive(Clone, Copy)]
pub(crate) enum Turn {
    /// No event waits: the loop is about to sleep.
    Idle,
    /// This window is to be drawn: the toolkit's number of it.
    Redraw(u64),
    /// Any event but a move: it finds what it always found.
    Event,
}

/// The session of the application and everything around it that knows no toolkit.
pub(crate) struct Shell {
    /// The application's name.
    name: String,
    /// The text of [`Input::Copy`] until it is taken.
    copied: Option<String>,
    /// Whether a button of the pointer is down in a window of the program ([`Shell::pressing`]).
    pressing: bool,
    /// Whether a key's edit and its command run ([`Shell::keying`]).
    keying: bool,
    /// The window told of a refusal within the click or the key that runs now, whose own command must
    /// not end the word it brought.
    told_pressed: Option<WindowId>,
    /// How many times a window was refused something.
    refusals: u64,
    /// That count as a window was last told of one.
    refused_at: HashMap<WindowId, u64>,
    /// How often a command gave each window's drawer and side panel a width ([`FrameShown::widths_set`]).
    widths_set: HashMap<WindowId, (u64, u64)>,
    /// The window with the system's focus: a document window, or a panel's own window and its
    /// document's.
    in_focus: Option<(WindowId, Option<&'static str>)>,
    /// [`Shell::set_whole`].
    whole: Option<Whole>,
    /// The id of the Flatpak the program runs in.
    flatpak: Option<String>,
    registrar: Registrar,
    /// Writes the arrangement; `None` in tests and when the system names no folder.
    store: Option<Writer>,
    /// The settings file the start did not take, till the person is told.
    unread: Option<Unread>,
    /// `recent.json`; `None` in tests and when the system
    /// names no folder: the list lives for the run.
    recent_file: Option<std::path::PathBuf>,
    /// The recent files' changes taken from the session and not yet written, ahead of the
    /// next ones: a passing error must not lose them.
    recent_kept: Vec<ifpdf_view_commands::RecentChange>,
    session: Session,
    /// The parts of the canvases of the panels.
    canvases: CanvasParts,
    jobs: Jobs,
    tools: HashMap<WindowId, Box<dyn Tool>>,
    /// The tools a pick set aside, by window and id, each with its state: a return to one finds
    /// it as it was left.
    kept: HashMap<(WindowId, &'static str), Box<dyn Tool>>,
    /// Openings asked by a path, for their log line: source, file name, start.
    openings: HashMap<WindowId, (OpenFrom, String, Instant)>,
    /// The picture last logged per window.
    logged: HashMap<WindowId, usize>,
    /// The disk store of tiles, for its reads in the log.
    tiles: Option<TileStore>,
    /// Openings whose "page on screen" line is still to come: file name, start, the store's
    /// reads at the start.
    to_screen: HashMap<WindowId, ToScreen>,
    requests: Vec<WindowRequest>,
    /// The files opened together whose openings are not over, and the windows made for one that
    /// failed, to be closed ([`record`]).
    together: Vec<record::Together>,
    closings: Vec<record::Closing>,
    /// Files of Open Recent that need a window made, each with the one it was asked in
    /// ([`Shell::take_beside`]).
    beside: Vec<(WindowId, groups::Group)>,
    /// What came for a window whose document has unsaved work and waits for the answer about that:
    /// the ones not asked about yet, and the one that goes on after the answer.
    aside: Vec<(WindowId, groups::Then)>,
    then: Option<(WindowId, groups::Then)>,
    /// Jobs a command started by `RunContext::spawn`, polled for their failures.
    started: Vec<JobHandle>,
    /// The heading of Messages the last press of a sign at the page asked for, and the count of
    /// such presses, per window.
    headings: HashMap<WindowId, (&'static str, u64)>,
    /// The open color picker per document window, in it or in a panel's own window, and the count
    /// of openings.
    pickers: HashMap<WindowId, PickerState>,
    picker_openings: u64,
    /// The open tool menu per window and the count of openings.
    menus: HashMap<WindowId, OpenMenu>,
    /// The document a picker or a tool menu was opened over while another file is on its way into
    /// its window: a reading, or the making of its PDF ([`Shell::remember_over`]).
    opened_over: HashMap<WindowId, Option<DocumentId>>,
    menu_openings: u64,
    /// The lent Hand per window.
    lent: HashMap<WindowId, Lent>,
    /// The key of a swap of files that is down. One for the program, not in [`Lent`]: a turn
    /// tells the tab left that it lost the focus, and the hold is to outlive its own turn.
    swap_hold: Option<SwapHold>,
    /// What the hands do in a window of the system, as last told ([`Shell::hands`]), and where its
    /// pointer is: they hold the beat of two files that blink.
    on_hands: HashMap<TabRowId, Hands>,
    pointers: HashMap<TabRowId, Rc<Pointer>>,
    /// When the event loop last woke from waiting.
    woke: Option<Instant>,
    /// Set by an off-thread document/tile reclaim so `Shell::poll` runs `collect` on the UI
    /// thread.
    ui_reclaim: Arc<AtomicBool>,
    /// Optional allocator collect hook for this shell.
    collect: Option<Wake>,
    /// The system whose pointer looks the windows show: the running one; the tests' own.
    platform: Platform,
    /// A move that may wait is given ([`Shell::moved`]): what asks for a round owes one.
    lazy: bool,
    /// Whose work the questions of a move given once more take ([`Shell::once_more`]).
    again: Option<CatchWork>,
    /// Since when a round waits, owed by a move.
    owed: Option<Instant>,
    /// When the last refresh of the windows began, and whether a hover after it waits to be shown
    /// ([`Shell::hovered`]).
    refreshed: Option<Instant>,
    hover: bool,
    /// The window the owing moves come in, the toolkit's number of it: its frames alone count, for
    /// the windows are redrawn each in its own time.
    dragged: Option<u64>,
    /// The owed rounds made since the last redraw of `dragged`, of [`ROUNDS_AHEAD`].
    ahead: u32,
    /// The memory pressure last reported.
    pressure: ifpdf_view_commands::Pressure,
    /// The rounds made.
    #[cfg(test)]
    rounds: usize,
    /// The pointer events the windows' own tools were given.
    #[cfg(test)]
    reached: usize,
    /// Every invocation run, in order: the tests' record.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) ran: Vec<Invocation>,
}

impl Shell {
    /// A shell of the application `name` over `registrar` drawing by `render`; `wake` is called
    /// when a job's result is sent. The session takes the registered points, refusing a panel's
    /// context nobody registers (the start is refused), and the store's arrangement, if any.
    pub(crate) fn new(
        name: &str,
        registrar: Registrar,
        render: Arc<dyn Render>,
        wake: Option<Wake>,
        store: Option<Store>,
    ) -> Result<Shell, Error> {
        Shell::new_with_reclaim(name, registrar, render, wake, store, None)
    }

    /// As [`Shell::new`], wiring an allocator `collect` hook across the job workers, off-thread
    /// document drops, and UI-thread `Shell::poll`. The calling thread is the
    /// interface's: [`crate::platform::memory::collect`] never forces the purge on it.
    pub(crate) fn new_with_reclaim(
        name: &str,
        registrar: Registrar,
        render: Arc<dyn Render>,
        wake: Option<Wake>,
        store: Option<Store>,
        collect: Option<Wake>,
    ) -> Result<Shell, Error> {
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(2, 5));
        let mut session = Session::new(render);
        // The run's facts for the timing log: the threads' priority classes, the
        // workers' read as each starts, and the resident memory.
        ifpdf_view_commands::timing::set_class_reader(crate::platform::system::thread_class);
        let workers = Arc::new(Mutex::new(Vec::new()));
        let start: Wake = {
            let workers = Arc::clone(&workers);
            Arc::new(move || {
                if let Some(class) = crate::platform::system::thread_class() {
                    workers
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(class);
                }
            })
        };
        session
            .timing_mut()
            .set_classes(crate::platform::system::thread_class(), workers);
        session
            .timing_mut()
            .set_resident_reader(crate::platform::system::resident_bytes);
        // Before the points: the availability reads there what its first answers are taken from.
        session.set_settings_folder(store.as_ref().map(|store| store.folder().to_path_buf()));
        registrar.give_points(&mut session)?;
        // The workers of the panels' pictures wake the loop as the session's pool does.
        //
        session.set_picture_wake(wake.clone());
        session.set_picture_collect(collect.clone());
        let stored = store.map(Store::start).unwrap_or_default();
        if let Some(arrangement) = stored.arrangement {
            session.set_start_arrangement(arrangement);
        } else {
            // No stored arrangement: the ring takes the arrangement's defaults.
            session.set_around(ifpdf_view_commands::Around::default());
            session.set_rest_order(ifpdf_view_commands::RestOrder::default());
            // And so does the map for the lens.
            session.set_map(true);
        }
        // "Prepare on Open": the setting on waits at each opening, off draws the
        // level at rest only.
        session.set_prepare(if session.start_arrangement().prepare {
            ifpdf_view_commands::Prepare::Open
        } else {
            ifpdf_view_commands::Prepare::Rest
        });
        let jobs = Jobs::with_hooks(threads, wake.clone(), Some(start), collect.clone());
        let ui_reclaim = Arc::new(AtomicBool::new(false));
        let ui_thread = std::thread::current().id();
        if let Some(collect_hook) = collect.clone() {
            crate::platform::memory::spare_this_thread();
            let reclaim_handle = jobs.reclaim_handle();
            let ui_flag = Arc::clone(&ui_reclaim);
            let reclaim: Wake = Arc::new(move || {
                collect_hook();
                reclaim_handle.reclaim();
                if std::thread::current().id() != ui_thread {
                    ui_flag.store(true, Ordering::Release);
                    if let Some(wake) = &wake {
                        wake();
                    }
                }
            });
            session.set_reclaim(Some(reclaim));
        }
        let canvases = registrar.canvas_parts(jobs.waker());
        let mut shell = Shell {
            name: name.to_string(),
            copied: None,
            pressing: false,
            keying: false,
            told_pressed: None,
            refusals: 0,
            refused_at: HashMap::new(),
            widths_set: HashMap::new(),
            in_focus: None,
            whole: None,
            flatpak: None,
            registrar,
            store: stored.writer,
            unread: stored.unread,
            recent_file: None,
            recent_kept: Vec::new(),
            session,
            canvases,
            jobs,
            tools: HashMap::new(),
            kept: HashMap::new(),
            openings: HashMap::new(),
            logged: HashMap::new(),
            tiles: None,
            to_screen: HashMap::new(),
            requests: Vec::new(),
            together: Vec::new(),
            closings: Vec::new(),
            beside: Vec::new(),
            aside: Vec::new(),
            then: None,
            started: Vec::new(),
            headings: HashMap::new(),
            pickers: HashMap::new(),
            picker_openings: 0,
            menus: HashMap::new(),
            opened_over: HashMap::new(),
            menu_openings: 0,
            lent: HashMap::new(),
            swap_hold: None,
            on_hands: HashMap::new(),
            pointers: HashMap::new(),
            woke: None,
            ui_reclaim,
            collect,
            platform: Platform::current(),
            lazy: false,
            again: None,
            owed: None,
            refreshed: None,
            hover: false,
            dragged: None,
            ahead: 0,
            pressure: ifpdf_view_commands::Pressure::Normal,
            #[cfg(test)]
            rounds: 0,
            #[cfg(test)]
            reached: 0,
            #[cfg(any(test, feature = "testing"))]
            ran: Vec::new(),
        };
        shell.set_sandbox(crate::platform::sandbox());
        Ok(shell)
    }

    /// The Flatpak sandbox the program runs in.
    pub(crate) fn set_sandbox(&mut self, sandbox: Option<ifpdf_view_commands::Sandbox>) {
        let id = sandbox.as_ref().and_then(|sandbox| sandbox.id());
        self.flatpak = id.map(str::to_string);
        self.session.set_sandbox(sandbox);
    }

    /// The command for a terminal that shows the program the file the window's opening did not find, or
    /// the files of a group ([`Session::lacking`]). Made here from the opening's own word and the
    /// sandbox's id alone: a person pastes it, so no text of a message, which an extension may tell,
    /// comes near it.
    fn command(&self, window: WindowId) -> Option<String> {
        let place = match self.session.lacking(window)? {
            FilePermission::Home => "home",
            FilePermission::Host => "host",
        };
        let id = self.flatpak.as_deref()?;
        Some(format!(
            "flatpak override --user --filesystem={place}:ro {id}"
        ))
    }

    /// Draws through a memory cache over the disk store in `folder`, both at the stored
    /// bounds: `app.rs` names the system's cache folder;
    /// tests keep the memory cache alone. While another copy of the program has the folder, this one
    /// draws from memory; the round its wake asks begins the work at rest.
    pub(crate) fn set_tile_folder(&mut self, folder: Option<&std::path::Path>) {
        let disk = ifpdf_view_commands::gib_bytes(self.session.start_arrangement().tile_disk_gib);
        let own = Own {
            lets_go: TILES_LET_GO,
            again: TILES_AGAIN,
            wake: self.jobs.waker(),
        };
        let store = folder.and_then(|folder| TileStore::open_own(folder, disk, own));
        if let Some(store) = &store {
            // macOS asks the person at the listing of a folder next to a PDF:
            // there only who chose a place next to the file.
            store.look_beside(!cfg!(target_os = "macos"));
            // The files next to a PDF get its own access list; on Linux by the store itself.
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            store.set_access_lists(Arc::new(crate::platform::access_list::Lists));
        }
        self.session
            .set_tile_cache(TileCache::new(TILE_CACHE_BYTES, store.clone()));
        // Here, not by the arrangement read at the start: a first run has none.
        self.session.bound_tile_memory();
        self.tiles = store;
    }

    /// Waits for the tiles of the closed documents to leave the disk, where the setting asks it:
    /// `App::exiting`'s last call, after [`Shell::quit`]. Until `places` at most for what
    /// lies next to files, until `system` for the system's folder, whose rest goes at the next start.
    pub(crate) fn finish_tiles(&self, places: Instant, system: Instant) {
        if let Some(store) = &self.tiles
            && !store.finish(places, system)
        {
            tracing::info!("tiles of closed documents are left on the disk");
        }
    }

    /// The folder of the timing logs of files; `None` ends
    /// the writer, as `App::exiting` does at quit.
    pub(crate) fn set_log_folder(&mut self, folder: Option<std::path::PathBuf>) {
        self.session.set_log_folder(folder);
    }

    /// Where the recent files are kept, named by `app.rs` alone; the file read into the
    /// session, so the menus show it at start.
    pub(crate) fn set_recent_file(&mut self, file: Option<std::path::PathBuf>) {
        if let Some(file) = &file {
            match ifpdf_view_commands::recent::merged(std::fs::read_to_string(file), &[]) {
                Some(recent) => self.session.set_recent(recent),
                None => tracing::warn!(path = %file.display(), "the recent files are not read"),
            }
        }
        self.recent_file = file;
    }

    /// The system's name and the commit of a program none was given, for the timing log's head.
    pub(crate) fn set_program(&mut self, system: String, source: Option<String>) {
        self.session.timing_mut().set_program(system, source);
    }

    /// What draws the windows, for the timing log's head and the Debug drawer.
    pub(crate) fn set_graphics(&mut self, graphics: Graphics) {
        self.session.timing_mut().set_graphics(graphics);
    }

    /// Another renderer draws the windows from now on, for the same two and the open logs.
    #[cfg(target_os = "windows")]
    pub(crate) fn change_renderer(
        &mut self,
        renderer: &'static str,
        why: &'static str,
        os_error: Option<i32>,
    ) {
        (self.session.timing_mut()).change_renderer(renderer, why, os_error);
    }

    pub(crate) fn texts(&self) -> &Texts {
        self.registrar.text_tables()
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn registrar(&self) -> &Registrar {
        &self.registrar
    }

    /// The own window of `panel` was closed by the person; no round follows
    /// ([`Shell::close_window`]). The hands on it go with it: whether a version that waited for them
    /// has come.
    pub(crate) fn panel_window_closed(&mut self, window: WindowId, panel: &'static str) -> bool {
        self.session.panel_window_closed(window, panel);
        self.cancel_own_picker(window, panel);
        let front = self.in_focus == Some((window, Some(panel)));
        self.focus_off(window, Some(panel));
        let came = front && self.hands(window, Some(panel), Hands::Off);
        self.wake_if_due();
        came
    }

    /// The color picker open in the own window of `panel`.
    pub(crate) fn own_picker(&self, window: WindowId, panel: &str) -> Option<&PickerShown> {
        let shown = self.pickers.get(&window)?.shown();
        let own = shown.own.as_ref()?;
        (own.panel == panel).then_some(shown)
    }

    /// Closes the color picker of the own window of `panel` as Cancel: a mark's, it has no trial.
    pub(crate) fn cancel_own_picker(&mut self, window: WindowId, panel: &str) {
        if self.own_picker(window, panel).is_some() {
            self.pickers.remove(&window);
        }
    }

    /// Whether a color picker is open over the document, not in a panel's own window.
    fn picker_over(&self, window: WindowId) -> bool {
        (self.pickers.get(&window)).is_some_and(|picker| picker.shown().own.is_none())
    }

    /// The session, for the question about a window's file, whose state is the window's own, and for
    /// what a test sets in it.
    pub(crate) fn session_mut(&mut self) -> &mut Session {
        &mut self.session
    }

    /// The keyboard's layout, by which the keys act and are named.
    pub(crate) fn set_layout(&mut self, layout: Layout) {
        self.session.set_layout(layout);
    }

    /// The canvases of a window after its refresh: the new ones get their parts, and the parts called
    /// from outside are told. The parts whose place is gone go.
    pub(crate) fn tend_canvases(
        &self,
        tree: &mut impl Tree,
        canvases: impl IntoIterator<Item = masonry::core::WidgetId>,
    ) {
        self.tend_canvases_by(tree, canvases, &crate::canvas::Pressing::default());
    }

    /// [`Shell::tend_canvases`] of a document window, whose canvas over the page may have a press.
    pub(crate) fn tend_canvases_by(
        &self,
        tree: &mut impl Tree,
        canvases: impl IntoIterator<Item = masonry::core::WidgetId>,
        pressing: &crate::canvas::Pressing,
    ) {
        self.canvases.settle(&self.session);
        crate::canvas::tend(tree, canvases, &self.canvases, self.platform, pressing);
    }

    pub(crate) fn session(&self) -> &Session {
        &self.session
    }

    /// The report's snapshot of `window`.
    pub(crate) fn set_report_snapshot(
        &mut self,
        window: ifpdf_view_commands::WindowId,
        png: Vec<u8>,
    ) -> bool {
        self.session.set_report_snapshot(window, png)
    }

    /// The snapshot asked for was not taken: the Report window says so.
    pub(crate) fn refuse_report_snapshot(&mut self) {
        self.session.refuse_report_snapshot();
    }

    /// A new tab right of `beside`, as a second file opened there gets one.
    #[cfg(test)]
    pub(crate) fn open_tab_beside(
        &mut self,
        beside: ifpdf_view_commands::WindowId,
    ) -> ifpdf_view_commands::WindowId {
        self.session.open_tab(beside)
    }

    /// The tab `window` turned to for the report's snapshot, as at a click on it; its window of
    /// the system comes no nearer to the front.
    pub(crate) fn turn_for_report(&mut self, window: ifpdf_view_commands::WindowId) {
        self.session.turn(window);
    }

    /// What came of a picture asked of the clipboard for the report at the sending `sends`;
    /// the error is the refusal, which the Report window shows too.
    pub(crate) fn paste_report_picture(
        &mut self,
        sends: u64,
        came: Result<Vec<u8>, ifpdf_view_commands::problem::NoPicture>,
    ) -> Result<(), ifpdf_view_commands::Error> {
        self.session.paste_report_picture(sends, came)
    }

    /// The system's word on motion: whether the frame of a click in Messages blinks.
    pub(crate) fn set_reduced_motion(
        &mut self,
        reduced: impl Fn() -> bool + Send + Sync + 'static,
    ) {
        self.session.set_reduced_motion(reduced);
    }

    /// What a report says of the program.
    pub(crate) fn set_report_facts(&mut self, version: String, system: String) {
        self.session.set_report_facts(version, system);
    }

    /// The files of the program's own log, whose end goes with a report.
    pub(crate) fn set_report_logs(&mut self, logs: Vec<std::path::PathBuf>) {
        self.session.set_report_logs(logs);
    }

    /// Where a document window stands, for the run after an update.
    pub(crate) fn set_window_place(
        &mut self,
        window: WindowId,
        place: ifpdf_view_commands::reopen::WindowPlace,
    ) {
        self.session.set_window_place(window, place);
    }

    /// The program and where its updates come from.
    pub(crate) fn set_updates(&mut self, setup: ifpdf_view_commands::updates::Setup) {
        self.session.set_updates(setup);
    }

    /// The first frame of the program is on the screen.
    pub(crate) fn first_frame_drawn(&mut self) {
        self.session.first_frame_drawn();
    }

    /// The files to open again after an update were asked for.
    pub(crate) fn reopened_asked(&mut self) {
        self.session.reopened_asked();
    }

    /// The command that installs the update by hand was copied.
    pub(crate) fn update_command_copied(&mut self) {
        self.session.update_command_copied();
    }

    /// Closes the documents of the row `window` stands in: its window of the system goes.
    pub(crate) fn close_row(&mut self, window: WindowId) {
        self.session.keep_row(window);
        let tabs = self.session.tabs(window).to_vec();
        self.close_windows(&tabs);
    }

    /// After [`Shell::quit`]: the windows closed since that copy are written down.
    pub(crate) fn write_closed(&mut self) {
        self.session.write_closed();
    }

    /// Where a report of a problem goes, and who hears of it, on the
    /// program's `site`.
    pub(crate) fn set_reports(
        &mut self,
        reports: crate::Reports,
        name: &str,
        site: Option<&'static str>,
    ) {
        // Every field by name: a new one that is not passed on does not compile clean.
        let crate::Reports {
            page,
            service,
            listener,
        } = reports;
        self.session.set_reports(service, page, name);
        let wake = self.jobs.waker();
        self.session.set_report_listener(listener, site, wake);
    }

    /// Whether the program has a site: without one, no help on the web is offered.
    pub(crate) fn set_site(&mut self, present: bool) {
        self.session.set_site(present);
    }

    /// The same of the list of licenses ([`crate::licenses`]).
    pub(crate) fn set_licenses(&mut self, present: bool) {
        self.session.set_licenses(present);
    }

    /// The file at `path` is added to `document`, over which `window` asked for it.
    pub(crate) fn add_file(
        &mut self,
        window: WindowId,
        document: &ifpdf_view_commands::Source,
        path: std::path::PathBuf,
    ) {
        if let Err(error) = self.session.add_file(window, document, path, &self.jobs) {
            self.refuse(window, error);
        }
    }

    /// A command refused in `window`, or a failure found after its round:
    /// told until the person's next command there, past the click or the key that brought it.
    pub(crate) fn refuse(&mut self, window: WindowId, error: Error) {
        self.refusals += 1;
        self.refused_at.insert(window, self.refusals);
        if self.pressing || self.keying {
            self.told_pressed = Some(window);
        }
        self.session.refuse_command(window, error);
    }

    /// A button of the pointer goes down in a window, before its widgets hear of it, or has gone up,
    /// after they have: the whole of a click.
    pub(crate) fn pressing(&mut self, down: bool) {
        self.pressing = down;
        self.told_pressed = None;
    }

    /// The edit a key takes from its field begins, or the key's own command after it has run: the two
    /// are one gesture, as a click is. A button held meanwhile stays held.
    pub(crate) fn keying(&mut self, on: bool) {
        self.keying = on;
        if !self.pressing {
            self.told_pressed = None;
        }
    }

    /// How many refusals were told by now, for [`Shell::refuse_text`].
    pub(crate) fn refusals(&self) -> u64 {
        self.refusals
    }

    /// A text a field did not take told in `window`, where the command it came with was not itself
    /// refused since `before`; it stands until the person's next command there.
    pub(crate) fn refuse_text(&mut self, window: WindowId, error: Error, before: u64) {
        if self.refusals == before {
            self.refuse(window, error);
        }
    }

    /// The person's command begins in `window`: the word of a save goes, and of a refusal but by this
    /// very click or key.
    fn begins(&mut self, window: WindowId) {
        self.session.drop_saved_word(window);
        if self.told_pressed != Some(window) {
            self.session.drop_refusal(window);
        }
    }

    /// A window of the session with its current tool (View's hand tool) made.
    pub(crate) fn open_window(&mut self) -> WindowId {
        let window = self.session.open_window();
        self.follow_tool(window);
        self.measuring(window);
        window
    }

    /// Tells the session whether the window's tool has an aim: its own, whatever
    /// Alt, its switch or the pointer say.
    fn measuring(&mut self, window: WindowId) {
        let measuring = self.tools.get(&window).is_some_and(|tool| {
            !matches!(tool.aim(&ToolView::new(&self.session, window)), Aim::Never)
        });
        self.session.set_measuring(window, measuring);
    }

    /// Makes the window's tool when the session's current tool differs from it; whether it did.
    fn follow_tool(&mut self, window: WindowId) -> bool {
        let Some(id) = self.session.tool(window) else {
            return false;
        };
        if self.tools.get(&window).map(|tool| tool.spec().id) == Some(id) {
            return false;
        }
        let tool = match self
            .kept
            .keys()
            .find(|(w, kept)| *w == window && *kept == id)
        {
            Some(&key) => self.kept.remove(&key),
            None => self.registrar.make_tool(id),
        };
        let Some(tool) = tool else {
            return false;
        };
        if let Some(old) = self.tools.insert(window, tool) {
            self.kept.insert((window, old.spec().id), old);
        }
        // Another tool in hand ends a place brought at once: the pointer is where it stood.
        if let Some(brought) = (self.lent.get_mut(&window)).and_then(|lent| lent.brought.take()) {
            let at = (self.session.view(window)).and_then(|view| view.pointer_at());
            let mods = at.map_or(Mods::NONE, |(_, mods)| mods);
            self.tell(window, brought.stood, mods);
        }
        true
    }

    /// Makes the tools in hand those of the session, which a poll itself may put in the place of
    /// others (an extension stopped, or one that cannot be used any more): what went gets no call
    /// after it, and its menu closes.
    fn follow_tools(&mut self) {
        let mut changed = false;
        for window in self.session.windows().to_vec() {
            if self.follow_tool(window) {
                self.measuring(window);
                changed = true;
            }
        }
        if changed {
            self.close_stale();
        }
    }

    /// Whether the document of `window` is not worked with: another file is being read in its place,
    /// or the window waits for its level. While the other's PDF is made, or its reading takes long
    /// (`View::stands_still`), it is.
    fn stands(session: &Session, window: WindowId) -> bool {
        (session.view(window)).is_some_and(|view| view.stands_still()) || session.waiting(window)
    }

    /// A picker or a tool menu opens in `window`: while a PDF is made there, or a reading takes
    /// long, it is remembered over which document, for either ends in another one with no new
    /// reading before it ([`Shell::close_over_another`]).
    fn remember_over(&mut self, window: WindowId) {
        if let Some(view) = self.session.view(window).filter(|view| view.being_opened()) {
            self.opened_over.insert(window, view.document());
        }
    }

    /// Closes what was opened over a document while the PDF of another was made or its reading took
    /// long, once the window shows another. Then the document is forgotten if nothing is on its way
    /// any more: a making or a reading that failed leaves it and what is open over it.
    fn close_over_another(&mut self) {
        let (session, pickers, menus) = (&self.session, &mut self.pickers, &mut self.menus);
        self.opened_over.retain(|window, over| {
            let view = session.view(*window);
            if view.is_some_and(|view| view.document() == *over) {
                return view.is_some_and(|view| view.being_opened());
            }
            menus.remove(window);
            let of_document = |picker: &PickerState| ends_with_document(picker.form());
            if pickers.get(window).is_some_and(of_document) {
                pickers.remove(window);
            }
            false
        });
    }

    /// Closes what an opening or another tool ends: a mark's picker and the substrate's close at an
    /// opening as Cancel; a tool menu closes when another tool is picked, at another
    /// page or at an opening.
    fn close_stale(&mut self) {
        let session = &self.session;
        self.pickers.retain(|window, picker| {
            !(Shell::stands(session, *window) && ends_with_document(picker.form()))
        });
        self.menus.retain(|window, menu| {
            let view = session.view(*window);
            !Shell::stands(session, *window)
                && view.is_some_and(|view| Some(view.page()) == menu.page)
                && session.tool(*window).map(str::to_string) == menu.tool
        });
    }

    /// What follows a poll of the session: the tools in hand,
    /// then what waited for it (`Registry::run_asked`), the files whose document shows and the
    /// commands asked for while it polled; if any ran, the tools again and one more poll, as after
    /// a command of the user's. What that poll asks for waits for the next round, which the
    /// session's `wake_at` brings at once. Before the log, so that the refusal of a file stands in
    /// the line of its opening. Whether any ran.
    fn after_poll(&mut self) -> bool {
        self.close_over_another();
        self.follow_tools();
        let mut cx = RunContext::new(&mut self.session, None, &self.jobs)
            .with_texts(self.registrar.text_tables());
        let ran = self.registrar.registry().run_asked(&mut cx);
        self.requests.extend(cx.take_requests());
        self.started.extend(cx.take_jobs());
        if ran {
            self.follow_tools();
            self.close_stale();
            self.session.poll(&self.jobs);
            self.follow_tools();
        }
        ran
    }

    /// Hands the arrangement last changed to its writer, if one changed and there is a store;
    /// `app.rs` calls it once per batch of events and at exit.
    pub(crate) fn save_arrangement(&mut self) {
        self.save_recent();
        let Some(arrangement) = self.session.take_arrangement_change() else {
            return;
        };
        if let Some(store) = &self.store {
            store.write(arrangement);
        }
    }

    /// The settings file the start did not take, once.
    pub(crate) fn take_unread(&mut self) -> Option<Unread> {
        self.unread.take()
    }

    /// Waits until `deadline` at most for the arrangement to be written; whether it is.
    pub(crate) fn finish_arrangement(&self, deadline: Instant) -> bool {
        let written = (self.store.as_ref()).is_none_or(|store| store.finish(deadline));
        if !written {
            tracing::warn!("the last change of the settings was not written in time");
        }
        written
    }

    /// Waits until `deadline` at most for the files being saved, after [`Shell::quit`]: 300 ms before
    /// it they are told to stop.
    pub(crate) fn finish_saves(&mut self, deadline: Instant) {
        self.session.finish_saves(deadline);
    }

    /// Lets no append to a document's file begin any more, and waits for one that writes, without a
    /// bound: the file is the person's own, and half an addition would tear it.
    pub(crate) fn finish_appends(&self) {
        let disk = self.session.disk();
        if disk.appends(None)
            && let Some(log) = crate::program_log::current()
        {
            let told = "the program's end waits for a document that is being written";
            log.tell(tracing::Level::INFO, told);
        }
        disk.finish_appends();
    }

    /// Tells the files being saved to stop: the person has given them up.
    pub(crate) fn stop_saves(&self) {
        self.session.stop_saves();
    }

    /// Writes the recent files' changes since the last writing:
    /// the file read again under its lock, these changes applied to what it holds,
    /// written, and the result given to the session, so another copy's files show too. A write
    /// skipped keeps the changes ahead of the next ones.
    fn save_recent(&mut self) {
        let changes = self.session.take_recent_changes();
        if changes.is_empty() {
            return;
        }
        self.recent_kept.extend(changes);
        self.write_recent();
    }

    /// Tries the recent files' changes a skipped write kept once more; `app.rs` calls it at exit,
    /// after the last `save_arrangement`: a run's last opening has no next change to carry it.
    /// Not once per batch: a lasting failure would lock and warn at each.
    pub(crate) fn save_kept_recent(&mut self) {
        if !self.recent_kept.is_empty() {
            self.write_recent();
        }
    }

    fn write_recent(&mut self) {
        let Some(file) = &self.recent_file else {
            self.recent_kept.clear();
            return;
        };
        if let Some(recent) = crate::store::merge_recent(file, &self.recent_kept) {
            self.session.set_recent(recent);
            self.recent_kept.clear();
        }
    }

    #[cfg(test)]
    pub(crate) fn close_window(&mut self, window: WindowId) {
        self.close_windows(&[window]);
    }

    /// Closes windows, one change for the rows they stood in: their jobs stop. No round follows
    /// a close by the title bar, so what waits for the next poll, the news of the modules'
    /// attendants, wakes the loop from here.
    pub(crate) fn close_windows(&mut self, windows: &[WindowId]) {
        self.session.telling_tabs(|session| {
            for window in windows {
                session.close_window(*window);
            }
        });
        self.forget_closed();
        self.wake_if_due();
        // Files opened together with this window's are told of in the next round.
        if !self.together.is_empty() {
            (self.jobs.waker())();
        }
    }

    /// Drops what is kept by window of each the session has no more: closed here, or by the session,
    /// which closes the tab Differences with its link or one of its files.
    fn forget_closed(&mut self) {
        let open = self.session.windows();
        self.tools.retain(|window, _| open.contains(window));
        self.kept.retain(|(window, _), _| open.contains(window));
        self.openings.retain(|window, _| open.contains(window));
        self.logged.retain(|window, _| open.contains(window));
        self.to_screen.retain(|window, _| open.contains(window));
        self.pickers.retain(|window, _| open.contains(window));
        self.headings.retain(|window, _| open.contains(window));
        self.lent.retain(|window, _| open.contains(window));
        self.refused_at.retain(|window, _| open.contains(window));
        self.widths_set.retain(|window, _| open.contains(window));
    }

    /// Whether anything is kept of `window`.
    #[cfg(test)]
    pub(crate) fn keeps(&self, window: WindowId) -> bool {
        self.tools.contains_key(&window)
            || self.kept.keys().any(|(of, _)| *of == window)
            || self.logged.contains_key(&window)
            || self.headings.contains_key(&window)
    }

    /// The part of the tab Controls pressed in the Settings window, the mouse's where `mouse`: a
    /// press on its switch runs no command.
    pub(crate) fn choose_controls_part(&mut self, mouse: bool) {
        self.session.set_controls_mouse(mouse);
    }

    /// The Settings window shows `tab` now, none once it is closed. A click on a tab runs no command,
    /// so where that leaves news for an attendant the loop is woken; for the same tab again it is
    /// not, for the window says it after every round.
    pub(crate) fn settings_shown(&mut self, tab: Option<ifpdf_view_commands::SettingsTab>) {
        if self.session.settings_shown() != tab {
            self.session.set_settings_shown(tab);
            self.wake_if_due();
        }
    }

    /// Wakes the loop where a poll is due that nothing else brings.
    fn wake_if_due(&self) {
        if (self.session.wake_at()).is_some_and(|at| at <= Instant::now()) {
            (self.jobs.waker())();
        }
    }

    /// Runs an invocation in `window`, keeps its window requests and polls; a refusal becomes
    /// the window's message.
    pub(crate) fn run(&mut self, window: WindowId, invocation: Invocation) {
        // The refusal is the window's message already.
        let _ = self.try_run(window, invocation);
    }

    /// The answer of a file dialog whose window was closed meanwhile, what was chosen its setting `key`:
    /// a command of the application runs in the front window `front`; one of a
    /// document runs on no other document, and `front` says that it was closed.
    pub(crate) fn run_left(&mut self, front: WindowId, invocation: Invocation, key: &str) {
        if self.registrar.registry().of_application(&invocation.id) {
            return self.run(front, invocation);
        }
        tracing::info!(command = %invocation.id, "its window was closed before the file dialog's answer: not run");
        let error =
            crate::dialog::not_run("window.closed", "window.closed.several", &invocation, key);
        self.refuse(front, error);
    }

    /// As [`Shell::run`], giving the refusal back too: a help scene stops at it (`scene.rs`).
    pub(crate) fn try_run(
        &mut self,
        window: WindowId,
        invocation: Invocation,
    ) -> Result<(), Error> {
        self.perform(window, invocation, true)
    }

    /// Runs an invocation in `window`; one of the person's takes the word of a save from the status
    /// bar at its start.
    fn perform(
        &mut self,
        window: WindowId,
        invocation: Invocation,
        persons: bool,
    ) -> Result<(), Error> {
        // A command grayed in the menus does nothing by a key either.
        if !self.session.command_available(window, &invocation.id) {
            tracing::debug!(command = %invocation.id, "nothing to act on");
            return Ok(());
        }
        if persons {
            self.begins(window);
        }
        #[cfg(any(test, feature = "testing"))]
        self.ran.push(invocation.clone());
        let widened = (invocation.id == WINDOW_WIDTH.as_str())
            .then(|| (invocation.settings.get("place")).is_some_and(|place| place == "drawer"));
        let mut cx = RunContext::new(&mut self.session, Some(window), &self.jobs)
            .with_texts(self.registrar.text_tables());
        let result =
            self.registrar
                .registry()
                .run_json(&mut cx, &invocation.id, invocation.settings);
        self.requests.extend(cx.take_requests());
        self.started.extend(cx.take_jobs());
        if let Err(error) = &result {
            tracing::warn!(command = %invocation.id, %error, "command refused");
            self.refuse(window, error.clone());
        } else if let Some(drawer) = widened {
            let set = self.widths_set.entry(window).or_default();
            *(if drawer { &mut set.0 } else { &mut set.1 }) += 1;
        }
        self.follow_tool(window);
        self.aimed(window);
        self.poll_or_owe();
        result.map(|_| ())
    }

    /// The text a command or the button of [`Input::Copy`] gave for the clipboard, once.
    pub(crate) fn take_copy(&mut self) -> Option<String> {
        self.copied.take().or_else(|| self.session.take_copy())
    }

    /// An item of a menu chosen, native or the Linux bar's: a recent file (`file.open` whose
    /// settings are a path alone) opens as the other files do ([`Shell::open_recent`]), so its
    /// opening and "page on screen" lines come as for any opening; anything else runs.
    pub(crate) fn menu(&mut self, window: WindowId, invocation: Invocation) {
        let path = (invocation.id == ifpdf_view_commands::OPEN.as_str())
            .then(|| invocation.settings.as_object())
            .flatten()
            .filter(|settings| settings.len() == 1)
            .and_then(|settings| settings.get("path")?.as_str())
            .map(std::path::PathBuf::from);
        match path {
            Some(path) => self.open_recent(window, path),
            None => self.run(window, invocation),
        }
    }

    /// The program's own command of the Edit menu's Undo or Redo; none where it has none, and for what
    /// only a text has.
    pub(crate) fn undo_command(&self, edit: Edit) -> Option<&Spec> {
        let [undo, redo] = self.session.edges().undo.as_ref()?;
        let id = match edit {
            Edit::Undo => undo,
            Edit::Redo => redo,
            _ => return None,
        };
        let mut specs = self.registrar.registry().specs();
        specs.find(|spec| spec.id.as_str() == id)
    }

    /// Whether the program's Undo and Redo do something in `window` now.
    #[cfg(target_os = "macos")]
    pub(crate) fn undoes(&self, window: WindowId) -> [bool; 2] {
        [Edit::Undo, Edit::Redo].map(|edit| {
            let spec = self.undo_command(edit);
            spec.is_some_and(|spec| self.session.command_available(window, spec.id.as_str()))
        })
    }

    /// Undo or Redo picked in the Edit menu where no text has the focus: the program's command runs,
    /// unless it is gray. Whether it has one.
    pub(crate) fn undo(&mut self, window: WindowId, edit: Edit) -> bool {
        let Some(id) = self.undo_command(edit).map(|spec| spec.id) else {
            return false;
        };
        if self.session.command_available(window, id.as_str()) {
            self.run(window, Invocation::bare(id.as_str()));
        }
        true
    }

    /// Opens a path in `window` by `file.open` with `path`; the registration with the disk host
    /// happens in the opening job. A path that is not valid Unicode is refused with `open.path`.
    pub(crate) fn open_path(&mut self, window: WindowId, path: &Path, from: OpenFrom) {
        // The refusal is the window's message already.
        let _ = self.bring_path(window, path, from, false);
    }

    /// [`Shell::open_path`] of a file that comes by itself, or is brought to the window's document
    /// (`onto_document`); a refusal is given back too.
    fn bring_path(
        &mut self,
        window: WindowId,
        path: &Path,
        from: OpenFrom,
        onto_document: bool,
    ) -> Result<(), Error> {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        match path.to_str() {
            Some(text) => {
                let reads = self.tiles.as_ref().map_or(0, TileStore::reads);
                let opening = ToScreen {
                    file: name.clone(),
                    at: Instant::now(),
                    reads,
                    over: self.session.view(window).and_then(|view| view.document()),
                };
                self.to_screen.insert(window, opening);
                self.openings.insert(window, (from, name, Instant::now()));
                let invocation = match onto_document {
                    true => Invocation::open_onto_document(text),
                    false => Invocation::open_path(text),
                };
                self.try_run(window, invocation)
            }
            None => {
                tracing::warn!(source = from.name(), file = %name, "opening refused: the path is not Unicode");
                self.session.refuse(window, path_refused(path));
                Err(path_refused(path))
            }
        }
    }

    /// The files of the last run opened in `windows`, one for each of [`Again::rows`], in their
    /// order, the front one last: each file in a tab of its row, at its spot. The files gone are named
    /// once, in the tab the front window shows.
    ///
    /// [`Again::rows`]: ifpdf_view_commands::reopen::Again::rows
    pub(crate) fn reopen(
        &mut self,
        windows: &[WindowId],
        again: &ifpdf_view_commands::reopen::Again,
    ) {
        let mut front = None;
        for (&window, row) in windows.iter().zip(again.rows()) {
            let (mut tab, mut shown) = (window, window);
            for (at, &index) in row.tabs.iter().enumerate() {
                if at > 0 {
                    tab = self.session.open_tab(tab);
                }
                if index == row.shown {
                    shown = tab;
                }
                if let Some(kept) = again.windows.get(index)
                    && let Some(file) = &kept.file
                {
                    self.open_path(tab, file, OpenFrom::Reopen);
                    self.session.restore(tab, kept);
                }
            }
            self.session.turn(shown);
            front = Some(shown);
        }
        if let Some(front) = front.filter(|_| !again.gone.is_empty()) {
            self.session.tell_gone(front, &again.gone);
            self.poll();
        }
    }

    /// Whether a document window is empty: it shows no document, and none is being opened in it.
    pub(crate) fn is_empty(&self, window: WindowId) -> bool {
        self.session.is_empty(window)
    }

    /// Whether a held key gives `chord` again: of the commands only one that
    /// steps runs at a repeat; a chord no command has is the tool's or the deeper zoom's. Asked at
    /// the end of every road of a key.
    pub(crate) fn repeats(&self, chord: Chord) -> bool {
        let run = self.session.shortcuts().run_of(chord);
        run.is_none_or(|run| self.steps(&run.id))
    }

    /// Whether the command `id` runs at every repeat of a held key.
    pub(crate) fn steps(&self, id: &str) -> bool {
        self.registrar.registry().repeats(id)
    }

    /// A key the focused widget left: the command of its chord, else the tool it picks,
    /// else the active tool's. Escape goes to the active tool first and falls through to its chord
    /// when the tool ignores it.
    /// While the color picker is open in the window only a chord with Primary or Control, or of a
    /// function key, runs: a key meant for its fields must not change the picture behind it.
    ///
    pub(crate) fn key(&mut self, window: WindowId, chord: Chord, event: &KeyEvent) -> bool {
        let escape = event.key == ifpdf_view_commands::Key::Escape;
        if self.picker_over(window) && !escape && !crate::windows::is_chord(chord) {
            return false;
        }
        // Escape with the sides in the hand gives the frame back as at the press.
        if escape && self.session.side_escape(window) {
            return true;
        }
        if escape && self.session.stop_blinking(window) {
            return true;
        }
        if escape && let Some(tool) = self.tools.get_mut(&window) {
            let reply = tool.key(&mut ToolContext::new(&self.session, window), event);
            if reply != Reply::Ignored {
                return self.reply(window, reply);
            }
        }
        if self.nudge(window, chord) {
            return true;
        }
        // What the map in effect gives the chord; a tool not during a press.
        let pressed = (self.lent.get(&window)).is_some_and(|lent| lent.press.is_some());
        let run = self.session.shortcuts().run_of(chord);
        let run = run.filter(|run| !pressed || run.id != TOOL_PICK.as_str());
        if let Some(run) = run.cloned() {
            let swaps = run.id == TAB_SWAP.as_str() && !self.of_menu(chord);
            let (since, left) = (Instant::now(), self.session.swaps_from(window));
            self.run(window, run);
            if swaps {
                self.swap_hold = left.and_then(|left| {
                    let shown = self
                        .session
                        .shown_tab(left)
                        .filter(|shown| *shown != left)?;
                    let key = chord.key;
                    Some(SwapHold {
                        key,
                        left,
                        shown,
                        since,
                    })
                });
            }
            return true;
        }
        if escape {
            return false;
        }
        let Some(tool) = self.tools.get_mut(&window) else {
            return false;
        };
        let reply = tool.key(&mut ToolContext::new(&self.session, window), event);
        self.reply(window, reply)
    }

    /// The command that `chord` runs in `window` by [`Shell::key`], for what comes before a command: none
    /// where the key is a tool's or the page's alone, or nobody's. Escape is first of all what ends
    /// something, and is never taken for one.
    pub(crate) fn key_runs(&self, window: WindowId, chord: Chord) -> Option<&Invocation> {
        let lent = self.lent.get(&window);
        // As in [`Shell::nudge`].
        let nudges = matches!(chord.key, Key::Left | Key::Right | Key::Up | Key::Down)
            && !crate::windows::is_chord(chord)
            && (!chord.mods.alt || lent.is_some_and(|lent| lent.alt))
            && self.aim(window).is_some();
        let picks = self.picker_over(window) && !crate::windows::is_chord(chord);
        if chord.key == Key::Escape || nudges || picks {
            return None;
        }
        let pressed = lent.is_some_and(|lent| lent.press.is_some());
        let run = self.session.shortcuts().run_of(chord);
        run.filter(|run| !pressed || run.id != TOOL_PICK.as_str())
    }

    /// Whether `chord` is the key of a menu's item, which the system runs and tells no release of.
    fn of_menu(&self, chord: Chord) -> bool {
        self.platform == Platform::MacOs && chord.mods.primary
    }

    /// `key` was let go in the document window at `at`: the swap it holds ends
    /// ([`Shell::end_swap`]). Whether another tab shows by it.
    pub(crate) fn key_up(&mut self, key: Key, at: Instant) -> bool {
        self.swap_hold.is_some_and(|held| held.key == key) && self.end_swap(at)
    }

    /// The hold of a swap ends at `at`, by its key or with the system's focus: later than a tap the
    /// tab left is shown again, where its row still has it and still shows the one it turned to.
    /// Whether it was.
    pub(crate) fn end_swap(&mut self, at: Instant) -> bool {
        let Some(held) = self.swap_hold.take() else {
            return false;
        };
        let late = at.saturating_duration_since(held.since) > SWAP_TAP;
        let stands = self.session.shown_tab(held.left) == Some(held.shown);
        late && stands && self.session.glance(held.left)
    }

    /// The press came in another window of the program, and so will its release: a swap by it is a
    /// tap.
    pub(crate) fn drop_swap(&mut self) {
        self.swap_hold = None;
    }

    /// When the key of the swap held was pressed.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn swap_since(&self) -> Option<Instant> {
        self.swap_hold.map(|held| held.since)
    }

    /// An arrow that no one has taken ([`Shell::key`]) moves the page:
    /// toward its side by a notch of the wheel, with Shift by the area's side less a notch. Not with
    /// another modifier, during a press on the page, while the window waits for its tiles or with the
    /// picker open. Whether it was such an arrow.
    pub(crate) fn scroll(&mut self, window: WindowId, chord: Chord) -> bool {
        let shift = chord.mods == Mods::SHIFT;
        let pressed = (self.lent.get(&window)).is_some_and(|lent| lent.press.is_some());
        if !(shift || chord.mods == Mods::NONE)
            || pressed
            || self.session.waiting(window)
            || self.picker_over(window)
        {
            return false;
        }
        let Some(area) = self.session.view(window).map(|view| view.area()) else {
            return false;
        };
        let by = |side: f64| match shift {
            true => (side - WHEEL_NOTCH).max(WHEEL_NOTCH),
            false => WHEEL_NOTCH,
        };
        let (dx, dy) = match chord.key {
            Key::Left => (by(area.width), 0.0),
            Key::Right => (-by(area.width), 0.0),
            Key::Up => (0.0, by(area.height)),
            Key::Down => (0.0, -by(area.height)),
            _ => return false,
        };
        let pan = Invocation {
            id: PAN.as_str().to_string(),
            settings: json!({ "dx": dx, "dy": dy }),
        };
        self.run(window, pan);
        true
    }

    /// An arrow key while the box shows; whether it
    /// was the box's.
    fn nudge(&mut self, window: WindowId, chord: Chord) -> bool {
        let (dx, dy) = match chord.key {
            Key::Left => (-1.0, 0.0),
            Key::Right => (1.0, 0.0),
            Key::Up => (0.0, -1.0),
            Key::Down => (0.0, 1.0),
            _ => return false,
        };
        if chord.mods.primary || chord.mods.control {
            return false;
        }
        // With Alt the arrow is the box's where Alt is held for it, else the registry's.
        let held = chord.mods.alt
            && self.lent.get(&window).is_some_and(|lent| lent.alt)
            && !self.switched(window);
        if chord.mods.alt && !held {
            return false;
        }
        let brought = self.lent.get(&window).and_then(|lent| lent.brought);
        let aim = self.aim(window);
        // The step before may have closed the box: the arrow is still its.
        if aim.is_none() && !(held && brought.is_some()) {
            return false;
        }
        // The arrow's press took the hold back from the menu: it is the box's.
        if held && let Some(lent) = self.lent.get(&window) {
            lent.hold.shows();
        }
        let Some((_, _, times)) = aim else {
            return true;
        };
        let pressed = self.lent.get(&window).and_then(|lent| lent.press);
        if self.session.waiting(window) || pressed.is_some_and(|press| press.owner != Owner::Tool) {
            return true;
        }
        let Some(view) = self.session.view(window) else {
            return true;
        };
        let Some((from, _)) = view.pointer_at() else {
            return true;
        };
        let step = 1.0 / f64::from(times);
        let to = [from[0] + dx * step, from[1] + dy * step];
        let area = view.area();
        let within =
            |[x, y]: [f64; 2]| (0.0..=area.width).contains(&x) && (0.0..=area.height).contains(&y);
        // A step out of the area, or off the page from on it, moves nothing.
        if !within(to) || (view.user_point(from).is_some() && view.user_point(to).is_none()) {
            return true;
        }
        let takes = brought.is_none_or(|brought| brought.takes);
        let stood = brought.map_or(from, |brought| brought.stood);
        let event = PointerEvent {
            kind: PointerKind::Nudge {
                dx: dx * step,
                dy: dy * step,
                takes,
            },
            button: None,
            mods: chord.mods,
            surface: SurfacePoint {
                x: from[0],
                y: from[1],
            },
            page: view.user_point(from),
        };
        self.session.catch_dropped(window);
        let Some(tool) = self.tools.get_mut(&window) else {
            return true;
        };
        match tool.pointer(&mut ToolContext::new(&self.session, window), &event) {
            Reply::Nudged { at, run } => {
                if !within(at) {
                    return true;
                }
                self.bring(window, stood, at, takes, chord.mods);
                if let Some(run) = run {
                    self.run(window, run);
                }
            }
            Reply::Ignored => {
                let moved = self.bring(window, stood, to, false, chord.mods);
                if let Some(tool) = self.tools.get_mut(&window) {
                    let reply = tool.pointer(&mut ToolContext::new(&self.session, window), &moved);
                    self.pointer_reply(window, reply, to);
                }
            }
            reply => self.pointer_reply(window, reply, from),
        }
        self.aimed(window);
        true
    }

    /// Brings the pointer to `to`: the session is told a move there, which a press in progress
    /// takes as its last, and the place is kept; the move.
    fn bring(
        &mut self,
        window: WindowId,
        stood: [f64; 2],
        to: [f64; 2],
        takes: bool,
        mods: Mods,
    ) -> PointerEvent {
        let moved = self.tell(window, to, mods);
        let lent = self.lent.entry(window).or_default();
        if let Some(press) = &mut lent.press {
            press.last = moved;
        }
        lent.brought = Some(Brought {
            stood,
            to,
            takes,
            goes: false,
        });
        moved
    }

    /// Tells the session alone that the pointer is at `at`, by which it reads the aim; the move.
    fn tell(&mut self, window: WindowId, at: [f64; 2], mods: Mods) -> PointerEvent {
        let moved = PointerEvent {
            kind: PointerKind::Move,
            button: None,
            mods,
            surface: SurfacePoint { x: at[0], y: at[1] },
            page: (self.session.view(window)).and_then(|view| view.user_point(at)),
        };
        self.session.pointer(window, &moved);
        moved
    }

    /// The pointer's event as the tool is to get it; none: a move to drop.
    fn brought(&mut self, window: WindowId, mut event: PointerEvent) -> Option<PointerEvent> {
        let lent_hand = self.hand_lent(window);
        let told = (self.session.view(window)).and_then(|view| view.pointer_at());
        let Some(lent) = self.lent.get_mut(&window) else {
            return Some(event);
        };
        let pressed = (lent.press).is_some_and(|press| press.owner == Owner::Tool);
        let Some(brought) = &mut lent.brought else {
            return Some(event);
        };
        let own = [event.surface.x, event.surface.y];
        let shaken = (own[0] - brought.stood[0]).hypot(own[1] - brought.stood[1]) <= SHAKE;
        let middle = event.kind == PointerKind::Down && event.button == Some(Button::Middle);
        if event.kind == PointerKind::Leave || middle || lent_hand || (!shaken && !pressed) {
            lent.brought = None;
            return Some(event);
        }
        if matches!(event.kind, PointerKind::Down | PointerKind::Up) {
            brought.takes = true;
        }
        if pressed && (brought.goes || !shaken) {
            let way = [
                brought.to[0] - brought.stood[0],
                brought.to[1] - brought.stood[1],
            ];
            brought.stood = own;
            brought.to = [own[0] + way[0], own[1] + way[1]];
            brought.goes = event.kind != PointerKind::Up;
        } else if event.kind == PointerKind::Move
            && told.is_some_and(|(_, mods)| mods == event.mods)
        {
            return None;
        }
        event.surface = SurfacePoint {
            x: brought.to[0],
            y: brought.to[1],
        };
        Some(event)
    }

    /// The Window reports the display `window` is on.
    pub(crate) fn set_display(&mut self, window: WindowId, display: Option<Display>) {
        self.session.set_display(window, display);
        self.poll();
    }

    /// The Window reports how the colors of the display `window` is on are seen. Whether it is another
    /// answer than before.
    pub(crate) fn set_color(&mut self, window: WindowId, color: Option<DisplayColor>) -> bool {
        self.session.set_color(window, color)
    }

    /// The Window reports the area of `window` and its display at once: one layout.
    pub(crate) fn set_place(
        &mut self,
        window: WindowId,
        width: f64,
        height: f64,
        scale: f64,
        display: Option<Display>,
    ) {
        self.session
            .set_place(window, width, height, scale, display);
        self.poll();
    }

    /// A move whose round may wait: its tool gets it and the command it asks for runs, both at once,
    /// but the round after them is owed ([`Shell::owes`]), one for all the moves until it is made.
    /// `within` is the toolkit's number of the window it came in: a panel's own window is not the
    /// document `window` it speaks for.
    pub(crate) fn moved(&mut self, within: u64, window: WindowId, input: Input) {
        self.lazy = true;
        self.input(window, input);
        self.lazy = false;
        if self.owed.is_some() && self.dragged != Some(within) {
            self.dragged = Some(within);
            self.ahead = 0;
        }
    }

    /// Since when a round is owed; none: nothing waits for one.
    pub(crate) fn owes(&self) -> Option<Instant> {
        self.owed
    }

    /// A refresh of the windows begins at `now`: it shows every move before it.
    pub(crate) fn refreshing(&mut self, now: Instant) {
        self.refreshed = Some(now);
        self.hover = false;
    }

    /// A move at `now` that owes no round, as a hover no tool took: whether the windows are refreshed
    /// now; else it waits until [`Shell::hover_due`].
    pub(crate) fn hovered(&mut self, now: Instant) -> bool {
        let since = |at: Instant| now.saturating_duration_since(at);
        self.hover = self.refreshed.is_some_and(|at| since(at) < HOVER);
        !self.hover
    }

    /// When the hover that waits is to be shown; none waits.
    pub(crate) fn hover_due(&self) -> Option<Instant> {
        self.refreshed.filter(|_| self.hover).map(|at| at + HOVER)
    }

    /// Whether the owed round is made now, one for all the moves before it. Between the redraw's time
    /// and the frame's end nothing may stand that could stand before: on integrated graphics a frame
    /// takes most of the display's period, and a round there makes it miss the next one.
    /// So the first rounds of a frame are made ahead of its
    /// redraw; the moves after them wait for the next frame. This is so on Wayland, where the redraw
    /// waits for the compositor; on macOS and Windows it comes in the very turn of the move, before
    /// [`Turn::Idle`], and makes the round itself. The redraw of a window the moves
    /// do not come in makes none.
    pub(crate) fn due(&mut self, turn: Turn) -> bool {
        if self.owed.is_none() {
            return false;
        }
        match turn {
            Turn::Event => true,
            Turn::Redraw(window) => self.dragged == Some(window) && self.ahead == 0,
            Turn::Idle => {
                let due = self.ahead < ROUNDS_AHEAD;
                self.ahead += u32::from(due);
                due
            }
        }
    }

    /// A window was redrawn: the next frame of the dragged one has its own rounds, and its moves the
    /// work of a frame.
    pub(crate) fn drawn(&mut self, window: u64) {
        if self.dragged == Some(window) {
            self.ahead = 0;
            self.session.fill_purse(Instant::now());
        }
    }

    fn owe(&mut self) {
        self.owed.get_or_insert_with(Instant::now);
    }

    /// The round after a command or a change of the box: a move that may wait owes it.
    fn poll_or_owe(&mut self) {
        if self.lazy {
            self.owe();
        } else {
            self.poll();
        }
    }

    /// Control-click on macOS is a right click for every tool, from the press to its release, Control
    /// let go between or not.
    fn control_click(&mut self, window: WindowId, event: &mut PointerEvent) {
        if self.platform != Platform::MacOs {
            return;
        }
        let lent = self.lent.entry(window).or_default();
        let primary = event.button == Some(Button::Primary);
        if event.kind == PointerKind::Down && lent.press.is_none() {
            lent.control_click = primary && event.mods.control;
        }
        if !lent.control_click {
            return;
        }
        if primary {
            event.button = Some(Button::Secondary);
            lent.control_click = event.kind != PointerKind::Up;
        }
        event.mods.control = false;
    }

    /// An input of the main view's widgets.
    pub(crate) fn input(&mut self, window: WindowId, mut input: Input) {
        if input.clicks() {
            self.session.forget_brought(window);
        }
        if let Input::Pointer(event) = &mut input {
            self.control_click(window, event);
        }
        match input {
            Input::Open => self.run(window, Invocation::bare(ifpdf_view_commands::OPEN.as_str())),
            Input::CanvasPressed => {}
            Input::CloseNotice => self.session.close_file_strip(window),
            Input::CloseProfile => self.session.close_profile_strip(window),
            Input::Copy(text) => self.copied = Some(text),
            Input::Area {
                width,
                height,
                scale,
            } => {
                self.session.set_area(window, width, height, scale);
                self.poll();
            }
            Input::FreeTop(top) => self.session.set_free_top(window, top),
            Input::Run(invocation) => self.run(window, invocation),
            Input::Refused(error) => self.refuse_text(window, error, self.refusals),
            Input::Half(invocation, error) => {
                let before = self.refusals;
                self.run(window, invocation);
                self.refuse_text(window, error, before);
            }
            Input::Again { run, fold, even } => {
                if self.session.bring_nearer(window, &run) {
                    self.begins(window);
                    self.aimed(window);
                    self.poll_or_owe();
                } else if let Some(run) = fold.map_or(Some(run), |fold| even.then_some(fold)) {
                    self.input(window, Input::Run(run));
                }
            }
            Input::Hover(invocation) => {
                // The refusal is the window's message already.
                let _ = self.perform(window, invocation, false);
            }
            Input::Messages(heading) => self.open_messages(window, heading),
            Input::LinkMenu(at) => {
                let entries = crate::menu::link_entries(self, window);
                let name = Text::Key(TextKey::message("menu-link-with"));
                self.open_menu(window, MenuAt::click(at), Some(name), entries);
            }
            Input::RowMenu { of, entries, row } => {
                self.open_menu(window, MenuAt::Window(of), None, entries);
                if let Some(menu) = self.menus.get_mut(&window) {
                    menu.row = Some(row);
                }
            }
            Input::ToolbarMenu { of, at } => {
                let entries = crate::toolbar_menu::entries(self, window, of.as_deref());
                let name = TextKey::command_title(ifpdf_view_commands::WINDOW_TOOLBAR);
                self.open_menu(window, MenuAt::Window(at), Some(Text::Key(name)), entries);
            }
            Input::Tab(act) => self.tab(window, act),
            Input::Compare(act) => self.compare(window, act),
            Input::Head(act) => self.head(window, act),
            Input::Menu(invocation) => self.menu(window, invocation),
            Input::Navigate(act) => {
                // From the view as it is: moves may come faster than the window is refreshed.
                let run = (self.session.view(window)).and_then(|view| act.invocation(view));
                if let Some(run) = run {
                    self.run(window, run);
                }
            }
            Input::Near(near) => {
                self.session.set_near(window, near);
                self.poll();
            }
            Input::RowsNear(near) => {
                self.session.set_rows_near(window, near);
                self.poll();
            }
            Input::Picture {
                panel,
                id,
                own_window,
                done,
            } => {
                let act = ifpdf_view_commands::PictureAct {
                    window,
                    panel: &panel,
                    picture: &id,
                    own_window,
                    act: done.act,
                    image: done.image.as_ref(),
                };
                if let Some(run) = self.session.picture_act(act) {
                    self.run(window, run);
                } else {
                    self.poll();
                }
            }
            Input::Picker(input) => self.picker(window, input),
            Input::MenuClosed { opening, run } => {
                let open = self.menus.get(&window);
                let of = open.filter(|menu| menu.shown.opening == opening);
                let of = of.map(|menu| menu.of);
                if of.is_some() {
                    self.menus.remove(&window);
                }
                if let Some(run) = run {
                    self.run(of.flatten().unwrap_or(window), run);
                }
            }
            // While the window waits for its level the page's gestures are dropped, without a
            // message; the pointer's leaving still reaches the tool.
            Input::Pointer(event)
                if self.session.waiting(window) && event.kind != PointerKind::Leave => {}
            Input::Pointer(event) => {
                let Some(mut event) = self.brought(window, event) else {
                    return;
                };
                event.page = match event.kind {
                    PointerKind::Leave => None,
                    _ => self
                        .session
                        .view(window)
                        .and_then(|view| view.user_point([event.surface.x, event.surface.y])),
                };
                match event.kind {
                    PointerKind::Down | PointerKind::Up => self.settle_catch(window, &event),
                    PointerKind::Leave => self.session.catch_dropped(window),
                    _ => {}
                }
                self.session.pointer(window, &event);
                self.pointer(window, event);
                self.aimed(window);
                self.owe_waiting(window);
            }
        }
    }

    /// Plain Space down (`true`, its repeats never come here) or any Space up (`false`), as it
    /// reached the root: the hold of the lent Hand. No hold starts while the
    /// color picker is open in the window.
    pub(crate) fn space(&mut self, window: WindowId, down: bool) {
        if down && self.picker_over(window) {
            return;
        }
        let lent = self.lent.entry(window).or_default();
        lent.space = down;
        if down && lent.hand.is_none() {
            lent.hand = self.registrar.make_tool(HAND);
        }
        self.owe_waiting(window);
    }

    /// Whether the window's tool has the pointer, so that a move may be given to it once more: no lent
    /// Hand, no press on a side or a sign of the page, no place brought by the arrows but one that goes
    /// with the pointer.
    fn tool_has(&self, window: WindowId) -> bool {
        let lent = self.lent.get(&window);
        let pressed = lent.and_then(|lent| lent.press);
        let brought = lent.and_then(|lent| lent.brought);
        !self.hand_lent(window)
            && !self.session.waiting(window)
            && pressed.is_none_or(|press| press.owner == Owner::Tool)
            && brought.is_none_or(|brought| brought.goes)
    }

    /// Owes a round where a move waits to be given once more to a tool that has the pointer: the lent
    /// Hand was let go, or a press on a side.
    fn owe_waiting(&mut self, window: WindowId) {
        if self.tool_has(window) && self.session.catch_waits(window).is_some() {
            self.owe();
        }
    }

    /// Gives the newest move of `window`, the very event, to its tool once more, its questions with the
    /// work `work`. The log counts no second move.
    fn once_more(&mut self, window: WindowId, event: PointerEvent, work: CatchWork) {
        let lazy = std::mem::replace(&mut self.lazy, true);
        self.again = Some(work);
        self.route_pointer(window, event);
        self.again = None;
        self.aimed(window);
        self.lazy = lazy;
    }

    /// Gives each window's newest move once more where it waits for `work`; whether any was.
    fn give_waiting(&mut self, work: CatchWork) -> bool {
        let mut given = false;
        for window in self.session.windows().to_vec() {
            let waits = self.session.catch_waits(window);
            if let Some((event, _)) = waits.filter(|(_, waits)| *waits == work)
                && self.tool_has(window)
            {
                self.once_more(window, event, work);
                given = true;
            }
        }
        given
    }

    /// A press or a release settles the open questions of the move at its place first, in place; a
    /// move at another place is dropped.
    fn settle_catch(&mut self, window: WindowId, event: &PointerEvent) {
        if let Some(newest) = self.session.catch_pressed(window, event)
            && self.tool_has(window)
        {
            self.once_more(window, newest, CatchWork::Press);
            self.session.catch_dropped(window);
        }
    }

    /// The system whose pointer looks the tests see, whatever system runs them.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn set_platform(&mut self, platform: Platform) {
        self.platform = platform;
    }

    #[cfg(test)]
    pub(crate) fn set_machine_memory(&mut self, bytes: u64) {
        self.session.set_machine_memory(Some(bytes));
    }

    /// Whether the pointer is the lent Hand's: it owns the press, or Space is held with no press.
    fn hand_lent(&self, window: WindowId) -> bool {
        (self.lent.get(&window)).is_some_and(|lent| match lent.press {
            Some(press) => press.owner == Owner::Hand,
            None => lent.space,
        })
    }

    /// The modifiers held in `window` changed, with no event of the pointer: whether the deeper
    /// zoom opened or closed by it or the tool was told of Shift, so that the window is drawn again
    /// at once.
    pub(crate) fn modifiers(&mut self, window: WindowId, mods: Mods) -> bool {
        // With Primary or Control Alt is a shortcut's, or AltGr, which Windows reports as both.
        let alt = mods.alt && !mods.primary && !mods.control;
        let lent = self.lent.entry(window).or_default();
        lent.alt = alt;
        lent.hold.modifiers(mods.alt);
        let aimed = self.aimed(window);
        self.shift_at_rest(window, mods) || aimed
    }

    /// A side button of the mouse let go in the document `window`: Previous View,
    /// `back`, or Next View; nothing during a press on the page or while the color picker is open.
    pub(crate) fn side_button(&mut self, window: WindowId, back: bool) {
        let pressed = (self.lent.get(&window)).is_some_and(|lent| lent.press.is_some());
        if pressed || self.picker_over(window) {
            return;
        }
        let id = if back { PLACE_PREVIOUS } else { PLACE_NEXT };
        self.run(window, Invocation::bare(id.as_str()));
    }

    /// Shift pressed or let go with the pointer at rest over the document reaches the tool as a move
    /// to the same point: the pointer's own place, not the one the arrows
    /// brought. Whether it did.
    fn shift_at_rest(&mut self, window: WindowId, mods: Mods) -> bool {
        if self.session.waiting(window) || self.hand_lent(window) {
            return false;
        }
        let told = (self.session.view(window)).and_then(|view| view.pointer_at());
        let Some((at, _)) = told.filter(|(_, told)| told.shift != mods.shift) else {
            return false;
        };
        let brought = self.lent.get(&window).and_then(|lent| lent.brought);
        let [x, y] = brought.map_or(at, |brought| brought.stood);
        let moved = PointerEvent {
            kind: PointerKind::Move,
            button: None,
            mods,
            surface: SurfacePoint { x, y },
            page: None,
        };
        self.input(window, Input::Pointer(moved));
        true
    }

    /// The window's holds of Alt and its presses of Shift+F10, for its menu on Windows; `app.rs` tells
    /// it the keys pressed.
    pub(crate) fn alt_hold(&mut self, window: WindowId) -> Rc<AltHold> {
        self.lent.entry(window).or_default().hold.clone()
    }

    /// Gives the session what the deeper zoom shows, by the tool's aim, its switch and the key;
    /// whether the box opened or closed.
    pub(crate) fn aimed(&mut self, window: WindowId) -> bool {
        self.measuring(window);
        let shown = self.session.deeper(window).is_some();
        let to = self.aim(window);
        if to.is_some()
            && let Some(lent) = self.lent.get(&window).filter(|lent| lent.alt)
            && !self.switched(window)
        {
            lent.hold.shows();
        }
        // Nothing polls after a move of the pointer: the box's new cells are asked for here.
        if self.session.set_deeper(window, to) {
            self.poll_or_owe();
        }
        shown != to.is_some()
    }

    /// Whether the window's tool has its switch of the deeper zoom on: Alt changes nothing then.
    fn switched(&self, window: WindowId) -> bool {
        (self.tools.get(&window)).is_some_and(|tool| self.session.deeper_on(tool.spec().id))
    }

    /// The point the deeper zoom shows now, a line's angle as seen if it is a line's, and the times.
    fn aim(&self, window: WindowId) -> Option<(PagePoint, Option<f64>, u8)> {
        let tool = self.tools.get(&window)?;
        let lent = self.lent.get(&window);
        let asked = lent.is_some_and(|lent| lent.alt) || self.switched(window);
        if !asked || self.hand_lent(window) || self.picker_over(window) {
            return None;
        }
        let view = self.session.view(window)?;
        let area = view.area();
        let within =
            |[x, y]: [f64; 2]| (0.0..=area.width).contains(&x) && (0.0..=area.height).contains(&y);
        let dragged = lent.is_some_and(|lent| lent.press.is_some());
        if !dragged && !within(view.pointer_at()?.0) {
            return None;
        }
        let Aim::At { point, line } = tool.aim(&ToolView::new(&self.session, window)) else {
            return None;
        };
        let place = view.area_point(view.shown_point(point.x, point.y)?)?;
        if !within(place) {
            return None;
        }
        Some((point, line, self.session.deeper_times(window)?))
    }

    /// The pointer's shape over the surface: the lent Hand's while it owns the press,
    /// or while Space is held with no press; else the arrow over the page's triangle or its
    /// wrench; else the own frame's sides' over them; else the window's
    /// tool's.
    pub(crate) fn shape(&self, window: WindowId) -> PointerShape {
        let cx = ToolView::new(&self.session, window);
        let hand = self.hand_lent(window);
        if hand {
            return self
                .lent
                .get(&window)
                .and_then(|lent| lent.hand.as_ref())
                .map_or(PointerShape::Hand, |hand| hand.shape(&cx));
        }
        let press = (self.lent.get(&window)).and_then(|lent| lent.press.map(|press| press.owner));
        if matches!(press, None | Some(Owner::Triangle))
            && let Some(shape) = self.session.omitted_shape(window)
        {
            return shape;
        }
        if matches!(press, None | Some(Owner::Sides))
            && let Some(shape) = self.session.side_shape(window)
        {
            return shape;
        }
        self.tools
            .get(&window)
            .map_or_else(PointerShape::default, |tool| tool.shape(&cx))
    }

    /// Opens Messages at the heading of the text key `heading`: a sign at the page was pressed.
    fn open_messages(&mut self, window: WindowId, heading: &'static str) {
        let (at, presses) = self.headings.entry(window).or_default();
        (*at, *presses) = (heading, *presses + 1);
        let open = json!({ "id": ifpdf_view_commands::MESSAGES, "open": true });
        self.run(
            window,
            Invocation {
                id: ifpdf_view_commands::WINDOW_DRAWER.as_str().to_string(),
                settings: open,
            },
        );
    }

    /// The system's memory pressure. A level other than the
    /// last one makes a round: what waited for the memory begins at once, for no time to come tells
    /// of it (its rest is past), and the modules hear of a rise at a round.
    pub(crate) fn on_pressure(&mut self, level: ifpdf_view_commands::Pressure) {
        self.session.on_pressure(level);
        if std::mem::replace(&mut self.pressure, level) != level {
            self.poll();
        }
    }

    /// The document window in front, by the system's focus: its document's kept store goes last.
    ///
    pub(crate) fn set_front(&mut self, window: WindowId) {
        self.session.set_front(window);
    }

    /// The window lost the system's focus (`app.rs`, `WindowEvent::Focused(false)`): the hold
    /// ends, Alt's too, and a press in progress ends by a `Leave` to its owner at its last point.
    /// Whether the deeper zoom closed by it.
    pub(crate) fn focus_lost(&mut self, window: WindowId) -> bool {
        self.focus_off(window, None);
        let Some(lent) = self.lent.get_mut(&window) else {
            return false;
        };
        let hand = std::mem::take(&mut lent.space);
        lent.alt = false;
        if let Some(press) = lent.press {
            let leave = PointerEvent {
                kind: PointerKind::Leave,
                button: None,
                page: None,
                ..press.last
            };
            self.session.catch_dropped(window);
            self.pointer(window, leave);
        }
        if hand {
            self.owe_waiting(window);
        }
        self.aimed(window)
    }

    /// The window of `was` has another active one: what is told of its focus and its hands is of that
    /// one from now on, and a version that waited for the hands may come, for `was` can stay in sight
    /// in a pane.
    pub(crate) fn turned_from(&mut self, was: WindowId) {
        self.focus_lost(was);
        if self.session.set_hands(was, Hands::Off) {
            self.owe();
        }
    }

    /// The event loop woke from waiting.
    pub(crate) fn woke(&mut self, at: Instant) {
        self.woke = Some(at);
    }

    /// The wake-up the Timing Log drawer asked while its content was stale, joined
    /// with the session's: when work waiting for a view's rest may start; now, while a
    /// request waits that a poll outside the Window's round left.
    pub(crate) fn take_wake(&mut self) -> Option<Instant> {
        let drawer = self.session.timing_mut().take_wake();
        let asked = (!self.requests.is_empty()).then(Instant::now);
        let wakes = [drawer, self.session.wake_at(), asked];
        wakes.into_iter().flatten().min()
    }

    /// Sets the map for the lens off or on: for a test whose pictures the map never changes and
    /// that waits for the session to be idle.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn set_map(&mut self, on: bool) {
        self.session.set_map(on);
    }

    /// Sets how long no move makes a view's rest; the application's one place.
    pub(crate) fn set_rest(&mut self, rest: std::time::Duration) {
        self.session.set_rest(rest);
    }

    /// A frame of `window` drawn, for the session's log.
    pub(crate) fn frame_drawn(
        &mut self,
        window: WindowId,
        times: (Instant, Instant),
        parts: ifpdf_view_commands::timing::Parts,
        paint: Option<ifpdf_view_commands::timing::Paint>,
        atlas: ifpdf_view_commands::timing::Atlas,
    ) {
        self.session.frame_drawn(window, times, parts, paint, atlas);
    }

    /// The bytes of the pieces `window` holds of its pictures.
    pub(crate) fn set_window_bytes(&mut self, window: WindowId, bytes: u64) {
        self.session.set_window_bytes(window, bytes);
    }

    /// The windows show what their tabs have ([`Session::refreshed`]); whether the next round is due.
    pub(crate) fn refreshed(&mut self) -> bool {
        self.session.refreshed()
    }

    /// A refresh of what `window` shows, for the session's log.
    pub(crate) fn refresh_line(
        &mut self,
        window: WindowId,
        times: (Duration, Duration, Duration),
        cut: (usize, u64),
    ) {
        self.session.refresh_line(window, times, cut);
    }

    /// A pointer event, timed for the log: a press, a release, a wheel step and a
    /// move or leave while a button is held are written with the action they made; a move
    /// with no button held is only counted.
    fn pointer(&mut self, window: WindowId, event: PointerEvent) {
        let began = Instant::now();
        let held = self
            .lent
            .get(&window)
            .is_some_and(|lent| lent.press.is_some());
        let actions = self.session.timing().actions();
        self.route_pointer(window, event);
        let (kind, logged) = match event.kind {
            PointerKind::Down => ("down", true),
            PointerKind::Up => ("up", true),
            PointerKind::Wheel { .. } => ("wheel", true),
            // No nudge comes this way: the keys ask the tool themselves.
            PointerKind::Move | PointerKind::Nudge { .. } => ("move", held),
            // A leave ends a held press as a release does.
            PointerKind::Leave => ("up", held),
        };
        if !logged && event.kind == PointerKind::Leave {
            return;
        }
        let woke = self.woke.map(|woke| began.saturating_duration_since(woke));
        self.session
            .pointer_line(window, (kind, logged), woke, began.elapsed(), actions);
    }

    ///
    ///
    ///
    /// The session is told whose work the questions of a move take, and that it is over: one that
    /// reaches no tool too, for it is newer than the one whose questions are open.
    fn route_pointer(&mut self, window: WindowId, event: PointerEvent) {
        if event.kind != PointerKind::Move {
            return self.route(window, event);
        }
        let fresh = if self.lazy {
            CatchWork::Later
        } else {
            CatchWork::Frame
        };
        let work = self.again.unwrap_or(fresh);
        (self.session).catch_tells(window, work, &event, Instant::now());
        self.route(window, event);
        // Where it reached no tool, nobody asked by it.
        self.session.catch_told();
    }

    fn route(&mut self, window: WindowId, event: PointerEvent) {
        let lent = self.lent.entry(window).or_default();
        let by_space = if lent.space { Owner::Hand } else { Owner::Tool };
        if let Some(press) = &mut lent.press {
            press.last = event;
        }
        let start = |button, owner| {
            Some(Press {
                button,
                owner,
                last: event,
            })
        };
        let at = [event.surface.x, event.surface.y];
        let owner = match (event.kind, lent.press) {
            (PointerKind::Down, None) => match event.button {
                // The page's triangle and its wrench before the tool, as the sides are.
                //
                Some(Button::Primary)
                    if by_space == Owner::Tool
                        && self.session.omitted_press(window, at).is_some() =>
                {
                    lent.press = start(Button::Primary, Owner::Triangle);
                    return;
                }
                // The sides before the tool, as Space's Hand is.
                Some(Button::Primary)
                    if by_space == Owner::Tool
                        && (self.session)
                            .side_press(window, [event.surface.x, event.surface.y]) =>
                {
                    lent.press = start(Button::Primary, Owner::Sides);
                    return;
                }
                Some(Button::Primary) => {
                    lent.press = start(Button::Primary, by_space);
                    Some(by_space)
                }
                Some(Button::Middle) => {
                    lent.press = start(Button::Middle, Owner::Hand);
                    Some(Owner::Hand)
                }
                // The tool's, Space or not: a press it owns starts unless it ignores it.
                Some(Button::Secondary) => {
                    let Some(tool) = self.tools.get_mut(&window) else {
                        return;
                    };
                    let reply = tool.pointer(&mut ToolContext::new(&self.session, window), &event);
                    if reply != Reply::Ignored {
                        lent.press = start(Button::Secondary, Owner::Tool);
                    }
                    self.pointer_reply(window, reply, at);
                    return;
                }
                None => None,
            },
            // Another button during a press: the tool's press takes the primary and the
            // secondary one; the Hand's takes none.
            (PointerKind::Down | PointerKind::Up, Some(press))
                if event.kind == PointerKind::Down || event.button != Some(press.button) =>
            {
                let theirs = press.owner == Owner::Tool
                    && matches!(event.button, Some(Button::Primary | Button::Secondary));
                theirs.then_some(Owner::Tool)
            }
            (PointerKind::Up | PointerKind::Leave, Some(press)) => {
                lent.press = None;
                Some(press.owner)
            }
            (PointerKind::Up, None) => None,
            (_, Some(press)) => Some(press.owner),
            (_, None) => Some(by_space),
        };
        // The release inside the box of the triangle or of the wrench opens Messages at its
        // heading; outside, nothing.
        if owner == Some(Owner::Triangle) {
            if event.kind == PointerKind::Up
                && let Some(heading) = self.session.omitted_press(window, at)
            {
                self.open_messages(window, heading);
            }
            return;
        }
        if owner == Some(Owner::Sides) {
            match event.kind {
                PointerKind::Move => {
                    (self.session).side_move(window, [event.surface.x, event.surface.y]);
                    if self.lazy {
                        self.owe();
                    }
                }
                PointerKind::Up | PointerKind::Leave => {
                    if let Some(run) = self.session.side_release(window) {
                        self.run(window, run);
                    }
                }
                _ => {}
            }
            return;
        }
        #[cfg(test)]
        {
            self.reached += usize::from(owner == Some(Owner::Tool));
        }
        let reply = match owner {
            Some(Owner::Tool) => self.tools.get_mut(&window),
            Some(Owner::Hand) => {
                if lent.hand.is_none() {
                    lent.hand = self.registrar.make_tool(HAND);
                }
                lent.hand.as_mut()
            }
            Some(Owner::Sides | Owner::Triangle) | None => None,
        }
        .map(|tool| tool.pointer(&mut ToolContext::new(&self.session, window), &event));
        // The tool has had its move, before the command it asks for, whose questions are its own: a
        // question left open owes a round.
        if self.session.catch_told() {
            self.owed.get_or_insert_with(Instant::now);
        }
        if let Some(reply) = reply {
            // A primary press the tool takes during its secondary one owns the press from here:
            // else the secondary's release would end it and its own would be dropped. One the tool
            // ignores leaves the press to the secondary button.
            if let Some(press) = &mut lent.press
                && press.owner == Owner::Tool
                && event.kind == PointerKind::Down
                && event.button == Some(Button::Primary)
                && reply != Reply::Ignored
            {
                press.button = Button::Primary;
            }
            // Taken, a command run or not: what the tool draws of it is to be shown.
            if self.lazy && reply != Reply::Ignored {
                self.owe();
            }
            self.pointer_reply(window, reply, at);
        }
    }

    /// A tool's answer to a pointer event: its menu opens at the event's point;
    /// any other answer as [`Shell::reply`] takes it.
    fn pointer_reply(&mut self, window: WindowId, reply: Reply, at: [f64; 2]) {
        let Reply::Menu(entries) = reply else {
            self.reply(window, reply);
            return;
        };
        let name = self.tool_named(window);
        self.open_menu(window, MenuAt::click(at), name, entries);
    }

    /// The title of the window's tool.
    fn tool_named(&self, window: WindowId) -> Option<Text> {
        let tool = self.session.tool(window);
        tool.map(|tool| Text::Key(TextKey::tool_title(tool)))
    }

    /// The menu key with the page in focus: opens the menu of the thing the tool in hand
    /// holds, at the part of it in sight; one wholly out of sight counts by the nearest point of the
    /// surface's edge. Asked here alone; nothing while the window waits for its tiles, during a press on
    /// the page or with the picker open.
    pub(crate) fn tool_menu(&mut self, window: WindowId) {
        let pressed = (self.lent.get(&window)).is_some_and(|lent| lent.press.is_some());
        if self.session.waiting(window) || pressed || self.picker_over(window) {
            return;
        }
        let Some(view) = self.session.view(window) else {
            return;
        };
        let area = view.area();
        let tool = self.tools.get(&window);
        let Some(menu) = tool.and_then(|tool| tool.menu(&ToolView::new(&self.session, window)))
        else {
            return;
        };
        let [x0, y0, x1, y1] = menu.of;
        let within = |x: f64, y: f64| [x.clamp(0.0, area.width), y.clamp(0.0, area.height)];
        let ([left, top], [right, bottom]) = (within(x0, y0), within(x1, y1));
        let at = if x1 < 0.0 || x0 > area.width || y1 < 0.0 || y0 > area.height {
            MenuAt::click([left, top])
        } else {
            MenuAt::Surface([left, top, right, bottom])
        };
        let name = self.tool_named(window);
        self.open_menu(window, at, name, menu.entries);
    }

    /// Opens the window's tool menu at `at`, in place of one open: it closes once the tool, the
    /// page or the document is another.
    fn open_menu(
        &mut self,
        window: WindowId,
        at: MenuAt,
        name: Option<Text>,
        entries: Vec<MenuEntry>,
    ) {
        self.menu_openings += 1;
        let view = self.session.view(window);
        let open = OpenMenu {
            shown: MenuShown {
                at,
                name,
                entries,
                opening: self.menu_openings,
            },
            row: None,
            gone: Cell::new(false),
            of: None,
            tool: self.session.tool(window).map(str::to_string),
            page: view.map(|view| view.page()),
        };
        self.menus.insert(window, open);
        self.remember_over(window);
    }

    /// What was done with the row of the documents in `window`.
    fn tab(&mut self, window: WindowId, act: TabAct) {
        let bare = |id: CommandId| Invocation::bare(id.as_str());
        match act {
            TabAct::Show(tab) => self.run(window, crate::menu::front(WindowId(tab.0))),
            TabAct::Place(tab, at) => {
                let to = serde_json::json!({ "tab": tab.0, "to": tab.0, "at": at });
                let id = ifpdf_view_commands::TAB_MOVE.as_str();
                self.run(window, crate::menu::run(id, to));
            }
            // The driver's, which knows the windows of the system.
            TabAct::Away(..) => {}
            TabAct::Close(tab) => {
                self.run(WindowId(tab.0), bare(ifpdf_view_commands::CLOSE_WINDOW))
            }
            TabAct::CloseOthers(tab) => {
                self.run(WindowId(tab.0), bare(ifpdf_view_commands::TAB_CLOSE_OTHERS));
            }
            TabAct::New => self.run(window, bare(ifpdf_view_commands::TAB_NEW)),
            TabAct::Menu(tab, at) => {
                let tab = WindowId(tab.0);
                let name = self.document_name(tab).map(str::to_string);
                let name = name.unwrap_or_else(|| self.nameless(tab));
                let (at, entries) = (at_box(at), crate::menu::tab_entries());
                self.open_menu(window, at, Some(Text::Plain(name)), entries);
                if let Some(menu) = self.menus.get_mut(&window) {
                    menu.of = Some(tab);
                }
            }
            TabAct::All(at) => {
                let entries = crate::menu::all_tabs(self, window);
                let name = Text::Key(TextKey::message("tabs-all"));
                self.open_menu(window, at_box(at), Some(name), entries);
            }
        }
    }

    /// The row of the documents in `window`: none of one.
    fn tabs_shown(&self, window: WindowId) -> TabsShown {
        let tabs = self.session.tabs(window);
        if tabs.len() < 2 {
            return TabsShown::default();
        }
        let names = crate::menu::names_by(self, str::to_string);
        let text = |id, args: &[(&'static str, String)]| {
            let key = TextKey::message(id);
            let texts = self.registrar.text_tables();
            let text = texts.get(&self.session.language(), &key, args);
            text.unwrap_or(key.id)
        };
        let pair = self.session.blinking(window);
        let panes = self.session.panes(window);
        let tab = |tab: &WindowId| {
            let own = names.iter().find(|(id, _)| id == tab);
            let name = own.map(|(_, name)| name.clone()).unwrap_or_default();
            let whole = self.document_name(*tab).unwrap_or(&name);
            let document = self.session.view(*tab).and_then(|view| view.document());
            let path = document.and_then(|id| self.session.source_path(id));
            let folder = path.and_then(|path| path.parent());
            TabShown {
                document: TabId(tab.0),
                tip: match folder.filter(|_| !self.session.is_differences(*tab)) {
                    Some(folder) => format!("{whole}\n{}", folder.display()),
                    None => self.title_name(*tab).unwrap_or_else(|| whole.to_string()),
                },
                close: text("tabs-close", &[("name", name.clone())]),
                name,
                shown: *tab == window,
                paned: panes.contains(tab),
                selected: panes.contains(tab) || pair.is_some_and(|pair| pair.contains(tab)),
            }
        };
        let new = self.said(&TextKey::command_title(ifpdf_view_commands::TAB_NEW));
        let keys = self.session.shortcuts();
        let chord = keys.of_command(ifpdf_view_commands::TAB_NEW.as_str());
        let new_tip = chord.map_or_else(
            || new.clone(),
            |chord| {
                let chord = keys.chord_text(chord, self.platform);
                text("frame-tooltip", &[("title", new.clone()), ("chord", chord)])
            },
        );
        TabsShown {
            tabs: tabs.iter().map(tab).collect(),
            name: text("tabs-name", &[]),
            all: text("tabs-all", &[]),
            new,
            new_tip,
        }
    }

    /// The heads of the panes of `window`, from the left; none of one pane.
    pub(crate) fn heads(&self, window: WindowId) -> Vec<HeadShown> {
        let panes = self.session.panes(window);
        if panes.len() < 2 {
            return Vec::new();
        }
        let tabs = self.tabs_shown(window).tabs;
        let text = |id| {
            let key = TextKey::message(id);
            let texts = self.registrar.text_tables();
            let text = texts.get(&self.session.language(), &key, &[]);
            text.unwrap_or(key.id)
        };
        let head = |pane: &WindowId| {
            let tab = tabs.iter().find(|tab| tab.document == TabId(pane.0))?;
            Some(HeadShown {
                name: tab.name.clone(),
                tip: Some(tab.tip.clone()),
                active: tab.shown,
                alone: text("pane-alone"),
                close: text("pane-close"),
            })
        };
        panes.iter().filter_map(head).collect()
    }

    /// What was done with the head of the pane of `window`.
    fn head(&mut self, window: WindowId, act: HeadAct) {
        match act {
            HeadAct::Active => {
                self.session.turn(window);
            }
            HeadAct::Alone => {
                let settings = serde_json::json!({ "count": 1, "tab": window.0 });
                self.run(window, crate::menu::run(PANES.as_str(), settings));
            }
            HeadAct::Close => {
                let settings = serde_json::json!({ "tab": window.0 });
                self.run(window, crate::menu::run(PANE_CLOSE.as_str(), settings));
            }
        }
    }

    /// The pane of `window` was pressed while that of `was` was the active one: it is from now on
    /// (P.7). A plain Space or Alt held at the press goes along, for the lent Hand is used just now.
    pub(crate) fn press_in(&mut self, was: WindowId, window: WindowId) {
        let held = self.lent.get_mut(&was).map_or((false, false), |lent| {
            (
                std::mem::take(&mut lent.space),
                std::mem::take(&mut lent.alt),
            )
        });
        let lent = self.lent.entry(window).or_default();
        (lent.space, lent.alt) = held;
        if lent.space && lent.hand.is_none() {
            lent.hand = self.registrar.make_tool(HAND);
        }
        self.session.turn(window);
    }

    /// Whether the comparison bar of `window` stands: a tab in one of its panes is
    /// linked with another of the window, and the setting is on.
    pub(crate) fn compares(&self, window: WindowId) -> bool {
        let (session, tabs) = (&self.session, self.session.tabs(window));
        let mut panes = session.panes(window).iter();
        let linked = |pane: &WindowId| {
            let with = session.linked_with(*pane);
            session.can_link(*pane)
                && with
                    .iter()
                    .any(|tab| tabs.contains(tab) && session.can_link(*tab))
        };
        session.comparison_bar() && panes.any(linked)
    }

    /// The comparison bar of `window` ([`Shell::compares`]). `tooltip` writes a command's title and
    /// key.
    fn compare_shown(
        &self,
        window: WindowId,
        tooltip: &dyn Fn(&str, Option<Chord>) -> String,
    ) -> Option<CompareShown> {
        if !self.compares(window) {
            return None;
        }
        let language = self.session.language();
        let text = |key: TextKey, args: &[(&'static str, String)]| {
            let texts = self.registrar.text_tables();
            texts.get(&language, &key, args).unwrap_or(key.id)
        };
        let other = self.session.other_of(window).is_some();
        let button = |id: CommandId, on: bool| {
            let title = text(TextKey::command_title(id), &[]);
            ButtonShown {
                title: tooltip(&title, self.session.shortcuts().of_command(id.as_str())),
                note: text(TextKey::command_description(id), &[]),
                on,
                able: other,
            }
        };
        let (count, most) = (
            self.session.panes(window).len(),
            self.session.tabs(window).len(),
        );
        let mut at = 0;
        let panes = crate::menu::PANES_TEXTS.map(|id| {
            at += 1;
            ButtonShown {
                title: text(TextKey::message(id), &[]),
                note: text(TextKey::command_description(PANES), &[]),
                on: at == count,
                able: at <= most,
            }
        });
        let every = self.session.blink_every();
        let seconds = [("seconds", (f64::from(every) / 1000.0).to_string())];
        Some(CompareShown {
            name: text(TextKey::command_title(WINDOW_COMPARISON_BAR), &[]),
            buttons: [
                button(TAB_SWAP, false),
                button(TAB_BLINK, self.session.blinking(window).is_some()),
                button(TAB_DIFFERENCES, self.session.differences_seen(window)),
                // Not on the tab Differences: points are set in the files.
                ButtonShown {
                    able: self.session.command_available(window, LINK_POINTS.as_str()),
                    ..button(
                        LINK_POINTS,
                        self.session.tool(window) == Some(LINK_POINTS.as_str()),
                    )
                },
            ],
            every,
            seconds: text(TextKey::message("compare-seconds"), &seconds),
            speed: text(TextKey::message("menu-blink-speed"), &[]),
            speed_tip: text(TextKey::message("compare-speed-tip"), &seconds),
            panes: PanesShown {
                name: text(TextKey::command_title(PANES), &[]),
                buttons: panes,
            },
        })
    }

    /// What was done with the comparison bar in `window`.
    fn compare(&mut self, window: WindowId, act: CompareAct) {
        let bare = |id: CommandId| Invocation::bare(id.as_str());
        match act {
            CompareAct::Swap => self.run(window, bare(TAB_SWAP)),
            CompareAct::Blink => self.run(window, bare(TAB_BLINK)),
            CompareAct::Differences => self.run(window, bare(TAB_DIFFERENCES)),
            CompareAct::Points => self.run(window, bare(LINK_POINTS)),
            CompareAct::Panes(count) => {
                let settings = serde_json::json!({ "count": count });
                self.run(window, crate::menu::run(PANES.as_str(), settings));
            }
            CompareAct::Every(every) => {
                let settings = serde_json::json!({ "every": every });
                self.run(window, crate::menu::run(TAB_BLINK.as_str(), settings));
            }
        }
    }

    /// The color picker's input: an opening starts the window's trial; OK runs its
    /// commands in order, then ends the trial; Cancel
    /// only ends it. One picker for a document window and the own windows of its panels.
    fn picker(&mut self, window: WindowId, input: PickerInput) {
        // The substrate's picker: no trial; OK runs its commands.
        if let PickerInput::OpenSubstrate { top } = &input {
            if !self.pickers.contains_key(&window) {
                self.picker_openings += 1;
                let opening = self.picker_openings;
                if let Some(picker) =
                    PickerState::open_substrate(&self.session, window, *top, opening)
                {
                    self.pickers.insert(window, picker);
                    self.remember_over(window);
                }
            }
            self.poll();
            return;
        }
        // A mark's: no trial either.
        if let PickerInput::OpenMark {
            command,
            top,
            corner,
            panel,
        } = &input
        {
            if !self.pickers.contains_key(&window) {
                self.picker_openings += 1;
                let opening = self.picker_openings;
                let at = (*top, *corner, *panel);
                if let Some(picker) =
                    PickerState::open_mark(&self.session, window, command, at, opening)
                {
                    self.pickers.insert(window, picker);
                    self.remember_over(window);
                }
            }
            self.poll();
            return;
        }
        if let PickerInput::Open { ink, top } = &input {
            if !self.pickers.contains_key(&window) {
                self.picker_openings += 1;
                let opening = self.picker_openings;
                if let Some(picker) = PickerState::open(&self.session, window, ink, *top, opening) {
                    self.session.trial_start(window, ink);
                    self.session.trial_value(window, picker.trying());
                    self.pickers.insert(window, picker);
                }
            }
            self.poll();
            return;
        }
        let Some(picker) = self.pickers.get_mut(&window) else {
            return;
        };
        let step = picker.input(&mut self.session, window, input);
        let tried = *picker.form() == Form::Ink;
        match step {
            Step::Stay => {}
            // The settings from the method list: the picker stays open.
            Step::Run(run) => self.run(window, run),
            Step::Close(runs) => {
                self.pickers.remove(&window);
                for run in runs {
                    self.run(window, run);
                }
                if tried {
                    self.session.trial_end(window);
                }
            }
        }
        self.poll();
    }

    fn reply(&mut self, window: WindowId, reply: Reply) -> bool {
        match reply {
            Reply::Run(invocation) => {
                self.run(window, invocation);
                true
            }
            Reply::Handled => true,
            _ => false,
        }
    }

    /// The document window with the system's focus; none while a panel's own window has it.
    pub(crate) fn in_focus(&self) -> Option<WindowId> {
        (self.in_focus).and_then(|(window, panel)| panel.is_none().then_some(window))
    }

    /// A document window gained the focus: a look after a curve's file is due, started here, for
    /// nothing else polls at a focus.
    pub(crate) fn focus_gained(&mut self) -> bool {
        self.session.focus_gained();
        self.poll()
    }

    /// `window`, or the own window of its `panel`, gained the system's focus: told before the hands of
    /// the same event are.
    pub(crate) fn focus_on(&mut self, window: WindowId, panel: Option<&'static str>) {
        self.in_focus = Some((window, panel));
    }

    /// It lost it. It clears itself alone: the system chooses whether the next one gains it first.
    pub(crate) fn focus_off(&mut self, window: WindowId, panel: Option<&'static str>) {
        self.in_focus.take_if(|front| *front == (window, panel));
    }

    /// `window` gained the system's focus: the modules' attendants are told, then
    /// [`Shell::focus_gained`]. True also while the session waits for a time: the loop learns it
    /// in a round alone ([`Shell::take_wake`]); and while the question about the file of `window` is
    /// open, whose window a round alone opens.
    pub(crate) fn focused(&mut self, window: WindowId) -> bool {
        self.session.look_at_once(window);
        self.session.attendants_focus(window);
        self.focus_gained() || self.round_due(window)
    }

    /// Whether something waits that a round alone brings about, `window` having the focus.
    fn round_due(&self, window: WindowId) -> bool {
        self.session.wake_at().is_some() || self.session.asks_file(window)
    }

    /// `now` is shown over `was` in the window with the system's focus: as [`Shell::focused`], but
    /// at a beat of two files that blink the attendants alone are told. The focus has not
    /// moved, so no file is looked at for it.
    pub(crate) fn turned_in_focus(&mut self, was: WindowId, now: WindowId) -> bool {
        if self.session.blinking(now) != Some([now, was]) {
            return self.focused(now);
        }
        self.session.attendants_focus(now);
        self.round_due(now)
    }

    /// Applies finished jobs and starts the pictures the views need; whether anything shown
    /// changed (a job a command started that has ended counts, whatever it ended with), a command
    /// asked for ran or something is asked of the Window.
    pub(crate) fn poll(&mut self) -> bool {
        self.round().0
    }

    /// [`Shell::poll`], and whether a command asked for ran in it.
    fn round(&mut self) -> (bool, bool) {
        // The newest move asks now, on the work of the frame; this round is its own.
        self.give_waiting(CatchWork::Frame);
        self.owed = None;
        #[cfg(test)]
        {
            self.rounds += 1;
        }
        // Seen before the session's poll: a quick opening ends there.
        self.close_stale();
        let asked = self.requests.len();
        let mut changed = self.session.poll(&self.jobs);
        let mut ran = self.after_poll();
        self.forget_closed();
        changed |= ran || self.requests.len() > asked;
        // The picker closes as Cancel once its window's trial is gone (an opening ended it); the
        // substrate's, which has no trial, once an opening starts; a mark's once its row
        // is gone or asks another number, or the own window it stands in is.
        let session = &self.session;
        self.pickers.retain(|window, picker| {
            let view = session.view(*window);
            match picker.form() {
                Form::Ink => session
                    .trial(*window)
                    .is_some_and(|(ink, _)| ink == picker.ink()),
                Form::Substrate(_) => {
                    !Shell::stands(session, *window)
                        && view.is_some_and(|view| view.document().is_some())
                }
                Form::Mark(pick) => {
                    let own = picker.shown().own.as_ref();
                    let open = |own: &OwnSwatch| session.panel_window(*window, own.panel);
                    view.is_some() && own.is_none_or(open) && pick.holds(session)
                }
            }
        });
        // What was not picked in an ink's picker is read anew.
        let mut tried = false;
        for (window, picker) in &mut self.pickers {
            changed |= picker.refresh(&self.session, *window);
            tried |= self.session.trial_value(*window, picker.trying());
        }
        // Another kind or number tried, or none where the extension of its field has stopped: the picture
        // is the next poll's, and no job is left to bring one.
        if tried {
            let asked = self.requests.len();
            changed |= self.session.poll(&self.jobs);
            ran |= self.after_poll();
            changed |= ran || self.requests.len() > asked;
        }
        // A job of its questions ended: the newest move has its answers, and owes its own round.
        changed |= self.give_waiting(CatchWork::Kept);
        let running = self.started.len();
        self.started.retain(|job| match job.try_result() {
            Some(Err(error)) => {
                tracing::warn!(error = %error.to_error(), "job failed");
                false
            }
            Some(Ok(_)) => false,
            None => true,
        });
        let ended = self.started.len() < running;
        changed |= self.end_together();
        changed |= self.beat(Instant::now());
        self.log();
        if self.ui_reclaim.swap(false, Ordering::AcqRel)
            && let Some(collect) = &self.collect
        {
            collect();
        }
        (changed || ended, ran)
    }

    /// Waits until no job of the session runs and no move waits to be given once more: the tests' way;
    /// the Window never calls it.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn settle(&mut self) {
        loop {
            self.give_waiting(CatchWork::Frame);
            self.owed = None;
            self.session.settle(&self.jobs);
            let given = self.give_waiting(CatchWork::Kept);
            if !self.after_poll() && !given {
                break;
            }
        }
        self.end_together();
        self.log();
    }

    /// Polls until no job of the session runs, or `stop` says so: a help scene's own session
    /// waits so (`scene.rs`); the application's never does. A command asked for in the last round
    /// is waited for too. Whether no job runs.
    pub(crate) fn settle_unless(&mut self, stop: &dyn Fn() -> bool) -> bool {
        loop {
            let (_, ran) = self.round();
            if !ran && self.owed.is_none() && !self.session.busy() {
                return true;
            }
            if stop() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Sets the arrangement new windows start with: a help scene's own session (`scene.rs`).
    pub(crate) fn set_start_arrangement(&mut self, arrangement: Arrangement) {
        self.session.set_start_arrangement(arrangement);
    }

    /// Stops every job: the session's windows close, the front one last, the pool stops its jobs
    /// when dropped.
    pub(crate) fn quit(&mut self) {
        self.close_windows(&self.session.windows_by_front());
    }

    /// The documents that go where `window` alone would: those of its whole row while the window of the
    /// system that shows it is what closes ([`Shell::set_whole`]).
    pub(crate) fn going(&self, window: WindowId) -> Vec<WindowId> {
        match self.whole {
            Some(Whole::Window { by }) if by == window => self.session.tabs(window).to_vec(),
            Some(Whole::Others { stays, by }) if by == window => self.others(stays),
            _ => vec![window],
        }
    }

    /// The documents that share the window of `stays`.
    pub(crate) fn others(&self, stays: WindowId) -> Vec<WindowId> {
        let tabs = self.session.tabs(stays).iter().copied();
        tabs.filter(|tab| *tab != stays).collect()
    }

    /// The documents that close together; the one question about unsaved work is then about all of
    /// them.
    pub(crate) fn set_whole(&mut self, whole: Option<Whole>) {
        self.whole = whole;
    }

    /// What [`Shell::set_whole`] was told last.
    pub(crate) fn whole(&self) -> Option<Whole> {
        self.whole
    }

    /// The document by whose number that of `window` is being left.
    pub(crate) fn goes_by(&self, window: WindowId) -> WindowId {
        let by = self.whole.map(|whole| match whole {
            Whole::Window { by } | Whole::Others { by, .. } => by,
        });
        let whole = by.filter(|by| self.going(*by).contains(&window));
        whole.unwrap_or(window)
    }

    /// What is open over the document of `window` closes as by Cancel, for its window shows another:
    /// the color picker, with its trial, and a menu.
    pub(crate) fn close_over(&mut self, window: WindowId) {
        self.menus.remove(&window);
        if self.picker_over(window)
            && let Some(picker) = self.pickers.remove(&window)
            && *picker.form() == Form::Ink
        {
            self.session.trial_end(window);
        }
    }

    /// Whether the close of `window` is looked at first: its document has unsaved work, or a save of it
    /// runs.
    pub(crate) fn is_worked_on(&self, window: WindowId) -> bool {
        let of = Some(window);
        let session = &self.session;
        !session.unsaved(of).is_empty() || session.saves_unsaved(of) || session.append_writes(of)
    }

    /// Whether a Quit waits among the requests.
    pub(crate) fn quit_asked(&self) -> bool {
        self.requests.contains(&WindowRequest::Quit)
    }

    pub(crate) fn take_requests(&mut self) -> Vec<WindowRequest> {
        std::mem::take(&mut self.requests)
    }

    /// One line per finished opening (source, file, milliseconds, outcome), one per new picture
    /// (page, ppi, region, k, milliseconds) and, once per opening, "page on screen" when every
    /// visible tile is drawn.
    /// The wait of "Prepare on Open" is in neither time.
    fn log(&mut self) {
        for window in self.session.windows().to_vec() {
            let Some(view) = self.session.view(window) else {
                continue;
            };
            if !view.being_opened()
                && let Some((from, name, at)) = self.openings.remove(&window)
            {
                let ms = at.elapsed().as_millis();
                match view.message() {
                    Some(error) => {
                        tracing::info!(source = from.name(), file = %name, ms, outcome = error.code, "opening")
                    }
                    None => {
                        tracing::info!(source = from.name(), file = %name, ms, pages = view.pages(), "opening")
                    }
                }
            }
            if !view.being_opened() && view.message().is_some() && view.document().is_none() {
                self.to_screen.remove(&window);
            }
            // Refused or stopped, the opening leaves the document of before: no page of its file.
            if !view.being_opened()
                && let Some(document) = view.document()
            {
                self.to_screen
                    .retain(|of, opening| *of != window || opening.over != Some(document));
            }
            if !view.being_opened()
                && self.session.on_screen(window)
                && let Some(picture) = view.shown()
                && let Some(opening) = self.to_screen.remove(&window)
            {
                let disk = self.tiles.as_ref().map_or(0, TileStore::reads) - opening.reads;
                tracing::info!(
                    file = %opening.file,
                    page = picture.page,
                    ppi = picture.ppi,
                    k = view.shown_k(),
                    ms = opening.at.elapsed().as_millis(),
                    disk,
                    "page on screen"
                );
            }
            if let Some(picture) = view.shown() {
                let key = Arc::as_ptr(picture) as usize;
                if self.logged.insert(window, key) != Some(key) {
                    let region = &picture.region;
                    tracing::info!(
                        page = picture.page,
                        ppi = picture.ppi,
                        region = %format!("{},{} {}x{}", region.x, region.y, region.width, region.height),
                        k = view.shown_k(),
                        ms = view.picture_time().map_or(0, |time| time.as_millis()),
                        "picture"
                    );
                }
            }
        }
    }

    /// The name of the document of `window`, as the window's title has it before the program's; none
    /// in an empty window, whose title is the program's name alone.
    pub(crate) fn document_name(&self, window: WindowId) -> Option<&str> {
        self.session.view(window)?.document_name()
    }

    /// What `window` is called where it has no [`Shell::document_name`]: an empty tab beside others by
    /// the command that makes one, a window as the program.
    pub(crate) fn nameless(&self, window: WindowId) -> String {
        match self.is_new_tab(window) {
            true => self.said(&TextKey::command_title(ifpdf_view_commands::TAB_NEW)),
            false => self.name.clone(),
        }
    }

    /// Whether `window` is a tab beside others with no document yet: a file being opened in it does not
    /// change its name until it is there.
    pub(crate) fn is_new_tab(&self, window: WindowId) -> bool {
        let view = self.session.view(window);
        view.is_some_and(|view| view.document().is_none())
            && !self.session.is_differences(window)
            && self.session.tabs(window).len() > 1
    }

    /// What the title of `window` names: its document, or both of two that blink, in the order of the
    /// row, so that a beat changes nothing in it.
    fn title_name(&self, window: WindowId) -> Option<String> {
        let differ = || self.session.compared_files(window);
        let Some(pair) = self.session.blinking(window).or_else(differ) else {
            return self.document_name(window).map(str::to_string);
        };
        let names = crate::menu::names_by(self, str::to_string);
        let mut both = (self.session.tabs(window).iter())
            .filter(|tab| pair.contains(tab))
            .filter_map(|tab| names.iter().find(|(id, _)| id == tab))
            .map(|(_, name)| name.clone());
        let args = [("one", both.next()?), ("two", both.next()?)];
        let key = TextKey::message("title-blink");
        let texts = self.registrar.text_tables();
        texts.get(&self.session.language(), &key, &args)
    }

    /// The text of `key` in the interface's language.
    pub(crate) fn said(&self, key: &TextKey) -> String {
        let texts = self.registrar.text_tables();
        let said = texts.get(&self.session.language(), key, &[]);
        said.unwrap_or_else(|| key.id.clone())
    }

    /// Whether the toolbar of a window can have anything in it ([`Session::has_toolbar`]).
    pub(crate) fn has_toolbar(&self) -> bool {
        self.session.has_toolbar()
    }

    /// The command or tool `id` is offered and not gray: of what is no place in a menu, the toolbar
    /// or the palette, where a gray one stands dimmed.
    fn offered_now(&self, id: &str) -> bool {
        self.session.offers(id) && !self.session.gray(id)
    }

    /// What the drawer's long list has as a refresh begins, told before [`Shell::frame`].
    pub(crate) fn set_rows_held(
        &mut self,
        window: WindowId,
        held: Option<ifpdf_view_commands::RowsHeld>,
    ) {
        self.session.set_rows_held(window, held);
    }

    /// What the frame of `window` shows; chords are written as `platform` writes them.
    pub(crate) fn frame(&self, window: WindowId, platform: Platform) -> FrameShown {
        let texts = self.registrar.text_tables();
        let language = self.session.language();
        let text = |key: &TextKey, args: &[(&'static str, String)]| {
            texts
                .get(&language, key, args)
                .unwrap_or_else(|| key.id.clone())
        };
        let keys = self.session.shortcuts();
        let tooltip = |title: &str, chord: Option<Chord>| match chord {
            Some(chord) => text(
                &TextKey::message("frame-tooltip"),
                &[
                    ("title", title.to_string()),
                    ("chord", keys.chord_text(chord, platform)),
                ],
            ),
            None => title.to_string(),
        };
        let view = self.session.view(window);
        let title = match self.title_name(window) {
            Some(name) => format!("{name} — {}", self.name),
            None => self.name.clone(),
        };
        let current = self.session.tool(window).unwrap_or_default();

        // The labels first: each stands before the button of its own order.
        let mut toolbar: Vec<_> = [
            (ToolbarPlace::NAVIGATE, "toolbar-navigate"),
            (ToolbarPlace::MEASURE, "toolbar-measure"),
        ]
        .map(|(group, id)| {
            let name = text(&TextKey::message(id), &[]);
            (ToolbarPlace::new(group, 0), ToolbarEntry::Name(name))
        })
        .into();
        // The buttons of an extension switched off are not offered.
        let specs = self.registrar.registry().specs();
        for spec in specs.filter(|spec| self.session.offers(spec.id.as_str())) {
            if let Some((place, icon)) = spec.toolbar {
                let title = text(&TextKey::command_title(spec.id), &[]);
                // Smooth Edges' tooltip names the window's mode, in the menu's words.
                let named = if spec.id == SMOOTHING {
                    let view = self.session.view(window);
                    let mode = view.map(|view| view.smoothing().mode()).unwrap_or_default();
                    let mode = TextKey::message(format!("menu-smoothing-{}", mode.name()));
                    let mode = text(&mode, &[]);
                    text(&TextKey::message("smoothing-tip"), &[("mode", mode)])
                } else {
                    title.clone()
                };
                let word = spec.words.then(|| plain_title(&title));
                let item = ToolbarItem {
                    icon,
                    tooltip: tooltip(&named, keys.of_command(spec.id.as_str())),
                    title,
                    // A switch's button sets: pressed already, it changes nothing.
                    run: Invocation {
                        id: spec.id.as_str().to_string(),
                        settings: match spec.switch {
                            Some(_) => json!({ "on": true }),
                            None => json!({}),
                        },
                    },
                    twice: None,
                    current: orientation_check(&self.session, window, spec.id).or_else(|| {
                        self.registrar
                            .registry()
                            .checked(spec.id.as_str(), &self.session, window)
                    }) == Some(true),
                    enabled: self.session.command_available(window, spec.id.as_str()),
                    word,
                    switch: spec.switch.map(|of| SwitchShown {
                        of,
                        name: plain_title(&text(&TextKey::message(of.name), &[])),
                    }),
                    rank: spec.rank,
                };
                toolbar.push((place, ToolbarEntry::Button(item)));
            }
        }
        let tools = self.registrar.tools();
        for (_, tool) in tools.filter(|(_, tool)| self.session.offers(tool.id)) {
            if let Some(place) = tool.toolbar {
                let title = text(&TextKey::tool_title(tool.id), &[]);
                let item = ToolbarItem {
                    icon: tool.icon,
                    tooltip: tooltip(&title, keys.of_tool(tool.id)),
                    title,
                    run: Invocation {
                        id: TOOL_PICK.as_str().to_string(),
                        settings: json!({ "id": tool.id }),
                    },
                    twice: self.registrar.tool_twice(tool.id).cloned(),
                    current: tool.id == current,
                    enabled: self.session.tool_available(window, tool.id),
                    word: None,
                    switch: None,
                    rank: 0,
                };
                toolbar.push((place, ToolbarEntry::Button(item)));
            }
        }
        let units = self.session.units();
        let show = |unit: Units| Invocation {
            id: UNITS.as_str().to_string(),
            settings: json!({ "unit": unit }),
        };
        let word =
            |id: &str, unit: Units| text(&TextKey::message(format!("{id}-{}", unit.short())), &[]);
        let name = text(&TextKey::message("frame-units"), &[]);
        let shown = || UnitsShown {
            tooltip: tooltip(&name, keys.of_command(UNITS.as_str())),
            name,
            list_name: text(&TextKey::message("frame-units-list"), &[]),
            faces: Units::ALL.map(|unit| word("gauge-unit", unit)),
            shown: Units::ALL.iter().position(|u| *u == units).unwrap_or(0),
            run: show(self.session.units_turn()),
            list: Units::ALL
                .map(|unit| Item::Run {
                    title: word("units", unit),
                    run: show(unit),
                    chord: None,
                    checked: Some(unit == units),
                    enabled: true,
                })
                .to_vec(),
        };
        let list = self.session.toolbar_list(window);
        // A field whose command the program does not have is not there, and the units only where a list
        // names them.
        if list.is_some() && self.session.registered(UNITS.as_str()) {
            toolbar.push((ToolbarPlace::new(0, 0), ToolbarEntry::Units(shown())));
        }
        if self.session.registered(ZOOM_SET.as_str()) {
            toolbar.push((ZOOM_FIELD, ToolbarEntry::Zoom));
        }
        let page = (view.filter(|view| view.document().is_some()))
            .map(|view| PageShown {
                document: view.document(),
                page: view.page(),
                pages: view.pages(),
            })
            .unwrap_or_default();
        // The sort is stable: after Previous Page, whose order they have.
        if page.pages > 1 {
            let pages = [("pages", page.pages.to_string())];
            let count = text(&TextKey::message("frame-pages"), &pages);
            toolbar.push((PAGE_FIELD, ToolbarEntry::Page));
            toolbar.push((PAGE_FIELD, ToolbarEntry::Count(count)));
        }
        let switch = |entry: &ToolbarEntry| match entry {
            ToolbarEntry::Button(item) => item.switch.as_ref().map(|switch| switch.of),
            _ => None,
        };
        let switches: Vec<_> = (toolbar.iter())
            .filter_map(|(_, entry)| switch(entry))
            .collect();
        // A switch of one button says nothing.
        toolbar.retain(|(_, entry)| {
            switch(entry).is_none_or(|of| switches.iter().filter(|each| **each == of).count() > 1)
        });
        // Within one place what is of no switch comes first, then each switch whole, as they were
        // registered, its buttons by their rank: by the rank alone two switches
        // would lie one through the other.
        toolbar.sort_by_key(|(place, entry)| {
            let of = switch(entry).and_then(|of| switches.iter().position(|each| *each == of));
            let rank = match entry {
                ToolbarEntry::Button(item) => item.rank,
                _ => 0,
            };
            (place.group, place.order, of, rank)
        });
        // Exactly one of a switch is pressed, whatever its commands say.
        let mut on = Vec::new();
        for (_, entry) in &mut toolbar {
            if let (Some(of), ToolbarEntry::Button(item)) = (switch(entry), entry)
                && item.current
            {
                item.current = !on.contains(&of);
                on.push(of);
            }
        }
        // A group's name leaves with its last button.
        let buttons: Vec<_> = (toolbar.iter())
            .filter(|(_, entry)| matches!(entry, ToolbarEntry::Button(_)))
            .map(|(place, _)| place.group)
            .collect();
        toolbar.retain(|(place, entry)| {
            !matches!(entry, ToolbarEntry::Name(_)) || buttons.contains(&place.group)
        });
        let (toolbar, toolbar_spaces) = match &list {
            Some(list) => {
                toolbar.extend(undeclared(self, window, list, &tooltip));
                let (toolbar, spaces) = laid(list, toolbar);
                (toolbar, Some(spaces))
            }
            None => (toolbar, None),
        };

        let arranged =
            (self.session.arrangement(window)).unwrap_or_else(|| self.session.start_arrangement());
        let toolbar_shown = arranged.toolbar && !toolbar.is_empty();
        let arrangement = (self.session.layout(window))
            .unwrap_or(&arranged.layout)
            .clone();
        let panels = self.session.offered_panels();
        let has_document = self
            .session
            .view(window)
            .is_some_and(|view| view.document().is_some());
        let check = (self.session.view(window)).and_then(ifpdf_view_commands::View::check);
        let has_help = (self.session).registered(ifpdf_view_commands::HELP_SHOW.as_str());
        let shown = |id: &'static str, folded: bool| {
            let mut content = self
                .registrar
                .find_panel(id)
                .map(|panel| panel.content(&PanelView::new(&self.session, window).of(id)))
                .unwrap_or(Content::List(Vec::new()));
            content.mark_stops();
            gray::dim(&self.session, [&mut content]);
            let spec = panels.iter().find(|spec| spec.id == id);
            PanelShown {
                id,
                title: text(&TextKey::panel_title(id), &[]),
                folded,
                // With no document open the full mode adds nothing: no More.
                //
                full_mode: has_document && spec.is_some_and(|spec| spec.full_mode),
                full: arrangement.section(id).is_some_and(|s| s.full),
                content,
                help: has_help.then(|| match check {
                    Some(check) if id == ifpdf_view_commands::QUALITY => {
                        format!("check:{check}")
                    }
                    _ => format!("panel:{id}"),
                }),
                window: (spec.and_then(|spec| spec.window))
                    .filter(|command| self.offered_now(command)),
            }
        };
        let holding = self.session.holding(window);
        let drawers = self.session.drawers_at_hand(window);
        let stands = self.session.stands_among(window, &drawers);
        let open = |id: &str| stands == Some(id);
        let strip = (drawers.iter())
            .filter_map(|spec| match spec.place {
                PanelPlace::Drawer(icon) => Some(StripItem {
                    id: spec.id,
                    icon,
                    title: text(&TextKey::panel_title(spec.id), &[]),
                    word: spec.word.map(|word| text(&TextKey::message(word), &[])),
                    open: open(spec.id),
                    run: Invocation {
                        id: WINDOW_DRAWER.as_str().to_string(),
                        settings: json!({ "id": spec.id }),
                    },
                }),
                _ => None,
            })
            .collect();
        let drawer = stands.map(|id| shown(id, false));
        let sections = if arrangement.side {
            visible_sections(&arrangement, panels.iter().copied(), holding)
                .into_iter()
                .map(|spec| {
                    let folded = arrangement.section(spec.id).is_some_and(|s| s.folded);
                    shown(spec.id, folded)
                })
                .collect()
        } else {
            Vec::new()
        };
        let tool = self.tools.get(&window);
        let tool_view = ToolView::new(&self.session, window);
        let mut options = tool.and_then(|tool| tool.options(&tool_view));
        let mut mode = self.session.mode_options(window);
        Content::mark_all(options.iter_mut().chain(&mut mode));
        gray::dim(&self.session, options.iter_mut().chain(&mut mode));
        let pointed = tool.filter(|tool| !matches!(tool.aim(&tool_view), Aim::Never));
        let deeper = pointed.map(|tool| {
            let (id, on) = (tool.spec().id, self.session.deeper_on(tool.spec().id));
            let tip = text(&TextKey::message("deeper-zoom-tip"), &[]);
            ToolbarItem {
                icon: DEEPER_ICON,
                title: tip.clone(),
                tooltip: tip,
                run: Invocation {
                    id: TOOL_DEEPER.as_str().to_string(),
                    settings: json!({ "tool": id, "on": !on }),
                },
                twice: None,
                current: on,
                enabled: true,
                word: None,
                switch: None,
                rank: 0,
            }
        });
        let shown = self.shown(window);
        let tool_menu = self.menus.get(&window).filter(|menu| {
            let open = (sections.iter()).filter(|section: &&PanelShown| !section.folded);
            let parts = open.chain(&drawer).map(|panel| &panel.content);
            let mut parts = parts.chain(&options).chain(&mode);
            let there = |row| parts.any(|part| crate::content::holds_row(part, row));
            if !menu.row.as_ref().is_none_or(there) {
                menu.gone.set(true);
            }
            !menu.gone.get()
        });
        let tool_menu = tool_menu.map(|menu| menu.shown.clone());
        FrameShown {
            column: self.session.column(window),
            drawer_width: self.session.drawer_width(window),
            widths_set: self.widths_set.get(&window).copied().unwrap_or_default(),
            keys: KeysShown(Arc::clone(keys)),
            title,
            told: Some(shown.message)
                .filter(|message| !message.is_empty())
                .map(|message| (message, self.refused_at.get(&window).copied().unwrap_or(0))),
            status: shown.status,
            status_warning: shown.status_warning,
            state: Vec::new(),
            brought: self.session.brought_by(window).cloned(),
            toolbar,
            toolbar_spaces,
            zoom: self.zoom(window),
            page,
            tool: text(&TextKey::tool_title(current), &[]),
            help: has_help.then(|| format!("tool:{current}")),
            options,
            mode,
            deeper,
            notice: self.notice(window),
            tabs: self.tabs_shown(window),
            compare: self.compare_shown(window, &tooltip),
            strip,
            drawer,
            heading: self.headings.get(&window).copied(),
            sections,
            toolbar_shown,
            arrangement,
            menus: crate::menu::model(self, window, platform),
            picker: (self.pickers.get(&window))
                .map(PickerState::shown)
                .filter(|shown| shown.own.is_none())
                .cloned(),
            tool_menu,
            language,
        }
    }

    /// The strip over the document of `window`: the one of its file, for what it tells of may end the
    /// document shown; where that one is not there, the one of a profile that is not the file's.
    fn notice(&self, window: WindowId) -> Option<NoticeShown> {
        self.file_notice(window)
            .or_else(|| self.profile_notice(window))
    }

    fn profile_notice(&self, window: WindowId) -> Option<NoticeShown> {
        let strip = self.session.profile_strip(window)?;
        let texts = self.registrar.text_tables();
        let language = self.session.language();
        let text = |key: TextKey| (texts.get(&language, &key, &[])).unwrap_or(key.id);
        Some(NoticeShown {
            of: NoticeOf::Profile,
            text: crate::content::text_in(texts, &language, &strip.text),
            button: text(TextKey::command_title(ifpdf_view_commands::SIMULATION_OWN)),
            close: text(TextKey::message("changed-close")),
            enabled: strip.returns,
        })
    }

    /// The strip over the document of `window` that tells of its file.
    /// Why a version did not open it says by the cause alone, where the error is but a sentence around
    /// it: that sentence says once more that the file cannot be opened, and a strip cuts what follows.
    fn file_notice(&self, window: WindowId) -> Option<NoticeShown> {
        let strip = self.session.file_strip(window)?;
        let texts = self.registrar.text_tables();
        let language = self.session.language();
        let text = |key: TextKey, args: &[(&'static str, String)]| {
            (texts.get(&language, &key, args)).unwrap_or_else(|| key.id.clone())
        };
        Some(NoticeShown {
            of: NoticeOf::File,
            text: match &strip.failed {
                Some(error) => {
                    let cause = match error.code {
                        "open.pdf" | "format.pdf" => (error.get("why"))
                            .map(|why| text(TextKey::message(format!("pdf-why-{why}")), &[])),
                        "format.failed" => error.get("reason").map(str::to_string),
                        _ => None,
                    };
                    let reason =
                        cause.unwrap_or_else(|| text(TextKey::error(error.code), &error.args));
                    text(TextKey::message("changed-failed"), &[("reason", reason)])
                }
                None => text(TextKey::message("changed-on-disk"), &[]),
            },
            button: text(TextKey::command_title(ifpdf_view_commands::RELOAD), &[]),
            close: text(TextKey::message("changed-close"), &[]),
            enabled: !strip.reloading,
        })
    }

    /// What the hands do in `window`, or in the own window of its `panel`, told after each event of its
    /// widgets: none in a window without the system's focus. Of two windows of
    /// one document the one with the focus tells. Whether a version that waited for them has come.
    pub(crate) fn hands(
        &mut self,
        window: WindowId,
        panel: Option<&'static str>,
        hands: Hands,
    ) -> bool {
        let hands = match self.in_focus {
            Some(front) if front == (window, panel) => hands,
            Some((front, _)) if front == window => return false,
            _ => Hands::Off,
        };
        if let Some(row) = self.session.row(window) {
            self.on_hands.insert(row, hands);
        }
        self.session.set_hands(window, hands) && self.poll()
    }

    /// Where the pointer is in the window of the system `window` stands in, for its whole life.
    pub(crate) fn watch_pointer(&mut self, window: WindowId, pointer: Rc<Pointer>) {
        let session = &self.session;
        (self.pointers).retain(|row, _| session.row_shown(*row).is_some());
        (self.on_hands).retain(|row, _| session.row_shown(*row).is_some());
        if let Some(row) = session.row(window) {
            self.pointers.insert(row, pointer);
        }
    }

    /// The files shown of two that blink whose beat a person's hands hold: a button
    /// pressed, a menu or a list open, a text half typed, a tool lent by a held key, the pointer over
    /// a panel.
    fn hands_on(&self) -> Vec<WindowId> {
        let rows = self.session.rows().into_iter();
        rows.filter_map(|row| {
            let shown = self.session.row_shown(row)?;
            self.session.blinking(shown)?;
            let hands = self.on_hands.get(&row).is_some_and(|on| *on != Hands::Off);
            let lent = (self.lent.get(&shown))
                .is_some_and(|lent| lent.space || lent.alt || lent.press.is_some());
            let over = (self.pointers.get(&row)).is_some_and(|pointer| pointer.over().is_some());
            (hands || lent || over).then_some(shown)
        })
        .collect()
    }

    /// The beat of two files that blink ([`Session::beat`]).
    pub(crate) fn beat(&mut self, now: Instant) -> bool {
        let held = self.hands_on();
        self.session.beat(now, &held)
    }

    /// After every event, for the hands change with no round: whether they let a beat go, whose
    /// count a round is to begin.
    pub(crate) fn beat_freed(&mut self) -> bool {
        let held = self.hands_on();
        self.session.hands_on_beat(&held)
    }

    /// Whether anybody sees `window`.
    pub(crate) fn seen(&mut self, window: WindowId, seen: bool) {
        self.session.set_seen(window, seen);
    }

    /// The files of the open documents are looked at from now on: the application's own shell alone.
    pub(crate) fn watch_files(&mut self) {
        self.session.watch_files(Periods::default());
    }

    /// What the zoom field of `window` shows.
    fn zoom(&self, window: WindowId) -> ZoomShown {
        let texts = self.registrar.text_tables();
        let language = self.session.language();
        let view = self.session.view(window);
        let text = view
            .filter(|view| view.page_size().is_some())
            .map(|view| zoom_text(texts, &language, view.percent()))
            .unwrap_or_default();
        let zoom = view.map_or(Zoom::Fit, |view| view.zoom());
        let ppi = view.map_or(ifpdf_view_commands::display::ASSUMED, |view| {
            view.display_ppi()
        });
        let display = view.map_or(1.0, |view| view.area().scale);
        let [least, most] = view.map_or([MIN_LEVEL, MAX_LEVEL], |view| view.levels());
        let mode = |id: CommandId, on: bool| Item::Run {
            title: texts
                .get(&language, &TextKey::command_title(id), &[])
                .unwrap_or_else(|| id.as_str().to_string()),
            run: Invocation::bare(id.as_str()),
            chord: None,
            checked: Some(on),
            enabled: true,
        };
        let mut list = vec![
            mode(ZOOM_FIT, zoom == Zoom::Fit),
            mode(ZOOM_NATURAL, matches!(zoom, Zoom::Natural(_))),
            mode(ZOOM_PIXELS, matches!(zoom, Zoom::Pixels(_))),
            Item::Separator,
        ];
        for percent in ZOOM_PERCENTS {
            let percent = f64::from(percent);
            let scale = percent / 100.0 * ppi / ifpdf_view_commands::display::ASSUMED;
            // A row never does other than it says: none past the zoom limits.
            if !(least..=most).contains(&(scale * display)) {
                continue;
            }
            let title = zoom_text(texts, &language, percent);
            let checked = matches!(zoom, Zoom::Scale(_) | Zoom::Near(_)) && title == text;
            list.push(Item::Run {
                title,
                run: Invocation {
                    id: ZOOM_SET.as_str().to_string(),
                    settings: json!({ "percent": percent }),
                },
                chord: None,
                checked: Some(checked),
                enabled: true,
            });
        }
        ZoomShown { text, list }
    }

    /// The sign of a linked window; none where it is not linked.
    fn linked(&self, window: WindowId, names: &[(WindowId, String)]) -> Option<Linked> {
        let others = self.session.linked_with(window);
        let first = others.first()?;
        let alone = self.session.linked_alone(window);
        let name = names.iter().find(|(of, _)| of == first);
        let name = name.map(|(_, name)| name.clone()).unwrap_or_default();
        let (id, args) = match (alone, others.len()) {
            (false, 1) => ("sign-link-tip", vec![("name", name)]),
            (false, count) => ("sign-link-tip-many", vec![("count", count.to_string())]),
            (true, 1) => ("sign-link-tip-alone", vec![("name", name)]),
            (true, _) => ("sign-link-tip-alone-many", Vec::new()),
        };
        let (texts, language) = (self.registrar.text_tables(), self.session.language());
        let text = |id: &str, args: &[(&'static str, String)]| {
            let text = texts.get(&language, &TextKey::message(id), args);
            text.unwrap_or_default()
        };
        Some(Linked {
            alone,
            name: text("sign-link", &[]),
            tip: text(id, &args),
        })
    }

    /// The canvases of the programs above over the page of `window`, the lowest first.
    fn over_page(&self, window: WindowId) -> Vec<OverPage> {
        let (texts, language) = (self.registrar.text_tables(), self.session.language());
        let canvases = self.session.page_canvases(window);
        let past = !canvases.is_empty() && self.past_canvases(window);
        let over = canvases.into_iter().map(|canvas| OverPage {
            key: canvas.key,
            name: crate::content::text_in(texts, &language, &canvas.name),
            past,
        });
        over.collect()
    }

    /// Whether the mouse is the page's where the pointer is, over an area of a canvas too:
    /// the Hand is lent, the window waits for its
    /// level, or something of View's or of the tool is there to be taken hold of.
    fn past_canvases(&self, window: WindowId) -> bool {
        let claims = |tool: &dyn Tool| {
            tool.spec().id != HAND && tool.claims(&ToolView::new(&self.session, window))
        };
        self.hand_lent(window)
            || self.session.waiting(window)
            || self.session.omitted_shape(window).is_some()
            || self.session.side_shape(window).is_some()
            || self.tools.get(&window).is_some_and(|tool| claims(&**tool))
    }

    /// What the main view of `window` shows.
    pub(crate) fn shown(&self, window: WindowId) -> Shown {
        let Some(view) = self.session.view(window) else {
            return Shown::default();
        };
        let texts = self.registrar.text_tables();
        let language = self.session.language();
        let text = |id: &str, args: &[(&'static str, String)]| {
            texts
                .get(&language, &TextKey::message(id), args)
                .unwrap_or_default()
        };
        let message = view
            .message()
            .map(|error| texts.error(&language, error))
            .unwrap_or_default();
        // The word of a save that succeeded, where its failure would stand; with no
        // document too, for the timing log is saved without one.
        let mut saved =
            (self.session.saved_word(window)).map(|name| saved_text(texts, &language, name));
        let document = view.document().is_some();
        let names = if self.session.linked(window) {
            crate::menu::window_names(self)
        } else {
            Vec::new()
        };
        let linked = self.linked(window, &names);
        let mut status = Vec::new();
        // Which parts are yellow.
        let mut warned: Vec<usize> = Vec::new();
        let mut simulation = (view.shown()).and_then(|_| self.session.simulation_status(window));
        // A program's own middle stands where a window with no document says it.
        if self.session.middle().is_some() {
            status.extend(Some(message.clone()).filter(|message| !message.is_empty()));
            status.extend(saved.take());
        }
        if document {
            // Why a command was refused, first of all: a narrow window cuts the line from its end,
            // and the person's next command ends it.
            let refused = self.session.command_refused(window);
            if refused && !message.is_empty() {
                status.push(message.clone());
            }
            status.push(text(
                "status-page",
                &[
                    ("page", view.page().to_string()),
                    ("pages", view.pages().to_string()),
                ],
            ));
            // The profile an extension gave in place of the file's, or the file's left out, in yellow,
            // before all that says something of the page: it is seen through that profile.
            if let Some(told) = simulation.take_if(|told| told.warns) {
                warned.push(status.len());
                status.push(crate::content::text_in(texts, &language, &told.text));
            }
            // The embedded profiles of CMYK objects left out, in yellow.
            if view.shown().is_some()
                && let Some(id) = self.session.profiles_status(window)
            {
                warned.push(status.len());
                status.push(text(id, &[]));
            }
            // The version shown is not the one on the disk: beside the page, for a narrow window
            // cuts the line from its end.
            if let Some(file) = self.session.file_status(window) {
                let id = match file {
                    FileStatus::Changed => "status-changed",
                    FileStatus::Reloading => "status-reloading",
                    FileStatus::Gone => "status-gone",
                    FileStatus::Waiting => "status-waiting-file",
                };
                status.push(text(id, &[]));
            }
            // Which of two files that blink is waited for.
            if let Some(part) = self.session.blink_status(window, &names) {
                status.push(crate::content::text_in(texts, &language, &part));
            }
            // The link, before what may be long.
            if let Some(part) = self.session.linked_status(window, &names) {
                status.push(crate::content::text_in(texts, &language, &part));
            }
            // Whether two files differ here, where no mark says it.
            if let Some(part) = self.session.differences_status(window) {
                status.push(crate::content::text_in(texts, &language, &part));
            }
            // The errors and the warnings about the file, before what stands after them: a narrow
            // window cuts the line from its end.
            if let Some(part) = self.session.remarks_status(window) {
                status.push(crate::content::text_in(texts, &language, &part));
            }
            if let Some(part) = self.session.comments_status(window) {
                status.push(crate::content::text_in(texts, &language, &part));
            }
            // Any other message, before what may be long, a check's words above all: past the
            // window's edge nobody reads it. No command of the person's ends it, so what the file
            // itself has to say keeps its place before it.
            if !refused && !message.is_empty() {
                status.push(message.clone());
            }
            status.extend(saved.take());
            // What the engine left out of the page, pointing to Messages.
            if let Some(part) = self.session.omitted_status(window) {
                status.push(crate::content::text_in(texts, &language, &part));
            }
            if view.page_size().is_some() {
                status.push(zoom_text(texts, &language, view.percent()));
            }
            // Beside the zoom, for it holds at this one alone: the engine drew what the window shows
            // at a lower smoothing than is chosen.
            match view.smoothing_lowered() {
                Some(2) => {
                    let now = text("menu-smoothing-2x2", &[]);
                    status.push(text("status-smoothing-lower", &[("now", now)]));
                }
                Some(_) => status.push(text("status-smoothing-none", &[])),
                None => {}
            }
            // A display reported without a usable size.
            if view.measure() == Some(ifpdf_view_commands::display::Measure::Unknown) {
                status.push(text("status-display-unknown", &[]));
            }
            // The picture's state, in the order of its stored form: the side, the mirror
            // image, then the turn of that picture.
            let orientation = view.orientation();
            if orientation.back() {
                status.push(text("status-back", &[]));
            }
            if orientation.mirrored() {
                status.push(text("status-mirrored", &[]));
            }
            // With the angle of the page itself.
            if orientation.turns() != 0 || view.askew().is_some() {
                let degrees = (view.tilt()).told(orientation.turns(), orientation.mirrored());
                status.push(text("status-turned", &[("degrees", degrees)]));
            }
            if self.session.images_unsmoothed(window) {
                status.push(text("status-images-unsmoothed", &[]));
            }
            if view.shown().is_some() {
                status.push(text(self.session.preview_status(window), &[]));
                // By which profile its colors are seen, in yellow where they are not the page's.
                if let Some(color) = self.session.color_status(window) {
                    let args: Vec<_> = (color.args.iter())
                        .map(|(name, arg)| (*name, crate::content::text_in(texts, &language, arg)))
                        .collect();
                    if color.yellow {
                        warned.push(status.len());
                    }
                    status.push(text(color.key, &args));
                }
                // The built-in profile of a file that names none.
                if let Some(told) = simulation {
                    status.push(crate::content::text_in(texts, &language, &told.text));
                }
                // The inks' state, its parts said one after another.
                let inks: String = view
                    .inks_status()
                    .iter()
                    .map(|(id, args)| text(id, args))
                    .collect();
                if !inks.is_empty() {
                    status.push(inks);
                }
                // The layers' configuration and state, after the inks'.
                for (id, args) in self.session.layers_status(window) {
                    status.push(text(id, &args));
                }
                // The objects of the page an extension leaves out.
                if let Some(id) = self.session.left_out_status(window) {
                    status.push(text(id, &[]));
                }
            }
            // The quality control tool that is on: why the page is dimmed, its first
            // tile pictures, drawn before the whole image is shown, included.
            if let Some(part) = self.session.check_status(window) {
                status.push(crate::content::text_in(texts, &language, &part));
            }
            // Barcodes, where the check on does not say it: the command's search, the frame
            // with its pop-ups off.
            if let Some(part) = self.session.codes_status(window) {
                status.push(crate::content::text_in(texts, &language, &part));
            }
            // Beside it, for it goes together with any: Simulate Seamless Print.
            if let Some(part) = self.session.repeat_status(window) {
                status.push(crate::content::text_in(texts, &language, &part));
            }
        }
        if view.opening() {
            status.push(text("status-opening", &[]));
        }
        if let Some(id) = view.draw_status() {
            status.push(text(id, &[]));
        }
        // The new version that waits for the person's word: no window says it.
        if let Some((id, args)) = self.session.update_ready() {
            status.push(text(id, &args));
        }
        status.extend(saved);
        let tool = self.tools.get(&window);
        let tool_view = ToolView::new(&self.session, window);
        let mut overlay = ifpdf_view_commands::Overlay::default();
        // The page's triangle, of errors in the file and of omissions, and its wrench of repairs,
        // whatever tool is on.
        self.session.omitted_overlay(window, &mut overlay);
        if let Some(check) = self.session.check(window) {
            check.overlay(&PanelView::new(&self.session, window), &mut overlay);
        }
        if let Some(tool) = tool {
            tool.overlay(&tool_view, &mut overlay);
        }
        self.session.objects_overlay(window, &mut overlay);
        self.session.guest_marks(window, &mut overlay);
        // Under another tool the Tape Measure set aside draws a line in progress's first end, the
        // Size Gauge a band in progress's first line; hidden while its extension is off, and there
        // again once it is on.
        for id in [ifpdf_view_commands::TAPE, ifpdf_view_commands::GAUGE] {
            if tool.is_none_or(|tool| tool.spec().id != id)
                && self.offered_now(id)
                && let Some(aside) = self.kept.get(&(window, id))
            {
                aside.overlay(&tool_view, &mut overlay);
            }
        }
        // The frame of View's own round the place a row led to, over all.
        self.session.brought_overlay(window, &mut overlay);
        let popup = tool.and_then(|tool| tool.popup(&tool_view));
        let tags = tool.and_then(|tool| tool.tags(&tool_view));
        let tags = gray::dim_tags(&self.session, tags);
        Shown {
            page_number: view.page(),
            device: view.device(),
            overlay: overlay.marks,
            popup,
            tags,
            signs: self.session.signs(window),
            linked,
            // The box stays clear of the pointer's own place, not of the one brought.
            deeper: self.session.deeper(window).map(|mut deeper| {
                if let Some(brought) = self.lent.get(&window).and_then(|lent| lent.brought) {
                    deeper.pointer = Some(brought.stood);
                }
                deeper
            }),
            canvases: self.over_page(window),
            page_document: self.session.page_document(window).unwrap_or_default(),
            look: crate::pointer::look(self.shape(window), self.platform),
            preparing: self.session.preparing(window),
            document,
            status_warning: (warned.into_iter())
                .map(|at| {
                    let start = |at: usize| -> usize {
                        let before = status.iter().take(at);
                        before.map(|part| part.len() + BETWEEN.len()).sum()
                    };
                    start(at)..start(at + 1) - BETWEEN.len()
                })
                .collect(),
            status: status.join(BETWEEN),
            message,
            command: self.command(window),
            pictures: self.session.pictures(window),
            apart: (view.shown_apart()).map(|(image, by)| (std::sync::Arc::clone(image), by)),
            ppi: view.ppi(),
            sheet: self.session.sheet(window),
            lines: view.lines(),
            finer: view.finer(),
            scale: view.scale(),
            origin: view.origin(),
            orientation: view.orientation(),
            page: view.page_size(),
            askew: view.askew(),
            paper: view.paper(),
            stage: view.copies(),
            seams: self.session.seams(window),
            seam_places: self.session.seam_places(window).unwrap_or_default(),
            seam_cut: self.session.seam_cut(window),
            side: self.session.side_held(window),
            lit: self.session.side_lit(window),
            area: (view.area().width, view.area().height, view.area().scale),
            free_top: view.free_top(),
            // Where the page goes on past its crop box, that box's frame stands without the others.
            boxes: (view.page_boxes())
                .and_then(|boxes| boxes.as_ref().ok())
                .and_then(|boxes| match view.boxes_shown() {
                    true => Some(*boxes),
                    false => boxes.crop_alone(),
                }),
            units: view.units(),
        }
    }
}

#[cfg(test)]
mod tests {
    /// a path that is not Unicode, for a window with no document: no panic, and the
    /// window's message is `open.path`.
    #[cfg(unix)]
    #[test]
    fn path_not_unicode() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        use std::path::Path;
        use std::sync::Arc;

        use ifpdf_view_commands::{Registrar, ViewExtension};
        use ifpdf_view_drawing::EngineRender;

        use super::{OpenFrom, Shell};

        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(EngineRender), None, None)
            .expect("the shell starts");
        let window = shell.open_window();
        shell.open_path(
            window,
            Path::new(OsStr::from_bytes(b"\xff.pdf")),
            OpenFrom::Drop,
        );
        shell.settle();
        let view = shell.session().view(window).expect("the window has a view");
        assert_eq!(view.message().map(|error| error.code), Some("open.path"));
        assert!(view.document().is_none());
    }




    #[test]
    fn a_command_with_nothing_to_act_on_is_gray() {
        use std::sync::Arc;

        use ifpdf_view_commands::{Invocation, Origin, Registrar, ViewExtension};
        use ifpdf_view_drawing::EngineRender;
        use ifpdf_view_extension as wire;
        use serde_json::json;

        use super::{OpenFrom, Shell, ToolbarEntry};
        use crate::menu::{Item, Platform, model};

        /// Reads a format of one black page.
        struct Flat;
        impl wire::Guest for Flat {
            fn declare(&self) -> wire::Declaration {
                let format = wire::FormatDecl {
                    id: "sample.flat".to_string(),
                    name: "Flat".to_string(),
                    extensions: vec!["flat".to_string()],
                    starts: Vec::new(),
                    gives: wire::Gives::Pages,
                    turns: false,
                };
                wire::Declaration {
                    about: wire::About {
                        id: "sample".to_string(),
                        ..Default::default()
                    },
                    formats: vec![format],
                    ..Default::default()
                }
            }
            fn handle(
                &mut self,
                reach: &mut dyn wire::Reach,
                request: wire::Request,
            ) -> Result<wire::Response, wire::Failure> {
                match request {
                    wire::Request::Describe { .. } => {
                        let ink = wire::SheetInk {
                            name: "Black".to_string(),
                            cmyk: None,
                        };
                        let page = wire::Sheet {
                            name: None,
                            size: [4.0; 2],
                            bleed: None,
                            trim: None,
                            inks: vec![0],
                            anchor: [0.0; 2],
                        };
                        let sheets = wire::Sheets {
                            pages: vec![page],
                            inks: vec![ink],
                            about: None,
                        };
                        let pages = wire::Described::Pages(sheets);
                        Ok(wire::Response::Described(pages))
                    }
                    wire::Request::Draw { region, .. } => {
                        let [left, top, right, bottom] = region;
                        let samples = (right - left) * (bottom - top);
                        reach.plate(0, vec![255; samples as usize])?;
                        Ok(wire::Response::Done)
                    }
                    _ => Ok(wire::Response::Done),
                }
            }
        }

        /// The menus' and the toolbar's commands that are gray, a submenu's too.
        fn gray(shell: &Shell, window: ifpdf_view_commands::WindowId) -> Vec<String> {
            fn of(items: &[Item], gray: &mut Vec<String>) {
                for item in items {
                    match item {
                        Item::Run {
                            run,
                            enabled: false,
                            ..
                        } if run.id != "tool.pick" => {
                            gray.push(format!("{} {}", run.id, run.settings));
                        }
                        Item::Submenu { items, .. } => of(items, gray),
                        _ => {}
                    }
                }
            }
            let mut gray = Vec::new();
            for menu in model(shell, window, Platform::Linux) {
                of(&menu.items, &mut gray);
            }
            for (_, entry) in shell.frame(window, Platform::Linux).toolbar {
                if let ToolbarEntry::Button(item) = entry
                    && !item.enabled
                    && item.run.id != "tool.pick"
                {
                    gray.push(format!("the button {}", item.run.id));
                }
            }
            gray.sort();
            gray
        }

        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        registrar
            .guest_made(Origin::BuiltIn, Arc::new(|| Box::new(Flat)))
            .expect("the reader registers");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(EngineRender), None, None)
            .expect("the shell starts");
        shell.set_map(false);
        let window = shell.open_window();
        let mut before = gray(&shell, window);
        // Gray only while the window is empty: nothing to reload, and it is a new tab itself.
        for id in ["file.reload {}", "window.tab.new {}"] {
            let at = before.iter().position(|one| one == id);
            before.remove(at.expect("gray in an empty window"));
        }
        let path = std::env::temp_dir().join(format!("ifpdf-gray-{}.flat", std::process::id()));
        std::fs::write(&path, b"flat").expect("the file is written");
        shell.open_path(window, &path, OpenFrom::Drop);
        shell.settle();
        let _ = std::fs::remove_file(&path);
        let commands = ["view.smoothing", "view.wireframe"];
        let mut expected: Vec<String> = (commands.iter())
            .flat_map(|id| [format!("{id} {{}}"), format!("the button {id}")])
            .chain(["off", "2x2", "4x4"].map(|mode| {
                let settings = json!({ "mode": mode });
                format!("view.smoothing.set {settings}")
            }))
            .chain(before)
            .collect();
        expected.sort();
        assert_eq!(gray(&shell, window), expected);

        let state = |shell: &Shell| {
            let view = shell.session().view(window).expect("the window");
            (view.smoothing(), view.mode(), view.message().cloned())
        };
        let as_opened = state(&shell);
        assert_eq!(as_opened.2, None);
        for id in ["view.smoothing", "view.wireframe"] {
            let registry = shell.registrar().registry();
            let spec = (registry.specs()).find(|spec| spec.id.as_str() == id);
            let chord = spec.and_then(|spec| spec.chord).expect("its key");
            let event = ifpdf_view_commands::KeyEvent {
                key: chord.key,
                mods: chord.mods,
                text: String::new(),
            };
            shell.key(window, chord, &event);
            shell.settle();
            assert_eq!(state(&shell), as_opened, "{id} by its key");
        }
        let settings = json!({ "mode": "off" });
        let id = "view.smoothing.set".to_string();
        shell.run(window, Invocation { id, settings });
        assert_eq!(state(&shell), as_opened);
    }

    /// a module's mode is a button of the modes' switch, between View's own; its other
    /// buttons, at the switch's place and at the next, do not cut the switch in two.
    #[test]
    fn a_modules_mode_stands_in_the_switch() {
        use std::sync::Arc;

        use ifpdf_view_commands::{Registrar, ViewExtension};
        use ifpdf_view_extension as wire;
        use serde_json::json;

        use super::{Platform, Shell, ToolbarEntry};
        use crate::view::tests::Stub;

        struct Shop;

        impl wire::Guest for Shop {
            fn declare(&self) -> wire::Declaration {
                let button = |id: &str, order| wire::CommandDecl {
                    id: id.to_string(),
                    settings: json!({ "type": "object" }),
                    output: json!({ "type": "object" }),
                    toolbar: Some(wire::Button {
                        place: wire::ToolbarPlace {
                            group: 1,
                            order,
                            apart: false,
                            yields: 1,
                        },
                        icon: wire::Icon::default(),
                        ..Default::default()
                    }),
                    ..Default::default()
                };
                wire::Declaration {
                    about: wire::About {
                        id: "shop".to_string(),
                        name: "command-shop-mode".to_string(),
                        ..Default::default()
                    },
                    commands: vec![button("shop.beside", 14), button("shop.next", 15)],
                    modes: vec![wire::ModeDecl {
                        id: "shop.mode".to_string(),
                        ..Default::default()
                    }],
                    treats: vec![wire::Field::Outlines],
                    ..Default::default()
                }
            }
            fn handle(
                &mut self,
                _reach: &mut dyn wire::Reach,
                _request: wire::Request,
            ) -> Result<wire::Response, wire::Failure> {
                Ok(wire::Response::Done)
            }
        }

        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        registrar
            .guest_module(Arc::new(|| Box::new(Shop)))
            .expect("the module registers");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
            .expect("the shell starts");
        let window = shell.open_window();
        let toolbar: Vec<_> = (shell.frame(window, Platform::Linux).toolbar.into_iter())
            .map(|(_, entry)| match entry {
                ToolbarEntry::Button(item) => (item.run.id, item.switch.is_some()),
                _ => (String::new(), false),
            })
            .collect();
        for own in ["shop.beside", "shop.next"] {
            assert!(toolbar.iter().any(|(id, _)| id == own), "{own}");
        }
        let first = (toolbar.iter().position(|(_, switch)| *switch)).expect("the switch");
        let switch: Vec<&str> = (toolbar[first..].iter())
            .take_while(|(_, switch)| *switch)
            .map(|(id, _)| id.as_str())
            .collect();
        assert_eq!(switch, ["view.preview", "shop.mode", "view.wireframe"]);
        let all = toolbar.iter().filter(|(_, switch)| *switch).count();
        assert_eq!(all, switch.len(), "side by side");
    }

    /// the substrate's picker closes at an opening that has ended before the first poll after
    /// its command, and the substrate's color stays.
    #[test]
    fn an_opening_closes_the_substrates_picker() {
        use std::sync::{Arc, mpsc};
        use std::time::Duration;

        use ifpdf_view_commands::jobs::Jobs;
        use ifpdf_view_commands::{Invocation, Registrar, ViewExtension};

        use super::Input;
        use crate::picker::PickerInput;
        use crate::testing::bench_at;
        use crate::view::tests::{File, Stub, three_pages};

        let [first, next] =
            ["picker-first", "picker-next"].map(|name| File::new(name, &three_pages()));
        let mut registrar = Registrar::new();
        (registrar.add(&ViewExtension)).expect("View's extension registers");
        let mut bench = bench_at("View", registrar, Arc::new(Stub), (1200, 750), 1.0, None);
        bench.open(first.path());
        let (window, shell) = (bench.window(), &mut bench.shell);
        shell.input(
            window,
            Input::Picker(PickerInput::OpenSubstrate { top: 40.0 }),
        );
        assert!(shell.pickers.contains_key(&window), "it is open");
        shell.ran.clear();

        let (ended, end) = mpsc::channel();
        let wake = move || {
            let _ = ended.send(());
        };
        shell.jobs = Jobs::new(1, Some(Arc::new(wake)));
        // The command owes its poll, so the opening ends first.
        shell.lazy = true;
        let path = next.path().to_str().expect("a Unicode path");
        shell.run(window, Invocation::open_path(path));
        (end.recv_timeout(Duration::from_secs(30))).expect("the opening ends");
        shell.poll();
        let view = shell.session.view(window).expect("the window");
        assert!(!view.opening() && view.document().is_some(), "it is over");
        assert!(!shell.pickers.contains_key(&window), "it is closed");
        assert_eq!(shell.ran, [Invocation::open_path(path)]);
    }

    /// while a PDF is made and the former document shows, the substrate's picker and a tool's
    /// menu stay open; the document the making ends in closes them.
    #[test]
    fn a_making_leaves_the_picker_and_the_menu() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
        use std::time::Duration;

        use ifpdf_view_commands::{Invocation, Origin, Registrar, ViewExtension};

        use super::{Input, MenuAt, Shell};
        use crate::picker::PickerInput;
        use crate::testing::{bench_at, wrapped};
        use crate::view::tests::{File, Stub, three_pages};

        let pdf = three_pages();
        let first = File::new("making", &pdf);
        let next = first.path().with_extension("wrapped");
        std::fs::write(&next, wrapped::wrap(&pdf)).expect("the wrapped file");
        let (switches, may_end) = (
            Arc::<wrapped::Switches>::default(),
            Arc::<AtomicBool>::default(),
        );
        let ends = Arc::clone(&may_end);
        switches.makes(move |reach| {
            while !ends.load(SeqCst) {
                std::thread::sleep(Duration::from_millis(1));
            }
            wrapped::give(reach, &pdf, Vec::new())
        });
        let mut registrar = Registrar::new();
        (registrar.add(&ViewExtension)).expect("View's extension registers");
        (registrar.guest_made(Origin::Module, wrapped::maker(&switches))).expect("the format");
        let mut bench = bench_at("View", registrar, Arc::new(Stub), (1200, 750), 1.0, None);
        bench.open(first.path());
        let (window, shell) = (bench.window(), &mut bench.shell);
        let until = |shell: &mut Shell, what: &str, done: &dyn Fn(&Shell) -> bool| {
            let start = crate::hang_tests::start();
            while !done(shell) {
                shell.poll();
                start.check(what);
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let open = |shell: &Shell| (shell.pickers.len(), shell.menus.len());
        let document = |shell: &Shell| shell.session.view(window).and_then(|view| view.document());
        let former = document(shell);

        shell.run(
            window,
            Invocation::open_path(next.to_str().expect("a Unicode path")),
        );
        until(shell, "the making", &|_| switches.made.load(SeqCst) == 1);
        until(shell, "the former document in use", &|shell| {
            shell
                .session
                .view(window)
                .is_some_and(|view| !view.stands_still())
        });
        shell.input(
            window,
            Input::Picker(PickerInput::OpenSubstrate { top: 40.0 }),
        );
        shell.open_menu(window, MenuAt::click([10.0; 2]), None, Vec::new());
        shell.poll();
        shell.poll();
        assert_eq!(
            (open(shell), document(shell)),
            ((1, 1), former),
            "they stay"
        );

        may_end.store(true, SeqCst);
        until(shell, "the new document", &|shell| {
            document(shell) != former
        });
        assert_eq!(open(shell), (0, 0), "they went with the former document");
        std::fs::remove_file(&next).expect("the file goes");
    }

    /// "Prepare on Open": the opening's line is told with the document there and the page's line with
    /// its first picture, both while the window still waits for the level ahead.
    #[test]
    fn the_wait_is_in_no_opening_time() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
        use std::time::{Duration, Instant};

        use ifpdf_view_commands::jobs::Jobs;
        use ifpdf_view_commands::{Prepare, Registrar, ViewExtension};
        use ifpdf_view_document::Document;
        use ifpdf_view_drawing::{
            Composite, DrawError, OwnColor, PlatesRequest, Render, ShownInks, Tile, WideColor,
            canceled,
        };

        use super::{OpenFrom, Shell};
        use crate::view::tests::{File, Stub, three_pages};

        /// The stub whose calls at another ppi than the first one's, the level's, are held.
        #[derive(Default)]
        struct Held {
            first: AtomicU32,
            free: AtomicBool,
        }

        impl Render for Held {
            fn plates(&self, d: &Document, r: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
                let first = match self.first.compare_exchange(0, r.ppi, SeqCst, SeqCst) {
                    Ok(_) => r.ppi,
                    Err(first) => first,
                };
                let from = Instant::now();
                while r.ppi != first && !self.free.load(SeqCst) && !canceled(&r.cancel) {
                    assert!(from.elapsed() < Duration::from_secs(60), "never let go");
                    std::thread::sleep(Duration::from_millis(1));
                }
                Stub.plates(d, r)
            }

            fn composite(
                &self,
                d: &Document,
                t: &Tile,
                s: &ShownInks,
            ) -> Result<Composite<u16>, DrawError> {
                Stub.composite(d, t, s)
            }

            fn tints(&self, d: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
                Stub.tints(d, equivalent)
            }

            fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
                Stub.from_lab(lab)
            }

            fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
                Stub.to_lab(color)
            }

            fn size(&self, d: &Document, page: usize) -> Result<[f64; 2], DrawError> {
                Stub.size(d, page)
            }

            fn raster(&self, d: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
                Stub.raster(d, page, ppi)
            }
        }

        let mut registrar = Registrar::new();
        (registrar.add(&ViewExtension)).expect("View's extension registers");
        crate::canvas::tests::empty_cover(&mut registrar);
        let render = Arc::new(Held::default());
        let mut shell = Shell::new("ifPDF View", registrar, render.clone(), None, None)
            .expect("the shell starts");
        shell.jobs = Jobs::new(4, None);
        let file = File::new("prepare-times", &three_pages());
        let folder = std::env::temp_dir().join(format!(
            "ifpdf-view-prepare-times-tiles-{}",
            std::process::id()
        ));
        shell.set_tile_folder(Some(&folder));
        shell.session.set_prepare(Prepare::Open);
        let window = shell.open_window();
        shell.session.set_area(window, 520.0, 520.0, 1.0);
        shell.open_path(window, file.path(), OpenFrom::CommandLine);
        // The opening itself may be over already: the document may come in the command's own poll.
        assert!(shell.to_screen.contains_key(&window), "an opening is on");
        let until = |shell: &mut Shell, what: &str, done: &dyn Fn(&Shell) -> bool| {
            let from = Instant::now();
            while !done(shell) {
                assert!(from.elapsed() < Duration::from_secs(60), "{what}");
                std::thread::sleep(Duration::from_millis(1));
                shell.poll();
            }
        };
        let view = |shell: &Shell| shell.session.view(window).expect("the window").opening();
        until(&mut shell, "the document comes", &|shell| {
            (shell.session.view(window)).is_some_and(|view| view.document().is_some())
        });
        assert!(view(&shell), "it waits");
        assert!(!shell.openings.contains_key(&window), "the opening is told");
        until(&mut shell, "the first picture comes", &|shell| {
            shell.session.on_screen(window)
                && (shell.session.view(window)).is_some_and(|view| view.shown().is_some())
        });
        assert!(view(&shell), "it waits still");
        // The mouse is the page's over the areas of a canvas until then.
        let past = |shell: &Shell| shell.shown(window).canvases[0].past;
        assert!(past(&shell));
        assert!(!shell.to_screen.contains_key(&window), "the page is told");
        render.free.store(true, SeqCst);
        until(&mut shell, "the wait ends", &|shell| !view(shell));
        assert!(!past(&shell));
        drop(shell);
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// a curve file dropped while Simulate Flexo is the tool runs
    /// `flexo.curve`, in capitals too; from the command line, or with the tool off, `file.open`,
    /// as does a PDF dropped with the tool on.
    #[test]
    fn a_curve_file_dropped() {
        use std::sync::Arc;

        use ifpdf_view_commands::{CURVE_EXTENSIONS, FLEXO, Invocation, Registrar, ViewExtension};
        use ifpdf_view_document::testing::made_csv;
        use serde_json::json;

        use super::groups::Came;
        use super::{OpenFrom, Shell};
        use crate::view::tests::{File, Stub, three_pages};

        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
            .expect("the shell starts");
        let window = shell.open_window();
        let pdf = File::new("curve-drop", &three_pages());
        shell.open_path(window, pdf.path(), OpenFrom::CommandLine);
        shell.settle();
        /// A folder gone with the test, failed or not.
        struct Gone(std::path::PathBuf);
        impl Drop for Gone {
            fn drop(&mut self) {
                std::fs::remove_dir_all(&self.0).ok();
            }
        }
        let name = format!("ifpdf-view-dropped-curve-{}", std::process::id());
        let gone = Gone(std::env::temp_dir().join(name));
        let folder = &gone.0;
        std::fs::create_dir_all(folder).expect("a folder");
        let [lower, upper] = ["press.csv", "LOUD.CSV"].map(|name| {
            let path = folder.join(name);
            std::fs::write(&path, made_csv()).expect("written");
            path
        });
        let pick = |shell: &mut Shell, on: bool| {
            let settings = json!({ "id": FLEXO, "on": on });
            let id = "check.pick".to_string();
            shell.run(window, Invocation { id, settings });
        };
        // What a drop or an opening of `paths` from `from` ran, and what was left out: what ends at
        // once is not seen (an opening may end in the poll of its own run).
        let together = |shell: &mut Shell, paths: &[&std::path::Path], from: OpenFrom| {
            shell.ran.clear();
            let paths = paths.iter().map(|path| path.to_path_buf()).collect();
            let group = shell.group(window, Came::new(paths, from));
            let mut kept = shell.open_here(window, &group);
            // A file of the command line gets a window of its own but on macOS; this one stands
            // for it.
            for part in &group.parts {
                shell.open_part(window, false, part, from, &mut kept);
            }
            shell.settle();
            let left: Vec<_> = group.left.into_iter().map(|item| item.path).collect();
            (std::mem::take(&mut shell.ran), left)
        };
        let dropped = |shell: &mut Shell, path: &std::path::Path, from: OpenFrom| {
            together(shell, &[path], from).0
        };
        let text = |path: &std::path::Path| path.to_str().expect("a Unicode path").to_string();
        let loaded = |path: &std::path::Path| {
            let settings = json!({ "path": text(path) });
            let id = "flexo.curve".to_string();
            vec![Invocation { id, settings }]
        };
        let opened = |path: &std::path::Path| vec![Invocation::open_path(&text(path))];
        pick(&mut shell, true);
        assert_eq!(dropped(&mut shell, &lower, OpenFrom::Drop), loaded(&lower));
        assert_eq!(dropped(&mut shell, &upper, OpenFrom::Drop), loaded(&upper));
        // Every kind the dialog offers, an `.acv` and an `.amp` among them.
        assert!(
            ["acv", "amp"]
                .iter()
                .all(|of| CURVE_EXTENSIONS.contains(of))
        );
        let kinds = CURVE_EXTENSIONS.map(|of| format!("press.{of}"));
        let capitals = ["PRESS.ACV", "PRESS.AMP"].map(String::from);
        for name in capitals.into_iter().chain(kinds) {
            let path = folder.join(&name);
            std::fs::write(&path, made_csv()).expect("written");
            assert_eq!(
                dropped(&mut shell, &path, OpenFrom::Drop),
                loaded(&path),
                "{name}"
            );
        }
        let command_line = dropped(&mut shell, &lower, OpenFrom::CommandLine);
        assert_eq!(command_line, opened(&lower), "from the command line");
        shell.open_path(window, pdf.path(), OpenFrom::CommandLine);
        shell.settle();
        pick(&mut shell, true);
        let pdf_dropped = dropped(&mut shell, pdf.path(), OpenFrom::Drop);
        assert_eq!(pdf_dropped, opened(pdf.path()), "a PDF");


        for paths in [[&*lower, pdf.path()], [pdf.path(), &*lower]] {
            pick(&mut shell, true);
            let both = [loaded(&lower), opened(pdf.path())].concat();
            assert_eq!(
                together(&mut shell, &paths, OpenFrom::Drop),
                (both, Vec::new()),
                "{paths:?}"
            );
        }
        pick(&mut shell, true);
        assert_eq!(
            together(&mut shell, &[&*lower, &*upper], OpenFrom::Drop),
            (loaded(&lower), vec![upper.clone()]),
            "two curves"
        );


        let new = |shell: &mut Shell, value: &str| {
            let id = "app.files.new".to_string();
            let settings = json!({ "in": value });
            shell.run(window, Invocation { id, settings });
        };
        new(&mut shell, "window");
        pick(&mut shell, true);
        let pdf = pdf.path().to_path_buf();
        let paths = vec![lower.clone(), pdf.clone(), pdf];
        shell.ran.clear();
        let group = shell.group(window, Came::new(paths, OpenFrom::Drop));
        shell.open_here(window, &group);
        assert_eq!(shell.ran, loaded(&lower), "to the window it was dropped on");
        assert_eq!(group.parts.len(), 2, "the PDFs alone beside");
        shell.settle();
        new(&mut shell, "tab");
        pick(&mut shell, false);
        let off = dropped(&mut shell, &lower, OpenFrom::Drop);
        assert_eq!(off, opened(&lower), "the tool off");
    }

    /// what runs for files that come together, by where they come from and what the window
    /// shows, `.both` with a command and a reader, `.plan` with a command alone.
    ///
    /// which of them get windows of their own and which are left out. Defect: a group
    /// replaces a document, a window gets two command files, a path falls out of every place.
    #[test]
    fn a_file_with_two_uses_among_those_that_come() {
        use std::path::PathBuf;
        use std::sync::{Arc, RwLock};

        use ifpdf_view_commands::{Invocation, Origin, Registrar, ViewExtension};
        use ifpdf_view_extension as wire;
        use serde_json::json;

        use super::OpenFrom::{CommandLine, Dialog, Drop, OpenUrls};
        use super::Shell;
        use super::groups::{Came, Group, Item};
        use crate::view::tests::{File, Stub, three_pages};

        /// Both formats and the command; its reader waits while the lock is held.
        struct Pair(
            Arc<RwLock<()>>,
            Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        );
        impl wire::Guest for Pair {
            fn declare(&self) -> wire::Declaration {
                let format = |id: &str, extensions: &[&str], gives| wire::FormatDecl {
                    id: id.to_string(),
                    name: "Sample".to_string(),
                    extensions: extensions.iter().map(|e| e.to_string()).collect(),
                    starts: Vec::new(),
                    gives,
                    turns: false,
                };
                let id = "sample.load".to_string();
                let load = wire::CommandDecl {
                    id: id.clone(),
                    settings: json!({
                        "type": "object",
                        "properties": { "path": {} },
                    }),
                    output: json!({ "type": "object" }),
                    ..Default::default()
                };
                let all = |id: &str| wire::Gives::Command {
                    id: id.to_string(),
                    several: true,
                };
                let mark = wire::CommandDecl {
                    id: "sample.mark".to_string(),
                    ..load.clone()
                };
                wire::Declaration {
                    about: wire::About {
                        id: "sample".to_string(),
                        ..Default::default()
                    },
                    commands: vec![load, mark],
                    formats: vec![
                        format(
                            "sample.plan",
                            &["plan", "both"],
                            wire::Gives::Command { id, several: false },
                        ),
                        format("sample.both", &["both"], wire::Gives::Pages),
                        format("sample.sheet", &["sheet"], all("sample.load")),
                        format("sample.roll", &["roll"], all("sample.load")),
                        format("sample.mark", &["mark"], all("sample.mark")),
                    ],
                    ..Default::default()
                }
            }
            fn handle(
                &mut self,
                _: &mut dyn wire::Reach,
                request: wire::Request,
            ) -> Result<wire::Response, wire::Failure> {
                match request {
                    wire::Request::Run { settings, .. } => {
                        self.1.lock().unwrap().push(settings);
                        Ok(wire::Response::Output(json!({})))
                    }
                    wire::Request::Describe { .. } => {
                        let _free = self.0.read();
                        Err(wire::Failure::new("none"))
                    }
                    _ => Ok(wire::Response::Done),
                }
            }
        }

        #[derive(Clone, Copy, Debug)]
        enum Shows {
            Nothing,
            Document,
            Opening,
        }
        // The files of the rows, of which `a.pdf` alone is there: a command file beside a document
        // that failed is not given.
        let pdf = File::new("two-uses", &three_pages());
        let folder = pdf.path().parent().expect("its folder");
        std::fs::write(folder.join("a.pdf"), three_pages()).expect("written");
        let alone = |name: &str| Invocation::open_path(&folder.join(name).to_string_lossy());
        let onto = |name: &str| Invocation {
            id: "file.open".to_string(),
            settings: json!({ "path": folder.join(name), "onto_document": true }),
        };
        let (both, plan) = ("b.both", "d.plan");
        let three = ["a.pdf", "c.pdf", "e.pdf"];
        // From where, on what, the files; what runs in the window, the files of each window of their
        // own, those left out. By Open Files from Other Programs = Same.
        type Row<'a> = (
            super::OpenFrom,
            Shows,
            &'a [&'a str],
            Vec<Invocation>,
            &'a [&'a [&'a str]],
            &'a [&'a str],
        );
        let apart: &[&[&str]] = &[&["a.pdf"], &["c.pdf"], &["e.pdf"]];
        let rows: [Row<'_>; 13] = [
            (Drop, Shows::Nothing, &[both], vec![alone(both)], &[], &[]),
            (Drop, Shows::Document, &[both], vec![onto(both)], &[], &[]),
            (Drop, Shows::Opening, &[both], vec![onto(both)], &[], &[]),
            (
                CommandLine,
                Shows::Document,
                &[both],
                vec![alone(both)],
                &[],
                &[],
            ),
            (
                CommandLine,
                Shows::Nothing,
                &[both, "a.pdf"],
                vec![alone("a.pdf"), onto(both)],
                &[],
                &[],
            ),
            (
                Drop,
                Shows::Nothing,
                &[plan, both, "c.both"],
                vec![],
                &[&[both, plan], &["c.both"]],
                &[],
            ),
            (
                Drop,
                Shows::Document,
                &[both, "c.both"],
                vec![onto(both)],
                &[],
                &["c.both"],
            ),
            (Drop, Shows::Nothing, &three, vec![], apart, &[]),
            (Drop, Shows::Document, &three, vec![], apart, &[]),
            (Dialog, Shows::Nothing, &three, vec![], apart, &[]),
            (
                OpenUrls,
                Shows::Document,
                &["a.pdf"],
                vec![alone("a.pdf")],
                &[],
                &[],
            ),
            (
                Drop,
                Shows::Nothing,
                &[plan, "a.pdf", "e.plan"],
                vec![alone("a.pdf"), alone(plan)],
                &[],
                &["e.plan"],
            ),
            (
                Drop,
                Shows::Document,
                &[plan, both],
                vec![alone(plan)],
                &[],
                &[both],
            ),
        ];
        let paths = |names: &[&str]| -> Vec<PathBuf> {
            names.iter().map(|name| folder.join(name)).collect()
        };
        let plain = |items: &[Item]| -> Vec<PathBuf> {
            items.iter().map(|item| item.path.clone()).collect()
        };
        let parts = |group: &Group| -> Vec<Vec<PathBuf>> {
            group.parts.iter().map(|part| plain(part)).collect()
        };
        // Every path of the group, once for each place it stands in.
        let places = |group: &Group| {
            let mut all: Vec<PathBuf> = parts(group).concat();
            all.extend(group.tool.iter().map(|(item, _)| item.path.clone()));
            all.extend([plain(&group.here), plain(&group.left)].concat());
            all.sort();
            all
        };
        let sorted = |names: &[&str]| {
            let mut all = paths(names);
            all.sort();
            all
        };
        let set = |shell: &mut Shell, window, id: &str, word: &str| {
            let id = id.to_string();
            let settings = json!({ "in": word });
            shell.run(window, Invocation { id, settings });
        };

        let lock = Arc::new(RwLock::new(()));
        let of = Arc::clone(&lock);
        let told = Arc::<std::sync::Mutex<Vec<serde_json::Value>>>::default();
        let tells = Arc::clone(&told);
        let mut registrar = Registrar::new();
        (registrar.add(&ViewExtension)).expect("View's extension registers");
        registrar
            .guest_made(
                Origin::BuiltIn,
                Arc::new(move || Box::new(Pair(Arc::clone(&of), Arc::clone(&tells)))),
            )
            .expect("the formats register");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
            .expect("the shell starts");
        let held = pdf.path().with_extension("both");
        std::fs::write(&held, b"held").expect("written");
        // The same under either value of Open Files: a file with both uses goes to its command.
        let both_values = ["window", "tab"];
        for (value, (from, shows, files, runs, windows, left)) in (both_values.into_iter())
            .flat_map(|value| rows.iter().map(move |row| (value, row.clone())))
        {
            let row = format!("{value}, {from:?}, {shows:?}, {files:?}");
            let window = shell.open_window();
            set(&mut shell, window, "app.files.outside", "same");
            set(&mut shell, window, "app.files.new", value);
            let holds = lock.write().expect("the lock");
            match shows {
                Shows::Nothing => {}
                Shows::Document => {
                    shell.open_path(window, pdf.path(), CommandLine);
                    shell.settle();
                }
                Shows::Opening => shell.open_path(window, &held, CommandLine),
            }
            let view = shell.session().view(window).expect("the window");
            let stands = (view.document().is_some(), view.opening());
            let meant = (
                matches!(shows, Shows::Document),
                matches!(shows, Shows::Opening),
            );
            assert_eq!(stands, meant, "{row}");
            // An opening in flight counts, else a second file from outside would replace it.
            let empty = matches!(shows, Shows::Nothing);
            assert_eq!(shell.is_empty(window), empty, "{row}");
            shell.ran.clear();
            let group = shell.group(window, Came::new(paths(files), from));
            assert_eq!(places(&group), sorted(files), "{row}: each path once");
            let windows: Vec<_> = windows.iter().map(|names| paths(names)).collect();
            assert_eq!(
                (parts(&group), plain(&group.left)),
                (windows, paths(left)),
                "{row}"
            );
            assert_eq!(group.tabs, value == "tab", "{row}");
            shell.open_here(window, &group);
            assert_eq!(shell.ran, runs, "{row}");
            drop(holds);
            shell.settle();
        }
        std::fs::remove_file(&held).ok();

        // the files of formats that ask for all, on the document shown and on one that
        // still opens: one run with all of them in their order; what is left out; whether the
        // document comes with them.
        type Several<'a> = (&'a [&'a str], serde_json::Value, &'a [&'a str], bool);
        let all = |names: &[&str]| -> serde_json::Value {
            json!(
                names
                    .iter()
                    .map(|name| folder.join(name))
                    .collect::<Vec<_>>()
            )
        };
        let rows: [Several<'_>; 6] = [
            (&["b.sheet"], all(&["b.sheet"]), &[], false),
            (
                &["b.sheet", "a.sheet", "c.roll"],
                all(&["b.sheet", "a.sheet", "c.roll"]),
                &[],
                false,
            ),
            (
                &["b.sheet", "a.pdf", "a.sheet"],
                all(&["b.sheet", "a.sheet"]),
                &[],
                true,
            ),
            (
                &["b.sheet", "x.mark", "a.sheet"],
                all(&["b.sheet", "a.sheet"]),
                &["x.mark"],
                false,
            ),
            (&["b.sheet", plan], all(&["b.sheet"]), &[plan], false),
            // Without `several` the first alone, a string.
            (
                &[plan, "b.sheet", "e.plan"],
                json!(folder.join(plan)),
                &["b.sheet", "e.plan"],
                false,
            ),
        ];
        for opening in [false, true] {
            for (files, path, left, comes) in &rows {
                let row = format!("opening: {opening}, {files:?}");
                let window = shell.open_window();
                shell.open_path(window, pdf.path(), CommandLine);
                if !opening {
                    shell.settle();
                }
                told.lock().unwrap().clear();
                let from = if *comes { Dialog } else { Drop };
                let group = shell.group(window, Came::new(paths(files), from));
                assert_eq!(places(&group), sorted(files), "{row}: each path once");
                assert_eq!(plain(&group.left), paths(left), "{row}");
                shell.open_here(window, &group);
                shell.settle();
                let runs = std::mem::take(&mut *told.lock().unwrap());
                assert_eq!(runs, [json!({ "path": path })], "{row}");
            }
        }

        // From outside View, by the two settings: the files of each tab or window of their own, none
        // for the front one.
        type Parted<'a> = (&'a [&'a str], &'a [&'a [&'a str]], bool);
        let rows: [Parted<'_>; 5] = [
            (&["a.pdf", "c.pdf"], &[&["a.pdf"], &["c.pdf"]], true),
            (
                &[both, "a.pdf", "c.pdf"],
                &[&["a.pdf", both], &["c.pdf"]],
                true,
            ),
            (&[plan, both, "c.both"], &[&[both, plan], &["c.both"]], true),
            (&[both], &[&[both]], false),
            // It acts on the document in front.
            (&[plan], &[], false),
        ];
        let empty = shell.open_window();
        let full = shell.open_window();
        shell.open_path(full, pdf.path(), CommandLine);
        shell.settle();
        // a tab of its own beside the document shown; an empty window takes one file.
        let values = [
            ("tab", "new", empty, false),
            ("tab", "new", full, true),
            ("tab", "same", full, false),
            ("window", "new", empty, false),
            ("window", "new", full, true),
            ("window", "same", full, false),
        ];
        for (new, word, window, own) in values {
            set(&mut shell, window, "app.files.new", new);
            set(&mut shell, window, "app.files.outside", word);
            let word = format!("{new}, {word}");
            let again = shell.group(window, Came::new(Vec::new(), CommandLine));
            let begins = word == "window, new" && shell.platform != crate::shell::Platform::MacOs;
            assert_eq!(again.parts.len(), usize::from(begins), "{word}, again");
            for (files, windows, several) in rows {
                let row = format!("{word}, {files:?}, {own}");
                let group = shell.group(window, Came::new(paths(files), OpenUrls));
                assert_eq!(places(&group), sorted(files), "{row}: each path once");
                let windows: Vec<_> = windows.iter().map(|names| paths(names)).collect();
                let windows = if own || several { windows } else { Vec::new() };
                assert_eq!(parts(&group), windows, "{row}");
                assert_eq!(group.tabs, new == "tab", "{row}");
            }
        }
    }

    /// pointer events in the timing log. With the Hand, a press, three moves and
    /// a release over the page, ten moves with no button, then a press: five lines for the
    /// drag, then the last press's with `moves` 10; only the moves carry `a` (the pan each
    /// made); every `handler_ms` at least 0, the moves' over 0.
    #[test]
    fn pointer_events_of_a_drag_are_logged() {
        use std::sync::Arc;

        use ifpdf_view_commands::{
            Button, Invocation, Mods, PointerEvent, PointerKind, Registrar, SurfacePoint,
            ViewExtension,
        };
        use serde_json::json;

        use super::{Input, OpenFrom, Shell};
        use crate::view::tests::{File, Stub, three_pages};

        let file = File::new("pointer-log", &three_pages());
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
            .expect("the shell starts");
        let window = shell.open_window();
        shell.input(
            window,
            Input::Area {
                width: 800.0,
                height: 600.0,
                scale: 1.0,
            },
        );
        shell.open_path(window, file.path(), OpenFrom::CommandLine);
        shell.settle();
        shell.run(
            window,
            Invocation {
                id: "view.zoom.set".to_string(),
                settings: json!({ "scale": 4.0 }),
            },
        );
        shell.run(
            window,
            Invocation {
                id: "tool.pick".to_string(),
                settings: json!({ "id": "view.hand" }),
            },
        );
        shell.settle();
        assert_eq!(shell.session().tool(window), Some("view.hand"));
        let send = |shell: &mut Shell, kind, button, x: f64| {
            let event = PointerEvent {
                kind,
                button,
                mods: Mods::default(),
                surface: SurfacePoint { x, y: 300.0 },
                page: None,
            };
            shell.input(window, Input::Pointer(event));
        };
        let primary = Some(Button::Primary);
        send(&mut shell, PointerKind::Down, primary, 400.0);
        for step in 1..=3 {
            send(
                &mut shell,
                PointerKind::Move,
                None,
                400.0 - 20.0 * f64::from(step),
            );
        }
        send(&mut shell, PointerKind::Up, primary, 340.0);
        for step in 0..10 {
            send(&mut shell, PointerKind::Move, None, 300.0 + f64::from(step));
        }
        send(&mut shell, PointerKind::Down, primary, 310.0);
        let lines: Vec<_> = shell
            .session()
            .timing()
            .events()
            .into_iter()
            .filter(|event| event.name == "pointer")
            .collect();
        let kinds: Vec<&str> = lines.iter().filter_map(|e| e.text("kind")).collect();
        assert_eq!(kinds, ["down", "move", "move", "move", "up", "down"]);
        for (line, kind) in lines.iter().zip(&kinds) {
            assert_eq!(line.get("a").is_some(), *kind == "move", "{line:?}");
            let handler = line.ms("handler_ms").expect("handler_ms");
            assert!(handler >= 0.0, "{line:?}");
            if *kind == "move" {
                assert!(handler > 0.0, "{line:?}");
            }
        }
        assert_eq!(lines[5].int("moves"), Some(10));
        assert!(lines[..5].iter().all(|line| line.get("moves").is_none()));
    }

    /// the zoom field's data on the stub: at a display scale of 2 (the rows past the
    /// zoom limit left out, the text the status line's), the marks after Natural Size and
    /// after a row's pick; a new window at scale 1 with no document.
    #[test]
    fn the_zoom_field_data() {
        use std::sync::Arc;

        use ifpdf_view_commands::{
            Invocation, Language, Registrar, TextKey, ViewExtension, ZOOM_FIT, ZOOM_NATURAL,
            ZOOM_PIXELS,
        };

        use super::{Input, OpenFrom, Shell, ZoomShown};
        use crate::menu::{Item, Platform};
        use crate::view::tests::{File, Stub, three_pages};

        let file = File::new("zoom-data", &three_pages());
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
            .expect("the shell starts");
        let title = |shell: &Shell, id: ifpdf_view_commands::CommandId| {
            shell
                .texts()
                .get(&Language::ENGLISH, &TextKey::command_title(id), &[])
                .expect("the title exists")
        };
        let modes = [ZOOM_FIT, ZOOM_NATURAL, ZOOM_PIXELS].map(|id| title(&shell, id));
        // The list's titles, "-" for the separator, and the checked rows' titles.
        let rows = |zoom: &ZoomShown| -> Vec<String> {
            zoom.list
                .iter()
                .map(|item| match item {
                    Item::Run { title, .. } => title.clone(),
                    _ => "-".to_string(),
                })
                .collect()
        };
        let checked = |zoom: &ZoomShown| -> Vec<String> {
            zoom.list
                .iter()
                .filter_map(|item| match item {
                    Item::Run {
                        title,
                        checked: Some(true),
                        ..
                    } => Some(title.clone()),
                    _ => None,
                })
                .collect()
        };
        let window = shell.open_window();
        shell.input(
            window,
            Input::Area {
                width: 800.0,
                height: 600.0,
                scale: 2.0,
            },
        );
        shell.open_path(window, file.path(), OpenFrom::CommandLine);
        shell.settle();
        let zoom = shell.frame(window, Platform::Linux).zoom;
        let status = shell.shown(window).status;
        assert_eq!(
            status.split("   ").nth(1),
            Some(zoom.text.as_str()),
            "the field's text is the status line's zoom part: {status}"
        );
        let list = rows(&zoom);
        assert_eq!(list[..4], [&modes[..], &["-".to_string()]].concat());
        assert_eq!(list.len(), 4 + 8, "eight percentages at scale 2: {list:?}");
        assert_eq!(list.last().map(String::as_str), Some("3200 %"));
        assert_eq!(checked(&zoom), [modes[0].clone()]);

        shell.run(window, Invocation::bare(ZOOM_NATURAL.as_str()));
        shell.settle();
        let zoom = shell.frame(window, Platform::Linux).zoom;
        assert_eq!(zoom.text, "100 %");
        assert_eq!(
            checked(&zoom),
            [modes[1].clone()],
            "Natural Size, not 100 %"
        );

        let four = zoom
            .list
            .iter()
            .find_map(|item| match item {
                Item::Run { title, run, .. } if title == "400 %" => Some(run.clone()),
                _ => None,
            })
            .expect("a 400 % row");
        shell.run(window, four);
        shell.settle();
        let zoom = shell.frame(window, Platform::Linux).zoom;
        assert_eq!(zoom.text, "400 %");
        assert_eq!(checked(&zoom), ["400 %"]);

        let other = shell.open_window();
        let zoom = shell.frame(other, Platform::Linux).zoom;
        assert_eq!(zoom.text, "");
        let list = rows(&zoom);
        assert_eq!(list[..4], [&modes[..], &["-".to_string()]].concat());
        assert_eq!(list.len(), 4 + 9, "nine percentages at scale 1: {list:?}");
        assert_eq!(checked(&zoom), [modes[0].clone()]);
    }

    use std::sync::Arc;

    use ifpdf_view_commands::{
        Button, Chord, Invocation, Key, KeyEvent, Mods, NavigatorAct, PointerEvent, PointerKind,
        Registrar, Shape, SurfacePoint, ViewExtension, WindowId,
    };
    use ifpdf_view_document::Document;
    use ifpdf_view_drawing::{
        Composite, DrawError, OwnColor, PlatesRequest, Render, ShownInks, Tile, WideColor,
    };
    use serde_json::{Value, json};

    use super::{Input, OpenFrom, Shell, Turn};
    use crate::view::tests::{File, Stub, three_pages};

    /// a file refused over a document has no line "page on screen", for the page on the screen
    /// is the other's; the next good file has its own.
    #[test]
    fn a_refused_file_is_on_no_screen() {
        /// What the log's lines "page on screen" name.
        #[derive(Clone, Default)]
        struct OnScreen(Arc<std::sync::Mutex<Vec<String>>>);
        impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for OnScreen {
            fn on_event(
                &self,
                event: &tracing::Event<'_>,
                _: tracing_subscriber::layer::Context<'_, S>,
            ) {
                #[derive(Default)]
                struct Line(String, String);
                impl tracing::field::Visit for Line {
                    fn record_debug(
                        &mut self,
                        field: &tracing::field::Field,
                        value: &dyn std::fmt::Debug,
                    ) {
                        match field.name() {
                            "message" => self.0 = format!("{value:?}"),
                            "file" => self.1 = format!("{value:?}"),
                            _ => {}
                        }
                    }
                }
                let mut line = Line::default();
                event.record(&mut line);
                if line.0 == "page on screen" {
                    self.0.lock().expect("the lines").push(line.1);
                }
            }
        }

        // A second one alive: with one alone, tracing asks the thread that comes to a line first who
        // listens to it, here also one of another test, and keeps the answer (tracing-core 0.1.37,
        // `callsite.rs`, `has_just_one`).
        let _second = tracing::Dispatch::new(tracing_subscriber::registry());
        let lines = OnScreen::default();
        let below = tracing_subscriber::registry();
        let subscriber = tracing_subscriber::layer::SubscriberExt::with(below, lines.clone());
        let [good, broken, next] = [
            ("screen-good", three_pages()),
            ("screen-broken", b"no PDF".to_vec()),
            ("screen-next", three_pages()),
        ]
        .map(|(name, bytes)| File::new(name, &bytes));
        tracing::subscriber::with_default(subscriber, || {
            let mut registrar = Registrar::new();
            registrar.add(&ViewExtension).expect("View's extension");
            let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
                .expect("the shell starts");
            let window = shell.open_window();
            shell.session.set_area(window, 520.0, 520.0, 1.0);
            for file in [&good, &broken, &next] {
                shell.open_path(window, file.path(), OpenFrom::Drop);
                shell.settle();
            }
        });
        let name = |file: &File| {
            file.path()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        };
        let said = lines.0.lock().expect("the lines").clone();
        assert_eq!(said, [name(&good), name(&next)]);
    }

    /// a file dialog's answer after its window was closed. The application's command runs in
    /// the window left; a document's does not, and that window names the file.
    #[test]
    fn a_dialogs_answer_outlives_its_window() {
        let mut registrar = Registrar::new();
        registrar.add(&ViewExtension).expect("View's extension");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
            .expect("the shell starts");
        let (asked, left) = (shell.open_window(), shell.open_window());
        let given =
            json!({ "row": { "command": "view.turn.clockwise" }, "keys": "Primary+Shift+F7" });
        let given = Invocation {
            id: "app.keys.give".to_string(),
            settings: given,
        };
        shell.run(asked, given);
        shell.close_window(asked);
        shell.ran.clear();
        let folder = std::env::temp_dir().join(format!(
            "ifpdf-view-shell-dialog-left-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&folder).expect("a folder");
        let answer = |id: &str, name: &str| Invocation {
            id: id.to_string(),
            settings: json!({ "path": folder.join(name) }),
        };

        let message = |shell: &Shell| shell.session().view(left).unwrap().message().cloned();
        let keys = answer("app.keys.export", "keys.json");
        shell.run_left(left, keys.clone(), "path");
        assert_eq!(std::mem::take(&mut shell.ran), [keys]);
        shell.settle();
        assert_eq!(message(&shell), None);

        shell.run_left(left, answer("log.report", "report.zip"), "path");
        shell.settle();
        assert_eq!(shell.ran, []);
        let closed = ifpdf_view_commands::Error::new("window.closed").arg("name", "report.zip");
        assert_eq!(message(&shell), Some(closed));
        let written = std::fs::read_dir(&folder).expect("the folder").count();
        std::fs::remove_dir_all(&folder).expect("the folder goes");
        assert_eq!(written, 1, "the keys' file alone");
    }

    /// A shell with the three pages open in a window of 800 × 600 at display scale 1.
    fn real_size_shell(
        name: &str,
    ) -> (
        Shell,
        ifpdf_view_commands::WindowId,
        crate::view::tests::File,
    ) {
        use std::sync::Arc;

        use ifpdf_view_commands::{Registrar, ViewExtension};

        use super::{Input, OpenFrom};
        use crate::view::tests::{File, Stub, three_pages};

        let file = File::new(name, &three_pages());
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
            .expect("the shell starts");
        let window = shell.open_window();
        let area = Input::Area {
            width: 800.0,
            height: 600.0,
            scale: 1.0,
        };
        shell.input(window, area);
        shell.open_path(window, file.path(), OpenFrom::CommandLine);
        shell.settle();
        (shell, window, file)
    }





    #[test]
    fn the_same_files_again() {
        use ifpdf_view_commands::Invocation;
        use ifpdf_view_commands::reopen::Reopen;
        use serde_json::json;

        use super::{Input, OpenFrom};

        let area = || Input::Area {
            width: 800.0,
            height: 600.0,
            scale: 1.0,
        };
        let look = |shell: &Shell, window| {
            let view = shell.session().view(window).expect("a view");
            let middle = view.page_point([400.0, 300.0]).expect("a page");
            (
                view.document_name().map(str::to_string),
                view.page(),
                view.orientation(),
                view.scale(),
                middle.map(|at| (at * 100.0).round()),
            )
        };
        let (mut shell, back, one) = real_size_shell("again-one");
        let two = crate::view::tests::File::new("again-two", &crate::view::tests::three_pages());
        let [middle, front] = [(); 2].map(|()| {
            let window = shell.open_window();
            shell.input(window, area());
            shell.open_path(window, two.path(), OpenFrom::CommandLine);
            shell.settle();
            window
        });
        let empty = shell.open_window();
        for (id, settings) in [
            ("view.page.next", json!({})),
            ("view.turn.clockwise", json!({})),
            ("view.zoom.set", json!({ "percent": 300.0 })),
        ] {
            let id = id.to_string();
            shell
                .try_run(front, Invocation { id, settings })
                .expect("runs");
        }
        shell.session.pan(front, -37.0, 21.0);
        for window in [back, middle, front, empty] {
            shell.set_front(window);
        }
        let kept = shell.session().windows_to_reopen(1000);
        let folder = std::env::temp_dir().join(format!("ifpdf-view-again-{}", std::process::id()));
        kept.write(&folder).expect("written");
        let read = Reopen::claim(&folder, 1001).expect("read");
        std::fs::remove_dir_all(&folder).ok();
        assert_eq!(read, kept);
        let looks = [back, middle, front].map(|window| look(&shell, window));
        assert_ne!(looks[1].1, looks[2].1, "two different places in one file");

        let again = || {
            let again = read.clone().again(std::path::Path::is_file);
            let (mut shell, window, _file) = real_size_shell("again-start");
            shell.close_window(window);
            let windows = again.windows.iter().map(|_| shell.open_window());
            let windows: Vec<_> = windows.collect();
            for window in &windows {
                shell.input(*window, area());
            }
            // the windows that come back take their files whatever the setting says.
            let id = "app.files.new".to_string();
            let settings = json!({ "in": "window" });
            shell.run(windows[0], Invocation { id, settings });
            shell.reopen(&windows, &again);
            shell.settle();
            let view = |window| shell.session().view(window).expect("a view");
            let shown = windows.iter().filter(|w| view(**w).document().is_some());
            let looks: Vec<_> = shown.map(|window| look(&shell, *window)).collect();
            let told = windows
                .iter()
                .map(|window| view(*window).message().cloned());
            (looks, told.collect::<Vec<_>>())
        };
        let gone = |files: &[&crate::view::tests::File]| {
            let names = files.iter().map(|file| {
                let name = file.path().file_name().expect("a name");
                name.to_string_lossy().into_owned()
            });
            let names = names.collect::<Vec<_>>().join(", ");
            Some(ifpdf_view_commands::Error::new("reopen.gone").arg("files", names))
        };
        assert_eq!(again(), (looks.to_vec(), vec![None; 3]));
        std::fs::remove_file(one.path()).expect("deleted");
        assert_eq!(again(), (looks[1..].to_vec(), vec![None, gone(&[&one])]));
        std::fs::remove_file(two.path()).expect("deleted");
        assert_eq!(again(), (Vec::new(), vec![gone(&[&two, &one])]));
    }

    /// the tabs of a window come back in one window, in their
    /// order, the one shown then shown, whether the windows were written as they stood or as one
    /// closed after the update's command was copied; without the file of one, the others; from a
    /// list of a program without tabs each in a window of its own.
    #[test]
    fn the_same_tabs_again() {
        use ifpdf_view_commands::reopen::Reopen;

        use crate::view::tests::{File, three_pages};

        let (mut shell, alone, _one) = real_size_shell("tabs-one");
        let files = ["tabs-a", "tabs-b", "tabs-c"].map(|name| File::new(name, &three_pages()));
        let first = shell.open_window();
        let mut tabs = vec![first];
        for _ in 1..3 {
            let last = tabs[tabs.len() - 1];
            tabs.push(shell.session.open_tab(last));
        }
        for (tab, file) in tabs.iter().zip(&files) {
            shell.open_path(*tab, file.path(), super::OpenFrom::CommandLine);
        }
        shell.settle();
        shell.session.turn(tabs[1]);
        shell.refreshed();
        shell.settle();
        shell.set_front(tabs[1]);

        /// Each window of the start: the names of its tabs, and of the one shown.
        type Rows = Vec<(Vec<String>, String)>;
        let rows = |kept: &Reopen| -> Rows {
            let again = kept.clone().again(std::path::Path::is_file);
            let (mut shell, window, _file) = real_size_shell("tabs-start");
            shell.close_window(window);
            let windows: Vec<_> = again.rows().iter().map(|_| shell.open_window()).collect();
            shell.reopen(&windows, &again);
            shell.refreshed();
            shell.settle();
            let session = shell.session();
            let name = |tab: &ifpdf_view_commands::WindowId| {
                let view = session.view(*tab).expect("a view");
                view.document_name().expect("a document").to_string()
            };
            let of = |window: &ifpdf_view_commands::WindowId| {
                let shown = session.shown_tab(*window).expect("a tab");
                let tabs = session.tabs(*window).iter().map(name).collect();
                (tabs, name(&shown))
            };
            windows.iter().map(of).collect()
        };
        let name = |path: &std::path::Path| {
            let name = path.file_name().expect("a name");
            name.to_string_lossy().into_owned()
        };
        let [a, b, c] = files.each_ref().map(|file| name(file.path()));
        let one = shell
            .session()
            .view(alone)
            .and_then(|view| view.document_name());
        let one = one.expect("a document").to_string();

        let kept = shell.session().windows_to_reopen(1);
        let written = serde_json::to_value(&kept).expect("written");
        let kept: Reopen = serde_json::from_value(written.clone()).expect("read");
        let three = (vec![a.clone(), b.clone(), c.clone()], b.clone());
        let whole = [(vec![one.clone()], one.clone()), three.clone()];
        assert_eq!(rows(&kept), whole);

        // an empty tab does not come back, shown or not; the document last in front is shown.
        shell.run(tabs[1], Invocation::bare("window.tab.new"));
        let empty = shell.session.shown_tab(tabs[1]).expect("a tab");
        assert!(shell.is_new_tab(empty));
        shell.set_front(empty);
        assert_eq!(rows(&shell.session().windows_to_reopen(1)), whole);
        shell.session.turn(tabs[1]);
        shell.set_front(tabs[1]);
        assert_eq!(rows(&shell.session().windows_to_reopen(1)), whole);
        shell.close_window(empty);

        // The list of a program without tabs.
        let mut older = written;
        for window in older["windows"].as_array_mut().expect("windows") {
            window.as_object_mut().expect("a window").remove("tab");
        }
        let older: Reopen = serde_json::from_value(older).expect("read");
        let own = |name: &String| (vec![name.clone()], name.clone());
        let mut windows = rows(&older);
        windows.sort();
        let mut meant = [&one, &a, &b, &c].map(own);
        meant.sort();
        assert_eq!(windows, meant);

        // The window of three closes once the command was copied.
        shell.update_command_copied();
        shell.close_row(tabs[0]);
        let closed = shell.session.take_closed(1).expect("a list");
        assert_eq!(rows(&closed), [three]);

        std::fs::remove_file(files[0].path()).expect("deleted");
        let left = [whole[0].clone(), (vec![b.clone(), c], b)];
        assert_eq!(rows(&kept), left, "without the first");
    }


    fn display(wide: bool) -> ifpdf_view_commands::Display {
        let (name, logical, reported) = if wide {
            ("Wide", [5120.0, 1440.0], [1204.1, 338.7])
        } else {
            ("Built-in", [1496.0, 967.0], [345.4, 223.3])
        };
        ifpdf_view_commands::Display {
            name: name.to_string(),
            logical,
            reported: Some(reported),
            model: None,
        }
    }

    /// a page of 50 m in a window. Defects: "0 %"; a point in a Russian text.
    #[test]
    fn a_percent_under_one_is_told_with_a_digit() {
        let mut registrar = Registrar::new();
        (registrar.add(&ifpdf_view_commands::ViewExtension)).expect("View's extension registers");
        let russian = ifpdf_view_commands::Language::RUSSIAN;
        let text = super::zoom_text(registrar.text_tables(), &russian, 0.48);
        assert_eq!(text, "0,5 %");
    }

    /// every place that shows the zoom says the percent of the real size, a row
    /// and a typed percent go as percents, 100 % is Natural Size, and a move across displays lays
    /// the view out once.
    #[test]
    fn the_percent_is_of_the_real_size() {
        use ifpdf_view_commands::timing::Value;
        use ifpdf_view_commands::{
            Content, Invocation, NAVIGATOR, PanelView, Text, ZOOM_NATURAL, ZOOM_SET, Zoom,
        };
        use serde_json::json;

        use crate::menu::{Item, Platform};

        let (mut shell, window, _file) = real_size_shell("real-size");
        shell.set_display(window, Some(display(true)));
        shell.run(window, Invocation::bare(ZOOM_NATURAL.as_str()));
        shell.settle();
        let scale = |shell: &Shell| shell.session().view(window).expect("a view").scale();
        assert!((scale(&shell) - 1.5).abs() < 1e-3, "{}", scale(&shell));
        let navigator = |shell: &Shell| {
            let registrar = shell.registrar();
            let mut panels = registrar.panels();
            let (_, panel) = panels
                .find(|(_, panel)| panel.spec().id == NAVIGATOR)
                .expect("the navigator");
            let cx = PanelView::new(shell.session(), window);
            match panel.content(&cx) {
                Content::List(items) => match items.last() {
                    Some(Content::Own(own)) => match ifpdf_view_commands::ViewKind::of(own) {
                        Some(ifpdf_view_commands::ViewKind::ZoomRow {
                            text: Text::Message { args, .. },
                            ..
                        }) => args[0].1.clone(),
                        other => panic!("a zoom row: {other:?}"),
                    },
                    other => panic!("a zoom row: {other:?}"),
                },
                other => panic!("a list: {other:?}"),
            }
        };
        let zoom = shell.frame(window, Platform::Linux).zoom;
        let status = shell.shown(window).status;
        assert_eq!(status.split("   ").nth(1), Some("100 %"), "{status}");
        assert_eq!(zoom.text, "100 %");
        assert_eq!(navigator(&shell), "100");
        let row = shell
            .session()
            .timing()
            .last(window)
            .expect("an action row");
        assert_eq!(row.zoom.round(), 100.0, "the Timing panel's row");
        let events = shell.session().timing().events();
        let last = events.iter().rev().find(|event| event.name == "view");
        let zoom_of = |event: &ifpdf_view_commands::timing::Event| match event.get("zoom") {
            Some(Value::Num(zoom)) => *zoom,
            other => panic!("a zoom: {other:?}"),
        };
        assert_eq!(zoom_of(last.expect("a view event")).round(), 100.0);

        let row = |zoom: &super::ZoomShown, title: &str| {
            zoom.list.iter().find_map(|item| match item {
                Item::Run { title: t, run, .. } if t == title => Some(run.clone()),
                _ => None,
            })
        };
        let two = row(&zoom, "200 %").expect("a 200 % row");
        assert_eq!(two.settings, json!({ "percent": 200.0 }));
        shell.run(window, two);
        shell.settle();
        assert!((scale(&shell) - 3.0).abs() < 1e-3, "{}", scale(&shell));
        let set = |percent: f64| Invocation {
            id: ZOOM_SET.as_str().to_string(),
            settings: json!({ "percent": percent }),
        };
        shell.run(window, set(50.0));
        shell.settle();
        assert!((scale(&shell) - 0.75).abs() < 1e-3, "{}", scale(&shell));
        shell.run(window, set(100.0));
        shell.settle();
        let view = shell.session().view(window).expect("a view");
        assert_eq!(view.zoom(), Zoom::Natural(None));

        let areas = |shell: &Shell| {
            let events = shell.session().timing().events();
            events.iter().filter(|event| event.name == "area").count()
        };
        let before = areas(&shell);
        shell.set_place(window, 800.0, 600.0, 2.0, Some(display(false)));
        shell.settle();
        assert_eq!(areas(&shell), before + 1, "one layout");
        let natural = 1496.0 * 25.4 / 345.4 / 72.0;
        assert!((scale(&shell) - natural).abs() < 1e-9, "{}", scale(&shell));
        assert_eq!(shell.frame(window, Platform::Linux).zoom.text, "100 %");
        let three = Invocation {
            id: ZOOM_SET.as_str().to_string(),
            settings: json!({ "scale": 3.0 }),
        };
        shell.run(window, three);
        shell.settle();
        let zoom = shell.frame(window, Platform::Linux).zoom;
        assert_eq!(zoom.text, "196 %");
        assert!(row(&zoom, "1600 %").is_some(), "level 48.9");
        assert!(row(&zoom, "3200 %").is_none(), "level 97.8");
    }

    /// "Display size unknown" after the zoom part for a display reported without
    /// a usable size, and only then.
    #[test]
    fn the_display_size_unknown_is_said() {
        let (mut shell, window, _file) = real_size_shell("size-unknown");
        let word = "Display size unknown";
        assert!(!shell.shown(window).status.contains(word), "no display");
        let unsized_display = ifpdf_view_commands::Display {
            reported: None,
            ..display(true)
        };
        shell.set_display(window, Some(unsized_display.clone()));
        let status = shell.shown(window).status;
        let parts: Vec<&str> = status.split("   ").collect();
        assert_eq!(parts.get(2), Some(&word), "after the zoom part: {status}");
        shell.set_display(window, None);
        assert!(!shell.shown(window).status.contains(word), "none reported");
        let size =
            serde_json::json!({ "display": unsized_display, "drawn": 100.0, "length": 98.0 });
        shell.set_display(window, Some(unsized_display));
        let run = ifpdf_view_commands::Invocation {
            id: ifpdf_view_commands::APP_DISPLAY_SIZE.as_str().to_string(),
            settings: size,
        };
        shell.run(window, run);
        assert!(!shell.shown(window).status.contains(word), "a width kept");
        let view = shell.session().view(window).expect("a view");
        assert_eq!(
            view.measure(),
            Some(ifpdf_view_commands::display::Measure::Ruler)
        );
    }

    /// the display's profile stands right after the preview, and
    /// the ignored profiles of the file right after the page number: both are
    /// yellow, each a range of its own, and what stands between them is not. Defect: a warning turns
    /// white beside the other, or the page's zoom yellow between them.
    #[test]
    fn the_yellow_parts_are_ranges_of_their_own() {
        use ifpdf_view_commands::display::{Converts, DisplayColor, DisplayProfile};
        use ifpdf_view_drawing::EngineRender;
        let pdf = ifpdf_view_document::testing::two_profiles_pdf();
        let file = File::new("two-yellow", &pdf);
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(EngineRender), None, None)
            .expect("the shell starts");
        let window = shell.open_window();
        let area = Input::Area {
            width: 600.0,
            height: 400.0,
            scale: 1.0,
        };
        shell.input(window, area);
        shell.open_path(window, file.path(), OpenFrom::CommandLine);
        shell.settle();
        let run = |shell: &mut Shell, on: bool| {
            let id = "profiles.used".to_string();
            let settings = json!({ "on": on });
            shell.run(window, Invocation { id, settings });
            shell.settle();
        };
        let yellow = |shell: &Shell| {
            let shown = shell.shown(window);
            let parts = shown.status_warning.iter();
            let parts: Vec<_> = parts
                .map(|part| shown.status[part.clone()].to_string())
                .collect();
            (parts, shown.status)
        };
        let color = |converts| DisplayColor {
            converts,
            profile: Some(DisplayProfile {
                name: "DELL U2412M".to_string(),
                made: false,
            }),
            applied: false,
            among: None,
            beside: Vec::new(),
        };
        const UNUSED: &str = "Display profile not applied: DELL U2412M";
        const IGNORED: &str = "Embedded CMYK profiles ignored";

        run(&mut shell, false);
        assert_eq!(yellow(&shell).0, [IGNORED], "no answer yet");
        shell.set_color(window, Some(color(Converts::Nobody)));
        let (parts, status) = yellow(&shell);
        assert_eq!(parts, [IGNORED, UNUSED]);
        let start = ["Page 1 of 5", IGNORED].join(super::BETWEEN);
        assert!(status.starts_with(&start), "{status}");
        run(&mut shell, true);
        assert_eq!(yellow(&shell).0, [UNUSED]);
        shell.set_color(window, Some(color(Converts::System { hdr: false })));
        let (parts, status) = yellow(&shell);
        assert!(parts.is_empty(), "an applied profile is no warning");
        let line = [
            "sRGB preview by the output intent",
            "Display profile: DELL U2412M",
        ]
        .join(super::BETWEEN);
        assert!(status.contains(&line), "{status}");
    }




    #[test]
    fn the_given_profile_is_a_yellow_part() {
        use ifpdf_view_document::testing::{cmyk_profile, fields_for_pdf};
        use ifpdf_view_drawing::{PaintNames, testing::paint_names};
        use ifpdf_view_extension as wire;

        /// Gives its profile, or takes it back where it is none; leaves the paints out of page 1 of
        /// the document it is told, or none.
        struct Giver(PaintNames);
        impl wire::Guest for Giver {
            fn declare(&self) -> wire::Declaration {
                wire::Declaration {
                    about: wire::About {
                        id: "giver".to_string(),
                        name: "giver-name".to_string(),
                        ..Default::default()
                    },
                    commands: vec![wire::CommandDecl {
                        id: "giver.give".to_string(),
                        settings: json!({
                            "type": "object",
                            "properties": { "on": {}, "hides": {}, "document": {} },
                        }),
                        output: json!({ "type": "object" }),
                        ..Default::default()
                    }],
                    texts: vec![wire::TextTable {
                        language: "en".to_string(),
                        ftl: "giver-name = Giver\ncommand-giver-give = Give\n    .description = Gives.\n"
                            .to_string(),
                    }],
                    ..Default::default()
                }
            }

            fn handle(
                &mut self,
                _: &mut dyn wire::Reach,
                request: wire::Request,
            ) -> Result<wire::Response, wire::Failure> {
                let wire::Request::Run { settings, .. } = request else {
                    return Ok(wire::Response::Done);
                };
                let given = (settings["on"] == json!(true)).then(|| wire::ProfileFile {
                    name: "Press 7, coated".to_string(),
                    icc: cmyk_profile("Press").into(),
                });
                let hides = settings["hides"] == json!(true);
                let effect = match settings["document"].as_u64() {
                    Some(document) => wire::Effect::LeftOut {
                        document,
                        page: 1,
                        paints: hides.then(|| wire::Native::new(self.0.clone())),
                    },
                    None => wire::Effect::SimulationProfile { given },
                };
                Ok(wire::Response::Ran {
                    output: json!({}),
                    effects: vec![effect],
                })
            }
        }

        let (own, object) = (cmyk_profile("Shop CMYK"), cmyk_profile("Object"));
        for (intent, line) in [
            (
                Some(own.as_slice()),
                "Simulation profile: Press 7, coated in place of the output intent",
            ),
            (
                None,
                "Simulation profile: Press 7, coated in place of ISO Coated v2 (built-in)",
            ),
        ] {
            let field: &[&str] = &["/P0 cs 0.2 0.4 0.6 0.1 sc"];
            let pdf = fields_for_pdf(intent, &[(&object, "")], &[field]);
            let document = ifpdf_view_document::Document::open(pdf.clone()).expect("it opens");
            let names: PaintNames = paint_names(&document, 1).into_iter().collect();
            let file = File::new("given-profile", &pdf);
            let mut registrar = Registrar::new();
            registrar
                .add(&ViewExtension)
                .expect("View's extension registers");
            registrar
                .guest_module(Arc::new(move || Box::new(Giver(names.clone()))))
                .expect("the giver registers");
            let render = Arc::new(ifpdf_view_drawing::EngineRender);
            let mut shell =
                Shell::new("ifPDF View", registrar, render, None, None).expect("the shell starts");
            let window = shell.open_window();
            let area = Input::Area {
                width: 600.0,
                height: 400.0,
                scale: 1.0,
            };
            shell.input(window, area);
            shell.open_path(window, file.path(), OpenFrom::CommandLine);
            shell.settle();
            let yellow = |shell: &mut Shell, id: &str, on: bool| {
                let (id, settings) = (id.to_string(), json!({ "on": on }));
                shell.run(window, Invocation { id, settings });
                shell.settle();
                let shown = shell.shown(window);
                let parts = shown.status_warning.iter();
                let parts: Vec<_> = parts
                    .map(|part| shown.status[part.clone()].to_string())
                    .collect();
                (parts, shown.status)
            };
            let built_in = "Simulation profile: ISO Coated v2 (built-in)";
            let stands = |status: &str| status.split(super::BETWEEN).any(|part| part == built_in);
            let (parts, status) = yellow(&mut shell, "giver.give", true);
            assert_eq!(parts, [line]);
            let start = ["Page 1 of 1", line].join(super::BETWEEN);
            assert!(status.starts_with(&start) && !stands(&status), "{status}");
            let ignored = "Embedded CMYK profiles ignored";
            let (parts, status) = yellow(&mut shell, "profiles.used", false);
            assert_eq!(parts, [line, ignored]);
            assert!(status.starts_with(&[&start, ignored].join(super::BETWEEN)));
            assert_eq!(yellow(&mut shell, "profiles.used", true).0, [line]);
            // Taken back: the built-in profile of a file with none is told in plain words, at its place.
            let (parts, status) = yellow(&mut shell, "giver.give", false);
            assert!(parts.is_empty());
            let after = ["sRGB preview", built_in].join(super::BETWEEN);
            assert_eq!(stands(&status), intent.is_none(), "{status}");
            assert_eq!(status.contains(&after), intent.is_none(), "{status}");

            // Another file, of three pages: a set stands whatever it names.
            let pages = File::new("hidden-part", &three_pages());
            shell.open_path(window, pages.path(), OpenFrom::CommandLine);
            shell.settle();
            let view = shell.session().view(window).expect("the window");
            let document = view.document().expect("a document").0;
            let mut told = |id: &str, settings: Value| {
                let id = id.to_string();
                shell.run(window, Invocation { id, settings });
                shell.settle();
                let shown = shell.shown(window);
                assert!(shown.status_warning.is_empty());
                shown.status.contains("Part of the page is hidden")
            };
            assert!(told(
                "giver.give",
                json!({ "document": document, "hides": true })
            ));
            assert!(!told("view.page.go", json!({ "page": 2 })));
            assert!(told("view.page.go", json!({ "page": 1 })));
            assert!(!told("giver.give", json!({ "document": document })));
        }
    }

    /// the status bar tells a save that succeeded by the file's name, without a document
    /// and with one, until the next command of the person's: a row under the pointer runs none. A
    /// command between a failed save and the next one leaves the failure to be taken back.
    #[test]
    fn the_status_tells_a_save() {
        let file = File::new("152-save", &three_pages());
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
            .expect("the shell starts");
        let window = shell.open_window();
        let log = |name: &str| {
            let name = format!("152-{name}-{}.jsonl", std::process::id());
            (std::env::temp_dir().join(&name), format!("Saved: {name}"))
        };
        let save = |shell: &mut Shell, to: &std::path::Path| {
            let settings = json!({ "path": to.to_str().expect("a path of Unicode") });
            let id = "log.save".to_string();
            shell.run(window, Invocation { id, settings });
            while shell.session().saving() {
                std::thread::sleep(std::time::Duration::from_millis(1));
                shell.poll();
            }
        };
        let zoom = || Invocation {
            id: "view.zoom.set".to_string(),
            settings: json!({ "scale": 2.0 }),
        };
        let part = |shell: &Shell, at: usize| {
            let status = shell.shown(window).status;
            status.split("   ").nth(at).unwrap_or_default().to_string()
        };

        let (path, word) = log("without");
        save(&mut shell, &path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(part(&shell, 0), word, "without a document");

        shell.open_path(window, file.path(), OpenFrom::CommandLine);
        shell.settle();
        save(&mut shell, file.path());
        let shown = shell.shown(window);
        assert!(!shown.message.is_empty(), "the open file is refused");
        assert!(!shown.status.contains("Saved"), "{}", shown.status);
        shell.input(window, Input::Run(zoom()));
        let (path, word) = log("with");
        save(&mut shell, &path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(shell.shown(window).message, "", "the failure taken back");
        assert_eq!(part(&shell, 1), word, "with a document, after the page");
        shell.input(window, Input::Hover(zoom()));
        assert_eq!(part(&shell, 1), word, "under the pointer");
        shell.input(window, Input::Run(zoom()));
        let status = shell.shown(window).status;
        assert!(!status.contains("Saved"), "after a command: {status}");
    }

    /// The stub, drawing at the k of `.0` where it is asked a higher one, as the engine does past a
    /// limit.
    struct Lower(std::sync::atomic::AtomicU8);

    impl Render for Lower {
        fn plates(&self, d: &Document, r: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
            let max_k = r
                .max_k
                .min(self.0.load(std::sync::atomic::Ordering::SeqCst));
            Stub.plates(d, &PlatesRequest { max_k, ..r.clone() })
        }

        fn composite(
            &self,
            d: &Document,
            t: &Tile,
            s: &ShownInks,
        ) -> Result<Composite<u16>, DrawError> {
            Stub.composite(d, t, s)
        }

        fn tints(&self, d: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
            Stub.tints(d, equivalent)
        }

        fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
            Stub.from_lab(lab)
        }

        fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
            Stub.to_lab(color)
        }

        fn size(&self, d: &Document, page: usize) -> Result<[f64; 2], DrawError> {
            Stub.size(d, page)
        }

        fn raster(&self, d: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
            Stub.raster(d, page, ppi)
        }
    }

    /// A shell over `render` with the file `bytes` open in a window.
    fn opened(
        name: &str,
        render: Arc<dyn Render>,
        bytes: &[u8],
    ) -> (Shell, ifpdf_view_commands::WindowId, File) {
        let file = File::new(name, bytes);
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let mut shell =
            Shell::new("ifPDF View", registrar, render, None, None).expect("the shell starts");
        let window = shell.open_window();
        let area = Input::Area {
            width: 800.0,
            height: 600.0,
            scale: 1.0,
        };
        shell.input(window, area);
        shell.open_path(window, file.path(), OpenFrom::CommandLine);
        shell.settle();
        (shell, window, file)
    }

    fn run(
        shell: &mut Shell,
        window: ifpdf_view_commands::WindowId,
        id: &str,
        settings: serde_json::Value,
    ) {
        let id = id.to_string();
        shell.run(window, Invocation { id, settings });
        shell.settle();
    }

    /// the smoothing in effect, where the engine lowered it, is
    /// said right after the zoom, each k in its own words. Defects: the part never said; the two
    /// texts swapped.
    #[test]
    fn the_status_says_a_lowered_smoothing() {
        let lower = Arc::new(Lower(std::sync::atomic::AtomicU8::new(4)));
        let (mut shell, window, _file) = opened("264-smoothing", lower.clone(), &three_pages());
        run(
            &mut shell,
            window,
            "view.smoothing.set",
            json!({ "mode": "4x4" }),
        );
        let mut after_zoom = |k: u8, scale: f64| {
            lower.0.store(k, std::sync::atomic::Ordering::SeqCst);
            run(
                &mut shell,
                window,
                "view.zoom.set",
                json!({ "scale": scale }),
            );
            let status = shell.shown(window).status;
            let parts: Vec<&str> = status.split("   ").collect();
            let zoom = (parts.iter().position(|part| part.ends_with(" %"))).expect("the zoom");
            parts[zoom + 1].to_string()
        };
        assert_eq!(after_zoom(2, 2.0), "Edge smoothing 2 × 2 at this zoom");
        assert_eq!(after_zoom(1, 3.0), "No edge smoothing at this zoom");
        assert!(!after_zoom(4, 4.0).contains("smoothing"), "as chosen");
    }

    /// A refused command is said first of all, and the yellow range stays on the profiles' warning; the
    /// same words as no command's refusal, which nothing ends, stand behind the page's number and the
    /// remarks about the file. Defects: the refusal behind what a narrow window cuts; a message without
    /// an end in the first place for good; the range moved by the new part.
    #[test]
    fn the_status_says_a_refusal_before_what_is_long() {
        use ifpdf_view_document::testing::{cmyk_profile, fields_pdf};

        let profile = cmyk_profile("Shop");
        let fields: [&[&str]; 2] = [&["/P0 cs 0.2 0.4 0.6 0.1 sc"], &["0.2 0.5 0.8 rg"]];
        let pdf = fields_pdf(&[(&profile, "")], &fields);
        let (mut shell, window, _file) = opened("264-refusal", Arc::new(Stub), &pdf);
        run(&mut shell, window, "profiles.used", json!({ "on": false }));
        let coverage = ifpdf_view_commands::COVERAGE;
        run(
            &mut shell,
            window,
            "check.pick",
            json!({ "id": coverage, "on": true }),
        );
        run(
            &mut shell,
            window,
            "check.pick",
            json!({ "id": "test.unknown" }),
        );

        let page = "Page 1 of 1";
        let shown = shell.shown(window);
        let texts = shell.registrar().text_tables();
        let english = ifpdf_view_commands::Language::ENGLISH;
        let say = |text: Option<ifpdf_view_commands::Text>| {
            crate::content::text_in(texts, &english, &text.expect("a part"))
        };
        let remarks = say(shell.session().remarks_status(window));
        let check = say(shell.session().check_status(window));
        let parts: Vec<&str> = shown.status.split("   ").collect();
        let at = |of: &str| parts.iter().position(|part| *part == of);
        assert!(!shown.message.is_empty(), "the command is refused");
        let ignored = "Embedded CMYK profiles ignored";
        let message = shown.message.as_str();
        assert_eq!(parts[..4], [message, page, ignored, &remarks]);
        assert!(at(&check) > Some(3), "{}", shown.status);
        let [warned] = shown.status_warning.as_slice() else {
            panic!("the profiles' warning: {:?}", shown.status_warning);
        };
        assert_eq!(&shown.status[warned.clone()], ignored);

        let error = shell.session().view(window).and_then(|view| view.message());
        let error = error.expect("the refusal").clone();
        shell.session_mut().refuse(window, error);
        let shown = shell.shown(window);
        let parts: Vec<&str> = shown.status.split("   ").collect();
        assert_eq!(parts[..4], [page, ignored, &remarks, &shown.message]);
    }

    /// The word of a refused command stands while nothing is asked, over polls and a pointer moving,
    /// and goes at the person's next command. Defect: it stood until something drew or saved.
    #[test]
    fn a_refusal_ends_at_the_next_command() {
        let (mut shell, window, _file) = opened("refusal-ends", Arc::new(Stub), &three_pages());
        let pick = |shell: &mut Shell, id: &str| {
            run(shell, window, "check.pick", json!({ "id": id }));
        };
        pick(&mut shell, "test.unknown");
        let told = shell.shown(window).message;
        assert!(!told.is_empty(), "the command is refused");
        shell.poll();
        let hover = Invocation {
            id: "check.pick".to_string(),
            settings: json!({ "id": ifpdf_view_commands::OVERLAP }),
        };
        shell.input(window, Input::Hover(hover));
        shell.settle();
        assert_eq!(shell.shown(window).message, told, "nothing was asked");
        pick(&mut shell, ifpdf_view_commands::COVERAGE);
        assert_eq!(shell.shown(window).message, "");
    }

    /// the session's measuring flag follows the window's tool, whatever
    /// Alt says: set with the Tape Measure, clear with the Hand, Alt held with the Hand or not.
    #[test]
    fn measuring_follows_the_tool() {
        use std::sync::Arc;

        use ifpdf_view_commands::{Invocation, Mods, Registrar, ViewExtension};
        use serde_json::json;

        use super::{OpenFrom, Shell};
        use crate::view::tests::{File, Stub, three_pages};

        let file = File::new("measuring", &three_pages());
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
            .expect("the shell starts");
        let window = shell.open_window();
        shell.open_path(window, file.path(), OpenFrom::CommandLine);
        shell.settle();
        let pick = |shell: &mut Shell, id: &str| {
            shell.run(
                window,
                Invocation {
                    id: "tool.pick".to_string(),
                    settings: json!({ "id": id }),
                },
            );
        };
        pick(&mut shell, "view.tape");
        assert!(shell.session().measuring(window), "the Tape Measure");
        pick(&mut shell, "view.hand");
        assert!(!shell.session().measuring(window), "the Hand");
        let alt = Mods {
            alt: true,
            ..Mods::NONE
        };
        shell.modifiers(window, alt);
        assert!(!shell.session().measuring(window), "Alt with the Hand");
        shell.modifiers(window, Mods::NONE);
        pick(&mut shell, "view.tape");
        assert!(shell.session().measuring(window), "the Tape Measure again");
    }

    const NONE: Mods = Mods::NONE;
    const SHIFT: Mods = Mods {
        shift: true,
        ..Mods::NONE
    };
    const PRIMARY: Option<Button> = Some(Button::Primary);
    const SECONDARY: Option<Button> = Some(Button::Secondary);
    const MIDDLE: Option<Button> = Some(Button::Middle);

    /// a line in progress of the Tape Measure, set aside under another tool, is drawn while
    /// its extension is on alone, and is found again once it is switched on.
    #[test]
    fn a_tool_set_aside_is_hidden_with_its_extension() {
        let file = File::new("152-aside", &three_pages());
        let mut rig = Rig::new(&file, "view.tape");
        rig.click(NONE, [300.0, 200.0]);
        rig.run("tool.pick", json!({ "id": "view.hand" }));
        let marks = |rig: &Rig| rig.shell.shown(rig.window).overlay;
        let aside = marks(&rig);
        assert!(!aside.is_empty(), "the first end under the Hand");
        rig.run("tool.pick", json!({ "id": "view.tape" }));
        let tape = rig.shell.session().owner("view.tape").expect("its owner");
        rig.run("app.extension", json!({ "id": tape, "on": false }));
        assert!(marks(&rig).is_empty(), "its extension is off");
        rig.run("app.extension", json!({ "id": tape, "on": true }));
        assert!(marks(&rig) == aside, "the first end again");
    }

    /// Two places of the surface, apart by the rounding of the page's points alone.
    #[track_caller]
    fn near(a: [f64; 2], b: [f64; 2]) {
        assert!(
            (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6,
            "{a:?} is not {b:?}"
        );
    }

    /// A window at 400 %, page 1 wider and higher than the area, `tool` in hand with its
    /// switch on: the box is 4 times, so a step is a quarter of a pixel.
    struct Rig {
        shell: Shell,
        window: WindowId,
    }

    impl Rig {
        fn new(file: &File, tool: &str) -> Rig {
            Rig::drawn_by(Arc::new(Stub), file, tool)
        }

        fn drawn_by(render: Arc<dyn ifpdf_view_drawing::Render>, file: &File, tool: &str) -> Rig {
            let mut registrar = Registrar::new();
            registrar
                .add(&ViewExtension)
                .expect("View's extension registers");
            let mut shell =
                Shell::new("ifPDF View", registrar, render, None, None).expect("the shell starts");
            let window = shell.open_window();
            let area = Input::Area {
                width: 800.0,
                height: 600.0,
                scale: 1.0,
            };
            shell.input(window, area);
            shell.open_path(window, file.path(), OpenFrom::CommandLine);
            shell.settle();
            let mut rig = Rig { shell, window };
            rig.run("view.zoom.set", json!({ "scale": 4.0 }));
            rig.run("gauge.snap", json!({ "on": false }));
            rig.switch(tool);
            rig.run("tool.pick", json!({ "id": tool }));
            rig
        }

        fn run(&mut self, id: &str, settings: Value) {
            let id = id.to_string();
            self.shell.run(self.window, Invocation { id, settings });
            self.shell.settle();
        }

        fn switch(&mut self, tool: &str) {
            self.run("tool.deeper", json!({ "tool": tool, "on": true }));
        }

        fn send(&mut self, kind: PointerKind, button: Option<Button>, mods: Mods, at: [f64; 2]) {
            let event = PointerEvent {
                kind,
                button,
                mods,
                surface: SurfacePoint { x: at[0], y: at[1] },
                page: None,
            };
            self.shell.input(self.window, Input::Pointer(event));
        }

        fn go(&mut self, at: [f64; 2]) {
            self.send(PointerKind::Move, None, NONE, at);
        }

        fn click(&mut self, mods: Mods, at: [f64; 2]) {
            self.send(PointerKind::Down, PRIMARY, mods, at);
            self.send(PointerKind::Up, PRIMARY, mods, at);
        }

        fn arrows(&mut self, key: Key, mods: Mods, times: usize) {
            for _ in 0..times {
                let event = KeyEvent {
                    key,
                    mods,
                    text: String::new(),
                };
                let taken = self.shell.key(self.window, Chord { key, mods }, &event);
                assert!(taken, "the box's {key:?}");
            }
        }

        /// Where the box's point shows.
        fn aim(&self) -> [f64; 2] {
            let shown = self.shell.session().deeper(self.window).expect("the box");
            assert_eq!(shown.times, 4);
            shown.at
        }

        /// Where the point of page 1 shows.
        fn surface(&self, x: f64, y: f64) -> [f64; 2] {
            let view = self.shell.session().view(self.window).expect("a view");
            let shown = view.shown_point(x, y).expect("of the page");
            view.area_point(shown).expect("shown")
        }

        /// The place a run's settings name by the fields `x` and `y`.
        fn place(&self, run: &Value, x: &str, y: &str) -> [f64; 2] {
            let of = |key: &str| run[key].as_f64().expect("a number");
            self.surface(of(x), of(y))
        }

        /// The settings of the runs of `id` from the run number `from` on.
        fn since(&self, from: usize, id: &str) -> Vec<Value> {
            (self.shell.ran[from..].iter())
                .filter(|run| run.id == id)
                .map(|run| run.settings.clone())
                .collect()
        }

        /// The settings of the last run, which is of `id`.
        #[track_caller]
        fn last(&self, id: &str) -> Value {
            let run = self.shell.ran.last().expect("a run");
            assert_eq!(run.id, id);
            run.settings.clone()
        }

        /// The ends of the line the tool draws.
        fn drawn(&self) -> [[f64; 2]; 2] {
            let overlay = self.shell.shown(self.window).overlay;
            let [from, to] = overlay
                .iter()
                .find_map(|mark| match mark.shape {
                    Shape::Line(from, to) => Some([from, to]),
                    _ => None,
                })
                .expect("a line is drawn");
            [self.surface(from[0], from[1]), self.surface(to[0], to[1])]
        }

        /// The two places of a `tape.set` or a `gauge.set`.
        fn ends(&self, run: &Value) -> [[f64; 2]; 2] {
            [
                self.place(run, "from_x", "from_y"),
                self.place(run, "to_x", "to_y"),
            ]
        }
    }

    /// a window on `edges_pdf()` drawn by the engine, the
    /// catch of `tool` on, and what the frame gives its questions.
    mod late {
        use ifpdf_view_commands::PointerKind::{Down, Leave, Move, Up};
        use ifpdf_view_document::testing::{EDGES_PANEL, EDGES_X, edges_pdf};
        use ifpdf_view_drawing::EngineRender;
        use ifpdf_view_qc::{BUDGET, LATE_BUDGET, MOVE_BUDGET};

        use super::*;

        const TOOLS: [&str; 2] = ["view.gauge", "view.tape"];

        impl Rig {
            /// What the tool asks at `at`, asked in place: where the line or the end stands.
            fn meant(&self, tool: &str, at: [f64; 2]) -> [f64; 2] {
                let session = self.shell.session();
                let view = session.view(self.window).expect("a view");
                let shown = view.page_point(at).expect("on the page");
                let place = if tool == TOOLS[0] {
                    let line = session.gauge_edge(self.window, shown, 0.0);
                    [shown[0], line.expect("an edge")]
                } else {
                    let place = session.snap_place(self.window, shown, None);
                    place.expect("a place").at
                };
                view.area_point(place).expect("shown")
            }

            /// Moves on beside `at`, no round after them.
            fn moves(&mut self, at: [f64; 2], count: usize) {
                for n in (0..count).rev() {
                    let at = [at[0] + 2.0 * n as f64, at[1]];
                    self.shell
                        .moved(DRAGGED, self.window, pointer_at(Move, None, at));
                }
            }

            /// Rounds with no event, until none is owed and no job runs.
            fn rounds(&mut self) {
                let start = std::time::Instant::now();
                while self.shell.owes().is_some() || self.shell.session().busy() {
                    assert!(start.elapsed().as_secs() < 10, "the rounds end");
                    self.round();
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }

            fn counts(&self) -> [usize; 2] {
                let counts = self.shell.session().catch_counts();
                [counts.worked, counts.jobs]
            }

            /// The purse holds `work` at each filling, and is full.
            fn purse(&mut self, work: u64) {
                self.shell.session.set_catch_work(work, LATE_BUDGET);
            }
        }

        /// Within a third of a pixel: a step of the box, more than its rounding.
        #[track_caller]
        fn stands(place: [f64; 2], meant: [f64; 2], what: &str) {
            let off = (place[0] - meant[0]).hypot(place[1] - meant[1]);
            assert!(off < 0.34, "{what}: {place:?} for {meant:?}");
        }

        #[test]
        fn the_catch_comes_to_the_newest_move() {
            let file = File::new("late-catch", &edges_pdf());
            for tool in TOOLS {
                let mut rig = Rig::drawn_by(Arc::new(EngineRender), &file, tool);
                rig.shell.settle();
                let set = if tool == TOOLS[0] { "gauge" } else { "tape" };
                rig.run(&format!("{set}.snap"), json!({ "on": true }));
                // Three pixels beside the lone "x", and beside the panel's top edge.
                let [x, y] = rig.surface(EDGES_X[0], EDGES_X[1]);
                let beside = [x + 2.0, y + 3.0];
                let [left, _, _, top] = EDGES_PANEL;
                let [px, py] = rig.surface(left + 60.0, top);
                let other = [px, py - 3.0];
                let meant = [beside, other].map(|at| rig.meant(tool, at));
                for (at, meant) in [beside, other].iter().zip(meant) {
                    assert!((at[0] - meant[0]).hypot(at[1] - meant[1]) > 1.0, "{tool}");
                }

                // One of seventeen moves has work, in the round after them, and needs no job.
                rig.purse(MOVE_BUDGET);
                let before = rig.counts();
                rig.moves(beside, 17);
                assert_eq!(rig.counts(), before, "{tool}: no work before the round");
                rig.round();
                let after = rig.counts();
                assert_eq!(after, [before[0] + 1, before[1]], "{tool}: one move's");
                stands(rig.aim(), meant[0], tool);

                // No work in the frame: the aim comes to the edge with no event more.
                rig.purse(0);
                rig.go([400.0, 300.0]);
                rig.rounds();
                let jobs = rig.counts()[1];
                rig.moves(beside, 1);
                rig.round();
                stands(rig.aim(), beside, tool);
                assert_eq!(rig.counts()[1], jobs + 1, "{tool}: its job");
                rig.rounds();
                stands(rig.aim(), meant[0], tool);

                // A move and a press at once, twice: what is put stands on both edges.
                let puts = |rig: &mut Rig| {
                    for at in [beside, other] {
                        rig.moves(at, 1);
                        rig.click(NONE, at);
                    }
                    let ends = rig.ends(&rig.last(&format!("{set}.set")));
                    rig.run(&format!("{set}.clear"), json!({}));
                    ends
                };
                rig.go([400.0, 300.0]);
                rig.rounds();
                for (end, meant) in puts(&mut rig).into_iter().zip(meant) {
                    if tool == TOOLS[0] {
                        stands([0.0, end[1]], [0.0, meant[1]], tool);
                    } else {
                        stands(end, meant, tool);
                    }
                }

                // The pointer gone before the answer, or a press elsewhere: the move is not given again.
                let flies = |rig: &mut Rig| {
                    rig.go([400.0, 300.0]);
                    rig.rounds();
                    let jobs = rig.counts()[1];
                    rig.moves(beside, 1);
                    rig.round();
                    assert_eq!(rig.counts()[1], jobs + 1, "{tool}: its job");
                };
                let far = [beside[0], beside[1] + 20.0];
                for (kind, button, at) in [(Leave, None, beside), (Down, PRIMARY, far)] {
                    flies(&mut rig);
                    // The press makes a round of its own for the box, so it is counted with it.
                    let reached = rig.shell.reached;
                    rig.send(kind, button, NONE, at);
                    rig.rounds();
                    assert_eq!(rig.shell.reached, reached + 1, "{tool}: {kind:?} alone");
                }
                rig.send(Up, PRIMARY, NONE, far);
                rig.run(&format!("{set}.clear"), json!({}));
                rig.run("tool.pick", json!({ "id": "view.hand" }));
                rig.run("tool.pick", json!({ "id": tool }));

                // Nor while Space lends the Hand; after it the click has the edge.
                flies(&mut rig);
                rig.shell.space(rig.window, true);
                let reached = rig.shell.reached;
                rig.rounds();
                assert_eq!(rig.shell.reached, reached, "{tool}: under Space");
                rig.shell.space(rig.window, false);
                rig.click(NONE, beside);
                rig.moves(other, 1);
                rig.click(NONE, other);
                let [first, _] = rig.ends(&rig.last(&format!("{set}.set")));
                stands([0.0, first[1]], [0.0, meant[0][1]], tool);
            }
        }

        /// The gauge's band of a set size asks twice: the frame answers the first question alone, and
        /// the late answer to the second does not take the band off the first's edge.
        #[test]
        fn a_late_answer_keeps_the_frames() {
            let file = File::new("late-band", &edges_pdf());
            let mut rig = Rig::drawn_by(Arc::new(EngineRender), &file, TOOLS[0]);
            rig.shell.settle();
            rig.run("gauge.snap", json!({ "on": true }));
            // As high as the panel and two pixels more: its lower line, asked first, a pixel off the
            // panel's lower edge, and its upper one three off the upper.
            let [left, bottom, _, top] = EDGES_PANEL;
            let [x, low] = rig.surface(left + 60.0, bottom);
            let [_, high] = rig.surface(left + 60.0, top);
            let points = (low - high + 2.0) * (top - bottom) / (low - high);
            let size = points * 25.4 / 72.0;
            rig.run("gauge.show", json!({ "size": size }));
            let half = 0.5 * (low - high + 2.0);
            let at = [x, low - 1.0 - half];
            let lines = [at[1] + half, at[1] - half];
            let edges = lines.map(|y| rig.meant(TOOLS[0], [x, y])[1]);
            stands(edges, [low, high], "both in reach");
            // The aim of a band is its second line, which goes with the first: a pixel down.
            // The first question's work alone.
            let first = {
                let session = rig.shell.session();
                let view = session.view(rig.window).expect("a view");
                let shown = view.page_point([x, lines[0]]).expect("on the page");
                let mut left = BUDGET;
                let found = session.edge_within(rig.window, shown, 0.0, &mut left);
                assert!(found.is_some());
                BUDGET - left
            };
            rig.purse(first);
            let jobs = rig.counts()[1];
            rig.moves(at, 1);
            rig.round();
            stands([0.0, rig.aim()[1]], [0.0, lines[1] + 1.0], "in the frame");
            assert_eq!(rig.counts()[1], jobs + 1);
            rig.rounds();
            stands([0.0, rig.aim()[1]], [0.0, lines[1] + 1.0], "after the job");
            assert_eq!(rig.counts()[1], jobs + 1);
            rig.click(NONE, at);
            let [from, to] = rig.ends(&rig.last("gauge.set"));
            stands([0.0, from[1]], [0.0, low], "the first line put");
            stands([0.0, to[1]], [0.0, low - 2.0 * half], "the second");
        }
    }

    /// the arrows move the point of the three tools, and what is put is what the
    /// box shows.
    #[test]
    fn the_arrows_move_the_point() {
        let file = File::new("nudges", &three_pages());
        let start = [400.0, 300.0];
        let moved = |[x, y]: [f64; 2], dx: f64, dy: f64| [x + dx, y + dy];

        // Nothing begun: the steps move the aim alone, a shake keeps it, a click puts it, and a
        // move of 5 gives the pointer back.
        for tool in ["view.tape", "view.gauge", "view.meter"] {
            let mut rig = Rig::new(&file, tool);
            rig.go(start);
            let before = rig.aim();
            let ran = rig.shell.ran.len();
            rig.arrows(Key::Right, NONE, 3);
            rig.arrows(Key::Up, NONE, 1);
            assert_eq!(rig.shell.ran.len(), ran, "{tool}: nothing ran");
            let aim = rig.aim();
            near(aim, moved(before, 0.75, -0.25));
            rig.go([401.0, 301.0]);
            assert_eq!(rig.aim(), aim, "{tool}: a shake");
            rig.click(NONE, [401.0, 301.0]);
            match tool {
                "view.tape" => {
                    rig.go([405.0, 300.0]);
                    near(rig.aim(), [405.0, 300.0]);
                    assert_eq!(rig.drawn()[0], aim, "the first end");
                }
                "view.gauge" => {
                    rig.go([405.0, 300.0]);
                    near(rig.aim(), [405.0, 300.0]);
                    rig.go([405.0, 360.0]);
                    rig.click(NONE, [405.0, 360.0]);
                    let run = rig.last("gauge.set");
                    assert_eq!(rig.ends(&run)[0], aim, "the first line");
                }
                _ => {
                    let run = rig.last("meter.point");
                    assert_eq!(rig.place(&run, "x", "y"), aim, "the point");
                    rig.go([405.0, 300.0]);
                    near(rig.aim(), [405.0, 300.0]);
                }
            }
        }

        // The Tape Measure: the line in progress goes with the arrows, and Shift holds.
        let mut rig = Rig::new(&file, "view.tape");
        rig.go(start);
        rig.click(NONE, start);
        rig.go([460.0, 320.0]);
        rig.arrows(Key::Left, NONE, 2);
        let aim = rig.aim();
        near(aim, [459.5, 320.0]);
        assert_eq!(rig.drawn()[1], aim, "the drawn line ends at the aim");
        rig.send(PointerKind::Move, None, SHIFT, [461.0, 320.0]);
        let end = rig.aim();
        assert!(
            (end[1] - start[1]).abs() < 1e-6 && end[0] > 430.0,
            "on the ray: {end:?}"
        );
        rig.click(SHIFT, [461.0, 320.0]);
        let line = rig.last("tape.set");
        assert_eq!(rig.ends(&line)[1], end);
        near(rig.ends(&line)[0], start);
        // A held end, the pointer 5 beside it: the end goes by the step from its own place.
        let pointer = moved(end, 5.0, 0.0);
        rig.go(pointer);
        rig.arrows(Key::Down, NONE, 1);
        let stepped = rig.last("tape.set");
        near(rig.ends(&stepped)[1], moved(end, 0.0, 0.25));
        assert_eq!(rig.ends(&stepped)[0], rig.ends(&line)[0]);
        assert_eq!(rig.aim(), rig.ends(&stepped)[1]);
        rig.send(PointerKind::Down, PRIMARY, NONE, pointer);
        rig.arrows(Key::Right, NONE, 4);
        rig.send(PointerKind::Up, PRIMARY, NONE, pointer);
        near(rig.ends(&rig.last("tape.set"))[1], moved(end, 1.0, 0.25));

        // The Size Gauge, no size set: a band 2 pixels high.
        let mut rig = Rig::new(&file, "view.gauge");
        rig.go(start);
        let first = rig.aim();
        rig.click(NONE, start);
        rig.arrows(Key::Down, NONE, 8);
        let second = rig.aim();
        near(second, moved(start, 0.0, 2.0));
        rig.click(NONE, start);
        let ends = rig.ends(&rig.last("gauge.set"));
        assert_eq!(ends, [first, second]);

        // A higher one, its second line clicked where its handle then stands.
        let mut rig = Rig::new(&file, "view.gauge");
        rig.go(start);
        rig.click(NONE, start);
        rig.go([48.0, 200.0]);
        rig.click(NONE, [48.0, 200.0]);
        let band = rig.ends(&rig.last("gauge.set"));
        let handle = (rig.shell.shown(rig.window).overlay.iter())
            .find_map(|mark| match mark.shape {
                Shape::Ring { at } => Some(at),
                _ => None,
            })
            .expect("the handle");
        assert!(
            (handle[0] - 48.0).hypot(handle[1] - 200.0) < 8.0,
            "{handle:?}"
        );
        rig.arrows(Key::Down, NONE, 1);
        let line = rig.ends(&rig.last("gauge.set"));
        assert_eq!(line[0], band[0], "that line alone moves");
        near(line[1], moved(band[1], 0.0, 0.25));
        // By the right button and away from the handle: the line a pixel lower, no menu.
        let on = [200.0, line[1][1]];
        rig.go(on);
        rig.send(PointerKind::Down, SECONDARY, NONE, on);
        rig.arrows(Key::Down, NONE, 4);
        rig.send(PointerKind::Up, SECONDARY, NONE, on);
        assert!(!rig.shell.menus.contains_key(&rig.window), "no menu");
        let dragged = rig.ends(&rig.last("gauge.set"));
        // The line is level: its height alone says where it lies.
        near([0.0, dragged[1][1]], [0.0, line[1][1] + 1.0]);
        near(dragged[0], line[0]);
        // From inside the band: both lines a step.
        rig.go([200.0, 250.0]);
        rig.arrows(Key::Up, NONE, 1);
        let whole = rig.ends(&rig.last("gauge.set"));
        near(whole[0], moved(dragged[0], 0.0, -0.25));
        near(whole[1], moved(dragged[1], 0.0, -0.25));
        // A drag by 40 takes the band by 40, and a move of 1 after it is a shake.
        rig.send(PointerKind::Down, PRIMARY, NONE, [200.0, 250.0]);
        rig.go([200.0, 290.0]);
        rig.send(PointerKind::Up, PRIMARY, NONE, [200.0, 290.0]);
        let carried = rig.ends(&rig.last("gauge.set"));
        near(carried[0], moved(whole[0], 0.0, 40.0));
        near(carried[1], moved(whole[1], 0.0, 40.0));
        let aim = rig.aim();
        rig.go([200.0, 291.0]);
        assert_eq!(rig.aim(), aim, "a shake after the drag");

        // A set size: the line in reach takes the band whole.
        let mut rig = Rig::new(&file, "view.gauge");
        rig.run("gauge.show", json!({ "size": 5.0 }));
        rig.go(start);
        rig.click(NONE, start);
        let band = rig.ends(&rig.last("gauge.set"));
        rig.go([200.0, band[1][1]]);
        rig.arrows(Key::Down, NONE, 1);
        let stepped = rig.ends(&rig.last("gauge.set"));
        near(stepped[0], moved(band[0], 0.0, 0.25));
        near(stepped[1], moved(band[1], 0.0, 0.25));

        // The Inkspector: the held point in reach goes, the second one.
        let mut rig = Rig::new(&file, "view.meter");
        rig.go(start);
        rig.click(NONE, start);
        rig.go([440.0, 300.0]);
        rig.click(SHIFT, [440.0, 300.0]);
        rig.arrows(Key::Down, NONE, 1);
        let point = rig.last("meter.point");
        assert_eq!(point["place"], json!(2));
        near(rig.place(&point, "x", "y"), [440.0, 300.25]);
        // Beyond reach the arrows go on past it, and Shift takes nothing.
        let ran = rig.shell.ran.len();
        rig.go([447.0, 300.25]);
        for step in 1..=8 {
            rig.arrows(Key::Left, NONE, 1);
            near(rig.aim(), [447.0 - 0.25 * f64::from(step), 300.25]);
        }
        rig.go([436.0, 300.25]);
        rig.arrows(Key::Right, SHIFT, 1);
        near(rig.aim(), [436.25, 300.25]);
        assert_eq!(rig.since(ran, "meter.point"), Vec::<Value>::new());
        // An area's corner goes, the opposite one stays.
        rig.run("meter.mode", json!({ "mode": "area" }));
        rig.go(start);
        rig.send(PointerKind::Down, PRIMARY, NONE, start);
        rig.go([440.0, 330.0]);
        rig.send(PointerKind::Up, PRIMARY, NONE, [440.0, 330.0]);
        rig.arrows(Key::Left, NONE, 1);
        let area = rig.last("meter.area");
        near(rig.place(&area, "left", "bottom"), start);
        near(rig.place(&area, "right", "top"), [439.75, 330.0]);
        // And one drawn by the arrows alone, 2 pixels by 2.
        rig.go([300.0, 200.0]);
        rig.send(PointerKind::Down, PRIMARY, NONE, [300.0, 200.0]);
        rig.arrows(Key::Right, NONE, 8);
        rig.arrows(Key::Down, NONE, 8);
        let ran = rig.shell.ran.len();
        rig.send(PointerKind::Up, PRIMARY, NONE, [300.0, 200.0]);
        assert_eq!(rig.since(ran, "meter.area").len(), 1, "an area is put");
        let area = rig.last("meter.area");
        let [a, b] = [
            rig.place(&area, "left", "bottom"),
            rig.place(&area, "right", "top"),
        ];
        near([(a[0] - b[0]).abs(), (a[1] - b[1]).abs()], [2.0, 2.0]);

        // The lent Hand after the arrows pans by its own way alone.
        let mut rig = Rig::new(&file, "view.tape");
        rig.go(start);
        rig.arrows(Key::Right, NONE, 5);
        let was = rig.surface(100.0, 300.0);
        rig.send(PointerKind::Down, MIDDLE, NONE, start);
        rig.go([360.0, 260.0]);
        rig.send(PointerKind::Up, MIDDLE, NONE, [360.0, 260.0]);
        near(rig.surface(100.0, 300.0), moved(was, -40.0, -40.0));

        // Another tool ends the place brought: its aim is at the pointer.
        let mut rig = Rig::new(&file, "view.tape");
        rig.switch("view.gauge");
        rig.go(start);
        rig.arrows(Key::Right, NONE, 5);
        rig.run("tool.pick", json!({ "id": "view.gauge" }));
        let aim = rig.aim();
        near(aim, start);
        rig.click(NONE, start);
        rig.go([400.0, 340.0]);
        rig.click(NONE, [400.0, 340.0]);
        assert_eq!(rig.ends(&rig.last("gauge.set"))[0], aim);
    }

    /// What is given to a window of [`Rig`]: a move, whose round may wait, or anything else.
    enum Given {
        Move(Input),
        Other(Input),
    }

    fn pointer_at(kind: PointerKind, button: Option<Button>, [x, y]: [f64; 2]) -> Input {
        Input::Pointer(PointerEvent {
            kind,
            button,
            mods: NONE,
            surface: SurfacePoint { x, y },
            page: None,
        })
    }

    /// Twenty moves from `from` by `step` each.
    fn twenty(from: [f64; 2], step: [f64; 2]) -> Vec<Given> {
        let at = |n: usize| [0, 1].map(|axis| from[axis] + step[axis] * n as f64);
        let moves = (1..=20).map(|n| pointer_at(PointerKind::Move, None, at(n)));
        moves.map(Given::Move).collect()
    }

    fn pressed(down: bool, at: [f64; 2]) -> Given {
        let kind = if down {
            PointerKind::Down
        } else {
            PointerKind::Up
        };
        Given::Other(pointer_at(kind, PRIMARY, at))
    }

    /// The toolkit's number of the window the moves come in.
    const DRAGGED: u64 = 1;

    impl Rig {
        /// A round as the application makes it: the poll, and what its refresh asks of the shell.
        fn round(&mut self) {
            self.shell.poll();
            self.shell.aimed(self.window);
        }

        /// A turn of the loop, as the application takes it.
        fn turn(&mut self, turn: Turn) {
            if self.shell.due(turn) {
                self.round();
            }
        }

        /// The round the moves owe, if they do: one for them all.
        fn owed_round(&mut self) {
            if self.shell.owes().is_some() {
                let rounds = self.shell.rounds;
                self.round();
                assert_eq!(self.shell.rounds, rounds + 1, "one round after the moves");
                assert_eq!(self.shell.owes(), None);
            }
        }

        /// Plays `script`, each move with a round of its own, or, where they `wait`, one round for the
        /// moves in a row; the marks drawn when each run of moves is over and at the end.
        fn play(&mut self, script: Vec<Given>, wait: bool) -> Vec<Vec<ifpdf_view_commands::Mark>> {
            let mut drawn = Vec::new();
            let mut moves = false;
            for given in script {
                match given {
                    Given::Move(input) if wait => {
                        let rounds = self.shell.rounds;
                        self.shell.moved(DRAGGED, self.window, input);
                        assert_eq!(self.shell.rounds, rounds, "no round at a move");
                        assert!(self.shell.owes().is_some(), "it is owed");
                        moves = true;
                    }
                    Given::Move(input) => {
                        self.shell.input(self.window, input);
                        self.round();
                        moves = true;
                    }
                    Given::Other(input) => {
                        self.owed_round();
                        if std::mem::take(&mut moves) {
                            drawn.push(self.shell.shown(self.window).overlay);
                        }
                        self.shell.input(self.window, input);
                        self.round();
                    }
                }
            }
            self.owed_round();
            self.shell.settle();
            drawn.push(self.shell.shown(self.window).overlay);
            drawn
        }

        fn origin(&self) -> [f64; 2] {
            let view = self.shell.session().view(self.window).expect("a view");
            view.origin()
        }
    }

    /// moves that wait for one round do what they do with a round each, in their
    /// order: the commands run, the view's place and the marks drawn are the same.
    #[test]
    fn moves_that_share_a_round_do_the_same() {
        let file = File::new("moves", &three_pages());
        let start = [400.0, 300.0];
        let switched = |on: bool| {
            Given::Other(Input::Run(Invocation {
                id: "tool.deeper".to_string(),
                settings: json!({ "tool": "view.tape", "on": on }),
            }))
        };
        let hand = || {
            let mut rig = Rig::new(&file, "view.tape");
            rig.run("tool.pick", json!({ "id": "view.hand" }));
            rig
        };

        // 100 past the limit of the pan and back: the way past it is no way back.
        let mut rig = hand();
        let from = rig.origin();
        rig.run("view.pan", json!({ "dx": 1e6 }));
        let past = rig.origin()[0] - from[0] + 100.0;
        let far = [start[0] + past, start[1]];
        let step = past / 20.0;
        let over = || {
            let mut script = vec![pressed(true, start)];
            script.extend(twenty(start, [step, 0.0]));
            script.extend(twenty(far, [-step, 0.0]));
            script.push(pressed(false, start));
            script
        };
        let mut rig = hand();
        rig.play(over(), true);
        near(rig.origin(), [from[0] - 100.0, from[1]]);

        // A line of the Tape Measure: with the switch of the deeper zoom on its box asks for the
        // round, with it off the tool's answer does.
        let line = || {
            let mut script = vec![pressed(true, start), pressed(false, start)];
            script.extend(twenty(start, [3.0, 1.0]));
            script.push(switched(false));
            script.extend(twenty([460.0, 320.0], [2.0, -4.0]));
            script.extend([
                pressed(true, [500.0, 240.0]),
                pressed(false, [500.0, 240.0]),
            ]);
            script
        };
        // The densitometer's point is carried by a command at each move, which reads it back.
        let point = || {
            let mut script = vec![pressed(true, start)];
            script.extend(twenty(start, [2.0, 3.0]));
            script.push(pressed(false, [440.0, 360.0]));
            script
        };
        // The Navigator asks from the view as it is.
        let centers = || {
            let to = |n: i32| NavigatorAct::Center([150.0 + 5.0 * f64::from(n), 200.0]);
            let moves = (1..=20).map(|n| Given::Move(Input::Navigate(to(n))));
            moves.collect::<Vec<Given>>()
        };
        // A touchpad's scroll pans, a wheel zooms: each reads the view of the turn before.
        let turns = |lines: bool, dx: f64, dy: f64| {
            let kind = PointerKind::Wheel { dx, dy, lines };
            let turns = (0..20).map(|_| Given::Move(pointer_at(kind, None, start)));
            turns.collect::<Vec<Given>>()
        };
        type Case<'a> = (
            &'a str,
            &'a dyn Fn() -> Rig,
            &'a dyn Fn() -> Vec<Given>,
            &'a str,
        );
        let cases: [Case<'_>; 6] = [
            ("the Hand", &hand, &over, "view.pan"),
            (
                "the Tape Measure",
                &|| Rig::new(&file, "view.tape"),
                &line,
                "tape.set",
            ),
            (
                "the Densitometer",
                &|| Rig::new(&file, "view.meter"),
                &point,
                "meter.live",
            ),
            ("the Navigator", &hand, &centers, "view.pan"),
            ("a touchpad", &hand, &|| turns(false, 3.0, -5.0), "view.pan"),
            (
                "the wheel",
                &hand,
                &|| turns(true, 0.0, 6.0),
                "view.zoom.set",
            ),
        ];
        for (name, rig, script, command) in cases {
            let [each, one] = [false, true].map(|wait| {
                let mut rig = rig();
                let ran = rig.shell.ran.len();
                let drawn = rig.play(script(), wait);
                assert!(!rig.since(ran, command).is_empty(), "{name}: {command}");
                (rig.shell.ran.clone(), rig.origin(), drawn)
            });
            assert_eq!(each.0, one.0, "{name}: the commands");
            assert_eq!(each.1, one.1, "{name}: the place");
            assert!(each.2 == one.2, "{name}: the marks");
        }

        // A hover that nothing took owes nothing: each would ask for a redraw.
        let mut rig = hand();
        let hover = pointer_at(PointerKind::Move, None, start);
        rig.shell.moved(DRAGGED, rig.window, hover);
        assert_eq!(rig.shell.owes(), None);
    }

    /// a hover no tool took refreshes the windows at most every 6 ms from the start
    /// of a refresh, and the last one is always shown.
    #[test]
    fn a_hover_waits_its_time() {
        let file = File::new("hover", &three_pages());
        let mut shell = Rig::new(&file, "view.tape").shell;
        let start = std::time::Instant::now();
        let at = |ms: u64| start + std::time::Duration::from_millis(ms);
        shell.refreshing(at(0));
        assert_eq!(shell.hover_due(), None, "nothing waits");
        assert!(!shell.hovered(at(3)), "too soon after the refresh");
        assert_eq!(shell.hover_due(), Some(at(6)));
        assert!(shell.hovered(at(7)), "at once");
        shell.refreshing(at(7));
        assert_eq!(shell.hover_due(), None, "shown");
        assert!(!shell.hovered(at(9)));
        assert_eq!(shell.hover_due(), Some(at(13)));
        shell.refreshing(at(10));
        assert_eq!(shell.hover_due(), None, "another refresh showed it");
    }

    /// the rounds of a drag stand before the redraw's time, two a frame at most, and what
    /// is left over is the next frame's; a redraw that no round went before makes its own.
    #[test]
    fn a_drags_rounds_stand_before_the_redraw() {
        let file = File::new("rounds", &three_pages());
        let start = [400.0, 300.0];
        // The moves of each turn of the loop between two redraws: a mouse of 125 a second at 60 Hz,
        // one of 1000, and one whose moves all came while the frame before was drawn.
        for turns in [&[1, 1][..], &[1; 17], &[17]] {
            let mut rig = Rig::new(&file, "view.tape");
            rig.run("tool.pick", json!({ "id": "view.hand" }));
            rig.send(PointerKind::Down, PRIMARY, NONE, start);
            let from = rig.origin();
            let mut way = 0.0;
            for _ in 0..5 {
                let before = rig.shell.rounds;
                for moves in turns {
                    for _ in 0..*moves {
                        way += 1.0;
                        let at = [start[0] + way, start[1]];
                        let input = pointer_at(PointerKind::Move, None, at);
                        rig.shell.moved(DRAGGED, rig.window, input);
                    }
                    rig.turn(Turn::Idle);
                }
                let ahead = rig.shell.rounds - before;
                assert_eq!(ahead, turns.len().min(2), "{turns:?}: ahead of the redraw");
                // Another window's redraw, before the dragged one's in the same turn, is no frame
                // of the drag's.
                for window in [DRAGGED + 1, DRAGGED] {
                    rig.turn(Turn::Redraw(window));
                    assert_eq!(rig.shell.rounds - before, ahead, "{turns:?}: at the redraw");
                    rig.shell.drawn(window);
                }
            }
            // The moves over, the next frame has them all.
            rig.turn(Turn::Idle);
            assert_eq!(rig.shell.owes(), None, "{turns:?}");
            near(rig.origin(), [from[0] + way, from[1]]);
        }

        // The redraw comes in the very turn of the move: its frame shows it.
        let mut rig = Rig::new(&file, "view.tape");
        rig.run("tool.pick", json!({ "id": "view.hand" }));
        rig.send(PointerKind::Down, PRIMARY, NONE, start);
        let move_to = pointer_at(PointerKind::Move, None, [410.0, 300.0]);
        rig.shell.moved(DRAGGED, rig.window, move_to);
        rig.turn(Turn::Redraw(DRAGGED));
        assert_eq!(rig.shell.owes(), None);
    }

    /// on macOS a press with Control is a right click for every tool, to a release
    /// without Control too; elsewhere it is a left one.
    #[test]
    fn control_click_is_a_right_click_on_macos() {
        use crate::menu::Platform;

        let file = File::new("control-click", &three_pages());
        for (platform, scale) in [(Platform::MacOs, 2.0), (Platform::Linux, 8.0)] {
            let mut rig = Rig::new(&file, "view.tape");
            rig.run("tool.pick", json!({ "id": "view.magnifier" }));
            rig.shell.set_platform(platform);
            let at = [400.0, 300.0];
            let control = Mods {
                control: true,
                ..NONE
            };
            rig.send(PointerKind::Down, PRIMARY, control, at);
            rig.send(PointerKind::Up, PRIMARY, NONE, at);
            let view = rig.shell.session().view(rig.window).expect("a view");
            assert!((view.scale() - scale).abs() < 1e-9, "{platform:?}");
        }
    }

    /// Shift pressed or let go at rest reaches the tool as a move to the same point
    /// does, and the point the arrows brought stays theirs.
    #[test]
    fn shift_counts_at_rest() {
        let file = File::new("shift-at-rest", &three_pages());
        let (start, aside) = ([400.0, 300.0], [460.0, 320.0]);
        let line = || {
            let mut rig = Rig::new(&file, "view.tape");
            rig.go(start);
            rig.click(NONE, start);
            rig.go(aside);
            rig
        };
        let marks = |rig: &Rig| rig.shell.shown(rig.window).overlay;
        let (mut at_rest, mut moved) = (line(), line());
        let before = marks(&at_rest);
        let window = at_rest.window;
        assert!(at_rest.shell.modifiers(window, SHIFT), "to be drawn");
        moved.send(PointerKind::Move, None, SHIFT, aside);
        let held = marks(&at_rest);
        assert!(held == marks(&moved) && held != before, "with Shift");
        assert!(at_rest.shell.modifiers(window, NONE));
        assert!(marks(&at_rest) == before, "without it again");

        let mut rig = Rig::new(&file, "view.tape");
        rig.go(start);
        rig.arrows(Key::Right, NONE, 20);
        let aim = rig.aim();
        near(aim, [405.0, 300.0]);
        rig.shell.modifiers(rig.window, SHIFT);
        assert_eq!(rig.aim(), aim);
        rig.go([401.0, 301.0]);
        assert_eq!(rig.aim(), aim, "a shake");
    }

    /// the side buttons of a mouse go back and forward over the views, and do nothing
    /// during a press.
    #[test]
    fn the_side_buttons_step_the_views() {
        let file = File::new("side-buttons", &three_pages());
        let mut rig = Rig::new(&file, "view.tape");
        let scale = |rig: &Rig| {
            let view = rig.shell.session().view(rig.window).expect("a view");
            view.scale()
        };
        let step = |rig: &mut Rig, back: bool| {
            rig.shell.side_button(rig.window, back);
            scale(rig)
        };
        // The first zoom is the rig's own. After a step the view counts as looked at, so the second
        // zoom is a place of its own.
        assert!((step(&mut rig, true) - 4.0).abs() > 0.1, "the fit");
        assert!((step(&mut rig, false) - 4.0).abs() < 1e-9);
        rig.run("view.zoom.set", json!({ "scale": 2.0 }));
        assert!((step(&mut rig, true) - 4.0).abs() < 1e-9, "back");
        assert!((step(&mut rig, false) - 2.0).abs() < 1e-9, "forward");
        rig.send(PointerKind::Down, PRIMARY, NONE, [400.0, 300.0]);
        assert!((step(&mut rig, true) - 2.0).abs() < 1e-9, "a press");
    }

    /// the arrows are the box's while it shows, and only then.
    #[test]
    fn the_arrows_are_the_boxs_while_it_shows() {
        use std::sync::Arc;

        use ifpdf_view_commands::{
            Chord, Invocation, Key, KeyEvent, Mods, PointerEvent, PointerKind, Registrar,
            SurfacePoint, ViewExtension,
        };
        use masonry_winit::winit::keyboard::{Key as WinitKey, NamedKey};
        use serde_json::{Value, json};

        use super::{Input, OpenFrom, Shell};
        use crate::platform::alt_hold::{KEY_MENU, SYSTEM_COMMAND};
        use crate::view::tests::{File, Stub, three_pages};

        let file = File::new("arrows", &three_pages());
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
            .expect("the shell starts");
        let window = shell.open_window();
        shell.input(
            window,
            Input::Area {
                width: 800.0,
                height: 600.0,
                scale: 1.0,
            },
        );
        shell.open_path(window, file.path(), OpenFrom::CommandLine);
        shell.settle();
        let run = |shell: &mut Shell, id: &str, settings: Value| {
            let id = id.to_string();
            shell.run(window, Invocation { id, settings });
            shell.settle();
        };
        let send = |shell: &mut Shell, kind, button, mods, [x, y]: [f64; 2]| {
            let event = PointerEvent {
                kind,
                button,
                mods,
                surface: SurfacePoint { x, y },
                page: None,
            };
            shell.input(window, Input::Pointer(event));
        };
        // An arrow as app.rs hands it on: the hold hears of the key first.
        let arrow = |shell: &mut Shell, key, mods| {
            (shell.alt_hold(window)).pressed(&WinitKey::Named(NamedKey::ArrowLeft), false, false);
            let event = KeyEvent {
                key,
                mods,
                text: String::new(),
            };
            shell.key(window, Chord { key, mods }, &event)
        };
        let aim = |shell: &Shell| shell.session().deeper(window).map(|deeper| deeper.at);
        let pointer = |shell: &Shell| {
            let view = shell.session().view(window).expect("a view");
            view.pointer_at().expect("the pointer").0
        };
        let places = |shell: &Shell, from: usize| -> Vec<String> {
            (shell.ran[from..].iter())
                .filter(|run| run.id.starts_with("view.place."))
                .map(|run| run.id.clone())
                .collect()
        };
        let alt = Mods {
            alt: true,
            ..Mods::NONE
        };
        let moves = PointerKind::Move;

        // Alt held, the switch off: Alt with Left moves the aim, and no Previous View runs; the
        // menu's message is still the window's.
        run(&mut shell, "tool.pick", json!({ "id": "view.tape" }));
        shell.modifiers(window, alt);
        send(&mut shell, moves, None, alt, [400.0, 300.0]);
        let before = aim(&shell).expect("the box");
        let ran = shell.ran.len();
        assert!(arrow(&mut shell, Key::Left, alt));
        let after = aim(&shell).expect("the box");
        assert!(after[0] < before[0] && after[1] == before[1], "{after:?}");
        assert_eq!(places(&shell, ran), Vec::<String>::new());
        assert!((shell.alt_hold(window)).takes(SYSTEM_COMMAND, KEY_MENU, 0));

        // Half a pixel inside the page's left edge the arrows stop at it.
        let view = shell.session().view(window).expect("a view");
        let edge = view.shown_point(0.0, 200.0).expect("on page 1");
        let left = view.area_point(edge).expect("in the area")[0];
        send(&mut shell, moves, None, alt, [left + 0.5, 300.0]);
        let ran = shell.ran.len();
        for _ in 0..8 {
            assert!(arrow(&mut shell, Key::Left, alt));
            assert!(
                aim(&shell).expect("the box")[0] >= left - 1e-6,
                "off the page"
            );
        }
        assert!(aim(&shell).expect("the box")[0] < left + 0.5);
        assert_eq!(places(&shell, ran), Vec::<String>::new());
        assert!((shell.alt_hold(window)).takes(SYSTEM_COMMAND, KEY_MENU, 0));
        // The same once a line is begun there: eight out and one back, a step back.
        let primary = Some(ifpdf_view_commands::Button::Primary);
        send(
            &mut shell,
            PointerKind::Down,
            primary,
            alt,
            [left + 0.5, 300.0],
        );
        send(
            &mut shell,
            PointerKind::Up,
            primary,
            alt,
            [left + 0.5, 300.0],
        );
        for _ in 0..8 {
            assert!(arrow(&mut shell, Key::Left, alt));
        }
        let out = aim(&shell).expect("the box");
        assert!(arrow(&mut shell, Key::Right, alt));
        let step = 1.0 / f64::from(shell.session().deeper(window).expect("the box").times);
        let back = aim(&shell).expect("the box");
        assert!((back[0] - out[0] - step).abs() < 1e-9, "{out:?} {back:?}");

        // A set size's upright lines, the second a quarter of a pixel inside the area's right
        // edge: the arrows stay the box's though it closed, and no Next View runs.
        run(&mut shell, "view.zoom.set", json!({ "scale": 4.0 }));
        run(&mut shell, "tool.pick", json!({ "id": "view.gauge" }));
        run(&mut shell, "gauge.snap", json!({ "on": false }));
        run(
            &mut shell,
            "gauge.show",
            json!({ "upright": true, "size": 20.0 }),
        );
        send(&mut shell, moves, None, alt, [400.0, 300.0]);
        let off = aim(&shell).expect("the box")[0] - 400.0;
        send(&mut shell, moves, None, alt, [800.0 - 0.25 - off, 300.0]);
        assert_eq!(shell.session().deeper(window).expect("the box").times, 4);
        let ran = shell.ran.len();
        for _ in 0..3 {
            assert!(arrow(&mut shell, Key::Right, alt));
        }
        assert_eq!(aim(&shell), None, "the box closed");
        assert_eq!(places(&shell, ran), Vec::<String>::new());

        // The switch on: a plain arrow moves the aim, Alt with one is Previous View, and with
        // Primary an arrow never moves the pointer.
        shell.modifiers(window, Mods::NONE);
        run(&mut shell, "view.zoom.set", json!({ "scale": 1.0 }));
        run(&mut shell, "tool.pick", json!({ "id": "view.tape" }));
        let on = json!({ "tool": "view.tape", "on": true });
        run(&mut shell, "tool.deeper", on);
        send(&mut shell, moves, None, Mods::NONE, [400.0, 300.0]);
        let before = aim(&shell).expect("the box");
        assert!(arrow(&mut shell, Key::Left, Mods::NONE));
        assert!(aim(&shell).expect("the box")[0] < before[0]);
        let stood = pointer(&shell);
        let primary = Mods {
            primary: true,
            ..Mods::NONE
        };
        for key in [Key::Left, Key::Right, Key::Up, Key::Down] {
            arrow(&mut shell, key, primary);
            assert_eq!(pointer(&shell), stood, "{key:?} with Primary");
        }
        shell.modifiers(window, alt);
        let ran = shell.ran.len();
        assert!(arrow(&mut shell, Key::Left, alt));
        assert_eq!(places(&shell, ran), ["view.place.previous"]);

        // No box: a plain arrow is nobody's, Alt with one is Previous View.
        shell.modifiers(window, Mods::NONE);
        send(
            &mut shell,
            PointerKind::Leave,
            None,
            Mods::NONE,
            [400.0, 300.0],
        );
        assert_eq!(aim(&shell), None);
        assert!(!arrow(&mut shell, Key::Left, Mods::NONE));
        shell.modifiers(window, alt);
        let ran = shell.ran.len();
        assert!(arrow(&mut shell, Key::Left, alt));
        assert_eq!(places(&shell, ran), ["view.place.previous"]);
    }



    #[test]
    fn the_caches_take_the_stored_bounds() {
        use std::sync::Arc;

        use ifpdf_view_commands::{Arrangement, Registrar, ViewExtension};

        use super::Shell;
        use crate::store::Store;
        use crate::view::tests::Stub;

        let folder = std::env::temp_dir().join(format!("ifpdf-view-bounds-{}", std::process::id()));
        std::fs::remove_dir_all(&folder).ok();
        let store = Store::at(&folder.join("arrangement"));
        store
            .write(&Arrangement {
                tile_memory_mib: 2048,
                tile_disk_gib: 16,
                ..Arrangement::defaults(&[])
            })
            .expect("the arrangement is written");
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, Some(store))
            .expect("the shell starts");
        shell.set_tile_folder(Some(&folder.join("tiles")));
        let cache = shell.session().tile_cache();
        assert_eq!(cache.stats().bound, 2 << 30);
        assert_eq!(cache.store().expect("the store opens").bound(), 16 << 30);
        std::fs::remove_dir_all(&folder).ok();
    }

    /// The settings are written off the interface thread: with the writer held, `save_arrangement`
    /// returns, of three forms the first and the last are written, and the quit's wait ends at its
    /// deadline.
    #[test]
    fn the_settings_are_written_off_the_interface_thread() {
        let mut registrar = Registrar::new();
        registrar.add(&ViewExtension).expect("View's extension");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
            .expect("the shell starts");
        let (began, begins) = std::sync::mpsc::channel();
        let (let_go, held) = std::sync::mpsc::channel::<()>();
        let held = std::sync::Mutex::new(held);
        shell.store = Some(crate::store::Writer::by(move |arrangement| {
            began.send(arrangement.tile_disk_gib).expect("the test");
            let held = held.lock().expect("one thread");
            held.recv_timeout(std::time::Duration::from_secs(20)).ok();
        }));
        let window = shell.open_window();
        for (n, gib) in [1, 16, 64].into_iter().enumerate() {
            let settings = json!({ "gib": gib });
            let id = "app.cache.disk".to_string();
            shell.run(window, Invocation { id, settings });
            shell.save_arrangement();
            if n == 0 {
                assert_eq!(begins.recv(), Ok(1), "the first is in hand");
            }
        }
        assert!(!shell.finish_arrangement(std::time::Instant::now()), "held");
        drop(let_go);
        let far = std::time::Instant::now() + std::time::Duration::from_secs(60);
        assert!(shell.finish_arrangement(far), "let go");
        assert_eq!(
            begins.try_iter().collect::<Vec<_>>(),
            [64],
            "the last alone"
        );
    }

    /// with `app.cache.free.disk` stored on, what an earlier run left on the disk goes as the
    /// store opens, and quitting deletes the tiles of the documents it closes.
    #[test]
    fn the_start_and_the_quit_delete_the_tiles() {
        use std::sync::Arc;
        use std::time::{Duration, Instant};

        use ifpdf_view_commands::{Arrangement, Registrar, ViewExtension};

        use super::{Input, OpenFrom, Shell};
        use crate::store::Store;
        use crate::view::tests::{File, Stub, three_pages};

        let folder = std::env::temp_dir().join(format!("ifpdf-view-quit-{}", std::process::id()));
        std::fs::remove_dir_all(&folder).ok();
        let tiles = folder.join("tiles");
        let file = File::new("quit-tiles", &three_pages());
        // The folders of the documents in the one folder of the store.
        let documents = || {
            let inside = |folder: std::path::PathBuf| {
                let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
                entries.map(|entry| entry.path()).collect::<Vec<_>>()
            };
            inside(tiles.clone()).into_iter().flat_map(inside).count()
        };
        let start = |on: bool| {
            let store = Store::at(&folder.join("arrangement"));
            let arrangement = Arrangement {
                free_disk_on_close: on,
                ..Arrangement::defaults(&[])
            };
            store.write(&arrangement).expect("it is written");
            let mut registrar = Registrar::new();
            (registrar.add(&ViewExtension)).expect("View's extension registers");
            let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, Some(store))
                .expect("the shell starts");
            shell.set_tile_folder(Some(&tiles));
            shell.tiles.as_ref().expect("the store opens").settle();
            shell
        };
        let show = |shell: &mut Shell| {
            let window = shell.open_window();
            let area = Input::Area {
                width: 800.0,
                height: 600.0,
                scale: 1.0,
            };
            shell.input(window, area);
            shell.open_path(window, file.path(), OpenFrom::CommandLine);
            shell.settle();
            shell.tiles.as_ref().expect("the store").settle();
        };
        let end = |mut shell: Shell| {
            shell.quit();
            let far = Instant::now() + Duration::from_secs(60);
            shell.finish_tiles(far, far);
        };

        let mut shell = start(false);
        show(&mut shell);
        end(shell);
        assert_eq!(documents(), 1, "off: they stay");
        let mut shell = start(true);
        assert_eq!(documents(), 0, "what the earlier run left");
        show(&mut shell);
        assert_eq!(documents(), 1, "an open one's");
        end(shell);
        assert_eq!(documents(), 0, "quitting closes it");
        std::fs::remove_dir_all(&folder).ok();
    }

    /// in a folder made before, which lets everyone read what is made in it, a tile next to a
    /// PDF has the writer's entry and the PDF's own, none for everyone, though the PDF's list denies
    /// deleting (macOS) or is the user's alone (Windows); closed, the tiles go, and the folder.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[test]
    fn a_tile_next_to_a_file_has_its_list() {
        use std::path::{Path, PathBuf};
        use std::process::Command;
        use std::sync::Arc;
        use std::time::{Duration, Instant};

        use ifpdf_view_commands::{Arrangement, CacheIn, Registrar, ViewExtension};

        use super::{Input, OpenFrom, Shell};
        use crate::platform::access_list::text;
        use crate::store::Store;
        use crate::view::tests::{Stub, three_pages};

        let run = |program: &str, before: &[&str], path: &Path, after: &[&str]| {
            let mut command = Command::new(program);
            let ran = command.args(before).arg(path).args(after).output();
            let ran = ran.expect("the system's program");
            assert!(ran.status.success(), "{ran:?}");
        };
        // What is made in `folder` everyone may read; the PDF's list, where it gets one.
        let prepare = |folder: &Path, pdf: &Path, own: bool| {
            if cfg!(target_os = "macos") {
                let all = "everyone allow read,list,search,file_inherit,directory_inherit";
                run("/bin/chmod", &["+a", all], folder, &[]);
                if own {
                    run("/bin/chmod", &["+a", "everyone deny delete"], pdf, &[]);
                }
            } else {
                run("icacls", &[], folder, &["/grant", "*S-1-1-0:(OI)(CI)R"]);
                let user = std::env::var("USERNAME").expect("a user");
                let user = format!("{user}:F");
                run("icacls", &[], pdf, &["/inheritance:r", "/grant:r", &user]);
            }
        };
        fn tiles_in(folder: &Path) -> Vec<PathBuf> {
            let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
            let of = |path: PathBuf| match path.is_dir() {
                true => tiles_in(&path),
                false => vec![path],
            };
            entries.flat_map(|entry| of(entry.path())).collect()
        }

        // On Windows every file has a list.
        let lists: &[bool] = match cfg!(target_os = "macos") {
            true => &[true, false],
            false => &[true],
        };
        for &own in lists {
            let process = std::process::id();
            let folder = std::env::temp_dir().join(format!("ifpdf-view-list-{own}-{process}"));
            std::fs::remove_dir_all(&folder).ok();
            let pdf = folder.join("job").join("a.pdf");
            let beside = folder.join("job").join("a.pdf.ifpdf-cache");
            std::fs::create_dir_all(&beside).expect("the folder");
            std::fs::write(&pdf, three_pages()).expect("the PDF");
            prepare(&beside, &pdf, own);

            let store = Store::at(&folder.join("arrangement"));
            let arrangement = Arrangement {
                free_disk_on_close: true,
                tile_disk_place: CacheIn::Beside.name().to_string(),
                ..Arrangement::defaults(&[])
            };
            store.write(&arrangement).expect("it is written");
            let mut registrar = Registrar::new();
            (registrar.add(&ViewExtension)).expect("View's extension registers");
            let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, Some(store))
                .expect("the shell starts");
            shell.set_tile_folder(Some(&folder.join("tiles")));
            let window = shell.open_window();
            let area = Input::Area {
                width: 800.0,
                height: 600.0,
                scale: 1.0,
            };
            shell.input(window, area);
            shell.open_path(window, &pdf, OpenFrom::CommandLine);
            shell.settle();
            shell.tiles.as_ref().expect("the store").settle();

            let files = tiles_in(&beside);
            let is = |end: &str| {
                files
                    .iter()
                    .any(|file| file.to_string_lossy().ends_with(end))
            };
            assert!(is(".tile") && !is(".tmp"), "{own}: {files:?}");
            for file in &files {
                let list = text(file).expect("its list");
                match list {
                    Some(list) if cfg!(target_os = "macos") => {
                        let entries: Vec<&str> = list.lines().skip(1).collect();
                        assert!(own && entries.len() == 2, "{own}: {list}");
                        assert!(entries[0].starts_with("user:"), "{list}");
                        assert!(entries[0].contains(":allow:read,write"), "{list}");
                        assert!(entries[1].contains(":everyone:"), "{list}");
                        assert!(entries[1].ends_with(":deny:delete"), "{list}");
                    }
                    Some(list) => {
                        assert!(list.starts_with("D:P"), "{list}");
                        assert!(
                            list.contains(";;;OW)") && !list.contains(";;;WD)"),
                            "{list}"
                        );
                    }
                    None => assert!(!own, "it has the PDF's"),
                }
            }

            shell.quit();
            let far = Instant::now() + Duration::from_secs(60);
            shell.finish_tiles(far, far);
            drop(shell);
            assert!(!beside.exists(), "{own}: the closed file's folder");
            if own && cfg!(target_os = "macos") {
                run("/bin/chmod", &["-N"], &pdf, &[]);
            }
            std::fs::remove_dir_all(&folder).ok();
        }
    }

    /// a document at rest while the memory is short has its drawing around the
    /// window waiting; the report that it is free again begins it, with no other event.
    #[test]
    fn work_goes_on_when_the_memory_is_free_again() {
        use ifpdf_view_commands::{Invocation, Pressure, ZOOM_SET};
        use serde_json::json;

        let folder = std::env::temp_dir().join(format!("ifpdf-view-free-{}", std::process::id()));
        std::fs::remove_dir_all(&folder).ok();
        let (mut shell, window, _file) = real_size_shell("memory-free");
        shell.session.set_rest(std::time::Duration::ZERO);
        shell.on_pressure(Pressure::Warning);
        shell.set_tile_folder(Some(&folder));
        // A page larger than the window: it has a rest around what shows.
        let id = ZOOM_SET.as_str().to_string();
        let settings = json!({ "scale": 8.0 });
        shell.run(window, Invocation { id, settings });
        shell.settle();
        let begun = |shell: &Shell| shell.session().around_running(window);
        assert!(
            !shell.poll() && !begun(&shell),
            "it waits, all else is done"
        );
        shell.on_pressure(Pressure::Normal);
        assert!(begun(&shell), "begun by the report alone");
        shell.settle();
        std::fs::remove_dir_all(&folder).ok();
    }

    /// the shell gives the session its store's folder, and none
    /// without a store; the availability begins by the same.
    #[test]
    fn the_settings_folder_is_the_stores() {
        use std::path::{Path, PathBuf};
        use std::sync::{Arc, Mutex};

        use ifpdf_view_commands::{AbsentRow, Availability, Registrar, Unavailable, ViewExtension};

        use super::Shell;
        use crate::store::Store;
        use crate::view::tests::Stub;

        /// The folder each `begins` was given.
        #[derive(Default)]
        struct Begun(Mutex<Vec<Option<PathBuf>>>);

        impl Availability for Begun {
            fn begins(&self, settings_folder: Option<&Path>) {
                (self.0.lock().expect("whole")).push(settings_folder.map(ToOwned::to_owned));
            }

            fn unavailable(&self, _: &str) -> Option<Unavailable> {
                None
            }

            fn absent(&self) -> Vec<AbsentRow> {
                Vec::new()
            }

            fn revision(&self) -> u64 {
                0
            }
        }

        let folder = std::env::temp_dir().join(format!("ifpdf-view-own-{}", std::process::id()));
        let given = |store: Option<Store>| {
            let begun = Arc::new(Begun::default());
            let mut registrar = Registrar::new();
            registrar
                .add(&ViewExtension)
                .expect("View's extension registers");
            (registrar.availability(begun.clone())).expect("the first");
            let shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, store)
                .expect("the shell starts");
            let own = shell.session().settings_folder().map(ToOwned::to_owned);
            let begun = std::mem::take(&mut *begun.0.lock().expect("whole"));
            (own, begun)
        };
        let own = Some(folder.clone());
        assert_eq!(given(Some(Store::at(&folder))), (own.clone(), vec![own]));
        assert_eq!(given(None), (None, vec![None]));
    }

    /// a first run, with nothing stored, takes this machine's Memory Cache as any other:
    /// under Unlimited each poll gives the tiles what the documents' kept stores leave of the half.
    #[test]
    fn a_first_run_shares_unlimited() {
        use std::sync::Arc;

        use ifpdf_view_commands::{Registrar, ViewExtension};

        use super::Shell;
        use crate::view::tests::Stub;

        const GIB: u64 = 1 << 30;
        let half = ifpdf_host::physical_memory().map(|memory| memory / 2);
        let unlimited = half.filter(|half| *half > 4 * GIB);
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
            .expect("the shell starts");
        shell.set_tile_folder(None);
        let cache = shell.session().tile_cache().clone();
        assert_eq!(cache.bound(), unlimited.unwrap_or(GIB));
        cache.set_bound(3 * GIB);
        shell.poll();
        assert_eq!(cache.bound(), unlimited.unwrap_or(3 * GIB), "at each poll");
    }

    /// closing a document through `Shell::new_with_reclaim` wakes the shell so
    /// `Shell::poll` runs `collect` on the UI thread, polled only once a wake has come;
    /// a worker, neither this thread nor the one that freed the document, runs it too.
    #[test]
    fn reclaim_runs_on_ui_thread_after_document_close() {
        use std::sync::{Arc, mpsc};
        use std::time::{Duration, Instant};

        use ifpdf_view_commands::{Registrar, ViewExtension};

        use super::{Input, OpenFrom, Shell};
        use crate::view::tests::{File, Stub, three_pages};

        const TIMEOUT: Duration = Duration::from_secs(5);

        let file = File::new("reclaim-ui", &three_pages());
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");

        #[derive(Clone, Copy, PartialEq)]
        enum On {
            Interface,
            Freed,
            Worker,
        }
        let main_thread = std::thread::current().id();
        let (seen_tx, seen_rx) = mpsc::channel::<On>();
        let (wake_tx, wake_rx) = mpsc::channel::<()>();
        let wake = Arc::new(move || {
            let _ = wake_tx.send(());
        });
        let collect = Arc::new(move || {
            let thread = std::thread::current();
            let _ = seen_tx.send(match thread.name() {
                _ if thread.id() == main_thread => On::Interface,
                Some("document freed") => On::Freed,
                _ => On::Worker,
            });
        });

        let mut shell = Shell::new_with_reclaim(
            "ifPDF View",
            registrar,
            Arc::new(Stub),
            Some(wake),
            None,
            Some(collect),
        )
        .expect("the shell starts");
        let window = shell.open_window();
        shell.input(
            window,
            Input::Area {
                width: 800.0,
                height: 600.0,
                scale: 1.0,
            },
        );
        shell.open_path(window, file.path(), OpenFrom::CommandLine);
        shell.settle();
        while seen_rx.try_recv().is_ok() {}
        while wake_rx.try_recv().is_ok() {}

        shell.close_window(window);

        let deadline = Instant::now() + TIMEOUT;
        let left = || deadline.saturating_duration_since(Instant::now());
        let mut seen = Vec::new();
        while !seen.contains(&On::Interface) {
            wake_rx
                .recv_timeout(left())
                .expect("the freed document should wake the shell");
            shell.poll();
            seen.extend(seen_rx.try_iter());
        }
        while !seen.contains(&On::Worker) {
            let on = seen_rx.recv_timeout(left());
            seen.push(on.expect("a worker should run collect after document close"));
        }
    }

    /// A module's extension of one tool in Rust, whose click opens
    /// a menu; it counts its calls. It cannot be used while `held`. Its attendant asks for `asks`
    /// at its next turn and for `always` at every one; `holds` makes that turn hold it back; every
    /// turn answers the time `wakes`. `woken` counts the wakes of the loop.
    #[derive(Default)]
    struct Tally {
        calls: std::sync::atomic::AtomicUsize,
        held: std::sync::atomic::AtomicBool,
        holds: std::sync::atomic::AtomicBool,
        asks: std::sync::Mutex<Option<ifpdf_view_commands::Invocation>>,
        always: std::sync::Mutex<Option<ifpdf_view_commands::Invocation>>,
        wakes: std::sync::Mutex<Option<std::time::Instant>>,
        woken: std::sync::atomic::AtomicUsize,
    }

    /// The tally's panel, with a window of its own.
    const SHEET: &str = "tally.sheet";

    /// The tally's attendant.
    struct Watch(std::sync::Arc<Tally>);

    impl ifpdf_view_commands::Attendant for Watch {
        fn turn(
            &mut self,
            cx: &mut ifpdf_view_commands::Attending<'_>,
        ) -> ifpdf_view_commands::Turn {
            use std::sync::atomic::Ordering;
            let window = cx.session().windows().first().copied();
            let asked = self.0.asks.lock().expect("whole").take();
            let always = self.0.always.lock().expect("whole").clone();
            for run in asked.into_iter().chain(always) {
                cx.request(ifpdf_view_commands::WindowRequest::Run { window, run });
            }
            let changed = self.0.holds.swap(false, Ordering::SeqCst);
            if changed {
                self.0.held.store(true, Ordering::SeqCst);
            }
            ifpdf_view_commands::Turn {
                changed,
                wake_at: *self.0.wakes.lock().expect("whole"),
                ..Default::default()
            }
        }
    }

    /// The tally's tool.
    struct Mark(std::sync::Arc<Tally>);

    impl Mark {
        const ID: &str = "tally.mark";

        fn called(&self) {
            (self.0.calls).fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    impl ifpdf_view_commands::Tool for Mark {
        fn spec(&self) -> ifpdf_view_commands::ToolSpec {
            ifpdf_view_commands::ToolSpec {
                id: Mark::ID,
                chord: None,
                icon: ifpdf_view_commands::Icon::NONE,
                toolbar: None,
                shape: ifpdf_view_commands::PointerShape::Cross,
            }
        }

        fn pointer(
            &mut self,
            _: &mut ifpdf_view_commands::ToolContext<'_>,
            e: &ifpdf_view_commands::PointerEvent,
        ) -> ifpdf_view_commands::Reply {
            use ifpdf_view_commands::{Invocation, MenuEntry, PointerKind, Reply, Text};
            self.called();
            if e.kind != PointerKind::Up {
                return Reply::Handled;
            }
            Reply::Menu(vec![MenuEntry::Run {
                label: Text::Plain("Mark".to_string()),
                run: Invocation::bare(ifpdf_view_commands::PAGE_NEXT.as_str()),
                checked: None,
                swatch: None,
            }])
        }

        fn overlay(
            &self,
            _: &ifpdf_view_commands::ToolView<'_>,
            _: &mut ifpdf_view_commands::Overlay,
        ) {
            self.called();
        }
    }

    impl ifpdf_view_commands::Availability for Tally {
        fn unavailable(&self, _: &str) -> Option<ifpdf_view_commands::Unavailable> {
            let held = self.held.load(std::sync::atomic::Ordering::SeqCst);
            held.then(|| ifpdf_view_commands::Unavailable {
                reason: ifpdf_view_commands::Text::Plain("counted out".to_string()),
                more: None,
                action: None,
            })
        }

        fn absent(&self) -> Vec<ifpdf_view_commands::AbsentRow> {
            Vec::new()
        }

        fn revision(&self) -> u64 {
            u64::from(self.held.load(std::sync::atomic::Ordering::SeqCst))
        }
    }

    /// A guest that only declares.
    struct Named(ifpdf_view_extension::Declaration);

    impl ifpdf_view_extension::Guest for Named {
        fn declare(&self) -> ifpdf_view_extension::Declaration {
            self.0.clone()
        }

        fn handle(
            &mut self,
            _: &mut dyn ifpdf_view_extension::Reach,
            request: ifpdf_view_extension::Request,
        ) -> Result<ifpdf_view_extension::Response, ifpdf_view_extension::Failure> {
            use ifpdf_view_extension::{Request, Response, Text, WindowContent};
            Ok(match request {
                Request::Panel { .. } => Response::Content(None),
                Request::Window { .. } => Response::Window(Box::new(WindowContent {
                    title: Text::Plain("Sheet".to_string()),
                    picture: None,
                    above: None,
                    beside: None,
                    status: None,
                })),
                _ => Response::Done,
            })
        }
    }

    /// A shell with the tally, a window of three pages in it, and what picks the tally's tool.
    fn tallied(
        tally: &std::sync::Arc<Tally>,
        name: &str,
    ) -> (
        super::Shell,
        ifpdf_view_commands::WindowId,
        crate::view::tests::File,
        ifpdf_view_commands::Invocation,
    ) {
        use std::sync::Arc;

        use ifpdf_view_commands::{Registrar, ViewExtension};
        use ifpdf_view_extension as wire;

        use super::{Input, OpenFrom, Shell};
        use crate::view::tests::{File, Stub, three_pages};

        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let mut declaration = wire::Declaration::default();
        declaration.about.id = "tally".to_string();
        declaration.about.name = "tally-name".to_string();
        declaration.about.about = "tally-name".to_string();
        declaration.texts = vec![wire::TextTable {
            language: "en".to_string(),
            ftl: "tally-name = Tally\ntool-tally-mark = Count\npanel-tally-sheet = Sheet\n\
                  command-tally-window = Sheet in Its Own Window\n"
                .to_string(),
        }];
        let command = "tally.window".to_string();
        declaration.commands = vec![wire::CommandDecl {
            id: command.clone(),
            settings: serde_json::json!({ "type": "object" }),
            output: serde_json::json!({ "type": "object" }),
            ..Default::default()
        }];
        declaration.panels = vec![wire::PanelDecl {
            id: SHEET.to_string(),
            place: wire::PanelPlace::Side,
            contexts: Vec::new(),
            full_mode: false,
            title: "panel-tally-sheet".to_string(),
            window: Some(wire::OwnWindow { command }),
        }];
        declaration.settings_tabs = vec![wire::SettingsTabDecl {
            id: "tally.tab".to_string(),
            title: "tally-name".to_string(),
            place: wire::SettingsPlace::Page,
        }];
        let own = Arc::clone(tally);
        registrar
            .guest_module_with(
                Arc::new(move || Box::new(Named(declaration.clone()))),
                Box::new(move |r| {
                    r.attendant(Box::new(Watch(own.clone())))?;
                    r.tool(Box::new(move || Box::new(Mark(own.clone()))))
                }),
            )
            .expect("the module registers");
        registrar.availability(tally.clone()).expect("the first");

        let file = File::new(name, &three_pages());
        let woken = Arc::clone(tally);
        let wake: super::Wake = Arc::new(move || {
            (woken.woken).fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), Some(wake), None)
            .expect("the shell starts");
        let window = shell.open_window();
        let area = Input::Area {
            width: 800.0,
            height: 600.0,
            scale: 1.0,
        };
        shell.input(window, area);
        shell.open_path(window, file.path(), OpenFrom::CommandLine);
        shell.settle();
        let pick = ifpdf_view_commands::Invocation {
            id: "tool.pick".to_string(),
            settings: serde_json::json!({ "id": Mark::ID }),
        };
        (shell, window, file, pick)
    }

    /// a command an attendant asks for is run by the poll of its turn, the
    /// tool it picks in hand; a help scene waits for the file it opens; one asked for at every turn
    /// runs once a poll, and the next poll is due at once.
    #[test]
    fn a_command_an_attendant_asks_for_runs_in_its_round() {
        use std::sync::Arc;
        use std::time::Instant;

        use ifpdf_view_commands::{Invocation, PAGE_NEXT};

        use crate::view::tests::{File, three_pages};

        let tally = Arc::new(Tally::default());
        let (mut shell, window, _file, pick) = tallied(&tally, "asked-for");
        let ask = |run| *tally.asks.lock().expect("whole") = Some(run);
        ask(pick);
        assert!(shell.poll(), "a command ran");
        let in_hand = shell.tools.get(&window).map(|tool| tool.spec().id);
        assert_eq!(in_hand, Some(Mark::ID));

        let document = |shell: &super::Shell| shell.session.view(window)?.document();
        let (before, second) = (document(&shell), File::new("asked-too", &three_pages()));
        ask(Invocation {
            id: "file.open".to_string(),
            settings: serde_json::json!({ "path": second.path() }),
        });
        assert!(shell.settle_unless(&|| false));
        assert!(document(&shell) != before, "it is waited for");

        *tally.always.lock().expect("whole") = Some(Invocation::bare(PAGE_NEXT.as_str()));
        assert!(shell.poll(), "a command ran");
        let page = shell.session.view(window).map(|view| view.page());
        assert_eq!(page, Some(2), "one a poll");
        let due = shell.take_wake().is_some_and(|at| at <= Instant::now());
        assert!(due, "the next poll follows at once");
    }




    #[test]
    fn a_tool_of_an_extension_that_went_is_out_of_hand_at_once() {
        use std::sync::Arc;
        use std::sync::atomic::Ordering;

        use ifpdf_view_commands::{Button, HAND, Mods, PointerEvent, PointerKind, SurfacePoint};

        use super::{Input, Shell};

        let tally = Arc::new(Tally::default());
        let (mut shell, window, _file, pick) = tallied(&tally, "went-off");
        shell.run(window, pick);
        let send = |shell: &mut Shell, kind| {
            let event = PointerEvent {
                kind,
                button: (kind != PointerKind::Move).then_some(Button::Secondary),
                mods: Mods::NONE,
                surface: SurfacePoint { x: 400.0, y: 300.0 },
                page: None,
            };
            shell.input(window, Input::Pointer(event));
        };
        let in_hand = |shell: &Shell| shell.tools.get(&window).map(|tool| tool.spec().id);
        send(&mut shell, PointerKind::Down);
        send(&mut shell, PointerKind::Up);
        shell.settle();
        assert_eq!(in_hand(&shell), Some(Mark::ID));
        assert!(shell.menus.contains_key(&window), "its menu");

        tally.holds.store(true, Ordering::SeqCst);
        assert!(shell.poll(), "shown anew");
        assert_eq!(in_hand(&shell), Some(HAND));
        assert!(!shell.menus.contains_key(&window), "its menu closed");
        let calls = tally.calls.load(Ordering::SeqCst);
        send(&mut shell, PointerKind::Move);
        shell.shown(window);
        assert_eq!(tally.calls.load(Ordering::SeqCst), calls, "called again");
    }




    #[test]
    fn a_focus_and_a_close_bring_the_round_an_attendant_waits_for() {
        use std::sync::Arc;
        use std::sync::atomic::Ordering;
        use std::time::{Duration, Instant};

        use ifpdf_view_commands::{RunContext, WindowRequest};

        let tally = Arc::new(Tally::default());
        let (mut shell, window, _file, _) = tallied(&tally, "waited-for");
        *tally.wakes.lock().expect("whole") = Some(Instant::now() + Duration::from_secs(3600));
        assert!(shell.focused(window), "a round learns the time");

        let mut cx = RunContext::new(&mut shell.session, Some(window), &shell.jobs);
        let (panel, on) = (SHEET, true);
        cx.request(WindowRequest::PanelWindow { window, panel, on });
        shell.settle();
        assert!(shell.session.panel_window(window, SHEET));
        let woken = tally.woken.load(Ordering::SeqCst);
        shell.panel_window_closed(window, SHEET);
        assert!(
            tally.woken.load(Ordering::SeqCst) > woken,
            "a round tells the panel's"
        );
        shell.settle();

        let woken = tally.woken.load(Ordering::SeqCst);
        shell.close_window(window);
        assert!(
            tally.woken.load(Ordering::SeqCst) > woken,
            "a round tells the news"
        );
    }

    /// the Settings window says its tab after every round, and the loop is woken only
    /// where that leaves news: once for a tab of an attendant, not for the same one again while its
    /// news waits, once as the window closes.
    #[test]
    fn a_settings_tab_wakes_the_loop_once() {
        use std::sync::Arc;
        use std::sync::atomic::Ordering;

        use ifpdf_view_commands::SettingsTab;

        let tally = Arc::new(Tally::default());
        let (mut shell, ..) = tallied(&tally, "a-tab");
        shell.settle();
        let wakes = |shell: &mut super::Shell, tab| {
            let before = tally.woken.load(Ordering::SeqCst);
            shell.settings_shown(tab);
            tally.woken.load(Ordering::SeqCst) - before
        };
        let tab = Some(SettingsTab::Module("tally.tab"));
        assert_eq!(wakes(&mut shell, tab), 1, "a tab opened");
        assert_eq!(wakes(&mut shell, tab), 0, "the same tab");
        shell.poll();
        assert_eq!(wakes(&mut shell, tab), 0, "told");
        assert_eq!(wakes(&mut shell, None), 1, "the window closed");
        shell.poll();
        assert_eq!(
            wakes(&mut shell, Some(SettingsTab::View)),
            0,
            "nobody's tab"
        );
    }
}
