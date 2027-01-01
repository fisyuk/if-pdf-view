//! What the page tells of a press on the title of a box over it, and asks of the pointer: the series of
//! presses is counted by the window, which sees every event.
//!

use std::rc::Rc;

use masonry::kurbo::Point;

/// A thing over the page whose box's title was pressed: its page and its corners.
pub type Title = (usize, [[f64; 2]; 4]);

#[derive(Clone)]
pub struct Titles {
    /// The title of a box was pressed.
    pub pressed: Rc<dyn Fn(Title)>,
    /// The title pressed in this series of presses, while it is under the pointer.
    pub now: Rc<dyn Fn() -> Option<Title>>,
    /// The title pressed is not under the pointer any more.
    pub gone: Rc<dyn Fn()>,
    /// Where the pointer is, in the window.
    pub pointer: Rc<dyn Fn() -> Option<Point>>,
}
