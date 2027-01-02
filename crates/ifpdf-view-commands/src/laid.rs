//! How one page lies on another: in quarter turns, mirrored or
//! not, of any size, moved. The one sum by which the program lays a page on a page: no window, no
//! view and no zoom has a part in it.

use crate::view::Orientation;

/// An own point of a point of the other's page: turned and mirrored about the page's top left
/// corner, `size` times as large, then moved by `shift`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Laid {
    /// How much larger the other's page is on the own one.
    pub size: f64,
    /// Of the front alone.
    pub turn: Orientation,
    /// Own points.
    pub shift: [f64; 2],
}

/// A product of scales that stays a scale.
pub(crate) fn zoomed(by: f64) -> f64 {
    by.clamp(f64::MIN_POSITIVE, f64::MAX)
}

impl Laid {
    /// The own point of `at` of the other's page.
    pub(crate) fn at(self, at: [f64; 2]) -> [f64; 2] {
        let [x, y] = self.way(at);
        [x + self.shift[0], y + self.shift[1]]
    }

    /// The own way of a way on the other's page: [`Laid::at`] without the shift.
    pub(crate) fn way(self, at: [f64; 2]) -> [f64; 2] {
        self.turn.way(at).map(|along| self.size * along)
    }

    /// The own bounds of a box of the other's page: left, top, right and bottom, as its own.
    pub(crate) fn over(self, [left, top, right, bottom]: [f64; 4]) -> [f64; 4] {
        let ([x0, y0], [x1, y1]) = (self.at([left, top]), self.at([right, bottom]));
        [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)]
    }

    /// This, then `next`: with this one of B to A and `next` of C to B, that of C to A.
    pub(crate) fn then(self, next: Laid) -> Laid {
        Laid {
            size: zoomed(self.size * next.size),
            turn: next.turn.after(self.turn),
            shift: next.at(self.shift),
        }
    }

    /// How the other lies on this one.
    pub(crate) fn inverse(self) -> Laid {
        let back = Laid {
            size: zoomed(1.0 / self.size),
            turn: self.turn.undone(),
            shift: [0.0, 0.0],
        };
        Laid {
            shift: back.way(self.shift.map(|along| 0.0 - along)),
            ..back
        }
    }

    /// The same told from the corners of the two pages, of one told from the corners of their crop
    /// boxes, which stand at `own` and `other` on them.
    pub(crate) fn on_pages(self, own: [f64; 2], other: [f64; 2]) -> Laid {
        let [x, y] = self.between_corners(own, other);
        Laid {
            shift: [self.shift[0] + x, self.shift[1] + y],
            ..self
        }
    }

    /// [`Laid::on_pages`] undone.
    pub(crate) fn on_crops(self, own: [f64; 2], other: [f64; 2]) -> Laid {
        let [x, y] = self.between_corners(own, other);
        Laid {
            shift: [self.shift[0] - x, self.shift[1] - y],
            ..self
        }
    }

    /// By how much the shift of the two differs: the other page is turned about its own corner and
    /// not about its crop box's.
    fn between_corners(self, own: [f64; 2], other: [f64; 2]) -> [f64; 2] {
        let [x, y] = self.way(other);
        [own[0] - x, own[1] - y]
    }
}
