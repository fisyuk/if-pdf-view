//! The extension points: plain Rust registries in View's own types. View's own
//! features register through the same points as an extension: the ink list is a panel, the
//! ruler is a tool, open and zoom are commands; a point View itself uses cannot rot unseen.
//! Nothing here names a type of the toolkit, so an extension's commands run on a server.

use std::fmt;
use std::sync::Arc;

pub use ifpdf_program::Invocation;
pub use ifpdf_program::content::{
    Content, Control, Ends, EntryRow, EntryTab, EntryTabs, Fact, Graph, GraphLine, GraphMark,
    Hover, Lead, LengthField, NOTE_FIELD, NumberShown, Own, PaletteGroup, PaletteItem, PickOption,
    SettingNote, Stands, Takes, Text, TreeItem, TreeNode,
};
pub use ifpdf_program::input::{Button, KeyEvent};
pub use ifpdf_program::panels::{PanelContext, PanelMeaning, PanelPlace, PanelSpec};
pub use ifpdf_view_extension::Lines;
use ifpdf_view_extension::{Level, Place, PlacePoint};
use serde_json::Value;

use crate::Error;
use crate::keys::{Chord, Key, Mods};
use crate::registry::{
    APPLICATION, Checker, Command, Icon, Registry, Runner, Spec, ToolbarPlace, is_id,
};
use crate::session::attend::Whose;
use crate::session::canvas::CanvasOf;
use crate::session::{Session, WindowId};
use crate::texts::{Language, TextKey, Texts};
use crate::view::Treatment;

/// A set of commands, tools, panels, kinds of selection and texts that registers as one.
pub trait Extension {
    /// The extension's name, which errors use to name it.
    fn name(&self) -> &'static str;
    fn register(&self, r: &mut Registrar) -> Result<(), Error>;
}

/// A point of a page in its default user space, in points. While Simulate Seamless Print is on it
/// may lie past the page's edge, in a copy of it: the numbers the page would have there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PagePoint {
    /// The page, from 1.
    pub page: usize,
    pub x: f64,
    pub y: f64,
}

/// A rectangle of a page in its default user space, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageRect {
    /// The page, from 1.
    pub page: usize,
    pub left: f64,
    pub bottom: f64,
    pub right: f64,
    pub top: f64,
}

/// A point of the document surface, in logical pixels from its top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfacePoint {
    pub x: f64,
    pub y: f64,
}

/// What the pointer did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PointerKind {
    Down,
    Move,
    Up,
    Leave,
    /// A wheel or a trackpad scroll by (dx, dy) logical pixels. `lines`: the system gave it in
    /// lines (or pages), a mouse wheel's steps, which the wheel's rows in Settings › Controls
    /// rule; in pixels, a trackpad's, which moves the page whatever the rows say.
    ///
    Wheel {
        dx: f64,
        dy: f64,
        lines: bool,
    },
    /// An arrow key pressed while the deeper zoom shows the tool's exact point: `surface` is where
    /// the pointer is, (dx, dy) the step, logical pixels. With `takes` what stands there goes by
    /// the step from its own place, however short, by [`Reply::Nudged`]; without it what stands
    /// stays, for the arrows before this one moved the pointer alone. What follows the pointer and
    /// was caught goes from where it was caught, by `Nudged` too. Else `Ignored`, and the pointer
    /// goes by the step alone, as by a `Move`. A press or a release at the place an arrow brought
    /// is meant, however near the one before it: no click's shake. Only for a tool with an exact
    /// point.
    Nudge {
        dx: f64,
        dy: f64,
        takes: bool,
    },
}

/// An event of the pointer over the document surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerEvent {
    pub kind: PointerKind,
    pub button: Option<Button>,
    pub mods: Mods,
    pub surface: SurfacePoint,
    /// Over a page: the page and the point in its default user space.
    pub page: Option<PagePoint>,
}

/// What a tool did with an event.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    Ignored,
    Handled,
    /// Run a command.
    Run(Invocation),
    /// Open the tool's menu at the event's point:
    /// only as the answer to a pointer event; on any other path it is dropped.
    Menu(Vec<MenuEntry>),
    /// Only as the answer to a [`PointerKind::Nudge`]: the thing at the pointer has its new place
    /// at `at` of the surface, where the pointer is told to be from now on; `run` puts it.
    Nudged {
        at: [f64; 2],
        run: Option<Invocation>,
    },
}

/// A row of a tool's menu: what a right click on the tool's own things opens.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuEntry {
    /// A row that runs `run`; `checked` gives it a check mark's place, `swatch` a square of that
    /// color before its label.
    Run {
        label: Text,
        run: Invocation,
        checked: Option<bool>,
        /// A square of this color before the row's label.
        swatch: Option<[u8; 3]>,
    },
    /// A row that opens its `entries` beside it: one level, no submenu in a submenu.
    Submenu {
        label: Text,
        entries: Vec<MenuEntry>,
    },
    /// A line between two groups.
    Separator,
}

/// The pointer a tool shows over the document surface. The Window shows each by the
/// system's own shape where the system has the asked picture, else by its own picture.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PointerShape {
    /// The system's arrow: what a tool that declares nothing shows.
    #[default]
    Arrow,
    /// An open hand.
    Hand,
    /// A closed hand: a drag of the page.
    HandClosed,
    /// A plain lens, no sign inside.
    Lens,
    /// An eyedropper, its hot spot at the tip.
    Eyedropper,
    /// The corner of a dashed frame, its hot spot, and a small eyedropper beside it: an area to
    /// read is dragged from here.
    EyedropperArea,
    /// A thin cross with no circle.
    Cross,
    /// The move pointer: four arrows.
    Move,
    /// The edge of something under the pointer can be dragged up and down: the system's row
    /// resize.
    EdgeLevel,
    /// The same left and right: the system's column resize.
    EdgeUpright,
    /// The same across a line from lower left to upper right, as seen: the system's resize from
    /// upper left to lower right.
    EdgeRising,
    /// The same across a line from upper left to lower right: the system's resize from upper right
    /// to lower left.
    EdgeFalling,
}

impl PointerShape {
    /// Whether it says that a press takes hold of something ([`Tool::claims`]).
    pub(crate) fn takes_hold(self) -> bool {
        use PointerShape::*;
        matches!(
            self,
            Hand | HandClosed | Move | EdgeLevel | EdgeUpright | EdgeRising | EdgeFalling
        )
    }
}

/// What a tool is: its id (the form of a command id), the chord that picks it, its icon, its
/// place on the toolbar and its pointer (`PointerShape::default()`, the arrow, when it declares
/// none). Its title is the message `tool-<id, '.' replaced by '-'>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolSpec {
    pub id: &'static str,
    pub chord: Option<Chord>,
    pub icon: Icon,
    pub toolbar: Option<ToolbarPlace>,
    pub shape: PointerShape,
}

/// What a tool sees while it handles an event.
pub struct ToolContext<'a> {
    session: &'a Session,
    window: WindowId,
}

impl<'a> ToolContext<'a> {
    pub fn new(session: &'a Session, window: WindowId) -> Self {
        ToolContext { session, window }
    }

    pub fn session(&self) -> &Session {
        self.session
    }

    pub fn window(&self) -> WindowId {
        self.window
    }
}

/// What a tool sees while it draws its overlay.
pub struct ToolView<'a> {
    session: &'a Session,
    window: WindowId,
}

impl<'a> ToolView<'a> {
    pub fn new(session: &'a Session, window: WindowId) -> Self {
        ToolView { session, window }
    }

    pub fn session(&self) -> &Session {
        self.session
    }

    pub fn window(&self) -> WindowId {
        self.window
    }
}

/// Where a tool's exact point is now: the deeper zoom shows the
/// artwork around it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Aim {
    /// The tool has none, ever: no switch in its options, Alt is nothing to it.
    Never,
    /// It has one, but not now: a press here would put nothing, or there is no document.
    Away,
    /// The point the next press, or the release of this drag, would put. `line`: the tool places a
    /// line and not a point; its angle as seen, degrees counterclockwise from the level, 0 up to
    /// 180.
    At { point: PagePoint, line: Option<f64> },
}

/// A tool of the document surface: it gets pointer and key events and draws over the
/// document. The Window makes one tool per window.
pub trait Tool: Send {
    fn spec(&self) -> ToolSpec;
    /// The pointer's events over the surface. `Leave` comes with the pointer off the surface and no
    /// button held, and where a press is lost with the focus. The middle button never reaches a tool: the
    /// Window lends the Hand a drag with it, as while plain Space is held. The secondary
    /// button reaches only the picked tool, never one set aside; with no press in progress its
    /// press starts one the tool owns, unless the tool answers `Ignored`.
    ///
    /// The right button is shared by the tools' menus and the quick tools:
    /// a right click on what a tool put on the page (a band, a mark, a held line) opens that
    /// tool's menu, the tool answering [`Reply::Menu`] to its release; the tool's right drag on
    /// its own things stays the tool's. A right click the tool answers `Ignored` belongs to the
    /// surface: nothing today, the quick tools when they come. The Magnifier takes every right
    /// press (zoom out).
    fn pointer(&mut self, cx: &mut ToolContext<'_>, e: &PointerEvent) -> Reply;
    /// A key no widget and no command took. Plain Space never reaches a tool (it lends the
    /// Hand), and a tool's key is ignored while a press is in progress.
    fn key(&mut self, _cx: &mut ToolContext<'_>, _e: &KeyEvent) -> Reply {
        Reply::Ignored
    }
    /// The pointer now, for a tool whose pointer changes; its spec's `shape` by default.
    fn shape(&self, _cx: &ToolView<'_>) -> PointerShape {
        self.spec().shape
    }
    fn overlay(&self, _cx: &ToolView<'_>, _out: &mut Overlay) {}
    /// What the tool options bar shows for the tool; nothing by default.
    fn options(&self, _cx: &ToolView<'_>) -> Option<Content> {
        None
    }
    /// What a double click on the tool's button in the toolbar runs, its first click having
    /// picked the tool; nothing more by default. Asked once, at the registration.
    fn twice(&self) -> Option<Invocation> {
        None
    }
    /// When the tool can be taken in a window, asked once at the registration; none by
    /// default, a tool always available. A tool that cannot be taken shows grayed in the toolbar
    /// and the Tools menu, `tool.pick` refuses it by any route (`tool.unavailable`), and one in
    /// hand that becomes so gives way to the Hand at the next poll.
    fn gate(&self) -> Option<ToolGate> {
        None
    }
    /// The tool's exact point now, after its own rules, by the last pointer event
    /// ([`View::pointer_at`](crate::View::pointer_at)) and the view as it is: with nothing in
    /// progress what a press there would begin with. Pure: it changes nothing and asks for no
    /// drawing. A tool that answers gets the deeper zoom with its switch and its key.
    fn aim(&self, _cx: &ToolView<'_>) -> Aim {
        Aim::Never
    }
    /// Whether a press where the pointer is now is the tool's, whatever else lies there:
    /// asked while an extension has the mouse in areas
    /// over the page. By default the pointer's shape says it: a hand, the arrows of a move and those
    /// of an edge take hold of something. Pure, as [`Tool::aim`].
    fn claims(&self, cx: &ToolView<'_>) -> bool {
        self.shape(cx).takes_hold()
    }
    /// The boxes beside the things the tool found on the page: the Window
    /// places them. The same `Arc` until something in them changes; none by default.
    fn tags(&self, _cx: &ToolView<'_>) -> Option<std::sync::Arc<[Tag]>> {
        None
    }
    /// The box the tool keeps over the document; none by default.
    fn popup(&self, _cx: &ToolView<'_>) -> Option<Popup> {
        None
    }
    /// The menu of the thing the tool holds on the page, asked by a key: the entries a right
    /// click on that thing opens. None by default: the tool holds nothing, or the thing has no menu.
    /// Pure, as [`Tool::aim`].
    fn menu(&self, _cx: &ToolView<'_>) -> Option<ThingMenu> {
        None
    }
}

/// The menu of a thing on the page ([`Tool::menu`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ThingMenu {
    pub entries: Vec<MenuEntry>,
    /// The thing's box on the document's surface, left, top, right, bottom, in logical pixels, as
    /// [`Popup::target`]. It may lie outside the surface in part or whole.
    pub of: [f64; 4],
}

/// A box a tool keeps over the document: its rows, back to back, its outer width, the
/// rectangle it stands by and those it must not cover (surface, logical pixels: left, top,
/// right, bottom). The Window places it; a press on it is a press on the page under it.
/// The first list of rows within its rows gives way: where the box is higher than the room the
/// Window has for it, that list's rows are left out from its end and the Window says how many;
/// any other list stays whole.
#[derive(Clone, Debug, PartialEq)]
pub struct Popup {
    pub rows: Content,
    pub width: f64,
    pub target: [f64; 4],
    pub clear: Vec<[f64; 4]>,
}

/// A box beside a thing found on the page, pressed as a panel is; the Window finds its place.
///
#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    /// The thing's corners in the page's default user space.
    pub corners: [[f64; 2]; 4],
    /// The page, from 1.
    pub page: usize,
    pub rows: Content,
    /// Its frame's and its mark's color, sRGB.
    pub color: [u8; 3],
    pub wrong: bool,
    /// Opened by hand.
    pub first: bool,
    /// One of a series: of a frame its guest shows while the rest is read. The Window
    /// keeps its box where it stands by the thing's page and corners. Not of the interface.
    pub series: bool,
}

/// Where a mark is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Space {
    /// A page's default user space, in points; the page from 1.
    Page(usize),
    /// The same in the page's copy that stands `by` from it, in shown points, while the window
    /// repeats the page: a copy of a mark is the same shape in another space. Not of
    /// the interface.
    Copy { page: usize, by: [f64; 2] },
    /// The document surface, in logical pixels.
    Surface,
}

/// A style of the small palette of marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Guide,
    Measure,
    /// A rectangle in `Space::Surface` with this style is drawn with its stroke on whole device
    /// pixels and a light tint inside; other shapes as the other styles.
    Selection,
    Warning,
    /// Strokes in a color of its own, sRGB, over white as the others: a [`Shape::Band`], a
    /// [`Shape::Ring`], a [`Shape::Frame`], a [`Shape::Line`], a [`Shape::Lines`], a
    /// [`Shape::Rectangle`] or a [`Shape::Polygon`] alone.
    ///
    Color([u8; 3]),
    /// A [`Shape::Line`] or [`Shape::Lines`] dashed in a color of its own, sRGB, over white as
    /// `Color`, or a
    /// [`Shape::Frame`], its dash going on round the corners.
    ///
    Dashed([u8; 3]),
    /// A sign of View's own at the page, in [`Space::Surface`]: a
    /// [`Shape::Polygon`] filled, its edge inside its outline, a [`Shape::Line`] a part of the mark
    /// on it; red and white of an error, yellow and dark of a warning. Not of the interface.
    /// A [`Shape::Frame`] in [`Space::Page`] has the same colors: red over white of an error, yellow
    /// dashes over dark of a warning, its sides kept in the window with the object.
    Sign(Level),
}

/// The shape of a mark, in the coordinates of its space.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Line([f64; 2], [f64; 2]),
    /// Many segments in one mark, shared from the extension to
    /// the Window: where they meet, the white of one never cuts the color of another.
    Lines(Lines),
    Rectangle {
        left: f64,
        bottom: f64,
        right: f64,
        top: f64,
    },
    Polygon(Vec<[f64; 2]>),
    /// A box of lines beside `at`, on the side away from `from`, both in the mark's space; the
    /// Window resolves the lines by its texts. Only the first `Label` of an overlay is drawn.
    Label {
        at: [f64; 2],
        from: [f64; 2],
        lines: Vec<Text>,
    },
    /// A numbered disk 16 logical pixels across with its center at `at`, wider from 100
    /// on; in `Style::Color` that color's, else that of a measured point.
    Number {
        at: [f64; 2],
        n: u16,
    },
    /// The letter of a point linked files are aligned by: a disk as [`Shape::Number`]'s with
    /// `letter` in white; white with the letter in its color while the point is not `whole`. Not of the
    /// interface.
    Letter {
        at: [f64; 2],
        letter: Text,
        whole: bool,
    },
    /// A band over the whole view: through `from` and
    /// `to` two lines at `angle` degrees on the surface, counterclockwise from the level, 0 up to
    /// 180 (90 upright), from edge to edge, both outside the band; outside them the page faded
    /// toward white by `fading` percent. With no `to`, one line.
    Band {
        from: [f64; 2],
        to: Option<[f64; 2]>,
        angle: f64,
        fading: u8,
    },
    /// The handle that turns a band: a ring 10 across, its edge
    /// 2 in the mark's color, white inside it and 1 of white outside it, centered at `at`; in
    /// `Space::Surface`, `Style::Color`.
    Ring {
        at: [f64; 2],
    },
    /// A frame around a thing found on the page: 1 logical
    /// pixel wide, 3 while `strong`, in the mark's color, 1 of white beyond it, 2 outside the
    /// corners; a thing of less than 8 on its longer side has a square of 8 around its middle.
    /// In [`Style::Color`], or dashed in [`Style::Dashed`], the white solid; or in
    /// [`Style::Sign`], the stroke and the line beyond it in the colors of its level.
    Frame {
        corners: [[f64; 2]; 4],
        strong: bool,
    },
}

/// One mark of an overlay.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub space: Space,
    pub shape: Shape,
    pub style: Style,
}

/// What a tool draws over the document: a list of marks; the Window draws it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overlay {
    pub marks: Vec<Mark>,
}

impl Overlay {
    pub fn push(&mut self, mark: Mark) {
        self.marks.push(mark);
    }
}

/// What a panel sees while it builds its content.
pub struct PanelView<'a> {
    session: &'a Session,
    window: WindowId,
    panel: Option<&'a str>,
}

impl<'a> PanelView<'a> {
    pub fn new(session: &'a Session, window: WindowId) -> Self {
        PanelView {
            session,
            window,
            panel: None,
        }
    }

    /// The view of the panel `id`: [`PanelView::full`] reads its section.
    pub fn of(mut self, id: &'a str) -> Self {
        self.panel = Some(id);
        self
    }

    /// The panel's section is in its full mode in the window's arrangement.
    pub fn full(&self) -> bool {
        self.panel.is_some_and(|id| {
            self.session
                .layout(self.window)
                .and_then(|a| a.section(id))
                .is_some_and(|section| section.full)
        })
    }

    pub fn session(&self) -> &Session {
        self.session
    }

    pub fn window(&self) -> WindowId {
        self.window
    }
}

/// What holds in a window for its panels' contexts.
#[derive(Clone, Copy)]
pub struct Holding<'a> {
    /// The window's current tool.
    pub tool: &'a str,
    /// The session and the window a panel's guest is asked through ([`Session::holding`]).
    pub(crate) asks: Option<(&'a Session, WindowId)>,
    /// No guest is asked: one that View has not stopped is taken to say yes ([`Session::in_sight`]).
    pub(crate) unasked: bool,
}

impl<'a> Holding<'a> {
    /// The tool alone: with nobody to ask, no panel offered by its guest's answer is.
    pub fn tool(tool: &'a str) -> Holding<'a> {
        Holding {
            tool,
            asks: None,
            unasked: false,
        }
    }

    /// The panel `spec` shows in this: it names no context, or one of its contexts holds. Its guest
    /// is asked at an [`PanelContext::Asked`] alone.
    #[doc(hidden)]
    pub fn shows(self, spec: &PanelSpec) -> bool {
        // On the tab Differences there are View's own alone.
        let off = (self.asks).is_some_and(|(session, window)| {
            session.is_differences(window) && session.of_another(spec.id)
        });
        if off {
            return false;
        }
        spec.contexts.is_empty()
            || spec.contexts.iter().any(|context| match context {
                PanelContext::Tool(id) => *id == self.tool,
                PanelContext::Asked => {
                    (self.asks).is_some_and(|(session, window)| match self.unasked {
                        true => session.guest_runs(spec.id),
                        false => session.guest_offers(window, spec.id),
                    })
                }
                PanelContext::Compared => {
                    (self.asks).is_some_and(|(session, window)| session.compares(window))
                }
                PanelContext::Drawing => {
                    (self.asks).is_some_and(|(session, window)| session.layers_aside(window))
                }
                // A context this crate does not know does not hold.
                _ => false,
            })
    }
}

/// The refusal of `panel` of `source` in the place [`PanelPlace::Structure`].
pub(crate) fn no_place(panel: &str, source: &str) -> Error {
    (Error::new("panel.place").arg("panel", panel)).arg("source", source)
}

/// A panel beside the document.
pub trait Panel: Send + Sync {
    fn spec(&self) -> PanelSpec;
    fn content(&self, cx: &PanelView<'_>) -> Content;
}

/// What a quality control tool does, the palette's groups in their order.
///
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CheckGroup {
    /// It finds places of the page.
    Find,
    /// It shows the page as a fault of the print would make it.
    Simulate,
}

/// What a quality control tool is: its id (the form of a command id), its group and its icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckSpec {
    pub id: &'static str,
    pub group: CheckGroup,
    pub icon: Icon,
}

/// A quality control tool: an icon of the Quality Control section, its settings while
/// it is on, its part of the status line. At most one is on in a window ([`crate::CHECK_PICK`]).
/// Its name is the message `check-<id, '.' replaced by '-'>`, the menu's form its attribute
/// `.menu`.
pub trait Check: Send + Sync {
    fn spec(&self) -> CheckSpec;
    /// The lines under the icons while it is on; the first begins with the tool's name.
    /// As many at every state: a section whose number of lines changed is made again whole.
    fn settings(&self, cx: &PanelView<'_>) -> Vec<Content>;
    /// What a file dropped on the window runs while the check is on; `None`: it is opened.
    ///
    fn takes(&self, _path: &str) -> Option<Invocation> {
        None
    }
    /// What the check sees and what it cannot, the tip of its first amount; none by default.
    fn note(&self, _cx: &PanelView<'_>) -> Option<Text> {
        None
    }
    /// The status line's part while it is on.
    fn status(&self, cx: &PanelView<'_>) -> Text;
    /// What it draws over the document while it is on, under what the tool in hand draws.
    fn overlay(&self, _cx: &PanelView<'_>, _out: &mut Overlay) {}
    /// The tool its section holds: the section opened puts it
    /// in the hand, closed gives the tool before back; none by default.
    fn tool(&self) -> Option<&'static str> {
        None
    }
    /// Its part of the window's treatment while it is on: marks, print or a shift; none by
    /// default.
    fn treatment(&self, _session: &Session, _window: WindowId) -> TreatmentPart {
        TreatmentPart::default()
    }
}

/// A quality control tool's part of a window's treatment ([`Check::treatment`]), whole only
/// inside View.
#[derive(Debug, Default)]
pub struct TreatmentPart(pub(crate) Treatment);

/// A field of the composite an extension fills whatever the check in use:
/// `Repeat` for every window, a second owner of it refused at
/// registration; `Outlines` for the windows in a mode of its own ([`ModeEntry`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TreatField {
    Repeat,
    Outlines,
}

impl TreatField {
    pub(crate) fn name(self) -> &'static str {
        match self {
            TreatField::Repeat => "repeat",
            TreatField::Outlines => "outlines",
        }
    }
}

/// A mode of the window beside Preview as registered: the id of its command, its extension and
/// who answers for it.
#[derive(Clone)]
pub(crate) struct ModeEntry {
    pub id: &'static str,
    pub source: &'static str,
    pub owner: Arc<dyn ModeOwner>,
}

/// What a mode's extension answers for it.
pub(crate) trait ModeOwner: Send + Sync {
    /// The mode `id`'s own line of the options bar in `window`; none once the extension is stopped.
    fn options(&self, session: &Session, window: WindowId, id: &str) -> Option<Vec<Content>>;
    /// Why the mode does not go on: its extension is stopped.
    fn stopped(&self) -> Option<Error>;
}

/// The owner of a [`TreatField`]: its part of the window's treatment, asked while its extension
/// is on.
pub(crate) trait FieldOwner: Send + Sync {
    fn treatment(&self, session: &Session, window: WindowId) -> Treatment;
}

/// A switch that stands in the Quality Control section beside any quality control tool:
/// its id, its palette entry as a group joined to the one before
/// it and its rows, and its part of the status line.
pub(crate) trait Switch: Send + Sync {
    fn id(&self) -> &'static str;
    /// Its palette entry, a group of its own joined to the one before it, and its rows under the
    /// settings of the tool in use; none while the window shows no entry of it.
    fn part(&self, cx: &PanelView<'_>) -> Option<(PaletteGroup, Vec<Content>)>;
    /// Its part of the window's status line, none while it has none.
    fn status(&self, session: &Session, window: WindowId) -> Option<Text>;
}

/// A switch as registered: its extension and the switch.
#[derive(Clone)]
pub(crate) struct SwitchEntry {
    pub source: &'static str,
    pub switch: Arc<dyn Switch>,
}

/// An arrangement of the panels by name as registered: its extension and what it hides.
#[derive(Clone)]
pub(crate) struct ArrangementEntry {
    pub source: &'static str,
    pub id: &'static str,
    /// The drawers and sections not shown until the person shows them.
    pub hidden: Vec<String>,
}

/// A field's owner as registered: its extension, its field and the owner.
#[derive(Clone)]
pub(crate) struct FieldEntry {
    pub source: &'static str,
    pub field: TreatField,
    pub owner: Arc<dyn FieldOwner>,
}

/// What a tool reads of the document while it is in hand:
/// View keeps each ready for the tool in hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToolRead {
    /// The painted edges (the page's geometry walked).
    Geometry,
    /// The live text (the page's letters read).
    Letters,
    /// The plates' samples: the treatment's filter of images applies.
    Samples,
}

/// What says whether a tool in hand wants one of its registered reads now: a guest's tool asked
/// by `Request::Reads` (the Size Gauge's edges wait on its catch).
pub(crate) trait ReadsWhen: Send + Sync {
    /// Whether the tool in hand in `window` wants `read` now.
    fn wants(&self, session: &Session, window: WindowId, read: ToolRead) -> bool;
}

/// A read of a tool's, as registered: the tool's id, the read, and what says when the tool wants
/// it (none: always while it is in hand).
#[derive(Clone)]
pub(crate) struct ReadEntry {
    pub tool: &'static str,
    pub read: ToolRead,
    pub when: Option<Arc<dyn ReadsWhen>>,
}

/// An object an extension lets the person select: its kind and its JSON, so a command's
/// settings and a step of an action can carry it.
pub trait ExtSelection: Send + Sync + fmt::Debug {
    /// The name of its [`SelectionKind`].
    fn kind(&self) -> &'static str;
    fn to_json(&self) -> Value;
}

/// What is selected.
#[non_exhaustive]
#[derive(Debug, Default)]
pub enum Selection {
    #[default]
    None,
    Point(PagePoint),
    Area(PageRect),
    Other(Box<dyn ExtSelection>),
}

/// A kind of selection an extension brings (the form of a command id).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectionKind {
    pub name: &'static str,
}

/// The chords the systems' menus own: F10 opens the menu bar on Windows and Linux, ⌘H and
/// ⌥⌘H hide on macOS. Refused on every system, so a command has the same chords on all three.
const RESERVED: [Chord; 3] = [
    Chord::new(Mods::NONE, Key::F10),
    Chord::new(Mods::PRIMARY, Key::H),
    Chord::new(Mods::PRIMARY.with(Mods::ALT), Key::H),
];

pub(crate) fn reserved(chord: Option<Chord>, id: &str) -> Result<(), Error> {
    match chord {
        Some(chord) if RESERVED.contains(&chord) => Err(Error::new("command.reserved")
            .arg("chord", chord)
            .arg("id", id)),
        _ => Ok(()),
    }
}

/// Plain Space lends the Hand in every tool: a command or a tool given it could
/// never run by it.
pub(crate) fn space(chord: Option<Chord>, id: &str) -> Result<(), Error> {
    match chord {
        Some(chord) if chord == Chord::new(Mods::NONE, Key::Space) => {
            Err(Error::new("command.chord")
                .arg("chord", chord)
                .arg("id", id)
                .arg("taken", crate::viewing::HAND))
        }
        _ => Ok(()),
    }
}

/// Whether a tool can be taken in a window now ([`Tool::gate`]): read from the session, and from
/// the state of the tool's own extension. Asked at each look at the toolbar and the menus.
pub type ToolGate = Arc<dyn Fn(&Session, WindowId) -> bool + Send + Sync>;

/// A factory of a tool: one tool per window.
pub type ToolFactory = Box<dyn Fn() -> Box<dyn Tool> + Send + Sync>;

struct PanelEntry {
    source: &'static str,
    stand: Stand,
    spec: PanelSpec,
    panel: Box<dyn Panel>,
}

struct CheckEntry {
    source: &'static str,
    stand: Stand,
    id: &'static str,
    check: Arc<dyn Check>,
}

struct ToolEntry {
    source: &'static str,
    stand: Stand,
    spec: ToolSpec,
    twice: Option<Invocation>,
    gate: Option<ToolGate>,
    make: ToolFactory,
    /// A guest declares it: its gate is given apart ([`Registrar::gate`]).
    declared: bool,
}

/// Where a tool, a check or a panel stands among those of its point.
#[derive(Clone, Default)]
struct Stand {
    /// Its place in View's order of the point, or that of what it stands behind; the order's
    /// length for every other.
    rank: usize,
    /// The id its extension put it behind.
    after: Option<String>,
}

/// Where an entry `id` goes among `taken`, those of its point registered so far, each with whether
/// it may stand behind it, and how it stands there:
/// an id of `order`, View's own, in its order whichever extension registers it, so
/// a built-in extension, registered after the core, keeps its tools' places in the Tools menu and
/// its panels' in the frame. Any other goes right behind `after` and behind what already stands
/// there by it, and takes the rank of `after`, so an id of `order` registered later still finds
/// its place; without one, or where nobody registered it, at the end.
fn place(
    order: &[&str],
    id: &str,
    after: Option<&str>,
    taken: &[(&str, &Stand, bool)],
) -> (usize, Stand) {
    let listed = order.iter().position(|own| *own == id);
    if let Some(after) = after.filter(|_| listed.is_none()) {
        let at = (taken.iter()).position(|(other, _, near)| *near && *other == after);
        if let Some(at) = at {
            let mut block = vec![after];
            for (other, stand, _) in taken.iter().skip(at + 1) {
                if !(stand.after.as_deref()).is_some_and(|after| block.contains(&after)) {
                    break;
                }
                block.push(other);
            }
            let stand = Stand {
                rank: taken
                    .get(at)
                    .map_or(order.len(), |(_, stand, _)| stand.rank),
                after: Some(after.to_string()),
            };
            return (at + block.len(), stand);
        }
        tracing::warn!(
            id,
            after,
            "a place behind what nobody registered: at the end"
        );
    }
    let rank = listed.unwrap_or(order.len());
    let at = (taken.iter())
        .position(|(_, stand, _)| stand.rank > rank)
        .unwrap_or(taken.len());
    (at, Stand { rank, after: None })
}

/// Where extensions register; the application holds one.
pub struct Registrar {
    current: &'static str,
    extensions: Vec<&'static str>,
    registry: Registry,
    texts: Texts,
    /// The program's id, with which the names of the files it suggests begin; `None`: View's own.
    program: Option<String>,
    tools: Vec<ToolEntry>,
    panels: Vec<PanelEntry>,
    checks: Vec<CheckEntry>,
    fields: Vec<FieldEntry>,
    /// The modes of the window beside Preview.
    modes: Vec<ModeEntry>,
    switches: Vec<SwitchEntry>,
    arrangements: Vec<ArrangementEntry>,
    formats: Vec<crate::guest::Format>,
    finders: Vec<crate::session::held_frame::FinderEntry>,
    picks: Vec<crate::session::quality::PickEntry>,
    canvases: Vec<Arc<crate::session::canvas::Maker>>,
    reads: Vec<ReadEntry>,
    kinds: Vec<(&'static str, SelectionKind)>,
    guests: Vec<Arc<crate::guest::Hosted>>,
    /// The signed extensions the loader refused.
    refused: Vec<crate::Refused>,
    /// The places the guest registered now declares.
    places: Vec<Place>,
    /// The built-in extensions left out ([`crate::ViewWithout`]).
    left_out: &'static [&'static str],
    /// While the base registers: the commands a program takes of View's own ([`crate::base::Base`]).
    only: Option<&'static [crate::CommandId]>,
    /// The panel in the middle of the program's window ([`Registrar::middle`]).
    middle: Option<String>,
    /// What the window has beside it ([`Registrar::edges`]).
    pub(crate) edges: crate::Edges,
    /// The toolbars the program gives ([`Registrar::toolbar`]).
    pub(crate) toolbars: crate::session::toolbar::Toolbars,
    /// How many tables of texts were added.
    tables: usize,
    /// While a module's own part registers: the border of its extension, which each command, tool
    /// and pick it adds is called within.
    border: Option<crate::guest::Border>,
    /// While a built-in's own part registers: its border, for its attendant alone. Its commands
    /// answer a panic each by itself.
    part: Option<crate::guest::Border>,
    /// The attendants, until a session takes them ([`Registrar::give_points`]).
    attendants: std::sync::Mutex<Vec<crate::session::attend::Entry>>,
    /// Each attendant registered: its id, and who registered it.
    attending: Vec<(&'static str, &'static str)>,
    /// The argument names of the native guests' texts.
    names: crate::guest::Names,
    /// The hints of the commands' checkboxes, by the command's id.
    hints: crate::guest::Hints,
    /// Who says what the extensions not of View's lack, and who registered it.
    availability: Option<(&'static str, crate::availability::Provider)>,
}

impl Default for Registrar {
    fn default() -> Self {
        Registrar {
            current: APPLICATION,
            extensions: Vec::new(),
            registry: Registry::new(),
            texts: crate::builtin::first_texts(),
            program: None,
            tools: Vec::new(),
            panels: Vec::new(),
            checks: Vec::new(),
            fields: Vec::new(),
            modes: Vec::new(),
            switches: Vec::new(),
            arrangements: Vec::new(),
            formats: Vec::new(),
            finders: Vec::new(),
            picks: Vec::new(),
            canvases: Vec::new(),
            reads: Vec::new(),
            kinds: Vec::new(),
            guests: Vec::new(),
            refused: Vec::new(),
            places: Vec::new(),
            left_out: &[],
            only: None,
            middle: None,
            edges: crate::Edges::default(),
            toolbars: Default::default(),
            tables: 0,
            border: None,
            part: None,
            attendants: std::sync::Mutex::default(),
            attending: Vec::new(),
            names: Arc::new(std::sync::RwLock::new(crate::guest::view_names())),
            hints: crate::guest::Hints::default(),
            availability: None,
        }
    }
}

impl Registrar {
    pub fn new() -> Registrar {
        Registrar::default()
    }

    /// Whose registrar it is: the program's stable id, with which the names of the files it suggests
    /// begin, and its name, `app` in every message asked for without that argument. Without a call
    /// both are View's own.
    pub fn program(&mut self, id: &str, name: &str) {
        self.program = Some(id.to_string());
        self.texts.name_program(name);
    }

    /// Registers an extension; refuses a name already registered and whatever its `register`
    /// refuses. A refusal stops the application's start: after a refusal the registrar is not
    /// used, since it may hold part of the refused extension.
    pub fn add(&mut self, extension: &dyn Extension) -> Result<(), Error> {
        let name = extension.name();
        self.name_free(name)?;
        self.extensions.push(name);
        let before = std::mem::replace(&mut self.current, name);
        let places = std::mem::take(&mut self.places);
        let result = extension.register(self);
        self.current = before;
        self.places = places;
        result
    }

    /// Refuses the name of an extension registered, and that of an attendant of the program.
    pub(crate) fn name_free(&self, name: &str) -> Result<(), Error> {
        if self.extensions.contains(&name) {
            return Err(Error::new("extension.taken").arg("name", name));
        }
        match self.attending.iter().find(|(id, _)| *id == name) {
            Some((_, first)) => Err(Error::new("point.taken")
                .arg("point", "extension")
                .arg("name", name)
                .arg("second", name)
                .arg("first", first)),
            None => Ok(()),
        }
    }

    /// Registers the attendant of the own part registered now ([`crate::OwnPart`]), under its
    /// extension's id: `extension.failed` outside of one, `point.taken` for a second.
    pub fn attendant(&mut self, attendant: Box<dyn crate::Attendant>) -> Result<(), Error> {
        match (self.border.clone(), self.part.clone()) {
            (Some(border), _) | (None, Some(border)) => {
                self.attends(border, Whose::Extension, attendant)
            }
            (None, None) => Err(Error::new("extension.failed")
                .arg("id", self.current)
                .arg("reason", "an attendant outside of an own part")),
        }
    }

    /// Registers who makes the parts of the canvas `id` in `panel`, one of the guest's whose own part
    /// registers now ([`crate::OwnPart`]): one part for each place the panel's content names the canvas
    /// in, a section and an own window apart. `extension.failed` outside of an own part and for a panel
    /// the guest does not declare, `point.taken` for a second of one panel and id.
    pub fn canvas(
        &mut self,
        panel: &'static str,
        id: &'static str,
        make: crate::CanvasMaker,
    ) -> Result<(), Error> {
        let border = self.canvas_border()?;
        let its = |entry: &PanelEntry| entry.source == border.id && entry.spec.id == panel;
        if !self.panels.iter().any(its) {
            let reason = format!("the canvas `{id}` of `{panel}`, no panel it declares");
            return Err(Error::new("extension.failed")
                .arg("id", border.id)
                .arg("reason", reason));
        }
        let of = CanvasOf::Panel { panel, id };
        self.add_canvas(format!("{panel}/{id}"), border, of, None, make)
    }

    /// Registers who makes the parts of the canvas over the page of the guest whose own part registers
    /// now ([`crate::OwnPart`]): one part for each document window, which shows one page. `name` is what
    /// a screen reader calls it. `extension.failed` outside of an own part, `point.taken` for a second of
    /// one extension: its layers do what two canvases would.
    ///
    /// It lies over the page's picture and under what View and the tools draw there; those of several
    /// extensions lie in the order of the registration, the first lowest. It stands while its window
    /// shows a document and its extension is on, and has the mouse in the areas it names alone
    /// ([`ifpdf_view_extension::canvas::Canvas::areas`]). What is printed, exported and shown in small
    /// has nothing of it, and every tool of View's reads the page: **under a picture that covers the
    /// page the densitometer, the ruler and the lens say and show what the page has**, so a program does
    /// not promise its own values there. The module [`ifpdf_view_extension::canvas`] has an example.
    pub fn page_canvas(&mut self, name: Text, make: crate::CanvasMaker) -> Result<(), Error> {
        let border = self.canvas_border()?;
        let of = CanvasOf::Page(border.id);
        self.add_canvas(border.id.to_string(), border, of, Some(name), make)
    }

    /// The border of the own part that registers now, for a canvas of it.
    fn canvas_border(&self) -> Result<crate::guest::Border, Error> {
        let border = self.border.clone().or_else(|| self.part.clone());
        border.ok_or_else(|| {
            Error::new("extension.failed")
                .arg("id", self.current)
                .arg("reason", "a canvas outside of an own part")
        })
    }

    /// Adds a canvas, `called` so where it is a second one.
    fn add_canvas(
        &mut self,
        called: String,
        border: crate::guest::Border,
        of: CanvasOf,
        name: Option<Text>,
        make: crate::CanvasMaker,
    ) -> Result<(), Error> {
        if let Some(first) = self.canvases.iter().find(|canvas| canvas.of == of) {
            return Err(Error::new("point.taken")
                .arg("point", "canvas")
                .arg("name", called)
                .arg("second", border.id)
                .arg("first", first.border.id));
        }
        self.canvases.push(Arc::new(crate::session::canvas::Maker {
            border,
            of,
            name,
            make,
        }));
        Ok(())
    }

    /// The canvases registered with no part made yet, for the thread of the windows; `wake` wakes its
    /// loop, as it does for the attendants ([`crate::jobs::Jobs::waker`]).
    pub fn canvas_parts(&self, wake: crate::jobs::Wake) -> crate::CanvasParts {
        crate::CanvasParts::new(self.canvases.clone(), wake)
    }

    /// Registers an attendant of the whole program, beside no guest, under an id of its own: it is
    /// on for the program's life, and is stopped alone. `extension.failed` while an own part
    /// registers and for an id out of the form of an extension's, `point.taken` for the id of an
    /// extension or of another such attendant.
    pub fn program_attendant(
        &mut self,
        id: &'static str,
        attendant: Box<dyn crate::Attendant>,
    ) -> Result<(), Error> {
        let failed = |id: &str, reason: &str| {
            Err(Error::new("extension.failed")
                .arg("id", id)
                .arg("reason", reason))
        };
        if let Some(border) = self.border.as_ref().or(self.part.as_ref()) {
            return failed(
                border.id,
                "its own part registers an attendant of the program",
            );
        }
        if !crate::guest::extension_id(id) {
            return failed(id, "an attendant's id out of the form of an extension's");
        }
        if self.extensions.contains(&id) {
            return Err(Self::second_attendant(id, self.current, id));
        }
        self.attends(crate::guest::Border::alone(id), Whose::Program, attendant)
    }

    /// Keeps an attendant called within `border`; one an id.
    fn attends(
        &mut self,
        border: crate::guest::Border,
        whose: Whose,
        attendant: Box<dyn crate::Attendant>,
    ) -> Result<(), Error> {
        let id = border.id;
        if let Some((_, first)) = self.attending.iter().find(|(taken, _)| *taken == id) {
            return Err(Self::second_attendant(id, self.current, first));
        }
        self.attending.push((id, self.current));
        (self.attendants.get_mut())
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(crate::session::attend::Entry::new(border, whose, attendant));
        Ok(())
    }

    /// The refusal of an attendant under an id that is taken.
    fn second_attendant(id: &str, second: &str, first: &str) -> Error {
        Error::new("point.taken")
            .arg("point", "attendant")
            .arg("name", id)
            .arg("second", second)
            .arg("first", first)
    }

    /// The places of the guest registered now, for its tools, checks and panels.
    pub(crate) fn stand_by(&mut self, places: &[Place]) {
        self.places = places.to_vec();
    }

    /// What the guest registered now puts its `id` of `point` behind.
    fn after(&self, point: PlacePoint, id: &str) -> Option<&str> {
        (self.places.iter())
            .find(|place| place.point == point && place.id == id)
            .map(|place| place.after.as_str())
    }

    /// The built-in extensions left out.
    pub(crate) fn leave_out(&mut self, ids: &'static [&'static str]) {
        self.left_out = ids;
    }

    pub(crate) fn left_out(&self) -> &'static [&'static str] {
        self.left_out
    }

    /// Runs `register`, of whose commands those of `ids` alone are registered: any other does not
    /// exist, and its chord is free.
    pub(crate) fn only(
        &mut self,
        ids: &'static [crate::CommandId],
        register: impl FnOnce(&mut Registrar) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.only = Some(ids);
        let done = register(self);
        self.only = None;
        done
    }

    /// Runs a built-in's own part, whose attendant is called within `border`.
    pub(crate) fn built_in_part(
        &mut self,
        border: crate::guest::Border,
        own: crate::OwnPart,
    ) -> Result<(), Error> {
        self.part = Some(border);
        let done = own(self);
        self.part = None;
        done
    }

    /// Puts what is registered from now on within `border`, or within none; gives the one before.
    pub(crate) fn bordered(
        &mut self,
        border: Option<crate::guest::Border>,
    ) -> Option<crate::guest::Border> {
        std::mem::replace(&mut self.border, border)
    }

    /// How many there are of each thing an own part may not add ([`crate::OwnPart`]).
    pub(crate) fn beside_own_parts(&self) -> [(&'static str, usize); 7] {
        [
            ("an extension", self.extensions.len()),
            ("a panel", self.panels.len()),
            ("a quality control tool", self.checks.len()),
            ("a kind of selection", self.kinds.len()),
            ("a refused extension", self.refused.len()),
            ("a table of texts", self.tables),
            (
                "a provider of the availability",
                usize::from(self.availability.is_some()),
            ),
        ]
    }

    /// Registers who says which of a module's extensions, and of those from outside, cannot be used
    /// now; one a program: a second is refused (`point.taken`),
    /// and one that names a built-in extension View has not ([`crate::Availability::built_in`]).
    pub fn availability(&mut self, by: Arc<dyn crate::Availability>) -> Result<(), Error> {
        if let Some((first, _)) = &self.availability {
            return Err(Error::new("point.taken")
                .arg("point", "provider")
                .arg("name", "availability")
                .arg("second", self.current)
                .arg("first", first));
        }
        let by = crate::availability::Provider::new(by)?;
        self.availability = Some((self.current, by));
        Ok(())
    }

    /// The one set of argument names of the native guests' texts.
    pub(crate) fn native_names(&self) -> &crate::guest::Names {
        &self.names
    }

    /// The hints of the commands' checkboxes, those registered later too.
    pub(crate) fn hints(&self) -> &crate::guest::Hints {
        &self.hints
    }

    /// Registers a command; of every chord of it refuses one the systems' menus own
    /// (`command.reserved`), plain Space and one a tool already holds (`command.chord`), then
    /// whatever [`Registry::add`] refuses. While the base registers, one that is not of its list is
    /// passed by ([`crate::base::Base`]).
    pub fn command<C: Command>(&mut self, command: C) -> Result<(), Error> {
        let spec = command.spec();
        if self.only.is_some_and(|ids| !ids.contains(&spec.id)) {
            return Ok(());
        }
        self.chords_free(&spec)?;
        if let Some(hint) = spec.hinted() {
            (self.hints.write())
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(spec.id.as_str(), hint);
        }
        match &self.border {
            Some(border) => (self.registry).add_from(self.current, border.command(command)),
            None => self.registry.add_from(self.current, command),
        }
    }

    /// Registers a command by its spec, schemas and runner: an extension's over the interface;
    /// refuses as [`Registrar::command`] does.
    pub(crate) fn command_entry(
        &mut self,
        spec: Spec,
        settings: Value,
        output: Value,
        run: Runner,
        checked: Checker,
    ) -> Result<(), Error> {
        self.chords_free(&spec)?;
        self.registry
            .add_entry(self.current, spec, settings, output, run, checked)
    }

    /// Of every chord of a command refuses one the systems' menus own, plain Space and one a tool
    /// already holds.
    fn chords_free(&self, spec: &Spec) -> Result<(), Error> {
        let id = spec.id.as_str();
        for chord in spec.chords() {
            reserved(Some(chord), id)?;
            space(Some(chord), id)?;
            if let Some(tool) = self.tools.iter().find(|t| t.spec.chord == Some(chord)) {
                return Err(Error::new("command.chord")
                    .arg("chord", chord)
                    .arg("id", id)
                    .arg("taken", tool.spec.id));
            }
        }
        Ok(())
    }

    /// The first words of every id registered so far (commands, tools, panels, quality control
    /// tools, extensions): an outside extension's id may begin with none of them.
    pub(crate) fn prefixes(&self) -> std::collections::BTreeSet<&str> {
        let first = |id: &'static str| id.split('.').next().unwrap_or(id);
        (self.registry.specs().map(|s| first(s.id.as_str())))
            .chain(self.tools.iter().map(|t| first(t.spec.id)))
            .chain(self.panels.iter().map(|p| first(p.spec.id)))
            .chain(self.checks.iter().map(|c| first(c.id)))
            .chain(self.extensions.iter().map(|e| first(e)))
            .collect()
    }

    /// The guests registered over the interface, in order.
    pub fn guests(&self) -> &[Arc<crate::guest::Hosted>] {
        &self.guests
    }

    /// The ids of the pages of settings the guests declared, in order, wherever they stand.
    pub fn settings_tabs(&self) -> impl Iterator<Item = &'static str> + '_ {
        (self.guests.iter()).flat_map(|guest| guest.tabs().iter().map(|tab| tab.id))
    }

    /// Lists a signed extension the loader refused, with its reason, for the Extensions tab;
    /// nothing of it registers.
    pub fn refused(&mut self, refused: crate::Refused) {
        self.refused.push(refused);
    }

    pub(crate) fn keep_guest(&mut self, hosted: Arc<crate::guest::Hosted>) {
        self.guests.push(hosted);
    }

    /// Registers a tool by its factory; makes one to read its spec. Refuses an id outside the
    /// form, an id taken, a chord the systems' menus own, plain Space and a chord taken by a
    /// command or a tool.
    pub fn tool(&mut self, make: ToolFactory) -> Result<(), Error> {
        self.tool_entry(make, false)
    }

    /// [`Registrar::tool`] of one a guest declares.
    pub(crate) fn declared_tool(&mut self, make: ToolFactory) -> Result<(), Error> {
        self.tool_entry(make, true)
    }

    /// Says when a tool that the guest registered now declares can be taken in a window: such a
    /// tool has no [`Tool::gate`] of its own. Called by the own part beside the guest
    /// ([`crate::OwnPart`]) and asked as the gate of a factory's tool is. A panic of it stops the
    /// extension, and the gate stays closed. `tool.gate` for any other id: one nobody declares,
    /// another extension's, and a tool registered by its factory.
    pub fn gate(&mut self, tool: &'static str, gate: ToolGate) -> Result<(), Error> {
        let source = self.current;
        let own = |t: &&mut ToolEntry| t.declared && t.source == source && t.spec.id == tool;
        let Some(entry) = self.tools.iter_mut().find(own) else {
            return Err(Error::new("tool.gate")
                .arg("id", tool)
                .arg("source", source));
        };
        entry.gate = Some(match &self.border {
            Some(border) => border.gate(gate),
            None => gate,
        });
        Ok(())
    }

    fn tool_entry(&mut self, make: ToolFactory, declared: bool) -> Result<(), Error> {
        let tool = make();
        let (spec, twice, gate) = (tool.spec(), tool.twice(), tool.gate());
        reserved(spec.chord, spec.id)?;
        space(spec.chord, spec.id)?;
        self.check_name(
            "tool",
            spec.id,
            self.tools.iter().map(|t| (t.source, t.spec.id)),
        )?;
        if let Some(chord) = spec.chord {
            let taken = self
                .registry
                .by_chord(chord)
                .map(|s| s.id.as_str())
                .or_else(|| {
                    self.tools
                        .iter()
                        .find(|t| t.spec.chord == Some(chord))
                        .map(|t| t.spec.id)
                });
            if let Some(taken) = taken {
                return Err(Error::new("command.chord")
                    .arg("chord", chord)
                    .arg("id", spec.id)
                    .arg("taken", taken));
            }
        }
        let taken: Vec<_> = (self.tools.iter())
            .map(|t| (t.spec.id, &t.stand, true))
            .collect();
        let after = self.after(PlacePoint::Tool, spec.id);
        let (at, stand) = place(&crate::builtin::TOOLS, spec.id, after, &taken);
        let (gate, make) = match &self.border {
            Some(border) => (
                gate.map(|gate| border.gate(gate)),
                border.tool(spec, twice.clone(), make),
            ),
            None => (gate, make),
        };
        self.tools.insert(
            at,
            ToolEntry {
                source: self.current,
                stand,
                spec,
                twice,
                gate,
                make,
                declared,
            },
        );
        Ok(())
    }

    /// Registers a panel; refuses an id outside the form and an id taken. Its contexts are
    /// checked once every extension has registered, by [`Session::set_points`].
    pub fn panel(&mut self, panel: Box<dyn Panel>) -> Result<(), Error> {
        let spec = panel.spec();
        self.check_name(
            "panel",
            spec.id,
            self.panels.iter().map(|p| (p.source, p.spec.id)),
        )?;
        if spec.place == PanelPlace::Structure {
            self.structure_free(spec.id, self.current)?;
        }
        let taken: Vec<_> = (self.panels.iter())
            .map(|p| (p.spec.id, &p.stand, true))
            .collect();
        let after = self.after(PlacePoint::Panel, spec.id);
        let (at, stand) = place(&crate::panels::ORDER, spec.id, after, &taken);
        self.panels.insert(
            at,
            PanelEntry {
                source: self.current,
                stand,
                spec,
                panel,
            },
        );
        Ok(())
    }

    /// The window of this program is made of parts, with no document: the content of `panel` stands in
    /// its middle, and in no other place. What the panel shows is asked by
    /// [`wire::Request::Window`](ifpdf_view_extension::Request::Window). Whether it can be so is told by
    /// [`Registrar::give_points`], once every extension has registered. A second is refused
    /// (`point.taken`).
    pub fn middle(&mut self, panel: impl Into<String>) -> Result<(), Error> {
        let panel = panel.into();
        if let Some(first) = &self.middle {
            return Err(Error::new("point.taken")
                .arg("point", "window")
                .arg("name", panel)
                .arg("second", self.current)
                .arg("first", first));
        }
        self.middle = Some(panel);
        Ok(())
    }

    /// The panel in the middle of the window, if the program's is made of parts. Refused are one nobody
    /// registered (`panel.unknown`), one with a window of its own, whose command would show the same
    /// twice, and a declared format, whose files would never come (`extension.failed`).
    fn middle_that_stands(&self) -> Result<Option<&'static str>, Error> {
        let Some(panel) = &self.middle else {
            return Ok(None);
        };
        let Some(entry) = self.panels.iter().find(|p| p.spec.id == panel) else {
            return Err(Error::new("panel.unknown").arg("id", panel));
        };
        let failed = |of: &str, reason: String| {
            Err(Error::new("extension.failed")
                .arg("id", of)
                .arg("reason", reason))
        };
        if entry.spec.window.is_some() {
            let reason = format!("the panel `{panel}` of the program's window has one of its own");
            return failed(entry.source, reason);
        }
        if let Some(format) = self.formats.first() {
            let id = &format.decl().id;
            let reason = format!(
                "the format `{id}`, in a program whose window has no document: the files brought to \
                 it go to the command of `Window::files`"
            );
            return failed(format.extension(), reason);
        }
        Ok(Some(entry.spec.id))
    }

    /// Refuses `panel` of `source` where another holds the place [`PanelPlace::Structure`].
    pub(crate) fn structure_free(&self, panel: &str, source: &str) -> Result<(), Error> {
        let taken = |p: &PanelEntry| p.spec.place == PanelPlace::Structure;
        match self.panels.iter().any(taken) {
            true => Err(no_place(panel, source)),
            false => Ok(()),
        }
    }

    /// Registers a quality control tool; refuses an id outside the form and an id taken. The
    /// order of registration is its order in its group ([`Session::set_checks`]), but for one its
    /// extension places behind another of the group.
    pub fn check(&mut self, check: Arc<dyn Check>) -> Result<(), Error> {
        let CheckSpec { id, group, .. } = check.spec();
        self.check_name("check", id, self.checks.iter().map(|c| (c.source, c.id)))?;
        let taken: Vec<_> = (self.checks.iter())
            .map(|c| (c.id, &c.stand, c.check.spec().group == group))
            .collect();
        let after = self.after(PlacePoint::Check, id);
        let (at, stand) = place(&[], id, after, &taken);
        self.checks.insert(
            at,
            CheckEntry {
                source: self.current,
                stand,
                id,
                check,
            },
        );
        Ok(())
    }

    /// Registers a mode of the window beside Preview: its command, and who answers for it.
    pub(crate) fn mode(
        &mut self,
        id: &'static str,
        chord: Option<Chord>,
        icon: Icon,
        owner: Arc<dyn ModeOwner>,
    ) -> Result<(), Error> {
        crate::session::modes::register_mode(self, id, chord, icon)?;
        self.modes.push(ModeEntry {
            id,
            source: self.current,
            owner,
        });
        Ok(())
    }

    /// Registers the owner of a field of the composite; refuses the field `Repeat` another
    /// extension owns (`point.taken`).
    pub(crate) fn treats(
        &mut self,
        field: TreatField,
        owner: Arc<dyn FieldOwner>,
    ) -> Result<(), Error> {
        if let Some(first) = self.field_owner(field) {
            return Err(Error::new("point.taken")
                .arg("point", "field")
                .arg("name", field.name())
                .arg("first", first)
                .arg("second", self.current));
        }
        self.fields.push(FieldEntry {
            source: self.current,
            field,
            owner,
        });
        Ok(())
    }

    /// Registers a switch; refuses an id outside the form and an id taken.
    pub(crate) fn switch(&mut self, switch: Arc<dyn Switch>) -> Result<(), Error> {
        let id = switch.id();
        let taken = self.switches.iter().map(|s| (s.source, s.switch.id()));
        self.check_name("switch", id, taken)?;
        self.switches.push(SwitchEntry {
            source: self.current,
            switch,
        });
        Ok(())
    }

    /// Registers an arrangement of the panels by name; refuses an id
    /// outside the form and an id taken.
    pub(crate) fn arrangement(
        &mut self,
        id: &'static str,
        hidden: Vec<String>,
    ) -> Result<(), Error> {
        let taken = self.arrangements.iter().map(|a| (a.source, a.id));
        self.check_name("arrangement", id, taken)?;
        self.arrangements.push(ArrangementEntry {
            source: self.current,
            id,
            hidden,
        });
        Ok(())
    }

    /// The extension whose arrangement is `id`, if any.
    pub(crate) fn arrangement_source(&self, id: &str) -> Option<&'static str> {
        (self.arrangements.iter())
            .find(|entry| entry.id == id)
            .map(|entry| entry.source)
    }

    /// The extension whose switch is `id`, if any.
    pub(crate) fn switch_source(&self, id: &str) -> Option<&'static str> {
        (self.switches.iter())
            .find(|entry| entry.switch.id() == id)
            .map(|entry| entry.source)
    }

    /// Registers a file format an extension reads; refuses an id
    /// outside the form and an id taken.
    pub(crate) fn format(
        &mut self,
        id: &'static str,
        format: crate::guest::Format,
    ) -> Result<(), Error> {
        let taken = (self.formats.iter()).map(|f| (f.extension(), f.decl().id.as_str()));
        self.check_name("format", id, taken)?;
        self.formats.push(format);
        Ok(())
    }

    /// The formats registered.
    pub(crate) fn formats(&self) -> impl Iterator<Item = &crate::guest::Format> {
        self.formats.iter()
    }

    /// The formats a session has, once every extension has registered:
    /// refuses one whose files go to a command nobody registered, that takes no `path`, or to
    /// `file.open`, which would call itself without end.
    fn formats_that_lead(&self) -> Result<Vec<crate::guest::Format>, Error> {
        let mut formats = Vec::with_capacity(self.formats.len());
        for format in &self.formats {
            let refused = match format.command() {
                None => None,
                Some(id) if id == crate::OPEN.as_str() => Some("which opens files itself"),
                Some(id) => match self.registry.takes_path(id) {
                    None => Some("which nobody registered"),
                    Some(false) => Some("which takes no `path`"),
                    Some(true) => None,
                },
            };
            if let (Some(why), Some(command)) = (refused, format.command()) {
                let id = &format.decl().id;
                let reason = format!("the format `{id}` gives its files to `{command}`, {why}");
                return Err(Error::new("extension.failed")
                    .arg("id", format.extension())
                    .arg("reason", reason));
            }
            formats.push(format.clone());
        }
        Ok(formats)
    }

    /// The extension that reads the format `id`.
    pub(crate) fn format_source(&self, id: &str) -> Option<&'static str> {
        (self.formats.iter())
            .find(|format| format.decl().id == id)
            .map(crate::guest::Format::extension)
    }

    /// Registers a finder; refuses an id outside the form and an id taken. A built-in
    /// guest's finder may be one word, as `Registrar::admits` lets it: its frame's
    /// commands `<id>.frame` and `<id>.clear` are ids still.
    pub(crate) fn finder(
        &mut self,
        finder: crate::session::held_frame::Finder,
        find: Arc<dyn crate::session::held_frame::Find>,
        native: bool,
    ) -> Result<(), Error> {
        let taken = self.finders.iter().map(|f| (f.source, f.finder.0));
        match native && is_id(&format!("{}.frame", finder.0)) {
            true => self.check_taken("finder", finder.0, taken)?,
            false => self.check_name("finder", finder.0, taken)?,
        }
        self.finders.push(crate::session::held_frame::FinderEntry {
            source: self.current,
            finder,
            find,
        });
        Ok(())
    }

    /// Registers what a command that takes a color answers the picker of its mark:
    /// one answer a command.
    pub fn pick(&mut self, command: &'static str, pick: crate::ColorPick) -> Result<(), Error> {
        let pick = match &self.border {
            Some(border) => border.pick(pick),
            None => pick,
        };
        self.picks
            .push(crate::session::quality::PickEntry { command, pick });
        Ok(())
    }

    /// Registers what a tool reads while it is in hand, each read while
    /// `when` (none: always) says so: View keeps each ready by it, never by the tool's id.
    pub(crate) fn reads(
        &mut self,
        tool: &'static str,
        reads: &[ToolRead],
        when: Option<Arc<dyn ReadsWhen>>,
    ) {
        (self.reads).extend(reads.iter().map(|&read| ReadEntry {
            tool,
            read,
            when: when.clone(),
        }));
    }

    /// The extension whose finder is `id`, if any.
    pub(crate) fn finder_source(&self, id: &str) -> Option<&'static str> {
        (self.finders.iter())
            .find(|entry| entry.finder.0 == id)
            .map(|entry| entry.source)
    }

    /// The extension that owns `field` alone, if any: `Outlines` is each mode's own.
    pub(crate) fn field_owner(&self, field: TreatField) -> Option<&'static str> {
        (self.fields.iter())
            .find(|entry| entry.field == field && field == TreatField::Repeat)
            .map(|entry| entry.source)
    }

    pub fn selection_kind(&mut self, kind: SelectionKind) -> Result<(), Error> {
        self.check_name(
            "selection",
            kind.name,
            self.kinds.iter().map(|(s, k)| (*s, k.name)),
        )?;
        self.kinds.push((self.current, kind));
        Ok(())
    }

    /// Adds a Fluent table; a message id already present is refused, naming both sources.
    pub fn texts(&mut self, language: Language, ftl: &'static str) -> Result<(), Error> {
        self.tables += 1;
        self.texts.add(self.current, &language, ftl)
    }

    /// The title of the extension registered now, a module's or an outside one, as it names it.
    pub(crate) fn name_extension(&mut self, title: TextKey) {
        self.texts.name_extension(self.current, title);
    }

    /// The message a command's extension names for its title, in place of the one of its id.
    pub(crate) fn title_command(&mut self, id: crate::CommandId, title: &str) {
        self.texts.title_command(id, title);
    }

    fn check_name<'n>(
        &self,
        point: &'static str,
        name: &'static str,
        taken: impl Iterator<Item = (&'n str, &'n str)>,
    ) -> Result<(), Error> {
        if !is_id(name) {
            return Err(Error::new("point.name")
                .arg("point", point)
                .arg("name", name)
                .arg("source", self.current));
        }
        self.check_taken(point, name, taken)
    }

    fn check_taken<'n>(
        &self,
        point: &'static str,
        name: &'static str,
        mut taken: impl Iterator<Item = (&'n str, &'n str)>,
    ) -> Result<(), Error> {
        if let Some((first, _)) = taken.find(|(_, other)| *other == name) {
            return Err(Error::new("point.taken")
                .arg("point", point)
                .arg("name", name)
                .arg("first", first)
                .arg("second", self.current));
        }
        Ok(())
    }

    /// The names of the extensions, in the order they registered.
    pub fn extensions(&self) -> &[&'static str] {
        &self.extensions
    }

    /// The commands of every extension.
    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    /// The text tables of every extension.
    pub fn text_tables(&self) -> &Texts {
        &self.texts
    }

    /// The tools: who registered each and its spec.
    pub fn tools(&self) -> impl Iterator<Item = (&'static str, &ToolSpec)> {
        self.tools.iter().map(|t| (t.source, &t.spec))
    }

    /// What a double click on the button of the tool `id` runs ([`Tool::twice`]).
    pub fn tool_twice(&self, id: &str) -> Option<&Invocation> {
        (self.tools.iter().find(|t| t.spec.id == id))?
            .twice
            .as_ref()
    }

    /// A new tool `id`, for a window.
    pub fn make_tool(&self, id: &str) -> Option<Box<dyn Tool>> {
        self.tools
            .iter()
            .find(|t| t.spec.id == id)
            .map(|t| (t.make)())
    }

    /// The tool whose chord is `chord`.
    pub(crate) fn tool_by_chord(&self, chord: Chord) -> Option<&ToolSpec> {
        self.tools
            .iter()
            .find(|t| t.spec.chord == Some(chord))
            .map(|t| &t.spec)
    }

    /// The panels but the one in the middle ([`Registrar::middle`]) and the one of the status line: who
    /// registered each and the panel.
    pub fn panels(&self) -> impl Iterator<Item = (&'static str, &dyn Panel)> {
        (self.panels.iter())
            .filter(|p| {
                let apart = [&self.middle, &self.edges.state];
                !apart.into_iter().flatten().any(|id| id == p.spec.id)
            })
            .map(|p| (p.source, p.panel.as_ref()))
    }

    /// Who registered the panel `id`, and the panel's own word of itself.
    pub(crate) fn panel_of(&self, id: &str) -> Option<(&'static str, &PanelSpec)> {
        let entry = self.panels.iter().find(|p| p.spec.id == id)?;
        Some((entry.source, &entry.spec))
    }

    pub(crate) fn is_middle(&self, panel: &str) -> bool {
        self.middle.as_deref() == Some(panel)
    }

    /// The panel `id`, the one in the middle too.
    pub fn find_panel(&self, id: &str) -> Option<&dyn Panel> {
        self.panels
            .iter()
            .find(|p| p.spec.id == id)
            .map(|p| p.panel.as_ref())
    }

    /// The quality control tools, in the order they registered: who registered each and the tool.
    pub fn checks(&self) -> impl Iterator<Item = (&'static str, &dyn Check)> {
        self.checks.iter().map(|c| (c.source, c.check.as_ref()))
    }

    /// Gives `session` the registered tools, panels and quality control tools and checks the
    /// panels' contexts: the shell's way, once every extension has registered. The attendants
    /// go to the first session that takes the points; one given them again gets those registered
    /// since and keeps those it has.
    pub fn give_points(&self, session: &mut Session) -> Result<(), Error> {
        session.set_middle(self.middle_that_stands()?);
        session.set_edges(self.edges.clone(), self.edges_that_stand()?);
        session.set_toolbars(self.toolbars_made());
        for remark in self.toolbar_remarks() {
            tracing::info!("{remark}");
        }
        let tools = self.tools.iter().map(|t| t.spec.id).collect();
        let panels = self
            .panels
            .iter()
            .map(|p| (p.source, p.spec.clone()))
            .collect();
        if let Some(id) = &self.program {
            session.set_program(id);
        }
        session.set_checks(self.checks.iter().map(|c| Arc::clone(&c.check)).collect());
        session.set_fields(self.fields.clone());
        session.set_modes(self.modes.clone());
        session.set_switches(self.switches.clone());
        session.set_arrangements(&self.arrangements);
        session.set_formats(self.formats_that_lead()?);
        session.set_finders(self.finders.clone());
        session.set_picks(self.picks.clone());
        session.set_canvases(self.canvases.clone());
        session.set_reads(self.reads.clone());
        let extension = |source: &str| self.extensions.iter().find(|e| **e == source).copied();
        let owners = (self.registry.specs())
            .filter_map(|s| {
                Some((
                    s.id.as_str(),
                    extension(self.registry.source(s.id.as_str())?)?,
                ))
            })
            .chain(self.tools.iter().map(|t| (t.spec.id, t.source)))
            .chain(self.checks.iter().map(|c| (c.id, c.source)))
            .filter(|(_, source)| *source != APPLICATION)
            .collect();
        session.set_owners(owners);
        session.set_registered(
            self.registry.specs().map(|s| s.id.as_str()).collect(),
            self.extensions.clone(),
        );
        session.set_gates(
            (self.tools.iter())
                .filter_map(|t| Some((t.spec.id, t.gate.clone()?)))
                .collect(),
        );
        let icons = (self.extensions.iter())
            .filter_map(|&id| {
                let tool = self
                    .tools
                    .iter()
                    .find(|t| t.source == id)
                    .map(|t| t.spec.icon);
                let check = || {
                    (self.checks.iter())
                        .find(|c| c.source == id)
                        .map(|c| c.check.spec().icon)
                };
                Some((id, tool.or_else(check)?))
            })
            .collect();
        session.set_listing(
            icons,
            self.guests.clone(),
            self.refused.clone(),
            self.left_out,
            self.availability.as_ref().map(|(_, by)| by.clone()),
        );
        // Without a provider nothing stands gray.
        if self.availability.is_some() {
            let commands = self.registry.specs().map(|spec| spec.id);
            let titles = commands
                .map(|id| (id.as_str(), TextKey::command_title(id)))
                .chain((self.tools.iter()).map(|t| (t.spec.id, TextKey::tool_title(t.spec.id))))
                .chain((self.checks.iter()).map(|c| (c.id, TextKey::check_title(c.id))));
            let words = |key: TextKey| {
                let title = Text::Key(key);
                [Language::ENGLISH, Language::RUSSIAN]
                    .map(|language| title.words(Some(&self.texts), &language))
            };
            session.set_titles(titles.map(|(id, key)| (id, words(key))).collect());
        }
        session.declare_shortcuts(self);
        session.set_points(tools, panels)?;
        let attendants = std::mem::take(
            &mut *(self.attendants.lock()).unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        session.add_attendants(attendants);
        Ok(())
    }

    /// The kinds of selection: who registered each and the kind.
    pub fn selection_kinds(&self) -> impl Iterator<Item = (&'static str, &SelectionKind)> {
        self.kinds.iter().map(|(s, k)| (*s, k))
    }
}
