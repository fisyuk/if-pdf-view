//! The border of an own part: every call of what a module
//! registers beside its guest passes it. A panic in one stops the extension for the session, by the
//! state its guest has, for all its parts at once: they share one state, which may be half changed.
//! Nothing of it is called after that. It holds what unwinds: a stack overflow, memory exhausted
//! and an endless loop pass it.

use std::mem::ManuallyDrop;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use ifpdf_view_extension as wire;

use super::hand;
use crate::extension::{
    Aim, Content, Invocation, KeyEvent, Overlay, PointerEvent, PointerShape, Popup, Reply, Tag,
    ThingMenu, Tool, ToolContext, ToolFactory, ToolGate, ToolSpec, ToolView,
};
use crate::jobs::panic_message;
use crate::session::quality::ColorPick;
use crate::{Command, Error, RunContext, Session, Spec, WindowId};

/// Why something is stopped, and the call it was stopped in.
#[derive(Clone, Debug)]
pub(crate) struct Stopped {
    pub(crate) reason: String,
    pub(crate) call: String,
}

/// Whether something is stopped for the session: one for every part of an extension.
#[derive(Clone, Default)]
pub(crate) struct Stop(Arc<Reason>);

/// Why something is stopped, once it is.
#[derive(Default)]
struct Reason {
    stopped: Mutex<Option<Stopped>>,
    /// Beside the reason, for a look that takes no lock: set after it and under its lock, so whoever
    /// sees it finds the reason.
    is: AtomicBool,
}

impl Stop {
    pub(crate) fn get(&self) -> Option<Stopped> {
        (self.0.stopped.lock())
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// A look, with no lock: a maker's threads take it as they compute.
    pub(crate) fn is(&self) -> bool {
        self.0.is.load(Ordering::Acquire)
    }

    /// Stops `id` for the session, the first reason and its call kept: the log line has the whole
    /// reason, what is kept and shown is cut to one short line ([`wire::cut_reason`]).
    pub(crate) fn set(&self, id: &str, call: &str, reason: String) {
        let mut stopped = (self.0.stopped.lock()).unwrap_or_else(PoisonError::into_inner);
        if stopped.is_none() {
            tracing::warn!(extension = id, call, %reason, "extension stopped");
            *stopped = Some(Stopped {
                reason: wire::cut_reason(&reason),
                call: call.to_string(),
            });
            self.0.is.store(true, Ordering::Release);
        }
    }

    /// The refusal of what the stopped `id` would do.
    pub(crate) fn error(&self, id: &str) -> Error {
        let reason = self.get().map(|stopped| stopped.reason);
        Error::new("extension.stopped")
            .arg("id", id)
            .arg("reason", reason.unwrap_or_default())
    }
}

/// The border around the own part of the extension `id`.
#[derive(Clone)]
pub(crate) struct Border {
    pub(crate) id: &'static str,
    pub(crate) stop: Stop,
}

impl Border {
    /// The border of what stands beside no guest: a stop of its own.
    pub(crate) fn alone(id: &'static str) -> Border {
        Border {
            id,
            stop: Stop::default(),
        }
    }

    /// Drops what `made`, within the border; once stopped it is forgotten, for its `Drop` may use
    /// the state.
    pub(crate) fn discard<T>(&self, name: &str, made: ManuallyDrop<T>) {
        let _ = self.call(name, || drop(ManuallyDrop::into_inner(made)));
    }

    /// Runs one call, named `name` in the logs: refused once stopped (`extension.stopped`); a panic
    /// of it stops the extension.
    pub(crate) fn call<T>(&self, name: &str, call: impl FnOnce() -> T) -> Result<T, Error> {
        if self.stop.is() {
            return Err(self.stop.error(self.id));
        }
        catch_unwind(AssertUnwindSafe(call)).map_err(|payload| {
            self.stop
                .set(self.id, name, panic_message(payload.as_ref()));
            self.stop.error(self.id)
        })
    }

    /// The command within the border: it refuses once stopped, and has no check.
    pub(crate) fn command<C: Command>(&self, command: C) -> impl Command {
        OwnCommand {
            border: self.clone(),
            spec: command.spec(),
            command,
        }
    }

    /// The factory of a tool within the border, by what it answered at the registration.
    pub(crate) fn tool(
        &self,
        spec: ToolSpec,
        twice: Option<Invocation>,
        make: ToolFactory,
    ) -> ToolFactory {
        let border = self.clone();
        Box::new(move || {
            Box::new(OwnTool {
                tool: border.call("tool.make", &make).ok().map(ManuallyDrop::new),
                border: border.clone(),
                spec,
                twice: twice.clone(),
            })
        })
    }

    /// The gate of a tool within the border: closed once stopped.
    pub(crate) fn gate(&self, gate: ToolGate) -> ToolGate {
        let border = self.clone();
        Arc::new(move |session, window| {
            border
                .call("tool.gate", || gate(session, window))
                .unwrap_or(false)
        })
    }

    /// The answer to the picker of a mark within the border: none once stopped, and none while the
    /// extension is off, as a guest's.
    pub(crate) fn pick(&self, pick: ColorPick) -> ColorPick {
        let border = self.clone();
        Arc::new(move |session, run| {
            if !session.extension_on(border.id) {
                return None;
            }
            border.call("pick", || pick(session, run)).ok().flatten()
        })
    }
}

/// A command of an own part.
struct OwnCommand<C> {
    border: Border,
    spec: Spec,
    command: C,
}

impl<C: Command> Command for OwnCommand<C> {
    type Settings = C::Settings;
    type Output = C::Output;

    fn spec(&self) -> Spec {
        self.spec.clone()
    }

    fn run(
        &self,
        cx: &mut RunContext<'_>,
        settings: Self::Settings,
    ) -> Result<Self::Output, Error> {
        self.border
            .call("command.run", || self.command.run(cx, settings))?
    }

    fn checked(&self, session: &Session, window: WindowId) -> Option<bool> {
        self.border
            .call("command.checked", || self.command.checked(session, window))
            .ok()
            .flatten()
    }
}

/// A tool of an own part in one window. Once stopped it answers as a stopped guest's: the Hand at
/// an event, nothing else.
struct OwnTool {
    border: Border,
    spec: ToolSpec,
    twice: Option<Invocation>,
    /// None where its making panicked, or came after the stop. Never dropped once stopped: its
    /// `Drop` may use the state.
    tool: Option<ManuallyDrop<Box<dyn Tool>>>,
}

impl OwnTool {
    /// What the tool answers; none once stopped.
    fn ask<T>(&self, name: &str, ask: impl FnOnce(&dyn Tool) -> T) -> Option<T> {
        let tool = self.tool.as_ref()?;
        self.border.call(name, || ask(tool.as_ref())).ok()
    }

    /// What the tool replies to an event; the Hand once stopped.
    fn event(&mut self, name: &str, event: impl FnOnce(&mut dyn Tool) -> Reply) -> Reply {
        let Some(tool) = &mut self.tool else {
            return hand();
        };
        self.border
            .call(name, || event(tool.as_mut()))
            .unwrap_or_else(|_| hand())
    }
}

impl Drop for OwnTool {
    fn drop(&mut self) {
        if let Some(tool) = self.tool.take() {
            self.border.discard("tool.drop", tool);
        }
    }
}

impl Tool for OwnTool {
    fn spec(&self) -> ToolSpec {
        self.spec
    }

    fn pointer(&mut self, cx: &mut ToolContext<'_>, e: &PointerEvent) -> Reply {
        self.event("tool.pointer", |tool| tool.pointer(cx, e))
    }

    fn key(&mut self, cx: &mut ToolContext<'_>, e: &KeyEvent) -> Reply {
        self.event("tool.key", |tool| tool.key(cx, e))
    }

    fn shape(&self, cx: &ToolView<'_>) -> PointerShape {
        self.ask("tool.shape", |tool| tool.shape(cx))
            .unwrap_or(self.spec.shape)
    }

    /// Its marks, all or none.
    fn overlay(&self, cx: &ToolView<'_>, out: &mut Overlay) {
        let mut drawn = Overlay::default();
        if self
            .ask("tool.overlay", |tool| tool.overlay(cx, &mut drawn))
            .is_some()
        {
            out.marks.append(&mut drawn.marks);
        }
    }

    fn options(&self, cx: &ToolView<'_>) -> Option<Content> {
        self.ask("tool.options", |tool| tool.options(cx)).flatten()
    }

    fn twice(&self) -> Option<Invocation> {
        self.twice.clone()
    }

    fn aim(&self, cx: &ToolView<'_>) -> Aim {
        self.ask("tool.aim", |tool| tool.aim(cx))
            .unwrap_or(Aim::Never)
    }

    fn tags(&self, cx: &ToolView<'_>) -> Option<Arc<[Tag]>> {
        self.ask("tool.tags", |tool| tool.tags(cx)).flatten()
    }

    fn popup(&self, cx: &ToolView<'_>) -> Option<Popup> {
        self.ask("tool.popup", |tool| tool.popup(cx)).flatten()
    }

    fn menu(&self, cx: &ToolView<'_>) -> Option<ThingMenu> {
        self.ask("tool.menu", |tool| tool.menu(cx)).flatten()
    }
}
