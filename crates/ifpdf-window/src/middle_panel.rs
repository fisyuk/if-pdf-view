//! The middle of a window made of parts: a panel stands there in place of the page.
//! What it shows and how it acts is a panel's own
//! window ([`panel_window`]), but for what a window's root alone can do: the frame does that, and the two
//! share it ([`Shared`]).

use std::cell::RefCell;
use std::time::Instant;

use ifpdf_view_commands::{Chord, Invocation, KeyEvent, Session, Texts, WindowId as SessionId};
use masonry::core::{ErasedAction, KeyboardEvent, NewWidget, WidgetId};
use masonry::properties::Gap;
use masonry::properties::types::CrossAxisAlignment;
use masonry::widgets::Flex;

use crate::content;
use crate::frame::{Focus, lists_among};
use crate::panel_window::{self, Shared, State};
use crate::shell::{BETWEEN, FrameShown, Input, Shell};
use crate::view::Tree;

/// The panel in the middle, shared by the frame's root and its state: the root asks nothing of what changes.
pub(crate) struct MiddlePanel {
    root: WidgetId,
    state: RefCell<State>,
}

/// What a chord comes to that the field in use gave away.
pub(crate) enum Taken {
    /// The field did with it what there was to do.
    Done,
    /// It is a step of the field's number.
    Step(Invocation),
    /// It is a command's, which what was typed comes before.
    Command,
}

impl MiddlePanel {
    /// `panel` in the middle of a window, and the widget that holds it.
    pub(crate) fn new(panel: &'static str, shared: Shared) -> (NewWidget<Flex>, MiddlePanel) {
        let (root, state) = panel_window::in_frame(panel, shared);
        let middle = MiddlePanel {
            root: root.id(),
            state: RefCell::new(state),
        };
        let center = Flex::column()
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with(root, 1.0);
        (NewWidget::new(center).with_props(Gap::ZERO), middle)
    }

    /// What holds all of it.
    pub(crate) fn root(&self) -> WidgetId {
        self.root
    }

    /// It is brought to what its program shows in `window`; `false` where the session closed the window.
    pub(crate) fn refresh(
        &self,
        tree: &mut (impl Tree + Focus),
        shell: &mut Shell,
        window: SessionId,
    ) -> bool {
        if !shell.session().windows().contains(&window) {
            return false;
        }
        let state = &mut *self.state.borrow_mut();
        panel_window::stands(tree, state, shell, window);
        panel_window::round(tree, state, shell);
        true
    }

    /// The window's title and, in the line of its news, what the content says of itself; a message of the
    /// program goes first there.
    pub(crate) fn dress(&self, texts: &Texts, shown: &mut FrameShown) {
        let state = self.state.borrow();
        let Some(content) = state.shown() else {
            return;
        };
        let title = panel_window::title(texts, content);
        if !title.is_empty() {
            shown.title = title;
        }
        let says = content.status.as_ref();
        let says = says.map(|status| content::text(texts, status));
        let Some(says) = says.filter(|says| !says.is_empty()) else {
            return;
        };
        if !shown.status.is_empty() {
            shown.status.push_str(BETWEEN);
        }
        shown.status.push_str(&says);
    }

    pub(crate) fn input_of(&self, widget: WidgetId, action: ErasedAction) -> Option<Input> {
        panel_window::act(&self.state.borrow(), widget, action)
    }

    pub(crate) fn bring(&self, tree: &mut impl Focus) {
        panel_window::into_view(tree, &self.state.borrow());
    }

    pub(crate) fn wake(&self, now: Instant) -> Option<Instant> {
        panel_window::wake(&self.state.borrow(), now)
    }

    /// Whether `widget` is one of those that act in it.
    pub(crate) fn has(&self, widget: WidgetId) -> bool {
        self.state.borrow().bound().any(|(id, _)| id == widget)
    }

    /// Its widgets that act.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn bound(&self) -> Vec<(WidgetId, content::Bound)> {
        let state = self.state.borrow();
        Vec::from_iter(state.bound().map(|(id, bound)| (id, bound.clone())))
    }

    pub(crate) fn canvas(&self) -> Option<WidgetId> {
        panel_window::canvases(&self.state.borrow())
    }

    /// Whether the hands are on it: a text half typed, a menu or the color picker open.
    pub(crate) fn busy(&self, tree: &impl Tree) -> bool {
        panel_window::busy(tree, &self.state.borrow())
    }

    /// Whether a menu or the list of a field is open in it.
    pub(crate) fn lists(&self, tree: &impl Tree) -> bool {
        let state = self.state.borrow();
        state.menu_open() || lists_among(tree, state.bound())
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn typing(&self, tree: &impl Tree) -> bool {
        panel_window::typing(tree, &self.state.borrow())
    }

    /// A key its field in use gives away.
    pub(crate) fn gives_key(
        &self,
        event: &KeyboardEvent,
        bound: impl Fn(Chord) -> bool,
    ) -> Option<(Chord, KeyEvent)> {
        panel_window::gives_key(&self.state.borrow(), event, bound)
    }

    /// What `chord` comes to that its field in use gave away; none: no field of it is in use.
    pub(crate) fn taken(&self, tree: &mut (impl Tree + Focus), chord: Chord) -> Option<Taken> {
        let state = self.state.borrow();
        state.in_use().then(|| {
            if let Some(field) = panel_window::takes_key(&state, chord) {
                tree.open_list(field);
                return Taken::Done;
            }
            match panel_window::step(tree, &state, chord) {
                Some(Some(run)) => Taken::Step(run),
                Some(None) => Taken::Done,
                None => Taken::Command,
            }
        })
    }

    /// What is half typed in it, before a command of the person's ([`crate::half_typed`]).
    pub(crate) fn half_typed(&self, tree: &mut impl Tree, session: &Session) -> Option<Input> {
        panel_window::half_typed(tree, &self.state.borrow(), session)
    }

    /// [`panel_window::commands`] of what `widget` gives in it.
    pub(crate) fn commands(&self, widget: WidgetId, text: bool, input: &Input) -> bool {
        self.has(widget) && panel_window::commands(&self.state.borrow(), widget, text, input)
    }

    /// What is typed in it and not taken yet; a text the field does not take goes untold.
    pub(crate) fn closing(&self, tree: &mut impl Tree, session: &Session) -> Option<Invocation> {
        let run = panel_window::closing(tree, &self.state.borrow(), session);
        run.ok().flatten().map(|ran| ran.run)
    }
}
