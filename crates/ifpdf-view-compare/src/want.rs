//! Where the second page lies on the first, as the person asked for it: by the trims and the picture, in a turn, or by
//! hand. Plain calculation, for a job.

use crate::place::{ByTrim, MM, Placement, Trimmed, Trust, Turn, by_trim};
use crate::sheet::{Fault, Sheet};
use crate::vote::{Page, by_picture};

/// How far the picture's place may lie from the trims' and not be told, in mm.
const SHIFTED: f64 = 0.5;

/// By what the second page is to be placed.
#[derive(Clone, Debug, PartialEq)]
pub enum Want {
    /// The trims, then the picture.
    Picture,
    /// In this turn.
    Turn(Turn),
    /// As the person has set it, off by up to 3 mm; with `exact`, the trust it had before, exactly so.
    Hand {
        placement: Placement,
        exact: Option<Trust>,
    },
}

/// By what it was placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Trim,
    Artwork,
    Hand,
}

/// Where the second page was found to lie.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// What was asked for.
    pub of: Want,
    pub placement: Placement,
    pub trust: Trust,
    pub by: By,
    /// How far it lies from the trims' place of the same turn, in mm, where that is to be told.
    pub shifted: Option<f64>,
    /// How far the artwork took it from the place set by hand, in mm, where that is over a pixel.
    pub moved: Option<f64>,
}

/// How far two places of one turn lie apart, in mm.
fn apart(a: &Placement, b: &Placement) -> f64 {
    let ([ax, ay], [bx, by]) = (a.shift, b.shift);
    (ax - bx).hypot(ay - by) / MM
}

/// The place in a turn that the trims tell nothing of: the middle of the one page on that of the other.
fn middle(first: &Sheet, second: &Sheet, turn: Turn) -> Placement {
    let [w, h] = first.extent();
    let [sw, sh] = second.extent();
    let [sw, sh] = if turn.quarter() { [sh, sw] } else { [sw, sh] };
    Placement {
        turn,
        shift: [(w - sw) / 2.0, (h - sh) / 2.0],
        ratio: 1.0,
    }
}

/// Places the second page; `before` is the place it had. None where `stopped` said so.
pub fn find_place(
    want: &Want,
    [first, second]: &[Sheet; 2],
    pages: [Page; 2],
    before: Option<&Place>,
    stopped: &dyn Fn() -> bool,
) -> Result<Option<Place>, Fault> {
    let trims = by_trim(first, second, 1.0);
    let of_turn = |turn: Turn| match &trims {
        ByTrim::Turns(turns) => turns.iter().find(|of| of.placement.turn == turn).copied(),
        ByTrim::No => None,
    };
    let [one, other] = pages;
    let picture = |trims: &ByTrim| by_picture(trims, 1.0, one, other, stopped);
    let alone = |of: Trimmed| ByTrim::Turns(vec![of]);
    let (placed, by_hand) = match want {
        Want::Picture => (picture(&trims)?, None),
        Want::Turn(turn) => {
            if let Some((placement, trust)) = ready(before, *turn) {
                return Ok(Some(told(want, (placement, trust), of_turn(*turn), None)));
            }
            let of = of_turn(*turn).unwrap_or_else(|| Trimmed {
                placement: middle(first, second, *turn),
                exact: false,
            });
            (picture(&alone(of))?, None)
        }
        Want::Hand {
            placement,
            exact: Some(trust),
        } => {
            let placed = (*placement, *trust);
            let mut place = told(want, placed, None, Some(*placement));
            place.moved = None;
            return Ok(Some(place));
        }
        Want::Hand {
            placement,
            exact: None,
        } => {
            let of = Trimmed {
                placement: *placement,
                exact: false,
            };
            (picture(&alone(of))?, Some(*placement))
        }
    };
    Ok(placed.map(|placed| {
        let trimmed = of_turn(placed.placement.turn);
        let mut place = told(want, (placed.placement, placed.trust), trimmed, by_hand);
        // Under a pixel nothing is told of a place by hand.
        let pixel = 25.4 / f64::from(first.ppi.max(1));
        place.moved = place.moved.filter(|moved| *moved > pixel);
        place
    }))
}

/// The other turn that the search gave ready beside the one it took, and the one it took beside it.
fn ready(before: Option<&Place>, turn: Turn) -> Option<(Placement, Trust)> {
    let before = before?;
    match before.trust {
        Trust::Doubtful {
            turn: Some(ready),
            repeat,
        } if ready.turn == turn => {
            let turn = Some(before.placement);
            Some((ready, Trust::Doubtful { turn, repeat }))
        }
        _ => None,
    }
}

/// The place with what is told of it.
fn told(
    want: &Want,
    (placement, trust): (Placement, Trust),
    trimmed: Option<Trimmed>,
    by_hand: Option<Placement>,
) -> Place {
    let off = trimmed.map(|of| (of.exact, apart(&of.placement, &placement)));
    let by = match off {
        _ if by_hand.is_some() => By::Hand,
        Some((true, _)) => By::Trim,
        _ => By::Artwork,
    };
    let shifted = off.filter(|(exact, off)| !*exact && *off > SHIFTED && by_hand.is_none());
    Place {
        of: want.clone(),
        placement,
        trust,
        by,
        shifted: shifted.map(|(_, off)| off),
        moved: by_hand.map(|by_hand| apart(&by_hand, &placement)),
    }
}
