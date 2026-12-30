//! The windows drawn past the toolkit: on Windows without a
//! graphics card the processor's pixels go to the window by the system's own call
//! (`platform::window_dc`), from a redraw of View's own. What the toolkit's `redraw_window`
//! (masonry_winit 0.5) does for a window is done here in its order: the animation's frame, the
//! passes and the scene, the drawing, the showing. No window gets a swap chain on this way: a
//! frame presented to one ends the system's call on it for good. The exception is
//! `Application::tell`: the toolkit alone can feed the window's accessibility adapter, at the
//! end of its own redraw, so once a program has asked for the window's tree, and whenever there
//! is something new in it, the window at rest goes through that redraw with a renderer that
//! refuses to draw, and nothing is presented. On Windows the adapter never says that nothing
//! listens any more: one question, and the window tells its news until it is
//! closed.

use std::collections::HashMap;
use std::mem::take;

use masonry::accesskit::{Node, NodeId, TreeUpdate};
use masonry::imaging::record::Scene;

#[cfg(target_os = "windows")]
pub(super) use windows::Own;

/// A frame as a window shows it.
#[derive(Debug, PartialEq)]
pub(crate) struct Frame {
    pub(crate) scene: Scene,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) scale: f64,
}

/// The frame a window last showed, until its next redraw. In masonry 0.5 every painted frame
/// asks for one redraw more: the passes before the painting find it still to be done and ask
/// again. That redraw's frame is an equal one, and there is nothing to draw in it. A repaint
/// asked for at any other time is always drawn, for the window may have lost its picture.
#[derive(Debug, Default)]
pub(crate) struct Echo(Option<Frame>);

impl Echo {
    /// Whether `frame` only repeats the one shown just before it; the next is compared with
    /// nothing unless [`Echo::shown`] comes first.
    pub(crate) fn repeats(&mut self, frame: &Frame) -> bool {
        self.0.take().is_some_and(|shown| shown == *frame)
    }

    /// `frame` is in the window.
    pub(crate) fn shown(&mut self, frame: Frame) {
        self.0 = Some(frame);
    }
}

/// What the updates of a window's accessibility tree have said so far, node by node, and the
/// focus. The toolkit gives every repainted widget's node again, changed or not: each pan puts
/// the surface's unchanged node into an update. No update names the widgets gone from the tree:
/// they stay here until [`Told::forget_gone`].
#[derive(Debug, Default)]
pub(crate) struct Told {
    nodes: HashMap<NodeId, Node>,
    root: Option<NodeId>,
    focus: Option<NodeId>,
}

impl Told {
    /// Whether `update` says something new: a node not there before or different from the one
    /// kept, or another focus. It is taken in.
    pub(crate) fn untold(&mut self, update: TreeUpdate) -> bool {
        let mut untold = self.focus.replace(update.focus) != Some(update.focus);
        if let Some(tree) = update.tree {
            self.root = Some(tree.root);
        }
        for (id, node) in update.nodes {
            if self.nodes.get(&id) != Some(&node) {
                untold = true;
                self.nodes.insert(id, node);
            }
        }
        untold
    }

    /// Drops the nodes no longer in the tree: every popup and every row is a widget with an id
    /// of its own, so they would only add up. Those in it stay, for a node not kept is news: a
    /// table emptied after a telling would bring the next one, without end.
    pub(crate) fn forget_gone(&mut self) {
        let mut all = take(&mut self.nodes);
        let mut ids: Vec<NodeId> = self.root.into_iter().collect();
        while let Some(id) = ids.pop() {
            if let Some(node) = all.remove(&id) {
                ids.extend(node.children());
                self.nodes.insert(id, node);
            }
        }
    }

    /// How many nodes are kept.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.nodes.len()
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use std::collections::HashMap;
    use std::mem::take;
    use std::time::{Duration, Instant};

    use ifpdf_view_commands::timing::Parts;
    use masonry::core::WindowEvent;
    use masonry_winit::app::{DriverCtx, WindowId};
    use masonry_winit::winit::dpi::PhysicalSize;
    use masonry_winit::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    use super::super::{Driver, in_colors};
    use super::{Echo, Frame, Told};
    use crate::platform::window_dc::{self, Shown};
    use crate::renderer::{Area, Processor, composed, screened, set_past_the_toolkit, timed};

    /// How long after the system refused a picture the frame is asked for again.
    const AGAIN: Duration = Duration::from_millis(500);

    /// The refusals in a row, and the time since the first of them, after which the windows go
    /// back to the toolkit's way.
    const REFUSALS: u32 = 3;
    const LASTING: Duration = Duration::from_secs(1);

    /// How long a window is at rest before its assistive programs are told the news, as the
    /// views' rest ([`super::super::REST`]); how old news may get while it is not; and how many
    /// times the last telling's own time must have gone by since, so that tellings never take
    /// more than about a tenth of the thread.
    const REST: Duration = super::super::REST;
    const OLDEST: Duration = Duration::from_secs(2);
    const SHARE: u32 = 10;

    /// What the windows drawn past the toolkit keep.
    #[derive(Default)]
    pub(in crate::app) struct Own {
        /// One for every window.
        processor: Processor,
        windows: HashMap<WindowId, Kept>,
    }

    /// What one window keeps between its frames.
    #[derive(Default)]
    struct Kept {
        echo: Echo,
        /// The areas it was drawn with: an equal frame in other colors repeats nothing.
        areas: Option<Vec<Area>>,
        /// The last frame's beginning, while its animation goes on.
        animated: Option<Instant>,
        /// The refusals since the last picture shown, and when the first of them came.
        refused: Option<(u32, Instant)>,
        /// When a refused frame is asked for again; nothing is drawn before.
        again: Option<Instant>,
        /// The window had no visible area: its next event asks for the frame.
        owes: bool,
        /// The window is minimized: its size is zero.
        minimized: bool,
        /// A program has asked for the window's accessibility tree, by the last frame's update.
        /// It stays so until the window is closed, whether or not that program still runs.
        listening: bool,
        told: Told,
        /// When the oldest change its assistive programs have not been told of came.
        news: Option<Instant>,
        /// The window's last event or frame.
        stirred: Option<Instant>,
        /// When the last telling ended and how long it took.
        telling: Option<(Instant, Duration)>,
        /// That time, for the window's next `frame` line.
        told_ms: Option<Duration>,
    }

    impl Kept {
        /// When the window's assistive programs are to be told the news. Not while it is
        /// minimized, for the toolkit's redraw gives a window without a size nothing, nor while
        /// a refused frame waits to be asked for again: a time in the past would spin the loop.
        fn tell_at(&self) -> Option<Instant> {
            let news = self.news?;
            if self.minimized || self.again.is_some() {
                return None;
            }
            let rest = self.stirred.map_or(news, |at| at + REST);
            let at = rest.min(news + OLDEST);
            Some(match self.telling {
                Some((ended, took)) => at.max(ended + took * SHARE),
                None => at,
            })
        }
    }

    impl Own {
        pub(in crate::app) fn closed(&mut self, id: WindowId) {
            self.windows.remove(&id);
        }

        /// The window got a new size: its picture may be gone, whatever the next frame holds.
        pub(in crate::app) fn resized(&mut self, id: WindowId, size: PhysicalSize<u32>) {
            if let Some(kept) = self.windows.get_mut(&id) {
                kept.echo = Echo::default();
                kept.minimized = size.width == 0 || size.height == 0;
            }
        }

        /// An event of the window other than a redraw came; whether the window owes a frame,
        /// which this event then asks for.
        pub(in crate::app) fn stirred(&mut self, id: WindowId) -> bool {
            self.windows.get_mut(&id).is_some_and(|kept| {
                kept.stirred = Some(Instant::now());
                take(&mut kept.owes)
            })
        }

        /// The window's accessibility adapter sent an event: a program that starts anew needs
        /// the whole tree again, changed or not.
        pub(in crate::app) fn asked(&mut self, id: WindowId) {
            let kept = self.windows.entry(id).or_default();
            kept.news.get_or_insert_with(Instant::now);
        }

        /// The windows whose assistive programs are to be told the news by `now`.
        pub(in crate::app) fn untold(&self, now: Instant) -> Vec<WindowId> {
            (self.windows.iter())
                .filter(|(_, kept)| kept.tell_at().is_some_and(|at| at <= now))
                .map(|(&id, _)| id)
                .collect()
        }

        /// The window's last frame holds all the news there is; whether any program has asked
        /// for it.
        pub(in crate::app) fn take_news(&mut self, id: WindowId) -> bool {
            self.windows.get_mut(&id).is_some_and(|kept| {
                kept.news = None;
                kept.listening
            })
        }

        /// The window's assistive programs were told, from `began` until now. Its next frame is
        /// drawn whatever it holds, for a swap chain was on the window.
        pub(in crate::app) fn told(&mut self, id: WindowId, began: Instant) {
            if let Some(kept) = self.windows.get_mut(&id) {
                kept.told.forget_gone();
                let took = began.elapsed();
                kept.telling = Some((Instant::now(), took));
                kept.told_ms = Some(took);
                kept.echo = Echo::default();
            }
        }

        /// The windows whose refused frame is to be asked for again by `now`.
        pub(in crate::app) fn take_due(&mut self, now: Instant) -> Vec<WindowId> {
            (self.windows.iter_mut())
                .filter_map(|(&id, kept)| kept.again.take_if(|at| *at <= now).map(|_| id))
                .collect()
        }

        /// When the loop has to wake for [`Own::take_due`] or [`Own::untold`].
        pub(in crate::app) fn wake_at(&self) -> Option<Instant> {
            (self.windows.values())
                .flat_map(|kept| [kept.again, kept.tell_at()])
                .flatten()
                .min()
        }
    }

    impl Driver {
        /// A window's frame, drawn and shown here; `first` shows the window too, with the
        /// picture drawn before, so that it stays empty no longer than the copy takes.
        pub(in crate::app) fn draw(&mut self, id: WindowId, ctx: &mut DriverCtx<'_>, first: bool) {
            let began = Instant::now();
            let kept = self.own.windows.entry(id).or_default();
            if kept.again.is_some_and(|at| began < at) {
                return;
            }
            kept.again = None;
            kept.owes = false;
            let window = ctx.window(id);
            let size = window.render_root().size();
            if size.width == 0 || size.height == 0 {
                kept.echo = Echo::default();
                kept.animated = None;
                kept.minimized = true;
                if first {
                    window.handle().set_visible(true);
                }
                return;
            }
            let elapsed = (kept.animated.take())
                .map(|last| began.saturating_duration_since(last))
                .unwrap_or_default();
            let root = window.render_root();
            root.handle_window_event(WindowEvent::AnimFrame(elapsed));
            kept.animated = root.needs_anim().then_some(began);
            let (plan, update) = root.redraw();
            kept.minimized = false;
            kept.listening = update.is_some();
            let nodes = update.as_ref().map(|update| update.nodes.len());
            match update {
                Some(update) => {
                    if kept.told.untold(update) {
                        kept.news.get_or_insert(began);
                    }
                }
                None => {
                    kept.told = Told::default();
                    kept.news = None;
                }
            }
            let base = *window.base_color();
            let scale = window.handle().scale_factor();
            let (width, height) = (size.width, size.height);
            let mut frame = Frame {
                scene: composed(&plan, base, scale, width, height),
                width,
                height,
                scale,
            };
            let areas = self.areas.get(&id).cloned();
            if areas != kept.areas {
                kept.echo = Echo::default();
                kept.areas.clone_from(&areas);
            }
            if !kept.echo.repeats(&frame) {
                kept.stirred = Some(began);
                let processor = &mut self.own.processor;
                let drawn = in_colors(areas.map(|areas| (id, areas)), || {
                    screened(&mut frame.scene, |source| {
                        timed(|| processor.draw(source, width, height))
                    })
                });
                if first {
                    window.handle().set_visible(true);
                }
                let shown = match drawn {
                    Ok(pixels) => match window.handle().window_handle().map(|h| h.as_raw()) {
                        Ok(RawWindowHandle::Win32(handle)) => {
                            let hwnd = handle.hwnd.get() as *mut _;
                            window_dc::show(hwnd, pixels, width, height)
                        }
                        _ => Shown::Failed("handle", std::io::Error::other("no window handle")),
                    },
                    Err(error) => {
                        tracing::error!(%error, "a window's picture is not drawn");
                        return;
                    }
                };
                match shown {
                    Shown::Drawn => {
                        let ended = Instant::now();
                        kept.refused = None;
                        kept.echo.shown(frame);
                        let parts = Parts {
                            drawn: None,
                            nodes,
                            told: kept.told_ms.take(),
                            ..Parts::default()
                        };
                        self.frame_drawn(id, (began, ended), parts);
                    }
                    Shown::NoArea => kept.owes = true,
                    Shown::Failed(why, error) => {
                        let (count, since) = kept.refused.unwrap_or((0, began));
                        kept.refused = Some((count + 1, since));
                        if count + 1 >= REFUSALS
                            && began.saturating_duration_since(since) >= LASTING
                        {
                            self.fall_back(why, &error, ctx);
                            return;
                        }
                        tracing::debug!(why, %error, "the window did not take its picture");
                        kept.again = Some(Instant::now() + AGAIN);
                    }
                }
            }
            // Nothing else paces an animation here. After the frame's line, so that none of its
            // times holds this wait.
            if ctx.window(id).render_root().needs_anim() {
                window_dc::wait_for_compositor();
            }
        }

        /// Every window goes back to the toolkit, whose frames the processor draws into the
        /// window's texture, until the application ends. The open timing logs say so.
        fn fall_back(
            &mut self,
            why: &'static str,
            error: &std::io::Error,
            ctx: &mut DriverCtx<'_>,
        ) {
            tracing::warn!(why, %error, "the system does not take the windows' pixels: drawn by the toolkit from now on");
            set_past_the_toolkit(false);
            let listening = self.hand_over("processor", why, error.raw_os_error());
            for &id in self.handles.values() {
                let window = ctx.window(id);
                // The toolkit tells the changes from here on: the whole tree comes first.
                if listening.contains(&id) {
                    (window.render_root()).handle_window_event(WindowEvent::EnableAccessTree);
                }
                window.handle().request_redraw();
            }
        }

        /// What was kept for the windows drawn past the toolkit goes, for the toolkit draws them by
        /// `renderer` from now on; the open timing logs say `why`. The windows whose assistive
        /// programs listen.
        pub(in crate::app) fn hand_over(
            &mut self,
            renderer: &'static str,
            why: &'static str,
            os_error: Option<i32>,
        ) -> Vec<WindowId> {
            let windows = take(&mut self.own.windows);
            self.own.processor = Processor::default();
            (self.shell).change_renderer(renderer, why, os_error);
            (windows.into_iter())
                .filter_map(|(id, kept)| kept.listening.then_some(id))
                .collect()
        }
    }
}
