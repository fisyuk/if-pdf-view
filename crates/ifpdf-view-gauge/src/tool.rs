//! The Size Gauge's tool on what a window shows
//! ([`Sight`]): the band put and moved, the catch by View's `Query::Edge`, the overlay, the bar,
//! the menu and the box over live text by View's `Query::Letter`.

use ifpdf_view_extension::{
    Aim, Answer, Content, Estimate, Failure, GivenSize, Icon, Invocation, KeyEvent, Letter, Mark,
    MenuEntry, Mods, PagePoint, PointerButton, PointerEvent, PointerKind, PointerShape, Popup,
    Query, Reach, Reply, Shape, Shows, SizeTable, SnapKind, Space, Style, Takes, Text, ThingMenu,
    Unit, apply, invert,
    kinds::{self, Holds},
    length,
};
use ifpdf_view_guests::look::look_line;
use ifpdf_view_guests::signs;
use ifpdf_view_guests::units::in_unit;
use ifpdf_view_tape::{angle_of, angle_text, end_point};
use serde_json::json;

use crate::given::message;
use crate::guest::Kept;
use crate::*;

/// How a page is shown: quarter turns clockwise and the flip, read from the view's turn
/// ([`Shows::turn`]) as View's `Orientation::affine` writes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Orientation {
    turns: u8,
    flipped: bool,
}

impl Orientation {
    /// The orientation whose map has the linear part of `turn`; upright where none has (View's
    /// turn is always one of the eight).
    pub(crate) fn of(turn: [f64; 6]) -> Orientation {
        let linear = |m: [f64; 6]| [m[0], m[1], m[2], m[3]];
        let all =
            (0..4).flat_map(|turns| [false, true].map(|flipped| Orientation { turns, flipped }));
        all.into_iter()
            .find(|o| linear(o.affine([0.0; 2])) == linear(turn))
            .unwrap_or_default()
    }

    /// Turned by `quarters` clockwise.
    #[cfg(test)]
    pub(crate) fn turned(self, quarters: i8) -> Orientation {
        let turns = (i16::from(self.turns) + i16::from(quarters)).rem_euclid(4);
        Orientation {
            turns: turns as u8,
            ..self
        }
    }

    /// The angle as seen of a line at `page` degrees on the shown page, both counterclockwise from
    /// the level by the rest of 180 ([`rest`]): the stored form "flip first, then turn". Plain
    /// arithmetic: 0 and 90 stay exact.
    pub(crate) fn angle_seen(self, page: f64) -> f64 {
        let flipped = if self.flipped { 180.0 - page } else { page };
        rest(flipped - 90.0 * f64::from(self.turns))
    }

    /// The angle on the shown page of a line at `seen` degrees as seen: [`Orientation::angle_seen`]
    /// undone.
    pub(crate) fn angle_on_page(self, seen: f64) -> f64 {
        let turned = seen + 90.0 * f64::from(self.turns);
        rest(if self.flipped { 180.0 - turned } else { turned })
    }

    /// The sides of the shown box of a box of `size`: swapped for an odd number of turns.
    #[cfg(test)]
    pub(crate) fn sides(self, size: [f64; 2]) -> [f64; 2] {
        let [width, height] = size;
        if self.turns % 2 == 1 {
            [height, width]
        } else {
            [width, height]
        }
    }

    /// The map of the points of the box `size` (y down from its top left) onto its shown box:
    /// x' = a·x + c·y + e, y' = b·x + d·y + f.
    pub(crate) fn affine(self, size: [f64; 2]) -> [f64; 6] {
        let [w, h] = size;
        match (self.turns % 4, self.flipped) {
            (0, false) => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            (1, false) => [0.0, 1.0, -1.0, 0.0, h, 0.0],
            (2, false) => [-1.0, 0.0, 0.0, -1.0, w, h],
            (_, false) => [0.0, -1.0, 1.0, 0.0, 0.0, w],
            (0, true) => [-1.0, 0.0, 0.0, 1.0, w, 0.0],
            (1, true) => [0.0, -1.0, -1.0, 0.0, h, w],
            (2, true) => [1.0, 0.0, 0.0, -1.0, 0.0, h],
            (_, true) => [0.0, 1.0, 1.0, 0.0, 0.0, 0.0],
        }
    }
}

/// The surface's sides, logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Area {
    pub width: f64,
    pub height: f64,
}

/// What a window shows, read as View's own maps read it (by the matrices of [`Shows`]), with the
/// window's gauge and the unit of lengths: the gauge's code reads it as it read View's view. Of a
/// page shown at an angle every shown point here, and every angle on the page, is of the upright
/// page's frame ([`Shows::sheet`]): a band lies on the page, and its edges are the page's.
pub(crate) struct Sight {
    pub shows: Shows,
    pub gauge: GaugeState,
    pub unit: Unit,
}

impl Sight {
    pub(crate) fn page(&self) -> usize {
        self.shows.page
    }

    /// The shown point under a point of the surface.
    pub(crate) fn page_point(&self, at: [f64; 2]) -> Option<[f64; 2]> {
        Some(self.shows.upright(self.shows.shown(at)))
    }

    /// The point of the surface a shown point stands at.
    pub(crate) fn area_point(&self, s: [f64; 2]) -> Option<[f64; 2]> {
        Some(self.shows.surface(self.shows.tilted(s)))
    }

    /// A point of the page's default user space as shown; `None` while the boxes are not read.
    pub(crate) fn shown_point(&self, x: f64, y: f64) -> Option<[f64; 2]> {
        Some(apply(self.device()?, [x, y]))
    }

    pub(crate) fn stage(&self) -> Option<[f64; 4]> {
        Some(self.shows.sheet())
    }

    pub(crate) fn device(&self) -> Option<[f64; 6]> {
        self.shows.page_device()
    }

    /// The page's device matrix and the stage.
    pub(crate) fn frame(&self) -> Option<([f64; 6], [f64; 4])> {
        Some((self.device()?, self.shows.sheet()))
    }

    /// The page point of a shown point, clamped to the stage ([`end_point`]).
    pub(crate) fn page_of(&self, s: [f64; 2]) -> Option<PagePoint> {
        let [x, y] = end_point(self.device()?, self.shows.sheet(), s)?;
        Some(PagePoint {
            page: self.page(),
            x,
            y,
        })
    }

    /// The point of the page's default user space under a point of the surface, `None` off the
    /// stage.
    pub(crate) fn user_point(&self, at: [f64; 2]) -> Option<PagePoint> {
        let [left, top, right, bottom] = self.shows.sheet();
        let [x, y] = self.page_point(at)?;
        if !(left..=right).contains(&x) || !(top..=bottom).contains(&y) {
            return None;
        }
        let [ux, uy] = apply(invert(self.device()?)?, [x, y]);
        Some(PagePoint {
            page: self.page(),
            x: ux,
            y: uy,
        })
    }

    /// The pointer's last place on the surface and its modifiers.
    pub(crate) fn pointer_at(&self) -> Option<([f64; 2], Mods)> {
        self.shows.pointer
    }

    /// The ppi of the window's picture, View's own.
    pub(crate) fn ppi(&self) -> u32 {
        self.shows.ppi.max(1)
    }

    /// The display's scale: device pixels a logical pixel.
    pub(crate) fn display(&self) -> f64 {
        self.shows.display
    }

    pub(crate) fn area(&self) -> Area {
        let [width, height] = self.shows.area;
        Area { width, height }
    }

    /// The angle as seen of a line at `page` degrees on the page ([`angle_seen`]).
    pub(crate) fn angle_seen(&self, page: f64) -> f64 {
        angle_seen(&self.shows, page)
    }

    /// The angle on the page of a line at `seen` degrees as seen: [`Sight::angle_seen`] undone. A
    /// page at an angle has it in the angle's own thousandths of a degree, so that a level line is
    /// level as seen.
    pub(crate) fn angle_on_page(&self, seen: f64) -> f64 {
        let angle = Orientation::of(self.shows.turn).angle_on_page(seen);
        match self.shows.tilt {
            Some(tilt) => finer(angle + tilt.degrees),
            None => angle,
        }
    }

    pub(crate) fn units(&self) -> Unit {
        self.unit
    }
}

/// The angle as seen of a line at `page` degrees on the page `shows` tells: turned with the page
/// first, then as the view turns and mirrors it.
pub(crate) fn angle_seen(shows: &Shows, page: f64) -> f64 {
    let page = shows.tilt.map_or(page, |tilt| page - tilt.degrees);
    Orientation::of(shows.turn).angle_seen(page)
}

/// The catch: View's `Query::Edge` in a window during one request; the first
/// failure of a query is kept and ends the request, and asks nothing more.
pub(crate) struct Edge<'a> {
    pub reach: &'a mut dyn Reach,
    pub window: u64,
    /// What the window shows, for a page at an angle: the catch is asked of the page as shown.
    pub shows: Option<Shows>,
    pub failed: Option<Failure>,
}

impl Edge<'_> {
    /// The place across lines at `along` degrees of the painted edge caught through the shown
    /// point `at`; none with no catch.
    pub(crate) fn at(&mut self, at: [f64; 2], along: f64) -> Option<f64> {
        if self.failed.is_some() {
            return None;
        }
        let turned = self.shows.and_then(|shows| Some((shows, shows.tilt?)));
        let (from, angle) = match turned {
            Some((shows, tilt)) => {
                let angle = (along - tilt.degrees).rem_euclid(180.0);
                (shows.tilted(at), angle)
            }
            None => (at, along),
        };
        let query = Query::Edge {
            window: self.window,
            at: from,
            along: angle,
        };
        match self.reach.ask(query) {
            // The place as shown goes back by its point: across the line the two frames count from
            // points of their own.
            Ok(Answer::Edge(place)) => match turned {
                Some((shows, _)) => {
                    let caught = shows.upright(put(from, angle, place?));
                    Some(crate::along(caught, along))
                }
                None => place,
            },
            Ok(_) => {
                self.failed = Some(crate::guest::out_of_place("edge"));
                None
            }
            Err(failure) => {
                self.failed = Some(failure);
                None
            }
        }
    }
}

/// The tool's icon: two level lines, an upright arrow between them.
pub const GAUGE_ICON: &str = "M3 4H21M3 20H21M12 7.5V16.5M9 10L12 7L15 10M9 14L12 17L15 14";
/// Width in the bar's direction button: the tool's icon turned a
/// quarter.
pub const WIDTH_ICON: &str = "M4 3V21M20 3V21M7.5 12H16.5M10 9L7 12L10 15M14 9L17 12L14 15";
/// The angle's button: ∠.
pub const ANGLE_ICON: &str = "M4 19H20M4 19L13.6 7.5M11 19A7 7 0 0 0 8.5 13.6";
/// Save in the bar: a star.
pub const STAR_ICON: &str =
    "M12 3.3L14.4 9.6L21 9.9L15.8 14L17.6 20.5L12 16.8L6.4 20.5L8.2 14L3 9.9L9.6 9.6Z";
/// A release at most this far from a place (logical pixels) is a click there.
pub(crate) const CLICK: f64 = 3.0;
/// How far a line is taken from on its outer side, logical pixels.
const REACH: f64 = 6.0;
/// How far from its middle the handle is taken, logical pixels.
const HANDLE: f64 = 8.0;
/// The handle's place from the left or upper end of its line in the area, logical pixels;
/// the line's middle where it is shorter than twice this.
const FROM_END: f64 = 48.0;
/// Within this of the band's middle the turned angle holds, logical pixels.
const HOLD: f64 = 24.0;

/// Where what follows the pointer at `at`, a point of the surface, stands: shown points, off the page
/// too. The one place that says it, for the overlay, the put and every drag alike.
fn stands(view: &Sight, at: [f64; 2]) -> Option<[f64; 2]> {
    view.page_point(at)
}

/// The line under the pointer, on the page: half a pixel of the picture is its ±.
fn line_at(view: &Sight, at: [f64; 2]) -> Option<GaugeLine> {
    let at = view.page_of(stands(view, at)?)?;
    let near = 36.0 / f64::from(view.ppi());
    Some(GaugeLine { at, near })
}

/// A band of a set size with its middle at `at` (shown points), whole on the stage; `None` where it
/// is larger than it. Its second line, where the label stands, is the upper or the right one.
fn band_on(view: &Sight, at: [f64; 2], mm: f64, angle: f64) -> Option<Band> {
    let [least, most] = on_stage(view, mm / MM_PER_POINT, along(at, angle), angle)?;
    let (device, stage) = view.frame()?;
    let line = |v: f64| {
        let at = match angle {
            0.0 | 90.0 => view.page_of(put(at, angle, v))?,
            _ => {
                let [x, y] = on_stage_line(device, stage, put(at, angle, v), angle)?;
                PagePoint {
                    page: view.page(),
                    x,
                    y,
                }
            }
        };
        Some(GaugeLine { at, near: 0.0 })
    };
    // The second line is the one of the lesser place below 90, of the greater from 90.
    let [from, to] = if angle >= 90.0 {
        [least, most]
    } else {
        [most, least]
    };
    Some(Band {
        from: line(from)?,
        to: line(to)?,
        angle,
    })
}

/// The place of a line on the surface across lines at `seen` degrees there.
fn surface_place(view: &Sight, line: &GaugeLine, seen: f64) -> Option<f64> {
    let at = view.area_point(view.shown_point(line.at.x, line.at.y)?)?;
    Some(along(at, seen))
}

/// What of a band a press at a point takes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    From,
    To,
    Inside,
    Handle,
}

/// The two ends of what of the line through `at` at `angle` lies in `rect` (left, top, right,
/// bottom), the left one first, of an upright line the upper one; `None` where it misses it.
fn span(rect: [f64; 4], at: [f64; 2], angle: f64) -> Option<[[f64; 2]; 2]> {
    let [left, top, right, bottom] = rect;
    let [x, y] = at;
    match angle {
        0.0 => (top..=bottom)
            .contains(&y)
            .then_some([[left, y], [right, y]]),
        90.0 => (left..=right)
            .contains(&x)
            .then_some([[x, top], [x, bottom]]),
        _ => {
            let (sin, cos) = angle.to_radians().sin_cos();
            let way = [cos, -sin];
            let mut share = [f64::NEG_INFINITY, f64::INFINITY];
            for (v, w, [low, high]) in [(x, way[0], [left, right]), (y, way[1], [top, bottom])] {
                let [a, b] = [(low - v) / w, (high - v) / w];
                share = [share[0].max(a.min(b)), share[1].min(a.max(b))];
            }
            if share[0].is_nan() || share[1].is_nan() || share[0] > share[1] {
                return None;
            }
            let [a, b] = share.map(|t| [x + t * way[0], y + t * way[1]]);
            Some(if a[0] <= b[0] { [a, b] } else { [b, a] })
        }
    }
}

/// The handle's middle on the surface: on the upper line as seen, the right one of an
/// upright band, [`FROM_END`] from the left or upper end of what of it is in the area, in its middle
/// where that is shorter than twice that; `None` where the line misses the area.
fn handle(view: &Sight, band: &Band) -> Option<[f64; 2]> {
    let seen = view.angle_seen(band.angle);
    let [from, to] =
        [band.from, band.to].map(|line| view.area_point(view.shown_point(line.at.x, line.at.y)?));
    let [from, to] = [from?, to?];
    let first = along(from, seen) < along(to, seen);
    // The upper line: the one of the lesser place below 90, of the greater from 90.
    let upper = if first == (seen < 90.0) { from } else { to };
    let area = view.area();
    let [a, b] = span([0.0, 0.0, area.width, area.height], upper, seen)?;
    let long = (b[0] - a[0]).hypot(b[1] - a[1]);
    let by = if long < 2.0 * FROM_END {
        0.5
    } else {
        FROM_END / long
    };
    Some([a[0] + (b[0] - a[0]) * by, a[1] + (b[1] - a[1]) * by])
}

/// What of `band` stands under a point of the surface: its handle within [`HANDLE`]; a line, the
/// nearer first, within [`REACH`] on its outer side and the less of it and a quarter of the band on the inner one, so that the middle
/// half is always the whole band's.
fn hit(view: &Sight, band: &Band, at: [f64; 2], ring: bool) -> Option<Hit> {
    // The handle before the lines, passed over where `ring` is false.
    let ring = ring.then(|| handle(view, band)).flatten();
    if ring.is_some_and(|[x, y]| (at[0] - x).hypot(at[1] - y) <= HANDLE) {
        return Some(Hit::Handle);
    }
    let seen = view.angle_seen(band.angle);
    let from = surface_place(view, &band.from, seen)?;
    let to = surface_place(view, &band.to, seen)?;
    let at = along(at, seen);
    let inside = from.min(to) < at && at < from.max(to);
    let inner = REACH.min((to - from).abs() / 4.0);
    [(Hit::From, from), (Hit::To, to)]
        .into_iter()
        .map(|(hit, line)| (hit, (at - line).abs()))
        .filter(|(_, off)| if inside { *off < inner } else { *off <= REACH })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(hit, _)| hit)
        .or(inside.then_some(Hit::Inside))
}

/// The held band, on the page shown.
fn held(view: &Sight) -> Option<Band> {
    (view.gauge.held).filter(|band| band.from.at.page == view.page())
}

/// The point of a band's line at the pointer's place along it: of a level or an upright one what of
/// `line` puts it across is left as it is, to the last bit; of a slanted one the pointer's foot on
/// it, cut to the stage.
fn on_line(view: &Sight, line: &GaugeLine, angle: f64, at: [f64; 2]) -> Option<PagePoint> {
    if angle != 0.0 && angle != 90.0 {
        let (device, stage) = view.frame()?;
        let on = along(apply(device, [line.at.x, line.at.y]), angle);
        let foot = put(stands(view, at)?, angle, on);
        let [x, y] = on_stage_line(device, stage, foot, angle)?;
        return Some(PagePoint { x, y, ..line.at });
    }
    let upright = angle == 90.0;
    let beside = line_at(view, at)?.at;
    let [a, b, ..] = view.device()?;
    // Whether the page's x runs across the line: an upright line's, unless the page stands on its
    // side (`/Rotate` 90 or 270).
    let across = upright == (a.abs() > b.abs());
    Some(if across {
        PagePoint {
            x: line.at.x,
            ..beside
        }
    } else {
        PagePoint {
            y: line.at.y,
            ..beside
        }
    })
}

/// The line of `band` nearer to the shown point `at`; the second one where both are as far.
fn nearer(view: &Sight, band: &Band, at: [f64; 2]) -> Option<GaugeLine> {
    let [from, to] = places(view.device()?, band);
    let at = along(at, band.angle);
    let first = (at - from).abs() < (at - to).abs();
    Some(if first { band.from } else { band.to })
}

/// What follows the pointer while a button is down.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Moving {
    /// The second line of a band whose first the press put.
    First,
    /// The second line, by the second click.
    Second,
    /// The first line of a band in progress, put anew by the right button.
    Again,
    /// A line of the held band: its `to`, else its `from`.
    Line { to: bool },
    /// The held band whole, by the point it was taken at, in shown points.
    Whole { taken: [f64; 2] },
    /// A band of the size in effect, by its middle: at the angle the artwork gave where a first line
    /// stands, else at the next one.
    Put,
    /// The held band turned by its handle.
    Turn(Turn),
    /// From the artwork: the line through the first click follows the pointer.
    Ray,
}

/// The handle's drag, as seen: the band turns about its middle by what the
/// pointer's angle about it has turned since the anchor, so the press makes no jump.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Turn {
    /// The band's middle, shown points: the middle of its two lines' points.
    middle: [f64; 2],
    /// The pointer's angle about the middle at the anchor, and the band's then.
    pointer: f64,
    band: f64,
    /// The last angle that fitted the stage: the one drawn and put.
    last: f64,
    /// The pointer within [`HOLD`] of the middle, where the angle holds: leaving that circle notes
    /// the anchor anew, for a handle beside the middle would swing at each pixel.
    inside: bool,
}

impl Turn {
    fn new(view: &Sight, band: &Band, at: [f64; 2]) -> Option<Turn> {
        let device = view.device()?;
        let [a, b] = [band.from, band.to].map(|line| apply(device, [line.at.x, line.at.y]));
        let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let seen = view.angle_seen(band.angle);
        let (pointer, inside) = Turn::about(view, middle, at)?;
        Some(Turn {
            middle,
            pointer,
            band: seen,
            last: seen,
            inside,
        })
    }

    /// The pointer's angle about `middle` as seen, and whether it is within [`HOLD`] of it.
    fn about(view: &Sight, middle: [f64; 2], at: [f64; 2]) -> Option<(f64, bool)> {
        let [x, y] = view.area_point(middle)?;
        let by = [at[0] - x, at[1] - y];
        Some((angle_of(by), by[0].hypot(by[1]) <= HOLD))
    }

    /// The pointer at `at`: the angle it gives, Shift by steps of 45 as seen, kept where `band`
    /// turned to it fits the stage.
    fn follow(&mut self, view: &Sight, band: &Band, at: [f64; 2], shift: bool) {
        let Some((pointer, inside)) = Turn::about(view, self.middle, at) else {
            return;
        };
        if inside {
            self.inside = true;
            return;
        }
        if self.inside {
            (self.inside, self.pointer, self.band) = (false, pointer, self.last);
        }
        let free = rest(self.band + (pointer - self.pointer));
        let seen = if shift { by_45(free) } else { free };
        if turned(view, band, view.angle_on_page(seen)).is_some() {
            self.last = seen;
        }
    }
}

/// The tool's state besides Idle.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Doing {
    /// A button is down, the secondary one when `right`; `press` its surface point, for the click
    /// test only.
    Pressed {
        press: [f64; 2],
        moving: Moving,
        right: bool,
    },
    /// The first line stands; the second follows the pointer.
    Following,
    /// From the artwork: the first click stands, the line through it follows the pointer.
    Seeking,
    /// From the artwork with a size in effect: the band of that size at the angle given hangs on the
    /// pointer by its middle.
    Hanging,
}

/// The arrows' place: where they put the pointer, the step, and the ± a line put there
/// has, across left-right and across up-down as seen, none until an arrow goes that way; `alone`
/// where the arrows began beside a standing band with the aim alone, which the shell cannot tell
/// from the band moved: they take nothing that stands until a button.
#[derive(Clone, Copy, Debug)]
struct Nudged {
    at: [f64; 2],
    step: f64,
    near: [Option<f64>; 2],
    alone: bool,
}

/// Whether the surface point `at` is of the area and its shown point of the stage.
fn reaches(view: &Sight, at: [f64; 2]) -> bool {
    let area = view.area();
    let Some(([x, y], [left, top, right, bottom])) = stands(view, at).zip(view.stage()) else {
        return false;
    };
    (0.0..=area.width).contains(&at[0])
        && (0.0..=area.height).contains(&at[1])
        && (left..=right).contains(&x)
        && (top..=bottom).contains(&y)
}

/// What the tool draws: one line at its angle on the page, or a band; from the artwork, the line
/// through the first click toward the pointer, its point at the pointer on the surface.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drawn {
    Line(GaugeLine, f64),
    Band(Band),
    Ray(GaugeLine, f64, [f64; 2]),
}

/// The Size Gauge: click twice, or drag, and a band stands; its lines and the band between them
/// are dragged; a size in effect hangs on the pointer and is put by a click; Shift turns the band for
/// one time; Escape ends what is in progress, else clears the held band.
#[derive(Default)]
pub(crate) struct SizeGauge {
    doing: Option<Doing>,
    /// The gauge's epoch at the press.
    epoch: u64,
    /// The first line of a free band in progress, and its angle on the page.
    first: Option<GaugeLine>,
    angle: f64,
    /// The last answer of the catch, under its key: only the next
    /// answer replaces it; `idle` and `check_epoch` leave it.
    caught: Option<Caught>,
    /// The last arrow's place; an event of the pointer elsewhere forgets it.
    nudged: Option<Nudged>,
}

/// What a pointer event asks the catch for: a line at the pointer, the band of the set
/// size by its middle, or the held band dragged whole by the point it was taken at.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Asked {
    Line,
    Band,
    Whole { taken: [f64; 2] },
}

/// The key of a kept answer: the event's surface point, the shown point `stands` gave
/// there, the angle on the page, a logical pixel in shown points, the gauge's epoch, the thing.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CatchKey {
    surface: [f64; 2],
    stands: [f64; 2],
    angle: f64,
    pixel: f64,
    epoch: u64,
    asked: Asked,
}

/// A kept answer: with a catch, where the thing moves across (a line's place, a band's move) and the
/// place of the line that caught; `None` free.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Caught {
    key: CatchKey,
    answer: Option<(f64, f64)>,
}

/// A logical pixel in shown points at the view's zoom: the display scale times 72 over
/// the device's ppi.
fn pixel(view: &Sight) -> f64 {
    72.0 * view.display() / f64::from(view.ppi())
}

/// each line of `band` asks at the pointer's foot on it, `at`; the one whose catch is
/// nearer to its own place moves the band by that much across, `to` at a tie. The move and the
/// caught line's place; none where the band so moved is not whole on the stage.
fn band_catch(edge: &mut Edge<'_>, view: &Sight, band: &Band, at: [f64; 2]) -> Option<(f64, f64)> {
    let lines = places(view.device()?, band);
    let mut best: Option<(f64, f64)> = None;
    for place in lines {
        let Some(caught) = edge.at(put(at, band.angle, place), band.angle) else {
            continue;
        };
        let by = caught - place;
        if best.is_none_or(|(most, _)| by.abs() <= most.abs()) {
            best = Some((by, caught));
        }
    }
    let (by, caught) = best?;
    let [low, high] = extent(view.stage()?, band.angle);
    let whole = lines
        .iter()
        .all(|place| (low..=high).contains(&(place + by)));
    whole.then_some((by, caught))
}

impl SizeGauge {
    /// The key of the thing `asked` at the surface point `at`, at `angle` on the page, now.
    fn catch_key(view: &Sight, at: [f64; 2], angle: f64, asked: Asked) -> Option<CatchKey> {
        Some(CatchKey {
            surface: at,
            stands: stands(view, at)?,
            angle,
            pixel: pixel(view),
            epoch: view.gauge.epoch,
            asked,
        })
    }




    fn placed(
        &self,
        view: &Sight,
        at: [f64; 2],
        angle: f64,
        asked: Asked,
    ) -> Option<([f64; 2], Option<[f64; 2]>)> {
        let free = stands(view, at)?;
        let key = SizeGauge::catch_key(view, at, angle, asked);
        let kept = self.caught.filter(|caught| Some(caught.key) == key);
        let Some((by, line)) = kept.and_then(|caught| caught.answer) else {
            return Some((free, None));
        };
        let place = match asked {
            Asked::Line => put(free, angle, by),
            Asked::Band | Asked::Whole { .. } => put(free, angle, along(free, angle) + by),
        };
        Some((place, Some(put(place, angle, line))))
    }

    /// The line at the pointer at `angle`, by [`SizeGauge::placed`], with [`SizeGauge::near`].
    fn line(&self, view: &Sight, at: [f64; 2], angle: f64) -> Option<GaugeLine> {
        let (place, _) = self.placed(view, at, angle, Asked::Line)?;
        Some(GaugeLine {
            at: view.page_of(place)?,
            near: self.near(view, at, Some(angle)),
        })
    }

    /// The ± of a line put at `at` with `angle` on the page, none where the artwork has not given
    /// one: half a pixel of the view; at the arrows' place the arrow's, by the way across the line
    /// as seen, of a slanted line the finer, with no angle the coarser.
    fn near(&self, view: &Sight, at: [f64; 2], angle: Option<f64>) -> f64 {
        let plain = 36.0 / f64::from(view.ppi());
        let Some(kept) = self.nudged.filter(|kept| kept.at == at) else {
            return plain;
        };
        let [across, down] = kept.near.map(|near| near.unwrap_or(plain));
        match angle.map(|angle| view.angle_seen(angle)) {
            Some(0.0) => down,
            Some(90.0) => across,
            Some(_) => across.min(down),
            None => across.max(down),
        }
    }

    /// Whether two places `way` apart are one for a release at `at`: within [`CLICK`]; at the
    /// place an arrow brought the way is meant, under half its step alone.
    fn click(&self, way: f64, at: [f64; 2]) -> bool {
        match self.nudged {
            Some(kept) if kept.at == at => way < kept.step / 2.0,
            _ => way <= CLICK,
        }
    }

    /// Keeps the arrows' place `to`, brought from `at` by (dx, dy), and the ± for each way it
    /// went; what was caught is free there.
    fn keep(&mut self, view: &Sight, at: [f64; 2], to: [f64; 2], (dx, dy): (f64, f64)) {
        let mut near = match self.nudged {
            Some(kept) if kept.at == at => kept.near,
            _ => [None; 2],
        };
        let plain = 36.0 / f64::from(view.ppi());
        for (near, by) in near.iter_mut().zip([dx, dy]) {
            if by != 0.0 {
                *near = Some(plain * by.abs());
            }
        }
        let step = dx.abs().max(dy.abs());
        self.nudged = Some(Nudged {
            at: to,
            step,
            near,
            alone: self.alone(at),
        });
        self.caught = None;
    }

    /// Whether the arrows brought the pointer to `at` with the aim alone, beside a standing band.
    fn alone(&self, at: [f64; 2]) -> bool {
        self.nudged.is_some_and(|kept| kept.alone && kept.at == at)
    }

    /// An arrow's step while the deeper zoom shows the point, by the first that holds:
    /// what a press at the pointer takes of the standing band, unless the arrows began with the aim
    /// alone; what follows the pointer; beside a standing band the caught place a press would begin
    /// at ([`SizeGauge::begins`]); else the pointer goes alone.
    fn nudge(
        &mut self,
        view: Option<&Sight>,
        e: &PointerEvent,
        (dx, dy, takes): (f64, f64, bool),
    ) -> Reply {
        let at = [e.surface[0], e.surface[1]];
        let to = [at[0] + dx, at[1] + dy];
        let Some(view) = view else {
            return Reply::Ignored;
        };
        let taken = held(view)
            .filter(|_| takes && !self.alone(at) && self.current(view).is_none())
            .and_then(|band| Some((band, hit(view, &band, at, false)?)));
        if let Some((band, hit)) = taken {
            return self.nudge_band(view, &band, hit, at, (dx, dy));
        }
        let moves = self.asked(view, e.mods);
        let Some((asked, angle)) = moves.or_else(|| self.begins(view, at, e.mods)) else {
            self.keep(view, at, to, (dx, dy));
            return Reply::Ignored;
        };
        // From where the thing stands: its caught place, else the pointer's own.
        let Some((place, foot)) = self.placed(view, at, angle, asked) else {
            return Reply::Handled;
        };
        let alone = moves.is_none();
        if alone && foot.is_none() {
            self.keep(view, at, to, (dx, dy));
            return Reply::Ignored;
        }
        let from = foot.map_or(Some(at), |_| view.area_point(place));
        let Some(to) = from.map(|[x, y]| [x + dx, y + dy]) else {
            return Reply::Handled;
        };
        if !reaches(view, to) {
            return Reply::Handled;
        }
        self.keep(view, at, to, (dx, dy));
        if let Some(kept) = &mut self.nudged {
            kept.alone = alone;
        }
        Reply::Nudged { at: to, run: None }
    }

    /// The step of what a press at `at` takes of the standing band: with no size set a line by
    /// itself, from the pointer's foot on it; else the band whole.
    fn nudge_band(
        &mut self,
        view: &Sight,
        band: &Band,
        hit: Hit,
        at: [f64; 2],
        (dx, dy): (f64, f64),
    ) -> Reply {
        let to = [at[0] + dx, at[1] + dy];
        let seen = view.angle_seen(band.angle);
        // Along a level or an upright band, one line of it or the whole: the pointer alone.
        if (seen == 0.0 && dy == 0.0) || (seen == 90.0 && dx == 0.0) {
            if !reaches(view, to) {
                return Reply::Handled;
            }
            self.keep(view, at, to, (dx, dy));
            return Reply::Nudged { at: to, run: None };
        }
        let line = match hit {
            Hit::From if view.gauge.size.is_none() => Some(false),
            Hit::To if view.gauge.size.is_none() => Some(true),
            _ => None,
        };
        if let Some(second) = line {
            let line = if second { &band.to } else { &band.from };
            let foot = on_line(view, line, band.angle, at)
                .and_then(|foot| view.area_point(view.shown_point(foot.x, foot.y)?));
            let Some(to) = foot.map(|[x, y]| [x + dx, y + dy]) else {
                return Reply::Handled;
            };
            if !reaches(view, to) {
                return Reply::Handled;
            }
            self.keep(view, at, to, (dx, dy));
            let Some(new) = self.line(view, to, band.angle) else {
                return Reply::Handled;
            };
            let mut band = *band;
            *(if second { &mut band.to } else { &mut band.from }) = new;
            return Reply::Nudged {
                at: to,
                run: Some(held_by(&band, false)),
            };
        }
        let Some((device, (a, b))) = view.device().zip(stands(view, at).zip(stands(view, to)))
        else {
            return Reply::Handled;
        };
        let size = gauged(device, band).size;
        let by = [b[0] - a[0], b[1] - a[1]];
        let [from, other] = places(device, band);
        let middle = (from + other) / 2.0 + along(by, band.angle);
        let whole = on_stage(view, size, middle, band.angle)
            .is_some_and(|[low, high]| ((low + high) / 2.0 - middle).abs() < 1e-6);
        let Some(moved) = remade(view, band, size, by).filter(|_| whole && reaches(view, to))
        else {
            return Reply::Handled;
        };
        self.keep(view, at, to, (dx, dy));
        Reply::Nudged {
            at: to,
            run: Some(held_by(&moved, false)),
        }
    }

    /// The band of the size in effect by its middle at the pointer, by [`SizeGauge::placed`].
    fn band(&self, view: &Sight, at: [f64; 2], angle: f64) -> Option<Band> {
        let (place, _) = self.placed(view, at, angle, Asked::Band)?;
        band_on(view, place, view.gauge.size?, angle)
    }

    /// The thing a pointer event moves now and its angle on the page; `None` for what
    /// is not caught: the line from the artwork, the handle's turn, a held band at rest.
    fn asked(&self, view: &Sight, mods: Mods) -> Option<(Asked, f64)> {
        let moving = match self.current(view) {
            None => {
                if held(view).is_some() {
                    return None;
                }
                view.gauge.angle?;
                let thing = match view.gauge.size {
                    Some(_) => Asked::Band,
                    None => Asked::Line,
                };
                return Some((thing, next_angle(view, mods)));
            }
            Some(Doing::Following) => Moving::Second,
            Some(Doing::Hanging) => Moving::Put,
            Some(Doing::Seeking) => return None,
            Some(Doing::Pressed { moving, .. }) => moving,
        };
        match moving {
            Moving::First | Moving::Second | Moving::Again => Some((Asked::Line, self.angle)),
            Moving::Line { .. } => Some((Asked::Line, held(view)?.angle)),
            Moving::Whole { taken } => Some((Asked::Whole { taken }, held(view)?.angle)),
            Moving::Put => {
                let angle = match self.first {
                    Some(_) => self.angle,
                    None => next_angle(view, mods),
                };
                Some((Asked::Band, angle))
            }
            Moving::Turn(_) | Moving::Ray => None,
        }
    }

    /// What a press at `at` would begin with the catch, and its angle on the page: the thing moved
    /// now ([`SizeGauge::asked`]); else, beside the held band at rest and by the order of
    /// [`SizeGauge::press`], a line of it taken by itself, or a new band off it, on the page. `None`
    /// where the press takes the band whole or turns it: the aim is its line as it stands.
    fn begins(&self, view: &Sight, at: [f64; 2], mods: Mods) -> Option<(Asked, f64)> {
        let moved = self.asked(view, mods);
        if moved.is_some() || self.current(view).is_some() {
            return moved;
        }
        let band = held(view)?;
        let set = view.gauge.size.is_some();
        match hit(view, &band, at, true) {
            Some(Hit::From | Hit::To) if !set => Some((Asked::Line, band.angle)),
            Some(_) => None,
            None => {
                view.user_point(at)?;
                view.gauge.angle?;
                let thing = if set { Asked::Band } else { Asked::Line };
                Some((thing, next_angle(view, mods)))
            }
        }
    }

    /// asks the catch for what a press at the event's point moves or begins
    /// ([`SizeGauge::begins`]) and keeps the answer, a catch or none; a press or a release at the
    /// kept answer's point and angle for the same thing asks nothing. With Primary held, or the
    /// switch off, nothing is asked and the answer kept is none.
    fn ask(&mut self, edge: &mut Edge<'_>, snap: bool, view: &Sight, e: &PointerEvent) {
        let at = [e.surface[0], e.surface[1]];
        let Some((asked, angle)) = self.begins(view, at, e.mods) else {
            return;
        };
        let Some(key) = SizeGauge::catch_key(view, at, angle, asked) else {
            return;
        };
        // A step under a pixel never leaves the catch: at the arrows' place all is free.
        let nudged = self.nudged.is_some_and(|kept| kept.at == at);
        if e.mods.primary || !snap || nudged {
            self.caught = Some(Caught { key, answer: None });
            return;
        }
        // Shift pressed or let go at rest brings no move: the kept answer is of another angle.
        let same = (self.caught).is_some_and(|kept| {
            kept.key.surface == at && kept.key.asked == asked && kept.key.angle == angle
        });
        if e.kind != PointerKind::Move && same {
            return;
        }
        let free = key.stands;
        let answer = match asked {
            Asked::Line => edge.at(free, angle).map(|place| (place, place)),
            Asked::Band => view
                .gauge
                .size
                .and_then(|mm| band_on(view, free, mm, angle))
                .and_then(|band| band_catch(edge, view, &band, free)),
            Asked::Whole { taken } => held(view).and_then(|band| {
                let size = gauged(view.device()?, &band).size;
                let by = [free[0] - taken[0], free[1] - taken[1]];
                let band = remade(view, &band, size, by)?;
                band_catch(edge, view, &band, free)
            }),
        };
        self.caught = Some(Caught { key, answer });
    }



    fn sign(&self, view: &Sight, color: [u8; 3]) -> Option<Vec<Mark>> {
        let (at, mods) = view.pointer_at()?;
        let (asked, angle) = self.asked(view, mods)?;
        let (_, foot) = self.placed(view, at, angle, asked)?;
        let at = view.area_point(foot?)?;
        Some(signs::sign(SnapKind::Line, at, Style::Color(color)))
    }
    fn idle(&mut self) {
        self.doing = None;
        self.first = None;
        self.angle = 0.0;
    }

    /// What is in progress, when it is of the gauge's epoch.
    fn current(&self, view: &Sight) -> Option<Doing> {
        self.doing.filter(|_| view.gauge.epoch == self.epoch)
    }

    /// What is in progress whose epoch is not the gauge's (an opening, a page change, another size
    /// since) ends.
    fn check_epoch(&mut self, view: Option<&Sight>) {
        if view.and_then(|view| self.current(view)).is_none() {
            self.idle();
        }
    }

    /// What is in progress with the pointer at `pointer`; with the pointer off the document, its
    /// first line alone.
    fn making(&self, view: &Sight, pointer: Option<([f64; 2], Mods)>) -> Option<Drawn> {
        let doing = self.current(view)?;
        let under = |angle: f64| pointer.and_then(|(at, _)| self.line(view, at, angle));
        let moving = match doing {
            Doing::Following => Moving::Second,
            Doing::Seeking => Moving::Ray,
            Doing::Hanging => Moving::Put,
            Doing::Pressed { moving, .. } => moving,
        };
        match moving {
            Moving::First | Moving::Second => {
                let (from, angle) = (self.first?, self.angle);
                Some(match under(angle) {
                    Some(to) => Drawn::Band(Band { from, to, angle }),
                    None => Drawn::Line(from, angle),
                })
            }
            Moving::Again => Some(Drawn::Line(under(self.angle).or(self.first)?, self.angle)),
            Moving::Line { to } => {
                let mut band = held(view)?;
                let under = under(band.angle);
                let line = if to { &mut band.to } else { &mut band.from };
                *line = under.unwrap_or(*line);
                Some(Drawn::Band(band))
            }
            Moving::Whole { taken } => {
                let band = held(view)?;
                let whole = Asked::Whole { taken };
                let ([x, y], _) = self.placed(view, pointer?.0, band.angle, whole)?;
                let by = [x - taken[0], y - taken[1]];
                let size = gauged(view.device()?, &band).size;
                Some(Drawn::Band(remade(view, &band, size, by)?))
            }
            Moving::Put => {
                let (at, mods) = pointer?;
                let angle = match self.first {
                    Some(_) => self.angle,
                    None => next_angle(view, mods),
                };
                Some(Drawn::Band(self.band(view, at, angle)?))
            }
            Moving::Turn(turn) => {
                let angle = view.angle_on_page(turn.last);
                Some(Drawn::Band(turned(view, &held(view)?, angle)?))
            }
            Moving::Ray => {
                let (at, mods) = pointer?;
                let (angle, foot) = self.ray(view, at, mods.shift)?;
                Some(Drawn::Ray(self.first?, angle, foot))
            }
        }
    }

    /// From the artwork, the line through the first click toward the pointer at `at`, Shift by steps
    /// of 45 as seen: its angle on the page and the pointer's point of it on the surface; `None`
    /// within [`CLICK`] of the first click, which gives no direction.
    fn ray(&self, view: &Sight, at: [f64; 2], shift: bool) -> Option<(f64, [f64; 2])> {
        let first = self.first?;
        let p = view.area_point(view.shown_point(first.at.x, first.at.y)?)?;
        let by = [at[0] - p[0], at[1] - p[1]];
        if by[0].hypot(by[1]) <= CLICK {
            return None;
        }
        let free = rest(angle_of(by));
        let seen = if shift { by_45(free) } else { free };
        let foot = put(at, seen, along(p, seen));
        Some((view.angle_on_page(seen), foot))
    }

    /// A move while the handle turns the band: [`Turn::follow`].
    fn follow(&mut self, view: &Sight, at: [f64; 2], shift: bool) {
        let band = held(view).filter(|_| view.gauge.epoch == self.epoch);
        if let (Some(Doing::Pressed { moving, .. }), Some(band)) = (&mut self.doing, band)
            && let Moving::Turn(turn) = moving
        {
            turn.follow(view, &band, at, shift);
        }
    }

    /// The band whose handle is drawn: the held one, at rest or dragged.
    fn ringed(&self, view: &Sight) -> Option<Band> {
        match self.current(view) {
            None => held(view),
            Some(Doing::Pressed {
                moving: Moving::Line { .. } | Moving::Whole { .. } | Moving::Turn(_),
                ..
            }) => match self.making(view, view.pointer_at())? {
                Drawn::Band(band) => Some(band),
                _ => None,
            },
            _ => None,
        }
    }

    /// What the tool draws now: what is in progress, else the held band, else what hangs on the
    /// pointer, a line or a band of the size in effect.
    fn drawn(&self, view: &Sight) -> Option<Drawn> {
        let pointer = view.pointer_at();
        if self.current(view).is_some() {
            return self.making(view, pointer);
        }
        if let Some(band) = held(view) {
            return Some(Drawn::Band(band));
        }
        // from the artwork nothing before the first click.
        view.gauge.angle?;
        let (at, mods) = pointer?;
        let angle = next_angle(view, mods);
        if view.gauge.size.is_some() {
            return self.band(view, at, angle).map(Drawn::Band);
        }
        Some(Drawn::Line(self.line(view, at, angle)?, angle))
    }

    /// What a press or the release here would put, the line's
    /// point at the pointer's place along it, and the line's angle on the page; from the artwork
    /// before a direction is given, a point.
    fn aimed(&self, view: &Sight) -> Option<(PagePoint, Option<f64>)> {
        let pointer = view.pointer_at()?;
        let (at, mods) = pointer;
        let of = |band: &Band, line: &GaugeLine| {
            Some((on_line(view, line, band.angle, at)?, Some(band.angle)))
        };
        let moving = match self.current(view) {
            Some(Doing::Pressed { moving, .. }) => moving,
            Some(Doing::Following) => Moving::Second,
            Some(Doing::Seeking) => Moving::Ray,
            Some(Doing::Hanging) => Moving::Put,
            None => {
                let set = view.gauge.size.is_some();
                let band = held(view);
                let hit = band.and_then(|band| hit(view, &band, at, true));
                return match (band, hit) {
                    (Some(band), Some(Hit::From | Hit::To)) if !set => {
                        Some((self.line(view, at, band.angle)?.at, Some(band.angle)))
                    }
                    (Some(band), Some(_)) => of(&band, &nearer(view, &band, stands(view, at)?)?),
                    _ => {
                        view.user_point(at)?;
                        if view.gauge.angle.is_none() {
                            return Some((line_at(view, at)?.at, None));
                        }
                        let angle = next_angle(view, mods);
                        if set {
                            let band = self.band(view, at, angle)?;
                            return of(&band, &band.to);
                        }
                        Some((self.line(view, at, angle)?.at, Some(angle)))
                    }
                };
            }
        };
        let made = self.making(view, Some(pointer));
        if moving == Moving::Ray && made.is_none() {
            return Some((line_at(view, at)?.at, None));
        }
        match (moving, made?) {
            (Moving::First | Moving::Second | Moving::Again, _) => {
                Some((self.line(view, at, self.angle)?.at, Some(self.angle)))
            }
            (Moving::Ray, Drawn::Ray(_, angle, foot)) => {
                Some((view.page_of(view.page_point(foot)?)?, Some(angle)))
            }
            (Moving::Line { .. }, Drawn::Band(band)) => {
                Some((self.line(view, at, band.angle)?.at, Some(band.angle)))
            }
            (Moving::Turn(_), Drawn::Band(band)) => {
                of(&band, &nearer(view, &band, stands(view, at)?)?)
            }
            (Moving::Whole { taken }, Drawn::Band(band)) => {
                let stood = held(view)?;
                let line = nearer(view, &stood, taken)?;
                of(
                    &band,
                    if line == stood.from {
                        &band.from
                    } else {
                        &band.to
                    },
                )
            }
            (Moving::Put, Drawn::Band(band)) => of(&band, &band.to),
            _ => None,
        }
    }

    /// A press with nothing in progress: what of the held band it takes; else, by the
    /// primary button on the page, a new band's first line, or the band of the size in effect.
    fn press(&mut self, view: &Sight, e: &PointerEvent, right: bool) -> Reply {
        let at = [e.surface[0], e.surface[1]];
        let set = view.gauge.size.is_some();
        let taken = stands(view, at).map(|taken| Moving::Whole { taken });
        let band = held(view);
        let moving = match band.and_then(|band| hit(view, &band, at, true)) {
            Some(Hit::Handle) => band
                .and_then(|band| Turn::new(view, &band, at))
                .map(Moving::Turn),
            Some(Hit::From) if !set => Some(Moving::Line { to: false }),
            Some(Hit::To) if !set => Some(Moving::Line { to: true }),
            Some(_) => taken,
            None if right || e.page.is_none() => None,
            None if view.gauge.angle.is_none() => Some(Moving::Ray),
            None if set => Some(Moving::Put),
            None => Some(Moving::First),
        };
        let Some(moving) = moving else {
            return Reply::Ignored;
        };
        self.idle();
        if moving == Moving::First {
            self.angle = next_angle(view, e.mods);
            self.first = self.line(view, at, self.angle);
        }
        if moving == Moving::Ray {
            let near = self.near(view, at, None);
            self.first = line_at(view, at).map(|line| GaugeLine { near, ..line });
        }
        self.epoch = view.gauge.epoch;
        self.doing = Some(Doing::Pressed {
            press: at,
            moving,
            right,
        });
        Reply::Handled
    }

    /// How far `other`, a line put by the pointer, is from the first line of a band in progress,
    /// across it on the surface.
    fn off_first(&self, view: &Sight, other: Option<GaugeLine>) -> Option<f64> {
        let seen = view.angle_seen(self.angle);
        let first = surface_place(view, &self.first?, seen)?;
        let other = surface_place(view, &other?, seen)?;
        Some((other - first).abs())
    }

    /// The release of the button that made Pressed.
    fn release(
        &mut self,
        view: &Sight,
        press: [f64; 2],
        moving: Moving,
        e: &PointerEvent,
    ) -> Reply {
        let at = [e.surface[0], e.surface[1]];
        let click = self.click((at[0] - press[0]).hypot(at[1] - press[1]), at);
        self.follow(view, at, e.mods.shift);
        match moving {
            // From the artwork: a release away from the first click gives the angle and the first
            // line; then the other line follows, or the band of the size in effect hangs.
            Moving::Ray => {
                self.doing = Some(match self.ray(view, at, e.mods.shift) {
                    None => Doing::Seeking,
                    Some((angle, _)) => {
                        self.angle = angle;
                        match view.gauge.size {
                            Some(_) => Doing::Hanging,
                            None => Doing::Following,
                        }
                    }
                });
                return Reply::Handled;
            }
            // A click, or the second one on the first line: no band of nought.
            Moving::First | Moving::Second
                if (self.off_first(view, self.line(view, at, self.angle)))
                    .is_none_or(|off| self.click(off, at)) =>
            {
                self.doing = Some(Doing::Following);
                return Reply::Handled;
            }
            Moving::Again => {
                if !click {
                    self.first = self.line(view, at, self.angle).or(self.first);
                }
                self.doing = Some(Doing::Following);
                return Reply::Handled;
            }
            Moving::Line { .. } | Moving::Whole { .. } | Moving::Turn(_) if click => {
                self.idle();
                return Reply::Handled;
            }
            _ => {}
        }

        let next = match moving {
            Moving::Turn(_) => true,
            Moving::First | Moving::Second | Moving::Put => view.gauge.angle.is_none(),
            _ => false,
        };
        let made = self.making(view, Some((at, e.mods)));
        self.idle();
        match made {
            Some(Drawn::Band(band)) => Reply::Run(held_by(&band, next)),
            _ => Reply::Handled,
        }
    }
}

/// The next band's angle on the page: the one in effect, turned by 90 as seen while Shift is held;
/// level where none is.
fn next_angle(view: &Sight, mods: Mods) -> f64 {
    let seen = view.gauge.angle.unwrap_or_default();
    let seen = if mods.shift { rest(seen + 90.0) } else { seen };
    view.angle_on_page(seen)
}

/// The nearest multiple of 45 to an angle as seen, by [`rest`].
fn by_45(seen: f64) -> f64 {
    rest((seen / 45.0).round() * 45.0)
}

/// `gauge.set` of a band; with `next`, its angle comes into effect.
fn held_by(band: &Band, next: bool) -> Invocation {
    let (from, to) = (&band.from, &band.to);
    let mut settings = json!({
            "page": from.at.page,
            "from_x": from.at.x,
            "from_y": from.at.y,
            "to_x": to.at.x,
            "to_y": to.at.y,
            "angle": band.angle,
            "from_near": from.near,
            "to_near": to.near,
    });
    if next && let Some(settings) = settings.as_object_mut() {
        settings.insert("next".to_string(), json!(true));
    }
    run(GAUGE_SET, settings)
}

/// The size in effect `set`, mm, where a held band of `points` shown points is of it.
pub(crate) fn size_held(set: Option<f64>, points: f64) -> Option<f64> {
    set.filter(|set| same(Some(*set), Some(points * MM_PER_POINT)))
}

/// The label's lines: the size, with its ± where that is not nought as shown; under it the name a size
/// in effect has in the list: the rule's, where one is; last, under an inch and with the estimate on,
/// the type size it stands for ([`type_size`]).
fn label_lines(kept: &Kept, view: &Sight, band: &Band) -> Vec<Text> {
    let Some(device) = view.device() else {
        return Vec::new();
    };
    let Gauged { size, near, .. } = gauged(device, band);
    let (unit, angle) = (view.units(), view.angle_seen(band.angle));
    let (seen, slanted) = (angle == 90.0, angle != 0.0 && angle != 90.0);
    let (d, e) = (length(size, unit), length(near, unit));
    let mm = size * MM_PER_POINT;
    // A slanted band's angle, under its size.
    let tilt = slanted.then(|| {
        let a = angle_text(angle, false);
        message("tape-angle", vec![("a", a)])
    });
    let in_effect = size_held(view.gauge.size, size);
    let typed = kept
        .estimate
        .then(|| type_size(size, in_effect.and(view.gauge.rule.as_deref())))
        .flatten();
    if e != length(0.0, unit) {
        let id = match (slanted, seen) {
            (true, _) => "gauge-slant-near",
            (false, true) => "gauge-width-near",
            (false, false) => "gauge-height-near",
        };
        let size = in_unit(id, unit, vec![("d", d), ("e", e)]);
        return std::iter::once(size).chain(tilt).chain(typed).collect();
    }
    let (size, name) = match (in_effect, view.gauge.rule.as_deref()) {
        (Some(_), Some(rule)) if !slanted => {
            (rule_sized(seen, rule.size, unit), Some(rule.name.clone()))
        }
        (Some(_), Some(rule)) => (
            in_unit("gauge-slant", unit, vec![("d", d)]),
            Some(rule.name.clone()),
        ),
        (in_effect, _) => {
            let own = in_effect.and_then(|mm| known(&kept.sizes, angle, mm));
            let name = own.filter(|(_, one)| !one.name.is_empty());
            let name = name.map(|(_, one)| Text::Plain(one.name.clone()));
            let size = match slanted {
                true => in_unit("gauge-slant", unit, vec![("d", d)]),
                false => sized(angle, mm, unit),
            };
            (size, name)
        }
    };
    std::iter::once(size)
        .chain(tilt)
        .chain(name)
        .chain(typed)
        .collect()
}

/// the type size a band of `size` shown points stands for, as a
/// capital's height and as a small x's in a common sans serif, one decimal; under `rule`, what is
/// read of it ([`Estimate`]). None for a band of an inch or more.
fn type_size(size: f64, rule: Option<&GivenSize>) -> Option<Text> {
    if size >= TYPE_BELOW {
        return None;
    }
    let x = format!("{:.1}", size / X_SHARE);
    match rule.map_or(Estimate::Both, |rule| rule.estimate) {
        Estimate::None => None,
        Estimate::SmallX => Some(message("gauge-type-x", vec![("x", x)])),
        Estimate::Both => {
            let c = format!("{:.1}", size / CAPITAL_SHARE);
            Some(message("gauge-type-both", vec![("c", c), ("x", x)]))
        }
    }
}

/// The label's anchor and the point it stands away from, on the surface: at the second line where
/// it was put, moved into the view when that place is scrolled out while the band is in sight; away
/// from the first line.
fn label_place(view: &Sight, band: &Band) -> Option<([f64; 2], [f64; 2])> {
    let seen = view.angle_seen(band.angle);
    let from = surface_place(view, &band.from, seen)?;
    let at = view.area_point(view.shown_point(band.to.at.x, band.to.at.y)?)?;
    let to = along(at, seen);
    let area = view.area();
    // The last whole pixel: an anchor on the far edge is out of the area.
    let room = [area.width - 1.0, area.height - 1.0].map(|side| side.max(0.0));
    let [low, high] = extent([0.0, 0.0, room[0], room[1]], seen);
    let sight = from.min(to) <= high && from.max(to) >= low;
    let into = |v: f64, most: f64| v.max(0.0).min(most);
    let clamped = [into(at[0], room[0]), into(at[1], room[1])];
    // A slanted line's point nearest to where it was put, inside the area, where it meets it.
    let at = match seen {
        0.0 | 90.0 => clamped,
        _ => cut_line([0.0, 0.0, room[0], room[1]], at, seen).unwrap_or(clamped),
    };
    let at = if sight { at } else { put(at, seen, to) };
    Some((at, put(at, seen, along(at, seen) - (to - from))))
}

/// The marks of what the tool draws: the lines in the page's space, so that they stand on the
/// picture's pixels, the label on the surface.
fn marks(kept: &Kept, view: &Sight, drawn: &Drawn, out: &mut Vec<Mark>) {
    let (from, to, angle) = match drawn {
        Drawn::Line(line, angle) | Drawn::Ray(line, angle, _) => (line.at, None, *angle),
        Drawn::Band(band) => (band.from.at, Some(band.to.at), band.angle),
    };
    out.push(Mark {
        space: Space::Page(from.page),
        shape: Shape::Band {
            from: [from.x, from.y],
            to: to.map(|to| [to.x, to.y]),
            angle: view.angle_seen(angle),
            fading: u8::try_from(kept.look.fading).unwrap_or(100),
        },
        style: Style::Color(kept.look.color),
    });
    if let Drawn::Band(band) = drawn
        && let Some((at, from)) = label_place(view, band)
    {
        out.push(Mark {
            space: Space::Surface,
            shape: Shape::Label {
                at,
                from,
                lines: label_lines(kept, view, band),
            },
            style: Style::Measure,
        });
    }
    // From the artwork: the angle beside the line, at the pointer's point of it, away from the first
    // click.
    if let Drawn::Ray(line, angle, at) = drawn
        && let Some(from) = view.shown_point(line.at.x, line.at.y)
        && let Some(from) = view.area_point(from)
    {
        let a = angle_text(view.angle_seen(*angle), false);
        out.push(Mark {
            space: Space::Surface,
            shape: Shape::Label {
                at: *at,
                from,
                lines: vec![message("tape-angle", vec![("a", a)])],
            },
            style: Style::Measure,
        });
    }
}

/// What stands beside the size's field and on the plate under the bar, by
/// the held band and the size in effect alone: nothing of a band in progress. `hint` stands on the
/// plate with nothing to say of either.
fn changing(
    kept: &[KeptSize],
    unit: Unit,
    view: Option<&Sight>,
    state: &GaugeState,
    hint: Text,
) -> (Option<Content>, Vec<Content>) {
    let hint = vec![Content::Label(hint)];
    // Save, a star, its label the whole text.
    let keep = |mm: f64, settings: serde_json::Value| Content::Press {
        icon: Icon(STAR_ICON.to_string()),
        label: in_unit("gauge-keep", unit, vec![("d", shown(mm, unit))]),
        run: run(GAUGE_KEEP, settings),
        on: false,
        enabled: kept.len() < KEPT,
    };
    let Some(mm) = state.size else {
        let size = view.and_then(|view| {
            let band = held(view)?;
            let mm = as_shown(gauged(view.device()?, &band).size, unit)?;
            let seen = view.angle_seen(band.angle);
            (in_range(mm) && known(kept, seen, mm).is_none()).then_some(mm)
        });
        return match size {
            Some(mm) => (Some(keep(mm, json!({}))), Vec::new()),
            None => (None, hint),
        };
    };
    // With no angle in effect, none is larger.
    let larger = view.zip(state.angle).is_some_and(|(view, seen)| {
        let angle = view.angle_on_page(seen);
        view.stage().is_some() && on_stage(view, mm / MM_PER_POINT, 0.0, angle).is_none()
    });
    let larger = larger.then(|| Content::Label(key("gauge-larger")));
    if let Some(rule) = &state.rule {
        let beside = larger.unwrap_or_else(|| Content::Label(rule.measured.clone()));
        return (Some(beside), rule.about.clone());
    }
    match known(kept, state.angle.unwrap_or_default(), mm) {
        Some((place, one)) => {
            let entry = |label: &str, value: &str, command: &str, name: &str, holds: Holds| {
                let run = run(command, json!({ "place": place }));
                Content::from(kinds::Entry {
                    value: Text::Plain(value.to_string()),
                    holds,
                    ..kinds::Entry::new(key(label), Takes::Words, name, run)
                })
            };
            let name = entry("gauge-name", &one.name, GAUGE_NAME, "name", Holds::Short);
            let note = entry("gauge-note", &one.note, GAUGE_NOTE, "note", Holds::Long);
            let remove = Content::Button {
                label: key("gauge-remove"),
                run: run(GAUGE_DROP, json!({ "place": place })),
                enabled: true,
                tip: None,
            };
            (Some(larger.unwrap_or(name)), vec![note, remove])
        }
        None => {
            let angle = state
                .angle
                .map_or_else(|| json!({}), |angle| json!({ "angle": angle }));
            let beside = larger.unwrap_or_else(|| keep(mm, angle));
            (Some(beside), Vec::new())
        }
    }
}

/// The gauge's menu, opened by the band's right
/// click: Save where the bar's star stands enabled, running what it runs; the two switches, checked
/// as they are; the reset. The gauge's color and Fading are set in its bar alone.
/// A separator stands only between two groups that are present.
pub(crate) fn menu(
    kept: &Kept,
    unit: Unit,
    view: Option<&Sight>,
    state: &GaugeState,
) -> Vec<MenuEntry> {
    let (beside, _) = changing(&kept.sizes, unit, view, state, key("gauge-hint"));
    let save = beside.and_then(|beside| match beside {
        Content::Press {
            icon,
            label,
            run,
            enabled: true,
            ..
        } if icon.0 == STAR_ICON && run.id == GAUGE_KEEP => Some(MenuEntry::Run {
            label,
            run,
            checked: None,
            swatch: None,
        }),
        _ => None,
    });
    let switch = |id: &str, on: bool| MenuEntry::Run {
        label: command_title(id),
        run: run(id, json!({ "on": !on })),
        checked: Some(on),
        swatch: None,
    };
    let switches = vec![
        switch(GAUGE_SNAP, kept.snap),
        switch(GAUGE_ESTIMATE, kept.estimate),
    ];
    let reset = vec![MenuEntry::Run {
        label: command_title(GAUGE_RESET),
        run: run(GAUGE_RESET, json!({})),
        checked: None,
        swatch: None,
    }];
    let groups = [save.into_iter().collect::<Vec<_>>(), switches, reset];
    let mut entries = Vec::new();
    for group in groups.into_iter().filter(|group| !group.is_empty()) {
        if !entries.is_empty() {
            entries.push(MenuEntry::Separator);
        }
        entries.extend(group);
    }
    entries
}

/// The menu of the held band and the band's box on the surface, for the menu key; none with
/// no band held on the page shown.
pub(crate) fn band_menu(kept: &Kept, view: &Sight) -> Option<ThingMenu> {
    let of = band_box(view, &held(view)?)?;
    let entries = menu(kept, view.units(), Some(view), &view.gauge);
    Some(ThingMenu { entries, of })
}

/// The box on the surface of the part of a band that lies on the stage: left, top, right, bottom.
fn band_box(view: &Sight, band: &Band) -> Option<[f64; 4]> {
    let (device, [left, top, right, bottom]) = view.frame()?;
    let [from, to] = places(device, band);
    let mut part = vec![[left, top], [right, top], [right, bottom], [left, bottom]];
    // The stage cut by each line of the band, on the band's side.
    for (line, side) in [(from.min(to), 1.0), (from.max(to), -1.0)] {
        let off = |at: [f64; 2]| side * (along(at, band.angle) - line);
        let ends = part.iter().zip(part.iter().cycle().skip(1));
        let kept = ends.flat_map(|(&a, &b)| {
            let (here, next) = (off(a), off(b));
            let crossed = (here < 0.0) != (next < 0.0);
            let by = here / (here - next);
            let cut = [a[0] + (b[0] - a[0]) * by, a[1] + (b[1] - a[1]) * by];
            [(here >= 0.0).then_some(a), crossed.then_some(cut)]
        });
        part = kept.flatten().collect();
    }
    let mut points = part.into_iter().filter_map(|at| view.area_point(at));
    let [x, y] = points.next()?;
    Some(points.fold([x, y, x, y], |[x0, y0, x1, y1], [x, y]| {
        [x0.min(x), y0.min(y), x1.max(x), y1.max(y)]
    }))
}

impl SizeGauge {
    pub(crate) fn aim(&self, view: Option<&Sight>) -> Aim {
        let at = view.and_then(|view| Some((view, self.aimed(view)?)));
        at.map_or(Aim::Away, |(view, (point, angle))| Aim::At {
            point,
            line: angle.map(|angle| view.angle_seen(angle)),
        })
    }

    /// Over a line a press would drag the edge's pointer, where the whole band would be taken the
    /// move pointer, over the handle the open hand and while it turns the closed one,
    /// elsewhere the cross.
    pub(crate) fn shape(&self, view: Option<&Sight>) -> PointerShape {
        let Some(view) = view else {
            return PointerShape::Cross;
        };
        // the pointer names the line as seen.
        let edge = |angle: f64| match view.angle_seen(angle) {
            seen if seen <= 22.5 || seen >= 157.5 => PointerShape::EdgeLevel,
            seen if seen < 67.5 => PointerShape::EdgeRising,
            seen if seen <= 112.5 => PointerShape::EdgeUpright,
            _ => PointerShape::EdgeFalling,
        };
        let Some((at, _)) = view.pointer_at() else {
            return PointerShape::Cross;
        };
        let band = held(view);
        let taken = match self.current(view) {
            Some(Doing::Pressed {
                moving: Moving::Turn(_),
                ..
            }) => return PointerShape::HandClosed,
            Some(Doing::Pressed { moving, .. }) => Some(moving),
            Some(Doing::Following) => (self.off_first(view, line_at(view, at)))
                .filter(|off| *off <= REACH)
                .map(|_| Moving::Again),
            Some(Doing::Seeking | Doing::Hanging) => None,
            None => match band.and_then(|band| hit(view, &band, at, true)) {
                Some(Hit::Handle) => return PointerShape::Hand,
                Some(Hit::From | Hit::To) if view.gauge.size.is_none() => {
                    Some(Moving::Line { to: true })
                }
                Some(_) => Some(Moving::Put),
                None => None,
            },
        };
        match (taken, band) {
            (Some(Moving::Whole { .. } | Moving::Put), _) => PointerShape::Move,
            (Some(Moving::Line { .. }), Some(band)) => edge(band.angle),
            (Some(Moving::Again), _) => edge(self.angle),
            _ => PointerShape::Cross,
        }
    }

    /// Whether a press at the pointer is the gauge's, whatever else lies there: over a line or the
    /// handle of the held band, and at every place while something is in progress. The band's inside,
    /// which a press would carry, yields: it goes across the whole page.
    pub(crate) fn claims(&self, view: Option<&Sight>) -> bool {
        let Some(view) = view else {
            return false;
        };
        let under = |band: Band| hit(view, &band, view.pointer_at()?.0, true);
        self.current(view).is_some()
            || (held(view).and_then(under)).is_some_and(|hit| hit != Hit::Inside)
    }

    pub(crate) fn pointer(
        &mut self,
        edge: &mut Edge<'_>,
        (kept, unit): (&Kept, Unit),
        view: Option<&Sight>,
        e: &PointerEvent,
    ) -> Reply {
        self.check_epoch(view);
        // An event of the pointer elsewhere forgets the arrows' place.
        if (self.nudged).is_some_and(|kept| kept.at != [e.surface[0], e.surface[1]]) {
            self.nudged = None;
        }
        // A button ends the arrows' hold on the aim alone.
        if let Some(kept) = &mut self.nudged
            && matches!(e.kind, PointerKind::Down | PointerKind::Up)
        {
            kept.alone = false;
        }
        // a move and a release ask before they act, a press after it, for what it takes.
        if let Some(view) = view
            && matches!(e.kind, PointerKind::Move | PointerKind::Up)
        {
            self.ask(edge, kept.snap, view, e);
        }
        let at = [e.surface[0], e.surface[1]];
        let primary = e.button == Some(PointerButton::Primary);
        let secondary = e.button == Some(PointerButton::Secondary);
        let reply = match e.kind {
            // A wheel is View's (it scrolls).
            PointerKind::Wheel { .. } => Reply::Ignored,
            PointerKind::Nudge { dx, dy, takes } => self.nudge(view, e, (dx, dy, takes)),
            PointerKind::Down if primary => match (self.doing, view) {
                (Some(doing @ (Doing::Following | Doing::Hanging)), _) => {
                    let moving = match doing {
                        Doing::Hanging => Moving::Put,
                        _ => Moving::Second,
                    };
                    self.doing = Some(Doing::Pressed {
                        press: at,
                        moving,
                        right: false,
                    });
                    Reply::Handled
                }
                // From the artwork, the second click: within [`CLICK`] of the first nothing.
                (Some(Doing::Seeking), Some(view)) => {
                    if self.ray(view, at, e.mods.shift).is_some() {
                        self.doing = Some(Doing::Pressed {
                            press: at,
                            moving: Moving::Ray,
                            right: false,
                        });
                    }
                    Reply::Handled
                }
                (None, Some(view)) => self.press(view, e, false),
                _ => Reply::Ignored,
            },
            // As the tape's: a right press on a line or in the band takes it, on the first line of a
            // band in progress that line; elsewhere it ends what is in progress, and with nothing in
            // progress the surface's own behavior runs.
            PointerKind::Down if secondary => match (self.doing, view) {
                (Some(Doing::Following), Some(view))
                    if (self.off_first(view, line_at(view, at)))
                        .is_some_and(|off| off <= REACH) =>
                {
                    self.doing = Some(Doing::Pressed {
                        press: at,
                        moving: Moving::Again,
                        right: true,
                    });
                    Reply::Handled
                }
                (Some(_), _) => {
                    self.idle();
                    Reply::Handled
                }
                (None, Some(view)) => self.press(view, e, true),
                (None, None) => Reply::Ignored,
            },
            PointerKind::Move if self.doing.is_some() => {
                if let Some(view) = view {
                    self.follow(view, at, e.mods.shift);
                }
                Reply::Handled
            }
            // A press left by the pointer (the focus lost, a release lost) ends with no command.
            PointerKind::Leave if matches!(self.doing, Some(Doing::Pressed { .. })) => {
                self.idle();
                Reply::Handled
            }
            PointerKind::Up if primary || secondary => match (self.doing, view) {
                // a right click on the held band, the release
                // within [`CLICK`] of the press, opens the gauge's menu; the band is unchanged.
                (
                    Some(Doing::Pressed {
                        press,
                        moving: Moving::Line { .. } | Moving::Whole { .. } | Moving::Turn(_),
                        right: true,
                    }),
                    Some(view),
                ) if secondary && self.click((at[0] - press[0]).hypot(at[1] - press[1]), at) => {
                    self.idle();
                    Reply::Menu(menu(kept, unit, Some(view), &view.gauge))
                }
                (
                    Some(Doing::Pressed {
                        press,
                        moving,
                        right,
                    }),
                    Some(view),
                ) if right == secondary => self.release(view, press, moving, e),
                _ => Reply::Ignored,
            },
            _ => Reply::Ignored,
        };
        if e.kind == PointerKind::Down
            && let Some(view) = view
        {
            self.ask(edge, kept.snap, view, e);
            // The first line where the lone line stood: put after the press's own answer.
            if let Some(Doing::Pressed {
                moving: Moving::First,
                ..
            }) = self.doing
            {
                self.first = self.line(view, at, self.angle);
            }
        }
        reply
    }

    pub(crate) fn key(&mut self, view: Option<&Sight>, held: bool, e: &KeyEvent) -> Reply {
        if e.key != "Escape" {
            return Reply::Ignored;
        }
        self.check_epoch(view);
        if self.doing.is_some() {
            self.idle();
            return Reply::Handled;
        }
        let plain = !(e.mods.primary || e.mods.alt || e.mods.shift || e.mods.control);
        if plain && view.is_some() && held {
            Reply::Run(run(GAUGE_CLEAR, json!({})))
        } else {
            Reply::Ignored
        }
    }

    /// Picked: [`SizeGauge::drawn`]. Set aside under another tool: only the first line of a band in
    /// progress.
    pub(crate) fn overlay(&self, kept: &Kept, view: &Sight, aside: bool, out: &mut Vec<Mark>) {
        let drawn = if aside {
            // From the artwork no first line stands before the angle is given.
            let ray = matches!(
                self.current(view),
                Some(
                    Doing::Seeking
                        | Doing::Pressed {
                            moving: Moving::Ray,
                            ..
                        }
                )
            );
            let first = self.first.filter(|_| self.current(view).is_some() && !ray);
            first.map(|first| Drawn::Line(first, self.angle))
        } else {
            self.drawn(view)
        };
        if let Some(drawn) = drawn {
            marks(kept, view, &drawn, out);
        }
        // a line that stands on an edge.
        let sign = (!aside).then(|| self.sign(view, kept.look.color));
        out.extend(sign.flatten().into_iter().flatten());
        // The handle, over the band's strokes.
        let ring = (!aside).then(|| self.ringed(view)).flatten();
        if let Some(at) = ring.and_then(|band| handle(view, &band)) {
            out.push(Mark {
                space: Space::Surface,
                shape: Shape::Ring { at },
                style: Style::Color(kept.look.color),
            });
        }
    }






    pub(crate) fn options(
        &self,
        (kept, state, unit): (&Kept, &GaugeState, Unit),
        tables: &[SizeTable],
        view: Option<&Sight>,
        hint: &mut dyn FnMut(&str) -> Text,
    ) -> Option<Content> {
        // the direction's button on at Height and at Width, its icon and its click
        // the direction in effect and the other one; at any other angle, or none, Height and off.
        let (icon, label, angle, on) = match state.angle {
            Some(0.0) => (GAUGE_ICON, "gauge-direction-height", 90.0, true),
            Some(90.0) => (WIDTH_ICON, "gauge-direction-width", 0.0, true),
            _ => (GAUGE_ICON, "gauge-height", 0.0, false),
        };
        let direction = Content::Press {
            icon: Icon(icon.to_string()),
            label: key(label),
            run: run(GAUGE_SHOW, json!({ "angle": angle })),
            on,
            enabled: true,
        };
        // Pressed, also while on, it empties the field of degrees.
        let angled = Content::Press {
            icon: Icon(ANGLE_ICON.to_string()),
            label: key("gauge-angle"),
            run: run(GAUGE_SHOW, json!({ "take": true })),
            on: !on,
            enabled: true,
        };
        // the angle in effect as seen, empty with none.
        let empty = run(GAUGE_SHOW, json!({ "take": true }));
        let asked = run(GAUGE_SHOW, json!({}));
        let degrees = kinds::Entry {
            value: state.angle.map_or_else(
                || Text::Plain(String::new()),
                |angle| {
                    let value = angle_text(angle, false);
                    Text::message("number-degrees", vec![("value", value)])
                },
            ),
            ..kinds::Entry::new(key("gauge-degrees"), Takes::Angle { empty }, "angle", asked)
        };
        let asked = run(GAUGE_SHOW, json!({ "unit": Units::from(unit) }));
        let size = kinds::Entry {
            list: key("gauge-sizes"),
            value: match (&state.rule, state.size) {
                (Some(rule), _) => rule_value(rule.size, unit),
                (None, Some(mm)) => in_unit("gauge-size", unit, vec![("d", shown(mm, unit))]),
                (None, None) => key("gauge-free"),
            },
            rows: rows(&kept.sizes, state, unit),
            tabs: given_tabs(tables, state, unit),
            ..kinds::Entry::new(key("gauge-size"), Takes::Length { unit }, "size", asked)
        };
        let hint_key = match (state.angle, state.held) {
            (None, None) => "gauge-hint-angle",
            _ => "gauge-hint",
        };
        let (beside, under) = changing(&kept.sizes, unit, view, state, hint(hint_key));
        // the snap's switch and the estimate's after what stands
        // beside the field, so the size's field keeps its place on the first row; the estimate
        // takes its short form first.
        let on = kept.snap;
        let snap = Content::Toggle {
            label: key("gauge-snap"),
            on,
            run: run(GAUGE_SNAP, json!({ "on": !on })),
            enabled: true,
        };
        let on = kept.estimate;
        let estimate = Content::Toggle {
            label: key("gauge-estimate"),
            on,
            run: run(GAUGE_ESTIMATE, json!({ "on": !on })),
            enabled: true,
        };
        // the look line last of the needed items, so it takes its short form
        // before a checkbox goes bare.
        let look = look_line(kept.look, GAUGE_COLOR, GAUGE_FADING);
        let needed = [direction, angled, degrees.into(), size.into()]
            .into_iter()
            .chain(beside)
            .chain([snap, estimate, look])
            .collect();
        let bar = kinds::Bar {
            needed,
            more: under,
            ..Default::default()
        };
        Some(bar.into())
    }

    /// The box over live text: with the gauge in hand,
    /// nothing in progress and no band of a set size hanging on the pointer, the font and the size
    /// of the run under the pointer (View's `Query::Letter`), beside the run's box; under them the
    /// heights of its letters ([`height_rows`]). The size is in points whatever the unit in effect:
    /// type is sized in points.
    pub(crate) fn popup(
        &self,
        view: &Sight,
        letter: &mut dyn FnMut([f64; 2]) -> Option<Letter>,
    ) -> Option<Popup> {
        let (at, _) = view.pointer_at()?;
        if self.current(view).is_some() {
            return None;
        }
        // With a set size and nothing held, `drawn` hangs the band at the pointer with its label.
        if held(view).is_none() && matches!(self.drawn(view), Some(Drawn::Band(_))) {
            return None;
        }
        let letter = letter(stands(view, at)?)?;
        let heights = height_rows(&letter, view.units());
        let Letter {
            size,
            font,
            embedded,
            target,
            ..
        } = letter;
        let size = length(size, Unit::Points);
        let id = match embedded {
            true => "gauge-letter",
            false => "gauge-letter-loose",
        };
        // `$font` stands first in every language: a font without a name is its own text before
        // the message with `$font` empty.
        let text = match font.is_empty() {
            true => Text::Join(vec![
                key("gauge-font-unnamed"),
                message(id, vec![("font", String::new()), ("size", size)]),
            ]),
            false => message(id, vec![("font", font), ("size", size)]),
        };
        let rows = [letter_row(text)].into_iter().chain(heights).collect();
        Some(Popup::short(Content::List(rows), target))
    }
}

/// A row of the box over live text.
fn letter_row(text: Text) -> Content {
    kinds::Row {
        items: vec![Content::Label(text)],
        ..Default::default()
    }
    .into()
}

/// A row for each height of the letters there is, the x-height first, in the unit in effect, as the
/// rules that set a least height give it.
fn height_rows(letter: &Letter, unit: Unit) -> Vec<Content> {
    let heights = [
        ("gauge-x-height", letter.x_height),
        ("gauge-cap-height", letter.cap_height),
    ];
    let rows = heights.into_iter().filter_map(|(id, height)| {
        let text = in_unit(id, unit, vec![("d", length(height?, unit))]);
        Some(letter_row(text))
    });
    rows.collect()
}
