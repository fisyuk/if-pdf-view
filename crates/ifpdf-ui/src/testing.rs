//! The bench of the widgets here, for the tests of this crate and of the crates above it (feature
//! `testing`).

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

use std::sync::Once;

use masonry::accesskit::{Action, ActionRequest, Node, NodeId, Role, TreeId};
use masonry::core::{
    DefaultProperties, FromDynWidget, Widget, WidgetId, WidgetMut, WidgetRef, WidgetTag,
};
use masonry::kurbo::Rect;
use masonry_testing::TestHarness;

use crate::root::Tree;
use crate::text_edit::select_all;

impl<Root: Widget> Tree for TestHarness<Root> {
    fn edit<W: Widget + FromDynWidget + ?Sized, R>(
        &mut self,
        tag: WidgetTag<W>,
        f: impl FnOnce(WidgetMut<'_, W>) -> R,
    ) -> R {
        self.edit_widget(tag, f)
    }

    fn focus_fallback<W: Widget + FromDynWidget + ?Sized>(&mut self, tag: WidgetTag<W>) {
        self.set_focus_fallback(tag);
    }

    fn edit_id<R>(
        &mut self,
        id: WidgetId,
        f: impl FnOnce(WidgetMut<'_, dyn Widget>) -> R,
    ) -> Option<R> {
        self.try_get_widget_with_id(id)?;
        Some(self.edit_widget_with_id(id, f))
    }

    fn focus_text(&mut self, id: WidgetId) -> bool {
        if self.try_get_widget_with_id(id).is_none() || !self.render_root().focus_on(Some(id)) {
            return false;
        }
        self.edit_widget_with_id(id, |mut area| {
            select_all(area.downcast());
        });
        true
    }

    fn focused(&self) -> Option<WidgetId> {
        self.focused_widget_id()
    }

    fn captured(&self) -> Option<WidgetId> {
        self.pointer_capture_target_id()
    }

    fn look<R>(&self, id: WidgetId, f: impl FnOnce(WidgetRef<'_, dyn Widget>) -> R) -> Option<R> {
        self.try_get_widget_with_id(id).map(f)
    }
}

/// The look for a harness, once the process has a subscriber: a harness made with none set sets the
/// toolkit's, which leaves a log in the temporary folder. This one writes nothing; one set before
/// stays.
pub fn properties() -> DefaultProperties {
    static SUBSCRIBER: Once = Once::new();
    SUBSCRIBER.call_once(|| {
        let none = tracing::subscriber::NoSubscriber::default();
        let _ = tracing::subscriber::set_global_default(none);
    });
    crate::look::properties()
}

/// The widget's box in the window.
pub fn rect_in<R: Widget>(harness: &TestHarness<R>, widget: WidgetId) -> Rect {
    let widget = harness.get_widget_with_id(widget);
    let whole = widget.ctx().border_box();
    widget.ctx().window_transform().transform_rect_bbox(whole)
}

/// What a screen reader's focus stands on: its role and its name.
pub fn reader<R: Widget>(harness: &mut TestHarness<R>) -> (Role, String) {
    harness.redraw();
    let focused = harness.access_tree().state().focus_in_tree();
    let at = focused.active_descendant().unwrap_or(focused);
    (at.role(), at.label().unwrap_or_default())
}

/// The nodes of the window with one of these roles, in the tree's order.
pub fn nodes_of<R: Widget>(harness: &mut TestHarness<R>, roles: &[Role]) -> Vec<(NodeId, Node)> {
    harness.redraw();
    let mut nodes = vec![harness.access_tree().state().root()];
    let mut found = Vec::new();
    while let Some(node) = nodes.pop() {
        if roles.contains(&node.role()) {
            found.push((node.locate().0, node.data().clone()));
        }
        let children: Vec<_> = node.children().collect();
        nodes.extend(children.into_iter().rev());
    }
    found
}

/// What a screen reader asks of the widget `id`.
pub fn ask<R: Widget>(harness: &mut TestHarness<R>, id: WidgetId, action: Action) {
    harness.process_access_event(ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: id.to_raw().into(),
        data: None,
    });
}
