//! The extension points: plain Rust registries in View's own types. View's own
//! features register through the same points as an extension: the ink list is a panel, the
//! ruler is a tool, open and zoom are commands; a point View itself uses cannot rot unseen.
//! Nothing here names a type of the toolkit, so an extension's commands run on a server.

use std::fmt;
use std::sync::Arc;

pub use ifpdf_view_extension::Lines;
use ifpdf_view_extension::{Level, Place, PlacePoint};
use serde_json::Value;

use crate::Error;
use crate::inks::ShownKind;
use crate::keys::{Chord, Key, Mods};
use crate::registry::{
    APPLICATION, Checker, Command, Icon, Registry, Runner, Spec, ToolbarPlace, is_id,
};
use crate::session::attend::Whose;
use crate::session::omitted::at_least;
use crate::session::{Session, WindowId};
use crate::texts::{Language, TextKey, Texts};
use crate::units::Units;
use crate::view::Treatment;

/// A set of commands, tools, panels, kinds of selection and texts that registers as one.
pub trait Extension {
    /// The extension's name, which errors use to name it.
    fn name(&self) -> &'static str;
    fn register(&self, r: &mut Registrar) -> Result<(), Error>;
}

/// A command to run: its id and its settings as a JSON object. A tool or a panel changes
/// nothing itself: it returns an invocation, so every change goes through the registry and can
/// be a step of an action.
#[derive(Clone, Debug, PartialEq)]
pub struct Invocation {
    pub id: String,
    pub settings: Value,
}

impl Invocation {
    /// The command `id` with no settings: a chord's or a button's way to run a command.
    pub fn bare(id: impl Into<String>) -> Invocation {
        Invocation {
            id: id.into(),
            settings: Value::Object(serde_json::Map::new()),
        }
    }

    /// `file.open` of a local path: the Window's way for a path from the file dialog, a drop,
    /// "open with" or the command line, so the Window never builds settings itself.
    pub fn open_path(path: &str) -> Invocation {
        Invocation {
            id: crate::OPEN.as_str().to_string(),
            settings: serde_json::json!({ "path": path }),
        }
    }

    /// `file.open` of `source`, asked for again.
    pub(crate) fn open_source(source: &crate::Source) -> Invocation {
        match source {
            crate::Source::Path(path) => Invocation::open_path(&path.to_string_lossy()),
            crate::Source::Handle(handle) => Invocation {
                id: crate::OPEN.as_str().to_string(),
                settings: serde_json::json!({ "handle": handle.as_str() }),
            },
        }
    }

    /// [`Invocation::open_path`] of a file brought to the window's document: the Window gives it for
    /// one that both a command takes and a format opens.
    pub fn open_onto_document(path: &str) -> Invocation {
        Invocation {
            id: crate::OPEN.as_str().to_string(),
            settings: serde_json::json!({ "path": path, "onto_document": true }),
        }
    }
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

/// A line of a [`Content::Pick`]'s list: its name, its note at the right end; not `enabled`, it is
/// gray and runs nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct PickOption {
    pub name: Text,
    pub note: Text,
    pub enabled: bool,
    pub run: Invocation,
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

/// A pointer button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Primary,
    Secondary,
    Middle,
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

/// A key pressed while a tool is active.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyEvent {
    pub key: Key,
    pub mods: Mods,
    /// The text the key typed, empty if none.
    pub text: String,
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

/// A text of a panel: a message of the texts, a message with its arguments, or a value as it is
/// (a name from the document).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Text {
    Key(TextKey),
    Message {
        key: TextKey,
        args: Vec<(&'static str, String)>,
    },
    Plain(String),
    /// The texts one after another: a message inside a sentence ("spot · pages 1–3").
    Join(Vec<Text>),
}

impl Text {
    /// The words of the text in `language` by `texts`; of a message they lack, or with no texts, its
    /// key's id.
    pub fn words(&self, texts: Option<&Texts>, language: &Language) -> String {
        let of = |key: &TextKey, args: &[(&'static str, String)]| {
            (texts.and_then(|texts| texts.get(language, key, args)))
                .unwrap_or_else(|| key.id.clone())
        };
        match self {
            Text::Key(key) => of(key, &[]),
            Text::Message { key, args } => of(key, args),
            Text::Plain(text) => text.clone(),
            Text::Join(parts) => (parts.iter())
                .map(|part| part.words(texts, language))
                .collect(),
        }
    }
}

/// A row's place in a tree for a screen reader: its level from 1 (as ARIA's), and
/// whether it is expanded, `None` for a row with no children.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreeItem {
    pub level: u32,
    pub expanded: Option<bool>,
    /// In a long list the index of the row's parent, where the list's maker gives it.
    pub parent: Option<u32>,
}

/// A cell of a [`Content::Braille`]: its raised dots, bits 0 to 5 for dots 1 to 6, and what stands
/// under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrailleCell {
    pub dots: u8,
    pub under: String,
    pub look: CellLook,
    /// A thin red frame stands around it.
    pub framed: bool,
}

/// How a braille cell is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellLook {
    /// Its letter under it; an empty cell, nothing.
    Letter,
    /// An indicator, its mark under it in gray: "#", "⇧".
    Sign,
    /// A cell the language does not know: its dots in red, nothing under it.
    Unknown,
    /// An unsure cell: its dots in red, "?" under it.
    Unsure,
}

/// A node of a tree of a panel.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeNode {
    pub content: Content,
    pub children: Vec<TreeNode>,
}

/// The declarative content of a panel; the Window builds widgets from it. A panel is limited to
/// what `Content` can say: when it needs more, the point grows in View.
// Equal contents keep their widgets: a `Sortable`'s `run` compared by address at worst rebuilds
// its rows once.
#[allow(unpredictable_function_pointer_comparisons)]
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Label(Text),
    Value {
        label: Text,
        value: Text,
    },
    /// A checkbox with its label. Not `enabled`: it shows its state, takes no click and no key,
    /// and is accessible as disabled.
    Toggle {
        label: Text,
        on: bool,
        run: Invocation,
        enabled: bool,
        /// Told by a mark beside it, as an amount's note is.
        hint: Option<Text>,
    },
    /// A text button. Not `enabled`: no click and no key, accessible as disabled. Its `tip`
    /// is shown under a resting pointer, whether it is on or off, and a screen reader hears
    /// it after the label.
    Button {
        label: Text,
        run: Invocation,
        enabled: bool,
        tip: Option<Text>,
    },
    /// A field bound to the setting `key` of `run`: Enter, or the focus leaving with a typed text,
    /// runs it with the new value, a number where `run` holds one (left with no number, nothing);
    /// Escape shows `value` again.
    Field {
        label: Text,
        value: Value,
        run: Invocation,
        key: String,
    },
    /// A field of a text of several lines bound to the setting `key` of `run`, under its
    /// label and as wide as its place, three lines high to eight by its text, then scrolled. Enter
    /// makes a new line; the focus leaving with a changed text, or Enter with Command, on Windows and
    /// Linux with Ctrl, runs `run` with the text as typed; Escape shows `value` again. Another `value`
    /// alone, in `run` too, is set in place: a text being typed stays, and the new value shows when its
    /// edit ends.
    Lines {
        label: Text,
        value: String,
        run: Invocation,
        key: String,
    },
    List(Vec<Content>),
    /// The page in small with a frame around what the window shows,
    /// set in place: a drag in it outlives every change of its content.
    Navigator(crate::Navigator),
    /// The pages of a document in small, set in place: a press on
    /// one goes to it.
    Thumbnails(crate::Thumbnails),
    /// A picture an extension draws, set in place as the
    /// navigator is; what the person does with it goes to [`crate::Attendant::picture`].
    Picture(crate::PanelPicture),
    /// A slider, the zoom row's form: its two ends text buttons naming
    /// and running `ends`, its knob at `at`, 0 to 1, `text` at the right; set in place. A drag
    /// runs `run` with the knob's place times `max` at `key` (a percent: `max` 100); `label` is
    /// its accessible name.
    Slider {
        label: Text,
        at: f64,
        text: Text,
        ends: [(Text, Invocation); 2],
        run: Invocation,
        key: String,
        max: f64,
    },
    /// A slider in a line, set in place: its knob at `at`, 0 to 1; `label` and `text`
    /// are its accessible name and value. A drag or its keys run `run` with the whole number
    /// `range[0] × (range[1] / range[0])^place` at `key`.
    Rail {
        label: Text,
        text: Text,
        at: f64,
        run: Invocation,
        key: String,
        range: [f64; 2],
    },
    /// An [`Content::Amount`] whose field steps the number typed in it, else the value in effect:
    /// with the focus in it, Up and Down by `step[0]`, with Shift by
    /// `step[1]`, each running the field's command; everything else is the field's own. Of its
    /// `range` a step stops at the end, of none at 0, and runs nothing where it comes to the value in
    /// effect.
    Stepped {
        amount: Box<Content>,
        step: [f64; 2],
    },
    /// The zoom under the navigator: minus, a slider with its knob at `at`, 0 to 1, plus,
    /// then the zoom as a text; set in place.
    ZoomRow {
        at: f64,
        text: Text,
    },
    Tree(Vec<TreeNode>),
    /// A long list of a panel, its rows made as it scrolls, set in
    /// place.
    Rows(crate::PanelRows),
    /// A 16 × 16 square of `color` with a hairline border, then the label; `None`: an empty
    /// outlined square. With `run`, a click on the square runs it.
    /// In a row, with an empty label, this square and
    /// that of [`Content::Swatches`] take their own width, 16, and name nothing.
    Swatch {
        color: Option<[u8; 3]>,
        label: Text,
        run: Option<Invocation>,
    },
    /// Items left to right. A left click on the row's free area runs `run`; a right click
    /// anywhere on the row, its items included, runs `context` (on macOS a Control-click as
    /// well); `selected` draws the selection background, `dimmed` the items at half opacity.
    /// A row holding [`Content::Swatches`] is a list's summary: a hairline under it.
    Row {
        items: Vec<Content>,
        selected: bool,
        dimmed: bool,
        tooltip: Option<Text>,
        run: Option<Invocation>,
        context: Option<Invocation>,
        /// With `Some`, the row is an item of a tree for a screen reader.
        tree: Option<TreeItem>,
        /// With `Some`, the window runs `enter` when the pointer comes onto the row and `leave`
        /// when it goes off it or the row goes away.
        hover: Option<Hover>,
        /// Whether Tab comes to the row, one of its list or its tree: set over a finished content by
        /// [`Content::mark_stops`]. With `None` no arrow leads to the row.
        stop: Option<bool>,
    },
    /// The first line of a section whose tool gives no number: its name with the note
    /// as its (i), at the right a state in the secondary color, set in place, and a text button.
    Heading {
        text: Text,
        tip: Option<Text>,
        right: Option<Text>,
        button: Option<(Text, Invocation)>,
    },
    /// A label cut with "…" in its middle, so that its end stays, under a resting pointer whole.
    Middle(Text),
    /// A label cut with "…" at its end where it does not fit, `tip` under a resting pointer.
    /// Across
    /// the width it is offered, a slot of 24 at its right end, always there, holding `remove`, a
    /// control, while it is `Some`.
    Tipped {
        label: Text,
        tip: Text,
        remove: Option<Box<Content>>,
    },
    /// The name of a thing in a column of 86, in the secondary color.
    Name(Text),
    /// A line under an open row: a name in that column, wider where a name of the list's is, its
    /// value wrapped and never cut, in red while `wrong`.
    Detail {
        name: Text,
        value: Text,
        wrong: bool,
    },
    /// One or two text buttons on a line of 24 of a list, `depth` steps of 16 in, as a [`Content::Fold`];
    /// where both do not fit whole, the second under the first.
    Buttons {
        depth: u8,
        first: (Text, Invocation),
        second: Option<(Text, Invocation)>,
    },
    /// The buttons under an open row that leads to places, `depth`
    /// steps of 16 in: icon buttons at the left, the worded ones of `right` at the right edge, and
    /// at the right edge of the first line the icon button of `copy`.
    Places {
        depth: u8,
        turn: Option<PlaceTurn>,
        /// `view.zoom.place` of the place the row is at.
        zoom: Invocation,
        /// The next press gives the zoom before back: the window's state, not the row's.
        near: bool,
        right: Vec<(Text, Invocation)>,
        /// `None` where the row has nothing to copy.
        copy: Option<Invocation>,
    },
    /// The eye: a framed cell with an eye in it while `on`, empty else; a 24 × 24 hit box whose
    /// left click runs `run`; `label` is its accessible name. Not `enabled`: at half opacity, no
    /// click, accessible as disabled.
    Eye {
        label: Text,
        on: bool,
        run: Invocation,
        enabled: bool,
    },
    /// A tree row's indent and fold: 16 × `depth` (0-based), then a 16-wide slot
    /// with a triangle while `folded` is `Some` (`true`: folded); a click on it runs `run`;
    /// `label` is the triangle's accessible name.
    Fold {
        depth: u32,
        folded: Option<bool>,
        run: Option<Invocation>,
        label: Text,
    },
    /// A 16 × 16 icon of ours with an accessible name; [`Icon::NONE`] an empty slot.
    /// In a row, a first `Mark` of [`Icon::NONE`] stands for a missing eye (24 wide), and a last
    /// `Mark` keeps 8 to the row's right edge. `level` is its color, of the panel's own: of an
    /// error red, of a warning yellow, else that of the text.
    ///
    Mark {
        icon: Icon,
        label: Text,
        level: Level,
    },
    /// A swatch's square cut into quadrants of up to four colors, then the label.
    Swatches {
        colors: Vec<[u8; 3]>,
        label: Text,
    },
    /// A right-aligned value of the ink meter's area; with `area`, the covered area
    /// drawn right-aligned before it, as wide as it needs.
    Meter {
        text: Text,
        area: Option<Text>,
    },
    /// A row's values in right-aligned columns, each 52 wide, wider where its text needs it.
    ///
    Cells {
        texts: Vec<Text>,
        /// The first column stands in the secondary color, and each is wider, 72: the Inkspector's
        /// Original.
        original: bool,
    },
    /// A hairline across.
    Rule,
    /// The line a ruler is held to: an end mark at each end,
    /// their centers `length` logical pixels apart, `caption` under its middle. It starts at the
    /// column of a setting's values where that has `room` for a line, else it stands in the middle.
    Ruler {
        length: f64,
        room: f64,
        caption: Text,
    },
    /// A part of a list: `text` in the secondary color, a
    /// hairline to the right edge, and `mark`, an icon with its accessible name, at its end.
    Part {
        text: Text,
        mark: Option<(Icon, Text)>,
    },
    /// A line of braille's cells: each
    /// cell its six places and what stands under it, as many cells to a line as the width holds,
    /// the rest going on below, indented by half a cell. `label` is its accessible name, the
    /// line's text.
    Braille {
        label: Text,
        cells: Vec<BrailleCell>,
    },
    /// A line of the panel's secondary text, wrapping at the panel's width; the
    /// first and the last lines of the ink meter's pop-up.
    Note(Text),
    /// A text in the primary color, wrapped at the panel's width, a word wider than it broken inside,
    /// and never cut.
    Whole(Text),
    /// The text of the row above it: a press on it runs `run`, what the row runs;
    /// for a screen reader and the keyboard the row alone is the control.
    Under {
        text: Box<Content>,
        run: Invocation,
    },
    /// A [`Content::Note`] in the warning yellow.
    ///
    Warning(Text),
    /// The 16 × 16 mark of an ink's kind right of its name,
    /// `tooltip` its rule; Normal has none.
    KindMark {
        kind: ShownKind,
        tooltip: Text,
    },
    /// The substrate's row: an ink row with no eye, its
    /// swatch of `colors` (one, or a clear film's checker as four quadrants, left to right, top
    /// to bottom) running `run` on a click, `label` beside it, `tooltip` the row's, a hairline
    /// under it as under a list's summary. Never dragged.
    SubstrateRow {
        colors: Vec<[u8; 3]>,
        label: Text,
        tooltip: Text,
        run: Invocation,
    },
    /// A block of facts: an ink of Ink
    /// Details, a font of Fonts. A head of 24: `lead`, `name` cut with "…", in the warning color
    /// where `warn`, `right` at the right end in the secondary color; then `lines`. Asks for all
    /// the width there is. Nothing in it is pressed.
    Facts {
        lead: Lead,
        name: Text,
        warn: bool,
        right: Option<Text>,
        lines: Vec<Fact>,
    },
    /// Rows the user reorders by dragging: `keys[i]` names
    /// `rows[i]`; the list, not a row, knows the gaps, and a drop runs `run(key, to)`, `to` the
    /// 1-based place the row takes after its removal.
    Sortable {
        rows: Vec<Content>,
        keys: Vec<String>,
        run: fn(&str, usize) -> Invocation,
    },
    /// A line like a section's header without its close button, bound to `run`, with `side` at
    /// its right end; unfolded, `content` below it, indented. A pointer resting on a `title` cut
    /// with "…" shows the whole.
    Group {
        title: Text,
        folded: bool,
        run: Invocation,
        side: Option<Box<Content>>,
        content: Box<Content>,
    },
    /// A segmented control: the options as adjoining
    /// buttons, the chosen one marked; a click on an option runs its invocation. Accessible as a
    /// radio group named `label`.
    Choice {
        label: Text,
        options: Vec<(Text, Invocation)>,
        chosen: Option<usize>,
    },
    /// The tools of a palette: an icon button each, in their
    /// order, a hairline between two groups, wrapping to further rows at the width there is.
    Palette(Vec<PaletteGroup>),
    /// A tool's button in a panel, its icon drawn as the
    /// toolbar draws a tool's, pressed while `on` (the window's tool), `tip` under a resting
    /// pointer, then `label`; a click runs `run`, its `tool.pick`.
    Tool {
        icon: Icon,
        label: Text,
        tip: Text,
        on: bool,
        run: Invocation,
    },
    /// Two contents on one line: the first at its own width at
    /// the left, the second to the right edge, after a button close to it; where both do
    /// not fit whole, the second under the first.
    Line(Box<Content>, Box<Content>),
    /// A line of a tool's settings: `label` left, a number field at least 44 wide
    /// near the right edge, `unit` after it; with `tip`, a small (i) after the label shows it on
    /// hover. The field takes digits with at most `decimals` after a point or a comma, either side
    /// of it may be empty (`.4`); with `length`, a length as [`Takes::Length`] says. Enter, the
    /// focus leaving with a typed text and a chord taken from the field run `run` with the number
    /// at `key`, a whole one as an integer; Escape drops the text. It shows the value in
    /// effect again at each. Not `enabled`: it shows its value, takes no focus and runs nothing.
    Amount {
        label: Text,
        value: f64,
        decimals: u8,
        unit: Text,
        tip: Option<Text>,
        run: Invocation,
        key: String,
        enabled: bool,
        /// A length: the field reads a unit typed after the number.
        length: Option<LengthField>,
        /// The least and the most it takes: a number typed outside runs nothing. With a
        /// least below 0 a "-" or "−" may stand before the number, and the field is wide enough for
        /// the longest number of the range. With a `length` it is not read.
        range: Option<[f64; 2]>,
        /// A checkbox in the label's place, the label its own:
        /// on or not, and what a click on it runs; with nothing to run it is disabled and shows
        /// its state, the field as `enabled` says.
        check: Option<(bool, Option<Invocation>)>,
    },
    /// A number among a row's items: a field at least 44 wide
    /// showing `value`, `unit` after it; `label` is its accessible name. Enter, the focus leaving
    /// with a typed text and a chord taken from the field run `run` with the trimmed words at `key`,
    /// unless they are empty or `value`: what a number is, the command says; Escape drops the text.
    /// It shows `value` again as an [`Content::Amount`]'s field does. In a row it takes the free
    /// width.
    Count {
        label: Text,
        value: String,
        unit: Text,
        run: Invocation,
        key: String,
    },
    /// An icon that is a button: 16 in a box of 24 × 24, `label` its tooltip and
    /// its accessible name; a click runs `run`. `on` is drawn and read as the current tool is; not
    /// `enabled`, it is at half opacity and runs nothing. It takes the focus as a button does, and
    /// Space or Enter with the focus on it presses it.
    Press {
        icon: Icon,
        label: Text,
        run: Invocation,
        on: bool,
        enabled: bool,
    },
    /// A graph with marks to drag, set in place: a drag in it
    /// outlives every change of its content.
    Graph(Graph),
    /// A choice of a color among a tool's settings: a square
    /// of each color, the `chosen` one ringed, none where there is no such one. Each has `label`
    /// and its color's name for a screen reader and what a click on it runs. A mark's color in View
    /// is one swatch of this form, made by
    /// `ifpdf_view_guests::look::swatch`: one option, none ringed, its run opening the picker of
    /// [`MARK_PICKER`](crate::MARK_PICKER).
    Colors {
        label: Text,
        /// A control in the label's place, the label then for a screen reader alone.
        before: Option<Box<Content>>,
        options: Vec<(Text, [u8; 3], Invocation)>,
        chosen: usize,
    },
    /// A choice of one in a list that a click opens: `label` left, the `chosen` option's name
    /// right of it, with a chevron.
    Pick {
        label: Text,
        options: Vec<PickOption>,
        chosen: usize,
    },
    /// The toolbar's zoom field, 104 wide, for a tool, 68 for
    /// [`Takes::Angle`]. `value` is
    /// what is in effect ("Free", "1.20 mm", a name); where it is empty the field shows `label` in
    /// gray. Enter, the focus leaving with a typed text and a chord taken from the field run `run`
    /// with what was typed at `key`, unless it is `value` or is not what the field `takes`; Escape
    /// and a press on the chevron drop the text; each shows `value` again. The chevron,
    /// named `list`, opens the rows, a line between two groups; a row runs its own. With no rows,
    /// no chevron. `tabs` stand last in the list: a line, their places, the chosen one's rows.
    Entry {
        label: Text,
        list: Text,
        value: Text,
        takes: Takes,
        rows: Vec<Vec<EntryRow>>,
        tabs: Option<EntryTabs>,
        run: Invocation,
        key: String,
        /// [`NOTE_FIELD`] wide in place of 104: a note's.
        wide: bool,
        /// The key its settings carry `true` under when Enter ended the input; Enter then runs it
        /// also with the text shown.
        entered: Option<String>,
        /// The field takes the focus when it appears in a tab of the Settings window, for an
        /// extension's; anywhere else it gives no focus.
        focus: bool,
    },
    /// A tool's options in rows: after the tool's name,
    /// the items of `needed` on as many rows of 32 as they take, rows from the second on over the
    /// document; `last` after them on their row, cut at the bar's edge; `under` on a plate under
    /// the rows, from the first field of `needed` that takes a length ([`Takes::Length`]) where it
    /// fits whole there, else from the bar's left edge; with no such field, from that edge. `last`
    /// stands 12 after the rest; a `Line` of colors and an amount there has a short form, the amount
    /// without its visible name, which stands where the whole one would be cut and it is whole. A
    /// `Toggle` has a short form too, in `needed` or as `last`: the checkbox alone, its name for a
    /// screen reader and as its tooltip. The last needed item stands short where the whole one with `last` whole
    /// after it would not fit, so before `last` takes its own; an earlier one where the whole one,
    /// with what follows it on its row at its least, would not fit and the short one with them
    /// would. A plate of nothing but labels lets
    /// the pointer through to the page.
    Bar {
        needed: Vec<Content>,
        last: Option<Box<Content>>,
        under: Vec<Content>,
    },
    /// A link: `label` in the links' blue, underlined, a small arrow out of a frame
    /// after it; `tip`, where it leads, its tooltip. It takes the focus, Enter and Space as a
    /// button does, and a click runs `run`.
    Link {
        label: Text,
        tip: Text,
        run: Invocation,
    },
    /// One row of a settings form: `label` right-aligned in a column, `control` beside
    /// it (a `List` laid out as a row), `note` where its kind says.
    Setting {
        label: Text,
        control: Box<Content>,
        note: Option<SettingNote>,
    },
    /// A line of a tab of the settings that says what the tab lists, the rest of it, `about`, under
    /// the icon at its end.
    Explained {
        text: Text,
        about: Text,
    },
}

/// What a row of the settings says beside its control.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingNote {
    /// What the setting does, the same whatever its state: in the Settings window under an icon after
    /// the control. An extension's note is of this kind.
    About(Text),
    /// The same as the note of the row before, which alone has its icon: the control is described by
    /// it too.
    Shared(Text),
    /// A state, or what the hands do meanwhile: a line under the control, always in sight.
    InSight(Text),
}

impl SettingNote {
    /// Its words.
    pub fn text(&self) -> &Text {
        match self {
            SettingNote::About(text) | SettingNote::Shared(text) | SettingNote::InSight(text) => {
                text
            }
        }
    }
}

/// The place of its row a [`Content::Places`] is at: `at`, from 1, of `count`, and `more` where there
/// may be others past them: "1 of 128+".
#[derive(Clone, Debug, PartialEq)]
pub struct PlaceTurn {
    pub at: u32,
    pub count: u32,
    pub more: bool,
    pub previous: Invocation,
    pub next: Invocation,
}

impl PlaceTurn {
    /// "2 of 5".
    pub fn note(&self) -> Text {
        place_at(&self.at.to_string(), &self.of())
    }

    fn of(&self) -> String {
        at_least(self.count as usize, self.more)
    }

    /// The notes no other of the row's is wider than: a digit's width is the font's.
    pub fn widest(&self) -> Vec<Text> {
        let digits = self.count.to_string().len();
        let widest = |digit: char| place_at(&digit.to_string().repeat(digits), &self.of());
        ('0'..='9').map(widest).collect()
    }
}

/// The turn of an open row, `at` of `count`.
pub(crate) fn place_at(at: &str, count: &str) -> Text {
    Text::Message {
        key: TextKey::message("place-at"),
        args: vec![("at", at.to_string()), ("count", count.to_string())],
    }
}

impl Content {
    /// Gives each tree among the rows of this content its one stop of Tab, and one to all its other
    /// rows that take the keys, whatever stands between them: the first
    /// selected row, else the first. The rows of one tree are those with `tree` and no other row
    /// between them. A long list's rows are at hand in part alone: its widget knows which are in view.
    pub fn mark_stops(&mut self) {
        Content::mark_all([self]);
    }

    /// The same over the parts of one panel.
    pub fn mark_all<'a>(parts: impl IntoIterator<Item = &'a mut Content>) {
        fn mark(rows: &mut [&mut Content]) {
            let selected = |row: &&mut Content| matches!(row, Content::Row { selected: true, .. });
            let first = rows.iter().position(selected).unwrap_or(0);
            for (at, row) in rows.iter_mut().enumerate() {
                if let Content::Row { stop, .. } = row {
                    *stop = Some(at == first);
                }
            }
        }
        let mut rows = Vec::new();
        for part in parts {
            part.rows(&mut rows);
        }
        let of_tree = |row: &&mut Content| matches!(row, Content::Row { tree: Some(_), .. });
        for tree in rows.split_mut(|row| !of_tree(row)) {
            mark(tree);
        }
        rows.retain(|row| !of_tree(row) && row.takes_keys());
        mark(&mut rows);
    }

    /// Whether it is a row that takes the keys: with a command, of a tree, or with an eye that can be
    /// pressed.
    pub fn takes_keys(&self) -> bool {
        match self {
            Content::Row {
                items, run, tree, ..
            } => run.is_some() || tree.is_some() || items.iter().any(|item| item.eye().is_some()),
            _ => false,
        }
    }

    /// What an eye runs, where it can be pressed.
    pub fn eye(&self) -> Option<&Invocation> {
        match self {
            Content::Eye { run, enabled, .. } => enabled.then_some(run),
            _ => None,
        }
    }

    /// The rows of this list, those of the lists and the unfolded groups in it among them: a folded
    /// group's are not built.
    fn rows<'a>(&'a mut self, out: &mut Vec<&'a mut Content>) {
        match self {
            Content::List(items) => items.iter_mut().for_each(|item| item.rows(out)),
            Content::Group { folded: true, .. } => {}
            Content::Group { content, .. } => content.rows(out),
            Content::Sortable { rows, .. } => rows.iter_mut().for_each(|row| row.rows(out)),
            Content::Row { .. } => out.push(self),
            _ => {}
        }
    }

    /// This text as that of the row above it, which runs `run`.
    pub(crate) fn under(self, run: &Invocation) -> Content {
        Content::Under {
            text: Box::new(self),
            run: run.clone(),
        }
    }

    /// The content itself: of a [`Content::Under`] its text.
    pub fn told(&self) -> &Content {
        match self {
            Content::Under { text, .. } => text,
            other => other,
        }
    }
}

/// A number field that takes a length: a number in `shown`, the unit of a bare number, or
/// in the unit typed after it; at most `decimals` digits after the point in each unit of
/// [`Units::ALL`]; in inches a fraction too. The typed unit goes out at `key`.
#[derive(Clone, Debug, PartialEq)]
pub struct LengthField {
    pub shown: Units,
    pub decimals: [u8; 3],
    pub key: String,
}

/// The width of a [`Content::Entry`] that is `wide`, a note's.
pub const NOTE_FIELD: f64 = 250.0;

/// What a [`Content::Entry`] takes.
#[derive(Clone, Debug, PartialEq)]
pub enum Takes {
    /// A length in `unit`, the one shown, or in the unit typed after it: the interface's word, `mm`,
    /// `in`, `pt`, or `"` for inches. At most three digits after a point or a comma in inches, two
    /// else, either side of the point may be empty (`.4`); in inches a fraction too, `1/16`,
    /// `1 1/2`, `1-1/2`. The number goes out at the field's key, its unit at `unit`.
    ///
    Length { unit: Units },
    /// Any words, none too.
    Words,
    /// An angle in degrees, −180 to 180: a "-" or "−" before the number, at most two digits after
    /// a point or a comma, a "°" after it. The text
    /// emptied runs `empty` by Enter alone; left by the focus it runs nothing.
    Angle { empty: Invocation },
}

/// What a row runs as the pointer comes onto it and goes off it.
#[derive(Clone, Debug, PartialEq)]
pub struct Hover {
    pub enter: Invocation,
    pub leave: Invocation,
}

/// A row of a [`Content::Entry`]'s list: its name, what stands at its right, whether it is the one
/// in effect, and what it runs.
#[derive(Clone, Debug, PartialEq)]
pub struct EntryRow {
    pub label: Text,
    pub note: Option<Text>,
    pub chosen: bool,
    pub run: Invocation,
}

/// The places that end a [`Content::Entry`]'s list:
/// a row of them, as a switch's, then the rows of the `chosen` one. A click on a place, Left and
/// Right run its `run`; the list stays open. Its width is that of the widest row of all, so that
/// the box does not change under the pointer.
#[derive(Clone, Debug, PartialEq)]
pub struct EntryTabs {
    pub tabs: Vec<EntryTab>,
    pub chosen: usize,
}

/// A place of [`EntryTabs`]: its name, what a click on it runs, its rows.
#[derive(Clone, Debug, PartialEq)]
pub struct EntryTab {
    pub label: Text,
    pub run: Invocation,
    pub rows: Vec<EntryRow>,
}

/// [`Content::Graph`]: a line over two axes in percent, both from 0 to `most`, and its marks.
/// Data alone.
#[derive(Clone, Debug, PartialEq)]
pub struct Graph {
    /// The accessible name.
    pub label: Text,
    /// What stands along the axis across and the axis up.
    pub axes: [Text; 2],
    pub most: f64,
    /// The line's points, from left to right.
    pub line: Vec<[f64; 2]>,
    /// As many at every number: a mark with no place has `shown` false.
    pub marks: Vec<GraphMark>,
    /// Points drawn as dots on the line, across and up in percent.
    ///
    pub dots: Vec<[f64; 2]>,
    /// In the place of `line`, lines with names, listed under the graph in this order; pointing at
    /// a name shows its line.
    pub lines: Vec<GraphLine>,
}

/// A line of a [`Graph`] with a name.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphLine {
    pub name: Text,
    pub color: [u8; 3],
    /// Its points, from left to right.
    pub at: Vec<[f64; 2]>,
}

/// A mark of a [`Graph`]: dragged, it runs `run` with each new tenth of a percent under the
/// pointer at the setting `key`.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphMark {
    /// Across and up, in percent.
    pub at: [f64; 2],
    /// Moved up and down, else across.
    pub up: bool,
    /// The limits of a drag; `least` is at most `most` for a shown mark alone.
    pub least: f64,
    pub most: f64,
    /// Not shown, it is not drawn and not taken.
    pub shown: bool,
    pub run: Invocation,
    pub key: String,
}

/// A group of the tools of [`Content::Palette`], `label` its name for a screen reader. A `joined`
/// group keeps to the group before it: the two go to a new row together where they do not fit
/// whole in the rest of a row.
#[derive(Clone, Debug, PartialEq)]
pub struct PaletteGroup {
    pub label: Text,
    pub items: Vec<PaletteItem>,
    pub joined: bool,
}

/// A button of [`Content::Palette`]: its icon, its name (the tooltip and the accessible name),
/// whether it is on, and what a click runs; a `note` stands under the name in its tooltip and
/// after the group's name in its description for a screen reader. One not `enabled` is
/// dimmed at its place and takes no press.
#[derive(Clone, Debug, PartialEq)]
pub struct PaletteItem {
    pub icon: Icon,
    pub label: Text,
    pub on: bool,
    pub run: Invocation,
    pub note: Option<Text>,
    pub enabled: bool,
}

/// What stands before a [`Content::Facts`]'s name.
#[derive(Clone, Debug, PartialEq)]
pub enum Lead {
    /// An ink's swatch, its color `None` while unknown.
    Swatch(Option<[u8; 3]>),
    /// Nothing: the name starts the head.
    Bare,
}

/// A line of [`Content::Facts`].
#[derive(Clone, Debug, PartialEq)]
pub enum Fact {
    /// A [`Content::Detail`]'s line without its indent: the name in the block's column of names,
    /// as wide as the widest of them and never under 86, the value wrapped and broken inside a
    /// word too, in the warning color where `warn`. Where the room beside the column is under
    /// 86 every line of the block has its name on a row of its own and its value under it.
    /// A line whose name is an empty text is a remark: no name row in either form.
    Line { name: Text, value: Text, warn: bool },
    /// A table: `heads` in the secondary color, wrapped where the column is narrow, then each of
    /// `rows` with a hairline over it, its values whole; a row of one cell takes the whole width.
    Table {
        heads: Vec<Text>,
        rows: Vec<Vec<Text>>,
    },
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
                .arrangement(self.window)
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

/// Where a panel stands: a section of the side panel, or a drawer on the left whose button on
/// the strip shows the icon.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelPlace {
    Side,
    Drawer(Icon),
}


#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelContext {
    /// While this tool is the window's current tool.
    Tool(&'static str),
    /// While the panel's guest answers that it is offered
    /// ([`ifpdf_view_extension::Request::Offered`]).
    Asked,
}

/// What holds in a window for its panels' contexts.
#[derive(Clone, Copy)]
pub struct Holding<'a> {
    /// The window's current tool.
    pub tool: &'a str,
    /// The session and the window a panel's guest is asked through ([`Session::holding`]).
    pub(crate) asks: Option<(&'a Session, WindowId)>,
}

impl<'a> Holding<'a> {
    /// The tool alone: with nobody to ask, no panel offered by its guest's answer is.
    pub fn tool(tool: &'a str) -> Holding<'a> {
        Holding { tool, asks: None }
    }
}

/// What a panel is: its id (the form of a command id), its place and the contexts it shows in
/// (none: every context). Its title is the message `panel-<id, '.' replaced by '-'>`.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelSpec {
    pub id: &'static str,
    pub place: PanelPlace,
    pub contexts: Vec<PanelContext>,
    /// The section or the drawer has a full mode beside its short one (`window.section.full`).
    pub full_mode: bool,
    /// A drawer shown only while the setting Show Debug Panel is on;
    /// no effect on a section.
    pub debug_only: bool,
    /// The section's header has a button before its ×, Show in Its Own Window, running this
    /// command.
    pub window: Option<&'static str>,
}

impl PanelSpec {
    /// A section of the side panel, shown in every context.
    pub fn side(id: &'static str) -> PanelSpec {
        PanelSpec {
            id,
            place: PanelPlace::Side,
            contexts: Vec::new(),
            full_mode: false,
            debug_only: false,
            window: None,
        }
    }

    /// A drawer whose strip button shows `icon`, shown in every context.
    pub fn drawer(id: &'static str, icon: Icon) -> PanelSpec {
        PanelSpec {
            id,
            place: PanelPlace::Drawer(icon),
            contexts: Vec::new(),
            full_mode: false,
            debug_only: false,
            window: None,
        }
    }

    /// The section or the drawer has a full mode, switched by `window.section.full`.
    pub fn with_full_mode(mut self) -> PanelSpec {
        self.full_mode = true;
        self
    }

    /// The section's header gains Show in Its Own Window, running `command`.
    ///
    pub fn with_window(mut self, command: &'static str) -> PanelSpec {
        self.window = Some(command);
        self
    }

    /// The drawer shows only while the setting Show Debug Panel is on.
    pub fn debug_only(mut self) -> PanelSpec {
        self.debug_only = true;
        self
    }

    /// The panel shows in `context` too; repeatable.
    pub fn when(mut self, context: PanelContext) -> PanelSpec {
        self.contexts.push(context);
        self
    }

    /// The panel shows in what holds: it names no context, or one of its contexts holds. Its guest
    /// is asked at an [`PanelContext::Asked`] alone.
    pub fn holds(&self, holding: Holding<'_>) -> bool {
        self.contexts.is_empty()
            || self.contexts.iter().any(|context| match context {
                PanelContext::Tool(id) => *id == holding.tool,
                PanelContext::Asked => (holding.asks)
                    .is_some_and(|(session, window)| session.guest_offers(window, self.id)),
            })
    }

    /// A section of the side panel.
    pub fn is_side(&self) -> bool {
        self.place == PanelPlace::Side
    }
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
    formats: Vec<crate::guest::Format>,
    finders: Vec<crate::session::held_frame::FinderEntry>,
    picks: Vec<crate::session::quality::PickEntry>,
    reads: Vec<ReadEntry>,
    kinds: Vec<(&'static str, SelectionKind)>,
    guests: Vec<Arc<crate::guest::Hosted>>,
    /// The signed extensions the loader refused.
    refused: Vec<crate::Refused>,
    /// The places the guest registered now declares.
    places: Vec<Place>,
    /// The built-in extensions left out ([`crate::ViewWithout`]).
    left_out: &'static [&'static str],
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
            texts: Texts::new(),
            program: None,
            tools: Vec::new(),
            panels: Vec::new(),
            checks: Vec::new(),
            fields: Vec::new(),
            modes: Vec::new(),
            switches: Vec::new(),
            formats: Vec::new(),
            finders: Vec::new(),
            picks: Vec::new(),
            reads: Vec::new(),
            kinds: Vec::new(),
            guests: Vec::new(),
            refused: Vec::new(),
            places: Vec::new(),
            left_out: &[],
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
    /// whatever [`Registry::add`] refuses.
    pub fn command<C: Command>(&mut self, command: C) -> Result<(), Error> {
        let spec = command.spec();
        self.chords_free(&spec)?;
        if let Some(hint) = spec.hint {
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

    /// The panels: who registered each and the panel.
    pub fn panels(&self) -> impl Iterator<Item = (&'static str, &dyn Panel)> {
        self.panels.iter().map(|p| (p.source, p.panel.as_ref()))
    }

    /// The panel `id`.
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
        session.set_formats(self.formats_that_lead()?);
        session.set_finders(self.finders.clone());
        session.set_picks(self.picks.clone());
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
