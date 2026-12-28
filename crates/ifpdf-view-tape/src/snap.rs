//! What an end of the Tape Measure snaps to: View's
//! [`Query::Snap`] in a window during one request, the answer kept under the key it was asked by,
//! and the switch, one for the application.

use ifpdf_view_extension::{Answer, Failure, PagePoint, Query, Reach, SnapPlace};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::guest::out_of_place;

/// The settings of `tape.snap`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SnapSettings {
    /// Whether an end snaps to a line, a corner or a page box near it.
    pub on: bool,
}

/// The switch as stored: a value missing or not of its form is its default, on.
pub(crate) fn switch(stored: &Value) -> bool {
    stored.get("snap").and_then(Value::as_bool).unwrap_or(true)
}

/// The stored form of the switch, the one [`switch`] reads: only a value off its default.
pub(crate) fn stored(on: bool) -> Value {
    if on {
        json!({})
    } else {
        json!({ "snap": false })
    }
}

/// View's [`Query::Snap`] in a window during one request; the first failure of a query is kept and
/// ends the request, and asks nothing more.
pub(crate) struct Places<'a> {
    pub reach: &'a mut dyn Reach,
    pub window: u64,
    /// The switch.
    pub on: bool,
    pub failed: Option<Failure>,
}

impl Places<'_> {
    /// The place near the shown point `at`, with `along` on the line at that many degrees alone;
    /// none with nothing near.
    pub(crate) fn near(&mut self, at: [f64; 2], along: Option<f64>) -> Option<SnapPlace> {
        if self.failed.is_some() {
            return None;
        }
        let window = self.window;
        match self.reach.ask(Query::Snap { window, at, along }) {
            Ok(Answer::Snap(place)) => place,
            Ok(_) => {
                self.failed = Some(out_of_place("snap"));
                None
            }
            Err(failure) => {
                self.failed = Some(failure);
                None
            }
        }
    }
}

/// What asks: an end, with Shift on its ray from the other one, `fixed`; or the held line carried
/// whole, taken at a shown point, with Shift along one side of the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Asked {
    End {
        fixed: Option<PagePoint>,
        shift: bool,
    },
    Whole {
        taken: [f64; 2],
        shift: bool,
    },
}

/// The key of a kept answer: the event's surface point, the free place there (shown points; of a
/// line carried whole the pointer's), a logical pixel in shown points, the tape's epoch, the thing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SnapKey {
    pub surface: [f64; 2],
    pub free: [f64; 2],
    pub pixel: f64,
    pub epoch: u64,
    pub asked: Asked,
}

/// A kept answer, `None` free. Caught: where the end stands, or the move that brings an end of the
/// line there; then the place itself and what is there. Shown points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Snapped {
    pub key: SnapKey,
    pub answer: Option<([f64; 2], SnapPlace)>,
}
