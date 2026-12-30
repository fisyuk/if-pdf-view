//! The application's windows by kind: a document window
//! with its session window, or an application window that shows no document; the front
//! document window; and the routing of what reaches an application window: its commands, the
//! macOS menu bar's model, its keys on Windows and Linux, a `Show` of an open one, and the end
//! of the last document window. No toolkit type: the ids are the driver's (Masonry's window ids
//! in `app.rs`, numbers in the tests).

use std::time::{Duration, Instant};

use ifpdf_view_commands::{
    AppWindow, CLOSE_ALL_TABS, CLOSE_WINDOW, Chord, Hands, HelpTextStep, Key, MINIMIZE,
    SettingsTab, WindowId as SessionId,
};

use crate::app::Signal;
use crate::shell::OpenFrom;

/// A window's kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A document window and its session window.
    Document(SessionId),
    /// An application window.
    App(AppWindow),
    /// The own window of a panel of a document window's session window:
    /// its commands run there; it closes with it.
    Panel(SessionId, &'static str),
    /// The window of the question about the file of a document window's session window, over it:
    /// in all the rest as a panel's own.
    FileQuestion(SessionId),
}

/// Where a command from a window goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route<W> {
    /// Runs in this session window.
    Run(SessionId),
    /// `window.close` or `window.close.all` from an application window: it closes.
    Close(W),
    /// `window.minimize` from an application window: it is minimized.
    Minimize(W),
    /// No document window to run it in.
    Dropped,
}

/// Where a key pressed in a window goes, on Windows and Linux.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyRoute {
    /// A document window's own path (the zoom field, its widgets, `Shell::key`).
    Document,
    /// A registry's chord with Primary in an application window: routed as its command.
    Command,
    /// Any other key in an application window: its own widgets.
    Widgets,
}

/// What a `Show` of an application window does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Show<W> {
    /// None is open: made.
    Make,
    /// Open: unminimized, then focused.
    Front(W),
    /// Open under Wayland, not focused: closed and made again.
    Remake(W),
    /// Open and focused under Wayland: its own key pressed in it.
    Nothing,
}

/// What closing a window leaves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Closed<W> {
    /// Application windows to close with it: the last document window takes them.
    pub(crate) apps: Vec<W>,
    /// The application ends: no document window is left.
    pub(crate) end: bool,
}

/// The windows by kind, the document windows in the order they were last focused, the
/// focused window.
#[derive(Debug)]
pub(crate) struct Windows<W> {
    kinds: Vec<(W, Kind)>,
    /// Document windows, the last focused last: the front is the last.
    order: Vec<W>,
    focused: Option<W>,
}

/// The windows that take a key before the toolkit ([`Windows::fields`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fields {
    Document,
    Panel,
    Settings,
    Help,
    Nobody,
}

/// A function key: it types nothing and works no widget.
fn is_function(key: Key) -> bool {
    (Key::F1 as usize..=Key::F12 as usize).contains(&(key as usize))
}

/// A chord that types nothing and works no widget: with Primary or Control, or of a function key.
pub(crate) fn is_chord(chord: Chord) -> bool {
    chord.mods.primary || chord.mods.control || is_function(chord.key)
}

/// How long a question about a file could open before it does. The focus goes through each window of
/// several opened together (211 ms in the first of three on GNOME), and on Wayland it comes before the
/// press that brings it.
const SETTLED: Duration = Duration::from_millis(300);

/// The question that opens at `now`, of the one that could (`could`, [`Windows::asks_now`]): once it
/// could for [`SETTLED`] on end. `waits` holds it until then, with that time.
pub(crate) fn settled(
    waits: &mut Option<(SessionId, Instant)>,
    could: Option<SessionId>,
    now: Instant,
) -> Option<SessionId> {
    let same = waits.filter(|(of, _)| Some(*of) == could);
    *waits = could.map(|of| same.unwrap_or((of, now + SETTLED)));
    waits.take_if(|(_, at)| *at <= now).map(|(of, _)| of)
}

/// What the window that showed `window` shows, by the pairs of [`Windows::turned`].
pub(crate) fn now_of(turned: &[(SessionId, SessionId)], window: SessionId) -> SessionId {
    let found = turned.iter().find(|(was, _)| *was == window);
    found.map_or(window, |(_, now)| *now)
}

impl<W: Copy + Eq> Windows<W> {
    pub(crate) fn new() -> Windows<W> {
        Windows {
            kinds: Vec::new(),
            order: Vec::new(),
            focused: None,
        }
    }

    /// A window made: a document window goes behind the others, so the first one made is the
    /// front until another one is focused.
    pub(crate) fn add(&mut self, id: W, kind: Kind) {
        self.kinds.retain(|(other, _)| *other != id);
        self.kinds.push((id, kind));
        if matches!(kind, Kind::Document(_)) {
            self.order.retain(|other| *other != id);
            self.order.insert(0, id);
        }
    }

    pub(crate) fn kind(&self, id: W) -> Option<Kind> {
        self.kinds
            .iter()
            .find(|(other, _)| *other == id)
            .map(|(_, kind)| *kind)
    }

    /// The open application window of a kind.
    pub(crate) fn app(&self, app: AppWindow) -> Option<W> {
        self.kinds
            .iter()
            .find(|(_, kind)| *kind == Kind::App(app))
            .map(|(id, _)| *id)
    }

    /// The application windows open.
    pub(crate) fn apps(&self) -> Vec<(W, AppWindow)> {
        self.kinds
            .iter()
            .filter_map(|(id, kind)| match kind {
                Kind::App(app) => Some((*id, *app)),
                Kind::Document(_) | Kind::Panel(..) | Kind::FileQuestion(_) => None,
            })
            .collect()
    }

    /// The own window of `panel` of a session window.
    pub(crate) fn panel(&self, session: SessionId, panel: &str) -> Option<W> {
        (self.kinds.iter())
            .find(|(_, kind)| matches!(kind, Kind::Panel(of, id) if *of == session && *id == panel))
            .map(|(id, _)| *id)
    }

    /// The own windows of the panels of a session window.
    pub(crate) fn panels(&self, session: SessionId) -> Vec<W> {
        (self.kinds.iter())
            .filter(|(_, kind)| matches!(kind, Kind::Panel(of, _) if *of == session))
            .map(|(id, _)| *id)
            .collect()
    }

    /// The window of the question about the file of a session window.
    pub(crate) fn file_question(&self, session: SessionId) -> Option<W> {
        (self.kinds.iter())
            .find(|(_, kind)| *kind == Kind::FileQuestion(session))
            .map(|(id, _)| *id)
    }

    /// The session window whose question about its file can open now: the one whose document window has
    /// the system's focus (`in_focus`), where the question is open (`asks`) and has no window yet,
    /// and the person's hands are off. One at a time, and never under the hands: the window takes the
    /// keyboard.
    pub(crate) fn asks_now(
        &self,
        in_focus: Option<SessionId>,
        asks: impl Fn(SessionId) -> bool,
        hands: impl FnOnce(W) -> Hands,
    ) -> Option<SessionId> {
        let session = in_focus.filter(|session| asks(*session))?;
        let document = self.document(session)?;
        (self.file_question(session).is_none() && hands(document) == Hands::Off).then_some(session)
    }

    /// Whose hands are on the window `id`: its document's session window, and the
    /// panel whose own window it is, if it is one's. None of an application window
    /// and of a question's window.
    pub(crate) fn hands_of(&self, id: W) -> Option<(SessionId, Option<&'static str>)> {
        match self.kind(id)? {
            Kind::Document(session) => Some((session, None)),
            Kind::Panel(session, panel) => Some((session, Some(panel))),
            Kind::FileQuestion(_) | Kind::App(_) => None,
        }
    }

    /// The document window of a session window.
    fn document(&self, session: SessionId) -> Option<W> {
        (self.kinds.iter())
            .find(|(_, kind)| *kind == Kind::Document(session))
            .map(|(id, _)| *id)
    }

    /// A window gained the focus: a document window becomes the front, by a panel's own window the
    /// one the panel belongs to, where its commands run.
    pub(crate) fn focus(&mut self, id: W) {
        self.focused = Some(id);
        let document = match self.kind(id) {
            Some(Kind::Document(_)) => Some(id),
            Some(Kind::Panel(session, _) | Kind::FileQuestion(session)) => self.document(session),
            Some(Kind::App(_)) | None => None,
        };
        if let Some(document) = document {
            self.order.retain(|other| *other != document);
            self.order.push(document);
        }
    }

    /// Windows show another document of their rows each, of `turned` the one until now and the one now:
    /// all at once, for two may exchange theirs. So do the panels' own windows; a question about a file
    /// stays with its document.
    pub(crate) fn turned(&mut self, turned: &[(SessionId, SessionId)]) {
        for (_, kind) in &mut self.kinds {
            if let Kind::Document(session) | Kind::Panel(session, _) = kind {
                *session = now_of(turned, *session);
            }
        }
    }

    /// The window with the focus.
    pub(crate) fn focused(&self) -> Option<W> {
        self.focused
    }

    /// The front document window: the last one focused, itself or by a panel's own window.
    pub(crate) fn front(&self) -> Option<W> {
        self.order.last().copied()
    }

    /// The document window that files brought to the window `id` go to, and how they count: a
    /// panel's own window stands for its document's; on an application window they are from outside
    /// View, for the front document window. `None` with the window gone.
    pub(crate) fn given(&self, id: W, from: OpenFrom) -> Option<(W, OpenFrom)> {
        match self.kind(id)? {
            Kind::Document(_) => Some((id, from)),
            // The document of a question may stand behind another one of its window.
            Kind::Panel(session, _) | Kind::FileQuestion(session) => {
                Some((self.document(session).or_else(|| self.front())?, from))
            }
            Kind::App(_) => {
                let from = match from {
                    OpenFrom::Drop => OpenFrom::DropOutside,
                    from => from,
                };
                Some((self.front()?, from))
            }
        }
    }

    /// The windows for `files` files that came together, each to have one of its own, in the order
    /// given. Of files brought to a window (`given`): that one, if it is `empty`; another empty one
    /// is not taken, for on Wayland it would stay behind.
    /// Of files from outside View: the empty document windows, the front one first, then by when each
    /// was last in front. `None`, a new one, for every file after those.
    pub(crate) fn for_files(
        &self,
        files: usize,
        given: Option<W>,
        empty: impl Fn(SessionId) -> bool,
    ) -> Vec<Option<W>> {
        let free = (self.order.iter().rev().copied())
            .filter(|id| given.is_none_or(|given| given == *id))
            .filter(|id| matches!(self.kind(*id), Some(Kind::Document(session)) if empty(session)));
        free.map(Some)
            .chain(std::iter::repeat(None))
            .take(files)
            .collect()
    }

    /// The front document window's session window.
    pub(crate) fn front_session(&self) -> Option<SessionId> {
        match self.kind(self.front()?)? {
            Kind::Document(session) => Some(session),
            Kind::App(_) | Kind::Panel(..) | Kind::FileQuestion(_) => None,
        }
    }

    /// The window a signal sent to `id` goes to. The files the system or another copy of the
    /// program gives go to the front document window, whichever they were sent to: the person
    /// looks at that one, and the setting "Files from Other Programs" is asked there
    /// (`Driver::open_files`).
    /// A wake and the memory pressure are the whole application's, sent to the first window, a wake
    /// also to an event's own: they go to `id` while it is open, then to the front document window.
    /// So does the answer of a file dialog whose window was closed meanwhile.
    /// `None` with none open. Any other signal is its window's alone.
    pub(crate) fn live(&self, id: W, signal: &Signal) -> Option<W> {
        match signal {
            Signal::Paths(came) if came.from == OpenFrom::OpenUrls => self.front(),
            Signal::Given(..) => self.front(),
            Signal::Wake | Signal::Pressure(_) | Signal::Shot(..) if self.kind(id).is_none() => {
                self.front()
            }
            #[cfg(target_os = "macos")]
            Signal::Terminate if self.kind(id).is_none() => self.front(),
            Signal::Run { .. } if self.kind(id).is_none() => self.front(),
            Signal::Paths(came) if came.from == OpenFrom::Dialog && self.kind(id).is_none() => {
                self.front()
            }
            _ => Some(id),
        }
    }

    /// The session window a command from `from` runs in: a document window's own; from an
    /// application window the front one's, but `window.close`, `window.close.all` and
    /// `window.minimize`, which act
    /// on the application window itself.
    pub(crate) fn command(&self, from: W, command: &str) -> Route<W> {
        match self.kind(from) {
            Some(Kind::Document(session)) => Route::Run(session),
            Some(Kind::App(_) | Kind::Panel(..) | Kind::FileQuestion(_))
                if [CLOSE_WINDOW, CLOSE_ALL_TABS]
                    .iter()
                    .any(|id| id.as_str() == command) =>
            {
                Route::Close(from)
            }
            Some(Kind::App(_) | Kind::Panel(..) | Kind::FileQuestion(_))
                if command == MINIMIZE.as_str() =>
            {
                Route::Minimize(from)
            }
            Some(Kind::Panel(session, _) | Kind::FileQuestion(session)) => Route::Run(session),
            Some(Kind::App(_)) | None => self.front_session().map_or(Route::Dropped, Route::Run),
        }
    }

    /// The window a file dialog that `session` asks for stands over: the focused one where its
    /// commands run in that session window, the person asking from it, else the session's document
    /// window.
    pub(crate) fn over(&self, session: SessionId) -> Option<W> {
        let runs = |id: &W| self.command(*id, "") == Route::Run(session);
        (self.focused.filter(runs)).or_else(|| self.document(session))
    }

    /// The session window whose model the macOS menu bar shows while `focused` is focused: its
    /// own, or the front document window's for an application window. Native menus are
    /// macOS's and Windows'; Linux has none to update.
    #[cfg(any(target_os = "macos", target_os = "windows", test))]
    pub(crate) fn menu_window(&self, focused: W) -> Option<SessionId> {
        match self.kind(focused)? {
            Kind::Document(session) | Kind::Panel(session, _) | Kind::FileQuestion(session) => {
                Some(session)
            }
            Kind::App(_) => self.front_session(),
        }
    }

    /// What the help opens at by the window in front: the
    /// Settings window's by `tab`, the one it shows, a panel's own by the panel; none for any other,
    /// where the front document window says it.
    pub(crate) fn help(&self, tab: Option<SettingsTab>) -> Option<String> {
        match self.kind(self.focused?)? {
            Kind::App(AppWindow::Settings) => tab.map(|tab| format!("tab:{}", tab.id())),
            Kind::Panel(_, panel) => Some(format!("panel:{panel}")),
            Kind::App(_) | Kind::Document(_) | Kind::FileQuestion(_) => None,
        }
    }

    /// Where a key pressed in `from` goes: in an application window or a panel's own a chord with
    /// Primary or Control, or of a function key, that the map in effect binds (`bound`) is routed
    /// as its command, every other key, a tool's letter and a page key among them, goes to the
    /// window's widgets.
    pub(crate) fn key(&self, from: W, chord: Chord, bound: impl Fn(Chord) -> bool) -> KeyRoute {
        match self.kind(from) {
            Some(Kind::App(_) | Kind::Panel(..) | Kind::FileQuestion(_)) => {
                match is_chord(chord) && bound(chord) {
                    true => KeyRoute::Command,
                    false => KeyRoute::Widgets,
                }
            }
            _ => KeyRoute::Document,
        }
    }

    /// Whose field in use takes the key that opens its list ([`crate::widgets::zoom_field::opens_list`])
    /// before the toolkit: of the application windows the settings window alone has such fields. The
    /// Help window takes the keys of its text's size ([`Windows::help_step`]).
    pub(crate) fn fields(&self, from: W) -> Fields {
        match self.kind(from) {
            Some(Kind::Document(_)) => Fields::Document,
            Some(Kind::Panel(..)) => Fields::Panel,
            Some(Kind::App(AppWindow::Settings)) => Fields::Settings,
            Some(Kind::App(AppWindow::Help)) => Fields::Help,
            Some(Kind::App(_) | Kind::FileQuestion(_)) | None => Fields::Nobody,
        }
    }

    /// The change of the help's text size `chord` asks for in the Help window, its search field in
    /// use or not; none for any other key and in any other window.
    pub(crate) fn help_step(&self, from: W, chord: Chord) -> Option<HelpTextStep> {
        HelpTextStep::of(chord).filter(|_| self.fields(from) == Fields::Help)
    }

    /// What a `Show` of `app` does; under Wayland a window cannot be brought to the front.
    pub(crate) fn show(&self, app: AppWindow, wayland: bool) -> Show<W> {
        match self.app(app) {
            None => Show::Make,
            Some(id) if !wayland => Show::Front(id),
            Some(id) if self.focused == Some(id) => Show::Nothing,
            Some(id) => Show::Remake(id),
        }
    }

    /// A window closed: the front moves to the document window focused before it; the last
    /// document window takes the application windows with it and ends the application.
    pub(crate) fn remove(&mut self, id: W) -> Closed<W> {
        let kind = self.kind(id);
        self.kinds.retain(|(other, _)| *other != id);
        self.order.retain(|other| *other != id);
        if self.focused == Some(id) {
            self.focused = None;
        }
        let documents = self
            .kinds
            .iter()
            .any(|(_, kind)| matches!(kind, Kind::Document(_)));
        if !matches!(kind, Some(Kind::Document(_))) || documents {
            return Closed {
                apps: Vec::new(),
                end: false,
            };
        }
        let apps: Vec<W> = self.apps().into_iter().map(|(id, _)| id).collect();
        self.kinds.clear();
        self.focused = None;
        Closed { apps, end: true }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use ifpdf_view_commands::{
        AppWindow, Chord, Hands, HelpTextStep, Invocation, Key, Mods, Offer, Platform, Pressure,
        Registrar, Session, SettingsTab, Shortcuts, ViewExtension,
    };

    use super::{Closed, Fields, KeyRoute, Kind, Route, Show, Windows, settled};
    use crate::app::Signal;
    use crate::shell::OpenFrom;
    use crate::shell::groups::Came;








    #[test]
    fn the_application_window() {
        let mut registrar = Registrar::new();
        registrar.add(&ViewExtension).expect("View registers");
        let keys = Shortcuts::standard(&registrar, &Offer::default(), Platform::current());
        let bound = |chord: Chord| keys.run_of(chord).is_some();
        let command =
            |chord: Chord| (keys.run_of(chord).map(|run| run.id.clone())).expect("a bound chord");
        let mut session = Session::new(Arc::new(crate::view::tests::Stub));
        let (s1, s2) = (session.open_window(), session.open_window());
        let (d1, d2, t) = (1_u32, 2_u32, 3_u32);
        let mut windows = Windows::new();
        windows.add(d1, Kind::Document(s1));
        windows.add(d2, Kind::Document(s2));
        assert_eq!(windows.front(), Some(d1), "the first window is the front");
        windows.add(t, Kind::App(AppWindow::TimingLog));
        windows.focus(d1);
        windows.focus(d2);
        windows.focus(t);
        assert_eq!(windows.front(), Some(d2), "T's focus moves no front");

        assert_eq!(windows.command(t, "window.close"), Route::Close(t));
        assert_eq!(windows.command(t, "window.close.all"), Route::Close(t));
        assert_eq!(windows.command(d1, "window.close.all"), Route::Run(s1));
        assert_eq!(windows.command(t, "window.minimize"), Route::Minimize(t));
        assert_eq!(windows.command(t, "log.save"), Route::Run(s2));
        assert_eq!(windows.command(t, "view.zoom.in"), Route::Run(s2));
        assert_eq!(windows.command(d1, "window.close"), Route::Run(s1));
        assert_eq!(windows.menu_window(t), Some(s2), "the bar shows D2's model");
        assert_eq!(windows.menu_window(d1), Some(s1));


        assert_eq!(windows.over(s2), Some(t), "a dialog asked for from T");
        assert_eq!(windows.over(s1), Some(d1), "T runs nothing for D1");
        windows.focus(d1);
        assert_eq!(windows.over(s1), Some(d1), "D1 focused");
        windows.focus(d2);
        windows.focus(t);

        let log = AppWindow::TimingLog;
        assert_eq!(windows.show(log, false), Show::Front(t), "no second window");
        assert_eq!(windows.show(log, true), Show::Nothing, "Wayland, T focused");
        windows.focus(d2);
        assert_eq!(
            windows.show(log, true),
            Show::Remake(t),
            "Wayland, D2 focused"
        );
        windows.focus(t);

        let primary = |key| Chord::new(Mods::PRIMARY, key);
        let close = primary(Key::W);
        assert_eq!(windows.key(t, close, bound), KeyRoute::Command);
        assert_eq!(
            windows.command(t, &command(close)),
            Route::Close(t),
            "Ctrl+W"
        );
        let save = Chord::new(Mods::PRIMARY.with(Mods::SHIFT), Key::L);
        assert_eq!(windows.key(t, save, bound), KeyRoute::Command);
        assert_eq!(
            windows.command(t, &command(save)),
            Route::Run(s2),
            "Ctrl+Shift+L"
        );
        let plain = [Key::Z, Key::PageDown].map(|key| Chord::new(Mods::NONE, key));
        assert!(
            plain.iter().all(|chord| bound(*chord)),
            "bound in a document window"
        );
        assert_eq!(
            plain.map(|chord| windows.key(t, chord, bound)),
            [KeyRoute::Widgets, KeyRoute::Widgets],
            "Z and PageDown"
        );
        assert_eq!(windows.key(d2, close, bound), KeyRoute::Document);

        let none = Closed {
            apps: Vec::new(),
            end: false,
        };
        assert_eq!(windows.remove(d2), none);
        assert_eq!(windows.front(), Some(d1), "D2 closed: the front is D1");
        assert_eq!(windows.command(t, "log.save"), Route::Run(s1));
        assert_eq!(
            windows.remove(d1),
            Closed {
                apps: vec![t],
                end: true
            },
            "D1 closed: T closes and the application ends"
        );
        assert_eq!(windows.command(t, "log.save"), Route::Dropped);
    }

    /// what the help opens at by the window in front, whatever document stands behind
    /// it; F1 is the registry's in every window, a letter an application window's own; the key that
    /// opens a field's list is taken for the fields of three kinds of windows.
    #[test]
    fn the_help_by_the_window_in_front() {
        let mut registrar = Registrar::new();
        registrar.add(&ViewExtension).expect("View registers");
        let keys = Shortcuts::standard(&registrar, &Offer::default(), Platform::current());
        let bound = |chord: Chord| keys.run_of(chord).is_some();
        let mut session = Session::new(Arc::new(crate::view::tests::Stub));
        let document = session.open_window();
        let mut windows = Windows::new();
        windows.add(1_u32, Kind::Document(document));
        let [f1, letter] = [Key::F1, Key::Z].map(|key| Chord::new(Mods::NONE, key));
        assert_eq!(
            windows.help(Some(SettingsTab::Memory)),
            None,
            "none focused"
        );
        let rows = [
            (Kind::Document(document), None),
            (Kind::App(AppWindow::Settings), Some("tab:memory")),
            (
                Kind::Panel(document, "acme.board"),
                Some("panel:acme.board"),
            ),
            (Kind::FileQuestion(document), None),
            (Kind::App(AppWindow::TimingLog), None),
            (Kind::App(AppWindow::Help), None),
            (Kind::App(AppWindow::About), None),
        ];
        for (id, (kind, reference)) in (2_u32..).zip(rows) {
            windows.add(id, kind);
            windows.focus(id);
            let help = windows.help(Some(SettingsTab::Memory));
            assert_eq!(help.as_deref(), reference, "{kind:?}");
            let routes = match kind {
                Kind::Document(_) => [KeyRoute::Document; 2],
                Kind::App(_) | Kind::Panel(..) | Kind::FileQuestion(_) => {
                    [KeyRoute::Command, KeyRoute::Widgets]
                }
            };
            let keys = [f1, letter].map(|chord| windows.key(id, chord, bound));
            assert_eq!(keys, routes, "{kind:?}: F1 and Z");
            let fields = match kind {
                Kind::Document(_) => Fields::Document,
                Kind::Panel(..) => Fields::Panel,
                Kind::App(AppWindow::Settings) => Fields::Settings,
                Kind::App(AppWindow::Help) => Fields::Help,
                Kind::App(_) | Kind::FileQuestion(_) => Fields::Nobody,
            };
            assert_eq!(windows.fields(id), fields, "{kind:?}: the key of a list");
            let help = fields == Fields::Help;
            for step in HelpTextStep::ALL {
                for &chord in step.chords() {
                    let taken = windows.help_step(id, chord);
                    assert_eq!(taken, help.then_some(step), "{kind:?}: {chord:?}");
                }
            }
            for chord in [letter, Chord::new(Mods::PRIMARY, Key::F)] {
                assert_eq!(windows.help_step(id, chord), None, "{kind:?}: {chord:?}");
            }
            let nobody = windows.key(id, f1, |_| false);
            assert_ne!(nobody, KeyRoute::Command, "{kind:?}: a key nobody binds");
        }
        windows.focus(3);
        let module = windows.help(Some(SettingsTab::Module("acme.numbers")));
        assert_eq!(module.as_deref(), Some("tab:acme.numbers"));
    }

    /// two windows exchange the documents they show, and a panel's
    /// own window goes with its window; a question stays with its document, shown or not, and
    /// what it is given goes to a window that is there.
    #[test]
    fn a_turn_takes_the_panels_along() {
        let (one, two, hidden) = (
            super::SessionId(1),
            super::SessionId(2),
            super::SessionId(3),
        );
        let mut windows = Windows::new();
        windows.add(1_u32, Kind::Document(one));
        windows.add(2, Kind::Document(two));
        windows.add(3, Kind::Panel(one, "acme.board"));
        windows.add(4, Kind::FileQuestion(one));
        windows.turned(&[(one, two), (two, one)]);
        assert_eq!(windows.command(3, "view.page.next"), Route::Run(two));
        assert!(windows.panels(one).is_empty());
        windows.focus(3);
        assert_eq!(windows.front(), Some(1));
        windows.focus(4);
        assert_eq!(windows.front(), Some(2), "where its document is");
        windows.turned(&[(one, hidden)]);
        assert_eq!(windows.command(4, "file.reload"), Route::Run(one));
        assert_eq!(windows.command(2, "file.reload"), Route::Run(hidden));
        let given = windows.given(4, OpenFrom::Drop);
        assert_eq!(given.map(|(id, _)| id), Some(2));
    }





    #[test]
    fn a_closed_first_window_passes_the_applications_signals_on() {
        let mut session = Session::new(Arc::new(crate::view::tests::Stub));
        let (d1, d2) = (1_u32, 2_u32);
        let mut windows = Windows::new();
        windows.add(d1, Kind::Document(session.open_window()));
        windows.add(d2, Kind::Document(session.open_window()));
        let applications = [
            Signal::Wake,
            Signal::Pressure(Pressure::Warning),
            Signal::Paths(Came::new(Vec::new(), OpenFrom::OpenUrls)),
            Signal::Paths(Came::new(Vec::new(), OpenFrom::Dialog)),
            Signal::Run {
                invocation: Invocation::bare("log.save"),
                key: "path",
                asked: ifpdf_view_commands::WindowId(1),
                document: None,
            },
        ];
        let own = [
            Signal::Paths(Came::new(Vec::new(), OpenFrom::Drop)),
            Signal::NotRevealed(None, String::new()),
        ];
        let live = |windows: &Windows<u32>, signals: &[Signal]| -> Vec<Option<u32>> {
            signals.iter().map(|s| windows.live(d1, s)).collect()
        };
        assert_eq!(live(&windows, &applications), [Some(d1); 5]);
        windows.remove(d1);
        assert_eq!(live(&windows, &applications), [Some(d2); 5]);
        assert_eq!(live(&windows, &own), [Some(d1); 2]);
        windows.remove(d2);
        assert_eq!(live(&windows, &applications), [None; 5]);
    }



    #[test]
    fn opened_files_go_to_the_document_window_in_front() {
        let mut session = Session::new(Arc::new(crate::view::tests::Stub));
        let (s1, s2) = (session.open_window(), session.open_window());
        let (d1, d2, settings, panel, question) = (1_u32, 2_u32, 3_u32, 4_u32, 5_u32);
        let mut windows = Windows::new();
        windows.add(d1, Kind::Document(s1));
        windows.add(d2, Kind::Document(s2));
        windows.add(settings, Kind::App(AppWindow::Settings));
        windows.add(panel, Kind::Panel(s1, "acme.board"));
        windows.add(question, Kind::FileQuestion(s2));
        // Each focus in turn, and where the files go after it.
        let steps = [
            (d2, d2, "D2 focused"),
            (settings, d2, "Settings over D2"),
            (d1, d1, "D1 focused again"),
            (d2, d2, "D2 once more"),
            (panel, d1, "a panel's own window of D1"),
            (question, d2, "the question about D2's file"),
        ];
        for (focused, front, step) in steps {
            windows.focus(focused);
            let files = Signal::Paths(Came::new(Vec::new(), OpenFrom::OpenUrls));
            assert_eq!(windows.live(d1, &files), Some(front), "{step}");
            for signal in [Signal::Wake, Signal::Pressure(Pressure::Warning)] {
                assert_eq!(windows.live(d1, &signal), Some(d1), "{step}: {signal:?}");
            }
        }
    }

    ///
    ///
    ///
    ///
    /// The same files brought to a window. Defect: the first of a drop lands in another
    /// window than the one dropped on, or a file opens in a window nobody sees.
    #[test]
    fn a_file_from_outside_takes_an_empty_window_or_a_new_one() {
        let mut session = Session::new(Arc::new(crate::view::tests::Stub));
        let sessions = [1_u32, 2, 3].map(|id| (id, session.open_window()));
        let (settings, panel) = (4_u32, 5_u32);
        // The focuses in turn, the empty windows, how many files, where each goes.
        type Row<'a> = (&'a [u32], &'a [u32], usize, &'a [Option<u32>], &'a str);
        let rows: [Row<'_>; 8] = [
            (&[1, 2, 3], &[3, 1], 1, &[Some(3)], "the front one empty"),
            (&[1, 2, 3], &[1], 1, &[Some(1)], "one behind"),
            (&[1, 2, 3], &[1, 2], 1, &[Some(2)], "two behind"),
            (&[1, 2, 3], &[], 1, &[None], "none"),
            (
                &[3, 2, settings],
                &[2, 1],
                1,
                &[Some(2)],
                "Settings in front",
            ),
            (
                &[3, 2, panel],
                &[1, 2],
                1,
                &[Some(1)],
                "a panel of D1 in front",
            ),
            (&[1, 2, 3], &[2], 3, &[Some(2), None, None], "three files"),
            (
                &[2, 1, 3],
                &[1, 2, 3],
                2,
                &[Some(3), Some(1)],
                "more windows",
            ),
        ];
        for (focuses, empty, files, places, row) in rows {
            let mut windows = Windows::new();
            for (id, session) in sessions {
                windows.add(id, Kind::Document(session));
            }
            windows.add(settings, Kind::App(AppWindow::Settings));
            windows.add(panel, Kind::Panel(sessions[0].1, "acme.board"));
            for &focused in focuses {
                windows.focus(focused);
            }
            let is_empty = |of| (sessions.iter()).any(|(id, one)| *one == of && empty.contains(id));
            assert_eq!(windows.for_files(files, None, is_empty), places, "{row}");
        }

        let mut windows = Windows::new();
        for (id, session) in sessions {
            windows.add(id, Kind::Document(session));
        }
        windows.add(settings, Kind::App(AppWindow::Settings));
        windows.add(panel, Kind::Panel(sessions[0].1, "acme.board"));
        windows.focus(3);

        let brought: [(&[u32], [Option<u32>; 2]); 2] =
            [(&[1, 3], [Some(1), None]), (&[3], [None; 2])];
        for (empty, places) in brought {
            let is_empty = |of| (sessions.iter()).any(|(id, one)| *one == of && empty.contains(id));
            assert_eq!(windows.for_files(2, Some(1), is_empty), places, "{empty:?}");
        }
        let given = |id| windows.given(id, OpenFrom::Drop);
        assert_eq!(given(2), Some((2, OpenFrom::Drop)));
        assert_eq!(given(panel), Some((1, OpenFrom::Drop)), "a panel of D1");
        assert_eq!(given(settings), Some((3, OpenFrom::DropOutside)));
        assert_eq!(given(9), None, "a window gone");
    }


    #[test]
    fn one_question_about_a_file_opens_and_never_under_the_hands() {
        let mut session = Session::new(Arc::new(crate::view::tests::Stub));
        let (s1, s2) = (session.open_window(), session.open_window());
        let mut windows = Windows::new();
        windows.add(1_u32, Kind::Document(s1));
        windows.add(2_u32, Kind::Document(s2));
        windows.add(3_u32, Kind::App(AppWindow::Settings));
        let (off, press) = (Hands::Off, Hands::Pressing);
        // The document window with the system's focus, the open questions, the hands, the one that
        // opens.
        let rows = [
            (Some(s2), vec![s1, s2], off, Some(s2), "two wait"),
            (None, vec![s1, s2], off, None, "Settings, another program"),
            (Some(s1), vec![s1, s2], press, None, "a press held"),
            (
                Some(s1),
                vec![s1, s2],
                Hands::Busy,
                None,
                "a half typed text",
            ),
            (Some(s1), vec![s2], off, None, "its question closed"),
        ];
        for (in_focus, open, hands, opens, row) in rows {
            let asks = |of| open.contains(&of);
            assert_eq!(windows.asks_now(in_focus, asks, |_| hands), opens, "{row}");
        }
        windows.add(4, Kind::FileQuestion(s1));
        assert_eq!(
            windows.asks_now(Some(s1), |_| true, |_| off),
            None,
            "it stands"
        );
        assert_eq!(windows.asks_now(Some(s2), |_| true, |_| off), Some(s2));

        // Opened together, the focus goes through the first; then a press comes behind the focus.
        let (start, mut waits) = (Instant::now(), None);
        let rounds = [
            (0, Some(s1), None),
            (200, Some(s2), None),
            (400, None, None),
            (600, Some(s2), None),
            (900, Some(s2), Some(s2)),
        ];
        for (ms, could, opens) in rounds {
            let now = start + Duration::from_millis(ms);
            assert_eq!(settled(&mut waits, could, now), opens, "at {ms} ms");
        }
    }
}
