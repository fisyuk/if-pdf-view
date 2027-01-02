//! What stands in the middle of a window's frame: the one place where the frame is tied to the page, or to
//! the panel of a program without a document.

use std::rc::Rc;
use std::time::Instant;

pub(crate) use ifpdf_page::body::Body;
use ifpdf_page::body::Words;
pub(crate) use ifpdf_page::page::Under;
use ifpdf_page::page::{self, Page};
use ifpdf_ui::root::Tree;
use ifpdf_view_commands::timing::Paint;
use ifpdf_view_commands::{Display, Text, Texts, WindowId};
use masonry::core::{ErasedAction, NewWidget, Widget, WidgetId};
use masonry::widgets::Flex;

use crate::canvas::{CanvasPressed, CanvasRun};
use crate::frame::{Focus, OPTIONS, key};
use crate::hold::Pointer;
use crate::middle_panel::MiddlePanel;
use crate::page_fields::Fields;
use crate::second_press::SecondPress;
use crate::shell::{Input, Shell};
use crate::widgets::compare_bar::COMPARE;
use crate::{content, page_ties};

/// What stands in the middle of a window, and all the frame asks of it: the page is asked by plain
/// values, and the session, the shell and the frame's own input are this side of it. Shared with the
/// root, which asks only for what never changes: an edit of the tree lays the root out.
pub(crate) enum Middle {
    /// The page: one to three files side by side, or the empty view.
    Page(Page, Fields),
    /// A panel of the program: the window has no document.
    Panel(Box<MiddlePanel>),
}

/// What the frame shares with the page: the second press of a double click and the pointer's place.
pub(crate) type Shared<'a> = (&'a Rc<SecondPress>, &'a Rc<Pointer>);

/// The words of the empty view: its line and its button.
fn words(texts: &Texts) -> Words {
    let word = |id| content::text(texts, &Text::Key(key(id)));
    Words {
        empty: word("view-empty"),
        open: word("view-open"),
    }
}

impl Middle {
    /// The page's middle with one pane, its widget and the fields it has in the tool bar.
    pub(crate) fn page(
        texts: &Texts,
        (second, pointer): Shared<'_>,
    ) -> (NewWidget<Flex>, Vec<NewWidget<dyn Widget>>, Middle) {
        let titles = page_ties::titles(second, pointer);
        let (center, page) = Page::new(&words(texts), page_ties::makes(), titles);
        let (widgets, fields) = Fields::new(texts);
        (center, widgets, Middle::Page(page, fields))
    }

    /// Its own words set again: the language changed.
    pub(crate) fn set_words(&self, tree: &mut impl Tree, texts: &Texts) {
        // A panel's are its program's, which its own refresh sets.
        if let Middle::Page(page, _) = self {
            page.say(tree, &words(texts));
        }
    }

    /// Its fields in the tool bar; a middle without a page has none.
    pub(crate) fn fields(&self) -> Option<Fields> {
        match self {
            Middle::Page(_, fields) => Some(*fields),
            Middle::Panel(_) => None,
        }
    }

    /// The same where `id` is one of them.
    pub(crate) fn fields_of(&self, id: WidgetId) -> Option<Fields> {
        self.fields().filter(|fields| fields.ids().contains(&id))
    }

    /// The height of the band over it, where the tool options are: over a panel there is none, and nothing
    /// is painted there.
    pub(crate) fn band(&self) -> f64 {
        match self {
            Middle::Page(..) => OPTIONS,
            Middle::Panel(_) => 0.0,
        }
    }

    /// What the root tells of its place at each layout; a panel asks for nothing.
    pub(crate) fn under(&self) -> Option<Under> {
        match self {
            Middle::Page(page, _) => Some(page.under()),
            Middle::Panel(_) => None,
        }
    }

    /// Gives it what the frame shares, at the first refresh; a panel has it from the start.
    pub(crate) fn share(&self, tree: &mut impl Tree) {
        if let Middle::Page(page, _) = self {
            page.share(tree);
        }
    }

    /// The bodies of the panes, from the left.
    pub(crate) fn bodies(&self) -> Vec<Body> {
        match self {
            Middle::Page(page, _) => page.bodies(),
            Middle::Panel(_) => Vec::new(),
        }
    }

    /// It is brought to what `window` shows; `false` where the session closed the window.
    pub(crate) fn refresh(
        &self,
        tree: &mut (impl Tree + Focus),
        shell: &mut Shell,
        window: WindowId,
    ) -> bool {
        let page = match self {
            Middle::Page(page, _) => page,
            Middle::Panel(panel) => return panel.refresh(tree, shell, window),
        };
        let stands = refresh_panes(tree, shell, window, &self.bodies());
        page.find_canvases(tree);
        stands
    }

    /// The canvases over its pages, or the one of its panel.
    pub(crate) fn canvases(&self) -> Vec<WidgetId> {
        match self {
            Middle::Page(page, _) => page.canvases(),
            Middle::Panel(panel) => panel.canvas().into_iter().collect(),
        }
    }

    /// The widget a pop-up that names a place of the document hangs at.
    pub(crate) fn surface(&self) -> WidgetId {
        match self {
            Middle::Page(page, _) => page.surface(),
            Middle::Panel(panel) => panel.root(),
        }
    }

    /// What an action asks for; the action itself back where it is not of the middle. A panel's comes back
    /// too: [`MiddlePanel::input_of`] is asked last, once no part of the frame has the widget.
    pub(crate) fn input_of(
        &self,
        widget: WidgetId,
        action: ErasedAction,
    ) -> Result<Input, ErasedAction> {
        if action.is::<CanvasPressed>() {
            return Ok(Input::CanvasPressed);
        }
        let Middle::Page(page, _) = self else {
            return Err(action);
        };
        let action = match action.downcast::<CanvasRun>() {
            Ok(run) => return Ok(Input::Run(run.0)),
            Err(action) => action,
        };
        page.act(widget, action).map(page_ties::input)
    }

    /// The panel in it; none where it is the page, which has no field of its own, no list and nothing that
    /// scrolls to the focus, and asks for its refreshes by its jobs.
    pub(crate) fn panel(&self) -> Option<&MiddlePanel> {
        match self {
            Middle::Page(..) => None,
            Middle::Panel(panel) => Some(panel),
        }
    }

    /// Whether its panes hold other documents than `now`. One that has followed no tab yet has the
    /// one of its window: what is told of the window goes by its first area.
    pub(crate) fn differs(&self, now: &[WindowId]) -> bool {
        let Middle::Page(page, _) = self else {
            return false;
        };
        let has = page.documents();
        let first = has.iter().all(Option::is_none);
        !(first && now.len() == 1) && !has.into_iter().eq(now.iter().copied().map(Some))
    }

    /// As many bodies as the window of `now`, its active document, has panes, each with the area it is
    /// going to be laid out in and the window's `display`, before anything polls: a tab that has not taken
    /// them while hidden learns them here. `compared`: the comparison bar stands over it still.
    pub(crate) fn follow(
        &self,
        tree: &mut impl Tree,
        shell: &mut Shell,
        (now, display): (WindowId, Option<Display>),
        compared: bool,
    ) {
        let Middle::Page(page, _) = self else {
            return;
        };
        let documents = shell.session().panes(now).to_vec();
        page.follow(tree, &words(shell.texts()), &documents, now);
        // The bar comes or goes in the refresh to come.
        let higher = match (compared, shell.compares(now)) {
            (true, false) => COMPARE,
            (false, true) => -COMPARE,
            _ => 0.0,
        };
        for (document, size, scale) in page.places(tree, higher) {
            if documents.contains(&document) {
                shell.set_place(document, size.width, size.height, scale, display.clone());
            }
        }
    }

    /// The document of the pane that has `widget`, or of the one `action` came from.
    pub(crate) fn document_of(&self, widget: WidgetId, action: &ErasedAction) -> Option<WindowId> {
        let Middle::Page(page, _) = self else {
            return None;
        };
        page.document_of(widget, action)
    }

    /// The document whose pane has the pointer.
    pub(crate) fn pointed(&self, tree: &impl Tree) -> Option<WindowId> {
        let Middle::Page(page, _) = self else {
            return None;
        };
        page.pointed(tree)
    }

    /// What it painted for the frame just drawn.
    pub(crate) fn painted(&self) -> Option<Paint> {
        let Middle::Page(page, _) = self else {
            return None;
        };
        page.painted()
    }
}

/// The panes brought to what their documents show, each before the frame's own refresh; the timing
/// log's line of each that changed. `false`, nothing done: the session closed the window. A Quit closes
/// the session's windows before the toolkit's: refreshed, such a window's view would be empty, its
/// surface would send its area again, and the driver's round would never end (principle 8).
pub(crate) fn refresh_panes(
    tree: &mut impl Tree,
    shell: &mut Shell,
    window: WindowId,
    bodies: &[Body],
) -> bool {
    if !shell.session().windows().contains(&window) {
        return false;
    }
    let documents = shell.session().panes(window).to_vec();
    for (body, document) in bodies.iter().zip(&documents) {
        let began = Instant::now();
        let shown = shell.shown(*document);
        let took = began.elapsed();
        let counted = page::show(tree, body, &shown, shell.texts());
        if let Some(bytes) = counted.held {
            shell.set_window_bytes(*document, bytes);
        }
        // The refresh's line when what the pane shows changed.
        if counted.changed {
            shell.refresh_line(
                *document,
                (began.elapsed(), took, counted.set),
                (counted.cut, counted.cut_bytes),
            );
        }
    }
    page::heads(tree, &shell.heads(window));
    true
}
