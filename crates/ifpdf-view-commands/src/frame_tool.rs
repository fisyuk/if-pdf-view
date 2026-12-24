//! The drag of a frame, as the Ink Meter's
//! area is dragged: held by each tool whose finder reads a frame, the tool keeping its spec, its
//! options and its finder's commands. A frame is held at the release, by the finder's frame
//! command.

use std::sync::{Arc, Mutex};

use serde_json::json;

use crate::extension::{
    Button, Invocation, KeyEvent, Mark, Overlay, PointerEvent, PointerKind, Reply, Shape, Space,
    Style, Tag, ToolContext, ToolView,
};
use crate::keys::Key;
use crate::session::held_frame::{Finder, TagsKey};
use crate::session::meter::AreaPress;
use crate::session::{Session, WindowId};

/// A frame dragged in a tool's hand: a drag holds a frame, read at the release; Escape and the
/// right button end a press, else clear the frame held. The wheel as the Hand's. A press is cut
/// from outside the tool by the meter's epoch, as an area's (another tool, page or file).
pub(crate) struct FrameDrag {
    finder: Finder,
    press: Option<AreaPress>,
    /// The pop-ups last given, by what they depend on: the same `Arc` until it changes.
    tags: Mutex<Option<(TagsKey, Arc<[Tag]>)>>,
}

fn run(id: crate::registry::CommandId, settings: serde_json::Value) -> Invocation {
    Invocation {
        id: id.as_str().to_string(),
        settings,
    }
}

impl FrameDrag {
    /// The drag of `finder`'s frames.
    pub(crate) fn new(finder: Finder) -> FrameDrag {
        FrameDrag {
            finder,
            press: None,
            tags: Mutex::new(None),
        }
    }

    /// The press in progress, none under another epoch.
    fn press(&self, session: &Session, window: WindowId) -> Option<AreaPress> {
        let view = session.view(window)?;
        self.press.filter(|press| press.epoch == view.meter().epoch)
    }

    /// Takes back one thing: a press, else, `clears`, the frame held.
    fn back(&mut self, session: &Session, window: WindowId, clears: bool) -> Reply {
        if self.press.take().is_some() {
            return Reply::Handled;
        }
        let held = session.held_frame(window, self.finder).is_some();
        match session.find(self.finder) {
            Some(find) if clears && held => Reply::Run(run(find.clear_command(), json!({}))),
            _ => Reply::Ignored,
        }
    }

    /// The tool's pointer.
    pub(crate) fn pointer(&mut self, cx: &mut ToolContext<'_>, e: &PointerEvent) -> Reply {
        if matches!(e.kind, PointerKind::Wheel { .. }) {
            return crate::viewing::wheel(cx, e);
        }
        let (session, window) = (cx.session(), cx.window());
        self.press = self.press(session, window);
        let Some(view) = session.view(window) else {
            return Reply::Ignored;
        };
        let at = [e.surface.x, e.surface.y];
        match e.kind {
            PointerKind::Down if e.button == Some(Button::Secondary) => {
                self.back(session, window, true)
            }
            PointerKind::Down if e.button == Some(Button::Primary) => match e.page {
                Some(page) => {
                    self.press = Some(AreaPress::new(at, page, view.meter()));
                    Reply::Handled
                }
                None => Reply::Ignored,
            },
            PointerKind::Move => match &mut self.press {
                Some(press) => {
                    press.moved(view, e.page);
                    Reply::Handled
                }
                None => Reply::Ignored,
            },
            PointerKind::Up if e.button == Some(Button::Primary) => match self.press.take() {
                Some(press) => {
                    match (press.released(view, at, e.page), session.find(self.finder)) {
                        (Some(settings), Some(find)) => {
                            Reply::Run(run(find.frame_command(), settings))
                        }
                        _ => Reply::Handled,
                    }
                }
                None => Reply::Ignored,
            },
            PointerKind::Leave => match self.press.take() {
                Some(_) => Reply::Handled,
                None => Reply::Ignored,
            },
            _ => Reply::Ignored,
        }
    }

    /// The tool's keys: Escape alone.
    pub(crate) fn key(&mut self, cx: &mut ToolContext<'_>, e: &KeyEvent) -> Reply {
        if e.key != Key::Escape {
            return Reply::Ignored;
        }
        let (session, window) = (cx.session(), cx.window());
        self.press = self.press(session, window);
        let plain = !(e.mods.primary || e.mods.alt || e.mods.shift || e.mods.control);
        self.back(session, window, plain)
    }

    /// The pop-ups of the frame held, built again only when what they depend on changes: neither
    /// a move of the pointer nor a scroll builds a text.
    pub(crate) fn tags(&self, cx: &ToolView<'_>) -> Option<Arc<[Tag]>> {
        let now = cx.session().frame_tags_key(cx.window(), self.finder)?;
        let mut kept = self
            .tags
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((was, tags)) = kept.as_ref()
            && *was == now
        {
            return Some(Arc::clone(tags));
        }
        let (key, tags) = cx.session().frame_tags(cx.window(), self.finder)?;
        // Tags of a series equal to those shown are those: a piece that found nothing rebuilds no
        // box.
        let shows = (cx.session())
            .held_frame(cx.window(), self.finder)
            .is_some_and(|frame| frame.showing);
        let tags: Arc<[Tag]> = match kept.as_ref() {
            Some((_, was)) if shows && **was == *tags => Arc::clone(was),
            _ => tags.into(),
        };
        *kept = Some((key, Arc::clone(&tags)));
        Some(tags)
    }

    /// The frame held and what its finder found in it, and the rectangle being dragged.
    pub(crate) fn overlay(&self, cx: &ToolView<'_>, out: &mut Overlay) {
        for mark in cx.session().frame_marks(cx.window(), self.finder) {
            out.push(mark);
        }
        if let Some(AreaPress { start, last, .. }) = self.press(cx.session(), cx.window())
            && (start.x, start.y) != (last.x, last.y)
        {
            out.push(Mark {
                space: Space::Page(start.page),
                shape: Shape::Rectangle {
                    left: start.x.min(last.x),
                    bottom: start.y.min(last.y),
                    right: start.x.max(last.x),
                    top: start.y.max(last.y),
                },
                style: Style::Measure,
            });
        }
    }
}
