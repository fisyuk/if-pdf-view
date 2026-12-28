//! The places a window's view has shown:
//! Previous and Next View go through them. A place counts once the view has
//! stood still for a second, found out by the clock when the next move begins, so nothing waits
//! for it.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::view::{Orientation, Zoom};

/// How long a view stands still to count as looked at.
const LOOKED: Duration = Duration::from_secs(1);
/// The places kept behind.
const KEPT: usize = 100;

/// A place of the document, as the window shows it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Spot {
    pub page: usize,
    pub zoom: Zoom,
    /// The scale the zoom gave: only to tell two spots apart.
    pub scale: f64,
    pub orientation: Orientation,
    /// The page point at the middle of the area, from the crop box's top left (`View::told`); none
    /// without a page size.
    pub center: Option<[f64; 2]>,
}

impl Spot {
    /// Whether `other` looks the same to within `pixels` logical pixels. Fit to Window of one
    /// page is one place at every size of the window.
    pub(crate) fn near(&self, other: &Spot, pixels: f64) -> bool {
        if self.page != other.page || self.orientation != other.orientation {
            return false;
        }
        if self.zoom == Zoom::Fit && other.zoom == Zoom::Fit {
            return true;
        }
        (self.scale - other.scale).abs() <= 1e-6
            && match (self.center, other.center) {
                (Some(a), Some(b)) => a
                    .into_iter()
                    .zip(b)
                    .all(|(a, b)| (a - b).abs() * self.scale <= pixels),
                (None, None) => true,
                _ => false,
            }
    }
}

/// The places of one window in its document.
#[derive(Clone, Debug, Default)]
pub(crate) struct History {
    behind: VecDeque<Spot>,
    ahead: Vec<Spot>,
    /// When the view last moved; `None` while it stands where an opening or a step put it.
    since: Option<Instant>,
}

impl History {
    /// The view moved from `from` at `now`.
    pub(crate) fn leave(&mut self, from: Spot, now: Instant) {
        let looked = self
            .since
            .is_none_or(|at| now.saturating_duration_since(at) >= LOOKED);
        if looked && self.behind.back().is_none_or(|last| !last.near(&from, 1.0)) {
            self.behind.push_back(from);
            if self.behind.len() > KEPT {
                self.behind.pop_front();
            }
        }
        self.ahead.clear();
        self.since = Some(now);
    }

    /// The spot to go to from `here`, back or forward; `here` is kept the other way.
    pub(crate) fn step(&mut self, here: Spot, back: bool) -> Option<Spot> {
        loop {
            let to = if back {
                self.behind.pop_back()
            } else {
                self.ahead.pop()
            }?;
            if to.near(&here, 1.0) {
                continue;
            }
            if back {
                self.ahead.push(here);
            } else {
                self.behind.push_back(here);
            }
            self.since = None;
            return Some(to);
        }
    }

    /// These places without those on pages past the last of `pages`.
    pub(crate) fn within(&self, pages: usize) -> History {
        let mut within = self.clone();
        within.behind.retain(|spot| spot.page <= pages);
        within.ahead.retain(|spot| spot.page <= pages);
        within
    }

    /// As if the view had stood still for long: the next move is a step of its own.
    pub(crate) fn settle(&mut self) {
        self.since = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Page 1 at a fixed scale of 2, `x` logical pixels along.
    fn at(x: f64) -> Spot {
        Spot {
            page: 1,
            zoom: Zoom::Scale(2.0),
            scale: 2.0,
            orientation: Orientation::default(),
            center: Some([x / 2.0, 100.0]),
        }
    }

    /// Every place behind `here`, the nearest first.
    fn behind(history: &History, mut here: Spot) -> Vec<Spot> {
        let mut history = history.clone();
        std::iter::from_fn(|| {
            here = history.step(here, true)?;
            Some(here)
        })
        .collect()
    }

    /// what is one step, by a clock of the test's own.
    #[test]
    fn places_by_the_clock() {
        let start = Instant::now();
        let ms = |ms| start + Duration::from_millis(ms);

        // 200 moves 16 ms apart are one step; a pause of a second makes the next.
        let mut history = History::default();
        for n in 0..200_u32 {
            history.leave(at(f64::from(n) * 5.0), ms(16 * u64::from(n)));
        }
        let drag_end = at(1000.0);
        assert_eq!(behind(&history, drag_end), [at(0.0)]);
        let last = 16 * 199;
        history.leave(drag_end, ms(last + 1000));
        history.leave(at(1100.0), ms(last + 1999));
        let here = at(1200.0);
        assert_eq!(behind(&history, here), [drag_end, at(0.0)]);

        // The first move after a step, made at once, keeps the step's place and drops what was
        // ahead.
        assert_eq!(history.step(here, true), Some(drag_end));
        history.leave(drag_end, ms(last + 2000));
        let aside = at(5000.0);
        assert_eq!(history.step(aside, false), None);
        assert_eq!(behind(&history, aside), [drag_end, at(0.0)]);

        // Place 101 pushes the first out.
        let mut history = History::default();
        for n in 0..101_u32 {
            history.leave(at(f64::from(n) * 10.0), ms(1000 * u64::from(n)));
        }
        let kept = behind(&history, at(5000.0));
        assert_eq!((kept.len(), kept.last()), (100, Some(&at(10.0))));

        // A place met again within a pixel is not stepped to, nor Fit from Fit at another scale.
        let fit = |scale| Spot {
            zoom: Zoom::Fit,
            scale,
            ..at(0.0)
        };
        for (left, met) in [(at(40.0), at(40.9)), (fit(1.0), fit(0.5))] {
            let mut history = History::default();
            history.leave(at(400.0), start);
            history.leave(left, ms(1000));
            assert_eq!(history.step(met, true), Some(at(400.0)), "{met:?}");
        }
    }
}
