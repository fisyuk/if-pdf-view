//! The second press of a double click in a window with rows, and what such a press may not run.

use std::cell::{Cell, RefCell};

use ifpdf_program::Invocation;
use masonry::core::{PointerEvent, WidgetId};

use ifpdf_ui::list_row::RowClick;

/// The second press of a double click on a row whose command showed a place, taken by the root of a
/// window with rows before a widget sees it: the first press may have made the list anew, so
/// that another row or a button stands under the pointer now. And the presses of a series whose first
/// took its control from under the pointer: they run nothing. Shared by the root and what the window
/// keeps beside its widgets.
#[derive(Default)]
pub struct SecondPress {
    /// What the row pressed last runs; none once anything else is pressed.
    row: RefCell<Option<Invocation>>,
    /// Whether that showed the place the window was brought to last, as of the last refresh.
    leads: Cell<bool>,
    /// The press now under way is one: the root lets no widget be found under it.
    taken: Cell<bool>,
    /// The control of a panel that acted last in this series of presses, and the title of a pop-up over
    /// the page, by its thing's page and corners.
    control: Cell<Option<WidgetId>>,
    title: Cell<Option<Title>>,
    /// It is no longer under the pointer: the presses of its series run nothing.
    misses: Cell<bool>,
}

/// A thing over the page whose pop-up's title was pressed: its page and its corners.
pub type Title = (usize, [[f64; 2]; 4]);

/// Such a press, of the row that runs this.
#[derive(Debug)]
pub struct PressedAgain(pub Invocation);

impl SecondPress {
    /// A row that runs `run` was clicked.
    pub fn clicked(&self, run: Option<&Invocation>) {
        self.row.replace(run.cloned());
    }

    /// The control `widget` acted.
    pub fn acted(&self, widget: WidgetId) {
        self.control.set(Some(widget));
    }

    /// The title of a pop-up over the page was pressed.
    pub fn titled(&self, title: Title) {
        self.title.set(Some(title));
    }

    /// The control that acted, to be looked for after a refresh.
    pub fn control(&self) -> Option<WidgetId> {
        self.control.get()
    }

    pub fn title(&self) -> Option<Title> {
        self.title.get()
    }

    /// After a refresh: the control that acted is `now`, or not under the pointer any more.
    pub fn stands(&self, now: Option<WidgetId>) {
        self.control.set(now);
        if now.is_none() {
            self.misses.set(true);
        }
    }

    /// The title pressed is not under the pointer any more.
    pub fn untitled(&self) {
        self.title.set(None);
        self.misses.set(true);
    }

    /// A refresh: `by` showed the place the window was brought to last.
    pub fn brought(&self, by: Option<&Invocation>) {
        self.leads
            .set(by.is_some() && self.row.borrow().as_ref() == by);
    }

    /// The root sees `event` before it goes to a widget. A press with Control goes there: it may be a
    /// right click.
    pub fn capture(&self, event: &PointerEvent) -> Option<PressedAgain> {
        self.taken.set(false);
        let PointerEvent::Down(down) = event else {
            return None;
        };
        let second = RowClick::of(down).is_some_and(|click| click.again && !click.control);
        if second && self.leads.get() {
            self.taken.set(true);
            return self.row.borrow().clone().map(PressedAgain);
        }
        self.row.take();
        self.leads.set(false);
        if down.state.count > 1 {
            self.taken.set(self.misses.get());
        } else {
            self.misses.set(false);
            self.control.set(None);
            self.title.set(None);
        }
        None
    }

    /// Whether the search for the widget under the pointer is that of a press taken: once a press, for
    /// the hover is searched for the same way after it.
    pub fn hides(&self) -> bool {
        self.taken.take()
    }
}
