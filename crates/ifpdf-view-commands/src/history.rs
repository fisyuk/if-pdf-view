//! The places a window's view has shown:
//! Previous and Next View go through them. A place counts once the view has
//! stood still for a second, found out by the clock when the next move begins, so nothing waits
//! for it.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use ifpdf_view_document::Tilt;

use crate::link::{leaned, swung};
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
    /// The angle the page is shown turned by: written where there is one alone, so that the place of an
    /// upright page reads as it did before there were angles.
    #[serde(default, skip_serializing_if = "upright", with = "thousandths")]
    pub tilt: Tilt,
    /// The page point at the middle of the area, from the crop box's top left (`View::told`); none
    /// without a page size.
    pub center: Option<[f64; 2]>,
}

fn upright(tilt: &Tilt) -> bool {
    *tilt == Tilt::NONE
}

/// An angle as its thousandths of a degree. One past what there is, in a file somebody else wrote, is
/// none.
mod thousandths {
    use ifpdf_view_document::Tilt;
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(tilt: &Tilt, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_i32(tilt.thousandths())
    }

    pub(super) fn deserialize<'a, D: Deserializer<'a>>(from: D) -> Result<Tilt, D::Error> {
        Ok(Tilt::of(i32::deserialize(from)?).unwrap_or_default())
    }
}

impl Spot {
    /// Whether `other` looks the same to within `pixels` logical pixels. Fit to Window of one
    /// page is one place at every size of the window.
    pub(crate) fn near(&self, other: &Spot, pixels: f64) -> bool {
        let look = |of: &Spot| (of.page, of.orientation, of.tilt);
        if look(self) != look(other) {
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

    /// This place of a view that took `by` before its own orientation, and whose page turned by so many
    /// thousandths of a degree clockwise: the same artwork seen the same way, turned with the page.
    pub(crate) fn turned(self, by: Orientation, swing: i32) -> Spot {
        let (quarter, tilt) = leaned(self.tilt, swing);
        let swing = tilt.thousandths() - self.tilt.thousandths();
        Spot {
            orientation: self.orientation.after(by).after(quarter),
            tilt,
            center: self.center.map(|at| swung(at, swing)),
            ..self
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

    /// The view was turned or mirrored against the files linked with it:
    /// each place kept goes with it ([`Spot::turned`]), so that going back to one
    /// undoes no such turn.
    pub(crate) fn turn(&mut self, by: Orientation, swing: i32) {
        for spot in self.behind.iter_mut().chain(&mut self.ahead) {
            *spot = spot.turned(by, swing);
        }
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
            tilt: Tilt::NONE,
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

    /// the place of an upright page is written as it was before there were
    /// angles and one written then is read; an angle comes back, one past what there is is none.
    #[test]
    fn an_upright_place_is_written_as_before() {
        /// The fields of a place as they were.
        #[derive(Serialize)]
        struct Before {
            page: usize,
            zoom: Zoom,
            scale: f64,
            orientation: Orientation,
            center: Option<[f64; 2]>,
        }
        let here = at(40.0);
        let before = serde_json::to_string(&Before {
            page: here.page,
            zoom: here.zoom,
            scale: here.scale,
            orientation: here.orientation,
            center: here.center,
        });
        let before = before.expect("written");
        assert_eq!(serde_json::to_string(&here).expect("written"), before);
        let read = |text: &str| serde_json::from_str::<Spot>(text).expect("read");
        assert_eq!(read(&before), here);

        let leaning = Spot {
            tilt: Tilt::of(-300).expect("within 45 degrees"),
            ..here
        };
        let text = serde_json::to_string(&leaning).expect("written");
        assert_eq!(read(&text), leaning);
        assert!(!leaning.near(&here, 1.0), "another place");
        assert_eq!(read(&text.replace("-300", "90000")), here);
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
