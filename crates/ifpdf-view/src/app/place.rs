//! Where a window stands, kept and put back. On macOS the system counts places in points, one
//! space for all displays, and winit gives a place times one display's scale: a window's by the
//! scale of its own display, a display's corner and size by that display's. So
//! a place goes back to the system in points there, and in physical pixels elsewhere. There the
//! system may also move a window just put by itself, so its place is [`Held`] for a moment. A new
//! document window's size and place beside the front one: [`beside`]. The windows of Window ›
//! Arrange: which take part, [`taking`], the cells they share the display by, [`tiled`], and
//! which stands in which, [`seated`]. The displays under a window, [`under`], and the parts of it that
//! have each the colors of one: [`parts`].

use std::sync::Arc;
use std::time::{Duration, Instant};

use ifpdf_view_commands::reopen::WindowPlace;
use ifpdf_view_drawing::ScreenTable;
use masonry::kurbo::{Point, Rect};
use masonry_winit::winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, Position};
use masonry_winit::winit::window::Window;

use super::{LEAST, SIZE};
use crate::panel_window::OFFSET;
use crate::platform::display;
use crate::renderer;

/// Whether the system's space of places is one of points (macOS), not of physical pixels
/// (Windows, X11; Wayland tells no place).
const POINTS: bool = cfg!(target_os = "macos");

/// A display's corner and size, or a frame's.
pub(super) type Area = [[f64; 2]; 2];

/// A display as winit tells it.
#[derive(Clone, Copy)]
struct Screen {
    corner: [i32; 2],
    size: [u32; 2],
    scale: f64,
    main: bool,
    /// How far the system's bars reach in from the left, top, right and bottom, in the units of the
    /// system's space ([`display::bars`]).
    bars: [f64; 4],
}

impl Screen {
    /// The display in the system's space, of points if `points`, else of physical pixels.
    fn area(&self, points: bool) -> Area {
        let by = if points { self.scale } else { 1.0 };
        [
            self.corner.map(|v| f64::from(v) / by),
            self.size.map(|v| f64::from(v) / by),
        ]
    }

    /// The display without the system's bars, in the same space.
    fn work(&self, points: bool) -> Area {
        let [[x, y], [width, height]] = self.area(points);
        let [left, top, right, bottom] = self.bars;
        [
            [x + left, y + top],
            [width - left - right, height - top - bottom],
        ]
    }
}

/// The displays of today, asked anew each time.
fn screens(window: &Window) -> Vec<Screen> {
    let main = window.primary_monitor();
    (window.available_monitors())
        .map(|monitor| {
            let (corner, size) = (monitor.position(), monitor.size());
            Screen {
                corner: [corner.x, corner.y],
                size: [size.width, size.height],
                scale: monitor.scale_factor(),
                main: main.as_ref() == Some(&monitor),
                bars: display::bars(&monitor),
            }
        })
        .collect()
}

/// The left, top, right and bottom sides of a window's inside or of a display, in one space of whole
/// pixels.
pub(super) type Sides = [i64; 4];

/// The inside of `window` and the displays by their keys. On Windows every display there is; elsewhere
/// that of `key` alone, right under the whole window: on Wayland nobody tells where a window stands,
/// and on macOS the system converts.
pub(super) fn displays(window: &Window, key: &str) -> (Sides, Vec<(String, Sides)>) {
    let sides = |corner: [i32; 2], size: [u32; 2]| {
        let [left, top] = corner.map(i64::from);
        [
            left,
            top,
            left + i64::from(size[0]),
            top + i64::from(size[1]),
        ]
    };
    let inside = window.inner_size().into();
    if cfg!(target_os = "windows")
        && let Ok(at) = window.inner_position()
    {
        let displays = window.available_monitors().filter_map(|monitor| {
            let (corner, size) = (monitor.position().into(), monitor.size().into());
            Some((display::key(&monitor)?, sides(corner, size)))
        });
        return (sides(at.into(), inside), displays.collect());
    }
    let whole = sides([0; 2], inside);
    (whole, vec![(key.to_string(), whole)])
}

/// The part of `window` that is on `display`.
fn common(window: Sides, display: Sides) -> Option<Sides> {
    let [left, top, right, bottom] = window;
    let [x0, y0, x1, y1] = display;
    let part = [left.max(x0), top.max(y0), right.min(x1), bottom.min(y1)];
    (part[0] < part[2] && part[1] < part[3]).then_some(part)
}

/// Which of `displays` are under `window`, the one with the larger part of it first.
pub(super) fn under(window: Sides, displays: impl IntoIterator<Item = Sides>) -> Vec<usize> {
    let part = |(n, display)| {
        let [left, top, right, bottom] = common(window, display)?;
        Some((n, (right - left) * (bottom - top)))
    };
    let mut under: Vec<_> = displays.into_iter().enumerate().filter_map(part).collect();
    under.sort_by_key(|(_, part)| std::cmp::Reverse(*part));
    under.into_iter().map(|(n, _)| n).collect()
}

/// The parts of `window` that have each the colors of one of `displays`, none where all have today's.
/// The first is the whole window, by the table of the display with the larger part of it; then each
/// other display under it whose table is another one. Two of these with one table stay two, for one
/// rectangle round both would cover the main display between them. `on`: the person's choice.
pub(super) fn parts(
    on: bool,
    window: Sides,
    displays: &[(Sides, Option<Arc<ScreenTable>>)],
) -> Vec<renderer::Area> {
    let under = under(window, displays.iter().map(|(at, _)| *at));
    let mut under = under.into_iter().filter_map(|n| displays.get(n));
    let Some((_, main)) = under.next() else {
        return Vec::new();
    };
    let area = |rect, table: &Option<Arc<ScreenTable>>| renderer::Area {
        rect,
        table: table.clone(),
    };
    let [x, y, ..] = window;
    let part = |[left, top, right, bottom]: Sides| {
        [left - x, top - y, right - x, bottom - y].map(|v| v as u32)
    };
    let others = under.filter(|(_, table)| table != main);
    let others = others.filter_map(|(at, table)| Some(area(part(common(window, *at)?), table)));
    let parts: Vec<_> = [area(renderer::WHOLE, main)]
        .into_iter()
        .chain(others)
        .collect();
    match on && parts.iter().any(|area| area.table.is_some()) {
        true => parts,
        false => Vec::new(),
    }
}

/// A point of the system's space, in the form that goes to the system.
pub(super) fn point([x, y]: [f64; 2]) -> Position {
    if POINTS {
        LogicalPosition::new(x, y).into()
    } else {
        PhysicalPosition::new(x.round() as i32, y.round() as i32).into()
    }
}

/// Where `window` stands, in the form that goes back to the system.
pub(super) fn stands(window: &Window) -> Option<Position> {
    let at = window.outer_position().ok()?;
    Some(if POINTS {
        at.to_logical::<f64>(window.scale_factor()).into()
    } else {
        at.into()
    })
}

/// `at` moved `by` logical pixels right and down, for a window at `scale`.
pub(super) fn moved(at: Position, by: f64, scale: f64) -> Position {
    match at {
        Position::Logical(at) => LogicalPosition::new(at.x + by, at.y + by).into(),
        Position::Physical(at) => {
            let by = (by * scale).round() as i32;
            PhysicalPosition::new(at.x + by, at.y + by).into()
        }
    }
}

/// Where `window` stands now.
pub(super) fn place_of(window: &Window) -> WindowPlace {
    let scale = window.scale_factor();
    let size = window.inner_size().to_logical::<f64>(scale);
    WindowPlace {
        position: window.outer_position().ok().map(|at| [at.x, at.y]),
        scale: Some(scale),
        size: [size.width, size.height],
        maximized: window.is_maximized(),
        full_screen: window.fullscreen().is_some(),
    }
}

/// The [`point`] to set for a window that stood at `place`, while its title bar shows there on a
/// display of today, which any `window` tells; none where it is left as the system has it.
pub(super) fn back(window: &Window, place: &WindowPlace) -> Option<[f64; 2]> {
    back_to(place, &screens(window), POINTS)
}

/// The inner size of a new document window made beside `front`, the document window in front, and
/// where it is to stand; no place where the system chooses it ([`stands_beside`]). Windows keeps a
/// minimized window off every display, with nothing inside, so one is taken like a maximized one.
pub(super) fn beside(front: &Window) -> (LogicalSize<f64>, Option<Position>) {
    let mut place = place_of(front);
    place.maximized |= cfg!(target_os = "windows") && front.is_minimized() == Some(true);
    let outer = front.outer_size().to_logical::<f64>(front.scale_factor());
    let rim = [outer.width - place.size[0], outer.height - place.size[1]];
    let ([width, height], at) = stands_beside(&place, rim, &screens(front), POINTS);
    (LogicalSize::new(width, height), at.map(point))
}

/// The size and the place of a new window beside the one of `front`, whose frame is larger than its
/// inside by `rim`: the title bar, on Windows the borders and the menu bar too. The size, inner and
/// logical, is the front's, or [`SIZE`] where that one is maximized or full screen; each axis on
/// which the frame would be larger than the work area of the front's display is cut to it, but not
/// under [`LEAST`]. The place, in points if `points`, else in physical pixels, has the frame wholly
/// in that area, each axis at the first of its steps that fits: [`OFFSET`] down, else the same
/// height; [`OFFSET`] to the right, else to the left, else the same; else moved in just far enough.
/// No place where the front has none, and nothing is cut then, or is maximized or full screen.
fn stands_beside(
    front: &WindowPlace,
    rim: [f64; 2],
    screens: &[Screen],
    points: bool,
) -> ([f64; 2], Option<[f64; 2]>) {
    let fills = front.maximized || front.full_screen;
    let size = if fills { SIZE.into() } else { front.size };
    let Some(kept) = front.position else {
        return (size, None);
    };
    let ([x, y], [across, down]) = (corner_of(kept, front, points), rim);
    let Some(screen) = nearest(front, rim, screens, points) else {
        return (size, None);
    };
    let [[left, top], [room_x, room_y]] = screen.work(points);
    // A logical pixel there, in the units of the space.
    let unit = if points { 1.0 } else { screen.scale };
    // The size and the place along one axis, `rim` and `least` logical, by its `steps`.
    let along = |at: f64, (size, rim, least): (f64, f64, f64), (start, span), steps: &[f64]| {
        let room = span / unit - rim;
        let size = if size > room { room.max(least) } else { size };
        let last = start + span - (size + rim) * unit;
        // Within half a unit: the sizes are whole pixels, the logical ones made of them are not.
        let fits = |at: &f64| (start - 0.5..=last + 0.5).contains(at);
        let step = (steps.iter()).map(|step| at + step * unit).find(fits);
        (size, step.unwrap_or_else(|| at.min(last).max(start)))
    };
    let [width, height] = size;
    let (width, x) = along(
        x,
        (width, across, LEAST.width),
        (left, room_x),
        &[OFFSET, -OFFSET, 0.0],
    );
    let (height, y) = along(
        y,
        (height, down, LEAST.height),
        (top, room_y),
        &[OFFSET, 0.0],
    );
    ([width, height], (!fills).then_some([x, y]))
}

/// `at`, a point of the inside of `window` or past it, logical, in the system's space; none where no
/// place is told (Wayland).
pub(super) fn on_screen(window: &Window, at: Point) -> Option<[f64; 2]> {
    let corner = window.inner_position().ok()?;
    let scale = window.scale_factor();
    let by = if POINTS { scale } else { 1.0 };
    let along = |corner: i32, at: f64| (f64::from(corner) + at * scale) / by;
    Some([along(corner.x, at.x), along(corner.y, at.y)])
}

/// Whether `at`, a point as for [`on_screen`], is on `window`, its frame with it where the system
/// tells the frame.
pub(super) fn holds(window: &Window, at: Point) -> bool {
    let inner = window.inner_size().to_logical::<f64>(window.scale_factor());
    let inside = Rect::new(0.0, 0.0, inner.width, inner.height).contains(at);
    let framed = || {
        let corner = window.outer_position().ok()?;
        let size = window.outer_size();
        let by = if POINTS { window.scale_factor() } else { 1.0 };
        let [x, y] = on_screen(window, at)?.map(|v| v * by);
        let on = |at: f64, from: i32, span: u32| {
            (0.0..f64::from(span)).contains(&(at - f64::from(from)))
        };
        Some(on(x, corner.x, size.width) && on(y, corner.y, size.height))
    };
    inside || framed().unwrap_or(false)
}

/// How far from its corner a window made for a tab let go has the pointer: on its title bar, by which
/// the hand then takes it.
const HELD_AT: [f64; 2] = [100.0, 14.0];

/// Where a window of an inner `size` is to stand for its title bar to be under `pointer`, a point of
/// the system's space, moved in to be wholly in the work area of the display there; `like` is a
/// window with the frame it will have. None where no display is told.
pub(super) fn at_pointer(
    like: &Window,
    size: LogicalSize<f64>,
    pointer: [f64; 2],
) -> Option<Position> {
    let outer = like.outer_size().to_logical::<f64>(like.scale_factor());
    let inner = like.inner_size().to_logical::<f64>(like.scale_factor());
    let rim = [outer.width - inner.width, outer.height - inner.height];
    let screens = screens(like);
    let [x, y] = pointer;
    let on = |at: f64, start: f64, span: f64| (start..start + span).contains(&at);
    let screen = screens.iter().find(|screen| {
        let [[left, top], [width, height]] = screen.area(POINTS);
        on(x, left, width) && on(y, top, height)
    })?;
    let unit = if POINTS { 1.0 } else { screen.scale };
    let [[left, top], [room_x, room_y]] = screen.work(POINTS);
    let along = |at: f64, held: f64, (start, span): (f64, f64), frame: f64| {
        (at - held * unit)
            .min(start + span - frame * unit)
            .max(start)
    };
    let [held_x, held_y] = HELD_AT;
    let [rim_x, rim_y] = rim;
    Some(point([
        along(x, held_x, (left, room_x), size.width + rim_x),
        along(y, held_y, (top, room_y), size.height + rim_y),
    ]))
}

/// Where a window of an inner `size`, logical, is to stand over the document window `under`: by its
/// right top corner, [`OFFSET`] in from both edges, never left of it, wholly in the work area of its
/// display. None where the system chooses it.
pub(super) fn over(under: &Window, (width, height): (f64, f64)) -> Option<Position> {
    let scale = under.scale_factor();
    let place = place_of(under);
    let [x, y] = corner(&place)?;
    let ([[left, top], [room_x, room_y]], unit) = room(under, &place)?;
    let outer = under.outer_size().to_logical::<f64>(scale);
    let right = x + (outer.width - OFFSET - width) * unit;
    // Its frame is taken as the document window's: the sides and the title bar.
    let rim = [outer.width - place.size[0], outer.height - place.size[1]];
    let within =
        |at: f64, start: f64, span: f64, size: f64| at.min(start + span - size * unit).max(start);
    Some(point([
        within(right.max(x), left, room_x, width + rim[0]),
        within(y + OFFSET * unit, top, room_y, height + rim[1]),
    ]))
}

/// The corner `kept` of the window of `place` in the system's space, by the scale of its own.
fn corner_of(kept: [i32; 2], place: &WindowPlace, points: bool) -> [f64; 2] {
    let by = if points {
        place.scale.unwrap_or(1.0)
    } else {
        1.0
    };
    kept.map(|v| f64::from(v) / by)
}

/// The display that holds the center of the window of `place`, whose frame is larger than its inside
/// by `rim`, or is nearest to it; none where the window has no place.
fn nearest<'a>(
    place: &WindowPlace,
    rim: [f64; 2],
    screens: &'a [Screen],
    points: bool,
) -> Option<&'a Screen> {
    let corner = corner_of(place.position?, place, points);
    let unit = if points {
        1.0
    } else {
        place.scale.unwrap_or(1.0)
    };
    let center = [
        corner[0] + (place.size[0] + rim[0]) * unit / 2.0,
        corner[1] + (place.size[1] + rim[1]) * unit / 2.0,
    ];
    let off = |at: f64, start: f64, span: f64| (start - at).max(at - start - span).max(0.0);
    let away = |screen: &&Screen| {
        let [start, span] = screen.area(points);
        off(center[0], start[0], span[0]).hypot(off(center[1], start[1], span[1]))
    };
    (screens.iter()).min_by(|one, other| away(one).total_cmp(&away(other)))
}

/// The corner of the window of `place` in the system's space.
pub(super) fn corner(place: &WindowPlace) -> Option<[f64; 2]> {
    Some(corner_of(place.position?, place, POINTS))
}

/// The work area of the display that holds the center of `window`, which stands at `place`, or is
/// nearest to it, and what a logical pixel is there in the units of the system's space.
pub(super) fn room(window: &Window, place: &WindowPlace) -> Option<(Area, f64)> {
    let outer = window.outer_size().to_logical::<f64>(window.scale_factor());
    let inner = window.inner_size().to_logical::<f64>(window.scale_factor());
    let rim = [outer.width - inner.width, outer.height - inner.height];
    let screens = screens(window);
    let screen = nearest(place, rim, &screens, POINTS)?;
    Some((screen.work(POINTS), if POINTS { 1.0 } else { screen.scale }))
}

/// What the system puts around the inside of a window, in logical pixels.
#[derive(Clone, Copy, Debug)]
pub(super) struct Borders {
    /// How much larger the frame a person sees is than the inside.
    pub(super) rim: [f64; 2],
    /// From the corner of that frame to the corner the system places the window by: on Windows it has
    /// borders nobody sees.
    from: [f64; 2],
}

impl Borders {
    /// Those of `window` now.
    pub(super) fn of(window: &Window) -> Option<Self> {
        let scale = window.scale_factor();
        let [left, top, right, bottom] = display::visible(window)?;
        let unit = if POINTS { 1.0 } else { scale };
        let inner = window.inner_size().to_logical::<f64>(scale);
        let corner = corner(&place_of(window))?;
        Some(Self {
            rim: [
                (right - left) / unit - inner.width,
                (bottom - top) / unit - inner.height,
            ],
            from: [(corner[0] - left) / unit, (corner[1] - top) / unit],
        })
    }
}

/// Puts `window`, with these `borders`, so that a person sees it fill the cell `[at, size]`, on a
/// display where a logical pixel is `unit`: the point it was put at. The point goes first, so that the
/// size comes on that display, and once more after it: on macOS winit counts it by the height the
/// frame has at that moment.
fn put(window: &Window, [at, size]: Area, borders: &Borders, unit: f64) -> [f64; 2] {
    let to = [
        at[0] + borders.from[0] * unit,
        at[1] + borders.from[1] * unit,
    ];
    window.set_outer_position(point(to));
    let _ = window.request_inner_size(LogicalSize::new(
        size[0] / unit - borders.rim[0],
        size[1] / unit - borders.rim[1],
    ));
    window.set_outer_position(point(to));
    to
}

/// Puts `window` into the `cell` ([`put`]), and again, twice at most, by its borders and its scale read
/// anew where it is off by more than one unit: Windows gives a window another display's scale only once
/// most of it is there, and other borders with it. The last point it was put at.
pub(super) fn fill(window: &Window, cell: Area, borders: &Borders, unit: f64) -> [f64; 2] {
    let mut at = put(window, cell, borders, unit);
    for _ in 0..2 {
        let Some([left, top, right, bottom]) = display::visible(window) else {
            break;
        };
        let [corner, size] = cell;
        let off = [
            left - corner[0],
            top - corner[1],
            right - corner[0] - size[0],
            bottom - corner[1] - size[1],
        ];
        if off.iter().all(|by| by.abs() <= 1.0) {
            break;
        }
        tracing::info!(
            ?cell,
            ?off,
            "an arranged window is off its place: put again"
        );
        let Some(borders) = Borders::of(window) else {
            break;
        };
        let unit = if POINTS { 1.0 } else { window.scale_factor() };
        at = put(window, cell, &borders, unit);
    }
    at
}

/// What a document window is to Window › Arrange.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    /// Seen now.
    Here,
    Minimized,
    /// In full screen, or on another desktop of the system.
    Elsewhere,
}

/// Which windows take part, by their `states`: those seen now; where these are fewer than two, the
/// minimized ones too; none where there are still fewer than two.
pub(super) fn taking(states: &[State]) -> Vec<usize> {
    let of = |takes: &dyn Fn(State) -> bool| -> Vec<usize> {
        (states.iter().enumerate())
            .filter(|(_, state)| takes(**state))
            .map(|(at, _)| at)
            .collect()
    };
    let here = of(&|state| state == State::Here);
    if here.len() >= 2 {
        return here;
    }
    let all = of(&|state| state != State::Elsewhere);
    if all.len() >= 2 { all } else { Vec::new() }
}

/// An `[x, y]` with the shared axis first, or that back: `stacked`, rows are columns with the axes
/// changed about.
fn turned([x, y]: [f64; 2], stacked: bool) -> [f64; 2] {
    if stacked { [y, x] } else { [x, y] }
}

/// `count` frames that share the area `work`: the columns, or if `stacked` the rows, each with its
/// frames. As many columns as frames while each has the `least` width, else as many as fit, but not
/// under two; the first ones take one frame more, and the frames of a column share its height. The
/// `least` frame is taken in whole units, up: a part of one would end the last frame past the area.
pub(super) fn tiled(count: usize, stacked: bool, work: Area, least: [f64; 2]) -> Vec<Vec<Area>> {
    let [start, span] = work.map(|pair| turned(pair, stacked));
    let least = turned(least, stacked).map(f64::ceil);
    let columns = (2..=count).rev().find(|n| span[0] / *n as f64 >= least[0]);
    let columns = columns.unwrap_or(2).min(count);
    let shared = shares(columns, start[0], span[0], least[0]);
    (shared.into_iter().enumerate())
        .map(|(column, (left, width))| {
            let holds = count / columns + usize::from(column < count % columns);
            (shares(holds, start[1], span[1], least[1]).into_iter())
                .map(|(top, height)| {
                    [[left, top], [width, height]].map(|pair| turned(pair, stacked))
                })
                .collect()
        })
        .collect()
}

/// The start and the length of each of `count` parts of `span` from `start`: they meet, each edge
/// one whole number for both neighbors, and fill it. Where a part would be under `least`, each is
/// `least` long and they stand evenly, the last one's end at the end of `span`; all at `start` where
/// even one is longer.
fn shares(count: usize, start: f64, span: f64, least: f64) -> Vec<(f64, f64)> {
    let end = start + span;
    let apart = span / count.max(1) as f64;
    if apart >= least {
        let edge = |at: usize| match at {
            0 => start,
            at if at == count => end,
            at => (start + apart * at as f64).round(),
        };
        return (0..count)
            .map(|at| (edge(at), edge(at + 1) - edge(at)))
            .collect();
    }
    let last = (end - least).max(start);
    let step = (last - start) / count.saturating_sub(1).max(1) as f64;
    let from = |at: usize| match at {
        0 => start,
        at if at + 1 == count => last,
        at => (start + step * at as f64).round(),
    };
    (0..count).map(|at| (from(at), least)).collect()
}

/// The windows in the order of the cells of [`tiled`], column by column, by their `corners` in the
/// order they were opened; `holds` is how many each column has. They go by their left edges and are
/// dealt to the columns so, and inside a column by their tops; if `stacked`, the other way.
pub(super) fn seated(corners: &[[f64; 2]], holds: &[usize], stacked: bool) -> Vec<usize> {
    let mut order: Vec<(usize, [f64; 2])> = (corners.iter().enumerate())
        .map(|(at, corner)| (at, turned(*corner, stacked)))
        .collect();
    // Stable sorts: the same corner twice stays in the order of opening.
    order.sort_by(|(_, one), (_, other)| {
        (one[0].total_cmp(&other[0])).then(one[1].total_cmp(&other[1]))
    });
    let mut rest = &mut order[..];
    for &held in holds {
        let held = held.min(rest.len());
        let (column, others) = std::mem::take(&mut rest).split_at_mut(held);
        column.sort_by(|(_, one), (_, other)| {
            (one[1].total_cmp(&other[1])).then(one[0].total_cmp(&other[0]))
        });
        rest = others;
    }
    order.into_iter().map(|(at, _)| at).collect()
}

/// How long after the first put a place is held, and the front window of a restart in front.
pub(super) const HOLD: Duration = Duration::from_secs(2);
/// How many times a held window is put again at most.
const AGAIN: u8 = 4;
/// How far from the asked point, in x or in y, a move carries a window away, in points; a
/// person's drag begins with smaller steps.
const AWAY: f64 = 100.0;

/// A place just put, held while the system may move the window by itself: a window shown and
/// then put across two displays is given to the one on which its greater part lies, a moment
/// later, and one put while hidden is carried, as it is shown, into the area its display's bars
/// leave free.
pub(super) struct Held {
    asked: [f64; 2],
    /// Put while hidden: the first move away is the system's, however near.
    hidden: bool,
    since: Instant,
    again: u8,
}

/// What a move of a held window takes; [`Step::Over`] leaves nothing held.
enum Step {
    Again(Held),
    Keep(Held),
    Over,
}

impl Held {
    /// The point of [`back`], `set` at `now` on a window still `hidden` or not, held on macOS only.
    pub(super) fn of(set: Option<[f64; 2]>, hidden: bool, now: Instant) -> Option<Self> {
        set.filter(|_| POINTS)
            .map(|asked| Self::new(asked, hidden, now))
    }

    fn new(asked: [f64; 2], hidden: bool, now: Instant) -> Self {
        Self {
            asked,
            hidden,
            since: now,
            again: 0,
        }
    }

    /// The step for a window that stands at `[x, y]` at `now`.
    fn step(mut self, [x, y]: [f64; 2], now: Instant) -> Step {
        let off = (x - self.asked[0]).abs().max((y - self.asked[1]).abs());
        if now.duration_since(self.since) >= HOLD {
            Step::Over
        } else if off <= 1.0 {
            Step::Keep(self)
        } else if (off < AWAY && !self.hidden) || self.again == AGAIN {
            Step::Over
        } else {
            self.hidden = false;
            self.again += 1;
            Step::Again(self)
        }
    }

    /// A move of `window`, whose place this is: put there again where it has been carried away.
    /// What is still held; nothing once the window is full screen or maximized, which the person
    /// has asked for: that move is not fought.
    pub(super) fn moved(self, window: &Window) -> Option<Self> {
        if window.fullscreen().is_some() || window.is_maximized() {
            return None;
        }
        let at = window.outer_position().ok()?;
        let at = at.to_logical::<f64>(window.scale_factor());
        match self.step([at.x, at.y], Instant::now()) {
            Step::Again(held) => {
                let [x, y] = held.asked;
                tracing::info!(
                    "the window was moved to ({}, {}): put at ({x}, {y}) again",
                    at.x,
                    at.y
                );
                window.set_outer_position(LogicalPosition::new(x, y));
                Some(held)
            }
            Step::Keep(held) => Some(held),
            Step::Over => None,
        }
    }
}

/// The point to set for the window of `place`, in points if `points`, else in physical pixels;
/// none where it is not to be moved: no place kept, maximized or full screen, or a title bar that
/// would show on no display.
fn back_to(place: &WindowPlace, screens: &[Screen], points: bool) -> Option<[f64; 2]> {
    let kept = place
        .position
        .filter(|_| !place.maximized && !place.full_screen)?
        .map(f64::from);
    // Each display in the space of the point.
    let areas: Vec<Area> = screens.iter().map(|screen| screen.area(points)).collect();
    let at = if points {
        let scale = place
            .scale
            .or_else(|| kept_scale(kept, place.size, screens, &areas))?;
        kept.map(|v| v / scale)
    } else {
        kept
    };
    // A point of the title bar, by which the window can be moved.
    let [x, y] = at;
    let shows = areas.iter().any(|&[[left, top], [width, height]]| {
        (left..left + width).contains(&(x + 100.0)) && (top..top + height).contains(&(y + 10.0))
    });
    shows.then_some(at)
}

/// The scale of a list that kept none: that of the first display, the main one before the others,
/// on which the window lies by a greater area than on any other once the kept point is divided by
/// it.
///
fn kept_scale(
    kept: [f64; 2],
    [width, height]: [f64; 2],
    screens: &[Screen],
    areas: &[Area],
) -> Option<f64> {
    let side = |from: f64, length: f64, start: f64, span: f64| {
        ((from + length).min(start + span) - from.max(start)).max(0.0)
    };
    // What the window at `at` has in common with a display.
    let common = |[x, y]: [f64; 2], [[left, top], [across, down]]: Area| {
        side(x, width, left, across) * side(y, height, top, down)
    };
    let mut displays: Vec<_> = screens.iter().zip(areas).enumerate().collect();
    displays.sort_by_key(|(_, (screen, _))| !screen.main);
    let fits = |&(own, (screen, &area)): &(usize, (&Screen, &Area))| {
        let at = kept.map(|v| v / screen.scale);
        let most = common(at, area);
        most > 0.0
            && (areas.iter().enumerate())
                .all(|(other, &area)| other == own || common(at, area) < most)
    };
    let found = displays.into_iter().find(fits);
    found.map(|(_, (screen, _))| screen.scale)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use ifpdf_view_commands::reopen::WindowPlace;
    use ifpdf_view_drawing::{ScreenTable, screen_testing};

    use super::{
        Area, Held, LEAST, Screen, Sides, State, Step, back_to, parts, seated, stands_beside,
        taking, tiled,
    };
    use crate::renderer;

    /// A display given in the system's points, told as winit tells it on macOS.
    fn screen(corner: [i32; 2], size: [u32; 2], scale: u32, main: bool) -> Screen {
        Screen {
            corner: corner.map(|v| v * scale as i32),
            size: size.map(|v| v * scale),
            scale: f64::from(scale),
            main,
            bars: [0.0; 4],
        }
    }

    fn place(position: [i32; 2], scale: Option<f64>, size: [f64; 2]) -> WindowPlace {
        WindowPlace {
            position: Some(position),
            scale,
            size,
            maximized: false,
            full_screen: false,
        }
    }

    /// What goes back from a window kept at `position` at `scale`: of a list with the scale and
    /// of one without.
    fn both(
        screens: &[Screen],
        position: [i32; 2],
        scale: f64,
        size: [f64; 2],
    ) -> [Option<[f64; 2]>; 2] {
        [Some(scale), None].map(|scale| back_to(&place(position, scale, size), screens, true))
    }

    const WINDOW: [f64; 2] = [1200.0, 782.0];

    /// the displays of the Mac where the window came back off the screen.
    fn seen() -> [Screen; 2] {
        [
            screen([0, 0], [5120, 1440], 1, true),
            screen([2436, 1440], [1496, 967], 2, false),
        ]
    }

    #[test]
    fn a_place_goes_back_in_the_systems_points() {
        // Across both displays, more of it on the second: kept at that one's scale.
        let back = Some([1946.0, 1162.0]);
        assert_eq!(both(&seen(), [3892, 2324], 2.0, WINDOW), [back; 2]);
        // Wholly on the second.
        let back = Some([2636.0, 1540.0]);
        assert_eq!(both(&seen(), [5272, 3080], 2.0, WINDOW), [back; 2]);
        // The main display at scale 2, the window on one at scale 1.
        let reverse = [
            screen([0, 0], [1496, 967], 2, true),
            screen([1496, 0], [2560, 1440], 1, false),
        ];
        let back = Some([2000.0, 200.0]);
        assert_eq!(both(&reverse, [2000, 200], 1.0, WINDOW), [back; 2]);
        // A display left of and above the main one.
        let above = [
            screen([0, 0], [2560, 1440], 1, true),
            screen([-1496, -967], [1496, 967], 2, false),
        ];
        let back = Some([-1400.0, -900.0]);
        assert_eq!(both(&above, [-2800, -1800], 2.0, [800.0, 500.0]), [back; 2]);
        // Two displays of one scale.
        let alike = [
            screen([0, 0], [1496, 967], 2, true),
            screen([1496, 0], [1920, 1080], 2, false),
        ];
        let back = Some([1600.0, 100.0]);
        assert_eq!(both(&alike, [3200, 200], 2.0, WINDOW), [back; 2]);
    }

    #[test]
    fn a_window_of_a_display_gone_is_not_moved() {
        assert_eq!(both(&seen()[..1], [5272, 3080], 2.0, WINDOW), [None; 2]);
    }

    #[test]
    fn a_point_that_fits_two_displays_is_the_main_ones() {
        // The system gives the other display first.
        let screens = [
            screen([1496, 0], [2560, 1440], 1, false),
            screen([0, 0], [1496, 967], 2, true),
        ];
        let kept = place([2000, 200], None, [400.0, 300.0]);
        assert_eq!(back_to(&kept, &screens, true), Some([1000.0, 100.0]));
    }

    #[test]
    fn a_space_of_physical_pixels_keeps_the_point() {
        // As Windows tells it: corners and sizes in one space, whatever the scales.
        let screens = [
            screen([0, 0], [2560, 1440], 1, true),
            Screen {
                corner: [2560, 0],
                size: [2992, 1934],
                scale: 2.0,
                main: false,
                bars: [0.0; 4],
            },
        ];
        let back = |x| back_to(&place([x, 100], Some(2.0), WINDOW), &screens, false);
        assert_eq!(back(2700), Some([2700.0, 100.0]));
        assert_eq!(back(6000), None);
    }

    /// the new window's inner size and its frame's corner, by the front window's place
    /// and the displays, in the system's points. The display is 1280 × 800 at scale 2, its menu bar
    /// 30 high, its Dock 71, so that the work area is y 30 to 729; the title bar is 28.
    #[test]
    fn a_new_window_stands_beside_the_front_one() {
        const RIM: [f64; 2] = [0.0, 28.0];
        let bars = [0.0, 30.0, 0.0, 71.0];
        let one = |bars| {
            [Screen {
                bars,
                ..screen([0, 0], [1280, 800], 2, true)
            }]
        };
        let main = one(bars);
        let two = [main[0], screen([-1920, -300], [1920, 1080], 1, false)];
        let front = |[x, y]: [i32; 2], size| place([x * 2, y * 2], Some(2.0), size);
        let small = [800.0, 500.0];
        let rows = [
            (
                "room on both axes",
                &main[..],
                front([100, 60], small),
                small,
                Some([140.0, 100.0]),
            ),
            (
                "none to the right",
                &main,
                front([470, 60], small),
                small,
                Some([430.0, 100.0]),
            ),
            (
                "none on either side",
                &main,
                front([20, 60], [1240.0, 500.0]),
                [1240.0, 500.0],
                Some([20.0, 100.0]),
            ),
            (
                "none below, on the display either",
                &one([0.0; 4]),
                front([100, 250], small),
                small,
                Some([140.0, 250.0]),
            ),
            (
                "room below on the display, not in its work area",
                &main,
                front([100, 190], small),
                small,
                Some([140.0, 190.0]),
            ),
            (
                "the frame too tall for the step, its inside not",
                &main,
                front([100, 30], [800.0, 640.0]),
                [800.0, 640.0],
                Some([140.0, 30.0]),
            ),
            (
                "a frame taller than the work area",
                &main,
                front([100, 60], [800.0, 750.0]),
                [800.0, 671.0],
                Some([140.0, 30.0]),
            ),
            (
                "an area too low for the least size",
                &one([0.0, 30.0, 0.0, 400.0]),
                front([100, 60], small),
                [800.0, LEAST.height],
                Some([140.0, 30.0]),
            ),
            (
                "the front over the right edge, its center on no display",
                &main,
                front([1000, 60], small),
                small,
                Some([480.0, 100.0]),
            ),
            (
                "maximized",
                &main,
                WindowPlace {
                    maximized: true,
                    ..front([0, 30], [1280.0, 671.0])
                },
                [1200.0, 671.0],
                None,
            ),
            (
                "full screen",
                &one([0.0; 4]),
                WindowPlace {
                    full_screen: true,
                    ..front([0, 0], [1280.0, 800.0])
                },
                [1200.0, 750.0],
                None,
            ),
            (
                "a display left of and above the main one",
                &two,
                place([-1900, -280], Some(1.0), small),
                small,
                Some([-1860.0, -240.0]),
            ),
            (
                "no place known",
                &main,
                WindowPlace {
                    position: None,
                    ..front([0, 0], [1500.0, 900.0])
                },
                [1500.0, 900.0],
                None,
            ),
        ];
        for (row, screens, front, size, at) in rows {
            let new = stands_beside(&front, RIM, screens, true);
            assert_eq!(new, (size, at), "{row}");
        }
        // The same in physical pixels, at scale 2: the step, the rim and the size are logical.
        let pixels = [Screen {
            bars: bars.map(|bar| bar * 2.0),
            ..main[0]
        }];
        let new = stands_beside(&front([100, 60], [800.0, 750.0]), RIM, &pixels, false);
        assert_eq!(new, ([800.0, 671.0], Some([280.0, 60.0])));
    }

    /// the cells of `count` windows in a work area, by its shape and the least frame.
    #[test]
    fn windows_share_the_work_area() {
        const LEAST: [f64; 2] = [636.0, 468.0];
        let work: Area = [[0.0, 30.0], [1281.0, 699.0]];
        let wide: Area = [[0.0, 0.0], [1920.0, 1160.0]];
        let half = wide[1][1] / 2.0;
        type Row<'a> = (&'a str, usize, bool, Area, Vec<Vec<Area>>);
        let rows: [Row<'_>; 7] = [
            (
                "two, the width odd",
                2,
                false,
                work,
                vec![
                    vec![[[0.0, 30.0], [641.0, 699.0]]],
                    vec![[[641.0, 30.0], [640.0, 699.0]]],
                ],
            ),
            (
                "two stacked, the height odd",
                2,
                true,
                [[0.0, 30.0], [1280.0, 1001.0]],
                vec![
                    vec![[[0.0, 30.0], [1280.0, 501.0]]],
                    vec![[[0.0, 531.0], [1280.0, 500.0]]],
                ],
            ),
            (
                "three where three fit",
                3,
                false,
                wide,
                [0.0, 640.0, 1280.0]
                    .map(|left| vec![[[left, 0.0], [640.0, 1160.0]]])
                    .to_vec(),
            ),
            (
                "five where three columns fit",
                5,
                false,
                wide,
                vec![
                    vec![[[0.0, 0.0], [640.0, half]], [[0.0, half], [640.0, half]]],
                    vec![
                        [[640.0, 0.0], [640.0, half]],
                        [[640.0, half], [640.0, half]],
                    ],
                    vec![[[1280.0, 0.0], [640.0, 1160.0]]],
                ],
            ),
            (
                "two where two do not fit",
                2,
                false,
                [[0.0, 30.0], [1000.0, 699.0]],
                vec![
                    vec![[[0.0, 30.0], [636.0, 699.0]]],
                    vec![[[364.0, 30.0], [636.0, 699.0]]],
                ],
            ),
            (
                "an area smaller than one",
                2,
                false,
                [[0.0, 30.0], [600.0, 400.0]],
                vec![vec![[[0.0, 30.0], LEAST]]; 2],
            ),
            (
                "a display to the left",
                2,
                false,
                [[-1920.0, -300.0], [1920.0, 1080.0]],
                vec![
                    vec![[[-1920.0, -300.0], [960.0, 1080.0]]],
                    vec![[[-960.0, -300.0], [960.0, 1080.0]]],
                ],
            ),
        ];
        for (row, count, stacked, work, cells) in rows {
            assert_eq!(tiled(count, stacked, work, LEAST), cells, "{row}");
        }
        // The least frame at 150 %, (643 + 1.33) × 1.5 wide: the corner goes to the system in whole
        // pixels, and the last frame still ends at the area's edge.
        let cells = tiled(2, false, wide, [966.5, 662.0]);
        assert_eq!(
            cells[1],
            [[[953.0, 0.0], [967.0, 1160.0]]],
            "a least of a part"
        );
    }

    /// which windows take part, and which goes into which cell.
    #[test]
    fn windows_go_by_their_places() {
        use State::{Elsewhere, Here, Minimized};
        assert_eq!(taking(&[Here, Minimized, Here]), [0, 2]);
        assert_eq!(taking(&[Minimized, Here]), [0, 1]);
        assert!(taking(&[Here, Elsewhere]).is_empty());

        // Opened in one order, standing in the other; the same corner twice.
        assert_eq!(
            seated(&[[700.0, 30.0], [0.0, 30.0]], &[1, 1], false),
            [1, 0]
        );
        assert_eq!(seated(&[[0.0, 30.0], [0.0, 30.0]], &[1, 1], false), [0, 1]);

        for stacked in [false, true] {
            // Five in three columns, or three rows, of 2, 2 and 1.
            let work = if stacked {
                [[0.0, 0.0], [1160.0, 1920.0]]
            } else {
                [[0.0, 0.0], [1920.0, 1160.0]]
            };
            let least = if stacked {
                [468.0, 636.0]
            } else {
                [636.0, 468.0]
            };
            let cells = tiled(5, stacked, work, least);
            let holds: Vec<usize> = cells.iter().map(Vec::len).collect();
            assert_eq!(holds, [2, 2, 1]);
            let corners: Vec<[f64; 2]> = cells.iter().flatten().map(|cell| cell[0]).collect();
            assert_eq!(seated(&corners, &holds, stacked), [0, 1, 2, 3, 4]);
            // The first one dragged a little across the columns.
            let along = usize::from(stacked);
            let mut dragged = corners.clone();
            dragged[0][along] += 5.0;
            assert_eq!(seated(&dragged, &holds, stacked), [0, 1, 2, 3, 4]);
            // The first ones of two columns changed about by hand.
            let mut changed = corners.clone();
            changed.swap(0, 2);
            changed[0][along] += 5.0;
            changed[2][along] += 5.0;
            assert_eq!(seated(&changed, &holds, stacked), [2, 1, 0, 3, 4]);
        }
    }

    const ASKED: [f64; 2] = [906.0, 102.0];
    /// The two hops measured on two displays.
    const HOPS: [[f64; 2]; 2] = [[2000.0, 382.0], [2826.0, 382.0]];

    /// What is held after a hop to `to` at `at`, the window put again.
    fn again(held: Held, to: [f64; 2], at: Instant) -> Held {
        match held.step(to, at) {
            Step::Again(held) => held,
            _ => panic!("not put again at {to:?}"),
        }
    }

    #[test]
    fn a_window_carried_away_is_put_again() {
        let start = Instant::now();
        let now = start + Duration::from_millis(200);
        let held = again(Held::new(ASKED, false, start), HOPS[0], now);
        let held = again(held, HOPS[1], now);
        assert!(matches!(held.step(ASKED, now), Step::Keep(_)));
        // Far in one of x and y is away too.
        again(Held::new(ASKED, false, start), [906.0, 402.0], now);
        again(Held::new(ASKED, false, start), [2000.0, 102.0], now);
    }

    #[test]
    fn a_small_step_ends_the_hold() {
        let start = Instant::now();
        let held = Held::new(ASKED, false, start);
        assert!(matches!(held.step([926.0, 110.0], start), Step::Over));
        // But as a window put while hidden is shown: once.
        let held = again(Held::new(ASKED, true, start), [926.0, 110.0], start);
        assert!(matches!(held.step([926.0, 110.0], start), Step::Over));
        // Within the tolerance of the point itself.
        let held = Held::new(ASKED, false, start);
        assert!(matches!(held.step([906.5, 101.5], start), Step::Keep(_)));
    }

    #[test]
    fn the_fifth_hop_and_a_late_one_are_left_alone() {
        let start = Instant::now();
        let mut held = Held::new(ASKED, false, start);
        for _ in 0..4 {
            held = again(held, HOPS[0], start);
        }
        assert!(matches!(held.step(HOPS[0], start), Step::Over));
        let held = Held::new(ASKED, false, start);
        let late = start + Duration::from_secs(2);
        assert!(matches!(held.step(HOPS[0], late), Step::Over));
    }

    /// The parts of a window by the displays under it. Defects: a plain display drawn through its
    /// neighbor's table, and the main one covered by the area of those on both sides of it.
    #[test]
    fn a_window_has_the_colors_of_each_display_under_it() {
        let table = |icc: &[u8]| ScreenTable::new(icc).expect("a table").map(Arc::new);
        let (a, b) = (
            table(&screen_testing::swapped()),
            table(&screen_testing::wide()),
        );
        let (a, b, none) = (&a, &b, &None);
        let window = [100, 50, 700, 450];
        let whole = renderer::WHOLE;
        // The displays from left to right, each to its right side, all from the height 0 to 1000.
        type Row<'a> = (
            &'a [(i64, &'a Option<Arc<ScreenTable>>)],
            &'a [([u32; 4], &'a Option<Arc<ScreenTable>>)],
        );
        let rows: &[Row<'_>] = &[
            (&[(1000, a)], &[(whole, a)]),
            (&[(1000, none)], &[]),
            (
                &[(500, a), (1000, b)],
                &[(whole, a), ([400, 0, 600, 400], b)],
            ),
            (&[(300, a), (1000, b)], &[(whole, b), ([0, 0, 200, 400], a)]),
            (&[(500, a), (1000, a)], &[(whole, a)]),
            (
                &[(200, b), (600, a), (1000, b)],
                &[(whole, a), ([0, 0, 100, 400], b), ([500, 0, 600, 400], b)],
            ),
            (
                &[(500, a), (1000, none)],
                &[(whole, a), ([400, 0, 600, 400], none)],
            ),
            (
                &[(500, none), (1000, a)],
                &[(whole, none), ([400, 0, 600, 400], a)],
            ),
            // The right part of the window is off every display; the second display is not under it.
            (&[(400, a)], &[(whole, a)]),
            (&[(50, b), (1000, a)], &[(whole, a)]),
        ];
        for (n, (displays, want)) in rows.iter().enumerate() {
            let want: Vec<_> = (want.iter())
                .map(|&(rect, table)| renderer::Area {
                    rect,
                    table: table.clone(),
                })
                .collect();
            // The same where the window and the displays stand left of the main one and above it.
            for [x, y] in [[0, 0], [-1920, -300]] {
                let moved =
                    |[left, top, right, bottom]: Sides| [left + x, top + y, right + x, bottom + y];
                let mut left = 0;
                let displays: Vec<_> = (displays.iter())
                    .map(|&(right, table)| {
                        let at = [std::mem::replace(&mut left, right), 0, right, 1000];
                        (moved(at), table.clone())
                    })
                    .collect();
                let window = moved(window);
                assert_eq!(parts(true, window, &displays), want, "row {n}");
                assert_eq!(parts(false, window, &displays), [], "row {n}, switched off");
            }
        }
    }
}
