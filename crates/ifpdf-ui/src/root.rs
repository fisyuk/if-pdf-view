//! The tree of a window's widgets, as what refreshes a window asks it: a widget by its tag or its id, the
//! focus, the pointer's. The toolkit's root and a test's harness are both one.

use masonry::app::RenderRoot;
use masonry::core::{FromDynWidget, Widget, WidgetId, WidgetMut, WidgetRef, WidgetTag};

use crate::text_edit::select_all;

/// The widget tree of a window: its root, or the test harness.
pub trait Tree {
    fn edit<W: Widget + FromDynWidget + ?Sized, R>(
        &mut self,
        tag: WidgetTag<W>,
        f: impl FnOnce(WidgetMut<'_, W>) -> R,
    ) -> R;

    /// Makes the tagged widget the one keys go to while no widget has the focus.
    fn focus_fallback<W: Widget + FromDynWidget + ?Sized>(&mut self, _tag: WidgetTag<W>) {}

    /// Edits a widget by id (a widget made again and again cannot keep a tag: Masonry 0.5 keeps
    /// a removed widget's tag); `None` when it is not in the tree.
    fn edit_id<R>(
        &mut self,
        _id: WidgetId,
        _f: impl FnOnce(WidgetMut<'_, dyn Widget>) -> R,
    ) -> Option<R> {
        None
    }

    /// Focuses a text area by id with its text selected; whether it is in the tree.
    fn focus_text(&mut self, _id: WidgetId) -> bool {
        false
    }

    /// The widget with the focus.
    fn focused(&self) -> Option<WidgetId> {
        None
    }

    /// Looks at a widget by id and changes nothing; `None` when it is not in the tree.
    fn look<R>(&self, _id: WidgetId, _f: impl FnOnce(WidgetRef<'_, dyn Widget>) -> R) -> Option<R> {
        None
    }

    /// The widget that has the pointer while it is pressed.
    fn captured(&self) -> Option<WidgetId> {
        None
    }
}

impl Tree for RenderRoot {
    fn edit<W: Widget + FromDynWidget + ?Sized, R>(
        &mut self,
        tag: WidgetTag<W>,
        f: impl FnOnce(WidgetMut<'_, W>) -> R,
    ) -> R {
        self.edit_widget_with_tag(tag, f)
    }

    fn focus_fallback<W: Widget + FromDynWidget + ?Sized>(&mut self, tag: WidgetTag<W>) {
        let id = self.get_widget_with_tag(tag).map(|widget| widget.id());
        if id.is_some() {
            let _ = self.set_focus_fallback(id);
        }
    }

    fn edit_id<R>(
        &mut self,
        id: WidgetId,
        f: impl FnOnce(WidgetMut<'_, dyn Widget>) -> R,
    ) -> Option<R> {
        self.has_widget(id).then(|| self.edit_widget(id, f))
    }

    fn focused(&self) -> Option<WidgetId> {
        self.focused_widget()
    }

    fn captured(&self) -> Option<WidgetId> {
        self.pointer_capture_target()
    }

    fn look<R>(&self, id: WidgetId, f: impl FnOnce(WidgetRef<'_, dyn Widget>) -> R) -> Option<R> {
        self.get_widget(id).map(f)
    }

    fn focus_text(&mut self, id: WidgetId) -> bool {
        if !self.has_widget(id) || !self.focus_on(Some(id)) {
            return false;
        }
        self.edit_widget(id, |mut area| select_all(area.downcast()));
        true
    }
}

/// Edits a widget by its id, as the type it has; nothing where it is not in the tree.
pub fn edit_as<W: Widget>(
    tree: &mut impl Tree,
    id: WidgetId,
    f: impl FnOnce(&mut WidgetMut<'_, W>),
) {
    tree.edit_id(id, |mut widget| f(&mut widget.downcast()));
}
