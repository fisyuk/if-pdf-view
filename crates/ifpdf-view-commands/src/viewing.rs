//! The commands of opening and viewing a document and the hand tool,
//! and of the page's orientation. Every
//! one reads; only `file.open` is offered to the MCP server. A command on a window with no
//! document, or a page outside the document, changes nothing and returns `Ok`.

use std::path::PathBuf;
use std::sync::{Arc, PoisonError};

pub use ifpdf_program::OPEN;
use ifpdf_program::input::{NOTCH_ROUNDING, notches};
pub use ifpdf_program::input::{WHEEL_NOTCH, wheel_pixels};
use ifpdf_view_document::Tilt;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::Error;
use crate::arrangement::{PAGE_GO, TOOL_PICK};
use crate::extension::{
    Button, Content, Invocation, KeyEvent, PointerEvent, PointerKind, PointerShape, Registrar,
    Reply, Text, Tool, ToolContext, ToolGate, ToolSpec, ToolView,
};
use crate::keys::{Chord, Key, Mods};
use crate::registry::{
    Command, CommandId, Icon, MenuId, MenuPlace, NoOutput, NoSettings, Spec, ToolbarPlace,
};
use crate::session::places::page_rect;
use crate::session::settings::{WheelDoes, WheelHeld};
use crate::session::{RunContext, Session, Source, WindowId, WindowRequest};
use crate::texts::TextKey;
use crate::view::{DocumentId, Zoom};

/// File › Open Recent › Clear Menu.
pub const RECENT_CLEAR: CommandId = CommandId::new("file.recent.clear");
/// File › Reload: the file of the document shown, read again.
pub const RELOAD: CommandId = CommandId::new("file.reload");
pub const PAGE_PREVIOUS: CommandId = CommandId::new("view.page.previous");
pub const PAGE_NEXT: CommandId = CommandId::new("view.page.next");
pub const PAGE_FIRST: CommandId = CommandId::new("view.page.first");
pub const PAGE_LAST: CommandId = CommandId::new("view.page.last");
pub const ZOOM_FIT: CommandId = CommandId::new("view.zoom.fit");
pub const ZOOM_NATURAL: CommandId = CommandId::new("view.zoom.natural");
pub const ZOOM_PIXELS: CommandId = CommandId::new("view.zoom.pixels");
pub const ZOOM_IN: CommandId = CommandId::new("view.zoom.in");
pub const ZOOM_OUT: CommandId = CommandId::new("view.zoom.out");
pub const ZOOM_SET: CommandId = CommandId::new("view.zoom.set");
pub const ZOOM_RECT: CommandId = CommandId::new("view.zoom.rect");
/// `view.zoom.place`: a place of a list brought nearer, or the zoom before given back.
pub const ZOOM_PLACE: CommandId = CommandId::new("view.zoom.place");
/// Previous and Next View; `view.back` is the sheet's back side.
pub const PLACE_PREVIOUS: CommandId = CommandId::new("view.place.previous");
pub const PLACE_NEXT: CommandId = CommandId::new("view.place.next");
pub const PAN: CommandId = CommandId::new("view.pan");
pub const DRAW_STOP: CommandId = CommandId::new("view.draw.stop");
pub const TURN_CLOCKWISE: CommandId = CommandId::new("view.turn.clockwise");
pub const TURN_COUNTERCLOCKWISE: CommandId = CommandId::new("view.turn.counterclockwise");
/// The page at any angle.
pub const TURN_TO: CommandId = CommandId::new("view.turn.to");
pub const MIRROR: CommandId = CommandId::new("view.mirror");
pub const BACK: CommandId = CommandId::new("view.back");
/// Linked windows: one with another, out of the link, moved alone.
pub const LINK: CommandId = CommandId::new("view.link");
pub const UNLINK: CommandId = CommandId::new("view.unlink");
pub const LINK_ALONE: CommandId = CommandId::new("view.link.alone");
pub const ORIENTATION_RESET: CommandId = CommandId::new("view.orientation.reset");
/// The hand tool: View's own tool of the document surface.
pub const HAND: &str = "view.hand";
/// The Magnifier: a drag zooms to its rectangle, a click zooms in, a right click out; a
/// guest of its own crate.
pub const MAGNIFIER: &str = ifpdf_view_browse::MAGNIFIER;
// The Magnifier's toolbar group is View's Navigate group.
const _: () = assert!(ifpdf_view_browse::NAVIGATE == ToolbarPlace::NAVIGATE);
/// The toolbar's zoom field, between Zoom Out and Zoom In: a place of the toolbar no
/// command takes.
pub const ZOOM_FIELD: ToolbarPlace = ToolbarPlace::new(ToolbarPlace::NAVIGATE, 6);
/// The toolbar's page field and the page count after it, between Previous Page and Next
/// Page: at the order of Previous Page, which stands before them for it comes first.
pub const PAGE_FIELD: ToolbarPlace = ToolbarPlace::new(ToolbarPlace::NAVIGATE, 8);
/// The toolbar's icons, our own simple line icons: a folder; four corners; a sheet with
/// "1"; a grid of pixels; a lens with a minus and with a plus; arrows left and right.
const OPEN_ICON: Icon = Icon("M3 6H9L11 8H21V19H3Z");
const FIT_ICON: Icon = Icon("M4 9V4H9M15 4H20V9M20 15V20H15M9 20H4V15");
const NATURAL_ICON: Icon = Icon("M6 3H18V21H6ZM10 9L12 7V17");
const PIXELS_ICON: Icon = Icon("M4 4H20V20H4ZM4 12H20M12 4V20");
pub const ZOOM_OUT_ICON: Icon = Icon(
    "M10 3C14 3 17 6 17 10C17 14 14 17 10 17C6 17 3 14 3 10C3 6 6 3 10 3ZM15 15L21 21M7 10H13",
);
pub const ZOOM_IN_ICON: Icon = Icon(
    "M10 3C14 3 17 6 17 10C17 14 14 17 10 17C6 17 3 14 3 10C3 6 6 3 10 3ZM15 15L21 21M7 10H13M10 7V13",
);
pub const PREVIOUS_ICON: Icon = Icon("M15 5L8 12L15 19");
pub const NEXT_ICON: Icon = Icon("M9 5L16 12L9 19");
/// For a person's own toolbar: an arrow at a line on either side, and an arrow back round
/// three quarters of a circle.
const FIRST_ICON: Icon = Icon("M17 5L10 12L17 19M7 5V19");
const LAST_ICON: Icon = Icon("M7 5L14 12L7 19M17 5V19");
const UPRIGHT_ICON: Icon = Icon(
    "M5 8V3M5 8H10M5 8C7 5 10 4 13 4.5C17 5.3 20 8.5 20 12.5C20 17 16.5 20 12.5 20C9 20 6 18 5 15",
);
/// Copy: a sheet, and behind it what is seen of another.
pub const COPY_ICON: Icon = Icon("M9 8H20V21H9ZM15 8V3H4V16H9");
/// The orientation's icons: three quarters of a circle with an arrowhead at its
/// clockwise end; a dashed vertical axis between two triangles pointing away from it; a sheet
/// whose top right corner is turned over.
const ROTATE_ICON: Icon =
    Icon("M12 5C15.87 5 19 8.13 19 12C19 15.87 15.87 19 12 19C8.13 19 5 15.87 5 12M2 15L5 12L8 15");
const MIRROR_ICON: Icon = Icon("M12 2V5M12 8V11M12 14V17M12 20V22M9 7V17L3 12ZM15 7V17L21 12Z");
/// Reset Orientation's: an arrow back round.
const RESET_ICON: Icon = Icon(
    "M5 8V3M5 8H10M5 8C7 5 10 4 13 4.5C17 5.3 20 8.5 20 12.5C20 17 16.5 20 12.5 20C9 20 6 18 5 15",
);
/// A sheet off the level.
const ANGLE_ICON: Icon = Icon("M8 3L21 7L16 21L3 17Z");
const BACK_ICON: Icon = Icon("M5 3H14L19 8V21H5ZM14 3V8H19");

/// The hand tool's icon: four fingers and a thumb, open.
pub const HAND_ICON: Icon = Icon(
    "M8 12V5.5C8 4 10 4 10 5.5V11M10 11V4C10 2.5 12 2.5 12 4V11M12 11V5C12 3.5 14 3.5 14 5V11\
     M14 11V7C14 5.5 16 5.5 16 7V14C16 18 14 21 11 21C8 21 7 19.5 5 16C4.3 14.8 5.8 13.6 6.8 14.6L8 15.8V12",
);

/// The settings of `file.open`: a path, or a handle of the session's disk host, or neither (the
/// Window asks by the system's file dialog).
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OpenSettings {
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub handle: Option<String>,
    /// The file at `path` is brought to the window's document. It matters only for a file that a
    /// command can take: that command then runs on the document. Any other file opens in place of
    /// the document, as without it.
    #[serde(default)]
    pub onto_document: bool,
}

/// The settings of natural size and pixel for pixel.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PpiSettings {
    /// Pixels per inch of the display; 72 by default.
    #[serde(default = "ppi_default")]
    pub ppi: f64,
}

impl Default for PpiSettings {
    fn default() -> PpiSettings {
        PpiSettings { ppi: ppi_default() }
    }
}

fn ppi_default() -> f64 {
    72.0
}

/// The settings of natural size.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NaturalSettings {
    /// Pixels per inch of the display; the display's own by default.
    #[serde(default)]
    pub ppi: Option<f64>,
}

/// The settings of zoom in and out.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FactorSettings {
    /// Above 1; 2 by default.
    #[serde(default = "factor_default")]
    pub factor: f64,
}

impl Default for FactorSettings {
    fn default() -> FactorSettings {
        FactorSettings {
            factor: factor_default(),
        }
    }
}

fn factor_default() -> f64 {
    2.0
}

/// A point of the document area in logical pixels.
#[derive(Clone, Copy, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AreaPoint {
    pub x: f64,
    pub y: f64,
}

/// The settings of `view.zoom.set`: exactly one of `scale`, `percent` and `factor`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ZoomSetSettings {
    /// Logical pixels per point.
    #[serde(default)]
    pub scale: Option<f64>,
    /// A percent of the real size on the window's display; 100 is Natural Size.
    ///
    #[serde(default)]
    pub percent: Option<f64>,
    /// Times the zoom as it stands; the window then shows the nearest scale at which its picture
    /// stands pixel for pixel.
    #[serde(default)]
    pub factor: Option<f64>,
    /// The point of the area kept on the same page point; the area's center by default.
    #[serde(default)]
    pub at: Option<AreaPoint>,
}

/// The settings of `view.zoom.rect`: a rectangle of the area, logical pixels, y down.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RectSettings {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

/// The settings of `view.zoom.place`: a rectangle of a page in its default user space, points, y up.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlaceSettings {
    /// The page, from 1.
    pub page: usize,
    pub left: f64,
    pub bottom: f64,
    pub right: f64,
    pub top: f64,
}

/// `view.zoom.place` of `rect` (left, bottom, right, top) of `page`.
pub(crate) fn zoom_place_run(page: usize, [left, bottom, right, top]: [f64; 4]) -> Invocation {
    Invocation {
        id: ZOOM_PLACE.as_str().to_string(),
        settings: serde_json::json!({
            "page": page, "left": left, "bottom": bottom, "right": right, "top": top
        }),
    }
}

/// The text of the button that runs `view.zoom.place` in a window that is `near` or not.
pub fn zoom_place_name(near: bool) -> &'static str {
    if near {
        "place-zoom-back"
    } else {
        "place-zoom"
    }
}

/// The settings of `view.turn.to`. With no angle the tool is taken in hand that has a field for it.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TurnToSettings {
    /// How far the picture is seen turned from how the page stands upright: degrees clockwise, −360 to
    /// 360.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub degrees: Option<f64>,
}

/// The settings of `view.mirror`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MirrorSettings {
    /// Whether the picture is to be a mirror image; absent, switch it.
    #[serde(default)]
    pub mirrored: Option<bool>,
}

/// The settings of `view.back`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BackSettings {
    /// Whether the sheet is to be seen from its back; absent, switch it.
    #[serde(default)]
    pub back: Option<bool>,
}

/// The settings of `view.pan`: the page moves by `(dx, dy)` logical pixels.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanSettings {
    #[serde(default)]
    pub dx: f64,
    #[serde(default)]
    pub dy: f64,
}

/// Registers the command of the recent files, which a program without a document has too.
pub(crate) fn register_recent(r: &mut Registrar) -> Result<(), Error> {
    r.command(ClearRecent)
}


pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    let key = |key| Chord::new(Mods::NONE, key);
    let primary = |key| Chord::new(Mods::PRIMARY, key);
    let primary_shift = |key| Chord::new(Mods::PRIMARY.with(Mods::SHIFT), key);
    let bar = |order| ToolbarPlace::new(ToolbarPlace::NAVIGATE, order);
    r.command(OpenFile)?;
    register_recent(r)?;
    r.command(ReloadFile)?;
    r.command(Act::<NoSettings> {
        spec: Spec::new(PAGE_PREVIOUS)
            .repeats()
            .menu(MenuPlace::new(MenuId::Document, 0, 0))
            .chord(key(Key::PageUp))
            .toolbar(bar(8).apart(), PREVIOUS_ICON),
        act: |s, w, _| s.go_to_page(w, |page, _| page.saturating_sub(1)),
    })?;
    r.command(Act::<NoSettings> {
        spec: Spec::new(PAGE_NEXT)
            .repeats()
            .menu(MenuPlace::new(MenuId::Document, 0, 1))
            .chord(key(Key::PageDown))
            .toolbar(bar(9), NEXT_ICON),
        act: |s, w, _| s.go_to_page(w, |page, _| page + 1),
    })?;
    r.command(Act::<NoSettings> {
        spec: Spec::new(PAGE_FIRST)
            .menu(MenuPlace::new(MenuId::Document, 1, 0))
            .chord(key(Key::Home))
            .for_toolbar(FIRST_ICON),
        act: |s, w, _| s.go_to_page(w, |_, _| 1),
    })?;
    r.command(Act::<NoSettings> {
        spec: Spec::new(PAGE_LAST)
            .menu(MenuPlace::new(MenuId::Document, 1, 1))
            .chord(key(Key::End))
            .for_toolbar(LAST_ICON),
        act: |s, w, _| s.go_to_page(w, |_, pages| pages),
    })?;
    r.command(Act::<NoSettings> {
        spec: Spec::new(ZOOM_FIT)
            .menu(MenuPlace::new(MenuId::View, 0, 0))
            .chord(primary(Key::Digit0))
            .toolbar(bar(2), FIT_ICON),
        act: |s, w, _| s.set_zoom(w, Zoom::Fit, None),
    })?;
    r.command(Checked::<NaturalSettings> {
        spec: Spec::new(ZOOM_NATURAL)
            .menu(MenuPlace::new(MenuId::View, 0, 1))
            .chord(primary(Key::Digit1))
            .toolbar(bar(3), NATURAL_ICON),
        check: |s| s.ppi.map_or(Ok(()), |ppi| positive("ppi", ppi)),
        act: |s, w, settings| s.set_zoom(w, Zoom::Natural(settings.ppi), None),
    })?;
    r.command(Checked::<PpiSettings> {
        spec: Spec::new(ZOOM_PIXELS)
            .menu(MenuPlace::new(MenuId::View, 0, 2))
            .chord(primary(Key::Digit2))
            .toolbar(bar(4), PIXELS_ICON),
        check: |s| positive("ppi", s.ppi),
        act: |s, w, settings| s.set_zoom(w, Zoom::Pixels(settings.ppi), None),
    })?;
    r.command(Checked::<FactorSettings> {
        spec: Spec::new(ZOOM_IN)
            .repeats()
            .menu(MenuPlace::new(MenuId::View, 1, 0))
            .chord(primary(Key::Equal))
            .toolbar(bar(7), ZOOM_IN_ICON),
        check: |s| above_one(s.factor),
        act: |s, w, settings| s.zoom_by(w, settings.factor),
    })?;
    r.command(Checked::<FactorSettings> {
        spec: Spec::new(ZOOM_OUT)
            .repeats()
            .menu(MenuPlace::new(MenuId::View, 1, 1))
            .chord(primary(Key::Minus))
            .toolbar(bar(5), ZOOM_OUT_ICON),
        check: |s| above_one(s.factor),
        act: |s, w, settings| s.zoom_by(w, 1.0 / settings.factor),
    })?;
    r.command(Act::<NoSettings> {
        spec: Spec::new(PLACE_PREVIOUS)
            .repeats()
            .menu(MenuPlace::new(MenuId::View, 1, 2))
            .chord(primary(Key::BracketLeft))
            .also(Chord::new(Mods::ALT, Key::Left), json!({})),
        act: |s, w, _| s.step_view(w, true),
    })?;
    r.command(Act::<NoSettings> {
        spec: Spec::new(PLACE_NEXT)
            .repeats()
            .menu(MenuPlace::new(MenuId::View, 1, 3))
            .chord(primary(Key::BracketRight))
            .also(Chord::new(Mods::ALT, Key::Right), json!({})),
        act: |s, w, _| s.step_view(w, false),
    })?;
    r.command(Checked::<ZoomSetSettings> {
        spec: Spec::new(ZOOM_SET),
        check: |s| match (s.scale, s.percent, s.factor) {
            (Some(scale), None, None) => positive("scale", scale),
            (None, Some(percent), None) => positive("percent", percent),
            (None, None, Some(factor)) => positive("factor", factor),
            _ => Err("one of “scale”, “percent” and “factor”".to_string()),
        },
        act: |s, w, settings| {
            let at = settings.at.map(|at| [at.x, at.y]);
            if let Some(factor) = settings.factor {
                s.zoom_about(w, factor, at);
                return;
            }
            let zoom = match (settings.scale, settings.percent) {
                (Some(scale), _) => Zoom::Scale(scale),
                (None, Some(100.0)) => Zoom::Natural(None),
                (None, Some(percent)) => {
                    let Some(view) = s.view(w) else {
                        return;
                    };
                    Zoom::Scale(view.scale_at(percent))
                }
                (None, None) => return,
            };
            s.set_zoom(w, zoom, at);
        },
    })?;
    r.command(Checked::<RectSettings> {
        spec: Spec::new(ZOOM_RECT),
        check: rectangle,
        act: |s, w, r| s.zoom_rect(w, [r.left, r.top, r.right, r.bottom]),
    })?;
    r.command(Checked::<PlaceSettings> {
        spec: Spec::new(ZOOM_PLACE),
        check: |of| {
            let sides = [of.left, of.bottom, of.right, of.top];
            match sides.iter().all(|side| side.is_finite()) {
                true => Ok(()),
                false => Err(format!("the place's sides must be numbers, got {sides:?}")),
            }
        },
        act: |s, w, of| {
            let rect = [of.left, of.bottom, of.right, of.top];
            s.zoom_place(w, page_rect(of.page, rect));
        },
    })?;
    r.command(Act::<PanSettings> {
        spec: Spec::new(PAN),
        act: |s, w, settings| s.pan(w, settings.dx, settings.dy),
    })?;
    r.command(Act::<NoSettings> {
        spec: Spec::new(TURN_CLOCKWISE)
            .menu(MenuPlace::new(MenuId::View, 2, 0))
            .chord(primary(Key::R))
            .toolbar(bar(11).yields(1), ROTATE_ICON),
        act: |s, w, _| s.orient(w, |o| o.turned(1)),
    })?;
    r.command(Act::<NoSettings> {
        spec: Spec::new(TURN_COUNTERCLOCKWISE)
            .menu(MenuPlace::new(MenuId::View, 2, 1))
            .chord(primary_shift(Key::R)),
        act: |s, w, _| s.orient(w, |o| o.turned(-1)),
    })?;
    r.command(TurnTo)?;
    r.command(Act::<MirrorSettings> {
        spec: Spec::new(MIRROR)
            .menu(MenuPlace::new(MenuId::View, 2, 3))
            .chord(primary_shift(Key::M))
            .toolbar(bar(12).yields(1), MIRROR_ICON),
        act: |s, w, settings| {
            s.orient(w, |o| match settings.mirrored {
                Some(mirrored) if mirrored == o.mirrored() => o,
                _ => o.mirror(),
            });
        },
    })?;
    crate::session::linked::register(r)?;
    crate::points_tool::register(r)?;
    r.command(Act::<BackSettings> {
        spec: Spec::new(BACK)
            .menu(MenuPlace::new(MenuId::View, 2, 4))
            .chord(primary_shift(Key::B))
            .toolbar(bar(13).yields(1), BACK_ICON),
        act: |s, w, settings| {
            s.orient(w, |o| match settings.back {
                Some(back) if back == o.back() => o,
                _ => o.turn_over(),
            });
        },
    })?;
    r.command(Act::<NoSettings> {
        spec: Spec::new(ORIENTATION_RESET)
            .menu(MenuPlace::new(MenuId::View, 2, 5))
            .for_toolbar(UPRIGHT_ICON),
        act: |s, w, _| s.reset_orientation(w),
    })?;
    r.command(Act::<NoSettings> {
        spec: Spec::new(DRAW_STOP)
            .menu(MenuPlace::new(MenuId::View, 3, 0))
            .chord(key(Key::Escape))
            .stops(),
        act: |s, w, _| s.stop_drawing(w),
    })?;
    r.tool(Box::new(|| Box::new(ToAngle::default())))?;
    r.tool(Box::new(|| Box::new(Hand::default())))
}

/// The Magnifier: the built-in extension `view.magnifier`, a guest.
pub(crate) fn magnifier() -> Box<dyn ifpdf_view_extension::Guest> {
    Box::new(ifpdf_view_browse::Magnifier::new())
}

/// A rectangle of `view.zoom.rect`: four finite numbers, its corners in order, not a point (a
/// flat one is zoomed by its length).
fn rectangle(r: &RectSettings) -> Result<(), String> {
    let sides = [r.left, r.top, r.right, r.bottom];
    if !sides.iter().all(|side| side.is_finite()) {
        return Err(format!(
            "the rectangle's sides must be numbers, got {sides:?}"
        ));
    }
    if r.right < r.left || r.bottom < r.top {
        return Err("“right” and “bottom” must not be less than “left” and “top”".to_string());
    }
    if r.right == r.left && r.bottom == r.top {
        return Err("the rectangle is a point".to_string());
    }
    Ok(())
}

fn positive(key: &'static str, value: f64) -> Result<(), String> {
    if value.is_finite() && value > 0.0 {
        Ok(())
    } else {
        Err(format!("“{key}” must be a number above 0, got {value}"))
    }
}

fn above_one(factor: f64) -> Result<(), String> {
    if factor.is_finite() && factor > 1.0 {
        Ok(())
    } else {
        Err(format!("“factor” must be a number above 1, got {factor}"))
    }
}

/// `file.open` of `source`, asked for again.
pub(crate) fn open_source(source: &Source) -> Invocation {
    match source {
        Source::Path(path) => Invocation::open_path(&path.to_string_lossy()),
        Source::Handle(handle) => Invocation {
            id: OPEN.as_str().to_string(),
            settings: json!({ "handle": handle.as_str() }),
        },
    }
}

/// `file.open`.
struct OpenFile;

impl Command for OpenFile {
    type Settings = OpenSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(OPEN)
            .mcp()
            .menu(MenuPlace::new(MenuId::File, 0, 0))
            .chord(Chord::new(Mods::PRIMARY, Key::O))
            .toolbar(ToolbarPlace::new(0, 0), OPEN_ICON)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: OpenSettings) -> Result<NoOutput, Error> {
        let window = cx
            .window()
            .ok_or_else(|| Error::new("command.window").arg("id", OPEN.as_str()))?;
        let source = match (settings.path, settings.handle) {
            // A file that goes to a command opens no document: the registry runs the command next.
            (Some(path), _) if cx.give(window, &path, settings.onto_document) => {
                return Ok(NoOutput {});
            }
            (Some(path), _) => Source::Path(PathBuf::from(path)),
            (None, Some(handle)) => Source::Handle(ifpdf_view_host::Handle::new(handle)),
            (None, None) => {
                cx.request(WindowRequest::ChooseFile(window));
                return Ok(NoOutput {});
            }
        };
        let window = cx.session_and_jobs().0.opens_in(window);
        if !cx.session().unsaved_work(window).is_empty() {
            let then = open_source(&source);
            cx.request(WindowRequest::Leave { window, then });
            return Ok(NoOutput {});
        }
        let (session, jobs) = cx.session_and_jobs();
        session.open(window, source, jobs);
        Ok(NoOutput {})
    }
}

/// `file.reload`: what the file holds now, whatever View has noticed; it waits for no rest, and with
/// no document that has a file it is gray ([`Session::can_reload`]).
struct ReloadFile;

impl Command for ReloadFile {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        // After Open Recent, which the Window puts at 1 of the group.
        Spec::new(RELOAD)
            .mcp()
            .menu(MenuPlace::new(MenuId::File, 0, 2))
    }

    fn run(&self, cx: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
        if let Some(window) = cx.window() {
            if cx.session().can_reload(window) && !cx.session().unsaved_work(window).is_empty() {
                let then = Invocation::bare(RELOAD.as_str());
                cx.request(WindowRequest::Leave { window, then });
                return Ok(NoOutput {});
            }
            let (session, jobs) = cx.session_and_jobs();
            session.reload_file(window, jobs);
        }
        Ok(NoOutput {})
    }
}

/// `file.recent.clear`: the recent files forgotten, in every window's menus and the store; no
/// menu place of its own, no chord, not offered to the MCP server.
struct ClearRecent;

impl Command for ClearRecent {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(RECENT_CLEAR)
    }

    fn run(&self, cx: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
        cx.session().change_recent(crate::RecentChange::Cleared);
        Ok(NoOutput {})
    }
}

/// `view.turn.to`: the page seen turned by any angle, of linked files
/// this one alone. Where it is not
/// available it changes nothing; over a page repeated it is refused, as the repeat is over a page at an
/// angle.
struct TurnTo;

impl Command for TurnTo {
    type Settings = TurnToSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(TURN_TO).menu(MenuPlace::new(MenuId::View, 2, 2))
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: TurnToSettings) -> Result<NoOutput, Error> {
        if let Some(degrees) =
            (settings.degrees).filter(|degrees| Tilt::apart(*degrees, false).is_none())
        {
            return Err(Error::new("command.settings")
                .arg("id", TURN_TO.as_str())
                .arg(
                    "reason",
                    format!("“degrees” must be a number from −360 to 360, got {degrees}"),
                ));
        }
        let Some(window) = cx.window() else {
            return Ok(NoOutput {});
        };
        let session = cx.session();
        if session.view(window).is_some_and(|view| view.repeats()) {
            return Err(Error::new("view.turn.repeat"));
        }
        if !session.can_turn(window) {
            return Ok(NoOutput {});
        }
        let Some(degrees) = settings.degrees else {
            session.pick_tool(window, TURN_TO.as_str())?;
            return Ok(NoOutput {});
        };
        let mirrored = (session.view(window)).is_some_and(|view| view.orientation().mirrored());
        if let Some((turns, tilt)) = Tilt::apart(degrees, mirrored) {
            if session.linked(window) {
                session.turn_to(window, turns, tilt);
            } else {
                session.look(window, None, |orientation, _| (orientation.at(turns), tilt));
            }
        }
        Ok(NoOutput {})
    }
}

/// A command that changes the view of the window it runs in.
struct Act<S> {
    spec: Spec,
    act: fn(&mut Session, WindowId, S),
}

impl<S> Command for Act<S>
where
    S: Serialize + DeserializeOwned + JsonSchema + Default + Send + Sync + 'static,
{
    type Settings = S;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        self.spec.clone()
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: S) -> Result<NoOutput, Error> {
        if let Some(window) = cx.window() {
            (self.act)(cx.session(), window, settings);
        }
        Ok(NoOutput {})
    }
}

/// [`Act`] with a check of its settings beyond their schema.
struct Checked<S> {
    spec: Spec,
    check: fn(&S) -> Result<(), String>,
    act: fn(&mut Session, WindowId, S),
}

impl<S> Command for Checked<S>
where
    S: Serialize + DeserializeOwned + JsonSchema + Default + Send + Sync + 'static,
{
    type Settings = S;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        self.spec.clone()
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: S) -> Result<NoOutput, Error> {
        (self.check)(&settings).map_err(|reason| {
            Error::new("command.settings")
                .arg("id", self.spec.id.as_str())
                .arg("reason", reason)
        })?;
        if let Some(window) = cx.window() {
            (self.act)(cx.session(), window, settings);
        }
        Ok(NoOutput {})
    }
}

/// The wheel's zoom: the scale is multiplied by this to the power of the logical pixels scrolled.
pub(crate) const WHEEL_ZOOM: f64 = 1.005;

/// The hand tool: a drag with the primary or the middle button pans the page; the wheel does
/// what its rows in Settings › Controls say ([`wheel`]); the arrow keys move the page with every tool,
/// so they are the Window's. It keeps the last pointer point itself and changes
/// nothing but by an invocation.
#[derive(Default)]
struct Hand {
    last: Option<[f64; 2]>,
}

fn invocation(id: CommandId, settings: serde_json::Value) -> Reply {
    Reply::Run(Invocation {
        id: id.as_str().to_string(),
        settings,
    })
}















pub(crate) fn wheel(cx: &ToolContext<'_>, e: &PointerEvent) -> Reply {
    wheel_on(cx, e, cfg!(target_os = "macos"))
}

/// [`wheel`] with the system named for Zoom and Pages ([`notches`]): `mac`, macOS.
pub(crate) fn wheel_on(cx: &ToolContext<'_>, e: &PointerEvent, mac: bool) -> Reply {
    let PointerKind::Wheel { dx, dy, lines } = e.kind else {
        return Reply::Ignored;
    };
    let zoom = |power: f64| {
        if cx.session().view(cx.window()).is_none() {
            return Reply::Ignored;
        }
        let factor = WHEEL_ZOOM.powf(power);
        invocation(
            ZOOM_SET,
            json!({ "factor": factor, "at": { "x": e.surface.x, "y": e.surface.y } }),
        )
    };
    if !lines {
        return if e.mods.primary {
            zoom(dy - dx)
        } else {
            invocation(PAN, json!({ "dx": dx, "dy": dy }))
        };
    }
    let held = if e.mods.primary {
        WheelHeld::Primary
    } else if e.mods.shift {
        WheelHeld::Shift
    } else {
        WheelHeld::None
    };
    let (turn, tilt) = if e.mods.shift {
        (if dx.abs() > dy.abs() { dx } else { dy }, 0.0)
    } else {
        (dy, dx)
    };
    let session = cx.session();
    let up_down = || invocation(PAN, json!({ "dx": tilt, "dy": turn }));
    let moves = || {
        session
            .view(cx.window())
            .is_some_and(|view| view.moves()[1])
    };
    match session.wheel_does(held) {
        // Handled, so that nothing else takes the event in its place.
        WheelDoes::Off => Reply::Handled,
        WheelDoes::UpDown => up_down(),
        WheelDoes::LeftRight => invocation(PAN, json!({ "dx": turn + tilt, "dy": 0.0 })),
        WheelDoes::Zoom if turn == 0.0 => Reply::Ignored,
        WheelDoes::Zoom => zoom(notches(turn, mac) * WHEEL_NOTCH),
        WheelDoes::Pages if turn == 0.0 || moves() => up_down(),
        WheelDoes::Pages => session
            .wheel_page(cx.window(), notches(turn, mac))
            .map_or(Reply::Handled, |page| {
                invocation(PAGE_GO, json!({ "page": page }))
            }),
    }
}

/// The part of a notch the wheel's Pages has not yet turned a page by: gathered in one
/// window on one document, dropped at a change of direction, of the page by another way, of the
/// window or of the document.
#[derive(Clone, Copy)]
pub(crate) struct Notches {
    window: WindowId,
    document: DocumentId,
    /// The page shown when the part was gathered, or the one the wheel asked for with it.
    page: usize,
    part: f64,
}

impl Session {
    /// The page the wheel's Pages goes to after a wheel's event of so many `notches`, negative
    /// toward the user and so toward the last page: a page for each whole notch gathered, held
    /// to the first and the last. `None`: no page to go to.
    fn wheel_page(&self, window: WindowId, notches: f64) -> Option<usize> {
        let view = self.view(window)?;
        let (document, page) = (view.document?, view.page());
        let mut kept = self.notches.lock().unwrap_or_else(PoisonError::into_inner);
        let gathered = kept.filter(|k| {
            (k.window, k.document, k.page) == (window, document, page) && k.part * notches > 0.0
        });
        let sum = gathered.map_or(0.0, |k| k.part) + notches;
        let whole = (sum + NOTCH_ROUNDING.copysign(sum)).trunc();
        let to = ((page as f64 - whole).max(1.0) as usize).min(view.pages().max(1));
        *kept = Some(Notches {
            window,
            document,
            page: to,
            part: sum - whole,
        });
        (to != page).then_some(to)
    }

    /// The window goes to `page`: a part of a notch gathered for another page of it is dropped.
    pub(crate) fn drop_notches(&mut self, window: WindowId, page: usize) {
        let kept = self.notches.get_mut();
        let kept = kept.unwrap_or_else(PoisonError::into_inner);
        if kept.is_some_and(|k| k.window == window && k.page != page) {
            *kept = None;
        }
    }
}

impl Tool for Hand {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            id: HAND,
            chord: None,
            icon: HAND_ICON,
            toolbar: Some(ToolbarPlace::new(ToolbarPlace::NAVIGATE, 0)),
            shape: PointerShape::Hand,
        }
    }

    /// The open hand, closed while its drag lasts.
    fn shape(&self, _cx: &ToolView<'_>) -> PointerShape {
        if self.last.is_some() {
            PointerShape::HandClosed
        } else {
            PointerShape::Hand
        }
    }

    fn pointer(&mut self, cx: &mut ToolContext<'_>, e: &PointerEvent) -> Reply {
        let point = [e.surface.x, e.surface.y];
        match e.kind {
            PointerKind::Down if matches!(e.button, Some(Button::Primary | Button::Middle)) => {
                self.last = Some(point);
                Reply::Handled
            }
            PointerKind::Move => match self.last.replace(point) {
                Some(last) => invocation(
                    PAN,
                    json!({ "dx": point[0] - last[0], "dy": point[1] - last[1] }),
                ),
                None => {
                    self.last = None;
                    Reply::Ignored
                }
            },
            PointerKind::Up | PointerKind::Leave => {
                self.last = None;
                Reply::Handled
            }
            PointerKind::Wheel { .. } => wheel(cx, e),
            _ => Reply::Ignored,
        }
    }
}

/// The tool of `view.turn.to`: it moves the page as the Hand does,
/// and its strip has the field of the angle and Reset Orientation. Esc gives way to the Hand; the angle
/// stays.
#[derive(Default)]
struct ToAngle {
    hand: Hand,
}

impl Tool for ToAngle {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            id: TURN_TO.as_str(),
            chord: None,
            icon: ANGLE_ICON,
            toolbar: None,
            shape: PointerShape::Hand,
        }
    }

    fn gate(&self) -> Option<ToolGate> {
        Some(Arc::new(|session, window| session.can_turn(window)))
    }

    fn shape(&self, cx: &ToolView<'_>) -> PointerShape {
        self.hand.shape(cx)
    }

    fn pointer(&mut self, cx: &mut ToolContext<'_>, e: &PointerEvent) -> Reply {
        self.hand.pointer(cx, e)
    }

    fn key(&mut self, _cx: &mut ToolContext<'_>, e: &KeyEvent) -> Reply {
        match e.key {
            Key::Escape => invocation(TOOL_PICK, json!({ "id": HAND })),
            _ => Reply::Ignored,
        }
    }

    fn options(&self, cx: &ToolView<'_>) -> Option<Content> {
        let (session, window) = (cx.session(), cx.window());
        let reset = Content::Press {
            icon: RESET_ICON,
            label: Text::Key(TextKey::command_title(ORIENTATION_RESET)),
            run: Invocation {
                id: ORIENTATION_RESET.as_str().to_string(),
                settings: json!({}),
            },
            on: false,
            enabled: session.command_available(window, ORIENTATION_RESET.as_str()),
        };
        Some(Content::Bar {
            needed: vec![angle(session, window)?, reset],
            last: None,
            under: Vec::new(),
        })
    }
}

/// The field of the angle the page of `window` is seen turned by, for a strip; gray where it cannot be
/// turned.
pub(crate) fn angle(session: &Session, window: WindowId) -> Option<Content> {
    let view = session.view(window)?;
    let orientation = view.orientation();
    let told = (view.tilt()).told(orientation.turns(), orientation.mirrored());
    // The decimals of the number told: two, or the three that tell a page off the level.
    let decimals = match told.split_once('.') {
        Some((_, part)) if part.len() > 2 => 3,
        _ => 2,
    };
    let amount = Content::Amount {
        label: Text::Key(TextKey::message("turn-angle")),
        value: told.parse().ok()?,
        decimals,
        unit: Text::Plain("°".to_string()),
        tip: None,
        run: Invocation {
            id: TURN_TO.as_str().to_string(),
            settings: json!({}),
        },
        key: "degrees".to_string(),
        enabled: session.can_turn(window),
        length: None,
        range: Some([-360.0, 360.0]),
        check: None,
    };
    Some(Content::Stepped {
        amount: Box::new(amount),
        step: [0.1, 1.0],
    })
}

/// The Magnifier's icon: the zoom buttons' lens and handle with nothing inside; View's pointer
/// shows it for the shape `Lens`.
pub const MAGNIFIER_ICON: Icon = Icon(ifpdf_view_browse::MAGNIFIER_ICON);
