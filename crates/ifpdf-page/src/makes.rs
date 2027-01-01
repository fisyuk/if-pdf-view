//! The makers of declared content, given to the page by the program above:
//! a tool's box, the boxes beside found things and the
//! mark of a wait hold kinds of content only that program makes.

use ifpdf_view_commands::{Content, Invocation, Texts};
use masonry::core::{NewWidget, Widget, WidgetId, WidgetMut};

use crate::over::Lays;

/// Functions, so nothing of a page is kept in them and they are copied.
#[derive(Clone, Copy)]
pub struct Makes {
    /// One item by itself.
    pub one: fn(&Texts, &Content) -> Made,
    /// The maker of the items of one box: the column their details share is counted once for all.
    pub among: for<'a> fn(&'a Texts, &'a [Content]) -> Among<'a>,
    /// From one content to another in place: an edit for each of [`Made::set`], in their order; none
    /// where other widgets are needed.
    pub again: fn(&Texts, &Content, &Content) -> Option<Vec<Edit>>,
    /// What lies over the page.
    pub over: Lays,
}

/// The maker [`Makes::among`] gives for one box.
pub type Among<'a> = Box<dyn Fn(&'a Content) -> Made + 'a>;

pub struct Made {
    pub widget: NewWidget<dyn Widget>,
    /// Its acting widgets, and what each runs; none for one that acts and runs nothing.
    pub runs: Vec<(WidgetId, Option<Invocation>)>,
    /// Those set in place.
    pub set: Vec<WidgetId>,
}

/// What brings a widget to another text in place.
pub type Edit = Box<dyn FnOnce(WidgetMut<'_, dyn Widget>) + Send>;
