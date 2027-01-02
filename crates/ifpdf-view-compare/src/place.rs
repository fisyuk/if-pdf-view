//! Where the second page lies on the first: `p_first = ratio * T(p_second) + shift`, in points as shown.

use std::ops::Sub;

use crate::sheet::{Fault, Sheet};

/// Points a millimeter.
pub const MM: f64 = 72.0 / 25.4;
/// Trim sizes that agree within this agree exactly, in mm.
const EXACT: f64 = 0.05;
/// Trim sizes that agree within this give a placement, in mm.
const AGREE: f64 = 0.5;
/// How far the grids may drift apart along the page, in pixels.
const DRIFT: f64 = 0.25;

/// A turn clockwise that puts the page's corner back to the origin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Turn {
    None,
    Right,
    Half,
    Left,
}

impl Turn {
    pub const ALL: [Self; 4] = [Self::None, Self::Right, Self::Half, Self::Left];

    /// Whether the sides are exchanged.
    pub fn quarter(self) -> bool {
        matches!(self, Self::Right | Self::Left)
    }

    /// The quarter turns clockwise, 0 to 3.
    pub fn quarters(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Right => 1,
            Self::Half => 2,
            Self::Left => 3,
        }
    }

    /// The turn by so many quarters clockwise.
    pub fn of_quarters(quarters: u8) -> Self {
        match quarters % 4 {
            0 => Self::None,
            1 => Self::Right,
            2 => Self::Half,
            _ => Self::Left,
        }
    }

    /// The turn that undoes this one, on the page as turned.
    pub(crate) fn back(self) -> Self {
        match self {
            Self::Right => Self::Left,
            Self::Left => Self::Right,
            same => same,
        }
    }

    /// The size of a page as turned.
    pub(crate) fn size<T>(self, [w, h]: [T; 2]) -> [T; 2] {
        if self.quarter() { [h, w] } else { [w, h] }
    }

    /// A rectangle of a page of the size `w` x `h` on the page as turned.
    pub(crate) fn rect<T: Copy + Sub<Output = T>>(
        self,
        [x0, y0, x1, y1]: [T; 4],
        [w, h]: [T; 2],
    ) -> [T; 4] {
        match self {
            Self::None => [x0, y0, x1, y1],
            Self::Right => [h - y1, x0, h - y0, x1],
            Self::Half => [w - x1, h - y1, w - x0, h - y0],
            Self::Left => [y0, w - x1, y1, w - x0],
        }
    }

    /// The samples of a window `w` wide, turned; the row length of the result with them.
    pub(crate) fn samples<T: Copy>(self, from: &[T], w: usize, out: &mut Vec<T>) -> usize {
        out.clear();
        let columns = |x: usize| from.iter().skip(x).step_by(w.max(1)).copied();
        match self {
            Self::None => out.extend_from_slice(from),
            Self::Half => out.extend(from.iter().rev().copied()),
            Self::Right => (0..w).for_each(|x| out.extend(columns(x).rev())),
            Self::Left => (0..w).rev().for_each(|x| out.extend(columns(x))),
        }
        if self.quarter() {
            from.len() / w.max(1)
        } else {
            w
        }
    }
}

/// Where the second page lies on the first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub turn: Turn,
    /// Points as shown of the first page.
    pub shift: [f64; 2],
    /// How many times larger the second page is shown; the second file is drawn at `ratio * ppi`.
    pub ratio: f64,
}

/// How far a placement can be trusted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Trust {
    /// The place is known to the pixel and no other was found that fits. Of made pages placed by the picture none was
    /// sure and wrong at 150 and 300 ppi; at 600 one of 288 was, a small blank with a line of text; at 1200, the pages
    /// of the same size in millimeters as at 300, none of 288 was.
    ///
    /// Not covered: trim boxes that agree exactly and a second page turned by half that is alike in both turns but for
    /// a little. Equal trims mean no turn unless the picture says better, for a page that is the same in both turns
    /// must not be in doubt. Of such made pages turned by half 72 of 72 were told with artwork, artwork over dots and
    /// fine text, but 21 of 24 blanks with a line of text and 7 of 24 symmetric pages with one; the others were sure
    /// in the wrong turn.
    Sure,
    /// Another place may be the right one. With neither reason there was too little to go by: paper, a common part
    /// under 256 px across, a tile that was not there. An answer in doubt may lie far off, so let the user place the
    /// page.
    Doubtful {
        /// Another turn fits as well: that placement, ready to be compared under.
        turn: Option<Placement>,
        /// The same turn fits at another shift too, as over a pattern or in a layout of equal labels. Also set where
        /// nothing repeats, but the places do not agree on one shift or the best one lies at the edge of the 3 mm looked
        /// at: artwork moved further inside its trim comes out here, and asking with [`ByTrim::No`] finds it.
        repeat: bool,
    },
}

/// A placement found by [`by_picture`](crate::by_picture).
///
/// Where the trims agree exactly the shift is theirs, and artwork moved inside its trim is a difference to be told.
/// Where they agree less well the shift is the picture's, which takes up artwork moved inside its trim by up to 3 mm:
/// compare the placement with the one of that turn in [`ByTrim::Turns`], and tell a distance over 0.5 mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub placement: Placement,
    pub trust: Trust,
}

/// What the trim boxes tell. They never choose the turn: a rectangle agrees with itself turned by half as well.
#[derive(Debug, Clone, PartialEq)]
pub enum ByTrim {
    /// Each turn in which the sides agree within 0.5 mm, the centers on each other: no turn and half; or right and
    /// left; or all four in this order. The picture chooses, see [`by_picture`](crate::by_picture). Where no turn is
    /// among them, a caller may compare under it at once and ask when both overviews are whole.
    Turns(Vec<Trimmed>),
    /// They tell nothing: the picture alone places the page. Also what to ask with for a page that lies elsewhere than
    /// its trims do.
    No,
}

/// A placement by the trim boxes in one turn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trimmed {
    pub placement: Placement,
    /// Whether the sides agree within 0.05 mm in this turn.
    pub exact: bool,
}

/// Places the second page by the trim boxes, the second's sizes times the ratio.
pub fn by_trim(first: &Sheet, second: &Sheet, ratio: f64) -> ByTrim {
    let known = first.check().is_ok() && second.check().is_ok() && ratio.is_finite() && ratio > 0.0;
    let (Some(a), Some(b), true) = (first.trim, second.trim, known) else {
        return ByTrim::No;
    };
    let by = |turn: Turn| {
        let off = apart(a, b, turn, ratio);
        let [l, t, r, d] = turn.rect(b, second.extent());
        let center = |low: f64, high: f64| (low + high) / 2.0;
        let shift = [
            center(a[0], a[2]) - ratio * center(l, r),
            center(a[1], a[3]) - ratio * center(t, d),
        ];
        (off <= AGREE).then_some(Trimmed {
            placement: Placement { turn, shift, ratio },
            exact: off <= EXACT,
        })
    };
    let turns = [Turn::None, Turn::Half, Turn::Right, Turn::Left];
    let agreed: Vec<Trimmed> = turns.into_iter().filter_map(by).collect();
    if agreed.is_empty() {
        ByTrim::No
    } else {
        ByTrim::Turns(agreed)
    }
}

/// A rectangle of pixels moved.
pub(crate) fn moved([x0, y0, x1, y1]: [i64; 4], [x, y]: [i64; 2]) -> [i64; 4] {
    [x0 + x, y0 + y, x1 + x, y1 + y]
}

/// The width and height of a trim box.
fn trim_size([l, t, r, b]: [f64; 4]) -> [f64; 2] {
    [r - l, b - t]
}

/// How far the sizes of two trim boxes are apart as placed, on the worse side, in mm.
fn apart(first: [f64; 4], second: [f64; 4], turn: Turn, ratio: f64) -> f64 {
    let [w, h] = trim_size(first);
    let [x, y] = turn.size(trim_size(second));
    (w - ratio * x).abs().max((h - ratio * y).abs()) / MM
}

/// The sizes in mm of two trim boxes that differ as placed; none where they agree or one is missing.
pub fn unlike_trims(first: &Sheet, second: &Sheet, at: &Placement) -> Option<[[f64; 2]; 2]> {
    let (a, b) = (first.trim?, second.trim?);
    let mm = |box_: [f64; 4]| trim_size(box_).map(|v| v / MM);
    (apart(a, b, at.turn, at.ratio) > EXACT).then(|| [mm(a), mm(b)])
}

/// Refuses resolutions whose pixels would drift apart along a page of `side` pixels.
pub(crate) fn check_grid(
    first_ppi: u32,
    second_ppi: u32,
    ratio: f64,
    side: u32,
) -> Result<(), Fault> {
    if !ratio.is_finite() || ratio <= 0.0 {
        return Err(Fault::Value);
    }
    let scale = ratio * f64::from(first_ppi) / f64::from(second_ppi);
    if (scale - 1.0).abs() * f64::from(side) <= DRIFT {
        Ok(())
    } else {
        Err(Fault::Grid)
    }
}
