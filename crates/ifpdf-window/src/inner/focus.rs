//! The focus of a window: given to a widget, brought into view after a key, given up by Escape.

use std::cell::Cell;
use std::rc::Rc;

use ifpdf_ui::choice::Choice;
use ifpdf_ui::press::plain;
use ifpdf_ui::root::Tree;
use ifpdf_ui::slider::Slider;
use ifpdf_ui::text_edit::TextEdit;
use masonry::accesskit::{Action, ActionRequest, TreeId};
use masonry::app::RenderRoot;
use masonry::core::keyboard::{Code, Key, NamedKey};
use masonry::core::{EventCtx, KeyboardEvent, TextEvent, WidgetId};

/// A tree that can give the focus to any widget: [`Tree`] focuses text
/// areas alone.
pub trait Focus {
    /// Focuses the widget `id`; whether it is in the tree and can take it.
    fn focus(&mut self, id: WidgetId) -> bool;

    /// Puts the place Tab goes on from on the widget `id`, which is not to have the focus: a button
    /// turned gray. The toolkit keeps that place at a widget disabled with the focus on it.
    fn anchor(&mut self, id: WidgetId)
    where
        Self: Tree + Sized,
    {
        let Some(off) = self.look(id, |widget| widget.ctx().is_disabled()) else {
            return;
        };
        for (step, disabled) in [false, true, off].into_iter().enumerate() {
            if step > 0 || off {
                self.edit_id(id, |mut widget| widget.ctx.set_disabled(disabled));
            }
            if step == 0 {
                self.focus(id);
            }
        }
    }

    /// The focus given to `id`, or where the toolkit turned that gray the place Tab goes on from.
    fn give(&mut self, id: WidgetId)
    where
        Self: Tree + Sized,
    {
        if !self.focus(id) {
            self.anchor(id);
        }
    }

    /// Opens the list of the field `id` as a screen reader does: a context of an event alone may
    /// move the focus, which the open list needs in the field.
    fn open_list(&mut self, id: WidgetId);

    /// Scrolls the widget `id` into view as a screen reader does: the toolkit moves nothing when Tab
    /// moves the focus.
    fn show_widget(&mut self, id: WidgetId);
}

/// What a screen reader asks to open the list of the field `id`.
pub fn expand(id: WidgetId) -> ActionRequest {
    asked(Action::Expand, id)
}

/// A screen reader's request of the widget `id` for an action that takes no data.
pub fn asked(action: Action, id: WidgetId) -> ActionRequest {
    ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: id.to_raw().into(),
        data: None,
    }
}

impl Focus for RenderRoot {
    fn focus(&mut self, id: WidgetId) -> bool {
        self.has_widget(id) && self.focus_on(Some(id))
    }

    fn open_list(&mut self, id: WidgetId) {
        if self.has_widget(id) {
            self.handle_access_event(expand(id));
        }
    }

    fn show_widget(&mut self, id: WidgetId) {
        if self.has_widget(id) {
            self.handle_access_event(asked(Action::ScrollIntoView, id));
        }
    }
}

#[cfg(any(test, feature = "testing"))]
impl<Root: masonry::core::Widget> Focus for masonry_testing::TestHarness<Root> {
    fn focus(&mut self, id: WidgetId) -> bool {
        self.render_root().focus(id)
    }

    fn open_list(&mut self, id: WidgetId) {
        self.process_access_event(expand(id));
    }

    fn show_widget(&mut self, id: WidgetId) {
        self.process_access_event(asked(Action::ScrollIntoView, id));
    }
}

/// The widget the last press gave the focus to, or left it with.
pub type Note = Rc<Cell<Option<WidgetId>>>;

/// A pressed pointer button has gone through the toolkit.
pub fn note(tree: &impl Tree, noted: &Note) {
    if let Some(focused) = tree.focused() {
        noted.set(Some(focused));
    }
}

/// A Tab or an arrow has gone through the toolkit, the focus on `before` till then: what has it now is
/// scrolled into view, but for a scroll, which would pan its own content to the top. Where the focus
/// stayed, an arrow may have changed the value of the control that has it: a text field, a choice of
/// segments or a slider comes into view too, but for a text that has `lent` its keys to a menu,
/// where the arrows move. A focus a key moved is no press's any more.
pub fn follow(root: &mut RenderRoot, before: Option<WidgetId>, lent: bool, noted: Option<&Note>) {
    let focused = root.focused();
    let stayed = focused == before;
    if let Some(id) = focused.filter(|_| !stayed || !lent)
        && root.look(id, |widget| match stayed {
            true => {
                widget.downcast::<TextEdit>().is_some()
                    || widget.downcast::<Choice>().is_some()
                    || widget.downcast::<Slider>().is_some()
            }
            false => widget.short_type_name() != "Scroll",
        }) == Some(true)
    {
        root.show_widget(id);
    }
    if let Some(noted) = noted
        && noted.get() != focused
    {
        noted.set(None);
    }
}

/// Whether a key may move the focus from one control to another: Tab or an arrow pressed.
pub fn moves_focus(event: &KeyboardEvent) -> bool {
    event.state.is_down()
        && matches!(
            event.key,
            Key::Named(
                NamedKey::Tab
                    | NamedKey::ArrowUp
                    | NamedKey::ArrowDown
                    | NamedKey::ArrowLeft
                    | NamedKey::ArrowRight
            )
        )
}

/// Escape that came up unhandled to the root of a window of a document: its focused widget gives the
/// focus up and the key goes no further. Where a press gave the focus the key goes on to the document
/// too: whoever works with the mouse has not left it.
pub fn escaped(ctx: &mut EventCtx<'_>, event: &TextEvent, noted: &Note) {
    if let TextEvent::Keyboard(key) = event
        && ctx.has_focus_target()
        && key.state.is_down()
        && key.code == Code::Escape
        && plain(key.modifiers)
    {
        ctx.resign_focus();
        if noted.get() != Some(ctx.target()) {
            ctx.set_handled();
        }
    }
}
