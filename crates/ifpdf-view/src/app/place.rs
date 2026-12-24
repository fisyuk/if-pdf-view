//! Where a window stands, kept and put back. On macOS the system counts places in points, one
//! space for all displays, and winit gives a place times one display's scale: a window's by the
//! scale of its own display, a display's corner and size by that display's. So
//! a place goes back to the system in points there, and in physical pixels elsewhere. There the
//! system may also move a window just put by itself, so its place is [`Held`] for a moment.

use std::time::{Duration, Instant};

use ifpdf_view_commands::reopen::WindowPlace;
use masonry_winit::winit::dpi::{LogicalPosition, PhysicalPosition, Position};
use masonry_winit::winit::window::Window;

/// Whether the system's space of places is one of points (macOS), not of physical pixels
/// (Windows, X11; Wayland tells no place).
const POINTS: bool = cfg!(target_os = "macos");

/// A display's corner and size.
type Area = [[f64; 2]; 2];

/// A display as winit tells it.
#[derive(Clone, Copy)]
struct Screen {
    corner: [i32; 2],
    size: [u32; 2],
    scale: f64,
    main: bool,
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

/// Puts `window` where `place` has it, while its title bar shows there on a display of today;
/// where the system lets no program set it, nothing happens. The point set, in points on macOS
/// and in physical pixels elsewhere; none where the window is left as it is.
pub(super) fn put(window: &Window, place: &WindowPlace) -> Option<[f64; 2]> {
    let main = window.primary_monitor();
    let screens: Vec<Screen> = window
        .available_monitors()
        .map(|display| {
            let (corner, size) = (display.position(), display.size());
            Screen {
                corner: [corner.x, corner.y],
                size: [size.width, size.height],
                scale: display.scale_factor(),
                main: main.as_ref() == Some(&display),
            }
        })
        .collect();
    let [x, y] = back_to(place, &screens, POINTS)?;
    let at: Position = if POINTS {
        LogicalPosition::new(x, y).into()
    } else {
        // The kept whole numbers, unchanged.
        PhysicalPosition::new(x as i32, y as i32).into()
    };
    window.set_outer_position(at);
    Some([x, y])
}

/// How long after the first put a place is held.
const HOLD: Duration = Duration::from_secs(2);
/// How many times a held window is put again at most.
const AGAIN: u8 = 4;
/// How far from the asked point, in x or in y, a move carries a window away, in points; a
/// person's drag begins with smaller steps.
const AWAY: f64 = 100.0;

/// A place just put, held while the system may move the window by itself: a window shown and
/// then put across two displays is given to the one on which its greater part lies, a moment
/// later.
pub(super) struct Held {
    asked: [f64; 2],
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
    /// What [`put`] has `set` at `now`, held on macOS only.
    pub(super) fn of(set: Option<[f64; 2]>, now: Instant) -> Option<Self> {
        set.filter(|_| POINTS).map(|asked| Self::new(asked, now))
    }

    fn new(asked: [f64; 2], now: Instant) -> Self {
        Self {
            asked,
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
        } else if off < AWAY || self.again == AGAIN {
            Step::Over
        } else {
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
    let areas: Vec<Area> = screens
        .iter()
        .map(|screen| {
            let by = if points { screen.scale } else { 1.0 };
            [
                screen.corner.map(|v| f64::from(v) / by),
                screen.size.map(|v| f64::from(v) / by),
            ]
        })
        .collect();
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
    use std::time::{Duration, Instant};

    use ifpdf_view_commands::reopen::WindowPlace;

    use super::{Held, Screen, Step, back_to};

    /// A display given in the system's points, told as winit tells it on macOS.
    fn screen(corner: [i32; 2], size: [u32; 2], scale: u32, main: bool) -> Screen {
        Screen {
            corner: corner.map(|v| v * scale as i32),
            size: size.map(|v| v * scale),
            scale: f64::from(scale),
            main,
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
            },
        ];
        let back = |x| back_to(&place([x, 100], Some(2.0), WINDOW), &screens, false);
        assert_eq!(back(2700), Some([2700.0, 100.0]));
        assert_eq!(back(6000), None);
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
        let held = again(Held::new(ASKED, start), HOPS[0], now);
        let held = again(held, HOPS[1], now);
        assert!(matches!(held.step(ASKED, now), Step::Keep(_)));
        // Far in one of x and y is away too.
        again(Held::new(ASKED, start), [906.0, 402.0], now);
        again(Held::new(ASKED, start), [2000.0, 102.0], now);
    }

    #[test]
    fn a_small_step_ends_the_hold() {
        let start = Instant::now();
        let held = Held::new(ASKED, start);
        assert!(matches!(held.step([926.0, 110.0], start), Step::Over));
        // Within the tolerance of the point itself.
        let held = Held::new(ASKED, start);
        assert!(matches!(held.step([906.5, 101.5], start), Step::Keep(_)));
    }

    #[test]
    fn the_fifth_hop_and_a_late_one_are_left_alone() {
        let start = Instant::now();
        let mut held = Held::new(ASKED, start);
        for _ in 0..4 {
            held = again(held, HOPS[0], start);
        }
        assert!(matches!(held.step(HOPS[0], start), Step::Over));
        let held = Held::new(ASKED, start);
        let late = start + Duration::from_secs(2);
        assert!(matches!(held.step(HOPS[0], late), Step::Over));
    }
}
