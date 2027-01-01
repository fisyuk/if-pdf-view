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
//! Linked windows show the same inks too: a command that changes which inks a window shows
//! changes them in the others ([`Session::lead_inks`]). It moves nothing and makes no leader. What an
//! ink is in its file, its color, kind and place, stays each window's own, as layers do.

use ifpdf_view_extension as wire;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{RunContext, Session, WindowId, guarded};
use crate::Error;
use crate::extension::{Registrar, Text};
use crate::history::Spot;
use crate::inks::Inks;
use crate::link::{Follow, Links, Place, Stand, follow};
use crate::registry::{Command, CommandId, NoOutput, NoSettings, Spec};
use crate::texts::TextKey;
use crate::view::{Keep, Orientation, View, Zoom};
use crate::viewing::{LINK, LINK_ALONE, UNLINK};

/// The largest difference of two scales that are one kind of zoom's, a part of the scale: beside
/// it a ratio read off the two windows is off by its rounding alone.
const ONE_SCALE: f64 = 1e-6;
/// The least way of a follower, logical pixels: under it only rounding moves.
const STILL: f64 = 1e-9;

/// The largest shift of a [`LinkPair`] either way, points.
const SHIFT_MOST: f64 = 1e7;

/// How this window's page stands to the other one's, as an extension gives it to `view.link`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkPair {
    /// This window's page number less the other's.
    pub page: i64,
    /// Where the other page's top left corner lies on this one, points right and down from its top
    /// left corner.
    pub shift: [f64; 2],
    /// This window's scale over the other's.
    pub zoom: f64,
    /// Quarter turns clockwise of the other's page, 0 to 3, about its top left corner.
    pub turn: u8,
    /// Whether the other's page is mirrored left to right before it is turned.
    pub mirror: bool,
}

impl LinkPair {
    /// Why it is no pair; none where it is one.
    fn wrong(&self) -> Option<&'static str> {
        let within = |by: f64| by.is_finite() && by.abs() <= SHIFT_MOST;
        if !(self.zoom.is_finite() && self.zoom > 0.0) {
            Some("“zoom” must be above 0")
        } else if self.turn > 3 {
            Some("“turn” must be 0 to 3")
        } else if !self.shift.into_iter().all(within) {
            Some("“shift” must be at most 10000000 points either way")
        } else {
            None
        }
    }

    /// The same as a link has it: the two look alike. The pair moves the corner of one shown page to the other's; a link is by the crop boxes, whose
    /// top left corners lie at `own` and `other` on the two pages shown.
    fn stand(&self, own: [f64; 2], other: [f64; 2]) -> Stand {
        let mirrored = if self.mirror {
            Orientation::UPRIGHT.mirror()
        } else {
            Orientation::UPRIGHT
        };
        let turn = mirrored.turned((self.turn % 4) as i8);
        Stand {
            page: self.page,
            turn,
            shift: shift_between(self.shift, turn, own, other, -1.0),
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

pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(Link)?;
    r.command(Unlink)?;
    r.command(Alone)
}

/// The session's linked windows.
#[derive(Default)]
pub(crate) struct Linked {
    pub(super) links: Links<WindowId>,
    /// The steps going on: above 0 no move leads.
    steps: usize,
    /// A change goes on that ends by telling of the links ([`Session::telling_links`]).
    telling: bool,
    /// The tabs that came into a pane beside others and are not linked there yet.
    pub(super) joins: Vec<WindowId>,
    /// The window whose inks the others took last, until it has composed them itself or a window
    /// leads.
    pub(super) inked: Option<WindowId>,
}

/// `shift` of a pair turned by `turn`, from the crop boxes' corners to the shown pages' (`way` 1) or
/// back (`way` −1): the crop boxes stand at `own` and `other` on their pages, and the pair turns and
/// mirrors the other page about its corner before it moves it.
pub(super) fn shift_between(
    shift: [f64; 2],
    turn: Orientation,
    own: [f64; 2],
    other: [f64; 2],
    way: f64,
) -> [f64; 2] {
    let turned = turn.way(other);
    let [x, y] = [own[0] - turned[0], own[1] - turned[1]];
    [shift[0] + way * x, shift[1] + way * y]
}

/// A pixel of the comparison of two pages, at 300 ppi, in points.
const PIXEL: f64 = 0.24;

/// `stand` as the interface of extensions has it: by the corners of the shown pages, on which the
/// crop boxes stand at `own` and `other`.
fn wire_pair(stand: &Stand, own: [f64; 2], other: [f64; 2]) -> wire::LinkPair {
    wire::LinkPair {
        page: stand.page,
        shift: shift_between(stand.shift, stand.turn, own, other, 1.0),
        zoom: stand.zoom,
        turn: stand.turn.turns(),
        mirror: stand.turn.mirrored(),
    }
}

/// The name of `window` by `names`.
pub(super) fn name_of(names: &[(WindowId, String)], window: WindowId) -> String {
    let named = names.iter().find(|(of, _)| *of == window);
    named.map_or_else(String::new, |(_, name)| name.clone())
}

/// Whether two scales are one: within `part` of the second.
fn one_scale(a: f64, b: f64, part: f64) -> bool {
    (a - b).abs() <= part * b
}

impl View {
    /// Where the view stands, for a link; none without a document. A page that cannot be read has
    /// no size: it stands at its corner and nothing moves it. Its points are from the crop box's
    /// corner, so that two windows show one place whichever area each of them shows.
    pub(super) fn place(&self) -> Option<Place> {
        self.document?;
        let middle = self.stage().map(|[left, top, right, bottom]| {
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

    /// Gives each view its bound ([`Session::bound`]). Whose is another one now: nothing is laid out
    /// by it yet, and no later call tells of it.
    fn write_bounds(&mut self) -> Vec<WindowId> {
        let bounds = self.windows.iter();
        let bounds: Vec<_> = bounds
            .map(|window| (*window, self.bound(*window)))
            .collect();
        let mut others = Vec::new();
        for (window, bound) in bounds {
            if let Some(view) = self.views.get_mut(&window)
                && view.fit_most != bound
            {
                view.fit_most = bound;
                others.push(window);
            }
        }
        others
    }

    /// Lays out each of `windows` at Fit to which Fit gives another scale now.
    fn fit_again(&mut self, windows: &[WindowId]) {
        for window in windows {
            self.with_view(*window, |view| {
                if view.fits_anew() {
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
        self.fit_moves(&others, by);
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
    /// now keeps its scale as a plain one.
    fn hold_scales(&mut self) {
        for window in self.write_bounds() {
            self.with_view(window, |view| {
                if view.fits_anew() {
                    view.zoom = Zoom::Scale(view.scale);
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
    fn sized_by(&mut self, window: WindowId, scale: f64, others: &[WindowId]) {
        self.fit_again(others);
        let zoomed = (self.views.get(&window)).is_some_and(|view| view.scale != scale);
        let led_last = self.linked.links.leader(window) == Some(window);
        if zoomed && (led_last || !self.pulls_off(window)) {
            self.lead(window, false);
        } else {
            self.fit_moves(others, None);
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
            if !others.is_empty() || self.spot(window).as_ref() != Some(&before) {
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

    /// How `own` stands to `other` as the two are on the screen.
    fn stand_read(&self, own: WindowId, other: WindowId) -> Option<Stand> {
        let place = |window| self.views.get(&window)?.place();
        let one = self.one_document(own, other);
        Some(Stand::read(&place(own)?, &place(other)?, one))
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
                self.stand_read(window, by)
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
            Some(!self.link_partners(window).is_empty())
        } else {
            let of_link = [UNLINK, LINK_ALONE].iter().any(|of| of.as_str() == id);
            of_link.then(|| self.linked(window) && !self.is_differences(window))
        }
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
        let differences = self.is_differences(window) || self.is_differences(other);
        let both = window != other && !differences && self.can_link(window) && self.can_link(other);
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
        self.link_led(window, other, pair, false)
    }

    /// Links `window` with `other` as `stand` says and takes it to that one's whole place, also along
    /// an axis on which the page of `other` fits: else a tab left zoomed in at a corner
    /// would stay there. From then on such an axis leads nothing, as in every link. No other window
    /// linked with `other` moves.
    pub(super) fn link_whole(&mut self, window: WindowId, other: WindowId, stand: Stand) -> bool {
        self.link_led(window, other, Some(stand), true)
    }

    fn link_led(
        &mut self,
        window: WindowId,
        other: WindowId,
        pair: Option<Stand>,
        whole: bool,
    ) -> bool {
        let differences = self.is_differences(window) || self.is_differences(other);
        if window == other || differences || !self.can_link(window) || !self.can_link(other) {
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
                let read = || session.stand_read(window, other);
                (!together).then(read).flatten()
            });
            if let Some(stand) = stand {
                session.linked.links.link(window, other, stand);
            }
            if let Some(stand) = pair.filter(|_| whole) {
                session.move_follower(window, other, &stand, true, true);
            } else if pair.is_some() {
                session.move_by(other, true);
            } else {
                session.note_missing(window);
                session.note_missing(other);
            }
        });
        self.end_differences_unlinked();
        if pair.is_some() {
            self.fit_panes(Some(other));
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

    /// How `comer` is to stand to `partner`: upright on the same page at the same scale, the corners of
    /// their trim boxes on each other on the page shown, each counted from its own crop box's
    /// corner, as [`View::told`] counts. With no such page or no boxes, corner on corner.
    fn pair_at(&self, comer: WindowId, partner: WindowId) -> Stand {
        let trim = |window: WindowId, page: usize| {
            let open = self.documents.get(&self.shown_document(window)?)?;
            let boxes = guarded(|| self.render.boxes(&open.document, page)).ok()?;
            let ([x, y], trim) = (boxes.corner(), boxes.trim.rect);
            Some([trim.left - x, trim.top - y])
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
            (false, true) => session.linked.links.set_alone(window),
            (true, false) => session.link_again(window),
            _ => {}
        });
        self.hold_scales();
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
        let links = &self.linked.links;
        let others = links.others(window).into_iter();
        let own = self.crop_corner(window);
        let windows: Vec<wire::LinkedWindow> = others
            .filter_map(|other| {
                Some(wire::LinkedWindow {
                    window: other.0,
                    alone: links.alone(other),
                    pair: wire_pair(&links.between(window, other)?, own, self.crop_corner(other)),
                })
            })
            .collect();
        (links.linked(window)).then(|| wire::Linked {
            alone: links.alone(window),
            windows,
        })
    }

    /// Runs `f`, which may change the links or the corner of a crop box a pair is told by, then tells
    /// the guests of each open window whose link is another now, those that left included. Within
    /// another such run the outer one tells.
    pub(super) fn telling_links<T>(&mut self, f: impl FnOnce(&mut Session) -> T) -> T {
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
