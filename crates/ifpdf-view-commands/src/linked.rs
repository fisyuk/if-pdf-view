//! Linked windows: windows that move, zoom, turn and
//! change pages together. The model is [`crate::link`]; here the session tells it where its windows
//! stand, moves those that follow, and ends a link with its window or its document.
//!
//! A window leads by a person's move of its own ([`Session::moved_from`], [`Session::step_view`]),
//! and by a resize, a new frame of the repeat or the end of a movement of the zoom that changes its
//! scale. While followers are moved, and while one step goes on by several moves
//! ([`Session::in_one_step`]), nothing leads.
//!
//! Linked files side by side in one window have one Fit: each
//! has a bound, the scale at which the page of every one of them fits its pane
//! ([`Session::write_bounds`]), and Fit gives no more. The bounds come first, and what follows moves
//! after them.
//!
//! Two linked files can be aligned by points: a click in one and a
//! click in the other make a point whole, the file clicked last stays and the other comes to it
//! ([`Session::set_point`]). What the points say is [`crate::points`]' to reckon; they live as long as
//! the two stand as they gave it, which [`Session::telling_links`] looks at after each change. Aligned
//! files have common limits: the views of all fit, are centered and end by one region, the smallest
//! about their pages as these lie on each other ([`Session::beside`]).
//!
//! Each linked file is shown at an angle of its own, and the links speak
//! of the pages as they are shown, turned. Three things change the angle of a linked file: a step of it
//! alone ([`Session::turn_to`]), the points, and Reset Orientation ([`Session::reset_orientation`]).
//! Each writes the angles, the stands made for them and the points in one go: a run of
//! [`Session::telling_links`] between two of these would drop the points for good.
//!
//! Linked windows show the same inks too: a command that changes which inks a window shows
//! changes them in the others ([`Session::lead_inks`]). It moves nothing and makes no leader. What an
//! ink is in its file, its color, kind and place, stays each window's own, as layers do.

use std::collections::HashMap;

use ifpdf_view_document::Tilt;
use ifpdf_view_extension as wire;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{RunContext, Session, WindowId, guarded};
use crate::Error;
use crate::extension::{Registrar, Text};
use crate::history::Spot;
use crate::inks::Inks;
use crate::laid::Laid;
use crate::link::{Follow, Links, ONE_SCALE, Place, Stand, Turned, follow, one_scale};
use crate::points::{Aligned, Half, Now, Point, Points, SIZE_MOST, Step, Which, stepped};
use crate::registry::{Command, CommandId, MenuId, MenuPlace, NoOutput, NoSettings, Spec};
use crate::texts::TextKey;
use crate::view::{Beside, Keep, Orientation, View, Zoom};
use crate::viewing::{LINK, LINK_ALONE, MirrorSettings, UNLINK};

/// The least way of a follower, logical pixels: under it only rounding moves.
const STILL: f64 = 1e-9;

/// The largest shift of a [`LinkPair`] either way, points.
const SHIFT_MOST: f64 = 1e7;

/// `view.link.point`: what the tool Align by Points runs.
pub(crate) const LINK_POINT: CommandId = CommandId::new("view.link.point");
/// `view.link.points`.
pub const LINK_POINTS: CommandId = CommandId::new("view.link.points");
/// `view.link.points.clear`.
pub(crate) const LINK_POINTS_CLEAR: CommandId = CommandId::new("view.link.points.clear");
/// `view.link.turn`.
pub(crate) const LINK_TURN: CommandId = CommandId::new("view.link.turn");
/// `view.link.mirror`.
pub(crate) const LINK_MIRROR: CommandId = CommandId::new("view.link.mirror");

/// The size of a [`LinkPair`] that gives none.
fn one_size() -> f64 {
    1.0
}

/// How this window's page stands to the other one's, as an extension gives it to `view.link`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkPair {
    /// This window's page number less the other's.
    pub page: i64,
    /// Where the other page's top left corner lies on this one, points right and down from its top
    /// left corner.
    pub shift: [f64; 2],
    /// How much larger the other page is on this one, 0.05 to 20; absent, 1.
    #[serde(default = "one_size")]
    pub size: f64,
    /// This window's scale over the other's.
    pub zoom: f64,
    /// Quarter turns clockwise of the other's page, 0 to 3, about its top left corner.
    pub turn: u8,
    /// Whether the other's page is mirrored left to right before it is turned.
    pub mirror: bool,
    /// How many points tie the two files, as the link tells it; no setting, whatever it is.
    #[serde(default)]
    pub points: u8,
}

impl LinkPair {
    /// Why it is no pair; none where it is one.
    fn wrong(&self) -> Option<&'static str> {
        let within = |by: f64| by.is_finite() && by.abs() <= SHIFT_MOST;
        if !(self.zoom.is_finite() && self.zoom > 0.0) {
            Some("“zoom” must be above 0")
        } else if self.turn > 3 {
            Some("“turn” must be 0 to 3")
        } else if !(1.0 / SIZE_MOST..=SIZE_MOST).contains(&self.size) {
            Some("“size” must be 0.05 to 20")
        } else if !self.shift.into_iter().all(within) {
            Some("“shift” must be at most 10000000 points either way")
        } else {
            None
        }
    }

    /// The same as a link has it: the two look alike. The pair moves the corner of one shown page to
    /// the other's; a link is by the crop boxes, whose top left corners lie at `own` and `other` on
    /// the two pages shown.
    fn stand(&self, own: [f64; 2], other: [f64; 2]) -> Stand {
        let mirrored = if self.mirror {
            Orientation::UPRIGHT.mirror()
        } else {
            Orientation::UPRIGHT
        };
        let pages = Laid {
            size: self.size,
            turn: mirrored.turned((self.turn % 4) as i8),
            shift: self.shift,
        };
        let Laid { size, turn, shift } = pages.on_crops(own, other);
        Stand {
            page: self.page,
            turn,
            shift,
            size,
            zoom: self.zoom,
            look: turn.undone(),
        }
    }
}

/// The settings of `view.link`.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkSettings {
    /// The other window's number.
    pub window: u64,
    /// Whether the two are to be linked; absent, they are. Off takes the other window out.
    #[serde(default)]
    pub on: Option<bool>,
    /// How this window stands to the other; absent, as the two are on the screen.
    #[serde(default)]
    pub pair: Option<LinkPair>,
}

/// The settings of `view.link` as a guest gives them; why the command would refuse them.
pub(crate) fn link_settings(given: serde_json::Value) -> Result<LinkSettings, String> {
    let settings: LinkSettings = serde_json::from_value(given).map_err(|e| e.to_string())?;
    match settings.pair.as_ref().and_then(LinkPair::wrong) {
        Some(reason) => Err(reason.to_string()),
        None => Ok(settings),
    }
}

/// The settings of `view.unlink` as a guest gives them: none, or an empty object.
pub(crate) fn no_settings(given: serde_json::Value) -> Result<(), String> {
    if given.is_null() {
        return Ok(());
    }
    let settings: Result<NoSettings, _> = serde_json::from_value(given);
    settings.map(|_| ()).map_err(|e| e.to_string())
}

/// The settings of `view.link.alone`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AloneSettings {
    /// Whether the window is to move alone; absent, switch it.
    #[serde(default)]
    pub on: Option<bool>,
}

/// The error of a command of the link on a window that cannot be linked.
fn no_window(id: CommandId) -> Error {
    Error::new("command.window").arg("id", id.as_str())
}

/// `view.link`: this window with another, or the other one out of the link. In no menu by itself:
/// Window › Link With makes a row for each window.
struct Link;

impl Command for Link {
    type Settings = LinkSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(LINK)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: LinkSettings) -> Result<NoOutput, Error> {
        if let Some(reason) = settings.pair.as_ref().and_then(LinkPair::wrong) {
            return Err(Error::new("command.settings")
                .arg("id", LINK.as_str())
                .arg("reason", reason));
        }
        let window = cx.window().ok_or_else(|| no_window(LINK))?;
        let done = cx.session().link_by(window, settings);
        done.then_some(NoOutput {}).ok_or_else(|| no_window(LINK))
    }
}

/// `view.unlink`: this window out of the linked ones.
struct Unlink;

impl Command for Unlink {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(UNLINK)
    }

    fn run(&self, cx: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
        if let Some(window) = cx.window() {
            cx.session().unlink(window);
        }
        Ok(NoOutput {})
    }
}

/// `view.link.alone`: this window without the ones linked with it, its inks too, or with them again.
struct Alone;

impl Command for Alone {
    type Settings = AloneSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(LINK_ALONE)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: AloneSettings) -> Result<NoOutput, Error> {
        if let Some(window) = cx.window() {
            cx.session().link_alone(window, settings.on);
        }
        Ok(NoOutput {})
    }
}

/// The settings of `view.link.points`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PointsSettings {
    /// Whether the tool is in hand; absent, the other way, but with `snap`, which alone puts nothing in
    /// hand or away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<bool>,
    /// Whether a point snaps to a line, a corner or a page box near it: for every window, and kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snap: Option<bool>,
}

/// `view.link.points`: the tool that aligns linked files by points, in hand or away.
struct AlignByPoints;

impl Command for AlignByPoints {
    type Settings = PointsSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(LINK_POINTS).menu(MenuPlace::new(MenuId::Window, 1, 6))
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: PointsSettings) -> Result<NoOutput, Error> {
        let window = cx.window().ok_or_else(|| no_window(LINK_POINTS))?;
        if let Some(snap) = settings.snap {
            (cx.session()).set_application(|arrangement| arrangement.points_snap = snap);
        }
        if settings.on.is_some() || settings.snap.is_none() {
            cx.session().take_points(window, settings.on)?;
        }
        Ok(NoOutput {})
    }

    fn checked(&self, session: &Session, window: WindowId) -> Option<bool> {
        Some(session.tool(window) == Some(LINK_POINTS.as_str()))
    }
}

/// Which of the two points of a pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Letter {
    A,
    B,
}

/// The settings of `view.link.point`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PointSettings {
    /// The whole point to move; absent, a click sets one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub letter: Option<Letter>,
    /// The page shown, from 1.
    pub page: usize,
    /// The place, points right and down from the top left corner of the crop box.
    pub at: [f64; 2],
    /// How far off the place can be, points.
    pub error: f64,
}

/// `view.link.point`: a place of this file, to be brought onto the same place of the other one.
struct SetPoint;

impl Command for SetPoint {
    type Settings = PointSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(LINK_POINT)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: PointSettings) -> Result<NoOutput, Error> {
        let PointSettings { at, error, .. } = settings;
        if !(at.iter().all(|along| along.is_finite()) && error.is_finite() && error >= 0.0) {
            return Err(Error::new("command.settings")
                .arg("id", LINK_POINT.as_str())
                .arg("reason", "“at” must be numbers and “error” 0 or above"));
        }
        if let Some(window) = cx.window() {
            let at = Point { at, error };
            cx.session()
                .set_point(window, settings.letter, settings.page, at);
        }
        Ok(NoOutput {})
    }
}

/// The settings of `view.link.points.clear`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClearPointsSettings {
    /// Only a point set in one file and in no other yet; absent, the whole points too.
    #[serde(default)]
    pub half: Option<bool>,
}

/// `view.link.points.clear`: the points this file shows go, and the place they gave.
struct ClearPoints;

impl Command for ClearPoints {
    type Settings = ClearPointsSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(LINK_POINTS_CLEAR)
    }

    fn run(
        &self,
        cx: &mut RunContext<'_>,
        settings: ClearPointsSettings,
    ) -> Result<NoOutput, Error> {
        if let Some(window) = cx.window() {
            (cx.session()).clear_points(window, settings.half.unwrap_or(false));
        }
        Ok(NoOutput {})
    }
}

/// The settings of `view.link.turn`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TurnSettings {
    /// 1, a quarter turn clockwise, or -1, one counterclockwise.
    pub quarters: i8,
}

/// `view.link.turn`: this file alone, the ones linked with it stay.
struct Turn;

impl Command for Turn {
    type Settings = TurnSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(LINK_TURN)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: TurnSettings) -> Result<NoOutput, Error> {
        if settings.quarters.unsigned_abs() != 1 {
            return Err(Error::new("command.settings")
                .arg("id", LINK_TURN.as_str())
                .arg("reason", "“quarters” must be 1 or -1"));
        }
        if let Some(window) = cx.window() {
            (cx.session()).step_alone(window, Step::Quarters(settings.quarters));
        }
        Ok(NoOutput {})
    }
}

/// `view.link.mirror`: this file alone, the ones linked with it stay.
struct Mirror;

impl Command for Mirror {
    type Settings = MirrorSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(LINK_MIRROR)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: MirrorSettings) -> Result<NoOutput, Error> {
        if let Some(window) = cx.window() {
            let shown = (cx.session().views.get(&window)).map(|view| view.orientation.mirrored());
            if settings.mirrored.is_none() || settings.mirrored != shown {
                cx.session().step_alone(window, Step::Mirror);
            }
        }
        Ok(NoOutput {})
    }
}

pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(Link)?;
    r.command(Unlink)?;
    r.command(Alone)?;
    r.command(AlignByPoints)?;
    r.command(SetPoint)?;
    r.command(ClearPoints)?;
    r.command(Turn)?;
    r.command(Mirror)
}

/// A point as the tool draws it: its place told from the crop box's corner of the page shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shown {
    pub letter: Letter,
    pub at: [f64; 2],
    pub whole: bool,
}

/// A point set in one file alone, as another file linked with it tells of it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct HalfTold {
    /// The one it is going to be.
    pub letter: Letter,
    /// Set in this file.
    pub here: bool,
}

/// What the strip of the tool tells of a file.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Told {
    /// The half point, and whether the last click lay too near to point A.
    pub half: Option<(HalfTold, bool)>,
    /// The whole points the page shows, the file earlier in the row first.
    pub points: Option<Points<WindowId>>,
}

/// Who leads once the stand of a pair is written.
#[derive(Clone, Copy)]
enum Led {
    /// The other one, and the last leader stays.
    Other,
    /// The other one, also along an axis on which its page fits; nobody follows but this one.
    Whole,
    /// This one of the two, from now on the last leader.
    By(WindowId),
}

/// The session's linked windows.
#[derive(Default)]
pub(crate) struct Linked {
    pub(super) links: Links<WindowId>,
    /// The points by which linked files are aligned.
    pub(super) points: Aligned<WindowId>,
    /// What each file that moves alone showed when it was left: by this it counts in the limits it
    /// has in common with others.
    left: Vec<(WindowId, Spread)>,
    /// The steps going on: above 0 no move leads.
    steps: usize,
    /// A change goes on that ends by telling of the links ([`Session::telling_links`]).
    telling: bool,
    /// The tabs that came into a pane beside others and are not linked there yet.
    pub(super) joins: Vec<WindowId>,
    /// Those that left their pane before they were linked, or were opened in none: linked where the
    /// pane is given back to them.
    pub(super) owed: Vec<WindowId>,
    /// The window whose inks the others took last, until it has composed them itself or a window
    /// leads.
    pub(super) inked: Option<WindowId>,
}

/// What a view shows whole: its page, and the stage told from the crop box's corner; none with Simulate
/// Seamless Print, where the frame is centered and not the page. And the angle it shows it at.
#[derive(Clone, Copy, Debug)]
struct Spread {
    page: usize,
    stage: Option<[f64; 4]>,
    tilt: Tilt,
}

/// The angle the file `of` counts as shown at in its link: one that moves alone, that at which it was
/// `left`.
fn tilt_of(
    links: &Links<WindowId>,
    left: &[(WindowId, Spread)],
    views: &HashMap<WindowId, View>,
    of: WindowId,
) -> Tilt {
    let was = (left.iter()).find(|(left, _)| *left == of && links.alone(of));
    match was {
        Some((_, was)) => was.tilt,
        None => views.get(&of).map_or(Tilt::NONE, View::tilt),
    }
}

/// The views a change of the limits is for ([`Session::write_bounds`]).
#[derive(Default)]
struct Others {
    windows: Vec<WindowId>,
    /// Those of them whose region in common with aligned files is another one, or gone.
    laid: Vec<WindowId>,
}

/// A pixel of the comparison of two pages, at 300 ppi, in points.
const PIXEL: f64 = 0.24;

/// `stand` as the interface of extensions has it: by the corners of the shown pages, on which the
/// crop boxes stand at `own` and `other`; `points` tie the two files.
fn wire_pair(stand: &Stand, own: [f64; 2], other: [f64; 2], points: u8) -> wire::LinkPair {
    let Laid { size, turn, shift } = stand.laid().on_pages(own, other);
    wire::LinkPair {
        page: stand.page,
        shift,
        size,
        zoom: stand.zoom,
        turn: turn.turns(),
        mirror: turn.mirrored(),
        points,
    }
}

/// The name of `window` by `names`.
pub(super) fn name_of(names: &[(WindowId, String)], window: WindowId) -> String {
    let named = names.iter().find(|(of, _)| *of == window);
    named.map_or_else(String::new, |(_, name)| name.clone())
}

impl View {
    /// Where the view stands, for a link; none without a document. A page that cannot be read has
    /// no size: it stands at its corner and nothing moves it. Its points are from the crop box's
    /// corner, so that two windows show one place whichever area each of them shows.
    pub(super) fn place(&self) -> Option<Place> {
        self.document?;
        let middle = self.bounds().map(|[left, top, right, bottom]| {
            [f64::midpoint(left, right), f64::midpoint(top, bottom)]
        });
        let [across, down] = self.moves();
        Some(Place {
            page: self.page,
            scale: self.scale,
            orientation: self.orientation,
            center: (self.page_point(self.center())).map_or([0.0, 0.0], |at| self.told(at)),
            middle: middle.map_or([0.0, 0.0], |at| self.told(at)),
            moves: if self.orientation.turns() % 2 == 1 {
                [down, across]
            } else {
                [across, down]
            },
        })
    }

    /// What the view shows whole; none without a page's size.
    fn spread(&self) -> Option<Spread> {
        let stage = self.stage()?;
        let told = |[left, top, right, bottom]: [f64; 4]| {
            let ([left, top], [right, bottom]) =
                (self.told([left, top]), self.told([right, bottom]));
            [left, top, right, bottom]
        };
        Some(Spread {
            page: self.page,
            stage: self.repetition().is_none().then(|| told(stage)),
            tilt: self.tilt(),
        })
    }

    /// Whether the window has an area to show a page in: one minimized can have none.
    fn has_area(&self) -> bool {
        self.area.width > 0.0 && self.area.height > 0.0
    }

    /// The zoom by which a view that follows one at `leader` takes `scale`: its own kind of
    /// zoom where that gives it, else the leader's, else a plain scale within the limits.
    fn zoom_led(&self, leader: Zoom, scale: f64) -> Option<Zoom> {
        let plain = self.scale_of(Zoom::Scale(scale))?;
        let kinds = [self.zoom, leader].into_iter();
        let mut kinds = kinds.filter(|kind| !matches!(kind, Zoom::Scale(_)));
        let gives = |kind: &Zoom| {
            (self.scale_of(*kind)).is_some_and(|scale| one_scale(scale, plain, ONE_SCALE))
        };
        Some(kinds.find(gives).unwrap_or(Zoom::Scale(plain)))
    }

    /// Whether the view stands at Fit, which gives it another scale now.
    fn fits_anew(&self) -> bool {
        self.zoom == Zoom::Fit && self.zoom_scale().is_some_and(|scale| scale != self.scale)
    }

    /// Whether `zoom` would leave the view as it is.
    fn stands_at(&self, zoom: Zoom) -> bool {
        match (self.zoom, zoom) {
            (Zoom::Scale(_), Zoom::Scale(scale)) => one_scale(self.scale, scale, 1e-12),
            (own, zoom) => own == zoom && self.scale_of(zoom) == Some(self.scale),
        }
    }
}

impl Session {
    /// Runs `f`, several moves of `window` that are one step: they write into a history that is
    /// dropped, and none of them leads the windows linked. What follows the step writes it and
    /// leads once.
    pub(crate) fn in_one_step<T>(
        &mut self,
        window: WindowId,
        f: impl FnOnce(&mut Session) -> T,
    ) -> T {
        let history = (self.views.get_mut(&window)).map(|view| std::mem::take(&mut view.history));
        self.linked.steps += 1;
        let done = f(self);
        self.linked.steps -= 1;
        if let Some((view, history)) = self.views.get_mut(&window).zip(history) {
            view.history = history;
        }
        done
    }

    /// Whether what `window` does moves other windows now.
    fn may_lead(&self, window: WindowId) -> bool {
        self.linked.steps == 0 && !self.linked.links.led_by(window).is_empty()
    }

    /// The window that led last where `window` follows it, and neither moves alone.
    pub(super) fn followed(&self, window: WindowId) -> Option<WindowId> {
        let links = &self.linked.links;
        let leader = links.leader(window).filter(|_| !links.alone(window))?;
        (leader != window && !links.alone(leader)).then_some(leader)
    }

    /// The window whose inks `window` took last and that still composes them, where neither moves alone.
    pub(super) fn inked_by(&self, window: WindowId) -> Option<WindowId> {
        let links = &self.linked.links;
        let by = self.linked.inked.filter(|by| *by != window)?;
        let both = !links.alone(window) && !links.alone(by) && links.between(window, by).is_some();
        both.then_some(by)
    }

    /// A command changed which inks `window` shows: each window linked with it shows them so too, by
    /// name, after it did `first`. None that moves alone, waits for its level or has no document.
    /// Only one whose inks shown differ then composes again.
    pub(crate) fn lead_inks(&mut self, window: WindowId, first: fn(&mut Inks)) {
        if !self.may_lead(window) || self.linked.links.alone(window) {
            return;
        }
        let Some(led) = self.views.get(&window).map(|view| view.inks.clone()) else {
            return;
        };
        self.linked.inked = Some(window);
        for other in self.linked.links.others(window) {
            if self.linked.links.alone(other) || self.waiting(other) {
                continue;
            }
            let before = self.shown_inks(other);
            let Some(mut inks) = self.take_inks(other) else {
                continue;
            };
            first(&mut inks);
            inks.show_as(&led);
            self.put_inks(other, inks, false);
            self.compose_if_shown_differs(other, &before);
        }
    }

    /// The person moved `window` from `from`: where it stands elsewhere now, it leads the windows
    /// linked with it. Not by [`Spot::near`], for which every Fit of a page is one place.
    pub(crate) fn lead_from(&mut self, window: WindowId, from: Option<Spot>) {
        if !self.may_lead(window) {
            return;
        }
        let at = |spot: &Spot| (spot.page, spot.orientation, spot.scale, spot.center);
        let here = self.spot(window);
        if (from.as_ref().zip(here.as_ref())).is_some_and(|(from, here)| at(from) != at(here)) {
            self.lead(window, true);
        }
    }

    /// `window` leads: each window that follows it goes to its place. `person`: by a person's
    /// move, noted in the followers' histories.
    fn lead(&mut self, window: WindowId, person: bool) {
        let view = self.views.get(&window);
        if view.is_some_and(|view| view.has_area() && view.size.is_some()) {
            self.linked.links.lead(window);
            self.linked.inked = None;
            self.move_by(window, person);
            // Of the pages they stand at now, not of those they left.
            self.fit_panes(Some(window));
        }
    }

    /// Moves the windows that follow `window` to where it asks them to be.
    fn move_by(&mut self, window: WindowId, person: bool) {
        for (follower, stand) in self.linked.links.led_by(window) {
            self.move_follower(follower, window, &stand, person, false);
        }
    }

    /// The most Fit may give `window` (P.5): the least scale at which the page of any pane of its group
    /// fits its area, by how the two stand to each other. A group is the panes of a row linked with
    /// each other that do not move alone; which of them is active has no part in it.
    fn bound(&self, window: WindowId) -> Option<f64> {
        let links = &self.linked.links;
        if links.alone(window) || !self.is_seen(window) {
            return None;
        }
        let mut group = Vec::new();
        for pane in self.panes(window) {
            if !links.alone(*pane)
                && let Some(stand) = links.between(*pane, window)
            {
                group.push((*pane, stand.zoom));
            }
        }
        if group.len() < 2 {
            return None;
        }
        let fits = group.into_iter().filter_map(|(pane, zoom)| {
            let own = self.views.get(&pane)?.own_fit()?;
            Some(if pane == window { own } else { own / zoom })
        });
        fits.reduce(f64::min)
    }

    /// The region the file `window` has in common with those aligned with it by points, on
    /// its page: the smallest about its stage and theirs, laid on it by how the two stand. A page that
    /// does not stand beside the one shown counts nothing; one that repeats leaves no region.
    fn beside(&self, window: WindowId) -> Option<Beside> {
        let Linked {
            links,
            points,
            left,
            ..
        } = &self.linked;
        let view = self.views.get(&window)?;
        let (own, size) = (view.spread()?, view.size?);
        let (mut of, mut alone) = (own.stage?, true);
        let tilt = |of| tilt_of(links, left, &self.views, of);
        for other in points.reached(window, links, tilt).into_iter().skip(1) {
            let was = left.iter().find(|(left, _)| *left == other);
            let shows = match links.alone(other) {
                true => was.map(|(_, was)| *was),
                false => self.views.get(&other).and_then(View::spread),
            };
            let Some((shows, stand)) = shows.zip(links.between(window, other)) else {
                continue;
            };
            if !stand.pairs(own.page, shows.page) {
                continue;
            }
            let [left, top, right, bottom] = stand.laid().over(shows.stage?);
            of = [
                of[0].min(left),
                of[1].min(top),
                of[2].max(right),
                of[3].max(bottom),
            ];
            alone = false;
        }
        let ([left, top], [right, bottom]) =
            (view.untold([of[0], of[1]]), view.untold([of[2], of[3]]));
        (!alone).then_some(Beside {
            page: own.page,
            size,
            of: [left, top, right, bottom],
        })
    }

    /// Gives each view the region it has in common with aligned files ([`Session::beside`]), the tab
    /// Differences that of its second file. One that moves alone keeps its own.
    fn write_beside(&mut self) -> Vec<WindowId> {
        let mut others = Vec::new();
        for window in self.windows.clone() {
            let file = self.compared_file(window);
            let Linked { links, points, .. } = &self.linked;
            let tilt = |of| self.tilt(of);
            if links.alone(file) && points.reached(file, links, tilt).len() > 1 {
                continue;
            }
            let beside = self.beside(file);
            let Some(view) = self.views.get_mut(&window) else {
                continue;
            };
            let same = match (&view.beside, &beside) {
                (Some(was), Some(now)) => was.is(now),
                (was, now) => was.is_none() && now.is_none(),
            };
            if !same {
                view.beside = beside;
                others.push(window);
            }
        }
        others
    }

    /// Gives each view its region in common with aligned files, then its bound ([`Session::bound`]),
    /// which goes by it. Whose is another one now: nothing is laid out by it yet, and no later call
    /// tells of it.
    fn write_bounds(&mut self) -> Others {
        let laid = self.write_beside();
        let bounds = self.windows.iter();
        let bounds: Vec<_> = bounds
            .map(|window| (*window, self.bound(*window)))
            .collect();
        let mut windows = laid.clone();
        for (window, bound) in bounds {
            if let Some(view) = self.views.get_mut(&window)
                && view.fit_most != bound
            {
                view.fit_most = bound;
                if !windows.contains(&window) {
                    windows.push(window);
                }
            }
        }
        Others { windows, laid }
    }

    /// Lays out each of `others` at Fit to which Fit gives another scale now, or that has another
    /// region in common with aligned files: of one scale too, for its middle is elsewhere.
    fn fit_again(&mut self, others: &Others) {
        for window in &others.windows {
            let laid = others.laid.contains(window);
            self.with_view(*window, |view| {
                if laid {
                    view.lay_by_bounds();
                } else if view.fits_anew() {
                    view.relayout(Keep::Place);
                }
            });
        }
    }

    /// The bounds; where one is another, the views at Fit are laid out by them, and `by` moves all
    /// that follow it once more, in no history: hidden tabs and other windows too, which would keep
    /// the former scale.
    pub(super) fn fit_panes(&mut self, by: Option<WindowId>) {
        let others = self.write_bounds();
        self.fit_again(&others);
        self.fit_moves(&others.windows, by);
    }

    /// Moves what is linked with `others`, whose bounds changed: by `by`, else by the one that leads
    /// there ([`Session::fit_leader`]).
    fn fit_moves(&mut self, others: &[WindowId], by: Option<WindowId>) {
        let mut moved = Vec::new();
        for window in others {
            if moved.contains(window) || !self.linked(*window) {
                continue;
            }
            let mut set = self.linked_with(*window);
            set.push(*window);
            let leader = by.filter(|by| set.contains(by));
            if let Some(leader) = leader.or_else(|| self.fit_leader(*window, &set)) {
                self.move_by(leader, false);
            }
            moved.extend(set);
        }
    }

    /// Who leads a change of the bounds no window asked for, among `set`, the windows linked with
    /// `window`: the last leader where it stands in a pane, else the active one of them, where that
    /// takes no window off its page.
    fn fit_leader(&self, window: WindowId, set: &[WindowId]) -> Option<WindowId> {
        let last = self.linked.links.leader(window);
        last.filter(|last| self.is_seen(*last)).or_else(|| {
            let panes = self.shown_tab(window).into_iter();
            let mut panes = panes.chain(self.panes(window).iter().copied());
            let first = panes.find(|pane| set.contains(pane) && !self.linked_alone(*pane))?;
            (!self.pulls_off(first)).then_some(first)
        })
    }

    /// The bounds where nothing is to move: a view at Fit to which Fit gives another scale
    /// now keeps its scale as a plain one. Only one whose region in common with aligned files is another
    /// one, or gone, is laid out by what it has now.
    fn hold_scales(&mut self) {
        let others = self.write_bounds();
        for window in others.windows {
            let laid = others.laid.contains(&window);
            self.with_view(window, |view| {
                if view.fits_anew() {
                    view.zoom = Zoom::Scale(view.scale);
                }
                if laid {
                    view.lay_by_bounds();
                }
            });
        }
    }

    /// Moves `window` to where `leader` asks it to be, by how it stands to it; each of its moves
    /// only where it changes something. With no page for the leader's it stays. One of no
    /// area waits: it takes the leader's place once it has one again ([`Session::sized_anew`]).
    /// `whole`: the leader leads also along an axis on which its own page fits.
    pub(super) fn move_follower(
        &mut self,
        window: WindowId,
        leader: WindowId,
        stand: &Stand,
        person: bool,
        whole: bool,
    ) {
        // A window that waits for its level refuses moves, with a message over it.
        if self.waiting(window) {
            return;
        }
        let views = (self.views.get(&window)).zip(self.views.get(&leader));
        let Some((own, lead)) = views.filter(|(own, _)| own.has_area()) else {
            return;
        };
        let Some((mut at, mut place)) = own.place().zip(lead.place()) else {
            return;
        };
        if whole {
            place.moves = [true, true];
        }
        if own.size.is_none() {
            at.center = place.center;
        }
        let (kind, pages) = (lead.zoom, own.pages);
        let (page, orientation, scale, center) = match follow(&place, stand, &at, pages) {
            Follow::NoPage(page) => {
                self.linked.links.set_missing(window, Some(page));
                return;
            }
            Follow::To {
                page,
                orientation,
                scale,
                center,
            } => (page, orientation, scale, center),
        };
        self.linked.links.set_missing(window, None);
        let from = self.spot(window);
        let begun = self.follow_begin(window);
        self.in_one_step(window, |session| {
            session.go_to_page(window, |_, _| page);
            // A page that cannot be read stays refused: a move would ask it again.
            let now = session.views.get(&window);
            let Some(now) = now.filter(|view| view.size.is_some()) else {
                return;
            };
            if now.orientation != orientation {
                session.orient(window, |_| orientation);
            }
            let zoom = (session.views.get(&window)).and_then(|view| {
                (view.zoom_led(kind, scale)).filter(|zoom| !view.stands_at(*zoom))
            });
            if let Some(zoom) = zoom {
                session.set_zoom(window, zoom, None);
            }
            // The last of all: the pan limits are those of the page, the turn and the scale.
            let off = (session.views.get(&window)).and_then(|view| {
                let ([x, y], [middle, level]) =
                    (view.area_point(view.untold(center))?, view.center());
                Some([middle - x, level - y])
            });
            if let Some([dx, dy]) = off.filter(|off| off.iter().any(|by| by.abs() > STILL)) {
                session.pan(window, dx, dy);
            }
        });
        let moved = from != self.spot(window);
        self.follow_ran(begun.filter(|_| moved), leader);
        if person && moved {
            self.note_move(window, from);
        }
    }

    /// `window` has another area, shows another stage, or its zoom landed, and had `scale` before.
    /// Another scale now is a zoom, and it leads; else it takes the place the last leader asks
    /// of it again, for it has other limits. A window other than the last leader does not lead where
    /// that would take another one off its page ([`Session::pulls_off`]). No step of any history.
    pub(crate) fn sized_anew(&mut self, window: WindowId, scale: f64) {
        if !self.may_lead(window) {
            return;
        }
        let others = self.write_bounds();
        self.sized_by(window, scale, &others);
    }

    /// [`Session::sized_anew`] with the bounds written, which are other ones for `others`: these are
    /// laid out first, for a bound can hold the scale or change it.
    fn sized_by(&mut self, window: WindowId, scale: f64, others: &Others) {
        self.fit_again(others);
        let zoomed = (self.views.get(&window)).is_some_and(|view| view.scale != scale);
        let led_last = self.linked.links.leader(window) == Some(window);
        if zoomed && (led_last || !self.pulls_off(window)) {
            self.lead(window, false);
        } else {
            self.fit_moves(&others.windows, None);
            self.follow_last(window);
        }
    }

    /// [`Session::sized_anew`] of a tab not drawn: another scale of its own takes the lead
    /// from nobody, so it leads only where it led last.
    pub(crate) fn sized_unseen(&mut self, window: WindowId, scale: f64) {
        if self.linked.links.leader(window) == Some(window) {
            self.sized_anew(window, scale);
        } else if self.may_lead(window) {
            self.follow_last(window);
        }
    }

    /// Whether `window`, leading, would take a window to another page: also one of no area, which
    /// would go there once it has one again.
    fn pulls_off(&self, window: WindowId) -> bool {
        let Some(place) = self.views.get(&window).and_then(View::place) else {
            return false;
        };
        let led = self.linked.links.led_by(window).into_iter();
        let mut led = led.filter_map(|(led, stand)| Some((self.views.get(&led)?, stand)));
        led.any(|(view, stand)| {
            view.place().is_some_and(|at| {
                let to = follow(&place, &stand, &at, view.pages);
                matches!(to, Follow::To { page, .. } if page != at.page)
            })
        })
    }

    /// `window` takes the place the last leader asks of it, where that is another window.
    fn follow_last(&mut self, window: WindowId) {
        let links = &self.linked.links;
        let leader = (links.leader(window)).filter(|leader| *leader != window);
        if let Some(leader) = leader
            && let Some(stand) = links.between(window, leader)
        {
            self.move_follower(window, leader, &stand, false, false);
            // It may have come to its page only now.
            if !self.linked.points.is_empty() {
                self.fit_panes(None);
            }
        }
    }

    /// [`Session::treat`] of a window that stands: a new frame of the repeat is another stage, and
    /// at Fit another scale. Another bound counts as another spot: while a bound holds the scale,
    /// a stage that gets smaller changes none.
    pub(crate) fn treat_and_lead(&mut self, window: WindowId) {
        let before = self.spot(window).filter(|_| self.may_lead(window));
        self.treat(window);
        if let Some(before) = before {
            let others = self.write_bounds();
            if !others.windows.is_empty() || self.spot(window).as_ref() != Some(&before) {
                self.sized_by(window, before.scale, &others);
            }
        }
    }

    /// Another version of its file, or the document made anew, stands in `window`: it takes
    /// the last leader's place again, or gives its own where it is the last leader itself. One that
    /// moves alone stays where it stands.
    pub(super) fn reloaded_linked(&mut self, window: WindowId) {
        if !self.may_lead(window) {
            return;
        }
        if self.linked.links.leader(window) == Some(window) {
            self.lead(window, false);
        } else {
            self.follow_last(window);
        }
        self.fit_panes(None);
    }

    /// Whether `window` shows a document and can be linked now: one that waits for its level
    /// refuses moves.
    pub fn can_link(&self, window: WindowId) -> bool {
        self.has_document(window) && !self.waiting(window)
    }

    /// Whether the two windows show one document: one file, or the same bytes.
    fn one_document(&self, a: WindowId, b: WindowId) -> bool {
        let of = |window| self.documents.get(&self.shown_document(window)?);
        of(a).zip(of(b)).is_some_and(|(a, b)| {
            (a.file.is_some() && a.file == b.file)
                || a.document.file_hash() == b.document.file_hash()
        })
    }

    /// Whether a place of the one is the same place of the other: two views of one document at one angle.
    fn one_place(&self, a: WindowId, b: WindowId) -> bool {
        self.one_document(a, b) && self.tilt(a) == self.tilt(b)
    }

    /// How `own` stands to `other` as the two are on the screen; where it stood by `was`, with
    /// the size it had. Two views of one document aligned by points, turned to each other by the points
    /// of either, or shown at two angles, are read as two documents.
    fn stand_read(&self, own: WindowId, other: WindowId, was: Option<&Stand>) -> Option<Stand> {
        let place = |window| self.views.get(&window)?.place();
        let points = &self.linked.points;
        let turned = was.is_some_and(|was| was.turn != Orientation::UPRIGHT)
            && (points.with_another(own, other) || points.with_another(other, own));
        let aligned = turned || points.between(own, other).is_some();
        let one = !aligned && self.one_place(own, other);
        let (own, other) = (place(own)?, place(other)?);
        Some(match was {
            Some(was) => Stand::read_sized(&own, &other, one, was.size),
            None => Stand::read(&own, &other, one),
        })
    }

    /// Whether a person has set `own` otherwise to `other` than it stood: in another turn, or by over
    /// a pixel of the comparison along the axes on which both pages move.
    fn moved_by_hand(&self, own: WindowId, other: WindowId, was: &Stand, now: &Stand) -> bool {
        let place = |window| self.views.get(&window)?.place();
        let Some((own, other)) = place(own).zip(place(other)) else {
            return false;
        };
        let [across, down] = Stand::moving(&own, &other, now.turn);
        let far = |moves: bool, now: f64, was: f64| if moves { now - was } else { 0.0 };
        let x = far(across, now.shift[0], was.shift[0]);
        let y = far(down, now.shift[1], was.shift[1]);
        now.turn != was.turn || x.hypot(y) > PIXEL
    }

    /// Links a window that moves alone again, as it stands now.
    fn link_again(&mut self, window: WindowId) {
        if self.linked.links.alone(window) {
            let mut links = std::mem::take(&mut self.linked.links);
            let stands = |links: &Links<WindowId>, near| Some((near, links.between(window, near)?));
            let others = links.others(window).into_iter();
            let before: Vec<_> = others.filter_map(|near| stands(&links, near)).collect();
            let mut near = None;
            links.again(window, |by| {
                near = Some(by);
                let was = before.iter().find(|(other, _)| *other == by);
                self.stand_read(window, by, was.map(|(_, was)| was))
            });
            let was = before.iter().find(|(other, _)| near == Some(*other));
            let set = was.is_some_and(|(near, was)| {
                let now = links.between(window, *near);
                now.is_some_and(|now| self.moved_by_hand(window, *near, was, &now))
            });
            if set {
                links.set_by_hand(window);
            }
            self.linked.links = links;
        }
    }

    /// Whether the command `id` of the link has anything to act on in `window`; none for a command
    /// not of the link.
    pub(super) fn link_available(&self, window: WindowId, id: &str) -> Option<bool> {
        if id == LINK.as_str() {
            return Some(!self.link_partners(window).is_empty());
        }
        let linked = || self.linked(window) && !self.is_differences(window);
        if id == LINK_POINTS_CLEAR.as_str() {
            let Linked { links, points, .. } = &self.linked;
            let some = points.shown(window).is_some() || points.half(window, links).is_some();
            return Some(linked() && some);
        }
        let of_link = [
            UNLINK,
            LINK_ALONE,
            LINK_POINTS,
            LINK_POINT,
            LINK_TURN,
            LINK_MIRROR,
        ];
        let of_link = of_link.iter().any(|of| of.as_str() == id);
        of_link.then(linked)
    }

    /// The windows `window` can be linked with, and those it is linked with, in the order they were
    /// opened; none where it cannot be linked itself. A tab Differences is no file: it has none and
    /// is none.
    pub fn link_partners(&self, window: WindowId) -> Vec<WindowId> {
        let file = |window| self.can_link(window) && !self.is_differences(window);
        if !file(window) {
            return Vec::new();
        }
        let others = self.windows.iter().copied();
        others
            .filter(|other| *other != window && file(*other))
            .collect()
    }

    /// What `view.link` does; whether both windows can be linked.
    pub(crate) fn link_by(&mut self, window: WindowId, settings: LinkSettings) -> bool {
        let other = WindowId(settings.window);
        if settings.on.unwrap_or(true) {
            let corners = (self.crop_corner(window), self.crop_corner(other));
            let pair = settings.pair.as_ref();
            let pair = pair.map(|pair| pair.stand(corners.0, corners.1));
            let by_hand = pair.is_some();
            let linked = self.link_windows(window, other, pair);
            if linked && by_hand {
                self.linked.links.set_by_hand(window);
            }
            return linked;
        }
        let both = self.linkable(window, other);
        if both && self.linked.links.between(window, other).is_some() {
            self.unlink(other);
        }
        both
    }

    /// The link in the status line, the first that holds: that the window
    /// moves alone, that it has no page for the leader's, how many are linked, the other one's name
    /// by `names`; none where it is not linked.
    pub fn linked_status(&self, window: WindowId, names: &[(WindowId, String)]) -> Option<Text> {
        let links = &self.linked.links;
        let others = links.others(window);
        let first = *others.first()?;
        let said = |id: &str, args: Vec<(&'static str, String)>| {
            Some(Text::Message {
                key: TextKey::message(id),
                args,
            })
        };
        if links.alone(window) {
            return said("status-linked-alone", Vec::new());
        }
        match links.missing(window) {
            Some(page) if page < 1 => return said("status-linked-before", Vec::new()),
            Some(page) => return said("status-linked-no-page", vec![("page", page.to_string())]),
            None => {}
        }
        if others.len() > 1 {
            let count = (others.len() + 1).to_string();
            return said("status-linked-many", vec![("count", count)]);
        }
        said("status-linked", vec![("name", name_of(names, first))])
    }

    /// Links `window` with `other`: as they stand, and nothing moves; or by `pair`, how this
    /// window is to stand to the other, and it takes its place at once. Whether both can be linked.
    pub(crate) fn link_windows(
        &mut self,
        window: WindowId,
        other: WindowId,
        pair: Option<Stand>,
    ) -> bool {
        self.link_led(window, other, pair, Led::Other)
    }

    /// Links `window` with `other` as `stand` says and takes it to that one's whole place, also along
    /// an axis on which the page of `other` fits: else a tab left zoomed in at a corner
    /// would stay there. From then on such an axis leads nothing, as in every link. No other window
    /// linked with `other` moves.
    pub(super) fn link_whole(&mut self, window: WindowId, other: WindowId, stand: Stand) -> bool {
        self.link_led(window, other, Some(stand), Led::Whole)
    }

    /// Whether the two windows can be linked with each other.
    fn linkable(&self, window: WindowId, other: WindowId) -> bool {
        let differences = self.is_differences(window) || self.is_differences(other);
        window != other && !differences && self.can_link(window) && self.can_link(other)
    }

    fn link_led(
        &mut self,
        window: WindowId,
        other: WindowId,
        pair: Option<Stand>,
        led: Led,
    ) -> bool {
        if !self.linkable(window, other) {
            return false;
        }
        self.telling_links(|session| {
            session.link_again(window);
            session.link_again(other);
            let together = session.linked.links.between(window, other).is_some();
            // `window` leaves those it was linked with.
            if !together {
                session.stop_blinking_of(window);
            }
            let stand = pair.or_else(|| {
                let read = || session.stand_read(window, other, None);
                (!together).then(read).flatten()
            });
            if let Some(stand) = stand {
                session.linked.links.link(window, other, stand);
            }
            match (pair, led) {
                (Some(stand), Led::Whole) => {
                    session.move_follower(window, other, &stand, true, true);
                }
                (Some(_), Led::Other) => session.move_by(other, true),
                (Some(_), Led::By(lead)) => session.lead(lead, true),
                (None, _) => {
                    session.note_missing(window);
                    session.note_missing(other);
                }
            }
        });
        self.end_differences_unlinked();
        if pair.is_some() {
            self.fit_panes(Some(match led {
                Led::By(lead) => lead,
                Led::Other | Led::Whole => other,
            }));
        } else {
            self.hold_scales();
        }
        true
    }

    /// Notes whether `window` has the page the last leader stands at, and moves nothing: a window
    /// linked with a follower off that page follows the leader all the same.
    fn note_missing(&mut self, window: WindowId) {
        let links = &self.linked.links;
        let leader = (links.leader(window)).filter(|leader| *leader != window);
        let missing = leader.and_then(|leader| {
            let stand = links.between(window, leader)?;
            let (own, lead) = (self.views.get(&window)?, self.views.get(&leader)?);
            match follow(&lead.place()?, &stand, &own.place()?, own.pages) {
                Follow::NoPage(page) => Some(page),
                Follow::To { .. } => None,
            }
        });
        self.linked.links.set_missing(window, missing);
    }

    /// Takes `window` out of the linked ones; nothing where it is not linked.
    pub(crate) fn unlink(&mut self, window: WindowId) {
        if self.is_differences(window) {
            return;
        }
        self.end_differences_of(window);
        self.stop_blinking_of(window);
        // The person's word holds: a tab that waits to join is not linked in the next round.
        self.linked.joins.retain(|joins| *joins != window);
        self.linked.owed.retain(|owed| *owed != window);
        self.telling_links(|session| session.linked.links.leave(window));
        self.fit_panes(None);
    }

    /// Links `comer`, a tab that came into a pane, with `partner`, which stands in another one (P.4):
    /// it takes the same place of the finished sheet and shows the same inks, while the partner and
    /// all others stay. It leaves a link of its own first, for linking it would else take the partner
    /// out of its own. Two linked already stay so, unless one of them moves alone: coming into a pane
    /// ends that.
    pub(super) fn pair(&mut self, comer: WindowId, partner: WindowId) {
        let links = &self.linked.links;
        let alone = links.alone(comer) || links.alone(partner);
        if !alone && links.between(comer, partner).is_some() {
            self.fit_panes(Some(partner));
            return;
        }
        let stand = self.pair_at(comer, partner);
        self.stop_blinking_of(comer);
        self.telling_links(|session| {
            session.linked.links.leave(comer);
            session.link_whole(comer, partner, stand);
        });
        self.lead_inks(partner, |_| {});
    }

    /// How `comer` is to stand to `partner`: turned and mirrored as that one on the same page at the same
    /// scale, each at its own angle, the corners of their trim boxes on each other on the two pages
    /// shown, each counted from its own crop box's corner, as [`View::told`] counts. With no such page or
    /// no boxes, corner on corner.
    fn pair_at(&self, comer: WindowId, partner: WindowId) -> Stand {
        let trim = |window: WindowId, page: usize| {
            let open = self.documents.get(&self.shown_document(window)?)?;
            let boxes = guarded(|| self.render.boxes(&open.document, page)).ok()?;
            let ([x, y], trim) = (boxes.corner(), boxes.trim.rect);
            Some(self.tilt_now(window).turn([trim.left - x, trim.top - y]))
        };
        let page = self.views.get(&partner).map(|view| view.page);
        let corners = page.and_then(|page| trim(comer, page).zip(trim(partner, page)));
        let shift = corners.map_or([0.0, 0.0], |([x, y], [to_x, to_y])| [x - to_x, y - to_y]);
        Stand {
            shift,
            ..Stand::SAME
        }
    }

    /// `window` moves alone from now on, or with the others again; the other of the two where
    /// `on` is not given.
    pub(crate) fn link_alone(&mut self, window: WindowId, on: Option<bool>) {
        if self.is_differences(window) {
            return;
        }
        let alone = self.linked.links.alone(window);
        let on = on.unwrap_or(!alone);
        self.telling_links(|session| match (alone, on) {
            (false, true) => {
                let Linked { links, left, .. } = &mut session.linked;
                left.retain(|(of, _)| *of != window && links.alone(*of));
                let shows = session.views.get(&window).and_then(View::spread);
                left.extend(shows.map(|shows| (window, shows)));
                links.set_alone(window);
            }
            (true, false) => session.link_again(window),
            _ => {}
        });
        self.hold_scales();
    }

    /// What `view.link.points` does: the tool comes into the hand of every row that holds a
    /// file linked with `window`, or gives way to the Hand there; the other way with no `on`.
    fn take_points(&mut self, window: WindowId, on: Option<bool>) -> Result<(), Error> {
        let tool = LINK_POINTS.as_str();
        if on.unwrap_or(self.tool(window) != Some(tool)) {
            self.pick_tool(window, tool)?;
            for other in self.linked_with(window) {
                if self.tool(other) != Some(tool) && self.tool_available(other, tool) {
                    self.pick_tool(other, tool)?;
                }
            }
            return Ok(());
        }
        self.leave_points(window);
        Ok(())
    }

    /// The tool of the points gives way to the Hand in every row of the files linked with `window`.
    pub(super) fn leave_points(&mut self, window: WindowId) {
        let others = self.linked_with(window);
        for of in [window].into_iter().chain(others) {
            if self.tool(of) == Some(LINK_POINTS.as_str()) {
                _ = self.pick_tool(of, crate::viewing::HAND);
            }
        }
    }

    /// Whether a point of the tool snaps to what is near it: one switch for every window.
    pub fn points_snap(&self) -> bool {
        self.start.points_snap
    }

    /// The whole points the page shown in `window` has (2, 14).
    fn points_here(&self, window: WindowId) -> Option<Points<WindowId>> {
        let page = self.views.get(&window)?.page;
        (self.linked.points.shown(window)).filter(|points| points.pages[0] == page)
    }

    /// The half point of the files linked with `window`, and the letter it shows: B where the file it is
    /// in shows an A alone on that page.
    fn half_shown(&self, window: WindowId) -> Option<(Half<WindowId>, Letter)> {
        let Linked { links, points, .. } = &self.linked;
        let half = points.half(window, links)?;
        let shown = points.shown(half.file);
        let second = shown.is_some_and(|of| of.pages[0] == half.page && of.b.is_none());
        Some((half, if second { Letter::B } else { Letter::A }))
    }

    /// Whether the files linked with `window` have a half point.
    pub(crate) fn half_point(&self, window: WindowId) -> bool {
        (self.linked.points.half(window, &self.linked.links)).is_some()
    }

    /// The points on the page shown in `window`: the whole ones of the pair it shows, then its half one.
    pub(crate) fn points_shown(&self, window: WindowId) -> Vec<Shown> {
        let point = |letter, at: Point, whole| Shown {
            letter,
            at: self.tilt_now(window).turn(at.at),
            whole,
        };
        let here = self.points_here(window);
        let a = here.map(|points| point(Letter::A, points.a[0], true));
        let b = here.and_then(|points| Some(point(Letter::B, points.b?[0], true)));
        let page = self.views.get(&window).map(|view| view.page);
        let half = (self.half_shown(window))
            .filter(|(half, _)| half.file == window && Some(half.page) == page)
            .map(|(half, letter)| point(letter, half.at, false));
        a.into_iter().chain(b).chain(half).collect()
    }

    /// What the strip of the tool tells of `window` (9): of the two files the one earlier in the row
    /// first.
    pub(crate) fn points_told(&self, window: WindowId) -> Told {
        let half = self.half_shown(window);
        let here = self.points_here(window);
        // A click here would give these two a third point: they are told as they stand.
        let full = |half: &Half<WindowId>| {
            let between = self.linked.points.between(window, half.file);
            here.is_some()
                && half.file != window
                && between.is_some_and(|of| of.b.is_some() && of.pages[1] == half.page)
        };
        let points = here.map(
            |points| match self.later(points.files[0], points.files[1]) {
                later if later == points.files[0] => points.turned_about(),
                _ => points,
            },
        );
        Told {
            half: half.filter(|(half, _)| !full(half)).map(|(half, letter)| {
                let here = half.file == window;
                (HalfTold { letter, here }, half.near)
            }),
            points,
        }
    }

    /// Whether `other` stands in the row of `window` and no pane shows it: X brings it there.
    pub(crate) fn hidden_behind(&self, window: WindowId, other: WindowId) -> bool {
        self.tabs(window).contains(&other)
            && !self.panes(window).contains(&other)
            && self.shown_tab(window) != Some(other)
    }

    /// What `view.link.point` does: with no `letter` a click of `window` on its page
    /// shown, half a point or the half that makes one whole; with one, the move of a whole point the
    /// file shows.
    fn set_point(&mut self, window: WindowId, letter: Option<Letter>, page: usize, at: Point) {
        let shown = self.views.get(&window).map(|view| view.page);
        if self.link_available(window, LINK_POINT.as_str()) != Some(true)
            || !self.can_link(window)
            || shown != Some(page)
        {
            return;
        }
        // Told of the page as it is shown; kept of the upright one.
        let at = Point {
            at: self.tilt_now(window).back().turn(at.at),
            ..at
        };
        self.telling_links(|session| {
            let Linked { links, points, .. } = &mut session.linked;
            if let Some(letter) = letter {
                session.move_point(window, letter, page, at);
            } else if let Some(half) =
                (points.half(window, links)).filter(|half| half.file != window)
            {
                session.make_whole(window, page, at, half);
            } else {
                // No third point of two files: none is begun where every other one has both.
                let mut others = links.others(window).into_iter();
                let room = others.any(|other| {
                    let both = points.between(window, other);
                    both.is_none_or(|both| both.b.is_none() || both.pages[0] != page)
                });
                if room {
                    let file = window;
                    points.put_half(
                        Half {
                            file,
                            page,
                            at,
                            near: false,
                        },
                        links,
                    );
                }
            }
        });
    }

    /// The click at `at` in `window` makes `half`, of another file, a point of the two: their A where
    /// they have none on these pages, else their B.
    fn make_whole(&mut self, window: WindowId, page: usize, at: Point, half: Half<WindowId>) {
        let (other, pages) = (half.file, [page, half.page]);
        let had = self.linked.points.between(window, other);
        let third = had.is_some_and(|had| had.pages == pages && had.b.is_some());
        if third || !self.can_link(other) {
            return;
        }
        self.join_again(&[window, other]);
        let now = self.now(window, other);
        let Linked { links, points, .. } = &mut self.linked;
        let Some(link) = links.between(window, other) else {
            return;
        };
        let (files, both) = ([window, other], [at, half.at]);
        let had = points.between(window, other);
        let mut points = if let Some(mut had) = had.filter(|had| had.pages == pages) {
            had.b = Some(both);
            had
        } else {
            let mut first = Points::first(files, pages, both, &link, now.tilts);
            first.hands = files.map(|file| links.hand(file));
            // Those of other pages go with this one, and what was before them is kept.
            if let Some(had) = had {
                (first.before, first.hands) = (had.before, had.hands);
                first.tilts_before = had.tilts_before;
            }
            first
        };
        if points.reckon(&link, now) {
            self.linked.points.take_half(window, &self.linked.links);
            self.align(points, at.at);
        } else {
            (self.linked.points).refuse_half(window, &self.linked.links);
        }
    }

    /// The whole point `letter` that `window` shows goes to `at`; it stays where the two could not
    /// stand by it.
    fn move_point(&mut self, window: WindowId, letter: Letter, page: usize, at: Point) {
        let shown = self.linked.points.shown(window);
        let Some(shown) = shown.filter(|shown| shown.pages[0] == page) else {
            return;
        };
        let other = shown.files[1];
        if !self.can_link(other) {
            return;
        }
        self.join_again(&[window, other]);
        let Linked { links, points, .. } = &self.linked;
        let both = (points.between(window, other)).zip(links.between(window, other));
        let Some((mut points, link)) = both else {
            return;
        };
        match (letter, &mut points.b) {
            (Letter::A, _) => points.a[0] = at,
            (Letter::B, Some(b)) => b[0] = at,
            (Letter::B, None) => return,
        }
        if points.reckon(&link, self.now(window, other)) {
            self.align(points, at.at);
        }
    }

    /// The angle `of` counts as shown at in its link ([`tilt_of`]).
    fn tilt(&self, of: WindowId) -> Tilt {
        tilt_of(&self.linked.links, &self.linked.left, &self.views, of)
    }

    /// The angle `window` shows its page at, also where it moves alone and was turned since it was left.
    fn tilt_now(&self, window: WindowId) -> Tilt {
        self.views.get(&window).map_or(Tilt::NONE, View::tilt)
    }

    /// The two files as points are reckoned by them.
    fn now(&self, window: WindowId, other: WindowId) -> Now {
        Now {
            tilts: [self.tilt(window), self.tilt(other)],
            turns: [self.can_turn(window), self.can_turn(other)],
            second: self.second(window, other),
        }
    }

    /// Whether the linked file `of` can be turned with another one: it is led, and its reader draws its
    /// page at any angle.
    fn turns_along(&self, of: WindowId) -> bool {
        self.can_turn(of) && self.can_link(of) && !self.linked.links.alone(of)
    }

    /// `points`, of the file under the hand and another one, come into force; `at` of the first lies
    /// under the hand.
    fn align(&mut self, points: Points<WindowId>, at: [f64; 2]) {
        let [window, other] = points.files;
        self.linked.points.put(points);
        let set = self.stand_by(window, other, points.stand, points.tilts, at);
        self.linked.links.set_by_hand(set);
    }

    /// Each of `windows` that moves alone is linked again, as it stands now.
    fn join_again(&mut self, windows: &[WindowId]) {
        for window in windows {
            if self.linked.links.alone(*window) {
                self.link_alone(*window, Some(false));
            }
        }
    }

    /// `window`, the file under the hand, stands to `other` by `stand` from now on, the two shown at
    /// `tilts`, and stays, and the other comes (4); which of the two stands anew in the link. A turn, a
    /// mirror and an angle the second file takes, whichever was clicked: where that is `window`, about its
    /// point `at`.
    fn stand_by(
        &mut self,
        window: WindowId,
        other: WindowId,
        stand: Stand,
        tilts: [Tilt; 2],
        at: [f64; 2],
    ) -> WindowId {
        let second = self.later(window, other);
        let keeps = match second == window {
            true => other,
            false => window,
        };
        let were = self.looks(keeps);
        let to = self.second(window, other).of(tilts);
        if to != self.tilt(second) {
            let beside = match second == window {
                true => stand,
                false => stand.inverse(),
            };
            let turned = self.turn_second(second, keeps, beside, to, (window, at));
            self.lead(window, true);
            self.fit_panes(Some(window));
            self.turn_places(keeps, &were, &turned);
            return second;
        }
        let Linked { links, points, .. } = &self.linked;
        let turns = (links.between(window, other)).is_some_and(|now| now.look != stand.look);
        // A third file aligned with one of the two stays so, and one without points never turns.
        let [tied, other_tied] =
            [[window, other], [other, window]].map(|[of, but]| points.with_another(of, but));
        let own = !tied && (other_tied || turns && keeps == other);
        if turns
            && keeps == other
            && let Some(led) = self.views.get(&other).map(|view| view.orientation)
        {
            self.turn_about(window, (led.after(stand.look), to), at);
        }
        let set = if own {
            self.link_led(window, other, Some(stand), Led::By(window));
            window
        } else {
            self.link_led(other, window, Some(stand.inverse()), Led::By(window));
            other
        };
        self.turn_places(keeps, &were, &[window]);
        set
    }

    /// The file `second` is shown at the tilt `to` from now on and stands to `keeps` by `stand`, and with
    /// it turn the files aligned with it by points in force; every other one keeps how it stands to
    /// `keeps`. Of the files aligned with it one that cannot be turned
    /// comes to it by their points as the two angles are. `hand`: the file under the hand, and its point
    /// that stays. Nothing but the turned ones moves, and only as far as it turns; these files.
    fn turn_second(
        &mut self,
        second: WindowId,
        keeps: WindowId,
        stand: Stand,
        to: Tilt,
        hand: (WindowId, [f64; 2]),
    ) -> Vec<WindowId> {
        let Linked { links, points, .. } = &self.linked;
        let but_keeps = |points: &Points<WindowId>| !points.files.contains(&keeps);
        let aligned = points.reached_by(second, links, |of| self.tilt(of), but_keeps);
        let (turn, stay): (Vec<_>, Vec<_>) =
            (aligned.into_iter()).partition(|of| *of == second || self.turns_along(*of));
        let swing = to.thousandths() - self.tilt(second).thousandths();
        let files: Vec<_> = turn.iter().map(|of| (*of, self.tilt(*of))).collect();
        let turned = links.turning(second, swing, &files);
        (self.linked.links).turn_together(&turned, Some((keeps, stand)));
        self.show_turned(&turned, hand, Some(keeps));
        for of in stay {
            let now = Now {
                turns: [false; 2],
                ..self.now(of, second)
            };
            let Linked { links, points, .. } = &mut self.linked;
            let link = links.between(of, second);
            if let Some((link, mut points)) = link.zip(points.between(of, second))
                && points.reckon(&link, now)
            {
                self.linked.points.renew(points);
                self.restand(of, second, points.stand);
            }
        }
        turn
    }

    /// The member `of` stands to `other` by `stand`, its mark of a hand and its moving alone as they are.
    fn restand(&mut self, of: WindowId, other: WindowId, stand: Stand) {
        let tilt = self.tilt(of);
        let stays = Turned {
            key: of,
            quarter: Orientation::UPRIGHT,
            from: tilt,
            to: tilt,
        };
        (self.linked.links).turn_together(&[stays], Some((other, stand)));
    }

    /// The views of `turned`, whose stands are made for it already, turn, each with the places of its
    /// history, and the points between them hold on. `hand`: the file under the hand turns about its point
    /// by a step of its own. `by`: the looks are those the link has beside this one, else each turns from
    /// its own.
    fn show_turned(
        &mut self,
        turned: &[Turned<WindowId>],
        (hand, at): (WindowId, [f64; 2]),
        by: Option<WindowId>,
    ) {
        for of in turned {
            let links = &self.linked.links;
            let led = by.and_then(|by| Some((self.views.get(&by)?, links.between(of.key, by)?)));
            let Some(view) = self.views.get(&of.key) else {
                continue;
            };
            let orientation = match led {
                Some((led, stand)) => led.orientation.after(stand.look),
                None => view.orientation.after(of.quarter),
            };
            if of.key == hand {
                self.turn_about(hand, (orientation, of.to), at);
            } else {
                self.turn_view(of.key, (orientation, of.to), |_| ());
            }
        }
        let keys: Vec<_> = turned.iter().map(|of| of.key).collect();
        let Linked {
            links,
            points,
            left,
            ..
        } = &mut self.linked;
        points.turned_together(&keys, links, |of| tilt_of(links, left, &self.views, of));
    }

    /// Which of the two files is the later one.
    fn second(&self, window: WindowId, other: WindowId) -> Which {
        match self.later(window, other) == window {
            true => Which::Own,
            false => Which::Other,
        }
    }

    /// The later one of two files: in their row, of two windows the one opened later.
    fn later(&self, one: WindowId, two: WindowId) -> WindowId {
        let row = self.tabs(one);
        let order = match row.contains(&two) {
            true => row,
            false => &self.windows,
        };
        let first = order.iter().find(|window| [one, two].contains(window));
        if first == Some(&two) { one } else { two }
    }

    /// How each view that `window` would lead looks beside it.
    fn looks(&self, window: WindowId) -> Vec<(WindowId, Orientation)> {
        let led = self.linked.links.led_by(window).into_iter();
        led.map(|(led, stand)| (led, stand.look)).collect()
    }

    /// The places kept in the history of each view that looks otherwise beside `keeps` than it did by
    /// `were` are turned with it, for going back undoes no turn of one file against the others (4). Not
    /// those of `done`, which have turned already.
    fn turn_places(
        &mut self,
        keeps: WindowId,
        were: &[(WindowId, Orientation)],
        done: &[WindowId],
    ) {
        for (window, now) in self.looks(keeps) {
            let was = were.iter().find(|(of, was)| *of == window && *was != now);
            if let Some((_, was)) = was.filter(|_| !done.contains(&window))
                && let Some(view) = self.views.get_mut(&window)
            {
                view.history.turn(was.undone().after(now), 0);
            }
        }
    }

    /// `window` alone is shown in the orientation and at the tilt `to`, then moved by `f`: no step of its
    /// history, whose places turn with it.
    fn turn_view(
        &mut self,
        window: WindowId,
        to: (Orientation, Tilt),
        f: impl FnOnce(&mut Session),
    ) {
        let look = |session: &Session| {
            let view = session.views.get(&window)?;
            Some((view.orientation, view.tilt()))
        };
        let was = look(self);
        self.in_one_step(window, |session| {
            session.turn_linked(window, None, |_, _| to);
            f(session);
        });
        if let Some(((was, from), (now, to))) = was.zip(look(self))
            && let Some(view) = self.views.get_mut(&window)
        {
            let swing = to.thousandths() - from.thousandths();
            view.history.turn(was.undone().after(now), swing);
        }
    }

    /// `window` alone is shown in the orientation and at the tilt `to`, its point `at` of the upright page
    /// where it was as near as the pan limits let it: a step of its own.
    fn turn_about(&mut self, window: WindowId, to: (Orientation, Tilt), at: [f64; 2]) {
        let stands = |session: &Session| {
            let view = session.views.get(&window)?;
            view.area_point(view.untold(view.tilt().turn(at)))
        };
        let (from, was) = (self.spot(window), stands(self));
        self.turn_view(window, to, |session| {
            if let Some(([x, y], [to_x, to_y])) = stands(session).zip(was) {
                session.pan(window, to_x - x, to_y - y);
            }
        });
        // The place left, turned as those before it are.
        let from = from.zip(self.spot(window)).map(|(from, here)| {
            let swing = here.tilt.thousandths() - from.tilt.thousandths();
            from.turned(from.orientation.undone().after(here.orientation), swing)
        });
        self.note_move(window, from);
    }

    /// What `view.link.points.clear` does (10): the half point of the files linked with `window` goes,
    /// and, where not `half` alone, the points the file shows: the two stand as before the first one, the
    /// angle between them that of then, at the angle the first file has now.
    fn clear_points(&mut self, window: WindowId, half: bool) {
        if self.is_differences(window) || !self.can_link(window) {
            return;
        }
        self.telling_links(|session| {
            let Linked { links, points, .. } = &mut session.linked;
            points.take_half(window, links);
            let other = points.shown(window).map(|shown| shown.files[1]);
            let Some(other) = other.filter(|other| !half && session.can_link(*other)) else {
                return;
            };
            session.join_again(&[window, other]);
            if let Some(shown) = session.linked.points.between(window, other) {
                session.linked.points.take(shown.files);
                let first = session.second(other, window);
                let (stand, tilts) = shown.before_at(first, session.tilt(first.of(shown.files)));
                session.stand_by(window, other, stand, tilts, shown.a[0].at);
                (session.linked.links).set_hands(shown.files, shown.hands);
            }
        });
    }

    /// What `view.turn.to` does in a linked file: it alone is turned, to so
    /// many quarter turns and this tilt under them, as by the buttons beside the field. One that moves
    /// alone and has no points stays alone.
    pub(crate) fn turn_to(&mut self, window: WindowId, turns: u8, tilt: Tilt) {
        let Linked { links, points, .. } = &self.linked;
        if links.alone(window) && points.shown(window).is_none() {
            let to = |orientation: Orientation, _| (orientation.at(turns), tilt);
            self.turn_linked(window, None, to);
            return;
        }
        self.step_alone(window, Step::Angle(turns, tilt));
    }

    /// `window` alone is turned or mirrored, as the picture stands on the screen, about point A of the
    /// points it shows, else about the middle of its window; the others stay (18, 19).
    fn step_alone(&mut self, window: WindowId, step: Step) {
        if self.link_available(window, LINK_TURN.as_str()) != Some(true) || !self.can_link(window) {
            return;
        }
        self.telling_links(|session| {
            session.join_again(&[window]);
            let other = (session.beside_which(window)).filter(|other| session.can_link(*other));
            if let Some(other) = other {
                session.join_again(&[other]);
                session.step_beside(window, other, step);
            }
        });
    }

    /// The file `window` is turned beside: the other one of the points it shows, else the one it would be
    /// linked again by, else any.
    fn beside_which(&self, window: WindowId) -> Option<WindowId> {
        let Linked { links, points, .. } = &self.linked;
        (points.shown(window).map(|shown| shown.files[1]))
            .or_else(|| links.near(window))
            .or_else(|| links.others(window).first().copied())
    }

    /// How `window` stands to `other` after `step`, its own point of the upright page that stays, and its
    /// tilt then; the points of the two are written for it.
    fn step_to(
        &mut self,
        window: WindowId,
        other: WindowId,
        step: Step,
    ) -> Option<(Stand, [f64; 2], Tilt)> {
        let Linked { links, points, .. } = &self.linked;
        let (points, link) = (points.between(window, other), links.between(window, other)?);
        let place = |window| self.views.get(&window).and_then(View::place);
        let (own, led) = (place(window)?, place(other)?);
        let now = self.now(window, other);
        let (tilt, to) = (now.tilts[0], step.tilt(now.tilts[0]));
        let at = points.map_or(tilt.back().turn(own.center), |points| points.a[0].at);
        let one = points.is_none() && tilt == to && self.one_place(window, other);
        let looks = [own.orientation, led.orientation];
        let stand = stepped(&link, looks, tilt, step, at, one);
        let Some(mut points) = points else {
            return Some((stand, at, to));
        };
        let tilts = [to, now.tilts[1]];
        points.step(&stand, step, Now { tilts, ..now });
        self.linked.points.renew(points);
        Some((points.stand, at, points.tilts[0]))
    }

    /// `step` of `window` alone beside `other`, which leads from then on.
    fn step_beside(&mut self, window: WindowId, other: WindowId, step: Step) {
        let aligned = self.linked.points.between(window, other).is_some();
        let hand = self.linked.links.hand(window);
        let were = self.looks(other);
        let Some((stand, at, to)) = self.step_to(window, other, step) else {
            return;
        };
        let Some(led) = self.views.get(&other).map(|view| view.orientation) else {
            return;
        };
        self.turn_about(window, (led.after(stand.look), to), at);
        // One that waits for its level is led by nobody, and stands by the link all the same.
        if !self.link_led(window, other, Some(stand), Led::By(other)) {
            self.restand(window, other, stand);
            self.fit_panes(None);
        }
        self.turn_places(other, &were, &[window]);
        // The place stays whose it was; by points it is the person's.
        if hand || aligned {
            self.linked.links.set_by_hand(window);
        }
    }

    /// What `view.orientation.reset` does: the page upright, and of linked
    /// files the quarter turns, the side and the mirror with it, as by every command of viewing. Its angle
    /// goes to 0, and the files tied to it by two points that both hold turn with it; no other one does.
    /// One that moves alone resets itself. The tab Differences does it for its second file.
    pub(crate) fn reset_orientation(&mut self, window: WindowId) {
        let window = self.compared_file(window);
        if self.linked(window) && !self.linked_alone(window) {
            if self.refused_waiting(window) {
                return;
            }
            if self.tilt(window) != Tilt::NONE {
                self.telling_links(|session| session.level(window));
            }
            self.orient(window, |_| Orientation::UPRIGHT);
        } else {
            self.turn_linked(window, None, |_, _| (Orientation::UPRIGHT, Tilt::NONE));
        }
    }

    /// The angle of the linked `window` goes to 0, and the files tied to it turn with it; where one of
    /// these cannot, its angle alone, as by the field.
    fn level(&mut self, window: WindowId) {
        let Some(turns) = self.views.get(&window).map(|view| view.orientation.turns()) else {
            return;
        };
        let step = Step::Angle(turns, Tilt::NONE);
        let Linked { links, points, .. } = &self.linked;
        let both = |points: &Points<WindowId>| points.count() == 2;
        let tied = points.reached_by(window, links, |of| self.tilt(of), both);
        if tied.len() < 2 || !tied.iter().all(|of| self.turns_along(*of)) {
            if let Some(other) = self.beside_which(window) {
                self.join_again(&[other]);
                self.step_beside(window, other, step);
            }
            return;
        }
        let files: Vec<_> = tied.iter().map(|of| (*of, self.tilt(*of))).collect();
        let turned = links.turning(window, -self.tilt(window).thousandths(), &files);
        // Who does not turn stands to these as to a file turned alone.
        let others = links.others(window).into_iter();
        let mut others = others.filter(|other| !tied.contains(other));
        let shown = self.beside_which(window);
        let rest = match shown.filter(|shown| !tied.contains(shown)) {
            Some(shown) => Some(shown),
            None => others.next(),
        };
        let stand = rest.and_then(|rest| Some((rest, self.step_to(window, rest, step)?)));
        let at = match stand {
            Some((_, (_, at, _))) => Some(at),
            None => (self.linked.points.shown(window)).map(|points| points.a[0].at),
        };
        let rest = stand.map(|(rest, (stand, ..))| (rest, stand));
        self.linked.links.turn_together(&turned, rest);
        self.show_turned(&turned, (window, at.unwrap_or_default()), None);
        let leads = rest.map(|(rest, _)| rest);
        let leads = leads.filter(|rest| !self.linked.links.alone(*rest));
        self.lead(leads.unwrap_or(window), true);
        self.fit_panes(Some(leads.unwrap_or(window)));
    }

    /// Whether `window` is linked with another.
    pub fn linked(&self, window: WindowId) -> bool {
        self.linked.links.linked(window)
    }

    /// Whether `window` is linked and moves alone for now.
    pub fn linked_alone(&self, window: WindowId) -> bool {
        self.linked.links.alone(window)
    }

    /// The page the last leader asks of `window` and it has not.
    pub(super) fn linked_missing(&self, window: WindowId) -> Option<i64> {
        self.linked.links.missing(window)
    }

    /// The windows linked with `window`, in the order they were linked in.
    pub fn linked_with(&self, window: WindowId) -> Vec<WindowId> {
        self.linked.links.others(window)
    }

    /// Where the crop box's corner lies on the page `window` shows ([`View::corner`]).
    pub(super) fn crop_corner(&self, window: WindowId) -> [f64; 2] {
        (self.views.get(&window)).map_or([0.0, 0.0], View::corner)
    }

    /// `window`'s link as an extension reads it, and as far as it is told of a change; none where it
    /// is not linked.
    pub(crate) fn wire_link(&self, window: WindowId) -> Option<wire::Linked> {
        if self.is_differences(window) {
            return None;
        }
        let Linked { links, points, .. } = &self.linked;
        let others = links.others(window).into_iter();
        let own = self.crop_corner(window);
        let windows: Vec<wire::LinkedWindow> = others
            .filter_map(|other| {
                let count = points.between(window, other).map_or(0, |of| of.count());
                let stand = links.between(window, other)?;
                Some(wire::LinkedWindow {
                    window: other.0,
                    alone: links.alone(other),
                    pair: wire_pair(&stand, own, self.crop_corner(other), count),
                })
            })
            .collect();
        (links.linked(window)).then(|| wire::Linked {
            alone: links.alone(window),
            windows,
        })
    }

    /// Runs `f`, which may change the links or the corner of a crop box a pair is told by, lets the
    /// points go that no longer hold, then tells the guests of each open window whose link
    /// is another now, those that left included. Within another such run the outer one tells.
    pub(super) fn telling_links<T>(&mut self, f: impl FnOnce(&mut Session) -> T) -> T {
        let f = |session: &mut Session| {
            let done = f(session);
            let Linked {
                links,
                points,
                left,
                ..
            } = &mut session.linked;
            points.keep_true(links, |of| tilt_of(links, left, &session.views, of));
            done
        };
        if self.linked.telling {
            return f(self);
        }
        let windows = self.windows.iter();
        let before: Vec<(WindowId, Option<wire::Linked>)> = windows
            .map(|window| (*window, self.wire_link(*window)))
            .collect();
        self.linked.telling = true;
        let done = f(self);
        self.linked.telling = false;
        for (window, before) in before {
            if before != self.wire_link(window) {
                self.tell_guests(window, |window| wire::Request::Linked { window });
            }
        }
        done
    }
}
