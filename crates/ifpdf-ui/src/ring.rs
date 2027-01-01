//! The ring of the control with the keyboard's focus: one look in
//! the whole program, but for the thin line around words that open a link.

use crate::look;
use masonry::imaging::Painter;
use masonry::kurbo::{Circle, Rect, RoundedRect, Shape, Stroke};

const WIDTH: f64 = look::size::RING;
const CORNERS: f64 = look::size::RING_CORNERS;
/// The room a control brought into view keeps above and below it, for what its ring draws past it.
pub const ROOM: f64 = 3.0;

/// The ring inside the edge of `area`.
pub fn draw(painter: &mut Painter<'_>, area: Rect) {
    stroke(painter, area.inset(-WIDTH / 2.0), CORNERS);
}

/// The ring along a circle.
pub(crate) fn round(painter: &mut Painter<'_>, circle: Circle) {
    stroke(painter, circle.bounding_box(), circle.radius);
}

fn stroke(painter: &mut Painter<'_>, middle: Rect, corners: f64) {
    let ring = RoundedRect::from_rect(middle, corners);
    painter
        .stroke(ring, &Stroke::new(WIDTH), look::color::FOCUS)
        .draw();
}
